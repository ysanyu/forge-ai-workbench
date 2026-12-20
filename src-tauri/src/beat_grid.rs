//! 短视频节拍网格：本地音频节拍分析 + 按拍切段 / 转场节奏模板。
//!
//! 全部计算只依赖本机解码出来的 PCM 数据，不联网、不上传音频、不需要任何付费 API Key。
//! 模块本身只做纯计算（便于单测）：波形分桶、能量包络、拍点检测、BPM 估算、按拍切段。
//! 真正的音频解码由 `video_tool::analyze_audio_beats` 调用本机 ffmpeg 完成。

use serde::{Deserialize, Serialize};

/// 波形轨道上的单个采样桶（用于前端 canvas 画波形）。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WaveformBucket {
    /// 桶起始时间（毫秒）
    pub start_ms: u64,
    /// 桶结束时间（毫秒）
    pub end_ms: u64,
    /// 0..=1 的归一化振幅
    pub amplitude: f64,
}

/// 一个检测到的拍点。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BeatMark {
    /// 拍点时间（毫秒）
    pub time_ms: u64,
    /// 第几拍（从 1 开始）
    pub index: u64,
    /// 是否落在小节第一拍（每 4 拍一个强拍）
    pub downbeat: bool,
}

/// 按拍切出来的一段（含起止时间，供前端逐段预览）。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BeatSegment {
    pub index: u64,
    pub start_ms: u64,
    pub end_ms: u64,
    pub duration_ms: u64,
    /// 该段覆盖的拍序号范围，如 "1-4"
    pub beat_range: String,
    /// keep | cut
    pub action: String,
}

/// 本地节拍分析完整结果。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BeatAnalysis {
    pub path: String,
    pub duration_ms: u64,
    pub bpm: f64,
    pub beat_count: usize,
    pub beats: Vec<BeatMark>,
    pub waveform: Vec<WaveformBucket>,
    pub local_only: bool,
    pub note: String,
    /// 节拍强度 0..=1（拍点能量相对全局均值），低于阈值时前端提示降级
    pub beat_strength: f64,
    /// 弱节拍 / 无人声时的降级提示（空串表示可靠）
    pub degradation_note: String,
}

/// 切段清单 + 转场节奏模板（导出时写到本地 JSON）。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BeatExport {
    pub source_path: String,
    pub output_dir: String,
    pub manifest_path: String,
    pub template_path: String,
    pub bpm: f64,
    pub beats_per_segment: u64,
    pub segment_count: usize,
    pub kept_count: usize,
    pub kept_ms: u64,
    pub segments: Vec<BeatSegment>,
    /// 转场节奏模板：每 N 拍一个切点、强拍落点、建议转场时长
    pub transition_template: serde_json::Value,
    pub local_only: bool,
    pub note: String,
    /// 剪辑点列表（按拍吸附后的 boundary，用户可逐条增删）
    pub cut_points: Vec<CutPoint>,
    /// 剪辑点 SRT 清单（本地路径，可导入剪辑软件作为时间标记）
    pub srt_path: String,
    /// FFmpeg 剪辑清单（本地路径，含 select / concat 命令与逐段说明）
    pub ffmpeg_manifest_path: String,
    /// 弱节拍 / 无人声降级提示（空串表示节拍可靠）
    pub degradation_note: String,
}

/// 一个剪辑点：时间来自拍点，同时保留拍序号，"按拍吸附"可复查。
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CutPoint {
    /// 拍序号（从 1 开始）
    pub beat_index: u64,
    pub time_ms: u64,
    /// 起剪点 / 落剪点（首拍为起点，其余为落点）
    pub kind: String,
}

/// 把已有片段边界吸附到最近的拍点：边界与拍点距离 <= 半个拍间隔时移动过去。
/// 传入的 `boundaries` 含首尾（0 与 duration），首尾保持不动；返回去重后的升序边界。
pub fn snap_boundaries_to_beats(boundaries: &[u64], beats: &[u64], bpm: f64) -> Vec<u64> {
    if beats.is_empty() {
        return boundaries.to_vec();
    }
    let beat_ms = if bpm >= 60.0 && bpm <= 200.0 { 60_000.0 / bpm } else { 500.0 };
    let tolerance = (beat_ms / 2.0).round() as u64;
    let mut out: Vec<u64> = boundaries.iter().map(|b| {
        let nearest = beats.iter().min_by_key(|t| t.abs_diff(*b)).copied().unwrap_or(*b);
        if nearest.abs_diff(*b) <= tolerance { nearest } else { *b }
    }).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// 把拍点序号列表转成剪辑点（自动忽略首拍与越界值）。
pub fn cut_points_from_indices(beats: &[u64], indices: &[usize]) -> Vec<CutPoint> {
    let mut out: Vec<CutPoint> = indices.iter().filter(|&&i| i > 0).filter_map(|&i| {
        beats.get(i).map(|t| CutPoint {
            beat_index: i as u64 + 1,
            time_ms: *t,
            kind: "end".to_string(),
        })
    }).collect();
    out.sort_by_key(|p| p.time_ms);
    out.dedup_by_key(|p| p.time_ms);
    out
}

/// 生成剪辑点 SRT 文本（SRT 无法表达"剪除"，用注释行写明动作）。
pub fn build_cut_points_srt(cut_points: &[CutPoint]) -> String {
    let mut out = String::new();
    if cut_points.is_empty() {
        out.push_str("1\n00:00:00,000 --> 00:00:00,000\n未设置剪辑点（按每 N 拍自动切段）\n\n");
        return out;
    }
    for (i, cp) in cut_points.iter().enumerate() {
        let h = cp.time_ms / 3_600_000;
        let m = (cp.time_ms % 3_600_000) / 60_000;
        let s = (cp.time_ms % 60_000) / 1000;
        let ms = cp.time_ms % 1000;
        let t = format!("{:02}:{:02}:{:02},{:03}", h, m, s, ms);
        out.push_str(&format!("{}\n{} --> {}\n剪辑点 {} · 第 {} 拍 · {}\n\n", i + 1, t, t, i + 1, cp.beat_index, cp.kind));
    }
    out
}

/// 生成 FFmpeg 清单 JSON（含 select / concat 命令与逐段说明）。
pub fn build_ffmpeg_manifest(
    source: &str,
    bpm: f64,
    segments: &[BeatSegment],
    cut_points: &[CutPoint],
    filter: &str,
    command: &str,
) -> serde_json::Value {
    serde_json::json!({
        "localOnly": true,
        "sourcePath": source,
        "bpm": bpm,
        "command": command,
        "filter": filter,
        "segments": segments,
        "cutPoints": cut_points,
        "note": "本机运行命令即可导出；Forge 不自动执行、不修改源视频",
    })
}

/// 依据节拍可靠度给出降级提示；弱节拍 / 无人声时明确告诉用户可手动给 BPM 提示。
pub fn degradation_note(strength: f64, beat_count: usize, hinted: bool) -> String {
    if beat_count < 4 {
        return "节拍信号很弱（拍点不足 4 个），已按常规间隔给出参考网格；如知道歌曲 BPM 请填「BPM 提示」后重新分析。".to_string();
    }
    if strength < 0.08 && !hinted {
        return "音频节拍不明显（可能无人声 / 弱节拍 / 环境音），拍点仅供参考；建议填写 BPM 提示后重新分析，或手动添加剪辑点。".to_string();
    }
    String::new()
}

/// 把 PCM 样本（i16，单声道）按时间分桶成波形振幅。
/// `bucket_count` 为期望桶数；振幅取每桶绝对值的最大值并归一化到 0..=1。
pub fn build_waveform(samples: &[i16], sample_rate: u32, duration_ms: u64, bucket_count: usize) -> Vec<WaveformBucket> {
    if bucket_count == 0 || duration_ms == 0 {
        return Vec::new();
    }
    let sr = sample_rate.max(1) as u64;
    let mut out = Vec::with_capacity(bucket_count);
    let bucket_ms = duration_ms as f64 / bucket_count as f64;
    for i in 0..bucket_count {
        let start_ms = (i as f64 * bucket_ms).round() as u64;
        let end_ms = ((i + 1) as f64 * bucket_ms).round() as u64;
        let from = (start_ms as u128 * sr as u128 / 1000) as usize;
        let to = ((end_ms as u128 * sr as u128 / 1000) as usize).min(samples.len());
        let peak = if from < to {
            samples[from..to].iter().map(|s| s.unsigned_abs() as u32).max().unwrap_or(0)
        } else {
            0
        };
        out.push(WaveformBucket {
            start_ms,
            end_ms,
            amplitude: (peak as f64 / i16::MAX as f64).clamp(0.0, 1.0),
        });
    }
    out
}

/// 用短时能量包络 + 自相关估算 BPM。
///
/// `energy` 为每个能量帧的 RMS（已归一化），`frame_ms` 为帧间隔毫秒。
/// 返回估算出的 BPM（60..=200）；能量不足时返回 0.0。
pub fn estimate_bpm(energy: &[f64], frame_ms: u64) -> f64 {
    if energy.len() < 8 || frame_ms == 0 {
        return 0.0;
    }
    let mean = energy.iter().sum::<f64>() / energy.len() as f64;
    if mean <= 1e-6 {
        return 0.0;
    }
    let centered: Vec<f64> = energy.iter().map(|e| e - mean).collect();
    // 60..200 BPM 对应的帧滞后范围
    let min_lag = ((60_000.0 / 200.0) / frame_ms as f64).round().max(2.0) as usize;
    let max_lag = ((60_000.0 / 60.0) / frame_ms as f64).round() as usize;
    let mut best_lag = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    for lag in min_lag..=max_lag.min(centered.len() - 1) {
        let mut dot = 0.0;
        let mut norm = 0.0;
        for i in lag..centered.len() {
            dot += centered[i] * centered[i - lag];
            norm += centered[i - lag] * centered[i - lag];
        }
        if norm <= 1e-9 {
            continue;
        }
        let score = dot / norm;
        if score > best_score {
            best_score = score;
            best_lag = lag;
        }
    }
    if best_lag == 0 || best_score <= 0.02 {
        return 0.0;
    }
    let bpm = 60_000.0 / (best_lag as f64 * frame_ms as f64);
    if bpm < 60.0 || bpm > 200.0 {
        0.0
    } else {
        (bpm * 10.0).round() / 10.0
    }
}

/// 按给定 BPM 从能量包络里定位拍点。
///
/// 通过对拍相位网格做局部搜索，把相位对准能量最强的位置，输出误差通常 < 一个能量帧。
/// `fallback_bpm` 为 0 时使用默认 120。
pub fn detect_beats(energy: &[f64], frame_ms: u64, duration_ms: u64, fallback_bpm: f64) -> Vec<u64> {
    if energy.is_empty() || frame_ms == 0 || duration_ms == 0 {
        return Vec::new();
    }
    let mut bpm = if fallback_bpm >= 60.0 && fallback_bpm <= 200.0 {
        fallback_bpm
    } else {
        120.0
    };
    // 用户显式给了 BPM 提示（60..200）时以其为准，只做相位对齐；自相关仅在没有提示时估算。
    // 否则用户填 120 会被自相关估算出的 60/240 附近值覆盖，切段连同拍点一起错位。
    let has_hint = fallback_bpm >= 60.0 && fallback_bpm <= 200.0;
    if !has_hint {
        let autocorr = estimate_bpm(energy, frame_ms);
        if autocorr > 0.0 {
            let target = energy.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let score = |b: f64| -> f64 {
                let interval = 60_000.0 / b;
                let mut sum = 0.0;
                let mut n = 0usize;
                let mut t = 0.0;
                while t < duration_ms as f64 {
                    let idx = (t / frame_ms as f64).round() as usize;
                    if idx < energy.len() {
                        sum += energy[idx];
                        n += 1;
                    }
                    t += interval;
                }
                if n == 0 { 0.0 } else { sum / n as f64 / target.max(1e-6) }
            };
            let candidates = [autocorr / 2.0, autocorr, autocorr * 2.0];
            bpm = candidates
                .into_iter()
                .filter(|b| *b >= 60.0 && *b <= 200.0)
                .max_by(|a, b| score(*a).partial_cmp(&score(*b)).unwrap_or(std::cmp::Ordering::Equal))
                .unwrap_or(autocorr);
        }
    }
    let beat_ms = 60_000.0 / bpm;
    // 在半个拍间隔内搜索最优相位偏移（以能量帧为单位）
    let window = ((beat_ms / 2.0) / frame_ms as f64).round().max(1.0) as usize;
    let mut best_offset = 0usize;
    let mut best_sum = f64::NEG_INFINITY;
    for offset in 0..=window {
        let mut sum = 0.0;
        let mut t = offset as f64 * frame_ms as f64;
        while t < duration_ms as f64 {
            let idx = (t / frame_ms as f64).round() as usize;
            if idx < energy.len() {
                sum += energy[idx];
            }
            t += beat_ms;
        }
        if sum > best_sum {
            best_sum = sum;
            best_offset = offset;
        }
    }
    let mut out = Vec::new();
    let mut t = best_offset as f64 * frame_ms as f64;
    while t < duration_ms as f64 {
        out.push((t.round() as u64).min(duration_ms));
        t += beat_ms;
    }
    out
}

/// 把拍点转成带序号与强拍标记的 BeatMark 列表。
pub fn to_beat_marks(beats: &[u64]) -> Vec<BeatMark> {
    beats.iter().enumerate().map(|(i, t)| BeatMark {
        time_ms: *t,
        index: (i + 1) as u64,
        downbeat: i % 4 == 0,
    }).collect()
}

/// 按固定拍数切段。返回按拍边界切出来的连续片段（覆盖 0..duration）。
pub fn slice_by_beats(duration_ms: u64, beats: &[u64], beats_per_segment: u64) -> Vec<BeatSegment> {
    let n = beats_per_segment.max(1);
    // 用拍序号切段：第 0 拍（时间 0）为起点，每 n 拍取一个边界。
    // 例：beats=[0,500,...,7500], dur=8000, n=4 → 边界 [0,2000,4000,6000,8000] → 4 段。
    let mut boundaries: Vec<u64> = Vec::new();
    let mut k = 0usize;
    while k < beats.len() {
        boundaries.push(beats[k].min(duration_ms));
        k += n as usize;
    }
    boundaries.push(duration_ms);
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries.retain(|t| *t <= duration_ms);
    let mut out = Vec::new();
    for (i, w) in boundaries.windows(2).enumerate() {
        if w[1] > w[0] {
            let first = i as u64 * n + 1;
            out.push(BeatSegment {
                index: out.len() as u64 + 1,
                start_ms: w[0],
                end_ms: w[1],
                duration_ms: w[1] - w[0],
                beat_range: format!("{}-{}", first, first + n - 1),
                action: "keep".to_string(),
            });
        }
    }
    out
}

/// 把用户选中的拍点映射为「需要剪除的段序号」：选第 k 拍（从 0 计）→ 剪除第 k/n 段。
pub fn cut_indices_to_segment_indices(cut_indices: &[usize], beats_per_segment: u64) -> Vec<usize> {
    let n = beats_per_segment.max(1) as usize;
    let mut out: Vec<usize> = cut_indices.iter().map(|i| i / n).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// 把用户标记剪除的段同步到切段清单（按 index 匹配）。
pub fn apply_segment_actions(mut segments: Vec<BeatSegment>, cut_indices: &[usize]) -> Vec<BeatSegment> {
    for seg in &mut segments {
        if cut_indices.contains(&((seg.index - 1) as usize)) {
            seg.action = "cut".to_string();
        }
    }
    segments
}

/// 从任意边界列表生成切段（0..duration， action 默认 keep，拍序号范围留空）。
pub fn segments_from_boundaries(duration_ms: u64, boundaries: &[u64]) -> Vec<BeatSegment> {
    let mut marks: Vec<u64> = vec![0];
    marks.extend(boundaries.iter().copied().filter(|t| *t > 0 && *t < duration_ms));
    marks.push(duration_ms);
    marks.sort_unstable();
    marks.dedup();
    let mut out = Vec::new();
    for w in marks.windows(2) {
        if w[1] > w[0] {
            out.push(BeatSegment {
                index: out.len() as u64 + 1,
                start_ms: w[0],
                end_ms: w[1],
                duration_ms: w[1] - w[0],
                beat_range: String::new(),
                action: "keep".to_string(),
            });
        }
    }
    out
}

/// 用户点击拍点作为切点时，把该时间插入分段边界（重新按边界切分）。
pub fn segments_from_cut_points(duration_ms: u64, beats: &[u64], cut_indices: &[usize]) -> Vec<BeatSegment> {
    let marks = cut_indices.iter().filter_map(|i| beats.get(*i).copied()).collect::<Vec<_>>();
    segments_from_boundaries(duration_ms, &marks)
}

/// 生成转场节奏模板（切点间隔 = beats_per_segment 拍，强拍落点 = 第 1 拍）。
pub fn transition_template(bpm: f64, beats_per_segment: u64, segment_count: usize) -> serde_json::Value {
    let beat_ms = if bpm > 0.0 { 60_000.0 / bpm } else { 0.0 };
    serde_json::json!({
        "kind": "beat-grid",
        "bpm": bpm,
        "beatsPerSegment": beats_per_segment,
        "beatDurationMs": (beat_ms.round() as u64),
        "segmentDurationMs": ((beat_ms * beats_per_segment as f64).round() as u64),
        "transitionAt": "downbeat",
        "transitionDurationMs": (beat_ms * 0.15).round() as u64,
        "segmentCount": segment_count,
        "localOnly": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 生成固定 BPM 的合成音频（每拍一个短促脉冲），用于端到端节拍检测断言。
    fn synth_pulse_audio(bpm: f64, duration_ms: u64, sample_rate: u32) -> Vec<i16> {
        let n = (duration_ms as u64 * sample_rate as u64 / 1000) as usize;
        let mut samples = vec![0i16; n];
        let beat_ms = 60_000.0 / bpm;
        let mut t = 0.0;
        while t < duration_ms as f64 {
            let start = (t / 1000.0 * sample_rate as f64) as usize;
            let pulse = ((0.04 * sample_rate as f64) as usize).max(1);
            for s in samples.iter_mut().skip(start).take(pulse) {
                *s = 20_000;
            }
            t += beat_ms;
        }
        samples
    }

    fn energy_envelope(samples: &[i16], sample_rate: u32, frame_ms: u64) -> Vec<f64> {
        let frame = (frame_ms as u64 * sample_rate as u64 / 1000) as usize;
        let mut out = Vec::new();
        for chunk in samples.chunks(frame.max(1)) {
            let sum: f64 = chunk.iter().map(|s| (*s as f64 / i16::MAX as f64).powi(2)).sum();
            out.push((sum / chunk.len().max(1) as f64).sqrt());
        }
        out
    }

    #[test]
    fn waveform_buckets_cover_duration_and_normalize() {
        let samples = vec![i16::MAX, 0, -i16::MAX, 0];
        let w = build_waveform(&samples, 1000, 4000, 4);
        assert_eq!(w.len(), 4);
        assert_eq!(w[0].start_ms, 0);
        assert_eq!(w[3].end_ms, 4000);
        assert_eq!(w[0].amplitude, 1.0);
        assert!(w.iter().all(|b| (0.0..=1.0).contains(&b.amplitude)));
    }

    #[test]
    fn detects_bpm_from_fixed_bpm_audio_fixture() {
        let bpm = 120.0;
        let dur = 8000;
        let sr = 8000;
        let samples = synth_pulse_audio(bpm, dur, sr);
        let energy = energy_envelope(&samples, sr, 25);
        let estimated = estimate_bpm(&energy, 25);
        assert!(estimated > 0.0, "应能从固定 BPM 音频估算出 BPM");
        assert!((estimated - bpm).abs() < 6.0, "BPM 误差过大：{} vs {}", estimated, bpm);
    }

    #[test]
    fn beat_points_within_50ms_for_fixed_bpm_fixture() {
        let bpm = 120.0;
        let dur = 8000;
        let sr = 16_000;
        let samples = synth_pulse_audio(bpm, dur, sr);
        let frame_ms = 20;
        let energy = energy_envelope(&samples, sr, frame_ms);
        let expected_bpm = 60_000.0 / bpm; // 500ms 一拍
        let beats = detect_beats(&energy, frame_ms, dur, expected_bpm);
        assert!(beats.len() >= 14, "8 秒 120BPM 应有约 16 拍，实际 {}", beats.len());
        // 用固定 BPM 生成的脉冲起点（0ms 起），逐拍断言误差 < 50ms
        for (i, t) in beats.iter().enumerate().take(12) {
            let expected = (i as f64 * expected_bpm).round() as u64;
            let err = t.abs_diff(expected) as i64;
            assert!(err < 50, "第 {} 拍误差 {}ms 超过 50ms（{} vs {}）", i + 1, err, t, expected);
        }
        let marks = to_beat_marks(&beats);
        assert!(marks[0].downbeat, "第一拍应是强拍");
        assert!(!marks[1].downbeat, "第二拍不应是强拍");
    }

    #[test]
    fn slices_by_beats_produces_expected_segment_count() {
        let duration = 8000;
        let beats: Vec<u64> = (0..16).map(|i| i * 500).collect();
        let segs = slice_by_beats(duration, &beats, 4);
        assert_eq!(segs.len(), 4, "16 拍按每 4 拍一段应切成 4 段");
        assert_eq!(segs[0].start_ms, 0);
        assert_eq!(segs[0].end_ms, 2000);
        assert_eq!(segs.last().unwrap().end_ms, duration);
        assert!(segs.iter().all(|s| s.action == "keep"));
        assert_eq!(segs[0].beat_range, "1-4");

        let marked = apply_segment_actions(segs, &[1]);
        assert_eq!(marked[1].action, "cut", "第 2 段应标记为剪除");
        assert_eq!(marked[0].action, "keep");
    }

    #[test]
    fn custom_cut_points_create_segments_at_beat_boundaries() {
        let duration = 6000;
        let beats: Vec<u64> = (0..12).map(|i| i * 500).collect();
        let segs = segments_from_cut_points(duration, &beats, &[0, 4, 8]);
        assert_eq!(segs.len(), 3, "选 0/4/8 三拍为切点应得到 3 段");
        assert_eq!(segs[0].start_ms, 0);
        assert_eq!(segs[0].end_ms, 2000);
        assert_eq!(segs[2].end_ms, 6000);
    }

    #[test]
    fn transition_template_reflects_beat_grid() {
        let t = transition_template(120.0, 4, 4);
        assert_eq!(t["kind"], "beat-grid");
        assert_eq!(t["bpm"], 120.0);
        assert_eq!(t["segmentDurationMs"], 2000);
        assert_eq!(t["beatsPerSegment"], 4);
        assert_eq!(t["segmentCount"], 4);
    }

    #[test]
    fn beat_cut_points_map_to_segment_indices() {
        // 选第 5 拍（0-based 4）、n=4 → 剪除第 2 段（0-based 1）
        assert_eq!(cut_indices_to_segment_indices(&[4], 4), vec![1]);
        assert_eq!(cut_indices_to_segment_indices(&[0, 3, 4, 8], 4), vec![0, 1, 2]);
        assert!(cut_indices_to_segment_indices(&[], 4).is_empty());
    }

    #[test]
    fn explicit_bpm_hint_wins_over_autocorrelation() {
        // 120 BPM 合成音频，自相关锁定 120；显式给 90 BPM 时拍点必须按 90 BPM 的 666.7ms 间隔。
        let bpm = 120.0;
        let dur = 8000;
        let sr = 16_000;
        let samples = synth_pulse_audio(bpm, dur, sr);
        let frame_ms = 20;
        let energy = energy_envelope(&samples, sr, frame_ms);
        let beats = detect_beats(&energy, frame_ms, dur, 90.0);
        assert!(beats.len() >= 11, "8 秒 90BPM 应有约 12 拍，实际 {}", beats.len());
        let expected_interval = 60_000.0 / 90.0;
        for (i, t) in beats.iter().enumerate().take(10) {
            let expected = (i as f64 * expected_interval).round() as u64;
            assert!(t.abs_diff(expected) < 50, "显式 BPM 提示未生效：第 {} 拍 {} vs {}", i + 1, t, expected);
        }
    }

    #[test]
    fn bpm_hint_out_of_range_falls_back_to_autocorrelation() {
        // 500 是拍间隔（毫秒）而非 BPM，超出 60..200 应忽略，按 120 BPM 检测。
        let bpm = 120.0;
        let dur = 8000;
        let sr = 16_000;
        let samples = synth_pulse_audio(bpm, dur, sr);
        let frame_ms = 20;
        let energy = energy_envelope(&samples, sr, frame_ms);
        let beats = detect_beats(&energy, frame_ms, dur, 500.0);
        let expected_interval = 60_000.0 / bpm;
        for (i, t) in beats.iter().enumerate().take(10) {
            assert!(t.abs_diff((i as f64 * expected_interval).round() as u64) < 50,
                "超出范围的提示应回退到自相关：第 {} 拍 {}", i + 1, t);
        }
    }

    #[test]
    fn snaps_nearby_boundaries_to_beat_grid() {
        let beats: Vec<u64> = (0..16).map(|i| i * 500).collect();
        // 1980ms 距 2000ms 拍点仅 20ms（< 半个拍间隔 250ms），应吸附；
        // 6200ms 距 6000ms 200ms 也应吸附；3200ms 距 3000/3500 均 200ms，吸附到最近者。
        let snapped = snap_boundaries_to_beats(&[0, 1980, 3200, 6200, 8000], &beats, 120.0);
        assert_eq!(snapped, vec![0, 2000, 3000, 6000, 8000]);
        // 拍点全覆盖时任意时间都在半拍内，一定有最近拍点；无拍点时保持原边界。
        let no_beats = snap_boundaries_to_beats(&[0, 3275, 8000], &[], 120.0);
        assert_eq!(no_beats, vec![0, 3275, 8000]);
    }

    #[test]
    fn cut_points_from_indices_skip_first_beat_and_dedupe() {
        let beats: Vec<u64> = (0..12).map(|i| i * 500).collect();
        let points = cut_points_from_indices(&beats, &[0, 4, 4, 8, 99]);
        assert_eq!(points.len(), 2, "首拍跳过、重复拍去重、越界忽略");
        assert_eq!(points[0].beat_index, 5);
        assert_eq!(points[0].time_ms, 2000);
        assert_eq!(points[0].kind, "end");
        assert_eq!(points[1].beat_index, 9);
    }

    #[test]
    fn weak_beat_and_short_audio_get_degradation_notes() {
        assert!(degradation_note(0.02, 12, false).contains("弱节拍"));
        assert!(degradation_note(0.5, 2, false).contains("拍点不足"));
        assert_eq!(degradation_note(0.5, 12, false), "");
        // 用户显式给了 BPM 时不再重复提示"填 BPM 提示"
        assert_eq!(degradation_note(0.02, 12, true), "");
    }

    #[test]
    fn cut_points_srt_uses_srt_timestamps_and_actions() {
        let beats: Vec<u64> = (0..12).map(|i| i * 500).collect();
        let points = cut_points_from_indices(&beats, &[4, 8]);
        let srt = build_cut_points_srt(&points);
        assert!(srt.contains("00:00:02,000 --> 00:00:02,000"), "{}", srt);
        assert!(srt.contains("00:00:04,000 --> 00:00:04,000"), "{}", srt);
        assert!(srt.contains("剪辑点 1 · 第 5 拍"), "{}", srt);
        assert!(build_cut_points_srt(&[]).contains("未设置剪辑点"));
    }

    #[test]
    fn ffmpeg_manifest_carries_command_and_segments() {
        let segs = slice_by_beats(8000, &(0..16).map(|i| i * 500).collect::<Vec<_>>(), 4);
        let points = cut_points_from_indices(&(0..16).map(|i| i * 500).collect::<Vec<_>>(), &[4]);
        let manifest = build_ffmpeg_manifest("/tmp/a.mp4", 120.0, &segs, &points,
            "[0:v]trim=start=0:end=2[vout]", "ffmpeg -i a.mp4 out.mp4");
        assert_eq!(manifest["sourcePath"], "/tmp/a.mp4");
        assert_eq!(manifest["bpm"], 120.0);
        assert_eq!(manifest["segments"].as_array().unwrap().len(), 4);
        assert_eq!(manifest["cutPoints"].as_array().unwrap().len(), 1);
        assert_eq!(manifest["localOnly"], true);
    }
}
