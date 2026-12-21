//! 阻断项验收工作台（全程本机，只读报告 / 证据，不删用户文件）。
//!
//! 把角色 / 动作 / 动捕质量报告升级成可行动的「期望 / 实际 / 证据」闭环：
//!   - 每条 finding 带稳定 `finding_id`、输入资产、检查规则与 `evidence_path`；
//!   - 单项复跑 `rerun_check`：用最新结果 JSON 重算该检查项，返回更新后的摘要；
//!   - 证据预览 `evidence_preview`：截图走 data URL，报告 / 日志给纯文本摘录；
//!   - 本地修复摘要 `fix_summary`：期望 / 实际 / 证据 / 修复动作，供复制与下一轮自升级迭代。
//!
//! 安全约束：只接受 Forge 自己生成的报告 / 结果文件与产物目录内的截图 / 日志；
//! 拒绝 `..`、`file:` 与任意路径；不联网、不上传、不修改用户文件。

use crate::blocker_review::{self, BlockerItem, BlockerSummary};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TEXT_FILE_BYTES: u64 = 8 * 1024 * 1024;
const PREVIEW_CHARS: usize = 1200;

fn clip_text(value: &str, max: usize) -> String {
    let v = value.trim();
    let n = v.chars().count();
    if n <= max {
        return v.to_string();
    }
    let mut out: String = v.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn blank_dash(value: &str) -> String {
    if value.trim().is_empty() {
        "—".to_string()
    } else {
        clip_text(value, 400)
    }
}

/// 稳定 finding id：优先使用报告归档的 `findingId`，旧摘要回落到 `id`。
pub fn finding_id(item: &BlockerItem) -> String {
    let fid = item.finding_id.trim();
    if fid.is_empty() {
        item.id.trim().to_string()
    } else {
        fid.to_string()
    }
}

/// 证据路径：优先 `evidencePath`，其次第一条证据，最后回落报告路径。
pub fn evidence_path(item: &BlockerItem, summary: &BlockerSummary) -> String {
    let p = item.evidence_path.trim();
    if !p.is_empty() {
        return p.to_string();
    }
    if let Some(ev) = item.evidence.first() {
        if !ev.path.trim().is_empty() {
            return ev.path.trim().to_string();
        }
    }
    summary.report_path.trim().to_string()
}

fn find_item<'a>(summary: &'a BlockerSummary, id: &str) -> Option<&'a BlockerItem> {
    let key = id.trim();
    if key.is_empty() {
        return None;
    }
    summary
        .blockers
        .iter()
        .find(|b| b.id == key || finding_id(b) == key)
}

fn file_ext_lower(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn collapse_ws(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 去掉 HTML 标签与脚本 / 样式内容，只保留可读文本摘录（证据日志预览用）。
fn strip_tags_and_scripts(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len().min(4096));
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let tail = &lower[i..];
            let end_tag = if tail.starts_with("<script") {
                Some("</script>")
            } else if tail.starts_with("<style") {
                Some("</style>")
            } else {
                None
            };
            if let Some(tag) = end_tag {
                if let Some(pos) = lower[i..].find(tag) {
                    i += pos + tag.len();
                    out.push(' ');
                    continue;
                }
            }
            if let Some(pos) = raw[i..].find('>') {
                i += pos + 1;
                out.push(' ');
                continue;
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// 证据预览结果：截图返回 data URL，报告 / 日志返回纯文本摘录。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EvidencePreview {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub data_url: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

fn default_local_only() -> bool {
    true
}

/// 只读证据预览：图片 → data URL 截图；HTML / 日志 / 文本 → 去标签后的文本摘录。
pub fn evidence_preview(path: &str) -> Result<EvidencePreview, String> {
    let raw = path.trim();
    if raw.is_empty() {
        return Err("这条证据没有可预览的本机路径。请从报告摘要里带路径的证据进入。".into());
    }
    if !blocker_review::is_allowed_evidence(raw) {
        return Err("这个路径不是 Forge 生成的报告 / 证据文件，已拒绝预览。请从质量报告里的证据入口进入。".into());
    }
    let p = Path::new(raw);
    let meta = fs::metadata(p).map_err(|e| {
        format!(
            "找不到证据文件：{}。请确认文件仍在原位置，或重新运行质量检查生成证据。",
            e
        )
    })?;
    if !meta.is_file() {
        return Err("证据路径指向的不是文件，已拒绝预览。请重新运行质量检查生成最新报告。".into());
    }
    let size = meta.len();
    let ext = file_ext_lower(raw);
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("质量证据")
        .to_string();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
        if size > MAX_IMAGE_BYTES {
            return Err("证据截图超过 2MB，无法在页内预览。请点「定位产物」用系统查看器打开。".into());
        }
        let bytes = fs::read(p).map_err(|e| {
            format!("读取证据截图失败：{}。请检查文件权限后重试。", e)
        })?;
        let mime = match ext.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            _ => "image/png",
        };
        return Ok(EvidencePreview {
            path: raw.to_string(),
            kind: "screenshot".to_string(),
            title: format!("证据截图 · {}", clip_text(&name, 80)),
            preview: String::new(),
            data_url: format!("data:{};base64,{}", mime, STANDARD.encode(&bytes)),
            size_bytes: size,
            truncated: false,
            local_only: true,
        });
    }
    if size > MAX_TEXT_FILE_BYTES {
        return Err("证据文件超过 8MB，无法在页内预览日志。请点「定位产物」用系统查看器打开。".into());
    }
    let text = fs::read_to_string(p).map_err(|e| {
        format!("证据不是有效的 UTF-8 文本（{}）。请用系统查看器打开。", e)
    })?;
    let is_html = ext == "html" || ext == "htm";
    let plain = if is_html {
        strip_tags_and_scripts(&text)
    } else {
        text
    };
    let normalized = collapse_ws(&plain);
    let chars: Vec<char> = normalized.chars().collect();
    let truncated = chars.len() > PREVIEW_CHARS;
    let preview: String = chars.into_iter().take(PREVIEW_CHARS).collect();
    if preview.trim().is_empty() {
        return Err("证据文件内容为空，没有可预览的日志。请重新运行质量检查生成新报告。".into());
    }
    Ok(EvidencePreview {
        path: raw.to_string(),
        kind: if is_html { "report".to_string() } else { "log".to_string() },
        title: format!(
            "{} · {}",
            if is_html { "证据报告日志" } else { "证据日志" },
            clip_text(&name, 80)
        ),
        preview,
        data_url: String::new(),
        size_bytes: size,
        truncated,
        local_only: true,
    })
}

/// 单项复跑结果：状态 + 自动更新后的完整摘要。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RerunCheckOutcome {
    /// 复跑目标（或更新后的对应条目）的 findingId。
    #[serde(default)]
    pub finding_id: String,
    #[serde(default)]
    pub check_key: String,
    #[serde(default)]
    pub check_label: String,
    #[serde(default)]
    pub title: String,
    /// passed = 单项复跑通过；failed = 复跑已执行但该项仍未通过。
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub resolved: bool,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub ran_at: String,
    #[serde(default)]
    pub summary: BlockerSummary,
    /// 本次复跑使用的完整最新结果 JSON：前端下一次复跑继续使用它，
    /// 避免回放旧结果导致已通过的检查项重新出现。
    #[serde(default)]
    pub fresh_result: Option<serde_json::Value>,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

fn sibling_result_json(summary: &BlockerSummary) -> Option<String> {
    let report = summary.report_path.trim();
    if !report.is_empty() {
        let lower = report.to_ascii_lowercase();
        if lower.ends_with(".json") {
            return Some(report.to_string());
        }
        if lower.ends_with(".html") {
            if let Some(parent) = Path::new(report).parent() {
                let candidate = parent.join("forge-角色质量-result.json");
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().to_string());
                }
            }
        }
    }
    let source = summary.source_path.trim();
    if source.to_ascii_lowercase().ends_with("-result.json") {
        return Some(source.to_string());
    }
    None
}

/// 确定复跑要用的最新结果 JSON：显式传入 > 显式路径 > 摘要结果路径 / 同目录结果。
pub fn resolve_fresh_result(
    summary: &BlockerSummary,
    explicit: Option<&serde_json::Value>,
    path: Option<&str>,
) -> Result<serde_json::Value, String> {
    if let Some(value) = explicit {
        if !value.is_object() {
            return Err("复跑时收到的结果不是 JSON 对象，无法复跑单项检查。请重新运行质量检查后再试。".into());
        }
        return Ok(value.clone());
    }
    if let Some(p) = path.map(str::trim).filter(|p| !p.is_empty()) {
        return blocker_review::load_result_json(p);
    }
    if let Some(candidate) = sibling_result_json(summary) {
        return blocker_review::load_result_json(&candidate);
    }
    Err("当前摘要只有 HTML 报告，没有可复跑的结果 JSON。请先重新运行角色 / 动作质量检查生成最新结果，再复跑单项检查。".into())
}

fn same_finding(target: &BlockerItem, fresh: &BlockerItem) -> bool {
    let code = target.code.trim();
    let key = target.check_key.trim();
    if !code.is_empty() {
        return fresh.code == code
            && (key.is_empty() || fresh.check_key.is_empty() || fresh.check_key == key);
    }
    !key.is_empty() && fresh.check_key == key
}

/// 纯逻辑核心：给定最新结果 JSON 重算单项检查并返回更新后的摘要（便于单测）。
pub fn rerun_check_with_result(
    summary: &BlockerSummary,
    id: &str,
    fresh: &serde_json::Value,
    handled: &HashSet<String>,
    ran_at: &str,
) -> Result<RerunCheckOutcome, String> {
    let target = find_item(summary, id)
        .cloned()
        .ok_or_else(|| "找不到这条阻断项。请先刷新报告摘要后再复跑单项检查。".to_string())?;
    if !fresh.is_object() {
        return Err("复跑结果不是 JSON 对象，无法判断单项检查结果。请重新运行质量检查后再试。".into());
    }
    let fresh_summary = blocker_review::summary_from_result(fresh.clone(), handled)?;
    let matched = fresh_summary
        .blockers
        .iter()
        .find(|b| same_finding(&target, b))
        .cloned();
    let check_key = target.check_key.trim().to_string();
    let check_label = if check_key.is_empty() {
        "检查项".to_string()
    } else {
        blocker_review::check_label_of(&check_key)
    };
    let (status, resolved, message, outcome_finding_id) = if let Some(m) = matched {
        let fid = finding_id(&m);
        let actual = if m.actual.trim().is_empty() {
            m.code.clone()
        } else {
            clip_text(&m.actual, 160)
        };
        (
            "failed".to_string(),
            false,
            format!("单项复跑未通过：「{}」仍然存在（{}）。已用最新结果更新摘要与证据。", m.title, actual),
            fid,
        )
    } else {
        let check_status = fresh
            .get("checks")
            .and_then(|c| c.get(&check_key))
            .and_then(|c| c.get("status"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(check_status.as_str(), "fail" | "error" | "warn" | "warning") {
            (
                "failed".to_string(),
                false,
                format!(
                    "单项复跑未通过：检查项「{}」状态仍为 {}，请按报告继续修复；摘要已更新。",
                    check_label, check_status
                ),
                finding_id(&target),
            )
        } else {
            (
                "passed".to_string(),
                true,
                format!(
                    "单项复跑通过：「{}」已不再出现在最新结果中；摘要已自动更新。",
                    target.title
                ),
                finding_id(&target),
            )
        }
    };
    Ok(RerunCheckOutcome {
        finding_id: outcome_finding_id,
        check_key,
        check_label,
        title: target.title.clone(),
        status,
        resolved,
        message,
        ran_at: ran_at.to_string(),
        summary: fresh_summary,
        fresh_result: Some(fresh.clone()),
        local_only: true,
    })
}

/// 复跑单项检查：只读最新结果 JSON，重算目标检查项，返回自动更新后的摘要。
pub fn rerun_check(
    app: &tauri::AppHandle,
    summary: &BlockerSummary,
    id: &str,
    explicit: Option<&serde_json::Value>,
    path: Option<&str>,
) -> Result<RerunCheckOutcome, String> {
    let fresh = resolve_fresh_result(summary, explicit, path)?;
    let progress = blocker_review::load_progress(app)?;
    let handled: HashSet<String> = progress.handled_ids.into_iter().collect();
    let ran_at = chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    rerun_check_with_result(summary, id, &fresh, &handled, &ran_at)
}

/// 生成可复制的本地修复摘要：期望 / 实际 / 证据 / 修复动作（可单条或全部），
/// 供任务中心与下一轮自升级迭代直接引用；只返回文本，不联网、不上传。
pub fn fix_summary(summary: &BlockerSummary, id: Option<&str>) -> Result<String, String> {
    let selected: Vec<&BlockerItem> = match id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(key) => {
            let item = find_item(summary, key).ok_or_else(|| {
                "找不到这条阻断项，请刷新报告摘要后再生成修复摘要。".to_string()
            })?;
            vec![item]
        }
        None => summary.blockers.iter().collect(),
    };
    let mut lines = vec![
        "【阻断项验收工作台 · 本地修复摘要】".to_string(),
        format!("报告：{}", summary.title),
        format!(
            "输入资产：{}",
            if summary.input_asset.trim().is_empty() {
                "未记录"
            } else {
                summary.input_asset.trim()
            }
        ),
        format!(
            "报告路径：{}",
            if summary.report_path.trim().is_empty() {
                "未记录"
            } else {
                summary.report_path.trim()
            }
        ),
        format!(
            "分组：阻断 {} · 警告 {} · 通过 {}",
            summary.group_counts.blocking, summary.group_counts.warning, summary.group_counts.passed
        ),
        format!("结论：{}", summary.conclusion),
        String::new(),
    ];
    if selected.is_empty() {
        lines.push(
            "没有需要修复的阻断项；通过检查已列入报告首页「通过」分组。可重新运行质量检查确认。"
                .to_string(),
        );
        lines.push(String::new());
        lines.push("全程只在本机处理，不要上传或删除用户文件。".to_string());
        return Ok(lines.join("\n"));
    }
    for (idx, item) in selected.iter().enumerate() {
        let severity = match item.severity.as_str() {
            "error" => "必须修复",
            "warn" => "建议修复",
            _ => "提醒",
        };
        lines.push(format!("{}. [{}] {}", idx + 1, severity, item.title));
        lines.push(format!(
            "   findingId：{} · 检查规则：{}",
            finding_id(item),
            if item.check_rule.trim().is_empty() {
                blank_dash(&item.expected)
            } else {
                blank_dash(&item.check_rule)
            }
        ));
        lines.push(format!(
            "   输入资产：{}",
            if item.input_asset.trim().is_empty() {
                "未记录".to_string()
            } else {
                item.input_asset.clone()
            }
        ));
        lines.push(format!("   期望：{}", blank_dash(&item.expected)));
        lines.push(format!("   实际：{}", blank_dash(&item.actual)));
        lines.push("   证据：".to_string());
        if item.evidence.is_empty() {
            lines.push(format!("     - {}", blank_dash(&evidence_path(item, summary))));
        } else {
            for ev in &item.evidence {
                let mut bits = Vec::new();
                if !ev.label.is_empty() {
                    bits.push(ev.label.clone());
                }
                if !ev.bone.is_empty() {
                    bits.push(format!("骨骼 {}", ev.bone));
                }
                if ev.frame > 0 {
                    bits.push(format!("第 {} 帧", ev.frame));
                }
                if !ev.channel.is_empty() {
                    bits.push(format!("通道 {}", ev.channel));
                }
                if !ev.detail.is_empty() {
                    bits.push(ev.detail.clone());
                }
                if !ev.path.is_empty() {
                    bits.push(format!("产物 {}", ev.path));
                }
                lines.push(format!(
                    "     - {}",
                    if bits.is_empty() { "报告未附单独证据".to_string() } else { bits.join(" · ") }
                ));
            }
        }
        lines.push(format!("   修复动作：{}", blank_dash(&item.fix)));
        lines.push(format!(
            "   验收状态：{}",
            if item.handled {
                "已标记处理（待复跑确认）"
            } else {
                "未处理"
            }
        ));
        lines.push(String::new());
    }
    lines.push(
        "请按上述修复动作在本机处理后，回到阻断项验收工作台复跑单项检查并更新摘要；下一轮自升级迭代可直接引用本摘要。全程只在本机处理，不要上传或删除用户文件。"
            .to_string(),
    );
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_summary() -> BlockerSummary {
        let result = json!({
            "stage": "animation-gate",
            "passed": false,
            "createdAt": "2026-12-21 10:00:00",
            "reportPath": "/Users/demo/quality-reports/walk.html",
            "meta": { "fileName": "walk.bvh", "frames": 120 },
            "checks": {
                "footSlip": { "status": "fail", "summary": "2 处滑移超过 0.035 m" },
                "jointAngle": { "status": "pass", "summary": "未发现异常" },
                "curveNoise": { "status": "pass", "summary": "曲线平滑" }
            },
            "issues": [
                {
                    "code": "FOOT_SLIP", "severity": "error", "key": "footSlip",
                    "title": "检测到足部滑移", "detail": "左脚滑移 0.12 m", "fix": "锁定接触帧水平位移"
                },
                {
                    "code": "JOINT_JUMP", "severity": "warn", "key": "jointAngle",
                    "title": "关节角度突变", "detail": "第 77 帧变化 82°", "fix": "删除坏帧"
                }
            ],
            "samples": {
                "footSlip": [{ "bone": "LeftFoot", "frame": 42, "distance": 0.12, "threshold": 0.035 }]
            }
        });
        blocker_review::summary_from_result(result, &HashSet::new()).unwrap()
    }

    #[test]
    fn summary_exposes_finding_id_asset_rule_evidence_and_groups() {
        let s = sample_summary();
        assert_eq!(s.input_asset, "walk.bvh");
        assert_eq!(s.group_counts.blocking, 1);
        assert_eq!(s.group_counts.warning, 1);
        assert_eq!(s.group_counts.passed, 2, "两个 pass 检查项应进入通过分组");
        assert!(s.passed_checks.iter().any(|p| p.key == "jointAngle" && p.label == "关节角度"));
        let item = &s.blockers[0];
        assert_eq!(finding_id(item), item.id);
        assert_eq!(evidence_path(item, &s), "/Users/demo/quality-reports/walk.html");
        assert_eq!(item.input_asset, "walk.bvh");
        assert!(item.check_rule.contains("0.035"), "检查规则应带阈值: {}", item.check_rule);
        assert!(!item.check_rule.contains("检查摘要"), "检查规则应是基线规则，不含当前摘要");
        assert_eq!(item.evidence_kind, "log", "带骨骼 / 帧号的证据应按日志类型展示");
        assert_eq!(item.evidence_path, "/Users/demo/quality-reports/walk.html");
        let warn = &s.blockers[1];
        assert_eq!(warn.severity, "warn");
        assert!(!warn.evidence_path.is_empty());
    }

    #[test]
    fn rerun_check_success_updates_summary_and_marks_resolved() {
        let s = sample_summary();
        let id = s.blockers[0].id.clone();
        let fresh = json!({
            "stage": "animation-gate",
            "passed": false,
            "reportPath": "/Users/demo/quality-reports/walk.html",
            "meta": { "fileName": "walk.bvh" },
            "checks": {
                "footSlip": { "status": "pass", "summary": "未发现异常" },
                "jointAngle": { "status": "pass", "summary": "未发现异常" },
                "curveNoise": { "status": "pass", "summary": "曲线平滑" }
            },
            "issues": [
                {
                    "code": "JOINT_JUMP", "severity": "warn", "key": "jointAngle",
                    "title": "关节角度突变", "detail": "第 77 帧变化 82°", "fix": "删除坏帧"
                }
            ]
        });
        let outcome = rerun_check_with_result(&s, &id, &fresh, &HashSet::new(), "2026-12-21 10:05:00").unwrap();
        assert_eq!(outcome.status, "passed");
        assert!(outcome.resolved);
        assert!(outcome.message.contains("复跑通过"));
        assert_eq!(outcome.finding_id, id);
        assert_eq!(outcome.summary.blockers.len(), 1);
        assert_eq!(outcome.summary.group_counts.blocking, 0);
        assert_eq!(outcome.summary.group_counts.warning, 1);
        assert_eq!(outcome.summary.group_counts.passed, 3);
        assert!(outcome.summary.group_counts.passed >= 3);
        assert!(outcome.summary.passed_checks.iter().any(|p| p.key == "footSlip"));
    }

    #[test]
    fn rerun_check_failure_keeps_finding_and_updates_evidence() {
        let s = sample_summary();
        let id = s.blockers[0].id.clone();
        let fresh = json!({
            "stage": "animation-gate",
            "passed": false,
            "reportPath": "/Users/demo/quality-reports/walk.html",
            "meta": { "fileName": "walk.bvh" },
            "checks": {
                "footSlip": { "status": "fail", "summary": "仍为 2 处滑移" }
            },
            "issues": [
                {
                    "code": "FOOT_SLIP", "severity": "error", "key": "footSlip",
                    "title": "检测到足部滑移", "detail": "左脚仍滑移 0.09 m", "fix": "锁定接触帧水平位移"
                }
            ],
            "samples": {
                "footSlip": [{ "bone": "LeftFoot", "frame": 43, "distance": 0.09, "threshold": 0.035 }]
            }
        });
        let outcome = rerun_check_with_result(&s, &id, &fresh, &HashSet::new(), "2026-12-21 10:06:00").unwrap();
        assert_eq!(outcome.status, "failed");
        assert!(!outcome.resolved);
        assert!(outcome.message.contains("单项复跑未通过"));
        assert_eq!(outcome.summary.blockers.len(), 1);
        assert_eq!(outcome.summary.blockers[0].code, "FOOT_SLIP");
        assert!(outcome.summary.blockers[0].actual.contains("0.09"));
        assert_eq!(outcome.summary.group_counts.blocking, 1);
        assert_eq!(outcome.summary.group_counts.warning, 0);
    }

    #[test]
    fn rerun_check_returns_fresh_result_for_chained_reruns() {
        let s = sample_summary();
        let foot = s.blockers[0].id.clone();
        let fresh = json!({
            "stage": "animation-gate",
            "passed": false,
            "reportPath": "/Users/demo/quality-reports/walk.html",
            "meta": { "fileName": "walk.bvh" },
            "checks": {
                "footSlip": { "status": "pass", "summary": "未发现异常" },
                "jointAngle": { "status": "warn", "summary": "仍有 1 处突变" }
            },
            "issues": [
                {
                    "code": "JOINT_JUMP", "severity": "warn", "key": "jointAngle",
                    "title": "关节角度突变", "detail": "第 77 帧变化 82°", "fix": "删除坏帧"
                }
            ]
        });
        let first = rerun_check_with_result(&s, &foot, &fresh, &HashSet::new(), "2026-12-21 10:20:00").unwrap();
        assert_eq!(first.status, "passed");
        let carried = first.fresh_result.clone().expect("复跑结果应带回最新结果 JSON");
        assert_eq!(carried["checks"]["footSlip"]["status"], "pass");
        assert_eq!(carried["issues"].as_array().map(|a| a.len()), Some(1));
        // 用带回的最新结果继续复跑第二项：已通过项不会被旧结果重新带回来。
        let joint_id = first.summary.blockers[0].id.clone();
        let second = rerun_check_with_result(&first.summary, &joint_id, &carried, &HashSet::new(), "2026-12-21 10:21:00").unwrap();
        assert_eq!(second.status, "failed");
        assert_eq!(second.summary.blockers.len(), 1);
        assert_eq!(second.summary.blockers[0].code, "JOINT_JUMP");
        assert!(second.summary.blockers.iter().all(|b| b.code != "FOOT_SLIP"));
        assert_eq!(second.fresh_result.as_ref().and_then(|v| v.get("issues")).and_then(|v| v.as_array()).map(|a| a.len()), Some(1));
    }

    #[test]
    fn rerun_check_rejects_missing_target_or_bad_result() {
        let s = sample_summary();
        let err = rerun_check_with_result(&s, "missing-id", &json!({}), &HashSet::new(), "t").unwrap_err();
        assert!(err.contains("找不到这条阻断项"));
        let id = s.blockers[0].id.clone();
        let err = rerun_check_with_result(&s, &id, &json!([1, 2]), &HashSet::new(), "t").unwrap_err();
        assert!(err.contains("不是 JSON 对象"));
        let html_only = BlockerSummary {
            report_path: "/tmp/forge-角色质量报告-hero.html".into(),
            ..Default::default()
        };
        let err = resolve_fresh_result(&html_only, None, None).unwrap_err();
        assert!(err.contains("重新运行"), "缺少结果 JSON 时应给出人话下一步: {}", err);
        let err = resolve_fresh_result(&html_only, Some(&json!([1])), None).unwrap_err();
        assert!(err.contains("不是 JSON 对象"));
    }

    #[test]
    fn evidence_preview_reads_screenshot_and_log_and_rejects_arbitrary_paths() {
        let dir = std::env::temp_dir().join(format!("forge-quality-evidence-{}", uuid::Uuid::new_v4()));
        let reports = dir.join("quality-reports");
        fs::create_dir_all(&reports).unwrap();
        let png = reports.join("blocker-1.png");
        let png_bytes = [137u8, 80, 78, 71, 13, 10, 26, 10];
        fs::write(&png, png_bytes).unwrap();
        let shot = evidence_preview(png.to_str().unwrap()).unwrap();
        assert_eq!(shot.kind, "screenshot");
        assert!(shot.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(shot.size_bytes, png_bytes.len() as u64);

        let log = reports.join("blocker-1.log");
        fs::write(&log, "LeftFoot frame 42 slip 0.12m tail").unwrap();
        let text = evidence_preview(log.to_str().unwrap()).unwrap();
        assert_eq!(text.kind, "log");
        assert!(text.preview.contains("LeftFoot frame 42"));
        assert!(text.preview.contains("0.12m"));

        let html = reports.join("walk.html");
        fs::write(&html, "<html><body><h1>质量报告</h1><p>检测到足部滑移 0.12 m</p><script>x()</script></body></html>").unwrap();
        let rep = evidence_preview(html.to_str().unwrap()).unwrap();
        assert_eq!(rep.kind, "report");
        assert!(rep.preview.contains("检测到足部滑移"));
        assert!(!rep.preview.contains("<h1>") && !rep.preview.contains("x()"));

        assert!(evidence_preview("/etc/passwd").is_err(), "任意路径必须拒绝预览");
        assert!(evidence_preview(reports.join("missing.png").to_str().unwrap()).unwrap_err().contains("找不到证据文件"));
        assert!(evidence_preview("").unwrap_err().contains("没有可预览"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fix_summary_contains_expected_actual_evidence_and_fix_action() {
        let s = sample_summary();
        let all = fix_summary(&s, None).unwrap();
        for token in [
            "本地修复摘要",
            "输入资产：walk.bvh",
            "分组：阻断 1 · 警告 1 · 通过 2",
            "期望：",
            "实际：",
            "证据：",
            "修复动作：",
            "检查规则：",
            "LeftFoot",
            "第 42 帧",
            "不要上传或删除用户文件",
        ] {
            assert!(all.contains(token), "修复摘要缺少 `{}`: {}", token, all);
        }
        let single = fix_summary(&s, Some(&s.blockers[1].id)).unwrap();
        assert!(single.contains("关节角度突变"));
        assert!(!single.contains("检测到足部滑移"), "指定条目时只输出该阻断项");
        assert!(fix_summary(&s, Some("missing")).is_err());
    }
}
