//! 自升级重启状态机：本机原子状态文件 + PID 心跳 + TTL 陈旧锁回收。
//!
//! 解决「重新启动失败：自升级任务正在运行，请稍候」：
//! - 升级任务开始 / 结束时登记与释放锁，运行中每 5 秒写一次心跳；
//! - 重启按钮在任务运行中改为排队，任务结束 / 取消后自动执行；
//! - 进程被强杀留下的锁超过 TTL（30 秒无心跳）自动判定为陈旧并回收；
//! - 所有状态文件只在应用数据目录，绝不上传。

use serde::{Deserialize, Serialize};
use tauri::Manager;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HEARTBEAT_MS: u64 = 5_000;
const STALE_TTL_MS: u64 = 30_000;
const EVENT_NAME: &str = "forge://upgrade-status";
static WORKER: OnceLock<AtomicBool> = OnceLock::new();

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
    /// idle | running | queued | done | failed | stale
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
    let tmp = path.with_extension("json.tmp");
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
    fs::rename(&tmp, path).map_err(|e| format!("提交升级状态失败：{}", e))
}

fn read_lock(root: &Path) -> Option<UpgradeLock> {
    let text = fs::read_to_string(lock_path(root)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_status(app: &tauri::AppHandle, st: &UpgradeStatus) {
    let Ok(dir) = root(app) else { return };
    let text = serde_json::to_string_pretty(st).unwrap_or_default();
    let _ = write_atomic(&status_path(&dir), &text);
    use tauri::{Emitter, Manager};
    let _ = app.emit(EVENT_NAME, st);
}

/// 读取当前状态；锁是否存在 / 是否陈旧都在这里判定（纯函数部分可单测）。
pub fn status(app: &tauri::AppHandle) -> UpgradeStatus {
    let Ok(dir) = root(app) else { return UpgradeStatus::default() };
    let mut st: UpgradeStatus = fs::read_to_string(status_path(&dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let now = now_ms();
    let lock = read_lock(&dir);
    let stale = lock
        .as_ref()
        .map(|l| lock_is_stale(l, now))
        .unwrap_or(false);
    if stale {
        st.lock = None;
        st.state = "stale".into();
        st.reason = format!(
            "自升级锁已 {} 毫秒没有心跳（PID {}），已自动回收；可重试重启。",
            now.saturating_sub(lock.as_ref().map(|l| l.heartbeat_at).unwrap_or(now)),
            lock.as_ref().map(|l| l.pid).unwrap_or(0)
        );
        st.can_force = false;
        st.phase = "idle".into();
        save_status(app, &st);
        return st;
    }
    st.lock = lock.clone();
    if let Some(l) = &lock {
        st.phase = l.phase.clone();
        st.state = "running".into();
        st.detail = l.detail.clone();
        st.reason = format!("自升级任务 {} 正在运行（PID {}，阶段：{}）", l.task_id, l.pid, l.phase);
        st.can_force = true;
    } else if st.state == "running" || st.state == "stale" {
        st.state = "idle".into();
        st.reason.clear();
        st.can_force = false;
    }
    st.updated_at = now;
    save_status(app, &st);
    st
}

/// 纯判定：心跳超时即陈旧（供单测）。
pub fn lock_is_stale(lock: &UpgradeLock, now: u64) -> bool {
    lock.pid == 0
        || now.saturating_sub(lock.heartbeat_at) > STALE_TTL_MS
        || lock.heartbeat_at > now.saturating_add(HEARTBEAT_MS)
}

/// 登记运行中任务；重复登记幂等（同 PID 与阶段直接刷新心跳）。
pub fn begin(app: &tauri::AppHandle, phase: &str, task_id: &str) -> Result<UpgradeStatus, String> {
    let dir = root(app)?;
    let now = now_ms();
    let lock = UpgradeLock {
        phase: phase.into(),
        task_id: task_id.into(),
        pid: std::process::id(),
        started_at: now,
        heartbeat_at: now,
        detail: String::new(),
    };
    write_atomic(&lock_path(&dir), &serde_json::to_string_pretty(&lock).map_err(|e| format!("序列化锁失败：{}", e))?)?;
    let st = UpgradeStatus {
        phase: phase.into(),
        state: "running".into(),
        detail: String::new(),
        reason: format!("自升级任务 {} 正在运行（阶段：{}）", task_id, phase),
        can_force: true,
        queued: false,
        lock: Some(lock),
        updated_at: now,
    };
    save_status(app, &st);
    start_heartbeat(app);
    Ok(st)
}

pub fn heartbeat(app: &tauri::AppHandle, detail: Option<String>) {
    let Ok(dir) = root(app) else { return };
    let Some(mut lock) = read_lock(&dir) else { return };
    lock.heartbeat_at = now_ms();
    if let Some(d) = detail {
        lock.detail = d.chars().take(200).collect();
    }
    let _ = write_atomic(&lock_path(&dir), &serde_json::to_string_pretty(&lock).unwrap_or_default());
}

/// 结束任务；`outcome` 为 done | failed | cancelled。锁不存在时幂等返回当前状态。
pub fn end(app: &tauri::AppHandle, outcome: &str) -> UpgradeStatus {
    let Ok(dir) = root(app) else { return UpgradeStatus::default() };
    let _ = fs::remove_file(lock_path(&dir)); // 只删应用自己创建的锁文件
    let mut st = status(app);
    st.state = match outcome {
        "failed" => "failed",
        "cancelled" => "cancelled",
        _ => "done",
    }
    .into();
    st.reason = match outcome {
        "failed" => "上一次自升级失败，可以重新发起或强制重启。".into(),
        "cancelled" => "自升级任务已取消，可以重启。".into(),
        _ => "上一次自升级已完成。".into(),
    };
    st.detail.clear();
    st.can_force = false;
    st.lock = None;
    st.updated_at = now_ms();
    let queued = st.queued;
    st.queued = false;
    save_status(app, &st);
    if queued {
        crate::self_upgrade::restart_app(app, Some("自升级任务结束，执行排队的重启".into()))
            .unwrap_or_else(|e| {
                let mut bad = st.clone();
                bad.state = "failed".into();
                bad.reason = format!("排队重启失败：{}", e);
                save_status(app, &bad);
            });
    }
    st
}

/// 取消运行中的自升级任务（只置取消标记 + 释放锁，真正的子进程由 self_upgrade::cancel 回收）。
pub fn cancel(app: &tauri::AppHandle) -> Result<UpgradeStatus, String> {
    let st = status(app);
    if st.state != "running" {
        return Err("当前没有运行中的自升级任务，不需要取消".into());
    }
    crate::self_upgrade::cancel(app)?;
    Ok(end(app, "cancelled"))
}

/// 请求重启：运行中自动排队；结束 / 陈旧 / 空闲时立即执行。
pub fn queue_restart(app: &tauri::AppHandle) -> Result<UpgradeStatus, String> {
    let mut st = status(app);
    if st.state == "running" && !st.can_force {
        st.queued = true;
        st.reason = "自升级任务运行中，已排队；任务结束或取消后会立即重启。".into();
        save_status(app, &st);
        return Ok(st);
    }
    if st.state == "running" {
        st.queued = true;
        st.reason = "自升级任务运行中，已排队；你也可以点「强制重启」中断当前任务。".into();
        save_status(app, &st);
        return Ok(st);
    }
    crate::self_upgrade::restart_app(app, None)?;
    st.state = "done".into();
    st.reason = "已开始本机重启。".into();
    st.queued = false;
    save_status(app, &st);
    Ok(st)
}

/// 用户确认强制中断任务并重启（二次确认由前端负责）。
pub fn force_restart(app: &tauri::AppHandle) -> Result<UpgradeStatus, String> {
    let mut st = status(app);
    if st.state == "running" {
        crate::self_upgrade::cancel(app)?;
        let _ = fs::remove_file(lock_path(&root(app)?));
    }
    crate::self_upgrade::restart_app(app, Some("用户确认强制重启".into()))?;
    st.state = "done".into();
    st.reason = "已强制中断自升级任务并开始本机重启。".into();
    st.queued = false;
    st.can_force = false;
    st.lock = None;
    save_status(app, &st);
    Ok(st)
}

fn start_heartbeat(app: &tauri::AppHandle) {
    let flag = WORKER.get_or_init(|| AtomicBool::new(false));
    if flag.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(HEARTBEAT_MS));
        let Ok(dir) = root(&app) else { continue };
        if read_lock(&dir).is_none() {
            WORKER.get_or_init(|| AtomicBool::new(false)).store(false, Ordering::SeqCst);
            break;
        }
        heartbeat(&app, None);
    });
}

/// 供前端读取自升级事件信封（统一字段，便于测试）。
pub fn event_envelope(st: &UpgradeStatus) -> Value {
    serde_json::json!({
        "event": EVENT_NAME,
        "state": st.state,
        "phase": st.phase,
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
            pid: 42,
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
}
