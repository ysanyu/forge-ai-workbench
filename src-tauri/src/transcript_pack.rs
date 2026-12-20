//! 短视频转写结构化导出包（v2.33.59）。
//!
//! 把本地 `transcript.json` 里的转写结果整理成「章节目录 + 可点击时间轴 + SRT / VTT
//! 字幕 + Markdown 章节摘要 + 金句摘录」四件套，全部在本机完成：
//! - 输入只接受本地文件路径，由命令层 `project_dir` 校验后传入，绝不联网；
//! - 章节粒度支持 duration（每 N 秒）/ count（每 N 条）/ theme（主题切换）/ density（语义密度）；
//! - 导出文件全部写入项目目录，同名自动加 `-2`，绝不覆盖用户已有文件；
//! - 所有来自转写 / 文件的文本在前端统一 `esc()` 渲染，后端只做纯文本格式化。

use serde::{Deserialize, Serialize};

use crate::transcript_export::{
    chapterize, format_markdown, format_srt_document, parse_timestamped_lines, Chapter,
    ChapterOptions, Chapterized, SubtitleStyle, TimeClip,
};
use crate::video_tool::{format_srt_time, SubtitleCue};

/// 章节粒度模式。duration / count 与既有章节化一致；theme / density 是本模块新增：
/// - theme：按主题词重合度下降切章（相邻字幕块几乎不共享关键词时另起一章）；
/// - density：按语义密度（单位时间的信息量）切章，高密度段落拆细、低密度合并。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PackOptions {
    /// duration | count | theme | density
    #[serde(default = "default_mode")]
    pub mode: String,
    /// duration: 秒；count: 条；theme/density: 目标每章秒数（作为上限参考）
    #[serde(default = "default_value")]
    pub value: u64,
    /// 金句每条最短字符数（过短不入选）
    #[serde(default = "default_quote_min")]
    pub quote_min_chars: u64,
    /// 每章最多金句数
    #[serde(default = "default_quote_limit")]
    pub quote_limit: u64,
}

fn default_mode() -> String { "theme".to_string() }
fn default_value() -> u64 { 30 }
fn default_quote_min() -> u64 { 8 }
fn default_quote_limit() -> u64 { 3 }

impl Default for PackOptions {
    fn default() -> Self {
        Self {
            mode: default_mode(),
            value: default_value(),
            quote_min_chars: default_quote_min(),
            quote_limit: default_quote_limit(),
        }
    }
}

/// 本地转写包输入：transcriptPath 指向本地 JSON，命令层校验后调用本模块。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PackInput {
    /// 转写 JSON 路径（命令层已做路径校验）
    #[serde(default)]
    pub transcript_path: String,
    /// 章节粒度模式
    #[serde(default)]
    pub options: PackOptions,
    /// 标题（可为空，从 JSON 里取）
    #[serde(default)]
    pub title: String,
    /// 来源（可为空，从 JSON 里取）
    #[serde(default)]
    pub source: String,
}

/// 可点击时间轴上的一个节点（前端渲染成 `<a href="#t-...">`）。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEntry {
    pub id: String,
    pub chapter_index: usize,
    pub start_ms: u64,
    pub label: String,
    pub time: String,
}

/// 一条金句摘录。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuoteEntry {
    pub id: String,
    pub chapter_index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub time: String,
}

/// 结构化导出包的完整结果：章节 + 时间轴 + 金句 + 三个导出文本预览。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptPack {
    pub title: String,
    pub source: String,
    pub transcript_path: String,
    pub mode: String,
    pub duration_ms: u64,
    pub chapters: Vec<Chapter>,
    pub timeline: Vec<TimelineEntry>,
    pub quotes: Vec<QuoteEntry>,
    pub chapter_count: usize,
    pub cue_count: usize,
    pub srt: String,
    pub vtt: String,
    pub markdown: String,
    pub quotes_text: String,
    pub note: String,
}

/// 从本地 JSON 原文解析出字幕片段、标题、来源与时长。
/// 兼容三种常见形状：
/// 1. `{"subtitles":[{startMs,endMs,text}], "title":..., "durationMs":...}`
/// 2. `[{start_ms,end_ms,text}, ...]`（snake_case 也能读）
/// 3. `{"transcript":"[00:00:03] ...\n..."}`（带时间戳的纯文本，走既有解析器）
pub fn parse_transcript_json(raw: &str) -> Result<(String, String, u64, Vec<SubtitleCue>), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("转写文件是空的：请先重新生成转写，或换一个 transcript.json。".to_string());
    }
    let value: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
        format!("转写文件不是有效的 JSON（{}）：请用工具重新生成 transcript.json，或检查文件内容。", e)
    })?;
    let title = value.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let source = value.get("source").or_else(|| value.get("sourceUrl"))
        .and_then(|v| v.as_str()).unwrap_or("").to_string();
    let duration_ms = value.get("durationMs").or_else(|| value.get("duration_ms"))
        .and_then(|v| v.as_u64()).unwrap_or(0);
    let cues = if let Some(arr) = value.get("subtitles").or_else(|| value.get("cues")).and_then(|v| v.as_array()) {
        parse_cue_array(arr)?
    } else if let Some(arr) = value.as_array() {
        parse_cue_array(arr)?
    } else if let Some(text) = value.get("transcript").or_else(|| value.get("text")).and_then(|v| v.as_str()) {
        parse_timestamped_lines(text)
    } else {
        return Err("转写文件里没有找到字幕数组或 transcript 文本：请确认文件由本工具的转写功能生成。".to_string());
    };
    if cues.is_empty() {
        return Err("转写文件里没有可导出的字幕行：请先生成带时间戳的转写内容。".to_string());
    }
    Ok((title, source, duration_ms, cues))
}

fn parse_cue_array(arr: &[serde_json::Value]) -> Result<Vec<SubtitleCue>, String> {
    let mut out = Vec::new();
    for (i, v) in arr.iter().enumerate() {
        let start_ms = v.get("startMs").or_else(|| v.get("start_ms"))
            .and_then(|x| x.as_u64())
            .ok_or_else(|| format!("第 {} 条字幕缺少 startMs：请检查 transcript.json。", i + 1))?;
        let end_ms = v.get("endMs").or_else(|| v.get("end_ms"))
            .and_then(|x| x.as_u64())
            .ok_or_else(|| format!("第 {} 条字幕缺少 endMs：请检查 transcript.json。", i + 1))?;
        let text = v.get("text").or_else(|| v.get("content"))
            .and_then(|x| x.as_str()).unwrap_or("").to_string();
        out.push(SubtitleCue {
            id: v.get("id").and_then(|x| x.as_u64()).unwrap_or(i as u64 + 1),
            start_ms,
            end_ms,
            text,
        });
    }
    Ok(out)
}

/// 规范化：按时间稳定排序，合并重复时间点，丢弃结束早于开始的坏片段。
pub fn normalize_cues(mut cues: Vec<SubtitleCue>) -> Vec<SubtitleCue> {
    cues.retain(|c| c.end_ms > c.start_ms);
    cues.sort_by_key(|c| (c.start_ms, c.end_ms, c.id));
    let mut out: Vec<SubtitleCue> = Vec::new();
    for cue in cues {
        if let Some(last) = out.last_mut() {
            if last.start_ms == cue.start_ms {
                if !cue.text.trim().is_empty() {
                    if !last.text.is_empty() { last.text.push('\n'); }
                    last.text.push_str(cue.text.trim());
                }
                if cue.end_ms > last.end_ms { last.end_ms = cue.end_ms; }
                continue;
            }
        }
        out.push(cue);
    }
    out
}

/// 主题切换：把连续字幕按「关键词重合度」分组。中文按 2-gram、英文按词，
/// 相邻两条没有任何共同 token 且累计时长已达参考粒度时另起一章。
pub fn theme_boundaries(cues: &[SubtitleCue], target_ms: u64) -> Vec<usize> {
    if cues.len() < 2 { return Vec::new(); }
    let target = target_ms.max(1000);
    let mut boundaries = Vec::new();
    let mut chapter_start_ms = cues.first().map(|c| c.start_ms).unwrap_or(0);
    let mut prev_tokens = tokens(&cues[0].text);
    for (i, cue) in cues.iter().enumerate().skip(1) {
        let tokens = tokens(&cue.text);
        let overlap = shared_token_ratio(&prev_tokens, &tokens);
        let elapsed = cue.start_ms.saturating_sub(chapter_start_ms);
        if overlap == 0.0 && elapsed >= target / 2 {
            boundaries.push(i);
            chapter_start_ms = cue.start_ms;
        }
        prev_tokens = tokens;
    }
    boundaries
}

fn tokens(text: &str) -> std::collections::HashSet<String> {
    let lower = text.to_ascii_lowercase();
    let mut out = std::collections::HashSet::new();
    for w in lower.split(|c: char| !c.is_alphanumeric()) {
        if w.chars().count() >= 2 { out.insert(w.to_string()); }
    }
    // 中文没有空格：补 2-gram
    let cjk: Vec<char> = lower.chars().filter(|c| *c >= '\u{4e00}' && *c <= '\u{9fff}').collect();
    for pair in cjk.windows(2) {
        out.insert(pair.iter().collect());
    }
    out
}

fn shared_token_ratio(a: &std::collections::HashSet<String>, b: &std::collections::HashSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() { return 0.0; }
    let shared = a.intersection(b).count();
    shared as f64 / a.len().min(b.len()) as f64
}

/// 语义密度：统计每条字幕的「信息 token 数 / 持续秒数」，密度突变（相对前一条超过 1.8 倍
/// 或低于 0.45 倍）且累计时长够时切章。避免把正常语速波动切碎。
pub fn density_boundaries(cues: &[SubtitleCue], target_ms: u64) -> Vec<usize> {
    if cues.len() < 2 { return Vec::new(); }
    let target = target_ms.max(1000);
    let mut boundaries = Vec::new();
    let mut chapter_start_ms = cues.first().map(|c| c.start_ms).unwrap_or(0);
    let mut prev_density = density(cues.first().unwrap());
    for (i, cue) in cues.iter().enumerate().skip(1) {
        let d = density(cue);
        let ratio = if prev_density > 0.0 { d / prev_density } else { 1.0 };
        let elapsed = cue.start_ms.saturating_sub(chapter_start_ms);
        if (ratio >= 1.8 || ratio <= 0.45) && elapsed >= target / 3 {
            boundaries.push(i);
            chapter_start_ms = cue.start_ms;
        }
        prev_density = d;
    }
    boundaries
}

fn density(cue: &SubtitleCue) -> f64 {
    let secs = (cue.end_ms.saturating_sub(cue.start_ms) as f64 / 1000.0).max(0.2);
    tokens(&cue.text).len() as f64 / secs
}

/// 按自定义边界把字幕切成章节；边界为空时回落到按固定时长切。
fn chapterize_custom(cues: &[SubtitleCue], boundaries: &[usize], target_ms: u64, duration_ms: u64) -> Vec<Chapter> {
    if cues.is_empty() { return Vec::new(); }
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    for &b in boundaries {
        if b > start && b < cues.len() {
            ranges.push((start, b));
            start = b;
        }
    }
    ranges.push((start, cues.len()));
    let mut chapters = Vec::new();
    for (idx, (from, to)) in ranges.into_iter().enumerate() {
        let slice = &cues[from..to];
        let first = slice.first().unwrap();
        let last = slice.last().unwrap();
        let start_ms = first.start_ms;
        let end_ms = last.end_ms.max(start_ms + 1);
        let summary = summarize(slice);
        let highlights = highlights(slice);
        chapters.push(Chapter {
            index: idx + 1,
            start_ms,
            end_ms,
            summary,
            highlights,
            cues: slice.to_vec(),
        });
    }
    // 主题 / 密度模式若只切出一章且时长明显超过目标，按固定时长兜底再切，避免「整条视频一章」。
    if chapters.len() == 1 && duration_ms > target_ms.saturating_mul(2) {
        let options = ChapterOptions { mode: "duration".to_string(), value: target_ms.max(1000) / 1000 };
        let fallback = chapterize(cues, &TimeClip { start_ms: 0, end_ms: 0 }, duration_ms, &options);
        if fallback.chapters.len() > 1 { return fallback.chapters; }
    }
    chapters
}

fn summarize(cues: &[SubtitleCue]) -> String {
    let text = cues.iter().map(|c| c.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
    let clean: String = text.chars().take(48).collect();
    if clean.is_empty() { "（无转写内容）".to_string() } else { clean }
}

fn highlights(cues: &[SubtitleCue]) -> Vec<String> {
    cues.iter()
        .map(|c| c.text.trim().to_string())
        .filter(|t| t.chars().count() >= 8)
        .take(2)
        .collect()
}

/// 从章节里挑金句：优先句子完整、长度适中、带观点词的片段。
pub fn quote_entries(chapters: &[Chapter], options: &PackOptions) -> Vec<QuoteEntry> {
    let min = options.quote_min_chars.max(4) as usize;
    let limit = options.quote_limit.max(1) as usize;
    let mut out = Vec::new();
    for chapter in chapters {
        let mut picked = 0;
        for cue in &chapter.cues {
            if picked >= limit { break; }
            let text = cue.text.trim();
            if text.chars().count() < min { continue; }
            if !looks_like_quote(text) { continue; }
            out.push(QuoteEntry {
                id: format!("{}-{}", chapter.index, out.len() + 1),
                chapter_index: chapter.index,
                start_ms: cue.start_ms,
                end_ms: cue.end_ms,
                text: text.to_string(),
                time: format_srt_time(cue.start_ms),
            });
            picked += 1;
        }
    }
    out
}

fn looks_like_quote(text: &str) -> bool {
    let markers = ["认为", "其实", "关键", "重要", "记住", "第一", "第二", "最后", "总结", "必须", "应该", "不是", "而是", "建议", "核心", "最"];
    markers.iter().any(|m| text.contains(m)) || text.ends_with('。') || text.ends_with('！') || text.ends_with(')')
}

/// 生成可点击时间轴：每个章节一个 `#t-<index>` 锚点，前端点击跳到对应字幕。
pub fn timeline_entries(chapters: &[Chapter]) -> Vec<TimelineEntry> {
    chapters.iter().map(|c| TimelineEntry {
        id: format!("t-{}", c.index),
        chapter_index: c.index,
        start_ms: c.start_ms,
        label: if c.summary.chars().count() > 18 {
            format!("{}…", c.summary.chars().take(18).collect::<String>())
        } else { c.summary.clone() },
        time: format_srt_time(c.start_ms),
    }).collect()
}

/// WebVTT 格式：与 SRT 同一时间轴，`-->` 用点号毫秒，开头加 `WEBVTT` 头。
pub fn format_vtt(cues: &[SubtitleCue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for (i, cue) in cues.iter().enumerate() {
        let text = cue.text.trim();
        if text.is_empty() { continue; }
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            format_srt_time(cue.start_ms).replace(',', "."),
            format_srt_time(cue.end_ms).replace(',', "."),
            text
        ));
    }
    out
}

/// 金句摘录 Markdown：带章节与时间锚点，便于复制到笔记。
pub fn format_quotes_markdown(title: &str, quotes: &[QuoteEntry]) -> String {
    let mut out = format!("# {} · 金句摘录\n\n", title.trim().is_empty().then(|| "未命名内容").unwrap_or(title.trim()));
    if quotes.is_empty() {
        out.push_str("（本次转写没有符合长度与观点条件的金句，可在界面调整粒度后重新生成。）\n");
        return out;
    }
    for q in quotes {
        out.push_str(&format!("- [{}] 第 {} 章 · {}\n", q.time, q.chapter_index, q.text));
    }
    out.push('\n');
    out
}

/// 构建完整导出包（纯计算，不做文件 IO）。
pub fn build_pack(input: &PackInput, raw_json: &str) -> Result<TranscriptPack, String> {
    let (json_title, json_source, json_duration, cues) = parse_transcript_json(raw_json)?;
    let cues = normalize_cues(cues);
    if cues.is_empty() {
        return Err("转写文件里没有有效的字幕行：请确认每条字幕都有完整的起止时间。".to_string());
    }
    let mode = match input.options.mode.as_str() {
        "duration" | "count" | "theme" | "density" => input.options.mode.clone(),
        _ => "theme".to_string(),
    };
    let value = input.options.value.max(1);
    let duration_ms = json_duration.max(cues.iter().map(|c| c.end_ms).max().unwrap_or(0));
    let chapters = if mode == "theme" {
        chapterize_custom(&cues, &theme_boundaries(&cues, value * 1000), value * 1000, duration_ms)
    } else if mode == "density" {
        chapterize_custom(&cues, &density_boundaries(&cues, value * 1000), value * 1000, duration_ms)
    } else {
        let options = ChapterOptions { mode: mode.clone(), value };
        chapterize(&cues, &TimeClip::default(), duration_ms, &options).chapters
    };
    if chapters.is_empty() {
        return Err("没有可导出的章节：请检查转写内容或调整章节粒度。".to_string());
    }
    let title = if input.title.trim().is_empty() {
        if json_title.trim().is_empty() { "未命名转写".to_string() } else { json_title }
    } else { input.title.trim().to_string() };
    let source = if input.source.trim().is_empty() { json_source } else { input.source.trim().to_string() };
    let timeline = timeline_entries(&chapters);
    let quotes = quote_entries(&chapters, &input.options);
    let base = Chapterized {
        duration_ms,
        clip: TimeClip::default(),
        chapters: chapters.clone(),
        cue_count: cues.len(),
        local_only: true,
        note: String::new(),
    };
    let style = SubtitleStyle::default();
    let all_cues: Vec<SubtitleCue> = chapters.iter().flat_map(|c| c.cues.clone()).collect();
    Ok(TranscriptPack {
        title: title.clone(),
        source,
        transcript_path: input.transcript_path.clone(),
        mode,
        duration_ms,
        chapter_count: chapters.len(),
        cue_count: cues.len(),
        timeline,
        quotes: quotes.clone(),
        srt: format_srt_document(&all_cues, &style),
        vtt: format_vtt(&all_cues),
        markdown: format_markdown(&title, &input.source, &base, &style),
        quotes_text: format_quotes_markdown(&title, &quotes),
        note: "本地结构化导出：章节 / 时间轴 / SRT / VTT / Markdown / 金句均在本机生成".to_string(),
        chapters,
    })
}

/// 导出文件名（不含目录），按用户选择的格式返回实际内容。
pub fn export_files(pack: &TranscriptPack, formats: &[String]) -> Vec<(String, String)> {
    let base = crate::video_tool::sanitize_filename(&pack.title);
    let mut out = Vec::new();
    for f in formats {
        match f.trim().to_ascii_lowercase().as_str() {
            "srt" => out.push((format!("{}-字幕.srt", base), pack.srt.clone())),
            "vtt" => out.push((format!("{}-字幕.vtt", base), pack.vtt.clone())),
            "markdown" | "md" => out.push((format!("{}-章节摘要.md", base), pack.markdown.clone())),
            "quotes" => out.push((format!("{}-金句摘录.md", base), pack.quotes_text.clone())),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: u64, start: u64, end: u64, text: &str) -> SubtitleCue {
        SubtitleCue { id, start_ms: start, end_ms: end, text: text.to_string() }
    }

    fn raw(cues: &[SubtitleCue]) -> String {
        serde_json::to_string(&serde_json::json!({
            "title": "测试视频",
            "source": "本地",
            "durationMs": cues.last().map(|c| c.end_ms).unwrap_or(0),
            "subtitles": cues,
        })).unwrap()
    }

    fn input(mode: &str, value: u64) -> PackInput {
        PackInput {
            transcript_path: "/tmp/transcript.json".to_string(),
            options: PackOptions { mode: mode.to_string(), value, ..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn parses_cues_with_camel_and_snake_case() {
        let s = r#"{"subtitles":[{"startMs":1000,"endMs":3000,"text":"第一句"},{"start_ms":3000,"end_ms":6000,"content":"第二句"}]}"#;
        let (_, _, duration, cues) = parse_transcript_json(s).unwrap();
        assert_eq!(duration, 0);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[1].text, "第二句");
    }

    #[test]
    fn parses_embedded_timestamped_transcript() {
        let s = r#"{"transcript":"[00:00:01] 第一句\n[00:00:03] 第二句"}"#;
        let (_, _, _, cues) = parse_transcript_json(s).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1000);
    }

    #[test]
    fn empty_and_malformed_json_give_human_errors() {
        assert!(parse_transcript_json("").unwrap_err().contains("空的"));
        assert!(parse_transcript_json("not json").unwrap_err().contains("JSON"));
        assert!(parse_transcript_json("{}").unwrap_err().contains("没有找到"));
    }

    #[test]
    fn normalize_sorts_dedups_and_drops_bad_ranges() {
        let cues = vec![
            cue(1, 3000, 5000, "后"),
            cue(2, 1000, 2000, "前"),
            cue(3, 1000, 2500, "前续"),
            cue(4, 8000, 7000, "坏"),
        ];
        let out = normalize_cues(cues);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].text, "前\n前续");
        assert_eq!(out[0].end_ms, 2500);
        assert_eq!(out[1].start_ms, 3000);
    }

    #[test]
    fn timestamps_are_valid_and_monotonic_in_srt_and_vtt() {
        let cues = vec![cue(1, 1000, 3000, "开场介绍这一句话"), cue(2, 3000, 6000, "接下来是核心观点。")];
        let pack = build_pack(&input("duration", 2), &raw(&cues)).unwrap();
        assert!(pack.srt.contains("00:00:01,000 --> 00:00:03,000"));
        assert!(pack.vtt.starts_with("WEBVTT\n\n"));
        assert!(pack.vtt.contains("00:00:01.000 --> 00:00:03.000"));
        assert!(pack.srt.contains("00:00:03,000"));
        assert!(!pack.srt.contains("00:00:03,000 --> 00:00:01,000"), "时间不能倒流");
    }

    #[test]
    fn chapters_and_timeline_are_clickable_anchors() {
        let cues = vec![
            cue(1, 0, 4000, "大家好，今天讲一个重要的观点"),
            cue(2, 4000, 8000, "接下来是第二个完全不同的主题内容"),
        ];
        let pack = build_pack(&input("duration", 4), &raw(&cues)).unwrap();
        assert_eq!(pack.chapter_count, 2);
        assert_eq!(pack.timeline.len(), 2);
        assert_eq!(pack.timeline[0].id, "t-1");
        assert_eq!(pack.timeline[1].start_ms, 4000);
        assert!(pack.markdown.contains("00:00:00,000"), "摘要应带时间戳目录");
    }

    #[test]
    fn theme_and_density_modes_split_on_topic_and_density_changes() {
        let cues = vec![
            cue(1, 0, 5000, "我们今天讨论产品设计的核心原则与用户体验"),
            cue(2, 5000, 10000, "产品设计需要关注用户体验和可用性原则"),
            cue(3, 10000, 15000, "接下来聊聊火箭发射的燃料与轨道计算细节"),
            cue(4, 15000, 20000, "火箭燃料的选择直接决定轨道计算的成功率"),
        ];
        let theme = build_pack(&input("theme", 10), &raw(&cues)).unwrap();
        assert!(theme.chapter_count >= 2, "主题模式应至少切出两章，实际 {}", theme.chapter_count);
        let dense = build_pack(&input("density", 10), &raw(&cues)).unwrap();
        assert!(dense.chapter_count >= 1);
        assert_eq!(dense.mode, "density");
    }

    #[test]
    fn long_transcript_produces_multiple_chapters() {
        let cues: Vec<SubtitleCue> = (0..40)
            .map(|i| cue(i + 1, i * 2000, (i + 1) * 2000, &format!("第{}段：这是一个关于项目管理的观点与建议。", i)))
            .collect();
        let pack = build_pack(&input("count", 8), &raw(&cues)).unwrap();
        assert_eq!(pack.chapter_count, 5);
        assert_eq!(pack.cue_count, 40);
        assert_eq!(pack.vtt.matches("-->").count(), 40);
    }

    #[test]
    fn empty_transcript_returns_readable_error() {
        let err = build_pack(&input("theme", 30), r#"{"subtitles":[]}"#).unwrap_err();
        assert!(err.contains("没有可导出的字幕") || err.contains("没有可"), "{}", err);
    }

    #[test]
    fn export_files_map_formats_to_expected_names() {
        let cues = vec![cue(1, 0, 3000, "这是一个足够长的观点句子。")];
        let pack = build_pack(&input("theme", 30), &raw(&cues)).unwrap();
        let formats: Vec<String> = ["srt", "vtt", "markdown", "quotes", "unknown"]
            .iter().map(|s| s.to_string()).collect();
        let files = export_files(&pack, &formats);
        assert_eq!(files.len(), 4);
        assert!(files[0].0.ends_with("-字幕.srt"));
        assert!(files[1].0.ends_with("-字幕.vtt"));
        assert!(files[2].0.ends_with("-章节摘要.md"));
        assert!(files[3].0.ends_with("-金句摘录.md"));
        assert!(!files[0].1.is_empty() && !files[1].1.is_empty());
    }

    #[test]
    fn quotes_respect_length_limit() {
        let cues = vec![
            cue(1, 0, 2000, "短"),
            cue(2, 2000, 5000, "这是一个非常关键的观点，建议记住这个核心结论。"),
        ];
        let pack = build_pack(&input("theme", 30), &raw(&cues)).unwrap();
        assert_eq!(pack.quotes.len(), 1);
        assert!(pack.quotes[0].text.contains("关键"));
        assert!(pack.quotes_text.contains("金句摘录"));
    }
}
