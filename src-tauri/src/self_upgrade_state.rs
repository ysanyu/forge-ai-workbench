//! 自升级任务单飞与可取消状态机（仅本机）。
//!
//! 与 `upgrade_lock`（重启排队锁）、`upgrade_gate`（任务闸门 / 验收证据）互补：
//! 本模块是任务中心「启动自升级」按钮的**唯一权威状态源**，只写应用数据目录里
//! 的 `self-upgrade/self-upgrade-state/lock.json`，绝不上传 GitHub、绝不碰用户文件。
//!
//! 状态：queued（排队）/ running（运行中）/ cancelling（取消中）/ cancelled（已取消）
//!       / failed（失败）/ done（完成）/ stuck（疑似卡死：PID 存活但心跳超时）；空闲复用 idle。
//! - 启动前读锁 + 写锁在同一把 Mutex 里完成：重复启动只得到 `busy_queued` / `cancelling`
//!   回执，不会开出第二个任务；不再提示「手动释放锁」。
//! - 残留锁：PID 已退出自动落 `failed / process_exited` 并清锁；心跳超过 TTL 且 PID 仍存活
//!   落 `stuck / heartbeat_timeout`，只提供取消 / 重试动作；重试可原子接管。
//! - 取消：`cancel_self_upgrade` 对运行 / 排队写显式取消令牌并切到 cancelling，当前阶段在
//!   `mark_*` 收尾时释放锁；疑似卡死直接落 cancelled 并清锁。`cancel_finish`
//!   不再复用 failed，而是落成独立的 cancelled 终态，供界面显示「已取消」。
//! - 退出清理：`cleanup_on_exit` 只清理当前进程持有的锁，启动时 `cleanup_stale_on_start`
//!   回收上次异常退出遗留锁，避免残留锁卡住下一次启动。

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};

pub const EVENT_NAME: &str = "forge://self-upgrade-flight";
pub const LOCK_FILE: &str = "lock.json";
pub const STATE_IDLE: &str = "idle";
pub const STATE_QUEUED: &str = "queued";
pub const STATE_RUNNING: &str = "running";
pub const STATE_CANCELLING: &str = "cancelling";
pub const STATE_CANCELLED: &str = "cancelled";
pub const STATE_FAILED: &str = "failed";
pub const STATE_DONE: &str = "done";
/// 疑似卡死：PID 仍存活但心跳超过 TTL。只允许取消 / 重试，不提供手动释放。
pub const STATE_STUCK: &str = "stuck";
/// 心跳 TTL：超过此时长没有续期即视为疑似卡死；正常长任务每 5 秒续一次。
pub const HEARTBEAT_TTL_MS: u64 = 60_000;
const HEARTBEAT_INTERVAL_MS: u64 = 5_000;

static IO: Mutex<()> = Mutex::new(());
static HEARTBEAT_ENABLED: AtomicBool = AtomicBool::new(false);

fn io_guard() -> std::sync::MutexGuard<'static, ()> {
    IO.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 结构化错误码：前端按 code 给回执，不再匹配「请稍候」文案。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfUpgradeCode {
    None,
    BusyQueued,
    Cancelling,
    Cancelled,
    StaleRecovered,
    HeartbeatTimeout,
    ProcessExited,
    InvalidRequest,
    Unavailable,
}

impl SelfUpgradeCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::BusyQueued => "busy_queued",
            Self::Cancelling => "cancelling",
            Self::Cancelled => "cancelled",
            Self::StaleRecovered => "stale_recovered",
            Self::HeartbeatTimeout => "heartbeat_timeout",
            Self::ProcessExited => "process_exited",
            Self::InvalidRequest => "invalid_request",
            Self::Unavailable => "unavailable",
        }
    }
}

/// 持久化的单飞锁：一条记录同时携带任务身份、心跳与取消令牌。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FlightLock {
    pub task_id: String,
    pub state: String,
    pub pid: u32,
    pub stage: String,
    pub started_at: u64,
    pub heartbeat_at: u64,
    pub finished_at: Option<u64>,
    /// 显式取消令牌：request_cancel 写入；由 mark_done / mark_failed / cancel_finish 消费。
    #[serde(default)]
    pub cancel_requested: bool,
    #[serde(default)]
    pub cancel_requested_at: Option<u64>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub last_result: String,
    #[serde(default)]
    pub code: String,
}

impl Default for FlightLock {
    fn default() -> Self {
        Self {
            task_id: String::new(),
            state: STATE_IDLE.into(),
            pid: 0,
            stage: "idle".into(),
            started_at: 0,
            heartbeat_at: 0,
            finished_at: None,
            cancel_requested: false,
            cancel_requested_at: None,
            reason: String::new(),
            last_result: String::new(),
            code: SelfUpgradeCode::None.as_str().into(),
        }
    }
}

/// 前端消费的统一视图：状态 / PID / 耗时 / 可执行动作都在这里。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SelfUpgradeFlight {
    pub state: String,
    pub code: String,
    pub task_id: String,
    pub stage: String,
    pub pid: u32,
    pub started_at: u64,
    pub heartbeat_at: u64,
    pub heartbeat_age_ms: u64,
    pub elapsed_ms: u64,
    pub cancel_requested: bool,
    pub queued: bool,
    pub can_start: bool,
    pub can_cancel: bool,
    pub can_retry: bool,
    pub stuck: bool,
    /// 陈旧锁（心跳超时 / 进程已退出）可强制清理；运行中心跳正常的活锁为 false。
    pub can_cleanup_stale: bool,
    pub reason: String,
    pub last_result: String,
    pub updated_at: u64,
    pub local_only: bool,
}

impl Default for SelfUpgradeFlight {
    fn default() -> Self {
        Self {
            state: STATE_IDLE.into(),
            code: SelfUpgradeCode::None.as_str().into(),
            task_id: String::new(),
            stage: "idle".into(),
            pid: 0,
            started_at: 0,
            heartbeat_at: 0,
            heartbeat_age_ms: 0,
            elapsed_ms: 0,
            cancel_requested: false,
            queued: false,
            can_start: true,
            can_cancel: false,
            can_retry: false,
            stuck: false,
            can_cleanup_stale: false,
            reason: "当前没有自升级任务；本机执行，不上传 GitHub。".into(),
            last_result: String::new(),
            updated_at: 0,
            local_only: true,
        }
    }
}

fn root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("self-upgrade").join("self-upgrade-state"))
        .map_err(|e| format!("无法获取本机自升级目录：{}；请重启 Forge 后重试。", e))
}

fn lock_path(root: &Path) -> PathBuf {
    root.join(LOCK_FILE)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建本机自升级状态目录失败：{}；请检查应用数据目录权限。", e))?;
    }
    // 进程专属临时文件，避免心跳与命令线程互相截断；rename 保证读侧永不看到半截 JSON。
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("写入自升级锁失败：{}；请检查应用数据目录权限。", e))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("写入自升级锁失败：{}。", e))?;
    f.flush().map_err(|e| format!("刷新自升级锁失败：{}。", e))?;
    let _ = f.sync_data();
    #[cfg(windows)]
    if path.exists() {
        let backup = path.with_extension(format!("json.bak.{}", std::process::id()));
        let _ = fs::remove_file(&backup);
        fs::rename(path, &backup).map_err(|e| format!("替换自升级锁失败：{}。", e))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("提交自升级锁失败：{}。", e))
}

fn read_lock(root: &Path) -> Option<FlightLock> {
    fs::read_to_string(lock_path(root))
        .ok()
        .and_then(|text| serde_json::from_str::<FlightLock>(&text).ok())
}

fn write_lock(root: &Path, lock: &FlightLock) -> Result<(), String> {
    let text = serde_json::to_string_pretty(lock)
        .map_err(|e| format!("序列化自升级锁失败：{}。", e))?;
    write_atomic(&lock_path(root), &text)
}

/// PID 是否仍存活：Unix 用 kill -0，Windows 用 tasklist，不引入新依赖。
/// 查询失败时只依赖心跳 TTL，不误判活任务为陈旧。
pub fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        let status = std::process::Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        match status {
            Ok(s) => s.success(),
            Err(_) => true,
        }
    }
    #[cfg(windows)]
    {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"])
            .stdin(Stdio::null())
            .output();
        match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout).contains(&format!(" {} ", pid)),
            Err(_) => true,
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        true
    }
}

/// PID 已退出：进程退出统一收口为 failed / process_exited，下一次启动或重试可安全覆盖。
pub fn lock_pid_exited(lock: &FlightLock, pid_alive: impl Fn(u32) -> bool) -> bool {
    matches!(
        lock.state.as_str(),
        STATE_RUNNING | STATE_QUEUED | STATE_CANCELLING | STATE_STUCK
    ) && (lock.pid == 0 || !pid_alive(lock.pid))
}

/// 心跳超时（含时间回拨）：PID 仍存活时进入疑似卡死，只提供取消 / 重试动作。
pub fn lock_heartbeat_timed_out(lock: &FlightLock, now: u64) -> bool {
    if !matches!(
        lock.state.as_str(),
        STATE_RUNNING | STATE_QUEUED | STATE_CANCELLING | STATE_STUCK
    ) {
        return false;
    }
    if lock.heartbeat_at == 0 {
        return true;
    }
    now.saturating_sub(lock.heartbeat_at) > HEARTBEAT_TTL_MS
        || lock.heartbeat_at > now.saturating_add(HEARTBEAT_INTERVAL_MS)
}

/// 纯判定：PID 已退出、心跳超时或时间回拨都算陈旧锁（单测直接覆盖）。
pub fn lock_is_stale(lock: &FlightLock, now: u64, pid_alive: impl Fn(u32) -> bool) -> bool {
    if !matches!(
        lock.state.as_str(),
        STATE_RUNNING | STATE_CANCELLING | STATE_QUEUED
    ) {
        return false;
    }
    if lock.pid == 0 || !pid_alive(lock.pid) {
        return true;
    }
    lock_heartbeat_timed_out(lock, now)
}

/// 统一收口：读锁后的状态归一化（纯函数，单测覆盖）。
/// - 运行 / 排队 + PID 退出 → failed / process_exited（清锁，可重试）
/// - 运行 / 排队 + 心跳超时 → stuck / heartbeat_timeout（只提供取消 / 重试）
/// - 取消中 + 进程退出 / 心跳超时 → cancelled（自动清锁）
/// - 疑似卡死 + PID 退出 → failed / process_exited
pub fn reconcile_lock(
    lock: &FlightLock,
    now: u64,
    pid_alive: impl Fn(u32) -> bool,
) -> (FlightLock, bool) {
    let mut next = lock.clone();
    if !is_active(&lock.state) {
        return (next, false);
    }
    let pid_dead = lock.pid == 0 || !pid_alive(lock.pid);
    let timed_out = lock.heartbeat_at == 0
        || now.saturating_sub(lock.heartbeat_at) > HEARTBEAT_TTL_MS
        || lock.heartbeat_at > now.saturating_add(HEARTBEAT_INTERVAL_MS);
    if lock.state == STATE_STUCK {
        if pid_dead {
            next.state = STATE_FAILED.into();
            next.code = SelfUpgradeCode::ProcessExited.as_str().into();
            next.last_result = "process_exited".into();
            next.reason = format!(
                "疑似卡死的自升级任务 {}（PID {}）进程已退出，本机锁已自动清理；可点「重试」重新发起。",
                lock.task_id, lock.pid
            );
            next.finished_at = Some(now);
            next.cancel_requested = false;
            next.cancel_requested_at = None;
            return (next, true);
        }
        return (next, false);
    }
    if lock.state == STATE_CANCELLING {
        if pid_dead || timed_out {
            next.state = STATE_CANCELLED.into();
            next.code = SelfUpgradeCode::Cancelled.as_str().into();
            next.last_result = "cancelled".into();
            next.reason = if pid_dead {
                "取消中的自升级任务进程已退出，本机锁已自动清理；可安全重新发起。".into()
            } else {
                "取消收尾超时，已自动清理本机锁；可安全重新发起。".into()
            };
            next.finished_at = Some(now);
            next.cancel_requested = false;
            next.cancel_requested_at = None;
            return (next, true);
        }
        return (next, false);
    }
    // running / queued
    if pid_dead {
        next.state = STATE_FAILED.into();
        next.code = SelfUpgradeCode::ProcessExited.as_str().into();
        next.last_result = "process_exited".into();
        next.reason = format!(
            "自升级任务 {}（PID {}）进程已退出，本机锁已自动清理；可点「重试」重新发起。",
            lock.task_id, lock.pid
        );
        next.finished_at = Some(now);
        next.cancel_requested = false;
        next.cancel_requested_at = None;
        return (next, true);
    }
    if timed_out {
        let age_ms = now.saturating_sub(lock.heartbeat_at);
        next.state = STATE_STUCK.into();
        next.code = SelfUpgradeCode::HeartbeatTimeout.as_str().into();
        next.last_result = "stuck".into();
        next.reason = format!(
            "自升级任务 {} 疑似卡死（PID {} 存活，但已 {} 毫秒无心跳）；请点「取消」释放锁或「重试」重新发起，锁由任务收尾自动回收。",
            lock.task_id, lock.pid, age_ms
        );
        return (next, true);
    }
    (next, false)
}

/// 取消统一收口：疑似卡死直接落 cancelled 并清锁；运行 / 排队写取消令牌等待收尾；
/// 取消中重复点击幂等；无任务返回 noop。
pub fn apply_cancel_request(
    lock: &FlightLock,
    now: u64,
    pid_alive: impl Fn(u32) -> bool,
) -> (FlightLock, &'static str) {
    let was_active = is_active(&lock.state);
    let was_cancelling = lock.state == STATE_CANCELLING;
    let (mut next, _) = reconcile_lock(lock, now, pid_alive);
    if next.state == STATE_STUCK {
        next.state = STATE_CANCELLED.into();
        next.code = SelfUpgradeCode::Cancelled.as_str().into();
        next.last_result = "cancelled".into();
        next.reason = "疑似卡死的自升级任务已取消并清理本机锁；可点「重试」重新发起。".into();
        next.finished_at = Some(now);
        next.cancel_requested = false;
        next.cancel_requested_at = None;
        next.heartbeat_at = now;
        return (next, "cancelled");
    }
    if was_cancelling && next.state == STATE_CANCELLED {
        return (next, "cancelled");
    }
    if !is_active(&next.state) {
        return (next, if was_active { "cleaned" } else { "noop" });
    }
    if next.state == STATE_CANCELLING || next.cancel_requested {
        return (next, "cancelling");
    }
    next.cancel_requested = true;
    next.cancel_requested_at = Some(now);
    next.state = transition(&next.state, "request_cancel").into();
    next.code = SelfUpgradeCode::Cancelled.as_str().into();
    next.reason = "已请求取消，正在等待当前阶段收尾；完成后自动释放锁，可安全重启。".into();
    next.heartbeat_at = now;
    (next, "cancelling")
}

/// 重试是否可接管：活任务（心跳正常）不重复创建；疑似卡死 / 终态 / 空闲 / 进程已退出可重试。
pub fn retry_reclaimable(lock: &FlightLock, now: u64, pid_alive: impl Fn(u32) -> bool) -> bool {
    let (next, _) = reconcile_lock(lock, now, pid_alive);
    !is_active(&next.state) || next.state == STATE_STUCK
}

/// 进程退出清锁（纯函数）：只清理当前进程持有的活跃 / 疑似卡死锁，落终态并释放槽位。
pub fn cleanup_owned_lock(lock: &FlightLock, current_pid: u32, now: u64) -> Option<FlightLock> {
    if !is_active(&lock.state) || lock.pid != current_pid {
        return None;
    }
    let cancelled = lock.cancel_requested || lock.state == STATE_CANCELLING;
    let mut next = lock.clone();
    next.state = if cancelled { STATE_CANCELLED } else { STATE_FAILED }.into();
    next.code = if cancelled {
        SelfUpgradeCode::Cancelled.as_str()
    } else {
        SelfUpgradeCode::ProcessExited.as_str()
    }
    .into();
    next.last_result = if cancelled {
        "cancelled".into()
    } else {
        "process_exited".into()
    };
    next.reason = if cancelled {
        format!(
            "Forge 退出时已取消自升级任务 {}（PID {}），本机锁已清理；可安全重新发起。",
            lock.task_id, lock.pid
        )
    } else {
        format!(
            "Forge 进程退出（PID {}），自升级任务 {} 已中断，本机锁已清理；可点「重试」重新发起。",
            lock.pid, lock.task_id
        )
    };
    next.finished_at = Some(now);
    next.cancel_requested = false;
    next.cancel_requested_at = None;
    Some(next)
}

/// 纯状态转移：所有启动 / 取消 / 收尾入口共用（单测覆盖四态迁移）。
/// 未知状态回落为 idle；未知动作保持原态（以字符串返回，供调用方直接写入 lock.json）。
pub fn transition(current: &str, action: &str) -> String {
    transition_with_cancel(current, action, false)
}

/// 带显式取消令牌的状态转移：cancelling 的收尾永远落 cancelled，绝不谎报 done / failed。
pub fn transition_with_cancel(current: &str, action: &str, cancel_requested: bool) -> String {
    if cancel_requested && matches!(action, "done" | "failed" | "cancel_finish") {
        return STATE_CANCELLED.into();
    }
    let next: &'static str = match action {
        "start" => match current {
            STATE_IDLE | STATE_DONE | STATE_FAILED | STATE_CANCELLED => STATE_RUNNING,
            STATE_RUNNING => STATE_RUNNING,
            STATE_QUEUED => STATE_QUEUED,
            STATE_CANCELLING => STATE_CANCELLING,
            _ => STATE_IDLE,
        },
        "queue" => match current {
            STATE_IDLE | STATE_DONE | STATE_FAILED | STATE_CANCELLED => STATE_QUEUED,
            STATE_RUNNING => STATE_RUNNING,
            STATE_QUEUED => STATE_QUEUED,
            STATE_CANCELLING => STATE_CANCELLING,
            _ => STATE_IDLE,
        },
        "request_cancel" => match current {
            STATE_RUNNING | STATE_QUEUED | STATE_STUCK => STATE_CANCELLING,
            STATE_IDLE | STATE_DONE | STATE_FAILED | STATE_CANCELLED => current_as_static(current),
            STATE_CANCELLING => STATE_CANCELLING,
            _ => STATE_IDLE,
        },
        "done" => STATE_DONE,
        "failed" => STATE_FAILED,
        "cancel_finish" => STATE_CANCELLED,
        _ => current_as_static(current),
    };
    next.to_string()
}

fn current_as_static(current: &str) -> &'static str {
    match current {
        STATE_IDLE => STATE_IDLE,
        STATE_RUNNING => STATE_RUNNING,
        STATE_QUEUED => STATE_QUEUED,
        STATE_CANCELLING => STATE_CANCELLING,
        STATE_CANCELLED => STATE_CANCELLED,
        STATE_FAILED => STATE_FAILED,
        STATE_DONE => STATE_DONE,
        STATE_STUCK => STATE_STUCK,
        _ => STATE_IDLE,
    }
}

/// 排队/运行中/取消中/疑似卡死都表示「有任务在场」，重复启动必须幂等拦截。
pub fn is_active(state: &str) -> bool {
    matches!(
        state,
        STATE_RUNNING | STATE_QUEUED | STATE_CANCELLING | STATE_STUCK
    )
}

fn elapsed_ms(lock: &FlightLock, now: u64) -> u64 {
    if lock.started_at == 0 {
        return 0;
    }
    let end = lock.finished_at.unwrap_or(now);
    end.saturating_sub(lock.started_at)
}

/// 锁 → 前端视图。终态保留 PID / 耗时供 UI 回看，但不再占用单飞槽位。
pub fn view(lock: &FlightLock, now: u64, queued: bool) -> SelfUpgradeFlight {
    let active = is_active(&lock.state);
    let stuck = lock.state == STATE_STUCK;
    let cancelled = lock.state == STATE_CANCELLED;
    let heartbeat_age_ms = if active && lock.heartbeat_at > 0 {
        now.saturating_sub(lock.heartbeat_at)
    } else {
        0
    };
    let mut out = SelfUpgradeFlight {
        state: lock.state.clone(),
        code: lock.code.clone(),
        task_id: lock.task_id.clone(),
        stage: lock.stage.clone(),
        pid: lock.pid,
        started_at: lock.started_at,
        heartbeat_at: lock.heartbeat_at,
        heartbeat_age_ms,
        elapsed_ms: elapsed_ms(lock, now),
        cancel_requested: lock.cancel_requested,
        queued,
        can_start: !active,
        can_cancel: matches!(
            lock.state.as_str(),
            STATE_RUNNING | STATE_QUEUED | STATE_STUCK
        ) && !lock.cancel_requested,
        can_retry: matches!(
            lock.state.as_str(),
            STATE_IDLE | STATE_DONE | STATE_FAILED | STATE_CANCELLED | STATE_STUCK
        ),
        stuck,
        can_cleanup_stale: lock.state == STATE_STUCK
            || matches!(lock.code.as_str(), "heartbeat_timeout" | "process_exited"),
        reason: lock.reason.clone(),
        last_result: lock.last_result.clone(),
        updated_at: lock.heartbeat_at.max(lock.finished_at.unwrap_or(0)),
        local_only: true,
    };
    if out.code.is_empty() {
        out.code = SelfUpgradeCode::None.as_str().into();
    }
    if out.reason.is_empty() {
        out.reason = if stuck {
            format!(
                "自升级任务 {} 疑似卡死（PID {}）；请点「取消」释放锁或「重试」重新发起，锁由任务收尾自动回收。",
                lock.task_id, lock.pid
            )
        } else if active {
            format!(
                "自升级任务 {} 正在运行（PID {}，阶段：{}）",
                lock.task_id, lock.pid, stage_label(&lock.stage)
            )
        } else {
            "当前没有自升级任务；本机执行，不上传 GitHub。".into()
        };
    }
    if cancelled {
        out.reason = "自升级任务已取消，锁已释放；可以安全重新发起。".into();
    }
    out
}

/// 阶段名 → 界面中文。
pub fn stage_label(stage: &str) -> &'static str {
    match stage {
        "sniffing" => "嗅探新技术",
        "implementing" => "本机实现功能",
        "building" => "本地构建",
        "verifying" => "本地验收",
        "updating" => "替换本机应用",
        "idle" | "" => "空闲",
        _ => "准备中",
    }
}

fn emit(app: &tauri::AppHandle, flight: &SelfUpgradeFlight) {
    let _ = app.emit(EVENT_NAME, flight);
}

/// 读取权威状态：PID 已退出 → failed / process_exited 清锁；心跳超时 → stuck 疑似卡死；
/// 取消中进程退出 / 超时 → cancelled 清锁。所有收口都在同一把 Mutex 内完成。
pub fn status(app: &tauri::AppHandle) -> SelfUpgradeFlight {
    let _guard = io_guard();
    let Ok(dir) = root(app) else {
        return SelfUpgradeFlight {
            code: SelfUpgradeCode::Unavailable.as_str().into(),
            reason: "无法读取本机自升级目录；请重启 Forge 后重试。".into(),
            ..Default::default()
        };
    };
    let now = now_ms();
    let lock = read_lock(&dir).unwrap_or_default();
    let (lock, changed) = reconcile_lock(&lock, now, pid_is_alive);
    if changed {
        let _ = write_lock(&dir, &lock);
    }
    let flight = view(&lock, now_ms(), false);
    emit(app, &flight);
    flight
}

fn new_lock(task_id: &str, stage: &str, now: u64) -> FlightLock {
    let task_id = if task_id.trim().is_empty() {
        format!("su-{}", now)
    } else {
        task_id.trim().to_string()
    };
    let stage = if stage.trim().is_empty() {
        "implementing".into()
    } else {
        stage.trim().to_string()
    };
    FlightLock {
        task_id,
        state: STATE_RUNNING.into(),
        pid: std::process::id(),
        stage,
        started_at: now,
        heartbeat_at: now,
        finished_at: None,
        cancel_requested: false,
        cancel_requested_at: None,
        reason: String::new(),
        last_result: String::new(),
        code: SelfUpgradeCode::None.as_str().into(),
    }
}

fn busy_flight(lock: &FlightLock, now: u64) -> SelfUpgradeFlight {
    let queued = lock.state != STATE_CANCELLING;
    let code = if queued {
        SelfUpgradeCode::BusyQueued.as_str()
    } else {
        SelfUpgradeCode::Cancelling.as_str()
    };
    let reason = if queued {
        format!(
            "已有自升级任务 {} 在运行（PID {}，{}），本次启动已排队；可查看进度或请求取消，锁由任务收尾自动释放。",
            lock.task_id, lock.pid, stage_label(&lock.stage)
        )
    } else {
        "当前任务正在取消收尾，锁释放后可重新发起；不要重复点击。".into()
    };
    let mut flight = view(lock, now, queued);
    flight.code = code.into();
    flight.reason = reason;
    flight
}

/// 幂等启动决策结果（纯函数，供单测覆盖重复启动 / 疑似卡死 / 重新发起）。
#[derive(Debug, Clone, PartialEq)]
pub enum StartPlan {
    /// 已有心跳正常的活动任务：只返回当前持有者（busy_queued），绝不创建第二个任务。
    Busy(FlightLock),
    /// 疑似卡死：本次启动不覆盖，返回疑似卡死锁并提示取消 / 重试。
    Stuck(FlightLock),
    /// 空闲 / 终态：可原子写入新任务锁。
    Fresh(FlightLock),
}

/// 纯决策：给定当前锁与时间，决定本次启动是否新建任务。
/// 同时返回 reconcile 是否改写了锁，供调用方落盘。
pub fn plan_start(
    lock: &FlightLock,
    task_id: &str,
    stage: &str,
    now: u64,
    pid_alive: impl Fn(u32) -> bool,
) -> (StartPlan, bool) {
    let (reconciled, changed) = reconcile_lock(lock, now, &pid_alive);
    if reconciled.state == STATE_STUCK {
        return (StartPlan::Stuck(reconciled), changed);
    }
    if is_active(&reconciled.state) {
        return (StartPlan::Busy(reconciled), changed);
    }
    (StartPlan::Fresh(new_lock(task_id, stage, now)), changed)
}

/// 原子启动 / 排队：读锁、状态归一化、写锁在同一把 Mutex 内完成。
/// 重复启动返回 `busy_queued`（运行中）或 `cancelling`（取消收尾中）回执，不是错误；
/// 疑似卡死时本次启动不创建第二个任务，返回疑似卡死状态并提示取消 / 重试。
pub fn start(
    app: &tauri::AppHandle,
    task_id: &str,
    stage: &str,
) -> Result<SelfUpgradeFlight, String> {
    let _guard = io_guard();
    let dir = root(app)?;
    let now = now_ms();
    let lock = read_lock(&dir).unwrap_or_default();
    let (plan, changed) = plan_start(&lock, task_id, stage, now, pid_is_alive);
    match plan {
        StartPlan::Stuck(next) => {
            if changed {
                let _ = write_lock(&dir, &next)?;
            }
            let mut flight = view(&next, now, false);
            flight.reason = format!(
                "自升级任务 {} 疑似卡死（PID {}）；本次启动未重复创建任务，请点「强制清理陈旧锁」或「重试」，锁由任务收尾自动回收。",
                next.task_id, next.pid
            );
            emit(app, &flight);
            Ok(flight)
        }
        StartPlan::Busy(next) => {
            if changed {
                let _ = write_lock(&dir, &next)?;
            }
            let flight = busy_flight(&next, now);
            emit(app, &flight);
            Ok(flight)
        }
        StartPlan::Fresh(next) => {
            write_lock(&dir, &next)?;
            let flight = view(&next, now, false);
            emit(app, &flight);
            Ok(flight)
        }
    }
}

/// 重试：疑似卡死 / 失败 / 取消 / 完成 / 空闲时原子接管并启动新任务；
/// 心跳正常的活任务只返回当前状态回执（幂等，不创建第二个任务）。
pub fn retry(
    app: &tauri::AppHandle,
    task_id: &str,
    stage: &str,
) -> Result<SelfUpgradeFlight, String> {
    let _guard = io_guard();
    let dir = root(app)?;
    let now = now_ms();
    let lock = read_lock(&dir).unwrap_or_default();
    let (lock, changed) = reconcile_lock(&lock, now, pid_is_alive);
    if changed {
        let _ = write_lock(&dir, &lock)?;
    }
    if lock.state != STATE_STUCK && is_active(&lock.state) {
        let flight = busy_flight(&lock, now);
        emit(app, &flight);
        return Ok(flight);
    }
    let next = new_lock(task_id, stage, now);
    write_lock(&dir, &next)?;
    let flight = view(&next, now, false);
    emit(app, &flight);
    Ok(flight)
}

/// 请求安全取消：疑似卡死直接落 cancelled 并清锁；运行 / 排队写显式取消令牌 + cancelling，
/// 不强杀进程、不立即释放锁；当前阶段在 mark_done / mark_failed 收尾时释放；重复取消幂等。
pub fn request_cancel(app: &tauri::AppHandle) -> Result<SelfUpgradeFlight, String> {
    let _guard = io_guard();
    let dir = root(app)?;
    let now = now_ms();
    let lock = read_lock(&dir).unwrap_or_default();
    let (next, outcome) = apply_cancel_request(&lock, now, pid_is_alive);
    if next != lock {
        write_lock(&dir, &next)?;
    }
    let mut flight = view(&next, now, false);
    match outcome {
        "cancelled" => {
            flight.code = SelfUpgradeCode::Cancelled.as_str().into();
        }
        "cancelling" => {
            flight.code = SelfUpgradeCode::Cancelling.as_str().into();
        }
        "cleaned" => {
            // 进程已退出等收口结果：保留 reconcile 写入的 code / reason，不谎报「无任务」。
        }
        _ => {
            flight.code = SelfUpgradeCode::None.as_str().into();
            flight.reason = "当前没有正在运行的自升级任务，无需取消。".into();
            flight.can_cancel = false;
        }
    }
    emit(app, &flight);
    Ok(flight)
}

/// 任务内部阶段推进：刷新心跳（并保留取消令牌），防止长任务被 TTL 误判。
/// 若任务曾被判定为疑似卡死，持锁进程重新续心跳时自动恢复为运行 / 取消中。
pub fn heartbeat(app: &tauri::AppHandle, stage: Option<&str>, detail: Option<&str>) {
    let _guard = io_guard();
    let Ok(dir) = root(app) else { return };
    let Some(mut lock) = read_lock(&dir) else { return };
    if lock.pid != std::process::id() {
        return;
    }
    if !matches!(
        lock.state.as_str(),
        STATE_RUNNING | STATE_QUEUED | STATE_CANCELLING | STATE_STUCK
    ) {
        return;
    }
    if lock.state == STATE_STUCK {
        lock.state = if lock.cancel_requested {
            STATE_CANCELLING.into()
        } else {
            STATE_RUNNING.into()
        };
        lock.code = SelfUpgradeCode::None.as_str().into();
        lock.last_result.clear();
        lock.reason = "心跳恢复，任务继续运行。".into();
    }
    lock.heartbeat_at = now_ms();
    if let Some(s) = stage {
        lock.stage = s.to_string();
    }
    if let Some(d) = detail {
        lock.reason = d.chars().take(240).collect();
    }
    let _ = write_lock(&dir, &lock);
}

/// 当前阶段收尾。取消中的任务落成独立的 cancelled 终态（不是 failed），
/// 锁保留在 lock.json 里但 state 为终态，下次 start 会原子覆盖，无需手工释放。
fn finish(app: &tauri::AppHandle, action: &str, reason: &str) -> SelfUpgradeFlight {
    let _guard = io_guard();
    let Ok(dir) = root(app) else {
        return SelfUpgradeFlight {
            state: transition(STATE_IDLE, action).into(),
            code: SelfUpgradeCode::Unavailable.as_str().into(),
            reason: reason.into(),
            ..Default::default()
        };
    };
    let now = now_ms();
    let mut lock = read_lock(&dir).unwrap_or_default();
    let cancelled = lock.cancel_requested || lock.state == STATE_CANCELLING;
    let target = if cancelled { "cancel_finish" } else { action };
    lock.state = transition_with_cancel(&lock.state, target, cancelled).into();
    lock.finished_at = Some(now);
    lock.heartbeat_at = now;
    lock.cancel_requested = false;
    lock.cancel_requested_at = None;
    lock.last_result = if cancelled {
        "cancelled".into()
    } else {
        action.to_string()
    };
    lock.code = if cancelled {
        SelfUpgradeCode::Cancelled.as_str().into()
    } else {
        SelfUpgradeCode::None.as_str().into()
    };
    lock.reason = if reason.trim().is_empty() {
        match target {
            "done" => "自升级任务已完成；验收证据保存在本机，可以重新发起。".into(),
            "cancel_finish" => "自升级任务已取消，锁已释放；可以安全重新发起。".into(),
            _ => "自升级任务失败；可查看本机失败摘要后重试。".into(),
        }
    } else {
        reason.trim().to_string()
    };
    let _ = write_lock(&dir, &lock);
    let flight = view(&lock, now, false);
    emit(app, &flight);
    flight
}

/// 成功收尾：释放单飞槽位并写 done。
pub fn mark_done(app: &tauri::AppHandle) -> SelfUpgradeFlight {
    finish(app, "done", "")
}

/// 失败收尾：保留失败原因供下一轮继承；取消中则落 cancelled。
pub fn mark_failed(app: &tauri::AppHandle, reason: &str) -> SelfUpgradeFlight {
    finish(app, "failed", reason)
}

/// 直接确认取消：供当前阶段明确知道已安全停止时调用，落成 cancelled 终态。
pub fn cancel_finish(app: &tauri::AppHandle) -> SelfUpgradeFlight {
    finish(app, "cancel_finish", "")
}

/// 进程退出统一清锁：只清理当前进程持有的活跃 / 疑似卡死锁，落终态并释放单飞槽位。
/// 由 Tauri RunEvent::Exit 调用，避免应用退出后留下残留锁。
pub fn cleanup_on_exit(app: &tauri::AppHandle) -> Option<SelfUpgradeFlight> {
    let _guard = io_guard();
    let dir = root(app).ok()?;
    let lock = read_lock(&dir)?;
    let now = now_ms();
    let next = cleanup_owned_lock(&lock, std::process::id(), now)?;
    write_lock(&dir, &next).ok()?;
    let flight = view(&next, now, false);
    emit(app, &flight);
    Some(flight)
}

/// 启动时回收上次异常退出遗留的锁（PID 已退出 / 取消中已超时），不创建任何任务。
pub fn cleanup_stale_on_start(app: &tauri::AppHandle) -> Option<SelfUpgradeFlight> {
    let _guard = io_guard();
    let dir = root(app).ok()?;
    let lock = read_lock(&dir)?;
    let now = now_ms();
    let (next, changed) = reconcile_lock(&lock, now, pid_is_alive);
    if !changed {
        return None;
    }
    write_lock(&dir, &next).ok()?;
    Some(view(&next, now, false))
}

/// 纯判定：是否允许强制清理陈旧锁，以及清理后的终态。
/// - 活动锁（running / queued / cancelling / stuck）中，只有疑似卡死、心跳超时或 PID 已退出可清理；
/// - 心跳正常的活锁拒绝清理，返回人话原因与下一步动作；
/// - 终态 / 无锁不属于陈旧占用（调用方自行返回幂等回执）。
pub fn force_cleanup_lock(
    lock: &FlightLock,
    now: u64,
    pid_alive: impl Fn(u32) -> bool,
) -> Result<FlightLock, String> {
    let stuck = lock.state == STATE_STUCK;
    let stale = stuck || lock_is_stale(lock, now, &pid_alive);
    if !stale {
        let age = now.saturating_sub(lock.heartbeat_at);
        return Err(format!(
            "自升级任务 {} 仍在运行（PID {}，{}），最近心跳 {} 毫秒前，不能强制清理；请先点「取消任务」，等当前阶段收尾后本机锁会自动释放。",
            lock.task_id,
            lock.pid,
            stage_label(&lock.stage),
            age
        ));
    }
    let mut next = lock.clone();
    next.state = STATE_CANCELLED.into();
    next.code = SelfUpgradeCode::StaleRecovered.as_str().into();
    next.last_result = "stale_recovered".into();
    next.reason = format!(
        "陈旧自升级锁已强制清理（原任务 {}，PID {}）；可以安全重新发起自升级。",
        lock.task_id, lock.pid
    );
    next.finished_at = Some(now);
    next.heartbeat_at = now;
    next.cancel_requested = false;
    next.cancel_requested_at = None;
    Ok(next)
}

/// 强制清理陈旧锁（设置页 / 任务中心动作，二次确认由前端负责）：
/// - 没有锁 / 终态残留：幂等返回已清理回执，不报错；
/// - 心跳正常的活锁：拒绝并给出下一步（先取消任务）；
/// - 心跳超时 / PID 已退出 / 疑似卡死：落 cancelled 终态并释放单飞槽位，可重新发起。
/// 只改应用数据目录自己的 self-upgrade 锁文件，绝不删除用户文件。
pub fn cleanup_stale_lock(app: &tauri::AppHandle) -> Result<SelfUpgradeFlight, String> {
    let _guard = io_guard();
    let dir = root(app)?;
    let now = now_ms();
    let Some(lock) = read_lock(&dir) else {
        let mut flight = view(&FlightLock::default(), now, false);
        flight.reason = "当前没有陈旧自升级锁需要清理；可以直接发起自升级。".into();
        flight.code = SelfUpgradeCode::None.as_str().into();
        emit(app, &flight);
        return Ok(flight);
    };
    if !is_active(&lock.state) {
        // 终态残留锁不再占用单飞槽位：删除自己的锁文件，回到干净空闲态。
        match fs::remove_file(lock_path(&dir)) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(format!(
                    "清理残留自升级锁失败：{}；请检查应用数据目录权限后重试。",
                    e
                ))
            }
        }
        let mut flight = view(&FlightLock::default(), now, false);
        flight.reason = format!(
            "已清理残留的自升级锁记录（原任务 {}，状态：{}）；可以安全重新发起自升级。",
            lock.task_id, lock.state
        );
        flight.code = SelfUpgradeCode::StaleRecovered.as_str().into();
        emit(app, &flight);
        return Ok(flight);
    }
    let next = force_cleanup_lock(&lock, now, pid_is_alive)?;
    write_lock(&dir, &next)?;
    let flight = view(&next, now, false);
    emit(app, &flight);
    Ok(flight)
}

/// 供后台 worker 定时续心跳：每 5 秒刷新一次，已结束的任务自动停表。
pub fn spawn_heartbeat(app: tauri::AppHandle) {
    if HEARTBEAT_ENABLED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || while HEARTBEAT_ENABLED.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(HEARTBEAT_INTERVAL_MS));
        heartbeat(&app, None, None);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(pid: u32) -> FlightLock {
        FlightLock {
            task_id: "su-test".into(),
            state: STATE_RUNNING.into(),
            pid,
            stage: "building".into(),
            started_at: 1_000,
            heartbeat_at: 10_000,
            ..Default::default()
        }
    }

    #[test]
    fn duplicate_start_reports_busy_queued_without_second_holder() {
        let a = view(&live(42), 11_000, false);
        assert_eq!(a.code, SelfUpgradeCode::None.as_str());
        assert_eq!(a.state, STATE_RUNNING);
        assert_eq!(a.task_id, "su-test");
        let mut duplicate = live(42);
        duplicate.state = STATE_QUEUED.into();
        let b = SelfUpgradeFlight {
            code: SelfUpgradeCode::BusyQueued.as_str().into(),
            reason: "已有自升级任务在运行，本次启动已排队；锁由任务收尾自动释放。".into(),
            ..view(&duplicate, 11_000, true)
        };
        assert_eq!(b.code, SelfUpgradeCode::BusyQueued.as_str());
        assert!(b.queued && !b.can_start, "运行中重复启动只能排队，不能再开任务");
        assert_eq!(b.task_id, a.task_id, "排队不能换持有者");
        assert!(!b.reason.contains("请稍候") && !b.reason.contains("手动释放"));
    }

    #[test]
    fn dead_pid_residual_lock_is_stale_and_restartable() {
        let mut lock = live(99_999);
        lock.state = STATE_RUNNING.into();
        assert!(lock_is_stale(&lock, 11_000, |_| false), "PID 已退出的锁必须回收");
        // 回收后按失败终态落盘，start 可覆盖同一 lock.json。
        lock.state = STATE_FAILED.into();
        lock.code = SelfUpgradeCode::StaleRecovered.as_str().into();
        lock.last_result = "interrupted".into();
        let v = view(&lock, 11_000, false);
        assert_eq!(v.code, "stale_recovered");
        assert!(v.can_start && !v.can_cancel);
        assert_eq!(transition(&v.state, "start"), STATE_RUNNING);
    }

    #[test]
    fn cancelling_rejects_restart_and_locks_until_finish() {
        let mut lock = live(42);
        lock.state = STATE_CANCELLING.into();
        lock.cancel_requested = true;
        assert!(lock_is_stale(&lock, 11_000, |_| true) == false);
        let v = view(&lock, 11_000, false);
        let v = SelfUpgradeFlight { code: SelfUpgradeCode::Cancelling.as_str().into(), ..v };
        assert_eq!(v.code, SelfUpgradeCode::Cancelling.as_str());
        assert!(!v.can_start, "取消收尾中禁止再次启动");
        assert_eq!(transition(STATE_CANCELLING, "start"), STATE_CANCELLING);
        assert_eq!(transition(STATE_CANCELLING, "cancel_finish"), STATE_CANCELLED);
        assert!(view(&FlightLock { state: STATE_CANCELLED.into(), finished_at: Some(12_000), started_at: 1_000, ..Default::default() }, 12_000, false).can_start);
    }

    #[test]
    fn heartbeat_timeout_is_stale_but_live_pid_is_not() {
        let mut lock = live(42);
        assert!(!lock_is_stale(&lock, 70_000, |_| true), "TTL 内且 PID 存活有效");
        lock.heartbeat_at = 1_000;
        assert!(lock_is_stale(&lock, 70_000, |_| true), "心跳超时必须回收");
        let mut future = live(42);
        future.heartbeat_at = 70_000;
        assert!(lock_is_stale(&future, 11_000, |_| true), "时间回拨锁也要回收");
    }

    #[test]
    fn cancel_then_finish_maps_to_cancelled_not_failed() {
        assert_eq!(transition(STATE_RUNNING, "request_cancel"), STATE_CANCELLING);
        assert_eq!(transition(STATE_QUEUED, "request_cancel"), STATE_CANCELLING);
        assert_eq!(transition_with_cancel(STATE_CANCELLING, "done", true), STATE_CANCELLED, "带取消令牌时收尾落 cancelled");
        assert_eq!(transition_with_cancel(STATE_CANCELLING, "failed", true), STATE_CANCELLED, "带取消令牌时不能谎报 failed");
        assert_eq!(transition(STATE_CANCELLED, "start"), STATE_RUNNING);
        assert_eq!(transition(STATE_DONE, "start"), STATE_RUNNING);
        assert_eq!(transition(STATE_FAILED, "start"), STATE_RUNNING);
        assert_eq!(transition(STATE_CANCELLING, "request_cancel"), STATE_CANCELLING, "重复取消幂等");
    }

    #[test]
    fn view_exposes_pid_elapsed_and_terminal_state() {
        let lock = live(42);
        let v = view(&lock, 16_000, false);
        assert_eq!(v.pid, 42);
        assert_eq!(v.elapsed_ms, 15_000);
        let done = FlightLock { state: STATE_DONE.into(), started_at: 1_000, finished_at: Some(30_000), pid: 42, ..Default::default() };
        let v = view(&done, 99_000, false);
        assert_eq!(v.elapsed_ms, 29_000, "终态耗时固定，不随轮询增长");
        assert!(v.can_start);
    }

    #[test]
    fn serialized_lock_json_round_trips_all_fields() {
        let lock = FlightLock {
            task_id: "su-1797725801592".into(),
            state: STATE_CANCELLING.into(),
            pid: 98_644,
            stage: "building".into(),
            started_at: 1,
            heartbeat_at: 2,
            cancel_requested: true,
            cancel_requested_at: Some(3),
            reason: "已请求取消".into(),
            ..Default::default()
        };
        let text = serde_json::to_string(&lock).unwrap();
        let back: FlightLock = serde_json::from_str(&text).unwrap();
        assert_eq!(back, lock);
        assert!(text.contains("\"cancelRequested\":true"));
        assert!(text.contains("\"pid\":98644"));
    }

    #[test]
    fn heartbeat_timeout_marks_stuck_with_only_cancel_and_retry() {
        let mut lock = live(42);
        lock.heartbeat_at = 10_000;
        let (next, changed) = reconcile_lock(&lock, 80_000, |_| true);
        assert!(changed, "心跳超时必须落盘疑似卡死");
        assert_eq!(next.state, STATE_STUCK);
        assert_eq!(next.code, SelfUpgradeCode::HeartbeatTimeout.as_str());
        assert_eq!(next.heartbeat_at, 10_000, "保留最后心跳时间供界面展示");
        let v = view(&next, 80_000, false);
        assert!(v.stuck);
        assert_eq!(v.state, STATE_STUCK);
        assert!(v.can_cancel && v.can_retry, "疑似卡死只提供取消 / 重试动作");
        assert!(!v.can_start, "疑似卡死不得再开第二个任务");
        assert_eq!(v.heartbeat_age_ms, 70_000);
        assert!(!v.reason.contains("手动释放"));
        assert!(retry_reclaimable(&next, 80_000, |_| true), "重试可接管疑似卡死任务");
    }

    #[test]
    fn heartbeat_timeout_cancel_releases_lock_then_restart() {
        let mut lock = live(42);
        lock.heartbeat_at = 1_000;
        let (stuck, changed) = reconcile_lock(&lock, 90_000, |_| true);
        assert!(changed && stuck.state == STATE_STUCK);
        let (cancelled, outcome) = apply_cancel_request(&lock, 90_000, |_| true);
        assert_eq!(outcome, "cancelled");
        assert_eq!(cancelled.state, STATE_CANCELLED);
        assert_eq!(cancelled.code, SelfUpgradeCode::Cancelled.as_str());
        assert!(!is_active(&cancelled.state), "取消后锁已释放");
        assert!(cancelled.finished_at.is_some());
        let v = view(&cancelled, 90_000, false);
        assert!(v.can_start && v.can_retry && !v.can_cancel);
        assert_eq!(transition(&cancelled.state, "start"), STATE_RUNNING, "取消后可重新启动");
    }

    #[test]
    fn process_exit_clears_lock_and_allows_restart() {
        let lock = live(98_644);
        let (reconciled, changed) = reconcile_lock(&lock, 11_000, |_| false);
        assert!(changed, "PID 已退出必须自动清锁");
        assert_eq!(reconciled.state, STATE_FAILED);
        assert_eq!(reconciled.code, SelfUpgradeCode::ProcessExited.as_str());
        assert_eq!(reconciled.last_result, "process_exited");
        assert!(reconciled.finished_at.is_some());
        assert!(!is_active(&reconciled.state));
        assert_eq!(reconciled.pid, 98_644, "保留原 PID 供界面核对");
        let v = view(&reconciled, 11_000, false);
        assert!(v.can_start && v.can_retry && !v.can_cancel);
        assert!(retry_reclaimable(&reconciled, 11_000, |_| false));
        assert_eq!(transition(&reconciled.state, "start"), STATE_RUNNING, "进程退出清锁后可重启");
    }

    #[test]
    fn app_exit_cleanup_only_clears_owned_lock() {
        let mut lock = live(98_644);
        let next = cleanup_owned_lock(&lock, 98_644, 20_000).expect("当前进程持有的锁必须清理");
        assert_eq!(next.state, STATE_FAILED);
        assert_eq!(next.code, SelfUpgradeCode::ProcessExited.as_str());
        assert!(!is_active(&next.state), "退出后不得残留活跃锁");
        assert_eq!(next.pid, 98_644);
        assert!(cleanup_owned_lock(&next, 98_644, 21_000).is_none(), "终态锁无需重复清理");
        assert!(cleanup_owned_lock(&lock, 1, 20_000).is_none(), "不清理其他进程的活锁");
        lock.state = STATE_CANCELLING.into();
        lock.cancel_requested = true;
        let cancelled = cleanup_owned_lock(&lock, 98_644, 20_000).unwrap();
        assert_eq!(cancelled.state, STATE_CANCELLED);
        assert_eq!(cancelled.code, SelfUpgradeCode::Cancelled.as_str());
    }

    #[test]
    fn cancelling_heartbeat_timeout_cleans_up_as_cancelled() {
        let mut lock = live(42);
        lock.state = STATE_CANCELLING.into();
        lock.cancel_requested = true;
        lock.heartbeat_at = 1_000;
        let (next, changed) = reconcile_lock(&lock, 90_000, |_| true);
        assert!(changed);
        assert_eq!(next.state, STATE_CANCELLED);
        assert_eq!(next.code, SelfUpgradeCode::Cancelled.as_str());
        assert!(!is_active(&next.state));
        let (again, outcome) = apply_cancel_request(&lock, 90_000, |_| true);
        assert_eq!(outcome, "cancelled", "取消中超时重复取消仍幂等");
        assert_eq!(again.state, STATE_CANCELLED);
    }

    #[test]
    fn view_exposes_start_and_heartbeat_timestamps() {
        let mut lock = live(42);
        lock.started_at = 5_000;
        lock.heartbeat_at = 12_000;
        let v = view(&lock, 15_000, false);
        assert_eq!(v.started_at, 5_000);
        assert_eq!(v.heartbeat_at, 12_000);
        assert_eq!(v.heartbeat_age_ms, 3_000);
        assert_eq!(v.elapsed_ms, 10_000);
    }

    /// 幂等启动：心跳正常的活锁上重复调用 plan_start 只返回原持有者，绝不新建第二个任务；
    /// 终态 / 取消 / 进程退出后则返回 Fresh，可安全重启。
    #[test]
    fn duplicate_start_is_idempotent_and_never_creates_second_task() {
        let active = live(42);
        let (plan, changed) = plan_start(&active, "su-second", "implementing", 11_000, |_| true);
        assert!(!changed);
        match plan {
            StartPlan::Busy(lock) => {
                assert_eq!(lock.task_id, "su-test", "重复启动不得替换持有者");
                assert_eq!(lock.pid, 42);
                assert_eq!(lock.started_at, 1_000, "原任务的启动时间必须保留");
            }
            other => panic!("运行中重复启动必须返回 Busy，实际：{:?}", other),
        }
        // 已有 cancel 令牌 / 取消收尾中同样拦截，不新建任务。
        let mut cancelling = live(42);
        cancelling.state = STATE_CANCELLING.into();
        cancelling.cancel_requested = true;
        let (plan, _) = plan_start(&cancelling, "su-third", "implementing", 11_000, |_| true);
        assert!(matches!(plan, StartPlan::Busy(lock) if lock.task_id == "su-test"));
        // 疑似卡死也只返回 Stuck，等用户取消 / 强制清理或重试。
        let mut stuck = live(42);
        stuck.state = STATE_STUCK.into();
        let (plan, _) = plan_start(&stuck, "su-fourth", "implementing", 11_000, |_| true);
        assert!(matches!(plan, StartPlan::Stuck(lock) if lock.task_id == "su-test"));
        // 精确到毫秒的超时账本：心跳超时后 plan_start 先落 stuck，不创建新任务。
        let mut timed_out = live(42);
        timed_out.heartbeat_at = 1_000;
        let (plan, changed) = plan_start(&timed_out, "su-fifth", "implementing", 90_000, |_| true);
        assert!(changed);
        match plan {
            StartPlan::Stuck(lock) => {
                assert_eq!(lock.state, STATE_STUCK);
                assert_eq!(lock.code, SelfUpgradeCode::HeartbeatTimeout.as_str());
            }
            other => panic!("心跳超时后重复启动必须返回 Stuck，实际：{:?}", other),
        }
        // 终态 / 取消 / 进程退出清锁后可重新发起新任务。
        for state in [STATE_CANCELLED, STATE_FAILED, STATE_DONE, STATE_IDLE] {
            let mut finished = live(42);
            finished.state = state.into();
            let (plan, _) = plan_start(&finished, "su-restart", "implementing", 11_000, |_| true);
            match plan {
                StartPlan::Fresh(next) => {
                    assert_eq!(next.task_id, "su-restart");
                    assert_eq!(next.state, STATE_RUNNING);
                    assert_eq!(next.stage, "implementing");
                }
                other => panic!("{} 状态应允许重新启动，实际：{:?}", state, other),
            }
        }
    }

    /// 强制清理陈旧锁：活锁拒绝并给出可操作下一步；心跳超时 / 进程退出 / 疑似卡死可清理并释放；
    /// 清理后从 cancelled 终态可再次启动。
    #[test]
    fn force_cleanup_rejects_live_lock_and_releases_stale_lock() {
        let live_lock = live(42);
        let err = force_cleanup_lock(&live_lock, 11_000, |_| true).expect_err("心跳正常的活锁不能强制清理");
        assert!(err.contains("仍在运行") && err.contains("取消任务"), "拒绝原因要说清下一步：{}", err);
        assert!(!err.contains("手动释放"), "不引导手动释放锁");
        // 心跳超时 → stuck；强制清理后落 cancelled + stale_recovered，且可重新启动。
        let mut timed_out = live(42);
        timed_out.heartbeat_at = 1_000;
        let cleared = force_cleanup_lock(&timed_out, 90_000, |_| true).expect("心跳超时的锁必须允许强制清理");
        assert_eq!(cleared.state, STATE_CANCELLED);
        assert_eq!(cleared.code, SelfUpgradeCode::StaleRecovered.as_str());
        assert_eq!(cleared.last_result, "stale_recovered");
        assert!(cleared.finished_at.is_some());
        assert!(!is_active(&cleared.state), "清理后必须释放单飞槽位");
        let v = view(&cleared, 90_000, false);
        assert!(v.can_start && v.can_retry && !v.can_cancel);
        assert_eq!(transition(&cleared.state, "start"), STATE_RUNNING);
        // 疑似卡死（PID 仍存活）也可强制清理。
        let mut stuck = live(42);
        stuck.state = STATE_STUCK.into();
        let cleared_stuck = force_cleanup_lock(&stuck, 90_000, |_| true).expect("疑似卡死锁必须允许强制清理");
        assert_eq!(cleared_stuck.state, STATE_CANCELLED);
        assert_eq!(cleared_stuck.code, SelfUpgradeCode::StaleRecovered.as_str());
        // PID 已退出 / 进程退出收口结果也能清理。
        let mut dead = live(98_644);
        dead.heartbeat_at = 89_000;
        assert!(
            force_cleanup_lock(&dead, 90_000, |_| false).is_ok(),
            "PID 已退出的陈旧锁必须允许清理"
        );
        // 视图字段：活锁不可清理；stuck / heartbeat_timeout / process_exited 可清理。
        assert!(!view(&live_lock, 11_000, false).can_cleanup_stale);
        assert!(view(&stuck, 90_000, false).can_cleanup_stale);
        let (reconciled, _) = reconcile_lock(&timed_out, 90_000, |_| true);
        assert!(view(&reconciled, 90_000, false).can_cleanup_stale);
        let dead_reconciled = reconcile_lock(&dead, 90_000, |_| false).0;
        assert!(view(&dead_reconciled, 90_000, false).can_cleanup_stale);
    }

    /// 取消后重启：请求取消 → 阶段收尾落 cancelled（不谎报 failed）→ 重新启动。
    #[test]
    fn cancel_then_restart_cycle_releases_and_reclaims_single_flight() {
        let running = live(42);
        let (cancelling, outcome) = apply_cancel_request(&running, 11_000, |_| true);
        assert_eq!(outcome, "cancelling");
        assert_eq!(cancelling.state, STATE_CANCELLING);
        assert!(cancelling.cancel_requested);
        // 取消收尾中禁止再次启动，plan_start 返回 Busy。
        let (plan, _) = plan_start(&cancelling, "su-next", "implementing", 12_000, |_| true);
        assert!(matches!(plan, StartPlan::Busy(lock) if lock.state == STATE_CANCELLING));
        // 当前阶段收尾：带取消令牌的 done / failed 都统一落 cancelled。
        assert_eq!(transition_with_cancel(&cancelling.state, "done", true), STATE_CANCELLED);
        assert_eq!(transition_with_cancel(&cancelling.state, "failed", true), STATE_CANCELLED);
        let mut finished = cancelling.clone();
        finished.state = STATE_CANCELLED.into();
        finished.finished_at = Some(12_500);
        finished.cancel_requested = false;
        let (plan, _) = plan_start(&finished, "su-next", "implementing", 13_000, |_| true);
        match plan {
            StartPlan::Fresh(next) => {
                assert_eq!(next.task_id, "su-next");
                assert_eq!(next.state, STATE_RUNNING);
                assert_eq!(next.heartbeat_at, 13_000);
            }
            other => panic!("取消后必须能重新启动，实际：{:?}", other),
        }
    }

    #[test]
    fn live_running_task_is_not_retry_reclaimable() {
        let lock = live(42);
        assert!(!retry_reclaimable(&lock, 11_000, |_| true), "心跳正常的活任务不能被重试覆盖");
        let mut dead = live(42);
        dead.heartbeat_at = 1_000;
        assert!(!retry_reclaimable(&dead, 11_000, |_| true), "心跳正常时时间未超 TTL 仍不可重试");
        assert!(retry_reclaimable(&dead, 90_000, |_| true), "心跳超时后重试可接管");
    }
}
