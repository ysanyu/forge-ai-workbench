//! 自升级（仅本机）：
//!
//! 开启后后台持续用本机 Claude CLI + find-skills 嗅探新技术 / 新功能，整理成
//! 多项候选（可多选）并**立即暂停嗅探**，等用户确认；
//! 确认后在本机源码仓库里让 Claude 实现选中的功能、升级版本号、本地构建，
//! 构建完成后弹窗介绍新功能，再经用户确认才替换 `/Applications/Forge.app` 并重启。
//!
//! 全流程只在本地进行：不调用 GitHub / Gitee 上传接口，不执行 `git push` /
//! `gh` / 发布脚本；安装脚本也只做本机替换与 ad-hoc 重签。
//!
//! 状态机（`phase`）：
//! - `idle`             已开启，等待下一次嗅探
//! - `sniffing`         正在嗅探候选
//! - `pending_confirm`  候选已就绪，**已暂停嗅探**，等待用户多选确认
//! - `implementing`     正在本机实现选中的新功能
//! - `building`         正在本地构建新版本
//! - `pending_update`   新版本已构建，**已暂停嗅探**，等待用户确认更新
//! - `updating`         正在替换本地应用并重启
//! - `error`            某个阶段失败（保留错误，等待用户点「立即嗅探」重试）

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

pub const EVENT_NAME: &str = "forge://self-upgrade";
/// 待办状态变化单独推给前端：任务中心的「完成」不能只靠 1.5s 轮询，
/// 长任务期间一次 IPC 卡住就会一直显示旧状态，直到重启后重新读取才正确。
pub const TODOS_EVENT_NAME: &str = "forge://self-upgrade-todos";
/// 待确认更新列表变化（新增构建 / 用户确认安装）时推送。
pub const UPDATES_EVENT_NAME: &str = "forge://self-upgrade-updates";
const DISMISS_COOLDOWN_MS: u64 = 10 * 60 * 1000;
const SNIFF_TIMEOUT_SECS: u64 = 900;
// 单个待办只做一次聚焦迭代；勾选多项时由 todo_queue 排队逐个处理，不再设 60 分钟上限。
const IMPLEMENT_TIMEOUT_SECS: u64 = 12 * 60 * 60;
const BUILD_TIMEOUT_SECS: u64 = 20 * 60;

/// 一条可供用户勾选的新功能 / 新技术候选。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub effort: String,
    /// feature | tool | bugfix | optimize
    #[serde(default)]
    pub category: String,
}

/// 运行期间沉淀的优秀轮子 / 技能 / 工具（只存本机，不上传）。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WheelNote {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub at: u64,
}

/// 本地收集的 bug / 失败记录（只存本机，不上传）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LocalBug {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub context: String,
    /// 未捕获异常的 JS 调用栈（换行保留，已脱敏）。
    #[serde(default)]
    pub stack: String,
    /// 前端错误边界附带的组件栈 / 渲染路径（换行保留，便于定位是哪一层渲染崩了）。
    /// 老记录没有这个字段，反序列化时用默认值，读旧 bugs.jsonl 不会失败。
    #[serde(default)]
    pub component_stack: String,
}

/// 一次自升级流程（嗅探 → 选择 → 实现 → 构建 → 更新）的本地日志元信息。
/// 日志只存在本机应用数据目录，不进版本包、不上传 GitHub。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeLogMeta {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub old_version: String,
    #[serde(default)]
    pub new_version: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub event_count: u64,
}

/// 一条具体过程记录：思考、工具调用、发现、决策、改进、构建输出、错误等。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LogEvent {
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub text: String,
}

/// 持久化的更新待办项：嗅探出的候选会一直存在这里，用户可随时勾选 / 开始迭代 / 重试。
/// 列表展示待办（todo）、进行中（running）、已办（done）、失败（failed）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub effort: String,
    /// feature | tool | bugfix | optimize
    #[serde(default)]
    pub category: String,
    /// todo | running | done | failed
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub last_error: String,
    #[serde(default)]
    pub log_id: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub completed_at: Option<u64>,
    #[serde(default)]
    pub new_version: String,
    #[serde(default)]
    pub result: String,
    /// 构建状态：todo | running | done | failed，用于「待发布」流水线。
    #[serde(default = "default_ready_status")]
    pub build_status: String,
    /// 发布状态：todo | running | done | failed，用于「待发布」发布流水线。
    #[serde(default = "default_ready_status")]
    pub release_status: String,
    /// 可独立标识一次构建/发布产物，发布时据此生成版本号。
    #[serde(default)]
    pub ready_id: String,
    /// 对应构建产物是否已替换到本机应用（等待用户确认时为 false）。
    #[serde(default)]
    pub installed: bool,
}

fn default_ready_status() -> String {
    "todo".into()
}

/// 一次已完成实现、等待发布（生成版本号 + 本地构建 + 替换应用）的产物。批量迭代时每项完成都会留下这样一条，
/// 队列继续推进；用户可以在任务中心逐条确认安装，避免「完成一项就卡住后面的」。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PendingUpdate {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub old_version: String,
    #[serde(default)]
    pub new_version: String,
    #[serde(default)]
    pub bundle_path: String,
    #[serde(default)]
    pub intro: Vec<String>,
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub log_id: String,
    #[serde(default)]
    pub todo_ids: Vec<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub installed_at: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SelfUpgradeState {
    /// 本机是否检测到 Forge 源码仓库（没有源码只能提示，不能开启）
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub message: String,
    /// 当前阶段的实时细节 / 最新一行过程输出（不频繁落盘）
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub source_dir: String,
    #[serde(default)]
    pub items: Vec<UpgradeItem>,
    #[serde(default)]
    pub proposal_id: String,
    #[serde(default)]
    pub selected_ids: Vec<String>,
    #[serde(default)]
    pub old_version: String,
    #[serde(default)]
    pub new_version: String,
    #[serde(default)]
    pub intro: Vec<String>,
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub next_attempt_at: u64,
    #[serde(default)]
    pub bundle_path: String,
    /// 当前自升级流程对应的本地日志 id（用于持续追加嗅探 / 迭代过程）
    #[serde(default)]
    pub log_id: String,
    /// 下一次嗅探的触发原因（写进日志，让用户知道为什么开始嗅探）
    #[serde(default)]
    pub sniff_reason: String,
    /// 当前阶段开始时间（前端据此显示进度条与已用时）
    #[serde(default)]
    pub phase_started_at: u64,
    /// 失败重试嗅探时沿用原日志 id（不新建日志）
    #[serde(default)]
    pub resume_log_id: String,
    /// 构建流水线是否正在运行（与嗅探开关无关）。
    #[serde(default)]
    pub build_running: bool,
    /// 当前构建流水线对应的 proposal，避免嗅探改写 phase 后误判。
    #[serde(default)]
    pub build_current_id: String,
    /// 发布流水线是否正在运行（与嗅探开关无关）。
    #[serde(default)]
    pub release_running: bool,
    /// 构建流水线待启动队列（持久化）：关闭打断 / 重启后从这里继续。
    #[serde(default)]
    pub build_queue: Vec<String>,
    /// 构建队列初始总数，仅用于界面提示。
    #[serde(default)]
    pub build_queue_total: usize,
    /// 已完成数量（界面显示 已完成+1 / 总数）。
    #[serde(default)]
    pub build_queue_done: usize,
    /// 当前正在实现的待办标题。
    #[serde(default)]
    pub build_current_title: String,
    /// 用户勾选的待办队列（FIFO）：每次只取第一项开始迭代，完成后自动接下一项。
    /// 与 selected_ids 分开持久化，重启 / 更新应用后也不会丢失排队项。
    #[serde(default)]
    pub todo_queue: Vec<String>,
    /// 队列初始总数（界面显示「第 N / 共 M 项」用）。
    #[serde(default)]
    pub todo_queue_total: usize,
}

static STATE: OnceLock<Mutex<SelfUpgradeState>> = OnceLock::new();
static WORKER_STARTED: AtomicBool = AtomicBool::new(false);
/// 发布流水线全局互斥：同一时刻只允许一次发布，避免重复点击生成多个版本号。
static RELEASE_BUSY: AtomicBool = AtomicBool::new(false);
static NOTES_LOCK: Mutex<()> = Mutex::new(());
const MAX_NOTES: usize = 200;

fn state_lock() -> &'static Mutex<SelfUpgradeState> {
    STATE.get_or_init(|| Mutex::new(SelfUpgradeState::default()))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn truncate(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        t.chars().take(max).collect::<String>() + "…"
    }
}

fn find_bin(name: &str) -> Option<PathBuf> {
    if let Ok(p) = which::which(name) {
        return Some(p);
    }
    crate::path_ext::candidate_paths(name).into_iter().next()
}

fn find_program(name: &str) -> String {
    find_bin(name)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string())
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// 判断某个目录是不是 Forge 源码仓库（必须同时有 package.json 名称 + tauri 配置 + 版本脚本）。
fn is_forge_repo(dir: &Path) -> bool {
    if !(dir.join("package.json").is_file()
        && dir.join("src-tauri/tauri.conf.json").is_file()
        && dir.join("scripts/version.mjs").is_file())
    {
        return false;
    }
    fs::read_to_string(dir.join("package.json"))
        .map(|s| s.contains("\"forge-app\""))
        .unwrap_or(false)
}

/// 本机 Forge 源码目录：优先环境变量 `FORGE_SOURCE_DIR`，其次编译期仓库路径。
///
/// 本地构建的 Forge 指向本机仓库；CI 构建的公共安装包找不到源码目录，自升级会显示不可用，
/// 符合「此功能只在本地」的约束。
pub fn detect_source_dir() -> Option<PathBuf> {
    if let Ok(v) = std::env::var("FORGE_SOURCE_DIR") {
        let p = PathBuf::from(v.trim());
        if is_forge_repo(&p) {
            return Some(p);
        }
    }
    let ct = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?;
    if is_forge_repo(ct) {
        Some(ct.to_path_buf())
    } else {
        None
    }
}

fn app_data_root(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_data_dir().ok().map(|p| p.join("self-upgrade"))
}

fn state_file(app: &AppHandle) -> Option<PathBuf> {
    app_data_root(app).map(|d| d.join("state.json"))
}

fn persist(app: &AppHandle, st: &SelfUpgradeState) {
    let Some(path) = state_file(app) else { return };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(st) {
        let _ = fs::write(path, json);
    }
}

fn refresh_derived(st: &mut SelfUpgradeState) {
    let src = detect_source_dir();
    st.available = src.is_some();
    st.source_dir = src
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
}

/// `prev_phase` 必须在释放 state_lock **之前**取：原来在 emit_state 里读当前
/// state_lock 永远拿到新阶段，导致重启状态机的 begin/end 从未触发。
/// 同 `emit_state`：事件广播 / 重启锁 Must 在 state_lock 之外做，避免
/// `restart_app` → `append_log_event` → `snapshot()` 再次拿同一把锁而卡死。
fn emit_state(app: &AppHandle, st: &SelfUpgradeState, prev_phase: &str) {
    let _ = app.emit(EVENT_NAME, st);
    let running = |p: &str| matches!(p, "sniffing" | "implementing" | "building" | "updating");
    if running(&st.phase) {
        if running(prev_phase) && prev_phase != st.phase && prev_phase != "sniffing" {
            // sniffing → implementing 等阶段推进属于同一个任务，保留原 task_id / started_at。
            let _ = crate::upgrade_lock::begin(app, &st.phase, &st.proposal_id);
        } else if !running(prev_phase) || prev_phase != st.phase {
            let _ = crate::upgrade_lock::begin(app, &st.phase, &st.proposal_id);
        } else {
            crate::upgrade_lock::heartbeat(app, Some(st.detail.clone()));
        }
    } else if running(prev_phase) {
        let _ = crate::upgrade_lock::end(app, if st.phase == "error" { "failed" } else { "done" });
    }
}

/// 修改状态并落盘 + 广播。只在真正发生阶段/内容变化时调用，避免频繁写盘。
fn mutate<F: FnOnce(&mut SelfUpgradeState)>(app: &AppHandle, f: F) -> SelfUpgradeState {
    let (st, prev_phase) = {
        let mut g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        let prev_phase = g.phase.clone();
        f(&mut g);
        let now = now_ms();
        if g.phase != prev_phase {
            g.phase_started_at = now;
        }
        g.updated_at = now;
        refresh_derived(&mut g);
        (g.clone(), prev_phase)
    };
    persist(app, &st);
    emit_state(app, &st, &prev_phase);
    st
}

/// 条件成立才修改并落盘，返回是否真的改了。
fn mutate_if<F: FnOnce(&mut SelfUpgradeState)>(
    app: &AppHandle,
    cond: impl FnOnce(&SelfUpgradeState) -> bool,
    f: F,
) -> Option<SelfUpgradeState> {
    let (st, prev_phase) = {
        let mut g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        if !cond(&g) {
            return None;
        }
        let prev_phase = g.phase.clone();
        f(&mut g);
        let now = now_ms();
        if g.phase != prev_phase {
            g.phase_started_at = now;
        }
        g.updated_at = now;
        refresh_derived(&mut g);
        (g.clone(), prev_phase)
    };
    persist(app, &st);
    emit_state(app, &st, &prev_phase);
    Some(st)
}

/// 高频过程输出只改内存里的 detail，不落盘不广播（前端轮询状态时能看到）。
fn set_live_detail(app: &AppHandle, text: impl Into<String>) {
    let line = truncate(&text.into(), 240);
    if line.is_empty() {
        return;
    }
    if let Ok(mut g) = state_lock().lock() {
        g.detail = line;
        g.updated_at = now_ms();
    }
    // 高频输出也刷新重启锁心跳，避免长时间无阶段切换被 TTL 误判为陈旧。
    crate::upgrade_lock::heartbeat(app, None);
}

pub fn snapshot(_app: &AppHandle) -> SelfUpgradeState {
    let mut st = {
        let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        g.clone()
    };
    refresh_derived(&mut st);
    st
}

fn load_persisted(app: &AppHandle) -> SelfUpgradeState {
    let Some(path) = state_file(app) else {
        return SelfUpgradeState::default();
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<SelfUpgradeState>(&s).ok())
        .unwrap_or_default()
}

/// 应用启动时恢复状态并启动后台工作线程。
pub fn init(app: AppHandle) {
    // 自动嗅探已移除：即使旧配置里还留着 selfUpgrade=true，启动也不再进入后台嗅探；
    // 手动迭代仍通过任务中心「手动提需求 / 开始迭代所选」驱动。
    let cfg_enabled = false;
    let mut st = load_persisted(&app);
    refresh_derived(&mut st);
    let now = now_ms();
    // 兼容旧版本：旧 todo_queue 迁移到独立构建队列 build_queue。
    if st.build_queue.is_empty() && !st.todo_queue.is_empty() {
        st.build_queue = st.todo_queue.clone();
        st.build_queue_total = st.todo_queue_total.max(st.build_queue.len());
    }
    let has_queue = !st.build_queue.is_empty();
    // 兼容旧版本：上一次构建完还停在 pending_update 时，把那个包转成一条待确认更新，
    // 不再让队列卡在「等待安装」上。
    if st.phase == "pending_update" && !st.bundle_path.trim().is_empty() {
        let mut updates = read_updates(&app);
        if !updates.iter().any(|u| u.new_version == st.new_version && !u.installed) {
            updates.insert(0, PendingUpdate {
                id: format!("update-migrated-{}", st.new_version),
                title: st.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>().join("、"),
                summary: truncate(&st.result, 240),
                features: st.items.iter().flat_map(|i| i.features.clone()).collect(),
                old_version: st.old_version.clone(),
                new_version: st.new_version.clone(),
                bundle_path: st.bundle_path.clone(),
                intro: st.intro.clone(),
                result: st.result.clone(),
                log_id: st.log_id.clone(),
                todo_ids: st.selected_ids.clone(),
                created_at: now,
                installed: false,
                installed_at: None,
            });
            let _ = save_updates(&app, &updates);
        }
        emit_updates(&app);
        st.phase = "idle".into();
        st.message = format!("旧版本留下的 v{} 已移到任务中心，可自主选择安装；队列继续推进", st.new_version);
        st.bundle_path.clear();
    }
    if cfg_enabled {
        st.enabled = true;
        match st.phase.as_str() {
            "sniffing" | "implementing" | "building" => {
                st.phase = "error".into();
                st.detail.clear();
                st.error = "上次自升级任务在应用退出时被中断，已保留本地源码改动；可点「重新推进」重试，或手动检查仓库".into();
                st.message = "上次自升级任务已中断".into();
                st.sniff_reason.clear();
                // 继承修复：把中断的那条日志标记为 error 并写入诊断，
                // 否则日志查看器不显示「重新推进」，retry_log 也会拒绝（只接受 error）。
                let interrupted_log = st.log_id.clone();
                if !interrupted_log.trim().is_empty() {
                    let msg = "应用退出导致自升级迭代中断；本地源码改动与已产生的产物均保留，可点「重新推进」重试。";
                    fail_log(&app, &interrupted_log, "implement", msg);
                }
            }
            "updating" => {
                let v = st.new_version.clone();
                // 还有排队待办：新版本启动后要继续逐个处理，不清空队列状态。
                if has_queue {
                    st.phase = "idle".into();
                    st.message = format!(
                        "已更新到 v{}，正在准备队列中的下一项（剩余 {} 项）…",
                        v,
                        st.build_queue.len()
                    );
                    st.detail.clear();
                    st.error.clear();
                    st.items.clear();
                    st.selected_ids.clear();
                    st.intro.clear();
                    st.proposal_id.clear();
                    st.old_version.clear();
                    st.bundle_path.clear();
                    st.result.clear();
                    st.log_id.clear();
                    // 标记给 worker_loop：先推进队列，不要立即嗅探。
                    st.sniff_reason = "__todo_queue__".into();
                    st.next_attempt_at = now + 1500;
                } else {
                st.phase = "idle".into();
                st.message = if v.is_empty() {
                    "已重启，稍后继续嗅探新技术 / 新功能…".into()
                } else {
                    format!("已更新到 v{}，稍后继续嗅探新技术 / 新功能…", v)
                };
                st.detail.clear();
                st.error.clear();
                st.items.clear();
                st.selected_ids.clear();
                st.intro.clear();
                st.proposal_id.clear();
                st.old_version.clear();
                st.bundle_path.clear();
                st.result.clear();
                st.log_id.clear();
                st.sniff_reason = "完成版本更新并重启后，继续嗅探新技术 / 新功能".into();
                // 新版本号保留给前端显示一次即可，下一次嗅探会覆盖
                st.next_attempt_at = now + 4000;
                }
            }
            "pending_confirm" | "pending_update" => {
                // 确认前保持暂停嗅探，等用户处理
            }
            "error" => {
                // 保留错误，等待用户手动重试
            }
            _ => {
                st.phase = "idle".into();
                if st.message.trim().is_empty() {
                    st.message = "已开启自升级，准备嗅探新技术 / 新功能…".into();
                }
                if st.sniff_reason.trim().is_empty() {
                    st.sniff_reason = "应用启动后恢复自升级，定时持续嗅探".into();
                }
                st.next_attempt_at = now + 2500;
            }
        }
    } else {
        st.enabled = false;
        st.phase = "idle".into();
        st.message = String::new();
        st.detail.clear();
        st.error.clear();
        st.items.clear();
        st.selected_ids.clear();
        st.intro.clear();
        st.proposal_id.clear();
        st.new_version.clear();
        st.old_version.clear();
        st.bundle_path.clear();
        st.result.clear();
        st.log_id.clear();
        st.sniff_reason.clear();
        st.next_attempt_at = 0;
    }
    st.updated_at = now;
    st.phase_started_at = now;
    // 构建 / 发布是进程内流水线：清掉瞬态运行标记，但保留持久化的 build_queue，
    // 应用重启后由 worker 自动从队列继续推进。
    st.build_running = false;
    st.build_current_id.clear();
    st.build_queue_done = 0;
    st.build_current_title.clear();
    st.release_running = false;
    let mut resume_build_queue = !st.build_queue.is_empty();
    // 恢复上次异常中断遗留的「进行中」待办，标记为失败以便重新推进
    let mut todos = read_todos(&app);
    // 旧进程遗留的锁不可能再被心跳刷新：启动时读取一次，让 TTL / PID 陈旧判定即时回收。
    let _reconciled = crate::upgrade_lock::status(&app);
    let mut todo_changed = false;
    let mut interrupted_ids: Vec<String> = Vec::new();
    for t in todos.iter_mut() {
        if t.status == "running" {
            interrupted_ids.push(t.id.clone());
            t.status = "failed".into();
            t.last_error = "应用退出导致实现中断，已重新加入构建队列，重启后自动继续".into();
            t.selected = true;
            t.updated_at = now;
            todo_changed = true;
        }
    }
    if !interrupted_ids.is_empty() {
        for id in interrupted_ids.iter().rev() {
            if !st.build_queue.contains(id) {
                st.build_queue.insert(0, id.clone());
            }
        }
        st.build_queue_total = st.build_queue_total.max(st.build_queue.len());
        resume_build_queue = true;
    }
    if todo_changed {
        let _ = save_todos(&app, &todos);
        let _ = app.emit(TODOS_EVENT_NAME, todos_state(&app));
    }
    persist(&app, &st);
    {
        let mut g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        *g = st;
    }
    if WORKER_STARTED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        let handle = app.clone();
        std::thread::spawn(move || worker_loop(handle));
    }
    if resume_build_queue {
        if advance_todo_queue(&app) {
            let app2 = app.clone();
            std::thread::spawn(move || run_build_queue(&app2));
        }
    }
}

// ---------- 状态转换（纯函数部分便于单测） ----------

fn apply_enable(st: &mut SelfUpgradeState, now: u64) {
    st.enabled = true;
    st.error.clear();
    match st.phase.as_str() {
        "pending_confirm" | "pending_update" => {
            // 已有待确认内容：保持暂停嗅探，不覆盖
            if st.message.trim().is_empty() {
                st.message = "自升级已开启，等待你确认".into();
            }
        }
        "idle" | "" | "error" => {
            st.phase = "idle".into();
            st.detail.clear();
            st.message = "已开启自升级，准备嗅探新技术 / 新功能…".into();
            st.sniff_reason = "用户开启自升级开关".into();
            st.next_attempt_at = now + 800;
        }
        _ => {
            // 理论上关闭时已清理过渡态；兜底回到 idle
            st.phase = "idle".into();
            st.detail.clear();
            st.message = "已开启自升级，准备嗅探新技术 / 新功能…".into();
            st.sniff_reason = "用户开启自升级开关".into();
            st.next_attempt_at = now + 800;
        }
    }
}

fn apply_disable(st: &mut SelfUpgradeState) {
    let was_sniffing = st.phase == "sniffing";
    st.enabled = false;
    // 这里只改嗅探线；构建线（build_running / todo_queue / items / selected_ids）与发布线不动。
    st.phase = "idle".into();
    st.message = if was_sniffing {
        "已关闭嗅探；构建与发布仍可正常使用".into()
    } else {
        "已关闭嗅探".into()
    };
    st.detail.clear();
    st.sniff_reason.clear();
    st.resume_log_id.clear();
    st.next_attempt_at = 0;
}

fn apply_confirm(st: &mut SelfUpgradeState, selected: &[String]) -> Result<(), String> {
    if st.phase != "pending_confirm" {
        return Err("当前没有等待确认的自升级候选".into());
    }
    // 去重并校验 id 都属于当前候选，保留候选列表顺序
    let mut picked: Vec<String> = Vec::new();
    for item in &st.items {
        if selected.iter().any(|s| s == &item.id) && !picked.contains(&item.id) {
            picked.push(item.id.clone());
        }
    }
    if picked.is_empty() {
        return Err("请至少选择一项要迭代的新功能".into());
    }
    st.selected_ids = picked.clone();
    st.phase = "implementing".into();
    st.detail.clear();
    st.error.clear();
    st.result.clear();
    st.message = format!(
        "已确认 {} 项新功能，准备在本机实现并构建（不会上传 GitHub）…",
        picked.len()
    );
    st.next_attempt_at = 0;
    Ok(())
}

fn apply_dismiss(st: &mut SelfUpgradeState, now: u64) {
    if st.phase == "pending_confirm" {
        st.phase = "idle".into();
        st.items.clear();
        st.selected_ids.clear();
        st.proposal_id.clear();
        st.intro.clear();
        st.detail.clear();
        st.error.clear();
        st.message = "已跳过本次候选，稍后会继续嗅探新技术 / 新功能…".into();
        st.sniff_reason = "用户跳过上次候选后，定时继续嗅探新技术 / 新功能".into();
        st.next_attempt_at = now + DISMISS_COOLDOWN_MS;
    }
}

fn selected_items(st: &SelfUpgradeState) -> Vec<UpgradeItem> {
    st.items
        .iter()
        .filter(|it| st.selected_ids.iter().any(|id| id == &it.id))
        .cloned()
        .collect()
}

// ---------- 本地洞察：bug 收集 + 优秀轮子沉淀（默认开启，只存本机，绝不上传） ----------

fn notes_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法获取应用数据目录：{}", e))?
        .join("local-insights");
    fs::create_dir_all(&dir).map_err(|e| format!("创建本地洞察目录失败：{}", e))?;
    Ok(dir)
}

fn read_jsonl<T: serde::de::DeserializeOwned>(path: &Path) -> Vec<T> {
    fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .filter_map(|l| serde_json::from_str::<T>(l.trim()).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn write_jsonl<T: Serialize>(path: &Path, items: &[T]) -> Result<(), String> {
    let mut buf = String::new();
    for it in items {
        if let Ok(line) = serde_json::to_string(it) {
            buf.push_str(&line);
            buf.push('\n');
        }
    }
    fs::write(path, buf).map_err(|e| format!("写入本地洞察失败：{}", e))
}

fn bugs_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(notes_root(app)?.join("bugs.jsonl"))
}

fn wheels_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(notes_root(app)?.join("wheels.jsonl"))
}

pub fn bug_collect_enabled(app: &AppHandle) -> bool {
    crate::config::load(app).bug_collect.unwrap_or(true)
}

pub fn wheel_collect_enabled(app: &AppHandle) -> bool {
    crate::config::load(app).wheel_collect.unwrap_or(true)
}

fn read_bugs(app: &AppHandle) -> Vec<LocalBug> {
    bugs_file(app).map(|p| read_jsonl::<LocalBug>(&p)).unwrap_or_default()
}

fn read_wheels(app: &AppHandle) -> Vec<WheelNote> {
    wheels_file(app).map(|p| read_jsonl::<WheelNote>(&p)).unwrap_or_default()
}

/// 记录一条本地 bug / 失败记录。默认开启；只写本机文件，绝不联网上传。
pub fn record_bug(
    app: &AppHandle,
    kind: &str,
    message: &str,
    context: &str,
) -> Result<(), String> {
    if !bug_collect_enabled(app) {
        return Ok(());
    }
    let msg = clean_item_string(message, 400);
    if msg.is_empty() {
        return Ok(());
    }
    let _g = NOTES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = bugs_file(app)?;
    let now = now_ms();
    let mut bugs = read_jsonl::<LocalBug>(&path);
    // 同一类错误 1 小时内去重，避免刷屏占满 200 条
    if bugs.iter().any(|b| {
        b.kind == kind
            && b.message == msg
            && now.saturating_sub(b.at) < 60 * 60 * 1000
    }) {
        return Ok(());
    }
    bugs.push(LocalBug {
        id: format!("bug-{}-{}", now, &uuid::Uuid::new_v4().to_string()[..6]),
        at: now,
        kind: clean_item_string(kind, 30),
        message: msg,
        context: clean_item_string(context, 400),
        stack: String::new(),
        component_stack: String::new(),
    });
    if bugs.len() > MAX_NOTES {
        let cut = bugs.len() - MAX_NOTES;
        bugs.drain(0..cut);
    }
    write_jsonl(&path, &bugs)
}

/// 记录 WebView 错误边界捕获的渲染异常。和 `record_bug` 共用同一个本机 bugs.jsonl，
/// 但保留换行堆栈与组件栈（`record_bug` 会把 \n 压平，不适合定位渲染路径）。
/// 只写本机应用数据目录，脱敏后落盘；同一条错误 1 小时内去重，避免渲染循环刷屏。
pub fn record_render_error(
    app: &AppHandle,
    kind: &str,
    message: &str,
    stack: &str,
    component_stack: &str,
    context: &str,
) -> Result<(), String> {
    if !bug_collect_enabled(app) {
        return Ok(());
    }
    let msg = clean_item_string(message, 400);
    if msg.is_empty() {
        return Ok(());
    }
    let bug_kind = clean_item_string(if kind.is_empty() { "render-error" } else { kind }, 30);
    // 堆栈按行清洗：保留换行（组件栈是一层一层的），但每行压平 + 限长，防止令牌 / 长路径刷屏
    let clean_stack = clean_stack_lines(stack, 2000);
    let clean_component = clean_stack_lines(component_stack, 2000);
    let ctx = clean_item_string(context, 400);
    let _g = NOTES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = bugs_file(app)?;
    let now = now_ms();
    let mut bugs = read_jsonl::<LocalBug>(&path);
    if bugs.iter().any(|b| {
        b.kind == bug_kind
            && b.message == msg
            && b.component_stack == clean_component
            && now.saturating_sub(b.at) < 60 * 60 * 1000
    }) {
        return Ok(());
    }
    bugs.push(LocalBug {
        id: format!("bug-{}-{}", now, &uuid::Uuid::new_v4().to_string()[..6]),
        at: now,
        kind: bug_kind,
        message: msg,
        context: ctx,
        stack: clean_stack,
        component_stack: clean_component,
    });
    if bugs.len() > MAX_NOTES {
        let cut = bugs.len() - MAX_NOTES;
        bugs.drain(0..cut);
    }
    write_jsonl(&path, &bugs)
}

/// 沉淀一个优秀轮子 / 技能（按名称去重）。只写本机文件，绝不联网上传。
pub fn record_wheel(app: &AppHandle, note: WheelNote) -> Result<(), String> {
    if !wheel_collect_enabled(app) {
        return Ok(());
    }
    let name = clean_item_string(&note.name, 100);
    if name.is_empty() {
        return Ok(());
    }
    let purpose = clean_item_string(&note.purpose, 240);
    let source = clean_item_string(&note.source, 240);
    let _g = NOTES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = wheels_file(app)?;
    let now = now_ms();
    let mut wheels = read_jsonl::<WheelNote>(&path);
    if let Some(existing) = wheels
        .iter_mut()
        .find(|w| w.name.eq_ignore_ascii_case(&name))
    {
        existing.at = now;
        if !purpose.is_empty() {
            existing.purpose = purpose;
        }
        if !source.is_empty() {
            existing.source = source;
        }
    } else {
        wheels.push(WheelNote {
            name,
            purpose,
            source,
            at: now,
        });
    }
    if wheels.len() > MAX_NOTES {
        let cut = wheels.len() - MAX_NOTES;
        wheels.drain(0..cut);
    }
    write_jsonl(&path, &wheels)
}

/// 把技能雷达报告「发现的技能 / 工具」小节里的条目沉淀到本地轮子库。
fn extract_wheels_from_report(markdown: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut in_section = false;
    for line in markdown.lines() {
        let t = line.trim();
        if t.starts_with("## ") {
            in_section = t.contains("发现") && (t.contains("技能") || t.contains("工具"));
            continue;
        }
        if !in_section {
            continue;
        }
        let item = if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            Some(rest.trim())
        } else if t.starts_with("### ") || t.starts_with("#### ") {
            Some(t.trim_start_matches('#').trim())
        } else {
            None
        };
        let Some(raw) = item else { continue };
        let cleaned = raw.replace("**", "").replace('`', "").replace('\u{3000}', " ");
        let (name, purpose) = match cleaned.split_once('：').or_else(|| cleaned.split_once(':')) {
            Some((a, b)) => (a.trim().to_string(), b.trim().to_string()),
            None => (cleaned.trim().to_string(), String::new()),
        };
        if name.is_empty() || name.chars().count() > 80 {
            continue;
        }
        out.push((name, truncate(&purpose, 160)));
        if out.len() >= 12 {
            break;
        }
    }
    out
}

/// 从技能雷达报告沉淀本地轮子库（只写本机，绝不上传）。
pub fn record_wheels_from_report(app: &AppHandle, markdown: &str) {
    if !wheel_collect_enabled(app) {
        return;
    }
    for (name, purpose) in extract_wheels_from_report(markdown) {
        let _ = record_wheel(
            app,
            WheelNote {
                name,
                purpose,
                source: "技能 / 工具嗅探".into(),
                at: now_ms(),
            },
        );
    }
}

pub fn local_insights_state(app: &AppHandle) -> Value {
    let bugs = read_bugs(app);
    let wheels = read_wheels(app);
    let recent_bugs: Vec<&LocalBug> = bugs.iter().rev().take(20).collect();
    let recent_wheels: Vec<&WheelNote> = wheels.iter().rev().take(30).collect();
    serde_json::json!({
        "bugCollect": bug_collect_enabled(app),
        "wheelCollect": wheel_collect_enabled(app),
        "bugsCount": bugs.len(),
        "wheelsCount": wheels.len(),
        "recentBugs": recent_bugs,
        "recentWheels": recent_wheels,
        "storageDir": notes_root(app).map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        "localOnly": true,
    })
}

pub fn set_local_insights(
    app: &AppHandle,
    bug_collect: Option<bool>,
    wheel_collect: Option<bool>,
) -> Result<Value, String> {
    let mut cfg = crate::config::load(app);
    if let Some(v) = bug_collect {
        cfg.bug_collect = Some(v);
    }
    if let Some(v) = wheel_collect {
        cfg.wheel_collect = Some(v);
    }
    crate::config::save(app, &cfg)?;
    Ok(local_insights_state(app))
}

fn insight_context_lines(app: &AppHandle) -> (String, String) {
    let bugs = read_bugs(app);
    let bug_lines: Vec<String> = bugs
        .iter()
        .rev()
        .take(10)
        .map(|b| format!("- [{}] {}", b.kind, truncate(&b.message, 160)))
        .collect();
    let wheels = read_wheels(app);
    let wheel_lines: Vec<String> = wheels
        .iter()
        .rev()
        .take(12)
        .map(|w| {
            if w.purpose.is_empty() {
                format!("- {}", w.name)
            } else {
                format!("- {}：{}", w.name, truncate(&w.purpose, 120))
            }
        })
        .collect();
    (
        if bug_lines.is_empty() { "（暂无）".into() } else { bug_lines.join("\n") },
        if wheel_lines.is_empty() { "（暂无）".into() } else { wheel_lines.join("\n") },
    )
}

// ---------- 持久化更新待办清单（功能 / 工具 / bug 修复 / 优化 分类） ----------

fn todos_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app_data_root(app).ok_or_else(|| "无法获取应用数据目录".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建自升级目录失败：{}", e))?;
    Ok(dir.join("todos.json"))
}

fn read_todos_at(path: &Path) -> Vec<TodoItem> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<TodoItem>>(&s).ok())
        .unwrap_or_default()
}

fn write_todos_at(path: &Path, todos: &[TodoItem]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建待办目录失败：{}", e))?;
    }
    let json = serde_json::to_string_pretty(todos).map_err(|e| format!("序列化待办失败：{}", e))?;
    fs::write(path, json).map_err(|e| format!("写入待办失败：{}", e))
}

fn read_todos(app: &AppHandle) -> Vec<TodoItem> {
    todos_file(app).map(|p| read_todos_at(&p)).unwrap_or_default()
}

fn save_todos(app: &AppHandle, todos: &[TodoItem]) -> Result<(), String> {
    let path = todos_file(app)?;
    write_todos_at(&path, todos)
}

// ---------- 已构建、待用户确认安装的本地版本（独立于当前迭代状态） ----------

fn updates_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app_data_root(app).ok_or_else(|| "无法获取应用数据目录".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建自升级目录失败：{}", e))?;
    Ok(dir.join("pending-updates.json"))
}

fn read_updates(app: &AppHandle) -> Vec<PendingUpdate> {
    updates_file(app)
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Vec<PendingUpdate>>(&s).ok())
        .unwrap_or_default()
}

fn save_updates(app: &AppHandle, updates: &[PendingUpdate]) -> Result<(), String> {
    let path = updates_file(app)?;
    let json = serde_json::to_string_pretty(updates)
        .map_err(|e| format!("序列化待确认更新失败：{}", e))?;
    fs::write(path, json).map_err(|e| format!("写入待确认更新失败：{}", e))
}

pub fn updates_state(app: &AppHandle) -> serde_json::Value {
    let updates = read_updates(app);
    let pending = updates.iter().filter(|u| !u.installed).count();
    serde_json::json!({
        "updates": updates,
        "pending": pending,
        "localOnly": true,
    })
}

fn emit_updates(app: &AppHandle) {
    let _ = app.emit(UPDATES_EVENT_NAME, updates_state(app));
}

fn todo_rank(status: &str) -> u8 {
    match status {
        "running" => 0,
        "todo" => 1,
        "failed" => 2,
        "done" => 3,
        _ => 4,
    }
}

fn sorted_todos(todos: &[TodoItem]) -> Vec<TodoItem> {
    let mut out = todos.to_vec();
    out.sort_by(|a, b| {
        todo_rank(&a.status)
            .cmp(&todo_rank(&b.status))
            .then(b.updated_at.cmp(&a.updated_at))
            .then(b.created_at.cmp(&a.created_at))
    });
    out
}

fn todo_to_upgrade_item(t: &TodoItem) -> UpgradeItem {
    UpgradeItem {
        id: t.id.clone(),
        title: t.title.clone(),
        summary: {
            let mut s = t.summary.clone();
            if !t.last_error.trim().is_empty() {
                s.push_str(&format!("\n【上一轮失败，需要继承修复】{}", truncate(&t.last_error, 200)));
            }
            s
        },
        features: t.features.clone(),
        changes: t.changes.clone(),
        source: t.source.clone(),
        effort: t.effort.clone(),
        category: normalize_category(&t.category, &t.title, &t.summary, &t.features, &t.changes),
    }
}

fn sanitize_todo_id(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else if c.is_whitespace() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 50 {
            break;
        }
    }
    out.trim_matches('-').to_string()
}

/// 把功能需求归并成稳定的功能簇，用于阻止自升级对同一件事反复建待办。
fn item_cluster_key(title: &str, summary: &str) -> Option<&'static str> {
    let text = format!("{} {}", title, summary).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    // 顺序很重要：先匹配更具体的簇，避免「验收状态」之类串到状态守卫。
    if has(&["e.state", "空状态", "空值", "空指针", "状态守卫", "状态防护", "状态护栏", "崩溃恢复", "崩溃防护", "恢复卡片", "错误边界", "错误恢复", "初始化崩溃", "tdz"]) {
        return Some("state-guard");
    }
    if has(&["命令参数", "参数契约", "命令契约", "command-args", "invoke 参数", "tauri 命令", "schema 守卫"]) {
        return Some("command-contract");
    }
    if has(&["检查点", "项目流程检查点"]) {
        return Some("project-checkpoint");
    }
    if has(&["上下文预算", "上下文占用", "一键压缩"]) {
        return Some("context-budget");
    }
    if has(&["自动验证", "验证闭环"]) {
        return Some("verify-loop");
    }
    if has(&["节拍", "bpm", "按拍切段"]) {
        return Some("beat-grid");
    }
    if has(&["whisper", "本地转写"]) {
        return Some("local-whisper");
    }
    if has(&["静音", "粗剪", "口癖", "字幕时间轴"]) {
        return Some("video-silence-cut");
    }
    if has(&["转写", "章节", "金句"]) && !has(&["tauri", "命令", "参数"]) {
        return Some("transcript-chapters");
    }
    if has(&["导入"]) && has(&["预检", "快照", "冲突", "边界"]) {
        return Some("import-preflight");
    }
    if has(&["动捕", "动作导入", "动作质量", "bvh", "角色质量"]) && has(&["闸门", "门禁", "体检", "质量", "导入"]) {
        return Some("motion-gate");
    }
    if has(&["自升级"]) && has(&["锁", "状态机", "重启", "单飞", "心跳", "取消", "互斥", "生命周期", "任务状态"]) {
        return Some("self-upgrade-lock");
    }
    if has(&["任务锁", "单飞锁", "升级锁", "陈旧锁"]) {
        return Some("self-upgrade-lock");
    }
    if has(&["阻断项", "质量报告", "质量门禁", "质量闸门", "质量结论"]) {
        return Some("quality-report");
    }
    if has(&["验收"]) && has(&["失败", "证据", "明细", "报告", "修复", "重试", "门禁", "收口", "阻断", "聚类"]) {
        return Some("acceptance-report");
    }
    if has(&["产物"]) && has(&["清单", "质检", "一致性", "复核", "manifest"]) {
        return Some("artifact-manifest");
    }
    if has(&["配方"]) && has(&["试跑", "评分卡", "评分"]) {
        return Some("recipe-eval");
    }
    if has(&["hooks", "hook", "钩子", "配方"]) {
        return Some("hooks-recipe");
    }
    if has(&["复刻", "设计稿"]) && has(&["审查", "自检", "评分", "反模板", "模板化", "质检"]) {
        return Some("ui-audit");
    }
    if has(&["诊断包", "诊断信息", "错误上下文", "运行日志"]) {
        return Some("diagnostics-bundle");
    }
    if has(&["就绪检查", "环境自检", "bootstrap"]) {
        return Some("readiness");
    }
    if has(&["安全打开", "打开失败", "finder", "报告打开", "产物打开"]) {
        return Some("safe-open");
    }
    if has(&["工具任务", "任务中心", "任务生命周期", "统一进度", "取消回执", "事件通道"]) {
        return Some("task-center");
    }
    None
}

fn cluster_label(key: &str) -> &'static str {
    match key {
        "state-guard" => "前端空状态/恢复面板",
        "command-contract" => "Tauri 命令参数契约",
        "project-checkpoint" => "项目流程检查点",
        "quality-report" => "质量报告/阻断项",
        "context-budget" => "对话上下文预算",
        "verify-loop" => "对话自动验证闭环",
        "beat-grid" => "短视频节拍网格",
        "local-whisper" => "本地转写字幕",
        "video-silence-cut" => "短视频静音/字幕时间轴",
        "transcript-chapters" => "转写章节/导出包",
        "import-preflight" => "导入预检/快照",
        "motion-gate" => "动捕质量闸门",
        "self-upgrade-lock" => "自升级锁/状态机",
        "acceptance-report" => "验收失败证据/报告",
        "blocker-report" => "阻断项验收报告",
        "artifact-manifest" => "产物质检/清单",
        "recipe-eval" => "技能配方试跑评分",
        "hooks-recipe" => "Hooks 配方",
        "ui-audit" => "原型/UI 复刻审查",
        "diagnostics-bundle" => "本地诊断包",
        "readiness" => "项目就绪检查",
        "safe-open" => "本地产物安全打开",
        "task-center" => "工具任务中心",
        _ => "其他",
    }
}

fn existing_clusters_summary(todos: &[TodoItem]) -> String {
    let mut keys: Vec<&str> = Vec::new();
    for t in todos {
        if let Some(k) = item_cluster_key(&t.title, &t.summary) {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }
    keys.iter()
        .map(|k| format!("{}（{}）", cluster_label(k), k))
        .collect::<Vec<_>>()
        .join("、")
}

/// 把嗅探到的候选并入待办列表：按标题 + 功能簇去重，id 冲突自动加后缀，全部记为待办（todo）。
fn merge_todos_into(
    todos: &mut Vec<TodoItem>,
    items: &[UpgradeItem],
    log_id: &str,
    now: u64,
) -> Vec<TodoItem> {
    let mut added: Vec<TodoItem> = Vec::new();
    for item in items {
        let title = item.title.trim().to_string();
        if title.is_empty() {
            continue;
        }
        if todos
            .iter()
            .any(|t| t.title.trim().eq_ignore_ascii_case(&title))
        {
            continue;
        }
        // 同一功能簇已经有过待办 / 已办 / 已发布能力时不再重复建项，避免自升级把一件事迭代十几遍。
        if let Some(cluster) = item_cluster_key(&title, &item.summary) {
            let exists = todos
                .iter()
                .any(|t| item_cluster_key(&t.title, &t.summary) == Some(cluster));
            if exists {
                continue;
            }
            let in_batch = added
                .iter()
                .any(|t| item_cluster_key(&t.title, &t.summary) == Some(cluster));
            if in_batch {
                continue;
            }
        }
        let base_id = {
            let s = sanitize_todo_id(&item.id);
            if s.is_empty() {
                format!("todo-{}", now)
            } else {
                s
            }
        };
        let mut id = base_id.clone();
        let mut k = 2;
        while todos.iter().any(|t| t.id == id) {
            id = format!("{}-{}", base_id, k);
            k += 1;
        }
        let category = normalize_category(
            &item.category,
            &title,
            &item.summary,
            &item.features,
            &item.changes,
        );
        let todo = TodoItem {
            id,
            title,
            summary: item.summary.clone(),
            features: item.features.clone(),
            changes: item.changes.clone(),
            source: item.source.clone(),
            effort: item.effort.clone(),
            category,
            status: "todo".into(),
            selected: false,
            attempts: 0,
            last_error: String::new(),
            log_id: log_id.to_string(),
            created_at: now,
            updated_at: now,
            completed_at: None,
            new_version: String::new(),
            result: String::new(),
            build_status: "todo".into(),
            release_status: "todo".into(),
            ready_id: String::new(),
            installed: false,
        };
        todos.push(todo.clone());
        added.push(todo);
    }
    added
}

fn merge_todos_from_items(app: &AppHandle, items: &[UpgradeItem], log_id: &str) -> Vec<TodoItem> {
    let mut todos = read_todos(app);
    let added = merge_todos_into(&mut todos, items, log_id, now_ms());
    if !added.is_empty() {
        let _ = save_todos(app, &todos);
    }
    added
}

fn mark_todos_for_ids<F: FnMut(&mut TodoItem)>(app: &AppHandle, ids: &[String], mut f: F) {
    if ids.is_empty() {
        return;
    }
    let mut todos = read_todos(app);
    let now = now_ms();
    let mut changed = false;
    for t in todos.iter_mut() {
        if ids.iter().any(|id| id == &t.id) {
            f(t);
            t.updated_at = now;
            changed = true;
        }
    }
    if changed {
        let _ = save_todos(app, &todos);
        let _ = app.emit(TODOS_EVENT_NAME, todos_state(app));
    }
}

fn mark_todos_failed(app: &AppHandle, ids: &[String], err: &str) {
    let msg = truncate(err, 400);
    mark_todos_for_ids(app, ids, |t| {
        if t.status == "running" || t.status == "todo" {
            t.status = "failed".into();
            t.last_error = msg.clone();
            t.selected = true;
        }
    });
}

fn mark_todos_ready(app: &AppHandle, ids: &[String], result: &str) {
    let res = truncate(result, 320);
    let now = now_ms();
    mark_todos_for_ids(app, ids, |t| {
        t.status = "ready".into();
        t.build_status = "done".into();
        t.release_status = "todo".into();
        t.ready_id = format!("ready-{}-{}", now, &t.id);
        t.last_error.clear();
        t.selected = false;
        t.new_version.clear();
        t.completed_at = Some(now);
        t.result = res.clone();
    });
}

fn mark_todos_released(app: &AppHandle, ids: &[String], version: &str, result: &str) {
    let res = truncate(result, 320);
    mark_todos_for_ids(app, ids, |t| {
        t.status = "done".into();
        t.release_status = "done".into();
        t.last_error.clear();
        t.selected = false;
        t.new_version = version.to_string();
        t.result = res.clone();
        t.installed = true;
    });
}

fn mark_todos_running(app: &AppHandle, ids: &[String], log_id: &str) {
    mark_todos_for_ids(app, ids, |t| {
        t.status = "running".into();
        t.selected = true;
        t.attempts = t.attempts.saturating_add(1);
        t.last_error.clear();
        t.log_id = log_id.to_string();
    });
}

fn todos_counts(todos: &[TodoItem]) -> Value {
    let mut todo = 0u32;
    let mut running = 0u32;
    let mut ready = 0u32;
    let mut done = 0u32;
    let mut failed = 0u32;
    let mut selected = 0u32;
    let mut selected_ready = 0u32;
    let mut cats = std::collections::BTreeMap::<String, u32>::new();
    for t in todos {
        match t.status.as_str() {
            "running" => running += 1,
            "ready" => ready += 1,
            "done" => done += 1,
            "failed" => failed += 1,
            _ => todo += 1,
        }
        if t.selected && matches!(t.status.as_str(), "todo" | "failed") {
            selected += 1;
        }
        if t.selected && t.status == "ready" {
            selected_ready += 1;
        }
        let c = normalize_category(&t.category, &t.title, &t.summary, &t.features, &t.changes);
        *cats.entry(c).or_insert(0) += 1;
    }
    serde_json::json!({
        "all": todos.len(),
        "todo": todo,
        "running": running,
        "ready": ready,
        "done": done,
        "failed": failed,
        "selected": selected,
        "selectedReady": selected_ready,
        "categories": cats,
    })
}

pub fn todos_state(app: &AppHandle) -> Value {
    let todos = sorted_todos(&read_todos(app));
    let counts = todos_counts(&todos);
    serde_json::json!({
        "todos": todos,
        "counts": counts,
        "localOnly": true,
        "note": "更新待办只保存在本机应用数据目录，不进版本包、不上传 GitHub",
    })
}

/// 手动提一条迭代需求：不依赖自动嗅探，直接写入任务中心待办，由用户勾选后开始迭代。
/// 把用户一句需求里的多个问题 / 需求点拆出来，生成待办的描述与要点，
/// 避免「一句话两个问题」只被当成一个模糊标题。
fn requirement_points(text: &str) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let mut clauses: Vec<String> = Vec::new();
    for chunk in text.split(|c| matches!(c, '。' | '！' | '？' | '!' | '?' | '；' | ';' | '\n')) {
        let chunk = chunk.trim();
        if chunk.is_empty() {
            continue;
        }
        if chunk.contains('，') || chunk.contains(',') {
            for part in chunk.split(|c| c == '，' || c == ',') {
                let part = part.trim();
                if !part.is_empty() {
                    clauses.push(part.to_string());
                }
            }
        } else {
            clauses.push(chunk.to_string());
        }
    }
    if clauses.is_empty() {
        return Vec::new();
    }
    let markers = [
        "是不是", "是否", "有没有", "能不能", "可不可以", "要不要", "该不该", "怎么", "如何",
        "为什么", "为何", "哪些", "哪里", "多少", "行不行", "好不好", "吗", "呢", "优化空间",
        "改进空间", "问题",
    ];
    let is_question = |s: &str| markers.iter().any(|m| s.contains(m));
    let any_q = clauses.iter().any(|c| is_question(c));
    if !any_q {
        if clauses.len() < 2 {
            return Vec::new();
        }
        return clauses
            .into_iter()
            .filter(|c| c.chars().count() >= 2)
            .collect();
    }
    let mut out: Vec<String> = Vec::new();
    let mut context = String::new();
    for clause in clauses {
        if is_question(&clause) {
            let item = if context.is_empty() {
                clause
            } else {
                format!("{}：{}", context, clause)
            };
            out.push(item);
            context.clear();
        } else if out.is_empty() && context.is_empty() {
            context = clause;
        } else if clause.chars().count() >= 2 {
            out.push(clause);
        }
    }
    if out.is_empty() && !context.is_empty() {
        out.push(context);
    }
    out
}

fn analyze_manual_requirement(title: &str, summary: &str) -> (String, Vec<String>) {
    let source = if summary.trim().is_empty() || summary.trim() == title.trim() {
        title.trim()
    } else {
        summary.trim()
    };
    let points = requirement_points(source);
    if points.len() >= 2 {
        let summary = format!(
            "用户提出了 {} 个问题 / 需求点，请分别分析并给出方案：",
            points.len()
        );
        let features = points
            .iter()
            .enumerate()
            .map(|(i, p)| format!("问题 {}：{}", i + 1, p))
            .collect();
        return (summary, features);
    }
    if points.len() == 1 {
        return (format!("需求理解：{}", points[0]), vec![format!("问题 1：{}", points[0])]);
    }
    (summary.trim().to_string(), Vec::new())
}

fn parse_prepared_requirement(raw: &str) -> Option<(String, String, Vec<String>, String)> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end <= start {
        return None;
    }
    let v: Value = serde_json::from_str(&raw[start..=end]).ok()?;
    let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let summary = v.get("summary").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let features: Vec<String> = v
        .get("features")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    if title.is_empty() || (summary.is_empty() && features.is_empty()) {
        return None;
    }
    let category = normalize_category(
        v.get("category").and_then(|x| x.as_str()).unwrap_or("feature"),
        &title,
        &summary,
        &features,
        &[],
    );
    let summary = if summary.is_empty() { format!("需求：{}", title) } else { summary };
    Some((title, summary, features, category))
}

/// 调用本机 Claude 理解用户需求：拆出多个问题，生成待办描述 + 3~5 条解答 / 实现要点。
/// Claude 不可用或输出不合法时回退到本地规则，不阻断手动提需求。
pub fn prepare_manual_todo(
    app: &AppHandle,
    requirement: &str,
    project: Option<&str>,
) -> Result<Value, String> {
    let requirement = requirement.trim();
    if requirement.is_empty() {
        return Err("请先输入需求内容".into());
    }
    if requirement.chars().count() > 4000 {
        return Err("需求内容太长了，请控制在 4000 字以内".into());
    }
    let cfg = crate::config::load(app);
    let mut note = String::new();
    if let Ok(claude) = crate::claude_runner::find_claude(cfg.claude_bin.as_deref()) {
        let work_dir = detect_source_dir()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let spec_hint = project
            .map(std::path::Path::new)
            .filter(|p| p.is_dir())
            .map(|p| crate::spec::discover(p).summary)
            .unwrap_or_default();
        let prompt = format!(
            "你是 Forge 的需求分析助手。请理解下面这条用户需求，拆出其中的独立问题 / 需求点，并生成可直接执行的待办描述与解答要点。\n\n要求：\n1. 如果用户一句话里有多个独立问题（例如「是不是应该有数值卡」「整个流程有没有优化空间」），必须拆开分析，不要合并成一句。\n2. title：简短中文标题，20 字以内。\n3. summary：1~2 句说明用户真正要解决什么、目标是什么，不要只复述标题。\n4. features：3~5 条具体解答 / 实现要点，每条是可验收的行动或结果（例如「阻断项按期望 / 实际 / 证据三段式展开」），不要空话。\n5. category：feature / tool / bugfix / optimize 之一。\n6. 只输出 JSON，不要输出其他文字：\n{{\"title\":\"...\",\"summary\":\"...\",\"features\":[\"...\",\"...\"],\"category\":\"feature\"}}\n\n项目规范摘要：{}\n\n用户需求原文：\n{}",
            if spec_hint.is_empty() { "（未发现额外项目规范）" } else { spec_hint.as_str() },
            requirement
        );
        let out = crate::claude_runner::run_claude_text_once(
            &claude,
            cfg.model.as_deref(),
            &prompt,
            &work_dir,
            "需求理解",
            std::time::Duration::from_secs(75),
            &|_| {},
        );
        match out {
            Ok(raw) => {
                if let Some((title, summary, features, category)) = parse_prepared_requirement(&raw) {
                    return Ok(serde_json::json!({
                        "title": title,
                        "summary": summary,
                        "features": features,
                        "category": category,
                        "analyzed": true,
                        "source": "claude",
                        "note": "已由本机 Claude 理解需求并生成描述与解答要点",
                    }));
                }
                note = "Claude 返回格式无法解析，已按本地规则拆分".into();
            }
            Err(e) => {
                note = format!("Claude 分析不可用（{}），已按本地规则拆分", e);
            }
        }
    } else {
        note = "未检测到 Claude CLI，已按本地规则拆分".into();
    }
    let lines: Vec<&str> = requirement.lines().map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
    let title = lines.first().copied().unwrap_or(requirement).chars().take(120).collect::<String>();
    let summary_raw = if lines.len() > 1 { lines[1..].join("\n") } else { requirement.to_string() };
    let (summary, features) = analyze_manual_requirement(&title, &summary_raw);
    let category = normalize_category("feature", &title, &summary, &features, &[]);
    Ok(serde_json::json!({
        "title": title,
        "summary": summary,
        "features": features,
        "category": category,
        "analyzed": false,
        "source": "local",
        "note": note,
    }))
}

pub fn add_manual_todo(
    app: &AppHandle,
    title: &str,
    summary: &str,
    category: Option<&str>,
    project: Option<&str>,
    features: Option<&[String]>,
) -> Result<Value, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("请填写迭代需求标题（例如：修复导入项目时缺少 package.json 的提示）".into());
    }
    if title.chars().count() > 120 {
        return Err("标题太长了，请控制在 120 字以内，详细说明放到描述里".into());
    }
    let summary = summary.trim();
    let summary = if summary.is_empty() { title.to_string() } else { summary.to_string() };
    let features: Vec<String> = features
        .map(|list| {
            list.iter()
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .take(8)
                .collect()
        })
        .unwrap_or_default();
    let (summary, features) = if features.is_empty() {
        let (s, f) = analyze_manual_requirement(title, &summary);
        (s, f)
    } else {
        (summary, features)
    };
    let summary = summary.as_str();
    let mut todos = read_todos(app);
    if todos
        .iter()
        .any(|t| t.title.trim().eq_ignore_ascii_case(title))
    {
        return Err(format!("已有同名待办「{}」，请直接勾选它或换一个标题", title));
    }
    let now = now_ms();
    let base_id = format!("manual-{}", now);
    let mut id = base_id.clone();
    let mut k = 2;
    while todos.iter().any(|t| t.id == id) {
        id = format!("{}-{}", base_id, k);
        k += 1;
    }
    let category = normalize_category(
        category.unwrap_or("feature"),
        title,
        summary,
        &[],
        &[],
    );
    // 项目内需求：记录项目规范摘要，迭代实现时由 spec::wrap 注入完整项目规范。
    let spec_summary = project
        .map(std::path::Path::new)
        .filter(|p| p.is_dir())
        .map(|p| crate::spec::discover(p).summary)
        .unwrap_or_default();
    let source = if spec_summary.is_empty() {
        "手动提需求".to_string()
    } else {
        format!("手动提需求 · 项目规范：{}", spec_summary)
    };
    let todo = TodoItem {
        id,
        title: title.to_string(),
        summary: summary.to_string(),
        features,
        changes: Vec::new(),
        source,
        effort: "medium".into(),
        category,
        status: "todo".into(),
        selected: false,
        attempts: 0,
        last_error: String::new(),
        log_id: String::new(),
        created_at: now,
        updated_at: now,
        completed_at: None,
        new_version: String::new(),
        result: String::new(),
        build_status: "todo".into(),
        release_status: "todo".into(),
        ready_id: String::new(),
        installed: false,
    };
    todos.push(todo);
    save_todos(app, &todos)?;
    let state = todos_state(app);
    let _ = app.emit(TODOS_EVENT_NAME, &state);
    Ok(state)
}

pub fn todo_toggle(app: &AppHandle, id: &str, selected: bool) -> Result<Value, String> {
    let mut todos = read_todos(app);
    let Some(t) = todos.iter_mut().find(|t| t.id == id) else {
        return Err("找不到这条更新待办（可能已被移除）".into());
    };
    if !matches!(t.status.as_str(), "todo" | "failed" | "ready") {
        return Err("进行中或已办的待办不能更改勾选".into());
    }
    t.selected = selected;
    t.updated_at = now_ms();
    save_todos(app, &todos)?;
    let state = todos_state(app);
    let _ = app.emit(TODOS_EVENT_NAME, &state);
    Ok(state)
}

/// 从勾选顺序里挑出可排队的待办 id（去重，只接受 todo / failed）。
fn pick_queue_ids(todos: &[TodoItem], ids: &[String]) -> Vec<String> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for id in ids {
        if seen.iter().any(|s| s == id) {
            continue;
        }
        if todos
            .iter()
            .any(|t| &t.id == id && matches!(t.status.as_str(), "todo" | "failed"))
        {
            seen.push(id.clone());
            out.push(id.clone());
        }
    }
    out
}

/// 把勾选的待办排成 FIFO 队列。队列存在 SelfUpgradeState 里（会随 state.json 持久化），
/// 一次迭代只取队首一项；其他勾选项保持「待执行」。
fn enqueue_todos(app: &AppHandle, ids: &[String], picked: &[TodoItem]) {
    let mut ids: Vec<String> = ids.to_vec();
    ids.dedup();
    mutate(app, |st| {
        st.build_queue = ids;
        st.build_queue_total = picked.len();
    });
}

/// 推进一步队列：队首已经处理完（done / failed）后，把下一项设为当前迭代目标。
/// 返回是否还有下一项。由 worker_loop 在更新确认后调用，保证重启后也能继续排队。
fn advance_todo_queue(app: &AppHandle) -> bool {
    let cur = snapshot(app);
    if cur.build_queue.is_empty() {
        return false;
    }
    let todos = read_todos(app);
    let next = cur
        .build_queue
        .iter()
        .find(|id| todos.iter().any(|t| {
            &t.id == *id && matches!(t.status.as_str(), "todo" | "failed")
        }))
        .cloned();
    let Some(next_id) = next else {
        mutate(app, |st| {
            st.build_queue.clear();
            st.build_queue_total = 0;
        });
        return false;
    };
    let Some(t) = todos.iter().find(|t| t.id == next_id) else {
        return false;
    };
    let item = todo_to_upgrade_item(t);
    let now = now_ms();
    let run_id = format!("todo-{}-{}", now, &uuid::Uuid::new_v4().to_string()[..8]);
    mutate(app, |st| {
        st.build_queue.retain(|id| id != &next_id);
        st.items = vec![item];
        st.selected_ids = vec![next_id.clone()];
        st.phase = "implementing".into();
        st.build_running = true;
        st.build_current_id = run_id.clone();
        st.build_current_title = t.title.clone();
        st.proposal_id = run_id;
        st.detail.clear();
        st.error.clear();
        st.result.clear();
        st.message = if st.todo_queue.is_empty() {
            format!("正在本机实现队列最后一项「{}」…", t.title)
        } else {
            format!(
                "正在本机实现队列待办「{}」（剩余 {} 项）…",
                t.title,
                st.build_queue.len() + 1
            )
        };
        st.next_attempt_at = 0;
    });
    mark_todos_running(app, &[next_id], &cur.log_id);
    true
}

pub fn todo_start(app: &AppHandle, ids: &[String]) -> Result<SelfUpgradeState, String> {
    let cur = snapshot(app);
    if !cur.available {
        return Err("未检测到本地 Forge 源码目录，无法自我迭代".into());
    }
    if cur.build_running {
        let mut todos = read_todos(app);
        let extra = pick_queue_ids(&todos, ids);
        if extra.is_empty() {
            return Err("没有可加入构建队列的勾选待办".into());
        }
        for id in &extra {
            if let Some(t) = todos.iter_mut().find(|t| &t.id == id) {
                t.selected = true;
                t.updated_at = now_ms();
            }
        }
        save_todos(app, &todos)?;
        let _ = app.emit(TODOS_EVENT_NAME, todos_state(app));
        mutate(app, |st| {
            for id in &extra {
                if !st.build_queue.contains(id) {
                    st.build_queue.push(id.clone());
                }
            }
            st.build_queue_total = st.build_queue_total.max(st.build_queue.len() + 1);
        });
        return Ok(snapshot(app));
    }
    let Some(src) = detect_source_dir() else {
        return Err("未检测到本地 Forge 源码目录，无法自我迭代".into());
    };
    let mut todos = read_todos(app);
    let picked_ids = pick_queue_ids(&todos, ids);
    let mut picked: Vec<TodoItem> = Vec::new();
    for id in &picked_ids {
        if let Some(t) = todos.iter().find(|t| t.id == *id) {
            picked.push(t.clone());
        }
    }
    if picked.is_empty() {
        return Err("请先在待办清单中勾选至少一项「待办 / 失败」的功能".into());
    }
    let old_version = read_pkg_version(&src).unwrap_or_else(|| {
        if cur.old_version.trim().is_empty() {
            "0.0.0".into()
        } else {
            cur.old_version.clone()
        }
    });
    let now = now_ms();
    let first = picked[0].clone();
    let items: Vec<UpgradeItem> = vec![todo_to_upgrade_item(&first)];
    let root = logs_root(app)?;
    let log_id = new_upgrade_log_at(
        &root,
        &format!(
            "自我迭代 · {}（共 {} 项待办）",
            first.title,
            picked.len()
        ),
        &old_version,
        "用户在更新待办清单中勾选功能并点击开始迭代（逐项排队处理）",
    );
    let mut queued_ids: Vec<String> = picked.iter().map(|t| t.id.clone()).collect();
    let first_id = queued_ids.remove(0);
    let mut sel_text = format!(
        "用户从更新待办清单勾选 {} 项并开始自我迭代（逐项排队、一次只处理一项；目标基线 v{}；只在本机改代码并构建，不上传 GitHub）：\n",
        picked.len(),
        old_version
    );
    let cat_label = |c: &str| match c {
        "tool" => "工具",
        "bugfix" => "Bug 修复",
        "optimize" => "优化",
        _ => "新功能",
    };
    for (i, t) in picked.iter().enumerate() {
        sel_text.push_str(&format!(
            "{}. [{}] {}：{}{}\n",
            i + 1,
            cat_label(&normalize_category(&t.category, &t.title, &t.summary, &t.features, &t.changes)),
            t.title,
            t.summary,
            if i == 0 { "（本次先处理）" } else { "（排队中）" }
        ));
    }
    append_log_event(app, &log_id, "select", "selection", &sel_text);
    update_log_meta(app, &log_id, |m| {
        m.status = "implementing".into();
        m.summary = truncate(&format!("本次处理「{}」（共 {} 项）", first.title, picked.len()), 240);
    });
    // 只有队首进入 running；其余勾选待办保持 todo，但记录 log_id 便于追溯。
    for t in todos.iter_mut() {
        if t.id == first_id {
            t.status = "running".into();
            t.selected = true;
            t.attempts = t.attempts.saturating_add(1);
            t.last_error.clear();
            t.log_id = log_id.clone();
            t.updated_at = now;
        } else if queued_ids.iter().any(|id| id == &t.id) {
            t.selected = true;
            t.log_id = log_id.clone();
            t.updated_at = now;
        }
    }
    save_todos(app, &todos)?;
    let _ = app.emit(TODOS_EVENT_NAME, todos_state(app));
    enqueue_todos(app, &queued_ids, &picked[1..]);
    let total = picked.len();
    let queue_len = queued_ids.len();
    let st = mutate(app, |st| {
        st.build_running = true;
        st.build_current_id = format!("todo-{}-{}", now, &uuid::Uuid::new_v4().to_string()[..8]);
        st.build_queue_total = picked.len();
        st.build_queue_done = 0;
        st.build_current_title = first.title.clone();
        st.items = items;
        st.selected_ids = vec![first_id];
        st.proposal_id = format!("todo-{}-{}", now, &uuid::Uuid::new_v4().to_string()[..8]);
        st.old_version = old_version;
        st.new_version.clear();
        st.bundle_path.clear();
        st.intro.clear();
        st.result.clear();
        st.error.clear();
        st.detail.clear();
        st.log_id = log_id;
        st.resume_log_id.clear();
        st.sniff_reason.clear();
        st.message = if queue_len == 0 {
            format!("正在本机实现「{}」（本地修改代码，不会上传 GitHub）…", first.title)
        } else {
            format!(
                "正在本机实现「{}」（队列第 1 / {} 项；一次只处理一项）…",
                first.title, total
            )
        };
        st.next_attempt_at = 0;
    });
    {
        let app2 = app.clone();
        std::thread::spawn(move || run_build_queue(&app2));
    }
    Ok(st)
}

pub fn todo_retry(app: &AppHandle, id: &str) -> Result<SelfUpgradeState, String> {
    let cur = snapshot(app);
    let todos = read_todos(app);
    let Some(t) = todos.iter().find(|t| t.id == id) else {
        return Err("找不到这条待办".into());
    };
    if t.status != "failed" {
        return Err("只有失败的待办可以重新推进".into());
    }
    let old_log = t.log_id.clone();
    append_log_event(
        app,
        &old_log,
        "select",
        "decision",
        &format!("用户点击「重新推进」失败待办「{}」；将开始新的本地迭代尝试", t.title),
    );
    update_log_meta(app, &old_log, |m| {
        m.status = "retried".into();
    });
    todo_start(app, &[id.to_string()])
}

/// 判断一条失败日志是否可「重新推进」。
/// 应用退出中断后 init() 会把 running 日志改写成 error，这里统一按 status 判定，
/// 避免日志查看器按钮与后端回执不一致（上一轮失败的根因）。
pub fn retry_eligible_log_status(status: &str) -> bool {
    status == "error"
}

/// 日志查看器里的「重新推进」：有失败待办则重试这些待办；否则视为嗅探失败，复用这条日志重新嗅探。
pub fn retry_log(app: &AppHandle, log_id: &str) -> Result<SelfUpgradeState, String> {
    let root = logs_root(app)?;
    let (meta, _events) = read_log_at(&root, log_id)?;
    if !retry_eligible_log_status(&meta.status) {
        return Err("只有失败的日志可以重新推进".into());
    }
    let todos = read_todos(app);
    let failed_ids: Vec<String> = todos
        .iter()
        .filter(|t| t.log_id == log_id && t.status == "failed")
        .map(|t| t.id.clone())
        .collect();
    if !failed_ids.is_empty() {
        update_log_meta(app, log_id, |m| {
            m.status = "retried".into();
        });
        append_log_event(
            app,
            log_id,
            "select",
            "decision",
            &format!(
                "用户从日志中点击「重新推进」：重试 {} 项失败待办",
                failed_ids.len()
            ),
        );
        return todo_start(app, &failed_ids);
    }
    let cur = snapshot(app);
    if !cur.available {
        return Err("未检测到本地 Forge 源码目录，无法重新嗅探".into());
    }
    if matches!(
        cur.phase.as_str(),
        "sniffing" | "implementing" | "building" | "updating"
    ) {
        return Err(crate::upgrade_state::busy_message(&cur.phase, "重试嗅探"));
    }
    update_log_meta(app, log_id, |m| {
        m.status = "running".into();
        m.summary = "用户点击重新推进，准备重试嗅探".into();
    });
    append_log_event(
        app,
        log_id,
        "sniff",
        "reason",
        "用户点击「重新推进」：重试上次失败的嗅探，并继续写入本条日志。",
    );
    let st = mutate(app, |st| {
        st.enabled = true;
        st.phase = "idle".into();
        st.detail.clear();
        st.error.clear();
        st.items.clear();
        st.selected_ids.clear();
        st.proposal_id.clear();
        st.new_version.clear();
        st.bundle_path.clear();
        st.intro.clear();
        st.result.clear();
        st.log_id.clear();
        st.resume_log_id = log_id.to_string();
        st.sniff_reason = "用户在日志中点击「重新推进」（重试上次失败的嗅探）".into();
        st.message = "准备重新嗅探新技术 / 新功能…".into();
        st.next_attempt_at = 0;
    });
    Ok(st)
}

// ---------- 本地嗅探 / 自升级详细日志（只存本机，不进版本包，不上传 GitHub） ----------

const MAX_LOGS: usize = 60;
const LOG_TEXT_LIMIT: usize = 20000;

fn logs_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法获取应用数据目录：{}", e))?
        .join("self-upgrade")
        .join("logs");
    fs::create_dir_all(&dir).map_err(|e| format!("创建嗅探日志目录失败：{}", e))?;
    Ok(dir)
}

fn valid_log_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn meta_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{}.meta.json", id))
}

fn events_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{}.jsonl", id))
}

fn write_log_meta_at(root: &Path, meta: &UpgradeLogMeta) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| format!("创建日志目录失败：{}", e))?;
    let json = serde_json::to_string_pretty(meta).map_err(|e| format!("序列化日志元信息失败：{}", e))?;
    fs::write(meta_path(root, &meta.id), json).map_err(|e| format!("写入日志元信息失败：{}", e))
}

fn read_log_meta_at(root: &Path, id: &str) -> Option<UpgradeLogMeta> {
    let text = fs::read_to_string(meta_path(root, id)).ok()?;
    serde_json::from_str::<UpgradeLogMeta>(&text).ok()
}

fn list_logs_at(root: &Path) -> Vec<UpgradeLogMeta> {
    let mut out: Vec<UpgradeLogMeta> = Vec::new();
    let Ok(rd) = fs::read_dir(root) else {
        return out;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(id) = name.strip_suffix(".meta.json") else {
            continue;
        };
        if !valid_log_id(id) {
            continue;
        }
        if let Some(meta) = read_log_meta_at(root, id) {
            out.push(meta);
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.updated_at.cmp(&a.updated_at)));
    out
}

fn prune_logs_at(root: &Path, keep: usize) {
    let logs = list_logs_at(root);
    if logs.len() <= keep {
        return;
    }
    for meta in logs.into_iter().skip(keep) {
        let _ = fs::remove_file(meta_path(root, &meta.id));
        let _ = fs::remove_file(events_path(root, &meta.id));
    }
}

fn append_log_event_at(
    root: &Path,
    id: &str,
    phase: &str,
    kind: &str,
    text: &str,
) -> Result<(), String> {
    if !valid_log_id(id) {
        return Err("日志 ID 不合法".into());
    }
    let clean = truncate(text, LOG_TEXT_LIMIT);
    if clean.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(root).map_err(|e| format!("创建日志目录失败：{}", e))?;
    let event = LogEvent {
        at: now_ms(),
        phase: phase.to_string(),
        kind: kind.to_string(),
        text: clean,
    };
    let line = serde_json::to_string(&event).map_err(|e| format!("序列化日志事件失败：{}", e))?;
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(events_path(root, id))
            .map_err(|e| format!("写入日志事件失败：{}", e))?;
        writeln!(f, "{}", line).map_err(|e| format!("写入日志事件失败：{}", e))?;
    }
    let mut meta = read_log_meta_at(root, id).unwrap_or_else(|| UpgradeLogMeta {
        id: id.to_string(),
        title: "自升级记录".into(),
        status: "running".into(),
        created_at: event.at,
        ..Default::default()
    });
    meta.updated_at = event.at;
    meta.event_count = meta.event_count.saturating_add(1);
    write_log_meta_at(root, &meta)?;
    Ok(())
}

fn read_log_at(root: &Path, id: &str) -> Result<(UpgradeLogMeta, Vec<LogEvent>), String> {
    if !valid_log_id(id) {
        return Err("日志 ID 不合法".into());
    }
    let meta = read_log_meta_at(root, id).ok_or_else(|| "找不到这条嗅探日志（可能已被清理）".to_string())?;
    let events = fs::read_to_string(events_path(root, id))
        .map(|text| {
            text.lines()
                .filter_map(|l| serde_json::from_str::<LogEvent>(l.trim()).ok())
                .collect()
        })
        .unwrap_or_default();
    Ok((meta, events))
}

fn update_log_meta_at<F: FnOnce(&mut UpgradeLogMeta)>(
    root: &Path,
    id: &str,
    f: F,
) {
    if !valid_log_id(id) {
        return;
    }
    let Some(mut meta) = read_log_meta_at(root, id) else {
        return;
    };
    f(&mut meta);
    meta.updated_at = now_ms();
    let _ = write_log_meta_at(root, &meta);
}

fn new_upgrade_log_at(root: &Path, title: &str, old_version: &str, reason: &str) -> String {
    let now = now_ms();
    let id = format!("log-{}-{}", now, &uuid::Uuid::new_v4().to_string()[..8]);
    let meta = UpgradeLogMeta {
        id: id.clone(),
        title: title.to_string(),
        status: "running".into(),
        summary: truncate(reason, 240),
        old_version: old_version.to_string(),
        new_version: String::new(),
        created_at: now,
        updated_at: now,
        event_count: 0,
    };
    let _ = write_log_meta_at(root, &meta);
    let _ = fs::write(events_path(root, &id), "");
    prune_logs_at(root, MAX_LOGS);
    id
}

/// 追加一条本地过程日志（不落仓库、不进版本包、不上传）。
pub fn append_log_event(app: &AppHandle, id: &str, phase: &str, kind: &str, text: &str) {
    if id.trim().is_empty() {
        return;
    }
    if let Ok(root) = logs_root(app) {
        let _ = append_log_event_at(&root, id, phase, kind, text);
    }
}

fn update_log_meta(app: &AppHandle, id: &str, f: impl FnOnce(&mut UpgradeLogMeta)) {
    if id.trim().is_empty() {
        return;
    }
    if let Ok(root) = logs_root(app) {
        update_log_meta_at(&root, id, f);
    }
}

/// 让前端/日志查看器实时看到某条日志里的最新一行进展（也写入日志）。
fn log_live(app: &AppHandle, log_id: &str, phase: &str, kind: &str, text: &str) {
    append_log_event(app, log_id, phase, kind, text);
    if !text.trim().is_empty() {
        set_live_detail(app, text);
    }
}

fn log_event_description_inline(e: &crate::claude_runner::StreamEvent) -> Option<(String, String)> {
    use crate::claude_runner::StreamEvent;
    match e {
        StreamEvent::Init { model, .. } => {
            if model.trim().is_empty() {
                None
            } else {
                Some(("system".into(), format!("模型会话初始化：{}", model)))
            }
        }
        StreamEvent::Notice { message } => Some(("notice".into(), message.clone())),
        StreamEvent::Thinking { text } => Some(("thinking".into(), text.clone())),
        StreamEvent::Text { text } => Some(("text".into(), text.clone())),
        StreamEvent::Tool { name, input } => Some((
            "tool".into(),
            format!("调用工具：{}\n参数：{}", name, truncate(input, 4000)),
        )),
        StreamEvent::Result { text, is_error, .. } => {
            if text.trim().is_empty() {
                None
            } else if *is_error {
                Some(("error".into(), format!("本轮返回错误：{}", text)))
            } else {
                Some(("result".into(), format!("本轮最终回复：{}", text)))
            }
        }
        StreamEvent::Usage { .. } => None,
        StreamEvent::Error { message } => Some(("error".into(), message.clone())),
    }
}

/// 列出所有本地嗅探日志（最新在前）。
pub fn list_logs(app: &AppHandle) -> Value {
    let root = match logs_root(app) {
        Ok(r) => r,
        Err(e) => {
            return serde_json::json!({ "logs": [], "dir": "", "error": e, "localOnly": true });
        }
    };
    let logs = list_logs_at(&root);
    serde_json::json!({
        "logs": logs,
        "dir": root.to_string_lossy().to_string(),
        "localOnly": true,
        "note": "日志只保存在本机应用数据目录，不进版本包、不上传 GitHub",
    })
}

/// 读取某条本地嗅探 / 迭代日志的完整过程。
pub fn read_log(app: &AppHandle, id: &str) -> Result<Value, String> {
    let root = logs_root(app)?;
    let (meta, events) = read_log_at(&root, id)?;
    Ok(serde_json::json!({
        "meta": meta,
        "events": events,
        "dir": root.to_string_lossy().to_string(),
        "localOnly": true,
    }))
}

// ---------- Tauri 命令实现 ----------

pub fn set_enabled(app: &AppHandle, enabled: bool) -> Result<SelfUpgradeState, String> {
    if enabled {
        let src = detect_source_dir().ok_or_else(|| {
            "未检测到本地 Forge 源码目录：自升级只支持在本机源码仓库中运行（不会从 GitHub 下载或上传）"
                .to_string()
        })?;
        let mut cfg = crate::config::load(app);
        cfg.self_upgrade = Some(true);
        crate::config::save(app, &cfg)?;
        let state = mutate(app, |st| {
            refresh_derived(st);
            st.source_dir = src.to_string_lossy().to_string();
            st.available = true;
            apply_enable(st, now_ms());
        });
        return Ok(state);
    }
    // 关闭嗅探：只停止嗅探线。构建线与发布线完全不受影响。
    let was_sniffing = {
        let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        g.phase == "sniffing"
    };
    if was_sniffing {
        crate::busy::global().stop_task("sniff", "local");
    }
    let mut cfg = crate::config::load(app);
    cfg.self_upgrade = Some(false);
    crate::config::save(app, &cfg)?;
    Ok(mutate(app, |st| apply_disable(st)))
}

pub fn sniff_now(app: &AppHandle) -> Result<SelfUpgradeState, String> {
    let cur = snapshot(app);
    if !cur.enabled {
        return Err("请先开启自升级开关".into());
    }
    if !cur.available {
        return Err("未检测到本地 Forge 源码目录，无法嗅探自升级".into());
    }
    match cur.phase.as_str() {
        "pending_update" => return Err("新版本已构建就绪，请先确认更新".into()),
        "sniffing" | "implementing" | "building" => {
            return Err(crate::upgrade_state::busy_message(&cur.phase, "立即嗅探"))
        }
        _ => {}
    }
    Ok(mutate(app, |st| {
        st.phase = "idle".into();
        st.error.clear();
        st.detail.clear();
        st.message = "准备嗅探新技术 / 新功能…".into();
        st.sniff_reason = "用户点击「立即嗅探」".into();
        st.next_attempt_at = 0;
    }))
}

pub fn confirm(app: &AppHandle, selected_ids: &[String]) -> Result<SelfUpgradeState, String> {
    let cur = snapshot(app);
    if !cur.enabled {
        return Err("请先开启自升级开关".into());
    }
    let mut err: Option<String> = None;
    let st = mutate(app, |st| {
        if let Err(e) = apply_confirm(st, selected_ids) {
            err = Some(e);
        }
    });
    if let Some(e) = err {
        // 状态没变也把条件修改还原：apply_confirm 只在成功时修改
        return Err(e);
    }
    let picked = selected_items(&st);
    let mut text = format!(
        "用户确认自我迭代：勾选了 {}/{} 项候选（仅在本机修改源码并构建，不上传 GitHub）\n",
        picked.len(),
        st.items.len()
    );
    for (i, it) in picked.iter().enumerate() {
        text.push_str(&format!(
            "{}. {}：{}\n   新功能点：{}\n   预计改动：{}\n",
            i + 1,
            it.title,
            it.summary,
            if it.features.is_empty() { "（未列出）".into() } else { it.features.join("；") },
            if it.changes.is_empty() { "（未列出）".into() } else { it.changes.join("；") },
        ));
    }
    append_log_event(app, &st.log_id, "select", "selection", &text);
    mark_todos_running(app, &st.selected_ids, &st.log_id);
    update_log_meta(app, &st.log_id, |m| {
        m.status = "implementing".into();
        m.summary = truncate(&format!("用户已确认 {} 项：{}", picked.len(), picked.iter().map(|x| x.title.clone()).collect::<Vec<_>>().join("、")), 240);
    });
    Ok(st)
}

pub fn dismiss(app: &AppHandle) -> Result<SelfUpgradeState, String> {
    let cur = snapshot(app);
    if cur.phase != "pending_confirm" {
        return Err("当前没有等待确认的自升级候选".into());
    }
    let st = mutate(app, |st| apply_dismiss(st, now_ms()));
    append_log_event(
        app,
        &cur.log_id,
        "select",
        "decision",
        "用户选择：暂不迭代本次候选（未修改源码，稍后继续嗅探）",
    );
    update_log_meta(app, &cur.log_id, |m| {
        m.status = "dismissed".into();
        if m.summary.trim().is_empty() {
            m.summary = "用户跳过本次候选".into();
        }
    });
    Ok(st)
}

/// 取消正在运行的自升级任务：终止其 Claude 子进程并置失败状态。
/// 只结束由 Forge 登记、且 kind = self-upgrade 的进程，不影响用户其他 Claude 会话。
pub fn cancel(app: &AppHandle) -> Result<(), String> {
    let st = snapshot(app);
    if !matches!(st.phase.as_str(), "sniffing" | "implementing" | "building" | "updating") {
        return Err("当前没有运行中的自升级任务，不需要取消".into());
    }
    let phase = st.phase.clone();
    // 先停子进程，再改状态；`mutate` 内部会在释放 state_lock 后结束重启锁，
    // 允许 `restart_app` 回调 `append_log_event` / `snapshot()` 重新读取状态。
    if phase == "sniffing" {
        crate::busy::global().stop_task("sniff", "local");
    } else {
        crate::busy::global().stop_task("build", "local");
    }
    mutate(app, |st| {
        st.phase = "error".into();
        st.error = "用户取消了自升级任务".into();
        st.message = "自升级已取消，可重新发起或强制重启".into();
    });
    append_log_event(app, &st.log_id, &phase, "info", "用户取消自升级任务");
    Ok(())
}

/// 执行本机重启（队列 / 强制重启的最终一步）。
/// 安装脚本本身会 `open -a Forge`，这里再调用一次以覆盖「包已替换但旧进程仍在」的情况。
pub fn restart_app(app: &AppHandle, reason: Option<String>) -> Result<(), String> {
    let dest = install_dest();
    if cfg!(target_os = "macos") && dest.exists() {
        let status = Command::new("open")
            .arg("-a")
            .arg(&dest)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if let Err(e) = status {
            return Err(format!("启动新版本失败：{}（请手动打开 /Applications/Forge.app）", e));
        }
    }
    let reason = reason.unwrap_or_else(|| "用户确认重启 Forge".into());
    append_log_event(app, &snapshot(app).log_id, "update", "info", &reason);
    // 退出由前端 quit_app 完成（保留未保存配置的清理逻辑）；这里只负责拉起新实例。
    Ok(())
}

/// 供重启状态机读取阶段名（无用枚举，保持 phase 字符串兼容）。
pub fn active_phase(app: &AppHandle) -> String {
    snapshot(app).phase
}

fn mark_ready_releasing(app: &AppHandle, ids: &[String], log_id: &str) {
    mark_todos_for_ids(app, ids, |t| {
        t.release_status = "running".into();
        t.log_id = log_id.to_string();
        t.selected = true;
    });
}

fn mark_ready_release_failed(app: &AppHandle, ids: &[String], err: &str) {
    let msg = truncate(err, 400);
    mark_todos_for_ids(app, ids, |t| {
        t.release_status = "failed".into();
        t.last_error = msg.clone();
        t.selected = true;
    });
}

pub fn install_update(app: &AppHandle, id: Option<&str>) -> Result<SelfUpgradeState, String> {
    if !cfg!(target_os = "macos") {
        return Err("本机自升级目前仅支持 macOS（本地构建并替换 Forge.app）".into());
    }
    let updates = read_updates(app);
    let selected = if let Some(want) = id.filter(|s| !s.trim().is_empty()) {
        updates
            .iter()
            .find(|u| u.id == want)
            .cloned()
            .ok_or_else(|| "找不到这条待确认更新，请刷新任务中心后重试".to_string())?
    } else {
        // 兼容旧入口：没有传 id 时安装最近一次未安装的构建。
        updates
            .iter()
            .find(|u| !u.installed)
            .cloned()
            .ok_or_else(|| "没有待确认的本地构建，请先完成一次迭代".to_string())?
    };
    if selected.installed {
        return Err("这条更新已经安装过了，请选择另一条".into());
    }
    if selected.bundle_path.trim().is_empty() || !Path::new(&selected.bundle_path).is_dir() {
        return Err("这条更新对应的本地构建产物不存在，请重新迭代该项".into());
    }
    let dest = install_dest();
    let script = build_install_script(Path::new(&selected.bundle_path), &dest);
    let root = app_data_root(app).ok_or_else(|| "无法获取应用数据目录".to_string())?;
    fs::create_dir_all(&root).map_err(|e| format!("创建自升级目录失败：{}", e))?;
    let script_path = root.join("install.sh");
    fs::write(&script_path, script).map_err(|e| format!("写入本地安装脚本失败：{}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755));
    }
    let log_path = root.join("install.log");
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("打开安装日志失败：{}", e))?;
    let log2 = log.try_clone().map_err(|e| format!("复制安装日志句柄失败：{}", e))?;
    Command::new("/bin/bash")
        .arg(&script_path)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log2))
        .spawn()
        .map_err(|e| format!("启动本地安装脚本失败：{}", e))?;
    let log_id = selected.log_id.clone();
    append_log_event(
        app,
        &log_id,
        "update",
        "update",
        &format!(
            "用户确认更新版本：v{} → v{}（{}）。将只在本机替换 {} 并重启，不执行 git push、不上传 GitHub / Gitee。\n待替换包：{}\n本地安装脚本：{}",
            selected.old_version, selected.new_version, selected.title,
            dest.to_string_lossy(), selected.bundle_path, script_path.to_string_lossy()
        ),
    );
    update_log_meta(app, &log_id, |m| {
        m.status = "updating".into();
        m.new_version = selected.new_version.clone();
    });
    let mut updates = read_updates(app);
    if let Some(u) = updates.iter_mut().find(|u| u.id == selected.id) {
        u.installed = true;
        u.installed_at = Some(now_ms());
    }
    let _ = save_updates(app, &updates);
    emit_updates(app);
    let st = mutate(app, |st| {
        st.phase = "updating".into();
        st.detail.clear();
        st.error.clear();
        st.message = format!(
            "正在本机替换为 v{} 并重启（不会上传 GitHub）…",
            selected.new_version
        );
    });
    Ok(st)
}

/// 发布流水线：对勾选的「待发布」项统一生成版本号、本地构建并安装。
/// 与嗅探/构建流水线共用 `phase` 只是给单一状态哨兵用；真正的业务状态在 todos.json 的
/// build_status / release_status 中，发布失败不会把待办打回失败队列。
pub fn release_ready(app: &AppHandle, ids: &[String]) -> Result<SelfUpgradeState, String> {
    if !cfg!(target_os = "macos") {
        return Err("本机自升级目前仅支持 macOS（本地构建并替换 Forge.app）".into());
    }
    let cur = snapshot(app);
    if cur.release_running || !RELEASE_BUSY.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        return Err("发布流水线正在运行，请不要重复点击".into());
    }
    let mut todos = read_todos(app);
    let picked: Vec<TodoItem> = todos.iter()
        .filter(|t| ids.iter().any(|id| id == &t.id) && t.status == "ready" && t.release_status == "todo")
        .cloned()
        .collect();
    if picked.is_empty() {
        return Err("请先勾选至少一项「待发布」项".into());
    }
    let src = detect_source_dir().ok_or_else(|| "未检测到本地 Forge 源码目录，无法发布".to_string())?;
    let old_version = read_pkg_version(&src).unwrap_or_else(|| "0.0.0".into());
    let root = logs_root(app)?;
    let log_id = new_upgrade_log_at(
        &root,
        &format!("发布 · {} 项待发布（共 {} 项）", picked.len(), picked.len()),
        &old_version,
        "用户在任务中心「待发布」勾选后启动发布（此时才生成版本号并本地构建）",
    );
    let items: Vec<UpgradeItem> = picked.iter().map(todo_to_upgrade_item).collect();
    append_log_event(app, &log_id, "release", "select", &format!(
        "用户启动发布，勾选 {} 项待发布内容：\n{}",
        picked.len(),
        picked.iter().enumerate().map(|(i, t)| format!("{}. {}", i + 1, t.title)).collect::<Vec<_>>().join("\n")
    ));
    let picked_ids: Vec<String> = picked.iter().map(|t| t.id.clone()).collect();
    mark_ready_releasing(app, &picked_ids, &log_id);
    let new_version = match ensure_version(&src, &old_version, &items) {
        Ok(v) => v,
        Err(e) => {
            mark_ready_release_failed(app, &picked_ids, &e);
            RELEASE_BUSY.store(false, Ordering::SeqCst);
            return Err(format!("发布时生成版本号失败：{}", e));
        }
    };
    let bundle = match build_local_bundle(app, &log_id, &src, &new_version) {
        Ok(b) => b,
        Err(e) => {
            mark_ready_release_failed(app, &picked_ids, &e);
            RELEASE_BUSY.store(false, Ordering::SeqCst);
            return Err(format!("发布时本地构建失败：{}", e));
        }
    };
    let bundle_str = bundle.to_string_lossy().to_string();
    let release_msg = format!(
        "feat: 自升级发布 v{}（{}）",
        new_version,
        picked.iter().map(|t| t.title.as_str()).collect::<Vec<_>>().join("、")
    );
    let script = build_release_install_script(
        &bundle,
        &install_dest(),
        &src,
        &new_version,
        &release_msg,
    );
    let data_root = app_data_root(app).ok_or_else(|| "无法获取应用数据目录".to_string())?;
    let script_path = data_root.join("install.sh");
    fs::write(&script_path, script).map_err(|e| format!("写入本地安装脚本失败：{}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755));
    }
    let log_path = data_root.join("install.log");
    let log = fs::OpenOptions::new().create(true).append(true).open(&log_path)
        .map_err(|e| format!("打开安装日志失败：{}", e))?;
    let log2 = log.try_clone().map_err(|e| format!("复制安装日志句柄失败：{}", e))?;
    Command::new("/bin/bash").arg(&script_path)
        .stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::from(log2))
        .spawn().map_err(|e| format!("启动本地安装脚本失败：{}", e))?;
    append_log_event(app, &log_id, "release", "update", &format!(
        "发布完成：v{} → v{}；先本地替换 {} 并重启，再提交推送 git/tag。\n产物：{}",
        old_version, new_version, install_dest().to_string_lossy(), bundle_str
    ));
    mark_todos_released(app, &picked_ids, &new_version, &bundle_str);
    let st = mutate(app, |st| {
        st.release_running = true;
        st.message = format!("正在先更新本地到 v{}，再发布 git…", new_version);
        st.detail.clear();
        st.error.clear();
    });
    Ok(st)
}

// ---------- 后台工作线程 ----------

fn worker_loop(app: AppHandle) {
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let (enabled, phase, due) = {
            let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
            (g.enabled, g.phase.clone(), now_ms() >= g.next_attempt_at)
        };
        if phase == "updating" {
            continue;
        }
        if !enabled {
            continue;
        }
        if phase == "idle" && due {
            let src = match detect_source_dir() {
                Some(s) => s,
                None => {
                    mutate(&app, |st| {
                        st.phase = "error".into();
                        st.error = "未检测到本地 Forge 源码目录，无法自升级".into();
                        st.message = "自升级不可用：找不到本地源码".into();
                    });
                    continue;
                }
            };
            let (old_ver, reason, resume_log) = {
                let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
                let r = if g.sniff_reason.trim().is_empty() {
                    "自升级已开启，后台定时持续嗅探".to_string()
                } else {
                    g.sniff_reason.clone()
                };
                (
                    read_pkg_version(&src).unwrap_or_default(),
                    r,
                    g.resume_log_id.clone(),
                )
            };
            let title = if old_ver.is_empty() {
                "嗅探记录".to_string()
            } else {
                format!("嗅探记录 · v{}", old_ver)
            };
            let log_id = if !resume_log.trim().is_empty() {
                let id = resume_log;
                update_log_meta(&app, &id, |m| {
                    m.status = "running".into();
                    m.summary = truncate(&reason, 240);
                });
                id
            } else {
                logs_root(&app)
                    .map(|root| new_upgrade_log_at(&root, &title, &old_ver, &reason))
                    .unwrap_or_default()
            };
            let bug_total = read_bugs(&app).len();
            let wheel_total = read_wheels(&app).len();
            let (bugs_summary, wheels_summary) = insight_context_lines(&app);
            append_log_event(
                &app,
                &log_id,
                "sniff",
                "reason",
                &format!(
                    "触发原因：{}\n当前版本：v{}\n本地 bug 记录：{} 条（收集默认开启，仅本机）\n本机沉淀的优秀轮子：{} 个（默认开启，仅本机）\n每次嗅探只在本机进行，不读取也不上传 GitHub",
                    reason,
                    if old_ver.is_empty() { "未知" } else { &old_ver },
                    bug_total,
                    wheel_total
                ),
            );
            append_log_event(
                &app,
                &log_id,
                "sniff",
                "context",
                &format!(
                    "本次交给嗅探模型参考的本地上下文：\n【本地 bug 记录（最近）】\n{}\n【本机优秀轮子（最近）】\n{}",
                    bugs_summary, wheels_summary
                ),
            );
            let st = mutate(&app, |st| {
                refresh_derived(st);
                st.source_dir = src.to_string_lossy().to_string();
                st.available = true;
                st.log_id = log_id.clone();
                st.sniff_reason.clear();
                st.resume_log_id.clear();
                st.phase = "sniffing".into();
                st.detail.clear();
                st.error.clear();
                st.message = "正在嗅探新技术 / 新功能…".into();
            });
            if st.phase == "sniffing" && st.enabled {
                run_sniff_phase(&app, &src, &log_id);
            }
        }
    }
}

fn spawn_watchdog(
    app: AppHandle,
    phase: &'static str,
    proposal_id: &str,
    secs: u64,
    label: &'static str,
) {
    let pid = proposal_id.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(secs));
        let hit = {
            let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
            g.enabled
                && g.phase == phase
                && (pid.is_empty() || g.proposal_id == pid)
        };
        if !hit {
            return;
        }
        let err_msg = format!(
            "{}超时（超过 {} 分钟），已停止。可在更新待办中对该项点「重新推进」重试，或关闭自升级",
            label,
            secs / 60
        );
        let (active_ids, log_id) = {
            let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
            if g.enabled && g.phase == phase {
                (g.selected_ids.clone(), g.log_id.clone())
            } else {
                (Vec::new(), String::new())
            }
        };
        if phase == "sniffing" {
            crate::busy::global().stop_task("sniff", "local");
        } else {
            crate::busy::global().stop_task("build", "local");
        }
        if !active_ids.is_empty() {
            mark_todos_failed(&app, &active_ids, &err_msg);
        }
        if !log_id.is_empty() {
            let log_phase = if phase == "sniffing" { "sniff" } else { "implement" };
            append_log_event(&app, &log_id, log_phase, "error", &err_msg);
            update_log_meta(&app, &log_id, |m| {
                m.status = "error".into();
                m.summary = truncate(&err_msg, 240);
            });
        }
        let has_queue = {
            let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
            !g.build_queue.is_empty()
        };
        mutate_if(
            &app,
            |st| st.phase == phase,
            |st| {
                if has_queue && phase == "implementing" {
                    apply_batch_failure(st, now_ms(), &err_msg, &active_ids);
                } else {
                    st.phase = "error".into();
                    st.detail.clear();
                    st.error = err_msg.clone();
                    st.message = format!("{}超时", label);
                    st.next_attempt_at = now_ms() + 5000;
                }
            },
        );
    });
}

/// 队列项失败后的状态收敛：不留 30 分钟冷却，直接回到 idle 并标记
/// `__todo_queue__`，让 worker 立即推进下一项；失败项本身已经在 todos.json 里标记为 failed。
fn apply_batch_failure(st: &mut SelfUpgradeState, now: u64, msg: &str, failed_ids: &[String]) {
    st.error = truncate(msg, 1200);
    st.message = if st.build_queue.is_empty() {
        "本项失败，队列已清空；可在「失败 & 取消」中重新推进失败项".into()
    } else {
        format!(
            "本项失败，已记录原因，正在继续队列剩余 {} 项；失败项可在「失败 & 取消」中重新推进",
            st.build_queue.len()
        )
    };
    st.detail.clear();
    st.result.clear();
    st.items.clear();
    st.selected_ids.clear();
    st.log_id.clear();
    st.build_running = false;
    st.build_current_id.clear();
    st.build_queue_done = st.build_queue_done.saturating_add(1);
    st.next_attempt_at = now + 500;
    let _ = failed_ids;
}

fn finish_error_if(app: &AppHandle, phase: &'static str, msg: String) {
    let (active_ids, has_queue) = {
        let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        (
            if g.build_running && phase == "implementing" {
                g.selected_ids.clone()
            } else {
                Vec::new()
            },
            !g.build_queue.is_empty(),
        )
    };
    if !active_ids.is_empty() {
        mark_todos_failed(app, &active_ids, &msg);
    }
    if has_queue && phase == "implementing" {
        mutate(app, |st| apply_batch_failure(st, now_ms(), &msg, &active_ids));
        return;
    }
    mutate_if(app, |st| st.phase == phase, |st| {
        st.phase = "error".into();
        st.error = truncate(&msg, 1200);
        st.message = "自升级任务失败，可在更新待办中重新推进失败项".into();
        // 非队列任务保留短冷却，避免错误风暴；不再让一次失败冻结 30 分钟。
        st.next_attempt_at = now_ms() + 5000;
    });
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_builtin_skills(ws: &Path) -> Result<(), String> {
    for (name, files) in crate::builtin_skills::SKILLS {
        for (rel, content) in *files {
            let p = ws.join(".claude").join("skills").join(name).join(rel);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("准备技能目录失败：{}", e))?;
            }
            fs::write(&p, content).map_err(|e| format!("写入内置技能失败：{}", e))?;
        }
    }
    Ok(())
}

/// 把 Claude 流事件同时写进本地详细日志，并更新设置页里的"最新一行过程"。
fn make_event_emitter(
    app: AppHandle,
    log_id: String,
    phase: &'static str,
) -> impl Fn(crate::claude_runner::StreamEvent) {
    move |e| {
        if let Some((kind, text)) = log_event_description_inline(&e) {
            if !text.trim().is_empty() {
                set_live_detail(&app, truncate(&text, 240));
                append_log_event(&app, &log_id, phase, &kind, &text);
            }
        }
    }
}

fn fail_log(app: &AppHandle, log_id: &str, phase: &str, msg: &str) {
    append_log_event(app, log_id, phase, "error", msg);
    update_log_meta(app, log_id, |m| {
        m.status = "error".into();
        m.summary = truncate(msg, 240);
    });
}

fn run_sniff_phase(app: &AppHandle, _src: &Path, log_id: &str) {
    let cfg = crate::config::load(app);
    let claude = match crate::claude_runner::find_claude(cfg.claude_bin.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("嗅探需要 Claude CLI：{}", e);
            fail_log(app, log_id, "sniff", &msg);
            finish_error_if(app, "sniffing", msg);
            return;
        }
    };
    if find_bin("npx").is_none() || find_bin("node").is_none() {
        let msg = "嗅探需要本机 Node.js / npx（用于 find-skills 的 `npx skills find`）。请安装 Node.js 18+ 后重试".to_string();
        fail_log(app, log_id, "sniff", &msg);
        finish_error_if(app, "sniffing", msg);
        return;
    }
    let ws = std::env::temp_dir().join(format!("forge-self-upgrade-sniff-{}", uuid::Uuid::new_v4()));
    if let Err(e) = fs::create_dir_all(&ws) {
        let msg = format!("创建临时工作目录失败：{}", e);
        fail_log(app, log_id, "sniff", &msg);
        finish_error_if(app, "sniffing", msg);
        return;
    }
    let _guard = TempDirGuard(ws.clone());
    if let Err(e) = write_builtin_skills(&ws) {
        fail_log(app, log_id, "sniff", &e);
        finish_error_if(app, "sniffing", e);
        return;
    }

    let cur_version = read_pkg_version(_src).unwrap_or_else(|| "未知".into());
    let (bugs_summary, wheels_summary) = insight_context_lines(app);
    let existing_clusters = existing_clusters_summary(&read_todos(app));
    let prompt = format!(
        "{}\n\n---\n\n{}",
        crate::builtin_skills::policy_block(),
        build_sniff_prompt(&cur_version, &bugs_summary, &wheels_summary, &existing_clusters)
    );
    append_log_event(
        app,
        log_id,
        "sniff",
        "prompt",
        &format!(
            "本次嗅探交给本机 Claude（模型：{}）+ find-skills 的提示词（工作目录为临时目录，不会改源码）：\n{}",
            cfg.model.as_deref().unwrap_or("默认模型"),
            prompt
        ),
    );
    let _busy = crate::busy::BusyGuard::new("sniff", "嗅探：新技术 / 新功能", "");
    spawn_watchdog(app.clone(), "sniffing", "", SNIFF_TIMEOUT_SECS, "嗅探");

    let emit = make_event_emitter(app.clone(), log_id.to_string(), "sniff");
    let res = crate::claude_runner::run_chat_agent(
        &claude,
        &ws.to_string_lossy(),
        &prompt,
        cfg.model.as_deref(),
        Some(("sniff", "local")),
        &[],
        &emit,
    );

    match res {
        Ok((_, raw)) => match parse_sniff_output(&raw) {
            Ok(out) => {
                let mut detail = format!(
                    "嗅探完成：发现 {} 项可自我迭代的新功能 / 修复 / 优化候选（按规则已立即暂停嗅探，等待用户多选确认）\n",
                    out.items.len()
                );
                let cat_cn = |c: &str| match c {
                    "tool" => "工具",
                    "bugfix" => "Bug 修复",
                    "optimize" => "优化",
                    _ => "新功能",
                };
                for (i, it) in out.items.iter().enumerate() {
                    detail.push_str(&format!(
                        "{}. [{}] {}（{}）\n   概要：{}\n   新功能点：{}\n   预计改动：{}\n   来源：{}\n   工作量：{}\n",
                        i + 1,
                        cat_cn(&normalize_category(&it.category, &it.title, &it.summary, &it.features, &it.changes)),
                        it.title,
                        it.id,
                        if it.summary.is_empty() { "（无）" } else { &it.summary },
                        if it.features.is_empty() { "（无）".to_string() } else { it.features.join("；") },
                        if it.changes.is_empty() { "（无）".to_string() } else { it.changes.join("；") },
                        if it.source.is_empty() { "（未注明）" } else { &it.source },
                        if it.effort.is_empty() { "（未注明）" } else { &it.effort },
                    ));
                }
                if !out.wheels.is_empty() {
                    detail.push_str("\n嗅探过程中发现并沉淀到本机轮子库的技能 / 工具：\n");
                    for w in &out.wheels {
                        detail.push_str(&format!(
                            "- {}：{}（来源：{}）\n",
                            w.name,
                            if w.purpose.is_empty() { "（未说明）" } else { &w.purpose },
                            if w.source.is_empty() { "（未注明）" } else { &w.source }
                        ));
                    }
                }
                append_log_event(app, log_id, "sniff", "candidates", &detail);
                for w in &out.wheels {
                    let _ = record_wheel(app, w.clone());
                }
                // 候选写入持久化更新待办（按标题去重，保留历史待办/已办/失败）
                let added = merge_todos_from_items(app, &out.items, log_id);
                if added.is_empty() {
                    update_log_meta(app, log_id, |m| {
                        m.status = "no_new".into();
                        m.title = format!("本次嗅探无新增候选 · v{}", cur_version);
                        m.summary = "嗅探结果都已在更新待办中".into();
                    });
                    append_log_event(
                        app,
                        log_id,
                        "sniff",
                        "notice",
                        "本次嗅探到的候选都已在更新待办中（按标题去重），没有新增待办；保留原有待办并稍后继续嗅探。",
                    );
                    mutate_if(
                        app,
                        |st| st.enabled && st.phase == "sniffing",
                        |st| {
                            st.items.clear();
                            st.selected_ids.clear();
                            st.proposal_id.clear();
                            st.intro.clear();
                            st.error.clear();
                            st.detail.clear();
                            st.result.clear();
                            st.old_version = cur_version.clone();
                            st.phase = "idle".into();
                            st.message = "本次嗅探没有新增候选（已有待办保留），稍后继续嗅探…".into();
                            st.sniff_reason = "上次嗅探没有新增候选，定时继续嗅探".into();
                            st.next_attempt_at = now_ms() + DISMISS_COOLDOWN_MS;
                        },
                    );
                    return;
                }
                let n = added.len();
                let new_items: Vec<UpgradeItem> = added.iter().map(todo_to_upgrade_item).collect();
                update_log_meta(app, log_id, |m| {
                    m.status = "waiting_confirm".into();
                    m.title = format!("嗅探到 {} 项新候选 · v{}", n, cur_version);
                    m.summary = truncate(
                        &added
                            .iter()
                            .map(|i| i.title.clone())
                            .collect::<Vec<_>>()
                            .join("、"),
                        240,
                    );
                });
                mutate_if(
                    app,
                    |st| st.enabled && st.phase == "sniffing",
                    |st| {
                        let now = now_ms();
                        st.items = new_items;
                        st.selected_ids.clear();
                        st.intro.clear();
                        st.error.clear();
                        st.detail.clear();
                        st.result.clear();
                        st.proposal_id.clear();
                        st.created_at = now;
                        st.old_version = cur_version.clone();
                        st.new_version.clear();
                        st.bundle_path.clear();
                        st.phase = "idle".into();
                        st.message = format!(
                            "嗅探到 {} 项新候选，已加入更新待办；嗅探与构建互不干扰，请按需勾选开始迭代",
                            n
                        );
                        st.next_attempt_at = now_ms() + DISMISS_COOLDOWN_MS;
                    },
                );
            }
            Err(e) => {
                let msg = format!("嗅探结果解析失败：{}", e);
                append_log_event(
                    app,
                    log_id,
                    "sniff",
                    "error",
                    &format!("{}\nClaude 原始回复：\n{}", msg, truncate(&raw, 15000)),
                );
                update_log_meta(app, log_id, |m| {
                    m.status = "error".into();
                    m.summary = truncate(&msg, 240);
                });
                finish_error_if(app, "sniffing", msg);
            }
        },
        Err(e) => {
            let msg = format!("嗅探失败：{}", e);
            fail_log(app, log_id, "sniff", &msg);
            finish_error_if(app, "sniffing", msg);
        }
    }
}

fn run_build_queue(app: &AppHandle) {
    loop {
        let cur = snapshot(app);
        if !cur.build_running || cur.build_current_id.trim().is_empty() {
            return;
        }
        run_implement_phase(app);
        let after = snapshot(app);
        if after.build_running || !after.build_current_id.trim().is_empty() {
            return;
        }
        if !advance_todo_queue(app) {
            mutate(app, |st| {
                st.build_queue.clear();
                st.build_queue_total = 0;
            });
            return;
        }
    }
}

fn run_implement_phase(app: &AppHandle) {
    let cur = snapshot(app);
    if !cur.build_running || cur.build_current_id.trim().is_empty() {
        return;
    }
    let mut log_id = cur.log_id.clone();
    if log_id.trim().is_empty() {
        let root = logs_root(app).ok();
        let oldv = detect_source_dir()
            .and_then(|p| read_pkg_version(&p))
            .unwrap_or_default();
        log_id = root
            .map(|r| new_upgrade_log_at(&r, "自我迭代记录", &oldv, "用户确认自我迭代"))
            .unwrap_or_default();
    }
    let Some(src) = detect_source_dir() else {
        let msg = "未检测到本地 Forge 源码目录，无法实现自我迭代".to_string();
        fail_log(app, &log_id, "implement", &msg);
        finish_error_if(app, "implementing", msg);
        return;
    };
    let items = selected_items(&cur);
    if items.is_empty() {
        let msg = "没有选中任何要迭代的新功能".to_string();
        fail_log(app, &log_id, "implement", &msg);
        finish_error_if(app, "implementing", msg);
        return;
    }
    let cfg = crate::config::load(app);
    let claude = match crate::claude_runner::find_claude(cfg.claude_bin.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("自我迭代需要 Claude CLI：{}", e);
            fail_log(app, &log_id, "implement", &msg);
            finish_error_if(app, "implementing", msg);
            return;
        }
    };
    let old_version = {
        let saved = cur.old_version.trim().to_string();
        if saved.is_empty() {
            read_pkg_version(&src).unwrap_or_else(|| "0.0.0".into())
        } else {
            saved
        }
    };
    let base_prompt = build_implement_prompt(&old_version, &items, &acceptance_inheritance_context(app));
    // 自升级也是改 Forge 项目本身：把仓库 CLAUDE.md / 坑点 / 项目规范强制注入，避免实现偏离项目约定。
    let spec_pack = crate::spec::discover(&src);
    let prompt = crate::spec::wrap(&spec_pack, &base_prompt, true);
    let mut reason_text = format!(
        "触发原因：用户在候选多选弹窗中确认自我迭代，勾选 {} 项；目标基线版本 v{}；只在本机源码仓库修改并构建，不 push、不上传 GitHub。\n本次要实现的改进：\n",
        items.len(),
        old_version
    );
    for (i, it) in items.iter().enumerate() {
        reason_text.push_str(&format!(
            "{}. {}：{}\n   新功能点：{}\n   预计改动：{}\n   来源：{}\n",
            i + 1,
            it.title,
            it.summary,
            if it.features.is_empty() { "（无）".into() } else { it.features.join("；") },
            if it.changes.is_empty() { "（无）".into() } else { it.changes.join("；") },
            if it.source.is_empty() { "（未注明）" } else { &it.source },
        ));
    }
    append_log_event(app, &log_id, "implement", "reason", &reason_text);
    append_log_event(
        app,
        &log_id,
        "implement",
        "prompt",
        &format!(
            "本次自我迭代交给本机 Claude（模型：{}）的完整提示词：\n{}",
            cfg.model.as_deref().unwrap_or("默认模型"),
            prompt
        ),
    );
    let title = truncate(
        &items
            .iter()
            .map(|i| i.title.clone())
            .collect::<Vec<_>>()
            .join("、"),
        40,
    );
    let _busy = crate::busy::BusyGuard::new(
        "build",
        &format!("构建：实现 {} 项新功能（{}）", items.len(), title),
        "",
    );
    spawn_watchdog(
        app.clone(),
        "implementing",
        &cur.proposal_id,
        IMPLEMENT_TIMEOUT_SECS,
        "自我迭代",
    );
    mutate_if(
        app,
        |st| st.build_running && st.build_current_id == cur.build_current_id,
        |st| {
            st.detail.clear();
            st.message = format!(
                "正在本机实现选中的 {} 项新功能（本地修改代码，不会上传 GitHub）…",
                items.len()
            );
        },
    );

    let emit = make_event_emitter(app.clone(), log_id.clone(), "implement");
    let res = crate::claude_runner::run_chat_agent(
        &claude,
        &src.to_string_lossy(),
        &prompt,
        cfg.model.as_deref(),
        Some(("build", "local")),
        &agent_allowed_tools(),
        &emit,
    );
    let (_session, text) = match res {
        Ok(r) => r,
        Err(e) => {
            let msg = format!("自我迭代实现失败：{}", e);
            fail_log(app, &log_id, "implement", &msg);
            finish_error_if(app, "implementing", msg);
            return;
        }
    };
    append_log_event(
        app,
        &log_id,
        "implement",
        "result",
        &format!(
            "Claude 实现阶段结束，返回摘要：\n{}",
            if text.trim().is_empty() { "（无最终文本）" } else { text.as_str() }
        ),
    );
    let still_active = {
        let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        g.build_running && g.build_current_id == cur.build_current_id
    };
    if !still_active {
        return;
    }

    // 构建流水线只负责把实现产物标为「待发布」；版本号与本地构建留给发布流水线。
    let summary_text = format!(
        "本机实现完成，已加入待发布清单（未生成版本号、未构建安装包）。\n改进了什么：\n{}\nClaude 实现摘要（前 800 字）：{}",
        items.iter().enumerate().map(|(i, it)| format!(
            "{}. **{}**：{}",
            i + 1,
            it.title,
            if it.features.is_empty() { "（未列出）".into() } else { it.features.join("；") }
        )).collect::<Vec<_>>().join("\n"),
        truncate(&text, 800)
    );
    append_log_event(app, &log_id, "implement", "result", &summary_text);
    mark_todos_ready(app, &cur.selected_ids, &summary_text);
    update_log_meta(app, &log_id, |m| {
        m.status = "ready".into();
        m.summary = truncate("本机实现完成，等待发布（发布时再生成版本号并构建）", 240);
    });
    let has_queue = {
        let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        !g.build_queue.is_empty()
    };
    mutate_if(
        app,
        |st| st.build_running && st.build_current_id == cur.build_current_id && st.proposal_id == cur.proposal_id,
        |st| {
            st.build_running = false;
            st.build_current_id.clear();
            st.build_queue_done = st.build_queue_done.saturating_add(1);
            st.message = if has_queue {
                "本项已加入待发布，正在准备下一项构建任务".into()
            } else {
                "本项已加入待发布；请在任务中心「待发布」勾选后启动发布".into()
            };
            if has_queue {
                st.sniff_reason = "__todo_queue__".into();
                st.next_attempt_at = now_ms() + 500;
            } else {
                st.next_attempt_at = now_ms() + 2500;
            }
            st.bundle_path.clear();
            st.intro.clear();
            st.detail.clear();
            st.error.clear();
            st.items.clear();
            st.selected_ids.clear();
            st.result.clear();
            st.log_id.clear();
        },
    );
}

// ---------- 提示词与候选解析 ----------

fn build_sniff_prompt(version: &str, bugs_summary: &str, wheels_summary: &str, existing_clusters: &str) -> String {
    format!(
        "你是 Forge 的自升级雷达。Forge 是一个本地桌面应用（Tauri 2 + Rust + 原生 JS + Vite，模型内核是本机 Claude Code CLI），\
当前版本 v{version}。已有能力包括：项目新建 / 导入、对话开发、原型与 UI 设计稿复刻、TAPD 缺陷修复、\
工具库的短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探、磁盘空间。\n\n\
本地 bug 收集（默认开启，仅本机）最近记录：\n{bugs_summary}\n\n\
本机沉淀的优秀轮子 / 技能（默认开启，仅本机）：\n{wheels_summary}\n\n\
已存在功能簇（同一簇禁止重复提出）：\n{existing_clusters}\n\n\
请使用 find-skills 技能（按技能说明运行 `npx skills find <关键词>`；每条命令单独执行，不要用 ; && | 拼接其他命令，也不要加 echo），\
搜索 1~3 个关键词，找出最近社区里适合融入 Forge 的新技术、agent skills 或工具做法；并结合上面本地 bug 与轮子沉淀，\
自主思考如何修复高频问题、优化**项目流程**（新建 / 导入 / 对话 / 原型 / UI / 验收）和**工具流程**（短视频 / Blender / Sculta / UP 主 / 嗅探），\
提出**多项**可自我迭代的新功能 / 修复 / 优化候选。\n\n\
硬性要求：\n\
1. 给出 3~5 项互不重复、不与现有能力重复、确实能提升 Forge 体验的候选；每项应当能在本地仓库一次聚焦迭代内完成（改 src/main.js / src/styles.css / src-tauri/src 等 + 测试）；\n\
2. 每项必须给出 category，取值只能是 feature（新功能）/ tool（工具 / 工具流程）/ bugfix（bug 修复）/ optimize（优化）；优先纳入：本地 bug 记录里出现频次高 / 影响大的修复、能直接改善项目流程或工具流程的优化、用社区轮子替换手写劣质实现；\n\
3. 不依赖必须配置的第三方付费 API Key，不涉及云端账号体系，不涉及多人协作；\n\
4. 自升级全程只在本地修改与构建，**不设计任何上传 GitHub / Gitee / 外网的步骤**；\n\
5. 不要执行 `npx skills add` 安装任何技能，不要读写工作目录以外的文件；\n\
6. 去重硬规则：先对照「已存在功能簇」与仓库 CHANGELOG；同一功能簇已有待办 / 已办 / 已发布能力时禁止再次提出；不得把同一需求换个标题重复提交；同一簇本轮最多输出 1 项；\n\
7. 内部基建排除：纯内部基础设施（自升级锁/状态机/重启锁、任务事件通道、状态守卫/错误边界、验收门禁、产物 manifest、诊断包、任务生命周期）不得作为新功能候选；只有存在新的、可复现的用户可见故障时才能以 bugfix 提出，并必须写明复现步骤与用户可见影响；\n\
8. 每项必须有明确的用户可见价值（用户能做什么、看到什么变化），否则不要输出；\n\
9. 最终只输出一个 ```json 代码块（不要输出其它正文），结构严格如下：\n\
```json\n\
{{\"items\":[{{\"id\":\"feat-slug\",\"title\":\"简短中文标题\",\"category\":\"feature | tool | bugfix | optimize\",\"summary\":\"一句话说明新增 / 修复 / 优化什么\",\"features\":[\"用户可见的新功能点 1\",\"新功能点 2\"],\"changes\":[\"预计改动位置：src/main.js 设置页新增开关\",\"src-tauri 新增命令\"],\"source\":\"依据的社区技能 / 工具 / 本地 bug 或轮子来源\",\"effort\":\"small 或 medium\"}}],\"wheels\":[{{\"name\":\"发现的优秀轮子 / 技能名\",\"purpose\":\"能做什么、适合用在哪\",\"source\":\"来源或安装命令\"}}]}}\n\
```\n\
如果 find-skills 搜索结果不足，也请基于已有知识给出可落地的候选，并在 source 里如实说明。"
    )
}

fn acceptance_inheritance_context(app: &AppHandle) -> String {
    let Some(root) = app_data_root(app) else {
        return String::new();
    };
    let state = crate::acceptance_gate::load(&root);
    crate::acceptance_gate::inheritance_prompt(&state)
}

fn build_implement_prompt(old_version: &str, items: &[UpgradeItem], inheritance: &str) -> String {
    let mut list = String::new();
    for (i, it) in items.iter().enumerate() {
        list.push_str(&format!(
            "\n{}. **{}**\n   概要：{}\n",
            i + 1,
            it.title,
            it.summary
        ));
        if !it.features.is_empty() {
            list.push_str(&format!("   新功能点：{}\n", it.features.join("；")));
        }
        if !it.changes.is_empty() {
            list.push_str(&format!("   建议改动：{}\n", it.changes.join("；")));
        }
        if !it.source.is_empty() {
            list.push_str(&format!("   参考来源：{}\n", it.source));
        }
    }
    let inherited = if inheritance.trim().is_empty() {
        String::new()
    } else {
        format!("\n【上一轮本地验收遗留（必须优先处理，不要重复踩坑）】\n{}\n", inheritance.trim())
    };
    format!(
        "你是 Forge 的本地自升级工程师。请直接在本地 Forge 源码仓库（当前工作目录）实现用户确认的以下新功能，\
当前版本 v{old_version}：\n{list}{inherited}\n\
必须遵守：\n\
1. 先阅读仓库根目录 CLAUDE.md，遵守里面的硬性约定（版本号三处一致、长命令 async + spawn_blocking、\n\
   前端渲染转义、错误信息说人话、页面 iframe 保持 sandbox 且不要 allow-same-origin、绝不删除用户文件等）。\n\
2. 端到端完整实现：需要的前端界面 / 交互（src/main.js、src/styles.css）、Rust 命令（commands.rs + lib.rs 注册）、\n\
   以及对应的 Rust 单元测试 / UI 冒烟断言（scripts/ui_smoke.py）。\n\
3. **实现阶段只改本机工作区、不上传 GitHub**：禁止运行 `git push`、`gh`、`npm run gitee:sync`、`git tag` 推送、\n\
   `curl` / `wget` 上传、发布相关命令；不要改 git remote。发布顺序由外层流水线保证：先本地构建并替换 Forge.app 验证，再 git 提交/推送/tag；不要在实现阶段提前推 git。\n\
4. 用 `node scripts/version.mjs patch` 升级版本号（不要手改三处版本号），并在新版本对应的 CHANGELOG.md 小节里写清楚新增功能。\n\
5. 只允许使用读取 / 编辑仓库文件的工具，以及这些本地命令：`node scripts/version.mjs ...`、`npm run build`、\n\
   `npm run ver:check`、`cargo test --lib`（在 src-tauri 下或 `cd src-tauri && cargo test --lib`）、`cargo check`、\n\
   `git status` / `git diff`。不要安装新依赖、不要改网络配置。\n\
6. 实现后运行 `npm run build` 和 `cd src-tauri && cargo test --lib`，失败要修复到通过；不要执行 `npx tauri build`（外层会自动本地构建）。\n\
7. UI 布局硬性规范：工具页统一使用 `vt-page-head + vt-page-body.vt-stack`；长报告 / 历史 / 主视图必须保持独立可见，新功能不得挤掉原有内容。内容超过一屏时优先做左右分屏（左侧历史 / 报告，右侧输入 / 工具 / 编辑区），两侧各自滚动；不得在一个窄卡片里无限堆叠。每个工具页必须保留原有主视图与返回入口，新增面板只能作为并列侧栏或可切换 tab，不能覆盖原报告。UI 一致性硬性规范：同一工具栏 / 表单内的按钮、输入框、下拉框必须统一高度（默认 `.btn-sm` / `input` / `select` 统一 30px）、圆角、字号与内边距；禁止把 `.btn`（36px）和 `.btn-sm`（30px）混排；新增页面必须复用现有控件类与 CSS 变量，禁止临时写死尺寸导致大小不一；完成后用 UI 冒烟检查同一行控件高度一致。滚动硬性规范：内容可能超过一屏的区域必须可滚动（父级 `min-height:0`，滚动容器 `overflow-y:auto`）；页面主体默认 `overflow:hidden` 时，新增可展开大块 / 长列表必须显式改为可滚动或放进独立滚动容器，禁止让展开内容被裁掉无法滚动；列表、报告、日志等长内容都要有独立滚动区。
8. 工具箱定位硬性规范：工具库首页只放用户主动使用的功能性入口（当前固定为短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探、磁盘空间）。闸门 / 质检 / 验收 / 证据 / 产物清单 / 任务进度属于补充质检与运维能力，禁止新增为工具箱卡片；必须收进对应工具页的「质量检查」入口，或任务中心的「质检 / 证据」子页。新增工具卡片必须使用与现有前 5 张一致的精细 SVG 插画，禁止用单行图标或占位图形糊弄。若发现自升级把闸门塞回工具箱，必须同时修正 UI 与本条提示词。
9. 迭代收尾前必须在任务中心「质检 / 证据 → 收口清单」逐项确认本地验收（构建 / 测试 / 类型检查 / 静态检查 / 界面冒烟）；任何失败项必须写明原因与修复动作，门禁会阻止带失败项结束迭代。最近一次失败与修复动作只保存在本机，下一轮自升级会自动继承。\n\
10. 完成后用中文简要总结：实现了哪些新功能、新版本号、验证结果。"
    )
}

fn agent_allowed_tools() -> Vec<String> {
    [
        "Read",
        "Edit",
        "Write",
        "Glob",
        "Grep",
        "Bash(npm run build:*)",
        "Bash(npm run ver:*)",
        "Bash(node scripts/version.mjs:*)",
        "Bash(cargo test:*)",
        "Bash(cargo check:*)",
        "Bash(cargo build:*)",
        "Bash(cd src-tauri && cargo test:*)",
        "Bash(cd src-tauri && cargo check:*)",
        "Bash(cd src-tauri && cargo build:*)",
        "Bash(git status:*)",
        "Bash(git diff:*)",
        "Bash(git log:*)",
        "Bash(ls:*)",
        "Bash(pwd:*)",
        "Bash(cat:*)",
        "Bash(rg:*)",
        "Bash(grep:*)",
        "Bash(wc:*)",
        "Bash(head:*)",
        "Bash(tail:*)",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn clean_item_string(s: &str, max: usize) -> String {
    truncate(&s.replace('\r', " ").replace('\n', " "), max)
}

/// 堆栈脱敏：逐行压平控制字符、折叠 UTF-8 中常见的密钥片段（与 diagnostics::redact 同源），
/// 保留换行方便看组件层级；最多保留 max 个字符，超出部分直接截断。
fn clean_stack_lines(s: &str, max: usize) -> String {
    let mut out = String::new();
    for line in s.lines().take(80) {
        let one = line.trim().replace('\r', "").replace('\u{0000}', "");
        if one.is_empty() {
            continue;
        }
        if out.len() + one.len() + 1 > max {
            break;
        }
        out.push_str(&one);
        out.push('\n');
    }
    // 再过一遍脱敏：Bearer token / token=xxx / Cookie: xxx 等不改语义结构
    crate::diagnostics::redact(&out)
}

fn string_list(v: Option<&Value>, max_n: usize, max_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    match v {
        Some(Value::Array(arr)) => {
            for x in arr {
                if let Some(s) = x.as_str() {
                    let t = clean_item_string(s, max_chars);
                    if !t.is_empty() {
                        out.push(t);
                    }
                }
                if out.len() >= max_n {
                    break;
                }
            }
        }
        Some(Value::String(s)) => {
            let t = clean_item_string(s, max_chars);
            if !t.is_empty() {
                out.push(t);
            }
        }
        _ => {}
    }
    out
}

fn normalize_category(raw: &str, title: &str, summary: &str, features: &[String], changes: &[String]) -> String {
    let r = raw.trim().to_lowercase();
    let mapped = match r.as_str() {
        "feature" | "feat" | "功能" | "新功能" => "feature",
        "tool" | "工具" | "工具库" | "工具流程" => "tool",
        "bugfix" | "bug" | "fix" | "修复" | "bug修复" | "bug 修复" => "bugfix",
        "optimize" | "optimization" | "perf" | "优化" | "改进" => "optimize",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_string();
    }
    let text = format!(
        "{} {} {} {}",
        title,
        summary,
        features.join(" "),
        changes.join(" ")
    )
    .to_lowercase();
    if text.contains("修复") || text.contains("bug") || text.contains("报错") || text.contains("错误") || text.contains("失败") || text.contains("超时") {
        "bugfix".into()
    } else if text.contains("工具") || text.contains("blender") || text.contains("sculta") || text.contains("短视频") || text.contains("up 主") || text.contains("up主") || text.contains("嗅探") || text.contains("radar") {
        "tool".into()
    } else if text.contains("优化") || text.contains("加速") || text.contains("性能") || text.contains("改进") || text.contains("精简") {
        "optimize".into()
    } else {
        "feature".into()
    }
}

fn normalize_item(v: &Value, idx: usize) -> Option<UpgradeItem> {
    let title = clean_item_string(v.get("title")?.as_str()?, 60);
    if title.is_empty() {
        return None;
    }
    let id_raw = v
        .get("id")
        .and_then(|x| x.as_str())
        .map(|s| clean_item_string(s, 40))
        .unwrap_or_default();
    let id = if id_raw.is_empty() {
        format!("item-{}", idx + 1)
    } else {
        id_raw
    };
    let summary = v
        .get("summary")
        .and_then(|x| x.as_str())
        .map(|s| clean_item_string(s, 240))
        .unwrap_or_default();
    let features = string_list(v.get("features"), 8, 200);
    let changes = string_list(v.get("changes"), 8, 200);
    let raw_cat = v
        .get("category")
        .and_then(|x| x.as_str())
        .unwrap_or("");
    let category = normalize_category(raw_cat, &title, &summary, &features, &changes);
    Some(UpgradeItem {
        id,
        title,
        summary,
        features,
        changes,
        source: v
            .get("source")
            .and_then(|x| x.as_str())
            .map(|s| clean_item_string(s, 160))
            .unwrap_or_default(),
        effort: v
            .get("effort")
            .and_then(|x| x.as_str())
            .map(|s| clean_item_string(s, 20))
            .unwrap_or_default(),
        category,
    })
}

/// 从 Claude 回复里提取第一个平衡的 JSON 对象 / 数组（跳过 markdown 围栏与前后说明文字）。
fn extract_json_text(raw: &str) -> Option<&str> {
    let bytes = raw.as_bytes();
    let mut start = None;
    let mut open = b'{';
    let mut close = b'}';
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'{' || b == b'[' {
            start = Some(i);
            open = b;
            close = if b == b'{' { b'}' } else { b']' };
            break;
        }
    }
    let start = start?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        if b == b'"' {
            in_str = true;
        } else if b == open {
            depth += 1;
        } else if b == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return std::str::from_utf8(&bytes[start..=i]).ok();
            }
        }
    }
    None
}

fn items_from_value(v: &Value) -> Result<Vec<UpgradeItem>, String> {
    let arr = if let Some(a) = v.as_array() {
        a
    } else if let Some(a) = v.get("items").and_then(|x| x.as_array()) {
        a
    } else if v.get("title").is_some() {
        // 单个候选对象也兼容
        return Ok(normalize_item(v, 0).into_iter().collect());
    } else {
        return Err("JSON 里没有 items 数组".into());
    };
    let mut out: Vec<UpgradeItem> = Vec::new();
    for (idx, raw) in arr.iter().enumerate() {
        let Some(mut it) = normalize_item(raw, idx) else {
            continue;
        };
        // id 去重
        if out.iter().any(|x| x.id == it.id) {
            it.id = format!("{}-{}", it.id, idx + 1);
        }
        out.push(it);
        if out.len() >= 8 {
            break;
        }
    }
    if out.is_empty() {
        return Err("没有解析到任何有效候选（每项至少需要 title）".into());
    }
    Ok(out)
}

fn wheels_from_value(v: &Value) -> Vec<WheelNote> {
    let Some(arr) = v.get("wheels").and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for raw in arr {
        let name = raw
            .get("name")
            .and_then(|x| x.as_str())
            .map(|s| clean_item_string(s, 100))
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        out.push(WheelNote {
            name,
            purpose: raw
                .get("purpose")
                .and_then(|x| x.as_str())
                .map(|s| clean_item_string(s, 240))
                .unwrap_or_default(),
            source: raw
                .get("source")
                .and_then(|x| x.as_str())
                .map(|s| clean_item_string(s, 240))
                .unwrap_or_default(),
            at: now_ms(),
        });
        if out.len() >= 12 {
            break;
        }
    }
    out
}

#[derive(Debug, Default)]
pub struct SniffOutput {
    pub items: Vec<UpgradeItem>,
    pub wheels: Vec<WheelNote>,
}

/// 解析嗅探回复：候选新功能 + 发现的优秀轮子。
pub fn parse_sniff_output(raw: &str) -> Result<SniffOutput, String> {
    let mut last_err = String::new();
    // 优先按出现顺序尝试多个可能的 JSON 起点（比如说明文字里先出现了 `{}`）
    let mut search_from = 0usize;
    while let Some(rel) = raw[search_from..].find(['{', '[']) {
        let pos = search_from + rel;
        if let Some(candidate) = extract_json_text(&raw[pos..]) {
            if let Ok(v) = serde_json::from_str::<Value>(candidate) {
                let wheels = wheels_from_value(&v);
                match items_from_value(&v) {
                    Ok(items) => return Ok(SniffOutput { items, wheels }),
                    Err(e) => last_err = e,
                }
            }
            search_from = pos + candidate.len().max(1);
        } else {
            search_from = pos + 1;
        }
        if search_from >= raw.len() {
            break;
        }
    }
    Err(if last_err.is_empty() {
        "Claude 没有返回可解析的 JSON 候选列表".into()
    } else {
        last_err
    })
}

/// 解析嗅探回复，返回多项候选（至少 1 项）。
#[cfg(test)]
pub fn parse_items_from_text(raw: &str) -> Result<Vec<UpgradeItem>, String> {
    parse_sniff_output(raw).map(|o| o.items)
}

// ---------- 版本 / 构建 / 本地安装 ----------

fn read_pkg_version(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join("package.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v.get("version")?.as_str().map(|s| s.trim().to_string())
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 本地构建脚本只做本机替换 / 重签 / 重启，不含任何上传逻辑。
fn build_install_script(bundle: &Path, dest: &Path) -> String {
    let bundle_q = sh_quote(&bundle.to_string_lossy());
    let dest_q = sh_quote(&dest.to_string_lossy());
    let backup = dest.with_extension("app.forge-backup");
    let backup_q = sh_quote(&backup.to_string_lossy());
    format!(
        "#!/bin/bash\n\
set -euo pipefail\n\
# Forge 自升级本地安装脚本：只在当前电脑替换应用，不上传任何内容。\n\
sleep 1.4\n\
APP_DEST={dest_q}\n\
BUNDLE={bundle_q}\n\
BACKUP={backup_q}\n\
rollback() {{\n\
  if [ -d \"$BACKUP\" ]; then\n\
    rm -rf \"$APP_DEST\"\n\
    mv \"$BACKUP\" \"$APP_DEST\"\n\
  fi\n\
}}\n\
trap rollback ERR\n\
pkill -f \"$APP_DEST/Contents/MacOS/forge-app\" 2>/dev/null || true\n\
sleep 0.5\n\
if [ -d \"$APP_DEST\" ]; then\n\
  rm -rf \"$BACKUP\"\n\
  mv \"$APP_DEST\" \"$BACKUP\"\n\
fi\n\
cp -a \"$BUNDLE\" \"$APP_DEST\"\n\
xattr -cr \"$APP_DEST\" 2>/dev/null || true\n\
if command -v codesign >/dev/null 2>&1; then\n\
  REQ_FILE=\"$(mktemp)\"\n\
  printf 'designated => identifier \"com.forge.workbench\"\\n' > \"$REQ_FILE\"\n\
  codesign --force --deep --sign - -r \"$REQ_FILE\" \"$APP_DEST\" >/dev/null 2>&1 || true\n\
  rm -f \"$REQ_FILE\"\n\
fi\n\
open -a \"$APP_DEST\"\n\
trap - ERR\n\
"
    )
}

/// 发布流水线的安装脚本：先本地替换 Forge.app 并重启，再提交并推送 git/tag。
/// 自升级实现阶段仍只改本地工作区；git 发布只在这里、且严格排在本地更新之后。
fn build_release_install_script(
    bundle: &Path,
    dest: &Path,
    src: &Path,
    version: &str,
    message: &str,
) -> String {
    let base = build_install_script(bundle, dest);
    let src_q = sh_quote(&src.to_string_lossy());
    let msg_q = sh_quote(message);
    let tag = format!("v{}", version);
    let tag_q = sh_quote(&tag);
    format!(
        "{base}# 本地已替换并重启；下面再发布 git（顺序：本地更新 → git 提交/推送/tag）
cd {src_q}
if [ -d .git ]; then
  set +e
  git add -A
  if ! git diff --cached --quiet; then
    git commit -m {msg_q}
  fi
  git tag {tag_q} 2>/dev/null || true
  git push origin HEAD
  git push origin {tag_q}
fi
"
    )
}

pub fn install_dest() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        // .../Forge.app/Contents/MacOS/forge-app → 去掉 3 级就是 .app
        if let Some(bundle) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            if bundle.extension().and_then(|e| e.to_str()) == Some("app") {
                return bundle.to_path_buf();
            }
        }
    }
    PathBuf::from("/Applications/Forge.app")
}

/// 跑一个本地命令并捕获输出，带超时（超时会 kill 子进程）。
fn run_capture(
    program: &str,
    args: &[&str],
    cwd: &Path,
    envs: &[(&str, String)],
    timeout_secs: u64,
) -> Result<(bool, String, String), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 {} 失败：{}", program, e))?;
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(r) = out_pipe.as_mut() {
            let _ = r.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(r) = err_pipe.as_mut() {
            let _ = r.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if started.elapsed() > Duration::from_secs(timeout_secs.max(1)) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    return Err(format!("{} 超时（超过 {} 秒）", program, timeout_secs));
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("等待 {} 结束失败：{}", program, e));
            }
        }
    };
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    Ok((status.success(), out, err))
}

fn ensure_changelog_section(root: &Path, version: &str, items: &[UpgradeItem]) -> Result<(), String> {
    let path = root.join("CHANGELOG.md");
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(());
    };
    let heading_prefix = format!("## [{}]", version);
    let bullets: Vec<String> = items
        .iter()
        .map(|it| {
            let feat = if it.features.is_empty() {
                it.summary.clone()
            } else {
                format!(
                    "{}（{}）",
                    if it.summary.trim().is_empty() { &it.title } else { &it.summary },
                    it.features.join("；")
                )
            };
            format!("- **{}**：{}", it.title, feat.trim())
        })
        .collect();
    let body = format!("### 新增\n{}\n", bullets.join("\n"));
    if let Some(pos) = text.find(&heading_prefix) {
        let line_end = text[pos..].find('\n').map(|i| pos + i + 1).unwrap_or(text.len());
        let rest = &text[line_end..];
        let next_pos = rest.find("\n## [").map(|i| line_end + i + 1).unwrap_or(text.len());
        let section = &text[line_end..next_pos];
        let has_bullet = section
            .lines()
            .any(|l| l.trim_start().starts_with("- ") && l.trim().len() > 2);
        if has_bullet {
            return Ok(());
        }
        let mut next = String::new();
        next.push_str(&text[..line_end]);
        next.push('\n');
        next.push_str(&body);
        let tail = &text[next_pos..];
        if !tail.is_empty() {
            next.push('\n');
            next.push_str(tail);
        }
        fs::write(&path, next).map_err(|e| format!("写入 CHANGELOG 失败：{}", e))?;
        return Ok(());
    }
    let date = chrono::Local::now().format("%Y-%m-%d").to_string();
    let block = format!("## [{}] - {}\n\n{}\n", version, date, body);
    let idx = text.find("\n## [").map(|i| i + 1).unwrap_or(text.len());
    let mut next = String::new();
    next.push_str(&text[..idx]);
    if !next.is_empty() && !next.ends_with("\n\n") {
        if !next.ends_with('\n') {
            next.push('\n');
        }
        next.push('\n');
    }
    next.push_str(&block);
    if idx < text.len() {
        next.push('\n');
        next.push_str(&text[idx..]);
    }
    fs::write(&path, next).map_err(|e| format!("写入 CHANGELOG 失败：{}", e))?;
    Ok(())
}

/// 确保版本号被 Claude 用脚本升级过、三处一致，并且 CHANGELOG 新版本小节有内容。
fn ensure_version(root: &Path, old: &str, items: &[UpgradeItem]) -> Result<String, String> {
    let node = find_program("node");
    let mut version = read_pkg_version(root).ok_or_else(|| "读不到 package.json 里的 version".to_string())?;
    let changed = version != old && crate::update::parse_semver(&version).is_some();
    if !changed {
        let (ok, out, err) = run_capture(
            &node,
            &["scripts/version.mjs", "patch"],
            root,
            &[],
            30,
        )?;
        if !ok {
            return Err(format!(
                "升级版本号失败：{}",
                truncate(&format!("{} {}", out, err), 400)
            ));
        }
        version = read_pkg_version(root).ok_or_else(|| "升级后读不到版本号".to_string())?;
    }
    if crate::update::parse_semver(&version).is_none() {
        return Err(format!("版本号不合规：{}", version));
    }
    // 用同一个版本号再跑一次，自动把三处版本号对齐（已一致时无副作用）
    let (ok, out, err) = run_capture(
        &node,
        &["scripts/version.mjs", &version],
        root,
        &[],
        30,
    )?;
    if !ok {
        return Err(format!(
            "对齐版本号失败：{}",
            truncate(&format!("{} {}", out, err), 400)
        ));
    }
    let (ok, out, err) = run_capture(
        &node,
        &["scripts/version.mjs", "--check"],
        root,
        &[],
        30,
    )?;
    if !ok {
        return Err(format!(
            "三处版本号不一致：{}",
            truncate(&format!("{} {}", out, err), 400)
        ));
    }
    ensure_changelog_section(root, &version, items)?;
    Ok(version)
}

fn find_built_bundle(root: &Path) -> Option<PathBuf> {
    let candidates = [
        "src-tauri/target/release/bundle/macos/Forge.app",
        "src-tauri/target/aarch64-apple-darwin/release/bundle/macos/Forge.app",
        "src-tauri/target/x86_64-apple-darwin/release/bundle/macos/Forge.app",
    ];
    candidates
        .iter()
        .map(|rel| root.join(rel))
        .find(|p| p.is_dir())
}

/// 本地构建 `.app`：不触发 updater 签名（避免缺私钥失败），不上传任何产物。
fn build_local_bundle(
    app: &AppHandle,
    log_id: &str,
    root: &Path,
    version: &str,
) -> Result<PathBuf, String> {
    if !cfg!(target_os = "macos") {
        return Err("本地构建目前仅支持 macOS".into());
    }
    let before = find_built_bundle(root);
    let before_mtime = before
        .as_ref()
        .and_then(|p| fs::metadata(p.join("Contents/Info.plist")).ok())
        .and_then(|m| m.modified().ok());
    let npx = find_program("npx");
    let mut args: Vec<&str> = vec!["tauri", "build", "--bundles", "app"];
    let mut envs: Vec<(&str, String)> = Vec::new();
    let key = std::env::var("TAURI_SIGNING_PRIVATE_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            home_dir()
                .map(|h| h.join(".tauri/forge-updater.key"))
                .filter(|p| p.is_file())
                .map(|p| p.to_string_lossy().to_string())
        });
    if let Some(k) = key {
        envs.push(("TAURI_SIGNING_PRIVATE_KEY", k));
    } else {
        // 没有签名私钥时关闭 updater 附加产物：本地安装只用到 Forge.app
        args.push("--config");
        args.push(r#"{"bundle":{"createUpdaterArtifacts":false}}"#);
    }
    append_log_event(
        app,
        log_id,
        "build",
        "build",
        &format!(
            "开始本地构建 v{}：\n命令：{} {}\n工作目录：{}\n环境：{}",
            version,
            npx,
            args.join(" "),
            root.to_string_lossy(),
            if envs.is_empty() {
                "未使用 updater 签名（关闭 createUpdaterArtifacts）".to_string()
            } else {
                "使用本机 updater 签名私钥（仅本地）".to_string()
            }
        ),
    );
    let captured = match run_capture(&npx, &args, root, &envs, BUILD_TIMEOUT_SECS) {
        Ok(v) => v,
        Err(e) => {
            append_log_event(app, log_id, "build", "error", &format!("本地构建执行失败：{}", e));
            return Err(e);
        }
    };
    let (ok, out, err) = captured;
    append_log_event(
        app,
        log_id,
        "build",
        "build",
        &format!(
            "本地构建进程结束（{}）：\n--- stdout ---\n{}\n--- stderr ---\n{}",
            if ok { "成功" } else { "失败" },
            if out.trim().is_empty() { "（空）" } else { out.trim() },
            if err.trim().is_empty() { "（空）" } else { err.trim() }
        ),
    );
    if !ok {
        let tail = truncate(
            &format!("{} {}", out.lines().rev().take(6).collect::<Vec<_>>().join("\n"), err.lines().rev().take(6).collect::<Vec<_>>().join("\n")),
            600,
        );
        return Err(format!("tauri build 失败（目标 v{}）：{}", version, tail));
    }
    let bundle = find_built_bundle(root)
        .ok_or_else(|| "构建结束但找不到 Forge.app 产物".to_string())?;
    let info = bundle.join("Contents/Info.plist");
    if let (Some(prev), Ok(meta)) = (before_mtime, fs::metadata(&info)) {
        if let Ok(now) = meta.modified() {
            if now <= prev {
                return Err("构建产物没有更新（可能使用了旧包），已中止更新".into());
            }
        }
    }
    append_log_event(
        app,
        log_id,
        "build",
        "build",
        &format!("构建产物已确认：{}（目标版本 v{}）", bundle.to_string_lossy(), version),
    );
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(id: &str, title: &str) -> UpgradeItem {
        UpgradeItem {
            id: id.into(),
            title: title.into(),
            summary: "说明".into(),
            features: vec!["功能点".into()],
            changes: vec!["src/main.js".into()],
            source: "find-skills".into(),
            effort: "small".into(),
            category: "feature".into(),
        }
    }

    fn pending_state() -> SelfUpgradeState {
        let mut st = SelfUpgradeState::default();
        st.enabled = true;
        st.available = true;
        st.phase = "pending_confirm".into();
        st.proposal_id = "su-1".into();
        st.items = vec![sample_item("a", "功能 A"), sample_item("b", "功能 B"), sample_item("c", "功能 C")];
        st
    }

    #[test]
    fn parse_items_extracts_multiple_candidates_from_markdown() {
        let raw = "好的，以下是候选：\n```json\n{\"items\":[\
{\"id\":\"a\",\"title\":\"功能 A\",\"summary\":\"解决 {花括号} 问题\",\"features\":[\"点 1\",\"点 2\"],\"source\":\"skill x\",\"effort\":\"small\"},\
{\"id\":\"b\",\"title\":\"功能 B\",\"features\":\"单条字符串\"}]}\n```\n希望有帮助";
        let items = parse_items_from_text(raw).expect("应能解析");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "a");
        assert_eq!(items[0].features, vec!["点 1", "点 2"]);
        assert_eq!(items[1].features, vec!["单条字符串"]);
    }

    #[test]
    fn parse_items_handles_root_array_and_skips_invalid() {
        let raw = r#"[{"title":"甲","summary":"s"},{"id":"no-title"},{"title":"乙"}]"#;
        let items = parse_items_from_text(raw).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "item-1");
        assert_eq!(items[1].title, "乙");
    }

    #[test]
    fn parse_items_rejects_empty_or_garbage() {
        assert!(parse_items_from_text("没有 JSON").is_err());
        assert!(parse_items_from_text(r#"{"items":[]}"#).is_err());
        assert!(parse_items_from_text(r#"{"items":[{"summary":"no title"}]}"#).is_err());
    }

    #[test]
    fn parse_items_finds_json_after_prose_with_braces() {
        let raw = "说明 {不是 JSON} 然后：\n{\"items\":[{\"id\":\"x\",\"title\":\"X 功能\",\"summary\":\"ok\"}]}";
        let items = parse_items_from_text(raw).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "x");
    }

    #[test]
    fn confirm_requires_multiselect_subset_and_changes_phase() {
        let mut st = pending_state();
        assert!(apply_confirm(&mut st, &[]).is_err(), "空选择应拒绝");
        assert_eq!(st.phase, "pending_confirm");
        assert!(apply_confirm(&mut st, &["nope".into()]).is_err());
        apply_confirm(&mut st, &["c".into(), "a".into(), "c".into()]).unwrap();
        assert_eq!(st.phase, "implementing");
        // 去重且按候选顺序排列
        assert_eq!(st.selected_ids, vec!["a".to_string(), "c".to_string()]);
        let picked = selected_items(&st);
        assert_eq!(picked.len(), 2);
        assert_eq!(picked[0].id, "a");
        assert_eq!(picked[1].id, "c");
    }

    #[test]
    fn batch_failure_continues_queue_without_cooldown() {
        let mut st = pending_state();
        st.phase = "sniffing".into();
        st.build_running = true;
        st.build_current_id = "build-a".into();
        st.build_queue = vec!["b".into(), "c".into()];
        apply_batch_failure(&mut st, 1000, "任务被中断（SIGTERM）", &["a".into()]);
        assert_eq!(st.phase, "sniffing", "构建失败不应改变嗅探阶段");
        assert!(!st.build_running);
        assert!(st.build_current_id.is_empty());
        assert_eq!(st.next_attempt_at, 1500);
        assert!(st.message.contains("继续队列剩余 2 项"), "{}", st.message);
        assert!(st.error.contains("SIGTERM"));
    }

    #[test]
    fn dismiss_resets_to_idle_with_cooldown_not_sniffing() {
        let mut st = pending_state();
        apply_dismiss(&mut st, 1000);
        assert_eq!(st.phase, "idle");
        assert!(st.items.is_empty());
        assert_eq!(st.next_attempt_at, 1000 + DISMISS_COOLDOWN_MS);
    }

    #[test]
    fn enable_schedules_sniff_and_disable_stops_everything() {
        let mut st = SelfUpgradeState::default();
        apply_enable(&mut st, 5000);
        assert!(st.enabled);
        assert_eq!(st.phase, "idle");
        assert!(st.next_attempt_at > 5000);
        // pending_confirm 时重新开启不能把待确认候选冲掉，也不能重新嗅探
        let mut pending = pending_state();
        pending.enabled = false;
        apply_enable(&mut pending, 9000);
        assert_eq!(pending.phase, "pending_confirm");
        assert_eq!(pending.items.len(), 3);
        apply_disable(&mut st);
        assert!(!st.enabled);
        assert_eq!(st.phase, "idle");
    }

    #[test]
    fn agent_allowed_tools_never_include_push_or_network_upload() {
        let tools = agent_allowed_tools();
        for t in &tools {
            let low = t.to_lowercase();
            assert!(!low.contains("push"), "不能预授权 git push: {}", t);
            assert!(!low.contains("gitee"), "不能预授权镜像上传: {}", t);
            assert!(!low.contains("curl") && !low.contains("wget"), "不能预授权网络上传: {}", t);
            assert!(!low.contains("gh "), "不能预授权 gh CLI: {}", t);
            assert!(!low.contains("git tag"), "不能预授权打 tag: {}", t);
        }
    }

    #[test]
    fn prompts_are_local_only_and_include_selected_items() {
        let p = build_sniff_prompt("2.31.2", "- [ui-error] 超时", "- pdfjs：解析 PDF", "自升级锁/状态机（self-upgrade-lock）");
        assert!(p.contains("find-skills"));
        assert!(p.contains("3~5"));
        assert!(p.contains("items"));
        assert!(p.contains("wheels"));
        assert!(p.contains("2.31.2"));
        assert!(p.contains("超时") && p.contains("pdfjs"));
        assert!(p.contains("项目流程") && p.contains("工具流程"));
        assert!(p.contains("本地 bug"));
        assert!(p.contains("已存在功能簇") && p.contains("self-upgrade-lock"));
        assert!(p.contains("去重硬规则"));
        assert!(p.contains("内部基建排除"));
        let imp = build_implement_prompt(
            "2.31.2",
            &[sample_item("a", "新功能 A"), sample_item("b", "新功能 B")],
            "上一轮本地验收未通过：单元测试。修复动作：修正合计。",
        );
        assert!(imp.contains("新功能 A") && imp.contains("新功能 B"));
        assert!(imp.contains("git push"));
        assert!(imp.contains("不上传 GitHub"));
        assert!(imp.contains("CHANGELOG"));
        assert!(imp.contains("2.31.2"));
        assert!(imp.contains("工具库首页只放用户主动使用的功能性入口"));
        assert!(imp.contains("禁止新增为工具箱卡片"));
        assert!(imp.contains("精细 SVG 插画"));
        assert!(imp.contains("收口清单"));
        assert!(imp.contains("上一轮本地验收遗留"));
        assert!(imp.contains("修正合计"));
    }

    #[test]
    fn release_install_script_updates_local_before_git_publish() {
        let s = build_release_install_script(
            Path::new("/tmp/build/Forge.app"),
            Path::new("/Applications/Forge.app"),
            Path::new("/tmp/forge-src"),
            "2.33.121",
            "feat: 测试发布",
        );
        let open_pos = s.find("open -a").unwrap();
        let git_pos = s.find("git add -A").unwrap();
        let push_pos = s.find("git push origin HEAD").unwrap();
        assert!(open_pos < git_pos && git_pos < push_pos, "必须先本地替换并重启，再 git 提交推送: {}", s);
        assert!(s.contains("git tag 'v2.33.121'"));
        assert!(s.contains("git push origin 'v2.33.121'"));
    }

    #[test]
    fn install_script_only_touches_local_app() {
        let s = build_install_script(Path::new("/tmp/build/Forge.app"), Path::new("/Applications/Forge.app"));
        assert!(s.contains("cp -a"));
        assert!(s.contains("/Applications/Forge.app"));
        assert!(s.contains("codesign"));
        assert!(s.contains("open -a"));
        assert!(s.contains("BACKUP="), "替换前必须保留旧构建备份");
        assert!(s.contains("trap rollback ERR"), "安装失败必须能回滚");
        assert!(!s.contains("rm -rf \"$APP_DEST\"\ncp -a"), "不能先删旧构建再复制新构建");
        let low = s.to_lowercase();
        assert!(!low.contains("github") && !low.contains("gitee"));
        assert!(!low.contains("git push") && !low.contains("curl") && !low.contains("scp"));
    }

    #[test]
    fn is_forge_repo_checks_markers() {
        let dir = std::env::temp_dir().join(format!("forge-self-upgrade-repo-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("src-tauri")).unwrap();
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("package.json"), r#"{"name":"forge-app"}"#).unwrap();
        fs::write(dir.join("src-tauri/tauri.conf.json"), "{}").unwrap();
        fs::write(dir.join("scripts/version.mjs"), "").unwrap();
        assert!(is_forge_repo(&dir));
        fs::remove_file(dir.join("scripts/version.mjs")).unwrap();
        assert!(!is_forge_repo(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn changelog_empty_section_is_filled_without_touching_others() {
        let dir = std::env::temp_dir().join(format!("forge-su-cl-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let initial = "# 更新日志\n\n## [2.32.0] - 2026-12-18\n\n### 新增\n- \n\n## [2.31.2] - 2026-12-18\n\n### 新增\n- 已有条目\n";
        fs::write(dir.join("CHANGELOG.md"), initial).unwrap();
        ensure_changelog_section(&dir, "2.32.0", &[sample_item("a", "自动整理"), sample_item("b", "一键导出")]).unwrap();
        let got = fs::read_to_string(dir.join("CHANGELOG.md")).unwrap();
        assert!(got.contains("- **自动整理**：说明（功能点）"), "{}", got);
        assert!(got.contains("- **一键导出**"), "{}", got);
        assert!(got.contains("- 已有条目"), "不能动旧版本小节: {}", got);
        // 已有内容时不覆盖
        ensure_changelog_section(&dir, "2.32.0", &[sample_item("c", "新条目")]).unwrap();
        let got2 = fs::read_to_string(dir.join("CHANGELOG.md")).unwrap();
        assert!(!got2.contains("新条目"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_sniff_output_extracts_items_and_wheels() {
        let raw = r#"```json
{"items":[{"id":"a","title":"修复超时","summary":"优化等待"}],
 "wheels":[{"name":"pdfjs","purpose":"PDF 解析","source":"npm i pdfjs-dist"},{"name":""}]}
```"#;
        let out = parse_sniff_output(raw).unwrap();
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0].id, "a");
        assert_eq!(out.wheels.len(), 1);
        assert_eq!(out.wheels[0].name, "pdfjs");
        assert_eq!(out.wheels[0].purpose, "PDF 解析");
    }

    #[test]
    fn report_wheel_extraction_finds_section_entries() {
        let md = "# 雷达\n## 一、结论\n- 忽略\n## 二、发现的技能 / 工具\n- **pdfjs**：PDF 文本提取与解析\n- `foo-skill`：技能安装说明\n## 三、选题\n- 不提取\n";
        let found = extract_wheels_from_report(md);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, "pdfjs");
        assert!(found[0].1.contains("PDF"));
        assert_eq!(found[1].0, "foo-skill");
    }

    #[test]
    fn log_roundtrip_keeps_multiple_events_and_meta() {
        let root = std::env::temp_dir().join(format!("forge-su-log-{}", uuid::Uuid::new_v4()));
        let id = new_upgrade_log_at(&root, "嗅探记录 · v2.32.0", "2.32.0", "用户开启自升级开关");
        assert!(valid_log_id(&id), "{}", id);
        append_log_event_at(&root, &id, "sniff", "reason", "触发原因：测试").unwrap();
        append_log_event_at(&root, &id, "sniff", "thinking", "我在思考该搜哪些关键词").unwrap();
        append_log_event_at(&root, &id, "sniff", "candidates", "发现 3 项候选").unwrap();
        update_log_meta_at(&root, &id, |m| {
            m.status = "waiting_confirm".into();
            m.title = "嗅探到 3 项候选".into();
        });
        let logs = list_logs_at(&root);
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].event_count, 3);
        assert_eq!(logs[0].status, "waiting_confirm");
        let (meta, events) = read_log_at(&root, &id).unwrap();
        assert_eq!(meta.title, "嗅探到 3 项候选");
        assert_eq!(events.len(), 3);
        assert_eq!(events[1].kind, "thinking");
        assert!(events[1].text.contains("思考"));
        assert!(read_log_at(&root, "../evil").is_err(), "不能路径穿越读日志");
        assert!(read_log_at(&root, "nope").is_err());
        assert!(!valid_log_id("a/b") && !valid_log_id(""));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn log_prune_keeps_latest_entries() {
        let root = std::env::temp_dir().join(format!("forge-su-prune-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        for at in 1..=4u64 {
            let id = format!("log-old-{}", at);
            let meta = UpgradeLogMeta {
                id: id.clone(),
                title: format!("日志 {}", at),
                status: "done".into(),
                created_at: at * 1000,
                updated_at: at * 1000,
                ..Default::default()
            };
            write_log_meta_at(&root, &meta).unwrap();
            fs::write(events_path(&root, &id), "").unwrap();
        }
        prune_logs_at(&root, 2);
        let logs = list_logs_at(&root);
        assert_eq!(logs.len(), 2);
        assert_eq!(logs[0].id, "log-old-4");
        assert_eq!(logs[1].id, "log-old-3");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn categories_are_normalized_and_inferred() {
        assert_eq!(normalize_category("bugfix", "x", "", &[], &[]), "bugfix");
        assert_eq!(normalize_category("工具", "x", "", &[], &[]), "tool");
        assert_eq!(normalize_category("", "修复超时问题", "", &[], &[]), "bugfix");
        assert_eq!(normalize_category("", "Blender 工具优化", "", &[], &[]), "tool");
        assert_eq!(normalize_category("", "优化界面流畅度", "", &[], &[]), "optimize");
        assert_eq!(normalize_category("", "新增导出待办", "", &[], &[]), "feature");
        let raw = r#"{"items":[{"id":"a","title":"修复失败","summary":"bug修复"},{"id":"b","title":"新工具","category":"tool"}]}"#;
        let out = parse_sniff_output(raw).unwrap();
        assert_eq!(out.items[0].category, "bugfix", "缺 category 时应从标题推断");
        assert_eq!(out.items[1].category, "tool");
    }

    #[test]
    fn merge_todos_dedupes_by_title_and_sorts_statuses() {
        let mut todos: Vec<TodoItem> = Vec::new();
        let mut a = sample_item("feat-a", "功能 A");
        a.category = "feature".into();
        let mut b = sample_item("feat-a", "功能 B"); // 同 id 不同标题
        b.category = "bugfix".into();
        let mut dup = sample_item("feat-c", "功能 A"); // 同标题应跳过
        dup.category = "tool".into();
        let added = merge_todos_into(&mut todos, &[a, b, dup], "log-1", 1000);
        assert_eq!(added.len(), 2, "重复标题不应新增");
        assert_eq!(added[0].id, "feat-a");
        assert_eq!(added[1].id, "feat-a-2", "id 冲突应加后缀");
        assert_eq!(added[0].category, "feature");
        assert_eq!(added[1].category, "bugfix");
        assert_eq!(added[0].status, "todo");
        assert_eq!(added[0].log_id, "log-1");
        // 已办 / 失败 / 待办 排序
        todos[0].status = "done".into();
        todos[1].status = "failed".into();
        let mut c = added[0].clone();
        c.id = "todo-c".into();
        c.title = "待办 C".into();
        c.status = "todo".into();
        todos.push(c);
        let sorted = sorted_todos(&todos);
        let order: Vec<&str> = sorted.iter().map(|t| t.status.as_str()).collect();
        assert_eq!(order, vec!["todo", "failed", "done"]);
        let counts = todos_counts(&todos);
        assert_eq!(counts["todo"], 1);
        assert_eq!(counts["failed"], 1);
        assert_eq!(counts["done"], 1);
        assert_eq!(counts["all"], 3);
        // 转换回 UpgradeItem 用待办 id
        let item = todo_to_upgrade_item(&todos[1]);
        assert_eq!(item.id, "feat-a-2");
        assert_eq!(item.category, "bugfix");
        assert_eq!(item.title, "功能 B");
    }

    #[test]
    fn prepared_requirement_json_parses_and_normalizes() {
        let raw = r#"说明文字 {"title":"小游戏数值卡与流程优化","summary":"用户提出两个问题：是否需要数值卡，以及整体流程是否有优化空间。","features":["梳理小游戏数值卡需求与展示方式","分析当前项目流程并列出优化点","给出可落地的改动清单"],"category":"feature"} 结尾"#;
        let (title, summary, features, category) = parse_prepared_requirement(raw).unwrap();
        assert_eq!(title, "小游戏数值卡与流程优化");
        assert!(summary.contains("两个问题"));
        assert_eq!(features.len(), 3);
        assert_eq!(category, "feature");
    }

    #[test]
    fn manual_requirement_splits_multiple_questions() {
        let (summary, features) = analyze_manual_requirement(
            "小游戏类型的项目，是不是还应该有数值卡之类的，整个流程有没有优化空间",
            "小游戏类型的项目，是不是还应该有数值卡之类的，整个流程有没有优化空间",
        );
        assert!(summary.contains("2 个问题"), "{}", summary);
        assert_eq!(features.len(), 2, "{:?}", features);
        assert!(features[0].contains("小游戏类型的项目") && features[0].contains("数值卡"), "{:?}", features);
        assert!(features[1].contains("流程") && features[1].contains("优化空间"), "{:?}", features);
        let (s2, f2) = analyze_manual_requirement("修复导入提示", "修复导入提示");
        assert_eq!(s2, "修复导入提示");
        assert!(f2.is_empty());
    }

    #[test]
    fn merge_todos_dedupes_same_feature_cluster() {
        let mut todos: Vec<TodoItem> = Vec::new();
        let mut first = sample_item("fix-state-1", "修复 e.state 空值崩溃");
        first.summary = "空状态防护与恢复卡片".into();
        let mut second = sample_item("fix-state-2", "前端状态守卫与错误边界");
        second.summary = "空值崩溃恢复入口".into();
        let mut other = sample_item("tool-video", "短视频静音检测与时间轴粗剪");
        other.summary = "静音段检测与字幕时间轴".into();
        let added = merge_todos_into(&mut todos, &[first, second, other], "log-1", 1000);
        assert_eq!(added.len(), 2, "同一功能簇只应保留一项: {:?}", added.iter().map(|t| &t.title).collect::<Vec<_>>());
        assert_eq!(added[0].id, "fix-state-1");
        assert_eq!(added[1].id, "tool-video");
        // 已有簇之后再次嗅探也不能再塞入同簇新项
        let mut third = sample_item("fix-state-3", "空状态崩溃保护与恢复卡片");
        third.summary = "safeState 恢复面板".into();
        let added2 = merge_todos_into(&mut todos, &[third], "log-2", 2000);
        assert!(added2.is_empty(), "已有同簇待办时不应再新增");
    }

    #[test]
    fn todo_queue_picks_selected_in_order_and_dedupes() {
        let mut todos = Vec::new();
        for (id, status) in [
            ("a", "todo"),
            ("b", "failed"),
            ("c", "done"),
            ("d", "running"),
            ("e", "todo"),
        ] {
            let t = TodoItem {
                id: id.into(),
                title: id.into(),
                status: status.into(),
                ..TodoItem::default()
            };
            todos.push(t);
        }
        let ids = vec!["b".into(), "a".into(), "b".into(), "c".into(), "d".into(), "e".into(), "zz".into()];
        assert_eq!(
            pick_queue_ids(&todos, &ids),
            vec!["b", "a", "e"],
            "队列应保持勾选顺序、去重、跳过已办 / 进行中 / 不存在的 id"
        );
    }

    #[test]
    fn interrupted_log_is_retry_eligible_only_when_marked_error() {
        // 应用退出中断后 init() 必须把 meta.status 写成 error；
        // 否则这里不放行、日志页也不显示「重新推进」按钮。
        assert!(retry_eligible_log_status("error"));
        for status in ["running", "waiting_confirm", "retried", "no_new", "done", ""] {
            assert!(!retry_eligible_log_status(status), "status={}", status);
        }
    }

    #[test]
    fn implement_timeout_allows_long_single_task() {
        assert!(
            IMPLEMENT_TIMEOUT_SECS > 60 * 60,
            "单个待办不再受 60 分钟限制"
        );
    }

    #[test]
    fn run_capture_reads_output_and_times_out() {
        let tmp = std::env::temp_dir();
        if cfg!(unix) {
            let (ok, out, _) = run_capture("/bin/sh", &["-c", "echo hi"], &tmp, &[], 5).unwrap();
            assert!(ok);
            assert!(out.contains("hi"));
            let err = run_capture("/bin/sleep", &["5"], &tmp, &[], 1).unwrap_err();
            assert!(err.contains("超时"), "{}", err);
        }
    }

    #[test]
    fn render_error_stack_keeps_component_path_and_redacts_secrets() {
        let raw = "TypeError: null is not an object (evaluating 'e.state')\n    at renderApp (/Users/alice/Projects/forge/src/main.js:1235:3)\n    at renderView (main.js:2047:11)\n    at boot (main.js:883:5)\nAuthorization: Bearer sk-secret-123 token=abc123";
        let clean = clean_stack_lines(raw, 2000);
        // 组件栈按层保留，不压成一行
        assert!(clean.contains("at renderApp"), "{}", clean);
        assert!(clean.contains("at renderView"), "{}", clean);
        assert!(clean.contains("at boot"), "{}", clean);
        assert!(clean.lines().count() >= 4, "{}", clean);
        // 令牌 / 用户路径脱敏，避免本地 bug 报告泄露
        assert!(!clean.contains("sk-secret-123"), "{}", clean);
        assert!(!clean.contains("abc123"), "{}", clean);
        assert!(!clean.contains("/Users/alice"), "{}", clean);
        assert!(clean.contains("[REDACTED]") && clean.contains("[USER]"), "{}", clean);
        // 超出上限直接截断，防止渲染循环撑爆 bugs.jsonl
        let long = "at frame\n".repeat(1000);
        assert!(clean_stack_lines(&long, 300).len() <= 300);
    }

    #[test]
    fn local_bug_component_stack_roundtrip_and_legacy_records() {
        let bug = LocalBug {
            id: "bug-1".into(),
            at: 1000,
            kind: "render-error".into(),
            message: "null is not an object".into(),
            context: "boot".into(),
            stack: "at renderProto (main.js:1:1)\n".into(),
            component_stack: "at renderApp\nat renderView\n".into(),
        };
        let json = serde_json::to_string(&bug).unwrap();
        assert!(json.contains("\"componentStack\""), "{}", json);
        assert!(json.contains("\"stack\""), "{}", json);
        let back: LocalBug = serde_json::from_str(&json).unwrap();
        assert_eq!(back.component_stack, bug.component_stack);
        assert_eq!(back.stack, bug.stack);
        // 旧 bugs.jsonl 没有 componentStack 字段，必须能反序列化为空串
        let legacy: LocalBug = serde_json::from_str(
            r#"{"id":"old","at":1,"kind":"ui-error","message":"x","context":""}"#,
        )
        .unwrap();
        assert_eq!(legacy.component_stack, "");
    }
}
