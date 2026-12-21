//! 本地验收失败项收口门禁（全程本机，不联网、不上传）。
//!
//! 每次自升级迭代结束前必须展示一份可追溯的本地验收清单：逐项记录
//! 「构建 / 测试 / 类型检查 / lint / 静态检查」的结论，任何失败项都会阻止
//! 以 succeeded / done 收尾。最近一次失败项与修复动作落盘在本机状态文件里，
//! 下一轮自升级读取同一份记录继续处理；只写应用数据目录，不碰用户项目文件。

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};

pub const EVENT_NAME: &str = "forge://acceptance-gate";
pub const GATE_FILE: &str = "acceptance-gate.json";
const MAX_ITEMS: usize = 24;

static IO_LOCK: Mutex<()> = Mutex::new(());
fn io_guard() -> std::sync::MutexGuard<'static, ()> {
    IO_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 应用数据目录：门禁状态只在这里落盘，绝不写入用户项目目录。
pub fn gate_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("self-upgrade"))
        .map_err(|e| format!("无法获取本机自升级目录：{}；请重启 Forge 后重试。", e))
}

fn gate_path(dir: &Path) -> PathBuf {
    dir.join(GATE_FILE)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建本机验收门禁目录失败：{}；请检查应用数据目录权限。", e))?;
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("写入本机验收门禁失败：{}；请检查应用数据目录权限。", e))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("写入本机验收门禁失败：{}。", e))?;
    f.flush().map_err(|e| format!("刷新本机验收门禁失败：{}。", e))?;
    let _ = f.sync_data();
    fs::rename(&tmp, path).map_err(|e| format!("提交本机验收门禁失败：{}。", e))
}

/// 清单的一项：状态 pass | fail | skip，失败时带原因与下一步动作。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistItem {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub command: String,
    /// pass | fail | skip
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub detail: String,
    /// 用户/Claude 填写的修复动作；失败项必须填写才能收口。
    #[serde(default)]
    pub repair_action: String,
    #[serde(default)]
    pub updated_at: String,
}

fn default_status() -> String {
    "skip".into()
}

/// 一次收口的完整清单 + 最近一次失败继承上下文。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceGateState {
    /// 当前迭代 id；空 = 还没有开始收口。
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub items: Vec<ChecklistItem>,
    /// can_finish=true 表示清单里没有失败项；有失败项一律 false。
    #[serde(default)]
    pub can_finish: bool,
    #[serde(default)]
    pub gate_message: String,
    /// 最近一次失败项（含修复动作），供下一轮自升级继承。
    #[serde(default)]
    pub last_failure: Option<ChecklistItem>,
    #[serde(default)]
    pub updated_at: String,
    /// 仅本机：没有上传步骤。
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

fn default_local_only() -> bool {
    true
}

impl Default for AcceptanceGateState {
    fn default() -> Self {
        Self {
            task_id: String::new(),
            project: String::new(),
            items: Vec::new(),
            can_finish: true,
            gate_message: String::new(),
            last_failure: None,
            updated_at: String::new(),
            local_only: true,
        }
    }
}

/// 默认清单：每项都必须在迭代结束之前给出结论；只允许本机命令，不联网。
pub fn default_items() -> Vec<ChecklistItem> {
    [
        ("build", "本地构建", "build", "npm run build"),
        ("test", "单元测试", "test", "cargo test --lib"),
        ("typecheck", "类型检查", "typecheck", "npm run ver:check"),
        ("lint", "静态检查", "lint", "本机静态检查：资源引用 / 技能配方契约"),
        ("ui-smoke", "界面冒烟", "ui", "python3 scripts/ui_smoke.py"),
    ]
    .into_iter()
    .map(|(id, label, category, command)| ChecklistItem {
        id: id.into(),
        label: label.into(),
        category: category.into(),
        command: command.into(),
        status: "skip".into(),
        detail: String::new(),
        repair_action: String::new(),
        updated_at: String::new(),
    })
    .collect()
}

/// 纯函数：从清单计算门禁结论。empty 清单 = 没有可追溯结论，不允许收尾。
pub fn evaluate(items: &[ChecklistItem]) -> (bool, String) {
    if items.is_empty() {
        return (false, "还没有本地验收清单；请先逐项确认构建 / 测试 / 静态检查 / 界面冒烟后再收尾。".into());
    }
    let failed: Vec<&ChecklistItem> = items.iter().filter(|i| i.status == "fail").collect();
    if failed.is_empty() {
        return (true, "本地验收清单全部通过或跳过，可以收尾。".into());
    }
    let detail = failed
        .iter()
        .map(|i| {
            let reason = if i.detail.trim().is_empty() { "未填写失败原因" } else { i.detail.trim() };
            let action = if i.repair_action.trim().is_empty() { "未填写修复动作" } else { i.repair_action.trim() };
            format!("{}（{}；修复动作：{}）", i.label, reason, action)
        })
        .collect::<Vec<_>>()
        .join("、");
    (false, format!(
        "本地验收未通过：{} 项（{}）。请记录失败原因与修复动作，重跑对应检查后再收尾；全程只在本机执行。",
        failed.len(), detail
    ))
}

/// 纯函数：把失败项归一成下一轮继承记录。通过时清空继承，但历史清单仍保留在 state 里。
pub fn inherit_failure(items: &[ChecklistItem], previous: Option<&ChecklistItem>) -> Option<ChecklistItem> {
    if let Some(fail) = items.iter().find(|i| i.status == "fail") {
        return Some(fail.clone());
    }
    // 上一轮失败若这一轮已经通过，就不再继承，避免反复修已经修好的问题。
    if let Some(prev) = previous {
        let resolved = items.iter().any(|i| i.id == prev.id && i.status == "pass");
        if !resolved {
            return Some(prev.clone());
        }
    }
    None
}

/// 规范化清单：去重、限量、补时间戳；避免 UI 传入失控数据。
pub fn normalize(items: Vec<ChecklistItem>) -> Vec<ChecklistItem> {
    let stamp = now_iso();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for mut item in items {
        let id = item.id.trim().to_string();
        if id.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        item.id = id.clone();
        item.label = if item.label.trim().is_empty() { id.to_string() } else { item.label.trim().to_string() };
        item.status = match item.status.as_str() {
            "pass" => "pass",
            "fail" => "fail",
            _ => "skip",
        }
        .to_string();
        item.detail = item.detail.chars().take(1200).collect();
        item.repair_action = item.repair_action.chars().take(600).collect();
        item.command = item.command.chars().take(300).collect();
        if item.updated_at.trim().is_empty() {
            item.updated_at = stamp.clone();
        }
        out.push(item);
        if out.len() >= MAX_ITEMS {
            break;
        }
    }
    out
}

/// 从验收报告转换成收口清单；报告里的每项状态与修复建议逐条保留。
pub fn from_report_items(
    report_items: Vec<(String, String, String, String, String)>,
) -> Vec<ChecklistItem> {
    let stamp = now_iso();
    report_items
        .into_iter()
        .map(|(id, label, status, detail, repair_action)| ChecklistItem {
            id,
            label,
            category: "verify".into(),
            command: String::new(),
            status: match status.as_str() {
                "pass" => "pass",
                "fail" => "fail",
                _ => "skip",
            }
            .into(),
            detail,
            repair_action,
            updated_at: stamp.clone(),
        })
        .collect()
}

/// 生成下一轮自升级可继承的提示词片段：失败项 + 修复动作 + 本机报告路径。
pub fn inheritance_prompt(state: &AcceptanceGateState) -> String {
    let Some(f) = state.last_failure.as_ref().filter(|f| f.status == "fail") else {
        return String::new();
    };
    let mut out = format!(
        "上一轮本地验收未通过：{}（{}）。\n",
        f.label,
        if f.detail.trim().is_empty() { "原因未填写" } else { f.detail.trim() }
    );
    out.push_str(&format!(
        "已记录的修复动作：{}。\n",
        if f.repair_action.trim().is_empty() { "未填写，请先补写再继续" } else { f.repair_action.trim() }
    ));
    out.push_str("本机门禁记录：应用数据目录/self-upgrade/acceptance-gate.json；只在本机处理，不上传任何内容。\n");
    out
}

/// 读取本机门禁状态（文件不存在时返回默认，不创建文件、不删用户文件）。
pub fn load(dir: &Path) -> AcceptanceGateState {
    fs::read_to_string(gate_path(dir))
        .ok()
        .and_then(|t| serde_json::from_str::<AcceptanceGateState>(&t).ok())
        .unwrap_or_default()
}

/// 保存门禁状态并广播 `forge://acceptance-gate`；只写应用数据目录。
pub fn save(
    app: &tauri::AppHandle,
    state: AcceptanceGateState,
) -> Result<AcceptanceGateState, String> {
    let _guard = io_guard();
    let root = gate_root(app)?;
    let mut next = state;
    next.items = normalize(std::mem::take(&mut next.items));
    let (can_finish, gate_message) = evaluate(&next.items);
    next.can_finish = can_finish;
    next.gate_message = gate_message;
    next.last_failure = inherit_failure(&next.items, next.last_failure.as_ref());
    next.updated_at = if next.updated_at.trim().is_empty() { now_iso() } else { next.updated_at.clone() };
    next.local_only = true;
    write_atomic(&gate_path(&root), &serde_json::to_string_pretty(&next).map_err(|e| format!("整理验收清单失败：{}。", e))?)?;
    let _ = app.emit(EVENT_NAME, &next);
    Ok(next)
}

/// 读取（不存在则初始化一份默认清单）并落盘；供界面首次打开时展示。
pub fn ensure(app: &tauri::AppHandle, project: &str) -> Result<AcceptanceGateState, String> {
    let root = gate_root(app)?;
    let mut state = load(&root);
    if state.items.is_empty() {
        state = AcceptanceGateState {
            task_id: format!("checklist-{}", now_ms()),
            project: project.to_string(),
            items: default_items(),
            ..Default::default()
        };
        return save(app, state);
    }
    Ok(state)
}

/// 更新单项结论；失败必须写明原因与修复动作，否则拒绝保存（说人话）。
pub fn update_item(
    app: &tauri::AppHandle,
    project: &str,
    id: &str,
    status: &str,
    detail: &str,
    repair_action: &str,
) -> Result<AcceptanceGateState, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("没有指定要更新的验收项；请在清单里点具体项后再填写。".into());
    }
    let status = match status {
        "pass" | "fail" => status,
        _ => "skip",
    };
    if status == "fail" && repair_action.trim().is_empty() {
        return Err("这一项标记为失败时必须写明修复动作（例如：修正 src/a.ts 的第 12 行类型错误并重跑 npm run build），否则下一轮自升级无法继承。".into());
    }
    let mut state = ensure(app, project)?;
    let Some(item) = state.items.iter_mut().find(|i| i.id == id) else {
        return Err(format!("清单里没有「{}」这一项；请刷新清单后重试。", id));
    };
    item.status = status.into();
    item.detail = detail.trim().chars().take(1200).collect();
    item.repair_action = repair_action.trim().chars().take(600).collect();
    item.updated_at = now_iso();
    state.project = project.to_string();
    state.updated_at = now_iso();
    save(app, state)
}

/// 收尾门禁：有失败项 / 空清单一律拒绝，返回人话说明；通过才允许 finish。
pub fn finish_guard(
    app: &tauri::AppHandle,
    project: &str,
    outcome: &str,
) -> Result<AcceptanceGateState, String> {
    let root = gate_root(app)?;
    let state = load(&root);
    let (can_finish, message) = evaluate(&state.items);
    if !can_finish {
        let _ = app.emit(EVENT_NAME, &state);
        return Err(format!("{}；请到任务中心「质检 / 证据 → 本地验收收口清单」逐项处理后再结束迭代。", message));
    }
    let _ = project;
    let _ = outcome;
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, status: &str, detail: &str, action: &str) -> ChecklistItem {
        ChecklistItem {
            id: id.into(),
            label: id.into(),
            category: "test".into(),
            command: "npm test".into(),
            status: status.into(),
            detail: detail.into(),
            repair_action: action.into(),
            updated_at: String::new(),
        }
    }

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-gatecheck-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn blocks_empty_and_failed_checklists() {
        let (ok, msg) = evaluate(&[]);
        assert!(!ok && msg.contains("还没有本地验收清单"));
        let (ok, msg) = evaluate(&[item("test", "fail", "Expected: 3 / Received: 2", "修正合计逻辑")]);
        assert!(!ok && msg.contains("1 项") && msg.contains("修正合计逻辑"));
        let (ok, msg) = evaluate(&[item("build", "pass", "", ""), item("lint", "skip", "", "")]);
        assert!(ok && msg.contains("可以收尾"));
    }

    #[test]
    fn keeps_last_failure_and_inheritance_prompt_for_next_round() {
        let items = vec![
            item("build", "pass", "", ""),
            item("test", "fail", "购物车断言失败", "修正 src/cart.ts 的合计逻辑并重跑 cargo test"),
        ];
        let inherited = inherit_failure(&items, None).unwrap();
        assert_eq!(inherited.id, "test");
        let state = AcceptanceGateState {
            items,
            last_failure: Some(inherited),
            ..Default::default()
        };
        let prompt = inheritance_prompt(&state);
        assert!(prompt.contains("购物车断言失败"));
        assert!(prompt.contains("修正 src/cart.ts"));
        assert!(prompt.contains("不上传"));

        // 下一轮同一项已经通过时不再继承旧失败，避免反复修已经修好的问题。
        let passed = vec![item("test", "pass", "", "")];
        assert!(inherit_failure(&passed, state.last_failure.as_ref()).is_none());
    }

    #[test]
    fn normalize_dedupes_clips_and_fills_timestamps() {
        let mut items = vec![item("a", "weird", &"x".repeat(2000), &"y".repeat(1000)), item("a", "pass", "", "")];
        items[0].id = " ".into();
        let out = normalize(items);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "a");
        assert_eq!(out[0].status, "pass");
        assert!(out[0].updated_at.contains("-"));
        assert!(out[0].detail.chars().count() <= 1200);
        assert!(out[0].repair_action.chars().count() <= 600);
    }

    #[test]
    fn save_and_load_are_local_only_and_do_not_touch_user_files() {
        let dir = tmp();
        fs::write(dir.join("用户文件.txt"), "不能删").unwrap();
        let mut state = AcceptanceGateState {
            task_id: "t1".into(),
            project: "/tmp/demo".into(),
            items: vec![item("test", "fail", "失败", "修复并重跑")],
            ..Default::default()
        };
        let (can, msg) = evaluate(&state.items);
        state.can_finish = can;
        state.gate_message = msg;
        let text = serde_json::to_string_pretty(&state).unwrap();
        write_atomic(&gate_path(&dir), &text).unwrap();
        let loaded = load(&dir);
        assert_eq!(loaded.items.len(), 1);
        assert!(!loaded.can_finish && loaded.gate_message.contains("1 项"), "落盘不会悄悄把失败项改成通过");
        assert!(loaded.local_only);
        assert_eq!(fs::read_to_string(dir.join("用户文件.txt")).unwrap(), "不能删");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn from_report_items_keeps_status_and_repair_hint() {
        let items = from_report_items(vec![
            ("test".into(), "单元测试".into(), "fail".into(), "Expected: 3 / Received: 2".into(), "修正合计".into()),
            ("build".into(), "构建".into(), "pass".into(), String::new(), String::new()),
        ]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].status, "fail");
        assert_eq!(items[0].repair_action, "修正合计");
        assert_eq!(items[1].status, "pass");
    }
}
