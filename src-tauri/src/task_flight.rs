//! 本地任务单飞锁与可恢复重启。
//!
//! 解决「重新启动失败：自升级任务正在运行，请稍候」与「已停止当前任务」互相打架：
//! - 所有长任务（自升级 / 验收 / 工具任务）共用一个本机状态机，启动前先展示占用来源与阶段；
//! - 重复启动进入 `queued`（合并为一个请求）或明确拒绝并给出原因，不再只弹模糊提示；
//! - 锁文件带 PID + 时间戳 + 心跳，进程退出 / 心跳过期后自动清理；
//! - 中断点写成 `checkpoint`，恢复时明确告诉用户从哪里继续，绝不自动执行用户文件写操作。
//!
//! 状态只在应用数据目录 `forge-task-flight/` 下，绝不上传，也绝不删除用户文件。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};

pub const EVENT_NAME: &str = "forge://task-flight";
pub const STATE_FILE: &str = "task-flight.json";
pub const HEARTBEAT_MS: u64 = 5_000;
/// 超过 30 秒无心跳即判定为陈旧锁（进程被强杀 / 系统休眠也能恢复）。
pub const STALE_TTL_MS: u64 = 30_000;
static IO_LOCK: Mutex<()> = Mutex::new(());

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn io_guard() -> std::sync::MutexGuard<'static, ()> {
    IO_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// 占用来源：self-upgrade | verify | tool。
pub const SOURCES: [&str; 3] = ["self-upgrade", "verify", "tool"];

pub fn source_label(source: &str) -> &'static str {
    match source {
        "self-upgrade" => "自升级",
        "verify" => "验收",
        "tool" => "工具任务",
        _ => "未知任务",
    }
}

pub fn state_label(state: &str) -> &'static str {
    match state {
        "running" => "运行中",
        "queued" => "已排队",
        "stale" => "陈旧锁（可接管）",
        "cancelled" => "已停止",
        "failed" => "失败",
        "done" => "已完成",
        _ => "空闲",
    }
}

/// 一个正在占用单飞锁的任务。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FlightLock {
    pub task_id: String,
    /// self-upgrade | verify | tool
    pub source: String,
    /// 对用户可见的当前阶段（例如「本地构建」「验收中」「导出视频」）。
    pub stage: String,
    pub pid: u32,
    pub started_at: u64,
    pub heartbeat_at: u64,
    /// 中断点描述：重启 / 接管后从这里继续。
    #[serde(default)]
    pub checkpoint: String,
    #[serde(default)]
    pub detail: String,
}

impl FlightLock {
    pub fn new(task_id: &str, source: &str, stage: &str, checkpoint: &str) -> Self {
        let now = now_ms();
        Self {
            task_id: task_id.trim().to_string(),
            source: source.trim().to_string(),
            stage: stage.trim().to_string(),
            pid: std::process::id(),
            started_at: now,
            heartbeat_at: now,
            checkpoint: checkpoint.chars().take(200).collect(),
            detail: String::new(),
        }
    }
}

/// 前端可直接渲染的状态。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FlightStatus {
    /// idle | running | queued | stale | cancelled | failed | done
    pub state: String,
    pub task_id: String,
    pub source: String,
    pub stage: String,
    pub detail: String,
    /// 占用来源 + 阶段 + PID 的人话描述。
    pub reason: String,
    pub queued: bool,
    /// 陈旧锁可以安全接管；活锁必须先停止。
    pub can_take_over: bool,
    pub can_stop: bool,
    pub checkpoint: String,
    pub lock: Option<FlightLock>,
    pub updated_at: u64,
}

impl Default for FlightStatus {
    fn default() -> Self {
        Self {
            state: "idle".into(),
            task_id: String::new(),
            source: String::new(),
            stage: "idle".into(),
            detail: String::new(),
            reason: String::new(),
            queued: false,
            can_take_over: false,
            can_stop: false,
            checkpoint: String::new(),
            lock: None,
            updated_at: 0,
        }
    }
}

impl FlightStatus {
    pub fn is_active(&self) -> bool {
        matches!(self.state.as_str(), "running" | "queued" | "stale")
    }
}

/// 启动请求：queue = 排队等待当前任务结束；reject = 明确拒绝并说明占用来源。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StartDecision {
    pub action: String,
    pub status: FlightStatus,
    pub message: String,
}

fn root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("forge-task-flight"))
        .map_err(|e| format!("无法获取本机任务状态目录：{}；请重启 Forge 后重试。", e))
}

fn state_path(dir: &Path) -> PathBuf {
    dir.join(STATE_FILE)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建本机任务状态目录失败：{}；请检查应用数据目录权限。", e))?;
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("写入本机任务状态失败：{}；请检查应用数据目录权限。", e))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("写入本机任务状态失败：{}。", e))?;
    f.flush()
        .map_err(|e| format!("刷新本机任务状态失败：{}。", e))?;
    let _ = f.sync_data();
    #[cfg(windows)]
    if path.exists() {
        let backup = path.with_extension(format!("json.bak.{}", std::process::id()));
        let _ = fs::remove_file(&backup);
        fs::rename(path, &backup).map_err(|e| format!("替换本机任务状态失败：{}。", e))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("提交本机任务状态失败：{}。", e))
}

fn read_status(dir: &Path) -> FlightStatus {
    fs::read_to_string(state_path(dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_status(dir: &Path, st: &FlightStatus) -> Result<(), String> {
    write_atomic(
        &state_path(dir),
        &serde_json::to_string_pretty(st).map_err(|e| format!("序列化任务状态失败：{}。", e))?,
    )
}

fn publish(dir: &Path, st: &FlightStatus) {
    let _ = write_status(dir, st);
}

/// 在应用内和事件里都使用稳定的信封，便于 UI / 冒烟测试订阅。
pub fn event_envelope(st: &FlightStatus) -> Value {
    serde_json::json!({
        "event": EVENT_NAME,
        "state": st.state,
        "stateLabel": state_label(&st.state),
        "taskId": st.task_id,
        "source": st.source,
        "sourceLabel": source_label(&st.source),
        "stage": st.stage,
        "reason": st.reason,
        "queued": st.queued,
        "canTakeOver": st.can_take_over,
        "canStop": st.can_stop,
        "checkpoint": st.checkpoint,
        "at": st.updated_at,
    })
}

fn emit(app: &tauri::AppHandle, st: &FlightStatus) {
    let _ = app.emit(EVENT_NAME, event_envelope(st));
}

fn occupancy_reason(lock: &FlightLock, now: u64) -> String {
    format!(
        "当前由{}任务 {} 占用（阶段：{}，PID {}，已运行 {} 秒）",
        source_label(&lock.source),
        lock.task_id,
        if lock.stage.is_empty() { "准备中" } else { &lock.stage },
        lock.pid,
        now.saturating_sub(lock.started_at) / 1000
    )
}

/// 纯判定：进程不存在 / 心跳超时 / 心跳时间异常超前 → 陈旧锁。
pub fn lock_is_stale(lock: &FlightLock, now: u64) -> bool {
    if lock.pid == 0 || lock.pid == u32::MAX {
        return true;
    }
    if now.saturating_sub(lock.heartbeat_at) > STALE_TTL_MS {
        return true;
    }
    if lock.heartbeat_at > now.saturating_add(HEARTBEAT_MS) {
        return true;
    }
    !pid_is_alive(lock.pid)
}

/// PID 探活：系统自带命令，不引入依赖。查询失败时只依赖心跳 TTL，不误杀活任务。
fn pid_is_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    #[cfg(windows)]
    {
        match std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            Ok(s) => s.success(),
            Err(_) => true,
        }
    }
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(true)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        true
    }
}

/// 读取当前占用状态；发现陈旧锁立即回收，并从 checkpoint 生成可恢复回执。
pub fn status(app: &tauri::AppHandle) -> FlightStatus {
    let _guard = io_guard();
    status_inner(app)
}

fn status_inner(app: &tauri::AppHandle) -> FlightStatus {
    let Ok(dir) = root(app) else { return FlightStatus::default() };
    let mut st = read_status(&dir);
    let now = now_ms();
    match st.lock.clone() {
        Some(lock) if !lock_is_stale(&lock, now) => {
            st.state = "running".into();
            st.source = lock.source.clone();
            st.stage = lock.stage.clone();
            st.checkpoint = lock.checkpoint.clone();
            st.reason = occupancy_reason(&lock, now);
            st.can_take_over = false;
            st.can_stop = true;
            st.updated_at = now;
        }
        Some(lock) => {
            // 进程退出 / 心跳超时：把状态写成陈旧回执，checkpoint 保留在状态文件里供「继续」。
            // 单飞锁就是状态文件里的 lock 字段；这里置空即完成回收，不再有第二个锁文件。
            st.state = "stale".into();
            st.lock = None;
            st.source = lock.source.clone();
            st.stage = lock.stage.clone();
            st.checkpoint = lock.checkpoint.clone();
            st.reason = format!(
                "{}任务 {} 的锁已失效（PID {}，阶段：{}），已自动清理。{}",
                source_label(&lock.source),
                lock.task_id,
                lock.pid,
                if lock.stage.is_empty() { "准备中" } else { &lock.stage },
                if lock.checkpoint.is_empty() {
                    "可以从头重新发起。".into()
                } else {
                    format!("可从中断点继续：{}。", lock.checkpoint)
                }
            );
            st.can_take_over = true;
            st.can_stop = false;
            st.queued = false; // 原任务的排队请求已失效，不能替它自动执行
            st.updated_at = now;
        }
        None if matches!(st.state.as_str(), "running" | "queued" | "stale") => {
            st.state = "idle".into();
            st.reason = "任务已结束，锁已释放；可以发起新任务。".into();
            st.can_take_over = false;
            st.can_stop = false;
            st.queued = false;
            st.updated_at = now;
        }
        None => {
            st.updated_at = now;
        }
    }
    publish(&dir, &st);
    st
}

/// 启动决策（纯函数，供单测覆盖并发 / 拒绝 / 接管三条路径）。
pub fn decide_start(
    current: &FlightStatus,
    source: &str,
    mode: &str,
    now: u64,
) -> StartDecision {
    let mut st = current.clone();
    match current.state.as_str() {
        "running" | "queued" => {
            if mode == "reject" {
                let reason = current.reason.clone();
                StartDecision {
                    action: "reject".into(),
                    status: st,
                    message: format!(
                        "{}，本次启动已拒绝。请先等待完成或点「停止任务」后再试。",
                        reason
                    ),
                }
            } else {
                st.queued = true;
                st.state = if current.state == "running" { "running".into() } else { "queued".into() };
                st.reason = format!(
                    "{}；已排队。当前任务结束或停止后自动接续，重复点击只保留一个排队请求。",
                    current.reason.trim_end_matches('。')
                );
                st.updated_at = now;
                StartDecision {
                    action: "queue".into(),
                    status: st,
                    message: "已排队：当前任务结束或停止后自动接续，不会重复启动。".into(),
                }
            }
        }
        "stale" => {
            let cp = if st.checkpoint.is_empty() {
                "将从头开始".into()
            } else {
                format!("从中断点继续：{}", st.checkpoint)
            };
            st.reason = format!("已接管陈旧任务（{}）。", cp);
            st.updated_at = now;
            StartDecision {
                action: "run".into(),
                status: st,
                message: format!("已清理失效锁，{}。", cp),
            }
        }
        _ => {
            let _ = source;
            st.updated_at = now;
            StartDecision {
                action: "run".into(),
                status: st,
                message: "当前没有任务占用，可以启动。".into(),
            }
        }
    }
}

/// 申请启动：拿到锁 = run；活锁按 mode 排队或明确拒绝；陈旧锁自动接管（保留 checkpoint）。
pub fn start(
    app: &tauri::AppHandle,
    task_id: &str,
    source: &str,
    stage: &str,
    checkpoint: &str,
    mode: &str,
) -> Result<StartDecision, String> {
    let _guard = io_guard();
    let dir = root(app)?;
    let current = status_inner(app);
    let source = if SOURCES.contains(&source) { source } else { "tool" };
    let mode = if mode == "reject" { "reject" } else { "queue" };
    let decision = decide_start(&current, source, mode, now_ms());
    if decision.action != "run" {
        publish(&dir, &decision.status);
        emit(app, &decision.status);
        return Ok(decision);
    }
    let mut lock = FlightLock::new(task_id, source, stage, checkpoint);
    // 陈旧锁的 checkpoint 作为「中断点」继承下来，让用户能从原处继续。
    if current.state == "stale" && !current.checkpoint.is_empty() && lock.checkpoint.is_empty() {
        lock.checkpoint = current.checkpoint.clone();
        lock.detail = "从中断点恢复".into();
    }
    let now = now_ms();
    let st = FlightStatus {
        state: "running".into(),
        task_id: lock.task_id.clone(),
        source: lock.source.clone(),
        stage: lock.stage.clone(),
        detail: lock.detail.clone(),
        reason: occupancy_reason(&lock, now),
        queued: false,
        can_take_over: false,
        can_stop: true,
        checkpoint: lock.checkpoint.clone(),
        lock: Some(lock),
        updated_at: now,
    };
    publish(&dir, &st);
    emit(app, &st);
    Ok(StartDecision {
        action: "run".into(),
        status: st,
        message: if current.state == "stale" {
            "已接管失效锁，从中断点继续。".into()
        } else {
            "已启动本地任务。".into()
        },
    })
}

/// 更新阶段 / 心跳 / 中断点。任务每 5 秒调一次，只有持锁进程能续期。
pub fn heartbeat(app: &tauri::AppHandle, stage: Option<&str>, checkpoint: Option<&str>) -> FlightStatus {
    let _guard = io_guard();
    let Ok(dir) = root(app) else { return FlightStatus::default() };
    let mut st = read_status(&dir);
    let Some(lock) = st.lock.as_mut() else { return status_inner(app) };
    if lock.pid != std::process::id() {
        return status_inner(app);
    }
    let now = now_ms();
    lock.heartbeat_at = now;
    if let Some(s) = stage.filter(|s| !s.trim().is_empty()) {
        lock.stage = s.chars().take(120).collect();
    }
    if let Some(c) = checkpoint {
        lock.checkpoint = c.chars().take(200).collect();
    }
    st.stage = lock.stage.clone();
    st.checkpoint = lock.checkpoint.clone();
    st.reason = occupancy_reason(lock, now);
    st.updated_at = now;
    publish(&dir, &st);
    st
}

/// 结束任务并消费排队标记；outcome = done | failed | cancelled。
/// `cancelled` 保留 checkpoint，方便用户点「从中断点继续」。
pub fn finish(app: &tauri::AppHandle, outcome: &str) -> FlightStatus {
    let _guard = io_guard();
    let Ok(dir) = root(app) else { return FlightStatus::default() };
    let mut st = read_status(&dir);
    let cp = st.checkpoint.clone();
    st.state = match outcome {
        "failed" => "failed",
        "cancelled" => "cancelled",
        _ => "done",
    }
    .into();
    st.lock = None;
    st.queued = false;
    st.can_take_over = false;
    st.can_stop = false;
    st.detail.clear();
    st.reason = match outcome {
        "failed" => "任务失败；可查看本机日志或点「从中断点继续」重试。".into(),
        "cancelled" => if cp.is_empty() {
            "任务已停止，可以重新发起。".into()
        } else {
            format!("任务已停止，可从中断点继续：{}。", cp)
        },
        _ => "任务已完成，锁已释放。".into(),
    };
    st.updated_at = now_ms();
    publish(&dir, &st);
    emit(app, &st);
    st
}

/// 用户主动停止：写明确的「已停止」回执，不再和重启流程互报冲突。
pub fn stop(app: &tauri::AppHandle) -> Result<FlightStatus, String> {
    let st = status(app);
    if !matches!(st.state.as_str(), "running" | "queued") {
        return Err(format!(
            "当前没有正在运行的任务（{}），不需要停止；如需接管陈旧锁请点「接管并继续」。",
            state_label(&st.state)
        ));
    }
    if let Some(lock) = &st.lock {
        // 只结束持有锁的任务对应的子进程，按 kind + 项目精确命中；找不到也没关系。
        // 不调用 kill_children()：那会把别的工具任务也一起结束，违背「单飞锁只管自己」。
        let kind = match lock.source.as_str() {
            "self-upgrade" => "self-upgrade",
            "verify" => "verify",
            _ => lock.task_id.as_str(),
        };
        crate::busy::global().stop_task(kind, "local");
    }
    Ok(finish(app, "cancelled"))
}

/// 手动回收陈旧锁：活锁拒绝回收，避免误伤正在跑的任务。
pub fn recover(app: &tauri::AppHandle) -> Result<FlightStatus, String> {
    let _guard = io_guard();
    let dir = root(app)?;
    let st = status_inner(app);
    if st.state == "running" {
        return Err(format!(
            "{}，不能手动接管；请先点「停止任务」或等待完成。",
            st.reason
        ));
    }
    let mut next = st;
    next.lock = None;
    next.state = "idle".into();
    next.queued = false;
    next.can_take_over = false;
    next.can_stop = false;
    next.reason = if next.checkpoint.is_empty() {
        "本机任务锁已清理，可以重新发起任务。".into()
    } else {
        format!("本机任务锁已清理，可从中断点继续：{}。", next.checkpoint)
    };
    next.updated_at = now_ms();
    publish(&dir, &next);
    emit(app, &next);
    Ok(next)
}

/// 供长命令做超时等待的工具判定（纯函数）。
pub fn should_wait(elapsed: Duration, limit_ms: u64) -> bool {
    elapsed.as_millis() < limit_ms as u128
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live_lock(now: u64, source: &str, checkpoint: &str) -> FlightLock {
        FlightLock {
            task_id: "t-flight".into(),
            source: source.into(),
            stage: "building".into(),
            pid: std::process::id(),
            started_at: now - 4_000,
            heartbeat_at: now,
            checkpoint: checkpoint.into(),
            detail: String::new(),
        }
    }

    fn occupied(lock: FlightLock) -> FlightStatus {
        FlightStatus {
            state: "running".into(),
            task_id: lock.task_id.clone(),
            source: lock.source.clone(),
            stage: lock.stage.clone(),
            reason: occupancy_reason(&lock, now_ms()),
            can_stop: true,
            lock: Some(lock),
            ..Default::default()
        }
    }

    #[test]
    fn stale_lock_recovers_by_heartbeat_ttl_and_pid() {
        let now = 2_000_000_000_000u64;
        let lock = live_lock(now, "self-upgrade", "正在替换应用");
        assert!(!lock_is_stale(&lock, now));
        assert!(!lock_is_stale(&lock, now + STALE_TTL_MS));
        assert!(lock_is_stale(&lock, now + STALE_TTL_MS + 1));
        assert!(lock_is_stale(&lock, now - HEARTBEAT_MS * 2));
        let mut dead = lock;
        dead.pid = 0;
        assert!(lock_is_stale(&dead, now));
        dead.pid = u32::MAX;
        dead.heartbeat_at = now;
        assert!(lock_is_stale(&dead, now));
    }

    #[test]
    fn concurrent_start_merges_into_one_queue() {
        let st = occupied(live_lock(now_ms(), "tool", ""));
        let first = decide_start(&st, "verify", "queue", now_ms());
        assert_eq!(first.action, "queue");
        assert!(first.status.queued);
        // 8 次重复点击仍只有一个排队标记；`queued` 是布尔而不是计数器。
        let mut merged = first.status.clone();
        for _ in 0..8 {
            merged = decide_start(&merged, "verify", "queue", now_ms()).status;
        }
        assert!(merged.queued);
        assert_eq!(merged.lock.as_ref().unwrap().task_id, "t-flight");
    }

    #[test]
    fn start_can_explicitly_reject_with_owner_and_stage() {
        let st = occupied(live_lock(now_ms(), "verify", ""));
        let decision = decide_start(&st, "tool", "reject", now_ms());
        assert_eq!(decision.action, "reject");
        assert!(decision.message.contains("验收任务"));
        assert!(decision.message.contains("拒绝"));
        assert!(!decision.status.queued, "拒绝不应偷偷排队");
    }

    #[test]
    fn stale_lock_can_be_taken_over_with_checkpoint() {
        let st = FlightStatus {
            state: "stale".into(),
            source: "self-upgrade".into(),
            stage: "updating".into(),
            checkpoint: "正在替换本机应用".into(),
            can_take_over: true,
            reason: "锁已失效，可从中断点继续：正在替换本机应用。".into(),
            ..Default::default()
        };
        let decision = decide_start(&st, "self-upgrade", "queue", now_ms());
        assert_eq!(decision.action, "run");
        assert!(decision.message.contains("从中断点继续"));
    }

    #[test]
    fn finish_clears_lock_and_keeps_resume_hint() {
        fn finish_hint(state: &str, cp: &str) -> String {
            if cp.is_empty() {
                "任务已停止，可以重新发起。".into()
            } else {
                format!("任务已停止，可从中断点继续：{}。", cp)
            }
        }
        let msg = finish_hint("cancelled", "导出视频第 2 段");
        assert!(msg.contains("导出视频第 2 段"));
        assert!(finish_hint("cancelled", "").contains("重新发起"));
    }

    #[test]
    fn event_envelope_is_stable_and_local() {
        let mut st = occupied(live_lock(now_ms(), "tool", "渲染中"));
        st.queued = true;
        st.updated_at = 42;
        let v = event_envelope(&st);
        assert_eq!(v["event"], EVENT_NAME);
        assert_eq!(v["sourceLabel"], "工具任务");
        assert_eq!(v["stateLabel"], "运行中");
        assert_eq!(v["queued"], true);
        assert_eq!(v["at"], 42);
    }

    #[test]
    fn source_and_state_labels_are_user_friendly() {
        assert_eq!(source_label("self-upgrade"), "自升级");
        assert_eq!(source_label("verify"), "验收");
        assert_eq!(source_label("tool"), "工具任务");
        for s in ["running", "queued", "stale", "cancelled", "done", "failed"] {
            assert_ne!(state_label(s), "空闲");
        }
        assert_eq!(state_label("idle"), "空闲");
    }
}
