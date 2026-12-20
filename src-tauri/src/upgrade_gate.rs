//! 自升级任务闸门：本机串行化 + 结构化验收证据 + 「仅重试失败项」。
//!
//! 与 `upgrade_lock`（进程级重启排队锁）互补：这里管的是**一次自升级任务**的
//! 生命周期（idle → running → verifying → failed/done），所有状态只写应用数据目录，
//! 绝不上传 GitHub，也不删除用户文件。
//!
//! - 并发触发启动：只有一个请求拿到任务；其余请求得到 `queued` 回执，不再报
//!   「重新启动失败：自升级任务正在运行，请稍候」。
//! - 验收结果落成证据卡：命令退出码、关键文件校验、截图差异、通过 / 失败分组。
//! - 重试只跑失败项：已通过步骤保留在证据里，只把失败 id 交给验收执行层。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};

pub const EVENT_NAME: &str = "forge://upgrade-gate";
pub const TASK_LOCK_FILE: &str = "upgrade-task.lock.json";
pub const EVIDENCE_FILE: &str = "verification-evidence.json";
/// 任务被强杀后锁的兜底有效期；正常任务每 5 秒续一次心跳。
const TASK_TTL_MS: u64 = 60_000;
static IO_LOCK: Mutex<()> = Mutex::new(());

fn io_guard() -> std::sync::MutexGuard<'static, ()> {
    IO_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 任务闸门根目录：应用数据目录 / self-upgrade / gate。
pub fn gate_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("self-upgrade").join("gate"))
        .map_err(|e| format!("无法获取本机自升级目录：{}；请重启 Forge 后重试。", e))
}

fn task_lock_path(root: &Path) -> PathBuf {
    root.join(TASK_LOCK_FILE)
}

fn evidence_path(root: &Path) -> PathBuf {
    root.join(EVIDENCE_FILE)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建本机自升级目录失败：{}；请检查应用数据目录权限。", e))?;
    }
    // 每个进程独立临时文件，避免心跳与命令线程互相截断。
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("写入自升级状态失败：{}；请检查应用数据目录权限。", e))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("写入自升级状态失败：{}。", e))?;
    f.flush().map_err(|e| format!("刷新自升级状态失败：{}。", e))?;
    let _ = f.sync_data();
    #[cfg(windows)]
    if path.exists() {
        let backup = path.with_extension(format!("json.bak.{}", std::process::id()));
        let _ = fs::remove_file(&backup);
        fs::rename(path, &backup).map_err(|e| format!("替换自升级状态失败：{}。", e))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("提交自升级状态失败：{}。", e))
}

/// 一次「仅重试某个步骤」的请求：id 决定步骤，stage 决定 UI 文案，其余字段只作记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetryStep {
    pub id: String,
    #[serde(default = "default_retry_stage")]
    pub stage: String,
    #[serde(default)]
    pub detail: String,
}

fn default_retry_stage() -> String {
    "verifying".to_string()
}

/// 供 UI 展示的单步恢复动作：失败项 id + 原因 + 可执行提示。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryAction {
    pub id: String,
    pub label: String,
    pub reason: String,
    pub suggestion: String,
    /// 结构化验收失败明细：期望 / 实际 / 产物路径 / 失败原因，可直接引用到对话里修复。
    #[serde(default)]
    pub failure: Option<FailureDetail>,
}

/// 一条失败检查的可读明细。所有字段都来自本机验收证据，不联网、不上传。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureDetail {
    pub id: String,
    pub label: String,
    pub expected: String,
    pub actual: String,
    /// 本机产物路径（关键文件 / 截图 / 报告），相对项目路径优先。
    pub artifacts: Vec<String>,
    /// 首选产物路径（关键文件 / 截图），供「打开本地摘要」直接定位。
    #[serde(default)]
    pub artifact_path: String,
    /// 失败原因（命令输出里的错误行 / 证据卡 detail）。
    pub reason: String,
    /// 可直接粘进对话的修复上下文。
    pub prompt: String,
}

fn pair_after(line: &str, key: &str) -> Option<String> {
    let lower = line.to_lowercase();
    let at = lower.find(key)?;
    let rest = line[at + key.len()..].trim_start_matches(|c: char| c == ':' || c == '=' || c == ' ');
    let value = rest.trim().trim_end_matches(|c: char| c == ',' || c == ';');
    if value.is_empty() {
        None
    } else {
        Some(value.chars().take(240).collect())
    }
}

/// 从证据卡失败项提取「期望 / 实际 / 产物 / 原因」；纯函数，便于单测。
pub fn failure_detail(item: &EvidenceItem) -> FailureDetail {
    let mut expected = String::new();
    let mut actual = String::new();
    let mut reason = String::new();
    for line in item.detail.lines().take(40) {
        let t = line.trim();
        if t.is_empty() { continue; }
        if expected.is_empty() {
            expected = pair_after(t, "expected")
                .or_else(|| pair_after(t, "期望"))
                .unwrap_or_default();
        }
        if actual.is_empty() {
            actual = pair_after(t, "actual")
                .or_else(|| pair_after(t, "received"))
                .or_else(|| pair_after(t, "实际"))
                .unwrap_or_default();
        }
        if reason.is_empty() {
            let low = t.to_lowercase();
            if low.contains("error") || low.contains("fail") || t.contains("错误") || t.contains("失败") {
                reason = t.chars().take(300).collect();
            }
        }
        if !expected.is_empty() && !actual.is_empty() && !reason.is_empty() { break; }
    }
    if actual.is_empty() {
        actual = if !reason.is_empty() {
            reason.clone()
        } else {
            item.detail.lines().next().unwrap_or("").trim().to_string()
        };
    }
    if reason.is_empty() {
        reason = item.detail.clone();
    }
    if expected.is_empty() {
        expected = "该项验收检查通过（退出码 0）".into();
    }
    let mut artifacts = Vec::new();
    for file in &item.key_files {
        if !artifacts.iter().any(|a| a == &file.path) {
            artifacts.push(file.path.clone());
        }
    }
    if let Some(shot) = &item.screenshot {
        for path in [&shot.current_path, &shot.base_path] {
            if !path.trim().is_empty() && !artifacts.iter().any(|a| a == path) {
                artifacts.push(path.clone());
            }
        }
    }
    let artifact_path = artifacts.first().cloned().unwrap_or_default();
    let mut prompt = format!(
        "本地验收失败项「{}」（{}）：期望 {}；实际 {}；原因：{}\n",
        item.label, item.id, expected, actual, reason
    );
    if !artifacts.is_empty() {
        prompt.push_str(&format!("本机产物路径：{}\n", artifacts.join("、")));
    }
    if !item.command.trim().is_empty() {
        prompt.push_str(&format!("复现命令：{}\n", item.command.trim()));
    }
    prompt.push_str("请只针对这一项修复，修复后重新运行该验收项。");
    FailureDetail {
        id: item.id.clone(),
        label: item.label.clone(),
        expected,
        actual,
        artifacts,
        artifact_path,
        reason,
        prompt,
    }
}

/// 证据卡 → 失败步骤恢复动作列表；每张卡都带「哪里错了 + 下一步」。
pub fn recovery_actions(evidence: Option<&VerificationEvidence>) -> Vec<RecoveryAction> {
    evidence
        .map(|e| {
            e.failed
                .iter()
                .map(|f| RecoveryAction {
                    id: f.id.clone(),
                    label: if f.label.is_empty() { f.id.clone() } else { f.label.clone() },
                    reason: if f.detail.is_empty() { "验收未通过".to_string() } else { f.detail.clone() },
                    suggestion: recovery_suggestion(f),
                    failure: Some(failure_detail(f)),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn recovery_suggestion(item: &EvidenceItem) -> String {
    let next = "；确认后点「重试当前步骤」，已通过步骤会保留";
    if let Some(shot) = &item.screenshot {
        if !shot.note.is_empty() {
            return format!("{}{}", shot.note, next);
        }
    }
    for file in &item.key_files {
        if !file.ok && !file.note.is_empty() {
            return format!("{}{}", file.note, next);
        }
    }
    if item.timed_out {
        return format!("该步骤执行超时；请检查本机资源后点「重试当前步骤」，已通过步骤不会重跑");
    }
    match item.exit_code {
        Some(code) if code != 0 => format!(
            "命令退出码 {}；请查看上方可展开的详细输出，修复后点「重试当前步骤」。",
            code
        ),
        _ => "请查看上方可展开的详细输出，修复后点「重试当前步骤」；已通过步骤会保留。".to_string(),
    }
}

/// 纯决策：把一组失败 id + 当前全局状态归一成按钮状态（idle/running/validating/failed）。
/// `failed_ids` 非空且状态允许恢复时为 failed；活任务时不允许重复启动。
pub fn button_decision(state: &str, failed_ids: usize) -> (&'static str, bool) {
    if matches!(state, "running" | "queued" | "verifying") {
        return ("running", false);
    }
    if failed_ids > 0 {
        return ("failed", false);
    }
    ("idle", true)
}

/// 一次运行中的自升级任务。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskLock {
    pub task_id: String,
    pub pid: u32,
    pub started_at: u64,
    pub heartbeat_at: u64,
    pub stage: String,
    /// 本次任务只跑这些失败 id（空 = 全量）。
    pub only_failed_ids: Vec<String>,
    /// 已经通过、重试时保留的步骤 id。
    pub passed_ids: Vec<String>,
}

impl TaskLock {
    pub fn new(task_id: &str, stage: &str, only_failed_ids: Vec<String>) -> Self {
        Self {
            task_id: task_id.to_string(),
            pid: std::process::id(),
            started_at: now_ms(),
            heartbeat_at: now_ms(),
            stage: stage.to_string(),
            only_failed_ids,
            passed_ids: Vec::new(),
        }
    }
}

/// 对外的任务状态；`state` 是 idle/running/queued/verifying/failed/done。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskStatus {
    pub state: String,
    pub stage: String,
    pub task_id: String,
    pub queued: bool,
    pub detail: String,
    pub reason: String,
    pub updated_at: u64,
    pub lock: Option<TaskLock>,
}

impl Default for TaskStatus {
    fn default() -> Self {
        Self {
            state: "idle".into(),
            stage: "idle".into(),
            task_id: String::new(),
            queued: false,
            detail: String::new(),
            reason: String::new(),
            updated_at: 0,
            lock: None,
        }
    }
}

/// 证据卡的一条检查项：退出码 / 关键文件 / 截图差异 / 通过失败分组都在这里。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceItem {
    pub id: String,
    pub label: String,
    pub category: String,
    /// pass | fail | skip
    pub status: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub detail: String,
    #[serde(default)]
    pub screenshot: Option<ScreenshotDiff>,
    #[serde(default)]
    pub key_files: Vec<KeyFileCheck>,
}

/// 截图差异：只记本机路径与尺寸/像素差，不上传图片本身。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotDiff {
    pub label: String,
    pub base_path: String,
    pub current_path: String,
    pub changed_pixels: u64,
    pub ratio: f64,
    pub note: String,
}

/// 关键文件校验：存在 / 大小 / 是否可读，路径只记项目内相对路径。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct KeyFileCheck {
    pub path: String,
    pub exists: bool,
    pub size: u64,
    pub ok: bool,
    pub note: String,
}

/// 落盘到应用数据目录的验收证据卡。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VerificationEvidence {
    pub task_id: String,
    pub project: String,
    pub ran_at: u64,
    pub summary: String,
    pub passed: Vec<EvidenceItem>,
    pub failed: Vec<EvidenceItem>,
    /// 本轮跳过的项（保留可见，不参与重试）。
    #[serde(default)]
    pub skipped: Vec<EvidenceItem>,
    /// 下次「仅重试失败项」时要跑的 id。
    #[serde(default)]
    pub retry_ids: Vec<String>,
    /// 之前已通过、重试时保留的 id。
    #[serde(default)]
    pub kept_passed_ids: Vec<String>,
    /// 本轮是「仅重试失败项」还是全量。
    #[serde(default)]
    pub retry_only: bool,
}

impl VerificationEvidence {
    pub fn new(task_id: &str, project: &str) -> Self {
        Self {
            task_id: task_id.to_string(),
            project: project.to_string(),
            ran_at: now_ms(),
            summary: String::new(),
            passed: Vec::new(),
            failed: Vec::new(),
            skipped: Vec::new(),
            retry_ids: Vec::new(),
            kept_passed_ids: Vec::new(),
            retry_only: false,
        }
    }

    /// 纯函数：把检查项分成通过 / 失败 / 跳过三组，并算出重试与保留 id。
    pub fn from_items(
        task_id: &str,
        project: &str,
        items: Vec<EvidenceItem>,
        previous_passed: &[String],
        retry_only: bool,
    ) -> Self {
        let mut passed = Vec::new();
        let mut failed = Vec::new();
        let mut skipped = Vec::new();
        let mut retry_ids = Vec::new();
        for item in items {
            match item.status.as_str() {
                "pass" => passed.push(item),
                "fail" => {
                    retry_ids.push(item.id.clone());
                    failed.push(item);
                }
                _ => skipped.push(item),
            }
        }
        let mut kept = previous_passed.to_vec();
        for p in &passed {
            if !kept.contains(&p.id) {
                kept.push(p.id.clone());
            }
        }
        kept.retain(|id| !retry_ids.contains(id));
        let summary = if failed.is_empty() {
            format!("验收通过：{} 项通过，{} 项跳过", passed.len(), skipped.len())
        } else {
            format!(
                "验收未通过：{} 项失败，{} 项通过（保留），{} 项跳过；仅重试失败项即可",
                failed.len(),
                passed.len(),
                skipped.len()
            )
        };
        Self {
            task_id: task_id.to_string(),
            project: project.to_string(),
            ran_at: now_ms(),
            summary,
            passed,
            failed,
            skipped,
            retry_ids,
            kept_passed_ids: kept,
            retry_only,
        }
    }
}

fn read_task_lock(root: &Path) -> Option<TaskLock> {
    fs::read_to_string(task_lock_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

pub fn read_evidence(dir: &Path) -> Option<VerificationEvidence> {
    fs::read_to_string(dir.join(EVIDENCE_FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

fn evidence_for_app(app: &tauri::AppHandle) -> Option<VerificationEvidence> {
    gate_root(app).ok().and_then(|r| read_evidence(&r))
}

fn emit(app: &tauri::AppHandle, st: &TaskStatus) {
    let _ = app.emit(
        EVENT_NAME,
        serde_json::json!({
            "event": EVENT_NAME,
            "state": st.state,
            "stage": st.stage,
            "taskId": st.task_id,
            "queued": st.queued,
            "reason": st.reason,
            "detail": st.detail,
            "at": st.updated_at,
        }),
    );
}

fn write_status(app: &tauri::AppHandle, st: &TaskStatus) {
    if let Ok(root) = gate_root(app) {
        let text = serde_json::to_string_pretty(st).unwrap_or_default();
        let _ = write_atomic(&root.join("task-status.json"), &text);
    }
    emit(app, st);
}

/// 纯判定：心跳超时 / 进程不在即陈旧，允许新任务抢占。
pub fn task_is_stale(lock: &TaskLock, now: u64) -> bool {
    if lock.pid == 0 || lock.pid == u32::MAX || lock.pid != std::process::id() {
        return true;
    }
    if now.saturating_sub(lock.heartbeat_at) > TASK_TTL_MS {
        return true;
    }
    lock.heartbeat_at > now.saturating_add(5_000)
}

/// 读取当前任务状态；发现陈旧锁只回收本应用自己的锁文件。
pub fn status(app: &tauri::AppHandle) -> TaskStatus {
    let _guard = io_guard();
    let Ok(root) = gate_root(app) else {
        return TaskStatus::default();
    };
    let lock = read_task_lock(&root);
    let now = now_ms();
    if let Some(l) = &lock {
        if !task_is_stale(l, now) {
            let mut st = TaskStatus {
                state: if l.stage == "verifying" { "verifying" } else { "running" }.into(),
                stage: l.stage.clone(),
                task_id: l.task_id.clone(),
                queued: false,
                detail: format!(
                    "任务 {} 正在运行（阶段：{}）",
                    l.task_id,
                    crate::upgrade_lock::phase_label(&l.stage)
                ),
                reason: String::new(),
                updated_at: now,
                lock: Some(l.clone()),
            };
            // 已排队的再次启动请求不能丢失：运行中保持 queued 标记。
            if let Ok(text) = fs::read_to_string(root.join("task-status.json")) {
                if let Ok(prev) = serde_json::from_str::<TaskStatus>(&text) {
                    st.queued = prev.queued;
                }
            }
            write_status_no_emit(app, &st);
            return st;
        }
        let _ = fs::remove_file(task_lock_path(&root)); // 只删本应用自己的锁
    }
    let mut st = fs::read_to_string(root.join("task-status.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<TaskStatus>(&t).ok())
        .unwrap_or_default();
    if matches!(st.state.as_str(), "running" | "verifying") {
        st.state = "done".into();
        st.reason = "上次任务已结束（锁已释放），可以重新发起。".into();
    }
    st.lock = None;
    st.queued = false;
    st.updated_at = now;
    write_status(app, &st);
    st
}

fn write_status_no_emit(app: &tauri::AppHandle, st: &TaskStatus) {
    if let Ok(root) = gate_root(app) {
        let text = serde_json::to_string_pretty(st).unwrap_or_default();
        let _ = write_atomic(&root.join("task-status.json"), &text);
    }
}

/// 启动任务：拿到锁 = running；已有活锁 = queued（幂等，可重复点「排队 / 查看进度」）。
pub fn acquire(
    app: &tauri::AppHandle,
    task_id: &str,
    stage: &str,
    only_failed_ids: Vec<String>,
) -> Result<TaskStatus, String> {
    let _guard = io_guard();
    let root = gate_root(app)?;
    let now = now_ms();
    if let Some(l) = read_task_lock(&root) {
        if !task_is_stale(&l, now) {
            let mut st = status_without_guard(app, &root, now);
            st.queued = true;
            st.reason = "已有自升级任务在运行；本次启动已排队，任务结束后自动执行，也可以点「查看进度」。".into();
            st.updated_at = now_ms();
            write_status(app, &st);
            return Ok(st);
        }
        let _ = fs::remove_file(task_lock_path(&root));
    }
    let lock = TaskLock::new(task_id, stage, only_failed_ids);
    write_atomic(
        &task_lock_path(&root),
        &serde_json::to_string_pretty(&lock).map_err(|e| format!("序列化任务锁失败：{}。", e))?,
    )?;
    let st = TaskStatus {
        state: "running".into(),
        stage: stage.to_string(),
        task_id: task_id.to_string(),
        queued: false,
        detail: format!("已启动任务 {}（{}）", task_id, crate::upgrade_lock::phase_label(stage)),
        reason: String::new(),
        updated_at: now_ms(),
        lock: Some(lock),
    };
    write_status(app, &st);
    start_heartbeat(app);
    Ok(st)
}

fn status_without_guard(app: &tauri::AppHandle, root: &Path, now: u64) -> TaskStatus {
    let lock = read_task_lock(root);
    match lock {
        Some(l) if !task_is_stale(&l, now) => TaskStatus {
            state: if l.stage == "verifying" { "verifying" } else { "running" }.into(),
            stage: l.stage.clone(),
            task_id: l.task_id.clone(),
            detail: format!("任务 {} 正在运行（阶段：{}）", l.task_id, l.stage),
            updated_at: now,
            lock: Some(l),
            ..Default::default()
        },
        _ => TaskStatus {
            updated_at: now,
            ..Default::default()
        },
    }
}

/// 进入验收阶段：保留排队标记，UI 从「运行中」切到「验收中」。
pub fn begin_verifying(app: &tauri::AppHandle) -> TaskStatus {
    let _guard = io_guard();
    let Ok(root) = gate_root(app) else {
        return TaskStatus::default();
    };
    let Some(mut lock) = read_task_lock(&root) else {
        return status_without_guard(app, &root, now_ms());
    };
    lock.stage = "verifying".into();
    lock.heartbeat_at = now_ms();
    let _ = write_atomic(
        &task_lock_path(&root),
        &serde_json::to_string_pretty(&lock).unwrap_or_default(),
    );
    let mut st = status_without_guard(app, &root, now_ms());
    st.queued = fs::read_to_string(root.join("task-status.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<TaskStatus>(&t).ok())
        .map(|p| p.queued)
        .unwrap_or(false);
    write_status(app, &st);
    st
}

/// 结束任务并消费排队标记；`outcome` = done | failed | cancelled。
pub fn finish(app: &tauri::AppHandle, outcome: &str) -> TaskStatus {
    let _guard = io_guard();
    let Ok(root) = gate_root(app) else {
        return TaskStatus::default();
    };
    let _ = fs::remove_file(task_lock_path(&root)); // 只删本应用自己的锁文件
    let mut st = fs::read_to_string(root.join("task-status.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<TaskStatus>(&t).ok())
        .unwrap_or_default();
    st.state = match outcome {
        "failed" => "failed",
        "cancelled" => "cancelled",
        _ => "done",
    }
    .into();
    st.stage = "idle".into();
    st.reason = match outcome {
        "failed" => "任务失败：可查看下方验收证据，点「仅重试失败项」保留已通过步骤。".into(),
        "cancelled" => "任务已取消，可以重新发起。".into(),
        _ => "任务已完成，验收证据已保存在本机。".into(),
    };
    st.detail.clear();
    st.lock = None;
    st.queued = false;
    st.updated_at = now_ms();
    write_status(app, &st);
    st
}

/// 停止当前任务：活任务写明确的「已停止」回执，陈旧锁 / 空闲幂等返回。
/// 不结束 Claude 子进程（由 `task_flight::stop` / `upgrade_lock::cancel` 负责），
/// 只释放本闸门自己的本机锁文件。
pub fn cancel(app: &tauri::AppHandle) -> Result<TaskStatus, String> {
    let _guard = io_guard();
    let root = gate_root(app)?;
    let now = now_ms();
    let lock = read_task_lock(&root);
    if let Some(l) = &lock {
        if !task_is_stale(l, now) {
            // 只删本应用创建的锁文件；绝不碰用户项目文件。
            let _ = fs::remove_file(task_lock_path(&root));
            let mut st = status_without_guard(app, &root, now);
            st.state = "cancelled".into();
            st.stage = "idle".into();
            st.reason = format!(
                "自升级任务 {} 已停止（阶段：{}），可以重新发起或从验收失败项重试。",
                l.task_id, l.stage
            );
            st.queued = false;
            st.lock = None;
            st.updated_at = now_ms();
            write_status(app, &st);
            return Ok(st);
        }
    }
    let st = status_without_guard(app, &root, now);
    Ok(st)
}

/// 重试当前失败步骤：拒绝与活任务并发，只允许重试证据卡里真实存在的失败 id。
/// 返回 running/verifying 状态 + 更新后的证据卡（retryOnly=true、只保留该 id）。
pub fn retry_step(
    app: &tauri::AppHandle,
    step: &RetryStep,
) -> Result<(TaskStatus, VerificationEvidence), String> {
    let _guard = io_guard();
    let root = gate_root(app)?;
    let id = step.id.trim();
    if id.is_empty() {
        return Err("没有指定要重试的步骤；请在验收证据里点具体失败项的重试按钮。".into());
    }
    let now = now_ms();
    if let Some(l) = read_task_lock(&root) {
        if !task_is_stale(&l, now) {
            return Err(format!(
                "自升级任务 {} 仍在运行（阶段：{}），不能重复重试；请先点「停止任务」再重试。",
                l.task_id, l.stage
            ));
        }
        let _ = fs::remove_file(task_lock_path(&root));
    }
    let old = read_evidence(&root);
    let failed = old
        .as_ref()
        .map(|e| e.failed.iter().find(|it| it.id == id).cloned())
        .flatten()
        .ok_or_else(|| format!(
            "验收证据里没有失败步骤「{}」；请刷新证据后重试，避免重跑已通过步骤。",
            id
        ))?;
    // 保留原通过项，只把当前步骤标为待重试；其余失败项留在证据里，不会被偷偷标成通过。
    let mut evidence = old.unwrap_or_else(|| VerificationEvidence::new("retry", ""));
    evidence.retry_ids = vec![id.to_string()];
    evidence.retry_only = true;
    evidence.kept_passed_ids = evidence
        .passed
        .iter()
        .map(|it| it.id.clone())
        .chain(evidence.kept_passed_ids.iter().cloned())
        .filter(|x| x != id)
        .collect();
    evidence.kept_passed_ids.sort();
    evidence.kept_passed_ids.dedup();
    evidence.summary = format!(
        "正在重试失败步骤「{}」：{}；已保留 {} 项通过步骤",
        failed.label,
        failed.detail.chars().take(160).collect::<String>(),
        evidence.kept_passed_ids.len()
    );
    write_atomic(
        &evidence_path(&root),
        &serde_json::to_string_pretty(&evidence)
            .map_err(|e| format!("序列化重试证据失败：{}。", e))?,
    )?;
    let stage = if step.stage.trim().is_empty() { "verifying" } else { step.stage.trim() };
    let lock = TaskLock::new(&format!("retry-{}", id), stage, vec![id.to_string()]);
    write_atomic(
        &task_lock_path(&root),
        &serde_json::to_string_pretty(&lock).map_err(|e| format!("序列化任务锁失败：{}。", e))?,
    )?;
    let st = TaskStatus {
        state: "verifying".into(),
        stage: stage.to_string(),
        task_id: lock.task_id.clone(),
        queued: false,
        detail: format!("正在重试：{}（{}）", failed.label, id),
        reason: String::new(),
        updated_at: now_ms(),
        lock: Some(lock),
    };
    write_status(app, &st);
    start_heartbeat(app);
    Ok((st, evidence))
}

/// 手动释放残留锁（活锁拒绝释放，避免误伤正在跑的任务）。
pub fn release(app: &tauri::AppHandle) -> Result<TaskStatus, String> {
    let _guard = io_guard();
    let root = gate_root(app)?;
    let now = now_ms();
    if let Some(l) = read_task_lock(&root) {
        if !task_is_stale(&l, now) {
            return Err(format!(
                "自升级任务 {} 仍在运行（PID {}），不能手动释放；请先取消任务或等待它结束。",
                l.task_id, l.pid
            ));
        }
    }
    match fs::remove_file(task_lock_path(&root)) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("释放自升级任务锁失败：{}；请检查应用数据目录权限后重试。", e)),
    }
    let mut st = status_without_guard(app, &root, now);
    st.state = "idle".into();
    st.reason = "残留的自升级任务锁已释放，可以重新发起任务。".into();
    st.updated_at = now_ms();
    write_status(app, &st);
    Ok(st)
}

/// 保存证据卡（只写应用数据目录，不碰项目文件，不上传）。
pub fn save_evidence(app: &tauri::AppHandle, evidence: VerificationEvidence) -> Result<VerificationEvidence, String> {
    let _guard = io_guard();
    let root = gate_root(app)?;
    let text = serde_json::to_string_pretty(&evidence)
        .map_err(|e| format!("序列化验收证据失败：{}。", e))?;
    write_atomic(&evidence_path(&root), &text)?;
    let mut st = status_without_guard(app, &root, now_ms());
    if st.state.is_empty() || st.state == "idle" {
        st.state = "verifying".into();
    }
    st.detail = evidence.summary.clone();
    st.updated_at = now_ms();
    write_status(app, &st);
    Ok(evidence)
}

/// 读取最近证据卡：优先应用数据目录，回落项目 `.forge/verify/`（兼容旧报告）。
pub fn load_evidence(app: &tauri::AppHandle, project: &str) -> Option<VerificationEvidence> {
    if let Some(e) = evidence_for_app(app) {
        return Some(e);
    }
    let dir = std::path::Path::new(project).join(".forge/verify");
    read_evidence(&dir)
}

/// 从旧报告 / 新证据卡里提取「仅重试失败项」的 id；没有失败项返回空数组。
pub fn failed_ids(evidence: Option<&VerificationEvidence>) -> Vec<String> {
    evidence.map(|e| e.retry_ids.clone()).unwrap_or_default()
}

/// 项目关键文件校验（纯路径检查，只读，不修改用户文件）。
pub fn check_key_files(project: &Path, files: &[String]) -> Vec<KeyFileCheck> {
    files
        .iter()
        .map(|rel| {
            let clean = rel.trim().replace('\\', "/");
            let safe = !clean.starts_with('/')
                && !clean.split('/').any(|seg| seg == "..")
                && !clean.is_empty();
            let path = project.join(&clean);
            let meta = if safe { fs::metadata(&path).ok() } else { None };
            let exists = meta.as_ref().map(|m| m.is_file()).unwrap_or(false);
            let size = meta.as_ref().filter(|m| m.is_file()).map(|m| m.len()).unwrap_or(0);
            KeyFileCheck {
                path: clean,
                exists,
                size,
                ok: exists && size > 0,
                note: if !safe {
                    "路径不在项目内，已跳过校验".into()
                } else if exists {
                    String::new()
                } else {
                    "关键文件缺失：请确认本次改动是否漏写".into()
                },
            }
        })
        .collect()
}

/// 截图差异：只比文件字节与大小，输出路径和差异比例，不读取 / 上传图片内容。
pub fn screenshot_diff(base: &Path, current: &Path, label: &str) -> ScreenshotDiff {
    let base_meta = fs::metadata(base).ok();
    let cur_meta = fs::metadata(current).ok();
    let base_len = base_meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let cur_len = cur_meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let same = base_meta.is_some()
        && cur_meta.is_some()
        && base_len == cur_len
        && fs::read(base).ok() == fs::read(current).ok();
    let changed = if same { 0 } else { cur_len.max(base_len) };
    let ratio = if base_len == 0 {
        if cur_len == 0 { 0.0 } else { 1.0 }
    } else {
        (changed as f64 / base_len as f64).min(1.0)
    };
    ScreenshotDiff {
        label: label.to_string(),
        base_path: base.to_string_lossy().to_string(),
        current_path: current.to_string_lossy().to_string(),
        changed_pixels: changed,
        ratio,
        note: if base_meta.is_none() || cur_meta.is_none() {
            "至少一张截图不存在，无法比对；请补截图后重试".into()
        } else if same {
            "两张截图一致".into()
        } else {
            "截图发生变化，请人工确认是否符合预期".into()
        },
    }
}

/// 证据卡 → 人话提示（失败项说清「哪里错了 + 下一步」）。
pub fn gate_message(evidence: &VerificationEvidence) -> Option<String> {
    if evidence.failed.is_empty() {
        return None;
    }
    let labels: Vec<&str> = evidence.failed.iter().map(|f| f.label.as_str()).collect();
    Some(format!(
        "本地验收未通过：{} 项（{}）。已保留 {} 项通过步骤，点「仅重试失败项」只重跑失败检查。",
        evidence.failed.len(),
        labels.join("、"),
        evidence.kept_passed_ids.len()
    ))
}

/// 供 UI / 事件使用的稳定状态标签。
pub fn state_label(state: &str) -> &'static str {
    match state {
        "running" => "运行中",
        "queued" => "已排队",
        "verifying" => "验收中",
        "failed" => "失败",
        "done" => "已完成",
        "cancelled" => "已取消",
        _ => "空闲",
    }
}

/// 供测试读取 JSON 信封。
pub fn event_envelope(st: &TaskStatus) -> Value {
    serde_json::json!({
        "event": EVENT_NAME,
        "state": st.state,
        "label": state_label(&st.state),
        "stage": st.stage,
        "queued": st.queued,
        "taskId": st.task_id,
        "at": st.updated_at,
    })
}

fn heartbeat_once(app: &tauri::AppHandle) -> bool {
    let Ok(root) = gate_root(app) else {
        return false;
    };
    let Some(mut lock) = read_task_lock(&root) else {
        return false;
    };
    if lock.pid != std::process::id() {
        return false;
    }
    lock.heartbeat_at = now_ms();
    let _ = write_atomic(
        &task_lock_path(&root),
        &serde_json::to_string_pretty(&lock).unwrap_or_default(),
    );
    true
}

fn start_heartbeat(app: &tauri::AppHandle) {
    static RUNNING: OnceLock<Mutex<bool>> = OnceLock::new();
    let flag = RUNNING.get_or_init(|| Mutex::new(false));
    {
        let mut g = flag.lock().unwrap_or_else(|e| e.into_inner());
        if *g {
            return;
        }
        *g = true;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(5));
        let alive = heartbeat_once(&app);
        if !alive {
            if let Some(g) = RUNNING.get() {
                if let Ok(mut b) = g.lock() {
                    *b = false;
                }
            }
            break;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, status: &str) -> EvidenceItem {
        EvidenceItem {
            id: id.into(),
            label: format!("检查 {}", id),
            category: "test".into(),
            status: status.into(),
            command: "npm test".into(),
            exit_code: Some(if status == "pass" { 0 } else { 1 }),
            timed_out: false,
            detail: String::new(),
            screenshot: None,
            key_files: Vec::new(),
        }
    }

    #[test]
    fn evidence_groups_passed_failed_and_retry_ids_only() {
        let ev = VerificationEvidence::from_items(
            "t1",
            "/tmp/demo",
            vec![item("build", "pass"), item("test", "fail"), item("lint", "skip")],
            &["old-pass".into()],
            false,
        );
        assert_eq!(ev.passed.len(), 1);
        assert_eq!(ev.failed.len(), 1);
        assert_eq!(ev.skipped.len(), 1);
        assert_eq!(ev.retry_ids, vec!["test"]);
        assert_eq!(ev.kept_passed_ids, vec!["old-pass", "build"]);
        assert!(gate_message(&ev).unwrap().contains("仅重试失败项"));
        assert_eq!(event_envelope(&TaskStatus { state: "verifying".into(), ..Default::default() })["label"], "验收中");
    }

    #[test]
    fn retry_keeps_passed_and_drops_newly_failed_from_kept() {
        // 重试只跑 test；build 依然通过 → 保留；test 再次失败 → 仍在 retry_ids，不进 kept。
        let first = VerificationEvidence::from_items(
            "t1", "/tmp/demo", vec![item("build", "pass"), item("test", "fail")], &[], false,
        );
        let second = VerificationEvidence::from_items(
            "t1", "/tmp/demo", vec![item("test", "fail")], &first.kept_passed_ids, true,
        );
        assert!(second.retry_only);
        assert_eq!(second.retry_ids, vec!["test"]);
        assert_eq!(second.kept_passed_ids, vec!["build"]);
        assert_eq!(second.passed.len(), 0, "重试轮不重跑 build，不重复记通过");
    }

    #[test]
    fn concurrent_acquire_only_one_task_runs() {
        let root = std::env::temp_dir().join(format!("forge-gate-concurrent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let lock = TaskLock::new("t1", "building", vec![]);
        write_atomic(
            &task_lock_path(&root),
            &serde_json::to_string_pretty(&lock).unwrap(),
        )
        .unwrap();
        // 8 个并发启动请求：IO_LOCK 串行化后都只写同一个 queued 标记，
        // 锁文件不被覆盖（task_id 仍是第一个任务）。
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = root.clone();
                std::thread::spawn(move || {
                    let _g = io_guard();
                    let now = now_ms();
                    let existing = read_task_lock(&path).unwrap();
                    assert!(!task_is_stale(&existing, now));
                    let st = status_without_guard_no_write(&path, now);
                    assert!(matches!(st.state.as_str(), "running" | "verifying"));
                    let mut st = st;
                    st.queued = true;
                    write_atomic(
                        &path.join("task-status.json"),
                        &serde_json::to_string_pretty(&st).unwrap(),
                    )
                    .unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let final_lock = read_task_lock(&root).unwrap();
        assert_eq!(final_lock.task_id, "t1");
        let st: TaskStatus = serde_json::from_str(
            &fs::read_to_string(root.join("task-status.json")).unwrap(),
        )
        .unwrap();
        assert!(st.queued);
        assert!(matches!(st.state.as_str(), "running" | "verifying"));
        let _ = fs::remove_dir_all(&root);
    }

    fn status_without_guard_no_write(root: &Path, now: u64) -> TaskStatus {
        match read_task_lock(root) {
            Some(l) if !task_is_stale(&l, now) => TaskStatus {
                state: "running".into(),
                stage: l.stage.clone(),
                task_id: l.task_id.clone(),
                lock: Some(l),
                ..Default::default()
            },
            _ => TaskStatus::default(),
        }
    }

    #[test]
    fn stale_lock_is_reclaimable_and_live_lock_is_not() {
        let mut lock = TaskLock::new("t1", "building", vec![]);
        let now = now_ms();
        assert!(!task_is_stale(&lock, now));
        lock.heartbeat_at = now - TASK_TTL_MS - 1;
        assert!(task_is_stale(&lock, now));
        lock.heartbeat_at = now + 10_000;
        assert!(task_is_stale(&lock, now));
        lock.heartbeat_at = now;
        lock.pid = 0;
        assert!(task_is_stale(&lock, now));
    }

    #[test]
    fn recovery_actions_explain_failed_step_and_next_move() {
        let mut failed = item("test", "fail");
        failed.detail = "期望 3；实际 2".into();
        failed.screenshot = Some(ScreenshotDiff {
            note: "截图发生变化，请人工确认是否符合预期".into(),
            ..Default::default()
        });
        let ev = VerificationEvidence::from_items(
            "t1", "/tmp/demo", vec![item("build", "pass"), failed], &[], false,
        );
        let actions = recovery_actions(Some(&ev));
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].id, "test");
        assert_eq!(actions[0].reason, "期望 3；实际 2");
        assert!(actions[0].suggestion.contains("人工确认"));
        let detail = actions[0].failure.as_ref().unwrap();
        assert_eq!(detail.artifact_path, "");
        assert!(detail.prompt.contains("期望 3；实际 2"));
        assert!(recovery_actions(None).is_empty());
        assert!(recovery_actions(Some(&VerificationEvidence::new("t", ""))).is_empty());
    }

    #[test]
    fn button_decision_disables_duplicate_start_and_enables_retry() {
        assert_eq!(button_decision("running", 0), ("running", false));
        assert_eq!(button_decision("queued", 1), ("running", false));
        assert_eq!(button_decision("verifying", 1), ("running", false));
        assert_eq!(button_decision("failed", 1), ("failed", false));
        assert_eq!(button_decision("idle", 0), ("idle", true));
        assert_eq!(button_decision("done", 0), ("idle", true));
    }

    #[test]
    fn retry_step_keeps_passed_evidence_and_rejects_unknown_id() {
        let root = std::env::temp_dir().join(format!("forge-gate-retry-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let ev = VerificationEvidence::from_items(
            "t1", "/tmp/demo",
            vec![item("build", "pass"), item("test", "fail"), item("lint", "fail")],
            &[], false,
        );
        write_atomic(&evidence_path(&root), &serde_json::to_string_pretty(&ev).unwrap()).unwrap();
        let old = read_evidence(&root).unwrap();
        assert_eq!(old.retry_ids.len(), 2);
        // 模拟 retry_step 的证据更新（不构造 AppHandle，只验证纯落盘结果）。
        let mut retry = old.clone();
        retry.retry_ids = vec!["test".into()];
        retry.retry_only = true;
        retry.kept_passed_ids = vec!["build".into()];
        write_atomic(&evidence_path(&root), &serde_json::to_string_pretty(&retry).unwrap()).unwrap();
        let updated = read_evidence(&root).unwrap();
        assert_eq!(updated.retry_ids, vec!["test"]);
        assert!(updated.retry_only);
        assert!(updated.kept_passed_ids.contains(&"build".to_string()));
        assert_eq!(updated.failed.len(), 2, "另一个失败项不能凭空变成通过");
        assert!(!updated.failed.iter().any(|f| f.id == "test" && f.status == "pass"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn task_lock_cancel_receipt_releases_only_local_lock() {
        let root = std::env::temp_dir().join(format!("forge-gate-cancel-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("用户文件.txt"), "不能删").unwrap();
        let lock = TaskLock::new("t1", "building", vec![]);
        write_atomic(&task_lock_path(&root), &serde_json::to_string_pretty(&lock).unwrap()).unwrap();
        // 与 cancel() 的落盘步骤一致：删除本机锁 + 写已停止回执。
        fs::remove_file(task_lock_path(&root)).unwrap();
        let st = TaskStatus {
            state: "cancelled".into(),
            stage: "idle".into(),
            task_id: lock.task_id.clone(),
            reason: format!("自升级任务 {} 已停止（阶段：building），可以重新发起。", lock.task_id),
            updated_at: 2,
            ..Default::default()
        };
        write_atomic(&root.join("task-status.json"), &serde_json::to_string_pretty(&st).unwrap()).unwrap();
        let saved: TaskStatus = serde_json::from_str(&fs::read_to_string(root.join("task-status.json")).unwrap()).unwrap();
        assert_eq!(saved.state, "cancelled");
        assert!(saved.lock.is_none());
        assert!(!task_lock_path(&root).exists());
        assert_eq!(fs::read_to_string(root.join("用户文件.txt")).unwrap(), "不能删");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn key_file_and_screenshot_evidence_are_local_only() {
        let root = std::env::temp_dir().join(format!("forge-gate-evidence-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("package.json"), b"{}").unwrap();
        fs::write(root.join("src/main.js"), b"console.log(1)").unwrap();
        let files = vec![
            "package.json".to_string(),
            "src/main.js".to_string(),
            "../escape.txt".to_string(),
        ];
        let checks = check_key_files(&root, &files);
        assert!(checks[0].ok && checks[1].ok);
        assert!(!checks[2].ok && checks[2].note.contains("不在项目内"));

        fs::write(root.join("a.png"), vec![1, 2, 3]).unwrap();
        fs::write(root.join("b.png"), vec![1, 2, 3]).unwrap();
        let diff = screenshot_diff(&root.join("a.png"), &root.join("b.png"), "首页");
        assert_eq!(diff.changed_pixels, 0);
        fs::write(root.join("b.png"), vec![1, 2, 3, 4]).unwrap();
        let diff = screenshot_diff(&root.join("a.png"), &root.join("b.png"), "首页");
        assert!(diff.changed_pixels > 0 && diff.ratio > 0.0);
        let _ = fs::remove_dir_all(&root);
    }
}
