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
    /// 失败时实际执行的命令（来自任务 retry 参数或工具显式传入），不含令牌。
    #[serde(default)]
    pub command: String,
    /// 子进程退出码；主动取消 / 无进程时为 None。
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// 失败日志片段（stderr 尾部，已脱敏），供诊断条目直接展开。
    #[serde(default)]
    pub log_snippet: String,
    pub retryable: bool,
}

impl TaskError {
    /// 从任务的重试参数里提取命令名，保证诊断条目能回答「跑的是什么」。
    pub fn command_from_retry(retry: Option<&Value>) -> String {
        retry
            .and_then(|v| v.get("command"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(120)
            .collect()
    }

    /// 从原始错误文本里提取退出码（exit code 1 / 退出码：1 / status=1）。
    pub fn exit_code_from_raw(raw: &str) -> Option<i32> {
        let low = raw.to_lowercase();
        for marker in ["exit code", "退出码", "退出代码", "status="] {
            let Some(pos) = low.find(marker) else { continue };
            let rest = &raw[pos + marker.len()..];
            let digits: String = rest
                .trim_start_matches(|c: char| c == ':' || c == '=' || c.is_whitespace())
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            if let Ok(code) = digits.parse::<i32>() {
                return Some(code);
            }
        }
        None
    }
}

/// 把底层报错文本映射成用户可读的错误码 + 建议。
/// v2.33.98：统一走 `tool_task_error` 的 `E_*` 结构化错误码，
/// 每个码都自带「哪里错了 + 用户下一步能做什么」的人话建议。
pub fn classify_error(raw: &str) -> TaskError {
    let (forced, text) = crate::tool_task_error::strip_code(raw);
    let text = text.trim();
    let first_line = text.lines().next().unwrap_or(text).trim();
    let code = forced.unwrap_or_else(|| crate::tool_task_error::classify(text));
    let (title, suggestion) = (code.title(), code.suggestion());
    let exit_code = TaskError::exit_code_from_raw(text);
    // 日志片段取最后 20 行，避免诊断条目塞满整份日志；原始文本已由调用方脱敏。
    let log_snippet: String = text
        .lines()
        .rev()
        .take(20)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(1200)
        .collect();
    TaskError {
        code: code.as_str().to_string(),
        title: title.to_string(),
        message: first_line.chars().take(300).collect(),
        suggestion: suggestion.to_string(),
        detail: text.chars().take(4000).collect(),
        command: String::new(),
        exit_code,
        log_snippet,
        retryable: code != crate::tool_task_error::ToolErrorCode::Permission,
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
            if !e.command.is_empty() {
                out.push_str(&format!("命令：{}\n", e.command));
            }
            if let Some(code) = e.exit_code {
                out.push_str(&format!("退出码：{}\n", code));
            }
            if !e.log_snippet.is_empty() {
                out.push_str(&format!("日志片段：\n{}\n", e.log_snippet));
            }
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
    /// 运行中的任务登记的进程树根节点；应用重启后据此回收遗留子进程。
    #[serde(default)]
    pids: HashMap<String, Vec<u32>>,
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
        let pids = self.pids.lock().map(|g| g.clone()).unwrap_or_default();
        let data = PersistedTasks {
            records: list.to_vec(),
            events,
            pids,
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&data) {
            let _ = fs::write(&path, text);
        }
    }

    /// 只更新落盘状态里的 PID 表（记录 / 事件快照由调用方持有，避免死锁）。
    fn persist_pids(&self, list: &[TaskRecord], pids: &HashMap<String, Vec<u32>>) {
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
            pids: pids.clone(),
        };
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
        let cancelled = err.code == crate::tool_task_error::ToolErrorCode::Cancelled.as_str();
        let mut err = err;
        if err.command.is_empty() {
            err.command = TaskError::command_from_retry(rec.retry.as_ref());
        }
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
        let pids = self.pids_for_cancel(id);
        self.push_event(TaskEvent::from_record(&snapshot, "cancelled"));
        Ok((snapshot, pids, true))
    }

    /// 取出待回收的 PID 但不从登记表删除：真正结束并验证后再调用 `reap_pids` 回收。
    /// 这样取消回执能如实说明「结束了几个进程」，TERM 无效时还能重试 KILL。
    fn pids_for_cancel(&self, id: &str) -> Vec<u32> {
        self.pids
            .lock()
            .ok()
            .and_then(|g| g.get(id).cloned())
            .unwrap_or_default()
    }

    pub fn reap_pids(&self, id: &str, pids: &[u32]) -> usize {
        let Ok(mut g) = self.pids.lock() else { return 0 };
        let Some(entry) = g.get_mut(id) else { return 0 };
        let mut removed = 0;
        for pid in pids {
            let before = entry.len();
            entry.retain(|p| p != pid);
            if entry.len() < before {
                removed += 1;
            }
        }
        if entry.is_empty() {
            g.remove(id);
        }
        let snapshot = g.clone();
        drop(g);
        if let Ok(list) = self.records.lock() {
            self.persist_pids(&list, &snapshot);
        }
        removed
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
                let snapshot = g.clone();
                drop(g);
                if let Ok(list) = self.records.lock() {
                    self.persist_pids(&list, &snapshot);
                }
            }
        }
    }

    pub fn unregister_pid_inner(&self, id: &str, pid: u32) {
        if let Ok(mut g) = self.pids.lock() {
            if let Some(v) = g.get_mut(id) {
                let before = v.len();
                v.retain(|p| *p != pid);
                if v.len() < before {
                    if v.is_empty() { g.remove(id); }
                    let snapshot = g.clone();
                    drop(g);
                    if let Ok(list) = self.records.lock() {
                        self.persist_pids(&list, &snapshot);
                    }
                }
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
    fn recover_from_file(&self, app: &tauri::AppHandle, path: &Path, now: u64) -> Vec<TaskRecord> {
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
        // 应用异常退出时登记的子进程可能仍活着：按 taskId 结束整棵进程树，
        // 再清空登记表。只结束进程，不碰任何用户文件 / 已产生的部分产物。
        let orphan_pids: Vec<u32> = recovered
            .iter()
            .flat_map(|r| data.pids.get(&r.id).cloned().unwrap_or_default())
            .collect();
        if !orphan_pids.is_empty() {
            let reaped = kill_registered(&orphan_pids);
            if let Some(logger) = app.try_state::<crate::logger::Logger>() {
                logger.log("INFO", "tool-task", &format!("启动回收遗留工具子进程：登记 {} 个，确认结束 {} 个", orphan_pids.len(), reaped));
            }
        }
        if let Ok(mut g) = self.pids.lock() {
            g.clear();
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
/// 保留中断前的阶段和进度，耗时只算到最后一次进度更新，不把应用关闭时间算进去。
pub fn mark_stale_running(records: &mut Vec<TaskRecord>, now: u64) -> Vec<TaskRecord> {
    let mut out = Vec::new();
    for rec in records.iter_mut() {
        if rec.status != "running" {
            continue;
        }
        let interrupted_stage = rec.stage.clone();
        let interrupted_progress = rec.progress;
        let run_until = if rec.updated_at > rec.started_at { rec.updated_at } else { rec.started_at };
        rec.status = "failed".into();
        rec.stage = format!("中断于：{}", interrupted_stage.chars().take(140).collect::<String>());
        rec.finished_at = Some(now);
        rec.updated_at = now;
        rec.duration_ms = run_until.saturating_sub(rec.started_at);
        rec.error = Some(TaskError {
            code: crate::tool_task_error::ToolErrorCode::StaleAfterRestart.as_str().into(),
            title: "应用退出导致任务中断".into(),
            message: "上次运行被中断，已保留产生的结果与阶段进度。".into(),
            suggestion: "打开对应工具页点「一键重试」，或在任务中心复制诊断后重新发起。".into(),
            detail: format!(
                "中断阶段：{}\n中断时进度：{}\n命令：{}\n日志片段：应用退出前未捕获到退出码；可在本机 tool-jobs 目录查看历史记录。",
                interrupted_stage,
                interrupted_progress.map(|p| format!("{}%", p)).unwrap_or_else(|| "—".into()),
                TaskError::command_from_retry(rec.retry.as_ref()),
            ),
            command: TaskError::command_from_retry(rec.retry.as_ref()),
            exit_code: None,
            log_snippet: format!("应用退出导致中断；最后阶段：{}", interrupted_stage),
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
    let recovered = global().recover_from_file(app, &path, now_ms());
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
    cancel_with_reaped(app, id).map(|(rec, _)| rec)
}

/// 与 `cancel` 相同，但额外返回「确认结束的进程数」，供取消回执如实说明。
pub fn cancel_with_reaped(app: &tauri::AppHandle, id: &str) -> Result<(TaskRecord, usize), String> {
    let (rec, pids, newly) = global().cancel_inner(id)?;
    if !newly {
        return Ok((rec, 0));
    }
    let reaped = if pids.is_empty() { 0 } else { kill_registered(&pids) };
    global().reap_pids(id, &pids);
    emit(app, &rec, "cancelled");
    Ok((rec, reaped))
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

/// 结束单个进程（Unix 先 TERM，Windows taskkill /T /F）。
fn kill_pid(pid: u32, force: bool) -> bool {
    if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    } else {
        let flag = if force { "-KILL" } else { "-TERM" };
        std::process::Command::new("kill")
            .args([flag, &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

/// 进程是否仍存活（kill -0 / tasklist 查询，不发送真实信号）。
fn pid_alive(pid: u32) -> bool {
    if pid == 0 { return false; }
    if cfg!(windows) {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    } else {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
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

/// 终止进程树并验证回收结果：先 TERM，短暂等待后对仍存活的进程发 KILL。
/// 返回「确认已结束的进程数」，供取消回执如实说明，不再谎报。
pub fn kill_tree(pid: u32) -> usize {
    #[cfg(unix)]
    let all_pids = {
        let table = process_table();
        let mut v = collect_descendants(pid, &table);
        v.push(pid);
        v
    };
    #[cfg(windows)]
    let all_pids = vec![pid];

    // 第一轮：子进程先结束，再结束根进程。
    for p in all_pids.iter().rev() {
        let _ = kill_pid(*p, false);
    }
    // 短暂等待退出（不用固定长 sleep，最多 300ms 轮询 6 次）。
    std::thread::sleep(std::time::Duration::from_millis(50));
    for _ in 0..6 {
        if !all_pids.iter().any(|p| pid_alive(*p)) { break; }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // 第二轮：TERM 无效的进程升级 KILL，再验证一次。
    for p in &all_pids {
        if pid_alive(*p) {
            let _ = kill_pid(*p, true);
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(30));
    all_pids.iter().filter(|p| !pid_alive(**p)).count()
}

/// 终止一组进程树，返回确认结束的根进程数（按登记 pid 计，不重复计后代）。
pub fn kill_registered(pids: &[u32]) -> usize {
    pids.iter().filter(|pid| kill_tree(**pid) > 0).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_errors() {
        let cases = [
            ("未检测到 Blender，请先安装", "E_DEPENDENCY_MISSING"),
            ("本机没有检测到 ffmpeg，请先安装", "E_FFMPEG_MISSING"),
            ("claude 等待超时（900 秒）", "E_TIMEOUT"),
            ("Claude 没有返回嗅探报告内容，解析失败", "E_PARSE"),
            ("请求失败：网络连接被拒绝 (403)", "E_NETWORK"),
            ("Permission denied (os error 13)", "E_PERMISSION"),
            ("用户已停止当前任务", "E_CANCELLED"),
            ("完全未知的奇怪异常", "E_UNKNOWN"),
        ];
        for (raw, want) in cases {
            let e = classify_error(raw);
            assert_eq!(e.code, want, "raw={} got={}", raw, e.code);
            assert!(!e.title.is_empty());
            assert!(!e.suggestion.is_empty());
            assert!(!e.message.is_empty());
            assert_eq!(e.retryable, want != "E_PERMISSION");
        }
    }

    #[test]
    fn failure_diagnostic_has_command_exit_code_and_log_snippet() {
        let raw = "Blender 渲染失败\nexit code 2\nstderr: frame 12 missing texture\napi_key=sk-secret123";
        let mut err = classify_error(raw);
        err.command = TaskError::command_from_retry(Some(&serde_json::json!({"command":"blender_generate"})));
        assert_eq!(err.command, "blender_generate");
        assert_eq!(err.exit_code, Some(2));
        assert!(err.log_snippet.contains("frame 12 missing texture"));
        assert!(err.log_snippet.contains("sk-secret123")); // 原文未脱敏，脱敏由 jobs::redacted_summary 统一处理

        let rec = TaskRecord {
            id: "t-diag".into(), seq: 1, kind: "blender".into(), label: "Blender 渲染".into(),
            project: String::new(), status: "failed".into(), stage: "失败".into(), progress: None,
            started_at: 100, updated_at: 200, finished_at: Some(200), duration_ms: 100,
            error: Some(err), retry: None, summary: String::new(),
        };
        let text = rec.diagnostics_text();
        for want in ["命令：blender_generate", "退出码：2", "日志片段：", "frame 12 missing texture"] {
            assert!(text.contains(want), "诊断缺少「{}」: {}", want, text);
        }
    }

    #[test]
    fn restart_recovery_preserves_stage_progress_and_duration() {
        let retry = serde_json::json!({"command":"video_export"});
        let mut records = vec![TaskRecord {
            id: "t-stale".into(), seq: 1, kind: "video".into(), label: "短视频导出".into(),
            project: String::new(), status: "running".into(), stage: "正在导出第 3 段".into(),
            progress: Some(62), started_at: 1_000, updated_at: 9_000, finished_at: None,
            duration_ms: 0, error: None, retry: Some(retry), summary: String::new(),
        }];
        let recovered = mark_stale_running(&mut records, 99_000);
        assert_eq!(recovered.len(), 1);
        let rec = &records[0];
        assert_eq!(rec.status, "failed");
        assert!(rec.stage.contains("正在导出第 3 段"), "必须保留中断阶段: {}", rec.stage);
        assert_eq!(rec.progress, Some(62), "必须保留中断时进度");
        assert_eq!(rec.duration_ms, 8_000, "不能把应用关闭时间算进耗时");
        let err = rec.error.as_ref().unwrap();
        assert_eq!(err.code, "E_STALE_AFTER_RESTART");
        assert_eq!(err.command, "video_export");
        assert!(err.log_snippet.contains("正在导出第 3 段"));
        assert!(err.message.contains("保留"), "回执必须说明产物保留");
    }

    #[test]
    fn cancel_keeps_pids_registered_until_reaped() {
        let c = TaskCenter::new();
        let rec = c.begin_inner("blender", "Blender 渲染", "", None);
        c.register_pid_inner(&rec.id, 777);
        assert_eq!(c.pid_count(&rec.id), 1);
        let (cancelled, pids, newly) = c.cancel_inner(&rec.id).unwrap();
        assert!(newly);
        assert_eq!(pids, vec![777]);
        // 取消后进程仍登记，直到命令层验证回收完成才摘掉。
        assert_eq!(c.pid_count(&rec.id), 1);
        assert_eq!(c.reap_pids(&rec.id, &[777]), 1);
        assert_eq!(c.pid_count(&rec.id), 0);
        assert_eq!(cancelled.status, "cancelled");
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
        assert_eq!(err.code, "E_DEPENDENCY_MISSING");
        assert!(err.retryable);
        assert!(failed.diagnostics_text().contains("E_DEPENDENCY_MISSING"));

        let rec2 = c.begin_inner("video", "短视频解析", "", None);
        c.register_pid_inner(&rec2.id, 424242);
        let (cancelled, pids, newly) = c.cancel_inner(&rec2.id).unwrap();
        assert!(newly);
        assert_eq!(cancelled.status, "cancelled");
        assert_eq!(pids, vec![424242]);
        assert_eq!(cancelled.error.unwrap().code, "E_CANCELLED");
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
        assert_eq!(stale[0].error.as_ref().unwrap().code, "E_STALE_AFTER_RESTART");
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
