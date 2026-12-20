//! 正在跑的长任务登记表。
//!
//! 用途只有一个：**退出前告诉用户「点了关闭会中止什么」**。
//! 对话、原型解析、UI 分析/复刻都是几十秒到几分钟的 `claude -p` 子进程，
//! 直接关窗会把这些进程留在后台空转，用户以为停了其实还在烧 token。
//!
//! 同时登记这些子进程的 pid，确认退出时把它们一并结束掉。

use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// 登记顺序 id。每次 begin 自增，end 时按 id 摘掉。
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// 一条正在跑的任务
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Busy {
    pub id: u64,
    /// chat | prototype | ui | generate | import
    pub kind: String,
    /// 给用户看的中文描述，例如「解析原型：AI文件夹」
    pub label: String,
    pub project: String,
    /// 已经开始多少秒（前端用它显示「已 12 秒」）
    pub secs: u64,
}

/// 进程内唯一实例。
///
/// 用全局而不是 Tauri managed state：`claude_runner` 在纯函数层面跑子进程，
/// 拿不到 `AppHandle`；而「哪些 claude 还在跑」这件事本来就该是进程级的。
static GLOBAL: OnceLock<BusyTracker> = OnceLock::new();

pub fn global() -> &'static BusyTracker {
    GLOBAL.get_or_init(BusyTracker::new)
}

struct Entry {
    kind: String,
    label: String,
    project: String,
    started: std::time::Instant,
}

#[derive(Default)]
pub struct BusyTracker {
    items: Mutex<BTreeMap<u64, Entry>>,
    /// 子进程 pid：确认退出时统一结束
    pids: Mutex<Vec<u32>>,
}

impl BusyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一个任务，返回 id（结束时用）。
    pub fn begin(&self, kind: &str, label: &str, project: &str) -> u64 {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut g) = self.items.lock() {
            g.insert(
                id,
                Entry {
                    kind: kind.to_string(),
                    label: label.to_string(),
                    project: project.to_string(),
                    started: std::time::Instant::now(),
                },
            );
        }
        id
    }

    /// 结束登记。找不到也没关系（重复调用是幂等的）。
    pub fn end(&self, id: u64) {
        if let Ok(mut g) = self.items.lock() {
            g.remove(&id);
        }
    }

    /// 当前在跑的任务快照（关闭窗口时发给前端）
    pub fn snapshot(&self) -> Vec<Busy> {
        let now = std::time::Instant::now();
        match self.items.lock() {
            Ok(g) => g
                .iter()
                .map(|(id, e)| Busy {
                    id: *id,
                    kind: e.kind.clone(),
                    label: e.label.clone(),
                    project: e.project.clone(),
                    secs: now.duration_since(e.started).as_secs(),
                })
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.items.lock().map(|g| !g.is_empty()).unwrap_or(false)
    }

    /// 登记一个子进程
    pub fn add_pid(&self, pid: u32) {
        if let Ok(mut g) = self.pids.lock() {
            if !g.contains(&pid) {
                g.push(pid);
            }
        }
        // 同时挂到当前正在执行的工具任务上，任务中心「取消」才能精确结束它
        crate::tasks::register_pid_for_current(pid);
    }

    /// 子进程正常退出后摘掉
    pub fn remove_pid(&self, pid: u32) {
        if let Ok(mut g) = self.pids.lock() {
            g.retain(|p| *p != pid);
        }
        crate::tasks::unregister_pid_for_current(pid);
    }

    /// 登记某个项目正在跑的可停止任务子进程（停止时按 kind + 项目找）
    pub fn register_task_pid(&self, kind: &str, project: &str, pid: u32) {
        crate::busy::register_task_pid(kind, project, pid);
    }

    pub fn unregister_task_pid(&self, kind: &str, project: &str, pid: u32) {
        crate::busy::unregister_task_pid(kind, project, pid);
    }

    /// 停止某个项目当前正在跑的某类任务
    pub fn stop_task(&self, kind: &str, project: &str) -> bool {
        crate::busy::stop_task(kind, project)
    }

    /// 子进程退出后取走「是否被用户停止」标记
    pub fn take_stopped(&self, pid: u32) -> bool {
        crate::busy::take_stopped(pid)
    }

    /// 仍在运行的子进程 PID（重启前确认旧进程是否真的退出）。
    pub fn live_child_pids(&self) -> Vec<u32> {
        self.pids
            .lock()
            .map(|g| g.iter().copied().filter(|pid| pid_is_alive(*pid)).collect())
            .unwrap_or_default()
    }

    /// 结束所有还在跑的 claude 子进程。
    ///
    /// 用系统命令而不是 `Child::kill()`：真正的 `Child` 所有权在读取循环的那个线程里，
    /// 这里只能拿到 pid。Unix 发 TERM（让它有机会收尾），Windows 直接 taskkill。
    pub fn kill_children(&self) -> usize {
        let pids = self.pids.lock().map(|g| g.clone()).unwrap_or_default();
        let mut killed = 0;
        for pid in &pids {
            if kill_pid(*pid) {
                killed += 1;
            }
        }
        if let Ok(mut g) = self.pids.lock() {
            g.clear();
        }
        killed
    }
}

/// PID 是否仍存活：重启前用它确认旧进程已退出，不再靠固定 sleep 猜。
fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

/// 结束单个进程（Unix 发 TERM，Windows taskkill）。
fn kill_pid(pid: u32) -> bool {
    if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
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

/// 正在跑的「可停止任务」子进程：key 是 `kind|项目路径`。
///
/// 对话 / 原型解析 / UI 分析复刻共用 `pids` 列表（退出时统一结束），
/// 但「停止」只能停用户当前看到的那一条，不能把同时跑的别的任务也杀掉。
static TASK_PIDS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
/// 被用户主动停止的 pid，用来把「SIGTERM 退出」和「真错误」区分开。
static STOPPED_PIDS: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();

fn task_key(kind: &str, project: &str) -> String {
    format!("{}|{}", kind, project)
}

fn task_pids() -> &'static Mutex<HashMap<String, u32>> {
    TASK_PIDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn stopped_pids() -> &'static Mutex<HashSet<u32>> {
    STOPPED_PIDS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn register_task_pid(kind: &str, project: &str, pid: u32) {
    if let Ok(mut g) = task_pids().lock() {
        g.insert(task_key(kind, project), pid);
    }
}

pub fn unregister_task_pid(kind: &str, project: &str, pid: u32) {
    let key = task_key(kind, project);
    if let Ok(mut g) = task_pids().lock() {
        if g.get(&key) == Some(&pid) {
            g.remove(&key);
        }
    }
}

/// 停止某个项目当前正在跑的某类任务（chat / prototype / ui）。
/// 返回是否真的找到了子进程。
pub fn stop_task(kind: &str, project: &str) -> bool {
    let key = task_key(kind, project);
    let pid = task_pids().lock().ok().and_then(|mut g| g.remove(&key));
    let Some(pid) = pid else { return false };
    if let Ok(mut g) = stopped_pids().lock() {
        g.insert(pid);
    }
    kill_pid(pid)
}

/// 子进程退出后取走「是否被用户停止」标记（取走即清除）。
pub fn take_stopped(pid: u32) -> bool {
    stopped_pids().lock().map(|mut g| g.remove(&pid)).unwrap_or(false)
}

/// RAII 守卫：出了作用域自动摘掉登记。
///
/// 手动 begin/end 在早期返回（`?`）的路径上很容易漏，漏了就会让退出确认框
/// 一直以为「还有任务在跑」。
/// 最近几次「拦截退出」的时间点。
///
/// 把「用户坚持要关」这件事本身当成放行条件：连续 3 次被拦（10 秒内）就放行。
/// 否则一旦前端脚本出错没人弹确认框，窗口就彻底关不掉了。
static ASK_LOG: OnceLock<Mutex<Vec<std::time::Instant>>> = OnceLock::new();

fn ask_log() -> &'static Mutex<Vec<std::time::Instant>> {
    ASK_LOG.get_or_init(|| Mutex::new(Vec::new()))
}

/// 这次退出请求要不要拦？有任务在跑就拦，但不会无限拦。
pub fn should_block_exit() -> bool {
    if !global().is_busy() {
        return false;
    }
    let now = std::time::Instant::now();
    let mut log = match ask_log().lock() {
        Ok(g) => g,
        Err(_) => return true,
    };
    // 只看 10 秒内的，更早的不算「坚持」
    log.retain(|t| now.duration_since(*t) < std::time::Duration::from_secs(10));
    log.push(now);
    log.len() <= 3
}

pub struct BusyGuard {
    id: u64,
}

impl BusyGuard {
    pub fn new(kind: &str, label: &str, project: &str) -> Self {
        Self {
            id: global().begin(kind, label, project),
        }
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        global().end(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_end_roundtrip() {
        let t = BusyTracker::new();
        assert!(!t.is_busy());
        let id = t.begin("chat", "对话：改前端", "/tmp/a");
        assert!(t.is_busy());
        let snap = t.snapshot();
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].kind, "chat");
        assert_eq!(snap[0].label, "对话：改前端");
        t.end(id);
        assert!(!t.is_busy());
        // 重复 end 不 panic
        t.end(id);
    }

    #[test]
    fn multiple_tasks_are_listed() {
        let t = BusyTracker::new();
        let a = t.begin("prototype", "解析原型", "/tmp/a");
        let b = t.begin("ui", "分析设计稿", "/tmp/a");
        assert_eq!(t.snapshot().len(), 2);
        t.end(a);
        let left = t.snapshot();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, b);
    }

    #[test]
    fn pid_registry_dedupes() {
        let t = BusyTracker::new();
        t.add_pid(4242);
        t.add_pid(4242);
        t.remove_pid(4242);
        // 真去 kill 一个不存在的 pid：不 panic，返回 0
        assert_eq!(t.kill_children(), 0);
    }

    #[test]
    fn task_pid_is_scoped_to_kind_and_project() {
        let a = "/tmp/forge-chat-a";
        let b = "/tmp/forge-chat-b";
        register_task_pid("chat", a, 9001);
        register_task_pid("ui", a, 9002);
        register_task_pid("chat", b, 9003);
        // 只摘自己那条：kind / pid 不匹配时不能误删
        unregister_task_pid("chat", a, 9002);
        unregister_task_pid("ui", a, 9001);
        assert_eq!(task_pids().lock().unwrap().get(&task_key("chat", a)), Some(&9001));
        assert_eq!(task_pids().lock().unwrap().get(&task_key("ui", a)), Some(&9002));
        unregister_task_pid("chat", a, 9001);
        assert!(!task_pids().lock().unwrap().contains_key(&task_key("chat", a)));
        // 同项目另一个任务还在
        assert!(task_pids().lock().unwrap().contains_key(&task_key("ui", a)));
        unregister_task_pid("ui", a, 9002);
        unregister_task_pid("chat", b, 9003);
        // 停止标记只能取一次
        stopped_pids().lock().unwrap().insert(9010);
        assert!(take_stopped(9010));
        assert!(!take_stopped(9010));
    }
}
