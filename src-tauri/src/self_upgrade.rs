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
const DISMISS_COOLDOWN_MS: u64 = 10 * 60 * 1000;
const SNIFF_TIMEOUT_SECS: u64 = 900;
const IMPLEMENT_TIMEOUT_SECS: u64 = 30 * 60;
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
}

static STATE: OnceLock<Mutex<SelfUpgradeState>> = OnceLock::new();
static WORKER_STARTED: AtomicBool = AtomicBool::new(false);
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

fn emit_state(app: &AppHandle, st: &SelfUpgradeState) {
    let _ = app.emit(EVENT_NAME, st);
}

/// 修改状态并落盘 + 广播。只在真正发生阶段/内容变化时调用，避免频繁写盘。
fn mutate<F: FnOnce(&mut SelfUpgradeState)>(app: &AppHandle, f: F) -> SelfUpgradeState {
    let st = {
        let mut g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g);
        g.updated_at = now_ms();
        refresh_derived(&mut g);
        g.clone()
    };
    persist(app, &st);
    emit_state(app, &st);
    st
}

/// 条件成立才修改并落盘，返回是否真的改了。
fn mutate_if<F: FnOnce(&mut SelfUpgradeState)>(
    app: &AppHandle,
    cond: impl FnOnce(&SelfUpgradeState) -> bool,
    f: F,
) -> Option<SelfUpgradeState> {
    let st = {
        let mut g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        if !cond(&g) {
            return None;
        }
        f(&mut g);
        g.updated_at = now_ms();
        refresh_derived(&mut g);
        g.clone()
    };
    persist(app, &st);
    emit_state(app, &st);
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
    let _ = app; // 保留参数便于以后按需节流广播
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
    let cfg_enabled = crate::config::load(&app).self_upgrade.unwrap_or(false);
    let mut st = load_persisted(&app);
    refresh_derived(&mut st);
    let now = now_ms();
    if cfg_enabled {
        st.enabled = true;
        match st.phase.as_str() {
            "sniffing" | "implementing" | "building" => {
                st.phase = "error".into();
                st.detail.clear();
                st.error = "上次自升级任务在应用退出时被中断，已保留本地源码改动；可点「立即嗅探」重新开始，或手动检查仓库".into();
                st.message = "上次自升级任务已中断".into();
            }
            "updating" => {
                let v = st.new_version.clone();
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
                // 新版本号保留给前端显示一次即可，下一次嗅探会覆盖
                st.next_attempt_at = now + 4000;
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
        st.next_attempt_at = 0;
    }
    st.updated_at = now;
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
            st.next_attempt_at = now + 800;
        }
        _ => {
            // 理论上关闭时已清理过渡态；兜底回到 idle
            st.phase = "idle".into();
            st.detail.clear();
            st.message = "已开启自升级，准备嗅探新技术 / 新功能…".into();
            st.next_attempt_at = now + 800;
        }
    }
}

fn apply_disable(st: &mut SelfUpgradeState) {
    let was_active = matches!(st.phase.as_str(), "sniffing" | "implementing");
    st.enabled = false;
    st.phase = "idle".into();
    st.message = if was_active {
        "已关闭自升级，并停止当前任务".into()
    } else {
        "已关闭自升级".into()
    };
    st.detail.clear();
    st.error.clear();
    st.items.clear();
    st.selected_ids.clear();
    st.intro.clear();
    st.proposal_id.clear();
    st.old_version.clear();
    st.new_version.clear();
    st.bundle_path.clear();
    st.result.clear();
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
    // 关闭：停止正在跑的 claude 子进程
    let was_active = {
        let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        matches!(g.phase.as_str(), "sniffing" | "implementing")
    };
    if was_active {
        crate::busy::global().stop_task("self-upgrade", "local");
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
        "pending_confirm" => return Err("已有候选等待确认，请先确认或跳过".into()),
        "pending_update" => return Err("新版本已构建就绪，请先确认更新".into()),
        "sniffing" | "implementing" | "building" => {
            return Err("自升级任务正在运行，请稍候".into())
        }
        _ => {}
    }
    Ok(mutate(app, |st| {
        st.phase = "idle".into();
        st.error.clear();
        st.detail.clear();
        st.message = "准备嗅探新技术 / 新功能…".into();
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
    Ok(st)
}

pub fn dismiss(app: &AppHandle) -> Result<SelfUpgradeState, String> {
    let cur = snapshot(app);
    if cur.phase != "pending_confirm" {
        return Err("当前没有等待确认的自升级候选".into());
    }
    Ok(mutate(app, |st| apply_dismiss(st, now_ms())))
}

pub fn install_update(app: &AppHandle) -> Result<SelfUpgradeState, String> {
    if !cfg!(target_os = "macos") {
        return Err("本机自升级目前仅支持 macOS（本地构建并替换 Forge.app）".into());
    }
    let cur = snapshot(app);
    if cur.phase != "pending_update" {
        return Err("当前没有已构建、等待确认的新版本".into());
    }
    if cur.bundle_path.trim().is_empty() || !Path::new(&cur.bundle_path).is_dir() {
        return Err("找不到已构建的 Forge.app，请点「立即嗅探」重新开始".into());
    }
    let dest = install_dest();
    let script = build_install_script(Path::new(&cur.bundle_path), &dest);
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
    let st = mutate(app, |st| {
        st.phase = "updating".into();
        st.detail.clear();
        st.error.clear();
        st.message = format!(
            "正在本机替换为 v{} 并重启（不会上传 GitHub）…",
            if st.new_version.is_empty() { "新版本".into() } else { st.new_version.clone() }
        );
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
            let st = mutate(&app, |st| {
                refresh_derived(st);
                st.source_dir = src.to_string_lossy().to_string();
                st.available = true;
                st.phase = "sniffing".into();
                st.detail.clear();
                st.error.clear();
                st.message = "正在嗅探新技术 / 新功能…".into();
            });
            if st.phase == "sniffing" && st.enabled {
                run_sniff_phase(&app, &src);
            }
        } else if phase == "implementing" {
            run_implement_phase(&app);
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
        crate::busy::global().stop_task("self-upgrade", "local");
        mutate_if(
            &app,
            |st| st.enabled && st.phase == phase,
            |st| {
                st.phase = "error".into();
                st.detail.clear();
                st.error = format!(
                    "{}超时（超过 {} 分钟），已停止。可点「立即嗅探」重试，或关闭自升级",
                    label,
                    secs / 60
                );
                st.message = format!("{}超时", label);
                st.next_attempt_at = now_ms() + 30 * 60 * 1000;
            },
        );
    });
}

fn finish_error_if(app: &AppHandle, phase: &'static str, msg: String) {
    mutate_if(
        app,
        |st| st.enabled && st.phase == phase,
        |st| {
            st.phase = "error".into();
            st.error = truncate(&msg, 1200);
            st.message = "自升级任务失败，可点「立即嗅探」重试".into();
            st.next_attempt_at = now_ms() + 30 * 60 * 1000;
        },
    );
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

fn event_detail(e: &crate::claude_runner::StreamEvent) -> Option<String> {
    use crate::claude_runner::StreamEvent;
    match e {
        StreamEvent::Notice { message } => Some(message.clone()),
        StreamEvent::Text { text } => Some(truncate(text, 240)),
        StreamEvent::Tool { name, .. } => Some(format!("调用工具：{}", name)),
        StreamEvent::Thinking { .. } => None,
        _ => None,
    }
}

fn run_sniff_phase(app: &AppHandle, _src: &Path) {
    let cfg = crate::config::load(app);
    let claude = match crate::claude_runner::find_claude(cfg.claude_bin.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            finish_error_if(app, "sniffing", format!("嗅探需要 Claude CLI：{}", e));
            return;
        }
    };
    if find_bin("npx").is_none() || find_bin("node").is_none() {
        finish_error_if(
            app,
            "sniffing",
            "嗅探需要本机 Node.js / npx（用于 find-skills 的 `npx skills find`）。请安装 Node.js 18+ 后重试".into(),
        );
        return;
    }
    let ws = std::env::temp_dir().join(format!("forge-self-upgrade-sniff-{}", uuid::Uuid::new_v4()));
    if let Err(e) = fs::create_dir_all(&ws) {
        finish_error_if(app, "sniffing", format!("创建临时工作目录失败：{}", e));
        return;
    }
    let _guard = TempDirGuard(ws.clone());
    if let Err(e) = write_builtin_skills(&ws) {
        finish_error_if(app, "sniffing", e);
        return;
    }

    let cur_version = read_pkg_version(_src).unwrap_or_else(|| "未知".into());
    let (bugs_summary, wheels_summary) = insight_context_lines(app);
    let prompt = format!(
        "{}\n\n---\n\n{}",
        crate::builtin_skills::policy_block(),
        build_sniff_prompt(&cur_version, &bugs_summary, &wheels_summary)
    );
    let _busy = crate::busy::BusyGuard::new("self-upgrade", "自升级：嗅探新技术 / 新功能", "");
    spawn_watchdog(app.clone(), "sniffing", "", SNIFF_TIMEOUT_SECS, "嗅探");

    let emit_app = app.clone();
    let emit = move |e: crate::claude_runner::StreamEvent| {
        if let Some(line) = event_detail(&e) {
            set_live_detail(&emit_app, line);
        }
    };
    let res = crate::claude_runner::run_chat_agent(
        &claude,
        &ws.to_string_lossy(),
        &prompt,
        cfg.model.as_deref(),
        Some(("self-upgrade", "local")),
        &[],
        &emit,
    );

    match res {
        Ok((_, raw)) => match parse_sniff_output(&raw) {
            Ok(out) => {
                for w in &out.wheels {
                    let _ = record_wheel(app, w.clone());
                }
                let items = out.items;
                let n = items.len();
                mutate_if(
                    app,
                    |st| st.enabled && st.phase == "sniffing",
                    |st| {
                        let now = now_ms();
                        st.items = items;
                        st.selected_ids.clear();
                        st.intro.clear();
                        st.error.clear();
                        st.detail.clear();
                        st.result.clear();
                        st.proposal_id = format!("su-{}-{}", now, &uuid::Uuid::new_v4().to_string()[..8]);
                        st.created_at = now;
                        st.old_version = cur_version.clone();
                        st.new_version.clear();
                        st.bundle_path.clear();
                        st.phase = "pending_confirm".into();
                        st.message = format!(
                            "嗅探到 {} 项可自我迭代的新技术 / 新功能，已暂停嗅探，等待你勾选确认",
                            n
                        );
                        // 确认前停止嗅探：phase 不在 idle，worker 不会再发起嗅探
                        st.next_attempt_at = 0;
                    },
                );
            }
            Err(e) => finish_error_if(app, "sniffing", format!("嗅探结果解析失败：{}", e)),
        },
        Err(e) => finish_error_if(app, "sniffing", format!("嗅探失败：{}", e)),
    }
}

fn run_implement_phase(app: &AppHandle) {
    let cur = snapshot(app);
    if !cur.enabled || cur.phase != "implementing" {
        return;
    }
    let Some(src) = detect_source_dir() else {
        finish_error_if(
            app,
            "implementing",
            "未检测到本地 Forge 源码目录，无法实现自我迭代".into(),
        );
        return;
    };
    let items = selected_items(&cur);
    if items.is_empty() {
        finish_error_if(app, "implementing", "没有选中任何要迭代的新功能".into());
        return;
    }
    let cfg = crate::config::load(app);
    let claude = match crate::claude_runner::find_claude(cfg.claude_bin.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            finish_error_if(app, "implementing", format!("自我迭代需要 Claude CLI：{}", e));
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
    let prompt = build_implement_prompt(&old_version, &items);
    let title = truncate(
        &items
            .iter()
            .map(|i| i.title.clone())
            .collect::<Vec<_>>()
            .join("、"),
        40,
    );
    let _busy = crate::busy::BusyGuard::new(
        "self-upgrade",
        &format!("自升级：实现 {} 项新功能（{}）", items.len(), title),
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
        |st| st.enabled && st.phase == "implementing",
        |st| {
            st.detail.clear();
            st.message = format!(
                "正在本机实现选中的 {} 项新功能（本地修改代码，不会上传 GitHub）…",
                items.len()
            );
        },
    );

    let emit_app = app.clone();
    let emit = move |e: crate::claude_runner::StreamEvent| {
        if let Some(line) = event_detail(&e) {
            set_live_detail(&emit_app, line);
        }
    };
    let res = crate::claude_runner::run_chat_agent(
        &claude,
        &src.to_string_lossy(),
        &prompt,
        cfg.model.as_deref(),
        Some(("self-upgrade", "local")),
        &agent_allowed_tools(),
        &emit,
    );
    let (_session, text) = match res {
        Ok(r) => r,
        Err(e) => {
            finish_error_if(app, "implementing", format!("自我迭代实现失败：{}", e));
            return;
        }
    };
    let still_active = {
        let g = state_lock().lock().unwrap_or_else(|e| e.into_inner());
        g.enabled && g.phase == "implementing" && g.proposal_id == cur.proposal_id
    };
    if !still_active {
        return;
    }

    set_live_detail(app, "代码已修改，正在整理版本号与 CHANGELOG…");
    let new_version = match ensure_version(&src, &old_version, &items) {
        Ok(v) => v,
        Err(e) => {
            finish_error_if(app, "implementing", format!("自我迭代后版本校验失败：{}", e));
            return;
        }
    };
    let Some(_) = mutate_if(
        app,
        |st| st.enabled && st.phase == "implementing" && st.proposal_id == cur.proposal_id,
        |st| {
            st.old_version = old_version.clone();
            st.new_version = new_version.clone();
            st.result = truncate(&text, 1800);
            st.phase = "building".into();
            st.detail.clear();
            st.error.clear();
            st.message = format!(
                "已实现选中的新功能，正在本地构建 v{}（不会上传 GitHub）…",
                new_version
            );
        },
    ) else {
        return;
    };

    set_live_detail(app, format!("正在本地构建 v{}…", new_version));
    let bundle = match build_local_bundle(&src, &new_version) {
        Ok(b) => b,
        Err(e) => {
            finish_error_if(app, "building", format!("本地构建失败：{}", e));
            return;
        }
    };
    let intro: Vec<String> = items
        .iter()
        .map(|it| {
            if it.summary.trim().is_empty() {
                it.title.clone()
            } else {
                format!("{}：{}", it.title, it.summary)
            }
        })
        .collect();
    mutate_if(
        app,
        |st| st.enabled && st.phase == "building" && st.proposal_id == cur.proposal_id,
        |st| {
            st.phase = "pending_update".into();
            st.bundle_path = bundle.to_string_lossy().to_string();
            st.intro = intro;
            st.detail.clear();
            st.error.clear();
            st.message = format!(
                "新版本 v{} 已在本机构建完成，已暂停嗅探，等待你确认后更新版本",
                new_version
            );
            st.next_attempt_at = 0;
        },
    );
}

// ---------- 提示词与候选解析 ----------

fn build_sniff_prompt(version: &str, bugs_summary: &str, wheels_summary: &str) -> String {
    format!(
        "你是 Forge 的自升级雷达。Forge 是一个本地桌面应用（Tauri 2 + Rust + 原生 JS + Vite，模型内核是本机 Claude Code CLI），\
当前版本 v{version}。已有能力包括：项目新建 / 导入、对话开发、原型与 UI 设计稿复刻、TAPD 缺陷修复、\
工具库的短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探。\n\n\
本地 bug 收集（默认开启，仅本机）最近记录：\n{bugs_summary}\n\n\
本机沉淀的优秀轮子 / 技能（默认开启，仅本机）：\n{wheels_summary}\n\n\
请使用 find-skills 技能（按技能说明运行 `npx skills find <关键词>`；每条命令单独执行，不要用 ; && | 拼接其他命令，也不要加 echo），\
搜索 1~3 个关键词，找出最近社区里适合融入 Forge 的新技术、agent skills 或工具做法；并结合上面本地 bug 与轮子沉淀，\
自主思考如何修复高频问题、优化**项目流程**（新建 / 导入 / 对话 / 原型 / UI / 验收）和**工具流程**（短视频 / Blender / Sculta / UP 主 / 嗅探），\
提出**多项**可自我迭代的新功能 / 修复 / 优化候选。\n\n\
硬性要求：\n\
1. 给出 3~5 项互不重复、不与现有能力重复、确实能提升 Forge 体验的候选；每项应当能在本地仓库一次聚焦迭代内完成（改 src/main.js / src/styles.css / src-tauri/src 等 + 测试）；\n\
2. 优先纳入：本地 bug 记录里出现频次高 / 影响大的修复、能直接改善项目流程或工具流程的优化、用社区轮子替换手写劣质实现；\n\
3. 不依赖必须配置的第三方付费 API Key，不涉及云端账号体系，不涉及多人协作；\n\
4. 自升级全程只在本地修改与构建，**不设计任何上传 GitHub / Gitee / 外网的步骤**；\n\
5. 不要执行 `npx skills add` 安装任何技能，不要读写工作目录以外的文件；\n\
6. 最终只输出一个 ```json 代码块（不要输出其它正文），结构严格如下：\n\
```json\n\
{{\"items\":[{{\"id\":\"feat-slug\",\"title\":\"简短中文标题\",\"summary\":\"一句话说明新增 / 修复 / 优化什么\",\"features\":[\"用户可见的新功能点 1\",\"新功能点 2\"],\"changes\":[\"预计改动位置：src/main.js 设置页新增开关\",\"src-tauri 新增命令\"],\"source\":\"依据的社区技能 / 工具 / 本地 bug 或轮子来源\",\"effort\":\"small 或 medium\"}}],\"wheels\":[{{\"name\":\"发现的优秀轮子 / 技能名\",\"purpose\":\"能做什么、适合用在哪\",\"source\":\"来源或安装命令\"}}]}}\n\
```\n\
如果 find-skills 搜索结果不足，也请基于已有知识给出可落地的候选，并在 source 里如实说明。"
    )
}

fn build_implement_prompt(old_version: &str, items: &[UpgradeItem]) -> String {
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
    format!(
        "你是 Forge 的本地自升级工程师。请直接在本地 Forge 源码仓库（当前工作目录）实现用户确认的以下新功能，\
当前版本 v{old_version}：\n{list}\n\
必须遵守：\n\
1. 先阅读仓库根目录 CLAUDE.md，遵守里面的硬性约定（版本号三处一致、长命令 async + spawn_blocking、\n\
   前端渲染转义、错误信息说人话、页面 iframe 保持 sandbox 且不要 allow-same-origin、绝不删除用户文件等）。\n\
2. 端到端完整实现：需要的前端界面 / 交互（src/main.js、src/styles.css）、Rust 命令（commands.rs + lib.rs 注册）、\n\
   以及对应的 Rust 单元测试 / UI 冒烟断言（scripts/ui_smoke.py）。\n\
3. **只在本机修改，绝不上传 GitHub**：禁止运行 `git push`、`gh`、`npm run gitee:sync`、`git tag` 推送、\n\
   `curl` / `wget` 上传、发布相关命令；不要改 git remote；只需在本地工作区留下代码改动。\n\
4. 用 `node scripts/version.mjs patch` 升级版本号（不要手改三处版本号），并在新版本对应的 CHANGELOG.md 小节里写清楚新增功能。\n\
5. 只允许使用读取 / 编辑仓库文件的工具，以及这些本地命令：`node scripts/version.mjs ...`、`npm run build`、\n\
   `npm run ver:check`、`cargo test --lib`（在 src-tauri 下或 `cd src-tauri && cargo test --lib`）、`cargo check`、\n\
   `git status` / `git diff`。不要安装新依赖、不要改网络配置。\n\
6. 实现后运行 `npm run build` 和 `cd src-tauri && cargo test --lib`，失败要修复到通过；不要执行 `npx tauri build`（外层会自动本地构建）。\n\
7. 完成后用中文简要总结：实现了哪些新功能、新版本号、验证结果。"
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
    Some(UpgradeItem {
        id,
        title,
        summary: v
            .get("summary")
            .and_then(|x| x.as_str())
            .map(|s| clean_item_string(s, 240))
            .unwrap_or_default(),
        features: string_list(v.get("features"), 8, 200),
        changes: string_list(v.get("changes"), 8, 200),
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
    format!(
        "#!/bin/bash\n\
set -euo pipefail\n\
# Forge 自升级本地安装脚本：只在当前电脑替换应用，不上传任何内容。\n\
sleep 1.4\n\
APP_DEST={dest_q}\n\
BUNDLE={bundle_q}\n\
pkill -f \"$APP_DEST/Contents/MacOS/forge-app\" 2>/dev/null || true\n\
sleep 0.5\n\
rm -rf \"$APP_DEST\"\n\
cp -a \"$BUNDLE\" \"$APP_DEST\"\n\
xattr -cr \"$APP_DEST\" 2>/dev/null || true\n\
if command -v codesign >/dev/null 2>&1; then\n\
  REQ_FILE=\"$(mktemp)\"\n\
  printf 'designated => identifier \"com.forge.workbench\"\\n' > \"$REQ_FILE\"\n\
  codesign --force --deep --sign - -r \"$REQ_FILE\" \"$APP_DEST\" >/dev/null 2>&1 || true\n\
  rm -f \"$REQ_FILE\"\n\
fi\n\
open -a \"$APP_DEST\"\n\
"
    )
}

fn install_dest() -> PathBuf {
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
fn build_local_bundle(root: &Path, version: &str) -> Result<PathBuf, String> {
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
    let (ok, out, err) = run_capture(
        &npx,
        &args,
        root,
        &envs,
        BUILD_TIMEOUT_SECS,
    )?;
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
        let p = build_sniff_prompt("2.31.2", "- [ui-error] 超时", "- pdfjs：解析 PDF");
        assert!(p.contains("find-skills"));
        assert!(p.contains("3~5"));
        assert!(p.contains("items"));
        assert!(p.contains("wheels"));
        assert!(p.contains("2.31.2"));
        assert!(p.contains("超时") && p.contains("pdfjs"));
        assert!(p.contains("项目流程") && p.contains("工具流程"));
        assert!(p.contains("本地 bug"));
        let imp = build_implement_prompt(
            "2.31.2",
            &[sample_item("a", "新功能 A"), sample_item("b", "新功能 B")],
        );
        assert!(imp.contains("新功能 A") && imp.contains("新功能 B"));
        assert!(imp.contains("git push"));
        assert!(imp.contains("不上传 GitHub"));
        assert!(imp.contains("CHANGELOG"));
        assert!(imp.contains("2.31.2"));
    }

    #[test]
    fn install_script_only_touches_local_app() {
        let s = build_install_script(Path::new("/tmp/build/Forge.app"), Path::new("/Applications/Forge.app"));
        assert!(s.contains("cp -a"));
        assert!(s.contains("/Applications/Forge.app"));
        assert!(s.contains("codesign"));
        assert!(s.contains("open -a"));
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
}
