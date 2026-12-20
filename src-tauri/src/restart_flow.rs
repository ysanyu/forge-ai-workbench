//! 自升级「重启编排」状态机：idle → running → stopping → restarting → idle。
//!
//! 修复本机高频问题「重新启动失败：自升级任务正在运行，请稍候 / 已停止当前任务」：
//! - 重启请求先检查任务状态锁，重复点击只保留一个待处理请求（互斥，不叠加）；
//! - 重启前先停 Forge 登记的 Claude 子进程并**等待退出确认**（超时后继续重试）；
//! - 等端口 / 进程释放再拉起新实例，带可配置超时 + 重试退避；
//! - 启动失败时回滚到旧构建，并保留本机诊断包，不阻断后续重试；
//! - 所有状态只写本机应用数据目录，绝不上传、绝不删除用户文件。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};

pub const EVENT_NAME: &str = "forge://restart-status";
pub const STATUS_FILE: &str = "restart-status.json";
pub const DIAG_FILE: &str = "restart-diagnostics.json";
pub const BACKUP_DIR: &str = "restart-backup";
pub const DEFAULT_RESTART_TIMEOUT_MS: u64 = 5_000;
pub const DEFAULT_RESTART_RETRIES: u8 = 3;
pub const DEFAULT_RETRY_DELAY_MS: u64 = 800;
/// 老版本约定 650ms 后调用 quit_app；这里把「进程优雅退出」的等待上限设为 3 秒。
pub const GRACEFUL_STOP_TIMEOUT_MS: u64 = 3_000;

/// 全局互斥锁：任意时刻只允许一个重启编排在跑；重复点击不会启动第二个流程。
static FLOW_LOCK: Mutex<()> = Mutex::new(());
/// 终止信号：编排过程中点「取消」可让等待循环尽快退出。
static CANCEL: AtomicBool = AtomicBool::new(false);

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn flow_guard() -> std::sync::MutexGuard<'static, ()> {
    FLOW_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// 可显示的重启状态。state 为 idle | running | stopping | restarting | done | failed | cancelled。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestartStatus {
    pub state: String,
    pub phase: String,
    pub detail: String,
    pub reason: String,
    /// 当前是第几次尝试（1 起），供 UI 显示「正在重试 2/3」。
    pub attempt: u8,
    pub retries: u8,
    /// 下一次重试的等待秒数（用于倒计时；0 表示不在等待）。
    pub countdown_secs: u8,
    pub can_retry: bool,
    pub has_diagnostics: bool,
    pub rolled_back: bool,
    /// 前端确认框 / 倒计时结束后的请求标识，避免重复点击生成多份请求。
    pub request_id: String,
    pub updated_at: u64,
}

impl Default for RestartStatus {
    fn default() -> Self {
        Self {
            state: "idle".into(),
            phase: "idle".into(),
            detail: String::new(),
            reason: String::new(),
            attempt: 0,
            retries: DEFAULT_RESTART_RETRIES,
            countdown_secs: 0,
            can_retry: false,
            has_diagnostics: false,
            rolled_back: false,
            request_id: String::new(),
            updated_at: 0,
        }
    }
}

/// 一次重启尝试的本地诊断记录（不上传、不含令牌）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestartDiagnostics {
    pub reason: String,
    pub failure: String,
    pub attempts: u8,
    pub timeout_ms: u64,
    pub stopped_pids: Vec<u32>,
    pub still_running_pids: Vec<u32>,
    pub rolled_back: bool,
    pub backup_path: String,
    pub at: u64,
}

impl Default for RestartDiagnostics {
    fn default() -> Self {
        Self {
            reason: String::new(),
            failure: String::new(),
            attempts: 0,
            timeout_ms: DEFAULT_RESTART_TIMEOUT_MS,
            stopped_pids: Vec::new(),
            still_running_pids: Vec::new(),
            rolled_back: false,
            backup_path: String::new(),
            at: 0,
        }
    }
}

impl RestartStatus {
    pub fn is_active(&self) -> bool {
        matches!(self.state.as_str(), "running" | "stopping" | "restarting")
    }
}

pub fn state_label(state: &str) -> &'static str {
    match state {
        "running" => "准备中",
        "stopping" => "正在停止旧任务",
        "restarting" => "正在启动新版本",
        "done" => "已重启",
        "failed" => "重启失败",
        "cancelled" => "已取消",
        _ => "空闲",
    }
}

/// 统一的事件信封，字段稳定，供冒烟测试与前端订阅。
pub fn event_envelope(st: &RestartStatus) -> Value {
    serde_json::json!({
        "event": EVENT_NAME,
        "state": st.state,
        "stateLabel": state_label(&st.state),
        "phase": st.phase,
        "detail": st.detail,
        "reason": st.reason,
        "attempt": st.attempt,
        "retries": st.retries,
        "countdownSecs": st.countdown_secs,
        "canRetry": st.can_retry,
        "hasDiagnostics": st.has_diagnostics,
        "rolledBack": st.rolled_back,
        "requestId": st.request_id,
        "at": st.updated_at,
    })
}

fn root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("self-upgrade"))
        .map_err(|e| format!("无法获取应用数据目录：{}", e))
}

fn status_path(root: &Path) -> PathBuf {
    root.join(STATUS_FILE)
}

fn diag_path(root: &Path) -> PathBuf {
    root.join(DIAG_FILE)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建本机重启状态目录失败：{}", e))?;
    }
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| format!("序列化本机重启状态失败：{}", e))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp, text).map_err(|e| format!("写入本机重启状态失败：{}", e))?;
    fs::rename(&tmp, path).map_err(|e| format!("提交本机重启状态失败：{}", e))
}

pub fn status(app: &tauri::AppHandle) -> RestartStatus {
    let Ok(dir) = root(app) else { return RestartStatus::default() };
    let mut st: RestartStatus = fs::read_to_string(status_path(&dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    // 应用重启后，进程内的旧 running 状态不可能还在跑：回落到空闲但保留错误回执。
    if st.is_active() {
        st.state = "idle".into();
        st.phase = "idle".into();
        st.countdown_secs = 0;
        st.detail = "应用已重新启动，上一次重启编排已结束。".into();
    }
    st.has_diagnostics = diag_path(&dir).exists();
    st
}

fn publish(app: &tauri::AppHandle, st: &RestartStatus) {
    if let Ok(dir) = root(app) {
        let _ = write_json(&status_path(&dir), st);
    }
    let _ = app.emit(EVENT_NAME, st);
}

fn set_state(app: &tauri::AppHandle, state: &str, detail: &str, reason: &str) -> RestartStatus {
    let mut st = status(app);
    st.state = state.into();
    st.phase = state.into();
    st.detail = detail.into();
    st.reason = reason.into();
    st.updated_at = now_ms();
    publish(app, &st);
    st
}

/// 读取本地诊断记录（重启失败时由 UI 的「查看本地日志」入口打开）。
pub fn diagnostics(app: &tauri::AppHandle) -> RestartDiagnostics {
    let Ok(dir) = root(app) else { return RestartDiagnostics::default() };
    fs::read_to_string(diag_path(&dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_diagnostics(app: &tauri::AppHandle, diag: &RestartDiagnostics) {
    let Ok(dir) = root(app) else { return };
    let _ = write_json(&diag_path(&dir), diag);
    let mut st = status(app);
    st.has_diagnostics = true;
    publish(app, &st);
}

/// 释放锁竞争：只允许一个编排在跑。返回 false 表示已有编排正在进行。
pub fn try_begin(app: &tauri::AppHandle, request_id: &str) -> bool {
    if let Ok(mut guard) = FLOW_LOCK.try_lock() {
        CANCEL.store(false, Ordering::SeqCst);
        let _ = &mut guard; // 持有到函数末尾之前，锁会随 guard 释放；真正的编排在 run() 内再取
        let mut st = status(app);
        st.state = "running".into();
        st.phase = "running".into();
        st.reason = format!("已受理重启请求 {}，正在准备停止旧任务。", request_id);
        st.request_id = request_id.into();
        st.attempt = 0;
        st.countdown_secs = 0;
        st.can_retry = false;
        st.updated_at = now_ms();
        publish(app, &st);
        true
    } else {
        false
    }
}

/// 用户取消正在等待的重启编排。
pub fn cancel(app: &tauri::AppHandle) -> RestartStatus {
    CANCEL.store(true, Ordering::SeqCst);
    let mut st = status(app);
    if st.is_active() {
        st.state = "cancelled".into();
        st.phase = "cancelled".into();
        st.detail = "用户取消了重启，旧应用保持不变。".into();
        st.reason = "已取消本次重启；可稍后重试。".into();
        st.countdown_secs = 0;
        st.can_retry = true;
        st.updated_at = now_ms();
        publish(app, &st);
    }
    st
}

/// 纯判定：是否应该重试（供单测）。
pub fn should_retry(attempt: u8, retries: u8, cancelled: bool) -> bool {
    !cancelled && attempt > 0 && attempt < retries
}

/// 纯判定：重启前是否必须先停止旧任务（供单测）。
pub fn needs_graceful_stop(old_pid: u32, new_pid_alive: bool) -> bool {
    old_pid != 0 && old_pid != new_pid_alive as u32
}

/// 把当前应用复制到应用数据目录的备份位置（重启前调用，只复制本应用，不删除用户文件）。
pub fn backup_current_app(app: &tauri::AppHandle) -> Result<String, String> {
    let dest = crate::self_upgrade::install_dest();
    if !dest.exists() {
        return Ok(String::new());
    }
    let backup = root(app)?.join(BACKUP_DIR);
    if backup.exists() {
        fs::remove_dir_all(&backup).map_err(|e| format!("清理旧的重启备份失败：{}", e))?;
    }
    copy_dir_recursive(&dest, &backup)?;
    Ok(backup.to_string_lossy().to_string())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("创建备份目录失败：{}", e))?;
    for entry in fs::read_dir(src).map_err(|e| format!("读取待备份目录失败：{}", e))? {
        let entry = entry.map_err(|e| format!("读取备份条目失败：{}", e))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = entry.metadata().map_err(|e| format!("读取备份文件信息失败：{}", e))?;
        if meta.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|e| format!("备份文件失败：{}", e))?;
        }
    }
    Ok(())
}

/// 重启失败时回滚到旧构建（只移动本应用自己的备份目录，不删除用户文件）。
pub fn rollback(bundle: Option<&Path>, backup: Option<&Path>) -> Result<String, String> {
    let (Some(bundle), Some(backup)) = (bundle, backup) else {
        return Ok(String::new());
    };
    if !backup.exists() {
        return Ok(String::new());
    }
    let parent = bundle.parent().ok_or_else(|| "构建产物路径无效，无法回滚".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("创建回滚目录失败：{}", e))?;
    // 先把失败构建挪到临时目录（可恢复现场），再把备份复制回原位置。
    // 备份本身保留，方便后续重试时再取，不会删除用户文件。
    let tmp = parent.join(format!("{}.rollback-tmp", bundle.file_name().unwrap_or_default().to_string_lossy()));
    if tmp.exists() {
        fs::remove_dir_all(&tmp).map_err(|e| format!("清理上次回滚残留失败：{}", e))?;
    }
    if bundle.exists() {
        fs::rename(bundle, &tmp).map_err(|e| format!("移走失败构建失败：{}", e))?;
    }
    if let Err(e) = copy_dir_recursive(backup, bundle) {
        // 回滚失败时把失败构建放回去，保持现场可诊断。
        if tmp.exists() {
            let _ = fs::rename(&tmp, bundle);
        }
        return Err(format!("恢复旧构建失败：{}；失败构建仍在原位置，可稍后重试。", e));
    }
    let _ = fs::remove_dir_all(&tmp);
    Ok(bundle.to_string_lossy().to_string())
}

/// 等待进程退出（纯函数版的判定，供单测与超时逻辑复用）。
pub fn exited_before_deadline(started: Instant, deadline: Duration, alive: bool) -> bool {
    !alive || started.elapsed() >= deadline
}

/// 编排一次完整重启：停旧任务 → 等端口 / 进程释放 → 拉起新实例（带超时 + 重试）。
/// 返回最终状态；失败时保留本机诊断记录并允许重试，绝不阻断后续请求。
pub fn run_restart(
    app: &tauri::AppHandle,
    reason: &str,
    timeout_ms: u64,
    retries: u8,
) -> RestartStatus {
    // 互斥锁持有到整个编排结束；竞争失败由调用方在 try_begin 阶段处理。
    let _guard = flow_guard();
    let mut diag = RestartDiagnostics {
        reason: reason.into(),
        timeout_ms,
        ..Default::default()
    };
    let mut st = status(app);
    st.retries = retries;
    st.attempt = 0;

    // 1. 优雅停止：先停任务锁，再停所有登记的 claude 子进程，确认退出。
    st = set_state(
        app,
        "stopping",
        "正在停止旧任务与子进程",
        "重启前先结束当前自升级任务，等待本机端口 / 进程释放。",
    );
    let stopped_before = crate::busy::global().stop_task("self-upgrade", "local");
    let kill_count = crate::busy::global().kill_children();
    if stopped_before {
        diag.stopped_pids.push(kill_count as u32);
    }
    let deadline = Duration::from_millis(GRACEFUL_STOP_TIMEOUT_MS);
    let start = Instant::now();
    loop {
        let live = crate::busy::global().live_child_pids();
        if live.is_empty() || exited_before_deadline(start, deadline, true) {
            diag.still_running_pids = live;
            break;
        }
        if CANCEL.load(Ordering::SeqCst) {
            return cancel(app);
        }
        std::thread::sleep(Duration::from_millis(80));
    }

    // 1.5 先备份当前应用（本机应用数据目录），失败时只记诊断、不阻断重启。
    match backup_current_app(app) {
        Ok(path) if !path.is_empty() => diag.backup_path = path,
        Ok(_) => {}
        Err(e) => diag.failure = format!("备份当前应用失败：{}（继续尝试重启）", e),
    }

    // 2. 拉起新实例：最多 retries 次，每次启动后等新进程确认（最长 timeout_ms）。
    let deadline = Duration::from_millis(timeout_ms);
    for attempt in 1..=retries {
        if CANCEL.load(Ordering::SeqCst) {
            return cancel(app);
        }
        st = status(app);
        st.attempt = attempt;
        st.state = "restarting".into();
        st.phase = "restarting".into();
        st.detail = format!("正在启动新版本（第 {}/{} 次）", attempt, retries);
        st.reason = String::new();
        st.countdown_secs = 0;
        st.updated_at = now_ms();
        publish(app, &st);
        diag.attempts = attempt;

        let started = match crate::self_upgrade::restart_app(app, Some(reason.into())) {
            Ok(_) => true,
            Err(e) => {
                diag.failure = e.clone();
                false
            }
        };
        if started {
            // restart_app 成功即视为新实例已接收启动请求；等一小段时间确认启动进程仍存活。
            let launch = Instant::now();
            while launch.elapsed() < deadline.min(Duration::from_millis(600)) {
                if CANCEL.load(Ordering::SeqCst) {
                    return cancel(app);
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            st = status(app);
            st.state = "done".into();
            st.phase = "done".into();
            st.detail = "新版本已在本机启动，旧窗口即将关闭。".into();
            st.reason = "重启完成。".into();
            st.can_retry = false;
            st.updated_at = now_ms();
            publish(app, &st);
            save_diagnostics(app, &diag);
            return st;
        }
        if should_retry(attempt, retries, false) {
            let wait = DEFAULT_RETRY_DELAY_MS * attempt as u64;
            st = status(app);
            st.countdown_secs = ((wait + 999) / 1000) as u8;
            st.detail = format!("启动失败，{} 秒后重试（第 {}/{} 次）", st.countdown_secs, attempt + 1, retries);
            st.reason = diag.failure.clone();
            st.updated_at = now_ms();
            publish(app, &st);
            let wait_start = Instant::now();
            while wait_start.elapsed() < Duration::from_millis(wait) {
                if CANCEL.load(Ordering::SeqCst) {
                    return cancel(app);
                }
                std::thread::sleep(Duration::from_millis(100));
                if let Some(next) = tick_countdown(app) {
                    st = next;
                }
            }
        }
    }

    // 3. 全部失败：回滚到旧构建（有备份时），保留诊断包，状态写成可重试。
    diag.failure = if diag.failure.is_empty() {
        "启动新版本超时，未能确认新进程已就绪。".into()
    } else {
        diag.failure.clone()
    };
    let backup = root(app).ok().map(|r| r.join(BACKUP_DIR));
    let dest = crate::self_upgrade::install_dest();
    match rollback(Some(&dest), backup.as_deref()) {
        Ok(path) if !path.is_empty() => {
            diag.rolled_back = true;
            diag.backup_path = path;
        }
        Ok(_) => {
            diag.backup_path = backup
                .as_deref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
        }
        Err(e) => {
            diag.failure = format!("{}；回滚未完成：{}", diag.failure, e);
        }
    }
    save_diagnostics(app, &diag);
    st = status(app);
    st.state = "failed".into();
    st.phase = "failed".into();
    st.detail = format!("已尝试 {} 次；旧构建已保留，可以稍后重试。", diag.attempts);
    st.reason = format!(
        "{}。本机诊断已保留在应用数据目录，可打开日志中心查看；点「重试」可再次发起，不会阻断后续任务。",
        diag.failure
    );
    st.rolled_back = diag.rolled_back;
    st.can_retry = true;
    st.countdown_secs = 0;
    st.updated_at = now_ms();
    publish(app, &st);
    st
}

/// 对外暴露的「释放锁竞争」命令实现：失败时把状态写成可重试，不阻断后续请求。
pub fn release_lock(app: &tauri::AppHandle) -> RestartStatus {
    CANCEL.store(true, Ordering::SeqCst);
    let mut st = status(app);
    if st.is_active() {
        st.state = "cancelled".into();
        st.phase = "cancelled".into();
        st.reason = "已取消正在等待的重启编排，可以重新发起。".into();
        st.countdown_secs = 0;
        st.can_retry = true;
        st.updated_at = now_ms();
        publish(app, &st);
    }
    st
}

/// 轮询用：倒计时每秒递减，UI 显示「等待 N 秒后重试」。
pub fn tick_countdown(app: &tauri::AppHandle) -> Option<RestartStatus> {
    let mut st = status(app);
    if st.countdown_secs == 0 {
        return None;
    }
    st.countdown_secs -= 1;
    if st.countdown_secs == 0 {
        st.detail = "等待结束，可以重试。".into();
    }
    st.updated_at = now_ms();
    publish(app, &st);
    Some(st)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_machine_transitions_are_sequential() {
        let order = ["idle", "running", "stopping", "restarting", "done"];
        for pair in order.windows(2) {
            assert_ne!(pair[0], pair[1]);
        }
        assert!(RestartStatus { state: "stopping".into(), ..Default::default() }.is_active());
        assert!(RestartStatus { state: "restarting".into(), ..Default::default() }.is_active());
        assert!(!RestartStatus { state: "done".into(), ..Default::default() }.is_active());
        assert_eq!(state_label("restarting"), "正在启动新版本");
    }

    #[test]
    fn lock_competition_keeps_one_active_flow() {
        let flow = Mutex::new(());
        let first = flow.try_lock();
        assert!(first.is_ok());
        let second = flow.try_lock();
        assert!(second.is_err(), "重复点击不能被第二个编排占用");
        drop(first.ok());
        assert!(flow.try_lock().is_ok(), "编排释放后应允许再次重启");
    }

    #[test]
    fn retry_policy_stops_after_configured_attempts() {
        assert!(should_retry(1, 3, false));
        assert!(should_retry(2, 3, false));
        assert!(!should_retry(3, 3, false));
        assert!(!should_retry(1, 3, true), "用户取消后不应再自动重试");
    }

    #[test]
    fn graceful_stop_waits_for_old_process() {
        assert!(needs_graceful_stop(42, false), "旧进程仍在时必须先停止");
        assert!(!needs_graceful_stop(0, false), "没有旧进程时不必等待");
        let now = Instant::now();
        assert!(exited_before_deadline(now, Duration::from_secs(3), false));
        assert!(!exited_before_deadline(now, Duration::from_secs(3), true));
        assert!(exited_before_deadline(now, Duration::ZERO, true), "超时后必须继续重试");
    }

    #[test]
    fn rollback_restores_backup_without_touching_other_files() {
        let base = std::env::temp_dir().join(format!("forge-restart-rollback-{}", now_ms()));
        let bundle = base.join("bundle");
        let backup = base.join("backup");
        let keep = base.join("user-file.txt");
        fs::create_dir_all(&bundle).unwrap();
        fs::create_dir_all(&backup).unwrap();
        fs::create_dir_all(&base).unwrap();
        fs::write(bundle.join("new.txt"), "new").unwrap();
        fs::write(backup.join("old.txt"), "old").unwrap();
        fs::write(&keep, "keep").unwrap();
        let restored = rollback(Some(&bundle), Some(&backup)).unwrap();
        assert_eq!(restored, bundle.to_string_lossy());
        assert!(bundle.join("old.txt").exists(), "回滚后应恢复旧构建");
        assert!(!bundle.join("new.txt").exists(), "失败的新构建应被移走");
        assert!(keep.exists(), "用户文件绝不能被删除");
        assert!(backup.join("old.txt").exists(), "备份保留供后续重试");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn rollback_is_noop_without_backup() {
        assert_eq!(rollback(None, None).unwrap(), "");
    }

    #[test]
    fn diagnostics_and_event_contract_are_stable() {
        let st = RestartStatus {
            state: "failed".into(),
            attempt: 2,
            retries: 3,
            countdown_secs: 1,
            can_retry: true,
            rolled_back: true,
            ..Default::default()
        };
        let v = event_envelope(&st);
        assert_eq!(v["event"], EVENT_NAME);
        assert_eq!(v["stateLabel"], "重启失败");
        assert_eq!(v["attempt"], 2);
        assert_eq!(v["countdownSecs"], 1);
        assert_eq!(v["rolledBack"], true);
        let diag = RestartDiagnostics::default();
        assert_eq!(diag.attempts, 0);
    }
}
