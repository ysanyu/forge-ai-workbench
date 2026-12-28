//! 工具库 · 零生图动画（无生图 / 无视频模型的纯代码动画 + MP4 导出）。
//!
//! 思路来源：抖音「三万AIGC」《两个超绝 Skill，低成本做小动画》：
//! - papercraft：任意场景一键变 3D 立体纸雕（纯代码直出、零生图、可互动：自由行走 / 实时昼夜 / 纸面折页）；
//! - lemo-anime：一句话生成定格动画（8 种手工材质：黏土 / 纸艺 / 铁皮玩具 / 羊毛毡 / 硬纸壳 / 木偶 / 钩织 / 拼布）。
//!
//! 本模块把两者做成 Forge 工具的两个**纯代码**风格（都不调用任何生图 / 视频模型）：
//! 1. 立体纸雕 `forge-papercraft.js`：Canvas 2D 伪 3D 纸雕小世界（透视地面、纸片弹出、角色行走、镜头跟随、昼夜切换）；
//! 2. 手作定格 `forge-craft.js`：Canvas 2D 程序化手工材质 + 12 步/秒定格动作 + 手工抖动（boil）。
//! 运行时 `forge-anim-runtime.js` 负责预览播放、确定性逐帧自检（probe）、逐帧导出（父页 → Rust 落帧 → ffmpeg 编码 MP4）。
//!
//! 作品存 `~/Documents/ForgeZeroAnim/<id>/`：
//! - `work.json`（元数据：风格 / 画幅 / 时长 / 帧率 / 自检 / 导出记录）
//! - `scene.js`（Claude 写的场景代码，唯一需要改的文件）+ `storyboard.md`（分镜脚本）
//! - `engines/`、`examples/`、`ENGINE_API.md`、`index.html`（Forge 维护，每次读取时刷新，供 Claude 阅读）
//! - `exports/`（导出的 MP4）
//!
//! 安全：预览 HTML 注入严格 CSP（禁一切外链 / 网络 / 表单）；iframe 只开 allow-scripts；
//! 所有写入限制在作品目录与临时帧目录内；不删除用户文件（只清理本工具自己的临时帧）。

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;

pub const WORK_ROOT_FOLDER: &str = "ForgeZeroAnim";
pub const WORK_MARKER: &str = "forge-zero-anim";
pub const ENGINE_VERSION: &str = "1.0.0";

const RUNTIME_JS: &str = include_str!("../resources/zero-anim/forge-anim-runtime.js");
const PAPERCRAFT_JS: &str = include_str!("../resources/zero-anim/forge-papercraft.js");
const CRAFT_JS: &str = include_str!("../resources/zero-anim/forge-craft.js");
const ENGINE_API_MD: &str = include_str!("../resources/zero-anim/ENGINE_API.md");
const EXAMPLE_PAPER_JS: &str = include_str!("../resources/zero-anim/examples/papercraft-example.js");
const EXAMPLE_CRAFT_JS: &str = include_str!("../resources/zero-anim/examples/craft-example.js");
const INDEX_TEMPLATE: &str = include_str!("../resources/zero-anim/index.template.html");

pub const STYLES: &[(&str, &str)] = &[("papercraft", "立体纸雕"), ("craft", "手作定格")];
pub const MATERIALS: &[(&str, &str)] = &[
    ("clay", "黏土"),
    ("paper", "纸艺"),
    ("tin", "铁皮玩具"),
    ("felt", "羊毛毡"),
    ("cardboard", "硬纸壳"),
    ("puppet", "木偶"),
    ("crochet", "钩织"),
    ("patchwork", "拼布"),
];
pub const ASPECTS: &[(&str, u32, u32)] = &[("16:9", 1280, 720), ("9:16", 720, 1280), ("1:1", 960, 960)];

const MAX_SCENE_BYTES: usize = 600_000;
const MAX_FRAME_BYTES: usize = 4_000_000;
const MAX_FRAMES_PER_BATCH: usize = 32;
const MAX_EXPORT_FRAMES: usize = 12_000;
const MAX_REQUEST_CHARS: usize = 8_000;
const FFMPEG_TIMEOUT_SECS: u64 = 240;

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn default_work_root() -> String {
    match home_dir() {
        Some(h) => h.join("Documents").join(WORK_ROOT_FOLDER).to_string_lossy().to_string(),
        None => std::env::temp_dir().join(WORK_ROOT_FOLDER).to_string_lossy().to_string(),
    }
}

fn now_str() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn clip_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    format!("{}…", t.chars().take(max).collect::<String>())
}

fn tail_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        return s.trim().to_string();
    }
    s.chars().skip(count - max).collect::<String>().trim().to_string()
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------------------
// 规格 / 命名
// ---------------------------------------------------------------------------

pub fn normalize_style(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "papercraft" | "paper" => Some("papercraft"),
        "craft" | "stopmotion" | "stop-motion" => Some("craft"),
        _ => None,
    }
}

pub fn style_label(style: &str) -> &'static str {
    STYLES.iter().find(|(id, _)| *id == style).map(|(_, l)| *l).unwrap_or("立体纸雕")
}

pub fn normalize_material(raw: &str) -> &'static str {
    let t = raw.trim();
    MATERIALS.iter().find(|(id, _)| *id == t).map(|(id, _)| *id).unwrap_or("clay")
}

pub fn material_label(mat: &str) -> &'static str {
    MATERIALS.iter().find(|(id, _)| *id == mat).map(|(_, l)| *l).unwrap_or("黏土")
}

pub fn aspect_dims(aspect: &str) -> Option<(&'static str, u32, u32)> {
    let t = aspect.trim();
    let key = match t {
        "16:9" | "16：9" | "landscape" => "16:9",
        "9:16" | "9：16" | "portrait" => "9:16",
        "1:1" | "square" => "1:1",
        _ => return None,
    };
    ASPECTS.iter().find(|(id, _, _)| *id == key).copied()
}

pub fn normalize_duration(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return 10.0;
    }
    let d = (raw * 2.0).round() / 2.0;
    d.clamp(3.0, 30.0)
}

pub fn normalize_fps(raw: u32) -> u32 {
    if raw == 0 {
        24
    } else {
        raw.clamp(12, 60)
    }
}

/// 从需求文本生成默认作品名：取第一行，压缩空白，最多 18 个字符。
pub fn derive_name(prompt: &str) -> String {
    let line = prompt
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.is_empty() {
        return "未命名动画".to_string();
    }
    clip_chars(&normalize_ws(line), 18)
}

/// 导出文件名用的安全 slug（保留中文 / 字母数字 / - _；其余转 -；最多 24 字）。
pub fn sanitize_filename(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch.is_whitespace() || ".!/\\:*?\"<>|".contains(ch) {
            if !out.ends_with('-') {
                out.push('-');
            }
        }
    }
    let trimmed: String = out.trim_matches('-').chars().take(24).collect();
    let trimmed = trimmed.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "animation".to_string()
    } else {
        trimmed
    }
}

pub fn is_safe_job_id(id: &str) -> bool {
    let n = id.len();
    (6..=80).contains(&n)
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// ---------------------------------------------------------------------------
// 元数据
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WorkMeta {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub marker: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub auto_name: bool,
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub material: String,
    #[serde(default)]
    pub aspect: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub fps: u32,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub engine_version: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub check: Option<Value>,
    #[serde(default)]
    pub exports: Vec<Value>,
    #[serde(default)]
    pub last_reply: String,
}

impl Default for WorkMeta {
    fn default() -> Self {
        WorkMeta {
            id: String::new(),
            marker: WORK_MARKER.to_string(),
            name: "未命名动画".to_string(),
            auto_name: true,
            style: "papercraft".to_string(),
            material: String::new(),
            aspect: "16:9".to_string(),
            width: 1280,
            height: 720,
            duration: 10.0,
            fps: 24,
            prompt: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            engine_version: ENGINE_VERSION.to_string(),
            status: "empty".to_string(),
            check: None,
            exports: Vec::new(),
            last_reply: String::new(),
        }
    }
}

fn load_meta(dir: &Path) -> Result<WorkMeta, String> {
    let path = dir.join("work.json");
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("读取作品信息失败（{}）：{}；请刷新作品列表后重试。", path.display(), e))?;
    let meta: WorkMeta = serde_json::from_str(&raw)
        .map_err(|e| format!("作品信息 work.json 格式损坏（{}）：{}；请重新生成作品。", path.display(), e))?;
    if meta.marker != WORK_MARKER {
        return Err(format!("这个目录不是 Forge 零生图动画作品（缺少作品标记）：{}", dir.display()));
    }
    Ok(meta)
}

fn save_meta(dir: &Path, meta: &WorkMeta) -> Result<(), String> {
    let path = dir.join("work.json");
    let text = serde_json::to_string_pretty(meta).map_err(|e| format!("保存作品信息失败：{}", e))?;
    fs::write(&path, text).map_err(|e| format!("写入作品信息失败（{}）：{}；请检查磁盘空间与目录权限。", path.display(), e))
}

fn work_summary(meta: &WorkMeta, dir: &Path) -> Value {
    let last_export = meta.exports.last().cloned();
    json!({
        "dir": dir.to_string_lossy().to_string(),
        "id": meta.id,
        "name": meta.name,
        "style": meta.style,
        "styleLabel": style_label(&meta.style),
        "material": meta.material,
        "materialLabel": if meta.style == "craft" { material_label(&meta.material) } else { "" },
        "aspect": meta.aspect,
        "width": meta.width,
        "height": meta.height,
        "duration": meta.duration,
        "fps": meta.fps,
        "prompt": meta.prompt,
        "status": meta.status,
        "createdAt": meta.created_at,
        "updatedAt": meta.updated_at,
        "engineVersion": meta.engine_version,
        "check": meta.check,
        "exports": meta.exports,
        "exportCount": meta.exports.len(),
        "lastExport": last_export,
        "lastReply": meta.last_reply,
    })
}

/// 校验并解析作品目录：必须在工作根目录内，并且包含带本项目标记的 work.json。
pub fn resolve_work_dir(root: &Path, dir_arg: &str) -> Result<PathBuf, String> {
    let raw = dir_arg.trim();
    if raw.is_empty() {
        return Err("没有指定作品目录：请先在左侧「作品记录」里选中一个作品，或先新建动画。".to_string());
    }
    let root_canon = fs::canonicalize(root)
        .map_err(|_| format!("作品根目录还不存在：{}；请刷新作品列表后重试。", root.display()))?;
    let dir = PathBuf::from(raw);
    let dir_canon = fs::canonicalize(&dir)
        .map_err(|_| format!("作品目录不存在：{}；请在左侧刷新作品列表后重新选择。", raw))?;
    if !dir_canon.starts_with(&root_canon) || dir_canon == root_canon {
        return Err(format!("拒绝访问作品目录之外的路径：{}", raw));
    }
    let meta_path = dir_canon.join("work.json");
    if !meta_path.is_file() {
        return Err(format!("这个目录里没有 work.json，不是零生图动画作品：{}", raw));
    }
    let raw_meta = fs::read_to_string(&meta_path).unwrap_or_default();
    let meta: WorkMeta = serde_json::from_str(&raw_meta).unwrap_or_default();
    if meta.marker != WORK_MARKER {
        return Err(format!("这个目录不是 Forge 零生图动画作品：{}", raw));
    }
    Ok(dir_canon)
}

// ---------------------------------------------------------------------------
// 作品文件维护（引擎 / 文档 / 示例 / index.html）
// ---------------------------------------------------------------------------

fn write_if_changed(path: &Path, content: &str) -> Result<(), String> {
    if let Ok(cur) = fs::read_to_string(path) {
        if cur == content {
            return Ok(());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录失败（{}）：{}；请检查目录写入权限。", parent.display(), e))?;
    }
    fs::write(path, content)
        .map_err(|e| format!("写入文件失败（{}）：{}；请检查磁盘空间与目录权限。", path.display(), e))
}

fn ensure_work_files(dir: &Path) -> Result<(), String> {
    write_if_changed(&dir.join("engines/forge-anim-runtime.js"), RUNTIME_JS)?;
    write_if_changed(&dir.join("engines/forge-papercraft.js"), PAPERCRAFT_JS)?;
    write_if_changed(&dir.join("engines/forge-craft.js"), CRAFT_JS)?;
    write_if_changed(&dir.join("ENGINE_API.md"), ENGINE_API_MD)?;
    write_if_changed(&dir.join("examples/papercraft-example.js"), EXAMPLE_PAPER_JS)?;
    write_if_changed(&dir.join("examples/craft-example.js"), EXAMPLE_CRAFT_JS)?;
    write_if_changed(&dir.join("index.html"), INDEX_TEMPLATE)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// HTML 组装（CSP + 内联引擎 + scene.js）
// ---------------------------------------------------------------------------

fn escape_inline_script(js: &str) -> String {
    js.replace("</script", "<\\/script").replace("</SCRIPT", "<\\/SCRIPT")
}

const CSP_META: &str = r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'" />"#;

fn inline_script(js: &str) -> String {
    format!("<script>\n{}\n</script>", escape_inline_script(js))
}

/// 把模板里的本地 `<script src>` 替换成内联脚本，并注入严格 CSP。
pub fn assemble_html(scene_js: &str) -> String {
    let mut html = INDEX_TEMPLATE.to_string();
    html = html.replace(
        r#"<meta name="viewport" content="width=device-width, initial-scale=1" />"#,
        &format!(
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n{}",
            CSP_META
        ),
    );
    html = html.replace(
        r#"<script src="engines/forge-anim-runtime.js"></script>"#,
        &inline_script(RUNTIME_JS),
    );
    html = html.replace(
        r#"<script src="engines/forge-papercraft.js"></script>"#,
        &inline_script(PAPERCRAFT_JS),
    );
    html = html.replace(r#"<script src="engines/forge-craft.js"></script>"#, &inline_script(CRAFT_JS));
    html = html.replace(r#"<script src="scene.js"></script>"#, &inline_script(scene_js));
    html
}

// ---------------------------------------------------------------------------
// 静态自检（scene.js）
// ---------------------------------------------------------------------------

fn has_external_asset(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    if !(l.contains("http://") || l.contains("https://") || l.contains("//cdn") || l.contains("url(http")) {
        return false;
    }
    l.contains("src=")
        || l.contains("href=")
        || l.contains("fetch(")
        || l.contains("import(")
        || l.contains("url(")
        || l.contains("@import")
        || l.contains("new image")
}

pub fn validate_scene_js(scene_js: &str, style: &str) -> Vec<String> {
    let mut issues: Vec<String> = Vec::new();
    let src = scene_js.trim();
    if src.is_empty() {
        issues.push("还没有生成 scene.js：请在下方写下描述，让 Claude 生成第一版动画。".to_string());
        return issues;
    }
    if src.len() > MAX_SCENE_BYTES {
        issues.push(format!(
            "scene.js 太大（{} KB，上限 {} KB）：请精简场景代码（减少道具数量或复用配置）。",
            src.len() / 1024,
            MAX_SCENE_BYTES / 1024
        ));
    }
    let style_ok = if normalize_style(style) == Some("craft") {
        src.contains("ForgeCraft.define(") || src.contains("Craft.define(")
    } else {
        src.contains("ForgePaper.define(")
    };
    if !style_ok {
        issues.push(if normalize_style(style) == Some("craft") {
            "scene.js 没有调用 ForgeCraft.define({...})：手作定格风格必须用 ForgeCraft.define 定义场景。".to_string()
        } else {
            "scene.js 没有调用 ForgePaper.define({...})：立体纸雕风格必须用 ForgePaper.define 定义场景。".to_string()
        });
    }
    if src.contains("ForgePaper.define(") && normalize_style(style) == Some("craft") && !src.contains("ForgeCraft.define(") {
        issues.clear();
        issues.push("scene.js 写成了立体纸雕（ForgePaper），但当前作品是手作定格（ForgeCraft）：请改用 ForgeCraft.define。".to_string());
    }
    if src.contains("ForgeCraft.define(") && normalize_style(style) == Some("papercraft") && !src.contains("ForgePaper.define(") {
        issues.clear();
        issues.push("scene.js 写成了手作定格（ForgeCraft），但当前作品是立体纸雕（ForgePaper）：请改用 ForgePaper.define。".to_string());
    }
    for line in src.lines() {
        if has_external_asset(line) {
            issues.push(format!(
                "scene.js 引用了外部网络资源（{}）：零生图动画必须纯代码离线绘制，不能加载网络图片 / 字体 / 脚本。",
                clip_chars(line.trim(), 80)
            ));
            break;
        }
    }
    if src.contains("Math.random(") {
        issues.push("scene.js 使用了 Math.random()：场景必须对时间 t 确定（同一时间点同一画面），请改用固定 seed。".to_string());
    }
    const NONDET: &[&str] = &["Date.now(", "new Date(", "performance.now("];
    for pat in NONDET {
        if src.contains(pat) {
            issues.push(format!(
                "scene.js 使用了不确定的时间源 {}：同一时间点必须画出同一帧（自检 / 导出会逐帧重放）。",
                pat
            ));
            break;
        }
    }
    const PLACEHOLDERS: &[&str] = &["TODO", "FIXME", "待补充", "待实现", "占位符"];
    for pat in PLACEHOLDERS {
        if src.contains(pat) {
            issues.push(format!("scene.js 还留有「{}」等未完成占位内容：请写完整个场景。", pat));
            break;
        }
    }
    issues
}

pub fn derive_storyboard_title(md: &str) -> Option<String> {
    for line in md.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("# ") {
            let title = rest.trim().trim_matches('《').trim_matches('》').trim_matches('"').trim();
            if !title.is_empty() && title.chars().count() <= 30 {
                return Some(title.to_string());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 作品列表 / 新建 / 读取
// ---------------------------------------------------------------------------

pub fn list_works_at(root: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(root) else {
        return out;
    };
    for entry in rd.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(meta) = load_meta(&dir) else {
            continue;
        };
        out.push(work_summary(&meta, &dir));
    }
    out.sort_by(|a, b| {
        let ua = a.get("updatedAt").and_then(|v| v.as_str()).unwrap_or("");
        let ub = b.get("updatedAt").and_then(|v| v.as_str()).unwrap_or("");
        ub.cmp(ua)
    });
    out
}

pub fn state(app: &tauri::AppHandle) -> Result<Value, String> {
    let root = PathBuf::from(default_work_root());
    let _ = fs::create_dir_all(&root);
    let works = list_works_at(&root);
    let cfg = crate::config::load(app);
    let claude = match crate::claude_runner::find_claude(cfg.claude_bin.as_deref()) {
        Ok(p) => json!({ "available": true, "path": p }),
        Err(_) => json!({ "available": false, "path": "" }),
    };
    let ffmpeg_path = crate::video_tool::find_ffmpeg();
    let ffmpeg = json!({
        "available": ffmpeg_path.is_some(),
        "path": ffmpeg_path.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
    });
    let ffprobe = json!({ "available": crate::video_tool::find_ffprobe().is_some() });
    Ok(json!({
        "workRoot": root.to_string_lossy().to_string(),
        "engineVersion": ENGINE_VERSION,
        "ffmpeg": ffmpeg,
        "ffprobe": ffprobe,
        "claude": claude,
        "works": works,
    }))
}

pub fn create_work_in(
    root: &Path,
    request: &str,
    style: &str,
    aspect: &str,
    duration: f64,
    fps: u32,
    material: Option<&str>,
) -> Result<Value, String> {
    let req = request.trim();
    if req.is_empty() {
        return Err("请先写下你想做的动画（一句话描述场景 / 角色 / 故事，例如：秋天的森林里小狐狸沿着小路回家）。".to_string());
    }
    if req.chars().count() > MAX_REQUEST_CHARS {
        return Err(format!(
            "描述太长了（{} 字，上限 {} 字）：请精简到重点（场景、角色、动作、结尾）。",
            req.chars().count(),
            MAX_REQUEST_CHARS
        ));
    }
    let style = normalize_style(style)
        .ok_or_else(|| format!("不支持的风格「{}」：可选 立体纸雕（papercraft）或 手作定格（craft）。", style.trim()))?;
    let (aspect_id, width, height) = aspect_dims(aspect)
        .ok_or_else(|| format!("不支持的画幅「{}」：可选 16:9（横屏）/ 9:16（竖屏）/ 1:1（方屏）。", aspect.trim()))?;
    let duration = normalize_duration(duration);
    let fps = normalize_fps(fps);
    let material = if style == "craft" {
        normalize_material(material.unwrap_or("clay")).to_string()
    } else {
        String::new()
    };
    fs::create_dir_all(root)
        .map_err(|e| format!("创建工作目录失败（{}）：{}；请检查目录权限。", root.display(), e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let suffix = &uuid::Uuid::new_v4().simple().to_string()[..6];
    let mut dir = root.join(format!("{}-{}-{}", style, stamp, suffix));
    let mut bump = 1;
    while dir.exists() {
        dir = root.join(format!("{}-{}-{}-{}", style, stamp, suffix, bump));
        bump += 1;
    }
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建作品目录失败（{}）：{}；请检查目录权限。", dir.display(), e))?;
    let now = now_str();
    let meta = WorkMeta {
        id: format!("{}-{}", style, &uuid::Uuid::new_v4().simple().to_string()[..10]),
        marker: WORK_MARKER.to_string(),
        name: derive_name(req),
        auto_name: true,
        style: style.to_string(),
        material,
        aspect: aspect_id.to_string(),
        width,
        height,
        duration,
        fps,
        prompt: req.to_string(),
        created_at: now.clone(),
        updated_at: now,
        engine_version: ENGINE_VERSION.to_string(),
        status: "empty".to_string(),
        check: None,
        exports: Vec::new(),
        last_reply: String::new(),
    };
    ensure_work_files(&dir)?;
    save_meta(&dir, &meta)?;
    Ok(json!({
        "ok": true,
        "dir": dir.to_string_lossy().to_string(),
        "work": work_summary(&meta, &dir),
    }))
}

pub fn read_work_in(root: &Path, dir_arg: &str) -> Result<Value, String> {
    let dir = resolve_work_dir(root, dir_arg)?;
    ensure_work_files(&dir)?;
    let mut meta = load_meta(&dir)?;
    if meta.engine_version != ENGINE_VERSION {
        meta.engine_version = ENGINE_VERSION.to_string();
        let _ = save_meta(&dir, &meta);
    }
    let scene = fs::read_to_string(dir.join("scene.js")).unwrap_or_default();
    let storyboard = fs::read_to_string(dir.join("storyboard.md")).unwrap_or_default();
    let has_scene = !scene.trim().is_empty();
    let issues = validate_scene_js(&scene, &meta.style);
    let html = if has_scene { assemble_html(&scene) } else { String::new() };
    Ok(json!({
        "ok": true,
        "hasScene": has_scene,
        "html": html,
        "issues": issues,
        "work": work_summary(&meta, &dir),
        "storyboard": storyboard,
        "sceneBytes": scene.len(),
    }))
}

pub fn save_check_in(root: &Path, dir_arg: &str, check: &Value) -> Result<Value, String> {
    let dir = resolve_work_dir(root, dir_arg)?;
    let mut meta = load_meta(&dir)?;
    let ok = check.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut issues: Vec<String> = Vec::new();
    if let Some(arr) = check.get("issues").and_then(|v| v.as_array()) {
        for it in arr.iter().take(20) {
            let s = it.as_str().unwrap_or("").trim();
            if !s.is_empty() {
                issues.push(clip_chars(s, 400));
            }
        }
    }
    let summary = clip_chars(check.get("summary").and_then(|v| v.as_str()).unwrap_or(""), 400);
    let metrics = check.get("metrics").cloned().unwrap_or(Value::Null);
    let at = check
        .get("at")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(now_str);
    meta.check = Some(json!({
        "ok": ok,
        "issues": issues,
        "summary": summary,
        "metrics": metrics,
        "at": at,
    }));
    meta.updated_at = now_str();
    save_meta(&dir, &meta)?;
    Ok(json!({ "ok": true, "work": work_summary(&meta, &dir) }))
}

// ---------------------------------------------------------------------------
// Claude 协作（写 scene.js + storyboard.md）
// ---------------------------------------------------------------------------

pub fn build_chat_prompt(meta: &WorkMeta, request: &str, mode: &str) -> String {
    let style = normalize_style(&meta.style).unwrap_or("papercraft");
    let engine_call = if style == "craft" { "ForgeCraft.define({...})" } else { "ForgePaper.define({...})" };
    let example = if style == "craft" { "examples/craft-example.js" } else { "examples/papercraft-example.js" };
    let style_line = if style == "craft" {
        format!(
            "手作定格（craft）· 材质：{}（{}）",
            material_label(&meta.material),
            meta.material
        )
    } else {
        "立体纸雕（papercraft）".to_string()
    };
    let mode_label = match mode {
        "repair" => "修自检未通过的问题（只改 scene.js，让画面重新可渲染、非空白、有运动）",
        "edit" => "按用户的新意见修改已有动画",
        _ => "新建一支零生图动画",
    };
    let request_block = if mode == "repair" {
        format!(
            "【自检发现的失败项（必须全部修复）】\n{}\n\n修复要求：\n- 先读当前 scene.js，找出导致失败的原因（渲染报错 / 空白 / 静止 / 规格不一致 / 静态检查问题），直接改 scene.js。\n- 不要改变作品的风格、画幅与时长设定；保留原有创意与画面内容。\n- 改完运行 `node --check scene.js` 确认语法正确。",
            request.trim()
        )
    } else if mode == "edit" {
        format!(
            "【用户修改意见】\n{}\n\n修改要求：\n- 先读当前 scene.js 与 storyboard.md，在原有场景基础上按意见修改（风格、画幅、时长、帧率保持不变）。\n- 如果用户要求更换场景 / 角色 / 动作 / 时间段 / 字幕，就改动对应配置，并同步更新 storyboard.md。",
            request.trim()
        )
    } else {
        format!("【用户需求】\n{}", request.trim())
    };
    format!(
        "你是 Forge「零生图动画」工具里的动画导演兼程序员。任务：{mode_label}。\n\n\
【工作目录】\n- 当前目录就是作品目录（内含 ENGINE_API.md、engines/、examples/、index.html、work.json；新作品暂时还没有 scene.js）。\n- 请用相对路径读写文件。\n\n\
【第一步：先读文档】\n\
1. 用 Read 读取 `ENGINE_API.md`（两个引擎的完整用法与限制）。\n\
2. 读对应的示例：`{example}`（照它的结构写，但内容按本次需求原创）。\n\
3. 如果是修改 / 修复：先读当前的 `scene.js`（以及 `storyboard.md`）；如果作品还没有 `scene.js`（上一轮没写成），就按新建来写。\n\n\
【作品规格（必须一致，不得修改）】\n\
- 风格：{style_line}\n\
- 入口：`scene.js` 必须调用 `{engine_call}`，且 `width={width}`、`height={height}`、`fps={fps}`、`duration={duration}` 与下面完全一致。\n\
- 输出：width={width}，height={height}，fps={fps}，duration={duration}（秒）。\n\n\
【零生图硬性约束】\n\
- 这是「无生图生成视频」：不调用任何图像生成 / 视频生成 / 外部 API，不下载网络图片、字体、CDN 脚本；所有画面全部由 Canvas 2D 代码实时绘制（引擎已内置纸纹 / 材质 / 光影 / 角色 / 道具）。\n\
- 只写（或修改）`scene.js` 和 `storyboard.md` 两个文件；不要修改 `index.html`、`engines/`、`examples/`、`ENGINE_API.md`、`work.json`，不要新建其它脚本。\n\
- `scene.js` 必须是时间 t 的确定性函数：不要使用 Math.random()、Date.now()、new Date()、setTimeout、requestAnimationFrame 或跨帧累积状态；风格用固定 `seed`，表演用时间线 / events。\n\
- 场景 `seed` 用固定整数（例如 20261228）。\n\n\
【内容质量要求（自检会检查）】\n\
- 画面非空白且有层次：立体纸雕按「主角 + 小路 + 河流 / 农田 + 2–3 个地标建筑（小屋 / 塔 / 风车）+ 沿路树丛 / 灯 / 栅栏 + 小动物 + 字幕」搭景；手作定格按「布景 backdrop + 1–3 个角色 + 合适材质道具 + 字幕 + 动作事件」搭景。\n\
- 必须有明显运动：纸雕的镜头自动跟随主角前进、道具依次从纸面弹出、时间线昼夜变化；定格的每个角色都有 popIn / 动作事件，动作按时间错开。\n\
- 节奏：开场 0.3–0.6s 内出现标题与主角；中段每 1–1.5s 有一个可看的画面变化；结尾稳定 0.8s 以上方便看字幕。\n\
- 字幕（captions）1–2 条、每条 ≤ 18 个汉字、时间为秒且不超过 duration；标题（title）≤ 16 个汉字。\n\
- 道具位置不要互相严重遮挡主角、不要出画；纸雕道具 offset 一般 44–200（房子 120–190，树 70–150，灯 / 牌 / 栅栏 44–60），z 在 0.05–0.98 之间并尽量分散，让道具依次弹出。\n\
- 颜色服从所选色板 / palette，画面整体协调、温暖、适合合家欢 / 绘本科普。\n\
- 控制篇幅、一次写对：scene.js 约 60–140 行、道具 18–45 个即可；先想清楚分镜再一口气写完，不要反复重写大段代码。\n\n\
{request_block}\n\n\
【第二步：产出文件】\n\
1. 写 `storyboard.md`：用中文写标题、风格 / 规格、一句话故事、分镜表（时间 | 画面 | 动作 / 镜头 | 字幕）、配色与道具。\n\
2. 写 `scene.js`：完整、可直接运行（参考示例的写法，但必须是针对本次需求原创的场景）。\n\
3. 运行 `node --check scene.js` 检查语法；有错就改到通过。\n\n\
【第三步：回复】\n\
用中文简明总结：动画标题、分镜要点（几段、每段发生什么）、用了哪些道具 / 角色 / 材质、文件已写到哪。不要贴大段代码。\n",
        mode_label = mode_label,
        example = example,
        style_line = style_line,
        engine_call = engine_call,
        width = meta.width,
        height = meta.height,
        fps = meta.fps,
        duration = meta.duration,
        request_block = request_block,
    )
}

pub fn chat(
    app: &tauri::AppHandle,
    dir_arg: &str,
    request: &str,
    mode: &str,
    channel: &Channel<crate::claude_runner::StreamEvent>,
) -> Result<Value, String> {
    let mode = match mode.trim() {
        "edit" => "edit",
        "repair" => "repair",
        _ => "new",
    };
    let req = request.trim();
    if mode != "repair" && req.is_empty() {
        return Err(if mode == "edit" {
            "请先写下你想怎么改这支动画（例如：把结尾改成下雪、加一行字幕、让角色走到桥边）。".to_string()
        } else {
            "请先写下你想做的动画（例如：秋天的森林里，小狐狸沿着小路回家，天黑前看到亮灯的小屋）。".to_string()
        });
    }
    if req.chars().count() > 20_000 {
        return Err(format!("内容太长了（{} 字，上限 20000 字）：请精简后再试。", req.chars().count()));
    }
    let root = PathBuf::from(default_work_root());
    let dir = resolve_work_dir(&root, dir_arg)?;
    ensure_work_files(&dir)?;
    let mut meta = load_meta(&dir)?;
    let cfg = crate::config::load(app);
    let claude = crate::claude_runner::find_claude(cfg.claude_bin.as_deref()).map_err(|_| {
        "没有找到 Claude CLI：请先安装 Claude Code（或在设置里填写 claude 路径），装好后再让 Claude 生成动画。".to_string()
    })?;
    let prompt = build_chat_prompt(&meta, req, mode);
    let extra = vec!["Bash(node:*)".to_string()];
    let work_str = dir.to_string_lossy().to_string();
    let emit = |e: crate::claude_runner::StreamEvent| {
        let _ = channel.send(e);
    };
    let res = crate::claude_runner::run_chat_agent(
        &claude,
        &work_str,
        &prompt,
        cfg.model.as_deref(),
        Some(("zero-anim", &work_str)),
        &extra,
        &emit,
    );
    let (_session, text) = res?;
    let reply = text.trim().to_string();
    let scene_path = dir.join("scene.js");
    let scene_ok = fs::read_to_string(&scene_path).map(|s| !s.trim().is_empty()).unwrap_or(false);
    if !scene_ok {
        return Err(
            "Claude 已结束，但没有写出 scene.js：请查看「生成过程」里的提示后重试，或把需求写得更具体（场景 / 角色 / 动作 / 结尾）。"
                .to_string(),
        );
    }
    let storyboard = fs::read_to_string(dir.join("storyboard.md")).unwrap_or_default();
    if meta.auto_name {
        if let Some(title) = derive_storyboard_title(&storyboard) {
            meta.name = clip_chars(&title, 24);
            meta.auto_name = false;
        }
    }
    if mode == "new" {
        meta.prompt = req.to_string();
    }
    meta.status = "generated".to_string();
    meta.updated_at = now_str();
    meta.last_reply = tail_chars(&reply, 2000);
    save_meta(&dir, &meta)?;
    Ok(json!({
        "ok": true,
        "mode": mode,
        "dir": work_str,
        "reply": reply,
        "message": if reply.is_empty() {
            "Claude 已写出 scene.js（零生图），正在自检画面…"
        } else {
            "Claude 已写出动画代码（零生图），正在自检画面…"
        },
        "work": work_summary(&meta, &dir),
    }))
}

// ---------------------------------------------------------------------------
// 逐帧导出：落帧 → ffmpeg 编码 → ffprobe 校验
// ---------------------------------------------------------------------------

pub fn temp_frames_root() -> PathBuf {
    std::env::temp_dir().join("forge-zero-anim-frames")
}

fn validate_frame_b64(raw: &str) -> Result<Vec<u8>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("收到空帧数据".to_string());
    }
    let payload = match trimmed.split_once(",") {
        Some((head, rest)) if head.starts_with("data:") => rest,
        _ => trimmed,
    };
    let bytes = B64
        .decode(payload.as_bytes())
        .map_err(|e| format!("帧数据不是有效的 base64：{}", e))?;
    if bytes.len() < 180 || bytes.len() > MAX_FRAME_BYTES {
        return Err(format!("帧大小异常（{} 字节）：一帧应在 180 字节到 {} MB 之间。", bytes.len(), MAX_FRAME_BYTES / 1_000_000));
    }
    let is_jpeg = bytes.len() > 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF;
    let is_png = bytes.len() > 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n";
    if !is_jpeg && !is_png {
        return Err("帧数据不是 JPEG / PNG 图片".to_string());
    }
    Ok(bytes)
}

pub fn write_frames_in(job_id: &str, start: usize, frames: &[String]) -> Result<Value, String> {
    if !is_safe_job_id(job_id) {
        return Err("导出任务编号无效：请重新点「导出 MP4」。".to_string());
    }
    if frames.is_empty() {
        return Err("没有收到画面帧：请重新点「导出 MP4」。".to_string());
    }
    if frames.len() > MAX_FRAMES_PER_BATCH {
        return Err(format!("单批帧数过多（{}，上限 {}）", frames.len(), MAX_FRAMES_PER_BATCH));
    }
    let dir = temp_frames_root().join(job_id);
    fs::create_dir_all(&dir).map_err(|e| format!("创建临时帧目录失败（{}）：{}", dir.display(), e))?;
    for (i, raw) in frames.iter().enumerate() {
        let bytes = validate_frame_b64(raw).map_err(|e| format!("第 {} 帧无效：{}", start + i, e))?;
        let path = dir.join(format!("frame_{:05}.jpg", start + i));
        fs::write(&path, &bytes).map_err(|e| format!("写入第 {} 帧失败：{}；请检查磁盘空间。", start + i, e))?;
    }
    Ok(json!({ "ok": true, "written": frames.len(), "next": start + frames.len() }))
}

fn run_cmd_timeout(mut cmd: Command, timeout: Duration) -> Result<(bool, String, String), String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("启动外部进程失败：{}", e))?;
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(ref mut r) = out_pipe {
            let _ = r.read_to_string(&mut buf);
        }
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(ref mut r) = err_pipe {
            let _ = r.read_to_string(&mut buf);
        }
        buf
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if started.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    return Err(format!("外部进程超时（{} 秒），已终止", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("等待外部进程失败：{}", e));
            }
        }
    };
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    Ok((status.success(), out, err))
}

/// 校验 ffprobe 读到的视频参数（单测直接调这个纯函数）。
pub fn judge_video_meta(
    probe: &Value,
    exp_width: u32,
    exp_height: u32,
    exp_frames: usize,
    exp_duration: f64,
) -> Vec<String> {
    let mut issues = Vec::new();
    let width = probe
        .pointer("/streams/0/width")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let height = probe
        .pointer("/streams/0/height")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let stream_dur = probe
        .pointer("/streams/0/duration")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok());
    let fmt_dur = probe
        .pointer("/format/duration")
        .and_then(|v| v.as_str())
        .and_then(|s| s.parse::<f64>().ok());
    if width == 0 || height == 0 {
        issues.push("视频参数读取失败（缺少宽高）".to_string());
    } else {
        if width != exp_width || height != exp_height {
            issues.push(format!(
                "视频尺寸不符：期望 {}×{}，实际 {}×{}",
                exp_width, exp_height, width, height
            ));
        }
    }
    let dur = stream_dur.or(fmt_dur).unwrap_or(0.0);
    let exp_dur = exp_frames as f64 / probe
        .pointer("/streams/0/r_frame_rate")
        .and_then(|v| v.as_str())
        .and_then(parse_rational)
        .unwrap_or_else(|| if exp_duration > 0.0 { exp_frames as f64 / exp_duration } else { 24.0 });
    let tol = (exp_dur * 0.06).max(0.35);
    if dur <= 0.0 {
        issues.push("视频时长读取失败".to_string());
    } else if (dur - exp_dur).abs() > tol {
        issues.push(format!("视频时长不符：期望约 {:.2}s，实际 {:.2}s", exp_dur, dur));
    }
    issues
}

fn parse_rational(s: &str) -> Option<f64> {
    let (a, b) = s.split_once('/')?;
    let n: f64 = a.trim().parse().ok()?;
    let d: f64 = b.trim().parse().ok()?;
    if d == 0.0 || !n.is_finite() || !d.is_finite() {
        return None;
    }
    Some(n / d)
}

fn probe_video(file: &Path) -> Result<Value, String> {
    let ffprobe = crate::video_tool::find_ffprobe()
        .ok_or_else(|| "本机没有 ffprobe，无法校验导出视频".to_string())?;
    let mut cmd = Command::new(&ffprobe);
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height,nb_frames,r_frame_rate,duration:format=duration,size",
        "-of",
        "json",
    ])
    .arg(file);
    let (ok, out, err) = run_cmd_timeout(cmd, Duration::from_secs(30))?;
    if !ok {
        return Err(format!("ffprobe 读取视频失败：{}", clip_chars(&err, 200)));
    }
    serde_json::from_str(&out).map_err(|e| format!("ffprobe 输出无法解析：{}", e))
}

fn unique_export_path(dir: &Path, name: &str) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let stem = format!("{}-{}", sanitize_filename(name), stamp);
    let mut path = dir.join(format!("{}.mp4", stem));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{}-{}.mp4", stem, n));
        n += 1;
    }
    path
}

pub fn encode_video_in(
    root: &Path,
    dir_arg: &str,
    job_id: &str,
    fps: u32,
    frame_count: usize,
    width: u32,
    height: u32,
    duration: f64,
) -> Result<Value, String> {
    let dir = resolve_work_dir(root, dir_arg)?;
    if !is_safe_job_id(job_id) {
        return Err("导出任务编号无效：请重新点「导出 MP4」。".to_string());
    }
    if frame_count == 0 || frame_count > MAX_EXPORT_FRAMES {
        return Err(format!("帧数异常（{}）：请重新点「导出 MP4」。", frame_count));
    }
    let fps = normalize_fps(fps);
    let frames_dir = temp_frames_root().join(job_id);
    for i in 0..frame_count {
        let p = frames_dir.join(format!("frame_{:05}.jpg", i));
        if !p.is_file() {
            return Err(format!(
                "逐帧画面不完整（缺少第 {} 帧，共 {} 帧）：请回到预览重新点「导出 MP4」。",
                i + 1,
                frame_count
            ));
        }
    }
    let ffmpeg = crate::video_tool::find_ffmpeg().ok_or_else(|| {
        "本机没有检测到 ffmpeg，无法把逐帧画面编码成 MP4：请先安装 ffmpeg（macOS：brew install ffmpeg；Windows：winget install ffmpeg），装好后再点「导出 MP4」。".to_string()
    })?;
    let mut meta = load_meta(&dir)?;
    let exports_dir = dir.join("exports");
    fs::create_dir_all(&exports_dir)
        .map_err(|e| format!("创建导出目录失败（{}）：{}", exports_dir.display(), e))?;
    let out_path = unique_export_path(&exports_dir, &meta.name);
    let pattern = frames_dir.join("frame_%05d.jpg");
    let mut cmd = Command::new(&ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-framerate", &fps.to_string()])
        .arg("-i")
        .arg(&pattern)
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-movflags",
            "+faststart",
            "-an",
        ])
        .arg(&out_path);
    let run = run_cmd_timeout(cmd, Duration::from_secs(FFMPEG_TIMEOUT_SECS));
    // 无论成败都清理本工具自己的临时帧目录（只删 temp 下本任务目录）
    let _ = fs::remove_dir_all(&frames_dir);
    let (ok, _out, err) = match run {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_file(&out_path);
            return Err(format!("ffmpeg 编码失败：{}；请重新点「导出 MP4」。", e));
        }
    };
    if !ok || !out_path.is_file() {
        let _ = fs::remove_file(&out_path);
        return Err(format!(
            "ffmpeg 编码失败：{}；请重新点「导出 MP4」，仍然失败可在终端运行 `ffmpeg -version` 检查安装。",
            clip_chars(&tail_chars(&err, 400), 400)
        ));
    }
    let size_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
    let mut issues: Vec<String> = Vec::new();
    let mut dur_sec = 0.0f64;
    match probe_video(&out_path) {
        Ok(probe) => {
            issues.extend(judge_video_meta(&probe, width, height, frame_count, duration).into_iter().map(|s| format!("{}", s)));
            dur_sec = probe
                .pointer("/streams/0/duration")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| {
                    probe
                        .pointer("/format/duration")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<f64>().ok())
                })
                .unwrap_or(0.0);
        }
        Err(e) => {
            issues.push(format!("未能用 ffprobe 校验视频参数：{}", e));
        }
    }
    if size_bytes < 12_000 {
        issues.push(format!("导出文件太小（{} 字节），可能编码失败", size_bytes));
    }
    let verified = issues.is_empty();
    let record = json!({
        "path": out_path.to_string_lossy().to_string(),
        "file": out_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        "sizeBytes": size_bytes,
        "durationSec": dur_sec,
        "width": width,
        "height": height,
        "fps": fps,
        "frames": frame_count,
        "verified": verified,
        "issues": issues,
        "createdAt": now_str(),
    });
    meta.exports.push(record.clone());
    if meta.exports.len() > 10 {
        let drop = meta.exports.len() - 10;
        meta.exports.drain(0..drop);
    }
    meta.status = "exported".to_string();
    meta.updated_at = now_str();
    save_meta(&dir, &meta)?;
    Ok(json!({
        "ok": verified,
        "verified": verified,
        "issues": record["issues"],
        "path": record["path"],
        "file": record["file"],
        "sizeBytes": size_bytes,
        "durationSec": dur_sec,
        "width": width,
        "height": height,
        "frames": frame_count,
        "work": work_summary(&meta, &dir),
    }))
}

// ---------------------------------------------------------------------------
// 单测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-zero-anim-{}-{}", tag, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn aspects_styles_materials_are_validated() {
        assert_eq!(aspect_dims("16:9"), Some(("16:9", 1280, 720)));
        assert_eq!(aspect_dims("9:16"), Some(("9:16", 720, 1280)));
        assert_eq!(aspect_dims("1:1"), Some(("1:1", 960, 960)));
        assert_eq!(aspect_dims("4:3"), None);
        assert_eq!(normalize_style("papercraft"), Some("papercraft"));
        assert_eq!(normalize_style("craft"), Some("craft"));
        assert_eq!(normalize_style("unknown"), None);
        assert_eq!(normalize_material("felt"), "felt");
        assert_eq!(normalize_material("nope"), "clay");
        assert_eq!(normalize_duration(100.0), 30.0);
        assert_eq!(normalize_duration(0.0), 10.0);
        assert_eq!(normalize_fps(0), 24);
        assert_eq!(normalize_fps(5), 12);
        assert_eq!(normalize_fps(90), 60);
        assert_eq!(style_label("craft"), "手作定格");
        assert_eq!(material_label("tin"), "铁皮玩具");
    }

    #[test]
    fn names_and_filenames_are_safe() {
        assert_eq!(derive_name("  秋天的森林里，小狐狸沿着小路回家\n第二行"), "秋天的森林里，小狐狸沿着小路回家");
        let long = derive_name("一二三四五六七八九十一二三四五六七八九十");
        assert!(long.ends_with('…'));
        assert_eq!(long.chars().count(), 19);
        assert_eq!(derive_name("   "), "未命名动画");
        assert_eq!(sanitize_filename("小狐狸的秋日归途 / part 1"), "小狐狸的秋日归途-part-1");
        assert_eq!(sanitize_filename("///"), "animation");
        assert!(is_safe_job_id("za-abc_123"));
        assert!(!is_safe_job_id("../evil"));
        assert!(!is_safe_job_id("abc"));
    }

    #[test]
    fn static_scene_checks_catch_problems_and_accept_examples() {
        assert!(validate_scene_js("", "papercraft")[0].contains("还没有生成"));
        assert!(validate_scene_js("ForgeCraft.define({})", "papercraft").iter().any(|s| s.contains("ForgePaper.define")));
        assert!(validate_scene_js("ForgePaper.define({})", "craft").iter().any(|s| s.contains("ForgeCraft.define")));
        let ext = "const img = new Image(); img.src = \"https://example.com/a.png\";\nForgePaper.define({});";
        assert!(validate_scene_js(ext, "papercraft").iter().any(|s| s.contains("外部网络资源")));
        let rnd = "ForgePaper.define({ seed: Math.random() });";
        assert!(validate_scene_js(rnd, "papercraft").iter().any(|s| s.contains("Math.random")));
        let todo = "// TODO 补完\nForgePaper.define({});";
        assert!(validate_scene_js(todo, "papercraft").iter().any(|s| s.contains("TODO")));
        assert!(validate_scene_js(EXAMPLE_PAPER_JS, "papercraft").is_empty(), "{:?}", validate_scene_js(EXAMPLE_PAPER_JS, "papercraft"));
        assert!(validate_scene_js(EXAMPLE_CRAFT_JS, "craft").is_empty(), "{:?}", validate_scene_js(EXAMPLE_CRAFT_JS, "craft"));
    }

    #[test]
    fn assemble_html_inlines_assets_with_csp() {
        let html = assemble_html("ForgePaper.define({ title: \"</script><x>\" });");
        assert!(html.contains("Content-Security-Policy"), "应注入 CSP");
        assert!(html.contains("connect-src 'none'"), "应禁止网络连接");
        assert!(html.contains("script-src 'unsafe-inline'"), "应允许内联脚本");
        assert!(!html.contains(r#"src="engines/"#), "引擎应内联而不是外链");
        assert!(!html.contains(r#"src="scene.js""#), "scene.js 应内联");
        assert!(html.contains("<\\/script><x>"), "内联脚本中的 </script 应转义");
        assert!(html.contains("window.ForgeAnim") || html.contains("__FORGE_ANIM_RUNTIME__"));
        assert!(html.contains("ForgePaper"));
        assert!(html.contains("ForgeCraft"));
        assert!(html.matches("<script>").count() >= 4, "运行时应被拆成独立 script 块");
    }

    #[test]
    fn chat_prompt_has_zero_gen_rules_and_spec() {
        let mut meta = WorkMeta::default();
        meta.style = "craft".to_string();
        meta.material = "felt".to_string();
        meta.width = 720;
        meta.height = 1280;
        meta.duration = 8.0;
        meta.fps = 30;
        let prompt = build_chat_prompt(&meta, "小兔子种花", "new");
        assert!(prompt.contains("零生图"));
        assert!(prompt.contains("ForgeCraft.define"));
        assert!(prompt.contains("width=720"));
        assert!(prompt.contains("height=1280"));
        assert!(prompt.contains("fps=30"));
        assert!(prompt.contains("duration=8"));
        assert!(prompt.contains("ENGINE_API.md"));
        assert!(prompt.contains("examples/craft-example.js"));
        assert!(prompt.contains("node --check scene.js"));
        assert!(prompt.contains("小兔子种花"));
        let repair = build_chat_prompt(&meta, "- 画面接近空白（6/6 帧）", "repair");
        assert!(repair.contains("自检发现的失败项"));
        assert!(repair.contains("画面接近空白"));
        let edit = build_chat_prompt(&meta, "把结尾改成下雪", "edit");
        assert!(edit.contains("用户修改意见"));
        assert!(edit.contains("把结尾改成下雪"));
        let paper = build_chat_prompt(&WorkMeta::default(), "秋天森林", "new");
        assert!(paper.contains("ForgePaper.define"));
        assert!(paper.contains("examples/papercraft-example.js"));
        assert!(paper.contains("width=1280"));
    }

    #[test]
    fn storyboard_title_is_derived() {
        assert_eq!(derive_storyboard_title("# 《小狐狸的秋日归途》\n正文"), Some("小狐狸的秋日归途".to_string()));
        assert_eq!(derive_storyboard_title("\n## 二级标题\n# 真正的标题"), Some("真正的标题".to_string()));
        assert_eq!(derive_storyboard_title("没有标题"), None);
    }

    #[test]
    fn create_read_check_and_list_work_in_temp_root() {
        let root = temp_root("work");
        let prompt = "秋天的森林里，小狐狸沿着小路回家";
        let created = create_work_in(&root, prompt, "papercraft", "16:9", 10.0, 24, None).unwrap();
        let dir = PathBuf::from(created["dir"].as_str().unwrap());
        assert!(dir.join("work.json").is_file());
        assert!(dir.join("engines/forge-papercraft.js").is_file());
        assert!(dir.join("ENGINE_API.md").is_file());
        assert!(dir.join("index.html").is_file());
        assert!(!dir.join("scene.js").exists());
        let meta = load_meta(&dir).unwrap();
        assert_eq!(meta.style, "papercraft");
        assert_eq!(meta.width, 1280);
        assert_eq!(meta.name, derive_name(prompt));
        assert!(meta.auto_name);

        // 还没有 scene.js：返回 hasScene=false 与提示
        let read0 = read_work_in(&root, dir.to_str().unwrap()).unwrap();
        assert_eq!(read0["hasScene"], false);
        assert!(read0["issues"][0].as_str().unwrap().contains("还没有生成"));

        // 写入示例场景 + 分镜
        fs::write(dir.join("scene.js"), EXAMPLE_PAPER_JS).unwrap();
        fs::write(dir.join("storyboard.md"), "# 《小狐狸的秋日归途》\n").unwrap();
        let read1 = read_work_in(&root, dir.to_str().unwrap()).unwrap();
        assert_eq!(read1["hasScene"], true);
        assert!(read1["issues"].as_array().unwrap().is_empty());
        let html = read1["html"].as_str().unwrap();
        assert!(html.contains("ForgePaper.define"));
        assert!(html.contains("Content-Security-Policy"));
        assert_eq!(read1["storyboard"].as_str().unwrap().contains("小狐狸"), true);

        // 自检结果落盘
        let saved = save_check_in(&root, dir.to_str().unwrap(), &json!({
            "ok": true, "issues": [], "summary": "画面非空白 · 有运动", "metrics": { "std": 30.5, "maxDiff": 18.2 }
        })).unwrap();
        assert_eq!(saved["work"]["check"]["ok"], true);
        assert_eq!(saved["work"]["check"]["summary"], "画面非空白 · 有运动");
        let meta2 = load_meta(&dir).unwrap();
        assert_eq!(meta2.check.as_ref().unwrap()["ok"], true);

        // 列表
        let works = list_works_at(&root);
        assert_eq!(works.len(), 1);
        assert_eq!(works[0]["style"], "papercraft");

        // 拒绝根目录之外的路径
        let outside = temp_root("outside");
        let err = resolve_work_dir(&root, outside.to_str().unwrap()).unwrap_err();
        assert!(err.contains("拒绝访问"));
        let err2 = resolve_work_dir(&root, "").unwrap_err();
        assert!(err2.contains("没有指定作品目录"));
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn create_craft_work_uses_material_and_rejects_bad_input() {
        let root = temp_root("craft");
        assert!(create_work_in(&root, "  ", "craft", "16:9", 8.0, 24, None).is_err());
        assert!(create_work_in(&root, "x", "bad", "16:9", 8.0, 24, None).is_err());
        assert!(create_work_in(&root, "x", "craft", "4:3", 8.0, 24, None).is_err());
        let created = create_work_in(&root, "企鹅煎蛋", "craft", "9:16", 8.0, 30, Some("felt")).unwrap();
        let meta = load_meta(Path::new(created["dir"].as_str().unwrap())).unwrap();
        assert_eq!(meta.style, "craft");
        assert_eq!(meta.material, "felt");
        assert_eq!(meta.aspect, "9:16");
        assert_eq!(meta.width, 720);
        assert_eq!(meta.height, 1280);
        assert_eq!(meta.fps, 30);
        assert_eq!(created["work"]["materialLabel"], "羊毛毡");
        // papercraft 忽略材质
        let p = create_work_in(&root, "森林", "papercraft", "1:1", 10.0, 24, Some("felt")).unwrap();
        let pm = load_meta(Path::new(p["dir"].as_str().unwrap())).unwrap();
        assert_eq!(pm.material, "");
        assert_eq!(pm.width, 960);
        assert_eq!(pm.height, 960);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn frames_validation_and_writing() {
        let job = format!("test-{}", "abc123");
        // 最小合法 JPEG：SOI + 填充 + EOI
        let mut fake = vec![0xFFu8, 0xD8, 0xFF, 0xE0];
        fake.extend_from_slice(&vec![0u8; 300]);
        fake.extend_from_slice(&[0xFF, 0xD9]);
        let b64 = format!("data:image/jpeg;base64,{}", B64.encode(&fake));
        assert!(validate_frame_b64("not-base64!!").is_err());
        assert!(validate_frame_b64(&B64.encode(b"tiny")).is_err());
        let good = validate_frame_b64(&b64).unwrap();
        assert_eq!(good.len(), fake.len());
        let res = write_frames_in(&job, 3, &[b64.clone(), b64.clone()]).unwrap();
        assert_eq!(res["written"], 2);
        assert_eq!(res["next"], 5);
        assert!(temp_frames_root().join(&job).join("frame_00003.jpg").is_file());
        assert!(temp_frames_root().join(&job).join("frame_00004.jpg").is_file());
        assert!(write_frames_in("../bad", 0, &[b64.clone()]).is_err());
        assert!(write_frames_in(&job, 0, &[]).is_err());
        let _ = fs::remove_dir_all(temp_frames_root().join(&job));
    }

    #[test]
    fn ffprobe_judgement_reports_mismatches() {
        let good = json!({
            "streams": [{ "width": 1280, "height": 720, "r_frame_rate": "24/1", "duration": "10.0" }],
            "format": { "duration": "10.01", "size": "123456" }
        });
        assert!(judge_video_meta(&good, 1280, 720, 240, 10.0).is_empty());
        let wrong_size = json!({
            "streams": [{ "width": 720, "height": 1280, "r_frame_rate": "24/1", "duration": "10.0" }],
            "format": { "duration": "10.0" }
        });
        let issues = judge_video_meta(&wrong_size, 1280, 720, 240, 10.0);
        assert!(issues.iter().any(|s| s.contains("尺寸不符")));
        let short = json!({
            "streams": [{ "width": 1280, "height": 720, "r_frame_rate": "24/1", "duration": "4.0" }],
            "format": { "duration": "4.0" }
        });
        let issues2 = judge_video_meta(&short, 1280, 720, 240, 10.0);
        assert!(issues2.iter().any(|s| s.contains("时长不符")));
    }

    #[test]
    fn export_path_is_unique_and_sanitized() {
        let root = temp_root("export");
        let p1 = unique_export_path(&root, "小狐狸的秋日归途");
        assert!(p1.file_name().unwrap().to_string_lossy().starts_with("小狐狸的秋日归途-"));
        assert!(p1.file_name().unwrap().to_string_lossy().ends_with(".mp4"));
        fs::write(&p1, b"x").unwrap();
        let p2 = unique_export_path(&root, "小狐狸的秋日归途");
        assert_ne!(p1, p2);
        assert!(p2.file_name().unwrap().to_string_lossy().contains("-2.mp4"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn encode_rejects_missing_frames_before_touching_ffmpeg() {
        let root = temp_root("encode");
        let created = create_work_in(&root, "海边灯塔", "papercraft", "16:9", 6.0, 24, None).unwrap();
        let dir = created["dir"].as_str().unwrap().to_string();
        let err = encode_video_in(&root, &dir, "job-missing-1", 24, 10, 1280, 720, 6.0).unwrap_err();
        assert!(err.contains("逐帧画面不完整"), "{}", err);
        let err2 = encode_video_in(&root, &dir, "../bad", 24, 10, 1280, 720, 6.0).unwrap_err();
        assert!(err2.contains("导出任务编号无效"), "{}", err2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn encode_video_with_real_ffmpeg_when_available() {
        let Some(ffmpeg) = crate::video_tool::find_ffmpeg() else {
            return; // 本机没有 ffmpeg 时跳过（应用内会给出明确安装提示）
        };
        let root = temp_root("encode-real");
        let created = create_work_in(&root, "海边灯塔", "papercraft", "16:9", 3.0, 12, None).unwrap();
        let dir = created["dir"].as_str().unwrap().to_string();
        let job = format!("test-real-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let frames_dir = temp_frames_root().join(&job);
        fs::create_dir_all(&frames_dir).unwrap();
        let ok = Command::new(&ffmpeg)
            .args([
                "-y", "-hide_banner", "-loglevel", "error", "-f", "lavfi",
                "-i", "testsrc=size=320x180:rate=12", "-frames:v", "12", "-start_number", "0",
            ])
            .arg(frames_dir.join("frame_%05d.jpg"))
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "应能用本机 ffmpeg 生成测试帧");
        let res = encode_video_in(&root, &dir, &job, 12, 12, 320, 180, 1.0).unwrap();
        assert_eq!(res["ok"], true, "{}", res);
        assert_eq!(res["verified"], true, "{}", res);
        assert_eq!(res["frameCount"], Value::Null);
        assert_eq!(res["frames"], 12);
        let out_path = PathBuf::from(res["path"].as_str().unwrap());
        assert!(out_path.is_file(), "应写出 MP4: {}", out_path.display());
        let size = fs::metadata(&out_path).unwrap().len();
        assert!(size > 12_000, "MP4 应大于 12KB，实际 {}", size);
        let meta = load_meta(Path::new(&dir)).unwrap();
        assert_eq!(meta.exports.len(), 1);
        assert_eq!(meta.exports[0]["verified"], true);
        assert_eq!(meta.status, "exported");
        assert!(!frames_dir.exists(), "导出完成后应清理本工具自己的临时帧目录");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "live：调用本机 Claude CLI 真实生成（耗时 / 消耗额度），手动运行 cargo test --lib zero_anim::tests::live_claude -- --ignored --nocapture"]
    fn live_claude_generates_papercraft_scene() {
        let root = temp_root("live");
        let req = "秋天的森林里，小狐狸沿着小路回家，路过木桥和亮灯的小屋，天色从白天变成夜晚，最后在星空下围着篝火露营";
        let created = create_work_in(&root, req, "papercraft", "16:9", 8.0, 24, None).unwrap();
        let dir = PathBuf::from(created["dir"].as_str().unwrap());
        let meta = load_meta(&dir).unwrap();
        let prompt = build_chat_prompt(&meta, req, "new");
        let claude = crate::claude_runner::find_claude(None).expect("需要本机 claude CLI");
        let extra = vec!["Bash(node:*)".to_string()];
        let (_sid, reply) = crate::claude_runner::run_chat_agent(
            &claude,
            &dir.to_string_lossy(),
            &prompt,
            None,
            None,
            &extra,
            &|_| {},
        )
        .unwrap();
        eprintln!("REPLY:\n{}", tail_chars(&reply, 800));
        let scene = fs::read_to_string(dir.join("scene.js")).unwrap_or_default();
        let issues = validate_scene_js(&scene, "papercraft");
        eprintln!("SCENE_BYTES={} ISSUES={:?}", scene.len(), issues);
        eprintln!("WORK_DIR={}", dir.display());
        assert!(scene.trim().len() > 200, "Claude 应写出 scene.js");
        assert!(issues.is_empty(), "静态检查应通过: {:?}", issues);
        // 留在临时目录方便人工检查（不删）
        eprintln!("KEEP_WORK_DIR={}", dir.display());
    }

    #[test]
    #[ignore = "live：调用本机 Claude CLI 真实生成（耗时 / 消耗额度），手动运行 cargo test --lib zero_anim::tests::live_claude_generates_craft -- --ignored --nocapture"]
    fn live_claude_generates_craft_scene() {
        let root = temp_root("live-craft");
        let req = "黏土小企鹅在厨房煎太阳蛋，它开心地挥手、跳起来，最后蛋煎好了和小鸡一起庆祝";
        let created = create_work_in(&root, req, "craft", "16:9", 6.0, 24, Some("clay")).unwrap();
        let dir = PathBuf::from(created["dir"].as_str().unwrap());
        let meta = load_meta(&dir).unwrap();
        let prompt = build_chat_prompt(&meta, req, "new");
        let claude = crate::claude_runner::find_claude(None).expect("需要本机 claude CLI");
        let extra = vec!["Bash(node:*)".to_string()];
        let (_sid, reply) = crate::claude_runner::run_chat_agent(
            &claude,
            &dir.to_string_lossy(),
            &prompt,
            None,
            None,
            &extra,
            &|_| {},
        )
        .unwrap();
        eprintln!("REPLY:\n{}", tail_chars(&reply, 600));
        let scene = fs::read_to_string(dir.join("scene.js")).unwrap_or_default();
        let issues = validate_scene_js(&scene, "craft");
        eprintln!("SCENE_BYTES={} ISSUES={:?}", scene.len(), issues);
        eprintln!("KEEP_WORK_DIR={}", dir.display());
        assert!(scene.trim().len() > 150, "Claude 应写出 scene.js");
        assert!(issues.is_empty(), "静态检查应通过: {:?}", issues);
    }

    #[test]
    fn embedded_engines_are_sane_sizes() {
        assert!(RUNTIME_JS.len() > 8_000 && RUNTIME_JS.contains("forge:probe-result"));
        assert!(PAPERCRAFT_JS.len() > 30_000 && PAPERCRAFT_JS.contains("ForgePaper"));
        assert!(CRAFT_JS.len() > 20_000 && CRAFT_JS.contains("ForgeCraft"));
        assert!(ENGINE_API_MD.contains("ForgePaper.define") && ENGINE_API_MD.contains("ForgeCraft.define"));
        assert!(INDEX_TEMPLATE.contains("forge-anim-runtime.js"));
    }
}
