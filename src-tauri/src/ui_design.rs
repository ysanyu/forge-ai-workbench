//! UI 设计稿：蓝湖 / CoDesign / Figma 三种来源，经各自的 MCP 让 Claude 分析并"一键复刻"进项目。
//!
//! 产物落在 `<project>/.forge/ui/` 下：
//! - `analysis.md`：Claude 读设计稿 / 原型后写出的结构化分析（页面、组件、设计令牌、还原要点）
//! - `designs/<page>.html`：按项目 UI 规范重绘的静态 UI 设计稿（原型转 UI 时生成）
//! - `replica.md`：一键复刻的结果说明（改了哪些文件、怎么跑）
//! - `meta.json`：来源、类型、绑定项目、更新时间
//!
//! MCP 配置只在调用期间落到 `.forge/ui/mcp-<kind>.json`，结束即删，令牌不长期留在项目里。

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const UI_REL: &str = ".forge/ui";
const ANALYSIS_REL: &str = ".forge/ui/analysis.md";
const REPLICA_REL: &str = ".forge/ui/replica.md";
const META_REL: &str = ".forge/ui/meta.json";
/// 分析阶段顺带产出的页面清单，前端据此让用户勾选复刻范围
const PAGES_REL: &str = ".forge/ui/pages.json";
/// 每页一张预览图；只存应用产物，跟着 `.forge/` 一起被 git 忽略
const PAGES_DIR_REL: &str = ".forge/ui/pages";
/// 按 UI 规范重绘的设计稿；与原型 iframe 不同，这里才是「原型 → UI」的产物
const DESIGNS_DIR_REL: &str = ".forge/ui/designs";
/// 页面级任务状态（未复刻 / 已复刻 / 已修改），由 Forge 维护，不交给 Claude 改
const STATUS_REL: &str = ".forge/ui/page-status.json";
/// 单张预览图上限，和对话截图保持一致
pub const MAX_PAGE_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
/// 单页设计稿 HTML 上限，避免把超大文件塞进 IPC
pub const MAX_DESIGN_BYTES: u64 = 2 * 1024 * 1024;


/// 用户选的 UI 来源：设计平台 lanhu / codesign / figma，或项目内原型 prototype。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiKind {
    Lanhu,
    Codesign,
    Figma,
    /// 从项目内已有的原型生成的 UI 设计页（不需要 MCP，预览走原型 iframe）
    Prototype,
}

impl UiKind {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_lowercase().as_str() {
            "lanhu" | "蓝湖" => Ok(UiKind::Lanhu),
            "codesign" | "co-design" | "腾讯设计" => Ok(UiKind::Codesign),
            "figma" => Ok(UiKind::Figma),
            "prototype" | "原型" => Ok(UiKind::Prototype),
            _ => Err(format!("不支持的 UI 类型: {}", s)),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            UiKind::Lanhu => "lanhu",
            UiKind::Codesign => "codesign",
            UiKind::Figma => "figma",
            UiKind::Prototype => "prototype",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            UiKind::Lanhu => "蓝湖",
            UiKind::Codesign => "CoDesign",
            UiKind::Figma => "Figma",
            UiKind::Prototype => "原型",
        }
    }

    /// MCP server 在配置里的 key，也决定预授权前缀 `mcp__<server>`。
    fn server(&self) -> &'static str {
        match self {
            UiKind::Lanhu => "lanhu",
            UiKind::Codesign => "codesign",
            UiKind::Figma => "figma",
            UiKind::Prototype => "prototype",
        }
    }

    /// 告诉 Claude 用哪些 MCP 工具读设计稿（各平台工具名不同）。
    fn tool_hint(&self) -> &'static str {
        match self {
            UiKind::Lanhu => "- 用 `lanhu_design`（mode=analyze）读取设计稿；需要切图时用 mode=slices，需要设计变量时用 mode=tokens。\n- 分享链接若是邀请链接，先用 `lanhu_resolve_invite` 解析。",
            UiKind::Codesign => "- 先 `list_artboards` 列出画板，再对目标画板 `get_artboard_spec` 读官方标注。\n- 需要视觉对照时用 `get_artboard_image`；需要素材时用 `download_slice`。\n- 若提示未登录，先调用 `codesign_login` 扫码登录，再重试。",
            UiKind::Figma => "- 用 `get_design_context` 读取选中画板的结构化数据，用 `get_variable_defs` 读设计变量。\n- 用 `get_screenshot` 做视觉对照。链接请指向具体 frame/node（Copy link to selection）。",
            UiKind::Prototype => "- 这是从项目内原型生成的 UI 设计页，不需要 MCP；直接读 `prototype/index.html` 与 `.forge/ui/analysis.md`。",
        }
    }

    /// 各平台怎么让「每页预览图」被 Forge 拿到。
    /// 不要在这里让 Claude 跑 curl / cp：`claude -p` 里没有放行任意 shell，
    /// MCP 自己落盘的图由 Forge 扫描，URL 由 Forge 下载。取不到就留空，绝不伪造。
    fn image_hint(&self) -> &'static str {
        match self {
            UiKind::Lanhu => {
                "- 蓝湖：`lanhu_design` 用 mode=analyze、include 至少含 `image`；返回里的 `image_url_mapping` 或设计图 URL 写进页面的 `imageUrl` 字段。\n  - 不要执行 `curl` / `cp` 等 Bash 命令，Forge 会自己下载这个 URL。拿不到 URL 就留空。"
            }
            UiKind::Codesign => {
                "- CoDesign：对每个画板调用 `get_artboard_image`（`download: true`），MCP 会把预览图落到项目 `.codesign-mcp/artifacts/` 下，Forge 会自动收集。\n  - 也可以把返回里的图片 URL 写进 `imageUrl`。不要执行 `cp` / `curl` 等 Bash 命令。"
            }
            UiKind::Figma => {
                "- Figma：对每个 frame 调用 `get_screenshot`；如果返回里带可下载 URL，就写进页面的 `imageUrl`。\n  - 不要执行 `curl` / `cp` 等 Bash 命令；只返回图片内容、没有 URL 时留空 `imageUrl`，Forge 会提供上传兜底。"
            }
            UiKind::Prototype => {
                "- 原型转 UI 不需要图片 URL：UI 页会直接用 `prototype/index.html` + 页面路由做 iframe 预览。\n  - 用户也可以之后上传截图替换成静态图。"
            }
        }
    }
}

/// 返回给前端的 UI 面板状态。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiState {
    pub has_analysis: bool,
    pub has_replica: bool,
    pub kind: String,
    pub kind_label: String,
    pub link: String,
    pub updated_at: String,
    pub analysis_path: String,
    pub replica_path: String,
    /// 上次分析耗时（毫秒，0 = 没记录）——左侧项目列表要显示它
    #[serde(default)]
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct UiMeta {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    link: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    duration_ms: u64,
}

fn ui_dir(dir: &Path) -> PathBuf {
    dir.join(UI_REL)
}
fn analysis_path(dir: &Path) -> PathBuf {
    dir.join(ANALYSIS_REL)
}
fn replica_path(dir: &Path) -> PathBuf {
    dir.join(REPLICA_REL)
}
fn meta_path(dir: &Path) -> PathBuf {
    dir.join(META_REL)
}
fn mcp_path(dir: &Path, kind: UiKind) -> PathBuf {
    ui_dir(dir).join(format!("mcp-{}.json", kind.as_str()))
}
fn pages_dir(dir: &Path) -> PathBuf {
    dir.join(PAGES_DIR_REL)
}

fn designs_dir(dir: &Path) -> PathBuf {
    dir.join(DESIGNS_DIR_REL)
}

/// 某一页设计稿相对 `.forge/ui/` 的路径。
pub fn design_rel(name: &str) -> String {
    format!("designs/{}.html", slug(name))
}

fn design_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(UI_REL).join(design_rel(name))
}

/// 读取某一页的设计稿 HTML（供前端 iframe 渲染）。
pub fn read_design(dir: &Path, index: usize) -> Result<String, String> {
    let pages = pages_with_status(dir);
    let page = pages
        .get(index)
        .ok_or_else(|| format!("页面序号 {} 不存在", index))?;
    if page.design.trim().is_empty() {
        return Err("这一页还没有生成 UI 设计稿，请先点「生成 UI 设计稿」".to_string());
    }
    let p = design_path(dir, &page.name);
    let meta = fs::metadata(&p).map_err(|e| format!("读取设计稿失败: {}", e))?;
    if meta.len() > MAX_DESIGN_BYTES {
        return Err(format!(
            "设计稿文件太大（{:.1} MB），请精简到 {} MB 以内",
            meta.len() as f64 / 1024.0 / 1024.0,
            MAX_DESIGN_BYTES / 1024 / 1024
        ));
    }
    let html = fs::read_to_string(&p).map_err(|e| format!("读取设计稿失败: {}", e))?;
    // 设计稿预览走 data:text/html iframe，没有可解析的 base；把小游戏美术资产的
    // 相对路径改写成本地资源协议地址，离线预览也能显示而不裂图（不改磁盘上的设计稿）。
    Ok(crate::game_asset_library::rewrite_local_asset_previews(dir, &html))
}
fn status_path(dir: &Path) -> PathBuf {
    dir.join(STATUS_REL)
}

fn read_status(dir: &Path) -> StatusFile {
    fs::read_to_string(status_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_status(dir: &Path, status: &StatusFile) -> Result<(), String> {
    let p = status_path(dir);
    fs::create_dir_all(p.parent().unwrap()).map_err(|e| format!("创建 UI 目录失败: {}", e))?;
    fs::write(
        &p,
        serde_json::to_string_pretty(status).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("保存页面状态失败: {}", e))
}

/// 页面名转成安全的文件名片段。保留中英文与数字，其余压成单个 `-`。
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "page".to_string()
    } else {
        out.chars().take(40).collect()
    }
}

/// 只接受 `.forge/ui/` 内的相对路径，防止 pages.json 里写 `../../x` 越界读文件。
fn image_abs(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.trim().trim_start_matches("./");
    if rel.is_empty() {
        return None;
    }
    let root = ui_dir(dir).canonicalize().ok()?;
    let p = ui_dir(dir).join(rel);
    let canon = p.canonicalize().ok()?;
    if canon.starts_with(&root) && canon.is_file() {
        Some(canon)
    } else {
        None
    }
}

fn mime_for_ext(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "image/png",
    }
}

/// 把页面清单与 Forge 维护的状态合并成前端视图。
pub fn pages_with_status(dir: &Path) -> Vec<UiPageInfo> {
    let status = read_status(dir);
    pages(dir)
        .into_iter()
        .map(|p| {
            let st = status.pages.get(&p.name).cloned().unwrap_or_default();
            // 用户上传/替换的图存 status，优先于 pages.json 里的分析产物
            let image = if !st.image.trim().is_empty() {
                normalize_image_rel(&st.image)
            } else {
                normalize_image_rel(&p.image)
            };
            let design = if non_empty(&design_path(dir, &p.name)) {
                design_rel(&p.name)
            } else {
                String::new()
            };
            UiPageInfo {
                name: p.name,
                id: p.id,
                note: p.note,
                image,
                width: p.width,
                height: p.height,
                route: p.route.trim().to_string(),
                target: p.target.trim().to_string(),
                state: p.state.trim().to_string(),
                base_page: p.base_page.trim().to_string(),
                design,
                status: if st.status.is_empty() {
                    "todo".to_string()
                } else {
                    st.status
                },
                updated_at: st.updated_at,
                report: st.report,
            }
        })
        .collect()
}

fn normalize_image_rel(rel: &str) -> String {
    rel.trim()
        .trim_start_matches("./")
        .trim_start_matches(".forge/ui/")
        .to_string()
}

/// 读一页的预览图，返回 data URL 给前端 `<img>`。
/// 图片只在应用产物目录内，大小有上限，避免把超大图塞进 IPC。
pub fn page_image_data_url(dir: &Path, index: usize) -> Result<String, String> {
    let pages = pages_with_status(dir);
    let page = pages
        .get(index)
        .ok_or_else(|| format!("页面序号 {} 不存在", index))?;
    if page.image.trim().is_empty() {
        return Err("这一页还没有预览图，可以上传或粘贴一张设计截图".to_string());
    }
    let p = image_abs(dir, &page.image)
        .ok_or_else(|| "预览图不存在或路径不合法，请重新上传".to_string())?;
    let meta = fs::metadata(&p).map_err(|e| format!("读取预览图失败: {}", e))?;
    if meta.len() > MAX_PAGE_IMAGE_BYTES {
        return Err(format!(
            "预览图太大（{:.1} MB），请压缩到 {} MB 以内",
            meta.len() as f64 / 1024.0 / 1024.0,
            MAX_PAGE_IMAGE_BYTES / 1024 / 1024
        ));
    }
    let bytes = fs::read(&p).map_err(|e| format!("读取预览图失败: {}", e))?;
    Ok(format!(
        "data:{};base64,{}",
        mime_for_ext(&p),
        STANDARD.encode(bytes)
    ))
}

fn decode_image_data_url(data_url: &str) -> Result<(Vec<u8>, String), String> {
    let (meta, payload) = data_url
        .split_once(',')
        .ok_or_else(|| "图片数据格式不对，请重新粘贴".to_string())?;
    if !meta.starts_with("data:image/") {
        return Err("只支持图片（PNG / JPG / WebP）".to_string());
    }
    let ext = if meta.contains("jpeg") || meta.contains("jpg") {
        "jpg"
    } else if meta.contains("webp") {
        "webp"
    } else {
        "png"
    };
    let bytes = STANDARD
        .decode(payload.trim())
        .map_err(|e| format!("图片解码失败: {}", e))?;
    if bytes.is_empty() {
        return Err("图片是空的".to_string());
    }
    if bytes.len() as u64 > MAX_PAGE_IMAGE_BYTES {
        return Err(format!(
            "图片太大（{:.1} MB），请压缩到 {} MB 以内",
            bytes.len() as f64 / 1024.0 / 1024.0,
            MAX_PAGE_IMAGE_BYTES / 1024 / 1024
        ));
    }
    Ok((bytes, ext.to_string()))
}

/// 保存 / 替换某一页的预览图。`data_url` 来自粘贴，`source_path` 来自文件选择。
pub fn save_page_image(
    dir: &Path,
    index: usize,
    data_url: Option<&str>,
    source_path: Option<&str>,
) -> Result<Vec<UiPageInfo>, String> {
    let pages = pages(dir);
    let page = pages
        .get(index)
        .ok_or_else(|| format!("页面序号 {} 不存在", index))?;

    let (bytes, ext) = if let Some(src) = source_path.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(src);
        let meta = fs::metadata(&p).map_err(|e| format!("读取图片失败: {}", e))?;
        if !meta.is_file() {
            return Err("选中的不是文件".to_string());
        }
        if meta.len() > MAX_PAGE_IMAGE_BYTES {
            return Err(format!(
                "图片太大（{:.1} MB），请压缩到 {} MB 以内",
                meta.len() as f64 / 1024.0 / 1024.0,
                MAX_PAGE_IMAGE_BYTES / 1024 / 1024
            ));
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            return Err("只支持 PNG / JPG / WebP 图片".to_string());
        }
        let ext = if ext == "jpeg" { "jpg".to_string() } else { ext };
        (
            fs::read(&p).map_err(|e| format!("读取图片失败: {}", e))?,
            ext,
        )
    } else if let Some(du) = data_url {
        decode_image_data_url(du)?
    } else {
        return Err("没有收到图片数据".to_string());
    };

    let mut status = read_status(dir);
    let entry = status.pages.entry(page.name.clone()).or_default();
    // 替换时把旧图删掉，避免 pages/ 目录越堆越多
    if !entry.image.trim().is_empty() {
        if let Some(old) = image_abs(dir, &entry.image) {
            let _ = fs::remove_file(old);
        }
    }
    let target_name = format!("{:02}-{}.{}", index + 1, slug(&page.name), ext);
    let target_dir = pages_dir(dir);
    fs::create_dir_all(&target_dir).map_err(|e| format!("创建预览图目录失败: {}", e))?;
    let target = target_dir.join(&target_name);
    fs::write(&target, &bytes).map_err(|e| format!("保存预览图失败: {}", e))?;
    entry.image = format!("pages/{}", target_name);
    write_status(dir, &status)?;
    Ok(pages_with_status(dir))
}

fn walk_images(root: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 || out.len() >= 200 {
        return;
    }
    let Ok(rd) = fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_images(&p, depth + 1, out);
        } else if matches!(
            p.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "png" | "jpg" | "jpeg" | "webp"
        ) {
            out.push(p);
        }
    }
}

/// CoDesign MCP 在 `download=true` 时会把图落到项目 `.codesign-mcp/artifacts/`，
/// 这里按画板 id 匹配回页面，避免依赖 Claude 自己复制二进制。
fn harvest_codesign_artifacts(dir: &Path, pages: &[UiPage], status: &mut StatusFile) {
    let root = dir.join(".codesign-mcp").join("artifacts");
    if !root.is_dir() {
        return;
    }
    let mut files = Vec::new();
    walk_images(&root, 0, &mut files);
    files.sort();
    if files.is_empty() {
        return;
    }
    let target_dir = pages_dir(dir);
    let _ = fs::create_dir_all(&target_dir);
    for (i, p) in pages.iter().enumerate() {
        let entry = status.pages.entry(p.name.clone()).or_default();
        if !entry.image.trim().is_empty() && image_abs(dir, &entry.image).is_some() {
            continue;
        }
        if !p.image.trim().is_empty() && image_abs(dir, &p.image).is_some() {
            entry.image = normalize_image_rel(&p.image);
            continue;
        }
        let found = if !p.id.trim().is_empty() {
            files.iter().find(|f| {
                f.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(&p.id) || n.contains(&p.id))
                    .unwrap_or(false)
            })
        } else if files.len() == pages.len() {
            files.get(i)
        } else {
            None
        };
        if let Some(src) = found {
            let ext = src
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase();
            let name = format!("{:02}-{}.{}", i + 1, slug(&p.name), ext);
            if fs::copy(src, target_dir.join(&name)).is_ok() {
                entry.image = format!("pages/{}", name);
            }
        }
    }
}

/// 把项目 `.gitignore` 补上 `.codesign-mcp/`（MCP 运行产物，含登录态，不能进仓库）。
fn ensure_codesign_ignored(dir: &Path) {
    let gi = dir.join(".gitignore");
    let cur = fs::read_to_string(&gi).unwrap_or_default();
    if cur
        .lines()
        .any(|l| l.trim().trim_end_matches('/') == ".codesign-mcp")
    {
        return;
    }
    let mut next = cur;
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    next.push_str(".codesign-mcp/\n");
    let _ = fs::write(&gi, next);
}

/// Forge 自己下载平台预览图。Claude 只负责把 URL 写进 pages.json，
/// 这样 `claude -p` 就不需要放行 curl / cp 之类的任意 shell 命令。
fn download_preview_image(
    dir: &Path,
    index: usize,
    page_name: &str,
    url: &str,
    cookie: &str,
) -> Option<String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .ok()?;
    let mut req = client.get(url);
    if !cookie.trim().is_empty() {
        req = req.header(reqwest::header::COOKIE, cookie.trim());
    }
    let resp = req.send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_PAGE_IMAGE_BYTES {
            return None;
        }
    }
    let mime = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = resp.bytes().ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_PAGE_IMAGE_BYTES {
        return None;
    }
    let ext = if mime.contains("jpeg") || mime.contains("jpg") {
        "jpg"
    } else if mime.contains("webp") {
        "webp"
    } else if mime.contains("gif") {
        "gif"
    } else {
        "png"
    };
    let target_dir = pages_dir(dir);
    fs::create_dir_all(&target_dir).ok()?;
    let name = format!("{:02}-{}.{}", index + 1, slug(page_name), ext);
    fs::write(target_dir.join(&name), &bytes).ok()?;
    Some(format!("pages/{}", name))
}

/// 分析结束后收集各平台预览图：优先用 pages.json 里的 `imageUrl` 自己下载，
/// 再扫描 CoDesign MCP 已经落盘的 artifacts。拿不到就留空，界面提供上传兜底。
pub fn harvest_images(dir: &Path, kind: UiKind, lanhu_cookie: &str, codesign_cookie: &str) {
    ensure_codesign_ignored(dir);
    let pages = pages(dir);
    if pages.is_empty() {
        return;
    }
    let mut status = read_status(dir);
    // 先认 pages.json 里 Claude 写好的 image，再认用户之前上传过的图
    for p in &pages {
        let entry = status.pages.entry(p.name.clone()).or_default();
        if entry.image.trim().is_empty() && !p.image.trim().is_empty() {
            if image_abs(dir, &p.image).is_some() {
                entry.image = normalize_image_rel(&p.image);
            }
        }
    }
    // URL 由 Forge 下载，Cookie 只用于对应平台，不写进项目
    let cookie = match kind {
        UiKind::Lanhu => lanhu_cookie,
        UiKind::Codesign => codesign_cookie,
        UiKind::Figma => "",
        UiKind::Prototype => "",
    };
    for (i, p) in pages.iter().enumerate() {
        let entry = status.pages.entry(p.name.clone()).or_default();
        if !entry.image.trim().is_empty() && image_abs(dir, &entry.image).is_some() {
            continue;
        }
        if p.image_url.trim().is_empty() {
            continue;
        }
        if let Some(rel) = download_preview_image(dir, i, &p.name, &p.image_url, cookie) {
            entry.image = rel;
        }
    }
    if kind == UiKind::Codesign {
        harvest_codesign_artifacts(dir, &pages, &mut status);
    }
    let _ = write_status(dir, &status);
}


/// 一键复刻完成后，把本次范围里的页面标成「已复刻」。
pub fn mark_pages_done(dir: &Path, selected: &[String]) {
    let pages = pages(dir);
    if pages.is_empty() {
        return;
    }
    let all = selected.is_empty();
    let mut status = read_status(dir);
    for p in pages {
        if all || selected.iter().any(|s| s.trim() == p.name) {
            let entry = status.pages.entry(p.name).or_default();
            entry.status = "done".to_string();
            entry.updated_at = now_label();
            entry.report = "replica.md".to_string();
        }
    }
    let _ = write_status(dir, &status);
}

fn page_report_rel(name: &str) -> String {
    format!("page-{}.md", slug(name))
}

/// 单页任务结束后归档改动说明，并把这一页标成已复刻 / 已修改。
pub fn finish_page_task(dir: &Path, page_name: &str, mode: &str) -> Result<UiPageInfo, String> {
    let rel = page_report_rel(page_name);
    let target = ui_dir(dir).join(&rel);
    let root = dir.join(format!("PAGE-{}.md", slug(page_name)));
    if !non_empty(&target) && non_empty(&root) {
        fs::create_dir_all(target.parent().unwrap())
            .map_err(|e| format!("创建 UI 目录失败: {}", e))?;
        fs::rename(&root, &target).map_err(|e| format!("归档改动说明失败: {}", e))?;
    }
    if !non_empty(&target) {
        return Err(format!(
            "任务结束，但 Claude 没有写出这一页的改动说明（.forge/ui/{}）",
            rel
        ));
    }
    let mut status = read_status(dir);
    let entry = status.pages.entry(page_name.to_string()).or_default();
    entry.status = if mode == "modify" {
        "modified".to_string()
    } else {
        "done".to_string()
    };
    entry.updated_at = now_label();
    entry.report = rel;
    write_status(dir, &status)?;
    pages_with_status(dir)
        .into_iter()
        .find(|p| p.name == page_name)
        .ok_or_else(|| "页面清单里找不到这一页".to_string())
}


fn now_label() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

fn non_empty(p: &Path) -> bool {
    p.metadata()
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

/// 读取当前 UI 面板状态。
pub fn state(dir: &Path) -> UiState {
    let meta: UiMeta = fs::read_to_string(meta_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let kind = UiKind::parse(&meta.kind).ok();
    let has_analysis = non_empty(&analysis_path(dir));
    let has_replica = non_empty(&replica_path(dir));
    UiState {
        has_analysis,
        has_replica,
        kind: meta.kind,
        kind_label: kind.map(|k| k.label()).unwrap_or("").to_string(),
        link: meta.link,
        updated_at: meta.updated_at,
        duration_ms: meta.duration_ms,
        analysis_path: if has_analysis {
            dir.join(ANALYSIS_REL).to_string_lossy().to_string()
        } else {
            String::new()
        },
        replica_path: if has_replica {
            dir.join(REPLICA_REL).to_string_lossy().to_string()
        } else {
            String::new()
        },
    }
}

/// 清掉按页状态与预览图，但保留 analysis / meta。
/// 重新分析或「原型转 UI」时调用，避免旧页面状态套到新清单上。
pub fn reset_page_assets(dir: &Path) {
    let _ = fs::remove_file(status_path(dir));
    let _ = fs::remove_dir_all(pages_dir(dir));
    let _ = fs::remove_dir_all(designs_dir(dir));
    // 换了设计来源后旧的复刻结果不再代表这批页面，避免顶部继续显示「已复刻」
    let _ = fs::remove_file(replica_path(dir));
}

/// 读分析文档（前端展示 / 一键复刻前确认）。
pub fn read_analysis(dir: &Path) -> Result<String, String> {
    if !non_empty(&analysis_path(dir)) {
        return Err("还没有设计稿分析结果，请先点「分析设计稿」".to_string());
    }
    fs::read_to_string(analysis_path(dir)).map_err(|e| format!("读取分析结果失败: {}", e))
}

/// 清空 UI 面板产物（换设计稿 / 重新分析时调用）。
pub fn clear(dir: &Path) -> Result<UiState, String> {
    let _ = fs::remove_file(analysis_path(dir));
    let _ = fs::remove_file(replica_path(dir));
    let _ = fs::remove_file(meta_path(dir));
    let _ = fs::remove_file(status_path(dir));
    // 只删应用自己的预览图 / 设计稿目录，不碰项目其他文件
    let _ = fs::remove_dir_all(pages_dir(dir));
    let _ = fs::remove_dir_all(designs_dir(dir));
    // MCP 抓下来的预览图/切图缓存也一起清掉；登录态 profile 保留
    let _ = fs::remove_dir_all(dir.join(".codesign-mcp").join("artifacts"));
    for k in [UiKind::Lanhu, UiKind::Codesign, UiKind::Figma] {
        let _ = fs::remove_file(mcp_path(dir, k));
    }
    Ok(state(dir))
}

/// 写元信息。
pub fn write_meta(dir: &Path, kind: UiKind, link: &str, duration_ms: u64) -> Result<(), String> {
    let p = meta_path(dir);
    fs::create_dir_all(p.parent().unwrap()).map_err(|e| format!("创建 UI 目录失败: {}", e))?;
    let meta = UiMeta {
        kind: kind.as_str().to_string(),
        link: link.trim().to_string(),
        updated_at: now_label(),
        duration_ms,
    };
    fs::write(&p, serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入 UI 信息失败: {}", e))
}

/// 生成给 Claude CLI 的 MCP 配置，写到 `.forge/ui/mcp-<kind>.json`，返回（配置路径, 预授权前缀）。
///
/// 令牌/Cookie 在这里落盘，调用方必须在会话结束后删除该文件。
pub fn write_mcp_config(
    dir: &Path,
    kind: UiKind,
    lanhu_cookie: &str,
    codesign_cookie: &str,
    figma_mode: &str,
) -> Result<(PathBuf, String), String> {
    fs::create_dir_all(ui_dir(dir)).map_err(|e| format!("创建 UI 目录失败: {}", e))?;

    let cfg = match kind {
        UiKind::Lanhu => {
            if lanhu_cookie.trim().is_empty() {
                return Err("蓝湖需要 Cookie：请在设置里填写（登录 lanhuapp.com 后从浏览器复制）".to_string());
            }
            serde_json::json!({
                "mcpServers": {
                    "lanhu": {
                        "command": "npx",
                        "args": ["-y", "mcp-lanhu"],
                        "env": { "LANHU_COOKIE": lanhu_cookie }
                    }
                }
            })
        }
        UiKind::Codesign => {
            // 零配置的 codesign-mcp-v2 用本地 Chromium profile 扫码登录；
            // 若用户填了 Cookie，则走 codesign-mcp-server 的 Cookie 模式。
            if !codesign_cookie.trim().is_empty() {
                serde_json::json!({
                    "mcpServers": {
                        "codesign": {
                            "command": "npx",
                            "args": ["-y", "codesign-mcp-server"],
                            "env": { "CODESIGN_COOKIE": codesign_cookie }
                        }
                    }
                })
            } else {
                serde_json::json!({
                    "mcpServers": {
                        "codesign": {
                            "command": "npx",
                            "args": ["-y", "codesign-mcp-v2@latest"]
                        }
                    }
                })
            }
        }
        UiKind::Prototype => {
            return Err("原型转 UI 不需要 MCP 配置".to_string());
        }
        UiKind::Figma => {
            let url = if figma_mode.eq_ignore_ascii_case("desktop") {
                "http://127.0.0.1:3845/mcp"
            } else {
                "https://mcp.figma.com/mcp"
            };
            serde_json::json!({
                "mcpServers": {
                    "figma": {
                        "type": "http",
                        "url": url
                    }
                }
            })
        }
    };

    let path = mcp_path(dir, kind);
    fs::write(&path, serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入 UI MCP 配置失败: {}", e))?;
    Ok((path, format!("mcp__{}", kind.server())))
}

/// 删除临时的 MCP 配置（含令牌）。
pub fn remove_mcp_config(dir: &Path, kind: UiKind) {
    let _ = fs::remove_file(mcp_path(dir, kind));
}

/// 校验设计稿地址：允许 http/https，以及蓝湖/CoDesign/Figma 常见的深链。
pub fn validate_link(link: &str) -> Result<(), String> {
    let s = link.trim();
    if s.is_empty() {
        return Err("请填写设计稿地址".to_string());
    }
    if !(s.starts_with("http://") || s.starts_with("https://")) {
        return Err("设计稿地址需要以 http:// 或 https:// 开头".to_string());
    }
    Ok(())
}

/// 构造「分析设计稿」提示词。
pub fn build_analyze_prompt(kind: UiKind, link: &str) -> String {
    format!(
        r##"用户绑定了一份 UI 设计稿，请你通过已连接的 MCP 读取它，产出一份结构化的还原分析文档。

平台：{label}
设计稿地址：{link}

请严格按以下步骤执行：
1. 用该平台的 MCP 工具读取设计稿。可用工具与建议：
{hint}
2. 把分析结果写入 `ANALYSIS.md`（相对当前工作目录，覆盖旧文件），用 Markdown 组织，至少包含：
   - 一句话概览（这是什么产品/模块，目标端：桌面 / 移动 / 小程序）
   - 页面与画板清单（名称、尺寸、层级关系）
   - 关键布局与组件拆解（每屏 5~10 个子模块，说明对齐/间距/栅格）
   - 设计令牌（主色/中性色/字号/字重/圆角/阴影，尽量给出具体数值）
   - 目标 UI 规范：项目所选组件库/端（如 Ant Design / Element Plus / Vant / Material 3）的关键规范，复刻时按它落地
   - 切图与图标资源（若有，列出名称与用途）
   - 一键复刻要点：按本项目的现有技术栈，给出要新建/修改的文件清单与实现顺序
3. 为每个页面/画板准备预览图信息，供用户在界面里按图选择、单页复刻：
   - 不要执行 `curl` / `cp` 等 Bash 命令，也不要自己往 `.forge/ui/pages/` 写二进制。
   - 按平台把能拿到的图片地址写进下面 pages.json 的 `imageUrl`；MCP 自己落盘的图由 Forge 扫描。
{image_hint}
   - 拿不到就留空，不要伪造、不要拿整张长截图裁剪充数；界面会提供上传/粘贴兜底。
4. 再写一份 `.forge/ui/pages.json`（覆盖旧文件），只有一个 JSON 数组，列出上一步的所有页面/画板：
   [{{"name": "首页", "id": "平台侧画板标识", "note": "375x812，含顶部导航", "imageUrl": "https://.../preview.png", "width": 375, "height": 812}}]
   - `name` 必须和分析文档里的页面名一致（前端用它勾选复刻范围、显示页面卡片）
   - `id` 填平台给的画板/section/node 标识；CoDesign 请优先填 `list_artboards` 里的 screen id（Forge 用它匹配 MCP 落盘的预览图文件名），拿不到就留空字符串
   - `imageUrl` 填平台给的预览图地址；没拿到就留空字符串
   - `width` / `height` 填画板尺寸，拿不到就填 0
   - 只要页面清单，不要写成对象包数组
5. 分析要基于 MCP 返回的真实数据，不要臆造不存在的页面或数值；拿不到的信息标注"设计稿未提供"。
6. 写完 `ANALYSIS.md` 后，用一两句话向用户说明你看到了哪些页面、准备怎么复刻。

注意：不要修改项目里除 `ANALYSIS.md` 与 `.forge/ui/pages.json` 之外的任何文件，这一轮只做分析。"##,
        label = kind.label(),
        link = link.trim(),
        hint = kind.tool_hint(),
        image_hint = kind.image_hint(),
    )
}

/// 把 Claude 写在项目根的 `ANALYSIS.md` 归一化到 `.forge/ui/analysis.md`。
/// Claude 有时会直接写到 `.forge/ui/analysis.md`，两种都兼容。
pub fn finish_analysis(dir: &Path, kind: UiKind, link: &str, duration_ms: u64) -> Result<UiState, String> {
    let target = analysis_path(dir);
    let root_analysis = dir.join("ANALYSIS.md");
    if !non_empty(&target) && non_empty(&root_analysis) {
        fs::create_dir_all(target.parent().unwrap())
            .map_err(|e| format!("创建 UI 目录失败: {}", e))?;
        fs::rename(&root_analysis, &target)
            .map_err(|e| format!("归档分析结果失败: {}", e))?;
    }
    if !non_empty(&target) {
        return Err("分析结束，但 Claude 没有写出 ANALYSIS.md".to_string());
    }
    write_meta(dir, kind, link, duration_ms)?;
    Ok(state(dir))
}

/// 设计稿里的一个页面 / 画板。
///
/// `id` 是平台侧的标识（蓝湖 section、Figma node），Claude 拿不到就留空——
/// 复刻时按 name 定位也够用，不强求。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UiPage {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub note: String,
    /// 相对 `.forge/ui/` 的预览图路径，如 `pages/01-home.png`。
    /// Claude 分析时写；取不到就留空，界面提供上传/粘贴兜底。
    #[serde(default)]
    pub image: String,
    /// 平台侧预览图地址。Claude 只负责把 URL 写进来，由 Forge 自己下载，
    /// 避免在 `claude -p` 里额外放行 curl / cp 这类任意 shell 命令。
    #[serde(default, rename = "imageUrl", alias = "image_url")]
    pub image_url: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// 原型里的页面路由（如 `#/home`）。只有「原型转 UI」会写，用于 iframe 实时预览。
    #[serde(default)]
    pub route: String,
    /// 没有 hash 路由时，用来切到这一页的 CSS 选择器（如 `.bar [data-p="2"]`）。
    /// Forge 会在 iframe 里注入一小段安全的点击脚本，只执行 `querySelector` + `click()`。
    #[serde(default)]
    pub target: String,
    /// 状态名（例如「初始状态」「上传中」「上传成功 / 失败」）；空 = 默认 / 唯一状态
    #[serde(default)]
    pub state: String,
    /// 所属原型页面名（多状态条目共用同一个 basePage）
    #[serde(default, rename = "basePage", alias = "base_page")]
    pub base_page: String,
}

/// 给前端的页面视图：原始页面信息 + Forge 维护的状态与预览图。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiPageInfo {
    pub name: String,
    pub id: String,
    pub note: String,
    pub image: String,
    pub width: u32,
    pub height: u32,
    /// 原型页面路由（没有则为空）
    pub route: String,
    /// 原型页面切换选择器（没有则为空）
    pub target: String,
    /// 状态名（初始状态 / 上传中 / 上传成功或失败…）；空 = 默认状态
    pub state: String,
    /// 所属原型页面名（多状态派生时用于分组）
    pub base_page: String,
    /// 按 UI 规范重绘的设计稿（相对 `.forge/ui/`），没有则为空
    pub design: String,
    /// todo | done | modified
    pub status: String,
    pub updated_at: String,
    /// 这一页最近一次任务的改动说明（相对 `.forge/ui/`）
    pub report: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageStatus {
    #[serde(default)]
    status: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    image: String,
    #[serde(default)]
    report: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StatusFile {
    #[serde(default)]
    pages: HashMap<String, PageStatus>,
}

/// 读 `pages.json`。任何异常都当"没有清单"处理：
/// 老项目没有这个文件，Claude 也可能写成对象包数组，界面不能因此报错。
pub fn pages(dir: &Path) -> Vec<UiPage> {
    let Ok(raw) = fs::read_to_string(dir.join(PAGES_REL)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let arr = v
        .get("pages")
        .and_then(|x| x.as_array())
        .or_else(|| v.as_array());
    arr.map(|a| {
        a.iter()
            .filter_map(|x| serde_json::from_value::<UiPage>(x.clone()).ok())
            .filter(|p| !p.name.trim().is_empty())
            .collect()
    })
    .unwrap_or_default()
}

/// 大厂设计规范与「精美」的硬要求：分析、复刻、单页修改、原型转 UI 都带上，
/// 避免产出的页面「能跑但粗糙」。
pub fn design_quality_guide() -> String {
    let mut out = r##"视觉质量要求（必须做到，不要交「能看但粗糙」的页面）：
- 先识别项目使用的 UI 类型与组件库（PC / 移动 / 小程序 / uni-app；Ant Design / Element Plus / Vant / NutUI / Tailwind 等），以对应官方设计规范为准：
  · 桌面端参考 Ant Design / Element Plus 的栅格、表单、表格、间距与交互规范；
  · 移动端参考 Vant / Ant Design Mobile / NutUI 的 44px 触控区、安全区、底部导航规范；
  · 没有组件库时，按 Material Design 3 或 Apple Human Interface Guidelines 的布局、字号层级、色彩与状态规范。
- 常用库的落地参数（项目 UI 字段命中时直接用这套，仍以官方文档为准）：
  · Ant Design 5：主色 #1677ff，圆角 6px，正文 14/22，控件高 32（小）/40（默认），8px 间距，卡片内边距 24；
  · Element Plus：主色 #409eff，圆角 4px，正文 14，控件高 32，间距 8/16；
  · Vant 4：主色 #1989fa，圆角 4/8px，正文 14，按钮高 44，页面左右 16，底部留 env(safe-area-inset-bottom)；
  · Ant Design Mobile 5：主色 #1677ff，圆角 8px，正文 17/14，触控区 44；
  · NutUI 4：主色 #fa2c19，圆角 6px，正文 14，触控区 44；
  · Material Design 3：8dp 网格，字号 16/14/12，圆角 12/16，主色按 seed 生成 tonal palette；
  · Apple HIG：字号 17/15/13，圆角 10/14，触控区 44pt，优先留白与内容层级。
- 使用 4/8pt 间距体系；同一页面内边距、卡片间距、圆角、阴影、字号必须成体系，不随手写零散数值。
- 建立清晰的视觉层级：标题 / 正文 / 辅助文字字号与字重分明；主色只用于强调，大面积用中性色。
- 交互元素要有 hover / focus / active / disabled / loading 状态；列表要有空状态；点击区不小于 44×44。
- 正文对比度满足 WCAG AA；不要用纯黑纯白硬碰，按主题变量取色。
- 优先复用项目已有的设计令牌 / CSS 变量 / 主题文件；没有就补一套最小令牌，不要在组件里散落硬编码颜色。
- 图标 / 切图优先用项目已有的图标库或资源；需要新增时选成熟免费的方案（iconfont 图标库、Lucide、Heroicons、Material Symbols、Tabler Icons 等），用官方 SVG/字体，不要手画粗糙图标，也不要把预览图裁切下来当生产图标。
- 布局用 Flex / Grid，响应式适配目标端；移动端处理安全区，桌面端限制内容最大宽度。
- 用真实文案与合理数据填充，不要留一堆占位灰块或 Lorem Ipsum。
- 「精美」指克制、统一、留白得当，不是堆渐变和阴影；完成后自查对齐、间距、层级与状态。"##
        .to_string();
    // 项目铁律 · UI 要求（界面信息克制）：所有 UI 设计 / 复刻 / 改页提示词统一带上
    out.push_str("\n\n");
    out.push_str(crate::ui_rule::block());
    out
}

/// 构造「原型 → UI 设计页」提示词：把项目内已有原型整理成页面清单（含多状态），
/// 供 UI 页画廊逐页复刻/修改。不需要 MCP，也不生成静态预览图——
/// 前端直接用 `prototype/index.html` + `route` 做 iframe 预览。
pub fn build_prototype_ui_prompt(logic_block: &str) -> String {
    let logic = if logic_block.trim().is_empty() {
        "（当前没有人工 / 自动标签与线索，请完全按原型代码和界面识别）".to_string()
    } else {
        logic_block.trim().to_string()
    };
    format!(
        r##"当前项目里已经有一份可预览的原型（`prototype/index.html`，素材可能在 `prototype/source/`）。
请把它整理成「UI 设计页」清单（同一页面有多个业务状态时要拆成多条），供用户之后按页 / 按状态复刻或修改。

请严格按以下步骤执行：
1. 先用 Read 打开 `prototype/index.html`，**完整阅读**页面结构、按钮点击事件、路由切换、参数传递、弹层 / 表单 / 上传进度等状态变化与脚本逻辑；必要时看 `prototype/source/` 里的页面/样式。
2. 再用 Read 打开 `.forge/prototype/tags.json` 与 `.forge/prototype/clues.json`（若存在），以及 `.forge/arch.json`（若存在），把人工标签、Claude 自动提炼的逻辑说明 / 标签、历史线索和页面角色都作为需求依据：
   - 明确标注的跳转（点击什么 → 跳到哪个页面、携带什么 id / 参数）、接口调用时机、状态出现条件必须在分析文档和 UI 状态中体现。
   - `role=detail` 的详情 / 流程页不能放进顶部或底部 tab；它们由入口页面点击进入，UI 也要保持这个导航结构。
   - 注意：原型文档顶部的 `.bar`（带 `data-forge-chrome="1"` 的页面切换条）是工作台原型预览外壳，**不属于产品界面**，不要把它抄成产品顶部 tab 导航，也不要因此把详情页写进产品 tab。

【必须遵守的功能标签与逻辑说明】
{logic}

3. 识别原型里的所有页面、切换方式与业务状态：
   - hash 路由（如 `#/home`、`#/category`）、单文件里的 `data-page` 切换、或多个 HTML 文件；页面角色（tab / detail）。
   - **只列玩家 / 用户真正会看到的界面与业务状态**：原型里为了说明设定而附带的「敌人图鉴 / 技能弧线 / 特效提示词 / 颜色 / 时长 / 设定卡」等资料页，不是 UI 页面，不要写进 `pages.json`，也不要在 `analysis.md` 里当成页面（除非它本身就是游戏里的界面，如角色图鉴界面）。
   - **多状态拆分（硬性）**：根据原型脚本、交互和上面的标签 / 线索，找出每个页面中会随交互变化的状态，并为每个有意义的状态生成一条独立 UI 页条目。
     * 例如图床 / 上传页：初始状态（还没有上传进度）、上传中（出现进度条 / 百分比）、上传成功、上传失败，各拆一条。
     * 状态必须有依据（标签、线索、原型 JS 条件或说明），不要凭空编造无关状态；纯展示、没有状态变化的页面保留一条「默认状态」。
     * 每条状态的名字必须唯一且能看出状态，如 `图床首页（初始状态）`、`图床首页（上传中）`、`图床首页（上传成功）`、`图床首页（上传失败）`；不要用同一个 name 重复。
   - 每个页面记录：名称、对应路由 / 标识、主要区块、状态列表、目标端（桌面 / 移动 / 小程序）、关键交互与跳转。
4. 把分析结果写入 `.forge/ui/analysis.md`（覆盖旧文件），用 Markdown 组织，至少包含：
   - 一句话概览（这是什么产品/模块，目标端）
   - 页面清单（名称、角色 tab / detail、路由、尺寸、层级关系）
   - 交互与跳转逻辑（来源包括 prototype JS 与 tags.json / clues.json：点击什么 → 跳哪里、携带什么参数、触发什么接口 / 状态）
   - 状态清单（每个页面有哪些状态、每个状态在什么条件下出现）
   - 每页的关键布局与组件拆解（5~10 个子模块，说明对齐/间距）
   - 原型里可复用的设计令牌（主色/中性色/字号/圆角/阴影，尽量给出具体数值）
   - 一键复刻要点：按本项目现有技术栈，给出要新建/修改的文件清单与实现顺序，说明如何实现多状态切换与路由参数
5. 再写一份 `.forge/ui/pages.json`（覆盖旧文件），只有一个 JSON 数组：
   [{{"name": "图床首页（初始状态）", "id": "home", "basePage": "图床首页", "state": "初始状态", "route": "#/home", "target": "", "note": "390x844，初始态不显示上传进度", "width": 390, "height": 844}},
    {{"name": "图床首页（上传中）", "id": "home", "basePage": "图床首页", "state": "上传中", "route": "#/home", "target": "", "note": "选择文件并调用上传接口后，显示上传中 68%", "width": 390, "height": 844}}]
   - `name` 必须唯一，和分析文档里的页面名一致（前端用它显示页面卡片、勾选复刻范围、生成设计稿文件名）
   - `basePage` 填所属原型页面名（多状态条目共用同一个 basePage；没有状态拆分时填页面名即可）
   - `state` 填状态名，如 `初始状态` / `上传中` / `上传成功` / `上传失败` / `默认状态`
   - `id` 填原型里的页面标识（hash 名 / data-page 值 / 文件名），拿不到就留空字符串
   - `route` 填能在 `prototype/index.html` 里打开该页的 hash 路由，如 `#/home`；没有路由就留空（多状态的 route 都填同一页面的路由）
   - `target`：原型没有 hash 路由、靠点击页签/按钮切页时，填**点击后能切到这一页的 CSS 选择器**（如 `.bar [data-p="2"]`、`[data-page="category"]`、`#nav-mine`）。它只用于工作台 iframe 预览切页，产品 UI 设计里不要照抄 `.bar` 预览外壳。必须是在 `prototype/index.html` 里真实存在的元素；不要写 JS 代码，拿不到就留空
   - `width` / `height` 填原型页面尺寸，拿不到就填 0
   - 不要写 `imageUrl`；UI 页会直接用原型 iframe 预览
   - 只要页面清单，不要写成对象包数组
6. 分析必须基于原型真实内容，不要臆造不存在的页面或状态；拿不到的信息标注"原型未提供"。
7. 写完 `ANALYSIS.md` 后，用一两句话向用户说明整理出了哪些页面和状态。

{guide}

注意：只做分析，不要修改 `prototype/` 与项目源码里的任何文件。"##,
        logic = logic,
        guide = design_quality_guide(),
    )
}

/// 构造「原型 → UI 设计稿」提示词：按项目 UI 规范把原型重绘成静态设计稿。
///
/// 这一步的产物是 `.forge/ui/designs/<page>.html`，不是项目源码，也不是原型 iframe。
/// 关键要求是「重绘」：只保留信息架构与功能，视觉必须按设计系统重建。
pub fn build_design_prompt(pages: &[UiPageInfo], logic_block: &str) -> String {
    let logic = if logic_block.trim().is_empty() {
        "（当前没有人工 / 自动标签与线索；按 prototype 与 analysis.md 还原）".to_string()
    } else {
        logic_block.trim().to_string()
    };
    let list = pages
        .iter()
        .map(|p| {
            let size = if p.width > 0 && p.height > 0 {
                format!("{}x{}", p.width, p.height)
            } else {
                "按目标端常用尺寸".to_string()
            };
            let state = if p.state.trim().is_empty() {
                "默认状态".to_string()
            } else {
                p.state.trim().to_string()
            };
            let base = if p.base_page.trim().is_empty() {
                p.name.trim().to_string()
            } else {
                p.base_page.trim().to_string()
            };
            format!(
                "- {}（所属页面：{}；状态：{}；{}）→ `.forge/ui/{}`",
                p.name.trim(),
                base,
                state,
                size,
                design_rel(&p.name)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r##"你现在要把项目里的页面（原型，或蓝湖 / CoDesign / Figma 分析结果）**重绘成一套 UI 设计稿**，不是把原素材复制一份。
每个清单条目代表一个页面的一种业务状态；同一页面的多个状态必须分别画成独立的、视觉状态明显不同的设计稿。

原始素材只用于理解信息架构、页面流程、交互与功能；最终页面必须按设计系统重新组织视觉。

## 输出文件（每个页面 / 状态一个独立 HTML，全部写好）

{list}

- **范围限制（硬性）**：这一步只生成 UI 设计稿，只能写 `.forge/ui/designs/` 下的 HTML（以及 `.forge/ui/analysis.md` 的补充说明）；严禁修改项目源码、`prototype/`、配置、依赖或任何其它文件。要把设计落成源码，必须等用户明确点击「复刻此页 / 一键复刻」。
- 每个文件都是可以直接打开的完整 HTML，`<style>` 内联，不依赖本地相对路径的 CSS/JS。
- 页面尺寸用清单里的宽高；外围留一点画布背景，把页面居中展示。
- 必须覆盖原型的全部主要内容和功能入口，不能删页面、少模块。

## 必读：原型逻辑、说明与标签

- 先读 `.forge/ui/analysis.md`，再看 `.forge/ui/pages/` 里的页面预览图（存在时）；项目里存在 `prototype/index.html` 时再读它，并阅读 `.forge/prototype/tags.json`、`.forge/prototype/clues.json`（若存在）。
- 人工标签与 Claude 自动提炼的逻辑标签都是需求：跳转目标、携带参数、接口调用时机、状态出现条件必须体现在对应状态的设计稿里。
- 原型顶部 `.bar[data-forge-chrome]` 只是工作台预览外壳，不属于产品 UI，不要照抄；详情 / 流程页不要放进底部或顶部 tab。

【功能标签与逻辑说明（必须遵守）】
{logic}

## 多状态设计（硬性）

- 清单里 state 为「初始状态 / 默认状态」的设计稿：只画未触发交互时的初始界面；例如上传页初始态不显示上传进度。
- 清单里 state 为「上传中 / 加载中 / 提交中」等：画出触发后的进度、禁用态、加载提示；state 为「成功 / 失败 / 空状态」等：画出对应的结果反馈、Toast / 弹层 / 重试入口。
- 同一 basePage 的不同状态要保持同一套布局骨架与设计语言，只改变与状态相关的区域，让人一眼看出它们属于同一页面的不同状态。
- 不要把所有状态画成同一张图；也不要把未触发时才出现的内容（如上传进度）画进初始态。

## 设计系统（硬性）

- 弄清信息结构与功能后，**丢掉原型的 class、内联样式、配色和卡片实现**，从零用语义化结构重画。
- 按项目登记的技术栈选择规范：桌面端优先 Ant Design / Element Plus；移动端优先 Vant / Ant Design Mobile / NutUI；没有组件库时用 Material Design 3 / Apple Human Interface Guidelines。项目是 uni-app / 原生 UI 时，按移动端规范做一套干净的原生感设计。
- 用 4/8pt 间距体系；页面边距、卡片间距、圆角、阴影、字号全部成体系，用 CSS 变量定义 token。
- 字号层级清楚：页面标题 / 区块标题 / 正文 / 辅助文字；主色只用于强调，背景用中性色分层。
- 按钮、输入框、标签、列表、卡片、空状态按统一规范重画；触控区不小于 44×44；要有 hover / active / disabled 的视觉定义。
- 视觉要明显比原型更完整、更精致：对齐、留白、层级、边界、状态都要到位；不是换一套颜色就交差。
- 不要用大段渐变、重阴影或装饰堆砌；克制、统一、像大厂可交付的 UI 稿。

## 图标与切图

- 图标必须来自成熟免费图标集：Lucide / Heroicons / Material Symbols / iconfont。设计稿里用 Iconify CDN：
  `<script src="https://code.iconify.design/iconify-icon/2.1.0/iconify-icon.min.js"></script>`，
  然后 `<iconify-icon icon="lucide:home"></iconify-icon>`；每个图标加 `aria-label` 或相邻可见文字。
- 禁止用 emoji、文字符号（如「⌂」「☰」）或空的方块充当图标。
- 图片优先沿用原型里的真实图片 URL；没有就用 Unsplash / Pexels 的免费图片，不要从原型截图上裁切。原型里的本地图片路径（如 `prototype/source/...`）不要直接写进设计稿——`data:` 预览会裂图，改用远程免费图片或纯色 / 渐变占位。例外：小游戏项目里已确认的美术资产（`.forge/game-asset-previews/...`）必须原样写进设计稿引用（预览时由 Forge 自动改写成本地资源地址），界面 / HUD 类资产必须用到 HUD 与开始 / 结算界面里。
- 所有图标、图片都要在页面里有明确用途，不要堆无意义装饰。

## 完成标准

- 每个清单里的文件都必须存在、非空、以 `</html>` 收尾。
- 自查：与原型相比，布局、间距、字号、颜色、组件形态是否已经按设计系统重建？对应 state 的界面状态是否正确？如果只是把原型样式抄了一遍，重做。
- 最后用一两句话说明你重绘了几页 / 几个状态、用了什么设计系统与图标方案。

## 通用视觉规范（同样必须遵守）

{guide}"##,
        list = list,
        logic = logic,
        guide = design_quality_guide(),
    )
}

fn valid_icon_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn iconify_url(id: &str) -> Option<(String, String)> {
    let (set, name) = id.split_once(':')?;
    if !valid_icon_part(set) || !valid_icon_part(name) {
        return None;
    }
    Some((
        format!("https://api.iconify.design/{}/{}.svg?height=24", set, name),
        format!("{}-{}.svg", set, name),
    ))
}

fn extract_icon_id(tag: &str) -> Option<String> {
    let mut from = 0;
    while let Some(pos) = tag[from..].find("icon=") {
        let abs = from + pos;
        let prev_ok = abs == 0 || tag.as_bytes()[abs - 1].is_ascii_whitespace();
        let rest = &tag[abs + 5..];
        if prev_ok && (rest.starts_with('"') || rest.starts_with('\'')) {
            let quote = rest.chars().next()?;
            let body = &rest[1..];
            let end = body.find(quote)?;
            let id = body[..end].trim();
            if id.contains(':') {
                return Some(id.to_string());
            }
        }
        from = abs + 5;
    }
    None
}

fn fetch_icon_svg(client: &reqwest::blocking::Client, id: &str) -> Option<String> {
    let (url, _) = iconify_url(id)?;
    let resp = client.get(url).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let svg = resp.text().ok()?;
    if svg.trim_start().starts_with("<svg") {
        Some(svg)
    } else {
        None
    }
}

/// 把设计稿里的 `<iconify-icon>` 换成真实 SVG，并把图标落到
/// `.forge/ui/designs/assets/icons/`。这就是「切图」：预览离线也能显示，
/// 复刻到项目时也有本地 SVG 可参考，而不是依赖 CDN 脚本。
///
/// 返回（成功替换数, 失败数）。网络失败时保留原标签，不阻断设计稿生成。
pub fn inline_design_icons(dir: &Path, pages: &[UiPageInfo]) -> (usize, usize) {
    let asset_dir = designs_dir(dir).join("assets").join("icons");
    let _ = fs::create_dir_all(&asset_dir);
    let Ok(client) = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(3))
        .timeout(std::time::Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
    else {
        return (0, 0);
    };
    let mut cache: HashMap<String, Option<String>> = HashMap::new();
    // 连续失败多半是断网，别让每个图标都等超时把生成任务拖死
    let mut misses = 0usize;
    let mut manifest: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    let mut replaced = 0;
    let mut failed = 0;

    for page in pages {
        let path = design_path(dir, &page.name);
        let Ok(html) = fs::read_to_string(&path) else {
            continue;
        };
        let mut out = String::with_capacity(html.len());
        let mut rest = html.as_str();
        let mut page_replaced = 0;
        let mut page_failed = 0;
        loop {
            let Some(start) = rest.find("<iconify-icon") else {
                out.push_str(rest);
                break;
            };
            out.push_str(&rest[..start]);
            let after = &rest[start..];
            let Some(gt) = after.find('>') else {
                out.push_str(after);
                break;
            };
            let open_tag = &after[..=gt];
            let self_closing = open_tag.trim_end().ends_with("/>");
            let full_len = if self_closing {
                gt + 1
            } else {
                let Some(close_rel) = after.find("</iconify-icon>") else {
                    out.push_str(after);
                    break;
                };
                close_rel + "</iconify-icon>".len()
            };
            let id = extract_icon_id(open_tag);
            let svg = id.as_ref().and_then(|id| {
                if let Some(v) = cache.get(id) {
                    return v.clone();
                }
                let fetched = if misses < 3 {
                    fetch_icon_svg(&client, id)
                } else {
                    None
                };
                if fetched.is_none() {
                    misses += 1;
                }
                cache.insert(id.clone(), fetched.clone());
                fetched
            });
            match (id, svg) {
                (Some(id), Some(svg)) => {
                    if let Some((_, filename)) = iconify_url(&id) {
                        let _ = fs::write(asset_dir.join(&filename), &svg);
                        manifest.insert(
                            id.clone(),
                            serde_json::Value::String(format!("assets/icons/{}", filename)),
                        );
                    }
                    out.push_str(&svg);
                    replaced += 1;
                    page_replaced += 1;
                }
                _ => {
                    failed += 1;
                    page_failed += 1;
                    out.push_str(&after[..full_len]);
                }
            }
            rest = &after[full_len..];
        }
        if page_replaced > 0 && page_failed == 0 {
            // 所有图标都已内联，去掉阻塞渲染的 Iconify CDN 脚本
            out = out.replace(
                "<script src=\"https://code.iconify.design/iconify-icon/2.1.0/iconify-icon.min.js\"></script>",
                "",
            );
        } else if page_failed > 0 {
            // 还有没切下来的图标：至少加 defer，别让 CDN 脚本卡住整页渲染
            out = out.replace(
                "<script src=\"https://code.iconify.design/iconify-icon/2.1.0/iconify-icon.min.js\"></script>",
                "<script defer src=\"https://code.iconify.design/iconify-icon/2.1.0/iconify-icon.min.js\"></script>",
            );
        }
        if page_replaced > 0 {
            let _ = fs::write(&path, out);
        }
    }
    if !manifest.is_empty() {
        let _ = fs::write(
            designs_dir(dir).join("assets").join("icons").join("index.json"),
            serde_json::to_string_pretty(&manifest).unwrap_or_default(),
        );
    }
    (replaced, failed)
}

/// 设计稿的具体问题（页面名 + 原因），用于给用户可执行的报错。
pub fn design_issues(dir: &Path, pages: &[UiPageInfo]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = pages
        .iter()
        .filter_map(|p| design_problem(dir, p).map(|why| (p.name.clone(), why)))
        .collect();
    // 小游戏：界面 / HUD 类已确认资产必须真的用进设计稿，不能只列在清单里不用。
    for issue in crate::game_asset_library::validate_ui_design_assets(dir) {
        out.push(("界面 / HUD 资产".to_string(), issue));
    }
    out
}

fn design_problem(dir: &Path, page: &UiPageInfo) -> Option<String> {
    let path = design_path(dir, &page.name);
    let Ok(meta) = path.metadata() else {
        return Some("文件不存在".to_string());
    };
    if !meta.is_file() || meta.len() <= 500 {
        return Some("文件不存在或内容过少".to_string());
    }
    let Ok(html) = fs::read_to_string(&path) else {
        return Some("文件读不出来".to_string());
    };
    let lower = html.to_ascii_lowercase();
    if !lower.contains("</html>") {
        return Some("HTML 没有正常收尾".to_string());
    }
    if !lower.contains("<style") {
        return Some("缺少内联样式".to_string());
    }
    if lower.contains("<iframe") || lower.contains("prototype/index.html") {
        return Some("直接把原型嵌进来了，没有重绘".to_string());
    }
    if html.matches("--").count() < 3 {
        return Some("没有成体系的设计令牌（CSS 变量）".to_string());
    }
    None
}

/// 设计稿刚重绘过：这些页面的旧代码已不再对应新设计，状态退回未复刻，
/// 并清掉整份复刻说明，避免顶部继续显示「已复刻」。
pub fn mark_designs_updated(dir: &Path, names: &[String]) {
    let mut status = read_status(dir);
    for name in names {
        let entry = status.pages.entry(name.clone()).or_default();
        entry.status = "todo".to_string();
        entry.updated_at = String::new();
        entry.report = String::new();
    }
    let _ = write_status(dir, &status);
    let _ = fs::remove_file(replica_path(dir));
}

/// 构造「一键复刻」提示词：在已有分析基础上，按项目实际技术栈把设计落到代码里。
///
/// `selected` 是用户在界面上勾选的页面名。空 = 全部复刻（老版本分析结果没有
/// pages.json，也只能走这条路）。
pub fn build_replicate_prompt(selected: &[String], logic_block: &str) -> String {
    let logic = if logic_block.trim().is_empty() {
        "（当前没有人工 / 自动标签与线索；仍须阅读原型与 analysis.md 中的交互逻辑）".to_string()
    } else {
        logic_block.trim().to_string()
    };
    let scope = if selected.is_empty() {
        "复刻范围：analysis.md 里列出的全部页面/画板（含同一页面的多个状态）。".to_string()
    } else {
        let list = selected
            .iter()
            .map(|s| format!("- {}", s.trim()))
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "复刻范围：**只做下面这些页面/画板**（条目可能包含同一页面的不同状态）。没列到的页面一律不要动，\
             已有代码也不要顺手重构：\n{}",
            list
        )
    };
    format!(
        r##"上一步已经分析过设计稿/原型并写出了分析文档。现在请你把这份设计**真正复刻到当前项目里**。

{scope}

必读（缺一不可，先读完再动手）：
1. 先用 Read 工具打开 `.forge/ui/analysis.md`，它是设计的结构化还原依据。
2. 每页 / 每个状态的状态 UI 设计稿在 `.forge/ui/designs/`（按页面名生成）。如果存在对应设计稿，**以设计稿为视觉依据**；原型 `prototype/index.html` 只作功能与交互参考，不要把原型的样式原样搬进代码。
3. **必读原型逻辑与说明及标签**：若存在 `prototype/index.html`，用 Read 完整阅读它的交互脚本；再读 `.forge/prototype/tags.json`、`.forge/prototype/clues.json`（人工标签 + Claude 自动提炼的跳转 / 参数 / 状态条件）以及 `.forge/arch.json`（页面角色：tab / detail）。这些是必须落实的需求，不得遗漏。
4. 再看 `.forge/project.json`（若存在）了解项目类型与已有前端/UI/后端技术栈。
5. 严格遵守项目里的规范文件（CLAUDE.md / .cursorrules / 记忆技能等），按现有目录与组件风格来写。

【功能标签与逻辑说明（必须逐条落实）】
{logic}

复刻要求：
- 按 analysis.md 里"一键复刻要点"的文件清单动手，新建或修改对应源码文件。
- **交互、跳转与多状态必须真实实现**：原型 / 标签里的「点击 A 带 id 跳 B」「详情页不进 tab 导航」「选择文件并调用上传接口后才显示上传进度」「初始 / 上传中 / 成功 / 失败」要落成真实路由、参数、事件和状态分支；UI 设计稿里的多个状态要合并成同一套组件的状态机，而不是只做其中一张静态图。
- 优先复用项目已有的组件库、路由、样式方案与设计变量；没有再新建。
- 设计稿里的图标来自 Lucide / Heroicons / Material Symbols 等免费图标集；落代码时换成项目已有的图标组件或本地资源，不要引用设计稿里的 CDN 脚本。
- 布局用 Flexbox/Grid 等语义化方式，不要整页绝对定位堆坐标。
- 切图/图标优先用 MCP 下载到项目资源目录后的本地路径（原型转 UI 时直接从 `prototype/source/` 取），预览图只作视觉对照，不要当生产素材裁切。
- 不要破坏项目现有功能；改动集中在这份设计涉及的页面/模块。
- 若某个页面设计稿信息不足，按合理产品直觉补齐，并在结果里说明哪些是补全的。

{guide}

完成后：
1. 把复刻结果写入 `REPLICA.md`（项目根目录）：列出改动的文件、实现的页面/模块、如何启动预览、哪些地方是补全的。
2. 用一两句话向用户复述做了什么。"##,
        scope = scope,
        logic = logic,
        guide = design_quality_guide(),
    )
}

/// 构造「单页复刻 / 修改」提示词。
///
/// 图片路径存在时让 Claude 用 Read 看一下（视觉对照），不存在就只按分析文档做。
/// `mode`：`replicate`（按设计把这一页落进项目源码）或 `modify`（只改 UI 设计稿，
/// 不碰项目源码；工作目录是 `.forge/ui/`，路径都按相对 `.forge/ui/` 写）。
pub fn build_page_prompt(
    page: &UiPageInfo,
    image_rel: &str,
    mode: &str,
    instruction: &str,
    logic_block: &str,
) -> String {
    let report = page_report_rel(&page.name);
    let is_modify = mode == "modify";
    let logic = if logic_block.trim().is_empty() {
        "（当前没有人工 / 自动标签与线索；仍须阅读原型 / 分析文档中的交互逻辑）".to_string()
    } else {
        logic_block.trim().to_string()
    };
    let state = if page.state.trim().is_empty() {
        "默认状态".to_string()
    } else {
        page.state.trim().to_string()
    };
    let base_page = if page.base_page.trim().is_empty() {
        page.name.trim().to_string()
    } else {
        page.base_page.trim().to_string()
    };
    let design_rel_path = if page.design.trim().is_empty() {
        design_rel(&page.name)
    } else {
        page.design.trim().to_string()
    };
    let design_line = if is_modify {
        if page.design.trim().is_empty() {
            format!(
                "UI 设计稿：`{}`（这一页还没有设计稿，请按 `analysis.md` 与原型信息新建，并落实本次修改）。",
                design_rel_path
            )
        } else {
            format!(
                "UI 设计稿：`{}`。当前工作目录就是 `.forge/ui/`，动手前先用 Read 打开它；这是按设计系统重绘的版本，视觉以它为准。",
                design_rel_path
            )
        }
    } else if page.design.trim().is_empty() {
        "UI 设计稿：（这一页还没生成，按 analysis.md 与原型内容实现）".to_string()
    } else {
        format!(
            "UI 设计稿：`.forge/ui/{}`。动手前先用 Read 打开它；这是按设计系统重绘的版本，视觉以它为准，原型只作功能参考。",
            page.design.trim()
        )
    };
    let image_line = if is_modify {
        if image_rel.trim().is_empty() {
            "预览图：这一页没有预览图，只按设计稿与分析文档修改。".to_string()
        } else {
            format!(
                "预览图：`{}`（相对 `.forge/ui/`）。动手前用 Read 看一眼，只作视觉对照。",
                image_rel.trim()
            )
        }
    } else if image_rel.trim().is_empty() {
        let nav = match (page.route.trim(), page.target.trim()) {
            ("", "") => String::new(),
            (route, "") => format!("路由 `{}`", route),
            ("", target) => format!("切页选择器 `{}`", target),
            (route, target) => format!("路由 `{}` / 切页选择器 `{}`", route, target),
        };
        if nav.is_empty() {
            "预览图：这一页还没有预览图，只按分析文档与项目规范实现。".to_string()
        } else {
            format!(
                "预览图：这一页来自原型，界面里用 `prototype/index.html` + {} 做 iframe 预览；需要视觉对照时直接读原型源码。",
                nav
            )
        }
    } else {
        format!(
            "预览图：`.forge/ui/{}`。动手前用 Read 看一眼，只作视觉对照，生产切图仍用 MCP 的 download_slice。",
            image_rel.trim()
        )
    };
    let task = if is_modify {
        format!(
            "用户要修改这一页的 UI：\n{}\n\n只改 UI，不改项目源码。请在现有设计稿 `{}` 上落实本次修改（保持整份 HTML 完整、可独立打开、自包含，不改其他页面）；如果这一页还没有设计稿，就按 `analysis.md` 新建 `{}`。\n严禁修改项目源码（frontend/、src/、backend/ 等）、prototype/、配置或任何其它文件；源码只在用户点击「复刻此页 / 一键复刻」时才改。",
            instruction.trim(),
            design_rel_path,
            design_rel_path
        )
    } else {
        format!(
            "请按分析文档里这一页的结构、尺寸、组件、设计令牌、交互逻辑与状态，把这一页复刻进当前项目源码；如果之前已经实现过，就在原实现上调整到与设计一致。同一页面有多个状态设计稿时，要落成真实的状态切换逻辑（初始 / 加载 / 成功 / 失败等），不要只做静态单态。"
        )
    };
    if is_modify {
        return format!(
            r##"{marker}
现在只修改 UI 设计稿里的**一页/一个画板**；这是 UI 页的设计稿修改任务，不涉及项目源码。

页面：{name}
所属页面：{base_page}
状态：{state}
画板标识：{id}
备注：{note}
原型路由：{route}
原型切页选择器：{target}
{design_line}
{image_line}

【必读原型逻辑、说明与标签】
{logic}
- 当前工作目录是 `.forge/ui/`；项目原型逻辑在 `../prototype/index.html`、`../prototype/tags.json`、`../prototype/clues.json`（存在时用 Read 阅读），页面角色在 `.forge/arch.json`。
- 只改当前 state（{state}）的设计稿，保持与同页其它状态同一套设计语言；不要把详情页放进 tab。

任务：
{task}

必读与约束：
1. 当前工作目录是 `.forge/ui/`。先用 Read 打开 `analysis.md`，只看与「{name}」相关的章节；需要时也看同目录的 `pages.json` 与其它设计稿。
2. 在现有设计稿上做**最小范围**的修改，保留现有页面的整体风格与信息结构，只改与要求相关的部分；不要整体重写。
3. **只能写这一页的设计稿 `{design_rel_path}` 与本页改动记录 `{report}`**；严禁修改或新建任何其它文件（尤其是项目源码、`prototype/`、配置、`.forge/ui` 之外的任何路径）。
4. 设计稿保持单文件、自包含，可直接用浏览器打开；所有 CSS/JS 内联或引用同目录已有资源，不新增外部依赖。
5. 布局用 Flexbox / Grid 等语义化方式，不要整页绝对定位堆坐标。
6. 信息不足时按合理产品直觉补齐，并在结果里说明哪些是补全的。
7. 图片只作视觉对照，不要把预览图当生产素材裁切。

{guide}

完成后：
1. 把本次改动写入 `{report}`（当前目录，即 `.forge/ui/{report}`）：列出改动内容、补全/未实现的部分。
2. 用一两句话向用户说明设计稿改了什么。"##,
            name = page.name.trim(),
            base_page = base_page,
            state = state,
            id = if page.id.trim().is_empty() { "（未提供）" } else { page.id.trim() },
            note = if page.note.trim().is_empty() { "（无）" } else { page.note.trim() },
            route = if page.route.trim().is_empty() { "（无，按单页处理）" } else { page.route.trim() },
            target = if page.target.trim().is_empty() { "（无）" } else { page.target.trim() },
            logic = logic,
            design_line = design_line,
            image_line = image_line,
            task = task,
            design_rel_path = design_rel_path,
            report = report,
            guide = design_quality_guide(),
            marker = crate::builtin_skills::SKIP_POLICY_MARKER,
        );
    }
    format!(
        r##"现在只处理 UI 设计稿里的**一页/一个画板**，不要动其他页面，也不要顺手重构无关代码。

页面：{name}
所属页面：{base_page}
状态：{state}
画板标识：{id}
备注：{note}
原型路由：{route}
原型切页选择器：{target}
{design_line}
{image_line}

【必读原型逻辑、说明与标签（缺一不可）】
{logic}
- 先用 Read 打开 `prototype/index.html`（存在时）完整看交互与状态逻辑；再读 `.forge/prototype/tags.json`、`.forge/prototype/clues.json`、`.forge/arch.json`（存在时）——人工与自动标签都是需求，跳转参数、接口时机、状态条件都要落实。

任务：
{task}

必读与约束：
1. 先用 Read 打开 `.forge/ui/analysis.md`，只看与「{name}」相关的章节；需要时再看 `.forge/project.json` 与项目规范（CLAUDE.md / AGENTS.md / .cursorrules / 记忆技能）。
2. 严格按项目现有技术栈、组件库、路由和样式方案实现；优先复用已有组件与设计变量，不新增依赖。
3. 只改这一页涉及的源码文件；其他页面、公共组件除非本次修改确实需要，否则不动。
4. 布局用 Flexbox / Grid 等语义化方式，不要整页绝对定位堆坐标。
5. 设计稿 / 原型信息不足时按合理产品直觉补齐，并在结果里说明哪些是补全的。
6. 不要把原型样式原样搬进代码；有 UI 设计稿时以设计稿为准，按项目组件库重写。
7. 图片只作视觉对照，不要把预览图当生产素材裁切。

{guide}

完成后：
1. 把本次改动写入 `.forge/ui/{report}`：列出改动的文件、实现了什么、补全/未实现的部分。
2. 用一两句话向用户说明改了什么。"##,
        name = page.name.trim(),
        base_page = base_page,
        state = state,
        id = if page.id.trim().is_empty() { "（未提供）" } else { page.id.trim() },
        note = if page.note.trim().is_empty() { "（无）" } else { page.note.trim() },
        route = if page.route.trim().is_empty() { "（无，按单页处理）" } else { page.route.trim() },
        target = if page.target.trim().is_empty() { "（无）" } else { page.target.trim() },
        logic = logic,
        design_line = design_line,
        image_line = image_line,
        task = task,
        report = report,
        guide = design_quality_guide(),
    )
}

/// 把项目技术栈信息附到复刻提示词后面，避免提示词模板过长且便于单测。
pub fn with_project_meta(prompt: String, project_meta: &str) -> String {
    if project_meta.trim().is_empty() {
        return prompt;
    }
    let mini = project_meta.contains("miniprogram") || project_meta.contains("uniapp");
    let mini_rule = if mini {
        "\n\n---\n小程序 / uni-app 界面约束：按 750rpx 标准视图（设计稿宽 750rpx）设计；顶部预留状态栏 + 导航栏（合计约 176rpx），右上角保留胶囊按钮区域（约 174×64rpx，距右约 14rpx），标题/操作不得与胶囊重叠；顶部壳层保持平台无关，后续需要兼容抖音等其他小程序时只替换壳层。"
    } else {
        ""
    };
    let game_rule = if project_meta.contains("minigame") {
        if project_meta.contains("竖屏 9:16") {
            "\n\n---\n小游戏界面约束：方向锁定为竖屏 9:16（540×960），界面方案必须按竖屏组织；项目是纯代码 / 命令行引擎（Phaser / PixiJS / Three.js / 原生 Canvas / Godot / LayaAir / Talos Engine），界面通常直接画在游戏画布里；改 UI 时优先改游戏渲染代码与 HUD/场景样式，保持不需要可视化编辑器、不引入无法由代码生成的外部资源。"
        } else {
            "\n\n---\n小游戏界面约束：方向锁定为横屏 16:9（960×540），界面方案必须按横屏组织；项目是纯代码 / 命令行引擎（Phaser / PixiJS / Three.js / 原生 Canvas / Godot / LayaAir / Talos Engine），界面通常直接画在游戏画布里；改 UI 时优先改游戏渲染代码与 HUD/场景样式，保持不需要可视化编辑器、不引入无法由代码生成的外部资源。"
        }
    } else {
        ""
    };
    format!(
        "{}\n\n---\n项目登记的技术栈与选型门禁（项目类型 / 引擎 / 方向以这里为准，禁止更改；具体代码以实际工程为准）：\n{}{}{}",
        prompt, project_meta, mini_rule, game_rule
    )
}

/// 归一化复刻结果文档并写回时间。
pub fn finish_replica(dir: &Path) -> Result<UiState, String> {
    let target = replica_path(dir);
    let root = dir.join("REPLICA.md");
    if !non_empty(&target) && non_empty(&root) {
        fs::create_dir_all(target.parent().unwrap())
            .map_err(|e| format!("创建 UI 目录失败: {}", e))?;
        fs::rename(&root, &target).map_err(|e| format!("归档复刻结果失败: {}", e))?;
    }
    if !non_empty(&target) {
        return Err("复刻结束，但 Claude 没有写出 REPLICA.md".to_string());
    }
    let mut meta: UiMeta = fs::read_to_string(meta_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    meta.updated_at = now_label();
    fs::write(meta_path(dir), serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入 UI 信息失败: {}", e))?;
    Ok(state(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_kind_accepts_aliases() {
        assert_eq!(UiKind::parse("lanhu").unwrap(), UiKind::Lanhu);
        assert_eq!(UiKind::parse(" CODESIGN ").unwrap(), UiKind::Codesign);
        assert_eq!(UiKind::parse("Figma").unwrap(), UiKind::Figma);
        assert_eq!(UiKind::parse("原型").unwrap(), UiKind::Prototype);
        assert_eq!(UiKind::parse("prototype").unwrap(), UiKind::Prototype);
        assert!(UiKind::parse("sketch").is_err());
    }

    #[test]
    fn validate_link_rules() {
        assert!(validate_link("  https://lanhuapp.com/web#/item/x  ").is_ok());
        assert!(validate_link("").is_err());
        assert!(validate_link("ftp://x").is_err());
        assert!(validate_link("www.figma.com/file/x").is_err());
    }

    #[test]
    fn mcp_config_lanhu_requires_cookie_and_writes_env() {
        let dir = std::env::temp_dir().join(format!("forge-ui-lanhu-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(write_mcp_config(&dir, UiKind::Lanhu, "", "", "remote").is_err());
        let (p, allowed) = write_mcp_config(&dir, UiKind::Lanhu, "cookie-abc", "", "remote").unwrap();
        assert_eq!(allowed, "mcp__lanhu");
        let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["lanhu"]["env"]["LANHU_COOKIE"], "cookie-abc");
        remove_mcp_config(&dir, UiKind::Lanhu);
        assert!(!mcp_path(&dir, UiKind::Lanhu).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn miniprogram_project_meta_adds_status_bar_and_capsule_rules() {
        let p = with_project_meta(
            "生成首页".into(),
            "类型: miniprogram / 前端: wechat-native / UI: native / 后端: none / 数据库: ",
        );
        assert!(p.contains("750rpx"), "{p}");
        assert!(p.contains("状态栏") && p.contains("胶囊"), "{p}");
        assert!(p.contains("抖音"), "要为其他小程序平台留兼容说明: {p}");
        let pc = with_project_meta("生成首页".into(), "类型: pc / 前端: react / UI: antd");
        assert!(!pc.contains("胶囊"));
        let game = with_project_meta(
            "生成首页".into(),
            "类型: minigame / 前端: phaser / UI: none / 后端: none / 数据库: ",
        );
        assert!(game.contains("小游戏界面约束") && game.contains("Phaser"), "{game}");
    }

    #[test]
    fn prototype_kind_has_no_mcp_config() {
        let dir = std::env::temp_dir().join(format!("forge-ui-proto-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(write_mcp_config(&dir, UiKind::Prototype, "", "", "remote").is_err());
        assert!(!mcp_path(&dir, UiKind::Prototype).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prototype_prompt_asks_for_routes_and_quality() {
        let p = build_prototype_ui_prompt("");
        assert!(p.contains("prototype/index.html"));
        assert!(p.contains("pages.json"));
        assert!(p.contains("route"));
        assert!(p.contains("target"));
        assert!(p.contains("CSS 选择器"));
        assert!(p.contains("iconfont"));
        assert!(p.contains("Material Design 3"));
        assert!(p.contains("不要写 `imageUrl`"));
    }

    #[test]
    fn mcp_config_figma_mode_selects_url() {
        let dir = std::env::temp_dir().join(format!("forge-ui-figma-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let (p, _) = write_mcp_config(&dir, UiKind::Figma, "", "", "remote").unwrap();
        let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["figma"]["url"], "https://mcp.figma.com/mcp");

        let (p2, _) = write_mcp_config(&dir, UiKind::Figma, "", "", "desktop").unwrap();
        let v2: serde_json::Value = serde_json::from_str(&fs::read_to_string(p2).unwrap()).unwrap();
        assert_eq!(v2["mcpServers"]["figma"]["url"], "http://127.0.0.1:3845/mcp");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mcp_config_codesign_zero_config_and_cookie_mode() {
        let dir = std::env::temp_dir().join(format!("forge-ui-cs-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let (p, allowed) = write_mcp_config(&dir, UiKind::Codesign, "", "", "remote").unwrap();
        assert_eq!(allowed, "mcp__codesign");
        let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["codesign"]["args"][1], "codesign-mcp-v2@latest");

        let (p2, _) = write_mcp_config(&dir, UiKind::Codesign, "", "ck", "remote").unwrap();
        let v2: serde_json::Value = serde_json::from_str(&fs::read_to_string(p2).unwrap()).unwrap();
        assert_eq!(v2["mcpServers"]["codesign"]["env"]["CODESIGN_COOKIE"], "ck");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prompts_cover_all_platforms() {
        for k in [UiKind::Lanhu, UiKind::Codesign, UiKind::Figma] {
            let p = build_analyze_prompt(k, "https://x.test/d");
            assert!(p.contains(k.label()));
            assert!(p.contains("ANALYSIS.md"));
            assert!(p.contains("https://x.test/d"));
        }
        let rp = with_project_meta(build_replicate_prompt(&[], ""), "kind: pc, frontend: Vue3");
        assert!(rp.contains("analysis.md"));
        assert!(rp.contains("REPLICA.md"));
        assert!(rp.contains("Vue3"));
    }

    #[test]
    fn replicate_prompt_limits_scope_to_selected_pages() {
        // 不选 = 全量，提示词里不能出现「只做」
        let all = build_replicate_prompt(&[], "");
        assert!(all.contains("全部页面"));
        assert!(!all.contains("只做下面这些页面"));

        let some = build_replicate_prompt(&["首页".into(), " 详情页 ".into()], "");
        assert!(some.contains("只做下面这些页面"));
        assert!(some.contains("- 首页"));
        assert!(some.contains("- 详情页")); // 前后空格要去掉
        assert!(!some.contains("全部页面"));
    }

    #[test]
    fn pages_reads_array_and_wrapped_object() {
        let dir = std::env::temp_dir().join(format!("forge-ui-pages-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".forge/ui")).unwrap();

        // 老项目：文件不存在，返回空而不是报错
        assert!(pages(&dir).is_empty());

        fs::write(
            dir.join(PAGES_REL),
            r#"[{"name":"首页","id":"sec-1","note":"375x812"},{"name":"  "},{"name":"详情页"}]"#,
        )
        .unwrap();
        let list = pages(&dir);
        assert_eq!(list.len(), 2, "空名字要过滤掉");
        assert_eq!(list[0].name, "首页");
        assert_eq!(list[0].id, "sec-1");
        assert_eq!(list[1].name, "详情页");

        // Claude 写成 {"pages": [...]} 也要认
        fs::write(dir.join(PAGES_REL), r#"{"pages":[{"name":"设置"}]}"#).unwrap();
        assert_eq!(pages(&dir)[0].name, "设置");

        // 坏 JSON 不能让界面崩
        fs::write(dir.join(PAGES_REL), "{ broken").unwrap();
        assert!(pages(&dir).is_empty());

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn analysis_roundtrip_and_clear() {
        let dir = std::env::temp_dir().join(format!("forge-ui-rt-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(!state(&dir).has_analysis);
        fs::create_dir_all(dir.join(UI_REL)).unwrap();
        fs::write(dir.join("ANALYSIS.md"), "# 分析").unwrap();
        let st = finish_analysis(&dir, UiKind::Figma, "https://figma.com/file/x", 72000).unwrap();
        assert!(st.has_analysis);
        assert_eq!(st.kind, "figma");
        assert_eq!(st.kind_label, "Figma");
        assert_eq!(st.duration_ms, 72000, "分析耗时要能回传给左侧列表");
        assert_eq!(state(&dir).duration_ms, 72000, "耗时落盘后可读回");
        assert!(read_analysis(&dir).unwrap().contains("分析"));
        assert!(!dir.join("ANALYSIS.md").exists(), "根目录草稿应归档");

        fs::write(replica_path(&dir), "# 复刻").unwrap();
        let st2 = finish_replica(&dir).unwrap();
        assert!(st2.has_replica);

        clear(&dir).unwrap();
        let st3 = state(&dir);
        assert!(!st3.has_analysis && !st3.has_replica);
        assert!(read_analysis(&dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    fn seed_pages(dir: &Path, raw: &str) {
        fs::create_dir_all(dir.join(UI_REL)).unwrap();
        fs::write(dir.join(PAGES_REL), raw).unwrap();
    }

    #[test]
    fn pages_merge_status_and_prefer_user_image() {
        let dir = std::env::temp_dir().join(format!("forge-ui-merge-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(PAGES_REL).parent().unwrap()).unwrap();
        seed_pages(
            &dir,
            r#"[{"name":"首页","id":"a","note":"375x812","image":"pages/01-home.png","target":".bar [data-p=\"0\"]"},{"name":"详情页"}]"#,
        );
        fs::create_dir_all(pages_dir(&dir)).unwrap();
        fs::write(pages_dir(&dir).join("mine.png"), b"png").unwrap();
        let mut status = StatusFile::default();
        let e = status.pages.entry("首页".into()).or_default();
        e.image = "pages/mine.png".into();
        e.status = "modified".into();
        e.updated_at = "12:00".into();
        write_status(&dir, &status).unwrap();

        let list = pages_with_status(&dir);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].image, "pages/mine.png", "用户替换的图应优先");
        assert_eq!(list[0].status, "modified");
        assert_eq!(list[0].target, ".bar [data-p=\"0\"]");
        assert_eq!(list[1].status, "todo", "没有状态的页面默认未复刻");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_page_image_roundtrip_and_rejects_traversal() {
        let dir = std::env::temp_dir().join(format!("forge-ui-img-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        seed_pages(&dir, r#"[{"name":"首页"},{"name":"详情页"}]"#);

        // 1x1 PNG
        let data = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAusB9Wl2n0kAAAAASUVORK5CYII=";
        let list = save_page_image(&dir, 0, Some(data), None).unwrap();
        assert_eq!(list[0].image, "pages/01-首页.png");
        assert!(pages_dir(&dir).join("01-首页.png").is_file());
        let url = page_image_data_url(&dir, 0).unwrap();
        assert!(url.starts_with("data:image/png;base64,"));

        // 坏数据 / 越界路径都不能读出去
        assert!(save_page_image(&dir, 1, Some("not-an-image"), None).is_err());
        seed_pages(&dir, r#"[{"name":"首页","image":"../../etc/passwd"}]"#);
        let mut status = StatusFile::default();
        status.pages.insert("首页".into(), PageStatus::default());
        write_status(&dir, &status).unwrap();
        assert!(page_image_data_url(&dir, 0).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn page_prompt_carries_image_and_scope() {
        let page = UiPageInfo {
            name: "订单页".into(),
            id: "node-1".into(),
            note: "375x812".into(),
            image: "pages/02-order.png".into(),
            width: 375,
            height: 812,
            route: String::new(),
            target: String::new(),
            state: String::new(),
            base_page: String::new(),
            design: String::new(),
            status: "todo".into(),
            updated_at: String::new(),
            report: String::new(),
        };
        let p = build_page_prompt(&page, &page.image, "replicate", "", "");
        assert!(p.contains("订单页"));
        assert!(p.contains("pages/02-order.png"));
        assert!(p.contains("只处理"));
        assert!(p.contains("page-订单页.md"));
        assert!(!p.contains("用户要修改这一页"));

        let m = build_page_prompt(&page, "", "modify", "把主按钮改成橙色", "");
        assert!(m.contains("把主按钮改成橙色"));
        assert!(m.contains("这一页没有预览图"));
        // UI 页对话只改设计稿，不碰项目源码；源码由「复刻此页 / 一键复刻」执行
        assert!(m.contains("只改 UI，不改项目源码"), "{}", m);
        assert!(m.contains("严禁修改项目源码"), "{}", m);
        assert!(m.contains("designs/订单页.html"), "{}", m);
        assert!(m.contains("当前工作目录是 `.forge/ui/`"), "{}", m);

        let mut with_design = page.clone();
        with_design.design = "designs/订单页.html".into();
        let md = build_page_prompt(&with_design, "", "modify", "用更丰富的配色", "");
        assert!(md.contains("designs/订单页.html"), "{}", md);
        assert!(md.contains("只改 UI，不改项目源码"), "{}", md);
        assert!(!md.contains("把这一页复刻进当前项目源码"), "{}", md);
    }

    #[test]
    fn harvests_codesign_artifacts_by_screen_id() {
        let dir = std::env::temp_dir().join(format!("forge-ui-harvest-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        seed_pages(
            &dir,
            r#"[{"name":"首页","id":"sec-1"},{"name":"详情页","id":"sec-2"}]"#,
        );
        let screens = dir.join(".codesign-mcp/artifacts/share/screens");
        fs::create_dir_all(&screens).unwrap();
        fs::write(screens.join("sec-1-full.png"), b"png-1").unwrap();

        harvest_images(&dir, UiKind::Codesign, "", "");
        let list = pages_with_status(&dir);
        assert_eq!(list[0].image, "pages/01-首页.png");
        assert!(pages_dir(&dir).join("01-首页.png").is_file());
        assert!(list[1].image.is_empty(), "没截图的页面留空，不伪造");
        let gi = fs::read_to_string(dir.join(".gitignore")).unwrap();
        assert!(gi.contains(".codesign-mcp/"), "MCP 运行产物必须 git 忽略");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn image_url_field_parses_and_bad_scheme_is_ignored() {
        let dir = std::env::temp_dir().join(format!("forge-ui-url-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        seed_pages(
            &dir,
            r#"[{"name":"首页","imageUrl":"file:///etc/passwd"},{"name":"详情页","image_url":"https://x.test/a.png"}]"#,
        );
        let list = pages(&dir);
        assert_eq!(list[0].image_url, "file:///etc/passwd");
        assert_eq!(list[1].image_url, "https://x.test/a.png");
        // 非 http(s) 一律跳过，不会写出任何文件
        harvest_images(&dir, UiKind::Lanhu, "", "");
        assert!(pages_with_status(&dir)[0].image.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn design_prompt_requires_redesign_and_free_icons() {
        let pages = vec![UiPageInfo {
            name: "首页".into(),
            id: "home".into(),
            note: String::new(),
            image: String::new(),
            width: 390,
            height: 844,
            route: String::new(),
            target: String::new(),
            state: String::new(),
            base_page: String::new(),
            design: String::new(),
            status: "todo".into(),
            updated_at: String::new(),
            report: String::new(),
        }];
        let p = build_design_prompt(&pages, "");
        assert!(p.contains("不是把原素材复制"));
        assert!(p.contains("designs/首页.html"));
        assert!(p.contains("Iconify"));
        assert!(p.contains("Lucide"));
        assert!(p.contains("Material Design 3"));
        assert!(p.contains("4/8pt"));
        assert!(p.contains("禁止用 emoji"));
    }

    #[test]
    fn design_files_are_detected_and_reset() {
        let dir = std::env::temp_dir().join(format!("forge-ui-design-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(designs_dir(&dir)).unwrap();
        seed_pages(&dir, r#"[{"name":"首页","id":"home"}]"#);
        fs::write(
            design_path(&dir, "首页"),
            format!(
                "<!doctype html><html><head><style>:root{{--ink:#111;--muted:#777;--line:#ddd}}</style></head><body>{}</body></html>",
                "design".repeat(100)
            ),
        )
        .unwrap();
        let list = pages_with_status(&dir);
        assert_eq!(list[0].design, "designs/首页.html");
        assert!(read_design(&dir, 0).unwrap().contains("design"));
        assert!(design_issues(&dir, &list).is_empty());

        // 把原型 iframe 直接塞进来不算重绘
        fs::write(
            design_path(&dir, "首页"),
            format!(
                "<!doctype html><html><head><style>:root{{--ink:#111;--muted:#777;--line:#ddd}}</style></head><body><iframe src=\"prototype/index.html\"></iframe>{}</body></html>",
                "design".repeat(100)
            ),
        )
        .unwrap();
        assert_eq!(design_issues(&dir, &list)[0].0, "首页");

        write_status(&dir, &StatusFile::default()).unwrap();
        fs::write(design_path(&dir, "首页"), "broken").unwrap();
        assert_eq!(design_issues(&dir, &list)[0].0, "首页");

        reset_page_assets(&dir);
        assert!(!design_path(&dir, "首页").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn page_prompt_uses_prototype_route_when_no_image() {
        let page = UiPageInfo {
            name: "分类".into(),
            id: "category".into(),
            note: String::new(),
            image: String::new(),
            width: 375,
            height: 812,
            route: "#/category".into(),
            target: String::new(),
            state: String::new(),
            base_page: String::new(),
            design: String::new(),
            status: "todo".into(),
            updated_at: String::new(),
            report: String::new(),
        };
        let p = build_page_prompt(&page, "", "replicate", "", "");
        assert!(p.contains("原型路由：#/category"));
        assert!(p.contains("原型切页选择器：（无）"));
        assert!(p.contains("路由 `#/category`"));

        let mut target_page = page.clone();
        target_page.route = String::new();
        target_page.target = ".bar [data-p=\"2\"]".into();
        let p2 = build_page_prompt(&target_page, "", "replicate", "", "");
        assert!(p2.contains("切页选择器 `.bar [data-p=\"2\"]`"));
        assert!(p.contains("prototype/index.html"));
        assert!(p.contains("iconfont"));
        assert!(p.contains("WCAG AA"));
    }

    #[test]
    fn finish_page_task_marks_done_or_modified() {
        let dir = std::env::temp_dir().join(format!("forge-ui-done-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        seed_pages(&dir, r#"[{"name":"首页"}]"#);
        fs::create_dir_all(ui_dir(&dir)).unwrap();
        fs::write(ui_dir(&dir).join("page-首页.md"), "# 改动").unwrap();

        let info = finish_page_task(&dir, "首页", "modify").unwrap();
        assert_eq!(info.status, "modified");
        assert_eq!(info.report, "page-首页.md");
        assert!(!info.updated_at.is_empty());

        fs::write(ui_dir(&dir).join("page-首页.md"), "# 改动2").unwrap();
        let info2 = finish_page_task(&dir, "首页", "replicate").unwrap();
        assert_eq!(info2.status, "done");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore]
    fn icon_slicing_fetches_and_inlines_e2e() {
        let dir = std::env::temp_dir().join(format!("forge-ui-icons-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(designs_dir(&dir)).unwrap();
        seed_pages(&dir, r#"[{"name":"首页"}]"#);
        fs::write(
            design_path(&dir, "首页"),
            format!(
                "<!doctype html><html><head><style>:root{{--ink:#111;--muted:#777;--line:#ddd}}</style></head><body>{}<iconify-icon icon=\"lucide:home\"></iconify-icon><iconify-icon icon=\"lucide:search\"></iconify-icon><script src=\"https://code.iconify.design/iconify-icon/2.1.0/iconify-icon.min.js\"></script></body></html>",
                "卡片内容".repeat(80)
            ),
        )
        .unwrap();
        let list = pages_with_status(&dir);
        let (ok, failed) = inline_design_icons(&dir, &list);
        assert_eq!(ok, 2);
        assert_eq!(failed, 0);
        let html = fs::read_to_string(design_path(&dir, "首页")).unwrap();
        assert!(!html.contains("<iconify-icon"));
        assert!(html.contains("<svg"));
        assert!(!html.contains("code.iconify.design"));
        assert!(designs_dir(&dir).join("assets/icons/lucide-home.svg").exists());
        assert!(designs_dir(&dir).join("assets/icons/index.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn iconify_ids_are_extracted_and_sanitized() {
        assert_eq!(
            extract_icon_id(r#"<iconify-icon icon="lucide:home" width="20">"#).as_deref(),
            Some("lucide:home")
        );
        // data-icon 不能被误当成 icon
        assert_eq!(
            extract_icon_id(r#"<iconify-icon data-icon="x:y" icon='mdi:home'>"#).as_deref(),
            Some("mdi:home")
        );
        assert_eq!(
            iconify_url("lucide:home").unwrap().1,
            "lucide-home.svg".to_string()
        );
        assert!(iconify_url("../../etc:passwd").is_none());
        assert!(iconify_url("lucide:home/../../x").is_none());
    }

    #[test]
    fn pages_parse_states_and_prompts_require_multi_state_and_proto_logic() {
        let dir = std::env::temp_dir().join(format!("forge-ui-state-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(PAGES_REL).parent().unwrap()).unwrap();
        seed_pages(
            &dir,
            r##"[
              {"name":"图床首页（初始状态）","id":"home","basePage":"图床首页","state":"初始状态","route":"#/home",
               "note":"初始态不显示上传进度"},
              {"name":"图床首页（上传中）","id":"home","basePage":"图床首页","state":"上传中","route":"#/home",
               "note":"选择文件后显示上传中 68%"}
            ]"##,
        );
        let list = pages_with_status(&dir);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].state, "初始状态");
        assert_eq!(list[0].base_page, "图床首页");
        assert_eq!(list[1].state, "上传中");
        assert_eq!(list[1].base_page, "图床首页");

        let logic = "【功能标签与逻辑说明】\n1. [自动提炼] 【图床首页】上传进度只在调用上传接口后出现";
        let proto_prompt = build_prototype_ui_prompt(logic);
        assert!(proto_prompt.contains("<<<") || proto_prompt.contains("多状态"), "{proto_prompt}");
        assert!(proto_prompt.contains("tags.json") && proto_prompt.contains("clues.json"), "{}", proto_prompt);
        assert!(proto_prompt.contains("data-forge-chrome"), "要忽略预览切换条");
        assert!(proto_prompt.contains("basePage") && proto_prompt.contains("\"state\""), "{}", proto_prompt);
        assert!(proto_prompt.contains("上传进度只在调用上传接口后出现"), "逻辑标签要进分析提示词");

        let design = build_design_prompt(&list, logic);
        assert!(design.contains("所属页面：图床首页") && design.contains("状态：上传中"), "{design}");
        assert!(design.contains("上传进度只在调用上传接口后出现"), "{design}");
        assert!(design.contains("初始态不显示上传进度"), "{design}");

        let replicate = build_replicate_prompt(&["图床首页（上传中）".into()], logic);
        assert!(replicate.contains("原型逻辑") || replicate.contains("功能标签"), "{replicate}");
        assert!(replicate.contains("tags.json") && replicate.contains("clues.json"), "{replicate}");
        assert!(replicate.contains("多状态"), "{replicate}");

        let page = &list[1];
        let modify = build_page_prompt(page, "", "modify", "上传进度更醒目", logic);
        assert!(modify.contains("所属页面：图床首页") && modify.contains("状态：上传中"), "{modify}");
        assert!(modify.contains("上传进度只在调用上传接口后出现"), "{modify}");
        let rep = build_page_prompt(page, "", "replicate", "", logic);
        assert!(rep.contains("多状态") || rep.contains("状态：上传中"), "{rep}");
        assert!(rep.contains("tags.json") && rep.contains("clues.json"), "{rep}");
        fs::remove_dir_all(dir).unwrap();
    }

}
