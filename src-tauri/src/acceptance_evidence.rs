//! 本地验收失败证据包：把一句「N 项失败」展开成期望 / 实际 / 产物路径 / 时间戳。
//!
//! 全部只读本机项目目录与已经落盘的验收报告；不联网、不上传、不删除用户文件。
//! 历史只写 `.forge/verify/history/`（应用产物），最多保留 30 条，失败时追加一条。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::verification::{
    read_failure_snapshot, FailureEvidence, FailureItem, FailureSnapshot, VerificationReport,
    VerifyCheck,
};

const HISTORY_LIMIT: usize = 30;

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 一条可定位的失败证据。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceItem {
    pub id: String,
    pub label: String,
    pub category: String,
    pub command: String,
    pub expected: String,
    pub actual: String,
    pub message: String,
    pub hint: String,
    pub output: String,
    /// 相关产物路径（相对项目根或文件名，绝不回传绝对路径原文）。
    pub artifacts: Vec<String>,
    pub timestamp: String,
    pub local_only: bool,
    pub note: String,
}

/// 一次验收失败的完整证据包。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureEvidencePack {
    pub project: String,
    pub ran_at: String,
    pub summary: String,
    pub failed: u32,
    pub passed: u32,
    pub skipped: u32,
    pub items: Vec<EvidenceItem>,
    pub clipboard_text: String,
    pub local_only: bool,
    pub note: String,
}

/// 历史列表里的一条摘要（只含最新报告与失败项，不含完整日志）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureHistoryEntry {
    pub id: String,
    pub ran_at: String,
    pub summary: String,
    pub failed: u32,
    pub passed: u32,
    pub skipped: u32,
    pub ok: bool,
    pub failures: Vec<EvidenceItem>,
    pub path: String,
}

/// 与下一次验收结果对比后的分类。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureComparison {
    pub previous_id: String,
    pub current_id: String,
    pub fixed: Vec<String>,
    pub still_failed: Vec<String>,
    pub newly_failed: Vec<String>,
    pub headline: String,
}

fn history_dir(dir: &Path) -> PathBuf {
    dir.join(".forge").join("verify").join("history")
}

fn clip(value: &str, max: usize) -> String {
    let s = value.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", head)
    }
}

/// 只保留相对路径与文件名：绝对路径会被压成文件名，避免把用户目录原文塞进面板 / 提示词。
fn safe_artifact(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let normalized = t.replace('\\', "/");
    let candidate = normalized.trim_start_matches("./");
    let path = Path::new(candidate);
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let looks_absolute = candidate.starts_with('/')
        || candidate.starts_with("file:")
        || (candidate.len() > 1
            && candidate.as_bytes()[1] == b':'
            && candidate.as_bytes()[0].is_ascii_alphabetic())
        // 本机日志片段不能在提示词 / 面板里保留用户目录原文。
        || candidate.starts_with("Users/")
        || candidate.starts_with("home/")
        || candidate.starts_with("private/var/");
    let cleaned = if looks_absolute || candidate.contains("..") {
        // 绝对路径只保留文件名与行号（`secret.log:9`），不回传用户目录原文。
        let parts: Vec<&str> = filename.split(':').collect();
        let base = parts.first().copied().unwrap_or("");
        if parts.get(1).is_some_and(|p| p.chars().all(|c| c.is_ascii_digit())) {
            format!("{}:{}", base, parts[1])
        } else {
            base.to_string()
        }
    } else {
        // 相对路径保留目录与行号，但丢掉 `:列号` 后面的错误文本。
        let parts: Vec<&str> = candidate.split(':').collect();
        let mut kept = vec![parts.first().copied().unwrap_or("")];
        if parts.get(1).is_some_and(|p| p.chars().all(|c| c.is_ascii_digit())) {
            kept.push(parts[1]);
        }
        kept.join(":")
    };
    if cleaned.is_empty() || cleaned.len() > 240 {
        None
    } else {
        Some(cleaned)
    }
}

fn first_error_line(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .find(|l| {
            let low = l.to_lowercase();
            low.contains("error")
                || low.contains("fail")
                || low.contains("expected")
                || l.contains("错误")
                || l.contains("失败")
                || l.starts_with('✗')
        })
        .map(|l| clip(l, 240))
        .filter(|s| !s.is_empty())
}

/// 从 `Expected: 3` / `Received: 2` 这类行里取冒号后的值（证据模块独立兜底，不依赖聚类模块）。
fn extract_pair_value(output: &str, key: &str) -> Option<String> {
    let low = key.to_lowercase();
    output
        .lines()
        .find(|l| l.to_lowercase().contains(&low))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| clip(v, 240))
        .filter(|s| !s.is_empty())
}

/// 从检查项直接生成证据条目（没有快照文件时的兜底）。
fn evidence_from_check(check: &VerifyCheck, ran_at: &str) -> EvidenceItem {
    let evidence: FailureEvidence = crate::verification::failure_evidence(&FailureItem {
        id: check.id.clone(),
        label: check.label.clone(),
        category: check.category.clone(),
        command: check.command.clone(),
        message: check.hint.clone(),
        output: check.output.clone(),
        hint: check.hint.clone(),
        dom_snippet: String::new(),
        screenshot_path: String::new(),
        context: String::new(),
        task_context_id: String::new(),
        locations: Vec::new(),
        recent_changes: Vec::new(),
    });
    let mut artifacts: Vec<String> = Vec::new();
    for loc in &evidence.locations {
        let line = loc.line.map(|n| format!(":{}", n)).unwrap_or_default();
        if let Some(p) = safe_artifact(&format!("{}{}", loc.file, line)) {
            if !artifacts.contains(&p) {
                artifacts.push(p);
            }
        }
    }
    for change in &evidence.recent_changes {
        if let Some(p) = safe_artifact(change) {
            if !artifacts.contains(&p) {
                artifacts.push(p);
            }
        }
    }
    let actual = if evidence.actual.trim().is_empty() {
        first_error_line(&check.output)
            .or_else(|| {
                extract_pair_value(&check.output, "received")
                    .or_else(|| extract_pair_value(&check.output, "actual"))
            })
            .unwrap_or_else(|| clip(&check.hint, 240))
    } else {
        evidence.actual
    };
    EvidenceItem {
        id: check.id.clone(),
        label: check.label.clone(),
        category: check.category.clone(),
        command: check.command.clone(),
        expected: if evidence.expected.trim().is_empty() {
            "检查通过 / 命令返回 0".into()
        } else {
            evidence.expected
        },
        actual: clip(&actual, 300),
        message: clip(&check.hint, 240),
        hint: clip(&check.hint, 240),
        output: clip(&check.output, 1600),
        artifacts,
        timestamp: ran_at.to_string(),
        local_only: true,
        note: "本机验收证据，未发送到外网".into(),
    }
}

/// 生成可直接复制到剪贴板的本机修复上下文（不含令牌原文，不联网）。
pub fn clipboard_text(pack: &FailureEvidencePack) -> String {
    let mut out = String::from("【本地验收失败证据 · 仅本机，不发外网】\n");
    out.push_str(&format!(
        "项目：{}｜验收时间：{}｜结果：{}（通过 {} / 失败 {} / 跳过 {}）\n",
        pack.project, pack.ran_at, pack.summary, pack.passed, pack.failed, pack.skipped
    ));
    for (i, it) in pack.items.iter().enumerate() {
        out.push_str(&format!("\n{}. {}（{}）\n", i + 1, it.label, it.id));
        out.push_str(&format!("   - 期望：{}\n", it.expected));
        out.push_str(&format!("   - 实际：{}\n", it.actual));
        if !it.command.trim().is_empty() {
            out.push_str(&format!("   - 复现命令：`{}`\n", it.command));
        }
        if !it.artifacts.is_empty() {
            out.push_str(&format!("   - 相关产物：{}\n", it.artifacts.join("、")));
        }
        if !it.message.is_empty() {
            out.push_str(&format!("   - 失败原因：{}\n", it.message));
        }
        if !it.output.is_empty() {
            out.push_str("   - 输出片段：\n```\n");
            out.push_str(&it.output);
            out.push_str("\n```\n");
        }
    }
    out.push_str("\n请在本地修复后重跑验收；以上日志与路径均来自本机项目目录。\n");
    out
}

/// 从报告（可选叠加最近失败快照）生成证据包。
pub fn build_pack(
    report: &VerificationReport,
    snapshot: Option<&FailureSnapshot>,
) -> FailureEvidencePack {
    let ran_at = if report.ran_at.trim().is_empty() {
        now_iso()
    } else {
        report.ran_at.clone()
    };
    let mut items: Vec<EvidenceItem> = report
        .checks
        .iter()
        .filter(|c| c.status == "fail")
        .map(|c| evidence_from_check(c, &ran_at))
        .collect();
    if items.is_empty() {
        // 旧报告只有 issues / summary 时也能给出明细，不让面板空白。
        for (i, issue) in report.summary.split('：').skip(1).enumerate() {
            if issue.trim().is_empty() {
                continue;
            }
            items.push(EvidenceItem {
                id: format!("issue-{}", i + 1),
                label: "验收问题".into(),
                expected: "验收检查通过".into(),
                actual: clip(issue, 300),
                message: clip(issue, 240),
                timestamp: ran_at.clone(),
                local_only: true,
                note: "从本机验收摘要回填".into(),
                ..Default::default()
            });
        }
    }
    // 快照里的截图 / 脱敏 JS 错误作为附加证据，不把截图内容读进上下文。
    if let Some(snap) = snapshot {
        let shot = safe_artifact(&snap.screenshot_path);
        if let Some(shot) = shot {
            for it in &mut items {
                if !it.artifacts.iter().any(|p| p == &shot) {
                    it.artifacts.push(shot.clone());
                }
            }
        }
        for err in snap.recent_errors.iter().take(3) {
            let text = clip(&crate::diagnostics::redact(err), 240);
            if !text.is_empty() && items.iter().any(|it| !it.output.contains(&text)) {
                if let Some(first) = items.first_mut() {
                    if !first.output.contains(&text) {
                        first.output = format!("{}\n[本机 JS 错误] {}", first.output, text);
                    }
                }
            }
        }
    }
    let mut pack = FailureEvidencePack {
        project: String::new(),
        ran_at,
        summary: report.summary.clone(),
        failed: report.failed,
        passed: report.passed,
        skipped: report.skipped,
        items,
        clipboard_text: String::new(),
        local_only: true,
        note: "只从本机验收报告与失败快照读取，不上传、不删除用户文件".into(),
    };
    pack.project = report.project.clone();
    pack.clipboard_text = clipboard_text(&pack);
    pack
}

/// 最近一次验收的逐条失败明细（从报告 / 快照生成，不写项目文件）。
pub fn latest_failure_details(dir: &Path) -> Option<FailureDetailPack> {
    let text = std::fs::read_to_string(dir.join(".forge/verify/verification.json")).ok()?;
    let report: VerificationReport = serde_json::from_str(&text).ok()?;
    if report.ok || report.failed == 0 {
        return None;
    }
    Some(build_failure_details(&report, read_failure_snapshot(dir).as_ref()))
}

/// 一条验收失败明细：验收项、期望值、实际值、可定位的产物路径与日志入口。
/// 与 `EvidenceItem` 的区别：这里直接对齐当前验收报告，用于「逐条清单」渲染和一键跳转。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureDetail {
    pub id: String,
    pub label: String,
    pub category: String,
    pub command: String,
    /// 验收项名称（构建 / 测试 / lint / 页面脚本等）。
    pub item: String,
    pub expected: String,
    pub actual: String,
    /// 期望 / 实际值的来源（例如 `Expected: 3` / `Received: 2`）。
    pub expected_source: String,
    pub actual_source: String,
    /// 相对项目根或文件名的产物路径（绝不回传用户目录原文）。
    pub artifacts: Vec<String>,
    /// 一次性上下文 ID：「发给 Claude 修复」时只携带这一项明细。
    pub task_context_id: String,
    pub message: String,
    pub hint: String,
    pub output: String,
    /// 从摘要回填时的来源说明（正常检查项为空）。
    #[serde(default)]
    pub note: String,
    pub timestamp: String,
    pub local_only: bool,
}

/// 一次验收的逐条失败明细（替代单一聚合提示）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureDetailPack {
    pub project: String,
    pub ran_at: String,
    pub summary: String,
    pub failed: u32,
    pub items: Vec<FailureDetail>,
    /// 产物路径所在目录（相对项目根或文件名）；点「查看日志」时打开这里。
    pub logs_dir: String,
    pub local_only: bool,
    pub note: String,
}

/// 从一行输出里找到期望 / 实际字段的原始行，供明细说明「值从哪里来」。
fn source_line(output: &str, key: &str) -> String {
    let low = key.to_lowercase();
    output
        .lines()
        .map(str::trim)
        .find(|l| l.to_lowercase().contains(&low))
        .map(|l| clip(l, 120))
        .unwrap_or_default()
}

/// 按验收项生成逐条明细；读取报告与快照，不联网、不写项目文件。
pub fn build_failure_details(
    report: &VerificationReport,
    snapshot: Option<&FailureSnapshot>,
) -> FailureDetailPack {
    let ran_at = if report.ran_at.trim().is_empty() {
        now_iso()
    } else {
        report.ran_at.clone()
    };
    let checks: Vec<&VerifyCheck> = report.checks.iter().filter(|c| c.status == "fail").collect();
    let mut items: Vec<FailureDetail> = Vec::new();
    for (index, check) in checks.iter().enumerate() {
        let evidence = crate::verification::failure_evidence(&FailureItem {
            id: check.id.clone(),
            label: check.label.clone(),
            category: check.category.clone(),
            command: check.command.clone(),
            message: check.hint.clone(),
            output: check.output.clone(),
            hint: check.hint.clone(),
            dom_snippet: String::new(),
            screenshot_path: String::new(),
            context: String::new(),
            task_context_id: String::new(),
            locations: Vec::new(),
            recent_changes: Vec::new(),
        });
        let mut artifacts: Vec<String> = Vec::new();
        for loc in &evidence.locations {
            let line = loc.line.map(|n| format!(":{}", n)).unwrap_or_default();
            if let Some(p) = safe_artifact(&format!("{}{}", loc.file, line)) {
                if !artifacts.contains(&p) {
                    artifacts.push(p);
                }
            }
        }
        if let Some(snap) = snapshot {
            // 只取这一项自己的截图 / DOM 产物，不把整次验收的截图塞给每一项。
            let own = snap.items.iter().find(|i| i.id == check.id);
            if let Some(shot) = own
                .and_then(|i| safe_artifact(&i.screenshot_path))
                .or_else(|| {
                    if index == 0 {
                        safe_artifact(&snap.screenshot_path)
                    } else {
                        None
                    }
                })
            {
                if !artifacts.contains(&shot) {
                    artifacts.push(shot);
                }
            }
        }
        let actual = if evidence.actual.trim().is_empty() {
            first_error_line(&check.output).unwrap_or_else(|| clip(&check.hint, 240))
        } else {
            evidence.actual
        };
        let expected = if evidence.expected.trim().is_empty() {
            "命令返回 0 / 验收检查通过".to_string()
        } else {
            evidence.expected
        };
        let received = source_line(&check.output, "received");
        let actual_source = if received.is_empty() {
            source_line(&check.output, "actual")
        } else {
            received
        };
        items.push(FailureDetail {
            id: check.id.clone(),
            label: check.label.clone(),
            category: check.category.clone(),
            command: check.command.clone(),
            item: if check.label.trim().is_empty() {
                check.id.clone()
            } else {
                check.label.clone()
            },
            expected,
            actual,
            expected_source: source_line(&check.output, "expected"),
            actual_source,
            artifacts,
            task_context_id: snap_context_id(snapshot, &check.id),
            message: clip(&check.hint, 240),
            hint: clip(&check.hint, 240),
            output: clip(&check.output, 1600),
            note: String::new(),
            timestamp: ran_at.clone(),
            local_only: true,
        });
    }
    // 旧报告只有 summary 时也要给出可定位的明细，不让面板空白。
    if items.is_empty() {
        for (i, issue) in report.summary.split('：').skip(1).enumerate() {
            if issue.trim().is_empty() {
                continue;
            }
            items.push(FailureDetail {
                id: format!("issue-{}", i + 1),
                label: "验收问题".into(),
                category: "verify".into(),
                item: format!("验收问题 {}", i + 1),
                expected: "验收检查通过".into(),
                actual: clip(issue, 300),
                message: clip(issue, 240),
                timestamp: ran_at.clone(),
                local_only: true,
                note: "从本机验收摘要回填".into(),
                task_context_id: format!("issue-{}", i + 1),
                ..Default::default()
            });
        }
    }
    FailureDetailPack {
        project: report.project.clone(),
        ran_at,
        summary: report.summary.clone(),
        failed: report.failed,
        items,
        logs_dir: ".forge/verify/".into(),
        local_only: true,
        note: "只从本机验收报告与失败快照读取，不上传、不删除用户文件".into(),
    }
}

fn snap_context_id(snapshot: Option<&FailureSnapshot>, check_id: &str) -> String {
    snapshot
        .and_then(|s| s.items.iter().find(|i| i.id == check_id))
        .map(|i| i.task_context_id.clone())
        .unwrap_or_default()
}

/// 读取最近一次失败证据包（只读）。
pub fn latest_pack(dir: &Path) -> Option<FailureEvidencePack> {
    let text = std::fs::read_to_string(dir.join(".forge/verify/verification.json")).ok()?;
    let report: VerificationReport = serde_json::from_str(&text).ok()?;
    if report.ok || report.failed == 0 {
        return None;
    }
    Some(build_pack(
        &report,
        read_failure_snapshot(dir).as_ref(),
    ))
}

fn history_file(dir: &Path, id: &str) -> PathBuf {
    history_dir(dir).join(format!("{}.json", id))
}

fn report_id(report: &VerificationReport) -> String {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    let clean: String = report
        .ran_at
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("{}-{}", stamp, clip(&clean, 20).replace('-', ""))
}

/// 验收结束后保存一条历史（只在失败时写 `.forge/verify/history/`，最多 30 条）。
/// 返回是否写入了新记录；通过时不写、不删任何历史。
pub fn record_history(dir: &Path, report: &VerificationReport) -> Result<bool, String> {
    if report.ok || report.failed == 0 {
        return Ok(false);
    }
    let folder = history_dir(dir);
    std::fs::create_dir_all(&folder).map_err(|e| format!("创建验收历史目录失败: {}", e))?;
    let pack = build_pack(&report, read_failure_snapshot(dir).as_ref());
    let id = report_id(report);
    let path = history_file(dir, &id);
    let text = serde_json::to_string_pretty(&pack).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("保存验收失败历史失败: {}", e))?;

    let mut entries = list_history(dir)?;
    if !entries.iter().any(|e| e.id == id) {
        entries.insert(
            0,
            FailureHistoryEntry {
                id: id.clone(),
                ran_at: pack.ran_at.clone(),
                summary: pack.summary.clone(),
                failed: pack.failed,
                passed: pack.passed,
                skipped: pack.skipped,
                ok: false,
                failures: pack.items.clone(),
                path: path.to_string_lossy().to_string(),
            },
        );
    }
    entries.sort_by(|a, b| b.ran_at.cmp(&a.ran_at).then_with(|| b.id.cmp(&a.id)));
    let keep: Vec<String> = entries.iter().take(HISTORY_LIMIT).map(|e| e.id.clone()).collect();
    for entry in &entries {
        if !keep.contains(&entry.id) {
            // 只删自己写的 `.forge/verify/history/<id>.json`，绝不碰用户文件。
            let _ = std::fs::remove_file(history_file(dir, &entry.id));
        }
    }
    write_index(dir, &entries.iter().filter(|e| keep.contains(&e.id)).cloned().collect::<Vec<_>>())?;
    Ok(true)
}

fn write_index(dir: &Path, entries: &[FailureHistoryEntry]) -> Result<(), String> {
    let path = history_dir(dir).join("index.json");
    let text = serde_json::to_string_pretty(entries).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("保存验收历史索引失败: {}", e))
}

/// 读取按项目保存的失败历史（新到旧，最多 30 条）。
pub fn list_history(dir: &Path) -> Result<Vec<FailureHistoryEntry>, String> {
    let path = history_dir(dir).join("index.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return Ok(Vec::new()),
    };
    let entries: Vec<FailureHistoryEntry> = serde_json::from_str(&text)
        .map_err(|e| format!("验收历史索引格式异常: {}（可重新验收生成新索引）", e))?;
    let mut out = entries;
    out.sort_by(|a, b| b.ran_at.cmp(&a.ran_at).then_with(|| b.id.cmp(&a.id)));
    out.truncate(HISTORY_LIMIT);
    Ok(out)
}

/// 读取某一条历史证据包。
pub fn read_history_pack(dir: &Path, id: &str) -> Result<FailureEvidencePack, String> {
    let clean = id.trim();
    if clean.is_empty() || clean.contains('/') || clean.contains('\\') || clean.contains("..") {
        return Err("历史编号无效，请从列表里重新选择".to_string());
    }
    let path = history_file(dir, clean);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| "没有找到这条历史证据，可能已被清理；请重新运行验收".to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("读取历史证据失败: {}", e))
}

fn label(item: &EvidenceItem) -> String {
    if item.label.trim().is_empty() {
        item.id.clone()
    } else {
        item.label.clone()
    }
}

/// 将历史证据与当前验收结果对比：按检查 id 归类为已修复 / 仍失败 / 新增失败。
pub fn compare_history(
    previous: &FailureEvidencePack,
    current: &FailureEvidencePack,
) -> FailureComparison {
    let before: Vec<&EvidenceItem> = previous.items.iter().collect();
    let after: Vec<&EvidenceItem> = current.items.iter().collect();
    let fixed: Vec<String> = before
        .iter()
        .filter(|p| !after.iter().any(|c| c.id == p.id))
        .map(|p| label(p))
        .collect();
    let still: Vec<String> = before
        .iter()
        .filter(|p| after.iter().any(|c| c.id == p.id))
        .map(|p| label(p))
        .collect();
    let added: Vec<String> = after
        .iter()
        .filter(|c| !before.iter().any(|p| p.id == c.id))
        .map(|c| label(c))
        .collect();
    let headline = format!(
        "与 {} 的验收对比：已修复 {} 项，仍失败 {} 项，新增失败 {} 项（当前共 {} 项失败）",
        previous.ran_at,
        fixed.len(),
        still.len(),
        added.len(),
        current.failed
    );
    FailureComparison {
        previous_id: previous.ran_at.clone(),
        current_id: current.ran_at.clone(),
        fixed,
        still_failed: still,
        newly_failed: added,
        headline,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verification::VerifyCheck;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-ae-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn report(ok: bool, output: &str) -> VerificationReport {
        VerificationReport {
            project: "/tmp/demo".into(),
            project_type: "node".into(),
            project_type_label: "Node".into(),
            checks: vec![VerifyCheck {
                id: "test-cart".into(),
                label: "单元测试".into(),
                category: "test".into(),
                command: "npm test".into(),
                status: if ok { "pass" } else { "fail" }.into(),
                exit_code: Some(if ok { 0 } else { 1 }),
                timed_out: false,
                duration_ms: 120,
                output: output.into(),
                hint: "购物车合计断言失败".into(),
            }],
            passed: if ok { 1 } else { 0 },
            failed: if ok { 0 } else { 1 },
            skipped: 0,
            ok,
            duration_ms: 120,
            ran_at: "2026-12-20 10:00:00".into(),
            summary: "1 项失败".into(),
            timeout_secs: 180,
        }
    }

    #[test]
    fn evidence_pack_has_expected_actual_artifacts_timestamp_and_clipboard() {
        let out = "expect(received).toBe(expected)\nExpected: 3\nReceived: 2\n  at src/cart.tsx:12:5\nM src/cart.tsx";
        let pack = build_pack(&report(false, out), None);
        assert_eq!(pack.items.len(), 1);
        let item = &pack.items[0];
        assert_eq!(item.expected, "3");
        assert_eq!(item.actual, "2");
        assert!(item.timestamp.contains("2026-12-20"));
        assert!(item.artifacts.iter().any(|p| p.contains("src/cart.tsx:12")));
        assert!(pack.clipboard_text.contains("期望：3"));
        assert!(pack.clipboard_text.contains("实际：2"));
        assert!(pack.clipboard_text.contains("src/cart.tsx"));
        assert!(pack.clipboard_text.contains("仅本机"));
        assert!(pack.local_only);
    }

    #[test]
    fn absolute_paths_are_reduced_to_filename_and_output_is_clipped() {
        let raw = "/Users/ysanyu/私密目录/secret.log:9: error";
        assert_eq!(safe_artifact(raw).as_deref(), Some("secret.log:9"));
        assert_eq!(safe_artifact("src/a.ts:12:5").as_deref(), Some("src/a.ts:12"));
        let long = "x".repeat(5000);
        let clip = clip(&long, 1600);
        assert!(clip.ends_with('…') && clip.chars().count() <= 1600);
    }

    #[test]
    fn failure_details_list_each_item_with_expected_actual_artifacts_and_context() {
        let d = tmp();
        let mut base = report(false, "Expected: 3\nReceived: 2\n  at src/cart.tsx:12:5");
        base.project = d.to_string_lossy().to_string();
        base.checks.push(VerifyCheck {
            id: "build".into(),
            label: "构建".into(),
            category: "build".into(),
            command: "npm run build".into(),
            status: "fail".into(),
            exit_code: Some(1),
            timed_out: false,
            duration_ms: 50,
            output: "src/App.tsx:9: error TS2322".into(),
            hint: "类型错误".into(),
        });
        base.failed = 2;
        base.summary = "2 项失败".into();
        let pack = build_failure_details(&base, None);
        assert_eq!(pack.items.len(), 2, "多项失败必须逐条列出，不能只报聚合数");
        assert_eq!(pack.items[0].item, "单元测试");
        assert_eq!(pack.items[0].expected, "3");
        assert_eq!(pack.items[0].actual, "2");
        assert!(pack.items[0].expected_source.contains("Expected"));
        assert!(pack.items[0].actual_source.contains("Received"));
        assert!(pack.items[0].artifacts.iter().any(|p| p.contains("src/cart.tsx:12")));
        assert_eq!(pack.items[1].item, "构建");
        assert!(pack.items[1].artifacts.iter().any(|p| p.contains("src/App.tsx:9")));
        assert!(pack.logs_dir.contains(".forge/verify"));
        assert!(pack.local_only);

        // 从报告落盘再读一次，供前端命令走同一条路径（只读，不写用户文件）。
        std::fs::create_dir_all(d.join(".forge/verify")).unwrap();
        std::fs::write(
            d.join(".forge/verify/verification.json"),
            serde_json::to_string(&base).unwrap(),
        )
        .unwrap();
        let reloaded = latest_failure_details(&d).unwrap();
        assert_eq!(reloaded.items.len(), 2);
        assert_eq!(reloaded.items[0].expected, "3");
        assert_eq!(reloaded.items[0].actual, "2");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn failure_details_keep_one_item_and_redact_absolute_paths() {
        let d = tmp();
        let mut one = report(false, "Expected: 3\nReceived: 2\nsrc/cart.tsx:12\n/Users/ysanyu/私密目录/secret.log:9: error");
        one.project = d.to_string_lossy().to_string();
        let details = build_failure_details(&one, None);
        assert_eq!(details.items.len(), 1);
        assert_eq!(details.failed, 1);
        assert!(details.items[0].artifacts.iter().any(|p| p.contains("src/cart.tsx:12")));
        assert!(details.items[0].artifacts.iter().all(|p| !p.contains("私密目录") && !p.starts_with('/')));
        assert!(!details.items[0].expected.is_empty());
        assert!(!details.items[0].actual.is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn failure_details_attach_snapshot_screenshot_and_context_id() {
        let d = tmp();
        let mut one = report(false, "Expected: 3\nReceived: 2\nsrc/cart.tsx:12");
        one.project = d.to_string_lossy().to_string();
        let mut snap = crate::verification::FailureSnapshot::default();
        snap.items.push(crate::verification::FailureItem {
            id: "test-cart".into(),
            label: "单元测试".into(),
            screenshot_path: d.join(".forge/verify/failures/shot.png").to_string_lossy().to_string(),
            task_context_id: "ctx-cart-1".into(),
            ..Default::default()
        });
        let details = build_failure_details(&one, Some(&snap));
        assert_eq!(details.items[0].task_context_id, "ctx-cart-1");
        assert!(details.items[0].artifacts.iter().any(|p| p.contains("shot.png")));
        assert!(!details.items[0].artifacts.iter().any(|p| p.contains("私密")));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn history_records_and_compares_with_next_run() {
        let d = tmp();
        let first = report(false, "Expected: 3\nReceived: 2\nsrc/cart.tsx:12");
        assert!(record_history(&d, &first).unwrap());
        let history = list_history(&d).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].failures.len(), 1);
        let old = read_history_pack(&d, &history[0].id).unwrap();
        assert!(old.clipboard_text.contains("期望：3"));

        let mut second = report(false, "Expected: 1\nReceived: 0\nsrc/new.ts:3");
        second.ran_at = "2026-12-20 11:00:00".into();
        second.checks[0].id = "build-new".into();
        second.checks[0].label = "新构建失败".into();
        let now = build_pack(&second, None);
        let compare = compare_history(&old, &now);
        assert!(compare.fixed.iter().any(|x| x.contains("单元测试")));
        assert!(compare.newly_failed.iter().any(|x| x.contains("新构建失败")));
        assert!(compare.headline.contains("已修复 1 项"));
        assert!(compare.headline.contains("新增失败 1 项"));

        // 通过时只返回 None，不删历史
        assert!(!record_history(&d, &report(true, "ok")).unwrap());
        assert_eq!(list_history(&d).unwrap().len(), 1);
        assert!(read_history_pack(&d, "../escape").is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
