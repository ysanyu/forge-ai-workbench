//! 验收报告明细与历史：把「1 项失败」升级为逐项期望 / 实际 / 产物路径，
//! 并支持按勾选失败项生成结构化 Claude 修复请求（预填输入框，不自动发送）。
//!
//! 与 `acceptance_report` 的分工：那边是本轮检查计划与进度，这边是面向人看的
//! 「报告 + 历史」视图。历史每次验收都写一条（含通过轮次），最多 30 条，
//! 只写项目 `.forge/verify/report-history/`（应用产物，不碰用户文件），全程本机。

use crate::acceptance_report::{AcceptanceItem, AcceptanceReport};
use crate::verification::{self, FailureItem, VerifyCheck};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const HISTORY_LIMIT: usize = 30;
const HISTORY_DIR: &str = ".forge/verify/report-history";
const INDEX_FILE: &str = "index.json";

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn history_dir(dir: &Path) -> PathBuf {
    dir.join(HISTORY_DIR)
}

fn index_path(dir: &Path) -> PathBuf {
    history_dir(dir).join(INDEX_FILE)
}

fn clip(value: &str, max: usize) -> String {
    let s = value.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", head)
}

/// 绝对路径脱敏后只留文件名与行号；相对路径保留目录与行号，不回传用户目录原文。
fn safe_artifact(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let normalized = t.replace('\\', "/");
    let candidate = normalized.trim_start_matches("./");
    let filename = Path::new(candidate)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let looks_absolute = candidate.starts_with('/')
        || candidate.starts_with("file:")
        || (candidate.len() > 1
            && candidate.as_bytes()[1] == b':'
            && candidate.as_bytes()[0].is_ascii_alphabetic())
        || candidate.starts_with("Users/")
        || candidate.starts_with("home/")
        || candidate.starts_with("private/var/");
    let cleaned = if looks_absolute || candidate.contains("..") {
        let mut parts = filename.splitn(2, ':');
        let base = parts.next().unwrap_or("");
        match parts.next() {
            Some(line) if !line.is_empty() && line.chars().all(|c| c.is_ascii_digit()) => {
                format!("{}:{}", base, line)
            }
            _ => base.to_string(),
        }
    } else {
        let mut parts = candidate.splitn(2, ':');
        let base = parts.next().unwrap_or("");
        match parts.next() {
            Some(line) if !line.is_empty() && line.chars().all(|c| c.is_ascii_digit()) => {
                format!("{}:{}", base, line)
            }
            _ => base.to_string(),
        }
    };
    if cleaned.is_empty() || cleaned.chars().count() > 240 {
        None
    } else {
        Some(cleaned)
    }
}

fn first_error_line(output: &str) -> String {
    output
        .lines()
        .map(str::trim)
        .find(|line| {
            let low = line.to_lowercase();
            low.contains("error")
                || low.contains("fail")
                || low.contains("expected")
                || line.contains("错误")
                || line.contains("失败")
                || line.starts_with('✗')
        })
        .map(|line| clip(line, 240))
        .unwrap_or_default()
}

fn source_line(output: &str, key: &str) -> String {
    let low = key.to_lowercase();
    let lines: Vec<&str> = output.lines().collect();
    // 优先返回 `Expected: 3` 这类带冒号的值行，避免命中 `expect(...).toBe(expected)`。
    let valued = lines.iter().find(|line| {
        let trimmed = line.trim().to_lowercase();
        trimmed.starts_with(&low) && trimmed.contains(':')
    });
    let matched = valued.copied().or_else(|| lines.iter().find(|line| line.to_lowercase().contains(&low)).copied());
    matched.map(|line| clip(line, 240)).unwrap_or_default()
}

/// 取 `Expected: 3` / `Received: 2` 冒号后的值（来源说明由 `source_line` 保留原始行）。
fn pair_value(output: &str, key: &str) -> String {
    let low = key.to_lowercase();
    output
        .lines()
        .find(|line| line.to_lowercase().contains(&low))
        .and_then(|line| line.split_once(':'))
        .map(|(_, value)| clip(value, 240))
        .unwrap_or_default()
}

/// 一条可定位的验收明细：期望行为、实际行为、产物路径与证据来源。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReportDetail {
    pub id: String,
    pub label: String,
    pub category: String,
    pub command: String,
    pub status: String,
    pub expected: String,
    pub actual: String,
    pub expected_source: String,
    pub actual_source: String,
    #[serde(default)]
    pub artifacts: Vec<String>,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub hint: String,
    pub output: String,
    pub ran_at: String,
    #[serde(default)]
    pub local_only: bool,
}

/// 从检查项生成明细；失败项期望 / 实际优先用测试输出的 Expected / Received。
pub fn detail_from_check(check: &VerifyCheck, ran_at: &str) -> ReportDetail {
    let evidence = verification::failure_evidence(&FailureItem {
        id: check.id.clone(),
        label: check.label.clone(),
        category: check.category.clone(),
        command: check.command.clone(),
        message: check.hint.clone(),
        output: check.output.clone(),
        hint: check.hint.clone(),
        ..Default::default()
    });
    let mut artifacts = Vec::new();
    for loc in &evidence.locations {
        let raw = match loc.line {
            Some(line) => format!("{}:{}", loc.file, line),
            None => loc.file.clone(),
        };
        if let Some(path) = safe_artifact(&raw) {
            if !artifacts.contains(&path) {
                artifacts.push(path);
            }
        }
    }
    for change in &evidence.recent_changes {
        if let Some(path) = safe_artifact(change) {
            if !artifacts.contains(&path) {
                artifacts.push(path);
            }
        }
    }
    let expected = if evidence.expected.trim().is_empty() {
        "命令返回 0 / 验收检查通过".to_string()
    } else {
        evidence.expected
    };
    let actual = if evidence.actual.trim().is_empty() {
        let fallback = first_error_line(&check.output);
        let fallback = if fallback.is_empty() {
            pair_value(&check.output, "received")
        } else {
            fallback
        };
        let fallback = if fallback.is_empty() {
            pair_value(&check.output, "actual")
        } else {
            fallback
        };
        clip(if fallback.is_empty() { &check.hint } else { &fallback }, 300)
    } else {
        clip(&evidence.actual, 300)
    };
    let received = source_line(&check.output, "received");
    let actual_source = if received.is_empty() {
        source_line(&check.output, "actual")
    } else {
        received
    };
    ReportDetail {
        id: check.id.clone(),
        label: if check.label.trim().is_empty() { check.id.clone() } else { check.label.clone() },
        category: check.category.clone(),
        command: check.command.clone(),
        status: check.status.clone(),
        expected,
        actual,
        expected_source: source_line(&check.output, "expected"),
        actual_source,
        artifacts,
        exit_code: check.exit_code,
        timed_out: check.timed_out,
        hint: clip(&check.hint, 240),
        output: clip(&check.output, 1600),
        ran_at: ran_at.to_string(),
        local_only: true,
    }
}

/// 从结构化验收报告构造逐项明细（复用报告里的 stderrTail / relatedFiles 作为兜底）。
pub fn details_from_report(report: &AcceptanceReport) -> Vec<ReportDetail> {
    let ran_at = if report.ran_at.trim().is_empty() { now_iso() } else { report.ran_at.clone() };
    report.items.iter().map(|item| detail_from_acceptance_item(item, &ran_at)).collect()
}

fn detail_from_acceptance_item(item: &AcceptanceItem, ran_at: &str) -> ReportDetail {
    let check = VerifyCheck {
        id: item.id.clone(),
        label: item.label.clone(),
        category: item.category.clone(),
        command: item.command.clone(),
        status: item.status.clone(),
        exit_code: item.exit_code,
        timed_out: item.timed_out,
        duration_ms: item.duration_ms,
        output: item.stderr_tail.clone(),
        hint: item.repair_hint.clone(),
    };
    let mut detail = detail_from_check(&check, ran_at);
    // 报告的 relatedFiles 由后端从输出解析，优先于兜底解析。
    for raw in &item.related_files {
        if let Some(path) = safe_artifact(raw) {
            if !detail.artifacts.contains(&path) {
                detail.artifacts.push(path);
            }
        }
    }
    detail
}

/// 面向界面的一轮验收报告：逐项期望 / 实际 / 产物 + 本机历史入口。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceReportView {
    pub project: String,
    pub ran_at: String,
    pub summary: String,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub ok: bool,
    pub pass_rate: u32,
    pub details: Vec<ReportDetail>,
    pub logs_dir: String,
    #[serde(default)]
    pub local_only: bool,
}

/// 从已落盘的 VerificationReport / 结构化报告构造视图；两者同源，优先取详细报告。
pub fn build_view(verification: Option<&verification::VerificationReport>, structured: Option<&AcceptanceReport>) -> Option<AcceptanceReportView> {
    let (project, ran_at, summary, passed, failed, skipped, ok, details) = if let Some(r) = verification {
        let ran_at = if r.ran_at.trim().is_empty() { now_iso() } else { r.ran_at.clone() };
        let details = r.checks.iter().map(|c| detail_from_check(c, &ran_at)).collect();
        (r.project.clone(), ran_at, r.summary.clone(), r.passed, r.failed, r.skipped, r.ok, details)
    } else if let Some(r) = structured {
        (r.project.clone(), r.ran_at.clone(), r.summary.clone(), r.passed, r.failed, r.skipped, r.ok, details_from_report(r))
    } else {
        return None;
    };
    let total = passed + failed + skipped;
    let pass_rate = if total == 0 { 0 } else { (passed * 100 / total) as u32 };
    Some(AcceptanceReportView {
        project,
        ran_at,
        summary,
        passed,
        failed,
        skipped,
        ok,
        pass_rate,
        details,
        logs_dir: ".forge/verify/".into(),
        local_only: true,
    })
}

/// 历史列表里的一条摘要（含通过率，用于迭代前后对比）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReportHistoryEntry {
    pub id: String,
    pub ran_at: String,
    pub summary: String,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub ok: bool,
    pub pass_rate: u32,
    pub details: Vec<ReportDetail>,
}

fn entry_id(view: &AcceptanceReportView) -> String {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    let clean: String = view.ran_at.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("{}-{}", stamp, clip(&clean, 20).replace('-', ""))
}

fn write_index(dir: &Path, entries: &[ReportHistoryEntry]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(entries)
        .map_err(|e| format!("整理验收历史索引失败：{}。", e))?;
    std::fs::write(index_path(dir), text)
        .map_err(|e| format!("写入验收历史索引失败：{}（请检查项目目录权限）。", e))
}

/// 每次验收后记录一条历史（含通过轮次），只写 `.forge/verify/report-history/`，最多 30 条。
pub fn record_history(dir: &Path, view: &AcceptanceReportView) -> Result<String, String> {
    let folder = history_dir(dir);
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("创建验收历史目录失败：{}。", e))?;
    let id = entry_id(view);
    let entry = ReportHistoryEntry {
        id: id.clone(),
        ran_at: view.ran_at.clone(),
        summary: view.summary.clone(),
        passed: view.passed,
        failed: view.failed,
        skipped: view.skipped,
        ok: view.ok,
        pass_rate: view.pass_rate,
        details: view.details.clone(),
    };
    let path = folder.join(format!("{}.json", id));
    let text = serde_json::to_string_pretty(&entry)
        .map_err(|e| format!("整理验收历史失败：{}。", e))?;
    std::fs::write(path, text).map_err(|e| format!("保存验收历史失败：{}。", e))?;
    let mut entries = list_history(dir)?;
    entries.insert(0, entry);
    entries.sort_by(|a, b| b.ran_at.cmp(&a.ran_at).then_with(|| b.id.cmp(&a.id)));
    let keep: Vec<String> = entries.iter().take(HISTORY_LIMIT).map(|e| e.id.clone()).collect();
    for old in &entries {
        if !keep.contains(&old.id) {
            // 只删自己写的 `.forge/verify/report-history/<id>.json`，绝不碰用户文件。
            let _ = std::fs::remove_file(folder.join(format!("{}.json", old.id)));
        }
    }
    let kept: Vec<ReportHistoryEntry> = entries.into_iter().filter(|e| keep.contains(&e.id)).collect();
    write_index(dir, &kept)?;
    Ok(id)
}

/// 读取历史摘要（新到旧，最多 30 条）。
pub fn list_history(dir: &Path) -> Result<Vec<ReportHistoryEntry>, String> {
    let text = match std::fs::read_to_string(index_path(dir)) {
        Ok(t) => t,
        Err(_) => return Ok(Vec::new()),
    };
    let mut entries: Vec<ReportHistoryEntry> = serde_json::from_str(&text)
        .map_err(|e| format!("验收历史索引格式异常：{}（可以重新验收生成新索引）。", e))?;
    entries.sort_by(|a, b| b.ran_at.cmp(&a.ran_at).then_with(|| b.id.cmp(&a.id)));
    entries.truncate(HISTORY_LIMIT);
    Ok(entries)
}

/// 读取某一条历史完整明细。
pub fn read_history(dir: &Path, id: &str) -> Result<ReportHistoryEntry, String> {
    let clean = id.trim();
    if clean.is_empty() || clean.contains('/') || clean.contains('\\') || clean.contains("..") {
        return Err("历史编号无效，请从列表里重新选择。".into());
    }
    let path = history_dir(dir).join(format!("{}.json", clean));
    let text = std::fs::read_to_string(path)
        .map_err(|_| "没有找到这条验收历史，可能已被清理；请重新运行验收。".to_string())?;
    serde_json::from_str(&text)
        .map_err(|e| format!("读取验收历史失败：{}。", e))
}

/// 迭代前后通过率对比：当前 - 上一条历史，按相同检查 id 归类修复 / 回归。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PassRateComparison {
    pub previous_id: String,
    pub current_id: String,
    pub previous_rate: u32,
    pub current_rate: u32,
    pub delta: i32,
    pub headline: String,
    #[serde(default)]
    pub fixed: Vec<String>,
    #[serde(default)]
    pub still_failed: Vec<String>,
    #[serde(default)]
    pub regressed: Vec<String>,
}

pub fn compare(previous: &ReportHistoryEntry, current: &AcceptanceReportView) -> PassRateComparison {
    let before: HashSet<&str> = previous.details.iter()
        .filter(|d| d.status == "fail")
        .map(|d| d.id.as_str())
        .collect();
    let after: HashSet<&str> = current.details.iter()
        .filter(|d| d.status == "fail")
        .map(|d| d.id.as_str())
        .collect();
    let name = |id: &str| -> String {
        current.details.iter().find(|d| d.id == id)
            .or_else(|| previous.details.iter().find(|d| d.id == id))
            .map(|d| if d.label.trim().is_empty() { d.id.clone() } else { d.label.clone() })
            .unwrap_or_else(|| id.to_string())
    };
    let fixed: Vec<String> = before.difference(&after).map(|id| name(id)).collect();
    let still: Vec<String> = before.intersection(&after).map(|id| name(id)).collect();
    let regressed: Vec<String> = after.difference(&before).map(|id| name(id)).collect();
    let delta = current.pass_rate as i32 - previous.pass_rate as i32;
    let trend = if delta > 0 { "提升" } else if delta < 0 { "下降" } else { "持平" };
    PassRateComparison {
        previous_id: previous.id.clone(),
        current_id: String::new(),
        previous_rate: previous.pass_rate,
        current_rate: current.pass_rate,
        delta,
        headline: format!(
            "通过率 {}% → {}%（{} {} 个百分点）｜已修复 {} 项，仍失败 {} 项，新增失败 {} 项",
            previous.pass_rate, current.pass_rate, trend, delta.abs(),
            fixed.len(), still.len(), regressed.len()
        ),
        fixed,
        still_failed: still,
        regressed,
    }
}

/// 生成发给 Claude 的结构化修复请求（只拼文本，不发送、不联网）。
/// 未勾选时取全部失败项；每一项都带期望 / 实际 / 命令 / 产物路径 / 日志入口。
pub fn generate_fix_prompt(
    view: &AcceptanceReportView,
    selected_ids: &[String],
) -> Result<String, String> {
    let selected: HashSet<&str> = selected_ids.iter().map(|s| s.as_str()).collect();
    let items: Vec<&ReportDetail> = view.details.iter()
        .filter(|d| d.status == "fail")
        .filter(|d| selected.is_empty() || selected.contains(d.id.as_str()))
        .collect();
    if items.is_empty() {
        return Err("没有选中的失败项；请先在报告里勾选要修复的检查项。".into());
    }
    let mut out = String::from("【本地验收失败明细 · 请修复以下问题】\n");
    out.push_str(&format!(
        "项目：{}｜验收时间：{}｜当前通过率：{}%（通过 {} / 失败 {} / 跳过 {}）\n",
        view.project, view.ran_at, view.pass_rate, view.passed, view.failed, view.skipped
    ));
    for (i, item) in items.iter().enumerate() {
        out.push_str(&format!("\n{}. {}（{}）\n", i + 1, item.label, item.id));
        out.push_str(&format!("   - 期望行为：{}\n", item.expected));
        out.push_str(&format!("   - 实际行为：{}\n", item.actual));
        if !item.command.trim().is_empty() {
            out.push_str(&format!("   - 复现命令：`{}`\n", item.command));
        }
        if let Some(code) = item.exit_code {
            out.push_str(&format!("   - 退出码：{}{}\n", code, if item.timed_out { "（超时）" } else { "" }));
        }
        if !item.artifacts.is_empty() {
            out.push_str(&format!("   - 相关产物：{}\n", item.artifacts.join("、")));
        }
        out.push_str(&format!("   - 本机日志入口：{}（{}）\n", view.logs_dir, item.id));
        if !item.hint.trim().is_empty() {
            out.push_str(&format!("   - 修复建议：{}\n", item.hint));
        }
        if !item.output.trim().is_empty() {
            out.push_str("   - 输出片段：\n```\n");
            out.push_str(&item.output);
            out.push_str("\n```\n");
        }
    }
    out.push_str("\n请只修改必要代码，不要删除测试或绕过检查；修复后我会重新运行本地验收。\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(id: &str, status: &str, output: &str) -> VerifyCheck {
        VerifyCheck {
            id: id.into(),
            label: format!("检查 {}", id),
            category: "test".into(),
            command: "npm test".into(),
            status: status.into(),
            exit_code: Some(if status == "pass" { 0 } else { 1 }),
            timed_out: false,
            duration_ms: 120,
            output: output.into(),
            hint: "修复断言".into(),
        }
    }

    fn view(checks: Vec<VerifyCheck>) -> AcceptanceReportView {
        let failed = checks.iter().filter(|c| c.status == "fail").count() as u32;
        let passed = checks.iter().filter(|c| c.status == "pass").count() as u32;
        let total = checks.len() as u32;
        let details = checks.iter().map(|c| detail_from_check(c, "2026-12-20 10:00:00")).collect();
        AcceptanceReportView {
            project: "/tmp/demo".into(),
            ran_at: "2026-12-20 10:00:00".into(),
            summary: "验收完成".into(),
            passed,
            failed,
            skipped: total - passed - failed,
            ok: failed == 0,
            pass_rate: if total == 0 { 0 } else { passed * 100 / total },
            details,
            logs_dir: ".forge/verify/".into(),
            local_only: true,
        }
    }

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-arx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detail_lists_expected_actual_and_artifacts() {
        let out = "expect(received).toBe(expected)\nExpected: 3\nReceived: 2\n  at src/cart.tsx:12:5";
        let d = detail_from_check(&check("test", "fail", out), "2026-12-20 10:00:00");
        assert_eq!(d.expected, "3");
        assert_eq!(d.actual, "2");
        assert!(d.expected_source.contains("Expected"));
        assert!(d.actual_source.contains("Received"));
        assert!(d.artifacts.iter().any(|p| p.contains("src/cart.tsx:12")));
        assert!(d.local_only);
    }

    #[test]
    fn prompt_selects_only_checked_failures_and_includes_logs_entry() {
        let v = view(vec![
            check("build", "fail", "error TS2322 at src/App.tsx:9"),
            check("test", "fail", "Expected: 3\nReceived: 2\n  at src/cart.tsx:12"),
            check("lint", "pass", "ok"),
        ]);
        let prompt = generate_fix_prompt(&v, &["test".into()]).unwrap();
        assert!(prompt.contains("检查 test"));
        assert!(!prompt.contains("检查 build"));
        assert!(prompt.contains("期望行为：3") && prompt.contains("实际行为：2"));
        assert!(prompt.contains("src/cart.tsx:12"));
        assert!(prompt.contains(".forge/verify/"));
        assert!(generate_fix_prompt(&v, &["none".into()]).is_err());
    }

    #[test]
    fn history_records_pass_runs_and_compares_pass_rate() {
        let dir = tmp();
        std::fs::write(dir.join("用户文件.txt"), "不能删").unwrap();
        let before = view(vec![check("test", "fail", "Expected: 3\nReceived: 2"), check("build", "pass", "ok")]);
        let id = record_history(&dir, &before).unwrap();
        let entries = list_history(&dir).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, id);
        assert_eq!(entries[0].pass_rate, 50);
        assert_eq!(read_history(&dir, &id).unwrap().details.len(), 2);

        let after = view(vec![check("test", "pass", "ok"), check("build", "pass", "ok")]);
        record_history(&dir, &after).unwrap();
        let list = list_history(&dir).unwrap();
        assert_eq!(list.len(), 2);
        let cmp = compare(&list[1], &after);
        assert_eq!(cmp.previous_rate, 50);
        assert_eq!(cmp.current_rate, 100);
        assert_eq!(cmp.delta, 50);
        assert!(cmp.fixed.iter().any(|x| x.contains("test")));
        assert!(cmp.headline.contains("提升 50 个百分点"));
        assert_eq!(std::fs::read_to_string(dir.join("用户文件.txt")).unwrap(), "不能删");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn history_rejects_path_traversal_id() {
        let dir = tmp();
        assert!(read_history(&dir, "../index").is_err());
        assert!(read_history(&dir, "a/b").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn build_view_prefers_verification_report_and_uses_structured_fallback() {
        let r = check("test", "fail", "Expected: 3\nReceived: 2");
        let vr = verification::VerificationReport {
            project: "/tmp/demo".into(),
            project_type: "node".into(),
            project_type_label: "Node".into(),
            checks: vec![r.clone()],
            passed: 0,
            failed: 1,
            skipped: 0,
            ok: false,
            duration_ms: 120,
            ran_at: "2026-12-20 10:00:00".into(),
            summary: "1 项失败".into(),
            timeout_secs: 180,
        };
        let view = build_view(Some(&vr), None).unwrap();
        assert_eq!(view.pass_rate, 0);
        assert_eq!(view.details.len(), 1);
        assert!(build_view(None, None).is_none());
        let item = AcceptanceItem {
            id: r.id.clone(),
            label: r.label.clone(),
            category: r.category.clone(),
            command: r.command.clone(),
            status: r.status.clone(),
            exit_code: r.exit_code,
            timed_out: false,
            duration_ms: r.duration_ms,
            stderr_tail: r.output.clone(),
            related_files: vec!["src/cart.tsx:12".into()],
            repair_hint: r.hint.clone(),
        };
        let ar = AcceptanceReport {
            project: "/tmp/demo".into(),
            project_type: "node".into(),
            items: vec![item],
            passed: 0,
            failed: 1,
            skipped: 0,
            ok: false,
            duration_ms: 120,
            ran_at: "2026-12-20 10:00:00".into(),
            summary: "1 项失败".into(),
            partial: false,
        };
        let fallback = build_view(None, Some(&ar)).unwrap();
        assert!(fallback.details[0].artifacts.iter().any(|p| p.contains("src/cart.tsx:12")));
    }
}
