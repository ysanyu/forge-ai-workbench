//! 工具任务统一事件协议（v2.33.92）。
//!
//! 短视频 / Blender / Sculta / UP 主 / 嗅探共用一套 `taskId` 与事件名：
//! `started → progress* → (exited | failed | cancelled)`。
//!
//! 本模块只放**纯函数**，不碰 AppHandle、不碰磁盘，便于单测覆盖：
//! - 事件名 / 事件顺序是否合法；
//! - 同一 taskId 的状态推进（终态后不再被迟到的 progress 覆盖）；
//! - 取消幂等（第二次取消不再产生新的终止动作）；
//! - 应用重启后遗留的 `running` 状态如何统一回收。
//!
//! 真正的发射 / 子进程回收仍在 `tasks.rs` / `jobs.rs`；本模块是它们的协议守卫。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const STARTED: &str = "started";
pub const PROGRESS: &str = "progress";
pub const CANCELLED: &str = "cancelled";
pub const EXITED: &str = "exited";
pub const FAILED: &str = "failed";

/// 工具任务统一信封（前端只需关心这些字段）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolTaskEvent {
    pub task_id: String,
    pub event: String,
    pub kind: String,
    pub status: String,
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub progress: Option<u32>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub at: u64,
    /// 子进程退出码；只有 exited / failed 才可能有值。
    #[serde(default)]
    pub exit_code: Option<i32>,
}

impl ToolTaskEvent {
    pub fn is_terminal(&self) -> bool {
        matches!(self.event.as_str(), CANCELLED | EXITED | FAILED)
    }

    /// 事件名必须属于统一协议，taskId 不能为空。
    pub fn is_valid(&self) -> bool {
        !self.task_id.trim().is_empty()
            && matches!(
                self.event.as_str(),
                STARTED | PROGRESS | CANCELLED | EXITED | FAILED
            )
    }
}

/// 判断一个事件序列是否合法：同一 taskId 必须先 started，
/// 终态之后不允许再出现任何事件（迟到的子进程退出不能复活已取消的任务）。
pub fn events_in_order(events: &[ToolTaskEvent]) -> bool {
    let Some(first) = events.first() else { return true };
    if !first.is_valid() || first.event != STARTED {
        return false;
    }
    let mut terminal = false;
    for ev in events {
        if !ev.is_valid() || ev.task_id != first.task_id {
            return false;
        }
        if terminal {
            return false;
        }
        if ev.is_terminal() {
            terminal = true;
        }
    }
    true
}

/// 按 taskId 汇总的最新状态。每个任务独立，绝不会被另一条任务的进度覆盖。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskSlot {
    pub event: String,
    pub status: String,
    pub stage: String,
    pub progress: Option<u32>,
    pub summary: String,
    pub exit_code: Option<i32>,
    pub updated_at: u64,
}

/// 把一条事件合并进按 taskId 分片的 store。返回是否真的发生了变化。
/// 终态是黏性的：已结束的任务收到迟到 progress 时直接忽略，避免状态卡死 / 回跳。
pub fn apply_event(store: &mut HashMap<String, TaskSlot>, ev: &ToolTaskEvent) -> bool {
    if !ev.is_valid() {
        return false;
    }
    let slot = store.entry(ev.task_id.clone()).or_default();
    if slot.is_terminal() || ev.at < slot.updated_at {
        return false;
    }
    let changed = slot.event != ev.event
        || slot.status != ev.status
        || slot.stage != ev.stage
        || slot.progress != ev.progress
        || slot.summary != ev.summary
        || slot.exit_code != ev.exit_code;
    slot.event = ev.event.clone();
    slot.status = ev.status.clone();
    slot.stage = ev.stage.clone();
    slot.progress = ev.progress;
    slot.summary = ev.summary.clone();
    slot.exit_code = ev.exit_code;
    slot.updated_at = ev.at;
    changed
}

impl TaskSlot {
    pub fn is_terminal(&self) -> bool {
        matches!(self.event.as_str(), CANCELLED | EXITED | FAILED)
    }
}

/// 取消登记：同一 taskId 第二次取消返回 false（幂等），不会再触发一次进程树终止。
pub fn mark_cancel_requested(cancelled: &mut HashMap<String, u64>, task_id: &str, now: u64) -> bool {
    if cancelled.contains_key(task_id) {
        return false;
    }
    cancelled.insert(task_id.to_string(), now);
    true
}

/// 应用重启后的遗留任务回收结果：只把 still-running 标成失败，
/// 保留原阶段 / 进度 / 已用时，不删除任何文件或产物。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecoveredTask {
    pub task_id: String,
    pub event: String,
    pub status: String,
    pub stage: String,
    pub progress: Option<u32>,
    pub duration_ms: u64,
}

pub fn recover_stale(records: &[(String, String, String, Option<u32>, u64, u64)], now: u64) -> Vec<RecoveredTask> {
    records
        .iter()
        .filter(|(_, status, _, _, _, _)| status == "running")
        .map(|(id, _, stage, progress, started_at, updated_at)| {
            let run_until = if *updated_at > *started_at { *updated_at } else { *started_at };
            RecoveredTask {
                task_id: id.clone(),
                event: FAILED.to_string(),
                status: "failed".to_string(),
                stage: format!("中断于：{}", stage.chars().take(140).collect::<String>()),
                progress: *progress,
                duration_ms: run_until.saturating_sub(*started_at),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(task: &str, event: &str, at: u64) -> ToolTaskEvent {
        ToolTaskEvent {
            task_id: task.into(),
            event: event.into(),
            kind: "video".into(),
            status: if event == EXITED { "done".into() } else { "running".into() },
            stage: "渲染中".into(),
            progress: Some(42),
            summary: String::new(),
            at,
            exit_code: None,
        }
    }

    #[test]
    fn contract_accepts_lifecycle_and_rejects_bad_order() {
        let ok = vec![ev("t1", STARTED, 1), ev("t1", PROGRESS, 2), ev("t1", EXITED, 3)];
        assert!(events_in_order(&ok));
        assert!(!events_in_order(&[ev("t1", PROGRESS, 1), ev("t1", EXITED, 2)]));
        assert!(!events_in_order(&[ev("t1", STARTED, 1), ev("t1", EXITED, 2), ev("t1", PROGRESS, 3)]));
        let wrong_id = ev("t2", PROGRESS, 2);
        assert!(!events_in_order(&[ev("t1", STARTED, 1), wrong_id]));
    }

    #[test]
    fn task_id_scoped_store_never_overwrites_another_task() {
        let mut store = HashMap::new();
        assert!(apply_event(&mut store, &ev("t1", STARTED, 1)));
        assert!(apply_event(&mut store, &ev("t2", STARTED, 2)));
        assert!(apply_event(&mut store, &ev("t1", PROGRESS, 3)));
        assert_eq!(store["t1"].stage, "渲染中");
        assert_eq!(store["t1"].updated_at, 3);
        assert_eq!(store["t2"].updated_at, 2);
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn terminal_event_is_sticky_even_when_late_progress_arrives() {
        let mut store = HashMap::new();
        apply_event(&mut store, &ev("t1", STARTED, 1));
        let mut cancelled = ev("t1", CANCELLED, 2);
        cancelled.status = "cancelled".into();
        cancelled.stage = "已取消".into();
        assert!(apply_event(&mut store, &cancelled));
        assert!(!apply_event(&mut store, &ev("t1", PROGRESS, 3)));
        assert_eq!(store["t1"].event, CANCELLED);
        assert_eq!(store["t1"].updated_at, 2);
    }

    #[test]
    fn cancel_is_idempotent_per_task_id() {
        let mut cancelled = HashMap::new();
        assert!(mark_cancel_requested(&mut cancelled, "t1", 1));
        assert!(!mark_cancel_requested(&mut cancelled, "t1", 2));
        // 另一条任务仍可独立取消。
        assert!(mark_cancel_requested(&mut cancelled, "t2", 3));
    }

    #[test]
    fn restart_recovery_keeps_stage_and_progress_without_touching_files() {
        let records = vec![
            ("t1".into(), "running".into(), "渲染第 2 帧".into(), Some(42), 1_000, 9_000),
            ("t2".into(), "done".into(), "已完成".into(), Some(100), 1_000, 2_000),
        ];
        let recovered = recover_stale(&records, 100_000);
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].task_id, "t1");
        assert_eq!(recovered[0].stage, "中断于：渲染第 2 帧");
        assert_eq!(recovered[0].progress, Some(42));
        assert_eq!(recovered[0].duration_ms, 8_000);
        assert_eq!(recovered[0].event, FAILED);
    }

    #[test]
    fn invalid_event_names_are_rejected() {
        let mut bad = ev("t1", "weird", 1);
        assert!(!bad.is_valid());
        assert!(!events_in_order(&[bad.clone()]));
        let mut store = HashMap::new();
        assert!(!apply_event(&mut store, &bad));
        assert!(store.is_empty());
        bad.task_id.clear();
        assert!(!bad.is_valid());
    }
}
