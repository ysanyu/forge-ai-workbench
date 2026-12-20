//! 工具任务中心：统一登记短视频 / Blender / Sculta / UP 主 / 嗅探等长任务，
//! 提供阶段进度、取消令牌、结构化错误与历史记录，事件通过 `forge://task` 推送到前端。
//!
//! 任务注册表用全局 OnceLock 保存，前端切换页面后仍可随时通过 `task_list` 取回进度。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;

const HISTORY_LIMIT: usize = 60;
const EVENT_LIMIT: usize = 600;
static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
static STATE_FILE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

fn state_file_slot() -> &'static Mutex<Option<PathBuf>> {
    STATE_FILE.get_or_init(|| Mutex::new(None))
}

thread_local! {
    /// 当前线程正在执行的任务 id：工具模块内部 spawn 子进程时通过 pid 回填到任务上，
    /// 这样「取消运行中任务」能精确结束对应的子进程。
    static CURRENT_TASK: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn with_current_task<T>(id: &str, f: impl FnOnce() -> T) -> T {
    let prev = CURRENT_TASK.with(|c| c.borrow_mut().replace(id.to_string()));
    let out = f();
    CURRENT_TASK.with(|c| *c.borrow_mut() = prev);
    out
}

pub fn current_task_id() -> Option<String> {
    CURRENT_TASK.with(|c| c.borrow().clone())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskError {
    pub code: String,
    pub title: String,
    pub message: String,
    pub suggestion: String,
    #[serde(default)]
    pub detail: String,
    pub retryable: bool,
}

/// 把底层报错文本映射成用户可读的错误码 + 建议。
pub fn classify_error(raw: &str) -> TaskError {
    let text = raw.trim();
    let low = text.to_lowercase();
    let first_line = text.lines().next().unwrap_or(text).trim();
    let (code, title, suggestion) = if low.contains("停止") || low.contains("已取消") || low.contains("aborted") || low.contains("cancel") || low.contains("sigterm") {
        (
            "cancelled",
            "任务已取消",
            "任务被用户中止；需要的话可以直接点「重试」重新运行。",
        )
    } else if low.contains("超时") || low.contains("timed out") || low.contains("timeout") || low.contains("time out") {
        (
            "timeout",
            "任务超时",
            "模型或外部命令响应过慢：可以稍后重试、简化描述，或在设置里检查模型 / 网络是否正常。",
        )
    } else if low.contains("未检测到")
        || low.contains("未安装")
        || low.contains("没找到")
        || low.contains("找不到")
        || low.contains("not found")
        || low.contains("command not found")
        || low.contains("enoent")
        || low.contains("需要本机")
        || low.contains("需要 claude")
        || low.contains("缺少")
        || low.contains("please install")
    {
        (
            "missing_dependency",
            "缺少本地依赖",
            "请先安装提示里缺失的工具或依赖（例如 Blender / ffmpeg / Node.js / Claude CLI），装好后重试。",
        )
    } else if low.contains("权限") || low.contains("permission") || low.contains("denied") || low.contains("eacces") {
        (
            "permission",
            "权限不足",
            "检查文件 / 目录权限或系统隐私授权（例如屏幕录制、自动化权限）后再重试。",
        )
    } else if low.contains("解析失败") || low.contains("parse") || low.contains("json") || low.contains("格式") || low.contains("invalid") || low.contains("无效") || low.contains("无法识别") {
        (
            "parse_failed",
            "解析失败",
            "返回内容或输入格式不符合预期：检查输入链接 / 文件是否有效，必要时换一个更明确的描述后重试。",
        )
    } else if low.contains("网络") || low.contains("连接") || low.contains("dns") || low.contains("http") || low.contains("403") || low.contains("401") || low.contains("502") || low.contains("network") || low.contains("request failed") {
        (
            "network",
            "网络或接口异常",
            "检查网络连接、代理或 API Key 是否有效，稍后重试。",
        )
    } else {
        (
            "unknown",
            "任务失败",
            "可复制下方诊断文本查看详情，或直接点「重试」再跑一次。",
        )
    };
    TaskError {
        code: code.into(),
        title: title.into(),
        message: first_line.chars().take(300).collect(),
        suggestion: suggestion.into(),
        detail: text.chars().take(4000).collect(),
        retryable: code != "permission",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRecord {
    pub id: String,
    pub seq: u64,
    /// video | blender | sculta | creator | radar
    pub kind: String,
    pub label: String,
    #[serde(default)]
    pub project: String,
    /// running | done | failed | cancelled
    pub status: String,
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub progress: Option<u32>,
    pub started_at: u64,
    pub updated_at: u64,
    pub finished_at: Option<u64>,
    pub duration_ms: u64,
    #[serde(default)]
    pub error: Option<TaskError>,
    #[serde(default)]
    pub retry: Option<Value>,
    #[serde(default)]
    pub summary: String,
}

impl TaskRecord {
    pub fn diagnostics_text(&self) -> String {
        let mut out = String::new();
        out.push_str("Forge 任务诊断\n");
        out.push_str(&format!("任务 ID：{}\n", self.id));
        out.push_str(&format!("类型：{} · {}\n", self.kind, self.label));
        out.push_str(&format!("状态：{}\n", self.status));
        out.push_str(&format!("阶段：{}\n", self.stage));
        if let Some(p) = self.progress {
            out.push_str(&format!("进度：{}%\n", p));
        }
        out.push_str(&format!("开始：{} · 耗时 {} ms\n", self.started_at, self.duration_ms));
        if !self.summary.is_empty() {
            out.push_str(&format!("结果：{}\n", self.summary));
        }
        if let Some(e) = &self.error {
            out.push_str(&format!("错误码：{}\n错误：{}\n建议：{}\n", e.code, e.message, e.suggestion));
            if !e.detail.is_empty() {
                out.push_str(&format!("详情：\n{}\n", e.detail));
            }
        }
        out
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 统一任务事件协议：所有工具任务（短视频 / Blender / Sculta / UP 主 / 嗅探）
/// 都通过同一个 `taskId` 推送 `started / progress / cancelled / exited / failed`。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TaskEvent {
    pub task_id: String,
    /// started | progress | cancelled | exited | failed
    pub event: String,
    pub kind: String,
    pub status: String,
    pub stage: String,
    #[serde(default)]
    pub progress: Option<u32>,
    pub at: u64,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub error: Option<TaskError>,
}

impl TaskEvent {
    pub fn from_record(rec: &TaskRecord, event: &str) -> Self {
        Self {
            task_id: rec.id.clone(),
            event: event.to_string(),
            kind: rec.kind.clone(),
            status: rec.status.clone(),
            stage: rec.stage.clone(),
            progress: rec.progress,
            at: rec.updated_at,
            summary: rec.summary.clone(),
            error: rec.error.clone(),
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct PersistedTasks {
    #[serde(default)]
    records: Vec<TaskRecord>,
    #[serde(default)]
    events: Vec<TaskEvent>,
}

#[derive(Default)]
pub struct TaskCenter {
    records: Mutex<Vec<TaskRecord>>,
    pids: Mutex<HashMap<String, Vec<u32>>>,
    cancelled: Mutex<HashSet<String>>,
    events: Mutex<Vec<TaskEvent>>,
}

impl TaskCenter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 仅保留最近 HISTORY_LIMIT 条已结束记录，运行中的不淘汰
    fn trim_history(list: &mut Vec<TaskRecord>) {
        let mut finished = list.iter().filter(|r| r.status != "running").count();
        while finished > HISTORY_LIMIT {
            if let Some(pos) = list.iter().position(|r| r.status != "running") {
                list.remove(pos);
                finished -= 1;
            } else {
                break;
            }
        }
    }

    fn push_event(&self, ev: TaskEvent) {
        if let Ok(mut list) = self.events.lock() {
            list.push(ev);
            if list.len() > EVENT_LIMIT {
                let cut = list.len() - EVENT_LIMIT;
                list.drain(0..cut);
            }
        }
    }

    fn persist_locked(&self, list: &[TaskRecord]) {
        let Some(path) = state_file_slot()
            .lock()
            .ok()
            .and_then(|g| g.clone())
        else {
            return;
        };
        let events = self.events.lock().map(|g| g.clone()).unwrap_or_default();
        let data = PersistedTasks {
            records: list.to_vec(),
            events,
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&data) {
            let _ = fs::write(&path, text);
        }
    }

    fn begin_inner(&self, kind: &str, label: &str, project: &str, retry: Option<Value>) -> TaskRecord {
        let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
        let now = now_ms();
        let rec = TaskRecord {
            id: format!("t{}-{}", now, seq),
            seq,
            kind: kind.to_string(),
            label: label.to_string(),
            project: project.to_string(),
            status: "running".into(),
            stage: "准备中".into(),
            progress: None,
            started_at: now,
            updated_at: now,
            finished_at: None,
            duration_ms: 0,
            error: None,
            retry,
            summary: String::new(),
        };
        if let Ok(mut list) = self.records.lock() {
            list.push(rec.clone());
            Self::trim_history(&mut list);
            self.persist_locked(&list);
        }
        self.push_event(TaskEvent::from_record(&rec, "started"));
        rec
    }

    fn progress_inner(&self, id: &str, stage: Option<String>, progress: Option<u32>) -> Option<TaskRecord> {
        let mut list = self.records.lock().ok()?;
        let rec = list.iter_mut().find(|r| r.id == id)?;
        if rec.status != "running" {
            return Some(rec.clone());
        }
        if let Some(s) = stage {
            if !s.trim().is_empty() {
                rec.stage = s.chars().take(200).collect();
            }
        }
        if let Some(p) = progress {
            rec.progress = Some(p.min(100));
        }
        rec.updated_at = now_ms();
        let out = rec.clone();
        self.persist_locked(&list);
        drop(list);
        self.push_event(TaskEvent::from_record(&out, "progress"));
        Some(out)
    }

    fn finish_inner(&self, id: &str, summary: &str) -> Option<TaskRecord> {
        let mut list = self.records.lock().ok()?;
        let rec = list.iter_mut().find(|r| r.id == id)?;
        if rec.status != "running" {
            return Some(rec.clone());
        }
        let now = now_ms();
        rec.status = "done".into();
        rec.stage = "已完成".into();
        rec.progress = Some(100);
        rec.finished_at = Some(now);
        rec.updated_at = now;
        rec.duration_ms = now.saturating_sub(rec.started_at);
        rec.summary = summary.chars().take(300).collect();
        rec.error = None;
        let out = rec.clone();
        Self::trim_history(&mut list);
        self.persist_locked(&list);
        drop(list);
        self.push_event(TaskEvent::from_record(&out, "exited"));
        Some(out)
    }

    fn fail_inner(&self, id: &str, raw: &str) -> Option<TaskRecord> {
        let mut list = self.records.lock().ok()?;
        let rec = list.iter_mut().find(|r| r.id == id)?;
        let now = now_ms();
        // 已结束的任务：底层子进程随后退出时不要把状态改回 failed，也不重复发事件
        if rec.status != "running" {
            return Some(rec.clone());
        }
        let err = classify_error(raw);
        let cancelled = err.code == "cancelled";
        rec.status = if cancelled { "cancelled".into() } else { "failed".into() };
        rec.stage = if cancelled { "已取消".into() } else { "失败".into() };
        rec.finished_at = Some(now);
        rec.updated_at = now;
        rec.duration_ms = now.saturating_sub(rec.started_at);
        rec.error = Some(err);
        rec.summary.clear();
        let out = rec.clone();
        Self::trim_history(&mut list);
        self.persist_locked(&list);
        drop(list);
        let ev = if cancelled { "cancelled" } else { "failed" };
        self.push_event(TaskEvent::from_record(&out, ev));
        Some(out)
    }

    fn cancel_inner(&self, id: &str) -> Result<(TaskRecord, Vec<u32>, bool), String> {
        let mut list = self.records.lock().map_err(|_| "任务状态不可用".to_string())?;
        let rec = list
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| format!("找不到任务：{}", id))?;
        // 幂等：重复取消已取消的任务直接返回当前快照，不重复发事件、不重复杀进程
        if rec.status == "cancelled" {
            return Ok((rec.clone(), Vec::new(), false));
        }
        if rec.status != "running" {
            return Err("任务已经结束，无需取消".to_string());
        }
        let now = now_ms();
        rec.status = "cancelled".into();
        rec.stage = "已取消".into();
        rec.finished_at = Some(now);
        rec.updated_at = now;
        rec.duration_ms = now.saturating_sub(rec.started_at);
        rec.error = Some(classify_error("用户已取消任务"));
        let snapshot = rec.clone();
        self.persist_locked(&list);
        drop(list);
        if let Ok(mut c) = self.cancelled.lock() {
            c.insert(id.to_string());
        }
        let pids = self.pids.lock().ok().and_then(|mut g| g.remove(id)).unwrap_or_default();
        self.push_event(TaskEvent::from_record(&snapshot, "cancelled"));
        Ok((snapshot, pids, true))
    }

    pub fn pid_count(&self, id: &str) -> usize {
        self.pids
            .lock()
            .map(|g| g.get(id).map(|v| v.len()).unwrap_or(0))
            .unwrap_or(0)
    }

    pub fn register_pid_inner(&self, id: &str, pid: u32) {
        if let Ok(mut g) = self.pids.lock() {
            let entry = g.entry(id.to_string()).or_default();
            if !entry.contains(&pid) {
                entry.push(pid);
            }
        }
    }

    pub fn unregister_pid_inner(&self, id: &str, pid: u32) {
        if let Ok(mut g) = self.pids.lock() {
            if let Some(v) = g.get_mut(id) {
                v.retain(|p| *p != pid);
            }
        }
    }

    fn list_inner(&self, limit: usize) -> Vec<TaskRecord> {
        let mut out = self
            .records
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        out.sort_by(|a, b| b.seq.cmp(&a.seq));
        out.truncate(limit);
        out
    }

    fn get_inner(&self, id: &str) -> Option<TaskRecord> {
        self.records
            .lock()
            .ok()
            .and_then(|g| g.iter().find(|r| r.id == id).cloned())
    }

    fn clear_history_inner(&self) -> usize {
        if let Ok(mut list) = self.records.lock() {
            let before = list.len();
            list.retain(|r| r.status == "running");
            return before - list.len();
        }
        0
    }

    /// 移除一条已结束的任务（重新启动后把旧失败 / 取消记录移出历史，避免重复出现）。
    fn remove_finished_inner(&self, id: &str) -> bool {
        if let Ok(mut list) = self.records.lock() {
            let before = list.len();
            list.retain(|r| !(r.id == id && r.status != "running"));
            let changed = list.len() < before;
            if changed {
                self.persist_locked(&list);
            }
            return changed;
        }
        false
    }

    fn events_inner(&self, limit: usize) -> Vec<TaskEvent> {
        let mut out = self.events.lock().map(|g| g.clone()).unwrap_or_default();
        if out.len() > limit {
            out.drain(0..out.len() - limit);
        }
        out
    }

    /// 从磁盘恢复任务状态：把上次异常退出遗留的 `running` 全部标记为失败并记录回收事件。
    fn recover_from_file(&self, path: &Path, now: u64) -> Vec<TaskRecord> {
        let Ok(text) = fs::read_to_string(path) else {
            return Vec::new();
        };
        let Ok(mut data) = serde_json::from_str::<PersistedTasks>(&text) else {
            return Vec::new();
        };
        let recovered = mark_stale_running(&mut data.records, now);
        if let Ok(mut list) = self.records.lock() {
            *list = data.records;
        }
        if let Ok(mut evs) = self.events.lock() {
            *evs = data.events;
        }
        for rec in &recovered {
            self.push_event(TaskEvent::from_record(rec, "failed"));
        }
        if let Ok(mut list) = self.records.lock() {
            self.persist_locked(&list);
        }
        recovered
    }
}

/// 把遗留的运行中任务标记为失败（应用重启后回收），返回被回收的记录。
pub fn mark_stale_running(records: &mut Vec<TaskRecord>, now: u64) -> Vec<TaskRecord> {
    let mut out = Vec::new();
    for rec in records.iter_mut() {
        if rec.status != "running" {
            continue;
        }
        rec.status = "failed".into();
        rec.stage = "已清理（应用重启）".into();
        rec.finished_at = Some(now);
        rec.updated_at = now;
        rec.duration_ms = now.saturating_sub(rec.started_at);
        rec.error = Some(TaskError {
            code: "stale_after_restart".into(),
            title: "应用重启后已回收".into(),
            message: "上次运行被中断，遗留的进行中任务已自动标记为失败。".into(),
            suggestion: "如果仍需要结果，可以在对应工具页重新发起任务。".into(),
            detail: String::new(),
            retryable: true,
        });
        rec.summary.clear();
        out.push(rec.clone());
    }
    out
}

static GLOBAL: OnceLock<TaskCenter> = OnceLock::new();

pub fn global() -> &'static TaskCenter {
    GLOBAL.get_or_init(TaskCenter::new)
}

fn emit(app: &tauri::AppHandle, rec: &TaskRecord, event: &str) {
    use tauri::Emitter;
    let _ = app.emit("forge://task", rec);
    let ev = TaskEvent::from_record(rec, event);
    let _ = app.emit("forge://task-event", &ev);
    // 工具任务统一信箱：新旧事件通道并行，已装旧界面的机器也不会丢进度。
    crate::jobs::emit(app, rec, event, "");
    // 同时写进结构化应用日志，日志中心可按级别 / 时间筛选查看
    if let Some(logger) = app.try_state::<crate::logger::Logger>() {
        let msg = format!("任务事件 {} · {}[{}] · {} · {}", ev.event, rec.kind, rec.id, rec.stage, rec.summary);
        logger.log("INFO", "task", &msg);
    }
}

/// 应用启动时加载任务状态并清理上次异常退出遗留的进行中任务。
pub fn init(app: &tauri::AppHandle) {
    let Ok(dir) = app.path().app_data_dir() else { return };
    let path = dir.join("tasks").join("state.json");
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut slot) = state_file_slot().lock() {
        *slot = Some(path.clone());
    }
    let recovered = global().recover_from_file(&path, now_ms());
    for rec in &recovered {
        emit(app, rec, "failed");
    }
}

pub fn begin(app: &tauri::AppHandle, kind: &str, label: &str, project: &str, retry: Option<Value>) -> TaskRecord {
    let rec = global().begin_inner(kind, label, project, retry);
    emit(app, &rec, "started");
    rec
}

pub fn progress(app: &tauri::AppHandle, id: &str, stage: Option<String>, percent: Option<u32>) -> Option<TaskRecord> {
    let before = global().get_inner(id);
    let rec = global().progress_inner(id, stage, percent)?;
    // 已结束的任务进度不会再变化，也不重复推送事件
    if before.as_ref().map(|r| r.updated_at) == Some(rec.updated_at) && before.as_ref().map(|r| &r.status) == Some(&rec.status) {
        return Some(rec);
    }
    emit(app, &rec, "progress");
    Some(rec)
}

/// 工具模块已有自己的 Tauri channel：这里只更新注册表并推送统一事件，不再重复发旧事件。
pub fn tool_progress(app: &tauri::AppHandle, id: &str, stage: Option<String>, percent: Option<u32>) -> Option<TaskRecord> {
    let before = global().get_inner(id);
    let rec = global().progress_inner(id, stage, percent)?;
    if before.as_ref().map(|r| r.updated_at) == Some(rec.updated_at) && before.as_ref().map(|r| &r.status) == Some(&rec.status) {
        return Some(rec);
    }
    crate::jobs::emit(app, &rec, "progress", "");
    Some(rec)
}

pub fn finish(app: &tauri::AppHandle, id: &str, summary: &str) -> Option<TaskRecord> {
    let before = global().get_inner(id);
    let rec = global().finish_inner(id, summary)?;
    if before.as_ref().map(|r| r.status.as_str()) == Some("done") || rec.status == "cancelled" {
        return Some(rec);
    }
    emit(app, &rec, "exited");
    Some(rec)
}

pub fn fail(app: &tauri::AppHandle, id: &str, raw: &str) -> Option<TaskRecord> {
    let before = global().get_inner(id);
    let rec = global().fail_inner(id, raw)?;
    if before.as_ref().map(|r| &r.status) == Some(&rec.status) && before.as_ref().map(|r| &r.updated_at) == Some(&rec.updated_at) {
        return Some(rec);
    }
    let ev = if rec.status == "cancelled" { "cancelled" } else { "failed" };
    emit(app, &rec, ev);
    Some(rec)
}

pub fn cancel(app: &tauri::AppHandle, id: &str) -> Result<TaskRecord, String> {
    let (rec, pids, newly) = global().cancel_inner(id)?;
    if !newly {
        // 幂等：重复取消直接返回当前快照，不重复杀进程、不重复发事件
        return Ok(rec);
    }
    for pid in &pids {
        kill_tree(*pid);
    }
    emit(app, &rec, "cancelled");
    Ok(rec)
}

pub fn events(limit: Option<usize>) -> Vec<TaskEvent> {
    global().events_inner(limit.unwrap_or(200).clamp(1, EVENT_LIMIT))
}

/// 没有 AppHandle 时（例如单元测试 / 工具模块内部）查询当前任务 id 并登记子进程。
pub fn register_pid_for_current(pid: u32) {
    if let Some(id) = current_task_id() {
        global().register_pid_inner(&id, pid);
    }
}

pub fn unregister_pid_for_current(pid: u32) {
    if let Some(id) = current_task_id() {
        global().unregister_pid_inner(&id, pid);
    }
}

pub fn register_pid(app: &tauri::AppHandle, id: &str, pid: u32) {
    global().register_pid_inner(id, pid);
    if let Some(rec) = global().get_inner(id) {
        use tauri::Emitter;
        let _ = app.emit("forge://task", &rec);
    }
}

pub fn list(limit: Option<usize>) -> Vec<TaskRecord> {
    global().list_inner(limit.unwrap_or(80).clamp(1, 200))
}

pub fn get(id: &str) -> Option<TaskRecord> {
    global().get_inner(id)
}

/// 读取任务已登记的后台进程数；取消前调用，回执才能如实说明结束了几个进程。
pub fn pid_count(id: &str) -> usize {
    global().pid_count(id)
}

pub fn clear_history() -> usize {
    global().clear_history_inner()
}

pub fn remove_finished(id: &str) -> bool {
    global().remove_finished_inner(id)
}

fn kill_pid(pid: u32) -> bool {
    if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    } else {
        std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

/// 收集某个进程的全部后代 pid（先子后父顺序返回），用于取消任务时整棵进程树回收。
#[cfg(unix)]
fn collect_descendants(pid: u32, table: &[(u32, u32)]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut stack = vec![pid];
    let mut seen = HashSet::new();
    while let Some(cur) = stack.pop() {
        for (child, parent) in table {
            if *parent == cur && seen.insert(*child) {
                out.push(*child);
                stack.push(*child);
            }
        }
    }
    out.reverse();
    out
}

#[cfg(unix)]
fn process_table() -> Vec<(u32, u32)> {
    let Ok(out) = std::process::Command::new("ps")
        .args(["-Ao", "pid=,ppid="])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut it = line.split_whitespace();
            let pid = it.next()?.parse::<u32>().ok()?;
            let ppid = it.next()?.parse::<u32>().ok()?;
            Some((pid, ppid))
        })
        .collect()
}

/// 终止进程树：子进程先结束，再结束根进程；Windows 用 taskkill /T。
pub fn kill_tree(pid: u32) {
    #[cfg(unix)]
    {
        let table = process_table();
        for child in collect_descendants(pid, &table) {
            kill_pid(child);
        }
    }
    let _ = kill_pid(pid);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_errors() {
        let cases = [
            ("未检测到 Blender，请先安装", "missing_dependency"),
            ("claude 等待超时（900 秒）", "timeout"),
            ("Claude 没有返回嗅探报告内容，解析失败", "parse_failed"),
            ("请求失败：网络连接被拒绝 (403)", "network"),
            ("Permission denied (os error 13)", "permission"),
            ("用户已停止当前任务", "cancelled"),
            ("完全未知的奇怪异常", "unknown"),
        ];
        for (raw, want) in cases {
            let e = classify_error(raw);
            assert_eq!(e.code, want, "raw={} got={}", raw, e.code);
            assert!(!e.title.is_empty());
            assert!(!e.suggestion.is_empty());
            assert!(!e.message.is_empty());
            assert_eq!(e.retryable, want != "permission");
        }
    }

    #[test]
    fn state_machine_begin_progress_finish() {
        let c = TaskCenter::new();
        let rec = c.begin_inner("blender", "Blender 3D 渲染", "", Some(serde_json::json!({"command":"blender_generate"})));
        assert_eq!(rec.status, "running");
        assert_eq!(rec.stage, "准备中");
        let p = c.progress_inner(&rec.id, Some("渲染中".into()), Some(42)).unwrap();
        assert_eq!(p.stage, "渲染中");
        assert_eq!(p.progress, Some(42));
        // 结束后进度更新不再改状态
        let done = c.finish_inner(&rec.id, "作品已生成").unwrap();
        assert_eq!(done.status, "done");
        assert_eq!(done.progress, Some(100));
        assert!(done.finished_at.is_some());
        assert_eq!(done.summary, "作品已生成");
        let after = c.progress_inner(&rec.id, Some("不应覆盖".into()), Some(10)).unwrap();
        assert_eq!(after.stage, "已完成");
        assert_eq!(after.progress, Some(100));
        assert_eq!(c.list_inner(10).len(), 1);
        assert!(c.get_inner("not-exist").is_none());
    }

    #[test]
    fn failed_task_has_structured_error_and_cancelled_is_marked() {
        let c = TaskCenter::new();
        let rec = c.begin_inner("sculta", "Sculta 3D 工坊", "", None);
        let failed = c.fail_inner(&rec.id, "未检测到 Sculta CLI，请先安装").unwrap();
        assert_eq!(failed.status, "failed");
        let err = failed.error.clone().unwrap();
        assert_eq!(err.code, "missing_dependency");
        assert!(err.retryable);
        assert!(failed.diagnostics_text().contains("missing_dependency"));

        let rec2 = c.begin_inner("video", "短视频解析", "", None);
        c.register_pid_inner(&rec2.id, 424242);
        let (cancelled, pids, newly) = c.cancel_inner(&rec2.id).unwrap();
        assert!(newly);
        assert_eq!(cancelled.status, "cancelled");
        assert_eq!(pids, vec![424242]);
        assert_eq!(cancelled.error.unwrap().code, "cancelled");
        // 幂等取消：再次取消返回当前快照，不重复返回 pid / 不重复发事件
        let (again, pids2, newly2) = c.cancel_inner(&rec2.id).unwrap();
        assert!(!newly2);
        assert_eq!(again.status, "cancelled");
        assert!(pids2.is_empty());
        let cancel_events = c
            .events_inner(100)
            .into_iter()
            .filter(|e| e.task_id == rec2.id && e.event == "cancelled")
            .count();
        assert_eq!(cancel_events, 1, "重复取消不能重复发事件");
        // 已完成任务不能再取消
        assert!(c.cancel_inner(&rec.id).is_err());
    }

    #[test]
    fn unified_event_protocol_and_recovery() {
        let c = TaskCenter::new();
        let rec = c.begin_inner("video", "短视频导出", "", None);
        c.progress_inner(&rec.id, Some("导出中".into()), Some(40));
        c.finish_inner(&rec.id, "导出完成");
        let events: Vec<String> = c
            .events_inner(100)
            .into_iter()
            .filter(|e| e.task_id == rec.id)
            .map(|e| e.event)
            .collect();
        assert_eq!(events, vec!["started", "progress", "exited"]);

        let rec2 = c.begin_inner("blender", "渲染", "", None);
        c.fail_inner(&rec2.id, "未检测到 Blender");
        // 失败后底层再次退出不应重复发 failed
        c.fail_inner(&rec2.id, "未检测到 Blender");
        let ev2: Vec<String> = c
            .events_inner(100)
            .into_iter()
            .filter(|e| e.task_id == rec2.id)
            .map(|e| e.event)
            .collect();
        assert_eq!(ev2, vec!["started", "failed"]);

        // 重启恢复：遗留 running 标记为 failed
        let mut stale = vec![c.begin_inner("radar", "嗅探", "", None)];
        let recovered = mark_stale_running(&mut stale, 9_999);
        assert_eq!(recovered.len(), 1);
        assert_eq!(stale[0].status, "failed");
        assert_eq!(stale[0].error.as_ref().unwrap().code, "stale_after_restart");
    }

    #[test]
    fn history_retains_bounded_finished_tasks_but_keeps_running() {
        let c = TaskCenter::new();
        let running = c.begin_inner("radar", "嗅探", "", None);
        for i in 0..(HISTORY_LIMIT + 5) {
            let r = c.begin_inner("video", &format!("任务 {}", i), "", None);
            c.finish_inner(&r.id, "ok");
        }
        let left = c.list_inner(200);
        assert_eq!(left.iter().filter(|r| r.status != "running").count(), HISTORY_LIMIT);
        assert!(left.iter().any(|r| r.id == running.id), "运行中任务不能被淘汰");
        let cleared = c.clear_history_inner();
        assert!(cleared >= HISTORY_LIMIT);
        let after = c.list_inner(200);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id, running.id);
    }

    #[test]
    fn pip_registry_tracks_pids_per_task() {
        let c = TaskCenter::new();
        let a = c.begin_inner("blender", "a", "", None);
        let b = c.begin_inner("sculta", "b", "", None);
        c.register_pid_inner(&a.id, 11);
        c.register_pid_inner(&a.id, 11);
        c.register_pid_inner(&a.id, 12);
        c.register_pid_inner(&b.id, 21);
        c.unregister_pid_inner(&a.id, 12);
        let (_, pids, _) = c.cancel_inner(&a.id).unwrap();
        assert_eq!(pids, vec![11]);
        let (_, pids_b, _) = c.cancel_inner(&b.id).unwrap();
        assert_eq!(pids_b, vec![21]);
    }
    #[test]
    fn remove_finished_moves_retried_task_out_of_history() {
        let c = TaskCenter::new();
        let running = c.begin_inner("video", "运行中", "", None);
        let failed = c.begin_inner("sculta", "失败任务", "", None);
        c.fail_inner(&failed.id, "未检测到 Sculta CLI");
        assert!(!c.remove_finished_inner(&running.id), "运行中的任务不能移除");
        assert!(c.remove_finished_inner(&failed.id), "已结束任务应可移除");
        let left = c.list_inner(50);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, running.id);
    }

}
