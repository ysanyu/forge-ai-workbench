//! 本地日志中心 · 诊断包导出（全程只在本机完成）。
//!
//! 把应用日志、最近工具任务事件与验收失败快照汇总到一个用户指定目录下的
//! `forge-diagnostics-<时间戳>/` 子目录里，方便本地排查；绝不包含任何上传 / 外传步骤。

use crate::logger::LogEntry;
use crate::tasks::{TaskEvent, TaskRecord};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticBundle {
    pub dir: String,
    pub files: Vec<String>,
    pub log_count: usize,
    pub task_count: usize,
    pub event_count: usize,
    pub failure_count: usize,
    pub exported_at: String,
    /// 恒为 true：诊断包只写本机目录，不联网、不上传
    pub local_only: bool,
    pub note: String,
}

fn unique_bundle_dir(dest: &Path) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let base = dest.join(format!("forge-diagnostics-{}", stamp));
    if !base.exists() {
        return base;
    }
    for n in 2..1000 {
        let candidate = dest.join(format!("forge-diagnostics-{}-{}", stamp, n));
        if !candidate.exists() {
            return candidate;
        }
    }
    dest.join(format!("forge-diagnostics-{}-{}", stamp, uuid::Uuid::new_v4().simple()))
}

fn render_log_lines(logs: &[LogEntry]) -> String {
    let mut out = String::new();
    for l in logs {
        out.push_str(&format!("[{}] [{}] [{}] {}\n", l.time, l.level, l.scope, l.message));
    }
    out
}

fn failure_items(snapshot: &serde_json::Value) -> usize {
    snapshot
        .get("items")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or_else(|| if snapshot.is_null() { 0 } else { 1 })
}

/// 汇总并写出诊断包。返回打包目录与文件列表（不删除任何已有文件）。
pub fn build_bundle(
    dest: &Path,
    project: Option<&Path>,
    logs: &[LogEntry],
    tasks: &[TaskRecord],
    task_events: &[TaskEvent],
    failure_snapshot: Option<&serde_json::Value>,
    app_version: &str,
) -> Result<DiagnosticBundle, String> {
    fs::create_dir_all(dest).map_err(|e| format!("创建诊断包目标目录失败：{}（请确认目录可写）", e))?;
    let dir = unique_bundle_dir(dest);
    fs::create_dir_all(dir.join("logs")).map_err(|e| format!("创建诊断包日志目录失败：{}", e))?;
    let mut files = Vec::new();

    let log_file = dir.join("logs").join("app.log");
    fs::write(&log_file, render_log_lines(logs))
        .map_err(|e| format!("写入诊断包日志失败：{}", e))?;
    files.push("logs/app.log".to_string());

    let logs_json = serde_json::to_string_pretty(logs).unwrap_or_else(|_| "[]".into());
    fs::write(dir.join("logs").join("app.json"), logs_json)
        .map_err(|e| format!("写入结构化日志失败：{}", e))?;
    files.push("logs/app.json".to_string());

    let tasks_json = serde_json::to_string_pretty(tasks).unwrap_or_else(|_| "[]".into());
    fs::write(dir.join("tasks.json"), tasks_json).map_err(|e| format!("写入任务快照失败：{}", e))?;
    files.push("tasks.json".to_string());

    let events_json = serde_json::to_string_pretty(task_events).unwrap_or_else(|_| "[]".into());
    fs::write(dir.join("task-events.json"), events_json)
        .map_err(|e| format!("写入任务事件失败：{}", e))?;
    files.push("task-events.json".to_string());

    let failure_count = if let Some(snap) = failure_snapshot {
        let text = serde_json::to_string_pretty(snap).unwrap_or_else(|_| "{}".into());
        fs::write(dir.join("verification-failure.json"), &text)
            .map_err(|e| format!("写入验收失败快照失败：{}", e))?;
        if let Some(dom) = snap.get("domSnippet").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            let _ = fs::write(dir.join("verification-failure.dom.html"), dom);
            files.push("verification-failure.dom.html".to_string());
        }
        files.push("verification-failure.json".to_string());
        failure_items(snap)
    } else {
        0
    };

    let exported_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let manifest = serde_json::json!({
        "appVersion": app_version,
        "exportedAt": exported_at,
        "project": project.map(|p| p.to_string_lossy().to_string()),
        "localOnly": true,
        "note": "诊断包仅在本机生成，不包含任何上传 / 外传步骤。",
        "counts": {
            "logs": logs.len(),
            "tasks": tasks.len(),
            "taskEvents": task_events.len(),
            "failureItems": failure_count,
        },
        "files": files,
    });
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".into()),
    )
    .map_err(|e| format!("写入诊断包清单失败：{}", e))?;
    files.push("manifest.json".to_string());

    let readme = format!(
        "Forge 本地诊断包\n================\n导出时间：{}\n应用版本：{}\n\n内容：\n- logs/app.log / logs/app.json：应用日志（按时间与级别可读）\n- tasks.json / task-events.json：最近工具任务与统一事件通道记录\n- verification-failure.json / .dom.html：最近一次验收失败快照（如有）\n- manifest.json：清单与计数\n\n说明：诊断包全程只在本机指定目录生成，没有任何上传或外传步骤。\n",
        exported_at, app_version
    );
    fs::write(dir.join("README.txt"), readme).map_err(|e| format!("写入诊断包说明失败：{}", e))?;
    files.push("README.txt".to_string());

    Ok(DiagnosticBundle {
        dir: dir.to_string_lossy().to_string(),
        files,
        log_count: logs.len(),
        task_count: tasks.len(),
        event_count: task_events.len(),
        failure_count,
        exported_at,
        local_only: true,
        note: "诊断包仅在本机生成，不含任何上传步骤".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logger::LogEntry;

    fn log(id: u64, level: &str, msg: &str) -> LogEntry {
        LogEntry {
            id,
            time: "2026-12-18 12:00:00".into(),
            level: level.into(),
            scope: "app".into(),
            message: msg.into(),
            project: None,
        }
    }

    #[test]
    fn builds_local_bundle_with_logs_tasks_and_failure_snapshot() {
        let dest = std::env::temp_dir().join(format!("forge-diag-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dest).unwrap();
        let failure = serde_json::json!({
            "summary": "1 项失败",
            "domSnippet": "<div class=\"err\">ui-error</div>",
            "items": [{ "id": "ui-error", "message": "页面报错" }]
        });
        let bundle = build_bundle(
            &dest,
            Some(Path::new("/tmp/demo")),
            &[log(1, "INFO", "应用启动"), log(2, "ERROR", "ui-error 详情")],
            &[],
            &[],
            Some(&failure),
            "2.33.0",
        )
        .unwrap();
        assert!(bundle.local_only);
        assert_eq!(bundle.log_count, 2);
        assert_eq!(bundle.failure_count, 1);
        let dir = PathBuf::from(&bundle.dir);
        assert!(dir.join("logs/app.log").is_file());
        assert!(dir.join("logs/app.json").is_file());
        assert!(dir.join("tasks.json").is_file());
        assert!(dir.join("task-events.json").is_file());
        assert!(dir.join("verification-failure.json").is_file());
        assert!(dir.join("verification-failure.dom.html").is_file());
        assert!(dir.join("manifest.json").is_file());
        let text = fs::read_to_string(dir.join("logs/app.log")).unwrap();
        assert!(text.contains("ui-error 详情"));
        let manifest = fs::read_to_string(dir.join("manifest.json")).unwrap();
        assert!(manifest.contains("\"localOnly\": true"));

        // 再次导出到同一目录不能覆盖旧诊断包
        let second = build_bundle(&dest, None, &[], &[], &[], None, "2.33.0").unwrap();
        assert_ne!(bundle.dir, second.dir);
        assert!(dir.is_dir());
        let _ = fs::remove_dir_all(dest);
    }

    #[test]
    fn bundle_without_failure_still_writes_manifest() {
        let dest = std::env::temp_dir().join(format!("forge-diag-{}", uuid::Uuid::new_v4()));
        let bundle = build_bundle(&dest, None, &[log(1, "WARN", "w")], &[], &[], None, "x").unwrap();
        assert_eq!(bundle.failure_count, 0);
        assert!(Path::new(&bundle.dir).join("README.txt").is_file());
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn diagnostics_source_never_calls_network_or_upload_apis() {
        // 诊断包的契约：只写本机目录。防止后续改动悄悄加进上传 / 外传步骤。
        let source = include_str!("diagnostics.rs");
        let code = source.split("#[cfg(test)]").next().unwrap_or(source);
        for banned in [
            "reqwest", "ureq", "fetch(", "http::", "TcpStream", "Command::new",
            "std::process", "upload", "curl", "wget",
        ] {
            assert!(
                !code.contains(banned),
                "诊断包实现不应出现网络 / 外传调用：{}",
                banned
            );
        }
    }
}
