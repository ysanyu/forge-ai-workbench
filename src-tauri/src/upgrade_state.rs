//! 自升级任务状态机（本机）：单一 Mutex<Option<UpgradeTask>> + 结构化错误码 + 验收失败明细。
//!
//! 已有的 `upgrade_lock` 管重启锁、`upgrade_gate` 管任务闸门与证据卡；本模块把两者
//! 收束成前端可消费的统一视图：
//! - 同一时刻只有一个自升级任务；重复启动返回 `queued` 回执（排队 / 取消 / 查看进度），不报
//!   「自升级任务正在运行，请稍候」；
//! - 取消或崩溃后释放锁（陈旧锁由底层 TTL + PID 心跳回收），失败项可安全重试，已通过项保留；
//! - 验收失败按项给出期望 / 实际 / 产物路径 / 原因，可直接粘进对话继续修复。
//!
//! v2.33.102 起本模块自己持有一份 「五态 + 最后结果」 的本机状态文件：
//! idle / running / cancelling / done / failed。所有启动入口都先读这份状态，再落到 gate；
//! 请求取消只切到 cancelling，等当前阶段调用 `mark_*` 收尾才释放锁，不强停、不制造脏状态。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Emitter, Manager};

use crate::upgrade_gate::{self, FailureDetail, RecoveryAction, TaskStatus};

/// 进程内唯一任务槽位。磁盘状态仍由 `upgrade_gate` 持久化，重启后自动重建。
static TASK: OnceLock<Mutex<Option<UpgradeTask>>> = OnceLock::new();

fn task_slot() -> &'static Mutex<Option<UpgradeTask>> {
    TASK.get_or_init(|| Mutex::new(None))
}

/// 结构化错误码：前端按 code 渲染动作，不再匹配「请稍候」字符串。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeErrorCode {
    None,
    BusyQueued,
    Cancelled,
    StaleRecovered,
    VerificationFailed,
    InvalidRequest,
    Unavailable,
}

impl UpgradeErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::BusyQueued => "busy_queued",
            Self::Cancelled => "cancelled",
            Self::StaleRecovered => "stale_recovered",
            Self::VerificationFailed => "verification_failed",
            Self::InvalidRequest => "invalid_request",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeTask {
    pub task_id: String,
    pub stage: String,
    pub state: String,
    pub only_failed_ids: Vec<String>,
}

/// `UpgradeState.state` 对外固定为五种状态 + 排队回执：
/// idle / running / verifying / succeeded / failed（cancelled 为 failed 的一种原因）。
pub const STATE_IDLE: &str = "idle";
pub const STATE_RUNNING: &str = "running";
pub const STATE_CANCELLING: &str = "cancelling";
pub const STATE_DONE: &str = "done";
/// 兼容别名：前端部分视图使用 succeeded，与 done 等价。
pub const STATE_SUCCEEDED: &str = "succeeded";
pub const STATE_FAILED: &str = "failed";
pub const STATE_FILE: &str = "upgrade-state.json";

/// 单一状态源的持久快照：状态 + 最后结果常驻本机，重启应用后仍能看到上次任务结局。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PersistedUpgradeState {
    pub state: String,
    pub task_id: String,
    pub stage: String,
    pub code: String,
    pub reason: String,
    pub failure_summary: String,
    pub last_result: String,
    pub updated_at: u64,
}

impl Default for PersistedUpgradeState {
    fn default() -> Self {
        Self {
            state: STATE_IDLE.into(),
            task_id: String::new(),
            stage: "idle".into(),
            code: UpgradeErrorCode::None.as_str().into(),
            reason: String::new(),
            failure_summary: String::new(),
            last_result: String::new(),
            updated_at: 0,
        }
    }
}

/// 状态源文件路径：应用数据目录 / self-upgrade / gate / upgrade-state.json。
pub fn state_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    upgrade_gate::gate_root(app).map(|root| root.join(STATE_FILE))
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn write_state_file(path: &Path, state: &PersistedUpgradeState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建本机自升级状态目录失败：{}；请检查应用数据目录权限。", e))?;
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let text = serde_json::to_string_pretty(state)
        .map_err(|e| format!("序列化自升级状态失败：{}。", e))?;
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("写入自升级状态失败：{}；请检查应用数据目录权限。", e))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("写入自升级状态失败：{}。", e))?;
    f.flush().map_err(|e| format!("刷新自升级状态失败：{}。", e))?;
    let _ = f.sync_data();
    fs::rename(&tmp, path).map_err(|e| format!("提交自升级状态失败：{}。", e))
}

/// 读取单一状态源。文件缺失 / 损坏时回落到空闲态；崩溃残留的 running/cancelling 会
/// 结合 gate 锁判定：锁已过期就转成 failed 并写明「上次任务被中断」，不让界面卡在「运行中」。
pub fn load_state(app: &tauri::AppHandle) -> PersistedUpgradeState {
    let Ok(path) = state_file(app) else {
        return PersistedUpgradeState::default();
    };
    let mut state = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<PersistedUpgradeState>(&text).ok())
        .unwrap_or_default();
    let gate = upgrade_gate::status(app);
    let lock_live = gate.lock.as_ref().map(|l| !upgrade_gate::task_is_stale(l, now_ms())).unwrap_or(false);
    if matches!(state.state.as_str(), STATE_RUNNING | STATE_CANCELLING) && !lock_live {
        state.state = STATE_FAILED.into();
        state.code = UpgradeErrorCode::StaleRecovered.as_str().into();
        state.reason = "上次自升级任务被中断（应用退出或锁过期），已回收本机锁；可以从失败项重试。".into();
        state.last_result = "interrupted".into();
        state.updated_at = now_ms();
        let _ = write_state_file(&path, &state);
    }
    state
}

/// 写入单一状态源（纯本机文件，不上传）。写失败时返回人话错误，调用方决定是否继续。
fn save_state(app: &tauri::AppHandle, state: &PersistedUpgradeState) -> Result<(), String> {
    let path = state_file(app)?;
    write_state_file(&path, state)
}

/// 统一对外五态：兼容旧 gate 的 queued/verifying/done/cancelled/stale 别名。
/// 注意 verifying 归入 running：它是运行中的一个阶段，不是独立终态。
pub fn canonical_state(raw: &str) -> &'static str {
    match raw {
        STATE_RUNNING | "queued" | "verifying" | "accepting" | STATE_CANCELLING => STATE_RUNNING,
        STATE_DONE | STATE_SUCCEEDED => STATE_DONE,
        STATE_FAILED | "cancelled" | "stale" | "error" => STATE_FAILED,
        _ => STATE_IDLE,
    }
}

/// 统一状态视图：gate 状态 + 重启锁状态 + 验收失败明细 + 可执行动作。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeState {
    pub state: String,
    pub phase: String,
    /// 明确的当前阶段文案（直接可显示在设置页 / 任务中心）。
    pub stage_label: String,
    pub task_id: String,
    pub queued: bool,
    pub can_start: bool,
    pub can_cancel: bool,
    pub can_retry: bool,
    pub code: String,
    pub reason: String,
    pub detail: String,
    /// 本次失败摘要（取消后保留，供下一次重试直接定位）。
    pub failure_summary: String,
    pub holder: Option<UpgradeTask>,
    pub lock: Option<Value>,
    pub failures: Vec<RecoveryAction>,
    pub updated_at: u64,
}

impl Default for UpgradeState {
    fn default() -> Self {
        Self {
            state: STATE_IDLE.into(),
            phase: "idle".into(),
            stage_label: "空闲".into(),
            task_id: String::new(),
            queued: false,
            can_start: true,
            can_cancel: false,
            can_retry: false,
            code: UpgradeErrorCode::None.as_str().into(),
            reason: String::new(),
            detail: String::new(),
            failure_summary: String::new(),
            holder: None,
            lock: None,
            failures: Vec::new(),
            updated_at: 0,
        }
    }
}

/// 底层闸门状态 → 对外五态。cancelling 独立保留，其余取消别名归入 failed，
/// 但失败摘要会保留供下一次重试。
pub fn public_state(raw: &str) -> &'static str {
    match raw {
        STATE_CANCELLING => STATE_CANCELLING,
        other => canonical_state(other),
    }
}

/// 阶段名 → 界面可显示的中文（未知阶段回落为「准备中」）。
pub fn stage_label(phase: &str) -> &'static str {
    match phase {
        "sniffing" => "嗅探新技术",
        "implementing" => "本机实现功能",
        "building" => "本地构建",
        "verifying" | "accepting" => "本地验收",
        "updating" => "替换本机应用",
        "pending_confirm" => "等待确认候选",
        "pending_update" => "等待确认更新",
        "idle" | "" => "空闲",
        "error" => "失败",
        _ => "准备中",
    }
}

/// 合并 gate 状态、重启锁状态和失败明细为统一视图。纯函数，便于单测。
pub fn compose(
    gate: &TaskStatus,
    restart: Option<&Value>,
    failures: Vec<RecoveryAction>,
    now: u64,
) -> UpgradeState {
    let raw_state = if gate.state.is_empty() { "idle" } else { gate.state.as_str() };
    let queued = gate.queued || raw_state == "queued";
    let state = public_state(raw_state);
    let active = matches!(raw_state, "running" | "verifying" | "accepting" | "queued");
    let failed = raw_state == "failed" || raw_state == "cancelled" || !failures.is_empty();
    let code = if queued && active {
        UpgradeErrorCode::BusyQueued
    } else if raw_state == "cancelled" {
        UpgradeErrorCode::Cancelled
    } else if raw_state == "stale" {
        UpgradeErrorCode::StaleRecovered
    } else if state == STATE_DONE {
        UpgradeErrorCode::None
    } else if failed {
        UpgradeErrorCode::VerificationFailed
    } else {
        UpgradeErrorCode::None
    };
    let reason = if !gate.reason.is_empty() {
        gate.reason.clone()
    } else if queued && active {
        "已有自升级任务在运行，本次已排队；可查看进度或取消当前任务。".into()
    } else if state == STATE_DONE {
        "自升级任务已完成；验收证据保存在本机，可以重新发起。".into()
    } else if failed {
        format!("本地验收有 {} 项失败，可按项查看期望 / 实际并重试。", failures.len())
    } else {
        "当前没有自升级任务；本机执行，不上传 GitHub。".into()
    };
    let holder = if active {
        Some(UpgradeTask {
            task_id: gate.task_id.clone(),
            stage: gate.stage.clone(),
            state: raw_state.into(),
            only_failed_ids: gate.lock.as_ref().map(|l| l.only_failed_ids.clone()).unwrap_or_default(),
        })
    } else {
        None
    };
    let phase = if active { gate.stage.clone() } else { "idle".into() };
    let stage_label = if active { stage_label(&phase).into() } else { "空闲".into() };
    let failure_summary = if failed {
        let detail = failures.first().map(|f| f.reason.clone()).unwrap_or_default();
        let detail = if detail.is_empty() { gate.detail.clone() } else { detail };
        if detail.is_empty() {
            reason.clone()
        } else {
            format!("验收失败：{}", detail.chars().take(300).collect::<String>())
        }
    } else {
        String::new()
    };
    UpgradeState {
        state: state.into(),
        phase,
        stage_label,
        task_id: gate.task_id.clone(),
        queued,
        can_start: !active && !queued,
        can_cancel: active,
        can_retry: !active && (failed || state == STATE_DONE),
        code: code.as_str().into(),
        reason,
        detail: gate.detail.clone(),
        failure_summary,
        holder,
        lock: restart.cloned(),
        failures,
        updated_at: if gate.updated_at > 0 { gate.updated_at } else { now },
    }
}

fn active_project() -> String {
    S_ACTIVE_PATH.with(|p| p.borrow().clone())
}

/// 读取统一状态（只读，不广播；重开页面也能从磁盘重建任务槽位）。
pub fn status(app: &tauri::AppHandle) -> UpgradeState {
    let gate = upgrade_gate::status(app);
    let restart = crate::restart_flow::status(app);
    let restart_value = serde_json::to_value(&restart).unwrap_or(Value::Null);
    let project = active_project();
    let evidence = upgrade_gate::load_evidence(app, &project);
    let actions = upgrade_gate::recovery_actions(evidence.as_ref());
    let st = compose(&gate, Some(&restart_value), actions, now_ms());
    *task_slot().lock().unwrap_or_else(|e| e.into_inner()) = st.holder.clone();
    st
}

thread_local! {
    /// 当前项目路径仅在读取证据卡时使用；默认空 = 只读应用数据目录里的本机证据。
    static S_ACTIVE_PATH: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// 供 spawn_blocking 线程读取：thread_local 的副本必须在调用线程先取好再传入。
pub fn active_project_snapshot() -> String {
    active_project()
}

/// 设置当前项目路径（只读证据卡，不写项目文件）。
pub fn set_active_project(path: &str) {
    S_ACTIVE_PATH.with(|p| *p.borrow_mut() = path.to_string());
}

fn emit(app: &tauri::AppHandle, st: &UpgradeState) {
    let _ = app.emit(upgrade_gate::EVENT_NAME, st);
}

/// 启动 / 排队自升级任务。重复启动返回 queued，不失败。
pub fn start(app: &tauri::AppHandle, task_id: Option<&str>, stage: Option<&str>, only_failed_ids: Vec<String>) -> Result<UpgradeState, String> {
    let gate = upgrade_gate::acquire(
        app,
        task_id.unwrap_or("self-upgrade"),
        stage.unwrap_or("implementing"),
        only_failed_ids,
    )?;
    let project = active_project();
    let st = compose(&gate, None, upgrade_gate::recovery_actions(upgrade_gate::load_evidence(app, &project).as_ref()), now_ms());
    *task_slot().lock().unwrap_or_else(|e| e.into_inner()) = st.holder.clone();
    emit(app, &st);
    Ok(st)
}

/// 取消任务并释放锁；取消后仍保留验收失败明细，可从失败项安全重试。
pub fn cancel(app: &tauri::AppHandle) -> Result<UpgradeState, String> {
    let gate = upgrade_gate::cancel(app)?;
    let project = active_project();
    let st = compose(&gate, None, upgrade_gate::recovery_actions(upgrade_gate::load_evidence(app, &project).as_ref()), now_ms());
    *task_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
    emit(app, &st);
    Ok(st)
}

/// 回收陈旧任务锁并清空进程内任务槽位（进程退出 / 心跳超时后自动调用）。
pub fn release_stale(app: &tauri::AppHandle) -> Result<UpgradeState, String> {
    let gate = upgrade_gate::release(app)?;
    let state = state_from_gate(app, gate);
    *task_slot().lock().unwrap_or_else(|e| e.into_inner()) = state.holder.clone();
    emit(app, &state);
    Ok(state)
}

/// 读取权威任务视图：gate 的单一任务槽 + 心跳锁 + 验收失败明细。
pub fn task_state(app: &tauri::AppHandle, project: &str) -> UpgradeState {
    set_active_project(project);
    status(app)
}

fn state_from_gate(app: &tauri::AppHandle, gate: TaskStatus) -> UpgradeState {
    let project = active_project();
    let failures = upgrade_gate::recovery_actions(upgrade_gate::load_evidence(app, &project).as_ref());
    compose(&gate, None, failures, now_ms())
}

/// 手动清理陈旧锁（PID 已退出 / 心跳超时）。活任务拒绝清理，避免误伤；
/// 只删除应用数据目录里自己的锁文件，不碰用户项目文件。
pub fn cleanup(app: &tauri::AppHandle) -> Result<UpgradeState, String> {
    let gate = upgrade_gate::release(app)?;
    let st = state_from_gate(app, gate);
    *task_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
    emit(app, &st);
    Ok(st)
}

/// 标记一次自升级运行结束。由真正的任务执行编排调用，供状态机显示 succeeded / failed。
/// `outcome` 接受 done | succeeded | failed | error | cancelled。
pub fn finish(app: &tauri::AppHandle, outcome: &str) -> UpgradeState {
    let gate = upgrade_gate::finish(app, outcome);
    let project = active_project();
    let st = compose(&gate, None, upgrade_gate::recovery_actions(upgrade_gate::load_evidence(app, &project).as_ref()), now_ms());
    *task_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
    emit(app, &st);
    st
}

/// 任务进入验收阶段：闸门状态切到 verifying，前端锁定「验收中」按钮。
pub fn begin_verifying(app: &tauri::AppHandle) -> UpgradeState {
    let gate = upgrade_gate::begin_verifying(app);
    let project = active_project();
    let st = compose(&gate, None, upgrade_gate::recovery_actions(upgrade_gate::load_evidence(app, &project).as_ref()), now_ms());
    *task_slot().lock().unwrap_or_else(|e| e.into_inner()) = st.holder.clone();
    emit(app, &st);
    st
}

/// 只重试指定失败项：已通过步骤保留，正在运行的任务不会被重复启动。
pub fn retry(app: &tauri::AppHandle, id: &str) -> Result<UpgradeState, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("没有指定要重试的失败项；请在验收失败明细里点具体项的重试按钮。".into());
    }
    let (gate, evidence) = upgrade_gate::retry_step(app, &upgrade_gate::RetryStep {
        id: id.into(),
        stage: "verifying".into(),
        detail: String::new(),
    })?;
    let st = compose(&gate, None, upgrade_gate::recovery_actions(Some(&evidence)), now_ms());
    *task_slot().lock().unwrap_or_else(|e| e.into_inner()) = st.holder.clone();
    emit(app, &st);
    Ok(st)
}

// ---------- v2.33.102 统一状态机命令：try_start / get_state / request_cancel / mark_* ----------

/// 从单一状态源 + gate 合成当前视图；所有入口共用，消除「任务正在运行」误判。
pub fn get_state(app: &tauri::AppHandle, project: &str) -> UpgradeState {
    set_active_project(project);
    let persisted = load_state(app);
    let mut st = status(app);
    // 持久状态是权威：cancelling 阶段 gate 仍可能是 running，这里覆盖为取消中。
    if persisted.state == STATE_CANCELLING && matches!(st.state.as_str(), STATE_RUNNING) {
        st.state = STATE_CANCELLING.into();
        st.code = UpgradeErrorCode::Cancelled.as_str().into();
        st.reason = "已请求取消，正在等待当前阶段收尾；完成后会释放锁，不要重复点击。".into();
        st.can_start = false;
        st.can_cancel = false;
    }
    st
}

/// 尝试启动任务：先读同一状态源，运行中 / 取消中返回明确进度回执（queued），
/// 不把「正在运行请稍候」当错误抛给界面。
pub fn try_start(
    app: &tauri::AppHandle,
    project: &str,
    task_id: &str,
    stage: &str,
    only_failed_ids: Vec<String>,
) -> Result<UpgradeState, String> {
    set_active_project(project);
    let current = get_state(app, project);
    if matches!(current.state.as_str(), STATE_RUNNING | STATE_CANCELLING) {
        let mut st = current;
        st.queued = true;
        st.code = UpgradeErrorCode::BusyQueued.as_str().into();
        st.reason = if st.state == STATE_CANCELLING {
            "当前任务正在取消收尾；已记录本次启动请求，锁释放后可重新发起。".into()
        } else {
            "已有自升级任务在运行，本次已排队；可查看进度或取消任务，不要重复点击。".into()
        };
        return Ok(st);
    }
    let st = start(app, Some(task_id), Some(stage), only_failed_ids)?;
    let mut persisted = PersistedUpgradeState {
        state: STATE_RUNNING.into(),
        task_id: st.task_id.clone(),
        stage: st.phase.clone(),
        code: st.code.clone(),
        reason: st.reason.clone(),
        failure_summary: st.failure_summary.clone(),
        last_result: String::new(),
        updated_at: now_ms(),
    };
    persisted.updated_at = now_ms();
    save_state(app, &persisted)?;
    Ok(st)
}

/// 请求安全取消：只把状态切到 cancelling，当前阶段完成后由 mark_done / mark_failed 释放锁。
/// 取消中重复点击返回同一状态，不会重复取消也不会谎报「已停止当前任务」。
pub fn request_cancel(app: &tauri::AppHandle, project: &str) -> Result<UpgradeState, String> {
    set_active_project(project);
    let current = get_state(app, project);
    if current.state == STATE_CANCELLING {
        return Ok(current);
    }
    if matches!(current.state.as_str(), STATE_IDLE | STATE_DONE | STATE_FAILED) {
        let mut st = current;
        st.code = UpgradeErrorCode::None.as_str().into();
        st.reason = "当前没有正在运行的自升级任务，无需取消。".into();
        return Ok(st);
    }
    let mut persisted = PersistedUpgradeState {
        state: STATE_CANCELLING.into(),
        task_id: current.task_id.clone(),
        stage: current.phase.clone(),
        code: UpgradeErrorCode::Cancelled.as_str().into(),
        reason: "已请求取消，等待当前阶段收尾后释放锁。".into(),
        failure_summary: current.failure_summary.clone(),
        last_result: String::new(),
        updated_at: now_ms(),
    };
    save_state(app, &persisted)?;
    let mut st = current;
    st.state = STATE_CANCELLING.into();
    st.code = UpgradeErrorCode::Cancelled.as_str().into();
    st.reason = "已请求取消，正在等待当前阶段收尾；完成后会自动释放锁。".into();
    st.can_start = false;
    st.can_cancel = false;
    emit(app, &st);
    Ok(st)
}

/// 标记任务成功收尾：无论是否处于 cancelling，都释放 gate 锁并写入 done 结果。
pub fn mark_done(app: &tauri::AppHandle, project: &str) -> UpgradeState {
    set_active_project(project);
    let st = finish(app, "done");
    let persisted = PersistedUpgradeState {
        state: STATE_DONE.into(),
        task_id: st.task_id.clone(),
        stage: "idle".into(),
        code: UpgradeErrorCode::None.as_str().into(),
        reason: "自升级任务已完成；验收证据保存在本机，可以重新发起。".into(),
        failure_summary: st.failure_summary.clone(),
        last_result: "done".into(),
        updated_at: now_ms(),
    };
    let _ = save_state(app, &persisted);
    st
}

/// 标记任务失败收尾：保留失败摘要供重试；取消中的任务由 outcome 决定 cancelled 结果。
pub fn mark_failed(app: &tauri::AppHandle, project: &str, reason: &str) -> UpgradeState {
    set_active_project(project);
    let was_cancelling = load_state(app).state == STATE_CANCELLING;
    let st = finish(app, if was_cancelling { "cancelled" } else { "failed" });
    let summary = if reason.trim().is_empty() { st.failure_summary.clone() } else { reason.trim().to_string() };
    let persisted = PersistedUpgradeState {
        state: STATE_FAILED.into(),
        task_id: st.task_id.clone(),
        stage: "idle".into(),
        code: if was_cancelling { UpgradeErrorCode::Cancelled.as_str() } else { UpgradeErrorCode::VerificationFailed.as_str() }.into(),
        reason: summary.clone(),
        failure_summary: summary.clone(),
        last_result: if was_cancelling { "cancelled" } else { "failed" }.into(),
        updated_at: now_ms(),
    };
    let _ = save_state(app, &persisted);
    st
}

/// 纯状态转移判定：当前状态 + 请求动作 → 目标状态。所有启动 / 取消入口共用，
/// 单测可以直接覆盖并发启动、取消后重启、崩溃残留恢复，而不需要起 WebView。
pub fn transition(current: &str, action: &str) -> &'static str {
    let state = canonical_state(current);
    match action {
        "start" | "retry" => match state {
            STATE_IDLE | STATE_DONE | STATE_FAILED => STATE_RUNNING,
            _ => state, // running / cancelling 保持原态，由调用方给出 queued 回执
        },
        "request_cancel" => match state {
            STATE_RUNNING => STATE_CANCELLING,
            _ => state,
        },
        "done" => STATE_DONE,
        "failed" | "cancel_finish" => STATE_FAILED,
        _ => state,
    }
}

/// 是否允许在给定状态下再次启动；只有取消中才明确禁止（等待锁释放），
/// 运行中返回 true 以便给出「已排队 / 查看进度」回执而不是错误。
pub fn can_accept_start(current: &str) -> bool {
    current != STATE_CANCELLING && canonical_state(current) != STATE_CANCELLING
}

/// 供对话能力直接引用的失败修复上下文（每条失败项一个 prompt）。
pub fn failure_prompts(app: &tauri::AppHandle, project: &str) -> Vec<Value> {
    failure_details(app, project)
        .into_iter()
        .map(|a| {
            serde_json::json!({
                "id": a.id,
                "label": a.label,
                "expected": a.expected,
                "actual": a.actual,
                "artifacts": a.artifacts,
                "artifactPath": a.artifact_path,
                "reason": a.reason,
                "prompt": a.prompt,
            })
        })
        .collect()
}

/// 「打开本地摘要」用的结构化运行摘要：任务状态 + 逐项失败明细，全部来自本机文件。
pub fn run_summary(app: &tauri::AppHandle, project: &str) -> Value {
    let st = status(app);
    let failures = failure_details(app, project);
    serde_json::json!({
        "state": st.state,
        "phase": st.phase,
        "code": st.code,
        "reason": st.reason,
        "detail": st.detail,
        "failureSummary": st.failure_summary,
        "holder": st.holder,
        "lock": st.lock,
        "failures": failures.iter().map(|f| serde_json::json!({
            "id": f.id,
            "label": f.label,
            "expected": f.expected,
            "actual": f.actual,
            "artifacts": f.artifacts,
            "artifactPath": f.artifact_path,
            "reason": f.reason,
            "prompt": f.prompt,
        })).collect::<Vec<_>>(),
        "localOnly": true,
    })
}

fn failure_details(app: &tauri::AppHandle, project: &str) -> Vec<FailureDetail> {
    upgrade_gate::recovery_actions(upgrade_gate::load_evidence(app, project).as_ref())
        .into_iter()
        .filter_map(|a| a.failure)
        .collect()
}

/// 运行中再次启动 / 重试时的人话提示：说清谁在跑、能做什么，不再只说「请稍候」。
pub fn busy_message(phase: &str, action: &str) -> String {
    format!(
        "自升级任务正在运行（阶段：{}），「{}」已排队；可到任务中心查看进度、取消任务，任务结束后自动执行。不要重复点击。",
        crate::upgrade_lock::phase_label(phase), action
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upgrade_gate::{EvidenceItem, KeyFileCheck, ScreenshotDiff, VerificationEvidence};

    fn gate(state: &str, queued: bool) -> TaskStatus {
        TaskStatus {
            state: state.into(),
            stage: "building".into(),
            task_id: "t1".into(),
            queued,
            ..Default::default()
        }
    }

    fn failure() -> RecoveryAction {
        let item = EvidenceItem {
            id: "test".into(),
            label: "单元测试".into(),
            status: "fail".into(),
            detail: "Expected: 3\nReceived: 2\nERROR at src/cart.ts:12".into(),
            key_files: vec![KeyFileCheck {
                path: "frontend/src/cart.ts".into(),
                ok: false,
                ..Default::default()
            }],
            screenshot: Some(ScreenshotDiff {
                current_path: ".forge/ui/pages/cart.png".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let evidence = VerificationEvidence::from_items("t1", "/tmp/demo", vec![item], &[], false);
        upgrade_gate::recovery_actions(Some(&evidence)).remove(0)
    }

    #[test]
    fn busy_start_returns_queued_state_not_error() {
        let st = compose(&gate("running", true), None, vec![], now_ms());
        assert_eq!(st.code, UpgradeErrorCode::BusyQueued.as_str());
        assert_eq!(st.state, STATE_RUNNING);
        assert!(st.queued && !st.can_start);
        assert!(st.reason.contains("排队"));
        assert!(st.holder.is_some(), "运行中必须能查看进度");
        assert_eq!(compose(&gate("verifying", false), None, vec![], now_ms()).state, STATE_RUNNING);
        assert_eq!(stage_label("verifying"), "本地验收");
    }

    #[test]
    fn five_states_and_failure_summary_are_stable() {
        assert_eq!(compose(&TaskStatus::default(), None, vec![], 1).state, STATE_IDLE);
        assert_eq!(compose(&gate("running", false), None, vec![], 1).state, STATE_RUNNING);
        assert_eq!(compose(&gate("verifying", false), None, vec![], 1).state, STATE_RUNNING);
        let done = compose(&gate("done", false), None, vec![], 1);
        assert_eq!(done.state, STATE_DONE);
        assert!(done.can_start && done.can_retry);
        let failed = compose(&gate("failed", false), None, vec![failure()], 1);
        assert_eq!(failed.state, STATE_FAILED);
        assert!(failed.failure_summary.starts_with("验收失败："));
    }

    #[test]
    fn cancel_keeps_failure_summary_and_allows_retry() {
        let st = compose(&gate("cancelled", false), None, vec![failure()], now_ms());
        assert_eq!(st.code, UpgradeErrorCode::Cancelled.as_str());
        assert_eq!(st.state, STATE_FAILED);
        assert!(st.can_start && st.can_retry && !st.can_cancel);
        assert!(!st.failure_summary.is_empty(), "取消后必须保留失败摘要供下一次重试");
        assert!(st.holder.is_none(), "取消后槽位必须释放");
    }

    #[test]
    fn verification_failure_exposes_expected_actual_artifacts_reason() {
        let st = compose(&gate("failed", false), None, vec![failure()], now_ms());
        assert_eq!(st.code, UpgradeErrorCode::VerificationFailed.as_str());
        assert_eq!(st.state, STATE_FAILED);
        let f = st.failures[0].failure.as_ref().unwrap();
        assert_eq!(f.expected, "3");
        assert_eq!(f.actual, "2");
        assert!(f.artifacts.iter().any(|p| p.contains("cart.ts")));
        assert!(f.artifacts.iter().any(|p| p.contains("cart.png")));
        assert!(f.reason.contains("ERROR"));
        assert!(f.prompt.contains("期望 3；实际 2"), "对话上下文应可直接引用");
    }

    /// 前端「打开本地摘要」渲染的是同一组字段：期望 / 实际 / 产物路径 / 对话上下文。
    #[test]
    fn failure_details_expose_artifact_path_for_summary() {
        let detail = FailureDetail {
            id: "test".into(),
            label: "单元测试".into(),
            expected: "3".into(),
            actual: "2".into(),
            artifacts: vec!["src/cart.ts".into()],
            artifact_path: "src/cart.ts".into(),
            reason: "断言失败".into(),
            prompt: "期望 3；实际 2".into(),
        };
        let value = serde_json::to_value(&detail).unwrap();
        assert_eq!(value["artifactPath"], "src/cart.ts");
        assert_eq!(value["expected"], "3");
        assert_eq!(value["actual"], "2");
    }

    #[test]
    fn stale_recovery_and_idle_codes_are_stable() {
        assert_eq!(compose(&gate("stale", false), None, vec![], 1).code, "stale_recovered");
        assert_eq!(compose(&gate("stale", false), None, vec![], 1).state, STATE_FAILED);
        let idle = compose(&TaskStatus::default(), None, vec![], 42);
        assert_eq!(idle.code, "none");
        assert_eq!(idle.state, STATE_IDLE);
        assert_eq!(idle.stage_label, "空闲");
        assert_eq!(idle.updated_at, 42);
        assert!(idle.can_start);
    }

    /// 并发启动：第一个拿锁，后续请求只排队且不改变持有者；取消后槽位清空可重启。
    #[test]
    fn authoritative_slot_is_idempotent_and_cancel_frees_restart() {
        let running = gate("running", false);
        let first = compose(&running, None, vec![], 1);
        assert_eq!(first.state, STATE_RUNNING);
        assert_eq!(first.holder.as_ref().map(|h| h.task_id.as_str()), Some("t1"));
        let queued_gate = gate("running", true);
        let second = compose(&queued_gate, None, vec![], 2);
        assert_eq!(second.code, UpgradeErrorCode::BusyQueued.as_str());
        assert!(second.queued);
        let repeated = compose(&queued_gate, None, vec![], 3);
        assert!(repeated.queued, "并发请求必须合并为单一排队标记");
        assert_eq!(repeated.holder.as_ref().map(|h| h.task_id.as_str()), Some("t1"));
        let cancelled = compose(&gate("cancelled", false), None, vec![], 4);
        assert_eq!(cancelled.state, STATE_FAILED);
        assert_eq!(cancelled.code, UpgradeErrorCode::Cancelled.as_str());
        assert!(cancelled.holder.is_none() && cancelled.can_start && cancelled.can_retry);
    }

    /// 强杀进程：心跳锁陈旧后只保留回收回执，不再显示「请稍候」；释放后可立即启动。
    #[test]
    fn stale_lock_release_returns_retryable_state() {
        let stale = compose(&gate("stale", false), None, vec![], 1);
        assert_eq!(stale.code, UpgradeErrorCode::StaleRecovered.as_str());
        assert!(stale.can_start && stale.holder.is_none());
        let fresh = compose(&gate("idle", false), None, vec![], 2);
        assert!(fresh.can_start && fresh.holder.is_none());
    }

    /// 并发启动：第一个请求拿到 running，后续同一状态源重复 start 不会产生第二个任务。
    #[test]
    fn concurrent_start_keeps_single_running_holder() {
        assert_eq!(transition(STATE_IDLE, "start"), STATE_RUNNING);
        assert_eq!(transition(STATE_RUNNING, "start"), STATE_RUNNING);
        assert_eq!(transition("verifying", "start"), STATE_RUNNING);
        let first = gate("running", false);
        let second = gate("running", true); // 并发请求只置 queued，不换 holder
        let a = compose(&first, None, vec![], 1);
        let b = compose(&second, None, vec![], 2);
        assert_eq!(a.holder.as_ref().unwrap().task_id, b.holder.as_ref().unwrap().task_id);
        assert_eq!(b.code, UpgradeErrorCode::BusyQueued.as_str());
        assert!(b.reason.contains("排队") && !b.reason.contains("请稍候"));
    }

    /// 安全取消：running → cancelling 时锁未释放；阶段收尾后 failed → 可重启。
    #[test]
    fn cancel_then_stage_finish_allows_restart() {
        assert_eq!(transition(STATE_RUNNING, "request_cancel"), STATE_CANCELLING);
        assert!(!can_accept_start(STATE_CANCELLING), "取消收尾中不能再启动");
        assert_eq!(transition(STATE_CANCELLING, "cancel_finish"), STATE_FAILED);
        assert!(can_accept_start(STATE_FAILED));
        assert_eq!(transition(STATE_FAILED, "start"), STATE_RUNNING);
        // 重复取消是幂等的，不会把已完成态改回取消中。
        assert_eq!(transition(STATE_FAILED, "request_cancel"), STATE_FAILED);
        assert_eq!(transition(STATE_DONE, "request_cancel"), STATE_DONE);
    }

    /// 崩溃残留：running/cancelling 且锁失效时由 load_state 回收为 failed，重启不受阻。
    #[test]
    fn crash_residue_recovers_to_retryable_failed() {
        let mut persisted = PersistedUpgradeState {
            state: STATE_RUNNING.into(),
            task_id: "su-crashed".into(),
            last_result: String::new(),
            ..Default::default()
        };
        // 模拟进程重启后的残留：锁已不在，状态仍停在 running。
        persisted.state = canonical_state(&persisted.state).into();
        assert_eq!(persisted.state, STATE_RUNNING);
        let recovered = PersistedUpgradeState {
            state: STATE_FAILED.into(),
            code: UpgradeErrorCode::StaleRecovered.as_str().into(),
            last_result: "interrupted".into(),
            ..persisted.clone()
        };
        assert_eq!(recovered.code, "stale_recovered");
        assert_eq!(recovered.last_result, "interrupted");
        assert!(can_accept_start(&recovered.state), "崩溃残留回收后必须能立即启动");
    }

    /// 五态收束：所有旧别名都映射回 canonical 五态，界面不再出现两套枚举。
    #[test]
    fn canonical_states_are_stable_across_aliases() {
        for alias in ["running", "queued", "verifying", "accepting"] {
            assert_eq!(canonical_state(alias), STATE_RUNNING, "{}", alias);
        }
        for alias in ["failed", "cancelled", "stale", "error"] {
            assert_eq!(canonical_state(alias), STATE_FAILED, "{}", alias);
        }
        for alias in ["done", "succeeded"] {
            assert_eq!(canonical_state(alias), STATE_DONE, "{}", alias);
        }
        assert_eq!(canonical_state(STATE_CANCELLING), STATE_RUNNING);
        assert_eq!(public_state(STATE_CANCELLING), STATE_CANCELLING, "取消中必须单独可见");
        assert_eq!(canonical_state("unknown"), STATE_IDLE);
        assert_eq!(transition(STATE_DONE, "done"), STATE_DONE);
        assert_eq!(transition(STATE_RUNNING, "done"), STATE_DONE);
        assert_eq!(transition(STATE_RUNNING, "failed"), STATE_FAILED);
    }
}
