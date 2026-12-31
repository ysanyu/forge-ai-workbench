//! 工具库 · 懒人电子衣柜 · 手机 H5 访问（同一个 Wi-Fi 下用手机浏览器直接逛衣柜 + AI 试穿）。
//!
//! 思路：手机只负责界面，AI 不用跑在手机上——
//! 1. Forge 进程内起一个轻量 HTTP 服务（手写 HTTP/1.1，无新增依赖，只绑 0.0.0.0 + 随机 token 路径
//!    `/t/<token>/`，没口令一律 403；默认端口 18765，被占自动顺延）；
//! 2. 手机浏览器打开 Forge 里显示的地址（可「添加到主屏幕」当 App 用）：H5 页面 = 内嵌资源
//!    `resources/wardrobe-h5/`（index.html / h5.css / h5.js）+ 直接复用桌面同款纯逻辑 `src/wardrobe.js`
//!    （分类 / 槽位 / 自动搭配 / 试穿选品顺序 / 本地缓存键）；
//! 3. 接口全部走 `wardrobe.rs` 同一套逻辑与同一份数据 `~/Documents/ForgeWardrobe/`：
//!    `api/state`、`api/import`（手机相册照片原文 POST → 视觉拆解归档）、`api/model` / `api/model/generate`
//!    / `api/model/select` / `api/model/upload`（模特库：生成带形象特征 / 切换 / 上传自己的照片）、
//!    `api/tryon` + `api/tryon/<key>.png`（AI 真实试穿）、`api/favorite/add|pin|remove` + `api/favorite/<key>.png`
//!    （我的喜欢）、`api/makeup/state|color|select|generate|archive` + `api/makeup/look/<id>.png`（懒人化妆 · 妆造；与换装同一口令入口，默认选择页）、`api/item/update` / `api/item/remove`
//!    （改分类 / 移出衣柜）、`api/profile`（偏好）、`api/outfit`（反馈）；
//! 4. AI 调用仍在电脑上完成（本机网关混元 / 豆包），Key 不出本机；电脑上的 Forge 要开着。
//!    衣柜与电脑端共用同一份数据，任一端改了刷新即可看到。

use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const H5_HTML: &str = include_str!("../resources/wardrobe-h5/index.html");
const H5_CSS: &str = include_str!("../resources/wardrobe-h5/h5.css");
const H5_JS: &str = include_str!("../resources/wardrobe-h5/h5.js");
const WARDROBE_JS: &str = include_str!("../../src/wardrobe.js");
const MAKEUP_ART_JS: &str = include_str!("../../src/makeup-art.js");
const MAKEUP_BRUSH_JS: &str = include_str!("../../src/makeup-brush.js");
const DEFAULT_PORT: u16 = 18765;
const PORT_TRIES: u16 = 12;
/// 手机上传的照片上限（手机原图一般 2~8MB，留足余量）。
const MAX_BODY_BYTES: usize = 48 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024;

pub type CfgGetter = Arc<dyn Fn() -> Option<crate::config::Config> + Send + Sync>;

pub struct H5Options {
    pub root: PathBuf,
    pub cfg: CfgGetter,
    /// None = 自动从默认端口 18765 起顺延；Some(0) = 随机端口（单测用）。
    pub port: Option<u16>,
    pub token: Option<String>,
}

pub struct H5Runtime {
    pub port: u16,
    pub token: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl H5Runtime {
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn h5_slot() -> &'static Mutex<Option<H5Runtime>> {
    static SLOT: OnceLock<Mutex<Option<H5Runtime>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

// ---------------------------------------------------------------------------
// 状态 / 地址
// ---------------------------------------------------------------------------

/// 本机在局域网里的 IPv4 地址（UDP connect 不发包，只拿路由选出的本地地址）。
pub fn lan_ip() -> Option<String> {
    for probe in ["8.8.8.8:80", "10.255.255.255:80", "192.168.1.1:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(probe).is_ok() {
                if let Ok(addr) = sock.local_addr() {
                    let ip = addr.ip().to_string();
                    if ip != "0.0.0.0" && !ip.starts_with("127.") && !ip.is_empty() {
                        return Some(ip);
                    }
                }
            }
        }
    }
    None
}

/// 手机访问地址：局域网地址在前（手机用这个），127.0.0.1 兜底（本机浏览器自测）。
pub fn access_urls(port: u16, token: &str) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    if let Some(ip) = lan_ip() {
        urls.push(format!("http://{}:{}/t/{}/", ip, port, token));
    }
    urls.push(format!("http://127.0.0.1:{}/t/{}/", port, token));
    urls
}

fn status_value(port: u16, token: &str) -> Value {
    let urls = access_urls(port, token);
    json!({
        "ok": true,
        "running": true,
        "port": port,
        "token": token,
        "primary": urls.first().cloned().unwrap_or_default(),
        "urls": urls,
        "note": "手机和电脑连同一个 Wi-Fi，用手机浏览器打开上面的地址（可添加到主屏幕）。AI 拆解 / 生图 / 试穿仍在电脑上完成，Key 不出本机；使用期间电脑上的 Forge 要保持开着。",
    })
}

/// 给 Tauri 命令用：启动（已在运行直接返回地址）。
pub fn start_for_app(app: &tauri::AppHandle) -> Result<Value, String> {
    let mut guard = h5_slot().lock().map_err(|_| "手机 H5 服务状态异常，请重试。".to_string())?;
    if let Some(rt) = guard.as_ref() {
        return Ok(status_value(rt.port, &rt.token));
    }
    let app2 = app.clone();
    let getter: CfgGetter = Arc::new(move || Some(crate::config::load(&app2)));
    let root = PathBuf::from(crate::wardrobe::default_work_root());
    let rt = spawn_server(H5Options { root, cfg: getter, port: None, token: None })?;
    let val = status_value(rt.port, &rt.token);
    *guard = Some(rt);
    Ok(val)
}

pub fn status_now() -> Value {
    match h5_slot().lock() {
        Ok(g) => match g.as_ref() {
            Some(rt) => status_value(rt.port, &rt.token),
            None => json!({ "ok": true, "running": false }),
        },
        Err(_) => json!({ "ok": true, "running": false }),
    }
}

pub fn stop_now() -> Value {
    let rt = h5_slot().lock().ok().and_then(|mut g| g.take());
    if let Some(rt) = rt {
        rt.stop();
    }
    // 关掉手机访问时，外网访问（内网穿透）也一起停掉，避免穿透进程还挂着
    let _ = crate::wardrobe_tunnel::stop_now();
    json!({ "ok": true, "running": false })
}

fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..10].to_string()
}

fn bind_listener(port: Option<u16>) -> Result<TcpListener, String> {
    if let Some(p) = port {
        return TcpListener::bind(("0.0.0.0", p)).map_err(|e| {
            format!("启动手机 H5 服务失败（端口 {} 被占用或没有权限）：{}；请关闭占用端口的程序后重试。", p, e)
        });
    }
    let mut last_err = String::new();
    for i in 0..PORT_TRIES {
        let p = DEFAULT_PORT + i;
        match TcpListener::bind(("0.0.0.0", p)) {
            Ok(l) => return Ok(l),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(format!(
        "启动手机 H5 服务失败：端口 {}-{} 都被占用（{}）；请关闭占用端口的程序后重试。",
        DEFAULT_PORT,
        DEFAULT_PORT + PORT_TRIES - 1,
        last_err
    ))
}

/// 启动 H5 服务（生产用 `start_for_app`；单测直接调它拿临时根目录 + 随机端口）。
pub fn spawn_server(opts: H5Options) -> Result<H5Runtime, String> {
    let token = opts
        .token
        .map(|t| t.trim().to_string())
        .filter(|t| t.len() >= 6)
        .unwrap_or_else(new_token);
    let listener = bind_listener(opts.port)?;
    let port = listener.local_addr().map_err(|e| format!("读取 H5 端口失败：{}", e))?.port();
    let _ = listener.set_nonblocking(true);
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let root = opts.root.clone();
    let cfg = opts.cfg.clone();
    let tok = token.clone();
    let thread = std::thread::Builder::new()
        .name("forge-wardrobe-h5".to_string())
        .spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _addr)) => {
                        let root = root.clone();
                        let cfg = cfg.clone();
                        let tok = tok.clone();
                        std::thread::spawn(move || handle_connection(stream, &root, &cfg, &tok));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(60));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        })
        .map_err(|e| format!("启动手机 H5 线程失败：{}", e))?;
    Ok(H5Runtime { port, token, stop, thread: Some(thread) })
}

// ---------------------------------------------------------------------------
// 轻量 HTTP/1.1（手写：只处理单次请求 + Connection: close，接口都是本机小请求）
// ---------------------------------------------------------------------------

struct HttpReq {
    method: String,
    path: String,
    query: String,
    body: Vec<u8>,
}

enum RouteOut {
    Json(u16, Value),
    Raw(u16, &'static str, Vec<u8>),
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn read_request(stream: &mut TcpStream) -> Result<HttpReq, String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 8192];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).map_err(|e| format!("读取请求失败：{}", e))?;
        if n == 0 {
            return Err("连接提前关闭".to_string());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err("请求头过大".to_string());
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }
    if content_length > MAX_BODY_BYTES {
        return Err(format!("请求体过大（{} 字节）：照片上限 {} MB", content_length, MAX_BODY_BYTES / 1024 / 1024));
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).map_err(|e| format!("读取请求体失败：{}", e))?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
        if body.len() > MAX_BODY_BYTES + 1024 {
            return Err("请求体过大".to_string());
        }
    }
    body.truncate(content_length);
    let (raw_path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target.as_str(), ""),
    };
    Ok(HttpReq { method, path: raw_path.to_string(), query: query.to_string(), body })
}

fn write_bytes(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        302 => "Found",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        _ => "OK",
    };
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        reason,
        content_type,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    if !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn write_json(stream: &mut TcpStream, status: u16, v: &Value) {
    let body = serde_json::to_vec(v).unwrap_or_else(|_| "{\"ok\":false,\"error\":\"序列化响应失败\"}".as_bytes().to_vec());
    write_bytes(stream, status, "application/json; charset=utf-8", &body);
}

fn redirect(stream: &mut TcpStream, location: &str) {
    let head = format!(
        "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        location
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.flush();
}

fn handle_connection(mut stream: TcpStream, root: &Path, cfg: &CfgGetter, token: &str) {
    // macOS / BSD 上 accept 出来的连接会继承监听 socket 的非阻塞标志：必须显式改回阻塞，
    // 否则写大图（模特 / 试穿成片 1~2MB）时 write_all 遇到 WouldBlock 会中途断掉（ERR_CONTENT_LENGTH_MISMATCH）。
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(180)));
    let req = match read_request(&mut stream) {
        Ok(r) => r,
        Err(e) => {
            write_json(&mut stream, 400, &json!({ "ok": false, "error": e }));
            return;
        }
    };
    if req.method == "GET" && req.path == "/favicon.ico" {
        write_bytes(&mut stream, 204, "image/x-icon", &[]);
        return;
    }
    let prefix_no_slash = format!("/t/{}", token);
    let prefix = format!("{}/", prefix_no_slash);
    let rel: String = if req.path == prefix_no_slash {
        // 补尾斜杠：H5 里全是相对路径（h5.js / wardrobe.js / api/...）
        redirect(&mut stream, &prefix);
        return;
    } else if let Some(r) = req.path.strip_prefix(&prefix) {
        r.to_string()
    } else {
        write_json(
            &mut stream,
            403,
            &json!({ "ok": false, "error": "请使用电脑上 Forge「手机 H5 访问」显示的完整地址打开（需要访问口令）。" }),
        );
        return;
    };
    match route(&rel, &req, root, cfg) {
        RouteOut::Json(status, v) => write_json(&mut stream, status, &v),
        RouteOut::Raw(status, content_type, bytes) => write_bytes(&mut stream, status, content_type, &bytes),
    }
}

// ---------------------------------------------------------------------------
// 路由
// ---------------------------------------------------------------------------

fn json_result(r: Result<Value, String>) -> RouteOut {
    match r {
        Ok(v) => RouteOut::Json(200, v),
        Err(e) => RouteOut::Json(400, json!({ "ok": false, "error": e })),
    }
}

fn parse_json(body: &[u8]) -> Value {
    serde_json::from_slice::<Value>(body).ok().filter(|v| v.is_object()).unwrap_or_else(|| json!({}))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 解析查询串里的某个参数（`name` 会做 URL 解码）。
pub fn query_param(query: &str, key: &str) -> Option<String> {
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (k, v) = match part.split_once('=') {
            Some((k, v)) => (k, v),
            None => (part, ""),
        };
        if percent_decode(k) == key {
            return Some(percent_decode(v));
        }
    }
    None
}

fn route(rel: &str, req: &HttpReq, root: &Path, cfg: &CfgGetter) -> RouteOut {
    match (req.method.as_str(), rel) {
        // ---- 静态页面（内嵌资源 + 复用桌面纯逻辑模块） ----
        ("GET", "") | ("GET", "index.html") => RouteOut::Raw(200, "text/html; charset=utf-8", H5_HTML.as_bytes().to_vec()),
        ("GET", "h5.css") => RouteOut::Raw(200, "text/css; charset=utf-8", H5_CSS.as_bytes().to_vec()),
        ("GET", "h5.js") => RouteOut::Raw(200, "text/javascript; charset=utf-8", H5_JS.as_bytes().to_vec()),
        ("GET", "wardrobe.js") => RouteOut::Raw(200, "text/javascript; charset=utf-8", WARDROBE_JS.as_bytes().to_vec()),
        ("GET", "makeup-art.js") => RouteOut::Raw(200, "text/javascript; charset=utf-8", MAKEUP_ART_JS.as_bytes().to_vec()),
        ("GET", "makeup-brush.js") => RouteOut::Raw(200, "text/javascript; charset=utf-8", MAKEUP_BRUSH_JS.as_bytes().to_vec()),

        // ---- 状态 ----
        ("GET", "api/state") => {
            let c = (*cfg)();
            let out = (|| -> Result<Value, String> {
                let mut st = crate::wardrobe::state_in(root)?;
                if let Some(obj) = st.as_object_mut() {
                    obj.insert("vision".into(), crate::wardrobe::vision_status(c.as_ref()));
                    obj.insert("imageGen".into(), crate::wardrobe::image_gen_status(c.as_ref()));
                }
                Ok(st)
            })();
            json_result(out)
        }

        // ---- 模特库（生成 / 切换 / 上传自己的照片） ----
        ("GET", "api/model") => {
            let id = query_param(&req.query, "id");
            match crate::wardrobe::model_file_path(root, id.as_deref()) {
                Some(path) => match fs::read(&path) {
                    Ok(bytes) => RouteOut::Raw(200, "image/png", bytes),
                    Err(e) => RouteOut::Json(500, json!({ "ok": false, "error": format!("读取模特照片失败：{}", e) })),
                },
                None => RouteOut::Json(404, json!({ "ok": false, "error": "还没有生成或上传模特照片" })),
            }
        }
        ("POST", "api/model/generate") => {
            let c = (*cfg)();
            let body = parse_json(&req.body);
            let variant = body.get("variant").and_then(|v| v.as_str()).unwrap_or("female").to_string();
            let description = body.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::wardrobe::model_generate_in(root, c.as_ref(), &variant, &description).map(|mut v| {
                if let Some(o) = v.as_object_mut() {
                    o.remove("dataUrl");
                }
                v
            }))
        }
        ("POST", "api/model/select") => {
            let body = parse_json(&req.body);
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::wardrobe::model_select_in(root, &id))
        }
        ("POST", "api/model/remove") => {
            let body = parse_json(&req.body);
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::wardrobe::model_remove_in(root, &id))
        }
        ("POST", "api/model/upload") => {
            let name = query_param(&req.query, "name").unwrap_or_else(|| "model.jpg".to_string());
            let ext = Path::new(&name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                return RouteOut::Json(400, json!({ "ok": false, "error": "只支持 jpg / png / webp 图片：请换一张正面全身照再试。" }));
            }
            if req.body.is_empty() {
                return RouteOut::Json(400, json!({ "ok": false, "error": "没有收到图片内容：请重新选择照片。" }));
            }
            let dir = root.join(".h5-upload");
            if let Err(e) = fs::create_dir_all(&dir) {
                return RouteOut::Json(500, json!({ "ok": false, "error": format!("创建上传临时目录失败：{}", e) }));
            }
            let tmp = dir.join(format!("{}.{}", uuid::Uuid::new_v4().simple(), ext));
            if let Err(e) = fs::write(&tmp, &req.body) {
                return RouteOut::Json(500, json!({ "ok": false, "error": format!("保存上传图片失败：{}", e) }));
            }
            let res = crate::wardrobe::model_upload_in(root, tmp.to_string_lossy().as_ref());
            let _ = fs::remove_file(&tmp);
            match res {
                Ok(mut v) => {
                    if let Some(o) = v.as_object_mut() {
                        o.remove("dataUrl");
                    }
                    RouteOut::Json(200, v)
                }
                Err(e) => RouteOut::Json(400, json!({ "ok": false, "error": e })),
            }
        }

        // ---- AI 试穿 ----
        ("POST", "api/tryon") => {
            let c = (*cfg)();
            let body = parse_json(&req.body);
            let ids: Vec<String> = body
                .get("itemIds")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let force = body.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            match crate::wardrobe::tryon_in(root, c.as_ref(), &ids, force) {
                Ok(v) => {
                    let key = v.get("key").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    RouteOut::Json(
                        200,
                        json!({
                            "ok": true,
                            "cached": v.get("cached").cloned().unwrap_or(json!(false)),
                            "key": key,
                            "itemIds": v.get("itemIds").cloned().unwrap_or(json!([])),
                            "title": v.get("title").cloned().unwrap_or(json!("")),
                            "revision": v.get("revision").cloned().unwrap_or(json!(0)),
                            "tookMs": v.get("tookMs").cloned().unwrap_or(json!(0)),
                            "imageUrl": format!("api/tryon/{}.png", key),
                        }),
                    )
                }
                Err(e) => RouteOut::Json(400, json!({ "ok": false, "error": e })),
            }
        }
        ("GET", p) if p.starts_with("api/tryon/") && p.ends_with(".png") => {
            let key = &p["api/tryon/".len()..p.len() - 4];
            match crate::wardrobe::tryon_file_path(root, key) {
                Some(path) => match fs::read(&path) {
                    Ok(bytes) => RouteOut::Raw(200, "image/png", bytes),
                    Err(e) => RouteOut::Json(500, json!({ "ok": false, "error": format!("读取试穿结果失败：{}", e) })),
                },
                None => RouteOut::Json(404, json!({ "ok": false, "error": "试穿结果不存在或已失效：请重新试穿。" })),
            }
        }

        // ---- 懒人化妆（妆造）：系统默认化妆品 / 一键换色 / 选品 / 生成妆造 / 归档为衣柜模特 ----
        ("GET", "api/makeup/state") => {
            let c = (*cfg)();
            let out = (|| -> Result<Value, String> {
                let mut st = crate::makeup::state_in(root)?;
                if let Some(o) = st.as_object_mut() {
                    o.insert("imageGen".into(), crate::wardrobe::image_gen_status(c.as_ref()));
                }
                Ok(st)
            })();
            json_result(out)
        }
        ("POST", "api/makeup/color") => {
            let body = parse_json(&req.body);
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let color_hex = body.get("colorHex").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::makeup::set_color_in(root, &id, &color_hex))
        }
        ("POST", "api/makeup/select") => {
            let body = parse_json(&req.body);
            let ids: Vec<String> = body
                .get("ids")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            json_result(crate::makeup::set_selected_in(root, &ids))
        }
        ("POST", "api/makeup/generate") => {
            let c = (*cfg)();
            json_result(crate::makeup::generate_in(root, c.as_ref()).map(|mut v| {
                if let Some(o) = v.as_object_mut() {
                    o.remove("dataUrl");
                }
                v
            }))
        }
        ("POST", "api/makeup/archive") => {
            let body = parse_json(&req.body);
            let look_id = body.get("lookId").and_then(|v| v.as_str()).map(str::to_string);
            json_result(crate::makeup::archive_in(root, look_id.as_deref()))
        }
        ("POST", "api/makeup/painting") => {
            let body = parse_json(&req.body);
            let base_key = body.get("baseKey").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let strokes = body.get("strokes").cloned().unwrap_or_else(|| json!([]));
            json_result(crate::makeup::set_painting_in(root, &base_key, &strokes))
        }
        ("POST", "api/makeup/save_painting") => {
            let body = parse_json(&req.body);
            let data_url = body.get("dataUrl").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let title = body.get("title").and_then(|v| v.as_str()).map(str::to_string);
            let item_ids: Option<Vec<String>> = body.get("itemIds").and_then(|v| v.as_array()).map(|a| {
                a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()
            });
            let archive = body.get("archive").and_then(Value::as_bool).unwrap_or(false);
            json_result(crate::makeup::save_painting_in(root, &data_url, title.as_deref(), item_ids.as_deref(), archive).map(|mut v| {
                if let Some(o) = v.as_object_mut() {
                    o.remove("dataUrl");
                }
                v
            }))
        }
        ("GET", p) if p.starts_with("api/makeup/look/") && p.ends_with(".png") => {
            let key = &p["api/makeup/look/".len()..p.len() - 4];
            match crate::makeup::look_file_path(root, key) {
                Some(path) => match fs::read(&path) {
                    Ok(bytes) => RouteOut::Raw(200, "image/png", bytes),
                    Err(e) => RouteOut::Json(500, json!({ "ok": false, "error": format!("读取妆造成片失败：{}", e) })),
                },
                None => RouteOut::Json(404, json!({ "ok": false, "error": "妆造成片不存在或已失效：请重新生成妆造。" })),
            }
        }

        // ---- 单品图（系统默认衣物来自内置资源，用户衣物来自衣柜目录） ----
        ("GET", p) if p.starts_with("api/thumb/") => {
            let id = &p["api/thumb/".len()..];
            match crate::wardrobe::item_thumb_bytes(root, id) {
                Ok((bytes, mime)) => RouteOut::Raw(200, mime, bytes),
                Err(e) => RouteOut::Json(404, json!({ "ok": false, "error": e })),
            }
        }
        ("GET", p) if p.starts_with("api/item-image/") => {
            let id = &p["api/item-image/".len()..];
            match crate::wardrobe::item_image_bytes(root, id) {
                Ok((bytes, mime)) => RouteOut::Raw(200, mime, bytes),
                Err(e) => RouteOut::Json(404, json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "api/item/color") => {
            let body = parse_json(&req.body);
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let color_hex = body.get("colorHex").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::wardrobe::set_item_color_in(root, &id, &color_hex).map(|mut v| {
                if let Some(o) = v.get_mut("item").and_then(|x| x.as_object_mut()) {
                    o.remove("preview");
                }
                v
            }))
        }

        // ---- 我的喜欢（收藏的 AI 试穿成片） ----
        ("POST", "api/favorite/add") => {
            let body = parse_json(&req.body);
            let key = body.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::wardrobe::favorite_add_in(root, &key))
        }
        ("POST", "api/favorite/pin") => {
            let body = parse_json(&req.body);
            let key = body.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let pinned = body.get("pinned").and_then(|v| v.as_bool()).unwrap_or(true);
            json_result(crate::wardrobe::favorite_pin_in(root, &key, pinned))
        }
        ("POST", "api/favorite/remove") => {
            let body = parse_json(&req.body);
            let key = body.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::wardrobe::favorite_remove_in(root, &key))
        }
        ("GET", p) if p.starts_with("api/favorite/") && p.ends_with(".png") => {
            let key = &p["api/favorite/".len()..p.len() - 4];
            match crate::wardrobe::favorite_file_path(root, key) {
                Some(path) => match fs::read(&path) {
                    Ok(bytes) => RouteOut::Raw(200, "image/png", bytes),
                    Err(e) => RouteOut::Json(500, json!({ "ok": false, "error": format!("读取喜欢的成片失败：{}", e) })),
                },
                None => RouteOut::Json(404, json!({ "ok": false, "error": "这条喜欢不存在或已取消收藏" })),
            }
        }

        // ---- 手机上传照片 → 拆解归档（同一套本机视觉拆解 / 本地兜底） ----
        ("POST", "api/import") => {
            let c = (*cfg)();
            let name = query_param(&req.query, "name").unwrap_or_else(|| "photo.jpg".to_string());
            let ext = Path::new(&name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                return RouteOut::Json(400, json!({ "ok": false, "error": "只支持 jpg / png / webp 图片：请换一张照片再试。" }));
            }
            if req.body.is_empty() {
                return RouteOut::Json(400, json!({ "ok": false, "error": "没有收到图片内容：请重新选择照片。" }));
            }
            let dir = root.join(".h5-upload");
            if let Err(e) = fs::create_dir_all(&dir) {
                return RouteOut::Json(500, json!({ "ok": false, "error": format!("创建上传临时目录失败：{}", e) }));
            }
            let tmp = dir.join(format!("{}.{}", uuid::Uuid::new_v4().simple(), ext));
            if let Err(e) = fs::write(&tmp, &req.body) {
                return RouteOut::Json(500, json!({ "ok": false, "error": format!("保存上传图片失败：{}", e) }));
            }
            let res = crate::wardrobe::import_photo_in(root, c.as_ref(), tmp.to_string_lossy().as_ref());
            let _ = fs::remove_file(&tmp);
            match res {
                Ok(v) => RouteOut::Json(
                    200,
                    json!({
                        "ok": true,
                        "addedCount": v.get("addedCount").cloned().unwrap_or(json!(0)),
                        "total": v.get("total").cloned().unwrap_or(json!(0)),
                        "vision": v.get("vision").cloned().unwrap_or(json!(false)),
                        "warnings": v.get("warnings").cloned().unwrap_or(json!([])),
                        "message": v.get("message").cloned().unwrap_or(json!("")),
                    }),
                ),
                Err(e) => RouteOut::Json(400, json!({ "ok": false, "error": e })),
            }
        }

        // ---- 衣柜操作 ----
        ("POST", "api/item/update") => {
            let body = parse_json(&req.body);
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let patch = body.get("patch").cloned().unwrap_or_else(|| json!({}));
            json_result(crate::wardrobe::update_item_in(root, &id, &patch).map(|mut v| {
                if let Some(o) = v.get_mut("item").and_then(|x| x.as_object_mut()) {
                    o.remove("preview");
                }
                v
            }))
        }
        ("POST", "api/item/remove") => {
            let body = parse_json(&req.body);
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::wardrobe::remove_item_in(root, &id))
        }
        ("POST", "api/profile") => {
            let body = parse_json(&req.body);
            let profile = body.get("profile").cloned().unwrap_or_else(|| json!({}));
            json_result(crate::wardrobe::save_profile_in(root, &profile).map(|mut v| {
                if let Some(o) = v.as_object_mut() {
                    o.remove("items");
                    o.remove("tryons");
                    o.insert("ok".into(), json!(true));
                }
                v
            }))
        }
        ("POST", "api/outfit") => {
            let body = parse_json(&req.body);
            let outfit = body.get("outfit").cloned().unwrap_or_else(|| json!({}));
            let kind = body.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
            json_result(crate::wardrobe::record_outfit_in(root, &outfit, &kind))
        }

        // ---- 古风套装（汉服朝代套装库）：封面 / 配套件素材 + 整套 AI 试穿 ----
        ("GET", p) if p.starts_with("api/hanfu/") && (p.ends_with(".jpg") || p.ends_with(".png") || p.ends_with(".webp")) => {
            let rel = &p["api/hanfu/".len()..];
            match crate::wardrobe_hanfu::asset_bytes(rel) {
                Some(bytes) => RouteOut::Raw(200, crate::wardrobe_hanfu::mime_of(bytes), bytes.to_vec()),
                None => RouteOut::Json(404, json!({ "ok": false, "error": "找不到古风套装素材：请刷新衣柜后重试。" })),
            }
        }
        ("POST", "api/hanfu/tryon") => {
            let c = (*cfg)();
            let body = parse_json(&req.body);
            let id = body.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let force = body.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            match crate::wardrobe::hanfu_tryon_in(root, c.as_ref(), &id, force) {
                Ok(v) => {
                    let key = v.get("key").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    RouteOut::Json(
                        200,
                        json!({
                            "ok": true,
                            "cached": v.get("cached").cloned().unwrap_or(json!(false)),
                            "key": key,
                            "title": v.get("title").cloned().unwrap_or(json!("")),
                            "revision": v.get("revision").cloned().unwrap_or(json!(0)),
                            "setId": v.get("setId").cloned().unwrap_or(json!("")),
                            "tookMs": v.get("tookMs").cloned().unwrap_or(json!(0)),
                            "imageUrl": format!("api/tryon/{}.png", key),
                        }),
                    )
                }
                Err(e) => RouteOut::Json(400, json!({ "ok": false, "error": e })),
            }
        }
        _ => RouteOut::Json(404, json!({ "ok": false, "error": "接口不存在" })),
    }
}

// ---------------------------------------------------------------------------
// 单测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-wardrobe-h5-{}-{}", tag, uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn tiny_png(w: u32, h: u32) -> Vec<u8> {
        // 白底 + 中间红色方块：给 heuristic_bbox 一个可见主体
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i] = 242;
                px[i + 1] = 238;
                px[i + 2] = 230;
                px[i + 3] = 254;
                if (w / 4..w * 3 / 4).contains(&x) && (h / 4..h * 3 / 4).contains(&y) {
                    px[i] = 200;
                    px[i + 1] = 40;
                    px[i + 2] = 50;
                    px[i + 3] = 255;
                }
            }
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&px).unwrap();
        }
        out
    }

    #[test]
    fn query_params_and_percent_decoding_are_safe() {
        assert_eq!(query_param("name=%E8%A1%A3%E7%89%A9%20a.jpg&x=1", "name").as_deref(), Some("衣物 a.jpg"));
        assert_eq!(query_param("name=a+b.png", "name").as_deref(), Some("a b.png"));
        assert_eq!(query_param("a=1", "missing"), None);
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn access_urls_use_token_path_and_include_localhost_fallback() {
        let urls = access_urls(18765, "abc123def");
        assert!(urls.last().unwrap().starts_with("http://127.0.0.1:18765/t/abc123def/"), "{:?}", urls);
        assert!(urls.iter().all(|u| u.contains("/t/abc123def/")), "{:?}", urls);
        let st = status_value(18765, "abc123def");
        assert_eq!(st["running"], true);
        assert!(st["note"].as_str().unwrap().contains("Wi-Fi"));
    }

    #[test]
    fn embedded_h5_assets_reuse_desktop_logic() {
        assert!(H5_HTML.contains("viewport") && H5_HTML.contains("h5.js"));
        assert!(H5_JS.contains("fetch(\"api/\" + path") && H5_JS.contains("\"tryon\"") && H5_JS.contains("import?name=") && H5_JS.contains("model/generate") && H5_JS.contains("\"state\""));
        assert!(H5_JS.contains("./wardrobe.js") && WARDROBE_JS.contains("tryonSelectionIds") && WARDROBE_JS.contains("autoMatchOutfit"));
        assert!(H5_CSS.contains("@media"));
        // H5 图标统一线条 SVG，不用 emoji / 符号字形（iOS 会把 ☺ 之类渲染成表情包）
        assert!(H5_HTML.contains("<svg") && H5_HTML.contains("nav-ico"), "H5 底部导航应使用 SVG 图标");
        let emoji_like = |c: char| matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x263A | 0x25A6 | 0x25CE);
        assert!(!H5_HTML.chars().any(emoji_like) && !H5_JS.chars().any(emoji_like), "H5 不应包含 emoji / 符号字形图标");
        assert!(H5_JS.contains("ICON_PATHS") && H5_JS.contains("const ico ="), "H5 图标应走统一 SVG 图标函数");
        assert!(H5_HTML.contains("homeScreen") && H5_JS.contains("chooseMode(\"home\")"), "H5 默认进入选择页（妆造 / 换装）");
        assert!(H5_JS.contains("makeupSvg") && H5_JS.contains("renderMakeupPane") && H5_JS.contains("\"makeup/state\"") && H5_JS.contains("makeup/archive"), "H5 应内置懒人化妆（妆造）页面逻辑");
        assert!(H5_JS.contains("./makeup-brush.js") && MAKEUP_BRUSH_JS.contains("renderMakeupCanvas") && MAKEUP_BRUSH_JS.contains("brushPresetFor"), "H5 应复用桌面画笔上妆逻辑（makeup-brush.js）");
        assert!(H5_JS.contains("mu-canvas") && H5_JS.contains("makeup/save_painting") && H5_JS.contains("makeup/painting"), "H5 懒人化妆应为上半身画布画笔实时上妆 + 保存手绘妆造");
    }

    #[test]
    fn h5_http_server_round_trip() {
        let root = tmp_root("http");
        let cfg: CfgGetter = Arc::new(|| None);
        let rt = spawn_server(H5Options { root: root.clone(), cfg, port: Some(0), token: Some("testtoken123".into()) }).unwrap();
        let base = format!("http://127.0.0.1:{}/t/testtoken123/", rt.port);
        let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();

        // 没有口令 / 错口令 → 403
        let r = client.get(format!("http://127.0.0.1:{}/", rt.port)).send().unwrap();
        assert_eq!(r.status().as_u16(), 403);
        let r = client.get(format!("http://127.0.0.1:{}/t/wrongtoken/x", rt.port)).send().unwrap();
        assert_eq!(r.status().as_u16(), 403);
        // 口令路径不带尾斜杠 → 302 补斜杠（不自动跟随重定向，才能看到 302 本身）
        let raw = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let r = raw.get(format!("http://127.0.0.1:{}/t/testtoken123", rt.port)).send().unwrap();
        assert_eq!(r.status().as_u16(), 302);
        assert_eq!(r.headers().get("location").and_then(|v| v.to_str().ok()), Some("/t/testtoken123/"));
        // 静态页面 + 复用桌面逻辑
        let html = client.get(format!("{}", base)).send().unwrap().text().unwrap();
        assert!(html.contains("懒人电子衣柜") && html.contains("h5.js"), "H5 首页应可访问");
        assert!(html.contains("homeScreen") && html.contains("data-home=\"makeup\"") && html.contains("data-home=\"wardrobe\""), "H5 首页默认进入选择页（妆造 / 换装）");
        assert!(html.contains("makeupApp") && html.contains("makeupPane"), "H5 应内置懒人化妆页面容器");
        let wjs = client.get(format!("{}wardrobe.js", base)).send().unwrap().text().unwrap();
        assert!(wjs.contains("autoMatchOutfit"), "H5 应复用桌面纯逻辑 wardrobe.js");
        let mjs = client.get(format!("{}makeup-art.js", base)).send().unwrap().text().unwrap();
        assert!(mjs.contains("makeupSvg") && mjs.contains("lipstick"), "H5 应可加载化妆品 SVG 插画模块");
        let mbs = client.get(format!("{}makeup-brush.js", base)).send().unwrap().text().unwrap();
        assert!(mbs.contains("renderMakeupCanvas") && mbs.contains("brushPresetFor"), "H5 应可加载画笔上妆逻辑模块");

        // ---- 懒人化妆接口：状态 / 一键换色 / 选品 / 生成（无生图通道给人话错）/ 归档（无妆造给人话错） ----
        let mst: Value = client.get(format!("{}api/makeup/state", base)).send().unwrap().json().unwrap();
        assert_eq!(mst["ok"], true, "{:?}", mst);
        assert!(mst["items"].as_array().unwrap().len() >= 35, "系统默认化妆品应覆盖常见品类");
        assert_eq!(mst["categories"].as_array().unwrap().len(), 7);
        assert_eq!(mst["imageGen"]["available"], false);
        let mc: Value = client
            .post(format!("{}api/makeup/color", base))
            .json(&json!({"id": "mk-lipstick", "colorHex": "#ff3366"}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(mc["ok"], true, "{:?}", mc);
        assert!(mc["items"].as_array().unwrap().iter().any(|x| x["id"] == "mk-lipstick" && x["colorHex"] == "#ff3366"));
        let ms: Value = client
            .post(format!("{}api/makeup/select", base))
            .json(&json!({"ids": ["mk-lipstick", "mk-foundation"]}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(ms["selectedIds"], json!(["mk-lipstick", "mk-foundation"]));
        let mg: Value = client.post(format!("{}api/makeup/generate", base)).json(&json!({})).send().unwrap().json().unwrap();
        assert_eq!(mg["ok"], false);
        assert!(mg["error"].as_str().unwrap().contains("图像生成") || mg["error"].as_str().unwrap().contains("生图"), "{:?}", mg);
        let ma: Value = client.post(format!("{}api/makeup/archive", base)).json(&json!({})).send().unwrap().json().unwrap();
        assert_eq!(ma["ok"], false);
        assert!(ma["error"].as_str().unwrap().contains("还没有可归档的妆造"), "{:?}", ma);
        let ml = client.get(format!("{}api/makeup/look/mk-none.png", base)).send().unwrap();
        assert_eq!(ml.status().as_u16(), 404);
        // 画笔笔画保存 + 手绘妆造保存（底图 + 笔画合成 PNG）
        let mp: Value = client
            .post(format!("{}api/makeup/painting", base))
            .json(&json!({"baseKey": "model:demo-r1", "strokes": [{"itemId": "mk-lipstick", "color": "#d24a5d", "blend": "multiply", "size": 0.028, "opacity": 0.68, "soft": 0.3, "points": [[0.4, 0.11], [0.42, 0.12]]}]}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(mp["ok"], true, "{:?}", mp);
        assert_eq!(mp["painting"]["baseKey"], "model:demo-r1");
        assert_eq!(mp["painting"]["strokes"].as_array().unwrap().len(), 1);
        let tiny = tiny_png(48, 72);
        let data_url = format!(
            "data:image/png;base64,{}",
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &tiny)
        );
        let msp: Value = client
            .post(format!("{}api/makeup/save_painting", base))
            .json(&json!({"dataUrl": data_url, "title": "手绘妆造 · 口红", "itemIds": ["mk-lipstick"], "archive": false}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(msp["ok"], true, "{:?}", msp);
        let look_id = msp["look"]["id"].as_str().unwrap().to_string();
        assert!(look_id.starts_with("mk-"));
        let mpng = client.get(format!("{}api/makeup/look/{}.png", base, look_id)).send().unwrap();
        assert_eq!(mpng.status().as_u16(), 200);
        assert_eq!(&mpng.bytes().unwrap()[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        let mst2: Value = client.get(format!("{}api/makeup/state", base)).send().unwrap().json().unwrap();
        assert_eq!(mst2["current"]["id"], look_id.as_str());
        assert_eq!(mst2["painting"]["baseKey"], "", "保存手绘妆造后清空笔画");
        // 初始状态：系统默认 117 件内置衣物（缩略图不进状态，按需走 /api/thumb）+ 0 件用户衣物
        let st: Value = client.get(format!("{}api/state", base)).send().unwrap().json().unwrap();
        let init_items = st["items"].as_array().unwrap();
        let def_items: Vec<&Value> = init_items.iter().filter(|x| x["origin"] == "default").collect();
        assert_eq!(def_items.len(), 117);
        assert_eq!(init_items.iter().filter(|x| x["origin"] != "default").count(), 0);
        assert_eq!(def_items[0]["preview"], "", "系统默认衣物缩略图不塞进状态");
        assert!(def_items[0]["season"].as_str().unwrap().len() >= 2, "系统默认衣物应带季节分组");
        let def_id = def_items[0]["id"].as_str().unwrap().to_string();
        let def_thumb = client.get(format!("{}api/thumb/{}", base, def_id)).send().unwrap();
        assert_eq!(def_thumb.status().as_u16(), 200);
        assert!(def_thumb.bytes().unwrap().len() > 100, "系统默认缩略图应可读取");
        let def_img = client.get(format!("{}api/item-image/{}", base, def_id)).send().unwrap();
        assert_eq!(def_img.status().as_u16(), 200);
        assert!(def_img.bytes().unwrap().len() > 100, "系统默认单品大图应可读取");
        // 古风套装（汉服朝代套装库）：state 带 17 套 · 6 朝代；封面走 api/hanfu/<rel> 白名单；整套试穿缺配置给人话错误
        let hf = &st["hanfu"];
        assert_eq!(hf["sets"].as_array().unwrap().len(), 17, "古风套装应为 17 套");
        assert_eq!(hf["dynasties"].as_array().unwrap().len(), 6, "古风套装应有 6 个朝代分组");
        assert_eq!(hf["sets"][0]["id"], "han1");
        assert!(hf["sets"][0]["parts"].as_array().unwrap().len() >= 2, "套装应带配套件（发型 / 头饰 / 鞋）");
        let hcover = client.get(format!("{}api/hanfu/covers/han1.jpg", base)).send().unwrap();
        assert_eq!(hcover.status().as_u16(), 200);
        assert!(hcover.bytes().unwrap().starts_with(&[0xFF, 0xD8]), "古风套装封面应返回 JPEG");
        let hbad = client.get(format!("{}api/hanfu/../Cargo.toml", base)).send().unwrap();
        assert_eq!(hbad.status().as_u16(), 404, "非白名单素材应 404");
        let htry: Value = client.post(format!("{}api/hanfu/tryon", base)).json(&json!({"id": "han1"})).send().unwrap().json().unwrap();
        assert_eq!(htry["ok"], false, "无生图通道时应返回可读错误：{:?}", htry);
        assert!(!htry["error"].as_str().unwrap_or("").is_empty());
        let htry2: Value = client.post(format!("{}api/hanfu/tryon", base)).json(&json!({"id": "nope"})).send().unwrap().json().unwrap();
        assert_eq!(htry2["ok"], false);
        assert!(htry2["error"].as_str().unwrap_or("").contains("找不到古风套装"), "{:?}", htry2);
        // 系统默认衣物可调主色（写本机覆盖），但不能改分类 / 移出
        let cset: Value = client
            .post(format!("{}api/item/color", base))
            .json(&json!({"id": def_id, "colorHex": "#123456"}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(cset["ok"], true, "{:?}", cset);
        assert_eq!(cset["item"]["colorHex"], "#123456");
        assert_eq!(cset["recolored"], true, "选颜色后应立即改色图片");
        let def_thumb2 = client.get(format!("{}api/thumb/{}", base, def_id)).send().unwrap();
        assert_eq!(def_thumb2.status().as_u16(), 200);
        let def_thumb2_bytes = def_thumb2.bytes().unwrap();
        assert!(def_thumb2_bytes.starts_with(&[0x89, b'P', b'N', b'G']), "改色后缩略图应换成重绘的 PNG");
        let def_img2 = client.get(format!("{}api/item-image/{}", base, def_id)).send().unwrap();
        assert!(def_img2.bytes().unwrap().starts_with(&[0x89, b'P', b'N', b'G']), "改色后大图应换成重绘的 PNG");
        let st: Value = client.get(format!("{}api/state", base)).send().unwrap().json().unwrap();
        assert!(st["items"].as_array().unwrap().iter().any(|x| x["id"] == def_id.as_str() && x["colorHex"] == "#123456"));
        let bad_def: Value = client
            .post(format!("{}api/item/update", base))
            .json(&json!({"id": def_id, "patch": {"category": "pants"}}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(bad_def["ok"], false);
        assert!(bad_def["error"].as_str().unwrap().contains("系统默认"), "{:?}", bad_def);
        let bad_rm: Value = client.post(format!("{}api/item/remove", base)).json(&json!({"id": def_id})).send().unwrap().json().unwrap();
        assert_eq!(bad_rm["ok"], false);
        assert_eq!(st["imageGen"]["available"], false);
        assert_eq!(st["model"]["exists"], false);
        // 没模特 / 没生图通道时试穿、生成模特都给人话错误（不崩）
        let t: Value = client
            .post(format!("{}api/tryon", base))
            .json(&json!({"itemIds": ["w-1"]}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(t["ok"], false);
        assert!(t["error"].as_str().unwrap().contains("生图通道"), "{:?}", t);
        let g: Value = client.post(format!("{}api/model/generate", base)).json(&json!({"variant": "female"})).send().unwrap().json().unwrap();
        assert_eq!(g["ok"], false);
        assert!(g["error"].as_str().unwrap().contains("生图通道"), "{:?}", g);
        let m = client.get(format!("{}api/model", base)).send().unwrap();
        assert_eq!(m.status().as_u16(), 404);

        // 上传照片（原文 POST）→ 本地兜底拆解归档
        let png = tiny_png(200, 260);
        let up: Value = client
            .post(format!("{}api/import?name=%E8%A1%A3%E6%9C%8D.png", base))
            .body(png.clone())
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(up["ok"], true, "{:?}", up);
        assert_eq!(up["addedCount"], 1);
        let st: Value = client.get(format!("{}api/state", base)).send().unwrap().json().unwrap();
        let items = st["items"].as_array().unwrap();
        let user_items: Vec<&Value> = items.iter().filter(|x| x["origin"] != "default").collect();
        assert_eq!(user_items.len(), 1);
        let id = user_items[0]["id"].as_str().unwrap().to_string();
        assert!(user_items[0]["preview"].as_str().unwrap().starts_with("data:image/png;base64,"), "状态里应带缩略图预览");
        assert!(root.join("sources").read_dir().unwrap().next().is_some(), "原图副本应进 sources/");
        assert!(root.join(".h5-upload").read_dir().map(|mut d| d.next().is_none()).unwrap_or(true), "上传临时文件用完即删");

        // 改分类 / 收藏 → 移出衣柜（只移应用产物到 trash，sources 保留）
        let upd: Value = client
            .post(format!("{}api/item/update", base))
            .json(&json!({"id": id, "patch": {"category": "pants", "favorite": true}}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(upd["ok"], true, "{:?}", upd);
        assert_eq!(upd["item"]["category"], "pants");
        assert_eq!(upd["item"]["favorite"], true);
        assert!(upd["item"].get("preview").is_none(), "更新回执不必带缩略图");
        let st: Value = client.get(format!("{}api/state", base)).send().unwrap().json().unwrap();
        assert!(st["items"].as_array().unwrap().iter().any(|x| x["id"] == id.as_str() && x["category"] == "pants"));

        // 偏好 / 反馈
        let prof: Value = client
            .post(format!("{}api/profile", base))
            .json(&json!({"profile": {"city": "广州", "body": "小个子", "avoidColors": "橙色、荧光绿", "styles": "甜美、通勤"}}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(prof["ok"], true, "{:?}", prof);
        assert_eq!(prof["profile"]["avoidColors"], json!(["橙色", "荧光绿"]));
        assert!(prof.get("items").is_none(), "偏好回执不必带全部单品");
        let fb: Value = client
            .post(format!("{}api/outfit", base))
            .json(&json!({"outfit": {"title": "测试搭配", "reason": "手机反馈", "itemIds": [id]}, "kind": "like"}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(fb["ok"], true, "{:?}", fb);

        // 未知接口 / 非法扩展名
        let nf = client.get(format!("{}api/nope", base)).send().unwrap();
        assert_eq!(nf.status().as_u16(), 404);
        let bad: Value = client.post(format!("{}api/import?name=a.txt", base)).body(b"x".to_vec()).send().unwrap().json().unwrap();
        assert_eq!(bad["ok"], false);
        assert!(bad["error"].as_str().unwrap().contains("jpg"), "{:?}", bad);

        let rm: Value = client.post(format!("{}api/item/remove", base)).json(&json!({"id": id})).send().unwrap().json().unwrap();
        assert_eq!(rm["ok"], true, "{:?}", rm);
        let st: Value = client.get(format!("{}api/state", base)).send().unwrap().json().unwrap();
        assert_eq!(st["items"].as_array().unwrap().iter().filter(|x| x["origin"] != "default").count(), 0);
        assert_eq!(st["items"].as_array().unwrap().iter().filter(|x| x["origin"] == "default").count(), 117);
        assert!(root.join("sources").read_dir().unwrap().next().is_some(), "移出衣柜后原图副本仍保留在 sources/");

        // ---- 我的喜欢（HTTP 层）：写入一条试穿成片记录 → 喜欢 → 置顶 → 取消收藏 ----
        fs::create_dir_all(root.join("tryon")).unwrap();
        fs::write(root.join("tryon/r1-t1.png"), tiny_png(200, 300)).unwrap();
        let mut meta: Value = serde_json::from_str(&fs::read_to_string(root.join("wardrobe.json")).unwrap()).unwrap_or_else(|_| json!({}));
        if !meta.is_object() {
            meta = json!({});
        }
        meta["tryons"] = json!([{"key": "r1-t1", "itemIds": [id.clone()], "file": "tryon/r1-t1.png", "title": "测试搭配", "createdAt": "2026-12-29 22:00:00"}]);
        fs::write(root.join("wardrobe.json"), serde_json::to_string_pretty(&meta).unwrap()).unwrap();
        let fav_add: Value = client
            .post(format!("{}api/favorite/add", base))
            .json(&json!({"key": "r1-t1"}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(fav_add["ok"], true, "{:?}", fav_add);
        assert_eq!(fav_add["favorites"].as_array().unwrap().len(), 1);
        assert!(root.join("favorites/r1-t1.png").is_file(), "喜欢的成片应复制到 favorites/ 持久保存");
        let fav_img = client.get(format!("{}api/favorite/r1-t1.png", base)).send().unwrap();
        assert_eq!(fav_img.status().as_u16(), 200);
        let fav_pin: Value = client
            .post(format!("{}api/favorite/pin", base))
            .json(&json!({"key": "r1-t1", "pinned": true}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(fav_pin["ok"], true, "{:?}", fav_pin);
        assert_eq!(fav_pin["favorites"][0]["pinned"], true);
        let st: Value = client.get(format!("{}api/state", base)).send().unwrap().json().unwrap();
        assert_eq!(st["favorites"][0]["key"], "r1-t1");
        assert_eq!(st["favorites"][0]["pinned"], true);
        let fav_rm: Value = client
            .post(format!("{}api/favorite/remove", base))
            .json(&json!({"key": "r1-t1"}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(fav_rm["ok"], true, "{:?}", fav_rm);
        assert_eq!(fav_rm["favorites"].as_array().unwrap().len(), 0);
        assert!(!root.join("favorites/r1-t1.png").exists());
        assert!(root.join("trash/favorites/r1-t1.png").is_file(), "取消收藏应把应用生成的收藏图移到 trash/ 保留");

        // ---- 上传自己的照片当模特 → 删除模特（照片移 trash/model/ 保留） ----
        let up_model: Value = client
            .post(format!("{}api/model/upload?name=me.png", base))
            .body(tiny_png(320, 420))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(up_model["ok"], true, "{:?}", up_model);
        assert_eq!(up_model["model"]["kind"], "uploaded");
        assert!(up_model.get("dataUrl").is_none(), "上传回执不带 dataUrl");
        let up_model_id = up_model["model"]["id"].as_str().unwrap().to_string();
        let rm_model: Value = client
            .post(format!("{}api/model/remove", base))
            .json(&json!({"id": up_model_id}))
            .send()
            .unwrap()
            .json()
            .unwrap();
        assert_eq!(rm_model["ok"], true, "{:?}", rm_model);
        assert_eq!(rm_model["model"]["exists"], false, "删掉最后一个模特后当前模特为空");

        rt.stop();
        // 停掉后端口不再接受连接
        std::thread::sleep(Duration::from_millis(120));
        assert!(client.get(format!("{}", base)).send().is_err(), "停止后服务应关闭");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "live：在真实衣柜上起手机 H5 服务约 120 秒（手动运行 cargo test --lib wardrobe_h5::tests::live_h5_server -- --ignored --nocapture，供真机 / 浏览器实测）"]
    fn live_h5_server() {
        let root = PathBuf::from(crate::wardrobe::default_work_root());
        let cfg_path = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|h| h.join("Library/Application Support/com.forge.workbench/forge-config.json"));
        let cfg: crate::config::Config = cfg_path
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let c2 = cfg.clone();
        let getter: CfgGetter = Arc::new(move || Some(c2.clone()));
        let rt = spawn_server(H5Options { root, cfg: getter, port: Some(18799), token: Some("livetest".into()) }).unwrap();
        let url = format!("http://127.0.0.1:{}/t/livetest/", rt.port);
        eprintln!("H5_URL={}", url);
        let _ = fs::write(std::env::temp_dir().join("forge_h5_live_url.txt"), &url);
        let stop_flag = std::env::temp_dir().join("forge_h5_live_stop");
        let _ = fs::remove_file(&stop_flag);
        for _ in 0..1200 {
            if stop_flag.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        rt.stop();
        let _ = fs::remove_file(&stop_flag);
        eprintln!("H5 stopped");
    }
}
