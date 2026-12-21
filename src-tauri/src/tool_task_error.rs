//! 工具任务结构化错误码与一键诊断报告（v2.33.98）。
//!
//! 短视频 / Blender / Sculta / UP 主 / 嗅探共用这里的错误码：
//! `E_FFMPEG_MISSING` / `E_TIMEOUT` / `E_PROCESS_SPAWN` / `E_CANCELLED` /
//! `E_PERMISSION` / `E_NETWORK` / `E_PARSE` / `E_UNKNOWN`。
//! 每个错误码都带「哪里错了 + 用户下一步能做什么」的人话建议；
//! 诊断报告把同一 taskId 的事件时间线、错误码与最近日志拼成一份可复制文本。
//!
//! 本模块只做纯计算，不碰 AppHandle、不联网、不删文件，便于单测覆盖。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 结构化工具错误码。序列化为前端可直接显示的 `E_*` 字符串。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolErrorCode {
    #[serde(rename = "E_FFMPEG_MISSING")]
    FfmpegMissing,
    #[serde(rename = "E_DEPENDENCY_MISSING")]
    DependencyMissing,
    #[serde(rename = "E_TIMEOUT")]
    Timeout,
    #[serde(rename = "E_PROCESS_SPAWN")]
    ProcessSpawn,
    #[serde(rename = "E_CANCELLED")]
    Cancelled,
    #[serde(rename = "E_PERMISSION")]
    Permission,
    #[serde(rename = "E_NETWORK")]
    Network,
    #[serde(rename = "E_PARSE")]
    Parse,
    #[serde(rename = "E_STALE_AFTER_RESTART")]
    StaleAfterRestart,
    #[serde(rename = "E_UNKNOWN")]
    Unknown,
}

impl ToolErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FfmpegMissing => "E_FFMPEG_MISSING",
            Self::DependencyMissing => "E_DEPENDENCY_MISSING",
            Self::Timeout => "E_TIMEOUT",
            Self::ProcessSpawn => "E_PROCESS_SPAWN",
            Self::Cancelled => "E_CANCELLED",
            Self::Permission => "E_PERMISSION",
            Self::Network => "E_NETWORK",
            Self::Parse => "E_PARSE",
            Self::StaleAfterRestart => "E_STALE_AFTER_RESTART",
            Self::Unknown => "E_UNKNOWN",
        }
    }

    /// 错误码对应的人话标题。
    pub fn title(self) -> &'static str {
        match self {
            Self::FfmpegMissing => "缺少 ffmpeg",
            Self::DependencyMissing => "缺少本地依赖",
            Self::Timeout => "任务超时",
            Self::ProcessSpawn => "进程启动失败",
            Self::Cancelled => "任务已取消",
            Self::Permission => "权限不足",
            Self::Network => "网络或接口异常",
            Self::Parse => "解析失败",
            Self::StaleAfterRestart => "应用退出导致任务中断",
            Self::Unknown => "任务失败",
        }
    }

    /// 用户下一步能做什么：装依赖、改设置、重试、看日志等。
    pub fn suggestion(self) -> &'static str {
        match self {
            Self::FfmpegMissing => "本机没有检测到 ffmpeg。macOS 执行 brew install ffmpeg，Windows 执行 winget install ffmpeg，装好后重试；已有的文件不会被删除。",
            Self::DependencyMissing => "缺少提示中的本机工具或依赖（例如 Blender / Sculta / Node.js / Claude CLI），安装后重试；已有的文件不会被删除。",
            Self::Timeout => "外部命令或模型响应超过设定的时间。请稍后重试、简化任务，或在设置里检查网络 / 模型配置；已产生的部分产物仍保留。",
            Self::ProcessSpawn => "无法启动本机工具进程。请确认工具已安装、可执行文件路径正确、系统未拦截；可点「诊断信息」复制完整日志后重试。",
            Self::Cancelled => "任务被用户取消；已产生的部分产物保留，需要的话可点「一键重试」重新运行。",
            Self::Permission => "检查文件 / 目录权限或系统隐私授权（例如屏幕录制、自动化权限）后再重试。",
            Self::Network => "检查网络连接、代理或 API Key 是否有效，稍后重试。",
            Self::Parse => "返回内容或输入格式不符合预期：检查输入链接 / 文件是否有效，必要时换一个更明确的描述后重试。",
            Self::StaleAfterRestart => "上次运行被应用退出中断，已保留产生的结果与阶段进度。打开对应工具页点「一键重试」，或在任务中心复制诊断后重新发起。",
            Self::Unknown => "可点「诊断信息」复制事件时间线与最近日志查看详情，或直接点「一键重试」再跑一次。",
        }
    }
}

/// 从 `[E_XXX] 标题：正文` 的装饰文本里提取结构化错误码与去掉前缀的正文。
/// 没有前缀时返回 (None, 原文)，让调用方继续按关键词推断。
pub fn strip_code(raw: &str) -> (Option<ToolErrorCode>, String) {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') {
        return (None, trimmed.to_string());
    }
    let Some(end) = trimmed.find(']') else { return (None, trimmed.to_string()) };
    let code_text = &trimmed[1..end];
    let code = match code_text {
        "E_FFMPEG_MISSING" => Some(ToolErrorCode::FfmpegMissing),
        "E_DEPENDENCY_MISSING" => Some(ToolErrorCode::DependencyMissing),
        "E_TIMEOUT" => Some(ToolErrorCode::Timeout),
        "E_PROCESS_SPAWN" => Some(ToolErrorCode::ProcessSpawn),
        "E_CANCELLED" => Some(ToolErrorCode::Cancelled),
        "E_PERMISSION" => Some(ToolErrorCode::Permission),
        "E_NETWORK" => Some(ToolErrorCode::Network),
        "E_PARSE" => Some(ToolErrorCode::Parse),
        "E_STALE_AFTER_RESTART" => Some(ToolErrorCode::StaleAfterRestart),
        "E_UNKNOWN" => Some(ToolErrorCode::Unknown),
        _ => None,
    };
    if code.is_none() { return (None, trimmed.to_string()); }
    let rest = trimmed[end + 1..].trim();
    // 去掉「标题：」前缀，保留原始第一行正文；后面的人话建议由 TaskError.suggestion 提供。
    let body = rest.split_once('：').map(|(_, b)| b).unwrap_or(rest).trim().to_string();
    (code, if body.is_empty() { trimmed.to_string() } else { body })
}

/// 从工具原始报错文本推断结构化错误码。优先匹配具体 binary / spawn / timeout，
/// 再回落到通用错误；调用方仍可用 `with_code` 强制指定已知场景。
pub fn classify(raw: &str) -> ToolErrorCode {
    let low = raw.to_lowercase();
    if low.contains("ffmpeg") && (low.contains("未检测到") || low.contains("未安装") || low.contains("缺少") || low.contains("没有检测到") || low.contains("not found") || low.contains("no such file") || low.contains("please install") || low.contains("需要本机")) {
        return ToolErrorCode::FfmpegMissing;
    }
    if low.contains("未检测到") || low.contains("未安装") || low.contains("没找到") || low.contains("找不到")
        || low.contains("缺少") || low.contains("需要本机") || low.contains("需要 claude")
        || low.contains("not found") || low.contains("command not found") || low.contains("enoent")
        || low.contains("please install")
    {
        return ToolErrorCode::DependencyMissing;
    }
    if (low.contains("启动") && low.contains("失败") && (low.contains("进程") || low.contains("命令") || low.contains("blender") || low.contains("yt-dlp") || low.contains("sculta") || low.contains("ffmpeg")))
        || low.contains("spawn")
        || low.contains("os error 2")
        || low.contains("无法启动")
        || low.contains("启动失败")
    {
        return ToolErrorCode::ProcessSpawn;
    }
    if low.contains("超时") || low.contains("timed out") || low.contains("timeout") || low.contains("time out") {
        return ToolErrorCode::Timeout;
    }
    if low.contains("停止") || low.contains("已取消") || low.contains("aborted") || low.contains("cancel") || low.contains("sigterm") {
        return ToolErrorCode::Cancelled;
    }
    if low.contains("权限") || low.contains("permission") || low.contains("denied") || low.contains("eacces") {
        return ToolErrorCode::Permission;
    }
    if low.contains("网络") || low.contains("连接") || low.contains("dns") || low.contains("http") || low.contains("403") || low.contains("401") || low.contains("502") || low.contains("network") || low.contains("request failed") {
        return ToolErrorCode::Network;
    }
    if low.contains("解析失败") || low.contains("parse") || low.contains("json") || low.contains("格式") || low.contains("invalid") || low.contains("无效") || low.contains("无法识别") {
        return ToolErrorCode::Parse;
    }
    ToolErrorCode::Unknown
}

/// 生成一条带错误码 / 标题 / 建议的文本，供命令层 `tasks::fail` 使用（说人话）。
pub fn decorate(raw: &str, forced: Option<ToolErrorCode>) -> String {
    let code = forced.unwrap_or_else(|| classify(raw));
    let first = raw.lines().next().unwrap_or(raw).trim();
    format!(
        "[{}] {}：{}\n{}",
        code.as_str(),
        code.title(),
        if first.is_empty() { "工具执行失败" } else { first },
        code.suggestion()
    )
}

/// 诊断报告里的一条事件时间线记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticEntry {
    pub at: u64,
    pub event: String,
    pub status: String,
    pub stage: String,
    #[serde(default)]
    pub error_code: String,
    #[serde(default)]
    pub detail: String,
}

/// 从事件数组生成时间线：按时间正序、最多保留最近 40 条，避免诊断文本无限膨胀。
pub fn timeline(events: &[DiagnosticEntry], limit: usize) -> Vec<DiagnosticEntry> {
    let mut out = events.to_vec();
    out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.event.cmp(&b.event)));
    let keep = limit.clamp(1, 80);
    if out.len() > keep {
        let cut = out.len() - keep;
        out.drain(0..cut);
    }
    out
}

/// 拼装一键诊断报告：任务元数据 + 错误码 + 事件时间线 + 最近日志。
/// 调用方负责把日志 / 路径脱敏后再传入；不写文件、不联网、不上传。
pub fn report(
    task_id: &str,
    kind: &str,
    status: &str,
    error_code: &str,
    error_detail: &str,
    events: &[DiagnosticEntry],
    recent_logs: &[String],
) -> String {
    let mut out = String::new();
    out.push_str("Forge 工具诊断信息（仅本机，不上传）\n");
    out.push_str("====================================\n");
    out.push_str(&format!("任务 ID：{}\n", task_id));
    out.push_str(&format!("工具类型：{}\n", kind));
    out.push_str(&format!("当前状态：{}\n", status));
    out.push_str(&format!("错误码：{}\n", if error_code.trim().is_empty() { "—" } else { error_code }));
    if !error_detail.trim().is_empty() {
        out.push_str(&format!("错误说明：{}\n", error_detail.trim()));
    }
    out.push_str("\n事件时间线（最近 ");
    out.push_str(&events.len().to_string());
    out.push_str(" 条）：\n");
    if events.is_empty() {
        out.push_str("（无本地事件记录）\n");
    }
    for ev in events {
        let code = if ev.error_code.trim().is_empty() { String::new() } else { format!(" [{}]", ev.error_code) };
        let detail = if ev.detail.trim().is_empty() { String::new() } else { format!(" · {}", ev.detail.trim()) };
        out.push_str(&format!(
            "- {} {} · {} · {}{}{}\n",
            ev.at, ev.event, ev.status, ev.stage, code, detail
        ));
    }
    out.push_str("\n最近日志（已脱敏）：\n");
    if recent_logs.is_empty() {
        out.push_str("（无本地日志）\n");
    }
    for line in recent_logs {
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.push_str("\n提示：诊断信息只在本机生成与复制，不含令牌 / Cookie；已产生的部分产物不会被删除。\n");
    out
}

/// 按错误码分组统计事件（诊断面板里显示「出现几次 E_TIMEOUT」这类摘要）。
pub fn code_counts(events: &[DiagnosticEntry]) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for ev in events {
        if ev.error_code.trim().is_empty() { continue; }
        *out.entry(ev.error_code.clone()).or_insert(0) += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(at: u64, event: &str, code: &str) -> DiagnosticEntry {
        DiagnosticEntry {
            at,
            event: event.into(),
            status: "failed".into(),
            stage: "导出中".into(),
            error_code: code.into(),
            detail: String::new(),
        }
    }

    #[test]
    fn classifies_tool_errors_into_structured_codes() {
        let cases = [
            ("本机没有检测到 ffmpeg，请先安装", ToolErrorCode::FfmpegMissing),
            ("未检测到 Blender，请先安装", ToolErrorCode::DependencyMissing),
            ("本机缺少 Sculta CLI", ToolErrorCode::DependencyMissing),
            ("启动 blender 进程失败：No such file", ToolErrorCode::ProcessSpawn),
            ("导出超时（超过 300 秒）", ToolErrorCode::Timeout),
            ("用户已取消任务", ToolErrorCode::Cancelled),
            ("Permission denied (os error 13)", ToolErrorCode::Permission),
            ("请求失败：网络连接被拒绝 (403)", ToolErrorCode::Network),
            ("Claude 返回内容解析失败", ToolErrorCode::Parse),
            ("完全未知的奇怪异常", ToolErrorCode::Unknown),
        ];
        for (raw, want) in cases {
            assert_eq!(classify(raw), want, "raw={}", raw);
        }
    }

    #[test]
    fn every_code_has_human_readable_title_and_suggestion() {
        let codes = [
            ToolErrorCode::FfmpegMissing, ToolErrorCode::DependencyMissing,
            ToolErrorCode::Timeout, ToolErrorCode::ProcessSpawn,
            ToolErrorCode::Cancelled, ToolErrorCode::Permission, ToolErrorCode::Network,
            ToolErrorCode::Parse, ToolErrorCode::StaleAfterRestart, ToolErrorCode::Unknown,
        ];
        for code in codes {
            assert!(code.as_str().starts_with("E_"));
            assert!(!code.title().is_empty(), "{}", code.as_str());
            assert!(code.suggestion().len() > 10, "{}", code.as_str());
        }
    }

    #[test]
    fn strip_code_extracts_code_and_clean_message() {
        let raw = "[E_FFMPEG_MISSING] 缺少 ffmpeg：本机没有检测到 ffmpeg，无法导出粗剪视频\nbrew install ffmpeg";
        let (code, body) = strip_code(raw);
        assert_eq!(code, Some(ToolErrorCode::FfmpegMissing));
        assert!(body.starts_with("本机没有检测到 ffmpeg"));
        assert!(body.contains("brew install ffmpeg"));
        assert!(!body.contains("E_FFMPEG_MISSING"));
        let (none, plain) = strip_code("普通错误文本");
        assert_eq!(none, None);
        assert_eq!(plain, "普通错误文本");
    }

    #[test]
    fn decorate_puts_code_and_next_step_in_message() {
        let text = decorate("本机没有检测到 ffmpeg，无法截取视频首帧", None);
        assert!(text.contains("E_FFMPEG_MISSING"));
        assert!(text.contains("brew install ffmpeg"));
        assert!(text.contains("winget install ffmpeg"));
        let forced = decorate("奇怪错误", Some(ToolErrorCode::ProcessSpawn));
        assert!(forced.contains("E_PROCESS_SPAWN"));
        assert!(forced.contains("诊断信息"));
    }

    #[test]
    fn timeline_is_sorted_bounded_and_counts_codes() {
        let events = vec![ev(30, "exited", ""), ev(10, "started", ""), ev(20, "failed", "E_TIMEOUT")];
        let line = timeline(&events, 10);
        assert_eq!(line[0].at, 10);
        assert_eq!(line[2].at, 30);
        let counts = code_counts(&line);
        assert_eq!(counts["E_TIMEOUT"], 1);
        let bounded = timeline(&events, 1);
        assert_eq!(bounded.len(), 1);
        assert_eq!(bounded[0].at, 30);
    }

    #[test]
    fn report_contains_metadata_timeline_codes_and_logs() {
        let events = vec![ev(10, "started", ""), ev(20, "failed", "E_TIMEOUT")];
        let text = report(
            "t-1", "video", "failed", "E_TIMEOUT", "导出超时", &events,
            &["[REDACTED] stage=导出中".into()],
        );
        for want in ["任务 ID：t-1", "错误码：E_TIMEOUT", "started", "failed", "最近日志", "[REDACTED]", "不上传"] {
            assert!(text.contains(want), "报告缺少「{}」：{}", want, text);
        }
    }
}
