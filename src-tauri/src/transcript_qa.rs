//! 短视频 / UP 主转写导出质检（v2.33.64）。
//!
//! 目标：在章节 / 字幕 / 金句导出前，对本地 `transcript.json` 做一次结构化体检，
//! 把「时间戳缺失、说话人异常、重复片段、空文本」变成可读的问题清单，
//! 并在**内存里**生成修复后的转写文本供预览与导出。
//!
//! 硬性边界：
//! - 全部在本机完成，不联网、不调用 Claude；
//! - 只读原始转写文件，修复结果不写回源文件，绝不覆盖用户文件；
//! - 导出仍走 `transcript_pack`，同名文件自动加 `-2`，不覆盖已有导出；
//! - 所有文本由前端 `esc()` 渲染，本模块只输出纯文本与结构化数据。

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::transcript_export::parse_timestamped_lines;
use crate::transcript_pack::{build_pack, export_files, PackInput, TranscriptPack};
use crate::video_tool::format_srt_time;

/// 单条问题。前端按 severity 分组展示，fixable 决定「一键修复并导出」是否可用。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QaIssue {
    pub code: String,
    /// error | warning
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub fix: String,
    /// 从 1 开始，便于用户对照原始字幕序号
    pub cue_index: usize,
    pub time: String,
    pub fixable: bool,
}

/// 一项检查的汇总状态。pass | warn | fail
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QaCheck {
    pub key: String,
    pub label: String,
    pub status: String,
    pub summary: String,
    pub issue_count: usize,
}

/// 质检报告。preview 是「按当前转写直接导出」的最终包，fixed_preview 是「一键修复后导出」的最终包。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct QaReport {
    pub source_path: String,
    pub title: String,
    pub mode: String,
    pub cue_count: usize,
    pub issue_count: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub fixable_count: usize,
    /// 存在无法自动修复的错误，或两份导出包都构建不出来
    pub blocked: bool,
    /// 没有错误且当前包可用：允许导出原始包
    pub can_export_original: bool,
    /// 有可修复问题、无不可修复错误且修复包可用：允许一键修复并导出
    pub can_fix_and_export: bool,
    /// 最终导出包预览：每个格式的文件名 + 完整文本，纯本地生成，不写文件。
    pub packages: Vec<QaPackagePreview>,
    /// 未修复的原始包预览；有可修复问题时优先展示修复后的 packages。
    pub original_packages: Vec<QaPackagePreview>,
    pub checks: Vec<QaCheck>,
    pub issues: Vec<QaIssue>,
    pub preview: Option<TranscriptPack>,
    pub fixed_preview: Option<TranscriptPack>,
    pub repair_notes: Vec<String>,
    pub note: String,
    pub local_only: bool,
}

/// 单个最终文件的预览（章节 / 字幕 / 金句包）。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QaPackagePreview {
    pub name: String,
    pub content: String,
    pub bytes: usize,
}

/// 给前端 / 自升级验收用的检查项目录（纯静态，不读文件）。
pub fn catalog() -> Value {
    serde_json::json!({
        "checks": [
            { "key": "timestamp", "label": "时间戳", "description": "startMs / endMs 缺失、结束早于开始" },
            { "key": "speaker", "label": "说话人", "description": "说话人为空、非文本或过长" },
            { "key": "duplicate", "label": "重复片段", "description": "时间与文本完全相同的字幕行" },
            { "key": "emptyText", "label": "空文本", "description": "没有可导出文字的字幕行" }
        ],
        "offline": true,
        "sourceFileUntouched": true,
    })
}

#[derive(Clone, Debug)]
struct RawCue {
    index: usize,
    start: Option<u64>,
    end: Option<u64>,
    text: String,
    speaker: Option<String>,
    speaker_bad: bool,
}

fn read_ms(value: Option<&Value>) -> Option<u64> {
    match value {
        Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0).round() as u64)),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn read_text(value: &Value) -> String {
    value.get("text").or_else(|| value.get("content"))
        .and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn read_speaker(value: &Value) -> (Option<String>, bool) {
    let raw = value.get("speaker").or_else(|| value.get("speakerId")).or_else(|| value.get("role"));
    match raw {
        None => (None, false),
        Some(Value::Null) => (None, true),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            (Some(s.clone()), trimmed.is_empty() || trimmed.chars().count() > 40)
        }
        Some(other) => (Some(other.to_string()), true),
    }
}

fn normalize_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn cue_array_mut(value: &mut Value) -> Option<&mut Vec<Value>> {
    if value.is_array() {
        return value.as_array_mut();
    }
    if let Some(obj) = value.as_object_mut() {
        let keys = ["subtitles", "cues"];
        let mut found = None;
        for key in keys {
            if obj.get(key).is_some_and(|v| v.is_array()) {
                found = Some(key);
                break;
            }
        }
        if let Some(key) = found {
            return obj.get_mut(key).and_then(|v| v.as_array_mut());
        }
    }
    None
}

/// 尽量宽容地取字幕数组；纯文本转写走既有时间戳解析器，不会因为 QA 而直接失败。
fn extract_raw_cues(value: &Value) -> Result<Vec<RawCue>, String> {
    let array = if value.is_array() {
        value.as_array()
    } else {
        value.get("subtitles").or_else(|| value.get("cues")).and_then(|v| v.as_array())
    };
    if let Some(arr) = array {
        return Ok(arr.iter().enumerate().map(|(i, v)| {
            let (speaker, speaker_bad) = read_speaker(v);
            RawCue {
                index: i + 1,
                start: read_ms(v.get("startMs").or_else(|| v.get("start_ms"))),
                end: read_ms(v.get("endMs").or_else(|| v.get("end_ms"))),
                text: read_text(v),
                speaker,
                speaker_bad,
            }
        }).collect());
    }
    let text = value.get("transcript").or_else(|| value.get("text")).and_then(|v| v.as_str())
        .ok_or_else(|| "转写文件里没有找到字幕数组或 transcript 文本：请用本工具的转写功能重新生成 transcript.json。".to_string())?;
    let cues = parse_timestamped_lines(text);
    if cues.is_empty() {
        return Ok(Vec::new());
    }
    Ok(cues.into_iter().enumerate().map(|(i, c)| RawCue {
        index: i + 1,
        start: Some(c.start_ms),
        end: Some(c.end_ms),
        text: c.text,
        speaker: None,
        speaker_bad: false,
    }).collect())
}

fn issue(code: &str, severity: &str, title: &str, detail: String, fix: &str, cue: &RawCue, fixable: bool) -> QaIssue {
    QaIssue {
        code: code.to_string(),
        severity: severity.to_string(),
        title: title.to_string(),
        detail,
        fix: fix.to_string(),
        cue_index: cue.index,
        time: format_srt_time(cue.start.unwrap_or(0)),
        fixable,
    }
}

fn check_summary(key: &str, label: &str, issues: &[QaIssue]) -> QaCheck {
    let count = issues.iter().filter(|i| i.code == key).count();
    let status = if count == 0 { "pass" } else if issues.iter().any(|i| i.code == key && i.severity == "error") { "fail" } else { "warn" };
    let summary = if count == 0 {
        "未发现问题".to_string()
    } else {
        format!("发现 {} 处问题", count)
    };
    QaCheck { key: key.to_string(), label: label.to_string(), status: status.to_string(), summary, issue_count: count }
}

fn build_issue_list(cues: &[RawCue]) -> Vec<QaIssue> {
    let mut out = Vec::new();
    let mut seen: HashSet<(u64, u64, String)> = HashSet::new();
    for (pos, cue) in cues.iter().enumerate() {
        let next_start = cues.get(pos + 1).and_then(|c| c.start);
        let can_fill_start = cue.start.is_none() && (pos > 0 || next_start.is_some());
        let can_fill_end = cue.end.is_none() && (next_start.is_some() || cue.start.is_some());
        if cue.start.is_none() || cue.end.is_none() {
            let mut detail = Vec::new();
            if cue.start.is_none() { detail.push("缺少开始时间 startMs"); }
            if cue.end.is_none() { detail.push("缺少结束时间 endMs"); }
            out.push(issue(
                "timestamp_missing", "error", "时间戳缺失", detail.join("；"),
                "修复时会用相邻片段的时间补齐；若上下都没有依据，会按 1 秒补齐。",
                cue, can_fill_start || can_fill_end,
            ));
        }
        if let (Some(start), Some(end)) = (cue.start, cue.end) {
            if end <= start {
                out.push(issue(
                    "invalid_range", "error", "时间范围异常",
                    format!("结束时间 {} 不晚于开始时间 {}", format_srt_time(end), format_srt_time(start)),
                    "修复时把结束时间顺延为开始时间 + 1 秒。", cue, true,
                ));
            }
        }
        if cue.text.trim().is_empty() {
            out.push(issue(
                "empty_text", "error", "字幕文本为空",
                "这条字幕没有可导出的文字。".to_string(),
                "修复时会自动跳过空文本片段，不改动原始转写文件。", cue, true,
            ));
        }
        if cue.speaker_bad {
            let detail = match &cue.speaker {
                None => "说话人字段是空值。".to_string(),
                Some(s) if s.trim().is_empty() => "说话人是空白文本。".to_string(),
                Some(s) if s.trim().chars().count() > 40 => format!("说话人超过 40 字符（当前 {} 字符）。", s.trim().chars().count()),
                Some(s) => format!("说话人不是可读文本：{}", s),
            };
            out.push(issue(
                "speaker_anomaly", "warning", "说话人异常", detail,
                "修复时把异常说话人统一写成「未知说话人」，导出字幕不受影响。", cue, true,
            ));
        }
        let key = (cue.start.unwrap_or(0), cue.end.unwrap_or(0), normalize_text(&cue.text));
        if !key.2.is_empty() && !seen.insert(key) {
            out.push(issue(
                "duplicate_cue", "error", "重复片段",
                "与前面某条字幕的时间与文本完全相同。".to_string(),
                "修复时只保留重复片段中的第一条。", cue, true,
            ));
        }
    }
    out
}

/// 在内存中修复常见格式问题，返回新的 JSON 文本；**不写任何文件**。
pub fn repair_transcript_json(raw_json: &str) -> Result<String, String> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return Err("转写文件是空的：请先重新生成 transcript.json。".to_string());
    }
    let mut value: Value = serde_json::from_str(trimmed).map_err(|e| {
        format!("转写文件不是有效的 JSON（{}）：请重新生成 transcript.json 后再修复。", e)
    })?;
    let next_starts: Vec<Option<u64>> = {
        let arr = cue_array_mut(&mut value)
            .ok_or_else(|| "当前转写是纯文本格式，没有可自动修复的字段：请改用带 subtitles 数组的 transcript.json。".to_string())?;
        arr.iter().map(|v| read_ms(v.get("startMs").or_else(|| v.get("start_ms")))).collect()
    };
    let arr = cue_array_mut(&mut value).unwrap();
    let mut repaired: Vec<Value> = Vec::new();
    let mut last_end: Option<u64> = None;
    let mut seen: HashSet<(u64, u64, String)> = HashSet::new();
    for (i, item) in arr.iter().enumerate() {
        let text = read_text(item);
        if text.trim().is_empty() {
            continue;
        }
        let start = read_ms(item.get("startMs").or_else(|| v_key(item, "start_ms")))
            .or(last_end).unwrap_or(0);
        let end = read_ms(item.get("endMs").or_else(|| v_key(item, "end_ms")))
            .filter(|next| *next > start)
            .or_else(|| next_starts.get(i + 1).copied().flatten().filter(|next| *next > start))
            .unwrap_or(start.saturating_add(1000));
        let end = if end > start { end } else { start.saturating_add(1000) };
        let key = (start, end, normalize_text(&text));
        if !seen.insert(key) {
            continue;
        }
        let mut cue = item.clone();
        cue["startMs"] = Value::from(start);
        cue["endMs"] = Value::from(end);
        cue.as_object_mut().map(|obj| {
            obj.remove("start_ms");
            obj.remove("end_ms");
            obj.remove("speakerId");
            obj.remove("role");
        });
        let speaker = read_speaker(&cue);
        if speaker.1 {
            cue["speaker"] = Value::from("未知说话人");
        } else if let Some(s) = speaker.0 {
            cue["speaker"] = Value::from(s);
        }
        last_end = Some(end);
        repaired.push(cue);
    }
    if repaired.is_empty() {
        return Err("修复后没有可用字幕：请检查转写文件是否全是空文本或重复片段。".to_string());
    }
    if let Some(arr) = cue_array_mut(&mut value) {
        *arr = repaired;
    }
    serde_json::to_string(&value).map_err(|e| format!("生成修复后的转写失败：{}", e))
}

fn v_key<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.get(key)
}

fn package_preview(pack: Option<&TranscriptPack>, formats: &[String]) -> Vec<QaPackagePreview> {
    let Some(pack) = pack else { return Vec::new(); };
    export_files(pack, formats).into_iter().map(|(name, content)| QaPackagePreview {
        bytes: content.len(),
        name,
        content,
    }).collect()
}

fn repaired_preview(input: &PackInput, raw_json: &str, notes: &mut Vec<String>) -> Option<TranscriptPack> {
    match repair_transcript_json(raw_json) {
        Ok(fixed) => {
            notes.push("已在内存中补齐缺失时间、顺延异常时间、跳过空文本与重复片段，并规范化异常说话人。".to_string());
            notes.push("原始转写文件未被修改或覆盖。".to_string());
            build_pack(input, &fixed).ok()
        }
        Err(e) => {
            notes.push(format!("没有可自动修复的格式问题：{}", e));
            None
        }
    }
}

/// 读取本地转写后生成质检报告 + 两份最终导出包预览（纯计算，不做文件 IO）。
pub fn check(raw_json: &str, input: &PackInput) -> Result<QaReport, String> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return Err("转写文件是空的：请先重新生成 transcript.json。".to_string());
    }
    let value: Value = serde_json::from_str(trimmed).map_err(|e| {
        format!("转写文件不是有效的 JSON（{}）：请重新生成 transcript.json，或在工具里检查文件内容。", e)
    })?;
    let mut cues = extract_raw_cues(&value)?;
    for cue in &mut cues {
        cue.text = cue.text.trim().to_string();
    }
    let issues = build_issue_list(&cues);
    let preview = build_pack(input, raw_json).ok();
    let mut notes = Vec::new();
    let fixed_preview = repaired_preview(input, raw_json, &mut notes);
    let formats = vec![
        "srt".to_string(), "vtt".to_string(), "markdown".to_string(), "quotes".to_string(),
    ];
    let packages = if let Some(pack) = fixed_preview.as_ref().or(preview.as_ref()) {
        package_preview(Some(pack), &formats)
    } else {
        Vec::new()
    };
    let original_packages = package_preview(preview.as_ref(), &formats);
    let error_count = issues.iter().filter(|i| i.severity == "error").count();
    let warning_count = issues.len() - error_count;
    let fixable_count = issues.iter().filter(|i| i.fixable).count();
    let unfixable_error = issues.iter().any(|i| i.severity == "error" && !i.fixable);
    let blocked = unfixable_error || (preview.is_none() && fixed_preview.is_none());
    let can_export_original = error_count == 0 && preview.is_some();
    let can_fix_and_export = !blocked && fixable_count > 0 && fixed_preview.is_some();
    let title = value.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let note = if blocked {
        "质检发现必须人工处理的问题：请按下方问题清单修正原始转写后重新质检。".to_string()
    } else if can_fix_and_export {
        "发现问题但都能自动修复：可先看「修复后预览」，再一键修复并导出。".to_string()
    } else {
        "质检通过：可以直接导出当前包，原始转写文件不会被修改。".to_string()
    };
    Ok(QaReport {
        source_path: input.transcript_path.clone(),
        title,
        mode: input.options.mode.clone(),
        cue_count: cues.len(),
        issue_count: issues.len(),
        error_count,
        warning_count,
        fixable_count,
        blocked,
        can_export_original,
        can_fix_and_export,
        packages,
        original_packages,
        checks: vec![
            check_summary("timestamp_missing", "时间戳", &issues),
            check_summary("speaker_anomaly", "说话人", &issues),
            check_summary("duplicate_cue", "重复片段", &issues),
            check_summary("empty_text", "空文本", &issues),
        ],
        issues,
        preview,
        fixed_preview,
        repair_notes: notes,
        note,
        local_only: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript_pack::PackOptions;

    fn input() -> PackInput {
        PackInput {
            transcript_path: "transcript.json".to_string(),
            options: PackOptions { mode: "duration".to_string(), value: 2, ..Default::default() },
            ..Default::default()
        }
    }

    fn raw_with(cues: Vec<Value>) -> String {
        serde_json::to_string(&serde_json::json!({
            "title": "测试视频",
            "source": "本地",
            "durationMs": 6000,
            "subtitles": cues,
        })).unwrap()
    }

    fn cue(start: u64, end: u64, text: &str) -> Value {
        serde_json::json!({ "startMs": start, "endMs": end, "text": text, "speaker": "UP 主" })
    }

    #[test]
    fn missing_timestamps_are_reported_and_repaired_in_memory() {
        let raw = raw_with(vec![
            cue(0, 2000, "第一句完整字幕"),
            serde_json::json!({ "text": "第二句缺少时间" }),
        ]);
        let report = check(&raw, &input()).unwrap();
        assert!(report.issues.iter().any(|i| i.code == "timestamp_missing" && i.fixable), "{:?}", report.issues);
        assert!(!report.can_export_original);
        assert!(report.can_fix_and_export, "缺失时间应可自动修复");
        let fixed = repair_transcript_json(&raw).unwrap();
        let (_, _, _, cues) = crate::transcript_pack::parse_transcript_json(&fixed).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[1].start_ms, 2000);
        assert_eq!(cues[1].end_ms, 3000);
        assert!(report.fixed_preview.is_some(), "修复后应能构建最终导出包");
    }

    #[test]
    fn duplicate_and_empty_cues_are_flagged_then_removed() {
        let raw = raw_with(vec![
            cue(0, 2000, "同一个观点重复出现"),
            cue(0, 2000, "同一个观点重复出现"),
            cue(2000, 4000, "   "),
            cue(4000, 6000, "最后一句有效字幕"),
        ]);
        let report = check(&raw, &input()).unwrap();
        assert!(report.issues.iter().any(|i| i.code == "duplicate_cue"));
        assert!(report.issues.iter().any(|i| i.code == "empty_text"));
        let fixed = repair_transcript_json(&raw).unwrap();
        let (_, _, _, cues) = crate::transcript_pack::parse_transcript_json(&fixed).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "同一个观点重复出现");
        assert_eq!(cues[1].start_ms, 4000);
    }

    #[test]
    fn speaker_anomalies_are_flagged_and_normalized() {
        let raw = raw_with(vec![
            serde_json::json!({ "startMs": 0, "endMs": 2000, "text": "第一句", "speaker": "  " }),
            serde_json::json!({ "startMs": 2000, "endMs": 4000, "text": "第二句", "speaker": "x".repeat(60) }),
        ]);
        let report = check(&raw, &input()).unwrap();
        assert_eq!(report.issues.iter().filter(|i| i.code == "speaker_anomaly").count(), 2);
        let fixed = repair_transcript_json(&raw).unwrap();
        let value: Value = serde_json::from_str(&fixed).unwrap();
        let speakers: Vec<&str> = value["subtitles"].as_array().unwrap().iter()
            .map(|c| c["speaker"].as_str().unwrap_or("")).collect();
        assert_eq!(speakers, vec!["未知说话人", "未知说话人"]);
    }

    #[test]
    fn clean_transcript_passes_and_exposes_final_packages() {
        let raw = raw_with(vec![cue(0, 2000, "开场介绍这一句话"), cue(2000, 4000, "核心观点值得记下来")]);
        let report = check(&raw, &input()).unwrap();
        assert_eq!(report.error_count, 0);
        assert!(report.can_export_original);
        assert!(!report.can_fix_and_export);
        let pack = report.preview.unwrap();
        assert!(pack.srt.contains("00:00:00,000 --> 00:00:02,000"));
        assert!(pack.vtt.starts_with("WEBVTT"));
        assert!(pack.markdown.contains("章节"));
        assert!(pack.quotes_text.contains("金句"));
        assert_eq!(report.packages.len(), 4, "章节 / 字幕 / 金句四件套都要有最终预览");
        assert!(report.packages.iter().any(|p| p.name.ends_with("-字幕.srt")));
        assert!(report.packages.iter().any(|p| p.name.ends_with("-金句摘录.md")));
    }

    #[test]
    fn repair_never_mutates_source_text() {
        let raw = raw_with(vec![serde_json::json!({ "text": "   " }), cue(0, 2000, "有效字幕")]);
        let before = raw.clone();
        let _ = repair_transcript_json(&raw).unwrap();
        assert_eq!(raw, before, "修复只能在内存里进行，不能改写源字符串");
    }

    #[test]
    fn text_only_transcript_repair_error_is_readable() {
        let raw = r#"{"transcript":"[00:00:01] 一句带时间戳的转写"}"#;
        let err = repair_transcript_json(raw).unwrap_err();
        assert!(err.contains("纯文本"), "{}", err);
    }
}
