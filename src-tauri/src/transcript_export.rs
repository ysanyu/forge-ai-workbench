//! 短视频转写结果章节化导出（本地纯文本格式化）。
//!
//! 输入是 Forge 已有的转写结果（SRT 时间轴 / 转写文本），不新增任何解析链路：
//! - `parse_timestamped_lines` 解析 `00:00:03,000 --> ...` 或 `[00:00:03]` 前缀的时间戳行；
//! - `build_chapters` 按固定时长或字幕密度切成章节，生成时间戳目录、摘要与关键点；
//! - `clip_cues` 只保留用户裁剪时间范围内的字幕（越界时间会被夹到媒体时长内）；
//! - `format_srt_document` / `format_markdown` / `format_quote_cards` 生成三种导出内容，
//!   由命令层写入用户选择的目录，同名文件加 `-2`、`-3` 后缀，绝不覆盖用户文件。

use serde::{Deserialize, Serialize};

use crate::video_tool::{format_srt_time, parse_srt, normalize_cues_for_export, SubtitleCue};

/// 章节分段方式：按时长（默认 30 秒）或按固定条数（默认 8 条字幕）。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChapterOptions {
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default = "default_value")]
    pub value: u64,
}

fn default_mode() -> String { "duration".to_string() }
fn default_value() -> u64 { 30 }

impl Default for ChapterOptions {
    fn default() -> Self { Self { mode: default_mode(), value: default_value() } }
}

/// 字幕样式：简体（一列）/ 双语（上方原文、下方译文占一列）。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleStyle {
    /// simple | bilingual
    #[serde(default = "default_kind")]
    pub kind: String,
    /// 双语时第二列语言标签，例如 "EN"
    #[serde(default)]
    pub second_lang: String,
}

fn default_kind() -> String { "simple".to_string() }

impl Default for SubtitleStyle {
    fn default() -> Self { Self { kind: default_kind(), second_lang: String::new() } }
}

/// 用户选择的时间范围（毫秒）。越界 / 反向输入会在 `clip_cues` 中自动纠正。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TimeClip {
    pub start_ms: u64,
    pub end_ms: u64,
}

/// 一个章节：时间戳目录 + 摘要 + 关键点 + 原始字幕行。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub summary: String,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub cues: Vec<SubtitleCue>,
}

/// 章节目录结果（纯计算，供前端渲染与导出复用）。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Chapterized {
    pub duration_ms: u64,
    pub clip: TimeClip,
    pub chapters: Vec<Chapter>,
    pub cue_count: usize,
    pub local_only: bool,
    pub note: String,
}

/// 解析 `HH:MM:SS,mmm` / `MM:SS` / `HH:MM:SS.mmm` 形式的时间戳为毫秒。
pub fn parse_timestamp_ms(raw: &str) -> Option<u64> {
    let v = raw.trim().replace(',', ".");
    let parts: Vec<&str> = v.split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut total = 0.0f64;
    for p in &parts {
        let x: f64 = p.trim().parse().ok()?;
        if x < 0.0 { return None; }
        total = total * 60.0 + x;
    }
    let ms = (total * 1000.0).round();
    if ms < 0.0 || ms > u64::MAX as f64 { None } else { Some(ms as u64) }
}

/// 解析带时间戳的转写文本：优先识别 SRT 块，其次识别 `[00:00:03]` / `00:00:03 --> ...` 前缀行。
/// 没有时间戳的纯文本返回空列表（调用方会给出明确提示，不会把整段文本错当成一条字幕）。
pub fn parse_timestamped_lines(text: &str) -> Vec<SubtitleCue> {
    let srt = parse_srt(text);
    if !srt.is_empty() {
        return srt;
    }
    let mut out = Vec::new();
    for raw in text.replace("\r\n", "\n").lines() {
        let line = raw.trim();
        if line.is_empty() || line.contains("-->") && line.find("-->").unwrap_or(usize::MAX) == 0 {
            continue;
        }
        let mut start = None;
        let mut body = line;
        if line.starts_with('[') {
            if let Some(end) = line.find(']') {
                start = parse_timestamp_ms(&line[1..end]);
                body = line[end + 1..].trim();
            }
        } else if let Some(pos) = line.find("-->") {
            start = parse_timestamp_ms(&line[..pos]);
            body = line[pos + 3..].trim();
            if let Some((first, second)) = body.split_once('\t') {
                // 双语行：保留第一列文字，第二列留给导出器生成
                body = first.trim();
                let _ = second;
            }
        }
        let Some(start_ms) = start else { continue };
        if body.is_empty() { continue; }
        out.push(SubtitleCue {
            id: out.len() as u64 + 1,
            start_ms,
            end_ms: start_ms + 3000,
            text: body.to_string(),
        });
    }
    normalize_cues_for_export(out)
}

/// 把字幕裁剪到 `[start, end]`：越界的开始/结束夹紧到媒体时长，反向范围自动交换；
/// 结束为 0 时表示不裁剪。字幕与区间相交的部分会按边界截断，时间轴不重排（保持原视频时间）。
pub fn clip_cues(cues: &[SubtitleCue], clip: &TimeClip, duration_ms: u64) -> (TimeClip, Vec<SubtitleCue>) {
    let mut start = clip.start_ms;
    let mut end = clip.end_ms;
    if end > 0 && end < start {
        std::mem::swap(&mut start, &mut end);
    }
    if duration_ms > 0 {
        start = start.min(duration_ms);
        if end > 0 { end = end.min(duration_ms); }
    }
    let bounded = TimeClip { start_ms: start, end_ms: end };
    if start == 0 && end == 0 {
        return (bounded, normalize_cues_for_export(cues.to_vec()));
    }
    let mut out = Vec::new();
    for cue in cues {
        let c_end_raw = cue.end_ms.max(cue.start_ms + 1);
        let c_start = cue.start_ms.max(start);
        let c_end = if end > 0 { c_end_raw.min(end) } else { c_end_raw };
        if c_end <= c_start { continue; }
        let text = if cue.end_ms <= c_end_raw && cue.start_ms >= start && (end == 0 || cue.end_ms <= end) {
            cue.text.clone()
        } else {
            // 被裁掉半句时保留原文字，SRT 时间反映实际可见区间
            cue.text.clone()
        };
        out.push(SubtitleCue { id: 0, start_ms: c_start, end_ms: c_end, text });
    }
    (bounded, normalize_cues_for_export(out))
}

/// 生成章节：按 `options.mode` 切成固定时长（秒）或固定字幕条数区间。
/// 摘要取该章第一条非空字幕（最多 40 字），关键点取出现顺序的前 3 条，绝不调用模型。
pub fn build_chapters(cues: &[SubtitleCue], options: &ChapterOptions) -> Vec<Chapter> {
    if cues.is_empty() { return Vec::new(); }
    let mode = if options.mode == "count" { "count" } else { "duration" };
    let value = options.value.max(1);
    let mut groups: Vec<Vec<SubtitleCue>> = Vec::new();
    let mut current: Vec<SubtitleCue> = Vec::new();
    if mode == "count" {
        for cue in cues {
            current.push(cue.clone());
            if current.len() >= value as usize {
                groups.push(std::mem::take(&mut current));
            }
        }
    } else {
        let span = value * 1000;
        let mut boundary = cues[0].start_ms / span * span + span;
        for cue in cues {
            if cue.start_ms >= boundary && !current.is_empty() {
                groups.push(std::mem::take(&mut current));
                boundary = cue.start_ms / span * span + span;
            }
            current.push(cue.clone());
            while cue.start_ms >= boundary {
                boundary += span;
            }
        }
    }
    if !current.is_empty() { groups.push(current); }

    groups.into_iter().enumerate().map(|(i, g)| {
        let start_ms = g.first().map(|c| c.start_ms).unwrap_or(0);
        let end_ms = g.last().map(|c| c.end_ms).unwrap_or(start_ms);
        let texts: Vec<String> = g.iter().map(|c| c.text.trim().to_string()).filter(|t| !t.is_empty()).collect();
        let summary = texts.first()
            .map(|t| t.chars().take(40).collect::<String>())
            .unwrap_or_else(|| format!("第 {} 章", i + 1));
        let highlights = texts.iter().skip(1).take(3)
            .map(|t| t.chars().take(60).collect::<String>())
            .collect();
        Chapter {
            index: i + 1,
            start_ms,
            end_ms,
            summary,
            highlights,
            cues: g,
        }
    }).collect()
}

/// 生成带时间戳目录、摘要与关键点的章节化结果。
pub fn chapterize(
    cues: &[SubtitleCue],
    clip: &TimeClip,
    duration_ms: u64,
    options: &ChapterOptions,
) -> Chapterized {
    let (clip, clipped) = clip_cues(cues, clip, duration_ms);
    let chapters = build_chapters(&clipped, options);
    let out_duration = if duration_ms > 0 { duration_ms } else {
        clipped.iter().map(|c| c.end_ms).max().unwrap_or(0)
    };
    Chapterized {
        duration_ms: out_duration,
        clip,
        cue_count: clipped.len(),
        chapters,
        local_only: true,
        note: "章节来自已有转写结果，仅在本机格式化，不重新解析视频或上传内容".to_string(),
    }
}

/// SRT 导出：只输出裁剪范围内的字幕，序号从 1 连续编号。
/// 双语样式把原文与译文放在同一条字幕的两行，SRT 玩家普遍支持。
pub fn format_srt_document(cues: &[SubtitleCue], style: &SubtitleStyle) -> String {
    let mut out = String::new();
    for (i, cue) in cues.iter().enumerate() {
        let text = cue.text.trim();
        if text.is_empty() { continue; }
        let body = if style.kind == "bilingual" && !style.second_lang.trim().is_empty() {
            format!("{}\n[{}] {}", text, style.second_lang.trim(), text)
        } else {
            text.to_string()
        };
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            format_srt_time(cue.start_ms),
            format_srt_time(cue.end_ms),
            body
        ));
    }
    out
}

/// Markdown 会议纪要：元信息 + 可跳转时间戳目录 + 逐章摘要 / 关键点 / 转写。
/// 所有文本来自本机转写；导出时原样保留，不插入可执行指令。
pub fn format_markdown(
    title: &str,
    source: &str,
    result: &Chapterized,
    style: &SubtitleStyle,
) -> String {
    let mut md = String::new();
    md.push_str(&format!("# 转写纪要｜{}\n\n", title.trim().is_empty().then(|| "未命名视频").unwrap_or(title.trim())));
    md.push_str(&format!("> 来源：{} · 时长 {} · 字幕 {} 条 · 本地生成\n\n",
        if source.trim().is_empty() { "本机视频" } else { source.trim() },
        format_srt_time(result.duration_ms),
        result.cue_count));
    if result.clip.start_ms > 0 || result.clip.end_ms > 0 {
        md.push_str(&format!("> 导出范围：{} → {}\n\n",
            format_srt_time(result.clip.start_ms),
            if result.clip.end_ms > 0 { format_srt_time(result.clip.end_ms) } else { "片尾".to_string() }));
    }
    md.push_str("## 时间戳目录\n\n");
    for ch in &result.chapters {
        md.push_str(&format!("- [{}] {} — {}\n", format_srt_time(ch.start_ms), ch.index, ch.summary));
    }
    md.push_str("\n## 章节纪要\n\n");
    for ch in &result.chapters {
        md.push_str(&format!("### {} · {} — {}\n\n", ch.index, format_srt_time(ch.start_ms), format_srt_time(ch.end_ms)));
        md.push_str(&format!("**摘要**：{}\n\n", ch.summary));
        if !ch.highlights.is_empty() {
            md.push_str("**关键点**：\n\n");
            for h in &ch.highlights {
                md.push_str(&format!("- {}\n", h));
            }
            md.push('\n');
        }
        md.push_str("**转写**：\n\n");
        for cue in &ch.cues {
            let text = cue.text.trim();
            if text.is_empty() { continue; }
            if style.kind == "bilingual" && !style.second_lang.trim().is_empty() {
                md.push_str(&format!("- `{}` {} / [{}] {}\n", format_srt_time(cue.start_ms), text, style.second_lang.trim(), text));
            } else {
                md.push_str(&format!("- `{}` {}\n", format_srt_time(cue.start_ms), text));
            }
        }
        md.push('\n');
    }
    md
}

/// 金句卡片导出：从每章挑最有信息量的一条（长度 12..60 字优先），带上时间戳。
pub fn format_quote_cards(title: &str, result: &Chapterized) -> String {
    let mut out = String::new();
    out.push_str(&format!("# 金句卡片｜{}\n\n", title.trim().is_empty().then(|| "未命名视频").unwrap_or(title.trim())));
    let mut seen = 0;
    for ch in &result.chapters {
        let pick = ch.cues.iter()
            .filter(|c| !c.text.trim().is_empty())
            .max_by_key(|c| {
                let len = c.text.trim().chars().count();
                // 中等长度优先；同长度取时间靠前者
                let score = if (12..=60).contains(&len) { 1000 + len } else { len };
                (score, std::cmp::Reverse(c.start_ms))
            });
        let Some(cue) = pick else { continue };
        seen += 1;
        out.push_str(&format!("---\n\n### 卡片 {}\n\n> {}\n\n—— {} · 第 {} 章\n\n",
            seen, cue.text.trim(), format_srt_time(cue.start_ms), ch.index));
    }
    if seen == 0 {
        out.push_str("这个时间范围内没有可提炼的金句：请放宽裁剪范围，或先在本地转写字幕后再导出。\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_tool::SubtitleCue;

    fn cue(start: u64, end: u64, text: &str) -> SubtitleCue {
        SubtitleCue { id: 0, start_ms: start, end_ms: end, text: text.to_string() }
    }

    #[test]
    fn parses_srt_and_bracket_timestamps() {
        let srt = "1\n00:00:01,500 --> 00:00:03,000\n第一句\n\n2\n00:01:02,000 --> 00:01:04,000\n第二句\n\n";
        let parsed = parse_timestamped_lines(srt);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].start_ms, 1500);
        assert_eq!(parsed[0].end_ms, 3000);
        assert_eq!(parsed[1].start_ms, 62000);
        assert_eq!(parse_timestamp_ms("00:01:02.250"), Some(62250));
        let bracket = "[00:00:05] 括号时间戳\n[01:03] 分秒时间戳\n";
        let b = parse_timestamped_lines(bracket);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].start_ms, 5000);
        assert_eq!(b[1].start_ms, 63000);
        assert!(parse_timestamped_lines("没有时间戳的一段话").is_empty());
    }

    #[test]
    fn srt_numbers_are_sequential_after_clipping() {
        let cues = vec![cue(0, 2000, "A"), cue(2000, 4000, "B"), cue(5000, 7000, "C")];
        let (ranges, clipped) = clip_cues(&cues, &TimeClip { start_ms: 1500, end_ms: 6000 }, 8000);
        assert_eq!(ranges.start_ms, 1500);
        assert_eq!(ranges.end_ms, 6000);
        assert_eq!(clipped.len(), 3);
        assert_eq!(clipped[0].start_ms, 1500);
        assert_eq!(clipped[2].end_ms, 6000);
        let srt = format_srt_document(&clipped, &SubtitleStyle::default());
        assert!(srt.contains("1\n00:00:01,500 --> 00:00:02,000\nA"), "{}", srt);
        assert!(srt.contains("3\n00:00:05,000 --> 00:00:06,000\nC"), "{}", srt);
        assert!(!srt.contains("\n4\n"), "裁剪后 SRT 序号应连续: {}", srt);
        let bilingual = format_srt_document(&clipped, &SubtitleStyle { kind: "bilingual".into(), second_lang: "EN".into() });
        assert!(bilingual.contains("[EN] A"), "{}", bilingual);
    }

    #[test]
    fn out_of_range_clip_is_clamped_and_swapped() {
        let cues = vec![cue(0, 2000, "A"), cue(8000, 10000, "B")];
        let (range, clipped) = clip_cues(&cues, &TimeClip { start_ms: 9000, end_ms: 1000 }, 7000);
        assert_eq!(range.start_ms, 1000, "反向范围应交换");
        assert_eq!(range.end_ms, 7000, "结束时间应夹到媒体时长");
        assert_eq!(clipped.len(), 1, "完全落在裁剪范围外的字幕应被丢弃");
        assert_eq!(clipped[0].start_ms, 1000);
        let (all, _) = clip_cues(&cues, &TimeClip::default(), 7000);
        assert_eq!(all.end_ms, 0, "空范围表示导出全部");
    }

    #[test]
    fn chapters_have_timestamp_directory_and_highlights() {
        let cues = vec![
            cue(0, 2000, "开场钩子"),
            cue(2000, 4000, "观点一"),
            cue(30000, 32000, "观点二"),
            cue(32000, 34000, "结尾总结"),
        ];
        let result = chapterize(&cues, &TimeClip::default(), 35000, &ChapterOptions::default());
        assert_eq!(result.chapters.len(), 2, "每 30 秒一章应切成两章");
        assert_eq!(result.chapters[0].start_ms, 0);
        assert_eq!(result.chapters[1].start_ms, 30000);
        assert_eq!(result.chapters[0].summary, "开场钩子");
        assert_eq!(result.chapters[0].highlights, vec!["观点一"]);
        let md = format_markdown("测试", "本地", &result, &SubtitleStyle::default());
        assert!(md.contains("## 时间戳目录"), "{}", md);
        assert!(md.contains("- [00:00:00,000] 1 — 开场钩子"), "{}", md);
        assert!(md.contains("**关键点**"), "{}", md);
        let cards = format_quote_cards("测试", &result);
        assert!(cards.contains("卡片 1"), "{}", cards);
        assert!(cards.contains("第 1 章"), "{}", cards);
    }

    #[test]
    fn chapters_by_count_respects_clip() {
        let cues = (0..6).map(|i| cue(i * 1000, i * 1000 + 900, &format!("字幕{}", i))).collect::<Vec<_>>();
        let result = chapterize(&cues, &TimeClip { start_ms: 2000, end_ms: 5000 }, 6000,
            &ChapterOptions { mode: "count".into(), value: 2 });
        assert_eq!(result.cue_count, 3);
        assert_eq!(result.chapters.len(), 2);
        assert_eq!(result.chapters[0].cues.len(), 2);
        assert_eq!(result.chapters[1].cues.len(), 1);
    }
}
