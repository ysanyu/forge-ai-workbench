//! 原型 / UI 验收清单（全程本机，只写项目 `.forge/checklist/`，不删除用户文件）。
//!
//! 把对话结束后生成的验收项落盘到 `<project>/.forge/checklist/state.json`：
//!   - 验收项来自对话里的结构化 JSON（由前端 `acceptance-checklist.js` 解析），
//!     解析失败时前端回退到布局 / 交互 / 可访问性 / 资产引用默认检查项；
//!   - 每条验收项可关联项目内的原型 / UI 设计稿 / 截图（白名单 + 项目目录边界校验）；
//!   - 勾选通过 / 标记未通过 / 恢复待验收状态原子落盘，重跑后按 id 保留；
//!   - 只读预览截图（data URL）或 HTML / 文本摘录；
//!   - 生成「未通过项回填对话」提示词，只在本机复制 / 预填，不自动发送、不联网。

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_ITEMS: usize = 80;
const MAX_ARTIFACTS: usize = 80;
const MAX_TEXT: usize = 600;
const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_PREVIEW_BYTES: u64 = 512 * 1024;
const PREVIEW_CHARS: usize = 1200;
const STATE_REL: &str = ".forge/checklist/state.json";

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn clip(value: &str, max: usize) -> String {
    let v = value.trim();
    let n = v.chars().count();
    if n <= max {
        return v.to_string();
    }
    let mut out: String = v.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn default_local_only() -> bool {
    true
}

/// 一条可勾选验收项：分类 / 期望 / 状态 / 关联产物与截图 / 本机状态。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub category_label: String,
    #[serde(default)]
    pub expected: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub checked: bool,
    #[serde(default)]
    pub artifact: String,
    #[serde(default)]
    pub artifact_kind: String,
    #[serde(default)]
    pub artifact_exists: bool,
    #[serde(default)]
    pub screenshot: String,
    #[serde(default)]
    pub screenshot_exists: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: String,
}

/// 项目内可关联的原型 / UI 产物。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistArtifact {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub abs_path: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub modified_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistArtifacts {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub items: Vec<ChecklistArtifact>,
    #[serde(default)]
    pub total: usize,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

/// 验收清单完整视图：条目 + 汇总 + 可关联产物。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistState {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub parse_error: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub items: Vec<ChecklistItem>,
    #[serde(default)]
    pub artifacts: Vec<ChecklistArtifact>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub passed: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub pending: usize,
    #[serde(default)]
    pub remaining: usize,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

/// 只读产物预览：截图返回 data URL，HTML / 文本返回去标签摘录。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistPreview {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub abs_path: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub data_url: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ChecklistFile {
    #[serde(default)]
    project: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    parse_error: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    items: Vec<ChecklistItem>,
}

fn normalize_category(raw: &str) -> String {
    let s = raw.trim().to_lowercase();
    if s.is_empty() {
        return "other".to_string();
    }
    match s.as_str() {
        "layout" | "布局" | "页面布局" | "结构" | "structure" | "ui" | "visual" => "layout",
        "interaction" | "交互" | "交互体验" | "interact" | "flow" => "interaction",
        "accessibility" | "a11y" | "可访问性" | "无障碍" | "无障碍访问" => "accessibility",
        "asset" | "assets" | "资产" | "资产引用" | "资源" | "reference" | "references" | "image" => "asset",
        "gameplay" | "playability" | "可玩性" | "玩法" | "玩法可玩性" => "gameplay",
        "controls" | "control" | "input" | "操作" | "触控" | "触控与键鼠操作" | "键鼠操作" => "controls",
        "adapt" | "adaptation" | "resolution" | "适配" | "分辨率适配" | "分辨率" => "adapt",
        "performance" | "perf" | "fps" | "性能" | "帧率" | "帧率与加载时长" | "加载时长" => "performance",
        "render" | "rendering" | "渲染" | "渲染与画质" | "画质" | "光照" | "管线" => "render",
        "animation" | "anim" | "action" | "sprite" | "spritesheet" | "skeleton" | "动作" | "动作与技能" | "精灵图" | "骨骼" | "骨架" | "劈砍" => "animation",
        "skill" | "skill_mechanism" | "技能" | "技能机制" | "前摇" | "hitstop" | "命中帧" => "skill",
        "save" | "storage" | "restart" | "存档" | "重开" | "重开与存档" | "存档与恢复" => "save",
        "content" | "内容" | "other" => "other",
        _ => {
            if s.contains("布局") || s.contains("layout") {
                "layout"
            } else if s.contains("交互") || s.contains("互动") || s.contains("interact") {
                "interaction"
            } else if s.contains("可访问") || s.contains("无障碍") || s.contains("a11y") || s.contains("access") {
                "accessibility"
            } else if s.contains("资产") || s.contains("资源") || s.contains("asset") || s.contains("引用") {
                "asset"
            } else if s.contains("可玩性") || s.contains("玩法") || s.contains("playab") {
                "gameplay"
            } else if s.contains("操作") || s.contains("触控") || s.contains("键鼠") || s.contains("control") {
                "controls"
            } else if s.contains("适配") || s.contains("分辨率") || s.contains("resolution") || s.contains("adapt") {
                "adapt"
            } else if s.contains("性能") || s.contains("帧率") || s.contains("加载") || s.contains("perf") || s.contains("fps") {
                "performance"
            } else if s.contains("渲染") || s.contains("画质") || s.contains("光照") || s.contains("render") {
                "render"
            } else if s.contains("前摇") || s.contains("hitstop") || s.contains("命中帧") || s.contains("技能机制") {
                "skill"
            } else if s.contains("动作") || s.contains("精灵") || s.contains("骨骼") || s.contains("骨架") || s.contains("劈砍") || s.contains("技能") || s.contains("animation") || s.contains("sprite") || s.contains("skeleton") {
                "animation"
            } else if s.contains("存档") || s.contains("重开") || s.contains("save") || s.contains("restart") {
                "save"
            } else {
                "other"
            }
        }
    }
    .to_string()
}

fn category_label(category: &str) -> String {
    match category {
        "layout" => "布局",
        "interaction" => "交互",
        "accessibility" => "可访问性",
        "asset" => "资产引用",
        "gameplay" => "可玩性",
        "controls" => "触控与键鼠操作",
        "adapt" => "分辨率适配",
        "performance" => "帧率与加载时长",
        "render" => "渲染与画质",
        "animation" => "动作与技能",
        "skill" => "技能机制",
        "save" => "重开与存档",
        _ => "检查项",
    }
    .to_string()
}

fn category_expected(category: &str) -> String {
    match category {
        "layout" => "关键页面的区块顺序、间距、对齐与信息层级符合原型或 UI 设计稿，没有遮挡、溢出或错位。",
        "interaction" => "导航、按钮、弹窗、表单等主要交互路径可完成主流程，返回 / 空态 / 错误态表现正确。",
        "accessibility" => "标题层级与语义标签正确，关键控件有可读名称与足够对比度，焦点可见且键盘可完成主要操作。",
        "asset" => "原型 / UI 设计稿引用的图片、图标、字体等本地资产存在且路径正确，没有坏图或缺失资源。",
        "gameplay" => "小游戏核心循环可从开始界面走通到结算并重开，有明确目标、胜负条件与即时反馈，可玩性达到可交付水平。",
        "controls" => "触控（点按 / 拖拽 / 虚拟按键）与键鼠（方向键 / WASD / 空格 / 鼠标）都能完成核心操作，按钮热区足够大、无误触。",
        "adapt" => "按项目锁定的横屏或竖屏方向适配常见分辨率（含窄屏 / 宽屏），HUD 与游戏画面不裁切、不重叠、不出现大面积留白。",
        "performance" => "目标设备上稳定在可接受帧率（建议 ≥ 50~60 fps），首屏加载时长可控（建议 ≤ 3 秒），无长时间卡顿与内存持续增长。",
        "render" => "按锁定引擎落地 AAA 渲染管线：环境光照（HDRI / 等效半球光）、PBR 材质（颜色 + 粗糙度 + 金属度，尽量带法线贴图）、明确投影与接触阴影、电影级色调映射、克制的辉光 / 后处理与抗锯齿；效果统一应用到每个物体并保留玩法与实时帧率。",
        "animation" => "技能需要有精灵图（逐帧）或骨骼（骨架动画）资产，主角与敌人的劈砍 / 攻击要有对应动作资产（攻击 / 劈砍 / 受击帧或骨骼 clip），播放时动作与命中 / 技能特效同步，不能只有静态站姿。",
        "skill" => "技能由英雄动作关键帧（精灵图固定网格单帧或骨骼 clip）按 前摇 → 命中 → 收招 分段驱动，命中帧触发独立特效层与伤害判定；技能期间锁定输入、收招可衔接连招，命中帧有 hitstop / 闪烁 / 震动 / 飘字；不能把整张精灵图铺满当技能底图。",
        "save" => "失败或结算后可一键重开且分数 / 血量 / 位置 / 计时全部重置；刷新或退出后能恢复进度，或明确提示本作无存档。",
        _ => "该项符合需求 / 验收卡与原型、UI 设计稿的约定。",
    }
    .to_string()
}

fn normalize_status(raw: &str, checked: Option<bool>) -> String {
    let s = raw.trim().to_lowercase();
    if matches!(
        s.as_str(),
        "fail" | "failed" | "failure" | "error" | "blocked" | "未通过" | "不通过" | "失败" | "未达标"
    ) {
        return "fail".to_string();
    }
    if matches!(
        s.as_str(),
        "pass" | "passed" | "ok" | "done" | "success" | "通过" | "已通过" | "已完成"
    ) {
        return "pass".to_string();
    }
    if checked == Some(true) {
        return "pass".to_string();
    }
    "pending".to_string()
}

fn status_label(status: &str) -> &'static str {
    match status {
        "pass" => "通过",
        "fail" => "未通过",
        _ => "待验收",
    }
}

/// 稳定 id（与前端 makeChecklistId 相同的 FNV-1a 截断参数），无 id 时兜底生成。
fn stable_id(category: &str, title: &str, expected: &str, index: usize) -> String {
    let raw = format!("{}|{}|{}|{}", category, title, expected, index);
    let mut hash: u64 = 1469598103934665603;
    for b in raw.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("cl-{:016x}", hash)
}

fn is_image(rel: &str) -> bool {
    let lower = rel.trim().to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
}

fn artifact_kind_of(rel: &str) -> &'static str {
    let lower = rel.trim().to_ascii_lowercase().replace('\\', "/");
    if lower.starts_with("prototype/") {
        return "prototype";
    }
    if lower.starts_with(".forge/ui/designs/") {
        return "ui";
    }
    if is_image(&lower) {
        return "screenshot";
    }
    "file"
}

fn normalize_rel_path(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    if s.is_empty() || s.starts_with("file:") || s.contains('\0') {
        return String::new();
    }
    if s.split('/').any(|seg| seg == "..") {
        return String::new();
    }
    if s.starts_with('/') {
        if let Some(pos) = s.rfind("/prototype/") {
            return s[pos + 1..].to_string();
        }
        if let Some(pos) = s.find("/.forge/") {
            return s[pos + 1..].to_string();
        }
        return String::new();
    }
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    s.trim_start_matches('/').to_string()
}

/// 路径归一：只接受当前项目目录内的相对路径；拒绝绝对路径越界、`..`、`file:` 与空字符。
fn rel_inside_project(dir: &Path, raw: &str) -> String {
    let s0 = raw.trim().replace('\\', "/");
    if s0.is_empty() || s0.starts_with("file:") || s0.contains('\0') {
        return String::new();
    }
    if s0.split('/').any(|seg| seg == "..") {
        return String::new();
    }
    let mut s = s0;
    if s.starts_with('/') {
        let dir_norm = dir.to_string_lossy().replace('\\', "/");
        let dir_trim = dir_norm.trim_end_matches('/');
        let prefix = format!("{}/", dir_trim);
        if let Some(rest) = s.strip_prefix(&prefix) {
            s = rest.to_string();
        } else {
            return String::new();
        }
    }
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    if s.is_empty() || s.split('/').any(|seg| seg == "..") {
        return String::new();
    }
    s
}

fn resolve_artifact_path(dir: &Path, raw: &str) -> Result<(String, PathBuf), String> {
    let rel = rel_inside_project(dir, raw);
    if rel.is_empty() {
        return Err("这个产物路径不在当前项目目录内，已拒绝访问。请从验收清单关联的原型 / UI 文件里选择。".into());
    }
    let p = dir.join(&rel);
    let meta = fs::metadata(&p).map_err(|_| {
        format!(
            "找不到产物文件：{}。请确认原型 / UI 文件还在项目里，或重新生成验收清单。",
            rel
        )
    })?;
    if !meta.is_file() {
        return Err(format!("产物路径不是文件：{}。请重新选择原型 / UI 文件。", rel));
    }
    let root = fs::canonicalize(dir).map_err(|e| format!("读取项目目录失败：{}；请重试。", e))?;
    let canon = fs::canonicalize(&p).map_err(|e| format!("读取产物路径失败：{}；请重试。", e))?;
    if !canon.starts_with(&root) {
        return Err("产物路径越出项目目录，已拒绝访问。请从项目内的原型 / UI 文件里选择。".into());
    }
    Ok((rel, canon))
}

fn normalize_item(dir: &Path, raw: ChecklistItem, index: usize, default_source: &str) -> ChecklistItem {
    let category = normalize_category(&raw.category);
    let title_raw = if raw.title.trim().is_empty() {
        format!("{}检查", category_label(&category))
    } else {
        raw.title.trim().to_string()
    };
    let title = clip(&title_raw, 240);
    let expected_raw = if raw.expected.trim().is_empty() {
        category_expected(&category)
    } else {
        raw.expected.trim().to_string()
    };
    let expected = clip(&expected_raw, MAX_TEXT);
    let status = normalize_status(&raw.status, Some(raw.checked));
    let checked = status == "pass";
    let mut artifact = rel_inside_project(dir, &raw.artifact);
    let mut screenshot = rel_inside_project(dir, &raw.screenshot);
    if !artifact.is_empty() && is_image(&artifact) && screenshot.is_empty() {
        screenshot = artifact.clone();
        artifact.clear();
    }
    let artifact_kind = if !artifact.is_empty() {
        artifact_kind_of(&artifact).to_string()
    } else if !screenshot.is_empty() {
        "screenshot".to_string()
    } else {
        "file".to_string()
    };
    let artifact_exists = !artifact.is_empty() && dir.join(&artifact).is_file();
    let screenshot_exists = !screenshot.is_empty() && dir.join(&screenshot).is_file();
    let id = if raw.id.trim().is_empty() {
        stable_id(&category, &title, &expected, index)
    } else {
        clip(&raw.id, 120)
    };
    ChecklistItem {
        id,
        title,
        category_label: category_label(&category),
        category,
        expected,
        status,
        checked,
        artifact,
        artifact_kind,
        artifact_exists,
        screenshot,
        screenshot_exists,
        note: clip(&raw.note, MAX_TEXT),
        source: if raw.source.trim().is_empty() {
            default_source.to_string()
        } else {
            clip(&raw.source, 60)
        },
    }
}

fn state_file(dir: &Path) -> PathBuf {
    dir.join(STATE_REL)
}

fn load_file(dir: &Path) -> ChecklistFile {
    fs::read_to_string(state_file(dir))
        .ok()
        .and_then(|text| serde_json::from_str::<ChecklistFile>(&text).ok())
        .unwrap_or_default()
}

fn save_file(dir: &Path, file: &ChecklistFile) -> Result<(), String> {
    use std::io::Write;
    let path = state_file(dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!("创建验收清单目录失败：{}；请检查项目目录权限后重试。", e)
        })?;
    }
    let text = serde_json::to_string_pretty(file)
        .map_err(|e| format!("整理验收清单失败：{}；请重试。", e))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    {
        let mut f = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)
            .map_err(|e| format!("写入验收清单失败：{}；请检查项目目录权限后重试。", e))?;
        f.write_all(text.as_bytes())
            .and_then(|_| f.flush())
            .map_err(|e| format!("写入验收清单失败：{}；请重试。", e))?;
        let _ = f.sync_data();
    }
    fs::rename(&tmp, &path).map_err(|e| format!("保存验收清单失败：{}；请重试。", e))?;
    Ok(())
}

fn artifact_entry(dir: &Path, rel: &str) -> Option<ChecklistArtifact> {
    let p = dir.join(rel);
    let meta = fs::metadata(&p).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .map(|t| {
            chrono::DateTime::<chrono::Local>::from(t)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default();
    Some(ChecklistArtifact {
        path: rel.to_string(),
        abs_path: p.to_string_lossy().to_string(),
        kind: artifact_kind_of(rel).to_string(),
        label: rel.rsplit('/').next().unwrap_or(rel).to_string(),
        exists: true,
        size_bytes: meta.len(),
        modified_at: modified,
    })
}

fn push_artifact(dir: &Path, out: &mut Vec<ChecklistArtifact>, rel: &str) {
    if out.len() >= MAX_ARTIFACTS || out.iter().any(|a| a.path == rel) {
        return;
    }
    if let Some(entry) = artifact_entry(dir, rel) {
        out.push(entry);
    }
}

fn scan_dir_files<F: FnMut(&str)>(dir: &Path, rel_dir: &str, mut f: F) {
    let root = dir.join(rel_dir);
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(|s| s.to_string()))
        .filter(|name| root.join(name).is_file())
        .collect();
    names.sort();
    for name in names.into_iter().take(200) {
        f(&format!("{}/{}", rel_dir.trim_end_matches('/'), name));
    }
}

/// 扫描项目内可关联的产物：原型主页面 / 原型截图 / UI 设计稿 / UI 页面预览图 / 清单截图。
pub fn scan_artifacts(dir: &Path) -> Vec<ChecklistArtifact> {
    let mut out: Vec<ChecklistArtifact> = Vec::new();
    push_artifact(dir, &mut out, "prototype/index.html");
    scan_dir_files(dir, "prototype", |rel| {
        if is_image(rel) {
            push_artifact(dir, &mut out, rel);
        }
    });
    scan_dir_files(dir, ".forge/ui/designs", |rel| {
        if rel.to_ascii_lowercase().ends_with(".html") {
            push_artifact(dir, &mut out, rel);
        }
    });
    scan_dir_files(dir, ".forge/ui/pages", |rel| {
        if is_image(rel) {
            push_artifact(dir, &mut out, rel);
        }
    });
    scan_dir_files(dir, ".forge/checklist/screenshots", |rel| {
        if is_image(rel) {
            push_artifact(dir, &mut out, rel);
        }
    });
    out
}

fn normalize_state(dir: &Path, project: &str, file: &ChecklistFile) -> ChecklistState {
    let items: Vec<ChecklistItem> = file
        .items
        .iter()
        .take(MAX_ITEMS)
        .enumerate()
        .map(|(i, raw)| normalize_item(dir, raw.clone(), i, &file.source))
        .collect();
    let artifacts = scan_artifacts(dir);
    let total = items.len();
    let passed = items.iter().filter(|i| i.status == "pass").count();
    let failed = items.iter().filter(|i| i.status == "fail").count();
    let pending = total.saturating_sub(passed + failed);
    let remaining = total.saturating_sub(passed);
    let conclusion = if total == 0 {
        "还没有验收项。对话结束后会自动生成；也可以点「从产物生成」按原型 / UI 文件生成默认检查项。".to_string()
    } else if failed > 0 {
        format!(
            "还有 {} 项未通过、{} 项待验收；请逐项修复，或把未通过项一键回填到对话继续修改。",
            failed, pending
        )
    } else if pending > 0 {
        format!("还有 {} 项待验收；逐项勾选通过或标记未通过。", pending)
    } else {
        format!("全部 {} 项已通过验收，可以继续交付。", total)
    };
    ChecklistState {
        project: project.to_string(),
        source: file.source.clone(),
        parse_error: file.parse_error.clone(),
        updated_at: file.updated_at.clone(),
        items,
        artifacts,
        total,
        passed,
        failed,
        pending,
        remaining,
        conclusion,
        local_only: true,
    }
}

/// 读取验收清单（不存在时返回空清单；不创建任何文件）。
pub fn load_checklist(dir: &Path, project: &str) -> Result<ChecklistState, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法读取验收清单。请重新选择项目后重试。".into());
    }
    let file = load_file(dir);
    Ok(normalize_state(dir, project, &file))
}

/// 保存对话生成 / 手动生成的验收项；同 id 或同分类同标题保留旧勾选状态。
pub fn save_checklist(
    dir: &Path,
    project: &str,
    items: Vec<ChecklistItem>,
    source: Option<String>,
    parse_error: Option<String>,
) -> Result<ChecklistState, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法保存验收清单。请重新选择项目后重试。".into());
    }
    let src = source
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "claude-json".to_string());
    let existing = load_file(dir);
    let mut normalized: Vec<ChecklistItem> = items
        .into_iter()
        .take(MAX_ITEMS)
        .enumerate()
        .map(|(i, raw)| normalize_item(dir, raw, i, &src))
        .collect();
    for (i, item) in normalized.iter_mut().enumerate() {
        let old = existing
            .items
            .iter()
            .find(|o| !o.id.trim().is_empty() && o.id == item.id)
            .or_else(|| {
                existing.items.iter().find(|o| {
                    o.title.trim() == item.title && normalize_category(&o.category) == item.category
                })
            })
            .cloned();
        if let Some(old) = old {
            let old_status = normalize_status(&old.status, Some(old.checked));
            if item.status == "pending" && (old_status == "pass" || old_status == "fail") {
                item.status = old_status;
                item.checked = item.status == "pass";
            }
            if item.note.is_empty() {
                item.note = old.note.clone();
            }
            if item.artifact.is_empty() {
                item.artifact = old.artifact.clone();
            }
            if item.screenshot.is_empty() {
                item.screenshot = old.screenshot.clone();
            }
        }
        *item = normalize_item(dir, item.clone(), i, &src);
    }
    let file = ChecklistFile {
        project: project.to_string(),
        source: src,
        parse_error: parse_error.unwrap_or_default().trim().to_string(),
        updated_at: now_iso(),
        items: normalized,
    };
    save_file(dir, &file)?;
    Ok(normalize_state(dir, project, &file))
}

fn find_item_index(dir: &Path, file: &ChecklistFile, id: &str) -> Option<usize> {
    let key = id.trim();
    if key.is_empty() {
        return None;
    }
    file.items
        .iter()
        .position(|it| it.id.trim() == key)
        .or_else(|| {
            file.items
                .iter()
                .enumerate()
                .position(|(i, it)| normalize_item(dir, it.clone(), i, &file.source).id == key)
        })
}

/// 勾选 / 标记未通过 / 恢复待验收：只写本机 `.forge/checklist/state.json`。
pub fn mark_item(
    dir: &Path,
    project: &str,
    id: &str,
    checked: Option<bool>,
    status: Option<String>,
) -> Result<ChecklistState, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法保存验收状态。请重新选择项目后重试。".into());
    }
    let mut file = load_file(dir);
    let idx = find_item_index(dir, &file, id).ok_or_else(|| {
        "找不到这条验收项。请刷新清单后重试，或重新生成验收清单。".to_string()
    })?;
    let current = normalize_item(dir, file.items[idx].clone(), idx, &file.source);
    let mut next_status = current.status.clone();
    let mut next_checked = current.checked;
    if let Some(s) = status {
        let norm = normalize_status(&s, None);
        next_checked = norm == "pass";
        next_status = norm;
    }
    if let Some(c) = checked {
        if c {
            next_status = "pass".to_string();
            next_checked = true;
        } else {
            if next_status == "pass" {
                next_status = "pending".to_string();
            }
            next_checked = false;
        }
    }
    let mut raw = file.items[idx].clone();
    raw.id = current.id.clone();
    raw.status = next_status;
    raw.checked = next_checked;
    file.items[idx] = normalize_item(dir, raw, idx, &file.source);
    file.project = project.to_string();
    file.updated_at = now_iso();
    save_file(dir, &file)?;
    Ok(normalize_state(dir, project, &file))
}

/// 列出项目内可关联的原型 / UI 产物。
pub fn link_artifacts(dir: &Path, project: &str) -> Result<ChecklistArtifacts, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法扫描原型 / UI 产物。请重新选择项目后重试。".into());
    }
    let items = scan_artifacts(dir);
    Ok(ChecklistArtifacts {
        project: project.to_string(),
        total: items.len(),
        items,
        local_only: true,
    })
}

/// 把一条验收项关联到项目内具体产物 / 截图（拒绝项目外路径与 `..`）。
pub fn link_artifact(
    dir: &Path,
    project: &str,
    id: &str,
    path: &str,
) -> Result<ChecklistState, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法关联产物。请重新选择项目后重试。".into());
    }
    let (rel, _canon) = resolve_artifact_path(dir, path)?;
    let mut file = load_file(dir);
    let idx = find_item_index(dir, &file, id).ok_or_else(|| {
        "找不到这条验收项。请刷新清单后重试。".to_string()
    })?;
    let mut current = normalize_item(dir, file.items[idx].clone(), idx, &file.source);
    if is_image(&rel) {
        current.screenshot = rel.clone();
        current.screenshot_exists = true;
    } else {
        current.artifact = rel.clone();
        current.artifact_kind = artifact_kind_of(&rel).to_string();
        current.artifact_exists = true;
    }
    current.id = normalize_item(dir, current.clone(), idx, &file.source).id;
    let norm_status = normalize_status(&current.status, Some(current.checked));
    current.status = norm_status;
    current.checked = current.status == "pass";
    file.items[idx] = current;
    file.project = project.to_string();
    file.updated_at = now_iso();
    save_file(dir, &file)?;
    Ok(normalize_state(dir, project, &file))
}

fn strip_html(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len().min(4096));
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let tail = &lower[i..];
            let end_tag = if tail.starts_with("<script") {
                Some("</script>")
            } else if tail.starts_with("<style") {
                Some("</style>")
            } else {
                None
            };
            if let Some(tag) = end_tag {
                if let Some(pos) = lower[i..].find(tag) {
                    i += pos + tag.len();
                    out.push(' ');
                    continue;
                }
            }
            if let Some(pos) = raw[i..].find('>') {
                i += pos + 1;
                out.push(' ');
                continue;
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 只读预览项目内产物：截图返回 data URL；HTML / 文本返回去标签摘录。
pub fn artifact_preview(dir: &Path, path: &str) -> Result<ChecklistPreview, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法预览产物。请重新选择项目后重试。".into());
    }
    let (rel, canon) = resolve_artifact_path(dir, path)?;
    let meta = fs::metadata(&canon).map_err(|e| {
        format!("读取产物信息失败：{}；请确认文件仍在项目里后重试。", e)
    })?;
    let size = meta.len();
    let name = Path::new(&rel)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("产物")
        .to_string();
    let ext = Path::new(&rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let abs_path = canon.to_string_lossy().to_string();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
        if size > MAX_IMAGE_BYTES {
            return Err("截图超过 2MB，无法在页内预览。请点「在 Finder 中显示」用系统查看器打开。".into());
        }
        let bytes = fs::read(&canon)
            .map_err(|e| format!("读取截图失败：{}；请检查文件权限后重试。", e))?;
        let mime = match ext.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            _ => "image/png",
        };
        return Ok(ChecklistPreview {
            path: rel,
            abs_path,
            kind: "screenshot".to_string(),
            title: format!("截图 · {}", clip(&name, 80)),
            preview: String::new(),
            data_url: format!("data:{};base64,{}", mime, STANDARD.encode(&bytes)),
            size_bytes: size,
            truncated: false,
            local_only: true,
        });
    }
    let preview_kind = artifact_kind_of(&rel).to_string();
    if size > MAX_PREVIEW_BYTES {
        return Ok(ChecklistPreview {
            path: rel,
            abs_path,
            kind: preview_kind,
            title: clip(&name, 80),
            preview: String::new(),
            data_url: String::new(),
            size_bytes: size,
            truncated: true,
            local_only: true,
        });
    }
    let raw_text = match ext.as_str() {
        "html" | "htm" | "txt" | "md" | "json" | "log" | "css" | "js" | "xml" | "svg" => {
            fs::read_to_string(&canon).unwrap_or_default()
        }
        _ => String::new(),
    };
    let is_html = matches!(ext.as_str(), "html" | "htm");
    let cleaned = if is_html { strip_html(&raw_text) } else { raw_text };
    let char_count = cleaned.chars().count();
    let preview = if char_count > PREVIEW_CHARS {
        let mut s: String = cleaned.chars().take(PREVIEW_CHARS.saturating_sub(1)).collect();
        s.push('…');
        s
    } else {
        cleaned
    };
    Ok(ChecklistPreview {
        path: rel,
        abs_path,
        kind: preview_kind,
        title: clip(&name, 80),
        preview,
        data_url: String::new(),
        size_bytes: size,
        truncated: char_count > PREVIEW_CHARS || size > MAX_PREVIEW_BYTES,
        local_only: true,
    })
}

/// 生成「未通过项回填对话」提示词；只包含未通过 / 待验收项，强调本机处理。
pub fn fail_prompt(
    dir: &Path,
    project: &str,
    ids: Option<&[String]>,
) -> Result<String, String> {
    let state = load_checklist(dir, project)?;
    let want: Vec<&str> = ids
        .map(|list| list.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let targets: Vec<&ChecklistItem> = state
        .items
        .iter()
        .filter(|it| it.status != "pass")
        .filter(|it| want.is_empty() || want.iter().any(|id| *id == it.id.as_str()))
        .collect();
    if targets.is_empty() {
        return Err("当前没有未通过或待验收项，无需回填对话。全部通过后可以直接交付。".into());
    }
    let name = if Path::new(project).is_absolute() {
        Path::new(project)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("当前项目")
            .to_string()
    } else {
        project.to_string()
    };
    let mut lines = vec![
        "【原型 / UI 验收清单 · 未通过项回填】".to_string(),
        format!("项目：{}", name),
        format!("以下 {} 项未通过或尚未验收，请下一轮只聚焦这些点修改并自检：", targets.len()),
    ];
    for (i, it) in targets.iter().enumerate() {
        lines.push(format!(
            "{}. [{} · {}] {}",
            i + 1,
            it.category_label,
            status_label(&it.status),
            it.title
        ));
        lines.push(format!("   期望：{}", it.expected));
        if !it.note.is_empty() {
            lines.push(format!("   当前说明：{}", it.note));
        }
        if !it.artifact.is_empty() {
            lines.push(format!(
                "   关联产物：{}{}",
                it.artifact,
                if it.artifact_exists { "" } else { "（产物文件当前不存在）" }
            ));
        }
        if !it.screenshot.is_empty() {
            lines.push(format!("   截图：{}", it.screenshot));
        }
    }
    lines.push(String::new());
    lines.push("要求：逐项修复后说明改动文件与自检结果；不要改动无关区域与用户文件；全程仅在本机处理，不上传任何内容。".to_string());
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_project(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-checklist-{}-{}",
            tag,
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        fs::create_dir_all(dir.join(".forge/ui/designs")).unwrap();
        fs::create_dir_all(dir.join(".forge/ui/pages")).unwrap();
        dir
    }

    #[test]
    fn normalize_item_generates_stable_id_and_checks_artifact() {
        let dir = temp_project("normalize");
        fs::write(dir.join("prototype/index.html"), "<html><body>首页</body></html>").unwrap();
        fs::write(dir.join(".forge/ui/designs/home.html"), "<html>设计稿</html>").unwrap();
        let raw: ChecklistItem = serde_json::from_value(json!({
            "title": "首页布局对齐",
            "category": "布局",
            "expected": "区块顺序一致",
            "status": "未通过",
            "artifact": "prototype/index.html"
        }))
        .unwrap();
        let item = normalize_item(&dir, raw, 0, "claude-json");
        assert!(item.id.starts_with("cl-"));
        assert_eq!(item.category, "layout");
        assert_eq!(item.category_label, "布局");
        assert_eq!(item.status, "fail");
        assert!(!item.checked);
        assert_eq!(item.artifact_kind, "prototype");
        assert!(item.artifact_exists);
        let raw2: ChecklistItem = serde_json::from_value(json!({
            "category": "布局",
            "title": "首页布局对齐",
            "expected": "区块顺序一致"
        }))
        .unwrap();
        let item2 = normalize_item(&dir, raw2, 0, "claude-json");
        assert_eq!(item.id, item2.id, "同内容应生成稳定 id");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_and_mark_persist_checked_state() {
        let dir = temp_project("persist");
        let items: Vec<ChecklistItem> = serde_json::from_value(json!([
            { "id": "cl-a", "category": "layout", "title": "布局检查", "status": "pending" },
            { "id": "cl-b", "category": "interaction", "title": "交互检查", "status": "fail" }
        ]))
        .unwrap();
        let saved = save_checklist(&dir, "demo", items, Some("claude-json".into()), None).unwrap();
        assert_eq!(saved.total, 2);
        assert_eq!(saved.failed, 1);
        assert_eq!(saved.pending, 1);

        let marked = mark_item(&dir, "demo", "cl-a", Some(true), None).unwrap();
        assert_eq!(marked.passed, 1);
        assert!(marked.items.iter().find(|i| i.id == "cl-a").unwrap().checked);

        let failed = mark_item(&dir, "demo", "cl-b", None, Some("fail".into())).unwrap();
        assert_eq!(failed.failed, 1);
        assert_eq!(failed.items.iter().find(|i| i.id == "cl-b").unwrap().status, "fail");

        // 重新生成同 id 待验收项时保留旧勾选 / 未通过状态
        let regen: Vec<ChecklistItem> = serde_json::from_value(json!([
            { "id": "cl-a", "category": "layout", "title": "布局检查", "status": "pending" },
            { "id": "cl-b", "category": "interaction", "title": "交互检查", "status": "pending" }
        ]))
        .unwrap();
        let saved2 = save_checklist(&dir, "demo", regen, Some("claude-json".into()), None).unwrap();
        assert_eq!(saved2.passed, 1, "同 id 已通过状态应保留");
        assert_eq!(saved2.failed, 1, "同 id 未通过状态应保留");
        let reloaded = load_checklist(&dir, "demo").unwrap();
        assert_eq!(reloaded.passed, 1);
        assert_eq!(reloaded.failed, 1);
        assert!(mark_item(&dir, "demo", "missing", Some(true), None).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scan_and_link_artifacts_reject_outside_paths() {
        let dir = temp_project("link");
        fs::write(dir.join("prototype/index.html"), "<html><body>原型</body></html>").unwrap();
        fs::write(dir.join("prototype/home.png"), [1u8, 2, 3]).unwrap();
        fs::write(dir.join(".forge/ui/designs/home.html"), "<html><body>UI</body></html>").unwrap();
        fs::write(dir.join(".forge/ui/pages/01-home.png"), [4u8, 5]).unwrap();
        let artifacts = link_artifacts(&dir, "demo").unwrap();
        assert!(artifacts.items.iter().any(|a| a.path == "prototype/index.html" && a.kind == "prototype"));
        assert!(artifacts.items.iter().any(|a| a.path == ".forge/ui/designs/home.html" && a.kind == "ui"));
        assert!(artifacts.items.iter().any(|a| a.path == ".forge/ui/pages/01-home.png" && a.kind == "screenshot"));

        let items: Vec<ChecklistItem> = serde_json::from_value(json!([
            { "id": "cl-link", "category": "layout", "title": "布局检查" }
        ]))
        .unwrap();
        save_checklist(&dir, "demo", items, Some("claude-json".into()), None).unwrap();
        let linked = link_artifact(&dir, "demo", "cl-link", ".forge/ui/designs/home.html").unwrap();
        let item = linked.items.iter().find(|i| i.id == "cl-link").unwrap();
        assert_eq!(item.artifact, ".forge/ui/designs/home.html");
        assert_eq!(item.artifact_kind, "ui");
        assert!(item.artifact_exists);

        assert!(rel_inside_project(&dir, "../secret.txt").is_empty());
        assert!(rel_inside_project(&dir, "/etc/passwd").is_empty());
        assert!(link_artifact(&dir, "demo", "cl-link", "../secret.txt").is_err());
        assert!(link_artifact(&dir, "demo", "cl-link", "/etc/passwd").is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fail_prompt_lists_only_unpassed_items_and_local_note() {
        let dir = temp_project("prompt");
        let items: Vec<ChecklistItem> = serde_json::from_value(json!([
            { "id": "cl-pass", "category": "layout", "title": "已通过项", "status": "pass", "expected": "通过" },
            { "id": "cl-fail", "category": "interaction", "title": "按钮跳转失败", "status": "fail", "expected": "点击后进入详情", "note": "实际无响应" }
        ]))
        .unwrap();
        save_checklist(&dir, "demo", items, Some("claude-json".into()), None).unwrap();
        let prompt = fail_prompt(&dir, "demo", None).unwrap();
        assert!(prompt.contains("按钮跳转失败"));
        assert!(prompt.contains("实际无响应"));
        assert!(prompt.contains("点击后进入详情"));
        assert!(!prompt.contains("已通过项"));
        assert!(prompt.contains("不上传"));
        let only_fail = fail_prompt(&dir, "demo", Some(&["cl-fail".to_string()])).unwrap();
        assert!(only_fail.contains("按钮跳转失败"));
        let none = mark_item(&dir, "demo", "cl-fail", Some(true), None).unwrap();
        assert_eq!(none.passed, 2);
        assert!(fail_prompt(&dir, "demo", None).is_err(), "全部通过后无需回填");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn preview_returns_image_data_url_and_stripped_html_text() {
        let dir = temp_project("preview");
        fs::write(dir.join("prototype/index.html"), "<html><head><style>.x{}</style></head><body><h1>首页标题</h1><script>alert(1)</script></body></html>").unwrap();
        fs::write(dir.join(".forge/ui/pages/01-home.png"), [137u8, 80, 78, 71]).unwrap();
        let html = artifact_preview(&dir, "prototype/index.html").unwrap();
        assert_eq!(html.kind, "prototype");
        assert!(html.preview.contains("首页标题"));
        assert!(!html.preview.contains("alert"));
        assert!(!html.preview.contains("<h1>"));
        let img = artifact_preview(&dir, ".forge/ui/pages/01-home.png").unwrap();
        assert_eq!(img.kind, "screenshot");
        assert!(img.data_url.starts_with("data:image/png;base64,"));
        assert!(artifact_preview(&dir, "../secret.png").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
