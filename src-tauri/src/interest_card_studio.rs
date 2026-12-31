//! 兴趣卡工作台扩展（把「小游戏那一套」搬到兴趣卡）：
//! 1. 玩法设计卡 `.forge/interest-card-design.md` + 数值卡 `.forge/interest-card-balance.json`
//!    （读写 / 校验 / 注入 Claude 提示词；可从工程自带 `DESIGN.md` 摘初稿）；
//! 2. 美术资产库 `.forge/interest-card-assets.json` + `.forge/interest-card-assets/`
//!    （从 `DESIGN.md` 的「素材计划」解析清单 → 生图（风格预设 + 豆包 / 本地网关）→ 透明底抠图 → 质检 / 预览 / 确认）；
//! 3. 质检 / 验收 `.forge/interest-card-qc.json`
//!    （`interest-card-cli verify --json`、`browser open --shot card` 卡面截图、验收清单）。
//!
//! 只写 `<卡片工程>/.forge/`（自动补进工程 `.gitignore`，避免被 `interest-card-cli push` 同步）；
//! 不删除用户文件；不读 Cookie / 令牌。

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;

pub const DESIGN_REL: &str = ".forge/interest-card-design.md";
pub const BALANCE_REL: &str = ".forge/interest-card-balance.json";
pub const ASSETS_REL: &str = ".forge/interest-card-assets.json";
pub const ASSETS_DIR_REL: &str = ".forge/interest-card-assets";
pub const QC_REL: &str = ".forge/interest-card-qc.json";

const MAX_DESIGN_CHARS: usize = 20_000;
const MAX_NOTES_CHARS: usize = 4_000;
const MAX_PARAMS: usize = 60;
const MAX_ASSETS: usize = 80;
const MAX_CHECKLIST: usize = 30;
const PREVIEW_MAX_SIDE: u32 = 360;
const SHOT_PREVIEW_MAX_SIDE: u32 = 600;

pub const NO_CLI_MSG: &str = "还没有安装 interest-card-cli：请先在第 1 步安装 CLI 和配套技能，装好后再做质检。";

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn tail_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        return s.trim().to_string();
    }
    s.chars().skip(count - max).collect::<String>().trim().to_string()
}

fn clip_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    format!("{}…", t.chars().take(max).collect::<String>())
}

/// 确认是已拉取的兴趣卡工程（含 `.dycard/project.json`）。
fn require_card_project(project: &Path) -> Result<(), String> {
    if !project.is_dir() {
        return Err(format!("卡片工程目录不存在：{}。请先在作品记录里重新拉取 / 选中卡片。", project.display()));
    }
    if !project.join(".dycard/project.json").is_file() {
        return Err(format!(
            "这个目录不是兴趣卡工程（缺少 .dycard/project.json）：{}。请先在「作品记录」里点一张兴趣卡（拉取 / 选中）后再使用。",
            project.display()
        ));
    }
    Ok(())
}

fn ensure_forge(project: &Path) -> Result<PathBuf, String> {
    let dir = project.join(".forge");
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建 .forge 目录失败（{}）：{}；请检查工程目录写权限。", dir.display(), e))?;
    // 避免 .forge/ 被 interest-card-cli push / sync 同步到沙箱
    let gi = project.join(".gitignore");
    let cur = fs::read_to_string(&gi).unwrap_or_default();
    let has = cur.lines().any(|l| {
        let t = l.trim();
        t == ".forge/" || t == ".forge" || t == "/.forge/" || t == "/.forge"
    });
    if !has {
        let mut next = cur;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(".forge/\n");
        let _ = fs::write(&gi, next);
    }
    Ok(dir)
}

fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// 1) 玩法设计卡
// ---------------------------------------------------------------------------

pub const DEFAULT_DESIGN_MD: &str = "# 兴趣卡 · 玩法设计卡\n\n\
## 核心玩法与交互\n（这张卡让用户做什么：点按 / 拖拽 / 选择 / 答题 / 小游戏……；卡面 = 全屏沉浸式可玩区域：打开就能玩，第一屏即有可操作交互；不要「海报 + 点击打开」引导）\n\n\
## 操作与反馈\n（每一步操作后的视觉 / 动效 / 音效反馈；错误如何提示）\n\n\
## 轮次与难度\n（一局多长：步数 / 时间 / 回合；难度如何递增）\n\n\
## 计分与奖励\n（得分规则、连击 / 奖励分、胜负 / 结算条件）\n\n\
## 视觉与文案要点\n（主视觉、配色、关键文案；素材清单见 DESIGN.md 素材计划）\n\n\
## 验收要点\n- [ ] 核心交互可完成一局并结算\n- [ ] 卡面即玩法：全屏沉浸式，打开第一屏即可操作，不靠「点击打开 / 开始游戏」跳转\n- [ ] 文字在卡面内完整可见、无溢出\n- [ ] 素材已上传（transfer-file）并被卡片引用\n";

pub fn design_read(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let path = project.join(DESIGN_REL);
    let exists = path.is_file();
    let markdown = if exists { read_text(&path) } else { String::new() };
    Ok(json!({
        "path": DESIGN_REL,
        "exists": exists,
        "markdown": markdown,
        "chars": markdown.chars().count(),
        "template": DEFAULT_DESIGN_MD,
    }))
}

pub fn design_save(project: &Path, markdown: &str) -> Result<Value, String> {
    require_card_project(project)?;
    let text = markdown.replace("\r\n", "\n");
    if text.trim().is_empty() {
        return Err("玩法设计卡不能为空：至少写清「核心玩法与交互」；也可以先点「从 DESIGN.md 摘一版」再改。".to_string());
    }
    if text.chars().count() > MAX_DESIGN_CHARS {
        return Err(format!(
            "玩法设计卡太长了（{} 字，上限 {} 字）：请精简后再保存。",
            text.chars().count(),
            MAX_DESIGN_CHARS
        ));
    }
    ensure_forge(project)?;
    fs::write(project.join(DESIGN_REL), &text)
        .map_err(|e| format!("保存玩法设计卡失败：{}；请检查工程目录写权限。", e))?;
    design_read(project)
}

/// 从工程自带 `DESIGN.md` 抽一版玩法设计卡初稿（任务与核心交互 / 视觉方向 / 素材计划）。
pub fn design_from_design_md(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let p = project.join("DESIGN.md");
    if !p.is_file() {
        return Err("工程里没有 DESIGN.md：可以直接在编辑器里手写玩法设计卡，或先让 Claude 写好 DESIGN.md。".to_string());
    }
    let raw = fs::read_to_string(&p).map_err(|e| format!("读取 DESIGN.md 失败：{}", e))?;
    let markdown = build_design_from_source(&raw);
    Ok(json!({ "ok": true, "markdown": markdown, "source": "DESIGN.md" }))
}

fn section_of<'a>(raw: &'a str, keys: &[&str]) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in raw.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("## ") {
            if inside {
                break;
            }
            let title = rest.trim();
            if keys.iter().any(|k| title.contains(k)) {
                inside = true;
            }
            continue;
        }
        if !inside {
            // DESIGN.md 里常见「任务与核心交互：……」这种普通段落行（不是 ## 标题）
            if !t.starts_with('#') {
                if let Some((head, rest)) = t.split_once('：').or_else(|| t.split_once(':')) {
                    let h = head.trim();
                    if keys.iter().any(|k| h.contains(k)) {
                        inside = true;
                        if !rest.trim().is_empty() {
                            out.push(rest.trim());
                        }
                    }
                }
            }
            continue;
        }
        if t.starts_with("## ") {
            break;
        }
        out.push(line);
    }
    let text = out.join("\n").trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

pub fn build_design_from_source(raw: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push("# 兴趣卡 · 玩法设计卡（从 DESIGN.md 摘录）".to_string());
    let core = section_of(raw, &["任务与核心交互", "核心交互", "核心玩法", "玩法"]);
    let visual = section_of(raw, &["视觉方向", "视觉"]);
    let plan = section_of(raw, &["素材计划", "素材"]);
    let mut any = false;
    if let Some(c) = core {
        any = true;
        parts.push(format!("## 核心玩法与交互\n{}", clip_chars(&c, 2400)));
    }
    if let Some(v) = visual {
        any = true;
        parts.push(format!("## 视觉与文案要点\n{}", clip_chars(&v, 1600)));
    }
    if let Some(p) = plan {
        any = true;
        parts.push(format!(
            "## 素材计划\n（DESIGN.md 里已有素材计划表，详细清单可在「美术资产」页签点「规划素材清单」读取）\n{}",
            clip_chars(&p, 600)
        ));
    }
    if !any {
        parts.push(format!("## 原文摘录（来自 DESIGN.md）\n{}", clip_chars(raw, 3200)));
    }
    parts.push(
        "## 验收要点\n- [ ] 核心交互可完成一局并结算\n- [ ] 文字在卡面内完整可见、无溢出\n- [ ] 素材已上传（transfer-file）并被卡片引用"
            .to_string(),
    );
    parts.join("\n\n") + "\n"
}

// ---------------------------------------------------------------------------
// 2) 数值卡
// ---------------------------------------------------------------------------

pub const BALANCE_CATEGORIES: &[(&str, &str)] = &[
    ("core", "核心规则"),
    ("score", "计分"),
    ("difficulty", "难度"),
    ("reward", "奖励与反馈"),
    ("other", "其他"),
];

pub fn normalize_balance_category(raw: &str) -> String {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "core" | "规则" | "核心规则" | "玩法" => "core",
        "score" | "计分" | "得分" => "score",
        "difficulty" | "难度" | "难度节奏" => "difficulty",
        "reward" | "奖励" | "奖励与反馈" | "反馈" => "reward",
        _ => "other",
    }
    .to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CardBalanceParam {
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: f64,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CardBalanceIssue {
    pub index: Option<usize>,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    pub level: String,
    pub message: String,
    #[serde(default)]
    pub fix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CardBalanceFile {
    #[serde(default)]
    template: bool,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    params: Vec<CardBalanceParam>,
    #[serde(default)]
    updated_at: String,
}

fn default_balance_params() -> Vec<CardBalanceParam> {
    let p = |category: &str, key: &str, label: &str, value: f64, unit: &str, min: Option<f64>, max: Option<f64>, note: &str| CardBalanceParam {
        category: category.to_string(),
        key: key.to_string(),
        label: label.to_string(),
        value,
        unit: unit.to_string(),
        min,
        max,
        note: note.to_string(),
    };
    vec![
        p("core", "targetScore", "通关目标分", 100.0, "分", Some(1.0), None, "达到目标分即过关（按卡片实际玩法改）"),
        p("core", "stepLimit", "单局步数 / 时长上限", 12.0, "次", Some(1.0), None, "步数或秒数，按卡片玩法二选一"),
        p("score", "baseScore", "单次成功基础分", 10.0, "分", Some(0.0), None, "每次正确操作 / 命中给的基础分"),
        p("score", "comboBonus", "连击加成系数", 1.5, "倍", Some(1.0), Some(5.0), "连续成功时得分倍率"),
        p("difficulty", "difficultyStep", "难度递增系数", 1.15, "倍", Some(1.0), Some(3.0), "每过一阶段 / 一波的难度倍率"),
        p("reward", "clearBonus", "通关奖励分", 20.0, "分", Some(0.0), None, "完成一局 / 过关时的额外奖励"),
    ]
}

fn default_balance_notes() -> String {
    "兴趣卡数值卡：记录核心规则 / 计分 / 难度 / 奖励数值；保存前校验，并注入 Claude 协作提示词，保证卡片交互与数值一致。".to_string()
}

pub fn validate_balance(params: &[CardBalanceParam]) -> Vec<CardBalanceIssue> {
    let mut issues: Vec<CardBalanceIssue> = Vec::new();
    if params.is_empty() {
        issues.push(CardBalanceIssue {
            index: None,
            key: String::new(),
            label: String::new(),
            level: "error".into(),
            message: "数值卡还没有参数：至少添加 1 条（例如 通关目标分）。".into(),
            fix: "点「添加一行」新增一条数值参数后保存。".into(),
        });
        return issues;
    }
    if params.len() > MAX_PARAMS {
        issues.push(CardBalanceIssue {
            index: None,
            key: String::new(),
            label: String::new(),
            level: "error".into(),
            message: format!("数值参数太多（{} 条，上限 {} 条）。", params.len(), MAX_PARAMS),
            fix: "只保留与卡片交互直接相关的数值。".into(),
        });
    }
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (i, p) in params.iter().enumerate() {
        let key = p.key.trim();
        let label = p.label.trim();
        if key.is_empty() {
            issues.push(CardBalanceIssue {
                index: Some(i), key: String::new(), label: label.to_string(), level: "error".into(),
                message: format!("第 {} 行的 key 不能为空。", i + 1), fix: "填一个英文 key，例如 targetScore。".into(),
            });
        } else if let Some(prev) = seen.get(key) {
            issues.push(CardBalanceIssue {
                index: Some(i), key: key.to_string(), label: label.to_string(), level: "error".into(),
                message: format!("key「{}」与第 {} 行重复。", key, prev + 1), fix: "改一个不重复的 key。".into(),
            });
        } else {
            seen.insert(key.to_string(), i);
        }
        if label.is_empty() {
            issues.push(CardBalanceIssue {
                index: Some(i), key: key.to_string(), label: String::new(), level: "error".into(),
                message: format!("第 {} 行的名称不能为空。", i + 1), fix: "填中文名称，例如 通关目标分。".into(),
            });
        }
        if !p.value.is_finite() {
            issues.push(CardBalanceIssue {
                index: Some(i), key: key.to_string(), label: label.to_string(), level: "error".into(),
                message: format!("第 {} 行的数值不是有效数字。", i + 1), fix: "填一个数字。".into(),
            });
        }
        if let (Some(min), Some(max)) = (p.min, p.max) {
            if min > max {
                issues.push(CardBalanceIssue {
                    index: Some(i), key: key.to_string(), label: label.to_string(), level: "error".into(),
                    message: format!("「{}」最小值 {} 大于最大值 {}。", label, min, max), fix: "调换上下限或改正确。".into(),
                });
            }
        }
        if p.value.is_finite() {
            if let Some(min) = p.min {
                if p.value < min {
                    issues.push(CardBalanceIssue {
                        index: Some(i), key: key.to_string(), label: label.to_string(), level: "error".into(),
                        message: format!("「{}」数值 {} 小于下限 {}。", label, p.value, min), fix: "把数值调到上下限之间，或放宽下限。".into(),
                    });
                }
            }
            if let Some(max) = p.max {
                if p.value > max {
                    issues.push(CardBalanceIssue {
                        index: Some(i), key: key.to_string(), label: label.to_string(), level: "error".into(),
                        message: format!("「{}」数值 {} 大于上限 {}。", label, p.value, max), fix: "把数值调到上下限之间，或放宽上限。".into(),
                    });
                }
            }
        }
    }
    issues
}

fn normalize_balance_param(mut p: CardBalanceParam) -> CardBalanceParam {
    p.category = normalize_balance_category(&p.category);
    p.key = clip_chars(&p.key, 80);
    p.label = clip_chars(&p.label, 80);
    p.unit = clip_chars(&p.unit, 20);
    p.note = clip_chars(&p.note, 160);
    p
}

pub fn balance_read(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let path = project.join(BALANCE_REL);
    let (exists, file) = if path.is_file() {
        let raw = read_text(&path);
        let f: CardBalanceFile = serde_json::from_str(&raw).unwrap_or_default();
        (true, f)
    } else {
        (false, CardBalanceFile { template: true, notes: default_balance_notes(), params: default_balance_params(), updated_at: String::new() })
    };
    let issues = validate_balance(&file.params);
    let cats: Vec<Value> = BALANCE_CATEGORIES.iter().map(|(id, label)| json!({"id": id, "label": label})).collect();
    Ok(json!({
        "path": BALANCE_REL,
        "exists": exists,
        "template": file.template,
        "notes": if file.notes.trim().is_empty() { default_balance_notes() } else { file.notes },
        "params": file.params,
        "issues": issues,
        "valid": issues.iter().all(|i| i.level != "error"),
        "categories": cats,
        "updatedAt": file.updated_at,
    }))
}

/// 保存数值卡：先校验，有 error 时不写盘（返回 saved=false + issues）。
pub fn balance_save(project: &Path, notes: &str, params: Vec<CardBalanceParam>) -> Result<Value, String> {
    require_card_project(project)?;
    let notes = if notes.trim().is_empty() { default_balance_notes() } else { clip_chars(notes, MAX_NOTES_CHARS) };
    let params: Vec<CardBalanceParam> = params.into_iter().map(normalize_balance_param).collect();
    let issues = validate_balance(&params);
    let has_error = issues.iter().any(|i| i.level == "error");
    if has_error {
        let mut out = balance_read(project)?;
        out["saved"] = json!(false);
        out["issues"] = json!(issues);
        out["params"] = json!(params);
        out["notes"] = json!(notes);
        out["valid"] = json!(false);
        return Ok(out);
    }
    ensure_forge(project)?;
    let file = CardBalanceFile {
        template: false,
        notes: notes.clone(),
        params: params.clone(),
        updated_at: now_iso(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| format!("序列化数值卡失败：{}", e))?;
    fs::write(project.join(BALANCE_REL), text).map_err(|e| format!("保存数值卡失败：{}；请检查工程目录写权限。", e))?;
    let mut out = balance_read(project)?;
    out["saved"] = json!(true);
    Ok(out)
}

// ---------------------------------------------------------------------------
// 3) 美术资产库（素材库）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CardAssetItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub usage: String,
    #[serde(default)]
    pub ratio: String,
    #[serde(default)]
    pub transparent: bool,
    #[serde(default)]
    pub size_hint: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub checks: Vec<String>,
    #[serde(default)]
    pub issues: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CardAssetFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    style_id: String,
    #[serde(default)]
    items: Vec<CardAssetItem>,
}

pub fn asset_category_label(cat: &str) -> &'static str {
    match cat {
        "bg" => "背景",
        "character" => "角色 / 主视觉",
        "prop" => "道具 / 元素",
        "icon" => "图标",
        "title" => "标题字",
        "fx" => "特效",
        "cover" => "封面",
        _ => "其他",
    }
}

pub fn normalize_asset_category(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "bg" | "背景" | "背景图" => "bg",
        "character" | "角色" | "主视觉" | "人物" => "character",
        "prop" | "道具" | "元素" | "棋子" => "prop",
        "icon" | "图标" => "icon",
        "title" | "标题" | "标题字" | "字图" => "title",
        "fx" | "effect" | "特效" => "fx",
        "cover" | "封面" => "cover",
        _ => "other",
    }
    .to_string()
}

pub fn slug_id(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let s = out.trim_matches('-').to_string();
    if s.is_empty() {
        "asset".to_string()
    } else {
        clip_chars(&s, 40)
    }
}

fn unique_asset_id(items: &[CardAssetItem], base: &str) -> String {
    let base = if base.is_empty() { "asset" } else { base };
    if !items.iter().any(|i| i.id == base) {
        return base.to_string();
    }
    for n in 2..1000 {
        let cand = format!("{}-{}", base, n);
        if !items.iter().any(|i| i.id == cand) {
            return cand;
        }
    }
    format!("{}-{}", base, chrono::Local::now().timestamp_millis())
}

fn guess_asset_category(text: &str) -> &'static str {
    let t = text.to_ascii_lowercase();
    let has = |k: &str| t.contains(k);
    if has("封面") || has("cover") {
        "cover"
    } else if has("图标") || has("icon") || has("app-icon") {
        "icon"
    } else if has("标题") || has("title") || has("字图") {
        "title"
    } else if has("特效") || has("光效") || has("粒子") || has("fx") {
        "fx"
    } else if has("主视觉") || has("人物") || has("角色") || has("character") || has("hero") || has("精灵") {
        "character"
    } else if has("背景") || has("bg") || has("background") {
        "bg"
    } else if has("棋子") || has("道具") || has("饰物") || has("糖") || has("物品") || has("prop") {
        "prop"
    } else {
        "other"
    }
}

/// 解析 `DESIGN.md` 的「素材计划」markdown 表格 → 资产清单（确定性解析，不调用模型）。
pub fn parse_design_asset_table(markdown: &str) -> Vec<CardAssetItem> {
    let mut in_plan = false;
    let mut rows: Vec<Vec<String>> = Vec::new();
    for line in markdown.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("#") {
            let title = rest.trim_start_matches('#').trim();
            if in_plan && !rows.is_empty() {
                break;
            }
            in_plan = title.contains("素材计划") || title.contains("素材清单");
            continue;
        }
        if !in_plan {
            continue;
        }
        if !t.starts_with('|') {
            continue;
        }
        let cells: Vec<String> = t
            .trim_matches('|')
            .split('|')
            .map(|c| c.trim().to_string())
            .collect();
        if cells.len() < 2 {
            continue;
        }
        if cells.iter().all(|c| c.chars().all(|ch| ch == '-' || ch == ':' || ch.is_whitespace())) {
            continue;
        }
        if cells[0].to_ascii_lowercase().starts_with("id") && cells.iter().any(|c| c.contains("用途")) {
            continue;
        }
        rows.push(cells);
    }
    let now = now_iso();
    let mut items: Vec<CardAssetItem> = Vec::new();
    for cells in rows {
        let raw_id = cells[0].trim_matches('`').trim().trim_matches('*').trim().to_string();
        if raw_id.is_empty() {
            continue;
        }
        let joined = cells.join(" ");
        let usage = clip_chars(&cells[1], 240);
        let id = slug_id(&raw_id);
        if items.iter().any(|x| x.id == id) {
            continue;
        }
        let ratio = ["9:16", "16:9", "1:1", "3:4", "4:3", "2:3", "3:2"]
            .iter()
            .find(|r| joined.contains(**r))
            .map(|r| r.to_string())
            .unwrap_or_default();
        let transparent = if joined.contains("不透明") || joined.contains("白底不透明") {
            false
        } else {
            joined.contains("透明")
        };
        let size_hint = extract_size_hint(&joined);
        let meta = cells.get(5).cloned().unwrap_or_default();
        let name = extract_asset_name(&cells[1], &raw_id);
        items.push(CardAssetItem {
            id,
            name,
            category: guess_asset_category(&joined).to_string(),
            usage,
            ratio,
            transparent,
            size_hint,
            status: "planned".to_string(),
            file: String::new(),
            source: "plan".to_string(),
            confirmed: false,
            checks: Vec::new(),
            issues: Vec::new(),
            notes: if meta.is_empty() { String::new() } else { format!("DESIGN.md 原状态：{}", clip_chars(&meta, 80)) },
            created_at: now.clone(),
            updated_at: now.clone(),
        });
    }
    items
}

fn extract_size_hint(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut best: Option<String> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            // 数字段 + 分隔符（× x X *） + 数字段
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j - i >= 2 && j < bytes.len() && matches!(bytes[j], b'\xc3' | b'x' | b'X' | b'*' | b'\xd7') {
                let sep_len = if bytes[j] == b'\xc3' { 2 } else { 1 };
                let mut k = j + sep_len;
                let d2 = k;
                while k < bytes.len() && bytes[k].is_ascii_digit() {
                    k += 1;
                }
                if k > d2 && k - d2 >= 2 {
                    if let Ok(s) = std::str::from_utf8(&bytes[i..k]) {
                        best = Some(s.to_string());
                        break;
                    }
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    best.unwrap_or_default()
}

fn extract_asset_name(usage_cell: &str, fallback_id: &str) -> String {
    let cut = usage_cell
        .split(['（', '('])
        .next()
        .unwrap_or("")
        .trim();
    let name = if cut.is_empty() { fallback_id } else { cut };
    clip_chars(name, 40)
}

fn read_assets_dir(project: &Path) -> CardAssetFile {
    let path = project.join(ASSETS_REL);
    if !path.is_file() {
        return CardAssetFile::default();
    }
    serde_json::from_str::<CardAssetFile>(&read_text(&path)).unwrap_or_default()
}

fn write_assets_dir(project: &Path, file: &mut CardAssetFile) -> Result<(), String> {
    ensure_forge(project)?;
    file.version = 1;
    file.updated_at = now_iso();
    let text = serde_json::to_string_pretty(file).map_err(|e| format!("序列化素材库失败：{}", e))?;
    fs::write(project.join(ASSETS_REL), text).map_err(|e| format!("保存素材库失败：{}；请检查工程目录写权限。", e))
}

/// 把 PNG / RGBA 缩到最长边 ≤ max_side，保留透明通道，返回 data URL（供界面缩略图 / 截图预览）。
fn preview_data_url(path: &Path, max_side: u32) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let img = crate::game_anim_demo::decode_any(path).ok()?;
    if img.w == 0 || img.h == 0 {
        return None;
    }
    let long = img.w.max(img.h);
    let step = ((long + max_side - 1) / max_side).max(1);
    let nw = (img.w / step).max(1);
    let nh = (img.h / step).max(1);
    let mut px = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let sx = ((x * step + step / 2).min(img.w - 1)) as usize;
            let sy = ((y * step + step / 2).min(img.h - 1)) as usize;
            let i = (sy * img.w as usize + sx) * 4;
            let o = ((y * nw + x) * 4) as usize;
            px[o..o + 4].copy_from_slice(&img.px[i..i + 4]);
        }
    }
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, nw, nh);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().ok()?;
        w.write_image_data(&px).ok()?;
    }
    Some(format!("data:image/png;base64,{}", B64.encode(bytes)))
}

fn encode_rgba_png(w: u32, h: u32, px: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| format!("编码 PNG 失败：{}", e))?;
        writer.write_image_data(px).map_err(|e| format!("编码 PNG 失败：{}", e))?;
    }
    Ok(out)
}

fn asset_view(project: &Path, item: &CardAssetItem) -> Value {
    let abs = if item.file.trim().is_empty() { None } else { Some(project.join(&item.file)) };
    let exists = abs.as_ref().map(|p| p.is_file()).unwrap_or(false);
    let size_bytes = abs.as_ref().and_then(|p| fs::metadata(p).ok()).map(|m| m.len()).unwrap_or(0);
    let preview = if exists {
        abs.as_ref().and_then(|p| preview_data_url(p, PREVIEW_MAX_SIDE)).unwrap_or_default()
    } else {
        String::new()
    };
    let mut out = serde_json::to_value(item).unwrap_or(json!({}));
    if let Some(obj) = out.as_object_mut() {
        obj.insert("categoryLabel".into(), json!(asset_category_label(&item.category)));
        obj.insert("exists".into(), json!(exists));
        obj.insert("sizeBytes".into(), json!(size_bytes));
        obj.insert("previewDataUrl".into(), json!(preview));
    }
    out
}

pub const DESIGN_SRC_DIR_REL: &str = "design-src";
const MAX_DESIGN_ASSETS: usize = 16;
const MAX_DESIGN_ASSET_BYTES: u64 = 40 * 1024 * 1024;

/// 只读扫描工程 `design-src/` 里的美术图片（生成的主视觉 / 舞台底图 / 图标 / 卡片背景等），
/// 返回缩略 data URL 供「协作」页签输入上方的资产区展示（不写盘、不改文件、不删除任何东西）。
pub fn design_assets(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let dir = project.join(DESIGN_SRC_DIR_REL);
    let mut files: Vec<PathBuf> = Vec::new();
    if dir.is_dir() {
        if let Ok(rd) = fs::read_dir(&dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if !p.is_file() {
                    continue;
                }
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                    continue;
                }
                let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                if size == 0 || size > MAX_DESIGN_ASSET_BYTES {
                    continue;
                }
                files.push(p);
            }
        }
    }
    files.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    files.truncate(MAX_DESIGN_ASSETS);
    let items: Vec<Value> = files
        .iter()
        .map(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let size_bytes = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            let preview = preview_data_url(p, PREVIEW_MAX_SIDE).unwrap_or_default();
            json!({
                "name": name,
                "file": format!("{}/{}", DESIGN_SRC_DIR_REL, name),
                "sizeBytes": size_bytes,
                "previewDataUrl": preview,
            })
        })
        .collect();
    Ok(json!({
        "project": project.to_string_lossy(),
        "dir": DESIGN_SRC_DIR_REL,
        "exists": dir.is_dir(),
        "count": items.len(),
        "items": items,
    }))
}

pub fn assets_state(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let file = read_assets_dir(project);
    let items: Vec<Value> = file.items.iter().map(|it| asset_view(project, it)).collect();
    let generated = file.items.iter().filter(|i| !i.file.trim().is_empty()).count();
    let confirmed = file.items.iter().filter(|i| i.confirmed).count();
    Ok(json!({
        "project": project.to_string_lossy(),
        "path": ASSETS_REL,
        "dir": ASSETS_DIR_REL,
        "styleId": file.style_id,
        "updatedAt": file.updated_at,
        "exists": project.join(ASSETS_REL).is_file(),
        "items": items,
        "counts": { "total": file.items.len(), "generated": generated, "confirmed": confirmed },
    }))
}

/// 从 DESIGN.md 的「素材计划」表读取素材清单（与已有记录合并，保留已生成 / 已确认状态）。
pub fn assets_plan(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let p = project.join("DESIGN.md");
    if !p.is_file() {
        let state = assets_state(project)?;
        return Ok(json!({
            "planFound": false, "added": 0, "state": state,
            "message": "工程里没有 DESIGN.md：可以在下面手动添加素材，或先让 Claude 补齐 DESIGN.md 的「素材计划」表格。",
        }));
    }
    let raw = fs::read_to_string(&p).unwrap_or_default();
    let parsed = parse_design_asset_table(&raw);
    let state = if parsed.is_empty() {
        assets_state(project)?
    } else {
        let mut file = read_assets_dir(project);
        let mut added = 0usize;
        for it in parsed.iter() {
            if let Some(ex) = file.items.iter_mut().find(|x| x.id == it.id) {
                ex.name = it.name.clone();
                ex.category = it.category.clone();
                ex.usage = it.usage.clone();
                ex.ratio = it.ratio.clone();
                ex.transparent = it.transparent;
                ex.size_hint = it.size_hint.clone();
                if ex.status.is_empty() {
                    ex.status = "planned".to_string();
                }
                if ex.notes.trim().is_empty() && !it.notes.trim().is_empty() {
                    ex.notes = it.notes.clone();
                }
            } else if file.items.len() < MAX_ASSETS {
                file.items.push(it.clone());
                added += 1;
            }
        }
        write_assets_dir(project, &mut file)?;
        let state = assets_state(project)?;
        return Ok(json!({
            "planFound": true,
            "added": added,
            "parsed": parsed.len(),
            "message": format!("已从 DESIGN.md 的素材计划读取 {} 项（新增 {} 项）", parsed.len(), added),
            "state": state,
        }));
    };
    Ok(json!({
        "planFound": false,
        "added": 0,
        "state": state,
        "message": "DESIGN.md 里没有找到「素材计划」表格：可以在下面手动添加素材，或让 Claude 按 Generate 技能补全素材计划（ID / 用途 / 比例 / 是否透明）。",
    }))
}

pub fn assets_add(
    project: &Path,
    name: &str,
    usage: &str,
    ratio: &str,
    transparent: bool,
    category: &str,
) -> Result<Value, String> {
    require_card_project(project)?;
    let name = clip_chars(name, 40);
    if name.is_empty() {
        return Err("请填写素材名称（例如 糖果乐园背景 / 草莓糖棋子）。".to_string());
    }
    let mut file = read_assets_dir(project);
    if file.items.len() >= MAX_ASSETS {
        return Err(format!("素材数量超过上限（最多 {} 个）：请先移除不用的素材记录。", MAX_ASSETS));
    }
    let base = slug_id(&name);
    let id = unique_asset_id(&file.items, &base);
    let now = now_iso();
    file.items.push(CardAssetItem {
        id: id.clone(),
        name,
        category: normalize_asset_category(category),
        usage: clip_chars(usage, 240),
        ratio: clip_chars(ratio, 20),
        transparent,
        size_hint: String::new(),
        status: "planned".to_string(),
        file: String::new(),
        source: "manual".to_string(),
        confirmed: false,
        checks: Vec::new(),
        issues: Vec::new(),
        notes: String::new(),
        created_at: now.clone(),
        updated_at: now,
    });
    write_assets_dir(project, &mut file)?;
    Ok(json!({ "ok": true, "id": id, "state": assets_state(project)? }))
}

/// 只移除素材库记录，不删除任何已生成文件或用户文件。
pub fn assets_remove(project: &Path, id: &str) -> Result<Value, String> {
    require_card_project(project)?;
    let target = id.trim();
    let mut file = read_assets_dir(project);
    let before = file.items.len();
    file.items.retain(|i| i.id != target);
    if file.items.len() == before {
        return Err(format!("素材库里没有「{}」：请刷新素材库后重试。", target));
    }
    write_assets_dir(project, &mut file)?;
    Ok(json!({ "ok": true, "state": assets_state(project)? }))
}

pub fn assets_confirm(project: &Path, ids: Option<Vec<String>>, confirmed: bool) -> Result<Value, String> {
    require_card_project(project)?;
    let mut file = read_assets_dir(project);
    let wanted: Option<std::collections::HashSet<String>> = ids
        .map(|v| v.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect());
    let mut changed = 0usize;
    for it in file.items.iter_mut() {
        let hit = wanted.as_ref().map(|w| w.contains(&it.id)).unwrap_or(true);
        if !hit {
            continue;
        }
        let has_file = !it.file.trim().is_empty() && project.join(&it.file).is_file();
        if confirmed && !has_file {
            continue;
        }
        if it.confirmed != confirmed {
            it.confirmed = confirmed;
            it.status = if confirmed { "confirmed".into() } else if has_file { "generated".into() } else { "planned".into() };
            it.updated_at = now_iso();
            changed += 1;
        }
    }
    if changed > 0 {
        write_assets_dir(project, &mut file)?;
    }
    Ok(json!({ "ok": true, "changed": changed, "state": assets_state(project)? }))
}

fn asset_prompt(style_text: &str, item: &CardAssetItem) -> String {
    let ratio = if item.ratio.trim().is_empty() { "按用途合适的构图".to_string() } else { item.ratio.trim().to_string() };
    let size = if item.size_hint.trim().is_empty() { String::new() } else { format!("（{}）", item.size_hint.trim()) };
    let bg_req = if item.transparent {
        "透明底 / 抠图要求：背景必须是纯白或纯色的干净底（不要渐变、不要纹理、不要场景），主体完整居中、四周留出 ≥8% 安全边距，不要画边框 / 网格线 / 文字水印；生成后会自动抠成透明底 PNG。"
    } else {
        "背景要求：按用途画完整的不透明画面（不要留透明洞），不要多余的文字、水印或边框。"
    };
    let style = if style_text.trim().is_empty() {
        "（没有指定风格预设：遵循卡片工程 DESIGN.md 的视觉方向与配色，保持与整张卡一致。）".to_string()
    } else {
        format!(
            "【必须严格遵循的资产风格预设（硬性要求）】\n{}\n- 配色（色板 HEX）、造型、材质、笔触、光影必须与该风格预设完全一致；不得混入其它风格、不得自由发挥成其它画风；与素材用途冲突时以风格预设的视觉语言为准。",
            clip_chars(style_text, 2400)
        )
    };
    format!(
        "你是资深游戏 / 兴趣卡美术设计师，请为一张抖音兴趣卡生成 1 张界面素材图片。\n\
素材名称：{name}\n\
素材类型：{cat}\n\
用途：{usage}\n\
画面比例：{ratio}{size}\n\
{bg}\n\
美术风格：\n{style}\n\
只输出 1 张完整画面（不要拼贴多方案、不要网格分格、不要出现 UI 截图或手机边框）。",
        name = item.name,
        cat = asset_category_label(&item.category),
        usage = if item.usage.trim().is_empty() { "兴趣卡素材" } else { item.usage.trim() },
        ratio = ratio,
        size = size,
        bg = bg_req,
        style = style,
    )
}

fn alpha_stats(img: &crate::game_anim_demo::ImageRgba) -> (u64, u64) {
    let total = (img.w as u64 * img.h as u64).max(1);
    let mut transparent = 0u64;
    let mut i = 3usize;
    while i < img.px.len() {
        if img.px[i] < 250 {
            transparent += 1;
        }
        i += 4;
    }
    (transparent, total)
}

/// 解析素材生图的风格提示词：优先内置 / 自定义设计预设（preset_id），解析不到时用前端传来的画风志 Frame Atlas 等风格配方（style_prompt）。
fn style_text_for(custom_presets_dir: Option<&Path>, style_id: &str, style_prompt: Option<&str>) -> String {
    let pid = style_id.trim();
    if !pid.is_empty() {
        if let Ok(t) = crate::design_presets::preset_prompt_with(custom_presets_dir, pid, None) {
            if !t.trim().is_empty() {
                return t;
            }
        }
    }
    style_prompt.map(str::trim).unwrap_or("").to_string()
}

/// 按素材清单生图：豆包 / 本地网关（配置同小游戏美术资产）+ 风格预设 / 画风志风格配方 → 透明底抠图 → 质检记录。
/// 逐个生成并落盘，单个失败写入该素材 issues（不中断其它素材）；进度用 Channel<InterestEvent::Notice> 推送。
pub fn assets_generate(
    project: &Path,
    ids: Option<Vec<String>>,
    preset_id: Option<String>,
    style_prompt: Option<&str>,
    custom_presets_dir: Option<&Path>,
    doubao: Option<&crate::game_asset_library::DoubaoConfig>,
    channel: &Channel<crate::interest_card::InterestEvent>,
) -> Result<Value, String> {
    require_card_project(project)?;
    let emit = |m: String| {
        let _ = channel.send(crate::interest_card::InterestEvent::Notice { message: m });
    };
    let mut file = read_assets_dir(project);
    if file.items.is_empty() {
        return Err("素材库还是空的：请先点「规划素材清单」（从 DESIGN.md 素材计划读取）或手动添加素材，再生成。".to_string());
    }
    let Some(cfg) = doubao else {
        return Err("还没有配置图像生成（豆包 / 本地代理网关）：请打开「设置 → 图像生成（小游戏美术资产生图）」配置 API Key 后再生成素材。".to_string());
    };
    let wanted_preset = preset_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let style_id = wanted_preset.clone().unwrap_or_else(|| file.style_id.clone());
    if let Some(pid) = &wanted_preset {
        file.style_id = pid.clone();
    }
    let style_text = style_text_for(custom_presets_dir, &style_id, style_prompt);

    let wanted: Option<std::collections::HashSet<String>> = ids
        .map(|v| v.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .filter(|s: &std::collections::HashSet<String>| !s.is_empty());
    let targets: Vec<usize> = file
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| wanted.as_ref().map(|w| w.contains(&it.id)).unwrap_or(true))
        .map(|(i, _)| i)
        .collect();
    if targets.is_empty() {
        return Err("没有匹配的素材：请刷新素材库后重选要生成的素材。".to_string());
    }

    ensure_forge(project)?;
    let assets_dir = project.join(ASSETS_DIR_REL);
    fs::create_dir_all(&assets_dir)
        .map_err(|e| format!("创建素材目录失败（{}）：{}；请检查工程目录写权限。", assets_dir.display(), e))?;

    let mut generated = 0usize;
    let mut failed = 0usize;
    let total = targets.len();
    for (step, idx) in targets.iter().enumerate() {
        let (id, name, prompt) = {
            let it = &file.items[*idx];
            (it.id.clone(), it.name.clone(), asset_prompt(&style_text, it))
        };
        emit(format!("正在生成素材 {}/{}：{}…", step + 1, total, name));
        let result = crate::game_asset_library::doubao_generate_image(cfg, &prompt, None);
        let bytes = match result {
            Ok(b) => b,
            Err(e) => {
                let it = &mut file.items[*idx];
                it.issues = vec![format!("生图失败：{}", clip_chars(&e, 200))];
                it.updated_at = now_iso();
                failed += 1;
                let _ = write_assets_dir(project, &mut file);
                continue;
            }
        };
        let raw_rel = format!("{}/{}-raw.png", ASSETS_DIR_REL, id);
        let raw_abs = project.join(&raw_rel);
        if let Err(e) = fs::write(&raw_abs, &bytes) {
            let it = &mut file.items[*idx];
            it.issues = vec![format!("保存生成结果失败：{}", e)];
            failed += 1;
            let _ = write_assets_dir(project, &mut file);
            continue;
        }
        let img = match crate::game_anim_demo::decode_any(&raw_abs) {
            Ok(i) => i,
            Err(e) => {
                let it = &mut file.items[*idx];
                it.issues = vec![format!("生图返回的图片无法解析：{}", clip_chars(&e, 160))];
                failed += 1;
                let _ = write_assets_dir(project, &mut file);
                continue;
            }
        };
        let final_rel = format!("{}/{}.png", ASSETS_DIR_REL, id);
        let final_abs = project.join(&final_rel);
        let mut checks: Vec<String> = vec![format!("尺寸 {}×{}", img.w, img.h)];
        let mut issues: Vec<String> = Vec::new();
        if img.w < 128 || img.h < 128 {
            issues.push(format!("生成尺寸偏小（{}×{}，建议 ≥ 256）：可按需重新生成。", img.w, img.h));
        }
        let mut wrote = false;
        if file.items[*idx].transparent {
            match crate::game_cutout::cutout_to_transparent(&img) {
                Some((cut_bytes, removed)) => match fs::write(&final_abs, &cut_bytes) {
                    Ok(_) => {
                        let total_px = (img.w as f64 * img.h as f64).max(1.0);
                        let pct = ((removed as f64 / total_px) * 1000.0).round() / 10.0;
                        checks.push(format!("透明底 ✓（自动抠图去除 {}% 背景）", pct));
                        wrote = true;
                    }
                    Err(e) => issues.push(format!("写入透明底图片失败：{}", e)),
                },
                None => {
                    if let Ok(png_bytes) = encode_rgba_png(img.w, img.h, &img.px) {
                        if fs::write(&final_abs, png_bytes).is_ok() {
                            wrote = true;
                        }
                    }
                    checks.push("透明底：未自动抠图（背景不是纯色干净底，已保留原图）".to_string());
                }
            }
        } else if let Ok(png_bytes) = encode_rgba_png(img.w, img.h, &img.px) {
            match fs::write(&final_abs, png_bytes) {
                Ok(_) => {
                    let (transparent_px, total_px) = alpha_stats(&img);
                    checks.push(if transparent_px * 10 > total_px {
                        "背景含透明区域".to_string()
                    } else {
                        "不透明背景".to_string()
                    });
                    wrote = true;
                }
                Err(e) => issues.push(format!("写入图片失败：{}", e)),
            }
        }
        let it = &mut file.items[*idx];
        it.updated_at = now_iso();
        it.checks = checks;
        it.issues = issues.clone();
        if wrote {
            it.file = final_rel;
            it.status = "generated".to_string();
            it.confirmed = false;
            generated += 1;
        } else {
            failed += 1;
        }
        // 每张生成完立即落盘，避免中途失败丢失已完成素材
        write_assets_dir(project, &mut file)?;
    }
    let state = assets_state(project)?;
    emit(format!("素材生成完成：成功 {} 项，失败 {} 项", generated, failed));
    Ok(json!({
        "ok": failed == 0,
        "generated": generated,
        "failed": failed,
        "message": if failed == 0 {
            format!("已生成 {} 项素材；预览确认后点「确认」，再让 Claude 写进卡片并 transfer-file 上传", generated)
        } else {
            format!("生成完成：成功 {} 项，失败 {} 项；失败项原因见素材卡片上的提示", generated, failed)
        },
        "state": state,
    }))
}

// ---------------------------------------------------------------------------
// 4) 质检 / 验收
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ChecklistItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    checked: bool,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct QcFile {
    #[serde(default)]
    last_verify: Value,
    #[serde(default)]
    last_shot: Value,
    #[serde(default)]
    checklist: Vec<ChecklistItem>,
    #[serde(default)]
    updated_at: String,
}

pub fn default_checklist() -> Vec<ChecklistItem> {
    let it = |id: &str, label: &str| ChecklistItem { id: id.to_string(), label: label.to_string(), checked: false, note: String::new() };
    vec![
        it("verify", "interest-card-cli verify 通过（静态 / 完整校验）"),
        it("shot", "看过卡面截图（browser shot）：无遮挡 / 溢出 / 错位"),
        it("assets", "素材已用 transfer-file 上传，并用 https 地址引用"),
        it("interactive", "核心交互可完成一局：点按有反馈、可重开 / 结算"),
        it("text", "文字完整可见可读，按钮可点"),
        it("copy", "文案 / 标题 / 图标 / 封面合规（无极限词 / 感叹号 / 联系方式 / emoji；封面在安全区 y=240~1680 内）"),
        it("perf", "已按 optimize 复核打开 / 首屏速度；Canvas / Three 游戏卡另按 game-perf 自检帧率与内存"),
        it("gamefeel", "游戏感：一键核心动作 + 即时反馈（视觉 / 音效 / 轻震）+ 进度台阶（数字 + 现实参照）"),
        it("style", "画风一致：角色 / 场景 / HUD / 图标按所选画风生图落地（色板锁定、有笔触质感），无贴片假人 / emoji / 默认卡片 UI"),
        it("cardplay", "卡面即玩法：全屏沉浸式（9:16 打满），打开第一屏即可操作，无「点击打开 / 开始游戏」引导海报"),
        it("preview", "已用真机预览或分享确认（可选）"),
    ]
}

fn read_qc(project: &Path) -> QcFile {
    let path = project.join(QC_REL);
    let mut qc: QcFile = if path.is_file() {
        serde_json::from_str(&read_text(&path)).unwrap_or_default()
    } else {
        QcFile::default()
    };
    if qc.checklist.is_empty() {
        qc.checklist = default_checklist();
    }
    qc
}

fn write_qc(project: &Path, qc: &mut QcFile) -> Result<(), String> {
    ensure_forge(project)?;
    qc.updated_at = now_iso();
    let text = serde_json::to_string_pretty(qc).map_err(|e| format!("序列化质检记录失败：{}", e))?;
    fs::write(project.join(QC_REL), text).map_err(|e| format!("保存质检记录失败：{}；请检查工程目录写权限。", e))
}

fn qc_view(project: &Path, qc: &QcFile) -> Value {
    let mut shot = qc.last_shot.clone();
    if let Some(obj) = shot.as_object_mut() {
        let files: Vec<String> = qc
            .last_shot
            .get("files")
            .and_then(|f| f.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let preview = files
            .first()
            .map(|p| {
                let abs = if Path::new(p).is_absolute() { PathBuf::from(p) } else { project.join(p) };
                preview_data_url(&abs, SHOT_PREVIEW_MAX_SIDE).unwrap_or_default()
            })
            .unwrap_or_default();
        obj.insert("previewDataUrl".into(), json!(preview));
    }
    let total = qc.checklist.len();
    let checked = qc.checklist.iter().filter(|i| i.checked).count();
    json!({
        "path": QC_REL,
        "lastVerify": if qc.last_verify.is_null() { json!(null) } else { qc.last_verify.clone() },
        "lastShot": if shot.is_null() { json!(null) } else { shot },
        "checklist": qc.checklist,
        "counts": { "total": total, "checked": checked, "unchecked": total.saturating_sub(checked) },
        "updatedAt": qc.updated_at,
    })
}

pub fn qc_state(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let qc = read_qc(project);
    Ok(qc_view(project, &qc))
}

fn run_cmd_timeout(mut cmd: Command, cwd: &Path, timeout: Duration) -> Result<(i32, String, String), String> {
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动命令：{}", e))?;
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = out_pipe {
            let _ = r.read_to_string(&mut s);
        }
        s
    });
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = err_pipe {
            let _ = r.read_to_string(&mut s);
        }
        s
    });
    let started = Instant::now();
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() > timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(_) => break,
        }
    }
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if timed_out {
        return Err(format!("命令超过 {} 秒未结束，已中止", timeout.as_secs()));
    }
    let code = child.try_wait().ok().flatten().and_then(|s| s.code()).unwrap_or(-1);
    Ok((code, stdout, stderr))
}

/// 解析 verify 的 JSON 输出（兼容几种常见字段），返回 (ok, summary, issues)。
fn summarize_verify(v: Option<&Value>, exit_ok: bool, raw: &str) -> (bool, String, Vec<String>) {
    let Some(v) = v else {
        let ok = exit_ok;
        let summary = if ok { "verify 已执行完成".to_string() } else { format!("verify 失败：{}", clip_chars(raw, 160)) };
        return (ok, summary, Vec::new());
    };
    let ok = exit_ok && v.get("ok").and_then(|b| b.as_bool()).unwrap_or(true);
    let mut issues: Vec<String> = Vec::new();
    let mut push_from = |arr: Option<&Vec<Value>>| {
        if let Some(a) = arr {
            for it in a.iter().take(20) {
                let s = if let Some(s) = it.as_str() {
                    s.to_string()
                } else if let Some(o) = it.as_object() {
                    let msg = ["message", "title", "detail", "reason", "text"]
                        .iter()
                        .find_map(|k| o.get(*k).and_then(|x| x.as_str()))
                        .unwrap_or("");
                    if msg.is_empty() {
                        serde_json::to_string(it).unwrap_or_default()
                    } else {
                        msg.to_string()
                    }
                } else {
                    it.to_string()
                };
                if !s.trim().is_empty() {
                    issues.push(clip_chars(&s.replace('\n', " "), 200));
                }
            }
        }
    };
    let data = v.get("data");
    push_from(v.get("issues").and_then(|x| x.as_array()));
    push_from(v.get("errors").and_then(|x| x.as_array()));
    if let Some(d) = data {
        push_from(d.get("issues").and_then(|x| x.as_array()));
        push_from(d.get("errors").and_then(|x| x.as_array()));
        push_from(d.get("failures").and_then(|x| x.as_array()));
        if issues.is_empty() {
            if let Some(checks) = d.get("checks").and_then(|x| x.as_array()) {
                for c in checks.iter() {
                    let ok_c = c.get("ok").and_then(|b| b.as_bool()).unwrap_or(true);
                    if !ok_c {
                        let label = c.get("label").and_then(|x| x.as_str()).unwrap_or("检查项");
                        let detail = c.get("detail").and_then(|x| x.as_str()).unwrap_or("");
                        issues.push(clip_chars(&format!("{}：{}", label, detail), 200));
                    }
                }
            }
        }
    }
    let summary = ["summary", "message"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .or_else(|| data.and_then(|d| d.get("summary").and_then(|x| x.as_str())))
        .or_else(|| v.get("error").and_then(|e| e.get("message")).and_then(|x| x.as_str()))
        .map(|s| clip_chars(s, 200))
        .unwrap_or_else(|| if ok {
            if issues.is_empty() { "verify 通过".to_string() } else { format!("verify 通过（{} 条提示）", issues.len()) }
        } else {
            "verify 未通过".to_string()
        });
    (ok, summary, issues)
}

/// 运行 `interest-card-cli verify --json`（在卡片工程目录），记录结果并自动勾选 / 取消验收清单的「verify」项。
pub fn qc_verify(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let Some(cli) = crate::interest_card::find_cli() else {
        return Err(NO_CLI_MSG.to_string());
    };
    let mut cmd = Command::new(&cli);
    cmd.args(["verify", "--json"]);
    let (code, out, err) = run_cmd_timeout(cmd, project, Duration::from_secs(300))
        .map_err(|e| format!("运行 interest-card-cli verify 失败：{}；请在工程目录的终端执行 `interest-card-cli verify --json` 查看原因。", e))?;
    let combined = if out.trim().is_empty() { err } else if err.trim().is_empty() { out } else { format!("{}\n{}", out, err) };
    let v = crate::interest_card::pick_cli_json(&combined);
    let exit_ok = code == 0;
    let (ok, summary, issues) = summarize_verify(v.as_ref(), exit_ok, &combined);
    let at = now_iso();
    let mut qc = read_qc(project);
    qc.last_verify = json!({
        "at": at,
        "ok": ok,
        "exitCode": code,
        "summary": summary,
        "issues": issues,
        "raw": tail_chars(&combined, 4000),
    });
    if let Some(item) = qc.checklist.iter_mut().find(|i| i.id == "verify") {
        item.checked = ok;
    }
    write_qc(project, &mut qc)?;
    Ok(json!({ "ok": ok, "summary": summary, "issues": issues, "state": qc_view(project, &qc) }))
}

fn consider_shot_path(p: &str, project: &Path, out: &mut Vec<String>) {
    let p = p.trim();
    if p.is_empty() {
        return;
    }
    let low = p.to_ascii_lowercase();
    let is_img = low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg") || low.ends_with(".webp");
    if !is_img {
        return;
    }
    let abs = if Path::new(p).is_absolute() { PathBuf::from(p) } else { project.join(p) };
    if abs.is_file() {
        let s = abs.to_string_lossy().to_string();
        if !out.contains(&s) {
            out.push(s);
        }
    }
}

fn walk_shot(v: &Value, project: &Path, out: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                if matches!(k.as_str(), "path" | "file" | "screenshot" | "shot" | "image") {
                    if let Some(s) = child.as_str() {
                        consider_shot_path(s, project, out);
                    }
                }
                walk_shot(child, project, out);
            }
        }
        Value::Array(arr) => {
            for c in arr {
                walk_shot(c, project, out);
            }
        }
        _ => {}
    }
}

fn collect_shot_files(v: &Value, project: &Path, out: &mut Vec<String>) {
    walk_shot(v, project, out);
    // 兜底：从原始文本里找 .png 路径（有些回执只打印一行）
    if out.is_empty() {
        for tok in v.to_string().split_whitespace() {
            let cleaned = tok.trim_matches(|c| {
                c == '"' || c == ',' || c == '{' || c == '}' || c == '[' || c == ']'
            });
            if cleaned.to_ascii_lowercase().ends_with(".png") {
                consider_shot_path(cleaned, project, out);
            }
        }
    }
}

/// 运行 `interest-card-cli browser open --shot card --json`：打开沙箱预览并截整张兴趣卡（375×812），
/// 截图文件下载到工程 `.dycard/artifacts/browser/<session>/`；记录最近一次截图并返回缩略预览。
pub fn qc_shot(project: &Path) -> Result<Value, String> {
    require_card_project(project)?;
    let Some(cli) = crate::interest_card::find_cli() else {
        return Err(NO_CLI_MSG.to_string());
    };
    let mut cmd = Command::new(&cli);
    cmd.args(["browser", "open", "--shot", "card", "--json"]);
    let (code, out, err) = run_cmd_timeout(cmd, project, Duration::from_secs(240))
        .map_err(|e| format!("运行 interest-card-cli browser 截图失败：{}；请在工程目录的终端执行 `interest-card-cli browser open --shot card --json` 查看原因。", e))?;
    let combined = if out.trim().is_empty() { err } else if err.trim().is_empty() { out } else { format!("{}\n{}", out, err) };
    let v = crate::interest_card::pick_cli_json(&combined);
    let exit_ok = code == 0;
    let receipt_ok = v
        .as_ref()
        .and_then(|x| x.get("ok").and_then(|b| b.as_bool()))
        .unwrap_or(exit_ok);
    let ok = exit_ok && receipt_ok;
    let mut files: Vec<String> = Vec::new();
    if let Some(val) = &v {
        collect_shot_files(val, project, &mut files);
    }
    let at = now_iso();
    let err_msg = if !ok {
        v.as_ref()
            .and_then(|x| x.pointer("/error/message").and_then(|m| m.as_str()))
            .map(|s| clip_chars(s, 200))
            .unwrap_or_else(|| clip_chars(&combined, 200))
    } else {
        String::new()
    };
    let mut qc = read_qc(project);
    qc.last_shot = json!({
        "at": at,
        "ok": ok && !files.is_empty(),
        "files": files,
        "note": if ok && files.is_empty() { "截图命令已完成，但没有找到下载的截图文件（可能沙箱还没就绪或回执里没有 path）" } else { "" },
        "error": err_msg,
        "raw": tail_chars(&combined, 2000),
    });
    write_qc(project, &mut qc)?;
    Ok(json!({
        "ok": ok && !files.is_empty(),
        "files": files,
        "message": if ok && !files.is_empty() { "已截取卡面截图".to_string() } else if err_msg.is_empty() { "截图没有产出文件".to_string() } else { err_msg },
        "state": qc_view(project, &qc),
    }))
}

/// 保存验收清单勾选（不删除默认项定义；最多 30 项）。
pub fn qc_save_checklist(project: &Path, items: Vec<Value>) -> Result<Value, String> {
    require_card_project(project)?;
    let mut out: Vec<ChecklistItem> = Vec::new();
    for it in items.into_iter().take(MAX_CHECKLIST) {
        let label = clip_chars(&it.get("label").and_then(|x| x.as_str()).unwrap_or(""), 120);
        if label.is_empty() {
            continue;
        }
        let id_raw = it.get("id").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let id = if id_raw.is_empty() { slug_id(&label) } else { clip_chars(&id_raw, 60) };
        out.push(ChecklistItem {
            id,
            label,
            checked: it.get("checked").and_then(|x| x.as_bool()).unwrap_or(false),
            note: clip_chars(&it.get("note").and_then(|x| x.as_str()).unwrap_or(""), 200),
        });
    }
    if out.is_empty() {
        return Err("验收清单不能为空：至少保留 1 项。".to_string());
    }
    let mut qc = read_qc(project);
    qc.checklist = out;
    write_qc(project, &mut qc)?;
    Ok(json!({ "ok": true, "state": qc_view(project, &qc) }))
}

// ---------------------------------------------------------------------------
// 5) 注入 Claude 提示词
// ---------------------------------------------------------------------------

/// 把玩法设计卡 / 数值卡 / 素材库 / 未完成验收项拼成提示词块（没有内容时返回空串）。
pub fn prompt_block(project: &Path) -> String {
    if !project.join(".dycard/project.json").is_file() {
        return String::new();
    }
    let mut parts: Vec<String> = Vec::new();
    let design = read_text(&project.join(DESIGN_REL));
    if !design.trim().is_empty() {
        parts.push(format!(
            "【玩法设计卡（来自「玩法设计卡」页签，修改卡片前先对齐）】\n{}",
            clip_chars(&design, 2800)
        ));
    }
    let bal_path = project.join(BALANCE_REL);
    if bal_path.is_file() {
        if let Ok(f) = serde_json::from_str::<CardBalanceFile>(&read_text(&bal_path)) {
            if !f.params.is_empty() {
                let mut lines = String::new();
                if !f.notes.trim().is_empty() {
                    lines.push_str(&format!("说明：{}\n", clip_chars(&f.notes, 400)));
                }
                for p in f.params.iter().take(40) {
                    let range = match (p.min, p.max) {
                        (Some(a), Some(b)) => format!(" [范围 {a}~{b}]"),
                        (Some(a), None) => format!(" [≥{a}]"),
                        (None, Some(b)) => format!(" [≤{b}]"),
                        _ => String::new(),
                    };
                    lines.push_str(&format!(
                        "- [{}] {}（{}） = {} {}{}{}\n",
                        normalize_balance_category(&p.category),
                        p.label.trim(),
                        p.key.trim(),
                        p.value,
                        p.unit.trim(),
                        range,
                        if p.note.trim().is_empty() { String::new() } else { format!(" — {}", p.note.trim()) }
                    ));
                }
                parts.push(format!("【数值卡（已校验的数值设定，代码与文案必须一致）】\n{}", clip_chars(&lines, 1600)));
            }
        }
    }
    let assets = read_assets_dir(project);
    if !assets.items.is_empty() {
        let mut lines = String::new();
        for it in assets.items.iter().take(40) {
            let state = if it.confirmed {
                "已确认"
            } else if !it.file.trim().is_empty() {
                "已生成·待确认"
            } else {
                "待生成"
            };
            lines.push_str(&format!(
                "- [{}] {}（{} · {}）{} 用途：{}{}\n",
                state,
                it.name,
                asset_category_label(&it.category),
                if it.ratio.trim().is_empty() { "比例未定" } else { it.ratio.trim() },
                if it.file.trim().is_empty() { String::new() } else { format!(" 文件：{}", it.file) },
                clip_chars(it.usage.trim(), 80),
                if it.transparent { " · 需要透明底" } else { "" }
            ));
        }
        parts.push(format!(
            "【卡片美术素材库（Forge「美术资产」页签）】\n{}\
写进卡片 / 代码前：工程内的素材文件（`.forge/interest-card-assets/…`）要先 `interest-card-cli transfer-file <文件> --json` 转存拿 https 地址再用；已确认素材必须用上，待生成素材不要假装已有。",
            clip_chars(&lines, 1800)
        ));
    }
    let qc = read_qc(project);
    let unchecked: Vec<&ChecklistItem> = qc.checklist.iter().filter(|i| !i.checked).collect();
    if !unchecked.is_empty() && project.join(QC_REL).is_file() {
        let lines: Vec<String> = unchecked.iter().take(10).map(|i| format!("- [ ] {}", i.label)).collect();
        parts.push(format!(
            "【验收清单未通过项（质检 / 验收页签；改完后提醒用户重新跑 verify / 截图确认）】\n{}",
            lines.join("\n")
        ));
    }
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_text_prefers_builtin_preset_then_falls_back_to_style_prompt() {
        // 内置设计预设 / 游戏美术风格预设：以后端解析为准
        let preset = style_text_for(None, "cuphead-rubberhose", Some("不应覆盖内置预设"));
        assert!(preset.contains("风格配方") || preset.contains("橡皮管"), "{}", preset);
        assert!(!preset.contains("不应覆盖内置预设"), "{}", preset);
        // 画风志 Frame Atlas（不在设计预设里）：回退前端传来的风格配方
        let atlas = "【画风志 Frame Atlas：现代艺术水粉插画风】\n通用风格词：现代欧洲独立艺术插画";
        let got = style_text_for(None, "atlas:101", Some(atlas));
        assert_eq!(got, atlas);
        // 未选风格 / 预设未知且无配方 → 空（按 DESIGN.md 视觉方向）
        assert_eq!(style_text_for(None, "", None), "");
        assert_eq!(style_text_for(None, "atlas:999", Some("   ")), "");
        assert_eq!(style_text_for(None, "nope-unknown", None), "");
    }

    fn temp_card(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-ic-studio-{}-{}", name, uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".dycard")).unwrap();
        fs::write(dir.join(".dycard/project.json"), r#"{"projectName":"测试卡"}"#).unwrap();
        dir
    }

    #[test]
    fn design_save_read_and_from_design_md() {
        let dir = temp_card("design");
        let d = design_read(&dir).unwrap();
        assert_eq!(d["exists"], false);
        assert!(d["template"].as_str().unwrap().contains("核心玩法与交互"));
        // 空内容拒绝
        assert!(design_save(&dir, "   ").is_err());
        let saved = design_save(&dir, "# 我的玩法设计卡\n\n## 核心玩法与交互\n点糖果得分").unwrap();
        assert_eq!(saved["exists"], true);
        assert!(saved["markdown"].as_str().unwrap().contains("点糖果得分"));
        // .forge/ 自动加入 .gitignore（避免 push 到沙箱）
        let gi = fs::read_to_string(dir.join(".gitignore")).unwrap_or_default();
        assert!(gi.contains(".forge/"), "gitignore: {}", gi);

        fs::write(
            dir.join("DESIGN.md"),
            "# 卡 · DESIGN.md\n\n任务与核心交互：在卡里玩一局三消。\n\n## 视觉方向\n深夜糖果乐园，深青果冻底板。\n\n## 素材计划\n| ID | 用途 |\n| --- | --- |\n| bg-x | 背景 |\n",
        )
        .unwrap();
        let from = design_from_design_md(&dir).unwrap();
        let md = from["markdown"].as_str().unwrap();
        assert!(md.contains("在卡里玩一局三消"));
        assert!(md.contains("深夜糖果乐园"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn balance_validation_and_save() {
        let dir = temp_card("balance");
        let st = balance_read(&dir).unwrap();
        assert_eq!(st["exists"], false);
        assert_eq!(st["template"], true);
        assert!(st["params"].as_array().unwrap().len() >= 4);
        assert_eq!(st["valid"], true);

        // 校验：空 key / 重复 key / 上下限倒置 / 越界 / 空名称
        let bad = vec![
            CardBalanceParam { key: "".into(), label: "目标分".into(), value: 10.0, ..Default::default() },
            CardBalanceParam { key: "dup".into(), label: "A".into(), value: 5.0, ..Default::default() },
            CardBalanceParam { key: "dup".into(), label: "B".into(), value: 5.0, ..Default::default() },
            CardBalanceParam { key: "range".into(), label: "".into(), value: 9.0, min: Some(10.0), max: Some(1.0), ..Default::default() },
            CardBalanceParam { key: "hi".into(), label: "上限测试".into(), value: 99.0, max: Some(10.0), ..Default::default() },
        ];
        let issues = validate_balance(&bad);
        let msgs: Vec<String> = issues.iter().map(|i| i.message.clone()).collect();
        assert!(msgs.iter().any(|m| m.contains("key 不能为空")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.contains("重复")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.contains("名称不能为空")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.contains("大于最大值")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.contains("大于上限")), "{:?}", msgs);
        assert!(issues.iter().all(|i| i.level == "error"));

        // 有 error 时保存不写盘
        let res = balance_save(&dir, "notes", bad.clone()).unwrap();
        assert_eq!(res["saved"], false);
        assert!(!dir.join(BALANCE_REL).exists());

        // 合法保存
        let ok_params = vec![
            CardBalanceParam { category: "核心规则".into(), key: "targetScore".into(), label: "通关目标分".into(), value: 120.0, unit: "分".into(), min: Some(1.0), ..Default::default() },
            CardBalanceParam { category: "score".into(), key: "comboBonus".into(), label: "连击系数".into(), value: 1.5, unit: "倍".into(), max: Some(5.0), ..Default::default() },
        ];
        let saved = balance_save(&dir, "数值说明", ok_params).unwrap();
        assert_eq!(saved["saved"], true);
        assert_eq!(saved["template"], false);
        assert_eq!(saved["params"][0]["category"], "core");
        assert_eq!(saved["params"][0]["value"], 120.0);
        let reread = balance_read(&dir).unwrap();
        assert_eq!(reread["exists"], true);
        assert_eq!(reread["notes"], "数值说明");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_design_asset_table_reads_rows() {
        let md = "# 卡\n\n## 素材计划\n\n| ID | 用途/消费页面 | 来源/生产方式 | 显示尺寸/相对比例 | 透明/朝向/锚点 | 状态 | 资源映射位置 |\n| --- | --- | --- | --- | --- | --- | --- |\n| bg-candy-land | Feed 卡 9:16 背景（CardBackgroundUrl） | 平台媒体生成 | 9:16 1440×2560 | 不透明 / 正向 / 中央 | ready | feed/feed-card.json |\n| candy-strawberry | 卡面与落地页棋盘棋子（草莓红心，类型 0） | 平台媒体生成 1:1 768×768 白底 | 棋子格 1:1 | 白底不透明 / 正向 / 居中 | ready | x |\n| hero-cutout | 主视觉人物立绘 | 本地生图 | 1:1 | 透明底 / 居中 | planned | x |\n| app-icon | 应用图标（基础信息 appIcon） | 平台媒体生成 1:1 方形 1024×1024 | 200×200 理解 | 深青底不透明 | ready | 基础信息 |\n\n## 下一节\n| 无关 | 表 |\n";
        let items = parse_design_asset_table(md);
        assert_eq!(items.len(), 4, "{:?}", items.iter().map(|i| i.id.clone()).collect::<Vec<_>>());
        let bg = items.iter().find(|i| i.id == "bg-candy-land").unwrap();
        assert_eq!(bg.category, "bg");
        assert_eq!(bg.ratio, "9:16");
        assert_eq!(bg.transparent, false);
        assert_eq!(bg.size_hint, "1440×2560");
        assert_eq!(bg.status, "planned");
        assert!(bg.usage.contains("Feed 卡 9:16 背景"));
        let candy = items.iter().find(|i| i.id == "candy-strawberry").unwrap();
        assert_eq!(candy.category, "prop");
        assert_eq!(candy.ratio, "1:1");
        assert_eq!(candy.transparent, false);
        let hero = items.iter().find(|i| i.id == "hero-cutout").unwrap();
        assert_eq!(hero.transparent, true);
        assert_eq!(hero.category, "character");
        let icon = items.iter().find(|i| i.id == "app-icon").unwrap();
        assert_eq!(icon.category, "icon");
        // 没找到素材计划表 → 空
        assert!(parse_design_asset_table("# 卡\n\n## 其他\n内容").is_empty());
    }

    #[test]
    fn assets_add_confirm_remove_and_state() {
        let dir = temp_card("assets");
        fs::write(
            dir.join("DESIGN.md"),
            "# 卡\n\n## 素材计划\n| ID | 用途 | 来源 | 尺寸 | 透明 | 状态 | 映射 |\n| --- | --- | --- | --- | --- | --- | --- |\n| bg-x | 背景 | x | 9:16 | 不透明 | ready | a |\n",
        )
        .unwrap();
        let plan = assets_plan(&dir).unwrap();
        assert_eq!(plan["planFound"], true);
        assert_eq!(plan["added"], 1);
        assert_eq!(plan["state"]["items"][0]["id"], "bg-x");
        // 再次规划不重复新增
        let plan2 = assets_plan(&dir).unwrap();
        assert_eq!(plan2["added"], 0);
        // 手动添加
        let add = assets_add(&dir, "雪夜小屋", "主视觉背景", "16:9", true, "角色").unwrap();
        let id = add["id"].as_str().unwrap().to_string();
        assert_eq!(add["state"]["counts"]["total"], 2);
        assert_eq!(add["state"]["items"][1]["category"], "character");
        assert_eq!(add["state"]["items"][1]["transparent"], true);
        // 未生成不能确认
        let conf = assets_confirm(&dir, None, true).unwrap();
        assert_eq!(conf["state"]["counts"]["confirmed"], 0);
        // 生成模拟文件后可确认
        fs::create_dir_all(dir.join(ASSETS_DIR_REL)).unwrap();
        let rel = format!("{}/{}.png", ASSETS_DIR_REL, id);
        fs::write(dir.join(&rel), b"not-a-real-png").unwrap();
        let mut file = read_assets_dir(&dir);
        let it = file.items.iter_mut().find(|i| i.id == id).unwrap();
        it.file = rel;
        it.status = "generated".into();
        write_assets_dir(&dir, &mut file).unwrap();
        let conf = assets_confirm(&dir, None, true).unwrap();
        assert_eq!(conf["state"]["counts"]["confirmed"], 1);
        // 只移除记录，文件保留
        let rm = assets_remove(&dir, &id).unwrap();
        assert_eq!(rm["state"]["counts"]["total"], 1);
        assert!(dir.join(format!("{}/{}.png", ASSETS_DIR_REL, id)).is_file());
        assert!(assets_remove(&dir, "nope").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn qc_checklist_and_prompt_block() {
        let dir = temp_card("qc");
        let st = qc_state(&dir).unwrap();
        assert_eq!(st["counts"]["total"], default_checklist().len());
        assert_eq!(st["counts"]["checked"], 0);
        // 保存勾选
        let mut items = default_checklist().into_iter().map(|i| json!({"id": i.id, "label": i.label, "checked": i.id == "shot"})).collect::<Vec<_>>();
        items.push(json!({"label": "额外确认", "checked": true}));
        let saved = qc_save_checklist(&dir, items).unwrap();
        assert_eq!(saved["state"]["counts"]["checked"], 2);
        assert!(qc_save_checklist(&dir, vec![]).is_err());

        // 提示词块：设计卡 + 数值卡 + 未勾选项
        design_save(&dir, "# 设计卡\n## 核心玩法与交互\n点格子得分").unwrap();
        balance_save(&dir, "说明", default_balance_params()).unwrap();
        let block = prompt_block(&dir);
        assert!(block.contains("【玩法设计卡"), "{}", block);
        assert!(block.contains("点格子得分"));
        assert!(block.contains("【数值卡"), "{}", block);
        assert!(block.contains("targetScore"));
        assert!(block.contains("【验收清单未通过项"), "{}", block);
        // 空白工程无块
        let empty = temp_card("qc-empty");
        assert!(prompt_block(&empty).is_empty());
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn design_assets_scans_design_src_images_and_asset_prompt_is_strict() {
        let dir = temp_card("design-assets");
        assert_eq!(design_assets(&dir).unwrap()["count"], 0, "没有 design-src 时返回空列表");
        fs::create_dir_all(dir.join("design-src")).unwrap();
        let png_bytes = encode_rgba_png(2, 2, &[255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255]).unwrap();
        fs::write(dir.join("design-src/hero-16x9.png"), &png_bytes).unwrap();
        fs::write(dir.join("design-src/notes.txt"), "ignore me").unwrap();
        let res = design_assets(&dir).unwrap();
        assert_eq!(res["count"], 1, "{}", res);
        let item = &res["items"][0];
        assert_eq!(item["name"], "hero-16x9.png");
        assert_eq!(item["file"], "design-src/hero-16x9.png");
        assert!(item["previewDataUrl"].as_str().unwrap_or("").starts_with("data:image/png;base64,"), "应返回缩略图 data URL");
        // 非兴趣卡工程应拒绝
        let other = std::env::temp_dir().join(format!("forge-ic-not-card-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&other).unwrap();
        assert!(design_assets(&other).is_err());

        // 资产提示词：风格预设必须是硬性要求（严格按资产风格生成）
        let mut it = CardAssetItem::default();
        it.name = "草原舞台".into();
        it.category = "bg".into();
        let p = asset_prompt("【风格配方｜卡通渲染】\n中文配方：赛璐璐二阶硬边 + 印象派水彩", &it);
        assert!(p.contains("必须严格遵循的资产风格预设"), "{}", p);
        assert!(p.contains("赛璐璐二阶硬边"), "{}", p);
        assert!(p.contains("不得混入其它风格"), "{}", p);
        let plain = asset_prompt("", &it);
        assert!(plain.contains("没有指定风格预设"), "{}", plain);

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&other);
    }
}
