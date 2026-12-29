//! 工具库 · 懒人电子衣柜 · 手机外网访问（内网穿透）：
//! 在 Forge 内一键开启 / 关闭本机内网穿透进程，把手机 H5 服务（`wardrobe_h5`，127.0.0.1:<port>）
//! 映射到公网地址，供手机在 4G / 5G / 其它 Wi-Fi 下访问（AI 仍在本机跑，Key 不出本机）。
//!
//! 支持常见的穿透工具（命令模板可用 `{port}` / `{token}` 占位；手机访问弹窗固定用 cpolar，其余为旧配置 / 测试兼容）：
//! - cloudflared：Cloudflare Quick Tunnel（免账号）`cloudflared tunnel --url http://127.0.0.1:{port} --no-autoupdate`
//! - natapp：NATAPP 内网穿透 `natapp -authtoken={token}`
//! - cpolar：cpolar `cpolar http {port} -authtoken={token} -log=stdout`
//! - custom：自定义命令（frp / 花生壳 / ssh 反向隧道等任意已安装工具）
//! Forge 负责：启动 / 停止子进程、从输出里识别公网地址（也兼容配置里的手动公网地址兜底）、
//! 拼上 H5 的随机口令路径 `/t/<token>/`、把公网地址显示在手机访问弹窗 / 页面地址条上。
//! 令牌只存本机 forge-config.json（0600），状态 / 日志尾部都做脱敏，不回传令牌原文。

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 启动后最多等多少秒从穿透工具输出里识别公网地址。
pub const DEFAULT_WAIT: Duration = Duration::from_secs(18);
/// cpolar 首次启动会先等守护进程 / 子进程就绪（非终端下约 20~40 秒），给更长的等待时间。
pub const CPOLAR_WAIT: Duration = Duration::from_secs(75);

pub const PROVIDER_LABELS: &[(&str, &str)] = &[
    ("cloudflared", "Cloudflare Tunnel（免账号）"),
    ("natapp", "NATAPP（需 authtoken）"),
    ("cpolar", "cpolar（需 authtoken）"),
    ("custom", "自定义穿透命令"),
];

#[derive(Clone, Debug, Default)]
pub struct TunnelSettings {
    pub provider: String,
    pub token: String,
    pub command: String,
    pub public_url: String,
}

impl TunnelSettings {
    pub fn from_config(cfg: Option<&crate::config::Config>) -> Self {
        let Some(c) = cfg else {
            return Self::default();
        };
        TunnelSettings {
            provider: c.wardrobe_tunnel_provider.clone().unwrap_or_default(),
            token: c.wardrobe_tunnel_token.clone().unwrap_or_default(),
            command: c.wardrobe_tunnel_command.clone().unwrap_or_default(),
            public_url: c.wardrobe_tunnel_public_url.clone().unwrap_or_default(),
        }
    }
}

pub fn normalize_provider(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cloudflared" | "cloudflare" | "cf" => "cloudflared",
        "natapp" => "natapp",
        "cpolar" => "cpolar",
        "custom" | "frp" | "frpc" => "custom",
        _ => "",
    }
}

pub fn provider_label(id: &str) -> &'static str {
    PROVIDER_LABELS
        .iter()
        .find(|(k, _)| *k == normalize_provider(id))
        .map(|(_, l)| *l)
        .unwrap_or("")
}

pub fn default_command(provider: &str) -> &'static str {
    match normalize_provider(provider) {
        "cloudflared" => "cloudflared tunnel --url http://127.0.0.1:{port} --no-autoupdate",
        "natapp" => "natapp -authtoken={token}",
        "cpolar" => "cpolar http {port} -authtoken={token} -log=stdout",
        _ => "",
    }
}

pub fn effective_command(settings: &TunnelSettings) -> String {
    let c = settings.command.trim();
    if c.is_empty() {
        default_command(&settings.provider).to_string()
    } else {
        c.to_string()
    }
}

/// 把命令模板里的 `{port}` / `{token}` 换成实际值；需要令牌但没填时给出说人话的错误。
pub fn render_command(template: &str, port: u16, token: &str) -> Result<String, String> {
    let t = template.trim();
    if t.is_empty() {
        return Err("还没有填写穿透命令：请选择内网穿透服务，或填写自定义穿透命令（可用 {port} 代表本机端口）。".to_string());
    }
    if t.contains("{token}") && token.trim().is_empty() {
        return Err("这个穿透服务需要令牌（authtoken）：请先填写并保存令牌，再开启外网访问。".to_string());
    }
    Ok(t.replace("{port}", &port.to_string()).replace("{token}", token.trim()))
}

/// 日志 / 状态里把令牌原文打码。
pub fn redact(text: &str, token: &str) -> String {
    let t = token.trim();
    if t.len() >= 4 {
        text.replace(t, "***")
    } else {
        text.to_string()
    }
}

fn url_host(raw: &str) -> Option<&str> {
    let rest = raw.strip_prefix("https://").or_else(|| raw.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let host = if hostport.starts_with('[') {
        hostport.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    if host.is_empty() || host.contains('\\') || host.contains('"') || host.contains('\'') {
        None
    } else {
        Some(host)
    }
}

fn is_private_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h == "localhost" || h == "0.0.0.0" || h == "::1" || h.ends_with(".local") || h.ends_with(".lan") {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::Ipv4Addr>() {
        return ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified();
    }
    if let Ok(ip) = h.parse::<std::net::Ipv6Addr>() {
        return ip.is_loopback() || ip.is_unspecified();
    }
    false
}

fn is_noise_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    matches!(
        h.as_str(),
        "cpolar.com" | "www.cpolar.com" | "natapp.cn" | "www.natapp.cn" | "cloudflare.com" | "www.cloudflare.com" | "github.com" | "developers.cloudflare.com"
    ) || h.ends_with(".cpolar.com")
        || h.ends_with(".natapp.cn")
        || h.ends_with(".cloudflare.com")
        || h.starts_with("cpolard.")
}

/// 从一行穿透工具输出里识别公网地址（跳过 localhost / 内网 IP / 官网噪声域名）。
/// cpolar / ngrok 的 JSON 调试日志会用 `\"` 转义引号、用 `\/` 转义斜杠（如 `\"Url\":\"http://xxx.cpolar.top\"`），
/// 必须先还原 `\/` 并把反斜杠当分隔符，否则会把 `\"` 里的反斜杠吃进地址（曾生成 `http://xxx.cpolar.top\/t/...`）。
/// 同一行里同时有 http 与 https 时优先 https。
pub fn extract_public_url(line: &str) -> Option<String> {
    let normalized = line.replace("\\/", "/");
    let mut candidates: Vec<(String, String)> = Vec::new();
    let mut rest = normalized.as_str();
    while !rest.is_empty() {
        let Some(pos) = ["http://", "https://"].iter().filter_map(|p| rest.find(p)).min() else {
            break;
        };
        let tail = &rest[pos..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | ')' | ']' | '}' | '|' | ',' | ';' | '\\'))
            .unwrap_or(tail.len());
        let raw = tail[..end].trim_end_matches(|c: char| matches!(c, '.' | ':' | '!' | '?' | '\\' | '"' | '\''));
        if let Some(host) = url_host(raw) {
            if !is_private_host(host) && !is_noise_host(host) {
                candidates.push((host.to_ascii_lowercase(), raw.to_string()));
            }
        }
        // 跳过这个 scheme 继续找同一行里的其它 URL（natapp 会同时打印公网与本地两个地址）
        let step = pos + 7;
        if step >= rest.len() {
            break;
        }
        rest = &rest[step..];
    }
    let known = |h: &str| {
        h.contains("trycloudflare.com")
            || h.contains("cpolar.")
            || h.contains("natapp")
            || h.contains("ngrok")
            || h.contains("loca.lt")
            || h.contains("pinggy")
            || h.contains("localhost.run")
            || h.contains("serveo")
    };
    let is_https = |c: &(String, String)| c.1.starts_with("https://");
    candidates
        .iter()
        .find(|c| is_https(c) && known(&c.0))
        .or_else(|| candidates.iter().find(|c| known(&c.0)))
        .or_else(|| candidates.iter().find(|c| is_https(c)))
        .or_else(|| candidates.first())
        .map(|(_, u)| u.clone())
}

/// 从 cpolar 本机查看接口 `GET http://127.0.0.1:4040/api/tunnels` 的 JSON 里取公网地址（跳过本机 / 官网噪声；优先 https）。
pub fn public_url_from_tunnels_json(v: &Value) -> Option<String> {
    let arr = v.get("tunnels")?.as_array()?;
    let mut http_fallback: Option<String> = None;
    for t in arr {
        for key in ["public_url", "publicUrl"] {
            if let Some(raw) = t.get(key).and_then(Value::as_str) {
                let raw = raw.trim().replace("\\/", "/");
                let raw = raw.trim_end_matches(|c: char| c == '/' || c == '\\');
                if let Some(host) = url_host(raw) {
                    if !is_private_host(host) && !is_noise_host(host) {
                        if raw.starts_with("https://") {
                            return Some(raw.to_string());
                        }
                        if http_fallback.is_none() {
                            http_fallback = Some(raw.to_string());
                        }
                    }
                }
            }
        }
    }
    http_fallback
}

/// cpolar 客户端会在本机 127.0.0.1:4040 暴露查看接口；stdout 日志里暂时拿不到地址时用它兜底。
fn probe_cpolar_local_api() -> Option<String> {
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(600))
        .build()
        .ok()?;
    let resp = client.get("http://127.0.0.1:4040/api/tunnels").send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: Value = resp.json().ok()?;
    public_url_from_tunnels_json(&v)
}

/// 拼出最终对外的手机访问地址：公网地址 + H5 的随机口令路径 `/t/<token>/`（已经带过就不重复拼）。
pub fn build_public_url(base: &str, h5_token: &str) -> Result<String, String> {
    // 防御性清理：转义斜杠 `\/` 还原、去掉尾部反斜杠（旧 cpolar 日志里 `\"` 可能把 `\` 带进地址）
    let cleaned = base.trim().replace("\\/", "/");
    let b = cleaned.trim_end_matches(|c: char| c == '/' || c == '\\' || c.is_whitespace());
    if b.contains('\\') || b.chars().any(|c| c.is_whitespace()) {
        return Err(format!("公网地址「{}」里有多余的转义 / 空白字符：请重新点「获取外网地址」获取干净的地址。", base.trim()));
    }
    if b.is_empty() {
        return Err("公网地址为空：请确认穿透工具已输出公网地址（可在手机访问弹窗里重新点「获取外网地址」重试）。".to_string());
    }
    if !(b.starts_with("http://") || b.starts_with("https://")) {
        return Err(format!("公网地址「{}」格式不对：需要以 http:// 或 https:// 开头（例如 https://demo.natappfree.cc）。", base.trim()));
    }
    let t = h5_token.trim();
    if t.is_empty() {
        return Err("手机访问还没有口令：请先开启手机访问（局域网 H5 服务）。".to_string());
    }
    let with_t = format!("{}/t/{}", b, t);
    if b.ends_with(&format!("/t/{}", t)) {
        return Ok(format!("{}/", b));
    }
    Ok(format!("{}/", with_t))
}

// ---------------------------------------------------------------------------
// 运行时
// ---------------------------------------------------------------------------

struct Running {
    provider: String,
    public_base: String,
    public_url: String,
    child: Child,
    pid: u32,
    log: Arc<Mutex<String>>,
    command_display: String,
    h5_port: u16,
    started_at: String,
}

fn slot() -> &'static Mutex<Option<Running>> {
    static SLOT: OnceLock<Mutex<Option<Running>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn h5_ctx() -> (bool, u16, String) {
    let h5 = crate::wardrobe_h5::status_now();
    let running = h5.get("running").and_then(|v| v.as_bool()).unwrap_or(false);
    let port = h5.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
    let token = h5.get("token").and_then(|v| v.as_str()).unwrap_or("").to_string();
    (running, port, token)
}

fn tail_of(log: &Arc<Mutex<String>>) -> String {
    let s = log.lock().map(|g| g.clone()).unwrap_or_default();
    let trimmed = s.trim();
    if trimmed.chars().count() <= 900 {
        trimmed.to_string()
    } else {
        format!("…{}", trimmed.chars().rev().take(900).collect::<String>().chars().rev().collect::<String>())
    }
}

fn push_log(log: &Arc<Mutex<String>>, line: &str, token: &str) {
    let clean = redact(line, token);
    if let Ok(mut g) = log.lock() {
        if !g.is_empty() {
            g.push('\n');
        }
        g.push_str(&clean);
        let n = g.chars().count();
        if n > 8000 {
            let tail: String = g.chars().skip(n - 8000).collect();
            *g = tail;
        }
    }
}

fn spawn_reader<R: Read + Send + 'static>(reader: R, log: Arc<Mutex<String>>, tx: mpsc::Sender<String>, token: String) {
    let _ = std::thread::Builder::new().name("wardrobe-tunnel-log".into()).spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            push_log(&log, &line, &token);
            if let Some(url) = extract_public_url(&line) {
                let _ = tx.send(url);
            }
        }
    });
}

fn child_path_env() -> String {
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut parts: Vec<String> = Vec::new();
    #[cfg(not(windows))]
    {
        parts.push("/opt/homebrew/bin".to_string());
        parts.push("/usr/local/bin".to_string());
        // 系统目录始终在，避免其它测试 / 调用临时改写了进程 PATH 导致 /bin/sh 找不到 sleep 等基础命令
        for sys in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
            parts.push(sys.to_string());
        }
        if let Ok(home) = std::env::var("HOME") {
            parts.push(format!("{}/.local/bin", home));
        }
    }
    if let Ok(p) = std::env::var("PATH") {
        parts.push(p);
    }
    parts.join(sep)
}

fn build_shell_command(rendered: &str) -> Command {
    #[cfg(windows)]
    {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(rendered);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(rendered);
        c
    }
}

fn stop_child(child: &mut Child, pid: u32) {
    #[cfg(unix)]
    {
        // 启动时 process_group(0)：杀整个进程组，连带穿透工具的孙进程一起收掉
        let _ = Command::new("/bin/kill")
            .arg("-TERM")
            .arg(format!("-{}", pid))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        for _ in 0..12 {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        let _ = Command::new("/bin/kill")
            .arg("-KILL")
            .arg(format!("-{}", pid))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = child.kill();
        let _ = child.wait();
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// 当前外网访问状态（不含令牌原文；日志尾部已脱敏）。
pub fn status_now(settings: &TunnelSettings) -> Value {
    let (h5_running, port, token) = h5_ctx();
    status_for(settings, h5_running, port, &token)
}

fn status_for(settings: &TunnelSettings, h5_running: bool, h5_port: u16, _h5_token: &str) -> Value {
    let mut exited: Option<(String, String)> = None;
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut rt) = guard.take() {
        let exited_now = match rt.child.try_wait() {
            Ok(Some(st)) => Some(st.to_string()),
            Ok(None) => None,
            Err(e) => Some(format!("状态异常：{}", e)),
        };
        if let Some(st) = exited_now {
            exited = Some((format!("外网穿透进程已退出（{}）。", st), tail_of(&rt.log)));
        } else {
            *guard = Some(rt);
        }
    }
    let provider = normalize_provider(&settings.provider);
    let cmd = effective_command(settings);
    let mut v = json!({
        "ok": true,
        "running": false,
        "provider": provider,
        "providerLabel": provider_label(provider),
        "configured": !provider.is_empty() && !cmd.trim().is_empty(),
        "tokenConfigured": !settings.token.trim().is_empty(),
        "command": redact(&cmd, &settings.token),
        "publicBaseInput": settings.public_url.trim(),
        "h5Running": h5_running,
        "h5Port": h5_port,
        "publicBase": "",
        "publicUrl": "",
        "error": "",
        "logTail": "",
    });
    if let Some(rt) = guard.as_ref() {
        v["running"] = json!(true);
        v["provider"] = json!(rt.provider);
        v["providerLabel"] = json!(provider_label(&rt.provider));
        v["configured"] = json!(true);
        v["command"] = json!(rt.command_display);
        v["publicBase"] = json!(rt.public_base);
        v["publicUrl"] = json!(rt.public_url);
        v["h5Running"] = json!(true);
        v["h5Port"] = json!(rt.h5_port);
        v["startedAt"] = json!(rt.started_at);
        v["logTail"] = json!(tail_of(&rt.log));
    } else if let Some((err, tail)) = exited {
        v["error"] = json!(err);
        v["logTail"] = json!(tail);
    }
    v
}

fn start_with(settings: &TunnelSettings, h5_port: u16, h5_token: &str, wait: Duration) -> Result<Value, String> {
    let provider = normalize_provider(&settings.provider);
    if provider.is_empty() {
        return Err("还没有配置内网穿透服务：请在「手机访问」弹窗里填写 cpolar authtoken，再点「获取外网地址」。".to_string());
    }
    let template = effective_command(settings);
    if template.trim().is_empty() {
        return Err("还没有填写穿透命令：请选择内网穿透服务（cpolar / natapp / cloudflared）或填写自定义穿透命令（可用 {port} 代表本机端口）。".to_string());
    }
    if h5_port == 0 || h5_token.trim().is_empty() {
        return Err("请先开启手机访问（局域网 H5 服务），再开启外网访问。".to_string());
    }
    let rendered = render_command(&template, h5_port, &settings.token)?;
    let command_display = redact(&rendered, &settings.token);
    let h5_token_owned = h5_token.trim().to_string();

    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_some() {
        drop(guard);
        return Ok(status_for(settings, true, h5_port, &h5_token_owned));
    }

    let mut cmd = build_shell_command(&rendered);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PATH", child_path_env());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| {
        format!(
            "启动内网穿透失败：{}；请确认已安装穿透工具（手机访问弹窗默认用 cpolar，在终端能运行 cpolar version）且令牌 / 命令正确后重试。",
            e
        )
    })?;
    let pid = child.id();
    let log: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(out) = child.stdout.take() {
        spawn_reader(out, log.clone(), tx.clone(), settings.token.clone());
    }
    if let Some(err) = child.stderr.take() {
        spawn_reader(err, log.clone(), tx.clone(), settings.token.clone());
    }
    drop(tx);

    let configured_base = settings.public_url.trim().to_string();
    let is_cpolar = provider == "cpolar";
    let wait = if is_cpolar { wait.max(CPOLAR_WAIT) } else { wait };
    let started = Instant::now();
    let mut found: Option<String> = None;
    let mut pending_http: Option<(String, Instant)> = None;
    let mut last_probe: Option<Instant> = None;
    loop {
        if let Ok(Some(st)) = child.try_wait() {
            let tail = tail_of(&log);
            return Err(format!(
                "内网穿透进程启动后立即退出（{}）。请确认穿透工具已安装（在终端能运行对应命令）且令牌 / 命令正确。{}",
                st,
                if tail.is_empty() { String::new() } else { format!("日志：{}", tail) }
            ));
        }
        match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(u) => {
                // cpolar 会先打印 JSON 调试日志里的 http 地址、紧接着打印 https 地址：
                // 先记下 http，等一小会儿看有没有 https（优先给出 https 公网地址）。
                if !is_cpolar || u.starts_with("https://") {
                    found = Some(u);
                    break;
                }
                pending_http = Some((u, Instant::now()));
            }
            Err(mpsc::RecvTimeoutError::Timeout) | Err(mpsc::RecvTimeoutError::Disconnected) => {}
        }
        if is_cpolar {
            if let Some((u, at)) = &pending_http {
                if at.elapsed() >= Duration::from_millis(1200) {
                    found = Some(u.clone());
                    break;
                }
            }
        }
        // cpolar 本机查看接口兜底（stdout 日志格式 / 缓冲不稳定时也能拿到公网地址；接口里也优先 https）
        if is_cpolar && found.is_none() && last_probe.map_or(true, |t| t.elapsed() >= Duration::from_millis(700)) {
            last_probe = Some(Instant::now());
            if let Some(u) = probe_cpolar_local_api() {
                if u.starts_with("https://") || pending_http.is_none() {
                    found = Some(u);
                    break;
                }
                pending_http = Some((u, Instant::now()));
            }
            // 等待期间手机访问被关闭：别再把穿透留在后台
            let (h5_still, _, _) = h5_ctx();
            if !h5_still {
                stop_child(&mut child, pid);
                return Err("手机访问已关闭，已停止获取外网地址。".to_string());
            }
        }
        if !configured_base.is_empty() && started.elapsed() >= Duration::from_millis(1200) {
            found = Some(configured_base.clone());
            break;
        }
        if started.elapsed() >= wait {
            break;
        }
    }
    if found.is_none() {
        found = pending_http.take().map(|(u, _)| u);
    }
    let Some(base) = found else {
        let tail = tail_of(&log);
        stop_child(&mut child, pid);
        return Err(format!(
            "没有从穿透输出里识别到公网地址（已停止）。{}",
            if tail.is_empty() {
                "请确认本机已安装 cpolar（在终端能运行 cpolar version）且 authtoken 正确，然后重新点「获取外网地址」重试。".to_string()
            } else {
                format!("请检查 cpolar 安装与令牌后重试。日志：{}", tail)
            }
        ));
    };
    if let Ok(Some(st)) = child.try_wait() {
        let tail = tail_of(&log);
        return Err(format!(
            "内网穿透进程输出地址后立即退出（{}），无法持续转发。{}",
            st,
            if tail.is_empty() { String::new() } else { format!("日志：{}", tail) }
        ));
    }
    let public_url = match build_public_url(&base, &h5_token_owned) {
        Ok(u) => u,
        Err(e) => {
            stop_child(&mut child, pid);
            return Err(e);
        }
    };
    *guard = Some(Running {
        provider: provider.to_string(),
        public_base: base,
        public_url,
        child,
        pid,
        log,
        command_display,
        h5_port,
        started_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    });
    drop(guard);
    Ok(status_for(settings, true, h5_port, &h5_token_owned))
}

/// 开始外网访问：要求 H5 服务已开启；等待穿透工具输出公网地址（或使用手动填写的公网地址）。
pub fn start_now(settings: &TunnelSettings) -> Result<Value, String> {
    let (running, port, token) = h5_ctx();
    if !running || port == 0 || token.trim().is_empty() {
        return Err("请先开启手机访问（局域网 H5 服务），再开启外网访问。".to_string());
    }
    start_with(settings, port, &token, DEFAULT_WAIT)
}

/// 停止外网访问（关闭 H5 服务时也会联动调用）。
pub fn stop_now() -> Value {
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut rt) = guard.take() {
        stop_child(&mut rt.child, rt.pid);
    }
    json!({ "ok": true, "running": false })
}

/// 保存外网访问配置（令牌只存本机 forge-config.json 0600；不返回令牌原文）；改配置会先停掉正在运行的穿透。
pub fn save_settings(
    app: &tauri::AppHandle,
    provider: &str,
    token: Option<&str>,
    command: Option<&str>,
    public_url: Option<&str>,
    clear_token: bool,
) -> Result<Value, String> {
    let raw = provider.trim();
    let p = normalize_provider(raw);
    if !raw.is_empty() && p.is_empty() {
        return Err(format!("不支持的穿透服务「{}」：可选 cloudflared / natapp / cpolar / custom。", raw));
    }
    let _ = stop_now();
    let mut cfg = crate::config::load(app);
    cfg.wardrobe_tunnel_provider = if p.is_empty() { None } else { Some(p.to_string()) };
    if clear_token {
        cfg.wardrobe_tunnel_token = None;
    }
    if let Some(t) = token {
        let ts = t.trim();
        if !ts.is_empty() {
            cfg.wardrobe_tunnel_token = Some(ts.to_string());
        }
    }
    if let Some(c) = command {
        let cs = c.trim();
        cfg.wardrobe_tunnel_command = if cs.is_empty() { None } else { Some(cs.to_string()) };
    }
    if let Some(u) = public_url {
        let us = u.trim();
        cfg.wardrobe_tunnel_public_url = if us.is_empty() { None } else { Some(us.to_string()) };
    }
    crate::config::save(app, &cfg).map_err(|e| format!("保存外网访问设置失败：{}；请检查本机配置目录权限。", e))?;
    let settings = TunnelSettings::from_config(Some(&cfg));
    Ok(status_now(&settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_and_default_commands() {
        assert_eq!(normalize_provider("CloudFlare"), "cloudflared");
        assert_eq!(normalize_provider("natapp"), "natapp");
        assert_eq!(normalize_provider("cpolar"), "cpolar");
        assert_eq!(normalize_provider("frpc"), "custom");
        assert_eq!(normalize_provider(""), "");
        let mut s = TunnelSettings { provider: "cloudflared".into(), ..Default::default() };
        assert!(effective_command(&s).contains("cloudflared tunnel --url"));
        s.provider = "natapp".into();
        assert!(effective_command(&s).contains("-authtoken={token}"));
        s.command = "frpc -c /tmp/frpc.toml".into();
        assert_eq!(effective_command(&s), "frpc -c /tmp/frpc.toml");
        assert_eq!(provider_label("cloudflared"), "Cloudflare Tunnel（免账号）");
    }

    #[test]
    fn render_command_substitutes_placeholders_and_requires_token() {
        let c = render_command("cpolar http {port} -authtoken={token} -log=stdout", 18765, "tok-123").unwrap();
        assert_eq!(c, "cpolar http 18765 -authtoken=tok-123 -log=stdout");
        let err = render_command("natapp -authtoken={token}", 18765, "").unwrap_err();
        assert!(err.contains("令牌") && err.contains("authtoken"), "{}", err);
        let err2 = render_command("   ", 18765, "tok").unwrap_err();
        assert!(err2.contains("穿透命令"), "{}", err2);
        assert_eq!(redact("log token=tok-123 ok", "tok-123"), "log token=*** ok");
    }

    #[test]
    fn extract_public_url_from_common_tunnel_logs() {
        // cloudflared
        let u = extract_public_url("2026-12-29 INF |  https://quiet-river-123.trycloudflare.com  |").unwrap();
        assert_eq!(u, "https://quiet-river-123.trycloudflare.com");
        // natapp: Forwarding 公网 -> 本地（本地 127.0.0.1 要跳过）
        let u = extract_public_url("Forwarding http://abc123.natappfree.cc -> http://127.0.0.1:18765").unwrap();
        assert_eq!(u, "http://abc123.natappfree.cc");
        // cpolar
        let u = extract_public_url("Tunnel established at https://12ab34cd.cpolar.top").unwrap();
        assert_eq!(u, "https://12ab34cd.cpolar.top");
        // 跳过 localhost / 局域网 / 官网噪声
        assert!(extract_public_url("listening at http://127.0.0.1:18765 -> http://192.168.1.111:18765").is_none());
        assert!(extract_public_url("new version available at https://www.cpolar.com/download").is_none());
        // 一般公网地址兜底
        let u = extract_public_url("public url: https://wd.example.com/path.").unwrap();
        assert_eq!(u, "https://wd.example.com/path");

        // cpolar JSON 调试日志：URL 包在转义引号里（\"），不能把反斜杠吃进地址（曾生成 http://xxx.cpolar.top\/t/...）
        let u = extract_public_url(
            r#"time="2026-12-29T22:13:42+08:00" level=debug msg="[tunnelServerCtl] Read message {\"Type\":\"NewTunnel\",\"Payload\":{\"Url\":\"http://1be72787.r2.cpolar.top\",\"Protocol\":\"http\"}}""#,
        )
        .unwrap();
        assert_eq!(u, "http://1be72787.r2.cpolar.top");
        // 同一行同时有 http 与 https → 优先 https
        let u = extract_public_url(r#"msg="Tunnel established at http://abc.r2.cpolar.top then https://abc.r2.cpolar.top""#).unwrap();
        assert_eq!(u, "https://abc.r2.cpolar.top");
        // JSON 转义斜杠 \/ 也要还原
        let u = extract_public_url(r#"{"public_url":"https:\/\/abc.r2.cpolar.top\/"}"#).unwrap();
        assert_eq!(u, "https://abc.r2.cpolar.top/");
        // cpolar 的服务器地址不是公网地址
        assert!(extract_public_url("host: cpolard.r2.cpolar.top:4443").is_none());
        assert!(extract_public_url("see http://cpolard.r2.cpolar.top:4443").is_none());
    }

    #[test]
    fn public_url_from_cpolar_local_api_json() {
        let j = json!({
            "tunnels": [
                {"public_url": "http://127.0.0.1:18765", "proto": "http"},
                {"public_url": "https://www.cpolar.com/download", "proto": "https"},
                {"public_url": "http://12ab34cd.r3.cpolar.top/", "proto": "http"},
                {"public_url": "https://12ab34cd.r3.cpolar.top/", "proto": "https"}
            ]
        });
        assert_eq!(public_url_from_tunnels_json(&j).as_deref(), Some("https://12ab34cd.r3.cpolar.top"));
        let j_http_only = json!({"tunnels": [{"public_url": r"http://12ab34cd.r3.cpolar.top\/"}]});
        assert_eq!(public_url_from_tunnels_json(&j_http_only).as_deref(), Some("http://12ab34cd.r3.cpolar.top"));
        assert_eq!(public_url_from_tunnels_json(&json!({"tunnels": []})), None);
        assert_eq!(public_url_from_tunnels_json(&json!({})), None);
    }

    #[test]
    fn build_public_url_appends_token_path_once() {
        assert_eq!(build_public_url("https://abc.natappfree.cc", "h5tok").unwrap(), "https://abc.natappfree.cc/t/h5tok/");
        assert_eq!(build_public_url("https://abc.natappfree.cc/", "h5tok").unwrap(), "https://abc.natappfree.cc/t/h5tok/");
        assert_eq!(build_public_url("https://abc.natappfree.cc/t/h5tok", "h5tok").unwrap(), "https://abc.natappfree.cc/t/h5tok/");
        assert_eq!(build_public_url("https://abc.natappfree.cc/t/h5tok/", "h5tok").unwrap(), "https://abc.natappfree.cc/t/h5tok/");
        assert!(build_public_url("abc.natappfree.cc", "h5tok").is_err());
        assert!(build_public_url("https://abc.natappfree.cc", "").is_err());
        // 旧 cpolar 输出带的反斜杠 / 转义斜杠：清理后生成干净地址
        assert_eq!(build_public_url("http://abc.r2.cpolar.top\\", "h5tok").unwrap(), "http://abc.r2.cpolar.top/t/h5tok/");
        assert_eq!(build_public_url("https:\\/\\/abc.r2.cpolar.top\\/", "h5tok").unwrap(), "https://abc.r2.cpolar.top/t/h5tok/");
        assert!(build_public_url("http://abc.r2.cpolar.top/tmp\\x", "h5tok").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn start_status_stop_with_fake_tunnel_command() {
        let _ = stop_now();
        // 假穿透工具：打印一行公网地址后常驻
        let settings = TunnelSettings {
            provider: "custom".into(),
            command: "printf 'Forwarding https://demo-tunnel.example.com -> http://127.0.0.1:{port}\\n'; sleep 30".into(),
            ..Default::default()
        };
        let st = start_with(&settings, 18765, "h5tok", Duration::from_secs(5)).unwrap();
        assert_eq!(st["running"], true, "{}", st);
        assert_eq!(st["publicBase"], "https://demo-tunnel.example.com");
        assert_eq!(st["publicUrl"], "https://demo-tunnel.example.com/t/h5tok/");
        // 状态可重复读取
        let st2 = status_for(&settings, true, 18765, "h5tok");
        assert_eq!(st2["running"], true);
        assert_eq!(st2["publicUrl"], st["publicUrl"]);
        // 停止后不再运行
        let stopped = stop_now();
        assert_eq!(stopped["running"], false);
        let st3 = status_for(&settings, true, 18765, "h5tok");
        assert_eq!(st3["running"], false);

        // 需要令牌却没填 → 明确报错
        let bad = TunnelSettings { provider: "natapp".into(), token: String::new(), ..Default::default() };
        let err = start_with(&bad, 18765, "h5tok", Duration::from_millis(400)).unwrap_err();
        assert!(err.contains("令牌"), "{}", err);

        // 进程立即退出 → 带日志报错
        let quit = TunnelSettings { provider: "custom".into(), command: "echo boom >&2; exit 3".into(), public_url: String::new(), ..Default::default() };
        let err = start_with(&quit, 18765, "h5tok", Duration::from_millis(600)).unwrap_err();
        assert!(err.contains("立即退出") && err.contains("boom"), "{}", err);

        // 手动填公网地址 → 不需要从输出识别
        let manual = TunnelSettings {
            provider: "custom".into(),
            command: "sleep 30".into(),
            public_url: "https://my.tunnel.example.com".into(),
            ..Default::default()
        };
        let st = start_with(&manual, 18765, "h5tok", Duration::from_secs(4)).unwrap();
        assert_eq!(st["publicUrl"], "https://my.tunnel.example.com/t/h5tok/");
        let _ = stop_now();
    }
}
