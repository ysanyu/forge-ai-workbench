//! 转写结果章节化（短视频与 UP 主共用）。
//!
//! 在已有的 `transcript_export` 基础上做二次结构化：时间戳规范化、片段稳定排序 /
//! 重复时间戳合并、章节标题与起止时间人工编辑、金句候选勾选，以及 Markdown / SRT /
//! CSV 三种本地导出。全程纯文本计算，不调用模型、不联网、不依赖付费 API Key。

use serde::{Deserialize, Serialize};

use crate::transcript_export::{
    chapterize, format_markdown, format_srt_document, Chapter, ChapterOptions, Chapterized,
    SubtitleStyle, TimeClip,
};
use crate::video_tool::{format_srt_time, SubtitleCue};

/// 用户可编辑的一个章节时间点与标题。时间统一用秒（前端输入框也是秒），
/// 到后端再换算成毫秒；非法输入回落到原章节值，不会把已生成的章节弄丢。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChapterEdit {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub start_sec: Option<f64>,
    #[serde(default)]
    pub end_sec: Option<f64>,
}

/// 金句勾选 / 改文案：`id` 为「章节号-序号」，未提交的候选默认每章第一条勾选。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuoteEdit {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub text: Option<String>,
}

/// 结构化输入：短视频解析和 UP 主解析都把转写文本 / 本地字幕塞进同一个形状。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct StructureInput {
    /// video | creator，只用于提示文案，不影响计算
    #[serde(default)]
    pub source_kind: String,
    /// 标题（导出文件名与 Markdown 抬头）
    #[serde(default)]
    pub title: String,
    /// 来源链接 / 路径
    #[serde(default)]
    pub source: String,
    /// 带时间戳的转写文本（没有字幕时走这里）
    #[serde(default)]
    pub transcript: String,
    /// 已有的本地字幕（优先使用）
    #[serde(default)]
    pub subtitles: Vec<SubtitleCue>,
    #[serde(default)]
    pub start_ms: u64,
    #[serde(default)]
    pub end_ms: u64,
    #[serde(default)]
    pub duration_ms: u64,
    /// duration | count
    #[serde(default)]
    pub chapter_mode: String,
    #[serde(default)]
    pub chapter_value: u64,
    /// 金句密度：每章最多几条候选
    #[serde(default)]
    pub quote_limit: u64,
    #[serde(default)]
    pub chapter_edits: Vec<ChapterEdit>,
    #[serde(default)]
    pub quote_edits: Vec<QuoteEdit>,
}

/// 一条金句候选：带章节归属与时间戳，用户可勾选、可改文案。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QuoteCandidate {
    pub id: String,
    pub chapter_index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub selected: bool,
}

/// 统一的章节化输出：既有 `Chapterized` 全部字段，再加字幕片段总数与金句候选。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StructuredTranscript {
    #[serde(flatten)]
    pub base: Chapterized,
    pub source_kind: String,
    pub title: String,
    pub source: String,
    pub quotes: Vec<QuoteCandidate>,
    pub quote_count: usize,
    pub selected_count: usize,
    pub note: String,
}

/// 规范化时间戳文本：去掉首尾空白、统一全角冒号 / 中文逗号、接受 `123s` 与时分秒。
/// 解析失败返回 `None`，调用方会给出「怎么改」的提示，不会把整段文本当字幕。
pub fn normalize_timestamp(raw: &str) -> Option<u64> {
    let cleaned = raw.trim()
        .replace('：', ":")
        .replace('，', ",")
        .replace('．', ".")
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim()
        .to_string();
    if let Some(ms) = crate::transcript_export::parse_timestamp_ms(&cleaned) {
        return Some(ms);
    }
    let lower = cleaned.to_ascii_lowercase();
    for suffix in ["ms", "s"] {
        if let Some(num) = lower.strip_suffix(suffix) {
            let value: f64 = num.trim().parse().ok()?;
            if value < 0.0 { return None; }
            let ms = if suffix == "s" { value * 1000.0 } else { value };
            if ms <= u64::MAX as f64 { return Some(ms.round() as u64); }
        }
    }
    None
}

/// 时间戳行 → 字幕片段，兼容 `00:00:03.500 --> 00:00:05.000 文本`、
/// `[00:00:03] 文本`、`[00:00:03-00:00:05] 文本`、`3.5s 文本`。
/// 空文本与没有时间戳的裸文本会被跳过，绝不把整段话错当成一条字幕。
pub fn parse_timestamped_cues(text: &str) -> Vec<SubtitleCue> {
    let parsed = crate::transcript_export::parse_timestamped_lines(text);
    if !parsed.is_empty() {
        return sort_and_merge_cues(parsed);
    }
    let mut out = Vec::new();
    for raw in text.replace("\r\n", "\n").lines() {
        let line = raw.trim();
        if line.is_empty() { continue; }
        let mut start = None;
        let mut end = None;
        let mut body = line;
        if line.starts_with('[') {
            if let Some(close) = line.find(']') {
                let inside = &line[1..close];
                if let Some((a, b)) = inside.split_once('-') {
                    start = normalize_timestamp(a);
                    end = normalize_timestamp(b);
                } else {
                    start = normalize_timestamp(inside);
                }
                body = line[close + 1..].trim();
            }
        } else if let Some(pos) = line.find("-->") {
            start = normalize_timestamp(&line[..pos]);
            if let Some(rest) = line[pos + 3..].trim_start().split_once(' ') {
                end = normalize_timestamp(rest.0);
                body = rest.1.trim();
            } else {
                body = line[pos + 3..].trim();
            }
        } else {
            // `3.5s 文本`：只接受第一个 token 是时间戳的行
            if let Some(pos) = line.find(char::is_whitespace) {
                start = normalize_timestamp(&line[..pos]);
                body = line[pos..].trim();
            }
        }
        let Some(start_ms) = start else { continue };
        if body.is_empty() { continue; }
        let end_ms = end.unwrap_or(start_ms + 3000).max(start_ms + 1);
        out.push(SubtitleCue { id: 0, start_ms, end_ms, text: body.to_string() });
    }
    sort_and_merge_cues(out)
}

/// 乱序时间戳稳定排序；相同起点的重复时间戳合并为一条，避免章节目录出现双份。
pub fn sort_and_merge_cues(cues: Vec<SubtitleCue>) -> Vec<SubtitleCue> {
    let mut sorted: Vec<SubtitleCue> = cues.into_iter()
        .filter(|c| !c.text.trim().is_empty())
        .collect();
    // 稳定排序：同起点时保留输入顺序（先出现的金句优先）
    sorted.sort_by_key(|c| (c.start_ms, c.end_ms));
    let mut out: Vec<SubtitleCue> = Vec::new();
    for cue in sorted {
        if let Some(last) = out.last_mut() {
            if last.start_ms == cue.start_ms {
                if !last.text.contains(&cue.text) {
                    last.text.push(' ');
                    last.text.push_str(&cue.text);
                }
                last.end_ms = last.end_ms.max(cue.end_ms);
                continue;
            }
        }
        out.push(cue);
    }
    crate::video_tool::normalize_cues_for_export(out)
}

/// 把人工编辑应用到章节：标题可改，起止时间按秒换算成毫秒；时间异常时保留原值。
pub fn apply_chapter_edits(chapters: &mut [Chapter], edits: &[ChapterEdit]) {
    if edits.is_empty() { return; }
    for (i, chapter) in chapters.iter_mut().enumerate() {
        let Some(edit) = edits.get(i) else { continue };
        if !edit.title.trim().is_empty() {
            chapter.summary = edit.title.trim().chars().take(120).collect();
        }
        if let Some(start) = valid_seconds(edit.start_sec) {
            chapter.start_ms = start;
        }
        if let Some(end) = valid_seconds(edit.end_sec) {
            chapter.end_ms = end;
        }
        if chapter.end_ms <= chapter.start_ms {
            chapter.end_ms = chapter.start_ms + 1000;
        }
    }
}

fn valid_seconds(value: Option<f64>) -> Option<u64> {
    let v = value?;
    if !v.is_finite() || v < 0.0 { return None; }
    let ms = (v * 1000.0).round() as u64;
    if ms > 24 * 60 * 60 * 1000 { None } else { Some(ms) }
}

/// 从每章挑最有信息量的字幕作为金句候选（中等长度优先，同分取时间靠前者）。
/// 不调用模型，也不输出任何指令性文本；文案可在界面里人工修改。
pub fn quote_candidates(chapters: &[Chapter], limit: u64, edits: &[QuoteEdit]) -> Vec<QuoteCandidate> {
    let limit = limit.clamp(1, 20) as usize;
    let mut out = Vec::new();
    for chapter in chapters {
        let mut texts: Vec<&SubtitleCue> = chapter.cues.iter()
            .filter(|c| !c.text.trim().is_empty())
            .collect();
        texts.sort_by_key(|c| {
            let len = c.text.trim().chars().count();
            let score = if (12..=60).contains(&len) { 1000 + len } else { len };
            std::cmp::Reverse((score, c.start_ms))
        });
        for (rank, cue) in texts.into_iter().take(limit).enumerate() {
            let id = format!("{}-{}", chapter.index, rank);
            if let Some(edit) = edits.iter().find(|e| e.normalized() == id) {
                let text = edit
                    .text.clone()
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| cue.text.trim().to_string());
                out.push(QuoteCandidate {
                    id,
                    chapter_index: chapter.index,
                    start_ms: cue.start_ms,
                    end_ms: cue.end_ms,
                    text,
                    selected: edit.selected,
                });
            } else {
                out.push(QuoteCandidate {
                    id,
                    chapter_index: chapter.index,
                    start_ms: cue.start_ms,
                    end_ms: cue.end_ms,
                    text: cue.text.trim().to_string(),
                    selected: rank == 0,
                });
            }
        }
    }
    out
}

impl QuoteEdit {
    fn normalized(&self) -> String {
        let id = self.id.trim();
        if id.is_empty() { "0-0".to_string() } else { id.to_string() }
    }
}

/// 结构化入口：短视频与 UP 主共用。输入校验失败时给出「哪里错了 + 下一步怎么做」。
pub fn structure(input: &StructureInput) -> Result<StructuredTranscript, String> {
    let cues = if !input.subtitles.is_empty() {
        sort_and_merge_cues(input.subtitles.clone())
    } else {
        let cues = parse_timestamped_cues(&input.transcript);
        if cues.is_empty() {
            if input.transcript.trim().is_empty() {
                return Err("还没有可用的转写结果：请先在工具里生成本地字幕，或粘贴带时间戳（如 [00:00:03]）的转写文本。".to_string());
            }
            return Err("转写文本里没找到时间戳：请给每行加 [00:00:03] 或 00:00:03 --> 00:00:05 前缀，或先生成本地字幕。".to_string());
        }
        cues
    };
    let duration = input.duration_ms.max(cues.iter().map(|c| c.end_ms).max().unwrap_or(0));
    let options = ChapterOptions {
        mode: if input.chapter_mode == "count" { "count" } else { "duration" }.to_string(),
        value: input.chapter_value.max(1),
    };
    let mut base = chapterize(&cues, &TimeClip { start_ms: input.start_ms, end_ms: input.end_ms }, duration, &options);
    if base.chapters.is_empty() {
        return Err("这个时间范围内没有可章节化的字幕：请把裁剪范围往后调，或先生成本地字幕。".to_string());
    }
    apply_chapter_edits(&mut base.chapters, &input.chapter_edits);
    let quotes = quote_candidates(&base.chapters, input.quote_limit.max(1), &input.quote_edits);
    let selected_count = quotes.iter().filter(|q| q.selected).count();
    let quote_count = quotes.len();
    let title = if input.title.trim().is_empty() { "未命名内容".to_string() } else { input.title.trim().to_string() };
    let kind = if input.source_kind == "creator" { "UP 主解析" } else { "短视频解析" };
    Ok(StructuredTranscript {
        base,
        source_kind: input.source_kind.clone(),
        title,
        source: input.source.clone(),
        quotes,
        quote_count,
        selected_count,
        note: format!("{}，{}", kind, "全部在本机结构化，不上传内容"),
    })
}

/// 按勾选的金句生成 CSV；标题、转写、来源等字段统一做 CSV 转义，
/// 防止文本中的逗号 / 引号 / 换行破坏表格结构。
pub fn format_quote_csv(result: &StructuredTranscript) -> String {
    let mut out = String::from("章节,序号,开始时间,结束时间,金句,来源\n");
    for q in result.quotes.iter().filter(|q| q.selected) {
        let row = [
            q.chapter_index.to_string(),
            q.id.clone(),
            format_srt_time(q.start_ms),
            format_srt_time(q.end_ms),
            q.text.clone(),
            result.source.clone(),
        ];
        out.push_str(&row.iter().map(|v| csv_cell(v)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

fn csv_cell(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// 导出预览：三种格式共用同一个结构化结果，保证预览与落盘内容一致。
pub fn preview_exports(result: &StructuredTranscript, style: &SubtitleStyle) -> serde_json::Value {
    let cues: Vec<SubtitleCue> = result.base.chapters.iter().flat_map(|c| c.cues.clone()).collect();
    serde_json::json!({
        "markdown": format_markdown(&result.title, &result.source, &result.base, style),
        "srt": format_srt_document(&cues, style),
        "csv": format_quote_csv(result),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: u64, end: u64, text: &str) -> SubtitleCue {
        SubtitleCue { id: 0, start_ms: start, end_ms: end, text: text.to_string() }
    }

    fn input(cues: Vec<SubtitleCue>) -> StructureInput {
        StructureInput {
            source_kind: "video".to_string(),
            title: "测试视频".to_string(),
            subtitles: cues,
            chapter_value: 30,
            ..Default::default()
        }
    }

    #[test]
    fn timestamps_are_normalized_and_out_of_order_cues_sorted() {
        assert_eq!(normalize_timestamp("00:01:02.500"), Some(62500));
        assert_eq!(normalize_timestamp("[01:02]"), Some(62000));
        assert_eq!(normalize_timestamp("１:０２"), None); // 非 ASCII 数字不猜
        assert_eq!(normalize_timestamp("3.5s"), Some(3500));
        assert_eq!(normalize_timestamp("250ms"), Some(250));
        let text = "[00:00:10] 后一句\n[00:00:02] 前一句\n[00:00:02] 前一句（重复）\n没有时间戳";
        let cues = parse_timestamped_cues(text);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 2000);
        assert!(cues[0].text.contains("前一句（重复）"), "重复时间戳应合并: {}", cues[0].text);
        assert_eq!(cues[1].start_ms, 10000);
    }

    #[test]
    fn empty_transcript_returns_readable_error() {
        let err = structure(&input(vec![])).unwrap_err();
        assert!(err.contains("请先在工具里生成本地字幕"), "{}", err);
        let err = structure(&StructureInput { transcript: "没有时间戳的一段话".into(), ..Default::default() }).unwrap_err();
        assert!(err.contains("时间戳"), "{}", err);
    }

    #[test]
    fn long_transcript_is_split_into_timestamped_chapters() {
        let cues = (0..40).map(|i| cue(i * 2000, i * 2000 + 1800, &format!("这是第{}条转写内容", i))).collect();
        let result = structure(&input(cues)).unwrap();
        assert!(result.base.chapters.len() >= 2, "长转写应按时间分章");
        assert_eq!(result.base.cue_count, 40);
        let md = preview_exports(&result, &SubtitleStyle::default());
        assert!(md["markdown"].as_str().unwrap().contains("## 时间戳目录"));
        assert!(md["srt"].as_str().unwrap().contains("00:00:00,000 --> 00:00:01,800"));
    }

    #[test]
    fn duplicate_and_reversed_timestamps_do_not_duplicate_cues() {
        let cues = vec![cue(5000, 7000, "晚"), cue(1000, 3000, "早"), cue(1000, 3000, "早")];
        let mut s = input(cues);
        s.chapter_value = 6; // 1s 与 5s 同属 0–6s 一段，重复时间戳不应拆章
        let result = structure(&s).unwrap();
        assert_eq!(result.base.cue_count, 2);
        assert_eq!(result.base.chapters[0].start_ms, 1000);
        assert_eq!(result.base.chapters[0].cues.len(), 2);
        let srt = preview_exports(&result, &SubtitleStyle::default());
        let doc = srt["srt"].as_str().unwrap();
        assert!(doc.find("00:00:01,000").unwrap() < doc.find("00:00:05,000").unwrap());
        assert_eq!(doc.matches("00:00:01,000 -->").count(), 1);
    }

    #[test]
    fn manual_chapter_edits_apply_to_title_and_times() {
        let cues = vec![cue(1000, 3000, "第一段足够长的一句话用于金句候选"), cue(31000, 33000, "第二段")];
        let mut s = input(cues);
        s.chapter_edits = vec![ChapterEdit {
            title: " 人工标题 ".into(),
            start_sec: Some(2.5),
            end_sec: Some(9.75),
        }];
        let result = structure(&s).unwrap();
        let first = &result.base.chapters[0];
        assert_eq!(first.summary, "人工标题");
        assert_eq!(first.start_ms, 2500);
        assert_eq!(first.end_ms, 9750);
    }

    #[test]
    fn quote_selection_and_csv_escape() {
        let cues = vec![
            cue(0, 3000, "第一行，带逗号"),
            cue(4000, 7000, "第二行，带\"引号\"\n和换行"),
        ];
        let mut s = input(cues);
        s.quote_limit = 2;
        s.quote_edits = vec![QuoteEdit {
            id: "1-1".into(),
            selected: true,
            text: Some("含\"引号\"\n和换行 的金句".into()),
        }];
        let result = structure(&s).unwrap();
        assert_eq!(result.quotes.len(), 2);
        let csv = format_quote_csv(&result);
        assert!(csv.contains("\"\"引号\"\""), "{}", csv);
        assert!(csv.contains("\n和换行"), "{}", csv);
        let edited = result.quotes.iter().find(|q| q.id == "1-1").unwrap();
        assert!(edited.selected, "人工勾选的金句应被导出");
        let escaped = edited.text.replace('"', "\"\"");
        assert!(csv.contains(&escaped), "人工勾选的金句应在 CSV 中: {}", csv);
        assert!(csv.starts_with("章节,序号,开始时间,结束时间,金句,来源\n"));
    }

    #[test]
    fn creator_and_short_video_use_the_same_structure() {
        let cues = vec![cue(0, 2000, "开场"), cue(2000, 4000, "观点")];
        let mut video = input(cues.clone());
        video.title = "短视频".into();
        let mut creator = input(cues);
        creator.source_kind = "creator".into();
        creator.title = "UP 主作品".into();
        let a = structure(&video).unwrap();
        let b = structure(&creator).unwrap();
        assert_eq!(a.base.chapters.len(), b.base.chapters.len());
        assert_eq!(a.base.cue_count, b.base.cue_count);
        assert_eq!(a.quotes.len(), b.quotes.len());
        assert!(b.note.contains("UP 主解析"));
    }
}
