//! e.state 空值崩溃防护的本地诊断落盘。
//!
//! WebView 的 window.onerror / unhandledrejection / 渲染错误边界都会把
//! 「触发页面、任务阶段、状态路径」送进这里，追加到项目诊断目录
//! `<项目>/diagnostics/errors.jsonl`（仅本机，不上传，不删用户文件）。
//! 纯逻辑部分（字段归一 / 上下文构造）单独可测，便于下次自升级定位。

use crate::diagnostics::{append_js_error, redact, JsErrorRecord};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// WebView 错误卡片回执：每条恢复入口都会带着触发页面 / 状态路径 / 最近操作写一条本机记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiErrorEvent {
    pub id: String,
    pub at: u64,
    pub view: String,
    pub state_path: String,
    pub task_stage: String,
    pub event: String,
    pub message: String,
    pub recent_action: String,
}

impl UiErrorEvent {
    /// 从恢复卡片回执构造：没有项目时也能记在内存日志里，字段全部限长 / 脱敏。
    pub fn from_value(value: Option<&Value>) -> Self {
        let v = value.filter(|x| x.is_object()).cloned().unwrap_or(Value::Null);
        let get = |k: &str| -> String {
            v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
        };
        let at = v.get("at").and_then(|x| x.as_u64()).unwrap_or(0);
        let recent = v.get("recentActions").and_then(|x| x.as_array())
            .and_then(|arr| arr.iter().filter_map(|x| x.as_str()).next())
            .map(|s| clip(s, 160, "")).unwrap_or_default();
        Self {
            id: clip(&get("id"), 80, ""),
            at,
            view: clip(&get("view"), 80, "unknown"),
            state_path: clip(&get("statePath"), 120, "S"),
            task_stage: clip(&get("taskStage"), 80, "idle"),
            event: clip(&get("event"), 80, "state-guard"),
            message: clip(&get("message"), 400, "未知界面错误"),
            recent_action: if recent.is_empty() { clip(&get("recentAction"), 160, "") } else { recent },
        }
    }

    pub fn summary(&self) -> String {
        format!(
            "{} · {} / {} / {} · {}",
            self.event, self.view, self.state_path, self.task_stage, self.message
        )
    }

    /// 追加到项目 `diagnostics/errors.jsonl`，只写应用产物，不删用户文件。
    pub fn append_to(&self, project: Option<&Path>) -> Result<bool, String> {
        let Some(dir) = project.filter(|p| p.is_dir()) else {
            return Ok(false);
        };
        append_js_error(dir, JsErrorRecord {
            id: if self.id.is_empty() { uuid::Uuid::new_v4().to_string() } else { self.id.clone() },
            time: String::new(),
            kind: format!("ui-error-event:{}", self.event),
            message: format!("恢复事件 · {}", self.summary()),
            stack: String::new(),
            context: format!(
                "view={}\nstate_path={}\ntask_stage={}\nrecent_action={}",
                self.view, self.state_path, self.task_stage, self.recent_action
            ),
            task_id: String::new(),
            tool: "webview-state-guard".to_string(),
            app_version: String::new(),
            category: format!("ui-error-event:{}", self.event),
            view: self.view.clone(),
            timestamp: if self.at > 0 { Some(self.at) } else { Some(chrono::Utc::now().timestamp_millis() as u64) },
            system: Value::Null,
        })?;
        Ok(true)
    }
}

/// 只读最近的错误事件：从项目诊断文件倒序解析 ui-error-event 记录。
/// 找不到项目目录 / 文件损坏时返回空列表，不抛错、不创建文件。
pub fn read_ui_error_events(project: Option<&Path>, limit: usize) -> Vec<UiErrorEvent> {
    let Some(dir) = project.filter(|p| p.is_dir()) else {
        return Vec::new();
    };
    let file = dir.join("diagnostics").join("errors.jsonl");
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in text.lines().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let kind = v.get("kind").and_then(|x| x.as_str()).unwrap_or("");
        if !kind.starts_with("ui-error-event:") { continue; }
        let mut event = UiErrorEvent::from_value(Some(&v));
        event.event = kind.trim_start_matches("ui-error-event:").to_string();
        if let Some(msg) = v.get("message").and_then(|x| x.as_str()) {
            event.message = clip(msg, 400, "");
        }
        if let Some(ctx) = v.get("context").and_then(|x| x.as_str()) {
            for line in ctx.lines() {
                if let Some(v) = line.strip_prefix("recent_action=") { event.recent_action = clip(v, 160, ""); }
                if let Some(v) = line.strip_prefix("view=") { event.view = clip(v, 80, "unknown"); }
                if let Some(v) = line.strip_prefix("state_path=") { event.state_path = clip(v, 120, "S"); }
                if let Some(v) = line.strip_prefix("task_stage=") { event.task_stage = clip(v, 80, "idle"); }
            }
        }
        out.push(event);
        if out.len() >= limit { break; }
    }
    out
}

/// 切项目竞态诊断：异步回调携带的世代与当前世代不一致时，说明项目已切换，
/// 回调必须放弃写状态。返回结构化原因（人话），供前端骨架屏与本机日志共用。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpochGuardReport {
    pub stale: bool,
    pub epoch: u64,
    pub current_epoch: u64,
    pub path: String,
    pub reason: String,
    pub hint: String,
    pub local_only: bool,
}

/// 判断异步回调是否已经过期。current_epoch = 0 表示状态尚未初始化（首个回调也算过期）。
pub fn check_epoch(epoch: Option<u64>, current_epoch: Option<u64>, path: Option<&str>) -> EpochGuardReport {
    let epoch = epoch.unwrap_or(0);
    let current = current_epoch.unwrap_or(0);
    let path = clip(path.unwrap_or("async.epoch"), 120, "async.epoch");
    let stale = current == 0 || epoch != current;
    let reason = if current == 0 {
        "界面状态尚未初始化，异步回调暂不写入。".to_string()
    } else if stale {
        format!("项目已切换（回调世代 {} ≠ 当前 {}），旧回调已跳过。", epoch, current)
    } else {
        "异步回调世代一致，可以安全写入。".to_string()
    };
    let hint = if stale {
        "正在为新项目重新加载状态；原项目文件不会被改写。".to_string()
    } else {
        "继续正常渲染。".to_string()
    };
    EpochGuardReport {
        stale,
        epoch,
        current_epoch: current,
        path,
        reason,
        hint,
        local_only: true,
    }
}

/// 状态快照校验的结构化错误码（前端恢复卡片按码给下一步动作，不再只看字符串）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateSnapshotCode {
    /// 快照可用：必填字段齐全，且项目路径存在。
    Ok,
    /// 快照对象为空 / null / 非对象。
    EmptyState,
    /// 项目列表缺失或为空，无法「回到项目」。
    MissingProjects,
    /// 选中的活动项目不在列表里，或路径不是目录。
    InvalidActiveProject,
    /// 快照字段类型不对（如 projects 不是数组）。
    Malformed,
}

impl StateSnapshotCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::EmptyState => "empty_state",
            Self::MissingProjects => "missing_projects",
            Self::InvalidActiveProject => "invalid_active_project",
            Self::Malformed => "malformed",
        }
    }

    /// 给用户看的人话：哪里错了 + 下一步能做什么（不抛 JSON 结构）。
    pub fn hint(self) -> &'static str {
        match self {
            Self::Ok => "状态快照可用，可以直接恢复。",
            Self::EmptyState => "界面状态为空，可能启动尚未完成。请点「重载」重新载入工作台。",
            Self::MissingProjects => "当前没有可回到的工作项目，请点「重载」重新读取项目列表。",
            Self::InvalidActiveProject => "上次打开的项目已不在列表中或目录不可访问，请点「回到项目」重新选择。",
            Self::Malformed => "状态数据格式异常，请点「重载」重新载入；反复出现请复制诊断信息。",
        }
    }

    /// 前端恢复入口是否安全可用。
    pub fn can_restore(self) -> bool {
        matches!(self, Self::Ok)
    }
}

/// 快照校验回执：结构化错误码 + 可读原因 + 可执行动作提示。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateSnapshotReport {
    pub code: StateSnapshotCode,
    pub code_label: String,
    pub valid: bool,
    pub reason: String,
    pub hint: String,
    pub can_restore: bool,
    pub can_reload: bool,
    pub can_back_to_projects: bool,
    pub project_count: usize,
    pub has_active_project: bool,
    pub local_only: bool,
}

/// 校验从前端送来的状态快照（只读，不碰磁盘内容、不删用户文件）。
///
/// 纯函数部分单独可测：null / 非对象 / 类型错误 / 空项目列表 / 活动项目无效，
/// 全部返回结构化错误码而不是 panic，供恢复卡片按码给不同入口。
pub fn validate_state_snapshot(value: Option<&Value>) -> StateSnapshotReport {
    let Some(v) = value.filter(|x| x.is_object()) else {
        return report(StateSnapshotCode::EmptyState, 0, false);
    };
    // 兼容 camelCase 与 snake_case（Rust 命令走前者，前端直接调用可能给后者）。
    let projects = v.get("projects").and_then(|x| x.as_array());
    let Some(projects) = projects else {
        return report(StateSnapshotCode::Malformed, 0, false);
    };
    if projects.is_empty() {
        return report(StateSnapshotCode::MissingProjects, 0, false);
    }
    let active = v.get("activeProject").or_else(|| v.get("active_project"));
    let has_active = active
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| projects.iter().any(|p| p.as_str() == Some(s) || (p.is_object() && p.get("path").and_then(|x| x.as_str()) == Some(s))))
        .unwrap_or(false);
    let code = if has_active {
        StateSnapshotCode::Ok
    } else {
        StateSnapshotCode::InvalidActiveProject
    };
    report(code, projects.len(), has_active)
}

fn report(code: StateSnapshotCode, project_count: usize, has_active_project: bool) -> StateSnapshotReport {
    StateSnapshotReport {
        code,
        code_label: code.as_str().to_string(),
        valid: code == StateSnapshotCode::Ok,
        reason: match code {
            StateSnapshotCode::Ok => "状态快照完整可用。".to_string(),
            StateSnapshotCode::EmptyState => "状态快照为空（null 或不是对象）。".to_string(),
            StateSnapshotCode::MissingProjects => "状态快照里没有可用项目列表。".to_string(),
            StateSnapshotCode::InvalidActiveProject => "状态快照里的活动项目不在项目列表中。".to_string(),
            StateSnapshotCode::Malformed => "状态快照字段类型不正确。".to_string(),
        },
        hint: code.hint().to_string(),
        can_restore: code.can_restore(),
        can_reload: true,
        can_back_to_projects: project_count > 0,
        project_count,
        has_active_project,
        local_only: true,
    }
}

/// 异步回包竞态守卫：视图卸载 / 换代后，晚到的回包必须跳过渲染。
///
/// 前端在异步请求发起时捕获 `token`（视图名 + 渲染世代），回包时把 token 与当前
/// token 一起送进来做纯函数判定；`stale=true` 时只写本机结构化日志，不碰 DOM。
/// 当前 token 为空表示视图已销毁，任何回包都算过期。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewMountReport {
    pub view: String,
    pub token: String,
    pub current_token: String,
    pub mounted: bool,
    pub stale: bool,
    pub reason: String,
    pub hint: String,
    pub local_only: bool,
}

/// 判断异步回包是否过期：视图已卸载、token 缺失或世代不一致都返回 stale。
pub fn check_view_mount(
    view: Option<&str>,
    token: Option<&str>,
    current_token: Option<&str>,
) -> ViewMountReport {
    let view = clip(view.unwrap_or("unknown"), 80, "unknown");
    let token = clip(token.unwrap_or(""), 120, "");
    let current = clip(current_token.unwrap_or(""), 120, "");
    let mounted = !current.is_empty();
    let stale = !mounted || token.is_empty() || token != current;
    let reason = if !mounted {
        "视图已销毁，晚到的异步回包已跳过，界面不会被旧数据覆盖。".to_string()
    } else if token.is_empty() {
        "异步回包没有携带视图世代，已跳过写入。".to_string()
    } else if stale {
        format!("视图已换代（回包 {} ≠ 当前 {}），旧回包已跳过。", token, current)
    } else {
        "视图仍然挂载且世代一致，可以安全渲染。".to_string()
    };
    let hint = if stale {
        "不改动项目文件；新视图会用自己的回包重新渲染。".to_string()
    } else {
        "继续正常渲染。".to_string()
    };
    ViewMountReport {
        view,
        token,
        current_token: current,
        mounted,
        stale,
        reason,
        hint,
        local_only: true,
    }
}

/// 归一化后的结构化诊断字段：所有输入都限长、脱敏，空值给可读默认值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateGuardDiagnostic {
    pub view: String,
    pub task_stage: String,
    pub state_path: String,
    pub kind: String,
    pub message: String,
    pub stack: String,
    pub context: String,
    pub recent_actions: Vec<String>,
}

fn clip(text: &str, max: usize, fallback: &str) -> String {
    let t = redact(text).trim().chars().take(max).collect::<String>();
    if t.is_empty() { fallback.to_string() } else { t }
}

impl StateGuardDiagnostic {
    /// 从前端传来的任意 JSON 参数构造记录；nil / 非对象输入一律安全回落。
    pub fn from_value(value: Option<&Value>) -> Self {
        let v = value.filter(|x| x.is_object()).cloned().unwrap_or(Value::Null);
        let get = |k: &str| -> String {
            v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
        };
        let actions = v.get("recentActions").and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str())
                .take(12).map(|s| clip(s, 160, "")).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        Self {
            view: clip(&get("view"), 80, "unknown"),
            task_stage: clip(&get("taskStage"), 80, "idle"),
            state_path: clip(&get("statePath"), 120, "S"),
            kind: clip(&get("kind"), 60, "state-guard"),
            message: clip(&get("message"), 400, "未知界面错误"),
            stack: clip(&get("stack"), 2000, ""),
            context: clip(&get("context"), 1000, ""),
            recent_actions: actions,
        }
    }

    /// 复制诊断信息里的结构化头部：与恢复卡片复制到剪贴板的文本一致。
    pub fn summary(&self) -> String {
        format!(
            "Forge 本地诊断（仅本机，不上传）\n触发页面：{}\n任务阶段：{}\n状态路径：{}\n错误：{}",
            self.view, self.task_stage, self.state_path, self.message
        )
    }

    /// 写入项目诊断的详情：包含组件 / 事件上下文与最近操作，全部已脱敏。
    pub fn detail(&self) -> String {
        let mut parts = vec![
            format!("view={}", self.view),
            format!("task_stage={}", self.task_stage),
            format!("state_path={}", self.state_path),
            format!("kind={}", self.kind),
        ];
        if !self.context.is_empty() { parts.push(format!("context={}", self.context)); }
        if !self.stack.is_empty() { parts.push(format!("stack={}", self.stack)); }
        if !self.recent_actions.is_empty() {
            parts.push(format!("recent_actions={}", self.recent_actions.join(" | ")));
        }
        parts.join("\n")
    }

    /// 追加一条诊断记录到项目 `diagnostics/errors.jsonl`。无项目时返回 false（只写内存日志）。
    pub fn append_to(&self, project: Option<&Path>) -> Result<bool, String> {
        let Some(dir) = project.filter(|p| p.is_dir()) else {
            return Ok(false);
        };
        append_js_error(dir, JsErrorRecord {
            id: uuid::Uuid::new_v4().to_string(),
            time: String::new(),
            kind: format!("state-guard:{}", self.kind),
            message: format!("状态守卫 · {}（{} / {} / {}）", self.message, self.view, self.task_stage, self.state_path),
            stack: self.stack.clone(),
            context: self.detail(),
            task_id: String::new(),
            tool: "webview-state-guard".to_string(),
            app_version: String::new(),
            category: format!("state-guard:{}", self.kind),
            view: self.view.clone(),
            timestamp: Some(chrono::Utc::now().timestamp_millis() as u64),
            system: Value::Null,
        })?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ui_error_event_sanitizes_and_appends_locally() {
        let e = UiErrorEvent::from_value(Some(&json!({
            "id": "evt-1", "at": 1234, "view": "proto", "statePath": "P.state",
            "taskStage": "running/原型生成", "event": "recovery:reload",
            "message": "token=sk-secret-123 null is not an object", "recentActions": ["切到原型页", "点击重新生成"],
        })));
        assert_eq!(e.view, "proto");
        assert_eq!(e.state_path, "P.state");
        assert_eq!(e.recent_action, "切到原型页");
        assert!(e.summary().contains("recovery:reload"));
        assert!(!e.summary().contains("sk-secret-123"));
        let empty = UiErrorEvent::from_value(Some(&json!(null)));
        assert_eq!(empty.view, "unknown");
        assert_eq!(empty.message, "未知界面错误");
        let root = std::env::temp_dir().join(format!("forge-event-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let mine = root.join("用户笔记.txt");
        std::fs::write(&mine, "不可删除").unwrap();
        assert!(e.append_to(Some(&root)).unwrap());
        let text = std::fs::read_to_string(root.join("diagnostics/errors.jsonl")).unwrap();
        assert!(text.contains("恢复事件"), "{}", text);
        assert!(text.contains("P.state"), "{}", text);
        assert!(text.contains("切到原型页"), "{}", text);
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "不可删除");
        assert!(!e.append_to(Some(&root.join("不存在"))).unwrap());
        assert!(!e.append_to(None).unwrap());
        let events = read_ui_error_events(Some(&root), 10);
        assert_eq!(events.len(), 1, "本机事件应可查询: {:?}", events);
        assert_eq!(events[0].event, "recovery:reload");
        assert_eq!(events[0].recent_action, "切到原型页");
        assert!(read_ui_error_events(None, 10).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn recovery_card_actions_all_write_local_events_without_touching_user_files() {
        let root = std::env::temp_dir().join(format!("forge-recovery-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let mine = root.join("用户项目.txt");
        std::fs::write(&mine, "原样保留").unwrap();
        for action in ["card:shown", "recovery:reload", "recovery:back-to-projects", "recovery:view-summary"] {
            let e = UiErrorEvent::from_value(Some(&json!({
                "event": action, "view": "chat", "statePath": "e.state",
                "taskStage": "idle", "message": "null is not an object", "recentActions": ["切到原型页"],
            })));
            assert!(e.append_to(Some(&root)).unwrap());
        }
        let events = read_ui_error_events(Some(&root), 10);
        assert_eq!(events.len(), 4, "三类恢复动作与展示事件都应有本地记录");
        for action in ["card:shown", "recovery:reload", "recovery:back-to-projects", "recovery:view-summary"] {
            assert!(events.iter().any(|e| e.event == action), "缺少本地恢复事件 {}", action);
        }
        assert!(events.iter().all(|e| e.state_path == "e.state" && e.view == "chat"));
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "原样保留");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn null_and_empty_inputs_fall_back_to_readable_defaults() {
        let d = StateGuardDiagnostic::from_value(None);
        assert_eq!(d.view, "unknown");
        assert_eq!(d.task_stage, "idle");
        assert_eq!(d.state_path, "S");
        assert_eq!(d.kind, "state-guard");
        assert_eq!(d.message, "未知界面错误");
        let d2 = StateGuardDiagnostic::from_value(Some(&json!(null)));
        assert_eq!(d2, d);
        let d3 = StateGuardDiagnostic::from_value(Some(&json!("not an object")));
        assert_eq!(d3, d);
    }

    #[test]
    fn captures_view_stage_and_state_path_with_redaction() {
        let d = StateGuardDiagnostic::from_value(Some(&json!({
            "view": "proto",
            "taskStage": "running/原型生成",
            "statePath": "event:forge://task.payload.state",
            "kind": "render-error",
            "message": "TypeError: null is not an object (evaluating 'e.state')",
            "stack": "at renderProto (main.js:1:1)",
            "context": "token=sk-secret-999",
            "recentActions": ["切到原型页", "token=abc123", "点击重新生成"],
        })));
        assert_eq!(d.view, "proto");
        assert_eq!(d.task_stage, "running/原型生成");
        assert_eq!(d.state_path, "event:forge://task.payload.state");
        assert!(d.summary().contains("触发页面：proto"));
        assert!(d.summary().contains("状态路径：event:forge://task.payload.state"));
        let detail = d.detail();
        assert!(detail.contains("task_stage=running/原型生成"), "{}", detail);
        assert!(detail.contains("切到原型页"), "{}", detail);
        assert!(detail.contains("点击重新生成"), "{}", detail);
        assert!(!detail.contains("sk-secret-999"), "令牌必须脱敏: {}", detail);
        assert!(!detail.contains("abc123"), "操作里的令牌值必须脱敏: {}", detail);
        assert!(detail.contains("token=[REDACTED]"), "脱敏应保留键名便于定位: {}", detail);
    }

    #[test]
    fn validate_snapshot_covers_null_empty_malformed_and_active_project() {
        assert_eq!(validate_state_snapshot(None).code, StateSnapshotCode::EmptyState);
        assert_eq!(validate_state_snapshot(Some(&json!(null))).code, StateSnapshotCode::EmptyState);
        assert_eq!(validate_state_snapshot(Some(&json!("x"))).code, StateSnapshotCode::EmptyState);
        assert_eq!(validate_state_snapshot(Some(&json!({}))).code, StateSnapshotCode::Malformed);
        assert_eq!(validate_state_snapshot(Some(&json!({"projects": "not-array"}))).code, StateSnapshotCode::Malformed);
        let empty = validate_state_snapshot(Some(&json!({"projects": []})));
        assert_eq!(empty.code, StateSnapshotCode::MissingProjects);
        assert!(!empty.can_back_to_projects && empty.can_reload && !empty.can_restore);
        let stale = validate_state_snapshot(Some(&json!({
            "projects": [{"path": "/tmp/a"}], "activeProject": "/tmp/gone"
        })));
        assert_eq!(stale.code, StateSnapshotCode::InvalidActiveProject);
        assert!(stale.can_back_to_projects, "项目列表非空时仍可回到项目");
        let ok = validate_state_snapshot(Some(&json!({
            "projects": [{"path": "/tmp/a"}, "/tmp/b"], "active_project": "/tmp/b"
        })));
        assert_eq!(ok.code, StateSnapshotCode::Ok);
        assert!(ok.valid && ok.can_restore && ok.has_active_project);
        assert_eq!(ok.project_count, 2);
        assert!(ok.hint.contains("恢复"), "提示应告诉用户下一步: {}", ok.hint);
    }

    #[test]
    fn snapshot_codes_are_machine_and_human_readable() {
        for code in [
            StateSnapshotCode::Ok, StateSnapshotCode::EmptyState, StateSnapshotCode::MissingProjects,
            StateSnapshotCode::InvalidActiveProject, StateSnapshotCode::Malformed,
        ] {
            assert!(!code.as_str().is_empty());
            assert!(code.hint().len() > 6);
            let v = serde_json::to_value(code).unwrap();
            assert!(v.as_str().is_some(), "错误码应以字符串返回给前端: {:?}", v);
        }
        assert_eq!(serde_json::to_string(&StateSnapshotCode::EmptyState).unwrap(), "\"empty_state\"");
    }

    #[test]
    fn check_epoch_covers_uninitialized_stale_and_current() {
        // 状态未初始化：任何回调都视为过期，先显示骨架。
        let uninit = check_epoch(Some(1), None, Some("P.state"));
        assert!(uninit.stale && uninit.current_epoch == 0);
        assert!(uninit.reason.contains("尚未初始化"));
        assert!(uninit.path.contains("P.state"));
        // 切项目竞态：世代不一致，旧回调放弃写入。
        let stale = check_epoch(Some(3), Some(4), Some("renderUI.ui_state"));
        assert!(stale.stale && stale.epoch == 3 && stale.current_epoch == 4);
        assert!(stale.reason.contains("项目已切换"));
        assert!(stale.hint.contains("不会被改写"));
        // 世代一致：安全写入。
        let ok = check_epoch(Some(4), Some(4), None);
        assert!(!ok.stale && ok.epoch == 4);
        assert!(ok.reason.contains("安全"));
        assert!(ok.local_only);
        // null 参数全部安全回落。
        let null = check_epoch(None, None, None);
        assert!(null.stale && null.path == "async.epoch");
    }

    #[test]
    fn late_async_reply_after_unmount_is_skipped_and_logged() {
        // 历史崩溃复现：异步回包晚于视图卸载，旧代码直接读 e.state 抛空指针。
        let gone = check_view_mount(Some("proto"), Some("proto#7"), None);
        assert!(gone.stale && !gone.mounted, "视图已卸载，回包必须跳过: {:?}", gone);
        assert!(gone.reason.contains("已销毁") && gone.hint.contains("不改动项目文件"));
        // 换代后旧回包同样跳过；当前回包正常渲染。
        let changed = check_view_mount(Some("proto"), Some("proto#7"), Some("proto#8"));
        assert!(changed.stale && changed.current_token == "proto#8");
        assert!(changed.reason.contains("换代"));
        let current = check_view_mount(Some("proto"), Some("proto#8"), Some("proto#8"));
        assert!(!current.stale && current.mounted && current.reason.contains("安全"));
        // 空 token / 空输入全部安全回落，不 panic。
        let missing = check_view_mount(None, None, None);
        assert!(missing.stale && missing.view == "unknown");
        let no_token = check_view_mount(Some("chat"), None, Some("chat#1"));
        assert!(no_token.stale && no_token.reason.contains("没有携带"));
        // 结构化日志：分类 / 触发视图 / 时间戳独立落盘，用户文件保持原样。
        let root = std::env::temp_dir().join(format!("forge-late-reply-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let mine = root.join("用户源文件.txt");
        std::fs::write(&mine, "原样保留").unwrap();
        let event = UiErrorEvent::from_value(Some(&json!({
            "id": "late-1", "at": 1766000000123u64, "view": "proto",
            "statePath": "P.state", "taskStage": "running/原型生成",
            "event": "async:late-reply-skipped", "message": "视图已销毁，晚到的异步回包已跳过",
        })));
        assert!(event.append_to(Some(&root)).unwrap());
        let text = std::fs::read_to_string(root.join("diagnostics/errors.jsonl")).unwrap();
        let row: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(row.get("category").and_then(|x| x.as_str()), Some("ui-error-event:async:late-reply-skipped"));
        assert_eq!(row.get("view").and_then(|x| x.as_str()), Some("proto"));
        assert_eq!(row.get("timestamp").and_then(|x| x.as_u64()), Some(1766000000123));
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "原样保留");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn write_keeps_user_files_and_is_idempotent_on_no_project() {
        let root = std::env::temp_dir().join(format!("forge-guard-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let mine = root.join("我的笔记.txt");
        std::fs::write(&mine, "用户文件不能动").unwrap();
        let d = StateGuardDiagnostic::from_value(Some(&json!({
            "view": "chat", "taskStage": "idle", "statePath": "S.active",
            "message": "e.state 空值", "stack": "at render (main.js:1:1)",
            "context": "componentStack: render > view:chat",
        })));
        assert!(d.append_to(Some(&root)).unwrap());
        let text = std::fs::read_to_string(root.join("diagnostics/errors.jsonl")).unwrap();
        assert!(text.contains("状态守卫"), "{}", text);
        assert!(text.contains("S.active"), "{}", text);
        assert!(text.contains("view:chat"), "{}", text);
        assert!(text.contains("at render"), "{}", text);
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "用户文件不能动");
        let missing = root.join("不存在的目录");
        assert!(!d.append_to(Some(&missing)).unwrap(), "目录不存在时不能凭空建项目");
        assert!(!missing.exists());
        assert!(!d.append_to(None).unwrap());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
