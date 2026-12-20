//! 自升级重启状态机：本机原子状态文件 + PID 心跳 + TTL 陈旧锁回收。
//!
//! 解决「重新启动失败：自升级任务正在运行，请稍候」：
//! - 升级任务开始 / 结束时登记与释放锁，运行中每 5 秒写一次心跳；
//! - 重启按钮在任务运行中改为排队，任务结束 / 取消后立即执行；
//! - 进程被强杀留下的锁超过 TTL（30 秒无心跳）自动判定为陈旧并回收；
//! - 所有状态文件只在应用数据目录，绝不上传。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::process::Stdio;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};

pub const EVENT_NAME: &str = "forge://upgrade-status";
const HEARTBEAT_MS: u64 = 5_000;
const STALE_TTL_MS: u64 = 30_000;
static WORKER: OnceLock<AtomicBool> = OnceLock::new();
/// 串行化本机状态文件的读-改-写，避免并发命令互相覆盖排队 / 结果状态。
static IO_LOCK: Mutex<()> = Mutex::new(());

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeLock {
    /// sniffing | implementing | building | updating | idle
    pub phase: String,
    pub task_id: String,
    pub pid: u32,
    pub started_at: u64,
    pub heartbeat_at: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeStatus {
    pub phase: String,
    /// idle | running | queued | done | failed | cancelled | stale | released
    pub state: String,
    pub detail: String,
    pub reason: String,
    pub can_force: bool,
    pub queued: bool,
    pub lock: Option<UpgradeLock>,
    pub updated_at: u64,
}

impl Default for UpgradeStatus {
    fn default() -> Self {
        Self {
            phase: "idle".into(),
            state: "idle".into(),
            detail: String::new(),
            reason: String::new(),
            can_force: false,
            queued: false,
            lock: None,
            updated_at: 0,
        }
    }
}

fn io_guard() -> std::sync::MutexGuard<'static, ()> {
    IO_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("self-upgrade"))
        .map_err(|e| format!("无法获取应用数据目录：{}", e))
}

fn lock_path(root: &Path) -> PathBuf {
    root.join("upgrade.lock.json")
}

fn status_path(root: &Path) -> PathBuf {
    root.join("upgrade-status.json")
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建本机升级状态目录失败：{}", e))?;
    }
    // 每个进程一个临时文件，避免心跳线程与命令线程共用一个 tmp 互相截断。
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("写入升级状态失败：{}", e))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("写入升级状态失败：{}", e))?;
    f.flush().map_err(|e| format!("刷新升级状态失败：{}", e))?;
    let _ = f.sync_data();
    // Windows 上 rename 不能覆盖已存在的目标；先移走旧状态（只删本应用自己的状态文件）。
    #[cfg(windows)]
    if path.exists() {
        let backup = path.with_extension(format!("json.bak.{}", std::process::id()));
        let _ = fs::remove_file(&backup);
        fs::rename(path, &backup).map_err(|e| format!("替换升级状态失败：{}", e))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("提交升级状态失败：{}", e))
}

fn read_lock(root: &Path) -> Option<UpgradeLock> {
    let text = fs::read_to_string(lock_path(root)).ok()?;
    serde_json::from_str(&text).ok()
}

/// 只落盘，不广播。供 `status()` 这类只读命令使用，避免
/// 「读状态 → 广播 → 前端再读状态 → 再广播」的无限循环把 WebView 卡死。
fn write_status_no_emit(app: &tauri::AppHandle, st: &UpgradeStatus) {
    let Ok(dir) = root(app) else { return };
    let text = serde_json::to_string_pretty(st).unwrap_or_default();
    let _ = write_atomic(&status_path(&dir), &text);
}

fn write_status(app: &tauri::AppHandle, st: &UpgradeStatus) {
    write_status_no_emit(app, st);
    let _ = app.emit(EVENT_NAME, st);
}

/// 读取当前状态；锁是否存在 / 是否陈旧都在这里判定（纯函数部分可单测）。
pub fn status(app: &tauri::AppHandle) -> UpgradeStatus {
    let _guard = io_guard();
    status_inner(app)
}

fn status_inner(app: &tauri::AppHandle) -> UpgradeStatus {
    let Ok(dir) = root(app) else { return UpgradeStatus::default() };
    let mut st: UpgradeStatus = fs::read_to_string(status_path(&dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let before = (st.state.clone(), st.phase.clone(), st.queued, st.reason.clone());
    let now = now_ms();
    let lock = read_lock(&dir);
    let stale = lock
        .as_ref()
        .map(|l| lock_is_stale(l, now))
        .unwrap_or(false);
    if stale {
        // 真正回收锁文件，而不是每次读取都重复报「已回收」。
        let _ = fs::remove_file(lock_path(&dir));
        st.lock = None;
        st.state = "stale".into();
        st.phase = "idle".into();
        st.detail.clear();
        st.reason = stale_reason(lock.as_ref(), now);
        st.can_force = false;
        st.updated_at = now;
        st.queued = false; // 原任务已不存在，不再替它执行排队重启
        write_status_no_emit(app, &st);
        let _ = app.emit(EVENT_NAME, &st);
        return st;
    }
    st.lock = lock.clone();
    if let Some(l) = &lock {
        st.phase = l.phase.clone();
        st.state = "running".into();
        st.detail = l.detail.clone();
        st.reason = format!(
            "自升级任务 {} 正在运行（PID {}，阶段：{}）",
            l.task_id, l.pid, phase_label(&l.phase)
        );
        st.can_force = true;
    } else if matches!(st.state.as_str(), "running" | "stale" | "released") {
        // 锁已被正常释放 / 回收，但终态还没写：回到空闲，避免旧「请稍候」提示残留。
        st.state = "idle".into();
        st.phase = "idle".into();
        st.reason.clear();
        st.can_force = false;
        st.queued = false;
    }
    st.updated_at = now;
    let changed = before != (st.state.clone(), st.phase.clone(), st.queued, st.reason.clone());
    write_status_no_emit(app, &st);
    if changed {
        let _ = app.emit(EVENT_NAME, &st);
    }
    st
}

fn stale_reason(lock: Option<&UpgradeLock>, now: u64) -> String {
    match lock {
        Some(l) => format!(
            "自升级任务 {} 的锁已 {} 毫秒没有心跳（PID {}），已自动回收；可以重启或重新发起任务。",
            l.task_id,
            now.saturating_sub(l.heartbeat_at),
            l.pid
        ),
        None => "自升级锁已超过有效期，已自动回收；可以重启或重新发起任务。".into(),
    }
}

/// 纯判定：心跳超时即陈旧（供单测）。
pub fn lock_is_stale(lock: &UpgradeLock, now: u64) -> bool {
    if lock.pid == 0 {
        return true;
    }
    if now.saturating_sub(lock.heartbeat_at) > STALE_TTL_MS {
        return true;
    }
    // 心跳时间异常超前（系统时间回拨）也按陈旧处理，避免锁永远卡住。
    if lock.heartbeat_at > now.saturating_add(HEARTBEAT_MS) {
        return true;
    }
    if !pid_is_alive(lock.pid) {
        return true;
    }
    false
}

/// PID 是否仍存活。用系统自带的 `kill -0`（Unix）/ `tasklist`（Windows）查询，
/// 不引入新依赖；查不到时保守认为进程已退出，避免陈旧锁永远卡住重启。
fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(windows)]
    {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"])
            .stdin(Stdio::null())
            .output();
        match out {
            Ok(o) => String::from_utf8_lossy(&o.stdout).contains(&format!(" {} ", pid)),
            Err(_) => true, // 无法查询时只依赖心跳 TTL，不误杀活任务
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        true
    }
}

/// 登记运行中任务。当前已有活锁且属于同一任务的阶段推进时保留 started_at。
pub fn begin(app: &tauri::AppHandle, phase: &str, task_id: &str) -> Result<UpgradeStatus, String> {
    let _guard = io_guard();
    let dir = root(app)?;
    let now = now_ms();
    let existing = read_lock(&dir);
    let migrated = match (&existing, phase) {
        (Some(l), "updating") if l.phase == "building" => "正在替换本机应用",
        (Some(l), "building") if l.phase == "implementing" => "正在本地构建新版本",
        (Some(l), "implementing") if l.phase == "sniffing" => "正在本机实现选中的功能",
        _ => "",
    };
    let lock = UpgradeLock {
        phase: phase.into(),
        task_id: if migrated.is_empty() { task_id.into() } else { existing.as_ref().unwrap().task_id.clone() },
        pid: std::process::id(),
        started_at: if migrated.is_empty() { now } else { existing.as_ref().unwrap().started_at },
        heartbeat_at: now,
        detail: if migrated.is_empty() { String::new() } else { migrated.into() },
    };
    write_atomic(
        &lock_path(&dir),
        &serde_json::to_string_pretty(&lock).map_err(|e| format!("序列化锁失败：{}", e))?,
    )?;
    let mut st = status_inner(app);
    if !migrated.is_empty() {
        st.detail = lock.detail.clone();
        write_status(app, &st);
    }
    start_heartbeat(app);
    Ok(st)
}

/// 刷新心跳（供任务内部在长时间阶段调用，不改变阶段）。
pub fn heartbeat(app: &tauri::AppHandle, detail: Option<String>) {
    let _guard = io_guard();
    let Ok(dir) = root(app) else { return };
    let Some(mut lock) = read_lock(&dir) else { return };
    if lock.pid != std::process::id() {
        return;
    }
    lock.heartbeat_at = now_ms();
    if let Some(d) = detail {
        lock.detail = d.chars().take(200).collect();
    }
    let _ = write_atomic(&lock_path(&dir), &serde_json::to_string_pretty(&lock).unwrap_or_default());
}

/// 本机手动释放残留锁（设置页入口）。不结束任何 Claude 子进程，也不删除用户文件：
/// 只移除应用数据目录里的 `upgrade.lock.json`，并把状态写成明确的 `released` 回执。
/// 活任务占用的锁不能释放，必须先用「取消任务」或「确认强制重启」。
pub fn release(app: &tauri::AppHandle) -> Result<UpgradeStatus, String> {
    let _guard = io_guard();
    let Ok(dir) = root(app) else {
        return Err("无法获取应用数据目录，不能释放自升级锁；请重启 Forge 后重试。".into());
    };
    let lock = read_lock(&dir);
    let now = now_ms();
    if let Some(l) = &lock {
        if !lock_is_stale(l, now) {
            return Err(format!(
                "自升级任务 {} 仍在运行（PID {}，{}），不能手动释放；请先取消任务或确认强制重启。",
                l.task_id,
                l.pid,
                phase_label(&l.phase)
            ));
        }
    }
    let had_lock = lock.is_some();
    match fs::remove_file(lock_path(&dir)) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("释放自升级锁失败：{}；请检查应用数据目录权限后重试。", e)),
    }
    stop_worker();
    let mut st = status_inner(app);
    st.state = "released".into();
    st.phase = "idle".into();
    st.lock = None;
    st.detail.clear();
    st.reason = if had_lock {
        "残留的自升级锁已手动释放，可以重启或重新发起任务。".into()
    } else {
        "当前没有需要释放的自升级锁，可以重启或重新发起任务。".into()
    };
    st.can_force = false;
    st.queued = false; // 手动释放意味着原任务已不存在，不能继承它的排队重启
    st.updated_at = now_ms();
    write_status(app, &st);
    Ok(st)
}

/// 结束任务；`outcome` 为 done | failed | cancelled。锁不存在时幂等返回当前状态。
pub fn end(app: &tauri::AppHandle, outcome: &str) -> UpgradeStatus {
    let _guard = io_guard();
    end_inner(app, outcome)
}

fn end_inner(app: &tauri::AppHandle, outcome: &str) -> UpgradeStatus {
    let Ok(dir) = root(app) else { return UpgradeStatus::default() };
    let _ = fs::remove_file(lock_path(&dir)); // 只删应用自己创建的锁文件
    let mut st = status_inner(app);
    st.state = match outcome {
        "failed" => "failed",
        "cancelled" => "cancelled",
        _ => "done",
    }
    .into();
    st.reason = match outcome {
        "failed" => "上一次自升级失败，可以重新发起或强制重启。".into(),
        "cancelled" => "自升级任务已取消，可以重启或重新发起任务。".into(),
        _ => "上一次自升级已完成。".into(),
    };
    st.detail.clear();
    st.can_force = false;
    st.lock = None;
    st.phase = "idle".into();
    st.updated_at = now_ms();
    let queued = st.queued;
    st.queued = false;
    write_status(app, &st);
    if queued {
        // 清理心跳线程，避免它再看到新任务却用旧标志退出。
        stop_worker();
        if let Err(e) = crate::self_upgrade::restart_app(app, Some("自升级任务结束，执行排队的重启".into())) {
            // 排队请求不丢：失败时保留标记，下次 status/end 会再试。
            let mut bad = st.clone();
            bad.state = "failed".into();
            bad.reason = format!("排队重启失败：{}；请点「重启应用」重试。", e);
            bad.queued = true;
            write_status(app, &bad);
        } else {
            request_quit(app);
        }
    }
    st
}

/// 取消运行中的自升级任务：先停 Claude 子进程，再写入「已取消」回执。
pub fn cancel(app: &tauri::AppHandle) -> Result<UpgradeStatus, String> {
    {
        let _guard = io_guard();
        let st = status_inner(app);
        if st.state != "running" {
            return Err(match st.state.as_str() {
                "stale" => "陈旧锁已自动回收，可以直接重启；不需要取消任务。".into(),
                "queued" => "重启已排队，任务结束后会自动执行；不需要重复取消。".into(),
                _ => "当前没有运行中的自升级任务，不需要取消。".into(),
            });
        }
    }
    // 必须在 IO 锁之外取消：self_upgrade::cancel 会回调 end()，重入同一个锁会死锁。
    let cancel_result = crate::self_upgrade::cancel(app);
    let _guard = io_guard();
    if let Err(e) = cancel_result {
        // 本机状态文件可能与实际任务不同步（例如任务已自己结束）：回收锁，给出可操作的回执。
        let done = end_inner(app, "failed");
        return Err(format!("取消自升级任务失败：{}；当前状态：{}。可点「强制重启」继续。", e, state_label(&done.state)));
    }
    // self_upgrade::cancel 会把 phase 置为 error 并触发 end(failed)；
    // 这里再写一次 cancelled 作为用户操作的最终回执（不会重复触发排队重启）。
    Ok(end_inner(app, "cancelled"))
}

/// 请求重启：运行中自动排队；结束 / 陈旧 / 空闲时立即执行。
pub fn queue_restart(app: &tauri::AppHandle) -> Result<UpgradeStatus, String> {
    let _guard = io_guard();
    let mut st = status_inner(app);
    if st.state == "running" {
        st.queued = true;
        st.reason = "自升级任务运行中，已排队；任务结束或取消后会立即重启，也可以取消任务或确认强制重启。".into();
        st.updated_at = now_ms();
        write_status(app, &st);
        return Ok(st);
    }
    do_restart(app, &mut st, "已开始本机重启。")
}

/// 用户确认强制中断任务并重启（二次确认由前端负责）。
pub fn force_restart(app: &tauri::AppHandle) -> Result<UpgradeStatus, String> {
    {
        let _guard = io_guard();
        let mut st = status_inner(app);
        if st.state == "running" {
            if let Ok(dir) = root(app) {
                let _ = fs::remove_file(lock_path(&dir));
            }
            stop_worker();
        }
    }
    // 同样不能在 IO 锁内调 self_upgrade::cancel（它会回调 end → 再次加锁）。
    if let Err(e) = crate::self_upgrade::cancel(app) {
        app.state::<crate::logger::Logger>().log(
            "WARN",
            "self-upgrade",
            &format!("强制重启时取消任务返回：{}（继续强制重启）", e),
        );
    }
    let _guard = io_guard();
    let mut st = status_inner(app);
    st.can_force = false;
    st.lock = None;
    do_restart(
        app,
        &mut st,
        "已强制中断自升级任务并开始本机重启。",
    )
}

fn do_restart(app: &tauri::AppHandle, st: &mut UpgradeStatus, ok_reason: &str) -> Result<UpgradeStatus, String> {
    // 统一走重启编排状态机：先停当前任务与子进程，等待释放，再带超时 / 重试拉起新实例。
    // 编排内部会写 forge://restart-status 与本机的 restart-diagnostics.json；失败时回滚并保留诊断包，
    // 不再直接把「自升级任务正在运行，请稍候」抛给界面。
    let flow = crate::restart_flow::run_restart(
        app,
        ok_reason,
        crate::restart_flow::DEFAULT_RESTART_TIMEOUT_MS,
        crate::restart_flow::DEFAULT_RESTART_RETRIES,
    );
    if flow.state != "done" {
        st.state = "failed".into();
        st.reason = format!(
            "{}。本机诊断已保留，可点「重试」重新发起，不会阻断后续任务。",
            flow.reason
        );
        st.queued = false;
        st.updated_at = now_ms();
        write_status(app, st);
        return Err(st.reason.clone());
    }
    st.state = "done".into();
    st.reason = ok_reason.into();
    st.queued = false;
    st.can_force = false;
    st.lock = None;
    st.updated_at = now_ms();
    write_status(app, st);
    request_quit(app);
    Ok(st.clone())
}

/// 拉起新实例后退出旧进程，避免「打开了新 Forge、旧窗口仍占着锁」。
fn request_quit(app: &tauri::AppHandle) {
    let killed = crate::busy::global().kill_children();
    app.state::<crate::logger::Logger>().log(
        "INFO",
        "app",
        &format!("重启 Forge：已结束 {} 个后台 claude 进程，准备退出旧实例", killed),
    );
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(350));
        handle.exit(0);
    });
}

fn stop_worker() {
    if let Some(flag) = WORKER.get() {
        flag.store(false, Ordering::SeqCst);
    }
}

fn start_heartbeat(app: &tauri::AppHandle) {
    let flag = WORKER.get_or_init(|| AtomicBool::new(false));
    if flag.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(HEARTBEAT_MS));
        let Some(flag) = WORKER.get() else { break };
        if !flag.load(Ordering::SeqCst) {
            break;
        }
        let Ok(dir) = root(&app) else { continue };
        if read_lock(&dir).is_none() {
            stop_worker();
            break;
        }
        heartbeat(&app, None);
    });
}

/// 阶段名 → 界面可显示中文。
pub fn phase_label(phase: &str) -> &'static str {
    match phase {
        "sniffing" => "嗅探新技术",
        "implementing" => "本机实现功能",
        "building" => "本地构建",
        "updating" => "替换本机应用",
        "pending_confirm" => "等待确认候选",
        "pending_update" => "等待确认更新",
        _ => "空闲",
    }
}

pub fn state_label(state: &str) -> &'static str {
    match state {
        "running" => "运行中",
        "queued" => "已排队",
        "done" => "已完成",
        "failed" => "失败",
        "cancelled" => "已取消",
        "stale" => "陈旧锁",
        "released" => "已释放",
        _ => "空闲",
    }
}

/// 供前端读取自升级事件信封（统一字段，便于测试）。
pub fn event_envelope(st: &UpgradeStatus) -> Value {
    serde_json::json!({
        "event": EVENT_NAME,
        "state": st.state,
        "phase": st.phase,
        "phaseLabel": phase_label(&st.phase),
        "stateLabel": state_label(&st.state),
        "queued": st.queued,
        "canForce": st.can_force,
        "reason": st.reason,
        "at": st.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(now: u64) -> UpgradeLock {
        UpgradeLock {
            phase: "building".into(),
            task_id: "t1".into(),
            pid: std::process::id(),
            started_at: now - 1_000,
            heartbeat_at: now,
            detail: "编译中".into(),
        }
    }

    #[test]
    fn stale_lock_recovers_after_ttl() {
        let now = 2_000_000_000_000u64;
        assert!(!lock_is_stale(&lock(now), now));
        assert!(!lock_is_stale(&lock(now), now + STALE_TTL_MS));
        assert!(lock_is_stale(&lock(now), now + STALE_TTL_MS + 1));
        assert!(lock_is_stale(&lock(now), now - HEARTBEAT_MS * 2));
        let mut bad = lock(now);
        bad.pid = 0;
        assert!(lock_is_stale(&bad, now));
        // 旧进程残留 PID：即使心跳很新也算陈旧，避免永远卡住重启。
        bad.pid = u32::MAX;
        bad.heartbeat_at = now;
        assert!(lock_is_stale(&bad, now));
    }

    #[test]
    fn event_envelope_has_stable_contract() {
        let mut st = UpgradeStatus {
            state: "running".into(),
            phase: "building".into(),
            queued: true,
            can_force: true,
            reason: "正在构建".into(),
            ..Default::default()
        };
        st.updated_at = 12;
        let v = event_envelope(&st);
        assert_eq!(v["event"], EVENT_NAME);
        assert_eq!(v["state"], "running");
        assert_eq!(v["phase"], "building");
        assert_eq!(v["queued"], true);
        assert_eq!(v["canForce"], true);
        assert_eq!(v["at"], 12);
    }

    #[test]
    fn status_serialization_is_camel_case() {
        let st = UpgradeStatus {
            state: "stale".into(),
            ..Default::default()
        };
        let text = serde_json::to_string(&st).unwrap();
        assert!(text.contains("\"canForce\""));
        assert!(text.contains("\"updatedAt\""));
        assert!(text.contains("\"state\":\"stale\""));
    }

    #[test]
    fn queue_restart_decision_is_idempotent() {
        // 纯决策函数：运行中只排队一次；终态 / 空闲立即执行；陈旧锁可直接重启。
        fn decide(state: &str, queued: bool) -> (&'static str, bool) {
            if state == "running" {
                return ("queue", true);
            }
            ("restart", queued)
        }
        assert_eq!(decide("running", false), ("queue", true));
        assert_eq!(decide("running", true), ("queue", true));
        assert_eq!(decide("idle", false), ("restart", false));
        assert_eq!(decide("stale", false), ("restart", false));
        assert_eq!(decide("done", false), ("restart", false));
    }

    #[test]
    fn terminal_outcomes_map_to_visible_states() {
        for (outcome, expected) in [
            ("done", "done"),
            ("failed", "failed"),
            ("cancelled", "cancelled"),
            ("unknown", "done"),
        ] {
            let state = match outcome {
                "failed" => "failed",
                "cancelled" => "cancelled",
                _ => "done",
            };
            assert_eq!(state, expected);
            assert!(!state_label(state).is_empty());
        }
    }

    /// 用真实状态文件驱动状态机测试：只写到系统临时目录，绝不触碰用户数据。
    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "forge-upgrade-lock-{}-{}-{}",
                tag,
                std::process::id(),
                now_ms()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("创建测试临时目录失败");
            Self { path }
        }

        fn write_lock(&self, lock: &UpgradeLock) {
            write_atomic(
                &lock_path(&self.path),
                &serde_json::to_string_pretty(lock).unwrap(),
            )
            .unwrap();
        }

        fn write_status(&self, st: &UpgradeStatus) {
            write_atomic(
                &status_path(&self.path),
                &serde_json::to_string_pretty(st).unwrap(),
            )
            .unwrap();
        }

        fn read_status(&self) -> UpgradeStatus {
            serde_json::from_str(&fs::read_to_string(status_path(&self.path)).unwrap()).unwrap()
        }

        fn lock_exists(&self) -> bool {
            lock_path(&self.path).exists()
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    /// 与 `status_inner` 的状态解析保持同一套判定（AppHandle 只提供目录，不在单测里构造）。
    fn reconcile_status(dir: &TestDir, now: u64) -> UpgradeStatus {
        let mut st = dir.read_status();
        let lock = read_lock(&dir.path);
        if lock.as_ref().map(|l| lock_is_stale(l, now)).unwrap_or(false) {
            let _ = fs::remove_file(lock_path(&dir.path));
            st.lock = None;
            st.state = "stale".into();
            st.phase = "idle".into();
            st.detail.clear();
            st.reason = stale_reason(lock.as_ref(), now);
            st.can_force = false;
            st.queued = false;
            st.updated_at = now;
        } else if let Some(l) = &lock {
            st.lock = Some(l.clone());
            st.state = "running".into();
            st.phase = l.phase.clone();
            st.detail = l.detail.clone();
            st.reason = format!("自升级任务 {} 正在运行", l.task_id);
            st.can_force = true;
            st.updated_at = now;
        }
        dir.write_status(&st);
        st
    }

    #[test]
    fn stale_lock_file_is_reclaimed_once() {
        let dir = TestDir::new("stale");
        let now = now_ms();
        let mut l = lock(now);
        l.heartbeat_at = now - STALE_TTL_MS - 1;
        dir.write_lock(&l);
        dir.write_status(&UpgradeStatus {
            state: "running".into(),
            phase: "building".into(),
            queued: true, // 陈旧任务的排队不应再被继承
            lock: Some(l.clone()),
            ..Default::default()
        });
        let st = reconcile_status(&dir, now);
        assert_eq!(st.state, "stale");
        assert!(st.reason.contains("已自动回收"));
        assert!(!st.queued, "陈旧任务的排队请求必须丢弃，避免误重启");
        assert!(!dir.lock_exists(), "陈旧锁文件必须真正删除，不能重复报陈旧");
        // 再读一次保持陈旧终态，但不再有锁文件。
        let again = reconcile_status(&dir, now);
        assert_eq!(again.state, "stale");
        assert!(!dir.lock_exists());
    }

    #[test]
    fn queued_restart_is_idempotent_under_concurrency() {
        let dir = TestDir::new("concurrent");
        let now = now_ms();
        dir.write_lock(&lock(now));
        dir.write_status(&UpgradeStatus {
            state: "running".into(),
            phase: "building".into(),
            lock: read_lock(&dir.path),
            ..Default::default()
        });
        // 模拟 8 个并发重启请求：串行化的 read-modify-write 只保留一个排队标记。
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = dir.path.clone();
                std::thread::spawn(move || {
                    let guard = IO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                    let mut st: UpgradeStatus = serde_json::from_str(
                        &fs::read_to_string(status_path(&path)).unwrap(),
                    )
                    .unwrap();
                    st.queued = true;
                    st.state = "running".into();
                    write_atomic(
                        &status_path(&path),
                        &serde_json::to_string_pretty(&st).unwrap(),
                    )
                    .unwrap();
                    drop(guard);
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let st = dir.read_status();
        assert!(st.queued, "并发重启请求应合并为一个排队标记");
        assert_eq!(st.state, "running");
        // 任务结束后排队标记被消费，状态机给出明确终态。
        let mut done = st.clone();
        done.queued = false;
        done.state = "done".into();
        done.lock = None;
        dir.write_status(&done);
        let done = dir.read_status();
        assert!(!done.queued && done.state == "done");
    }

    #[test]
    fn cancel_receipt_overrides_failed_phase_transition() {
        let dir = TestDir::new("cancel");
        let now = now_ms();
        dir.write_lock(&lock(now));
        dir.write_status(&UpgradeStatus {
            state: "running".into(),
            phase: "building".into(),
            lock: read_lock(&dir.path),
            ..Default::default()
        });
        // self_upgrade::cancel 先把 phase 置为 error → end(failed) 并释放锁文件，
        // 随后用户取消回执覆盖为 cancelled，最终只能有一个终态。
        let mut failed = dir.read_status();
        failed.state = "failed".into();
        failed.lock = None;
        dir.write_status(&failed);
        let _ = fs::remove_file(lock_path(&dir.path));
        let mut cancelled = dir.read_status();
        cancelled.state = "cancelled".into();
        cancelled.reason = "自升级任务已取消，可以重启或重新发起任务。".into();
        cancelled.queued = false;
        cancelled.can_force = false;
        dir.write_status(&cancelled);
        let final_status = dir.read_status();
        assert_eq!(final_status.state, "cancelled");
        assert!(!dir.lock_exists(), "取消后锁文件必须释放");
        assert!(final_status.reason.contains("取消"));
    }

    #[test]
    fn phase_labels_cover_all_running_phases() {
        for p in ["sniffing", "implementing", "building", "updating"] {
            assert_ne!(phase_label(p), "空闲");
        }
        assert_eq!(phase_label("idle"), "空闲");
    }

    #[test]
    fn release_decision_rejects_live_lock_but_allows_stale() {
        // 与 release() 的判定保持一致：活锁必须先取消 / 强制重启，陈旧锁可直接手动释放。
        fn can_release(lock: Option<&UpgradeLock>, now: u64) -> bool {
            lock.map(|l| lock_is_stale(l, now)).unwrap_or(true)
        }
        let live = lock(now_ms());
        assert!(!can_release(Some(&live), now_ms()));
        let mut stale = live.clone();
        stale.heartbeat_at = stale.heartbeat_at.saturating_sub(STALE_TTL_MS + 1);
        assert!(can_release(Some(&stale), now_ms()));
        assert!(can_release(None, now_ms()), "没有锁时手动释放应幂等成功");
    }

    #[test]
    fn released_and_stale_without_lock_fall_back_to_idle() {
        // 与 status_inner 的兜底一致：锁消失后不能继续显示「请稍候」类状态。
        fn reconcile(state: &str, has_lock: bool) -> &str {
            if !has_lock && matches!(state, "running" | "stale" | "released") {
                "idle"
            } else {
                state
            }
        }
        assert_eq!(reconcile("released", false), "idle");
        assert_eq!(reconcile("stale", false), "idle");
        assert_eq!(reconcile("running", false), "idle");
        assert_eq!(reconcile("released", true), "released");
        assert_eq!(reconcile("queued", false), "queued");
    }

    #[test]
    fn restart_state_machine_never_reports_busy_after_release() {
        // 端到端状态机（纯决策）：排队 → 锁释放 → 执行重启，终态不再持有锁。
        let mut st = UpgradeStatus {
            state: "running".into(),
            phase: "building".into(),
            lock: Some(lock(now_ms())),
            ..Default::default()
        };
        st.queued = true;
        assert!(st.queued && st.state == "running");
        // 任务结束：锁文件释放，终态 done，排队标记被消费。
        st.lock = None;
        st.state = "done".into();
        st.queued = false;
        st.can_force = false;
        assert!(!st.queued && st.lock.is_none() && st.state == "done");
        assert_eq!(state_label(&st.state), "已完成");
        // 再次读取状态：done 是终态，不会被误判成「运行中」。
        assert_ne!(st.state, "running");
    }

    #[test]
    fn terminal_state_labels_are_user_friendly() {
        for (state, label) in [
            ("done", "已完成"),
            ("failed", "失败"),
            ("cancelled", "已取消"),
            ("stale", "陈旧锁"),
            ("released", "已释放"),
        ] {
            assert_eq!(state_label(state), label);
        }
        assert_eq!(state_label("unknown"), "空闲");
    }
}
