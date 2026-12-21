//! 工具命令参数契约与领域错误码（v2.33.115）。
//!
//! Tauri 在命令参数缺失时会先抛出英文的 `missing required key input`，
//! 前端只能看到一坨底层报错。这个模块把工具命令的入参契约收敛到这里：
//!   - `missing_input` / `empty_input` / `malformed_input` 等本地领域错误码；
//!   - 统一序列化 JSON 错误字符串（command / field / paramSummary / code / hint），
//!     前端 `invokeTool` 解析后展示并支持一键复制诊断；
//!   - 短视频与 UP 主章节结构化共用 `StructureCommandArgs` / `StructureInput`；
//!   - 转写导出包共用 `PackCommandArgs` / `PackInput`。
//!
//! 全程只做本地校验与文本摘要，不读取用户文件、不联网、不写盘、不上传。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 本地契约领域错误码。序列化为 snake_case 字符串。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractErrorCode {
    MissingInput,
    EmptyInput,
    MalformedInput,
    MissingParam,
    EmptyParam,
    MalformedParam,
}

impl ContractErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingInput => "missing_input",
            Self::EmptyInput => "empty_input",
            Self::MalformedInput => "malformed_input",
            Self::MissingParam => "missing_param",
            Self::EmptyParam => "empty_param",
            Self::MalformedParam => "malformed_param",
        }
    }
}

/// 命令层返回给前端的结构化契约错误（JSON 字符串，local 恒为 true）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolContractError {
    pub code: ContractErrorCode,
    pub command: String,
    pub field: String,
    pub message: String,
    pub param_summary: String,
    pub hint: String,
    pub local: bool,
}

impl ToolContractError {
    pub fn new(
        command: &str,
        code: ContractErrorCode,
        field: &str,
        message: impl Into<String>,
        param_summary: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code,
            command: command.to_string(),
            field: field.to_string(),
            message: message.into(),
            param_summary: param_summary.into(),
            hint: hint.into(),
            local: true,
        }
    }

    /// 序列化为单行 JSON，供 `Result<T, String>` 命令层回传。
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            "{\"code\":\"malformed_input\",\"command\":\"\",\"field\":\"\",\"message\":\"工具命令契约校验失败\",\"paramSummary\":\"\",\"hint\":\"请修正输入后重试。\",\"local\":true}".to_string()
        })
    }

    /// 解析前端 / 测试传入的 JSON 错误字符串；不是契约错误时返回 None。
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
            return None;
        }
        let parsed: Self = serde_json::from_str(trimmed).ok()?;
        if parsed.command.trim().is_empty() || parsed.message.trim().is_empty() {
            return None;
        }
        Some(parsed)
    }
}

fn chars_len(text: &str) -> usize {
    text.chars().count()
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if chars_len(text) <= max_chars {
        return text.to_string();
    }
    if max_chars <= 1 {
        return "…".to_string();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// 敏感字段名直接隐藏，诊断只带字段名与类型 / 长度，不带令牌原文。
pub fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    ["token", "cookie", "secret", "apikey", "api_key", "authorization", "passw"]
        .iter()
        .any(|p| lower.contains(p))
}

fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "布尔值",
        Value::Number(_) => "数字",
        Value::String(_) => "字符串",
        Value::Array(_) => "数组",
        Value::Object(_) => "对象",
    }
}

/// 单个字段的安全摘要：敏感字段隐藏，长文本只报字数，对象只报前几个键名。
pub fn describe_value(key: &str, value: &Value) -> String {
    if is_sensitive_key(key) {
        return "[已隐藏]".to_string();
    }
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                "空串".to_string()
            } else if chars_len(s) <= 24 && !s.contains(['\r', '\n']) {
                format!("{:?}", s)
            } else {
                format!("文本({}字)", chars_len(s))
            }
        }
        Value::Array(items) => format!("数组({}项)", items.len()),
        Value::Object(map) => {
            if map.is_empty() {
                return "对象{}".to_string();
            }
            let keys: Vec<&str> = map.keys().take(4).map(|k| k.as_str()).collect();
            let suffix = if map.len() > 4 { ",…" } else { "" };
            format!("对象{{{}{}}}", keys.join(","), suffix)
        }
    }
}

/// 参数摘要：最多 16 个字段，控制在 280 字以内，绝不带敏感值原文。
pub fn summarize_payload(payload: &Value) -> String {
    match payload {
        Value::Null => "（空）".to_string(),
        Value::Object(map) if map.is_empty() => "（空对象）".to_string(),
        Value::Object(map) => {
            let mut parts: Vec<String> = map
                .iter()
                .take(16)
                .map(|(k, v)| format!("{}={}", k, describe_value(k, v)))
                .collect();
            if map.len() > 16 {
                parts.push(format!("…另有{}个字段", map.len() - 16));
            }
            truncate_chars(&parts.join("; "), 280)
        }
        other => format!("类型={}", json_type_name(other)),
    }
}

/// 由若干具名字段拼出摘要（保持调用方给定顺序，便于定位缺哪个参数）。
pub fn summarize_fields(fields: &[(&str, Value)]) -> String {
    let mut map = serde_json::Map::new();
    for (key, value) in fields {
        map.insert((*key).to_string(), value.clone());
    }
    summarize_payload(&Value::Object(map))
}

fn fail(
    command: &str,
    code: ContractErrorCode,
    field: &str,
    message: impl Into<String>,
    summary: &str,
    hint: impl Into<String>,
) -> String {
    ToolContractError::new(command, code, field, message, summary, hint).to_json()
}

fn require_object_map(
    command: &str,
    input: Option<Value>,
    summary: &str,
    context_label: &str,
    empty_message: &str,
    empty_hint: &str,
) -> Result<serde_json::Map<String, Value>, String> {
    let value = match input {
        None | Some(Value::Null) => {
            return Err(fail(
                command,
                ContractErrorCode::MissingInput,
                "input",
                format!(
                    "缺少必填参数 input：{}需要传入 input 对象（不能把字段直接平铺在顶层）。",
                    context_label
                ),
                summary,
                "请改用 { input: {...} } 调用；错误已在本机拦截，不会发起 invoke。",
            ));
        }
        Some(v) => v,
    };
    let map = match value {
        Value::Object(map) => map,
        other => {
            return Err(fail(
                command,
                ContractErrorCode::MalformedInput,
                "input",
                format!(
                    "参数 input 必须是对象，当前是{}。",
                    json_type_name(&other)
                ),
                summary,
                "请把标题、字幕、转写文本等字段放进 input 对象后再调用；已在本机拦截，不会发起 invoke。",
            ));
        }
    };
    if map.is_empty() {
        return Err(fail(
            command,
            ContractErrorCode::EmptyInput,
            "input",
            empty_message,
            summary,
            empty_hint,
        ));
    }
    Ok(map)
}

fn check_string_field(
    command: &str,
    map: &serde_json::Map<String, Value>,
    key: &str,
    summary: &str,
) -> Result<(), String> {
    let Some(value) = map.get(key) else { return Ok(()) };
    if !value.is_string() {
        return Err(fail(
            command,
            ContractErrorCode::MalformedInput,
            &format!("input.{}", key),
            format!(
                "参数 input.{} 类型不正确：应为字符串，当前是{}。",
                key,
                json_type_name(value)
            ),
            summary,
            "请检查表单字段传给 input 的类型；只接受字符串，字段缺失时可省略或传空字符串。",
        ));
    }
    Ok(())
}

fn check_number_field(
    command: &str,
    map: &serde_json::Map<String, Value>,
    key: &str,
    summary: &str,
) -> Result<(), String> {
    let Some(value) = map.get(key) else { return Ok(()) };
    if value.is_null() {
        return Ok(());
    }
    let valid = matches!(value, Value::Number(n) if n.as_f64().map(|v| v.is_finite() && v >= 0.0).unwrap_or(false));
    if !valid {
        return Err(fail(
            command,
            ContractErrorCode::MalformedInput,
            &format!("input.{}", key),
            format!(
                "参数 input.{} 类型不正确：应为非负数字，当前是{}。",
                key,
                json_type_name(value)
            ),
            summary,
            "请检查每章秒数 / 金句数量等数字输入框后再调用。",
        ));
    }
    Ok(())
}

fn check_array_field(
    command: &str,
    map: &serde_json::Map<String, Value>,
    key: &str,
    summary: &str,
) -> Result<(), String> {
    let Some(value) = map.get(key) else { return Ok(()) };
    if value.is_null() {
        return Ok(());
    }
    let items = match value {
        Value::Array(items) => items,
        other => {
            return Err(fail(
                command,
                ContractErrorCode::MalformedInput,
                &format!("input.{}", key),
                format!(
                    "参数 input.{} 类型不正确：应为数组，当前是{}。",
                    key,
                    json_type_name(other)
                ),
                summary,
                "请检查字幕 / 章节编辑 / 金句编辑列表的传参格式，确保是数组。",
            ));
        }
    };
    if let Some((idx, item)) = items
        .iter()
        .enumerate()
        .find(|(_, item)| !item.is_object())
    {
        return Err(fail(
            command,
            ContractErrorCode::MalformedInput,
            &format!("input.{}[{}]", key, idx),
            format!(
                "参数 input.{}[{}] 必须是对象，当前是{}。",
                key,
                idx,
                json_type_name(item)
            ),
            summary,
            "请按 { startMs, endMs, text } / { title, startSec, endSec } / { id, selected, text } 的对象数组传参。",
        ));
    }
    Ok(())
}

/// `video_transcript_structure` / `video_transcript_export_categories` 的 serde 入参结构。
/// `input` 用 `Option<Value>` 接住缺失，才能返回本地 `missing_input` 领域错误码。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureCommandArgs {
    #[serde(default)]
    pub input: Option<Value>,
}

impl StructureCommandArgs {
    pub fn from_raw(input: Option<Value>) -> Self {
        Self { input }
    }

    pub fn parse(
        &self,
        command: &str,
        summary: &str,
    ) -> Result<crate::transcript_chapters::StructureInput, String> {
        parse_structure_input(command, self.input.clone(), summary)
    }
}

/// 短视频 / UP 主共用的章节结构化契约校验：字段级提示 + 空内容拦截。
pub fn parse_structure_input(
    command: &str,
    input: Option<Value>,
    summary: &str,
) -> Result<crate::transcript_chapters::StructureInput, String> {
    let map = require_object_map(
        command,
        input,
        summary,
        "短视频与 UP 主章节结构化共用同一份参数契约，",
        "参数 input 是空对象：至少需要 subtitles（字幕数组）或 transcript（带时间戳转写）之一。",
        "请先在工具里解析内容或生成本地字幕，再把非空参数放进 input 对象。",
    )?;

    for key in ["sourceKind", "title", "source", "transcript", "chapterMode"] {
        check_string_field(command, &map, key, summary)?;
    }
    for key in ["startMs", "endMs", "durationMs", "chapterValue", "quoteLimit"] {
        check_number_field(command, &map, key, summary)?;
    }
    for key in ["subtitles", "chapterEdits", "quoteEdits"] {
        check_array_field(command, &map, key, summary)?;
    }

    let has_subtitles = map
        .get("subtitles")
        .and_then(|v| v.as_array())
        .map(|items| !items.is_empty())
        .unwrap_or(false);
    let has_transcript = map
        .get("transcript")
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_subtitles && !has_transcript {
        return Err(fail(
            command,
            ContractErrorCode::EmptyInput,
            "input.transcript",
            "参数 input 缺少可用转写内容：subtitles（字幕数组）和 transcript（带时间戳转写）至少需要一项。",
            summary,
            "请先解析短视频 / UP 主报告，或生成带时间戳的本地字幕后重新提交。",
        ));
    }

    let value = Value::Object(map);
    serde_json::from_value::<crate::transcript_chapters::StructureInput>(value).map_err(|e| {
        let detail = e.to_string();
        let compact = detail.split(" at line ").next().unwrap_or(&detail).trim();
        fail(
            command,
            ContractErrorCode::MalformedInput,
            "input",
            format!("参数 input 内容不符合结构化字段：{}。", compact),
            summary,
            "请检查字幕 / 章节编辑 / 金句编辑里的字段名与类型（startMs/endMs 等）后再提交。",
        )
    })
}

/// 转写导出包命令的 serde 入参结构（pack_build / pack_export / qa_check / qa_fix_export）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackCommandArgs {
    #[serde(default)]
    pub input: Option<Value>,
}

impl PackCommandArgs {
    pub fn from_raw(input: Option<Value>) -> Self {
        Self { input }
    }

    pub fn parse(
        &self,
        command: &str,
        summary: &str,
    ) -> Result<crate::transcript_pack::PackInput, String> {
        parse_pack_input(command, self.input.clone(), summary)
    }
}

/// 转写导出包契约校验：input.transcriptPath 必须是非空字符串，options 类型逐项校验。
pub fn parse_pack_input(
    command: &str,
    input: Option<Value>,
    summary: &str,
) -> Result<crate::transcript_pack::PackInput, String> {
    let map = require_object_map(
        command,
        input,
        summary,
        "转写结构化导出包命令",
        "参数 input 是空对象：至少需要 transcriptPath（项目内 transcript.json 路径）。",
        "请填写项目内的 transcript.json 路径后再生成 / 导出。",
    )?;

    let bad_path = |code: ContractErrorCode, message: String, hint: &str| {
        fail(command, code, "input.transcriptPath", message, summary, hint)
    };

    let path_value = match map.get("transcriptPath") {
        None | Some(Value::Null) => {
            return Err(bad_path(
                ContractErrorCode::EmptyInput,
                "参数 input.transcriptPath 不能为空：请填写项目内的 transcript.json 路径。".to_string(),
                "在转写导出面板里填写 transcript.json（相对项目目录或绝对路径）后再试。",
            ));
        }
        Some(Value::String(s)) if s.trim().is_empty() => {
            return Err(bad_path(
                ContractErrorCode::EmptyInput,
                "参数 input.transcriptPath 不能为空：请填写项目内的 transcript.json 路径。".to_string(),
                "在转写导出面板里填写 transcript.json（相对项目目录或绝对路径）后再试。",
            ));
        }
        Some(Value::String(_)) => {}
        Some(other) => {
            return Err(bad_path(
                ContractErrorCode::MalformedInput,
                format!(
                    "参数 input.transcriptPath 类型不正确：应为字符串，当前是{}。",
                    json_type_name(other)
                ),
                "请把 transcript.json 的项目内路径作为字符串传入。",
            ));
        }
    };
    let _ = path_value;

    for key in ["title", "source"] {
        if let Some(value) = map.get(key) {
            if !value.is_string() {
                return Err(fail(
                    command,
                    ContractErrorCode::MalformedInput,
                    &format!("input.{}", key),
                    format!(
                        "参数 input.{} 类型不正确：应为字符串，当前是{}。",
                        key,
                        json_type_name(value)
                    ),
                    summary,
                    "请把标题 / 来源作为字符串传入。",
                ));
            }
        }
    }

    if let Some(options) = map.get("options") {
        if !options.is_null() {
            let opts = match options.as_object() {
                Some(o) => o,
                None => {
                    return Err(fail(
                        command,
                        ContractErrorCode::MalformedInput,
                        "input.options",
                        format!(
                            "参数 input.options 类型不正确：应为对象，当前是{}。",
                            json_type_name(options)
                        ),
                        summary,
                        "请按 { mode, value, quoteMinChars, quoteLimit } 对象传入章节粒度配置。",
                    ));
                }
            };
            if let Some(mode) = opts.get("mode") {
                if !mode.is_string() {
                    return Err(fail(
                        command,
                        ContractErrorCode::MalformedInput,
                        "input.options.mode",
                        format!(
                            "参数 input.options.mode 类型不正确：应为字符串，当前是{}。",
                            json_type_name(mode)
                        ),
                        summary,
                        "mode 只接受 theme / density / count 等字符串模式。",
                    ));
                }
            }
            for key in ["value", "quoteMinChars", "quoteLimit"] {
                let Some(value) = opts.get(key) else { continue };
                if value.is_null() {
                    continue;
                }
                let valid = matches!(value, Value::Number(n) if n.as_f64().map(|v| v.is_finite() && v >= 0.0).unwrap_or(false));
                if !valid {
                    return Err(fail(
                        command,
                        ContractErrorCode::MalformedInput,
                        &format!("input.options.{}", key),
                        format!(
                            "参数 input.options.{} 类型不正确：应为非负数字，当前是{}。",
                            key,
                            json_type_name(value)
                        ),
                        summary,
                        "请检查章节粒度 / 金句数量输入框后再提交。",
                    ));
                }
            }
        }
    }

    let value = Value::Object(map);
    serde_json::from_value::<crate::transcript_pack::PackInput>(value).map_err(|e| {
        let detail = e.to_string();
        let compact = detail.split(" at line ").next().unwrap_or(&detail).trim();
        fail(
            command,
            ContractErrorCode::MalformedInput,
            "input",
            format!("参数 input 内容不符合导出包字段：{}。", compact),
            summary,
            "请检查 transcriptPath / options 等字段类型后再提交。",
        )
    })
}

/// 必填非空字符串参数（例如导出目录 dir）的统一校验。
pub fn require_non_empty_string(
    command: &str,
    field: &str,
    value: Option<String>,
    summary: &str,
    label: &str,
    hint: &str,
) -> Result<String, String> {
    let value = match value {
        None => {
            return Err(fail(
                command,
                ContractErrorCode::MissingParam,
                field,
                format!("缺少必填参数 {}：{}。", field, label),
                summary,
                hint,
            ));
        }
        Some(v) => v,
    };
    if value.trim().is_empty() {
        return Err(fail(
            command,
            ContractErrorCode::EmptyParam,
            field,
            format!("参数 {} 不能为空：{}。", field, label),
            summary,
            hint,
        ));
    }
    Ok(value)
}

/// 必填非空数组参数（例如导出格式 formats），每一项都必须是非空字符串。
pub fn require_formats(
    command: &str,
    formats: Option<Vec<String>>,
    summary: &str,
    label: &str,
) -> Result<Vec<String>, String> {
    let formats = match formats {
        None => {
            return Err(fail(
                command,
                ContractErrorCode::MissingParam,
                "formats",
                format!("缺少必填参数 formats：还没有勾选导出格式（{}）。", label),
                summary,
                "请至少勾选一种导出格式后再导出。",
            ));
        }
        Some(v) => v,
    };
    if formats.is_empty() {
        return Err(fail(
            command,
            ContractErrorCode::EmptyParam,
            "formats",
            format!("参数 formats 不能为空：请至少勾选 {} 中的一项。", label),
            summary,
            "请至少勾选一种导出格式后再导出。",
        ));
    }
    if let Some(idx) = formats.iter().position(|f| f.trim().is_empty()) {
        return Err(fail(
            command,
            ContractErrorCode::MalformedParam,
            &format!("formats[{}]", idx),
            format!("参数 formats[{}] 不能为空字符串。", idx),
            summary,
            "请只传 markdown / srt / csv 等格式名。",
        ));
    }
    Ok(formats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse_error(raw: &str) -> ToolContractError {
        ToolContractError::parse(raw).unwrap_or_else(|| panic!("不是结构化契约错误: {}", raw))
    }

    #[test]
    fn missing_input_returns_domain_code_and_summary() {
        let raw = parse_structure_input(
            "video_transcript_structure",
            None,
            &summarize_fields(&[("title", json!("测试视频"))]),
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::MissingInput);
        assert_eq!(err.code.as_str(), "missing_input");
        assert_eq!(err.command, "video_transcript_structure");
        assert_eq!(err.field, "input");
        assert!(err.local);
        assert!(err.message.contains("缺少必填参数 input"));
        assert!(err.param_summary.contains("title"));
        assert!(!err.hint.is_empty());

        // JSON 字段名必须是前端约定的 camelCase
        let value: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["code"], "missing_input");
        assert_eq!(value["command"], "video_transcript_structure");
        assert!(value["paramSummary"].is_string());
    }

    #[test]
    fn empty_input_and_empty_content_are_rejected_with_field_hints() {
        let raw = parse_structure_input(
            "video_transcript_structure",
            Some(json!({})),
            "input=对象{}",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::EmptyInput);
        assert_eq!(err.field, "input");

        let raw = parse_structure_input(
            "video_transcript_structure",
            Some(json!({ "title": "只有标题" })),
            "input=对象{title}",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::EmptyInput);
        assert_eq!(err.field, "input.transcript");
        assert!(err.hint.contains("生成"));
    }

    #[test]
    fn malformed_input_reports_exact_field() {
        let raw = parse_structure_input(
            "video_transcript_structure",
            Some(json!({ "subtitles": "不是数组" })),
            "input=对象",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::MalformedInput);
        assert_eq!(err.field, "input.subtitles");
        assert!(err.message.contains("应为数组"));

        let raw = parse_structure_input(
            "video_transcript_structure",
            Some(json!([1, 2, 3])),
            "input=数组(3项)",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::MalformedInput);
        assert_eq!(err.field, "input");

        let raw = parse_structure_input(
            "video_transcript_structure",
            Some(json!({ "subtitles": [{ "startMs": 0, "endMs": 1000, "text": "hi" }, "坏项"] })),
            "input=对象",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::MalformedInput);
        assert_eq!(err.field, "input.subtitles[1]");
    }

    #[test]
    fn valid_structure_input_is_shared_by_video_and_creator() {
        let video = StructureCommandArgs::from_raw(Some(json!({
            "sourceKind": "video",
            "title": "短视频",
            "subtitles": [{ "startMs": 0, "endMs": 1000, "text": "开场" }],
            "chapterValue": 30,
            "quoteLimit": 3
        })))
        .parse("video_transcript_structure", "input=对象")
        .unwrap();
        assert_eq!(video.source_kind, "video");
        assert_eq!(video.subtitles.len(), 1);

        let creator = StructureCommandArgs::from_raw(Some(json!({
            "sourceKind": "creator",
            "title": "UP 主",
            "transcript": "[00:00:01] 带时间戳的转写"
        })))
        .parse("video_transcript_structure", "input=对象")
        .unwrap();
        assert_eq!(creator.source_kind, "creator");
        assert!(creator.subtitles.is_empty());
        assert!(creator.transcript.contains("时间戳"));
    }

    #[test]
    fn pack_input_requires_transcript_path_and_valid_options() {
        let raw = parse_pack_input("video_transcript_pack_build", None, "项目=shop").unwrap_err();
        assert_eq!(parse_error(&raw).code, ContractErrorCode::MissingInput);

        let raw = parse_pack_input("video_transcript_pack_build", Some(json!({})), "input=对象{}")
            .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::EmptyInput);
        assert_eq!(err.field, "input");

        let raw = parse_pack_input(
            "video_transcript_pack_build",
            Some(json!({ "transcriptPath": "   " })),
            "input=对象{transcriptPath}",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::EmptyInput);
        assert_eq!(err.field, "input.transcriptPath");

        let raw = parse_pack_input(
            "video_transcript_qa_check",
            Some(json!({ "transcriptPath": "transcript.json", "options": { "value": "30" } })),
            "input=对象",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::MalformedInput);
        assert_eq!(err.field, "input.options.value");

        let ok = PackCommandArgs::from_raw(Some(json!({
            "transcriptPath": "transcript.json",
            "options": { "mode": "theme", "value": 30, "quoteMinChars": 8, "quoteLimit": 3 }
        })))
        .parse("video_transcript_pack_build", "input=对象")
        .unwrap();
        assert_eq!(ok.transcript_path, "transcript.json");
        assert_eq!(ok.options.value, 30);
    }

    #[test]
    fn dir_and_formats_domain_errors_are_structured() {
        let raw = require_non_empty_string(
            "video_transcript_export_categories",
            "dir",
            None,
            "input=对象",
            "还没有选择导出目录",
            "请先点「选择目录」后再导出。",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::MissingParam);
        assert_eq!(err.field, "dir");

        let raw = require_non_empty_string(
            "video_transcript_export_categories",
            "dir",
            Some("  ".into()),
            "input=对象",
            "还没有选择导出目录",
            "请先点「选择目录」后再导出。",
        )
        .unwrap_err();
        assert_eq!(parse_error(&raw).code, ContractErrorCode::EmptyParam);

        let raw = require_formats(
            "video_transcript_export_categories",
            Some(vec![]),
            "input=对象",
            "Markdown / SRT / CSV",
        )
        .unwrap_err();
        let err = parse_error(&raw);
        assert_eq!(err.code, ContractErrorCode::EmptyParam);
        assert_eq!(err.field, "formats");
    }

    #[test]
    fn summary_redacts_sensitive_values_and_truncates() {
        let payload = json!({
            "apiKey": "ak_live_secret_value",
            "cookie": "cookie-value-12345",
            "token": "token-value-67890",
            "sourceKind": "video",
            "transcript": "很长的转写文本".repeat(20),
            "subtitles": [1, 2, 3],
            "nested": { "a": 1, "b": 2 }
        });
        let summary = summarize_payload(&payload);
        assert!(!summary.contains("ak_live_secret_value"), "令牌原文不能进摘要: {}", summary);
        assert!(!summary.contains("cookie-value-12345"), "Cookie 原文不能进摘要: {}", summary);
        assert!(!summary.contains("token-value-67890"), "token 原文不能进摘要: {}", summary);
        assert!(summary.contains("apiKey=[已隐藏]"));
        assert!(summary.contains("sourceKind=\"video\""));
        assert!(summary.contains("subtitles=数组(3项)"));
        assert!(summary.contains("文本("));
        assert!(summary.chars().count() <= 280);

        assert!(is_sensitive_key("api_key"));
        assert!(is_sensitive_key("BearerToken"));
        assert!(!is_sensitive_key("sourceKind"));
    }

    #[test]
    fn contract_error_json_roundtrips_and_rejects_plain_text() {
        let err = ToolContractError::new(
            "video_transcript_structure",
            ContractErrorCode::MissingInput,
            "input",
            "缺少必填参数 input",
            "title=\"测试\"",
            "请传入 { input: {...} }",
        );
        let json = err.to_json();
        assert_eq!(ToolContractError::parse(&json).unwrap(), err);
        assert!(ToolContractError::parse("普通错误信息").is_none());
        assert!(ToolContractError::parse("{\"code\":\"unknown\"}").is_none());
    }
}
