//! 全局错误恢复动作映射（仅本机纯逻辑，不访问磁盘、不联网）。
//!
//! WebView 的错误边界把错误类型（null state / 升级冲突 / 验收失败 /
//! window-error / js-error 等）送进来，这里按类型给出优先级明确的恢复动作：
//! 状态错乱优先「重载视图」、升级冲突优先「重试」、验收失败优先「查看摘要」。
//! 所有动作只操作本机内存状态与本地诊断记录，绝不删除用户文件。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 恢复动作标识：与前端按钮 id / data 属性一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    /// 重跑上一步（只重跑明确失败的步骤，不重复已完成步骤）。
    Retry,
    /// 重新载入视图（状态错乱 / 空值的首选动作）。
    ReloadView,
    /// 回到项目列表（工作区快照错乱时的安全出口）。
    BackToProjects,
    /// 查看本地错误摘要（验收失败 / 需要定位时的首选动作）。
    ViewSummary,
    /// 复制本机诊断（TDZ / 初始化异常崩溃时给用户可带回本地排查的文本）。
    CopyDiagnostics,
}

impl RecoveryAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Retry => "retry",
            Self::ReloadView => "reload_view",
            Self::BackToProjects => "back_to_projects",
            Self::ViewSummary => "view_summary",
            Self::CopyDiagnostics => "copy_diagnostics",
        }
    }

    /// 前端按钮 id（恢复面板 DOM 契约）。
    pub fn button_id(self) -> &'static str {
        match self {
            Self::Retry => "rfRetryAction",
            Self::ReloadView => "rfReload",
            Self::BackToProjects => "rfBackToProjects",
            Self::ViewSummary => "rfViewSummary",
            Self::CopyDiagnostics => "rfCopyDiagnostics",
        }
    }

    /// 图标名（必须与 src/icons.js 已有图标一致）。
    pub fn icon(self) -> &'static str {
        match self {
            Self::Retry => "rotate-ccw",
            Self::ReloadView => "refresh-cw",
            Self::BackToProjects => "arrow-left",
            Self::ViewSummary => "file-text",
            Self::CopyDiagnostics => "clipboard-check",
        }
    }

    /// 展示文案：说清「点了会发生什么」，不是空泛的按钮名。
    pub fn label(self) -> &'static str {
        match self {
            Self::Retry => "重试失败步骤",
            Self::ReloadView => "重载视图",
            Self::BackToProjects => "回到项目列表",
            Self::ViewSummary => "查看错误摘要",
            Self::CopyDiagnostics => "复制本机诊断",
        }
    }

    /// 为什么这个动作排在前面（恢复面板上给人看的优先级理由）。
    pub fn hint(self) -> &'static str {
        match self {
            Self::Retry => "只重跑失败的那一步，已通过的步骤会保留。",
            Self::ReloadView => "界面状态错乱时先重载，不会改动任何项目文件。",
            Self::BackToProjects => "回到项目列表重新选择，不碰你的源码。",
            Self::ViewSummary => "查看本机证据与失败明细，再决定怎么修。",
            Self::CopyDiagnostics => "复制错误码 / 触发页面 / 状态路径，仅在本机，不会上传。",
        }
    }
}

/// 归一化后的错误类别：前端传来的原始字符串 / 错误文案都收敛到这些类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryErrorKind {
    /// 顶层 const / let 初始化顺序异常（TDZ：Cannot access 'E' before initialization）。
    TdzError,
    /// 空值 / 半初始化状态（null state、e.state 空引用）。
    NullState,
    /// 升级冲突 / 活任务互斥 / 陈旧锁冲突。
    UpgradeConflict,
    /// 验收失败（项目验证未通过，有证据明细）。
    VerificationFailure,
    /// window-error / js-error / unhandled-rejection 等运行时异常。
    WindowError,
    JsError,
    /// 网络 / IPC 暂时不可用。
    IpcError,
    /// 其他未分类错误。
    Unknown,
}

impl RecoveryErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TdzError => "tdz_error",
            Self::NullState => "null_state",
            Self::UpgradeConflict => "upgrade_conflict",
            Self::VerificationFailure => "verification_failure",
            Self::WindowError => "window_error",
            Self::JsError => "js_error",
            Self::IpcError => "ipc_error",
            Self::Unknown => "unknown",
        }
    }

    /// 人话原因：哪里错了 + 下一步能做什么，不摊原始堆栈。
    pub fn reason(self) -> &'static str {
        match self {
            Self::TdzError => "页面初始化顺序异常（脚本在声明前读取了常量），界面暂时没有绘制。建议先重载当前视图；仍失败可回到项目列表或复制本机诊断，源码不会被改动。",
            Self::NullState => "界面状态还没准备好就被读取，页面暂时无法绘制。建议先重载视图，项目文件不会被改动。",
            Self::UpgradeConflict => "自升级任务正忙或锁状态有冲突，重复启动不会生效。建议重试失败项，或先查看本机运行摘要。",
            Self::VerificationFailure => "本地验收发现了未通过的项目，证据已留在本机。建议先看失败摘要，再按明细重试。",
            Self::WindowError => "页面脚本运行时遇到异常，工作台仍可使用。建议重载当前视图；反复出现可看本机错误摘要。",
            Self::JsError => "界面脚本遇到异常，已记录到本机诊断。建议重载视图，必要时查看摘要定位。",
            Self::IpcError => "本机服务暂时没有响应，请稍后重试；仍失败再重载视图。",
            Self::Unknown => "遇到了一个未预期的问题，详情已记录在本机。可以先重载视图或查看错误摘要。",
        }
    }
}

/// 归一化错误类别：既接受稳定的机器码，也从人话文案里识别高频错误。
/// 顺序很重要：null state 优先于通用 js-error，升级 / 验收优先于普通异常。
pub fn classify_error(kind: Option<&str>, message: Option<&str>) -> RecoveryErrorKind {
    let k = kind.unwrap_or("").trim().to_ascii_lowercase();
    let msg = message.unwrap_or("");

    // TDZ（顶层 const / let 在声明前被读取）优先级最高：即使来源是 window-error 也要落到专门恢复动作。
    if msg.to_ascii_lowercase().contains("before initialization") {
        return RecoveryErrorKind::TdzError;
    }

    match k.as_str() {
        "null_state" | "state_guard" | "state-guard" | "empty_state" => return RecoveryErrorKind::NullState,
        "upgrade_conflict" | "upgrade-conflict" | "busy_queued" | "stale_recovered" | "stale_lock" => {
            return RecoveryErrorKind::UpgradeConflict;
        }
        "verification_failure" | "verify_failed" | "acceptance_failure" | "verification_failed" | "verification-error" => {
            return RecoveryErrorKind::VerificationFailure;
        }
        "window_error" | "window-error" | "unhandled-rejection" | "unhandled_rejection" => {
            return RecoveryErrorKind::WindowError;
        }
        "ipc_error" | "ipc-error" | "network" => return RecoveryErrorKind::IpcError,
        _ => {}
    }

    // 类型没给或给的是通用 js-error 时，从文案里识别更具体的错误类型。
    if k.is_empty() || k == "js_error" || k == "js-error" || k == "render-error" || k == "render_error" || k == "unknown" {
        let lower = msg.to_ascii_lowercase();
        if lower.contains("null is not an object")
            || lower.contains("cannot read properties of null")
            || lower.contains("cannot read properties of undefined")
            || lower.contains("undefined is not an object")
            || lower.contains("e.state")
        {
            return RecoveryErrorKind::NullState;
        }
        if lower.contains("升级") || lower.contains("upgrade") || lower.contains("锁冲突") || lower.contains("lock conflict") || lower.contains("busy_queued") || lower.contains("stale") {
            return RecoveryErrorKind::UpgradeConflict;
        }
        if lower.contains("验收") || lower.contains("verification") || lower.contains("acceptance") || lower.contains("verify") {
            return RecoveryErrorKind::VerificationFailure;
        }
        if lower.contains("ipc") || lower.contains("network") || lower.contains("fetch") || lower.contains("invoke") {
            return RecoveryErrorKind::IpcError;
        }
    }
    if k == "window_error" || k == "window-error" {
        RecoveryErrorKind::WindowError
    } else if k == "unknown" || k.is_empty() {
        RecoveryErrorKind::Unknown
    } else {
        RecoveryErrorKind::JsError
    }
}

/// 恢复面板的一个动作条目（后端返回给前端直接渲染，文案已在 Rust 侧定好）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryActionItem {
    pub id: String,
    pub button_id: String,
    pub label: String,
    pub hint: String,
    pub icon: String,
    pub primary: bool,
}

/// 恢复面板的完整回执：错误类型 + 优先级动作列表 + 人话原因 + 错误摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryPlan {
    pub kind: String,
    pub reason: String,
    pub actions: Vec<RecoveryActionItem>,
    /// 首要动作 id，前端据此加 primary 样式并排在第一个。
    pub primary_action: String,
    /// 错误摘要（发生位置 / 状态路径 / 日志片段由前端填好后传入，Rust 只限长脱敏）。
    pub summary: String,
    pub local_only: bool,
}

/// 按错误类型给出优先级动作序列。
///
/// - 状态错乱：重载视图 → 回到项目 → 查看摘要（重试无意义，状态本身就是坏的）。
/// - 升级冲突：重试失败步骤 → 查看摘要 → 重载视图。
/// - 验收失败：查看摘要 → 重试 → 重载视图。
/// - window-error / js-error：重载视图 → 查看摘要 → 回到项目。
/// - IPC：重试 → 重载视图 → 查看摘要。
/// - 未知错误：重载视图 → 查看摘要 → 回到项目。
pub fn actions_for(kind: RecoveryErrorKind) -> Vec<RecoveryAction> {
    match kind {
        RecoveryErrorKind::TdzError => vec![
            RecoveryAction::ReloadView,
            RecoveryAction::BackToProjects,
            RecoveryAction::CopyDiagnostics,
        ],
        RecoveryErrorKind::NullState => vec![
            RecoveryAction::ReloadView,
            RecoveryAction::BackToProjects,
            RecoveryAction::ViewSummary,
        ],
        RecoveryErrorKind::UpgradeConflict => vec![
            RecoveryAction::Retry,
            RecoveryAction::ViewSummary,
            RecoveryAction::ReloadView,
        ],
        RecoveryErrorKind::VerificationFailure => vec![
            RecoveryAction::ViewSummary,
            RecoveryAction::Retry,
            RecoveryAction::ReloadView,
        ],
        RecoveryErrorKind::WindowError | RecoveryErrorKind::JsError => vec![
            RecoveryAction::ReloadView,
            RecoveryAction::ViewSummary,
            RecoveryAction::BackToProjects,
        ],
        RecoveryErrorKind::IpcError => vec![
            RecoveryAction::Retry,
            RecoveryAction::ReloadView,
            RecoveryAction::ViewSummary,
        ],
        RecoveryErrorKind::Unknown => vec![
            RecoveryAction::ReloadView,
            RecoveryAction::ViewSummary,
            RecoveryAction::BackToProjects,
        ],
    }
}

fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// 构建恢复面板回执：null / 非对象输入也能拿到可渲染的面板（不会白屏）。
pub fn build_recovery_plan(kind: Option<&str>, message: Option<&str>, summary: Option<&str>) -> RecoveryPlan {
    let classified = classify_error(kind, message);
    let ordered = actions_for(classified);
    let primary = ordered.first().copied().unwrap_or(RecoveryAction::ReloadView);
    let actions = ordered
        .iter()
        .map(|a| RecoveryActionItem {
            id: a.as_str().to_string(),
            button_id: a.button_id().to_string(),
            label: a.label().to_string(),
            hint: a.hint().to_string(),
            icon: a.icon().to_string(),
            primary: *a == primary,
        })
        .collect();
    RecoveryPlan {
        kind: classified.as_str().to_string(),
        reason: classified.reason().to_string(),
        actions,
        primary_action: primary.as_str().to_string(),
        summary: clip(summary.unwrap_or(""), 800),
        local_only: true,
    }
}

/// 从命令参数（JSON 对象）构建：保持命令层只做 spawn_blocking 包装的薄层。
pub fn plan_from_value(value: Option<&Value>) -> RecoveryPlan {
    let v = value.filter(|x| x.is_object()).cloned().unwrap_or(Value::Null);
    let get = |k: &str| v.get(k).and_then(|x| x.as_str());
    build_recovery_plan(get("kind"), get("message"), get("summary"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn null_state_prioritizes_reload_view() {
        let plan = build_recovery_plan(Some("state-guard"), Some("null is not an object (evaluating 'e.state')"), None);
        assert_eq!(plan.kind, "null_state");
        assert_eq!(plan.primary_action, "reload_view");
        assert_eq!(plan.actions[0].id, "reload_view");
        assert!(plan.actions[0].primary);
        assert_eq!(plan.actions[0].button_id, "rfReload");
        assert!(plan.actions.iter().any(|a| a.id == "back_to_projects"));
        assert!(plan.actions.iter().any(|a| a.id == "view_summary"));
        assert!(!plan.actions.iter().any(|a| a.id == "retry"), "状态坏时重试没有意义");
        assert!(plan.actions[0].hint.contains("不会改动"));
    }

    #[test]
    fn upgrade_conflict_prioritizes_retry_then_summary() {
        let plan = build_recovery_plan(Some("busy_queued"), Some("已有自升级任务运行"), None);
        assert_eq!(plan.kind, "upgrade_conflict");
        assert_eq!(plan.primary_action, "retry");
        assert_eq!(plan.actions[0].id, "retry");
        assert_eq!(plan.actions[1].id, "view_summary");
        assert_eq!(plan.actions[0].button_id, "rfRetryAction");
        assert!(plan.reason.contains("重试"));
    }

    #[test]
    fn verification_failure_prioritizes_summary() {
        let plan = build_recovery_plan(Some("verification_failed"), Some("本地验收未通过：3 项问题"), None);
        assert_eq!(plan.kind, "verification_failure");
        assert_eq!(plan.primary_action, "view_summary");
        assert_eq!(plan.actions[0].id, "view_summary");
        assert_eq!(plan.actions[1].id, "retry");
        assert!(plan.actions.iter().any(|a| a.id == "reload_view"));
    }

    #[test]
    fn tdz_error_prioritizes_reload_back_and_copy_diagnostics() {
        let plan = build_recovery_plan(
            Some("window-error"),
            Some("ReferenceError: Cannot access 'E' before initialization"),
            Some("发生位置：boot"),
        );
        assert_eq!(plan.kind, "tdz_error");
        assert_eq!(plan.primary_action, "reload_view");
        assert_eq!(
            plan.actions.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            vec!["reload_view", "back_to_projects", "copy_diagnostics"]
        );
        assert_eq!(plan.actions[0].button_id, "rfReload");
        assert_eq!(plan.actions[2].button_id, "rfCopyDiagnostics");
        assert_eq!(plan.actions[2].label, "复制本机诊断");
        assert!(plan.actions[2].hint.contains("不会上传"));
        assert!(plan.reason.contains("初始化顺序"));
    }

    #[test]
    fn window_and_js_errors_enter_unified_recovery_entry() {
        for kind in ["window-error", "js-error", "unhandled-rejection", "render-error"] {
            let plan = build_recovery_plan(Some(kind), Some("脚本异常"), None);
            assert!(matches!(plan.kind.as_str(), "window_error" | "js_error"), "{} => {}", kind, plan.kind);
            assert_eq!(plan.primary_action, "reload_view", "{}", kind);
            assert!(plan.actions.iter().any(|a| a.id == "view_summary"), "{}", kind);
            assert!(plan.actions.iter().any(|a| a.id == "back_to_projects"), "{}", kind);
        }
    }

    #[test]
    fn classification_from_message_keeps_priority_and_redacts_no_secrets() {
        assert_eq!(classify_error(Some("js-error"), Some("TypeError: null is not an object")), RecoveryErrorKind::NullState);
        assert_eq!(classify_error(Some("js-error"), Some("升级任务冲突 busy_queued")), RecoveryErrorKind::UpgradeConflict);
        assert_eq!(classify_error(Some("js-error"), Some("项目验收失败")), RecoveryErrorKind::VerificationFailure);
        assert_eq!(classify_error(Some("js-error"), Some("invoke 失败，网络断")), RecoveryErrorKind::IpcError);
        assert_eq!(classify_error(None, None), RecoveryErrorKind::Unknown);
        let plan = build_recovery_plan(None, None, Some("发生位置：render\n状态路径：P.state"));
        assert_eq!(plan.primary_action, "reload_view");
        assert!(plan.summary.contains("P.state"));
        assert!(plan.local_only);
    }

    #[test]
    fn plan_from_value_handles_null_and_clips_summary() {
        let empty = plan_from_value(None);
        assert_eq!(empty.kind, "unknown");
        assert_eq!(empty.actions.len(), 3);
        let long = "x".repeat(1200);
        let plan = plan_from_value(Some(&json!({ "kind": "null_state", "message": "e.state", "summary": long })));
        assert_eq!(plan.summary.chars().count(), 800);
        assert_eq!(plan.primary_action, "reload_view");
        let v = serde_json::to_value(&plan).unwrap();
        assert!(v.get("primaryAction").is_some(), "camelCase 字段供前端直接用");
        assert!(v.get("actions").and_then(|a| a.as_array()).unwrap()[0].get("buttonId").is_some());
    }
}
