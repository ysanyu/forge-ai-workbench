//! 本地日志中心 · 诊断包导出（全程只在本机完成）。
//!
//! 把应用日志、最近工具任务事件、验收失败快照与前端采集的 JS 错误上下文汇总到一个
//! `forge-diagnostics-<时间戳>.zip` 文件里，方便本地排查；绝不包含任何上传 / 外传步骤。
//! JS 错误同时按项目落盘到 `<项目>/diagnostics/errors.jsonl`，只增不删，绝不删除用户文件。

use crate::logger::LogEntry;
use crate::tasks::{TaskEvent, TaskRecord};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

const JS_ERROR_LIMIT: usize = 500;

/// 前端上报的一条 JS 错误 / 未处理 Promise 异常 / Tauri 事件日志。
/// 堆栈与消息在写入前一律经过脱敏（token、Cookie、文件路径中的用户名）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsErrorRecord {
    pub id: String,
    pub time: String,
    /// js-error | unhandled-rejection | ui-error | tauri-event
    pub kind: String,
    pub message: String,
    #[serde(default)]
    pub stack: String,
    #[serde(default)]
    pub context: String,
    /// 与任务中心关联的任务 id / 工具名，便于按任务、工具过滤
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub tool: String,
    /// 应用版本号
    #[serde(default)]
    pub app_version: String,
    /// 错误分类（state-guard / async-late-reply / render-error 等），便于自升级雷达按类聚合
    #[serde(default)]
    pub category: String,
    /// 触发视图（chat / proto / ui / tools/...），与分类、时间戳一起构成结构化日志三要素
    #[serde(default)]
    pub view: String,
    /// 结构化时间戳（epoch 毫秒），time 仍保留人读格式兼容旧记录
    #[serde(default)]
    pub timestamp: Option<u64>,
    /// 系统信息：platform / arch / userAgent 等，已经过脱敏
    #[serde(default)]
    pub system: Value,
}

/// 聚类后的一组相同错误：按 kind + 归一化 message + 栈顶帧聚合。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsErrorGroup {
    pub key: String,
    pub kind: String,
    pub message: String,
    pub count: usize,
    pub first_seen: String,
    pub last_seen: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub task_ids: Vec<String>,
    /// 最近一次的完整记录（含脱敏后的堆栈与上下文）
    pub latest: JsErrorRecord,
}

/// 诊断视图查询结果：聚类 + 时间线 + 可用过滤值。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsView {
    pub groups: Vec<JsErrorGroup>,
    pub timeline: Vec<JsErrorRecord>,
    pub total: usize,
    pub tools: Vec<String>,
    pub tasks: Vec<String>,
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticBundle {
    /// 实际写出的 zip 文件绝对路径
    pub zip_path: String,
    /// 用于核对的旧字段：zip 所在目录（保留兼容，前端展示用）
    pub dir: String,
    pub files: Vec<String>,
    pub log_count: usize,
    pub task_count: usize,
    pub event_count: usize,
    pub failure_count: usize,
    pub error_count: usize,
    pub exported_at: String,
    /// 恒为 true：诊断包只写本机目录，不联网、不上传
    pub local_only: bool,
    pub note: String,
}

/// 脱敏：诊断数据只留本机，但仍避免令牌 / Cookie / 本机用户名泄露到报告、截图或复制文本里。
/// 只做字符替换，不改变语义结构，保证堆栈可读。
pub fn redact(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = text.replace('\\', "/");
    // Bearer / 等号形式的令牌：只保留键名 + [REDACTED]，防止日志里的请求头原文进入报告
    for key in [
        "token", "access_token", "refresh_token", "apiKey", "api_key", "secret",
        "password", "authorization", "cookie", "set-cookie", "session",
    ] {
        for sep in ["=", ": "] {
            let prefix = format!("{}{}", key, sep);
            out = redact_after_prefix(&out, &prefix);
        }
    }
    // Bearer eyJ... 这类没有键名的写法
    let mut cursor = 0;
    while let Some(pos) = out[cursor..].find("Bearer ") {
        let start = cursor + pos + 7;
        let end = out[start..]
            .find(|c: char| c.is_whitespace() || c == ',' || c == '"' || c == '\'')
            .map(|e| start + e)
            .unwrap_or(out.len());
        if end > start {
            out.replace_range(start..end, "[REDACTED]");
            cursor = start + 10;
        } else {
            break;
        }
    }
    // 用户目录：macOS / Windows 一律折叠，保留后面的相对路径便于定位
    for prefix in ["/Users/", "/home/", "C:/Users/", "C:\\Users\\"] {
        if let Some(pos) = out.find(prefix) {
            let start = pos + prefix.len();
            let end = out[start..]
                .find(|c: char| c == '/' || c == ' ' || c == '"' || c == '\'')
                .map(|e| start + e)
                .unwrap_or(out.len());
            if end > start {
                out.replace_range(pos..end, "[USER]");
            }
        }
    }
    out.chars().take(4000).collect()
}

fn redact_after_prefix(text: &str, prefix: &str) -> String {
    let mut out = text.to_string();
    let mut cursor = 0;
    while let Some(pos) = out[cursor..].find(prefix) {
        let start = cursor + pos + prefix.len();
        let rest = &out[start..];
        let value_end = rest
            .find(|c: char| c.is_whitespace() || c == ',' || c == '}' || c == ')' || c == '"')
            .unwrap_or(rest.len());
        // 只脱敏看起来像真实值的内容；JSON 的 null / 空串跳过
        if value_end > 0 && !rest[..value_end].trim().is_empty() && rest[..value_end].trim() != "null" {
            out.replace_range(start..start + value_end, "[REDACTED]");
            cursor = start + 10;
        } else {
            cursor = start;
        }
    }
    out
}

/// 项目本地诊断目录：`<项目>/diagnostics/errors.jsonl`。只写应用产物，不碰用户文件。
fn project_errors_path(project: &Path) -> PathBuf {
    project.join("diagnostics").join("errors.jsonl")
}

/// 追加一条 JS 错误到项目诊断目录（没有项目时丢弃，避免污染工作区）。
/// 同一条消息 30 秒内不重复落盘，防止错误风暴撑爆文件。
pub fn append_js_error(
    project: &Path,
    mut record: JsErrorRecord,
) -> Result<JsErrorRecord, String> {
    let path = project_errors_path(project);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建项目诊断目录失败：{}（请确认项目目录可写）", e))?;
    }
    record.message = redact(&record.message).chars().take(600).collect();
    record.stack = redact(&record.stack);
    record.context = redact(&record.context).chars().take(1200).collect();
    record.tool = redact(&record.tool).chars().take(80).collect();
    record.task_id = record.task_id.chars().take(120).collect();
    record.kind = record.kind.chars().take(60).collect();
    record.category = redact(&record.category).chars().take(60).collect();
    record.view = redact(&record.view).chars().take(80).collect();
    if record.time.is_empty() {
        record.time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string();
    }
    if record.timestamp.is_none() {
        record.timestamp = Some(chrono::Utc::now().timestamp_millis() as u64);
    }
    if let Ok(text) = fs::read_to_string(&path) {
        let recent: Vec<JsErrorRecord> = text
            .lines()
            .rev()
            .take(20)
            .filter_map(|line| serde_json::from_str::<JsErrorRecord>(line).ok())
            .collect();
        let dup = recent.iter().any(|old| {
            if old.kind != record.kind || old.message != record.message {
                return false;
            }
            // 同一类错误 30 秒内不重复落盘；超过窗口仍记录，聚类里能看到次数与首末次时间
            let same_window = match (
                chrono::NaiveDateTime::parse_from_str(&old.time, "%Y-%m-%d %H:%M:%S%.3f"),
                chrono::NaiveDateTime::parse_from_str(&record.time, "%Y-%m-%d %H:%M:%S%.3f"),
            ) {
                (Ok(a), Ok(b)) => (b - a).num_milliseconds().abs() <= 30_000,
                _ => false,
            };
            same_window
        });
        if dup {
            return Ok(record);
        }
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("写入项目诊断日志失败：{}", e))?;
    writeln!(file, "{}", serde_json::to_string(&record).unwrap_or_else(|_| "{}".into()))
        .map_err(|e| format!("写入项目诊断日志失败：{}", e))?;
    // 只保留最近 500 条：重写自己的应用产物，绝不删用户文件。
    let entries = read_js_errors(project);
    if entries.len() > JS_ERROR_LIMIT {
        let keep = &entries[entries.len() - JS_ERROR_LIMIT..];
        let tmp = path.with_extension("jsonl.tmp");
        if let Ok(mut out) = File::create(&tmp) {
            for e in keep {
                let _ = writeln!(out, "{}", serde_json::to_string(e).unwrap_or_else(|_| "{}".into()));
            }
            let _ = fs::rename(&tmp, &path);
        }
    }
    Ok(record)
}

/// 读取项目诊断目录中的错误（最旧在前）。
pub fn read_js_errors(project: &Path) -> Vec<JsErrorRecord> {
    let path = project_errors_path(project);
    let Ok(file) = File::open(path) else { return Vec::new() };
    BufReader::new(file)
        .lines()
        .filter_map(|line| serde_json::from_str::<JsErrorRecord>(&line.ok()?).ok())
        .collect()
}

/// 错误聚类签名：忽略堆栈里的行号与临时 id，保留 kind + 消息 + 栈顶函数名。
fn cluster_key(e: &JsErrorRecord) -> String {
    let top_frame = e
        .stack
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .split(|c| c == '@' || c == '(')
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(80)
        .collect::<String>();
    format!("{}|{}|{}", e.kind, e.message, top_frame)
}

/// 按任务 / 工具过滤并聚类错误，同时返回时间线。
pub fn diagnostics_view(
    records: &[JsErrorRecord],
    tool: Option<&str>,
    task_id: Option<&str>,
) -> DiagnosticsView {
    let filtered: Vec<&JsErrorRecord> = records
        .iter()
        .filter(|e| tool.map(|t| t.is_empty() || e.tool == t).unwrap_or(true))
        .filter(|e| task_id.map(|t| t.is_empty() || e.task_id == t).unwrap_or(true))
        .collect();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<JsErrorGroup> = Vec::new();
    for e in &filtered {
        let key = cluster_key(e);
        if let Some(&i) = index.get(&key) {
            let g = &mut groups[i];
            g.count += 1;
            if e.time < g.first_seen { g.first_seen = e.time.clone(); }
            if e.time > g.last_seen { g.last_seen = e.time.clone(); }
            if !e.tool.is_empty() && !g.tools.contains(&e.tool) { g.tools.push(e.tool.clone()); }
            if !e.task_id.is_empty() && !g.task_ids.contains(&e.task_id) { g.task_ids.push(e.task_id.clone()); }
            g.latest = (*e).clone();
        } else {
            index.insert(key.clone(), groups.len());
            groups.push(JsErrorGroup {
                key,
                kind: e.kind.clone(),
                message: e.message.clone(),
                count: 1,
                first_seen: e.time.clone(),
                last_seen: e.time.clone(),
                tools: if e.tool.is_empty() { vec![] } else { vec![e.tool.clone()] },
                task_ids: if e.task_id.is_empty() { vec![] } else { vec![e.task_id.clone()] },
                latest: (*e).clone(),
            });
        }
    }
    groups.sort_by(|a, b| b.last_seen.cmp(&a.last_seen).then(b.count.cmp(&a.count)));
    let mut tools: Vec<String> = records.iter().map(|e| e.tool.clone()).filter(|s| !s.is_empty()).collect();
    tools.sort();
    tools.dedup();
    let mut tasks: Vec<String> = records.iter().map(|e| e.task_id.clone()).filter(|s| !s.is_empty()).collect();
    tasks.sort();
    tasks.dedup();
    let mut timeline: Vec<JsErrorRecord> = filtered.into_iter().cloned().collect();
    timeline.sort_by(|a, b| b.time.cmp(&a.time));
    let total = timeline.len();
    DiagnosticsView {
        groups,
        timeline: timeline.into_iter().take(200).collect(),
        total,
        tools,
        tasks,
        local_only: true,
    }
}

/// 验收失败时附加的最近错误片段（已脱敏，最多 8 条）。
pub fn recent_error_excerpt(records: &[JsErrorRecord], limit: usize) -> Vec<serde_json::Value> {
    let mut recent: Vec<&JsErrorRecord> = records.iter().collect();
    recent.sort_by(|a, b| b.time.cmp(&a.time));
    recent
        .into_iter()
        .take(limit)
        .map(|e| {
            serde_json::json!({
                "time": e.time,
                "kind": e.kind,
                "message": e.message,
                "stack": e.stack,
                "tool": e.tool,
                "taskId": e.task_id,
            })
        })
        .collect()
}

fn render_log_lines(logs: &[LogEntry]) -> String {
    let mut out = String::new();
    for l in logs {
        out.push_str(&format!("[{}] [{}] [{}] {}\n", l.time, l.level, l.scope, redact(&l.message)));
    }
    out
}

fn failure_items(snapshot: &Value) -> usize {
    snapshot
        .get("items")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or_else(|| if snapshot.is_null() { 0 } else { 1 })
}

fn unique_zip_path(dest: &Path) -> PathBuf {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let base = dest.join(format!("forge-diagnostics-{}.zip", stamp));
    if !base.exists() {
        return base;
    }
    for n in 2..1000 {
        let candidate = dest.join(format!("forge-diagnostics-{}-{}.zip", stamp, n));
        if !candidate.exists() {
            return candidate;
        }
    }
    dest.join(format!("forge-diagnostics-{}-{}.zip", stamp, uuid::Uuid::new_v4().simple()))
}

/// 把一组文件写进 zip；所有路径都是相对路径，防止 zip 解包时写到目录外。
fn write_zip(zip_path: &Path, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    let file = File::create(zip_path)
        .map_err(|e| format!("创建诊断包 zip 失败：{}（请确认目录可写）", e))?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o600);
    for (name, bytes) in files {
        if name.starts_with('/') || name.contains("..") || name.contains('\\') {
            continue;
        }
        writer
            .start_file(name, options)
            .map_err(|e| format!("写入诊断包文件 {} 失败：{}", name, e))?;
        writer
            .write_all(bytes)
            .map_err(|e| format!("写入诊断包内容 {} 失败：{}", name, e))?;
    }
    writer
        .finish()
        .map_err(|e| format!("完成诊断包 zip 失败：{}", e))?;
    Ok(())
}

/// 汇总并写出 zip 诊断包。返回 zip 路径与文件清单（不覆盖、不删除任何已有文件）。
#[allow(clippy::too_many_arguments)]
pub fn build_bundle(
    dest: &Path,
    project: Option<&Path>,
    logs: &[LogEntry],
    tasks: &[TaskRecord],
    task_events: &[TaskEvent],
    failure_snapshot: Option<&Value>,
    js_errors: &[JsErrorRecord],
    app_version: &str,
    system_info: &Value,
) -> Result<DiagnosticBundle, String> {
    fs::create_dir_all(dest).map_err(|e| format!("创建诊断包目标目录失败：{}（请确认目录可写）", e))?;
    let zip_path = unique_zip_path(dest);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut names = Vec::new();

    macro_rules! add_text {
        ($name:expr, $text:expr) => {
            let name = $name.to_string();
            if !names.contains(&name) {
                names.push(name.clone());
                files.push((name, $text.into_bytes()));
            }
        };
    }

    add_text!("logs/app.log", render_log_lines(logs));
    add_text!("logs/app.json", serde_json::to_string_pretty(logs).unwrap_or_else(|_| "[]".into()));
    add_text!("tasks.json", serde_json::to_string_pretty(tasks).unwrap_or_else(|_| "[]".into()));
    add_text!("task-events.json", serde_json::to_string_pretty(task_events).unwrap_or_else(|_| "[]".into()));

    // 任务执行时间线：日志 + 任务状态 + 统一事件通道按时间排成一张表，便于看出哪一步卡住。
    let mut timeline: Vec<serde_json::Value> = Vec::new();
    for l in logs {
        timeline.push(serde_json::json!({
            "time": l.time, "source": "log", "label": l.scope,
            "detail": redact(&l.message), "level": l.level,
        }));
    }
    for t in tasks {
        timeline.push(serde_json::json!({
            "time": t.started_at, "source": "task", "label": t.kind,
            "detail": format!("{} · {}", t.label, t.status),
        }));
    }
    for e in task_events {
        timeline.push(serde_json::json!({
            "time": e.at, "source": "task-event", "label": e.kind,
            "detail": format!("{} · {} · {}", e.event, e.stage, e.status),
        }));
    }
    for e in js_errors {
        timeline.push(serde_json::json!({
            "time": e.time, "source": "js-error", "label": e.kind,
            "detail": e.message.clone(),
        }));
    }
    timeline.sort_by(|a, b| {
        let at = a.get("time").and_then(|v| v.as_str()).unwrap_or("");
        let bt = b.get("time").and_then(|v| v.as_str()).unwrap_or("");
        at.cmp(bt)
    });
    add_text!("timeline.json", serde_json::to_string_pretty(&timeline).unwrap_or_else(|_| "[]".into()));

    let view = diagnostics_view(js_errors, None, None);
    add_text!("js-errors.jsonl", {
        let mut out = String::new();
        for e in js_errors {
            out.push_str(&serde_json::to_string(e).unwrap_or_else(|_| "{}".into()));
            out.push('\n');
        }
        out
    });
    add_text!("js-error-groups.json", serde_json::to_string_pretty(&view.groups).unwrap_or_else(|_| "[]".into()));

    let failure_count = if let Some(snap) = failure_snapshot {
        let text = serde_json::to_string_pretty(snap).unwrap_or_else(|_| "{}".into());
        // 验收失败报告自动附带最近 JS 错误片段（脱敏后），便于直接定位 null is not an object 之类问题
        let failure_text = if js_errors.is_empty() {
            serde_json::to_string_pretty(snap).unwrap_or_else(|_| "{}".into())
        } else {
            let mut value: Value = serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(obj) = value.as_object_mut() {
                obj.insert("recentErrors".into(), Value::Array(recent_error_excerpt(js_errors, 8)));
            }
            serde_json::to_string_pretty(&value).unwrap_or(text)
        };
        add_text!("verification-failure.json", failure_text);
        if let Some(dom) = snap.get("domSnippet").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            add_text!("verification-failure.dom.html", dom.to_string());
        }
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
        "system": system_info,
        "counts": {
            "logs": logs.len(),
            "tasks": tasks.len(),
            "taskEvents": task_events.len(),
            "failureItems": failure_count,
            "jsErrors": js_errors.len(),
            "errorGroups": view.groups.len(),
        },
        "files": names,
    });
    add_text!("manifest.json", serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".into()));
    add_text!("README.txt", format!(
        "Forge 本地诊断包\n================\n导出时间：{}\n应用版本：{}\n系统：{}\n\n内容：\n- logs/app.log / logs/app.json：应用日志（已脱敏）\n- tasks.json / task-events.json：最近工具任务与统一事件通道记录\n- timeline.json：日志 / 任务 / 事件 / JS 错误合并执行时间线\n- js-errors.jsonl / js-error-groups.json：JS 错误上下文与聚类（次数、首末次时间）\n- verification-failure.json：最近一次验收失败快照，含 recentErrors 错误片段（如有）\n- manifest.json：版本、系统信息与计数\n\n说明：诊断包全程只在本机指定目录生成 zip，没有任何上传或外传步骤。\n",
        exported_at, app_version, redact(&system_info.to_string()).chars().take(300).collect::<String>()
    ));

    write_zip(&zip_path, &files)?;
    Ok(DiagnosticBundle {
        zip_path: zip_path.to_string_lossy().to_string(),
        dir: dest.to_string_lossy().to_string(),
        files: names,
        log_count: logs.len(),
        task_count: tasks.len(),
        event_count: task_events.len(),
        failure_count,
        error_count: js_errors.len(),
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

    fn err(id: &str, time: &str, kind: &str, msg: &str, tool: &str, task: &str) -> JsErrorRecord {
        JsErrorRecord {
            id: id.into(),
            time: time.into(),
            kind: kind.into(),
            message: msg.into(),
            stack: format!("TypeError at render (app.js:42:11)\n  at {}/src/main.js", "/Users/demo"),
            context: "project=demo".into(),
            task_id: task.into(),
            tool: tool.into(),
            app_version: "2.33.6".into(),
            category: "state-guard".into(),
            view: "proto".into(),
            timestamp: Some(1766000000000),
            system: serde_json::json!({"platform": "darwin"}),
        }
    }

    #[test]
    fn redacts_tokens_cookies_and_user_paths() {
        let raw = "GET /api token=abc123secret Authorization: Bearer eyJhbGciOi file=/Users/alice/Projects/demo cookie: sid=xyz";
        let clean = redact(raw);
        assert!(!clean.contains("abc123secret"), "{}", clean);
        assert!(!clean.contains("eyJhbGciOi"), "{}", clean);
        assert!(!clean.contains("/Users/alice"), "{}", clean);
        assert!(!clean.contains("xyz"), "{}", clean);
        assert!(clean.contains("[REDACTED]") && clean.contains("[USER]"), "{}", clean);
    }

    #[test]
    fn append_read_and_cluster_js_errors_with_filters() {
        let dir = std::env::temp_dir().join(format!("forge-jserr-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let first = err("1", "2026-12-18 12:00:00", "js-error", "TypeError: null is not an object (evaluating 'e.state')", "prototype", "task-1");
        let saved = append_js_error(&dir, first.clone()).unwrap();
        assert!(saved.message.contains("[USER]") || saved.stack.contains("[USER]"));
        append_js_error(&dir, err("2", "2026-12-18 12:01:00", "js-error", &first.message, "prototype", "task-1")).unwrap();
        append_js_error(&dir, err("3", "2026-12-18 12:02:00", "js-error", "other error", "blender", "task-2")).unwrap();
        let records = read_js_errors(&dir);
        assert_eq!(records.len(), 3);
        // 同一错误 30 秒内重复上报去重
        append_js_error(&dir, err("4", "2026-12-18 12:00:10", "js-error", &first.message, "prototype", "task-1")).unwrap();
        assert_eq!(read_js_errors(&dir).len(), 3);

        let all = diagnostics_view(&records, None, None);
        assert_eq!(all.total, 3);
        assert_eq!(all.groups.len(), 2);
        assert_eq!(all.tools, vec!["blender", "prototype"]);
        let group = all.groups.iter().find(|g| g.message.contains("null is not an object")).unwrap();
        assert_eq!(group.count, 2);
        assert_eq!(group.first_seen, "2026-12-18 12:00:00");
        assert_eq!(group.last_seen, "2026-12-18 12:01:00");
        let filtered = diagnostics_view(&records, Some("prototype"), Some("task-1"));
        assert_eq!(filtered.total, 2);
        assert_eq!(filtered.groups.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_local_zip_bundle_with_js_errors_and_failure_context() {
        let dest = std::env::temp_dir().join(format!("forge-diag-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dest).unwrap();
        let failure = serde_json::json!({
            "summary": "1 项失败",
            "domSnippet": "<div class=\"err\">ui-error</div>",
            "items": [{ "id": "ui-error", "message": "页面报错" }]
        });
        let errors = vec![err("1", "2026-12-18 12:00:00", "js-error", "TypeError: null is not an object", "prototype", "task-1")];
        let bundle = build_bundle(
            &dest,
            Some(Path::new("/tmp/demo")),
            &[log(1, "INFO", "应用启动"), log(2, "ERROR", "ui-error 详情")],
            &[],
            &[],
            Some(&failure),
            &errors,
            "2.33.6",
            &serde_json::json!({"platform": "darwin", "arch": "aarch64"}),
        )
        .unwrap();
        assert!(bundle.local_only);
        assert_eq!(bundle.log_count, 2);
        assert_eq!(bundle.failure_count, 1);
        assert_eq!(bundle.error_count, 1);
        assert!(bundle.zip_path.ends_with(".zip"));
        assert!(Path::new(&bundle.zip_path).is_file());
        assert!(bundle.files.contains(&"timeline.json".to_string()));
        assert!(bundle.files.contains(&"js-error-groups.json".to_string()));

        let archive = std::fs::read(Path::new(&bundle.zip_path)).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).unwrap();
        let mut failure_text = String::new();
        use std::io::Read;
        zip.by_name("verification-failure.json")
            .unwrap()
            .read_to_string(&mut failure_text)
            .unwrap();
        assert!(failure_text.contains("recentErrors"));
        assert!(failure_text.contains("null is not an object"));
        let mut manifest = String::new();
        zip.by_name("manifest.json").unwrap().read_to_string(&mut manifest).unwrap();
        assert!(manifest.contains("\"appVersion\": \"2.33.6\""));
        assert!(manifest.contains("\"localOnly\": true"));

        // 再次导出不覆盖旧 zip
        let second = build_bundle(&dest, None, &[], &[], &[], None, &[], "2.33.6", &serde_json::json!({})).unwrap();
        assert_ne!(bundle.zip_path, second.zip_path);
        assert!(Path::new(&bundle.zip_path).is_file());
        let _ = fs::remove_dir_all(dest);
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
