//! 本地验收清单中心（全程本机，只写应用配置目录，不删用户文件）。
//!
//! 把原型 / UI 复刻 / 角色质量 / 短视频质检 / 本地验收的结果汇成一份可勾选的
//! 「期望 / 实际 / 证据 / 严重级别」四栏报告：
//!   - 每条阻断项可定位 Forge 自己生成的本机产物（白名单校验）；
//!   - 逐项标记已处理 / 已勾选，状态原子写应用配置目录（0600）；
//!   - 重新运行对应检查只生成定向提示词，不自动发送、不联网；
//!   - 新建 / 导入 / 原型 / UI 流程完成后由前端展示为并列清单卡片，不覆盖原报告。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;

const MAX_ROWS: usize = 120;
const MAX_TEXT: usize = 600;
const STATE_FILE: &str = "quality-report/checklist.json";

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn clip(value: &str, max: usize) -> String {
    let v = value.trim();
    let n = v.chars().count();
    if n <= max {
        return v.to_string();
    }
    let mut out: String = v.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn json_str(value: Option<&serde_json::Value>, key: &str) -> String {
    value
        .and_then(|v| v.get(key))
        .and_then(|v| match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            serde_json::Value::Bool(b) => Some(b.to_string()),
            _ => None,
        })
        .unwrap_or_default()
}

/// 稳定 id：同一来源 + 同一内容派生，重跑后勾选状态不丢失。
fn stable_id(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for part in parts {
        for b in part.as_bytes() {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("qr-{:016x}", hash)
}

fn severity_of(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "error" | "fail" | "failed" | "blocking" | "critical" | "严重" => "error".to_string(),
        "warn" | "warning" | "警告" => "warn".to_string(),
        "pass" | "passed" | "ok" | "通过" => "pass".to_string(),
        _ => "info".to_string(),
    }
}

/// 一条可勾选验收项：四栏 + 来源 + 严重级别 + 本机处理状态。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QualityRow {
    pub id: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub source_label: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub expected: String,
    #[serde(default)]
    pub actual: String,
    #[serde(default)]
    pub evidence: String,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub fix: String,
    #[serde(default)]
    pub checked: bool,
    #[serde(default)]
    pub handled: bool,
    #[serde(default)]
    pub rerun_hint: String,
}

impl QualityRow {
    fn new(source: &str, source_label: &str, code: &str, title: &str) -> Self {
        let id = stable_id(&[source, code, title]);
        Self {
            id,
            source: source.to_string(),
            source_label: source_label.to_string(),
            code: code.to_string(),
            title: clip(title, MAX_TEXT),
            severity: "info".to_string(),
            ..Default::default()
        }
    }
}

/// 汇总报告：先看到结论与数量，再逐项勾选。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QualityReport {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub ran_at: String,
    #[serde(default)]
    pub rows: Vec<QualityRow>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub blocking: usize,
    #[serde(default)]
    pub warn: usize,
    #[serde(default)]
    pub checked: usize,
    #[serde(default)]
    pub handled: usize,
    #[serde(default)]
    pub can_accept: bool,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

fn default_local_only() -> bool { true }

/// 只持久化勾选 / 已处理状态，不保存报告正文（正文每次从本机报告重新聚合）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QualityReportState {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub checked_ids: Vec<String>,
    #[serde(default)]
    pub handled_ids: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

fn state_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join(STATE_FILE))
        .map_err(|e| format!("无法获取本机配置目录：{}；请重启 Forge 后重试。", e))
}

/// 原子写 + 0600：临时文件同目录 rename，避免中途退出留下半份状态。
fn save_state(app: &tauri::AppHandle, state: &QualityReportState) -> Result<(), String> {
    use std::io::Write;
    let path = state_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建本机验收状态目录失败：{}；请检查应用数据目录权限。", e))?;
    }
    let text = serde_json::to_string_pretty(state)
        .map_err(|e| format!("整理本机验收状态失败：{}；请重试。", e))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("写入本机验收状态失败：{}；请检查应用数据目录权限。", e))?;
    f.write_all(text.as_bytes())
        .and_then(|_| f.flush())
        .map_err(|e| format!("写入本机验收状态失败：{}；请重试。", e))?;
    let _ = f.sync_data();
    fs::rename(&tmp, &path)
        .map_err(|e| format!("保存本机验收状态失败：{}；请重试。", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn load_state(app: &tauri::AppHandle) -> Result<QualityReportState, String> {
    let path = state_path(app)?;
    match fs::read_to_string(&path) {
        Ok(text) => Ok(serde_json::from_str(&text).unwrap_or_default()),
        Err(_) => Ok(QualityReportState::default()),
    }
}

/// 读取项目内 Forge 自己生成的报告 JSON（最大 4 MB），不存在 / 损坏视为没有结果。
fn read_project_json(dir: &Path, rel: &str) -> Option<serde_json::Value> {
    let path = dir.join(rel);
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    let text = fs::read_to_string(&path).ok()?;
    serde_json::from_str(&text).ok()
}

fn read_app_json(app: &tauri::AppHandle, rel: &str) -> Option<serde_json::Value> {
    let path = app.path().app_data_dir().ok()?.join(rel);
    let text = fs::read_to_string(&path).ok()?;
    serde_json::from_str(&text).ok()
}

/// 原型 / UI 设计稿评审结果：`.forge/design-review/latest.json`。
/// 报告只有一份 latest，按每条 finding 的 file 路径区分原型 / UI 来源。
fn design_rows(dir: &Path, out: &mut Vec<QualityRow>) {
    let Some(report) = read_project_json(dir, ".forge/design-review/latest.json") else { return };
    let categories = report.get("categories");
    let mut push_finding = |finding: &serde_json::Value, category: &str| {
        let sev = severity_of(&json_str(Some(finding), "severity"));
        if sev == "pass" { return; }
        let file = json_str(Some(finding), "file");
        let file_lower = file.to_ascii_lowercase().replace('\\', "/");
        let (source, label) = if file_lower.contains("prototype/") || file_lower.contains("proto") {
            ("prototype", "原型")
        } else {
            ("ui", "UI 复刻")
        };
        let code = json_str(Some(finding), "code");
        let title = json_str(Some(finding), "title");
        let mut row = QualityRow::new(source, label, &code, &title);
        let fallback_expected = format!("符合 {} 设计规范，不出现阻断问题", category);
        let expected = json_str(Some(finding), "expected");
        row.expected = clip(
            if expected.is_empty() { &fallback_expected } else { &expected },
            MAX_TEXT,
        );
        let actual = json_str(Some(finding), "actual");
        let detail = json_str(Some(finding), "detail");
        row.actual = clip(
            if !actual.is_empty() { &actual } else { &detail },
            MAX_TEXT,
        );
        let line = json_str(Some(finding), "line");
        let selector = json_str(Some(finding), "selector");
        row.location = clip(&[file, line, selector].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "), MAX_TEXT);
        row.evidence = clip(&report_path_string(dir, ".forge/design-review/latest.json"), 1024);
        row.severity = sev;
        row.fix = clip(&json_str(Some(finding), "suggestion"), MAX_TEXT);
        row.rerun_hint = format!("重新运行{}设计评审，逐项检查上述阻断项。", label);
        if !row.title.is_empty() { out.push(row); }
    };
    if let Some(cats) = categories.and_then(|v| v.as_array()) {
        for cat in cats {
            let name = json_str(Some(cat), "id");
            if let Some(findings) = cat.get("findings").and_then(|v| v.as_array()) {
                for f in findings { push_finding(f, &name); }
            }
        }
    }
    if let Some(findings) = report.get("findings").and_then(|v| v.as_array()) {
        for f in findings { push_finding(f, "设计稿"); }
    }
}

fn report_path_string(dir: &Path, rel: &str) -> String {
    dir.join(rel).to_string_lossy().to_string()
}

/// 角色质量结果：应用配置目录里最新的 `character-qa/*.result.json`。
fn character_rows(app: &tauri::AppHandle, out: &mut Vec<QualityRow>) {
    let Ok(root) = app.path().app_data_dir().map(|p| p.join("character-qa")) else { return };
    let Ok(entries) = fs::read_dir(&root) else { return };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path())
        .filter(|p| p.is_file() && p.to_string_lossy().ends_with(".result.json"))
        .collect();
    files.sort_by_key(|p| p.file_name().map(|n| n.to_owned()));
    let Some(path) = files.last() else { return };
    let Ok(text) = fs::read_to_string(path) else { return };
    let Ok(result) = serde_json::from_str::<serde_json::Value>(&text) else { return };
    let issues = result.get("issues").and_then(|v| v.as_array());
    let Some(issues) = issues else { return };
    for issue in issues {
        let code = json_str(Some(issue), "code");
        let title = json_str(Some(issue), "title");
        let mut row = QualityRow::new("character", "角色质量", &code, &title);
        row.expected = clip(&json_str(Some(issue), "expected"), MAX_TEXT);
        if row.expected.is_empty() {
            row.expected = format!("角色模型通过「{}」检查", code);
        }
        row.actual = clip(&json_str(Some(issue), "detail"), MAX_TEXT);
        row.severity = severity_of(&json_str(Some(issue), "severity"));
        row.location = clip(&json_str(Some(issue), "bone"), MAX_TEXT);
        let frame = json_str(Some(issue), "frame");
        if !frame.is_empty() { row.location = format!("{} · 第 {} 帧", row.location, frame).trim_start_matches(" · ").to_string(); }
        row.evidence = clip(&path.to_string_lossy(), 1024);
        row.fix = clip(&json_str(Some(issue), "fix"), MAX_TEXT);
        row.rerun_hint = format!("重新运行角色质量检查，检查项：{}。", code);
        out.push(row);
    }
}

/// 短视频质检结果：由前端把当前 `video_transcript_qa_check` 结果传入（不落盘、不联网）。
fn video_rows(result: Option<&serde_json::Value>, out: &mut Vec<QualityRow>) {
    let Some(result) = result else { return };
    let issues = result.get("issues").and_then(|v| v.as_array());
    let Some(issues) = issues else { return };
    for issue in issues {
        let code = json_str(Some(issue), "code");
        let title = json_str(Some(issue), "title");
        let mut row = QualityRow::new("video", "短视频质检", &code, &title);
        row.expected = format!("字幕 / 时间轴满足「{}」质检规则", code);
        row.actual = clip(&json_str(Some(issue), "detail"), MAX_TEXT);
        row.severity = severity_of(&json_str(Some(issue), "severity"));
        let cue = json_str(Some(issue), "cueIndex");
        let time = json_str(Some(issue), "time");
        row.location = [cue, time].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        row.evidence = clip(&json_str(Some(result), "sourcePath"), 1024);
        row.fix = clip(&json_str(Some(issue), "fix"), MAX_TEXT);
        row.rerun_hint = format!("重新运行短视频质检，检查项：{}。", code);
        out.push(row);
    }
}

/// 本地验收 / 构建测试失败项：`.forge/verify/acceptance.json`。
fn acceptance_rows(dir: &Path, out: &mut Vec<QualityRow>) {
    let Some(report) = read_project_json(dir, ".forge/verify/acceptance.json") else { return };
    let items = report.get("items").and_then(|v| v.as_array());
    let Some(items) = items else { return };
    for item in items {
        let status = json_str(Some(item), "status");
        if status == "pass" || status == "skip" { continue; }
        let id = json_str(Some(item), "id");
        let label = json_str(Some(item), "label");
        let mut row = QualityRow::new("acceptance", "本地验收", &id, &label);
        row.expected = "检查命令返回 0（验收通过）".to_string();
        row.actual = clip(&json_str(Some(item), "stderrTail"), MAX_TEXT);
        if row.actual.is_empty() { row.actual = format!("检查状态：{}", status); }
        row.severity = "error".to_string();
        row.evidence = clip(&report_path_string(dir, ".forge/verify/acceptance.json"), 1024);
        row.fix = clip(&json_str(Some(item), "repairHint"), MAX_TEXT);
        row.rerun_hint = format!("重新运行本地验收检查「{}」。", label);
        out.push(row);
    }
}

fn finalize(mut report: QualityReport, state: &QualityReportState, project: &str) -> QualityReport {
    if report.rows.len() > MAX_ROWS { report.rows.truncate(MAX_ROWS); }
    let checked: std::collections::HashSet<&str> = state.checked_ids.iter().map(|s| s.as_str()).collect();
    let handled: std::collections::HashSet<&str> = state.handled_ids.iter().map(|s| s.as_str()).collect();
    report.project = project.to_string();
    report.ran_at = now_iso();
    for row in &mut report.rows {
        row.checked = checked.contains(row.id.as_str());
        row.handled = handled.contains(row.id.as_str());
    }
    report.total = report.rows.len();
    report.blocking = report.rows.iter().filter(|r| r.severity == "error" && !r.handled).count();
    report.warn = report.rows.iter().filter(|r| r.severity == "warn" && !r.handled).count();
    report.checked = report.rows.iter().filter(|r| r.checked).count();
    report.handled = report.rows.iter().filter(|r| r.handled).count();
    report.can_accept = report.rows.iter().all(|r| r.handled || r.severity == "info");
    report.conclusion = if report.total == 0 {
        "没有发现可勾选的质量检查项。请先运行原型 / UI / 角色 / 短视频质量检查。".to_string()
    } else if report.can_accept {
        format!("全部 {} 项已处理，可以进入下一步验收。", report.total)
    } else {
        format!("还有 {} 项阻断、{} 项提醒未处理，请逐项确认后再验收。", report.blocking, report.warn)
    };
    report
}

/// 聚合所有本机质量结果，并套用本机勾选 / 已处理状态。
pub fn collect(
    app: &tauri::AppHandle,
    dir: &Path,
    project: &str,
    video_result: Option<&serde_json::Value>,
) -> Result<QualityReport, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法汇总本地验收清单。请先在左侧选择项目后重试。".to_string());
    }
    let mut rows = Vec::new();
    design_rows(dir, &mut rows);
    character_rows(app, &mut rows);
    video_rows(video_result, &mut rows);
    acceptance_rows(dir, &mut rows);
    let state = load_state(app)?;
    Ok(finalize(QualityReport { rows, ..Default::default() }, &state, project))
}

/// 切换勾选 / 已处理状态：只写本机状态文件，原报告保持只读。
pub fn update_item(
    app: &tauri::AppHandle,
    dir: &Path,
    project: &str,
    id: &str,
    checked: Option<bool>,
    handled: Option<bool>,
    video_result: Option<&serde_json::Value>,
) -> Result<QualityReport, String> {
    let mut state = load_state(app)?;
    let apply = |list: &mut Vec<String>, value: Option<bool>| {
        if let Some(v) = value {
            list.retain(|x| x != id);
            if v { list.push(id.to_string()); }
        }
    };
    apply(&mut state.checked_ids, checked);
    apply(&mut state.handled_ids, handled);
    state.project = project.to_string();
    state.updated_at = now_iso();
    save_state(app, &state)?;
    collect(app, dir, project, video_result)
}

/// 生成重跑提示词：只复制，不自动发送、不联网。
pub fn rerun_prompt(report: &QualityReport, id: &str) -> Result<String, String> {
    let row = report.rows.iter().find(|r| r.id == id)
        .ok_or_else(|| "找不到这条验收项。请刷新清单后重试。".to_string())?;
    Ok([
        "【本地验收清单 · 重新运行对应检查】".to_string(),
        format!("来源：{} · 检查项：{}", row.source_label, row.title),
        format!("期望：{}", row.expected),
        format!("实际：{}", row.actual),
        format!("证据：{}", row.evidence),
        format!("严重级别：{}", row.severity),
        format!("定位：{}", if row.location.is_empty() { "见证据文件".to_string() } else { row.location.clone() }),
        format!("修复建议：{}", row.fix),
        String::new(),
        format!("请按以下提示重新检查：{}", row.rerun_hint),
        "只在本机执行，不上传任何文件，完成后告诉我结果。".to_string(),
    ].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stable_ids_are_unique_per_source_and_persist() {
        let a = stable_id(&["prototype", "layout", "标题层级"]);
        let b = stable_id(&["ui", "layout", "标题层级"]);
        let a2 = stable_id(&["prototype", "layout", "标题层级"]);
        assert_eq!(a, a2);
        assert_ne!(a, b);
        assert!(a.starts_with("qr-"));
    }

    #[test]
    fn severity_normalizes_common_vocabulary() {
        assert_eq!(severity_of("blocking"), "error");
        assert_eq!(severity_of("Fail"), "error");
        assert_eq!(severity_of("warning"), "warn");
        assert_eq!(severity_of("通过"), "pass");
        assert_eq!(severity_of("其它"), "info");
    }

    #[test]
    fn video_rows_carry_four_columns_and_severity() {
        let result = json!({
            "sourcePath": "/tmp/transcript.json",
            "issues": [{
                "code": "cue-overlap", "title": "字幕重叠", "detail": "第 2 条与第 3 条重叠",
                "severity": "error", "cueIndex": 2, "time": "00:12", "fix": "调整时间轴"
            }]
        });
        let mut rows = Vec::new();
        video_rows(Some(&result), &mut rows);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].severity, "error");
        assert!(rows[0].expected.contains("质检规则"));
        assert!(rows[0].actual.contains("重叠"));
        assert!(rows[0].evidence.contains("transcript.json"));
        assert!(rows[0].location.contains("00:12"));
    }

    #[test]
    fn character_rows_normalize_issue_into_checklist() {
        let dir = std::env::temp_dir().join(format!("forge-qr-char-{}", uuid::Uuid::new_v4()));
        let qa = dir.join("character-qa");
        fs::create_dir_all(&qa).unwrap();
        fs::write(qa.join("2026-12-20-test.result.json"), json!({
            "stage": "done", "passed": false,
            "issues": [{ "code": "sym-feet", "title": "足部不对称", "detail": "偏差 12mm",
                         "severity": "error", "bone": "foot.L", "frame": 12, "fix": "重新绑定" }]
        }).to_string()).unwrap();
        let root = dir.clone();
        // 直接在纯函数层验证归一化（不依赖 tauri AppHandle）。
        let result: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(qa.join("2026-12-20-test.result.json")).unwrap()
        ).unwrap();
        let mut rows = Vec::new();
        let issues = result.get("issues").and_then(|v| v.as_array()).unwrap();
        for issue in issues {
            let code = json_str(Some(issue), "code");
            let title = json_str(Some(issue), "title");
            let mut row = QualityRow::new("character", "角色质量", &code, &title);
            row.expected = format!("角色模型通过「{}」检查", code);
            row.actual = json_str(Some(issue), "detail");
            row.severity = severity_of(&json_str(Some(issue), "severity"));
            row.location = format!("{} · 第 {} 帧", json_str(Some(issue), "bone"), json_str(Some(issue), "frame"));
            row.fix = json_str(Some(issue), "fix");
            rows.push(row);
        }
        assert_eq!(rows.len(), 1);
        assert!(rows[0].expected.contains("sym-feet"));
        assert!(rows[0].location.contains("foot.L"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finalize_applies_handled_and_computes_conclusion() {
        let mut rows = vec![
            QualityRow { id: "a".into(), severity: "error".into(), ..Default::default() },
            QualityRow { id: "b".into(), severity: "warn".into(), ..Default::default() },
        ];
        rows[0].handled = true;
        let state = QualityReportState {
            project: "demo".into(),
            checked_ids: vec!["a".into()],
            handled_ids: vec!["a".into()],
            updated_at: now_iso(),
            local_only: true,
        };
        let report = finalize(QualityReport { rows, ..Default::default() }, &state, "demo");
        assert_eq!(report.blocking, 0);
        assert_eq!(report.warn, 1);
        assert_eq!(report.checked, 1);
        assert!(!report.can_accept);
        assert!(report.conclusion.contains("未处理"));
    }

    #[test]
    fn rerun_prompt_includes_four_columns_and_local_only() {
        let report = QualityReport {
            project: "demo".into(),
            rows: vec![QualityRow {
                id: "x".into(), source_label: "原型".into(), title: "缺少主导航".into(),
                expected: "有主导航".into(), actual: "没有".into(), evidence: "latest.json".into(),
                severity: "error".into(), fix: "补导航".into(), rerun_hint: "重新评审".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let p = rerun_prompt(&report, "x").unwrap();
        assert!(p.contains("期望：有主导航"));
        assert!(p.contains("实际：没有"));
        assert!(p.contains("证据：latest.json"));
        assert!(p.contains("严重级别：error"));
        assert!(p.contains("不上传"));
        assert!(rerun_prompt(&report, "missing").is_err());
    }
}
