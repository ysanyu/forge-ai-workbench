//! 短视频「本地转写字幕」：纯本机 whisper 可执行文件调用 + SRT / VTT 生成。
//!
//! 设计约束（来自项目 CLAUDE.md 与自升级提示词）：
//! - 只调用本机可执行文件（用户在设置里填路径，或从 PATH 探测），绝不发云端 API；
//! - 长命令由 commands.rs 包 async + spawn_blocking，本模块全部是同步实现；
//! - 转写产物写入视频同目录，同名自动加序号，绝不覆盖 / 删除用户文件；
//! - 不把空白转写当成功：没有识别到字幕时明确报错，让用户输入路径或换模型重试。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// 一条字幕时间轴片段。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// 转写结果：字幕片段 + 使用的本地引擎 / 模型 + 输出文件。
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub engine: String,
    pub model: String,
    pub executable: String,
    pub duration_ms: u64,
    pub cues: Vec<Cue>,
    pub srt: String,
    pub vtt: String,
    pub local_only: bool,
    pub note: String,
}

/// 转写设置（前端可传入，也可留空用本机配置 / 默认值）。
#[derive(serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeOptions {
    pub executable: Option<String>,
    pub model: Option<String>,
    pub language: Option<String>,
}

/// SRT 毫秒时间 → `HH:MM:SS,mmm`。
pub fn srt_time(ms: u64) -> String {
    let h = ms / 3_600_000;
    let m = (ms % 3_600_000) / 60_000;
    let s = (ms % 60_000) / 1000;
    format!("{:02}:{:02}:{:02},{:03}", h, m, s, ms % 1000)
}

/// VTT 毫秒时间 → `HH:MM:SS.mmm`（不足 1 小时用 `MM:SS.mmm`）。
pub fn vtt_time(ms: u64) -> String {
    let h = ms / 3_600_000;
    let m = (ms % 3_600_000) / 60_000;
    let s = (ms % 60_000) / 1000;
    let milli = ms % 1000;
    if h == 0 {
        format!("{:02}:{:02}.{:03}", m, s, milli)
    } else {
        format!("{:02}:{:02}:{:02}.{:03}", h, m, s, milli)
    }
}

fn parse_time(raw: &str) -> Option<u64> {
    let t = raw.trim().replace('.', ",");
    let (hms, milli) = t.split_once(',')?;
    let parts: Vec<&str> = hms.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let parse = |s: &str| -> Option<u64> { s.trim().parse().ok() };
    let (h, m, s) = if parts.len() == 3 {
        (parse(parts[0])?, parse(parts[1])?, parse(parts[2])?)
    } else {
        (0, parse(parts[0])?, parse(parts[1])?)
    };
    let ms: u64 = milli.trim().parse().ok()?;
    if m > 59 || s > 59 || ms > 999 {
        return None;
    }
    Some(h * 3_600_000 + m * 60_000 + s * 1000 + ms)
}

/// 解析 SRT 或 WebVTT 文本为字幕片段；两种格式都允许，Whisper 各版本输出不一致。
pub fn parse_cues(text: &str) -> Vec<Cue> {
    let text = text.replace("\r\n", "\n").replace("\r", "\n");
    let mut out: Vec<Cue> = Vec::new();
    let blocks: Vec<&str> = text.split("\n\n").collect();
    for block in blocks {
        let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty())
            .filter(|l| !l.eq_ignore_ascii_case("WEBVTT"))
            .filter(|l| !l.starts_with("NOTE "))
            .collect();
        let Some(pos) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let (a, b) = lines[pos].split_once("-->").expect("position found");
        // VTT 的 --> 后可带位置元数据（align/position 等），只取时间戳部分。
        let b = b.split_whitespace().next().unwrap_or(b);
        let (Some(start), Some(end)) = (parse_time(a), parse_time(b)) else { continue };
        if end <= start { continue; }
        let body = lines[pos + 1..].join("\n").trim().to_string();
        if body.is_empty() { continue; }
        out.push(Cue { start_ms: start, end_ms: end, text: body });
    }
    out.sort_by_key(|c| (c.start_ms, c.end_ms));
    out
}

/// 生成 SRT 文档。序号从 1 连续，原文照抄（界面已做 HTML 转义）。
pub fn format_srt(cues: &[Cue]) -> String {
    let mut out = String::new();
    for (i, cue) in cues.iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1, srt_time(cue.start_ms), srt_time(cue.end_ms), cue.text.trim()
        ));
    }
    out
}

/// 生成 WebVTT 文档。
pub fn format_vtt(cues: &[Cue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for cue in cues {
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            vtt_time(cue.start_ms), vtt_time(cue.end_ms), cue.text.trim()
        ));
    }
    out
}

/// 在候选路径里找可执行文件；只认绝对路径或 PATH 上的名字，避免执行工作目录里的意外文件。
pub fn resolve_executable(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_absolute() && p.is_file() {
            return Some(p);
        }
    }
    for name in ["whisper", "mlx_whisper", "whisper-cpp", "faster-whisper"] {
        // 先查本机配置补充的 PATH，再查系统 PATH；path_ext 在 GUI 启动时已补全。
        if let Some(p) = crate::path_ext::candidate_paths(name).into_iter().next() {
            if p.is_file() { return Some(p); }
        }
        if let Ok(p) = which::which(name) {
            return Some(p);
        }
    }
    None
}

/// 判断可执行文件是否是 mlx_whisper 风格（参数用下划线、模型是 HuggingFace id）。
fn is_mlx(path: &Path) -> bool {
    path.file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase().contains("mlx"))
        .unwrap_or(false)
}

/// 给 whisper 追加参数；mlx 用 `--output-format` / `--output-name`，官方 CLI 用下划线。
fn push_args(cmd: &mut Command, wav: &Path, tmp: &Path, opts: &TranscribeOptions, mlx: bool) {
    cmd.arg(wav);
    let model = opts.model.as_deref().map(str::trim).filter(|s| !s.is_empty())
        .unwrap_or(if mlx { "mlx-community/whisper-small-fp16" } else { "small" });
    cmd.arg("--model").arg(model);
    if mlx {
        cmd.args(["--output-format", "srt"])
            .arg("--output-dir").arg(tmp)
            .args(["--output-name", "subtitle", "--verbose", "False"]);
        // 只在本机已有缓存模型时离线运行；没缓存时允许 whisper 自己下载模型，
        // 但绝不上传音频 / 文本（这是 whisper CLI 自身行为，不经过 Forge 云端）。
        if crate::video_tool::has_local_whisper_model() {
            cmd.env("HF_HUB_OFFLINE", "1");
        }
    } else {
        cmd.args(["--output_format", "srt"])
            .arg("--output_dir").arg(tmp)
            .args(["--output_name", "subtitle"]);
    }
    if let Some(lang) = opts.language.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("--language").arg(lang);
    }
}

/// 读取 Whisper 在 tmp 目录生成的 srt / vtt / json（兼容不同版本输出名）。
fn read_transcript(tmp: &Path, stdout: &[u8]) -> Option<String> {
    for name in ["subtitle.srt", "subtitle.vtt", "transcript.srt", "transcript.vtt", "out.srt", "out.vtt"] {
        if let Ok(text) = std::fs::read_to_string(tmp.join(name)) {
            if !text.trim().is_empty() { return Some(text); }
        }
    }
    let text = String::from_utf8_lossy(stdout);
    if text.contains("-->") { Some(text.to_string()) } else { None }
}

/// 把转写结果写到视频同目录；已有同名文件时自动加 -2 / -3，绝不覆盖。
pub fn write_export(media: &Path, cues: &[Cue], format: &str) -> Result<PathBuf, String> {
    let ext = match format.trim().to_ascii_lowercase().as_str() {
        "vtt" => "vtt",
        _ => "srt",
    };
    let stem = media.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "subtitle".to_string());
    let parent = media.parent().unwrap_or_else(|| Path::new("."));
    let mut target = parent.join(format!("{}.{}", stem, ext));
    let mut n = 2;
    while target.exists() {
        target = parent.join(format!("{}-{}.{}", stem, n, ext));
        n += 1;
    }
    let body = if ext == "vtt" { format_vtt(cues) } else { format_srt(cues) };
    std::fs::write(&target, body)
        .map_err(|e| format!("写入字幕文件失败：{}；请确认导出目录可写后重试。", e))?;
    Ok(target)
}

/// 在 `spawn_blocking` 线程里执行：用本机 ffmpeg 提取 16k 单声道 WAV，再调用 whisper。
pub fn transcribe(
    app: &tauri::AppHandle,
    path: &str,
    options: &TranscribeOptions,
) -> Result<Transcript, String> {
    let (_dir, canon) = crate::video_tool::resolve_history_media(path)?;
    let configured = options.executable.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| crate::config::load(app).tool_whisper_path.clone());
    let exe = resolve_executable(configured.as_deref()).ok_or_else(|| {
        "本机没有找到可用的本地 whisper。请到短视频工具「解析服务设置 → 本地转写」填写 whisper 可执行文件的绝对路径（例如 /opt/homebrew/bin/whisper），或把 whisper 加到 PATH 后重试；全程不调用云端 API。".to_string()
    })?;
    let ffmpeg = crate::video_tool::find_ffmpeg().ok_or_else(|| {
        "本机没有找到 ffmpeg，无法从视频提取音频。请安装 ffmpeg（brew install ffmpeg 或下载官方安装包）后重试。".to_string()
    })?;
    let tmp = std::env::temp_dir().join(format!("forge-whisper-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建本机临时转写目录失败：{}", e))?;
    let result = (|| -> Result<Transcript, String> {
        let ok = crate::video_tool::extract_audio_pub(&ffmpeg, &canon, &tmp)?;
        if !ok { return Err("没能从视频里提取音频：文件可能没有音轨，或 ffmpeg 读取失败。请换一个有声音的视频重试。".to_string()); }
        let wav = tmp.join("audio.wav");
        let mut cmd = Command::new(&exe);
        push_args(&mut cmd, &wav, &tmp, options, is_mlx(&exe));
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let out = crate::video_tool::run_cmd_with_timeout_pub(&mut cmd, Duration::from_secs(900), "本地语音转写")
            .map_err(|e| format!("本地转写失败：{}；请确认 whisper 路径与模型可用后重试。", e))?;
        if !out.status.success() {
            let tail: String = String::from_utf8_lossy(&out.stderr).chars().rev().take(300).collect::<String>().chars().rev().collect();
            return Err(format!("本机 whisper 转写出错：{}。请检查模型是否已下载、路径是否正确；音频没有离开本机。", tail.trim()));
        }
        let text = read_transcript(&tmp, &out.stdout).ok_or_else(|| {
            "本机 whisper 没有产出带时间戳的字幕。请换用支持 SRT 输出的 whisper 版本（whisper CLI / mlx_whisper），或在设置里指定模型后重试。".to_string()
        })?;
        let cues = parse_cues(&text);
        if cues.is_empty() {
            return Err("本机转写没有识别到语音，不能把空白当成功。请确认视频有清晰人声，或换用更大的本地模型后重试。".to_string());
        }
        let duration_ms = cues.last().map(|c| c.end_ms).unwrap_or(0);
        let model = options.model.as_deref().map(str::trim).filter(|s| !s.is_empty())
            .unwrap_or(if is_mlx(&exe) { "mlx-community/whisper-small-fp16" } else { "small" }).to_string();
        Ok(Transcript {
            engine: if is_mlx(&exe) { "mlx-whisper" } else { "whisper" }.to_string(),
            model,
            executable: exe.to_string_lossy().to_string(),
            duration_ms,
            srt: format_srt(&cues),
            vtt: format_vtt(&cues),
            cues,
            local_only: true,
            note: "本机 whisper 转写完成，音频与文本都没有上传".to_string(),
        })
    })();
    let _ = std::fs::remove_dir_all(&tmp); // 只删应用自己创建的临时目录
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_and_vtt_with_metadata() {
        let srt = "1\n00:00:01,500 --> 00:00:03,000\n第一句\n\n2\n00:01:02,000 --> 00:01:04,000 line:0\n第二句\n";
        let cues = parse_cues(srt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1500);
        assert_eq!(cues[1].end_ms, 64_000);
        let vtt = "WEBVTT\n\n00:00.500 --> 00:02.000\n你好\n";
        let cues = parse_cues(vtt);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start_ms, 500);
        assert_eq!(cues[0].end_ms, 2000);
    }

    #[test]
    fn rejects_broken_timestamps_and_empty_bodies() {
        let bad = "1\n00:00:05,000 --> 00:00:02,000\n倒流\n\n2\n00:00:03,000 --> 00:00:04,000\n\n";
        assert!(parse_cues(bad).is_empty());
        assert!(parse_cues("没有时间戳的文本").is_empty());
    }

    #[test]
    fn srt_and_vtt_stay_in_sync() {
        let cues = vec![
            Cue { start_ms: 500, end_ms: 2500, text: "第一行".into() },
            Cue { start_ms: 3_661_000, end_ms: 3_663_500, text: "第二行".into() },
        ];
        let srt = format_srt(&cues);
        assert!(srt.contains("1\n00:00:00,500 --> 00:00:02,500\n第一行"));
        assert!(srt.contains("2\n01:01:01,000 --> 01:01:03,500\n第二行"));
        let vtt = format_vtt(&cues);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("00:00.500 --> 00:02.500"));
        assert!(vtt.contains("01:01:01.000 --> 01:01:03.500"));
        assert_eq!(parse_cues(&srt), cues);
        assert_eq!(parse_cues(&vtt), cues);
    }

    #[test]
    fn export_never_overwrites_existing_file() {
        let dir = std::env::temp_dir().join(format!("forge-vtt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let media = dir.join("clip.mp4");
        std::fs::write(&media, "fake video").unwrap();
        let cues = vec![Cue { start_ms: 0, end_ms: 1000, text: "你好".into() }];
        let a = write_export(&media, &cues, "srt").unwrap();
        let b = write_export(&media, &cues, "srt").unwrap();
        assert!(a.ends_with("clip.srt"));
        assert!(b.ends_with("clip-2.srt"));
        assert_eq!(std::fs::read_to_string(&a).unwrap(), format_srt(&cues));
        let v = write_export(&media, &cues, "vtt").unwrap();
        assert!(v.ends_with("clip.vtt"));
        // 用户原视频保持原样
        assert_eq!(std::fs::read_to_string(&media).unwrap(), "fake video");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn resolve_executable_rejects_relative_configured_path() {
        // 本机配置填相对路径时必须忽略（回退到 PATH 探测），不能执行当前目录里的意外文件。
        // 这里只断言「不返回那个相对路径本身」，PATH 上恰好有同名命令不受影响。
        let found = resolve_executable(Some("./definitely-not-a-real-whisper-binary"));
        assert!(found.map(|p| p.to_string_lossy() != "./definitely-not-a-real-whisper-binary").unwrap_or(true));
    }
}
