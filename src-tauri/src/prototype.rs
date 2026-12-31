//! 原型导入：把本地文件或在线地址交给 Claude，转成项目内可直接预览的单文件原型。
//!
//! 产物统一落在 `<project>/prototype/` 下：
//! - `source/`：导入的原始文件（HTML / 图片 / PDF / 抓下来的网页），供 Claude 读取，也便于追溯
//! - `index.html`：Claude 生成的成品原型，前端原型 Tab 用 iframe 内嵌预览
//! - `meta.json`：来源与更新时间，用于判断「是否导入过」
//!
//! 这套产物与旧的画布草稿（`canvas.json`）互不覆盖：画布是可编辑草稿，index.html 是导入成品。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const PREVIEW_REL: &str = "prototype/index.html";
const META_REL: &str = "prototype/meta.json";
const SOURCE_REL: &str = "prototype/source";
const VERSIONS_REL: &str = ".forge/prototype/versions";
/// 历史版本最多保留几个（原型单文件通常几百 KB，30 个约十几 MB）
const MAX_VERSIONS: usize = 30;

/// 内联进提示词的源文件字符上限（再长就让 Claude 自己 Read 文件）
const MAX_INLINE_CHARS: usize = 120_000;
/// 抓取/复制的单个来源文件大小上限
const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
/// 整个文件夹来源累计复制大小上限（30MB）
const MAX_DIR_TOTAL_BYTES: usize = 30 * 1024 * 1024;
/// 文件夹来源最多纳入的文件个数
const MAX_DIR_FILES: usize = 80;
/// 文件夹扫描最大深度
const MAX_DIR_DEPTH: usize = 4;

/// 可以直接读取为文本、内联进提示词的扩展名
const TEXT_EXT: [&str; 14] = [
    "html", "htm", "txt", "md", "markdown", "svg", "json", "js", "jsx", "ts", "tsx", "css",
    "vue", "xml",
];
/// 文件夹里允许纳入的静态资源扩展名（图片/字体等，复制供 Claude Read，但不内联文本）
const ASSET_EXT: [&str; 10] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "woff", "woff2", "ttf",
];
/// 扫描文件夹时跳过的目录（依赖、构建产物、版本控制等）
const SKIP_DIRS: [&str; 14] = [
    "node_modules", ".git", ".svn", "dist", "build", "out", "target", "vendor", "coverage",
    ".next", ".nuxt", "__pycache__", ".idea", ".vscode",
];

/// 导入来源。前端传 `{kind:"file"|"dir", path}` 或 `{kind:"url", url}`。
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProtoSource {
    File { path: String },
    Dir { path: String },
    Url { url: String },
}

impl ProtoSource {
    pub fn kind(&self) -> &'static str {
        match self {
            ProtoSource::File { .. } => "file",
            ProtoSource::Dir { .. } => "dir",
            ProtoSource::Url { .. } => "url",
        }
    }

    pub fn label(&self) -> String {
        match self {
            ProtoSource::File { path } | ProtoSource::Dir { path } => Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.clone()),
            ProtoSource::Url { url } => url.clone(),
        }
    }
}

/// 从候选文件里挑主入口。
///
/// 之前的做法是「遍历时谁叫 index.html 就覆盖谁」，结果是**最后扫到的**那个赢——
/// 一个 `report/index.html` 会盖掉根目录的 `index.html`，Claude 拿去当主入口读，
/// 整个站点就理解偏了。这里改成按「层级最浅、名字最像入口」打分。
fn pick_main_entry(rel_files: &[PathBuf]) -> Option<String> {
    let norm = |p: &PathBuf| p.to_string_lossy().replace('\\', "/");
    let depth = |p: &PathBuf| p.components().count();
    let html: Vec<&PathBuf> = rel_files
        .iter()
        .filter(|p| {
            let s = norm(p).to_lowercase();
            s.ends_with(".html") || s.ends_with(".htm")
        })
        .collect();

    // 1) 根目录的 index.html 是毫无疑问的主入口
    if let Some(p) = html.iter().find(|p| norm(p) == "index.html") {
        return Some(norm(p));
    }
    // 2) 否则找一个最浅的 index.html
    if let Some(p) = html
        .iter()
        .filter(|p| norm(p).to_lowercase().ends_with("/index.html"))
        .min_by_key(|p| (depth(p), norm(p)))
    {
        return Some(norm(p));
    }
    // 3) 再退一步：任意最浅的 html
    if let Some(p) = html.iter().min_by_key(|p| (depth(p), norm(p))) {
        return Some(norm(p));
    }
    // 4) 一个 html 都没有就用清单里的第一个
    rel_files.first().map(norm)
}

/// 从文件夹来源里列出页面清单（相对路径），供提示词与补写轮次使用
fn list_pages(rel_files: &[PathBuf]) -> Vec<String> {
    rel_files
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|s| {
            let l = s.to_lowercase();
            l.ends_with(".html") || l.ends_with(".htm")
        })
        .collect()
}

/// 扫描到的来源文件已复制进原型目录，这里是给提示词/后续补写用的摘要
#[derive(Debug, Clone, Default)]
pub struct PreparedSource {
    /// 主入口在项目内的相对路径（如 `prototype/source/site/index.html`）
    pub entry: String,
    /// 可内联进提示词的文本（超预算时截断）
    pub inline: String,
    /// 来源页面清单（文件夹来源才有多个）
    pub pages: Vec<String>,
    /// 来源类型提示（Axure/墨刀专用解析时给出，写进提示词让 Claude 理解结构）
    pub source_hint: String,
}

/// 判断一个 URL 是否是 Axure 系原型（墨刀 axhub / Axure Cloud 等）。
/// 采用「域名 + 页面特征」双重判断：域名命中就直接认，否则靠调用方传入的外壳 HTML 特征。
pub fn is_axure_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    ["axhub.im", "axure.com", "axureshare.com", "axure.cloud"]
        .iter()
        .any(|h| lower.contains(h))
}

/// 从 Axure 的 document.js 里提取页面清单。
/// document.js 是压缩过的 `$axure.loadDocument(...)`，页面名以 `"xxx.html"` 形式出现，
/// 例如 `v="微信授权", z="微信授权.html"`。这里抓所有以 .html 结尾的字面量并去掉扩展名。
pub(crate) fn extract_axure_pages(document_js: &str) -> Vec<String> {
    let mut pages: Vec<String> = Vec::new();
    let bytes = document_js.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j] != b'"' {
                // 跳过转义
                if bytes[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            if j < bytes.len() {
                let lit = &document_js[start..j];
                if lit.len() > 5
                    && lit.len() < 120
                    && lit.to_lowercase().ends_with(".html")
                    && !lit.contains('/')
                    && !lit.contains('\\')
                {
                    let name = lit[..lit.len() - 5].to_string();
                    if !name.is_empty() && !pages.contains(&name) {
                        pages.push(name);
                    }
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    pages
}

/// 收集文件夹内值得交给 Claude 的文件：按相对路径排序，跳过垃圾目录/隐藏文件/锁文件。
fn collect_dir_files(root: &Path) -> Vec<PathBuf> {
    fn walk(base: &Path, dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > MAX_DIR_DEPTH || out.len() >= MAX_DIR_FILES {
            return;
        }
        let entries = match fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => return,
        };
        // 固定顺序，保证结果稳定可测
        let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if out.len() >= MAX_DIR_FILES {
                break;
            }
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                let lname = name.to_lowercase();
                if SKIP_DIRS.contains(&lname.as_str()) {
                    continue;
                }
                walk(base, &p, depth + 1, out);
            } else if p.is_file() {
                let ext = Path::new(&name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if ext == "lock" || name == "package-lock.json" || name == "yarn.lock" || name == "pnpm-lock.yaml" {
                    continue;
                }
                if is_text(&name) || ASSET_EXT.contains(&ext.as_str()) {
                    out.push(p.strip_prefix(base).unwrap_or(&p).to_path_buf());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, 0, &mut out);
    out
}

/// 一条从对话中提炼出的原型线索：用户说了什么、对原型意味着什么。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Clue {
    pub id: String,
    pub created_at: String,
    /// 用户原话 / 线索来源
    pub source: String,
    /// 提炼出的可执行要求（≤80 字）
    pub text: String,
    /// 这条线索用在哪一页；空 = 全局
    #[serde(default)]
    pub page: String,
    /// 是否已经据此优化过原型
    #[serde(default)]
    pub applied: bool,
    /// 线索状态：done | running | queued。
    /// 落盘的线索都是 done；running / queued 由前端在修改队列里临时展示。
    #[serde(default = "clue_status_done")]
    pub status: String,
}

fn clue_status_done() -> String {
    "done".to_string()
}

/// 线索清单，落盘在 `.forge/prototype/clues.json`，切项目 / 重启后仍在。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ClueList {
    #[serde(default)]
    pub clues: Vec<Clue>,
}

/// 用户标注或 Claude 自动提炼的原型功能标签：等同项目需求，落盘在
/// `.forge/prototype/tags.json`，重新导入 / 清空原型 / 重启应用都不能丢。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProtoTag {
    #[serde(default)]
    pub id: String,
    /// 类型：pin = 编号标签钉（默认，兼容老数据）；note = 录入需求文本（粉色虚线文本框）
    #[serde(default = "tag_kind_pin")]
    pub kind: String,
    /// 功能描述（必填）
    #[serde(default)]
    pub text: String,
    /// 归一化坐标（0~1，相对预览区宽高）
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub created_at: String,
    /// 来源：manual（人工添加，默认）| auto（Claude 自动提炼，和人工标签等效）
    #[serde(default)]
    pub source: String,
    /// 自动标签所属页面名（人工标签可为空）
    #[serde(default)]
    pub page: String,
    /// 标签钉绑定的元素选择器（说明类不绑定，可为空）
    #[serde(default)]
    pub anchor_selector: String,
    /// 标签钉绑定元素的文案摘要，用于悬浮提示与后续理解
    #[serde(default)]
    pub anchor_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TagList {
    #[serde(default)]
    pub tags: Vec<ProtoTag>,
}

pub fn tags_path(dir: &Path) -> PathBuf {
    dir.join(".forge/prototype/tags.json")
}

/// 读取功能标签。文件不存在当作还没有标签；内容损坏时返回错误而不是空列表，
/// 避免前端误以为标签没了又把空列表写回去覆盖掉原内容。
pub fn read_tags(dir: &Path) -> Result<Vec<ProtoTag>, String> {
    let p = tags_path(dir);
    let raw = match fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取功能标签失败: {}", e)),
    };
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    let list: TagList = serde_json::from_str(&raw)
        .map_err(|_| "功能标签文件内容损坏，已保留原文件未覆盖；请检查 .forge/prototype/tags.json".to_string())?;
    Ok(list.tags.into_iter().filter(|t| !t.text.trim().is_empty()).collect())
}

/// 保存功能标签：校验文本、坐标夹到 0~1、补齐 id/创建时间，写前先备份旧文件。
pub fn save_tags(dir: &Path, tags: &[ProtoTag]) -> Result<Vec<ProtoTag>, String> {
    let mut out: Vec<ProtoTag> = Vec::new();
    for t in tags {
        let text = t.text.trim().to_string();
        if text.is_empty() {
            return Err("标签内容不能为空，请填写功能描述".to_string());
        }
        if text.chars().count() > 4000 {
            return Err("单个标签内容过长，请精简到 4000 字以内".to_string());
        }
        let mut id = t.id.trim().to_string();
        if id.is_empty() {
            id = uuid::Uuid::new_v4().to_string();
        }
        if out.iter().any(|old| old.id == id) {
            return Err("标签标识重复，请刷新原型页后重试".to_string());
        }
        let norm = |v: f64| -> f64 {
            if v.is_nan() { 0.5 } else { v.clamp(0.0, 1.0) }
        };
        out.push(ProtoTag {
            id,
            kind: if t.kind.trim() == "note" { "note".to_string() } else { "pin".to_string() },
            text,
            x: norm(t.x),
            y: norm(t.y),
            created_at: if t.created_at.trim().is_empty() {
                chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
            } else {
                t.created_at.trim().to_string()
            },
            source: if t.source.trim() == "auto" { "auto".to_string() } else { "manual".to_string() },
            page: t.page.trim().chars().take(60).collect(),
            anchor_selector: t.anchor_selector.trim().chars().take(400).collect(),
            anchor_label: t.anchor_label.trim().chars().take(120).collect(),
        });
    }
    let p = tags_path(dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建标签目录失败: {}", e))?;
    }
    ensure_forge_ignored(dir);
    if p.is_file() {
        let _ = fs::copy(&p, p.with_extension("json.bak"));
    }
    let body = serde_json::to_string_pretty(&TagList { tags: out.clone() })
        .map_err(|e| format!("序列化功能标签失败: {}", e))?;
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, body).map_err(|e| format!("写入功能标签失败: {}", e))?;
    if fs::rename(&tmp, &p).is_err() {
        // Windows 上目标存在时 rename 可能失败：退化为直接写并清理临时文件
        let _ = fs::remove_file(&p);
        fs::rename(&tmp, &p).or_else(|_| fs::write(&p, serde_json::to_string_pretty(&TagList { tags: out.clone() }).unwrap_or_default()))
            .map_err(|e| format!("保存功能标签失败: {}", e))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(out)
}

/// 把功能标签拼成提示词段落：标签等同项目需求，所有理解和实现都必须覆盖。
/// 人工标签与 Claude 自动提炼的逻辑标签同等对待，只额外标注来源与所属页面。
pub fn tags_prompt_block(tags: &[ProtoTag]) -> String {
    if tags.is_empty() {
        return "（还没有标注功能标签或逻辑说明）".to_string();
    }
    tags.iter()
        .enumerate()
        .map(|(i, t)| {
            let src = if t.source.trim() == "auto" { "[自动提炼] " } else { "" };
            let page = if t.page.trim().is_empty() {
                String::new()
            } else {
                format!("页面：{}；", t.page.trim())
            };
            let anchor = if t.anchor_label.trim().is_empty() {
                String::new()
            } else {
                format!("绑定元素：{}；", t.anchor_label.trim())
            };
            format!(
                "{}. {}{}（{}{}位置：横向 {:.0}%，纵向 {:.0}%）",
                i + 1,
                src,
                t.text.trim(),
                page,
                anchor,
                t.x * 100.0,
                t.y * 100.0
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 人工 + 自动标签与历史线索拼成伪代码/UI 复刻都必须完整阅读的逻辑上下文。
pub fn logic_prompt_block(tags: &[ProtoTag], clues: &[Clue]) -> String {
    let tag_block = tags_prompt_block(tags);
    let clue_block = if clues.is_empty() {
        "（还没有历史线索）".to_string()
    } else {
        clues
            .iter()
            .map(|c| {
                format!(
                    "- [{}]{} —— {}",
                    if c.applied { "已应用" } else { "待应用" },
                    if c.page.is_empty() { "全局".to_string() } else { format!("页面 {}", c.page) },
                    c.text.trim()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "【功能标签与逻辑说明（人工标签 + Claude 自动提炼，全部等同项目需求）】\n{}\n\n【原型线索（历史对话提炼，务必延续）】\n{}",
        tag_block, clue_block
    )
}

fn is_auto_tag(t: &ProtoTag) -> bool {
    t.source.trim() == "auto"
}

fn auto_tag_pos(index: usize) -> (f64, f64) {
    let col = index % 2;
    let row = (index / 2) % 7;
    (
        if col == 0 { 0.28 } else { 0.72 },
        (0.18 + row as f64 * 0.11).min(0.88),
    )
}

fn format_interaction_text(
    page: &str,
    trigger: &str,
    target: &str,
    params: &str,
    effect: &str,
) -> String {
    let page = page.trim();
    let prefix = if page.is_empty() { String::new() } else { format!("【{}】", page) };
    let trigger = trigger.trim();
    let target = target.trim();
    let params = params.trim();
    let effect = effect.trim();
    let mut s = if !target.is_empty() {
        let t = if trigger.is_empty() { "点击" } else { trigger };
        let mut out = format!("{}{} → 跳转「{}」", prefix, t, target);
        if !params.is_empty() {
            out.push_str(&format!("，携带 {}", params));
        }
        out
    } else {
        let t = if trigger.is_empty() { "交互" } else { trigger };
        let mut out = format!("{}{}", prefix, t);
        if !params.is_empty() {
            out.push_str(&format!("（携带 {}）", params));
        }
        out
    };
    if !effect.is_empty() {
        if !target.is_empty() {
            s.push_str(&format!("；{}", effect));
        } else if s.ends_with('）') || !params.is_empty() {
            s.push_str(&format!("：{}", effect));
        } else {
            s.push_str(&format!("：{}", effect));
        }
    }
    s
}

/// 按架构规划生成自动逻辑标签：页面角色、关键跳转、携带参数、状态 / 接口条件。
/// 只生成 `source = auto` 的条目，由 [`seed_tags_from_plan`] 合并时保留人工标签。
pub fn auto_tags_from_plan(pages: &[crate::architect::PlanPage]) -> Vec<ProtoTag> {
    let now = now_label();
    // (page, text, kind, anchorLabel)：有明确触发元素的交互先按标签钉生成（前端再按
    // 元素文案/选择器模拟点选绑定到具体元素）；页面角色、状态说明没有具体元素，直接用说明。
    let mut items: Vec<(String, String, String, String)> = Vec::new();
    for page in pages {
        let name = page.name.trim();
        if name.is_empty() {
            continue;
        }
        if page.is_detail() {
            items.push((
                name.to_string(),
                format!("【{}】详情 / 流程页：由其他页面点击进入，不要放进顶部或底部 tab 导航", name),
                "note".to_string(),
                String::new(),
            ));
        }
        for it in &page.interactions {
            let text = format_interaction_text(
                name,
                &it.trigger,
                &it.target,
                &it.params,
                &it.effect,
            );
            if !text.trim().is_empty() {
                let trigger = it.trigger.trim().to_string();
                let kind = if trigger.is_empty() { "note" } else { "pin" };
                items.push((name.to_string(), text, kind.to_string(), trigger));
            }
        }
        for note in &page.notes {
            let n = note.trim();
            if n.is_empty() {
                continue;
            }
            let text = if n.starts_with('【') {
                n.to_string()
            } else {
                format!("【{}】{}", name, n)
            };
            items.push((name.to_string(), text, "note".to_string(), String::new()));
        }
    }
    let mut out: Vec<ProtoTag> = Vec::new();
    for (i, (page, text, kind, anchor_label)) in items.into_iter().enumerate() {
        if out.iter().any(|t| t.text == text) {
            continue;
        }
        let (x, y) = auto_tag_pos(out.len());
        let bound = kind == "pin";
        out.push(ProtoTag {
            id: format!("auto-plan-{:02}", i + 1),
            kind: kind.to_string(),
            text,
            x,
            y,
            created_at: now.clone(),
            source: "auto".to_string(),
            page,
            anchor_selector: String::new(),
            anchor_label: if bound { anchor_label.chars().take(120).collect() } else { String::new() },
        });
        if out.len() >= 24 {
            break;
        }
    }
    out
}

/// 用 Claude 规划结果刷新自动标签：保留全部人工标签，只替换自动生成的部分。
pub fn seed_tags_from_plan(
    dir: &Path,
    pages: &[crate::architect::PlanPage],
) -> Result<(), String> {
    let existing = read_tags(dir)?;
    let mut manual: Vec<ProtoTag> = existing.into_iter().filter(|t| !is_auto_tag(t)).collect();
    let auto = auto_tags_from_plan(pages);
    manual.extend(auto);
    if manual.is_empty() {
        return Ok(());
    }
    save_tags(dir, &manual).map(|_| ())
}

/// 清掉自动标签，保留人工标签（清空 / 重新导入 / 重新生成时调用）。
pub fn clear_auto_tags(dir: &Path) {
    let Ok(existing) = read_tags(dir) else {
        return; // 文件损坏时不动原文件，避免丢数据
    };
    if !existing.iter().any(is_auto_tag) {
        return;
    }
    let manual: Vec<ProtoTag> = existing.into_iter().filter(|t| !is_auto_tag(t)).collect();
    let _ = save_tags(dir, &manual);
}

/// 把 Claude 本轮提炼的逻辑标签合并进 tags.json。
/// `page` 为 Some 时只替换该页的旧自动标签，保留其它页自动标签与全部人工标签。
pub fn merge_auto_tags(
    dir: &Path,
    page: Option<&str>,
    mut incoming: Vec<ProtoTag>,
) -> Result<(), String> {
    if incoming.is_empty() {
        return Ok(());
    }
    let existing = read_tags(dir)?;
    let filter = page.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let mut out: Vec<ProtoTag> = existing
        .into_iter()
        .filter(|t| {
            if !is_auto_tag(t) {
                return true;
            }
            match &filter {
                Some(p) => t.page.trim() != p.as_str(),
                None => false,
            }
        })
        .collect();
    let manual_count = out.iter().take_while(|t| !is_auto_tag(t)).count();
    // 逐页生成时每次 PROTO_LOGIC 都从 01 开始编号；跨页合并必须去重，否则 save_tags 会因 id 重复整批失败
    let mut used_ids: std::collections::HashSet<String> = out.iter().map(|t| t.id.clone()).collect();
    for (i, tag) in incoming.iter_mut().enumerate() {
        tag.source = "auto".to_string();
        let (x, y) = auto_tag_pos(out.len());
        if !tag.x.is_finite() || !tag.y.is_finite() || (tag.x == 0.0 && tag.y == 0.0) {
            tag.x = x;
            tag.y = y;
        }
        let text = tag.text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        if out.iter().any(|t| t.text == text) {
            continue;
        }
        tag.text = text;
        let mut id = if tag.id.trim().is_empty() {
            format!("auto-logic-{}-{:02}", manual_count + i + 1, i + 1)
        } else {
            tag.id.trim().to_string()
        };
        if used_ids.contains(&id) {
            let base = id.clone();
            let mut k = 2usize;
            while used_ids.contains(&id) {
                id = format!("{}-{}", base, k);
                k += 1;
            }
        }
        used_ids.insert(id.clone());
        tag.id = id;
        out.push(tag.clone());
    }
    save_tags(dir, &out).map(|_| ())
}

fn json_str(v: &serde_json::Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(|x| x.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    String::new()
}

/// 从 Claude 回复的 `<<<PROTO_LOGIC>>>...<<<END>>>` 块解析自动逻辑标签。
/// 每条可以是交互（trigger/target/params/effect 或 note）或纯说明（note/text）。
pub fn parse_proto_logic(raw: &str) -> Vec<ProtoTag> {
    let Some(start) = raw.find("<<<PROTO_LOGIC>>>") else {
        return Vec::new();
    };
    let rest = &raw[start + "<<<PROTO_LOGIC>>>".len()..];
    let Some(end) = rest.find("<<<END>>>") else {
        return Vec::new();
    };
    let json = rest[..end].trim();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    // 兼容数组或 {"items":[...]} / {"logic":[...]} 包装
    let arr = v
        .as_array()
        .or_else(|| v.get("items").and_then(|x| x.as_array()))
        .or_else(|| v.get("logic").and_then(|x| x.as_array()))
        .or_else(|| v.get("tags").and_then(|x| x.as_array()));
    let Some(items) = arr else {
        return Vec::new();
    };
    let now = now_label();
    let mut out: Vec<ProtoTag> = Vec::new();
    for item in items {
        // (page, text, kind, selector, anchorLabel)
        let (page, text, kind, selector, anchor_label) = match item {
            serde_json::Value::String(s) => {
                let t = s.trim();
                if t.is_empty() {
                    continue;
                }
                // 纯字符串没有元素绑定信息，只能是说明
                (
                    String::new(),
                    t.to_string(),
                    "note".to_string(),
                    String::new(),
                    String::new(),
                )
            }
            serde_json::Value::Object(_) => {
                let page = json_str(item, &["page", "pageName", "page_name"]);
                let trigger = json_str(item, &["trigger", "action", "element", "control", "event"]);
                let target = json_str(item, &["target", "to", "targetPage", "next"]);
                let params = json_str(item, &["params", "param", "payload", "query", "carry", "id"]);
                let effect = json_str(item, &["effect", "behavior", "logic", "result", "description", "desc"]);
                let note = json_str(item, &["note", "text", "requirement"]);
                let kind_raw = json_str(item, &["kind", "type"]);
                let selector = json_str(
                    item,
                    &["selector", "anchorSelector", "anchor_selector", "cssSelector", "css_selector"],
                );
                let mut anchor_label = json_str(
                    item,
                    &["anchorLabel", "anchor_label", "elementLabel", "element_label", "label"],
                );
                if anchor_label.is_empty() && !trigger.is_empty() {
                    anchor_label = trigger.trim().chars().take(120).collect();
                }
                // 标签钉必须绑定具体元素：只有带 selector 或触发元素文案时才允许是 pin，
                // 其余（页面用途、状态条件、纯 effect 等）一律是说明。
                let explicit_note = kind_raw == "note" || kind_raw.contains("说明");
                let pin_like = !selector.is_empty() || !trigger.is_empty() || !anchor_label.is_empty();
                let kind = if explicit_note || !pin_like {
                    "note".to_string()
                } else {
                    "pin".to_string()
                };
                let text = if trigger.is_empty() && target.is_empty() && !effect.is_empty() && params.is_empty() {
                    // 只有 effect：当作该页的逻辑说明
                    let prefix = if page.is_empty() { String::new() } else { format!("【{}】", page) };
                    format!("{}{}", prefix, effect)
                } else if !trigger.is_empty() || !target.is_empty() || !params.is_empty() {
                    format_interaction_text(&page, &trigger, &target, &params, &effect)
                } else if !note.is_empty() {
                    let prefix = if page.is_empty() { String::new() } else { format!("【{}】", page) };
                    if note.starts_with('【') { note } else { format!("{}{}", prefix, note) }
                } else {
                    continue;
                };
                (page, text, kind, selector, anchor_label)
            }
            _ => continue,
        };
        let text = text.trim().to_string();
        if text.is_empty() || out.iter().any(|t| t.text == text) {
            continue;
        }
        let (x, y) = auto_tag_pos(out.len());
        let bound = kind == "pin";
        out.push(ProtoTag {
            id: format!("auto-logic-{:02}", out.len() + 1),
            kind,
            text,
            x,
            y,
            created_at: now.clone(),
            source: "auto".to_string(),
            page: page.chars().take(60).collect(),
            anchor_selector: if bound { selector.chars().take(400).collect() } else { String::new() },
            anchor_label: if bound { anchor_label.chars().take(120).collect() } else { String::new() },
        });
        if out.len() >= 20 {
            break;
        }
    }
    out
}

fn tag_kind_pin() -> String {
    "pin".to_string()
}

fn clues_path(dir: &Path) -> PathBuf {
    dir.join(".forge/prototype/clues.json")
}

/// 读取线索；文件损坏时返回空清单，不让原型页因为一份坏 JSON 打不开。
pub fn read_clues(dir: &Path) -> ClueList {
    fs::read_to_string(clues_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// 覆盖写线索清单（应用产物，不碰用户文件）。
pub fn write_clues(dir: &Path, list: &ClueList) -> Result<(), String> {
    let p = clues_path(dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建线索目录失败: {}", e))?;
    }
    fs::write(
        &p,
        serde_json::to_string_pretty(list).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("保存线索失败: {}", e))
}

/// 首版骨架单个页面任务的进度。只记状态，不记源码 / 令牌。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SkeletonTask {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub page: String,
    #[serde(default)]
    pub blocks: Vec<String>,
    /// queued | running | done | failed | paused
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub fallback: bool,
}

/// 首版骨架整体进度，落盘在 `.forge/prototype/skeleton.json`。
///
/// 1.1.19 及以前只把进度放在前端内存里，重启后从「页面规划线索」恢复时
/// 会把所有页面误判成已完成。落盘后就能如实恢复失败 / 暂停的页面。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SkeletonState {
    #[serde(default)]
    pub brief: String,
    /// planning | running | done | failed
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub tasks: Vec<SkeletonTask>,
}

fn skeleton_path(dir: &Path) -> PathBuf {
    dir.join(".forge/prototype/skeleton.json")
}

/// 读取首版骨架进度；文件不存在 / 为空 / 损坏时返回 None。
pub fn read_skeleton(dir: &Path) -> Option<SkeletonState> {
    fs::read_to_string(skeleton_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(|s: &SkeletonState| !s.tasks.is_empty())
}

/// 覆盖写首版骨架进度（应用产物，不碰用户文件）。
pub fn write_skeleton(dir: &Path, state: &SkeletonState) -> Result<(), String> {
    let p = skeleton_path(dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建骨架进度目录失败: {}", e))?;
    }
    fs::write(
        &p,
        serde_json::to_string_pretty(state).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("保存骨架进度失败: {}", e))
}

/// 1.1.19 及以前没有 skeleton.json 的老项目：用项目日志补一份真实进度。
///
/// 日志里「首版骨架第 N/M 页完成: 名称」记 done；只有「第 N/M 页: 名称 → 路径」
/// 没有完成记录的记 failed；日志里没出现过的页面记 paused。
/// 一条骨架日志都没有时返回 None，避免把「规划过」误当成「已完成」。
pub fn skeleton_from_logs(dir: &Path) -> Option<SkeletonState> {
    let clues = read_clues(dir);
    let parent = clues
        .clues
        .iter()
        .find(|c| c.source == "新建项目时的原型骨架描述")?;
    let pages: Vec<&Clue> = clues
        .clues
        .iter()
        .filter(|c| c.source == "新建项目时的页面规划")
        .collect();
    if pages.is_empty() {
        return None;
    }

    let mut done = std::collections::HashSet::new();
    let mut started = std::collections::HashSet::new();
    let log_dir = dir.join(".forge/logs");
    let mut files: Vec<PathBuf> = fs::read_dir(&log_dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().map(|x| x == "log").unwrap_or(false))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    for file in files {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        for line in text.lines() {
            let Some(pos) = line.find("首版骨架第 ") else {
                continue;
            };
            let rest = &line[pos..];
            if let Some(i) = rest.find(" 页完成: ") {
                let name = rest[i + " 页完成: ".len()..].trim();
                if !name.is_empty() {
                    done.insert(name.to_string());
                }
            } else if let Some(i) = rest.find(" 页: ") {
                let name = rest[i + " 页: ".len()..]
                    .split(" → ")
                    .next()
                    .unwrap_or("")
                    .trim();
                if !name.is_empty() {
                    started.insert(name.to_string());
                }
            }
        }
    }
    if done.is_empty() && started.is_empty() {
        return None;
    }

    let tasks: Vec<SkeletonTask> = pages
        .iter()
        .map(|c| {
            let page = c.page.trim().to_string();
            let status = if done.contains(&page) {
                "done"
            } else if started.contains(&page) {
                "failed"
            } else {
                "paused"
            };
            SkeletonTask {
                title: if page.is_empty() {
                    "页面".to_string()
                } else {
                    page.clone()
                },
                page,
                blocks: c
                    .text
                    .split(" · ")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
                status: status.to_string(),
                fallback: false,
            }
        })
        .collect();
    let all_done = tasks.iter().all(|t| t.status == "done");
    Some(SkeletonState {
        brief: parent.text.clone(),
        status: if all_done { "done" } else { "failed" }.to_string(),
        tasks,
    })
}

/// 把「新建项目 / 一句话创建」时的原始描述归档成第一条线索。
///
/// 首版原型已经按这句话生成，所以标记为已应用；重复执行不会产生重复条目。
/// 用例：用户写「单页项目，无 tab」，后续每次修改原型都能看到这条硬约束。
pub fn seed_clue_from_brief(dir: &Path, brief: &str) -> Result<(), String> {
    let text = brief.trim();
    if text.is_empty() {
        return Ok(());
    }
    let text: String = text.chars().take(80).collect();
    let mut list = read_clues(dir);
    if list.clues.iter().any(|c| c.text == text) {
        return Ok(());
    }
    list.clues.insert(
        0,
        Clue {
            id: uuid::Uuid::new_v4().to_string(),
            created_at: now_label(),
            source: "新建项目时的原型骨架描述".to_string(),
            text,
            page: String::new(),
            applied: true,
            status: "done".to_string(),
        },
    );
    list.clues.truncate(50);
    write_clues(dir, &list)
}

/// 按架构规划把每页拆成一条线索：页面名做分组，区块从上到下用 `·` 串起来。
///
/// 只写一条「新建项目时的原型骨架描述」太笼统，用户看不出这版骨架具体包含哪些页面、
/// 每页有哪些区块。这里把规划里的页面与区块直接落成线索，和画布上的结构一一对应。
/// 重复执行（同一项目重新生成）只替换同一页的规划线索，不会越积越多。
pub fn seed_clues_from_plan(
    dir: &Path,
    brief: &str,
    pages: &[crate::architect::PlanPage],
) -> Result<(), String> {
    seed_clue_from_brief(dir, brief)?;
    if pages.is_empty() {
        return Ok(());
    }
    let mut list = read_clues(dir);
    for page in pages {
        let name = page.name.trim();
        if name.is_empty() {
            continue;
        }
        let blocks: Vec<&str> = page
            .blocks
            .iter()
            .map(|b| b.trim())
            .filter(|b| !b.is_empty())
            .collect();
        let text = if blocks.is_empty() {
            if page.purpose.trim().is_empty() {
                format!("{} 页面骨架", name)
            } else {
                page.purpose.trim().to_string()
            }
        } else {
            blocks.join(" · ")
        };
        let text: String = text.chars().take(80).collect();
        // 同一页的旧规划线索用最新一条替换，避免反复规划堆出重复页面
        list.clues
            .retain(|c| !(c.page == name && c.source == "新建项目时的页面规划"));
        list.clues.push(Clue {
            id: uuid::Uuid::new_v4().to_string(),
            created_at: now_label(),
            source: "新建项目时的页面规划".to_string(),
            text,
            page: name.to_string(),
            applied: true,
            status: "done".to_string(),
        });
    }
    list.clues.truncate(50);
    write_clues(dir, &list)
}

/// 从 Claude 的回复里解析线索 JSON；解析不出就返回空清单（不阻断原型修改）。
///
/// 约定模型在回复末尾输出一段 `<<<CLUES>>>[...]<<<END>>>`，避免把正文里的
/// 普通 JSON 当线索。数组元素允许缺字段，逐条兜底。
/// 修改成功后归档为线索：模型没提炼出新线索时，用用户要求本身兜底一条，
/// 保证「本次修改」归档后历史里仍能看到改过什么。
pub fn instruction_clue(instruction: &str) -> Clue {
    let text = instruction.trim();
    Clue {
        id: uuid::Uuid::new_v4().to_string(),
        created_at: now_label(),
        source: text.chars().take(120).collect(),
        text: text.chars().take(80).collect(),
        page: String::new(),
        applied: true,
        status: "done".to_string(),
    }
}

pub fn parse_clues(raw: &str) -> Vec<Clue> {
    let Some(start) = raw.find("<<<CLUES>>>") else {
        return Vec::new();
    };
    let rest = &raw[start + "<<<CLUES>>>".len()..];
    let Some(end) = rest.find("<<<END>>>") else {
        return Vec::new();
    };
    let json = rest[..end].trim();
    let arr: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let Some(items) = arr.as_array() else {
        return Vec::new();
    };
    let stamp = now_label();
    items
        .iter()
        .filter_map(|v| {
            let text = v.get("text").and_then(|x| x.as_str()).unwrap_or("").trim();
            if text.is_empty() {
                return None;
            }
            Some(Clue {
                id: uuid::Uuid::new_v4().to_string(),
                created_at: v.get("createdAt").and_then(|x| x.as_str()).unwrap_or(&stamp).to_string(),
                source: v.get("source").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                text: text.chars().take(80).collect(),
                page: v.get("page").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                applied: true, // 这轮已经按它改过原型
                status: "done".to_string(),
            })
        })
        .take(20)
        .collect()
}

/// 返回给前端的原型状态（不含 HTML 正文，正文走 read_html 命令单独取）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrototypeState {
    pub exists: bool,
    pub source_kind: String,
    pub source_label: String,
    pub updated_at: String,
    pub preview_path: String,
    /// 最近一次「按 UI 规范生成代码」的时间，空 = 还没复刻过
    #[serde(default)]
    pub replica_at: String,
    /// 上次解析耗时（毫秒，0 = 没记录）——左侧项目列表要显示它
    #[serde(default)]
    pub duration_ms: u64,
    /// 来源里有几个页面（文件夹来源统计 HTML 个数，单文件/URL 为 1）
    #[serde(default)]
    pub page_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ProtoMeta {
    #[serde(default)]
    source_kind: String,
    #[serde(default)]
    source_label: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    replica_at: String,
    #[serde(default)]
    duration_ms: u64,
    #[serde(default)]
    page_count: u32,
}

pub fn preview_path(dir: &Path) -> PathBuf {
    dir.join(PREVIEW_REL)
}
fn meta_path(dir: &Path) -> PathBuf {
    dir.join(META_REL)
}
fn source_dir(dir: &Path) -> PathBuf {
    dir.join(SOURCE_REL)
}

fn now_label() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

fn is_text(name: &str) -> bool {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    TEXT_EXT.contains(&ext.as_str())
}

/// 一条原型历史版本记录。正文单独存 `prototype/versions/<id>.html`，
/// 索引统一放 `prototype/versions/index.json`（新版本在前）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionEntry {
    pub id: String,
    pub created_at: String,
    pub label: String,
    pub size: u64,
}

fn versions_dir(dir: &Path) -> PathBuf {
    dir.join(VERSIONS_REL)
}

/// 历史版本放在 `.forge/` 下，写之前确保它被 git 忽略（老项目可能没有这一条）。
fn ensure_forge_ignored(dir: &Path) {
    let gi = dir.join(".gitignore");
    let cur = fs::read_to_string(&gi).unwrap_or_default();
    if cur.lines().any(|l| l.trim().trim_end_matches('/') == ".forge") {
        return;
    }
    let mut next = cur;
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    next.push_str(".forge/\n");
    let _ = fs::write(&gi, next);
}
fn version_index(dir: &Path) -> PathBuf {
    versions_dir(dir).join("index.json")
}
fn version_file(dir: &Path, id: &str) -> PathBuf {
    versions_dir(dir).join(format!("{}.html", id))
}

/// 历史版本只有 id 是前端传进来的，必须严格限制字符，防止 `../` 之类的路径穿越。
fn valid_version_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn load_versions(dir: &Path) -> Vec<VersionEntry> {
    fs::read_to_string(version_index(dir))
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<VersionEntry>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|v| valid_version_id(&v.id) && version_file(dir, &v.id).is_file())
        .collect()
}

fn save_versions(dir: &Path, list: &[VersionEntry]) -> Result<(), String> {
    ensure_forge_ignored(dir);
    let vd = versions_dir(dir);
    fs::create_dir_all(&vd).map_err(|e| format!("创建原型版本目录失败: {}", e))?;
    fs::write(
        version_index(dir),
        serde_json::to_string_pretty(list).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("写入原型版本索引失败: {}", e))
}

/// 把当前 `prototype/index.html` 存一份历史版本。
///
/// 内容和最新一版完全一样时直接跳过（避免「点一次保存就多一条」）。
/// 返回新版本；没有可存内容或内容没变时返回 `None`。
pub fn snapshot_version(dir: &Path, label: &str) -> Result<Option<VersionEntry>, String> {
    let bytes = match fs::read(preview_path(dir)) {
        Ok(b) if !b.is_empty() => b,
        _ => return Ok(None),
    };
    let mut list = load_versions(dir);
    if let Some(first) = list.first() {
        if fs::read(version_file(dir, &first.id))
            .map(|b| b == bytes)
            .unwrap_or(false)
        {
            return Ok(None);
        }
    }

    let now = chrono::Local::now();
    let base = now.format("%Y%m%d-%H%M%S-%3f").to_string();
    let mut id = base.clone();
    let mut n = 1;
    while version_file(dir, &id).exists() {
        n += 1;
        id = format!("{}-{}", base, n);
    }

    let vd = versions_dir(dir);
    ensure_forge_ignored(dir);
    fs::create_dir_all(&vd).map_err(|e| format!("创建原型版本目录失败: {}", e))?;
    fs::write(version_file(dir, &id), &bytes)
        .map_err(|e| format!("写入原型历史版本失败: {}", e))?;

    let entry = VersionEntry {
        id,
        created_at: now.format("%Y-%m-%d %H:%M:%S").to_string(),
        label: if label.trim().is_empty() {
            "自动保存".to_string()
        } else {
            label.trim().to_string()
        },
        size: bytes.len() as u64,
    };
    list.insert(0, entry.clone());
    while list.len() > MAX_VERSIONS {
        if let Some(old) = list.pop() {
            let _ = fs::remove_file(version_file(dir, &old.id));
        }
    }
    save_versions(dir, &list)?;
    Ok(Some(entry))
}

/// 历史版本列表（新版本在前）。索引损坏时返回空列表，不影响当前原型。
pub fn list_versions(dir: &Path) -> Vec<VersionEntry> {
    load_versions(dir)
}

/// 读某个历史版本的 HTML，用于前端在预览里切换查看。
pub fn read_version(dir: &Path, id: &str) -> Result<String, String> {
    if !valid_version_id(id) {
        return Err("版本标识不合法".to_string());
    }
    let p = version_file(dir, id);
    if !p.is_file() {
        return Err("这个历史版本不存在（可能已被清理）".to_string());
    }
    fs::read_to_string(&p).map_err(|e| format!("读取历史版本失败: {}", e))
}

/// 恢复到某个历史版本。
///
/// 恢复前先把当前内容存一份「恢复前自动备份」，所以点错了还能再切回来。
pub fn restore_version(dir: &Path, id: &str) -> Result<PrototypeState, String> {
    let html = read_version(dir, id)?;
    let _ = snapshot_version(dir, "恢复前自动备份");
    let p = preview_path(dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建原型目录失败: {}", e))?;
    }
    fs::write(&p, html).map_err(|e| format!("恢复原型版本失败: {}", e))?;
    refresh_updated_at(dir)?;
    Ok(state(dir))
}

/// 读取当前原型状态。没有导入过（或成品被删）时返回 exists=false。
pub fn state(dir: &Path) -> PrototypeState {
    let exists = preview_path(dir)
        .metadata()
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false);
    let meta: ProtoMeta = fs::read_to_string(meta_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    PrototypeState {
        exists,
        source_kind: meta.source_kind,
        source_label: meta.source_label,
        updated_at: meta.updated_at,
        preview_path: if exists {
            dir.join(PREVIEW_REL).to_string_lossy().to_string()
        } else {
            String::new()
        },
        replica_at: meta.replica_at,
        duration_ms: meta.duration_ms,
        page_count: meta.page_count,
    }
}

/// 读成品原型 HTML。前端把它转成 data: URL 填进 iframe（不能用 srcdoc，见前端注释）。
pub fn read_html(dir: &Path) -> Result<String, String> {
    let p = preview_path(dir);
    if !p.is_file() {
        return Err("还没有导入原型".to_string());
    }
    fs::read_to_string(&p).map_err(|e| format!("读取原型预览失败: {}", e))
}

/// 清空导入产物（重新上传时先清干净，避免半新半旧）。
pub fn clear(dir: &Path) -> Result<(), String> {
    let _ = fs::remove_file(preview_path(dir));
    let _ = fs::remove_file(meta_path(dir));
    // 旧画布草稿和新成品已经对不上：留着它，用户下次在画布编辑器里保存时
    // 会把刚生成的原型覆盖回旧模板。
    let _ = fs::remove_file(dir.join("prototype/canvas.json"));
    let sd = source_dir(dir);
    if sd.is_dir() {
        let _ = fs::remove_dir_all(&sd);
    }
    // 重新导入 = 新原型，旧版本没有对照价值
    let vd = versions_dir(dir);
    if vd.is_dir() {
        let _ = fs::remove_dir_all(&vd);
    }
    // 线索跟着原型走：重新导入视为新一轮，清掉旧线索
    let _ = fs::remove_file(clues_path(dir));
    // 功能标签等同项目需求，按要求不允许丢失：重新导入 / 清空原型都保留
    // 人工标签；Claude 自动提炼的旧逻辑标签属于上一版原型，一并清掉避免误导。
    clear_auto_tags(dir);
    Ok(())
}

/// 写来源元信息。duration_ms 是本次解析耗时（左侧项目列表要显示它）。
fn write_meta(dir: &Path, source: &ProtoSource, duration_ms: u64, page_count: u32) -> Result<(), String> {
    let p = meta_path(dir);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建原型目录失败: {}", e))?;
    }
    let meta = ProtoMeta {
        source_kind: source.kind().to_string(),
        source_label: source.label(),
        updated_at: now_label(),
        // 重新导入 = 新原型，之前的复刻记录作废
        replica_at: String::new(),
        duration_ms,
        page_count,
    };
    fs::write(&p, serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入原型信息失败: {}", e))
}

/// 把来源落到 `prototype/source/`，返回主入口、可内联文本与页面清单。
///
/// 注意主入口的选择：见 [`pick_main_entry`]，根目录 index.html 优先，
/// 不会被某个子目录里同名文件抢走。
pub fn prepare_source(dir: &Path, source: &ProtoSource) -> Result<PreparedSource, String> {
    let sd = source_dir(dir);
    fs::create_dir_all(&sd).map_err(|e| format!("创建原型来源目录失败: {}", e))?;

    match source {
        ProtoSource::File { path } => {
            let from = Path::new(path);
            if !from.is_file() {
                return Err(format!("原型文件不存在: {}", path));
            }
            let size = from.metadata().map_err(|e| e.to_string())?.len() as usize;
            if size > MAX_SOURCE_BYTES {
                return Err(format!(
                    "原型文件超过 {} MB，请先压缩或截取",
                    MAX_SOURCE_BYTES / 1024 / 1024
                ));
            }
            let name = from
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "source".to_string());
            let to = sd.join(&name);
            fs::copy(from, &to).map_err(|e| format!("复制原型文件失败: {}", e))?;
            let lower = name.to_lowercase();
            let is_html = lower.ends_with(".html") || lower.ends_with(".htm");
            let inline = if is_text(&name) {
                fs::read_to_string(&to)
                    .unwrap_or_default()
                    .chars()
                    .take(MAX_INLINE_CHARS)
                    .collect()
            } else {
                String::new()
            };
            Ok(PreparedSource {
                entry: format!("{}/{}", SOURCE_REL, name),
                inline,
                pages: if is_html { vec![name] } else { Vec::new() },
                source_hint: String::new(),
            })
        }
        ProtoSource::Dir { path } => {
            let from = Path::new(path);
            if !from.is_dir() {
                return Err(format!("原型文件夹不存在: {}", path));
            }
            let rel_files = collect_dir_files(from);
            if rel_files.is_empty() {
                return Err(format!("原型文件夹里没有可识别的 HTML / 文本 / 图片文件: {}", path));
            }
            let root_name = from
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "prototype".to_string());
            let dest_root = sd.join(&root_name);
            fs::create_dir_all(&dest_root)
                .map_err(|e| format!("创建原型来源子目录失败: {}", e))?;

            let mut total: usize = 0;
            let mut manifest: Vec<String> = Vec::new();
            let mut inline_parts: Vec<String> = Vec::new();
            let mut inline_chars: usize = 0;

            for rel in &rel_files {
                let src_file = from.join(rel);
                let size = match src_file.metadata() {
                    Ok(m) if m.is_file() => m.len() as usize,
                    _ => continue,
                };
                if size > MAX_SOURCE_BYTES || total + size > MAX_DIR_TOTAL_BYTES {
                    continue;
                }
                let dest_file = dest_root.join(rel);
                if let Some(parent) = dest_file.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::copy(&src_file, &dest_file).is_err() {
                    continue;
                }
                total += size;
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                manifest.push(rel_str.clone());

                if is_text(&rel_str) && inline_chars < MAX_INLINE_CHARS {
                    let text = fs::read_to_string(&dest_file).unwrap_or_default();
                    let room = MAX_INLINE_CHARS - inline_chars;
                    let take: String = text.chars().take(room).collect();
                    inline_chars += take.chars().count();
                    inline_parts.push(format!("===== {} =====\n{}", rel_str, take));
                }
            }

            if manifest.is_empty() {
                return Err(format!("原型文件夹里的文件都超过大小上限，无法导入: {}", path));
            }
            // 主入口按「最浅、最像入口」挑，不再被遍历顺序左右
            let entry_rel = pick_main_entry(&rel_files)
                .filter(|e| manifest.contains(e))
                .unwrap_or_else(|| manifest[0].clone());
            let manifest_paths: Vec<PathBuf> = manifest.iter().map(PathBuf::from).collect();
            let page_count = list_pages(&manifest_paths).len();
            let manifest_text = format!(
                "文件清单（共 {} 个，其中页面 {} 个）：\n{}",
                manifest.len(),
                page_count,
                manifest.join("\n")
            );
            let inline = if inline_parts.is_empty() {
                manifest_text
            } else {
                format!("{}\n\n{}", manifest_text, inline_parts.join("\n\n"))
            };
            Ok(PreparedSource {
                entry: format!("{}/{}/{}", SOURCE_REL, root_name, entry_rel),
                inline,
                pages: list_pages(&manifest_paths),
                source_hint: String::new(),
            })
        }
        ProtoSource::Url { url } => {
            let trimmed = url.trim();
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                return Err("原型地址需要以 http:// 或 https:// 开头".to_string());
            }
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(30))
                .cookie_store(true)
                .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36")
                .build()
                .map_err(|e| format!("创建网络客户端失败: {}", e))?;
            let resp = client
                .get(trimmed)
                .send()
                .map_err(|e| format!("抓取原型地址失败: {}", e))?;
            let status = resp.status();
            if !status.is_success() {
                return Err(format!("抓取原型地址失败: HTTP {}", status.as_u16()));
            }
            let bytes = resp
                .bytes()
                .map_err(|e| format!("读取原型地址内容失败: {}", e))?;

            let shell = String::from_utf8_lossy(&bytes);
            // Axure / 墨刀：外壳只是播放器，真正内容在 document.js + 逐页 data.js。
            // 必须沿用同一 client（会话 Cookie），否则逐页资源返回 403。
            if is_axure_url(trimmed) || shell.contains("$axure.loadDocument") {
                return prepare_axure(&client, trimmed, &shell, &sd);
            }

            let bytes = if bytes.len() > MAX_SOURCE_BYTES {
                &bytes[..MAX_SOURCE_BYTES]
            } else {
                &bytes[..]
            };
            let name = "imported.html";
            let to = sd.join(name);
            fs::write(&to, bytes).map_err(|e| format!("保存原型地址内容失败: {}", e))?;
            let inline = String::from_utf8_lossy(bytes)
                .chars()
                .take(MAX_INLINE_CHARS)
                .collect();
            Ok(PreparedSource {
                entry: format!("{}/{}", SOURCE_REL, name),
                inline,
                pages: vec![name.to_string()],
                source_hint: String::new(),
            })
        }
    }
}

use std::time::Duration;

/// 抓取 Axure / 墨刀原型的完整资源树。
///
/// 外壳 HTML（播放器）不含页面内容，真正内容分散在：
/// - `data/document.js`：sitemap，列出所有页面名
/// - `<页名>.html`：每个页面的 div 骨架
/// - `files/<页名>/data.js`：页面里的文案 / 组件属性
/// - `images/<页名>/`：页面图片
///
/// 全部沿用同一 client（会话 Cookie），否则逐页资源 403。
/// 落盘到 source 子目录供 Claude Read，同时生成结构化摘要内联进提示词。
fn prepare_axure(
    client: &reqwest::blocking::Client,
    url: &str,
    shell: &str,
    sd: &Path,
) -> Result<PreparedSource, String> {
    // base 目录：优先用 <base href>，否则取 URL 去掉 hash/query 后的目录部分
    let base = shell
        .find("<base")
        .and_then(|p| shell[p..].find("href=\"").map(|q| p + q + 6))
        .and_then(|start| {
            shell[start..]
                .find('"')
                .map(|end| shell[start..start + end].to_string())
        })
        .unwrap_or_else(|| {
            let no_frag = url.split('#').next().unwrap_or(url);
            no_frag.trim_end_matches('/').to_string()
        });
    let base = base.trim_end_matches('/').to_string();

    // 1) document.js → 页面清单
    let doc_url = format!("{}/data/document.js", base);
    let doc_resp = client
        .get(&doc_url)
        .header("Referer", url)
        .send()
        .map_err(|e| format!("抓取原型页面清单失败: {}", e))?;
    if !doc_resp.status().is_success() {
        return Err(format!(
            "抓取原型页面清单失败: HTTP {}（该原型可能需要登录或已过分享期）",
            doc_resp.status().as_u16()
        ));
    }
    let doc_bytes = doc_resp
        .bytes()
        .map_err(|e| format!("读取原型页面清单失败: {}", e))?;
    let doc_text = String::from_utf8_lossy(&doc_bytes).to_string();
    let pages = extract_axure_pages(&doc_text);
    if pages.is_empty() {
        return Err("没能从原型里读出页面清单，可能是非标准 Axure 导出".to_string());
    }

    // 落盘 document.js 与外壳，供 Claude Read
    let ax_root = sd.join("axure");
    fs::create_dir_all(&ax_root).map_err(|e| format!("创建原型资源目录失败: {}", e))?;
    fs::write(ax_root.join("document.js"), &doc_text).ok();
    fs::write(ax_root.join("shell.html"), shell.as_bytes()).ok();

    // 2) 逐页抓 HTML 骨架 + data.js 文案（限制页数，避免把导出站点整个爬下来）
    let max_pages = pages.len().min(60);
    let mut per_page_summaries: Vec<String> = Vec::new();
    let mut total_bytes: usize = 0;
    for (idx, page) in pages.iter().take(max_pages).enumerate() {
        if total_bytes > MAX_DIR_TOTAL_BYTES {
            break;
        }
        let enc = urlencoding(page);
        let page_dir = ax_root.join(format!("{:02}", idx + 1));
        let _ = fs::create_dir_all(&page_dir);

        let mut detail = format!("### {}（第 {} 页）\n", page, idx + 1);
        // 页面骨架 HTML
        let page_url = format!("{}/{}", base, enc);
        if let Ok(r) = client.get(&page_url).header("Referer", url).send() {
            if r.status().is_success() {
                if let Ok(b) = r.bytes() {
                    total_bytes += b.len();
                    fs::write(page_dir.join("page.html"), &b).ok();
                    let html = String::from_utf8_lossy(&b);
                    // 图片引用相对路径列出来，Claude 可据此还原视觉分区
                    let imgs: Vec<&str> = html
                        .match_indices("src=\"")
                        .filter_map(|(i, _)| {
                            let rest = &html[i + 5..];
                            rest.find('"').map(|e| &rest[..e])
                        })
                        .filter(|s| s.ends_with(".png") || s.ends_with(".jpg") || s.ends_with(".gif"))
                        .take(12)
                        .collect();
                    if !imgs.is_empty() {
                        detail.push_str(&format!("图片资源：{}\n", imgs.join("、")));
                    }
                }
            }
        }
        // 页面文案 data.js
        let data_url = format!("{}/files/{}/data.js", base, enc);
        if let Ok(r) = client.get(&data_url).header("Referer", url).send() {
            if r.status().is_success() {
                if let Ok(b) = r.bytes() {
                    total_bytes += b.len();
                    fs::write(page_dir.join("data.js"), &b).ok();
                    let text = String::from_utf8_lossy(&b);
                    let strings = extract_axure_strings(&text);
                    if !strings.is_empty() {
                        detail.push_str(&format!("文案与字段：{}\n", strings.join(" / ")));
                    }
                }
            }
        }
        per_page_summaries.push(detail);
    }

    // 3) 组装摘要（内联进提示词）
    let mut summary = format!(
        "来源是一个 Axure / 墨刀在线原型（共 {} 页）。注意：外层网页只是播放器外壳，不是页面内容。\n\
         已把每一页的 HTML 骨架与 data.js 文案落盘到 `prototype/source/axure/NN/`，摘要如下：\n\n",
        pages.len()
    );
    for s in &per_page_summaries {
        summary.push_str(s);
        summary.push('\n');
    }
    let inline: String = summary.chars().take(MAX_INLINE_CHARS).collect();

    Ok(PreparedSource {
        entry: format!("{}/axure/document.js", SOURCE_REL),
        inline,
        pages,
        source_hint: "axure".to_string(),
    })
}

/// 极简 URL 路径编码：把非 ASCII 和少数特殊字符转成 %XX（UTF-8 字节）。
fn urlencoding(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// 从 Axure data.js 里提取可读的字符串字面量（中文文案 / 字段名），过滤掉 JS 关键字和单字母变量。
fn extract_axure_strings(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() {
                if bytes[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if bytes[j] == b'"' {
                    break;
                }
                j += 1;
            }
            if j <= bytes.len() {
                if let Ok(s) = std::str::from_utf8(&bytes[start..j]) {
                    let t = s.trim();
                    let meaningful = t.chars().count() >= 2
                        && t.chars().any(|c| c.is_alphanumeric() || (c as u32) > 0x2E80)
                        && !matches!(
                            t,
                            "true" | "false" | "null" | "id" | "type" | "url" | "children" | "text"
                        );
                    if meaningful && !out.iter().any(|x| x == t) {
                        out.push(t.to_string());
                    }
                }
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out.into_iter().take(60).collect()
}

/// 页面清单渲染成提示词里的有序列表
fn pages_block(pages: &[String]) -> String {
    if pages.is_empty() {
        return String::new();
    }
    let list: Vec<String> = pages.iter().map(|p| format!("- {}", p)).collect();
    format!(
        "来源包含 {} 个页面，逐个都要实现：\n{}",
        pages.len(),
        list.join("\n")
    )
}

/// 构造给 Claude 的解析提示词。
///
/// 这里是**一次真实事故**之后重写的：一个 18 页的文件夹，一次 Write 写不完，
/// Claude 就把页面模板留成了 `/* __ROUTES__ */` 占位符，预览一片空白。
/// 所以现在明确要求分批写入、禁止占位符、给出页面预算，并要求写完自检。
/// 每个原型步骤开头先问「我需要什么？」，列清页面 / 状态 / 交互 / 资产需求再动手；
/// 同时带上项目铁律「界面信息克制」规范（`ui_rule`），所有原型提示词统一复用。
fn need_first_lead() -> String {
    format!(
        "{}{}\n\n",
        crate::need_first::lead(
            "原型",
            "列出本次原型需要的页面 / 区块 / 交互与状态 / 数据 / 素材与资产需求（小游戏还要在 prototype/index.html 出具 #forge-asset-manifest 资产需求清单）",
        ),
        crate::ui_rule::block()
    )
}

pub fn build_prompt(source: &ProtoSource, prepared: &PreparedSource) -> String {
    // 工作目录限定在 `prototype/`，提示词里的路径也统一按相对该目录书写。
    let rel = prepared
        .entry
        .strip_prefix("prototype/")
        .unwrap_or(&prepared.entry)
        .to_string();
    let rel = &rel;
    let is_dir = matches!(source, ProtoSource::Dir { .. });
    let hint = if prepared.inline.trim().is_empty() {
        "源文件是图片 / PDF 等非文本内容：请用 Read 工具直接查看它，理解视觉与结构。".to_string()
    } else if is_dir {
        format!(
            "源文件夹摘录（主入口 {}，其余文件请用 Read 工具按清单逐个读取）：\n---\n{}\n---",
            rel, prepared.inline
        )
    } else {
        format!(
            "源文件内容摘录（完整内容请用 Read 工具打开 {}）：\n---\n{}\n---",
            rel, prepared.inline
        )
    };
    let source_line = if is_dir {
        format!("源文件夹主入口：{}（务必先用 Read 工具读取，并按文件清单查看关联文件）", rel)
    } else {
        format!("工作区内的源文件：{}（务必先用 Read 工具读取）", rel)
    };
    let pages = pages_block(&prepared.pages);
    let axure_note = if prepared.source_hint == "axure" {
        r##"
【这是一份 Axure / 墨刀在线原型，务必按下面的方式理解】
- 来源网页的外层只是 Axure 播放器外壳（leftPanel / mainFrame / interfaceControlFrame 之类），**那不是页面内容，千万别照着它复刻**。
- 真正的页面已逐页抓取并落盘到 `source/axure/NN/`（相对当前工作目录 `prototype/`）：`page.html` 是页面的 div 骨架，`data.js` 里是真实文案 / 字段 / 组件。
- 上面「源文件内容摘录」里的「文案与字段」就是各页真实文字，优先按它还原；需要更细节时用 Read 打开对应 NN 目录下的 `data.js` 与 `page.html`。
- 页面清单（微信授权、手机号登录、首页…）就是站点结构，按这个顺序做导航。
- 图片资源名只在摘要里列出，成品里用 CSS 画的色块 / 图标或可靠在线图占位即可，不要引用 `images/xxx` 这种本地相对路径（预览会空白）。
"##
    } else {
        ""
    };
    format!(
        r##"{marker}
{need_first}用户导入了一份原型来源，请你把它转成能在工作台里直接预览的高保真原型。

来源类型：{}
来源标注：{}
{}
{}

{}

{}

请严格按以下步骤执行：
1. 用 Read 工具查看源文件（文件夹来源请先看主入口，再按清单读取每个一级模块的代表页面、样式与脚本），理解页面结构、信息层级、文案、配色与交互。
2. 用 Write 工具把成品写入 `index.html`（当前工作目录就是 `prototype/`，覆盖旧文件）。这是一个**单文件、自包含**的原型：
   - 所有 CSS 放进 <style>，所有 JS 放进 <script>；不要引用本地相对路径的图片/样式/脚本，否则预览会空白。图片用可靠的在线地址或 data URI。
   - 桌面原型用响应式宽屏布局；移动端来源用 375~430px 手机画幅居中展示。
   - 不依赖构建工具或后端，双击即可用浏览器打开。
3. **必须分批写入，一次写不完就分多次**（这是硬要求）：
   - 第一次 Write：只写 <head>、<style> 基础样式、<body> 骨架（顶栏 + 侧边导航 + 内容容器 + 路由渲染函数）**以及首页的完整实现**。
   - 之后用 Edit 逐批追加其余页面模板，每次 1~2 个页面，写进同一份页面表（例如 `const PAGES = {{ ... }}` 或模板函数集合里）。每改一次，文件都必须保持可运行。
   - **严禁留下任何占位符**：`/* __ROUTES__ */`、`// TODO`、`<!-- 待补充 -->`、空函数体、只有导航没有内容的空壳，都算未完成。真写不完时，把剩余页面降级成「通用列表页 + 通用表单页」也要写实，不能留空。
4. 页面预算：每个页面的导航入口都必须能点进去。
   - 首页与各一级模块的首屏做完整（筛选、表格、分页、表单、弹窗、详情抽屉等关键交互）。
   - 其余页面可以用统一的「列表 + 筛选 + 分页」与「表单」骨架生成可用版本，但**要有真实数据与文案**，不要空表。
   - 成品控制在 2500 行以内：靠样式复用与组件函数收敛体积，不要靠删页面。
5. 写完后**自检**：用 Read 打开 `index.html`，确认没有占位符、每个导航项都能跳到实际页面、`<style>`/`<script>`/`<body>` 都已闭合、正文有真实内容。发现问题立刻用 Edit 修好，不要在回复里解释，直接改文件。
6. 最后用两三句话说明实现了哪些页面 / 区块。

【范围限制（硬性要求）】
- 当前工作目录是 `prototype/`，你只能创建 / 修改 `index.html`，不得改动项目源码、配置或 `prototype/` 之外的任何文件。
- 不要运行会改动项目其它位置的命令。

现在开始：先读源文件，再按「骨架 + 分批追加」的方式写 index.html。"##,
        source.kind(),
        source.label(),
        source_line,
        axure_note,
        pages,
        hint,
        need_first = need_first_lead(),
        marker = crate::builtin_skills::SKIP_POLICY_MARKER
    )
}

/// 成品验收结论。
#[derive(Debug, Clone)]
pub struct PreviewCheck {
    pub ok: bool,
    pub issues: Vec<String>,
    pub bytes: usize,
    /// 去掉标签/样式/脚本之后还剩多少正文字符（用来判断「是不是空壳」）
    pub text_len: usize,
}

/// 成品里一旦出现这些标记，说明 Claude 把活留在了半路上
pub(crate) const PLACEHOLDER_MARKERS: [&str; 9] = [
    "__ROUTES__",
    "__PAGES__",
    "__CONTENT__",
    "__TODO__",
    "TODO:",
    "待补充",
    "待实现",
    "占位",
    "<!-- placeholder",
];

/// 把 HTML 里的标签、样式、脚本去掉，只留可见文本，用来判断内容多少。
///
/// 只在 ASCII 边界上按字节游走（标签与关键词都是 ASCII），
/// 取字符时再按 UTF-8 推进，避免在中文多字节中间切断。
pub(crate) fn visible_text_len(html: &str) -> usize {
    let lower = html.to_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0usize;
    let mut count = 0usize;
    while i < bytes.len() {
        let rest = &lower[i..];
        if rest.starts_with("<script") || rest.starts_with("<style") {
            let end_tag = if rest.starts_with("<script") { "</script>" } else { "</style>" };
            match rest.find(end_tag) {
                Some(off) => {
                    i += off + end_tag.len();
                    continue;
                }
                None => break,
            }
        }
        if bytes[i] == b'<' {
            match rest.find('>') {
                Some(off) => {
                    i += off + 1;
                    continue;
                }
                None => break,
            }
        }
        // 走到这里 i 一定在 UTF-8 字符边界上（标签都是 ASCII，之前只跳过了 ASCII 片段）
        match lower[i..].chars().next() {
            Some(ch) => {
                if !ch.is_whitespace() && ch != '&' && ch != '{' && ch != '}' {
                    count += 1;
                }
                i += ch.len_utf8();
            }
            None => break,
        }
    }
    count
}

/// 去掉 HTML 注释与 CSS / JS 块注释，只用于判断「占位 / 待补充」等状态词，
/// 避免实现说明里的正常注释被误当成未完成占位。
pub(crate) fn strip_markup_comments(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let html_pos = rest.find("<!--");
        let block_pos = rest.find("/*");
        let (pos, close, open_len) = match (html_pos, block_pos) {
            (Some(a), Some(b)) if a <= b => (a, "-->", 4),
            (Some(_), Some(b)) => (b, "*/", 2),
            (Some(a), None) => (a, "-->", 4),
            (None, Some(b)) => (b, "*/", 2),
            (None, None) => {
                out.push_str(rest);
                break;
            }
        };
        out.push_str(&rest[..pos]);
        let after = &rest[pos + open_len..];
        match after.find(close) {
            Some(end) => rest = &after[end + close.len()..],
            None => break,
        }
    }
    out
}

/// 验收成品：缺文件、占位符、空壳都算不通过。
///
/// 这一步存在的意义是**别把空白页交给用户**——之前只检查「文件存在且非空」，
/// 177KB 的空壳一样能通过，用户看到的就是白屏。
pub fn verify_preview(dir: &Path) -> PreviewCheck {
    let p = preview_path(dir);
    let bytes = match p.metadata() {
        Ok(m) if m.is_file() => m.len() as usize,
        _ => {
            return PreviewCheck {
                ok: false,
                issues: vec![format!("没有生成 {} 文件", PREVIEW_REL)],
                bytes: 0,
                text_len: 0,
            }
        }
    };
    let mut issues = Vec::new();
    let html = fs::read_to_string(&p).unwrap_or_default();
    if bytes == 0 {
        issues.push(format!("{} 是空文件", PREVIEW_REL));
    }
    let lower = html.to_lowercase();
    if !lower.contains("<body") {
        issues.push("成品缺少 <body>，不像是完整的页面".to_string());
    }
    if !lower.contains("</html>") {
        issues.push("成品结尾不完整（没有 </html>），可能写到一半被截断".to_string());
    }
    // 明确模板占位符必须按原文查（即使写在注释里也算未完成）；
    // 中文状态词（占位 / 待补充 / 待实现）则先去掉 HTML / CSS 块注释再查，
    // 否则正常实现里的说明注释（如「代码绘制角色占位，素材缺失兜底」）会被误判失败。
    let explicit_found: Vec<&str> = ["__ROUTES__", "__PAGES__", "__CONTENT__", "__TODO__", "<!-- placeholder"]
        .iter()
        .copied()
        .filter(|m| html.contains(m))
        .collect();
    let cleaned = strip_markup_comments(&html);
    let text_found: Vec<&str> = ["TODO:", "待补充", "待实现", "占位"]
        .iter()
        .copied()
        .filter(|m| cleaned.contains(m))
        .collect();
    let mut found = explicit_found;
    for m in text_found {
        if !found.contains(&m) {
            found.push(m);
        }
    }
    if !found.is_empty() {
        issues.push(format!(
            "成品里还留着占位符 {}，这些位置本该是真实的页面内容",
            found.join(" / ")
        ));
    }
    let text_len = visible_text_len(&html);
    if text_len < 120 {
        issues.push(format!(
            "成品可见正文只有 {} 个字符，基本是空壳（页面模板没写进去）",
            text_len
        ));
    }
    PreviewCheck {
        ok: issues.is_empty(),
        issues,
        bytes,
        text_len,
    }
}

/// 一句话原型专用验收：检查成品有没有套描述里没提到的通用底栏 tab。
///
/// 普通 `verify_preview` 查不出这类「多出来的 tab」——它结构完整、正文也够。
/// 只有 brief 生成才有明确页面清单，所以单独查一次：描述里没提的分类/消息等
/// 通用 tab 出现在成品里，就要求补写轮次去掉。
pub fn verify_brief_pages(html: &str, brief: &str) -> Vec<String> {
    let expected = brief_page_names(brief);
    let no_tab = crate::architect::wants_no_tab(brief)
        || crate::architect::wants_single_page(brief);
    if expected.is_empty() && !no_tab {
        return Vec::new();
    }
    // 去掉空白后再匹配「可见文字」：模型常把 tab 文案换行缩进，
    // 直接找 `>分类<` 会漏掉 `>\n  分类\n<` 这种写法。
    let compact: String = html.chars().filter(|c| !c.is_whitespace()).collect();
    let mut issues = Vec::new();
    // 通用底栏项：用户没明确列出这些名字，成品里出现就是模型套模板
    for tab in ["分类", "消息", "发现", "购物车"] {
        if expected.iter().any(|n| n.contains(tab)) {
            continue; // 用户明确要了，合法
        }
        // 只把「可见文字」里的 tab 当导航项；JS 变量/注释里可能有同名字符串，
        // 用 >文本< 的紧贴形式过滤，误报时补写轮次也只是去掉一个多余入口
        if compact.contains(&format!(">{}<", tab)) {
            issues.push(format!(
                "成品里出现了描述中没有的通用 tab「{}」，请删掉这个入口及其页面",
                tab
            ));
        }
    }
    // 用户明确要求「单页 / 无 tab」时，成品里只要有成套的底部导航就退回
    if no_tab {
        let hits = ["首页", "分类", "消息", "我的"]
            .iter()
            .filter(|t| compact.contains(&format!(">{}<", t)))
            .count();
        if hits >= 3 {
            issues.push(
                "用户明确要求单页 / 无 tab，但成品里出现了底部 tab 导航，请删掉整条 tab 栏".to_string(),
            );
        }
    }
    issues
}

/// 构造「补齐 / 修补」提示词。
///
/// 一次 `-p` 调用结束后上下文就断了，所以这里把失败原因、页面清单和硬要求
/// 重新讲一遍，让 Claude 在新会话里接着改同一个文件。
pub fn build_repair_prompt(source: &ProtoSource, prepared: &PreparedSource, issues: &[String]) -> String {
    format!(
        r##"{marker}
{need_first}上一轮生成 `index.html` 时没有写完，验收没通过：

{}

页面清单：
{}

当前工作目录就是 `prototype/`，只允许改 `index.html`，不要碰项目源码或其它文件。
现在请**接着改同一个文件**（用 Read 看清现状，再用 Edit 补写），把它修成可用的成品：
1. 先 Read `index.html`，确认哪些部分已经实现、哪些还是占位符或空壳。
2. 用 Edit 逐个补齐缺失的页面模板：**一次只改一处、每次改完文件都要保持可运行**。
   - 把所有占位符（`/* __ROUTES__ */`、`TODO`、`待补充` 等）替换成真实的页面内容。
   - 每个导航项都要能跳到实际存在的页面，且页面里有真实数据（表格行、表单字段、筛选项），不要空表空卡片。
   - 已经存在的文件结构、样式、配色、交互都保留，不要整体重写。
3. 单文件自包含：CSS 在 <style>、JS 在 <script>，不引用本地相对路径资源。
4. 完工前再 Read 一遍自检：没有占位符、`<style>`/`<script>`/`<body>` 都闭合、首页与每个导航页都有实际内容。
5. 用一两句话说明这一轮补了哪些页面。

来源标注：{}（类型 {}）
现在开始：Read → Edit 补齐 → 自检。"##,
        issues
            .iter()
            .map(|i| format!("- {}", i))
            .collect::<Vec<_>>()
            .join("\n"),
        pages_block(&prepared.pages),
        source.label(),
        source.kind(),
        need_first = need_first_lead(),
        marker = crate::builtin_skills::SKIP_POLICY_MARKER
    )
}

/// 若 Claude 没写文件，尝试从它的文本回复里抠出 HTML 代码兜底。
pub fn extract_html(raw: &str) -> Option<String> {
    let text = raw.trim();
    for fence in ["```html", "```htm", "```HTML", "```"] {
        if let Some(start) = text.find(fence) {
            let rest = &text[start + fence.len()..];
            if let Some(end) = rest.find("```") {
                let body = rest[..end].trim();
                let lower = body.to_lowercase();
                if lower.contains("<html") || lower.contains("<!doctype") {
                    return Some(body.to_string());
                }
            }
        }
    }
    let lower = text.to_lowercase();
    if lower.starts_with("<!doctype") || lower.starts_with("<html") {
        return Some(text.to_string());
    }
    None
}

/// 兜底写入：确保成品文件存在且非空。
pub fn ensure_preview(dir: &Path, final_text: &str) -> Result<bool, String> {
    let p = preview_path(dir);
    if p.metadata().map(|m| m.is_file() && m.len() > 0).unwrap_or(false) {
        return Ok(false);
    }
    let html = extract_html(final_text)
        .ok_or_else(|| "Claude 没有生成原型文件，也没有在回复里给出 HTML".to_string())?;
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建原型目录失败: {}", e))?;
    }
    fs::write(&p, html).map_err(|e| format!("写入原型预览失败: {}", e))?;
    Ok(true)
}

/// 完成：写元信息、存一版历史，并返回状态。
pub fn finish(dir: &Path, source: &ProtoSource, duration_ms: u64, page_count: u32) -> Result<PrototypeState, String> {
    write_meta(dir, source, duration_ms, page_count)?;
    let label = if source.kind() == "url" && source.label() == "一句话描述" {
        "一句话原型"
    } else {
        "导入原型"
    };
    let _ = snapshot_version(dir, label);
    Ok(state(dir))
}

/// 只刷新「上次更新时间」，保留来源等其它元信息。
fn refresh_updated_at(dir: &Path) -> Result<(), String> {
    let mut meta: ProtoMeta = fs::read_to_string(meta_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    meta.updated_at = now_label();
    if let Some(parent) = meta_path(dir).parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(
        meta_path(dir),
        serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("更新原型元信息失败: {}", e))
}

/// 刷新更新时间，并把修改后的成品存一版历史。用于可视化修改后更新戳。
pub fn touch_updated(dir: &Path) -> Result<(), String> {
    refresh_updated_at(dir)?;
    let _ = snapshot_version(dir, "对话修改");
    Ok(())
}

/// 复刻产物：改动清单归档到 `.forge/prototype/replica.md`
pub fn replica_path(dir: &Path) -> PathBuf {
    dir.join(".forge/prototype/replica.md")
}

/// 构造「按项目 UI 规范生成代码」的提示词。
///
/// 与 UI 设计稿复刻的关键差异：**不要求 1:1 像素还原原型的视觉**，
/// 而是把原型当作「页面结构与功能意图」的来源，按项目既有 UI 规范/组件库/设计令牌生成真实源码。
pub fn build_replicate_prompt(
    tags: &[ProtoTag],
    clues: &[Clue],
    kind: &str,
    orientation: &str,
) -> String {
    let logic_block = logic_prompt_block(tags, clues);
    let gate = crate::generator::kind_gate_rule(kind);
    let unit_rule = layout_unit_rule(kind, orientation);
    let quality = crate::generator::quality_checklist(kind, "", "");
    format!(r##"{need_first}上一步已经导入了原型，并生成了可在工作台里预览的 `prototype/index.html`。现在请你**把它落成项目里的真实代码**。{gate}

【本项目形态约束（硬性）】
- {unit_rule}
{quality}

重要前提：这不是 1:1 像素还原原型。
- 原型的配色、字体、间距、圆角等视觉细节**不必照搬**。真正的视觉规范以**项目自身的 UI 规范**为准（组件库、设计令牌、主题变量、既有页面风格）。
- 原型要传递的是**页面清单、信息层级、区块划分、字段、交互逻辑与状态机**；实现时用项目现有的组件与样式方案去表达这些意图。
- 如果项目有 UI 组件库（如 Ant Design / Element Plus / `@corp/ui` / MUI 等）或设计变量，一律复用，不要自造一套偏离项目的样式。

必读（缺一不可，先读完再动手）：
1. 先用 Read 打开 `prototype/index.html`，完整阅读页面结构、按钮 / 卡片的点击事件、路由切换、参数传递、弹层 / 表单 / 上传进度等状态变化与脚本逻辑，不要只看文案。
2. 再用 Read 打开 `.forge/prototype/tags.json` 与 `.forge/prototype/clues.json`（若存在），逐条阅读人工标签、Claude 自动提炼的逻辑说明 / 标签和历史线索——这就是原型逻辑与需求，必须全部覆盖实现。
3. 若存在 `.forge/arch.json`，读它确认每个页面角色：`role=detail` 的详情 / 流程页不能放进顶部或底部 tab，只能由入口按钮携带参数跳转进入，并提供返回。
4. 再看 `.forge/project.json`（若存在）了解项目类型与前端/UI/后端技术栈。
5. 严格遵守项目规范文件（CLAUDE.md / .cursorrules / 记忆技能等），按现有目录结构与代码风格来写。

生成要求：
- 按原型里的页面/区块拆出对应的路由、页面组件或模块，落到项目实际的前端目录。
- **交互与状态必须实现**：原型里「A 按钮点击跳转 B 页面（可能携带 id 等参数）」「点击后才显示上传进度并调用上传接口」「初始 / 加载中 / 成功 / 失败」这类交互要落成真实路由、事件处理、参数与状态分支，不能只做静态界面。
- 详情 / 流程页不要塞进主导航 tab；按原型逻辑从入口页点击跳转进入并从参数加载对应数据。
- 优先复用项目已有的组件库、布局、路由、状态管理与样式方案；没有再新建。
- 文案、字段、交互行为以原型为依据；视觉呈现遵循项目 UI 规范。
- 布局用 Flexbox/Grid 等语义化方式，不要整页绝对定位堆坐标。
- 不新增依赖、不破坏现有功能；改动集中在这份原型涉及的页面/模块。
- 原型信息不足的地方按合理产品直觉补齐，并在结果里说明哪些是补全的。

完成后：
1. 把改动清单写入 `.forge/prototype/replica.md`：列出改动的文件、实现的页面/模块、如何启动预览、哪些是补全的、以及哪些视觉细节是按项目 UI 规范调整而非照搬原型。
2. 用一两句话向用户复述做了什么。

【功能标签（人工 + 自动提炼的项目需求，必须逐条覆盖实现，不得遗漏）】
{logic_block}"##, quality = quality, need_first = need_first_lead())
}

/// 构造「在现有原型上做可视化修改」的提示词。
/// 强约束：Claude 的工作目录就是 `prototype/`，只允许改 `index.html`，
/// 不得改动项目里的任何其它文件（源码、配置、.forge 等一律不碰）。
pub fn build_edit_prompt(
    instruction: &str,
    clues: &[Clue],
    tags: &[ProtoTag],
    kind: &str,
    orientation: &str,
) -> String {
    let tag_block = tags_prompt_block(tags);
    let gate = crate::generator::kind_gate_rule(kind);
    let unit_rule = layout_unit_rule(kind, orientation);
    let quality = crate::generator::quality_checklist(kind, "", "");
    let clue_block = if clues.is_empty() {
        "（还没有历史线索，这是第一次修改）".to_string()
    } else {
        clues
            .iter()
            .map(|c| format!("- [{}]{} —— {}", if c.applied { "已应用" } else { "待应用" }, if c.page.is_empty() { "全局" } else { &c.page }, c.text))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        r##"{marker}
{need_first}用户要在**现有原型**上做一次可视化修改。请严格按下面的规则执行。

【工作目录】你现在就在 `prototype/` 目录里（这是你的当前工作目录）。{gate}

【项目形态约束（硬性）】
- {unit_rule}
- 如果用户的修改要求试图改变项目类型 / 引擎 / 方向（例如把小程序原型改成小游戏），不要照做；仍按所选项目类型与方向修改。
{quality}

【先分析需求，再拆子任务（硬性要求）】
- 不要按用户的句子断句拆任务，也不要照抄原话。先理解用户到底要改什么（结合线索与截图），
  再按「改哪里 + 改成什么」归纳成 1~5 个可核对的子任务。
- 在回复的**最开头**（动手改代码之前）先输出子任务块：
<<<TASKS>>>
["子任务 1","子任务 2"]
<<<END>>>
- 子任务块只写要达成的改动点（≤40 字一条），不写读取/编辑文件等操作步骤；只有 1 个改点时也输出 1 条。

【反模板（硬性要求）】
- 不要套用任何现成 App 模板或通用组件样板；只按用户描述与线索调整现有页面。
- 禁止新增「首页/分类/消息/我的」四格底栏或任何用户没要求的标配页面/tab。
- 产品名、业务对象和页面名沿用原型里已有的写法，不要替换成通用词。

【功能标签与逻辑说明（人工 + Claude 自动提炼，等同项目需求，必须满足且不得删除/丢失）】
{tag_block}

【原型线索（之前历次对话提炼，务必延续）】
{}

【交互实现与逻辑标签（硬性要求）】
- 改完后页面跳转必须真实可点：A 页面按钮 / 卡片点击跳到 B 页面要切换路由或页面容器，需要数据时携带 id 等参数并在目标页按参数加载对应内容。
- 详情 / 流程页不要放进顶部或底部 tab；它们由入口按钮点击进入，并提供返回。
- 点击后的状态变化（弹层 / 选择文件 / 上传进度 / 加载中 / 成功 / 失败）必须真的由触发事件控制；例如上传进度只在选择文件并调用上传接口后才出现，初始态不显示。
- 新增或修改的逻辑必须同步体现到自动逻辑标签（见下方 PROTO_LOGIC）；人工标签不要删改。

【唯一可写文件】你**只能修改 `index.html` 这一个文件**。
- 严禁创建 / 修改 / 删除任何其它文件，包括 `..` 上方的项目源码、`package.json`、`.forge/`、配置文件、`prototype/source/` 下的原始素材等。
- 不要写新的 CSS / JS 文件，所有改动都内联进 `index.html` 的 `<style>` / `<script>`。
- 不要运行构建、安装依赖或执行任何会改动项目其它位置的命令。

【怎么做】
1. 先用 Read 打开当前目录的 `index.html`，看清现有结构、配色、组件与交互（已经是一份可运行的高保真原型）。
2. 先按上面的子任务逐个核对要改的位置；如果用户粘贴了截图，先用 Read 打开截图看清内容再动手。
3. 用 Edit 做**最小范围**的调整——保留现有页面、样式与数据，只改与要求相关的部分，不要整体重写。
4. 改完再用 Read 自检一遍：`index.html` 仍然单文件自包含、`<style>`/`<script>`/`<body>` 闭合、没有占位符、原有页面都还在且可点。

【用户的修改要求】
{}

【线索提炼（本轮必做）】
把这次修改里**用户明确要求 / 纠正 / 强调的产品事实或设计约束**提炼成 0~5 条线索，供后续修改延续。
每条写「用户说了什么」(source) 和「对原型意味着什么」(text，≤80 字)；只写新增或有变化的信息，
不要重复上面已有的线索；纯寒暄或「再改一次」这种没有新信息的指令不产线索。
text 用 Markdown 写：关键约束用 `**加粗**`，具体值用 `` `反引号` ``，最重要的词用 `==双等号==` 标成高亮。

在回复的最后**另起一段**输出（不要放进代码、不要 Markdown 代码块）：
<<<CLUES>>>
[{{"source":"用户原话","text":"对原型的要求","page":"可选页面名"}}]
<<<END>>>
没有新线索时输出 `<<<CLUES>>>[]<<<END>>>`。

【逻辑标签更新（如果本轮改变了交互或状态逻辑必做）】
如果本轮修改改变了跳转 / 参数 / 状态条件，请输出**更新后的完整逻辑标签列表**（覆盖所有页面，而不是只写变化，已有但未变的也要保留）；没有变化就输出空数组。
<<<PROTO_LOGIC>>>
[{{"kind":"pin","page":"页面名","selector":".join-btn","anchorLabel":"去拼团","trigger":"点击「去拼团」","target":"拼团详情","params":"团购 id","effect":"跳转到拼团详情并加载对应数据"}},{{"kind":"note","page":"图床首页","note":"上传进度只在选择文件并调用上传接口后出现，初始态不显示"}}]
<<<END>>>
- `kind:"pin"` 必须带当前页 HTML 里真实存在的元素 `selector`（精确到按钮 / 卡片 / 输入框 / 列表项 / 文字），`anchorLabel` 写元素文案；不能绑定背景、页面根容器、手机画框。
- 没有具体元素承载的逻辑（页面用途、整体状态条件、接口约束等）只能用 `kind:"note"` + `note`，不要写 `selector`。

完成后用一两句话说明改了哪些区块。不要在回复里贴大段代码。"##,
        clue_block = clue_block,
        instruction = instruction,
        tag_block = tag_block,
        gate = gate,
        unit_rule = unit_rule,
        quality = quality,
        need_first = need_first_lead(),
        marker = crate::builtin_skills::SKIP_POLICY_MARKER
    )
}

/// 从一句话描述里抽出用户明确列出的页面名。
///
/// 用户写「首页/地图/我的三个页面」时，页面清单就是这三页；不能再让模型自由发挥
/// 加一整套「首页/分类/消息/我的」通用底栏。用 architect 的启发式拆法，优先级：
/// 顿号/斜杠/逗号显式列举 > 「包含/需要」等前缀 > 兜底空（空就交给模型，但提示词仍约束）。
pub fn brief_page_names(brief: &str) -> Vec<String> {
    // 用户明确列了 tab / 页面清单（如「三个tab：首页、订单、我的」）时，
    // 清单就是权威结果，不再交给启发式去猜。
    let explicit = crate::architect::explicit_page_names(brief);
    if explicit.len() >= 2 {
        return explicit;
    }
    // 「首页/地图/我的三个页面」这种写法里的「三个页面」是量词，不是页面名；
    // 先剥掉尾部的「N个页面 / N页 / 页面」再交给 architect 的启发式拆法。
    let trimmed = brief.trim();
    let target = if let Some(i) = trimmed.rfind("三个页面") {
        &trimmed[..i]
    } else if let Some(i) = trimmed.rfind("两个页面") {
        &trimmed[..i]
    } else if let Some(i) = trimmed.rfind("四个页面") {
        &trimmed[..i]
    } else if let Some(i) = trimmed.rfind("五个页面") {
        &trimmed[..i]
    } else {
        trimmed
    };
    let mut names = crate::architect::heuristic_plan(target, "")
        .pages
        .into_iter()
        .map(|p| p.name)
        .collect::<Vec<_>>();
    // 「单页项目」「无 tab」「不要底部导航」是约束，不是页面名，先剔掉
    names.retain(|n| !is_brief_constraint(n));
    // 只留用户真正写出来的名字：heuristic 会自动补「首页」，这里按原文再过滤一次，
    // 免得把「一个给运营用的后台」之类描述词也算成页面
    names.retain(|n| n == "首页" || target.contains(n.as_str()));
    names.dedup();
    // 「单页」是硬约束：只留一页；有具体页名就用它，否则用首页
    if crate::architect::wants_single_page(brief) {
        if let Some(name) = names.iter().find(|n| n.as_str() != "首页").cloned() {
            return vec![name];
        }
        return vec!["首页".to_string()];
    }
    names
}

/// 判断一句话里拆出来的片段是不是「约束」而不是页面名。
fn is_brief_constraint(name: &str) -> bool {
    let t: String = name
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if t.contains("tab") {
        return true;
    }
    const PURE: [&str; 11] = [
        "单页",
        "单页面",
        "单页项目",
        "无导航",
        "不要导航",
        "底部导航",
        "底部栏",
        "底栏",
        "无底部导航",
        "不要底部导航",
        "不要底栏",
    ];
    if PURE.contains(&t.as_str()) {
        return true;
    }
    const NEG: [&str; 8] = ["不要", "无需", "不用", "不需要", "去掉", "没有", "不带", "无"];
    NEG.iter().any(|p| t.starts_with(p)) && t.chars().count() <= 8
}

/// 一句话里的页面清单锁定与导航规则，高保真创建与快速骨架共用。
fn brief_page_rules(brief: &str) -> (String, String) {
    let pages = brief_page_names(brief);
    let no_tab = crate::architect::wants_no_tab(brief)
        || crate::architect::wants_single_page(brief);
    let is_detail_name = |n: &str| {
        crate::architect::PlanPage {
            name: n.to_string(),
            ..Default::default()
        }
        .is_detail()
    };
    let tab_pages: Vec<String> = pages.iter().filter(|n| !is_detail_name(n)).cloned().collect();
    let detail_pages: Vec<String> = pages.iter().filter(|n| is_detail_name(n)).cloned().collect();
    let page_lock = if pages.is_empty() {
        "按描述里明确提到的页面做；没明确列页面时，最多 5 页，宁少勿多。".to_string()
    } else {
        format!(
            "页面清单已锁定为这 {} 页（顺序不变）：{}。\n\
             只允许这些页面，**禁止增加任何额外页面或 tab**（尤其是「分类」「消息」这类通用底栏项）。\n\
             详情 / 确认 / 编辑等流程页（{}）是独立页面，由入口按钮点击跳转进入，**不要写进顶部或底部 tab 导航**。\n\
             所有内容都按上面这几页组织；不要套用「首页/分类/消息/我的」的通用模板底栏。",
            pages.len(),
            pages.join(" / "),
            if detail_pages.is_empty() { "若出现则按此规则".to_string() } else { detail_pages.join(" / ") }
        )
    };
    let nav_rule = if no_tab {
        "- 用户明确要求**单页 / 无 tab**：不要做任何底部 tab 栏或页面切换导航，所有内容直接铺在页面里。".to_string()
    } else if !detail_pages.is_empty() {
        format!(
            "- 顶部/侧边/底部导航只列主导航页（tab）：{}，数量与这些 tab 页一致；详情 / 流程页（{}）不要放进 tab，必须从入口页面点击跳转进入，并带返回。",
            if tab_pages.is_empty() { "无".to_string() } else { tab_pages.join(" / ") },
            detail_pages.join(" / ")
        )
    } else {
        "- 顶部/侧边/底部导航串起锁定的主页面（tab），导航项数量必须与页面清单完全一致；每个导航项都能点进去。详情 / 确认等流程页不要放进 tab。".to_string()
    };
    (page_lock, nav_rule)
}

/// 高保真原型必须真正实现交互与条件状态，而不是静态界面。
fn interactions_rule() -> &'static str {
    r##"【交互实现（硬性要求）】
- 每个可点击的按钮 / 卡片 / 列表项都要有真实响应：切换页面或路由、打开弹层、切换状态、显示校验 / 提示、模拟接口加载等；不能只是静态摆设。
- A 页面点击入口跳到 B 页面时必须真实切换（hash 路由或页面容器切换），需要数据时把 id 等参数带过去，B 页面按参数显示对应内容；B 是详情 / 流程页时不能出现在顶部或底部 tab 里，要有返回入口。
- 有状态变化的逻辑必须按条件触发：例如「上传进度」只在点击「上传新图片」选择文件并调用上传接口后才显示，初始态不要显示进度；上传中 / 成功 / 失败要有对应界面状态。
- 至少能完整演示主流程：首页/入口 → 详情或表单 → 操作后的状态反馈。"##
}

/// 统一要求 Claude 输出自动逻辑标签，供 UI 设计（多状态）与一键复刻读取。
fn proto_logic_output_rule() -> &'static str {
    r##"【原型逻辑提炼（必做，UI 生成与复刻会必读）】
完成后在回复的最后另起一段输出（不要放进代码块）：
<<<PROTO_LOGIC>>>
[{"kind":"pin","page":"页面名","selector":".join-btn","anchorLabel":"去拼团","trigger":"点击「去拼团」","target":"拼团详情","params":"团购 id","effect":"跳转到拼团详情并加载对应团购数据"},{"kind":"note","page":"图床首页","note":"上传进度只在点击「上传新图片」选择文件并调用上传接口后出现，初始态不显示"}]
<<<END>>>
- **标签（pin）必须绑定具体元素**：`kind:"pin"` 的每条都必须带 `selector`，写当前页 HTML 里真实存在的 CSS 选择器，精确指向按钮 / 卡片 / 输入框 / 列表项 / 文字等具体元素；`anchorLabel` 写该元素上的文案摘要。
- **背景不算项目内容，不能绑定标签**：严禁用 `kind:"pin"` 指向背景、页面根容器、手机画框、灰色留白或整页容器；这些位置没有可绑定元素。
- **没有具体元素承载的逻辑只能用说明（note）**：页面用途、整体流程、状态出现条件、接口约束等写 `kind:"note"` + `note`（不要带 `selector`）。缺少 `selector` 或匹配不到元素的 pin 会被自动降级为说明。
- 每页至少写出关键跳转、携带参数和状态 / 接口触发条件；`target` 必须是实际存在的页面名，页内交互留空。
- 没有内容时输出 `<<<PROTO_LOGIC>>>[]<<<END>>>`。"##
}

/// 构造「一句话创建原型骨架」的提示词。来源不是文件/链接，而是用户的一句话描述。
fn layout_unit_rule(kind: &str, orientation: &str) -> String {
    match kind {
        "miniprogram" | "uniapp" => {
            "这是小程序 / uni-app 项目：设计视图固定为 750rpx 标准视图（宽度 750rpx，1rpx 按 1px 书写，根容器宽 750px 居中）；所有尺寸、间距、字号、圆角按 750rpx 设计稿书写，不要用 375~430px 画幅。顶部必须预留状态栏 + 导航栏（合计约 176rpx），右上角保留胶囊按钮区域（约 174×64rpx，距右约 14rpx），标题与操作不能压住胶囊；把顶部壳层抽象成独立区域，方便以后兼容抖音等其他小程序。".to_string()
        }
        "minigame" => {
            let (w, h) = crate::generator::orientation_size(orientation);
            format!(
                "这是小游戏项目：方向锁定为 {}（{:.0}×{:.0}）；原型按该方向的游戏画面组织（开始界面 / 核心玩法 / 结算界面等），突出可玩的游戏区域与得分 / 血量等 HUD，必须呈现完整可玩循环（开始 → 操作游玩 → 分数/血量变化 → 胜负结算 → 重新开始），不要套通用 App 底部 tab；禁止切换横竖屏或改成其它项目类型。",
                crate::generator::orientation_label(orientation),
                w,
                h
            )
        }
        _ => "移动端产品保持 375~430px 手机画幅；桌面产品保持宽屏布局。".to_string(),
    }
}

pub fn build_brief_prompt(brief: &str, kind: &str, orientation: &str) -> String {
    let (page_lock, nav_rule) = brief_page_rules(brief);
    let unit_rule = layout_unit_rule(kind, orientation);
    let gate = crate::generator::kind_gate_rule(kind);
    let quality = crate::generator::quality_checklist(kind, "", "");
    let asset_manifest = crate::game_asset_plan::prototype_manifest_rule(kind);
    format!(
        r##"{marker}{gate}
{need_first}用户用一句话描述了一个产品原型，请你据此生成一份可在本工作台里直接预览的高保真原型。

【用户的一句话】
{}

【页面清单（硬性要求）】
{}

【反模板（硬性要求）】
- 不要套用任何现成 App 模板或通用组件样板；页面结构、区块顺序、文案、配色都必须从用户描述与线索推导。
- 禁止出现「首页/分类/消息/我的」四格底栏、「附近的人/用户资料/聊天消息」这类交友 App 标配，除非用户原话明确要求。
- 同一描述里的产品名、业务对象和页面名要原样使用，不要替换成通用词或英文占位。

{interactions}

{logic_output}
{quality}
{asset_manifest}

【产出】
把成品写到当前工作目录（`prototype/`）的 `index.html`（单文件、自包含）：
- 所有 CSS 放进 `<style>`，所有 JS 放进 `<script>`；不引用本地相对路径资源，图片用可靠在线地址或 data URI 或纯 CSS 图形。
{}
- **移动端产品严禁套通用底栏**：只有在用户描述的页面里明确包含「分类」「消息」「我的」时才做这些 tab；否则底部只放与描述对应的主页面入口，数量严格等于主页面（tab）数，详情 / 流程页不要放进底栏。
- 每个页面要有真实文案与数据（表格行、表单字段、卡片标题等），首页与各核心页首屏做完整，其余用统一的「列表 + 筛选 + 分页」或「表单」骨架，不要空壳。
- {}
- **严禁占位符**（`/* __ROUTES__ */`、`TODO`、`待补充`、空函数、只有导航没内容的空壳）。
- 分批写入：先写骨架 + 首页，再用 Edit 逐批追加其余页面，每次改动后文件都保持可运行。
- 成品控制在 2500 行以内。
- 写完后用 Read 自检：导航项与主页面清单一一对应、详情页不在 tab 里、点击跳转与条件状态真的可用、无占位符、标签闭合、每页有真实内容，发现问题立刻用 Edit 修好。

完成后用两三句话说明做了哪些页面。"##,
        brief = brief,
        page_lock = page_lock,
        nav_rule = nav_rule,
        unit_rule = unit_rule,
        gate = gate,
        interactions = interactions_rule(),
        logic_output = proto_logic_output_rule(),
        quality = quality,
        asset_manifest = asset_manifest,
        need_first = need_first_lead(),
        marker = crate::builtin_skills::SKIP_POLICY_MARKER
    )
}

/// 构造「一句话 → 快速首版骨架」的提示词。
///
/// 与 `build_brief_prompt` 的差异：目标是**快**，一次写完一个结构骨架，
/// 不做精细视觉与大量假数据；页面结构必须由这句话推导，严禁套通用模板。
pub fn build_skeleton_prompt(brief: &str, kind: &str, orientation: &str) -> String {
    let (page_lock, nav_rule) = brief_page_rules(brief);
    let unit_rule = layout_unit_rule(kind, orientation);
    let gate = crate::generator::kind_gate_rule(kind);
    let quality = crate::generator::quality_checklist(kind, "", "");
    let asset_manifest = crate::game_asset_plan::prototype_manifest_rule(kind);
    format!(
        r##"{marker}{gate}
{need_first}用户用一句话描述了一个产品。请快速产出一份可在工作台里点击预览的**首版原型骨架**。

【用户的一句话】
{}

【页面清单（硬性要求）】
{}

【反模板（硬性要求）】
- 先理解这句话里的产品形态、业务对象和核心动作，再决定每页长什么样。
- 禁止套用任何现成 App / 后台模板；不同产品的首页布局必须明显不同（信息流、仪表盘、商品栅格、日历、地图、表单……由你判断）。
- 禁止出现「首页/分类/消息/我的」四格底栏这类通用标配，除非用户原话明确要求。
- 产品名、业务对象、页面名用用户原话，不要换成通用词或英文占位。

{interactions}

{logic_output}
{quality}
{asset_manifest}

【产出（求快）】
把首版骨架写到当前工作目录（`prototype/`）的 `index.html`（单文件、自包含）：
- 所有 CSS 放进 `<style>`，JS 放进 `<script>`；图片用 data URI、在线地址或纯 CSS 图形。
{}
- 这是骨架不是高保真：每页画出清晰的区块层级、关键字段和少量真实文案即可，不做精致配色与复杂动效。
- {}
- 允许页面内滚动；主导航页之间必须能点切换，详情 / 流程页点入口能进入且有返回；导航只列主页面（tab），不要放详情页。
- **严禁占位符**（TODO、待补充、空函数、只有导航没有内容的空壳）。
- **一次写完整份文件**，不要分批；总行数控制在 800 行以内。
- 写完后只用 Read 自检一次：页面数量、主导航项、详情页跳转、标签闭合；有问题直接改，不要反复重写。

完成后用两三句话说明你理解的产品和页面结构。"##,
        brief = brief,
        page_lock = page_lock,
        nav_rule = nav_rule,
        unit_rule = unit_rule,
        gate = gate,
        interactions = interactions_rule(),
        logic_output = proto_logic_output_rule(),
        quality = quality,
        asset_manifest = asset_manifest,
        need_first = need_first_lead(),
        marker = crate::builtin_skills::SKIP_POLICY_MARKER
    )
}

/// 构造「首版骨架 · 单个页面任务」的提示词。
///
/// 新建项目的画布模板已经包含全部页面、导航和切页逻辑；这里让 Claude 一次只重做
/// 其中一页，完成后前端立刻刷新预览，再继续下一页。第一页负责确立整套视觉语言，
/// 后续页面必须沿用，避免逐页生成出现几套风格。
pub fn build_page_task_prompt(
    brief: &str,
    page: &str,
    blocks: &[String],
    index: usize,
    total: usize,
    kind: &str,
    orientation: &str,
    plan_page: Option<&crate::architect::PlanPage>,
) -> String {
    let unit_rule = layout_unit_rule(kind, orientation);
    let gate = crate::generator::kind_gate_rule(kind);
    let quality = crate::generator::quality_checklist(kind, "", "");
    let asset_manifest = crate::game_asset_plan::prototype_manifest_rule(kind);
    let block_line = if blocks.is_empty() {
        "按用户描述推导这一页从上到下的主要区块。".to_string()
    } else {
        format!("这一页从上到下的区块：{}。", blocks.join(" → "))
    };
    let role_line = match plan_page {
        Some(p) if p.is_detail() => {
            "- **页面角色：详情 / 流程页**。不要把它写进顶部或底部 tab 导航；它应该由入口页面的按钮点击跳转进入（如果目标容器目前没有入口，就在入口页保留/补一个可点击入口，或在本页提供「← 返回」返回入口页）。".to_string()
        }
        Some(_) => "- 页面角色：主导航（tab）页，保持它与其它 tab 页面之间的可点击切换。".to_string(),
        None => String::new(),
    };
    let logic_lines = match plan_page {
        Some(p) => {
            let mut lines: Vec<String> = Vec::new();
            for it in &p.interactions {
                let mut line = format!("  - {}：", if it.trigger.trim().is_empty() { "交互" } else { it.trigger.trim() });
                if !it.target.trim().is_empty() {
                    line.push_str(&format!("跳转到「{}」", it.target.trim()));
                    if !it.params.trim().is_empty() {
                        line.push_str(&format!("，携带 {}", it.params.trim()));
                    }
                    if !it.effect.trim().is_empty() {
                        line.push_str(&format!("；{}", it.effect.trim()));
                    }
                } else {
                    if !it.params.trim().is_empty() {
                        line.push_str(&format!("携带 {} ", it.params.trim()));
                    }
                    if !it.effect.trim().is_empty() {
                        line.push_str(it.effect.trim());
                    } else {
                        line.push_str("点击后要有真实反馈 / 状态变化");
                    }
                }
                lines.push(line);
            }
            for n in &p.notes {
                if !n.trim().is_empty() {
                    lines.push(format!("  - 状态 / 逻辑要求：{}", n.trim()));
                }
            }
            if lines.is_empty() {
                String::new()
            } else {
                format!("【本页必须实现的交互与逻辑】\n{}\n", lines.join("\n"))
            }
        }
        None => String::new(),
    };
    let stage = if index == 0 {
        "这是第一项任务：把这一页做成完整界面，同时**确立整套原型的视觉语言**（配色、字体层级、圆角、间距、卡片与按钮样式）。后续页面会沿用这套风格。"
    } else {
        "这是后续任务：**沿用原型里已经建立的视觉语言与组件风格**，不要另起一套设计。"
    };
    format!(
        r##"{marker}{gate}
{need_first}用户用一句话描述了一个产品：{brief}

你现在的工作目录就是 `prototype/`。当前 `index.html` 已经有全部页面、顶部/底部导航和切页逻辑，
但页面内容还是初始线框。现在按任务逐页完善，本轮只处理第 {cur}/{total} 项：**{page}**。
只能修改当前目录的 `index.html`，严禁修改项目源码、配置或 `prototype/` 之外的任何文件。

【本轮任务】
- {stage}
- {block_line}
{logic_lines}- 页面要有真实文案和少量可信数据，区块层级清楚；按钮 / 输入 / 卡片的点击、跳转、弹层、校验、加载 / 上传进度等状态变化必须用 JS 真正实现，不能只是静态摆设。
- 条件状态要正确：没有触发条件时不要显示（例如上传进度未选择文件前不出现），触发后再切换为加载中 / 成功 / 失败。
- **只改这一页**：找到 `data-page="{page}"` 的 `.frame` 容器，只替换它内部的结构与样式；
  不要整体重写文件，不要改动其它页面的内容，不要改坏导航与切页脚本；交互脚本可以内联在 frame 内或接入现有切页逻辑。
{role_line}
- {unit_rule}
{quality}
{asset_manifest}
- 单文件自包含，CSS/JS 内联，不引用本地相对路径资源。
- **严禁占位符**（TODO、待补充、空壳、只有标题没有内容）。
- 写完后用 Read 自检一次：本页区块齐全、点击跳转与状态变化可用、导航仍能切页、标签闭合。

【本页逻辑标签（必做）】
完成后在回复最后另起一段输出（只写本页即可，不要放进代码块）：
<<<PROTO_LOGIC>>>
[{{"kind":"pin","page":"{page}","selector":".当前页真实存在的按钮或卡片选择器","anchorLabel":"按钮文案","trigger":"点击「按钮文案」","target":"目标页面名（页内交互留空）","params":"携带参数（没有留空）","effect":"触发后的行为 / 接口 / 状态变化"}},{{"kind":"note","page":"{page}","note":"状态出现的条件，例如：上传进度只在选择文件并调用上传接口后出现"}}]
<<<END>>>
- 标签钉（pin）必须带当前页 HTML 里真实存在的元素 `selector` 和 `anchorLabel`，模拟用户点选绑定到具体元素；不能指向背景、页面根容器、手机画框或留白。
- 没有具体元素承载的页面用途 / 状态条件 / 整体逻辑只能用说明（note），不要写 `selector`。
- 没有交互时也要写出页面用途说明；没有内容输出 `<<<PROTO_LOGIC>>>[]<<<END>>>`。

完成后用一两句话说明这一页做了什么。"##,
        cur = index + 1,
        unit_rule = unit_rule,
        gate = gate,
        logic_lines = logic_lines,
        role_line = role_line,
        quality = quality,
        asset_manifest = asset_manifest,
        need_first = need_first_lead(),
        marker = crate::builtin_skills::SKIP_POLICY_MARKER
    )
}

/// 归档复刻结果并记录复刻时间。
pub fn finish_replica(dir: &Path) -> Result<PrototypeState, String> {
    let target = replica_path(dir);
    let root = dir.join("PROTOTYPE_REPLICA.md");
    if !target.is_file() && root.is_file() {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建复刻目录失败: {}", e))?;
        }
        fs::rename(&root, &target).map_err(|e| format!("归档复刻结果失败: {}", e))?;
    }
    if !target.is_file() {
        return Err("复刻结束，但 Claude 没有写出复刻清单".to_string());
    }
    let mut meta: ProtoMeta = fs::read_to_string(meta_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    meta.replica_at = now_label();
    if let Some(parent) = meta_path(dir).parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建原型目录失败: {}", e))?;
    }
    fs::write(
        meta_path(dir),
        serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("写入原型信息失败: {}", e))?;
    Ok(state(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_kind_and_label() {
        let f = ProtoSource::File {
            path: "/tmp/我的原型.html".to_string(),
        };
        assert_eq!(f.kind(), "file");
        assert_eq!(f.label(), "我的原型.html");
        let u = ProtoSource::Url {
            url: "https://example.com/proto".to_string(),
        };
        assert_eq!(u.kind(), "url");
        assert_eq!(u.label(), "https://example.com/proto");
    }

    #[test]
    fn text_extension_detection() {
        assert!(is_text("a.HTML"));
        assert!(is_text("稿.md"));
        assert!(!is_text("设计稿.png"));
        assert!(!is_text("原型.pdf"));
    }

    #[test]
    fn extracts_fenced_html() {
        let raw = "好的，原型如下：\n```html\n<!DOCTYPE html><html><body>hi</body></html>\n```\n完。";
        let html = extract_html(raw).expect("应能抠出 HTML");
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(!html.contains("```"));
    }

    #[test]
    fn extracts_plain_html() {
        let raw = "  <html><body>hello</body></html>  ";
        assert_eq!(extract_html(raw).unwrap(), "<html><body>hello</body></html>");
    }

    #[test]
    fn rejects_non_html_text() {
        assert!(extract_html("这是一段普通说明，没有 HTML").is_none());
    }

    #[test]
    fn prepare_source_copies_file_and_inlines_text() {
        let dir = std::env::temp_dir().join(format!("forge-proto-src-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let src_file = dir.join("my-design.html");
        fs::write(&src_file, "<html><body>设计稿</body></html>").unwrap();
        let source = ProtoSource::File {
            path: src_file.to_string_lossy().to_string(),
        };
        let one = prepare_source(&dir, &source).unwrap();
        assert_eq!(one.entry, "prototype/source/my-design.html");
        assert!(one.inline.contains("设计稿"), "文本来源应内联进提示词");
        assert_eq!(one.pages, vec!["my-design.html".to_string()]);
        // 原件已复制进项目
        assert!(dir.join(&one.entry).is_file());

        // 非文本来源不内联（让 Claude 自己 Read）
        let img = dir.join("shot.png");
        fs::write(&img, b"\x89PNG\r\n").unwrap();
        let source2 = ProtoSource::File {
            path: img.to_string_lossy().to_string(),
        };
        let img_one = prepare_source(&dir, &source2).unwrap();
        assert_eq!(img_one.entry, "prototype/source/shot.png");
        assert!(img_one.inline.is_empty(), "非文本来源不内联");
        assert!(img_one.pages.is_empty(), "图片不是页面");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn source_dir_kind_and_label() {
        let d = ProtoSource::Dir {
            path: "/tmp/我的原型站".to_string(),
        };
        assert_eq!(d.kind(), "dir");
        assert_eq!(d.label(), "我的原型站");
    }

    #[test]
    fn prepare_source_dir_copies_html_and_inlines_text() {
        let base = std::env::temp_dir().join(format!("forge-proto-dir-{}", uuid::Uuid::new_v4()));
        let site = base.join("site");
        fs::create_dir_all(site.join("css")).unwrap();
        fs::create_dir_all(site.join("node_modules")).unwrap();
        fs::write(site.join("index.html"), "<html><body>首页</body></html>").unwrap();
        fs::write(site.join("css/style.css"), "body{}").unwrap();
        // 垃圾目录与图片之外的内容应被跳过
        fs::write(site.join("node_modules/junk.js"), "junk").unwrap();
        fs::write(site.join("notes.md"), "说明文档").unwrap();

        let dir = base.join("project");
        fs::create_dir_all(&dir).unwrap();
        let source = ProtoSource::Dir {
            path: site.to_string_lossy().to_string(),
        };
        let prep = prepare_source(&dir, &source).unwrap();
        assert!(
            prep.entry.starts_with("prototype/source/site/"),
            "主入口应指向复制后的子目录: {}",
            prep.entry
        );
        assert!(prep.entry.ends_with("index.html"), "应优先选 index.html 作主入口: {}", prep.entry);
        assert_eq!(prep.entry, "prototype/source/site/index.html", "根目录 index.html 必须赢过子目录同名文件");
        assert!(dir.join(&prep.entry).is_file(), "主入口文件应真实落盘");
        let inline = &prep.inline;
        assert!(dir.join("prototype/source/site/css/style.css").is_file(), "子目录结构应保留");
        assert!(inline.contains("首页"), "HTML 正文应内联");
        assert!(inline.contains("body{}"), "CSS 正文应内联");
        assert!(inline.contains("说明文档"), "Markdown 正文应内联");
        assert!(!inline.contains("junk"), "node_modules 应被跳过");
        assert!(inline.contains("文件清单"), "应带文件清单");

        // 提示词应针对文件夹给不同措辞，并把页面清单列出来
        let prompt = build_prompt(&source, &prep);
        assert!(prompt.contains("源文件夹主入口"), "文件夹提示词措辞: {}", &prompt[..120]);
        assert!(prompt.contains("来源包含"), "多页来源应给出页面清单");
        assert!(prompt.contains("严禁留下任何占位符"), "必须明确禁止占位符");

        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn prepare_source_dir_rejects_empty_or_missing() {
        let base = std::env::temp_dir().join(format!("forge-proto-dirempty-{}", uuid::Uuid::new_v4()));
        let empty = base.join("empty");
        fs::create_dir_all(&empty).unwrap();
        let dir = base.join("project");
        fs::create_dir_all(&dir).unwrap();

        let missing = ProtoSource::Dir {
            path: base.join("nope").to_string_lossy().to_string(),
        };
        assert!(prepare_source(&dir, &missing).is_err());

        let no_files = ProtoSource::Dir {
            path: empty.to_string_lossy().to_string(),
        };
        assert!(prepare_source(&dir, &no_files).is_err());

        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn replicate_prompt_is_not_1to1() {
        let p = build_replicate_prompt(&[], &[], "", "");
        assert!(p.contains("不是 1:1 像素还原原型"), "应明确不要照搬原型视觉");
        assert!(p.contains("项目自身的 UI 规范"), "应以项目 UI 规范为准");
        assert!(p.contains("prototype/index.html"), "应要求读取原型成品");
        assert!(p.contains(".forge/prototype/replica.md"), "应要求写复刻清单");
    }

    #[test]
    fn finish_replica_archives_and_stamps() {
        let dir = std::env::temp_dir().join(format!("forge-proto-rep-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        fs::write(dir.join(PREVIEW_REL), "<html>x</html>").unwrap();
        // 没有清单时应报错
        assert!(finish_replica(&dir).is_err());
        // Claude 把清单写在项目根，finish 会归档到 .forge/prototype/replica.md
        fs::write(dir.join("PROTOTYPE_REPLICA.md"), "- 改了 src/pages/Home.tsx").unwrap();
        let st = finish_replica(&dir).unwrap();
        assert!(replica_path(&dir).is_file(), "应归档到 .forge/prototype/replica.md");
        assert!(!st.replica_at.is_empty(), "应记录复刻时间");
        // 状态里能读回复刻时间
        assert_eq!(state(&dir).replica_at, st.replica_at);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prepare_source_rejects_bad_url() {
        let dir = std::env::temp_dir().join(format!("forge-proto-url-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let source = ProtoSource::Url {
            url: "not-a-url".to_string(),
        };
        assert!(prepare_source(&dir, &source).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn state_and_clear_roundtrip() {
        let dir = std::env::temp_dir().join(format!("forge-proto-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        assert!(!state(&dir).exists);

        fs::write(dir.join(PREVIEW_REL), "<html>ok</html>").unwrap();
        let src = ProtoSource::Url {
            url: "https://x.test".to_string(),
        };
        let s = finish(&dir, &src, 1234, 3).unwrap();
        assert!(s.exists);
        assert_eq!(s.source_kind, "url");
        assert_eq!(s.duration_ms, 1234, "解析耗时应对前端可见");
        assert_eq!(s.page_count, 3);
        assert_eq!(read_html(&dir).unwrap(), "<html>ok</html>");

        clear(&dir).unwrap();
        assert!(!state(&dir).exists);
        assert!(read_html(&dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn main_entry_prefers_root_index() {
        // 真实事故复现：18 页文件夹里每个子目录都有 index.html，
        // 按遍历顺序最后一个会赢，导致 Claude 拿 report/index.html 当主入口
        let files: Vec<PathBuf> = [
            "acceptance/index.html",
            "budget/index.html",
            "index.html",
            "report/index.html",
            "scrap/asset-scrap.html",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(pick_main_entry(&files).unwrap(), "index.html");

        // 没有根 index.html 时，取最浅的那个
        let nested: Vec<PathBuf> = [
            "a/b/deep/index.html",
            "report/index.html",
            "report/list.html",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(pick_main_entry(&nested).unwrap(), "report/index.html");

        // 一个 index.html 都没有 → 最浅的 html
        let no_index: Vec<PathBuf> = ["x/y/page.html", "top.html"]
            .iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(pick_main_entry(&no_index).unwrap(), "top.html");

        // 非 html 才走兜底第一个
        let assets: Vec<PathBuf> = ["a/shot.png", "z/logo.png"].iter().map(PathBuf::from).collect();
        assert_eq!(pick_main_entry(&assets).unwrap(), "a/shot.png");
    }

    #[test]
    fn parse_clues_extracts_only_marked_block() {
        let reply = "改好了首页卡片。\n<<<CLUES>>>[{\"source\":\"把卡片改成三列\",\"text\":\"首页卡片三列布局\",\"page\":\"首页\"},{\"text\":\"\"}]<<<END>>>\n以上。";
        let clues = parse_clues(reply);
        assert_eq!(clues.len(), 1);
        assert_eq!(clues[0].text, "首页卡片三列布局");
        assert_eq!(clues[0].page, "首页");
        assert!(clues[0].applied);
        assert_eq!(clues[0].status, "done");
        assert!(parse_clues("普通回复没有标记").is_empty());
    }

    #[test]
    fn instruction_clue_falls_back_to_user_text() {
        let c = instruction_clue("把登录按钮的对勾修一下，只在登录成功后显示，不要溢出按钮");
        assert_eq!(c.status, "done");
        assert!(c.applied);
        assert_eq!(c.page, "");
        assert!(c.source.contains("对勾"));
        assert!(c.text.chars().count() <= 80);
    }

    #[test]
    fn legacy_clue_without_status_reads_as_done() {
        // 老版本 clues.json 没有 status 字段，读出来要当作已完成
        let clue: Clue = serde_json::from_str(
            r#"{"id":"c1","createdAt":"2026-12-01 10:00","source":"","text":"首页三列","applied":true}"#,
        )
        .unwrap();
        assert_eq!(clue.status, "done");
    }

    #[test]
    fn clues_roundtrip_and_brief_prompt_locks_explicit_pages() {
        let pages = brief_page_names("首页/地图/我的三个页面");
        assert!(pages.contains(&"首页".to_string()), "{:?}", pages);
        assert!(pages.contains(&"地图".to_string()), "{:?}", pages);
        assert!(pages.contains(&"我的".to_string()), "{:?}", pages);
        let prompt = build_brief_prompt("首页/地图/我的三个页面", "", "");
        assert!(prompt.contains("首页 / 地图 / 我的"), "应把页面清单明确写进提示词");
        assert!(prompt.contains("禁止增加任何额外页面或 tab"), "应明令禁止额外 tab");
        assert!(prompt.contains("反模板"), "应明确禁止套模板");
        let edit = build_edit_prompt("改成三列", &[], &[], "", "");
        assert!(edit.contains("<<<CLUES>>>"), "修改提示词应要求产出线索");
        assert!(edit.contains("<<<TASKS>>>"), "修改提示词应先输出需求分析后的子任务");
        assert!(edit.contains("不要按用户的句子断句拆任务"), "子任务需由模型分析得出");
        assert!(edit.contains("反模板"), "修改提示词也应禁止套模板");
    }

    #[test]
    fn single_page_no_tab_brief_locks_one_page_and_rules() {
        let brief = "单页项目，无tab";
        assert_eq!(brief_page_names(brief), vec!["首页".to_string()], "约束词不能当成页面");
        let prompt = build_brief_prompt(brief, "", "");
        assert!(prompt.contains("单页 / 无 tab"), "提示词要明确禁止 tab: {}", prompt);
        assert!(prompt.contains("页面清单已锁定为这 1 页"), "只锁一页: {}", prompt);
    }

    #[test]
    fn tags_roundtrip_survive_clear() {
        let dir = std::env::temp_dir().join(format!("forge-proto-tags-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        assert!(read_tags(&dir).unwrap().is_empty(), "没有标签文件时应返回空");

        let saved = save_tags(
            &dir,
            &[
                ProtoTag { id: String::new(), kind: "pin".into(), text: "  提交订单后校验手机号并跳详情  ".into(), x: 0.4, y: 1.6, created_at: String::new(), source: String::new(), page: String::new(), ..Default::default() },
                ProtoTag { id: "t2".into(), kind: "pin".into(), text: "列表支持下拉刷新".into(), x: -0.2, y: f64::NAN, created_at: "2026-12-15 09:00".into(), source: String::new(), page: String::new(), ..Default::default() },
            ],
        )
        .unwrap();
        assert_eq!(saved.len(), 2);
        assert!(!saved[0].id.is_empty(), "后端应补 id");
        assert_eq!(saved[0].text, "提交订单后校验手机号并跳详情");
        assert_eq!(saved[0].x, 0.4);
        assert_eq!(saved[0].y, 1.0, "坐标要夹到 0~1");
        assert!(!saved[0].created_at.is_empty(), "应补创建时间");
        assert_eq!(saved[1].id, "t2");
        assert_eq!(saved[1].y, 0.5, "NaN 坐标按中心兜底");
        assert_eq!(saved[1].created_at, "2026-12-15 09:00");

        let back = read_tags(&dir).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].text, "提交订单后校验手机号并跳详情");

        // 清空 / 重新导入原型不能丢标签（等同项目需求）
        fs::write(dir.join(PREVIEW_REL), "<html><body><p>占位</p></body></html>").unwrap();
        clear(&dir).unwrap();
        assert_eq!(read_tags(&dir).unwrap().len(), 2, "清空原型不应删除功能标签");

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tags_reject_empty_text_and_corrupt_file_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("forge-proto-tags-err-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".forge/prototype")).unwrap();
        let err = save_tags(&dir, &[ProtoTag { id: "t1".into(), kind: "pin".into(), text: "  ".into(), x: 0.5, y: 0.5, created_at: String::new(), source: String::new(), page: String::new(), ..Default::default() }]).unwrap_err();
        assert!(err.contains("不能为空"), "{}", err);

        // 文件损坏：读取出错而不是返回空，避免前端拿空列表把原文件覆盖掉
        fs::write(tags_path(&dir), "{ not json").unwrap();
        assert!(read_tags(&dir).is_err(), "损坏的标签文件应报错而不是当空");
        assert!(
            tags_path(&dir).is_file(),
            "读取失败时不能动原文件"
        );

        // 保存失败（空文本）也不覆盖原文件
        let _ = save_tags(&dir, &[ProtoTag { id: "t9".into(), kind: "pin".into(), text: "x".into(), x: 0.5, y: 0.5, created_at: String::new(), source: String::new(), page: String::new(), ..Default::default() }, ProtoTag { id: "t10".into(), kind: "pin".into(), text: String::new(), x: 0.5, y: 0.5, created_at: String::new(), source: String::new(), page: String::new(), ..Default::default() }]).is_err();
        assert!(fs::read_to_string(tags_path(&dir)).unwrap().contains("not json"), "失败保存不能覆盖原文件");

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tags_kind_defaults_to_pin_and_keeps_note() {
        let dir = std::env::temp_dir().join(format!("forge-proto-tags-kind-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".forge/prototype")).unwrap();
        // 老数据没有 kind 字段：读出来按标签钉处理
        fs::write(
            tags_path(&dir),
            r#"{"tags":[{"id":"old","text":"旧标签","x":0.5,"y":0.4}]}"#,
        )
        .unwrap();
        let old = read_tags(&dir).unwrap();
        assert_eq!(old.len(), 1);
        assert_eq!(old[0].kind, "pin", "缺少 kind 的老标签应默认为 pin");

        let saved = save_tags(
            &dir,
            &[
                ProtoTag { id: "n1".into(), kind: "note".into(), text: "1、显示头像\n2、点击查看数据".into(), x: 0.3, y: 0.4, created_at: String::new(), source: String::new(), page: String::new(), ..Default::default() },
                ProtoTag { id: "p1".into(), kind: "".into(), text: "提交后校验".into(), x: 0.6, y: 0.5, created_at: String::new(), source: String::new(), page: String::new(), ..Default::default() },
            ],
        )
        .unwrap();
        assert_eq!(saved[0].kind, "note");
        assert_eq!(saved[1].kind, "pin", "未知 kind 归一到 pin");
        let back = read_tags(&dir).unwrap();
        assert_eq!(back[0].kind, "note");
        assert!(back[0].text.contains("点击查看数据"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tags_prompt_block_lists_requirements() {
        let tags = vec![
            ProtoTag { id: "t1".into(), kind: "pin".into(), text: "提交后跳转订单详情".into(), x: 0.5, y: 0.3, created_at: String::new(), source: String::new(), page: String::new(), ..Default::default() },
            ProtoTag { id: "t2".into(), kind: "pin".into(), text: "列表支持分页".into(), x: 0.0, y: 0.9, created_at: String::new(), source: String::new(), page: String::new(), ..Default::default() },
        ];
        let block = tags_prompt_block(&tags);
        assert!(block.contains("提交后跳转订单详情"));
        assert!(block.contains("横向 50%"));
        assert!(block.contains("纵向 90%"));
        assert!(tags_prompt_block(&[]).contains("还没有标注功能标签"));
        let p = build_edit_prompt("改成三列", &[], &tags, "", "");
        assert!(p.contains("必须满足且不得删除/丢失"), "修改提示词要带上标签约束");
        assert!(p.contains("提交后跳转订单详情"));
        let rp = build_replicate_prompt(&tags, &[], "", "");
        assert!(rp.contains("必须逐条覆盖实现"), "生成代码提示词要带上标签约束");
        assert!(rp.contains("列表支持分页"));
    }

    #[test]
    fn verify_brief_pages_flags_bottom_nav_when_brief_says_no_tab() {
        // 模型把 tab 文案换行缩进时也要能识别
        let html = "<div class=tabbar><span>首页</span>\n <span>分类</span>\n <span>消息</span>\n <span>我的</span></div>";
        let issues = verify_brief_pages(html, "单页项目，无tab");
        assert!(issues.iter().any(|i| i.contains("无 tab")), "{:?}", issues);
        // 真正的单页内容不该被误报
        let ok = "<div class=page><h1>待办</h1><div>今天要做的事</div></div>";
        assert!(verify_brief_pages(ok, "单页项目，无tab").is_empty());
    }

    #[test]
    fn seed_clue_from_brief_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("forge-proto-clue-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        seed_clue_from_brief(&dir, "单页项目，无tab").unwrap();
        seed_clue_from_brief(&dir, "单页项目，无tab").unwrap();
        let list = read_clues(&dir);
        assert_eq!(list.clues.len(), 1, "同一句话不该重复归档");
        assert_eq!(list.clues[0].text, "单页项目，无tab");
        assert!(list.clues[0].applied);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn seed_clues_from_plan_splits_pages_and_blocks() {
        use crate::architect::PlanPage;
        let dir = std::env::temp_dir().join(format!("forge-proto-plan-clue-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let pages = vec![
            PlanPage {
                name: "首页".into(),
                blocks: vec!["城市切换".into(), "热门约战".into()],
                ..Default::default()
            },
            PlanPage {
                name: "我的".into(),
                purpose: "查看个人战绩".into(),
                ..Default::default()
            },
        ];
        seed_clues_from_plan(&dir, "约架平台", &pages).unwrap();
        let list = read_clues(&dir);
        assert_eq!(list.clues.len(), 3, "全局描述 + 两页线索");
        assert_eq!(list.clues[0].text, "约架平台");
        assert!(list.clues[0].page.is_empty());
        assert_eq!(list.clues[1].page, "首页");
        assert_eq!(list.clues[1].text, "城市切换 · 热门约战");
        assert_eq!(list.clues[1].source, "新建项目时的页面规划");
        assert_eq!(list.clues[2].page, "我的");
        assert_eq!(list.clues[2].text, "查看个人战绩");

        // 重复执行不新增条目
        seed_clues_from_plan(&dir, "约架平台", &pages).unwrap();
        assert_eq!(read_clues(&dir).clues.len(), 3);

        // 规划变化时，同一页只保留最新一条
        let pages2 = vec![PlanPage {
            name: "首页".into(),
            blocks: vec!["新首页".into()],
            ..Default::default()
        }];
        seed_clues_from_plan(&dir, "约架平台", &pages2).unwrap();
        let list = read_clues(&dir);
        assert_eq!(list.clues.iter().filter(|c| c.page == "首页").count(), 1);
        assert!(list.clues.iter().any(|c| c.text == "新首页"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn verify_brief_pages_flags_generic_tabs_not_in_brief() {
        let brief = "首页/地图/我的三个页面";
        let html = "<div class=tabbar><span>首页</span><span>分类</span><span>消息</span><span>我的</span></div>";
        let issues = verify_brief_pages(html, brief);
        assert!(issues.iter().any(|i| i.contains("分类")), "{:?}", issues);
        assert!(issues.iter().any(|i| i.contains("消息")), "{:?}", issues);
        assert!(!issues.iter().any(|i| i.contains("我的")), "{:?}", issues);
        // 用户明确要的 tab 不算问题
        let html2 = "<div class=tabbar><span>首页</span><span>地图</span><span>我的</span></div>";
        assert!(verify_brief_pages(html2, brief).is_empty());
    }

    #[test]
    fn verify_preview_rejects_shell_with_placeholder() {
        // 这就是那次真实产物的特征：177KB、结构完整、但页面模板留成了占位符
        let dir = std::env::temp_dir().join(format!("forge-proto-v1-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        let shell = "<!DOCTYPE html><html><head><style>body{}</style></head><body><div id=app></div>\
<script>/* __ROUTES__ */</script></body></html>";
        fs::write(dir.join(PREVIEW_REL), shell).unwrap();
        let check = verify_preview(&dir);
        assert!(!check.ok, "留着占位符的空壳不能算通过");
        assert!(check.issues.iter().any(|i| i.contains("占位符")), "应指出占位符: {:?}", check.issues);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn verify_preview_rejects_blank_and_truncated() {
        let dir = std::env::temp_dir().join(format!("forge-proto-v2-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        // 缺少文件
        assert!(!verify_preview(&dir).ok);
        // 有文件但正文几乎是空的（只有脚本）
        fs::write(
            dir.join(PREVIEW_REL),
            "<html><body><script>var a=1</script></body></html>",
        )
        .unwrap();
        let check = verify_preview(&dir);
        assert!(!check.ok);
        assert!(check.issues.iter().any(|i| i.contains("空壳")), "{:?}", check.issues);
        // 写到一半被截断（没有 </html>）
        fs::write(dir.join(PREVIEW_REL), format!("<html><body>{}</body>", "内容".repeat(200))).unwrap();
        let check = verify_preview(&dir);
        assert!(check.issues.iter().any(|i| i.contains("截断")), "{:?}", check.issues);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn verify_preview_ignores_descriptive_comment_word_placeholder() {
        let dir = std::env::temp_dir().join(format!("forge-proto-v4-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        let html = format!(
            "<!DOCTYPE html><html><head><style>/* 代码绘制角色占位（素材缺失时兜底） */ .a{{}}</style></head><body><div class=\"nav\">首页 核心战斗 战斗结算</div>{}<script>var cfg={{ok:1}}</script></body></html>",
            "<p>横版地下城战斗页面，支持移动、攻击、反击、连击与战斗结算。</p>".repeat(6)
        );
        fs::write(dir.join(PREVIEW_REL), html).unwrap();
        let check = verify_preview(&dir);
        assert!(check.ok, "注释里的「占位」不应误判为未完成占位符: {:?}", check.issues);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn verify_preview_accepts_real_page() {
        let dir = std::env::temp_dir().join(format!("forge-proto-v3-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        let html = format!(
            "<!DOCTYPE html><html><head><style>.a{{}}</style></head><body>\
<div class=\"nav\">首页 资产 预算 验收</div><div id=app></div>\
<script>var PAGES={{home:1}}</script>{}</body></html>",
            "<p>固定资产管理系统，支持资产登记、预算申报、验收与报废。</p>".repeat(8)
        );
        fs::write(dir.join(PREVIEW_REL), html).unwrap();
        let check = verify_preview(&dir);
        assert!(check.ok, "完整页面应通过: {:?}", check.issues);
        assert!(check.text_len > 120, "正文长度 {}", check.text_len);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn visible_text_ignores_markup_and_scripts() {
        let html = "<style>.x{color:red}</style><div>你好世界</div><script>var s='不该算'</script>";
        assert_eq!(visible_text_len(html), 4, "只数可见文字");
    }

    #[test]
    fn repair_prompt_restates_pages_and_issues() {
        let source = ProtoSource::Dir {
            path: "/tmp/site".to_string(),
        };
        let prepared = PreparedSource {
            entry: "prototype/source/site/index.html".to_string(),
            inline: String::new(),
            pages: vec!["index.html".to_string(), "budget/index.html".to_string()],
            source_hint: String::new(),
        };
        let p = build_repair_prompt(&source, &prepared, &["成品里还留着占位符 __ROUTES__".to_string()]);
        assert!(p.contains("__ROUTES__"), "要点明失败原因");
        assert!(p.contains("budget/index.html"), "要重复页面清单");
        assert!(p.contains("Edit"), "要求用 Edit 续写而不是整体重写");
    }

    #[test]
    fn ensure_preview_falls_back_to_text() {
        let dir = std::env::temp_dir().join(format!("forge-proto-fb-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let raw = "```html\n<html><body>fallback</body></html>\n```";
        assert!(ensure_preview(&dir, raw).unwrap());
        assert!(read_html(&dir).unwrap().contains("fallback"));
        // 第二次不覆盖
        assert!(!ensure_preview(&dir, "```html<html>other</html>```").unwrap());
        assert!(read_html(&dir).unwrap().contains("fallback"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn axure_url_is_detected() {
        assert!(is_axure_url("https://axhub.im/pro/352f658f0bfb8682/#g=1"));
        assert!(is_axure_url("https://abc.axure.com/pro/x"));
        assert!(!is_axure_url("https://example.com/prototype/index.html"));
    }

    #[test]
    fn extract_axure_pages_from_real_document_js() {
        // 真实墨刀 document.js 的 sitemap 片段（变量缩写 + "页面名.html"）
        let doc = r#"$axure.loadDocument((function(){var _=function(){};
var b="sitemap",c="rootNodes",d="pageName",e="微信授权",f="微信授权.html",
g="手机号登录",h="手机号登录.html",i="首页",j="首页.html",
k="视频课程",l="视频课程.html",m="课程详情",n="课程详情.html",
o="images/bg.png", p="resources/start.html";
return _();})());"#;
        let pages = extract_axure_pages(doc);
        assert_eq!(
            pages,
            vec!["微信授权", "手机号登录", "首页", "视频课程", "课程详情"],
            "只取纯页面名，排除带路径的资源与重复项"
        );
    }

    #[test]
    fn axure_prompt_explains_player_shell() {
        let src = ProtoSource::Url {
            url: "https://axhub.im/pro/x".to_string(),
        };
        let prepared = PreparedSource {
            entry: "prototype/source/axure/document.js".to_string(),
            inline: "文案与字段：登录 / 验证码".to_string(),
            pages: vec!["首页".to_string(), "登录".to_string()],
            source_hint: "axure".to_string(),
        };
        let prompt = build_prompt(&src, &prepared);
        assert!(
            prompt.contains("播放器外壳"),
            "必须提醒 Claude 外壳不是内容"
        );
        assert!(
            prompt.contains("source/axure"),
            "必须告诉 Claude 逐页资源在哪（相对 prototype/ 工作目录）"
        );
        assert!(prompt.contains("首页"), "页面清单要进提示词");

        // 普通 URL 不应出现 Axure 说明
        let plain = PreparedSource {
            source_hint: String::new(),
            ..prepared
        };
        assert!(!build_prompt(&src, &plain).contains("播放器外壳"));
    }

    #[test]
    fn url_path_encoding_handles_chinese() {
        assert_eq!(urlencoding("首页"), "%E9%A6%96%E9%A1%B5");
        assert_eq!(urlencoding("a-b_c.d~e"), "a-b_c.d~e");
    }

    #[test]
    fn version_snapshot_dedupes_and_restores() {
        let dir = std::env::temp_dir().join(format!("forge-proto-ver-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("prototype")).unwrap();
        let preview = dir.join(PREVIEW_REL);
        std::fs::write(&preview, "<html><body>v1</body></html>").unwrap();

        let first = snapshot_version(&dir, "导入原型").unwrap().expect("首版应存档");
        assert_eq!(first.label, "导入原型");
        // 内容没变不重复存
        assert!(snapshot_version(&dir, "再次保存").unwrap().is_none());

        std::fs::write(&preview, "<html><body>v2</body></html>").unwrap();
        let second = snapshot_version(&dir, "对话修改").unwrap().expect("第二版应存档");
        let list = list_versions(&dir);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, second.id);
        assert_eq!(read_version(&dir, &second.id).unwrap(), "<html><body>v2</body></html>");

        // 恢复旧版：当前内容已经是最新一版，备份会去重，不会多出一条
        restore_version(&dir, &first.id).unwrap();
        assert_eq!(read_html(&dir).unwrap(), "<html><body>v1</body></html>");
        assert_eq!(list_versions(&dir).len(), 2);

        // 重新导入会清空历史
        clear(&dir).unwrap();
        assert!(list_versions(&dir).is_empty());
        assert!(!dir.join(VERSIONS_REL).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn version_id_rejects_traversal() {
        let dir = std::env::temp_dir().join(format!("forge-proto-ver-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(VERSIONS_REL)).unwrap();
        assert!(read_version(&dir, "../index").is_err());
        assert!(read_version(&dir, "").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skeleton_prompt_locks_explicit_pages_and_forbids_templates() {
        let prompt = build_skeleton_prompt("积分商城小程序，三个tab:首页、订单、我的", "miniprogram", "");
        assert!(
            prompt.contains("首页 / 订单 / 我的"),
            "明确列出的页面必须原样锁定: {prompt}"
        );
        assert!(prompt.contains("反模板"), "骨架提示词必须要求反模板");
        assert!(
            prompt.contains("800 行以内") && prompt.contains("一次写完整份文件"),
            "快速骨架要有产出规模与一次写完的约束"
        );
        assert!(
            !prompt.contains("商品详情") && !prompt.contains("兑换确认"),
            "不能把用户没列的页面塞进锁定清单"
        );
    }

    #[test]
    fn miniprogram_prompts_reserve_status_bar_and_capsule() {
        let brief = build_brief_prompt("积分商城小程序", "miniprogram", "");
        assert!(brief.contains("750rpx 标准视图"), "{brief}");
        assert!(brief.contains("胶囊按钮"), "{brief}");
        assert!(brief.contains("抖音"), "要留出其他小程序平台的兼容说明: {brief}");
        let skeleton = build_skeleton_prompt("积分商城小程序", "uniapp", "");
        assert!(skeleton.contains("750rpx 标准视图") && skeleton.contains("胶囊按钮"), "{skeleton}");
        let task = build_page_task_prompt("积分商城", "首页", &[], 0, 1, "miniprogram", "", None);
        assert!(task.contains("状态栏") && task.contains("胶囊"), "{task}");
    }

    #[test]
    fn prompts_lock_kind_and_minigame_orientation() {
        let brief = build_brief_prompt("做一个横版跑酷", "minigame", "portrait");
        assert!(brief.contains("项目类型硬门禁"), "{brief}");
        assert!(brief.contains("竖屏 9:16") && brief.contains("540×960"), "{brief}");
        assert!(brief.contains("禁止切换横竖屏"), "{brief}");
        let skeleton = build_skeleton_prompt("做一个横版跑酷", "minigame", "landscape");
        assert!(skeleton.contains("横屏 16:9") && skeleton.contains("960×540"), "{skeleton}");
        let task = build_page_task_prompt("小游戏", "开始界面", &[], 0, 1, "minigame", "portrait", None);
        assert!(task.contains("竖屏 9:16") && task.contains("项目类型硬门禁"), "{task}");
        assert!(brief.contains("完整可玩循环") && skeleton.contains("完整可玩循环") && task.contains("完整可玩循环"), "小游戏原型要呈现完整可玩循环");
        assert!(!build_brief_prompt("电商后台", "pc", "").contains("完整可玩循环"), "非小游戏提示词不应注入小游戏循环规则");
        let edit = build_edit_prompt("改成小程序样式", &[], &[], "minigame", "landscape");
        assert!(edit.contains("横屏 16:9"), "{edit}");
        assert!(edit.contains("如果用户的修改要求试图改变项目类型 / 引擎 / 方向"), "{edit}");
        // 选了 PC 但描述写小程序：门禁仍按 PC 锁死
        let pc = build_skeleton_prompt("做成微信小程序", "pc", "");
        assert!(pc.contains("项目类型硬门禁") && pc.contains("「PC」"), "{pc}");
        assert!(!pc.contains("750rpx"), "PC 提示词不能出现小程序 750rpx 规范: {pc}");
        let mini = build_replicate_prompt(&[], &[], "miniprogram", "");
        assert!(mini.contains("750rpx") && mini.contains("胶囊按钮"), "{mini}");
    }

    #[test]
    fn skeleton_prompt_honors_single_page_without_tabs() {
        let prompt = build_skeleton_prompt("单页待办 App，无 tab", "", "");
        assert!(prompt.contains("单页 / 无 tab"), "单页约束要写进导航规则");
        assert!(
            prompt.contains("不要做任何底部 tab 栏"),
            "单页时不能引导模型画底部导航"
        );
    }

    #[test]
    fn page_task_prompt_scopes_to_one_page_and_data_page_anchor() {
        let prompt = build_page_task_prompt(
            "一个约架平台，有首页、约战大厅、我的对战",
            "约战大厅",
            &["筛选栏".to_string(), "约战列表".to_string()],
            1,
            3,
            "",
            "",
            None,
        );
        assert!(prompt.contains("第 2/3 项"), "要标出当前是第几项任务");
        assert!(prompt.contains("**约战大厅**"), "要明确本轮只做哪一页");
        assert!(prompt.contains("data-page=\"约战大厅\""), "要告诉模型按 data-page 定位容器");
        assert!(prompt.contains("筛选栏 → 约战列表"), "该页区块要按顺序写进提示词");
        assert!(prompt.contains("只改这一页"), "不能整体重写其它页面");
        assert!(prompt.contains("沿用"), "后续页面要沿用第一页的视觉语言");
    }

    #[test]
    fn clear_removes_stale_canvas_along_with_preview() {
        let dir = std::env::temp_dir().join(format!("forge-proto-clear-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("prototype")).unwrap();
        std::fs::write(dir.join("prototype/index.html"), "<html></html>").unwrap();
        std::fs::write(dir.join("prototype/canvas.json"), "{}").unwrap();
        clear(&dir).unwrap();
        assert!(!dir.join("prototype/index.html").exists());
        assert!(
            !dir.join("prototype/canvas.json").exists(),
            "旧画布模板必须一起清掉，否则之后保存画布会把成品覆盖回模板"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skeleton_progress_roundtrip() {
        let dir = std::env::temp_dir().join(format!("forge-skel-save-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = SkeletonState {
            brief: "做一个宠物预约小程序".to_string(),
            status: "failed".to_string(),
            tasks: vec![
                SkeletonTask {
                    title: "首页".to_string(),
                    page: "首页".to_string(),
                    blocks: vec!["服务列表".to_string()],
                    status: "done".to_string(),
                    fallback: false,
                },
                SkeletonTask {
                    title: "预约".to_string(),
                    page: "预约".to_string(),
                    blocks: vec!["下单".to_string()],
                    status: "failed".to_string(),
                    fallback: false,
                },
            ],
        };
        write_skeleton(&dir, &state).unwrap();
        let back = read_skeleton(&dir).expect("应能读回骨架进度");
        assert_eq!(back.status, "failed");
        assert_eq!(back.tasks.len(), 2);
        assert_eq!(back.tasks[0].status, "done");
        assert_eq!(back.tasks[1].status, "failed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skeleton_from_logs_restores_done_failed_paused() {
        let dir = std::env::temp_dir().join(format!("forge-skel-log-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let clue = |source: &str, text: &str, page: &str| Clue {
            id: uuid::Uuid::new_v4().to_string(),
            created_at: "2026-12-14 17:08".to_string(),
            source: source.to_string(),
            text: text.to_string(),
            page: page.to_string(),
            applied: true,
            status: "done".to_string(),
        };
        let mut list = ClueList::default();
        list.clues.push(clue("新建项目时的原型骨架描述", "刺客信条", ""));
        list.clues.push(clue("新建项目时的页面规划", "用户状态栏 · 今日任务卡片", "首页"));
        list.clues.push(clue("新建项目时的页面规划", "任务类型筛选栏 · 任务进度统计", "任务列表"));
        list.clues.push(clue("新建项目时的页面规划", "任务标题与目标 · 目标情报区", "任务详情"));
        write_clues(&dir, &list).unwrap();

        let log_dir = dir.join(".forge/logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        std::fs::write(
            log_dir.join("forge-2026-12-14.log"),
            concat!(
                "[2026-12-14 17:08:35] [INFO] [prototype] 首版骨架第 1/3 页: 首页 → /p/prototype\n",
                "[2026-12-14 17:21:20] [INFO] [prototype] 首版骨架第 1/3 页完成: 首页\n",
                "[2026-12-14 17:21:20] [INFO] [prototype] 首版骨架第 2/3 页: 任务列表 → /p/prototype\n",
                "[2026-12-14 17:21:36] [WARN] [prototype] 用户停止了原型任务（claude 子进程已结束）\n",
            ),
        )
        .unwrap();

        let st = skeleton_from_logs(&dir).expect("应能从项目日志还原骨架进度");
        assert_eq!(st.status, "failed");
        assert_eq!(st.tasks.len(), 3);
        assert_eq!(st.tasks[0].status, "done");
        assert_eq!(st.tasks[1].status, "failed");
        assert_eq!(st.tasks[2].status, "paused");
        assert_eq!(
            st.tasks[0].blocks,
            vec!["用户状态栏".to_string(), "今日任务卡片".to_string()]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skeleton_from_logs_is_none_without_evidence() {
        let dir = std::env::temp_dir().join(format!("forge-skel-empty-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut list = ClueList::default();
        list.clues.push(Clue {
            id: "c1".to_string(),
            created_at: "2026-12-14 17:08".to_string(),
            source: "新建项目时的原型骨架描述".to_string(),
            text: "只规划过，没生成".to_string(),
            page: String::new(),
            applied: true,
            status: "done".to_string(),
        });
        list.clues.push(Clue {
            id: "c2".to_string(),
            created_at: "2026-12-14 17:08".to_string(),
            source: "新建项目时的页面规划".to_string(),
            text: "首页".to_string(),
            page: "首页".to_string(),
            applied: true,
            status: "done".to_string(),
        });
        write_clues(&dir, &list).unwrap();
        assert!(
            skeleton_from_logs(&dir).is_none(),
            "没有骨架日志时不能凭空判成已完成"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn proto_logic_parses_interactions_and_state_notes() {
        let raw = "说明\n<<<PROTO_LOGIC>>>\n[\
          {\"page\":\"拼团首页\",\"trigger\":\"点击「去拼团」\",\"target\":\"拼团详情\",\"params\":\"团购 id\",\"effect\":\"跳转到拼团详情并加载对应团购\"},\
          {\"page\":\"图床首页\",\"note\":\"上传进度只在选择文件并调用上传接口后出现，初始态不显示\"}\
        ]\n<<<END>>>\n后续";
        let tags = parse_proto_logic(raw);
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[0].source, "auto");
        assert_eq!(tags[0].page, "拼团首页");
        assert!(tags[0].text.contains("点击「去拼团」"), "{}", tags[0].text);
        assert!(tags[0].text.contains("拼团详情") && tags[0].text.contains("团购 id"), "{}", tags[0].text);
        assert!(tags[1].text.contains("上传进度") && tags[1].text.contains("初始态不显示"), "{}", tags[1].text);
    }

    #[test]
    fn proto_logic_pins_require_selector_and_unbound_becomes_note() {
        let raw = "说明\n<<<PROTO_LOGIC>>>\n[\
          {\"kind\":\"pin\",\"page\":\"图床首页\",\"selector\":\".upload-box\",\"anchorLabel\":\"上传新图片\",\"trigger\":\"点击「上传新图片」\",\"effect\":\"选择文件并上传\"},\
          {\"page\":\"图床首页\",\"note\":\"页面用途：管理图片\"},\
          {\"page\":\"图床首页\",\"effect\":\"上传进度只在调用上传接口后出现\"},\
          \"纯文字逻辑\"\
        ]\n<<<END>>>";
        let tags = parse_proto_logic(raw);
        assert_eq!(tags.len(), 4, "{tags:?}");
        assert_eq!(tags[0].kind, "pin");
        assert_eq!(tags[0].anchor_selector, ".upload-box");
        assert_eq!(tags[0].anchor_label, "上传新图片");
        for t in &tags[1..] {
            assert_eq!(t.kind, "note", "没有具体元素绑定的逻辑必须是说明: {}", t.text);
            assert!(t.anchor_selector.is_empty());
            assert!(t.anchor_label.is_empty());
        }
        // 没有 selector、只有触发文案的交互先保留为待绑定 pin，由前端按元素文案匹配后再决定
        let pending = parse_proto_logic(
            "<<<PROTO_LOGIC>>>[{\"page\":\"拼团首页\",\"trigger\":\"点击「去拼团」\",\"target\":\"拼团详情\"}]<<<END>>>",
        );
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind, "pin");
        assert_eq!(pending[0].anchor_label, "点击「去拼团」");
        assert!(pending[0].anchor_selector.is_empty());
    }

    #[test]
    fn prompts_require_pin_selector_and_forbid_background() {
        let brief = build_brief_prompt("图床首页，单页", "pc", "");
        assert!(brief.contains("kind:\"pin\"") && brief.contains("selector"), "{}", brief);
        assert!(brief.contains("背景"), "{}", brief);
        let edit = build_edit_prompt("改一下", &[], &[], "pc", "");
        assert!(edit.contains("selector") && edit.contains("背景"), "{}", edit);
        let task = build_page_task_prompt("图床", "图床首页", &[], 0, 1, "pc", "", None);
        assert!(task.contains("selector") && task.contains("背景"), "{}", task);
    }

    #[test]
    fn plan_auto_tags_preserve_manual_tags_and_merge_per_page() {
        let dir = std::env::temp_dir().join(format!("forge-auto-tags-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let manual = vec![ProtoTag {
            id: "manual-1".into(),
            kind: "pin".into(),
            text: "人工标签不能被自动标签覆盖".into(),
            x: 0.5,
            y: 0.5,
            created_at: String::new(),
            source: "manual".into(),
            page: String::new(),
            ..Default::default()
        }];
        save_tags(&dir, &manual).unwrap();
        let plan = crate::architect::parse_plan(
            r#"{"pages":[
              {"name":"拼团首页","role":"tab","interactions":[{"trigger":"点击「去拼团」","target":"拼团详情","params":"团购 id","effect":"加载团购详情"}]},
              {"name":"拼团详情","role":"detail","notes":["参团成功后刷新拼单状态"]}
            ]}"#,
        )
        .unwrap();
        seed_tags_from_plan(&dir, &plan.pages).unwrap();
        let tags = read_tags(&dir).unwrap();
        assert!(tags.iter().any(|t| t.text == "人工标签不能被自动标签覆盖" && t.source == "manual"));
        assert!(tags.iter().any(|t| t.source == "auto" && t.text.contains("去拼团") && t.text.contains("团购 id")));
        assert!(tags.iter().any(|t| t.source == "auto" && t.page == "拼团详情" && t.text.contains("参团成功")));
        let role_tag = tags
            .iter()
            .find(|t| t.source == "auto" && t.page == "拼团详情" && t.text.contains("不要放进"))
            .expect("详情页角色也应变成逻辑标签");
        assert_eq!(role_tag.kind, "note", "页面角色 / 状态说明没有具体元素，应是说明");
        let interact_tag = tags
            .iter()
            .find(|t| t.source == "auto" && t.text.contains("去拼团") && t.text.contains("团购 id"))
            .expect("交互应生成标签");
        assert_eq!(interact_tag.kind, "pin");
        assert_eq!(interact_tag.anchor_label, "点击「去拼团」");
        let note_tag = tags
            .iter()
            .find(|t| t.source == "auto" && t.page == "拼团详情" && t.text.contains("参团成功"))
            .expect("状态说明应生成说明");
        assert_eq!(note_tag.kind, "note");

        // 按页替换自动标签：只替换该页，人工标签与其它页自动标签保留
        let mut incoming = parse_proto_logic(
            "<<<PROTO_LOGIC>>>[{\"page\":\"拼团首页\",\"note\":\"上传进度只在调用上传接口后出现\"}]<<<END>>>",
        );
        incoming[0].page = "拼团首页".into();
        merge_auto_tags(&dir, Some("拼团首页"), incoming).unwrap();
        let tags = read_tags(&dir).unwrap();
        assert!(tags.iter().any(|t| t.source == "manual" && t.text.contains("人工标签")));
        assert!(tags.iter().any(|t| t.source == "auto" && t.page == "拼团首页" && t.text.contains("上传进度")));
        assert!(!tags.iter().any(|t| t.source == "auto" && t.page == "拼团首页" && t.text.contains("去拼团")));
        assert!(tags.iter().any(|t| t.source == "auto" && t.page == "拼团详情"), "其它页自动标签应保留");

        // 连续合并第二页：两页的 auto-logic id 都从 01 开始也不能因重复导致整批保存失败
        let incoming2 = parse_proto_logic(
            "<<<PROTO_LOGIC>>>[{\"page\":\"拼团详情\",\"note\":\"点击立即参团后显示支付结果\"}]<<<END>>>",
        );
        merge_auto_tags(&dir, Some("拼团详情"), incoming2).unwrap();
        let tags = read_tags(&dir).unwrap();
        assert!(tags.iter().any(|t| t.source == "auto" && t.page == "拼团首页" && t.text.contains("上传进度")));
        assert!(tags.iter().any(|t| t.source == "auto" && t.page == "拼团详情" && t.text.contains("支付结果")));
        let ids: std::collections::HashSet<&str> = tags.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), tags.len(), "跨页合并后的标签 id 必须唯一");

        // 清空原型自动标签时人工标签保留
        clear_auto_tags(&dir);
        let tags = read_tags(&dir).unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].source, "manual");
        assert!(tags_prompt_block(&tags).contains("人工标签"));
        let block = logic_prompt_block(&tags, &[]);
        assert!(block.contains("功能标签与逻辑说明") && block.contains("原型线索"), "{block}");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn quality_checklists_injected_into_prototype_prompts_by_kind() {
        let brief = build_brief_prompt("电商后台", "pc", "");
        assert!(brief.contains("PC 端质量清单") && brief.contains("加载中"), "{}", brief);
        let skeleton = build_skeleton_prompt("待办 App", "mobile", "");
        assert!(skeleton.contains("移动端 H5 质量清单") && skeleton.contains("safe-area-inset-bottom"), "{}", skeleton);
        let mini = build_brief_prompt("积分商城小程序", "miniprogram", "");
        assert!(mini.contains("微信小程序质量清单") && mini.contains("wx.request"), "{}", mini);
        let edit = build_edit_prompt("改一下", &[], &[], "pc", "");
        assert!(edit.contains("PC 端质量清单"), "{}", edit);
        let task = build_page_task_prompt("电商后台", "首页", &[], 0, 1, "uniapp", "", None);
        assert!(task.contains("uni-app 质量清单"), "{}", task);
        let rp = build_replicate_prompt(&[], &[], "pc", "");
        assert!(rp.contains("PC 端质量清单"), "{}", rp);
        let game = build_brief_prompt("做一个跑酷小游戏", "minigame", "portrait");
        assert!(!game.contains("项目类型质量清单"), "小游戏不应重复注入通用质量清单: {}", game);
    }

}
