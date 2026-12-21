//! 角色 / 动作质量报告的阻断项摘要与一键定位（全程本机）。
//!
//! 把 Forge 自己生成的角色质量（character_qa）与动作质量（animation_gate）
//! 结果归一成统一的「期望 / 实际 / 证据 / 修复建议」四栏，并支持：
//!   - 从报告直接打开产物、复制证据摘要；
//!   - 逐项标记已处理后重新验收；
//!   - 只读本机报告 / 结果 JSON，不修改用户模型、动作和报告文件。
//!
//! 所有路径都先做白名单校验：只接受 Forge 自己生成的文件名或
//! `quality-reports/` 目录里的 HTML，避免把用户输入变成任意文件读取 / 打开。

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;

const MAX_BLOCKERS: usize = 80;
const MAX_EVIDENCE: usize = 8;
const MAX_TEXT: usize = 600;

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

fn json_map(value: &serde_json::Value) -> Option<&serde_json::Map<String, serde_json::Value>> {
    value.as_object()
}

fn as_text(value: Option<&serde_json::Value>) -> String {
    match value {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn value_str<'a>(value: &'a serde_json::Value, key: &str) -> &'a str {
    value.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn severity_of(value: &serde_json::Value) -> String {
    let sev = value_str(value, "severity").to_ascii_lowercase();
    if sev == "error" || sev == "fail" || sev == "blocking" || sev == "critical" {
        "error".to_string()
    } else if sev == "warn" || sev == "warning" {
        "warn".to_string()
    } else {
        "info".to_string()
    }
}

/// 一条证据：路径 / 帧号 / 骨骼名，可单独打开或复制摘要。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BlockerEvidence {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub bone: String,
    #[serde(default)]
    pub frame: u32,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub openable: bool,
}

/// 一条阻断项：四栏 + 稳定 id + 本机处理状态。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BlockerItem {
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub expected: String,
    #[serde(default)]
    pub actual: String,
    #[serde(default)]
    pub fix: String,
    #[serde(default)]
    pub evidence: Vec<BlockerEvidence>,
    #[serde(default)]
    pub handled: bool,
}

/// 报告摘要：打开报告先看到阻断项数量、严重级别与是否可继续的结论。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BlockerSummary {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub report_path: String,
    #[serde(default)]
    pub source_path: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub passed: bool,
    #[serde(default)]
    pub can_continue: bool,
    #[serde(default)]
    pub blocking_count: usize,
    #[serde(default)]
    pub error_count: usize,
    #[serde(default)]
    pub warn_count: usize,
    #[serde(default)]
    pub handled_count: usize,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub blockers: Vec<BlockerItem>,
    #[serde(default)]
    pub local_only: bool,
}

/// 本机逐项处理状态；只写应用配置目录，不碰用户报告文件。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BlockerProgress {
    #[serde(default)]
    pub handled_ids: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

fn default_local_only() -> bool { true }

fn progress_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join("quality-blockers").join("progress.json"))
        .map_err(|e| format!("无法获取本机配置目录：{}；请重启 Forge 后重试。", e))
}

pub fn load_progress(app: &tauri::AppHandle) -> Result<BlockerProgress, String> {
    let path = progress_path(app)?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return Ok(BlockerProgress::default()),
    };
    Ok(serde_json::from_str(&text).unwrap_or_else(|_| BlockerProgress::default()))
}

fn save_progress(app: &tauri::AppHandle, progress: &BlockerProgress) -> Result<(), String> {
    use std::io::Write;
    let path = progress_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建本机阻断项状态目录失败：{}；请检查应用数据目录权限。", e))?;
    }
    let text = serde_json::to_string_pretty(progress)
        .map_err(|e| format!("整理本机阻断项状态失败：{}；请重试。", e))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let mut f = fs::OpenOptions::new().create(true).write(true).truncate(true).open(&tmp)
        .map_err(|e| format!("写入本机阻断项状态失败：{}；请检查应用数据目录权限。", e))?;
    f.write_all(text.as_bytes())
        .and_then(|_| f.flush())
        .map_err(|e| format!("写入本机阻断项状态失败：{}；请重试。", e))?;
    let _ = f.sync_data();
    fs::rename(&tmp, &path)
        .map_err(|e| format!("保存本机阻断项状态失败：{}；请重试。", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// 只接受 Forge 自己生成的可定位报告 / 结果文件；拒绝用户任意路径。
pub fn is_allowed_artifact(path: &str) -> bool {
    let raw = path.trim().replace('\\', "/");
    if raw.is_empty() || raw.contains("..") || raw.starts_with("file:") || raw.len() > 1024 {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    let name = raw.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    let in_report_dir = lower.contains("/quality-reports/");
    name == "quality-report.html"
        || (in_report_dir && name.ends_with(".html"))
        || name.starts_with("forge-角色质量报告-") && name.ends_with(".html")
        || name.ends_with("-result.json")
}

/// 校验并定位本机产物；只做只读打开，绝不删除 / 修改用户文件。
pub fn resolve_artifact(path: &str) -> Result<PathBuf, String> {
    let raw = path.trim();
    if raw.is_empty() {
        return Err("这条证据没有可打开的产物路径。请查看其它证据，或重新跑一次质量检查。".into());
    }
    if !is_allowed_artifact(raw) {
        return Err("这个路径不是 Forge 生成的质量报告 / 结果文件，已拒绝打开。请从报告里的证据胶囊进入。".into());
    }
    let p = PathBuf::from(raw);
    let meta = fs::metadata(&p).map_err(|e| {
        format!("找不到产物文件：{}。请确认文件还在原位置（{}）。", p.display(), e)
    })?;
    if !meta.is_file() {
        return Err("这个证据路径指向的不是文件，已拒绝打开。请重新检查报告。".into());
    }
    Ok(p)
}

fn evidence_from_sample(group: &str, sample: &serde_json::Value, report_path: &str) -> BlockerEvidence {
    let detail = as_text(sample.get("detail"));
    let channel = as_text(sample.get("channel"));
    let bone = as_text(sample.get("bone"));
    let frame = sample.get("frame").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let mut value = sample.get("distance").cloned();
    if value.is_none() { value = sample.get("deltaDeg").cloned(); }
    if value.is_none() { value = sample.get("jitter").cloned(); }
    let value = value.map(|v| as_text(Some(&v))).unwrap_or_default();
    let threshold = as_text(sample.get("threshold"));
    let label = if !bone.is_empty() && frame > 0 {
        format!("{} · 第 {} 帧", bone, frame)
    } else if !bone.is_empty() {
        bone.clone()
    } else if frame > 0 {
        format!("第 {} 帧", frame)
    } else {
        group.to_string()
    };
    let mut bits = Vec::new();
    if !channel.is_empty() { bits.push(format!("通道 {}", channel)); }
    if !value.is_empty() { bits.push(format!("实测 {}", value)); }
    if !threshold.is_empty() { bits.push(format!("阈值 {}", threshold)); }
    if !detail.is_empty() { bits.push(detail); }
    BlockerEvidence {
        path: report_path.to_string(),
        label: clip(&label, 120),
        bone: clip(&bone, 80),
        frame,
        channel: clip(&channel, 80),
        detail: clip(&bits.join(" · "), 240),
        openable: !report_path.trim().is_empty(),
    }
}

fn push_evidence(items: &mut Vec<BlockerEvidence>, ev: BlockerEvidence) {
    if items.len() >= MAX_EVIDENCE { return; }
    let key = format!("{}|{}|{}|{}", ev.path, ev.bone, ev.frame, ev.channel);
    if items.iter().any(|x| format!("{}|{}|{}|{}", x.path, x.bone, x.frame, x.channel) == key) {
        return;
    }
    items.push(ev);
}

fn check_summary(result: &serde_json::Value, key: &str) -> String {
    result.get("checks")
        .and_then(|c| c.get(key))
        .map(|c| as_text(c.get("summary")))
        .unwrap_or_default()
}

fn expected_from_issue(result: &serde_json::Value, issue: &serde_json::Value, code: &str) -> String {
    let key = value_str(issue, "key");
    let check = check_summary(result, key);
    let expected = match code {
        "FOOT_SLIP" => "足部贴地时水平位移不超过设定阈值（默认 0.035 m）".to_string(),
        "JOINT_ANGLE_JUMP" => "相邻帧关节角度突变不超过设定阈值（默认 65°）".to_string(),
        "CURVE_NOISE" => "曲线二阶差分抖动不超过设定阈值（默认 12.0）".to_string(),
        "ROOT_DRIFT" => "根骨骼 X/Z 位移逐帧跳变不超过阈值（默认 0.12 m）".to_string(),
        "BONE_MAPPING_MISSING" => "源骨骼可完整映射到标准人形骨架".to_string(),
        "FRAMES_TOO_FEW" | "FRAMES_TOO_MANY" => "动作帧数与时长落在允许范围内".to_string(),
        "NO_FOOT_BONES" => "动作包含可识别的足部骨骼（foot / ankle / toe）".to_string(),
        _ => {
            let title = value_str(issue, "title");
            if title.is_empty() { "该质量检查项应通过".to_string() }
            else { format!("「{}」检查应通过", title) }
        }
    };
    if check.is_empty() { expected } else { format!("{}；检查摘要：{}", expected, clip(&check, 200)) }
}

fn make_id(prefix: &str, issue: &serde_json::Value, index: usize) -> String {
    let code = value_str(issue, "code");
    let key = value_str(issue, "key");
    let raw = format!("{}|{}|{}|{}", prefix, code, key, index);
    let mut hash: u64 = 1469598103934665603;
    for b in raw.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{}-{:x}", prefix, hash)
}

/// 从一份质量结果 JSON 归一化出阻断项；支持 character_qa / animation_gate / mocap-health。
pub fn summary_from_result(
    mut value: serde_json::Value,
    handled: &HashSet<String>,
) -> Result<BlockerSummary, String> {
    let obj = json_map(&value).ok_or_else(|| "质量报告不是 JSON 对象，无法解析。请重新生成报告后重试。".to_string())?;
    let stage = value_str(&value, "stage");
    let kind = if stage.contains("character") || value.get("checks").and_then(|c| c.get("topology")).is_some() {
        "character"
    } else if stage.contains("mocap") || value.get("risk").is_some() {
        "mocap"
    } else {
        "animation"
    };
    let report_path = value_str(&value, "reportPath").to_string();
    let source_path = value.get("meta")
        .and_then(|m| {
            let s = as_text(m.get("source"));
            if s.is_empty() { Some(as_text(m.get("fileName"))) } else { Some(s) }
        })
        .unwrap_or_else(|| value_str(&value, "source").to_string());
    let passed = value.get("passed").and_then(|v| v.as_bool()).unwrap_or(false);
    let issues = value.get("issues").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mut blockers = Vec::new();
    let mut error_count = 0usize;
    let mut warn_count = 0usize;
    for (index, issue) in issues.iter().enumerate() {
        let sev = severity_of(issue);
        if sev == "error" { error_count += 1; }
        else if sev == "warn" { warn_count += 1; }
        let code = value_str(issue, "code");
        let title = value_str(issue, "title");
        let detail = value_str(issue, "detail");
        let fix = value_str(issue, "fix");
        let mut evidence = Vec::new();
        // 证据胶囊优先：报告路径 + 骨骼 / 帧号来自 samples。
        let key = value_str(issue, "key");
        if !key.is_empty() {
            if let Some(samples) = value.get("samples").and_then(|s| s.get(key)).and_then(|s| s.as_array()) {
                for sample in samples {
                    push_evidence(&mut evidence, evidence_from_sample(key, sample, &report_path));
                }
            }
        }
        // 动捕体检的 issue 自带 bone / frame。
        if let Some(frame) = issue.get("frame") {
            let sample = serde_json::json!({
                "bone": value_str(issue, "bone"),
                "frame": frame,
                "channel": value_str(issue, "channel"),
                "detail": detail,
                "threshold": value_str(issue, "threshold"),
            });
            push_evidence(&mut evidence, evidence_from_sample(key, &sample, &report_path));
        }
        if evidence.is_empty() && (!report_path.is_empty() || !source_path.is_empty()) {
            push_evidence(&mut evidence, BlockerEvidence {
                path: if report_path.is_empty() { source_path.clone() } else { report_path.clone() },
                label: clip(if title.is_empty() { "本地报告" } else { title }, 120),
                detail: clip(detail, 240),
                openable: true,
                ..Default::default()
            });
        }
        let id = make_id(kind, issue, index);
        blockers.push(BlockerItem {
            id: id.clone(),
            kind: kind.to_string(),
            code: code.to_string(),
            severity: sev,
            title: clip(if title.is_empty() { code } else { title }, 200),
            expected: clip(&expected_from_issue(&value, issue, code), MAX_TEXT),
            actual: clip(if detail.is_empty() { "检查未通过" } else { detail }, MAX_TEXT),
            fix: clip(if fix.is_empty() { "请先按证据定位问题，修复后重新检查；未通过前不要交付。" } else { fix }, MAX_TEXT),
            evidence,
            handled: handled.contains(&id),
        });
        if blockers.len() >= MAX_BLOCKERS { break; }
    }
    // 结果声明通过但问题列表非空时，以可见问题为准，避免「通过」掩盖阻断项。
    let blocking_count = blockers.iter().filter(|b| b.severity == "error").count();
    let can_continue = blocking_count == 0;
    let handled_count = blockers.iter().filter(|b| b.handled).count();
    let conclusion = if blocking_count == 0 {
        "没有阻断项，可以继续执行后续步骤。".to_string()
    } else {
        format!(
            "发现 {} 项阻断（其中 {} 项必须修复），当前不可继续；请按每行的期望 / 实际 / 证据 / 修复建议处理后重新验收。",
            blocking_count, error_count
        )
    };
    // 消掉未使用 variable 的编译告警，同时保留对原始 JSON 的只读语义。
    let _ = obj;
    let _ = warnings_count_hint(warn_count);
    Ok(BlockerSummary {
        kind: kind.to_string(),
        title: match kind {
            "character" => "角色质量报告 · 阻断项验收摘要".to_string(),
            "mocap" => "动捕体检报告 · 阻断项验收摘要".to_string(),
            _ => "动作质量门禁 · 阻断项验收摘要".to_string(),
        },
        report_path,
        source_path,
        created_at: value_str(&value, "createdAt").to_string(),
        passed: passed && can_continue,
        can_continue,
        blocking_count,
        error_count,
        warn_count,
        handled_count,
        conclusion,
        blockers,
        local_only: true,
    })
}

fn warnings_count_hint(n: usize) -> usize { n }

fn read_json_file(path: &Path) -> Result<serde_json::Value, String> {
    let meta = fs::metadata(path).map_err(|e| {
        format!("读取质量报告失败：{}。请确认报告文件还在原位置。", e)
    })?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return Err("质量报告不存在或超过 4MB，无法解析。请重新生成报告。".into());
    }
    let text = fs::read_to_string(path).map_err(|e| {
        format!("质量报告不是有效的 UTF-8 文本（{}）。请重新生成报告。", e)
    })?;
    serde_json::from_str(&text).map_err(|e| {
        format!("质量报告 JSON 无法解析（{}）。请重新生成报告后重试。", e)
    })
}

/// 读取本机结果 JSON：<outDir>/quality-reports/*.json、forge-角色质量-result.json 等。
fn resolve_report_json(path: &str) -> Result<PathBuf, String> {
    let raw = path.trim();
    if raw.is_empty() {
        return Err("还没有报告路径。请先在本机跑一次角色 / 动作质量检查，再从报告点「阻断项摘要」。".into());
    }
    if !is_allowed_artifact(raw) {
        return Err("这个路径不是 Forge 生成的质量报告，已拒绝读取。请从质量检查页的「打开报告」入口进入。".into());
    }
    let p = PathBuf::from(raw);
    if !p.is_file() {
        return Err(format!("找不到质量报告：{}。请确认文件还在原位置，或重新检查。", p.display()));
    }
    Ok(p)
}

pub fn report_summary(app: &tauri::AppHandle, path: &str) -> Result<BlockerSummary, String> {
    let p = resolve_report_json(path)?;
    let value = read_json_file(&p)?;
    let progress = load_progress(app)?;
    let handled: HashSet<String> = progress.handled_ids.into_iter().collect();
    let mut summary = summary_from_result(value, &handled)?;
    if summary.report_path.is_empty() {
        summary.report_path = p.to_string_lossy().to_string();
    }
    Ok(summary)
}

/// 从角色 / 动作工具页当前结果直接生成摘要（不要求先落盘）。
pub fn inline_summary(
    app: &tauri::AppHandle,
    result: serde_json::Value,
) -> Result<BlockerSummary, String> {
    let progress = load_progress(app)?;
    let handled: HashSet<String> = progress.handled_ids.into_iter().collect();
    summary_from_result(result, &handled)
}

/// 切换某条阻断项的「已处理」标记；只改本机状态文件，不碰原报告。
pub fn mark_handled(
    app: &tauri::AppHandle,
    id: &str,
    handled: bool,
) -> Result<BlockerSummary, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("没有选中阻断项。请先点一条阻断项的「已处理」按钮。".into());
    }
    let mut progress = load_progress(app)?;
    let mut set: HashSet<String> = std::mem::take(&mut progress.handled_ids).into_iter().collect();
    if handled { set.insert(id.to_string()); } else { set.remove(id); }
    progress.handled_ids = set.into_iter().collect();
    progress.updated_at = now_iso();
    progress.local_only = true;
    save_progress(app, &progress)?;
    // 返回轻量状态供界面即时更新；具体四栏仍来自当前报告。
    Ok(BlockerSummary {
        handled_count: progress.handled_ids.len(),
        local_only: true,
        ..Default::default()
    })
}

/// 复制用的证据摘要：人话 + 路径 + 帧号 / 骨骼，不含令牌等敏感信息。
pub fn clipboard_text(summary: &BlockerSummary, id: &str) -> Result<String, String> {
    let item = summary.blockers.iter().find(|b| b.id == id)
        .ok_or_else(|| "找不到这条阻断项，请刷新报告后重试。".to_string())?;
    let mut lines = vec![
        format!("【{} · {}】{}", summary.title, item.severity.to_ascii_uppercase(), item.title),
        format!("期望：{}", item.expected),
        format!("实际：{}", item.actual),
        format!("修复建议：{}", item.fix),
    ];
    for ev in &item.evidence {
        let mut parts = Vec::new();
        if !ev.bone.is_empty() { parts.push(format!("骨骼 {}", ev.bone)); }
        if ev.frame > 0 { parts.push(format!("第 {} 帧", ev.frame)); }
        if !ev.channel.is_empty() { parts.push(format!("通道 {}", ev.channel)); }
        if !ev.detail.is_empty() { parts.push(ev.detail.clone()); }
        if !ev.path.is_empty() { parts.push(format!("产物 {}", ev.path)); }
        lines.push(format!("证据：{}", parts.join(" · ")));
    }
    Ok(lines.join("\n"))
}

/// 生成定向重验提示词，只复制到剪贴板，不自动发送、不联网。
pub fn recheck_prompt(summary: &BlockerSummary, id: &str) -> Result<String, String> {
    let text = clipboard_text(summary, id)?;
    Ok(format!(
        "请根据下面的本机质量报告阻断项，修复对应问题后重新验收。全程只在本机处理，不要上传或删除用户文件。\n\n{}\n\n完成后请说明修改了什么、重新检查的结果，以及产物路径。",
        text
    ))
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_report() -> serde_json::Value {
        serde_json::json!({
            "stage": "animation-gate",
            "passed": false,
            "createdAt": "2026-12-20 10:00:00",
            "reportPath": "/Users/demo/out/quality-reports/run.html",
            "meta": {"fileName": "walk.bvh", "frames": 100},
            "checks": {
                "footSlip": {"status": "warn", "summary": "2 处异常"}
            },
            "issues": [
                {
                    "code": "FOOT_SLIP", "severity": "warn", "key": "footSlip",
                    "title": "检测到足部滑移", "detail": "脚在贴地时滑动 0.08 m",
                    "fix": "锁定接触帧水平位移"
                },
                {
                    "code": "BONE_MAPPING_MISSING", "severity": "error", "key": "boneMapping",
                    "title": "骨骼映射缺失", "detail": "缺少 LeftFoot", "fix": "补齐标准骨骼"
                },
                {
                    "code": "FRAMES_TOO_FEW", "severity": "error", "key": "frameRange",
                    "title": "帧数太少", "detail": "仅 2 帧", "fix": "重新导出完整动作"
                }
            ],
            "samples": {
                "footSlip": [{"bone": "LeftFoot", "frame": 12, "distance": 0.08, "threshold": 0.035}],
                "boneMapping": [{"bone": "LeftFoot", "detail": "缺少映射"}]
            }
        })
    }

    #[test]
    fn summary_has_count_severity_and_continue_conclusion() {
        let s = summary_from_result(sample_report(), &HashSet::new()).unwrap();
        assert_eq!(s.kind, "animation");
        assert_eq!(s.blockers.len(), 3);
        assert_eq!(s.blocking_count, 2);
        assert!(!s.can_continue);
        assert!(!s.passed);
        assert!(s.conclusion.contains("不可继续"));
        assert_eq!(s.handled_count, 0);
    }

    #[test]
    fn blockers_carry_expected_actual_evidence_and_fix() {
        let s = summary_from_result(sample_report(), &HashSet::new()).unwrap();
        let slip = s.blockers.iter().find(|b| b.code == "FOOT_SLIP").unwrap();
        assert!(slip.expected.contains("0.035"));
        assert!(slip.actual.contains("0.08"));
        assert!(slip.fix.contains("锁定"));
        let ev = &slip.evidence[0];
        assert_eq!(ev.bone, "LeftFoot");
        assert_eq!(ev.frame, 12);
        assert!(ev.detail.contains("0.08"));
        assert!(ev.path.contains("quality-reports"));
        let mapping = s.blockers.iter().find(|b| b.code == "BONE_MAPPING_MISSING").unwrap();
        assert_eq!(mapping.severity, "error");
        assert!(mapping.evidence.iter().any(|e| e.bone == "LeftFoot"));
    }

    #[test]
    fn handled_ids_are_stable_and_marked() {
        let s = summary_from_result(sample_report(), &HashSet::new()).unwrap();
        let ids: Vec<String> = s.blockers.iter().map(|b| b.id.clone()).collect();
        assert_eq!(ids.len(), 3);
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 3);
        let set: HashSet<String> = ids[..2].iter().cloned().collect();
        let marked = summary_from_result(sample_report(), &set).unwrap();
        assert_eq!(marked.handled_count, 2);
        assert!(marked.blockers[0].handled && marked.blockers[1].handled);
        assert!(!marked.blockers[2].handled);
    }

    #[test]
    fn clipboard_and_recheck_prompt_include_four_columns() {
        let s = summary_from_result(sample_report(), &HashSet::new()).unwrap();
        let text = clipboard_text(&s, &s.blockers[0].id).unwrap();
        assert!(text.contains("期望："));
        assert!(text.contains("实际："));
        assert!(text.contains("修复建议："));
        assert!(text.contains("LeftFoot"));
        assert!(text.contains("第 12 帧"));
        let prompt = recheck_prompt(&s, &s.blockers[0].id).unwrap();
        assert!(prompt.contains("重新验收"));
        assert!(prompt.contains("不要上传"));
    }

    #[test]
    fn artifact_allowlist_rejects_arbitrary_paths() {
        assert!(is_allowed_artifact("/Users/demo/out/quality-reports/run.html"));
        assert!(is_allowed_artifact("/Users/demo/out/quality-report.html"));
        assert!(is_allowed_artifact("/Users/demo/out/forge-角色质量-result.json"));
        assert!(!is_allowed_artifact("/etc/passwd"));
        assert!(!is_allowed_artifact("/tmp/../../secret.html"));
        assert!(!is_allowed_artifact("file:///Users/demo/notes.txt"));
        assert!(resolve_report_json("/etc/passwd").is_err());
    }

    #[test]
    fn character_report_normalizes_without_samples() {
        let value = serde_json::json!({
            "stage": "character-qa", "passed": false,
            "reportPath": "/tmp/forge-角色质量报告-hero.html",
            "meta": {"source": "/tmp/hero.fbx"},
            "checks": {"weights": {"status": "fail", "summary": "12 个未加权顶点"}},
            "issues": [{"code": "unweighted", "severity": "error", "title": "未加权顶点", "detail": "12 个顶点未加权", "fix": "自动权重"}]
        });
        let s = summary_from_result(value, &HashSet::new()).unwrap();
        assert_eq!(s.kind, "character");
        assert_eq!(s.blocking_count, 1);
        let b = &s.blockers[0];
        assert!(b.expected.contains("未加权顶点"));
        assert!(b.actual.contains("12"));
        assert_eq!(b.evidence[0].path, "/tmp/forge-角色质量报告-hero.html");
        assert_eq!(b.evidence[0].bone, "");
    }

    #[test]
    fn clean_report_can_continue() {
        let value = serde_json::json!({"stage": "animation-gate", "passed": true, "issues": []});
        let s = summary_from_result(value, &HashSet::new()).unwrap();
        assert_eq!(s.blocking_count, 0);
        assert!(s.can_continue);
        assert!(s.passed);
    }

    #[test]
    fn stale_evidence_paths_are_not_openable_when_missing() {
        let p = std::env::temp_dir().join(format!("forge-blocker-missing-{}", now_ms()));
        let path = p.join("quality-report.html");
        assert!(resolve_artifact(path.to_string_lossy().as_ref()).is_err());
    }
}
