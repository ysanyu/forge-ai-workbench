//! 工具任务统一进度与取消回执中心（`tool://job`）。
//!
//! `tasks.rs` 负责记录任务状态与 PID 取消；本模块在它之上补一层「对前端友好」的统一信封：
//! - 每个工具任务都有稳定的 `jobId`（直接复用任务中心 id）；
//! - `started / progress / cancelled / exited / failed` 统一带阶段、百分比、耗时、输出目录；
//! - 取消会给出明确回执（是否新取消、是否结束进程、已产生部分产物保留、日志入口）；
//! - 每个任务都在应用数据目录写一份本地日志，复制诊断摘要统一脱敏。
//!
//! 只写本机应用数据目录，绝不删除用户文件；输出目录只记录路径，不触碰内容。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use tauri::Manager;

/// 输出目录登记表：任务开始时可绑定，后续事件自动带上。
static OUTPUT_DIRS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

pub const EVENT_NAME: &str = "tool://job";
const LOG_LIMIT: usize = 50;

/// 统一的工具任务事件信封。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobEnvelope {
    pub job_id: String,
    /// 与 jobId 相同的统一 taskId；前端按它分片订阅，不再有「同类任务互相覆盖」。
    #[serde(default)]
    pub task_id: String,
    /// started | progress | cancelled | exited | failed
    pub event: String,
    pub kind: String,
    pub status: String,
    pub label: String,
    pub stage: String,
    #[serde(default)]
    pub progress: Option<u32>,
    pub elapsed_ms: u64,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub error: Option<crate::tasks::TaskError>,
    pub at: u64,
    #[serde(default)]
    pub retry: Option<serde_json::Value>,
}

impl JobEnvelope {
    /// 从任务记录构造信封；耗时在 running 时按当前时间计算，结束后用记录里的终值。
    pub fn from_record(rec: &crate::tasks::TaskRecord, event: &str, now: u64) -> Self {
        let elapsed_ms = if rec.status == "running" {
            now.saturating_sub(rec.started_at)
        } else {
            rec.duration_ms
        };
        Self {
            job_id: rec.id.clone(),
            task_id: rec.id.clone(),
            event: event.to_string(),
            kind: rec.kind.clone(),
            status: rec.status.clone(),
            label: rec.label.clone(),
            stage: rec.stage.clone(),
            progress: rec.progress,
            elapsed_ms,
            output_dir: String::new(),
            summary: rec.summary.clone(),
            error: rec.error.clone(),
            at: now,
            retry: rec.retry.clone(),
        }
    }
}

/// 取消回执：文字说明 + 结构化状态，前端可直接显示，不需要猜「到底停没停」。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CancelReceipt {
    pub job_id: String,
    pub cancelled: bool,
    pub status: String,
    pub message: String,
    pub stage: String,
    pub elapsed_ms: u64,
    pub output_dir: String,
    pub stopped_processes: usize,
    pub kept_partial_artifacts: bool,
    pub log_path: String,
}

fn job_log_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("tool-jobs"))
        .map_err(|e| format!("无法获取本机任务日志目录：{}；请重启 Forge 后重试。", e))
}

fn job_log_path(app: &tauri::AppHandle, job_id: &str) -> Result<PathBuf, String> {
    let safe: String = job_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(80)
        .collect();
    if safe.is_empty() {
        return Err("任务编号为空，无法写日志".to_string());
    }
    Ok(job_log_dir(app)?.join(format!("{}.log", safe)))
}

/// 追加一条任务日志。失败只影响日志，不影响任务本身。
pub fn log_event(app: &tauri::AppHandle, env: &JobEnvelope) {
    let Ok(path) = job_log_path(app, &env.job_id) else { return };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let line = format!(
        "{} {} {} {} stage={} progress={} elapsed={}ms output={} summary={}\n",
        env.at,
        env.event,
        env.kind,
        env.job_id,
        crate::diagnostics::redact(&env.stage),
        env.progress.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
        env.elapsed_ms,
        crate::diagnostics::redact(&env.output_dir),
        crate::diagnostics::redact(&env.summary)
    );
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// 向前端广播统一事件并写本地日志。
pub fn emit(app: &tauri::AppHandle, rec: &crate::tasks::TaskRecord, event: &str, output_dir: &str) {
    use tauri::Emitter;
    let now = crate::tasks::now_ms();
    let mut env = JobEnvelope::from_record(rec, event, now);
    env.output_dir = if output_dir.is_empty() {
        registered_output_dir(app, rec)
    } else {
        output_dir.to_string()
    };
    log_event(app, &env);
    let _ = app.emit(EVENT_NAME, &env);
}

/// 登记表优先；任务带重试参数但未绑定输出目录时给出所属工具的默认目录（只显示路径，不创建）。
fn registered_output_dir(app: &tauri::AppHandle, rec: &crate::tasks::TaskRecord) -> String {
    let registered = output_dir(&rec.id);
    if !registered.is_empty() || rec.retry.is_none() {
        return registered;
    }
    let sub = match rec.kind.as_str() {
        "video" => "video-exports",
        "blender" => "blender-outputs",
        "sculta" => "sculta-outputs",
        "creator" => "creator-outputs",
        "radar" => "radar-reports",
        _ => "tool-outputs",
    };
    app.path()
        .app_data_dir()
        .map(|p| p.join(sub).to_string_lossy().to_string())
        .unwrap_or_default()
}

/// 任务开始时登记输出目录，后续进度 / 结束事件沿用。
pub fn bind_output_dir(job_id: &str, output_dir: &str) {
    if let Ok(mut dirs) = dirs().lock() {
        dirs.insert(job_id.to_string(), output_dir.to_string());
    }
}

pub fn output_dir(job_id: &str) -> String {
    dirs()
        .lock()
        .ok()
        .and_then(|g| g.get(job_id).cloned())
        .unwrap_or_default()
}

pub fn unbind_output_dir(job_id: &str) {
    if let Ok(mut dirs) = dirs().lock() {
        dirs.remove(job_id);
    }
}

fn dirs() -> &'static Mutex<HashMap<String, String>> {
    OUTPUT_DIRS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 根据任务记录与可选的进程数生成取消回执。重复取消是幂等的，不会谎称又停了一次。
pub fn cancel_receipt(
    rec: &crate::tasks::TaskRecord,
    stopped_processes: usize,
    newly_cancelled: bool,
    log_path: String,
    output_dir: String,
) -> CancelReceipt {
    let message = if rec.status != "cancelled" {
        "任务已经结束，无需重复取消；已产生的产物仍保留在输出目录，未删除任何文件。".to_string()
    } else if newly_cancelled && stopped_processes > 0 {
        format!(
            "已取消任务 {}（{}），结束 {} 个后台进程；已产生的部分产物保留在输出目录，未做删除。",
            rec.id, rec.stage, stopped_processes
        )
    } else if newly_cancelled {
        format!(
            "已取消任务 {}（{}）；没有发现仍在运行的后台进程，不需要结束进程。已产生的部分产物保留，未删除任何文件。",
            rec.id, rec.stage
        )
    } else {
        format!(
            "任务 {} 之前已取消，本次为重复点击；不会重复结束进程，已产生的部分产物仍保留。",
            rec.id
        )
    };
    CancelReceipt {
        job_id: rec.id.clone(),
        cancelled: rec.status == "cancelled",
        status: rec.status.clone(),
        message,
        stage: rec.stage.clone(),
        elapsed_ms: rec.duration_ms,
        output_dir,
        stopped_processes,
        kept_partial_artifacts: true,
        log_path,
    }
}

/// 复制用的诊断摘要：任务结构化诊断 + 事件日志尾部，统一脱敏，绝不夹带令牌或完整用户路径。
pub fn redacted_summary(rec: &crate::tasks::TaskRecord, app: &tauri::AppHandle) -> String {
    let mut out = crate::diagnostics::redact(&rec.diagnostics_text());
    if let Ok(path) = job_log_path(app, &rec.id) {
        if let Ok(text) = fs::read_to_string(path) {
            let tail: String = text.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
            if !tail.is_empty() {
                out.push_str("\n最近日志：\n");
                out.push_str(&tail);
            }
        }
    }
    crate::diagnostics::redact(&out)
}

/// 读取某任务最近 N 条日志（本地路径已脱敏后返回给界面）。
pub fn read_log(app: &tauri::AppHandle, job_id: &str, limit: usize) -> Vec<String> {
    let Ok(path) = job_log_path(app, job_id) else { return Vec::new() };
    let Ok(text) = fs::read_to_string(path) else { return Vec::new() };
    text.lines()
        .rev()
        .take(read_log_limit(limit))
        .map(|l| crate::diagnostics::redact(l))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// 展开输出目录为绝对路径（仅本机工具目录，拒绝任意路径）。
pub fn resolve_output_dir(app: &tauri::AppHandle, job_id: &str) -> Result<PathBuf, String> {
    let raw = output_dir(job_id);
    if raw.trim().is_empty() {
        return Err("这条任务没有记录输出目录；请打开对应工具页查看默认目录。".to_string());
    }
    let path = PathBuf::from(&raw);
    if path.is_absolute() {
        return Ok(path);
    }
    Ok(app.path().app_data_dir().map_err(|e| format!("无法获取本机目录：{}", e))?.join(path))
}

/// 序列化日志路径给界面（本机绝对路径，只用于「打开日志目录」按钮）。
pub fn log_path_display(app: &tauri::AppHandle, job_id: &str) -> String {
    job_log_path(app, job_id)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn read_log_limit(limit: usize) -> usize {
    limit.clamp(1, LOG_LIMIT)
}

/// 供单元测试构造信封，避免依赖 AppHandle。
pub fn envelope_for_test(rec: &crate::tasks::TaskRecord, event: &str, now: u64) -> JobEnvelope {
    JobEnvelope::from_record(rec, event, now)
}

/// 供单元测试验证日志脱敏，不写真实应用目录。
pub fn redact_for_test(text: &str) -> String {
    crate::diagnostics::redact(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task(status: &str) -> crate::tasks::TaskRecord {
        crate::tasks::TaskRecord {
            id: "t-1".into(),
            seq: 1,
            kind: "blender".into(),
            label: "Blender 渲染".into(),
            project: String::new(),
            status: status.into(),
            stage: "渲染中".into(),
            progress: Some(42),
            started_at: 1_000,
            updated_at: 2_000,
            finished_at: None,
            duration_ms: 0,
            error: None,
            retry: Some(json!({"command":"blender_generate"})),
            summary: String::new(),
        }
    }

    #[test]
    fn envelope_contract_for_running_and_finished() {
        let mut rec = task("running");
        let running = JobEnvelope::from_record(&rec, "progress", 8_000);
        assert_eq!(running.job_id, "t-1");
        assert_eq!(running.event, "progress");
        assert_eq!(running.elapsed_ms, 7_000);
        assert_eq!(running.progress, Some(42));
        let json = serde_json::to_value(&running).unwrap();
        for key in ["jobId", "event", "kind", "status", "stage", "elapsedMs"] {
            assert!(json.get(key).is_some(), "事件契约缺少字段 {}", key);
        }
        rec.status = "done".into();
        rec.duration_ms = 3_000;
        let done = JobEnvelope::from_record(&rec, "exited", 9_000);
        assert_eq!(done.elapsed_ms, 3_000);
    }

    #[test]
    fn cancel_receipt_is_explicit_and_idempotent() {
        let rec = task("cancelled");
        let receipt = cancel_receipt(&rec, 2, true, "/tmp/log".into(), "/tmp/out".into());
        assert!(receipt.cancelled);
        assert_eq!(receipt.job_id, "t-1");
        assert_eq!(receipt.stopped_processes, 2);
        assert!(receipt.kept_partial_artifacts);
        assert!(receipt.message.contains("已取消"));
        let again = cancel_receipt(&rec, 0, false, "/tmp/log".into(), "/tmp/out".into());
        assert!(again.message.contains("重复"));
        assert_eq!(again.stopped_processes, 0);
        let running = task("running");
        let ended = cancel_receipt(&running, 0, false, String::new(), String::new());
        assert!(!ended.cancelled);
        assert!(ended.message.contains("无需重复取消"), "{}", ended.message);
    }

    #[test]
    fn event_contract_includes_retry_payload() {
        let rec = task("running");
        let env = JobEnvelope::from_record(&rec, "progress", 8_000);
        let json = serde_json::to_value(&env).unwrap();
        assert_eq!(json["retry"]["command"], "blender_generate");
    }

    #[test]
    fn redaction_hides_tokens_and_user_paths() {
        let text = "api_key=sk-abcdefgh cookie: session=xyz Bearer eyJabc /Users/demo/Downloads/ForgeVideos/render.png";
        let safe = redact_for_test(text);
        assert!(!safe.contains("sk-abcdefgh"));
        assert!(!safe.contains("eyJabc"));
        assert!(!safe.contains("/Users/demo"));
        assert!(safe.contains("[REDACTED]"));
        assert!(safe.contains("ForgeVideos"));
    }

    #[test]
    fn log_reader_bounds_limit() {
        assert_eq!(read_log_limit(0), 1);
        assert_eq!(read_log_limit(999), LOG_LIMIT);
    }

    #[test]
    fn output_dir_binding_is_removable_without_touching_files() {
        let dir = std::env::temp_dir().join(format!("forge-jobdir-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("partial.png"), "已产生的部分产物").unwrap();
        let id = "job-dir-test";
        bind_output_dir(id, dir.to_string_lossy().as_ref());
        assert_eq!(output_dir(id), dir.to_string_lossy());
        unbind_output_dir(id);
        assert!(output_dir(id).is_empty());
        // 只回收内存索引，磁盘上的部分产物必须原样保留。
        assert_eq!(fs::read_to_string(dir.join("partial.png")).unwrap(), "已产生的部分产物");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cancelled_receipt_never_claims_partial_artifacts_deleted() {
        let rec = task("cancelled");
        let receipt = cancel_receipt(&rec, 1, true, "log".into(), "/tmp/out".into());
        assert!(receipt.kept_partial_artifacts);
        assert!(receipt.message.contains("保留"));
        assert!(!receipt.message.contains("已删除"));
        assert_eq!(receipt.output_dir, "/tmp/out");
    }

    fn read_log_limit_for_test(limit: usize) -> usize {
        read_log_limit(limit)
    }
}
