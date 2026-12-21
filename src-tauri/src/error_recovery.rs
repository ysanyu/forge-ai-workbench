//! 前端崩溃恢复与 TDZ 错误聚合（仅本机，不联网、不删用户文件）。
//!
//! 前端把未捕获异常 / 渲染失败 / 顶层初始化（TDZ：`Cannot access 'E' before initialization`）
//! 归成稳定错误码后上报到 `record_frontend_crash`，这里负责：
//!   1. 与前端 `src/error-recovery.js` 相同的分类 + 归一化 + FNV-1a 错误码算法；
//!   2. 相同错误码自动合并（累计出现次数 / 首次与最近时间），避免日志被同一错误刷屏；
//!   3. 把合并后的记录写到应用数据目录 `local-insights/frontend-crashes.json`（只增改本机文件）；
//!   4. 提供只读列表给「复制本机诊断」与后续自升级雷达排查。
//!
//! 稳定性要求：文件损坏 / 字段缺失 / 空白消息都不能 panic，返回可读错误或兜底记录。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

const MAX_MESSAGE: usize = 400;
pub const MAX_CRASH_ENTRIES: usize = 200;
const MAX_RECENT_ACTIONS: usize = 8;
const FILE_NAME: &str = "frontend-crashes.json";
/// 开发态结构化崩溃日志（JSON Lines）：原始堆栈 + 模块定位，仅本机、不上传。
pub const DEV_LOG_FILE: &str = "dev-crash-log.jsonl";
pub const MAX_DEV_LOG_LINES: usize = 200;

/// 崩溃类别：与前端 `classifyCrash` 保持一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashKind {
    TdzError,
    NullState,
    IpcError,
    PromiseError,
    RenderError,
    WindowError,
    Unknown,
}

impl CrashKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TdzError => "tdz_error",
            Self::NullState => "null_state",
            Self::IpcError => "ipc_error",
            Self::PromiseError => "promise_error",
            Self::RenderError => "render_error",
            Self::WindowError => "window_error",
            Self::Unknown => "unknown",
        }
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::TdzError => "TDZ",
            Self::NullState => "NULL",
            Self::IpcError => "IPC",
            Self::PromiseError => "PROMISE",
            Self::RenderError => "RENDER",
            Self::WindowError => "WIN",
            Self::Unknown => "ERR",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TdzError => "脚本初始化顺序异常（TDZ）",
            Self::NullState => "界面状态错乱",
            Self::IpcError => "本机服务暂不可用",
            Self::PromiseError => "未处理的异步异常",
            Self::RenderError => "页面渲染异常",
            Self::WindowError => "页面脚本异常",
            Self::Unknown => "未预期的错误",
        }
    }
}

fn clip_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn clean_ws(text: &str, max: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    clip_chars(collapsed.trim(), max)
}

/// 判断是否为 TDZ（`Cannot access 'E' before initialization`）错误。
pub fn is_tdz_error(message: &str) -> bool {
    let lower = message.to_lowercase();
    lower.contains("before initialization")
}

/// 提取 `Cannot access 'E' before initialization` 里的绑定名。
pub fn extract_tdz_binding(message: &str) -> Option<String> {
    let lower = message.to_lowercase();
    let idx = lower.find("cannot access")?;
    let rest = message[idx + "cannot access".len()..].trim_start();
    let rest = rest.trim_start_matches(['\'', '"', '`']);
    let binding: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    if binding.is_empty() { None } else { Some(clip_chars(&binding, 60)) }
}

fn is_ipc_message(lower: &str) -> bool {
    lower.contains("invoke")
        || lower.contains("network")
        || lower.contains("fetch")
        || lower.contains("本机服务")
        || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == "ipc")
}

/// 归类崩溃：与 JS `classifyCrash` 同样的优先级（TDZ → null → promise → IPC → render → window）。
pub fn classify_crash(source: &str, message: &str) -> CrashKind {
    let src = source.trim().to_lowercase();
    let msg = message;
    let lower = msg.to_lowercase();
    if is_tdz_error(msg) {
        return CrashKind::TdzError;
    }
    let null_like = lower.contains("null is not an object")
        || lower.contains("cannot read properties of null")
        || lower.contains("cannot read properties of undefined")
        || lower.contains("undefined is not an object")
        || lower.contains("e.state");
    if src == "state-guard" || src == "state_guard" || src == "null_state" || null_like {
        return CrashKind::NullState;
    }
    if src == "unhandled-rejection" || src == "unhandled_rejection" || src == "promise-rejection" || src == "promise_error" {
        return CrashKind::PromiseError;
    }
    if src == "ipc_error" || src == "ipc-error" {
        return CrashKind::IpcError;
    }
    if is_ipc_message(&lower) {
        return CrashKind::IpcError;
    }
    if src == "render-error" || src == "render_error" || src.starts_with("render:") || src.starts_with("view:") {
        return CrashKind::RenderError;
    }
    if src == "window-error" || src == "window_error" || src == "js-error" || src == "js_error" || src == "boot" {
        return CrashKind::WindowError;
    }
    CrashKind::Unknown
}

/// 归一化错误文案：压缩空白 + 限长；JS / Rust 必须一致，否则相同错误码会对不上。
pub fn normalize_crash_message(message: &str) -> String {
    clean_ws(message, MAX_MESSAGE)
}

// ---------- 模块定位（开发态结构化日志 / 下一轮复现） ----------
// 与 JS `normalizeCrashModule` / `parseCrashLocation` / `formatCrashLocation` 同规则。

/// 堆栈首个可定位帧：模块 / 行 / 列 / 函数名。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackLocation {
    #[serde(default)]
    pub module: String,
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub column: u32,
    #[serde(default)]
    pub function: String,
}

/// 归一化模块路径：去掉协议 / 主机 / 查询串，优先保留 `src/` 或 `assets/` 相对路径。
pub fn normalize_module_path(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return String::new();
    }
    text = text.split(|c| c == '?' || c == '#').next().unwrap_or("").to_string();
    let lower = text.to_lowercase();
    let mut scheme_len = 0;
    for scheme in ["https://", "http://", "file://", "tauri://", "asset://", "chrome-extension://"] {
        if lower.starts_with(scheme) {
            scheme_len = scheme.len();
            break;
        }
    }
    if scheme_len > 0 {
        let rest = &text[scheme_len..];
        text = match rest.find('/') {
            Some(idx) => rest[idx..].to_string(),
            None => rest.to_string(),
        };
    } else if let Some(idx) = text.find("://") {
        let rest = &text[idx + 3..];
        text = match rest.find('/') {
            Some(i) => rest[i..].to_string(),
            None => rest.to_string(),
        };
    }
    let mut normalized = text.replace('\\', "/").replace("/./", "/");
    while let Some(rest) = normalized.strip_prefix("./") {
        normalized = rest.to_string();
    }
    while normalized.contains("//") {
        normalized = normalized.replace("//", "/");
    }
    if let Some(idx) = normalized.find("/src/") {
        return clip_chars(&normalized[idx + 1..], 160);
    }
    if normalized.starts_with("src/") {
        return clip_chars(&normalized, 160);
    }
    if let Some(idx) = normalized.find("/assets/") {
        return clip_chars(&normalized[idx + 1..], 160);
    }
    if normalized.starts_with("assets/") {
        return clip_chars(&normalized, 160);
    }
    let parts: Vec<&str> = normalized
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() > 2 {
        if let Some(pos) = parts.iter().position(|p| matches!(*p, "dist" | "src" | "assets" | "node_modules")) {
            return clip_chars(&parts[pos..].join("/"), 160);
        }
        return clip_chars(&parts[parts.len() - 2..].join("/"), 160);
    }
    let joined = parts.join("/");
    if joined.is_empty() {
        clip_chars(&normalized, 160)
    } else {
        clip_chars(&joined, 160)
    }
}

fn parse_file_line_col(file: &str, line: &str, col: &str) -> Option<(String, u32, u32)> {
    let module = normalize_module_path(file);
    if module.is_empty() {
        return None;
    }
    let line_no = line.parse::<u32>().ok()?;
    let col_no = col.parse::<u32>().ok()?;
    Some((module, line_no, col_no))
}

fn parse_frame_line(trimmed: &str) -> Option<StackLocation> {
    let cleaned = trimmed.trim();
    if cleaned.is_empty() {
        return None;
    }
    if let Some(rest) = cleaned.strip_prefix("at ").or_else(|| cleaned.strip_prefix("at\t")) {
        let rest = rest.trim();
        let (func, target) = if let Some(open) = rest.find('(') {
            if rest.ends_with(')') {
                (rest[..open].trim().to_string(), rest[open + 1..rest.len() - 1].trim().to_string())
            } else {
                (String::new(), rest.to_string())
            }
        } else {
            (String::new(), rest.to_string())
        };
        let mut parts = target.rsplitn(3, ':');
        let col = parts.next()?;
        let line = parts.next()?;
        let file = parts.next()?;
        if let Some((module, line_no, col_no)) = parse_file_line_col(file, line, col) {
            let func = func
                .trim_start_matches("async ")
                .trim()
                .trim_matches(|c| c == '<' || c == '>')
                .to_string();
            let function = if func.is_empty() || func == "anonymous" { String::new() } else { clip_chars(&func, 120) };
            return Some(StackLocation { module, line: line_no, column: col_no, function });
        }
    }
    // Firefox：fn@url:line:col
    if let Some(at) = cleaned.rfind('@') {
        let func = cleaned[..at].trim();
        let target = cleaned[at + 1..].trim();
        let mut parts = target.rsplitn(3, ':');
        let col = parts.next()?;
        let line = parts.next()?;
        let file = parts.next()?;
        if let Some((module, line_no, col_no)) = parse_file_line_col(file, line, col) {
            let function = if func.is_empty() { String::new() } else { clip_chars(func, 120) };
            return Some(StackLocation { module, line: line_no, column: col_no, function });
        }
    }
    None
}

/// 从错误堆栈解析首个可定位帧；解析不到返回 None。
pub fn parse_stack_location(stack: &str) -> Option<StackLocation> {
    for line in stack.lines() {
        if let Some(loc) = parse_frame_line(line) {
            return Some(loc);
        }
    }
    None
}

/// 给人看的模块定位：`src/main.js:2773:9 · boot`。
pub fn format_stack_location(loc: &StackLocation) -> String {
    if loc.module.is_empty() && loc.line == 0 {
        return String::new();
    }
    let mut text = if loc.module.is_empty() { "未知模块".to_string() } else { loc.module.clone() };
    if loc.line > 0 {
        text.push_str(&format!(":{}", loc.line));
    }
    if loc.column > 0 {
        text.push_str(&format!(":{}", loc.column));
    }
    if !loc.function.is_empty() {
        text.push_str(&format!(" · {}", loc.function));
    }
    clip_chars(&text, 220)
}

/// FNV-1a 32 位：对 UTF-8 字节逐字节计算，与 JS `fnv1a32` 完全一致。
pub fn fnv1a32(text: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in text.as_bytes() {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// 稳定错误码：`FE-<KIND>-<8位FNV>`。
pub fn error_code(kind: CrashKind, message: &str) -> String {
    let normalized = normalize_crash_message(message);
    let hash = fnv1a32(&format!("{}|{}", kind.as_str(), normalized));
    format!("FE-{}-{:08X}", kind.prefix(), hash)
}

/// 一条合并后的前端崩溃记录（camelCase 便于前端直接消费）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashRecord {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub kind_label: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub normalized: String,
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub first_seen: u64,
    #[serde(default)]
    pub last_seen: u64,
    #[serde(default)]
    pub view: String,
    #[serde(default)]
    pub state_path: String,
    #[serde(default)]
    pub task_stage: String,
    #[serde(default)]
    pub recent_actions: Vec<String>,
    #[serde(default)]
    pub stack: String,
    /// 首个可定位帧（模块:行:列 · 函数），供恢复卡片 / 下一轮复现定位。
    #[serde(default)]
    pub module_location: String,
    #[serde(default)]
    pub hint: String,
}

impl CrashRecord {
    /// 从命令入参构造：所有字段限长；空消息兜底成「未知错误」，不会写入空记录。
    pub fn from_inputs(
        message: &str,
        source: Option<&str>,
        stack: Option<&str>,
        view: Option<&str>,
        state_path: Option<&str>,
        task_stage: Option<&str>,
        recent_actions: Option<&[String]>,
        now_ms: u64,
    ) -> Self {
        let source = clip_chars(source.unwrap_or("window-error").trim(), 80);
        let source = if source.is_empty() { "window-error".to_string() } else { source };
        let raw = clean_ws(message, MAX_MESSAGE);
        let message = if raw.is_empty() { "未知错误".to_string() } else { raw };
        let kind = classify_crash(&source, &message);
        let code = error_code(kind, &message);
        let actions = recent_actions
            .map(|items| {
                items
                    .iter()
                    .rev()
                    .take(MAX_RECENT_ACTIONS)
                    .rev()
                    .map(|s| clip_chars(s, 120))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let state_path = clip_chars(state_path.unwrap_or("S"), 120);
        let view = clip_chars(view.unwrap_or("boot"), 80);
        let task_stage = clip_chars(task_stage.unwrap_or("idle"), 80);
        let stack = clip_chars(stack.unwrap_or(""), 2000);
        let module_location = parse_stack_location(&stack)
            .map(|loc| format_stack_location(&loc))
            .unwrap_or_default();
        let hint = crash_reason(kind, &code, &message);
        Self {
            code,
            kind: kind.as_str().to_string(),
            kind_label: kind.label().to_string(),
            source,
            normalized: normalize_crash_message(&message),
            message,
            count: 1,
            first_seen: now_ms,
            last_seen: now_ms,
            view: if view.is_empty() { "boot".to_string() } else { view },
            state_path: if state_path.is_empty() { "S".to_string() } else { state_path },
            task_stage: if task_stage.is_empty() { "idle".to_string() } else { task_stage },
            recent_actions: actions,
            stack,
            module_location,
            hint,
        }
    }

    /// 从 JSON 对象解析（命令层只做薄包装；也便于单测）。
    /// 错误码始终由本地分类 + 归一化文案重新计算，忽略外部传入的 code，保证合并键稳定。
    pub fn from_value(value: Option<&Value>, now_ms: u64) -> Self {
        let v = value.filter(|x| x.is_object()).cloned().unwrap_or(Value::Null);
        let get = |k: &str| v.get(k).and_then(|x| x.as_str());
        let actions: Vec<String> = v
            .get("recentActions")
            .and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let mut record = Self::from_inputs(
            get("message").unwrap_or(""),
            get("source").or_else(|| get("kind")),
            get("stack"),
            get("view"),
            get("statePath"),
            get("taskStage"),
            Some(&actions),
            now_ms,
        );
        if let Some(loc) = get("moduleLocation") {
            let trimmed = loc.trim();
            if !trimmed.is_empty() {
                record.module_location = clip_chars(trimmed, 200);
            }
        }
        record
    }
}

/// 人话原因：哪里错了 + 下一步能做什么。
pub fn crash_reason(kind: CrashKind, code: &str, message: &str) -> String {
    match kind {
        CrashKind::TdzError => {
            let binding = extract_tdz_binding(message).unwrap_or_default();
            if binding.is_empty() {
                format!("页面初始化顺序异常，脚本中断导致界面没有绘制。错误码 {} 已记录到本机；可以先重载当前视图，仍失败再回到项目列表，源码不会被改动。", code)
            } else {
                format!("页面初始化顺序异常（{} 在声明前被读取），脚本中断导致界面没有绘制。错误码 {} 已记录到本机；可以先重载当前视图，仍失败再回到项目列表，源码不会被改动。", binding, code)
            }
        }
        CrashKind::NullState => format!("界面状态读取到了空值，页面暂时无法绘制。错误码 {} 已记录到本机；建议先重载当前视图或回到项目列表，项目文件不会被改动。", code),
        CrashKind::IpcError => format!("本机服务暂时没有响应（错误码 {}）。请先重试或重载当前视图；仍失败可复制本机诊断。", code),
        CrashKind::PromiseError => format!("有一个异步任务失败且没有被处理（错误码 {}），页面可能没有刷新完整。建议重载当前视图，项目文件不会被改动。", code),
        CrashKind::RenderError => format!("页面渲染时遇到异常（错误码 {}），已记录到本机。可以重载当前视图或回到项目列表。", code),
        CrashKind::WindowError | CrashKind::Unknown => format!("页面脚本遇到异常（错误码 {}），已记录到本机。建议先重载当前视图；反复出现可复制本机诊断。", code),
    }
}

/// 把一条新记录合并进本地列表：相同错误码累计次数、刷新最近时间并保留首次时间。
/// 返回值第二项表示是否命中已有错误码（merged）。
pub fn merge_record(entries: &mut Vec<CrashRecord>, incoming: CrashRecord) -> (CrashRecord, bool) {
    if let Some(existing) = entries.iter_mut().find(|e| e.code == incoming.code) {
        existing.count = existing.count.saturating_add(incoming.count.max(1));
        existing.last_seen = incoming.last_seen.max(existing.last_seen);
        if existing.first_seen == 0 || (incoming.first_seen > 0 && incoming.first_seen < existing.first_seen) {
            existing.first_seen = incoming.first_seen;
        }
        if !incoming.message.is_empty() {
            existing.message = incoming.message.clone();
        }
        if !incoming.stack.is_empty() {
            existing.stack = incoming.stack.clone();
        }
        if !incoming.module_location.is_empty() {
            existing.module_location = incoming.module_location.clone();
        }
        if !incoming.view.is_empty() {
            existing.view = incoming.view.clone();
        }
        if !incoming.state_path.is_empty() {
            existing.state_path = incoming.state_path.clone();
        }
        if !incoming.task_stage.is_empty() {
            existing.task_stage = incoming.task_stage.clone();
        }
        if !incoming.recent_actions.is_empty() {
            existing.recent_actions = incoming.recent_actions.clone();
        }
        return (existing.clone(), true);
    }
    let mut rec = incoming;
    if rec.count == 0 {
        rec.count = 1;
    }
    entries.push(rec.clone());
    if entries.len() > MAX_CRASH_ENTRIES {
        entries.sort_by_key(|e| e.last_seen);
        let cut = entries.len() - MAX_CRASH_ENTRIES;
        entries.drain(0..cut);
    }
    (rec, false)
}

/// 本地崩溃日志文件路径（应用数据目录下的 local-insights/frontend-crashes.json）。
pub fn crash_log_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("local-insights").join(FILE_NAME)
}

fn read_entries(path: &Path) -> Vec<CrashRecord> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<CrashRecord>>(&text).ok())
        .unwrap_or_default()
}

fn write_entries(path: &Path, entries: &[CrashRecord]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建本机错误日志目录失败：{}", e))?;
    }
    let body = serde_json::to_string_pretty(entries).map_err(|e| format!("序列化本机错误日志失败：{}", e))?;
    std::fs::write(path, body).map_err(|e| format!("写入本机错误日志失败：{}", e))
}

/// 在指定目录记录一条崩溃（供命令层与单测使用）：读取 → 合并 → 写回。
pub fn record_crash_in_dir(dir: &Path, incoming: CrashRecord) -> Result<(CrashRecord, bool), String> {
    let path = dir.join(FILE_NAME);
    let mut entries = read_entries(&path);
    let (record, merged) = merge_record(&mut entries, incoming);
    write_entries(&path, &entries)?;
    Ok((record, merged))
}

/// 只读最近崩溃（按最近出现时间倒序）。
pub fn list_crashes_in_dir(dir: &Path, limit: usize) -> Vec<CrashRecord> {
    let mut entries = read_entries(&dir.join(FILE_NAME));
    entries.sort_by_key(|e| std::cmp::Reverse(e.last_seen));
    entries.truncate(limit.clamp(1, MAX_CRASH_ENTRIES));
    entries
}

/// 一条开发态崩溃结构化日志：模块定位 + 原始堆栈，便于下一轮自升级直接复现。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevCrashLogEntry {
    #[serde(default)]
    pub at: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub view: String,
    #[serde(default)]
    pub state_path: String,
    #[serde(default)]
    pub task_stage: String,
    #[serde(default)]
    pub module: String,
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub column: u32,
    #[serde(default)]
    pub function_name: String,
    #[serde(default)]
    pub module_location: String,
    #[serde(default)]
    pub stack: String,
    #[serde(default)]
    pub recent_actions: Vec<String>,
    #[serde(default)]
    pub dev: bool,
    #[serde(default)]
    pub local_only: bool,
}

/// 开发态崩溃结构化日志文件路径（`local-insights/dev-crash-log.jsonl`）。
pub fn dev_crash_log_path(dir: &Path) -> PathBuf {
    dir.join(DEV_LOG_FILE)
}

/// 从命令入参构造开发态日志条目：字段限长、缺失模块定位时从堆栈首帧推导；
/// dev / localOnly 强制为 true，不含令牌等敏感内容。
pub fn dev_entry_from_value(value: Option<&Value>, now_ms: u64) -> DevCrashLogEntry {
    let v = value.filter(|x| x.is_object()).cloned().unwrap_or(Value::Null);
    let get = |k: &str| v.get(k).and_then(|x| x.as_str());
    let get_u32 = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse::<u64>().ok())))
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or(0)
    };
    let stack = clip_chars(get("stack").unwrap_or(""), 4000);
    let parsed = parse_stack_location(&stack);
    let mut module = clip_chars(get("module").unwrap_or("").trim(), 160);
    let mut line = get_u32("line");
    let mut column = get_u32("column");
    let mut function_name = clip_chars(get("functionName").unwrap_or("").trim(), 120);
    if let Some(loc) = parsed {
        if module.is_empty() {
            module = loc.module;
        }
        if line == 0 {
            line = loc.line;
        }
        if column == 0 {
            column = loc.column;
        }
        if function_name.is_empty() {
            function_name = loc.function;
        }
    }
    let module_location = {
        let raw = get("moduleLocation").unwrap_or("").trim();
        if !raw.is_empty() {
            clip_chars(raw, 200)
        } else {
            format_stack_location(&StackLocation {
                module: module.clone(),
                line,
                column,
                function: function_name.clone(),
            })
        }
    };
    let at = get("at")
        .map(|s| clip_chars(s.trim(), 64))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| now_ms.to_string());
    let recent_actions = v
        .get("recentActions")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .rev()
                .take(MAX_RECENT_ACTIONS)
                .rev()
                .filter_map(|x| x.as_str().map(|s| clip_chars(s, 120)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let raw_message = clean_ws(get("message").unwrap_or(""), MAX_MESSAGE);
    let kind = clip_chars(get("kind").unwrap_or("unknown").trim(), 40);
    let source = clip_chars(get("source").unwrap_or("window-error").trim(), 80);
    let view = clip_chars(get("view").unwrap_or("boot").trim(), 80);
    let state_path = clip_chars(get("statePath").unwrap_or("S").trim(), 120);
    let task_stage = clip_chars(get("taskStage").unwrap_or("idle").trim(), 80);
    DevCrashLogEntry {
        at,
        code: clip_chars(get("code").unwrap_or("").trim(), 48),
        kind: if kind.is_empty() { "unknown".to_string() } else { kind },
        source: if source.is_empty() { "window-error".to_string() } else { source },
        message: raw_message,
        view: if view.is_empty() { "boot".to_string() } else { view },
        state_path: if state_path.is_empty() { "S".to_string() } else { state_path },
        task_stage: if task_stage.is_empty() { "idle".to_string() } else { task_stage },
        module,
        line,
        column,
        function_name,
        module_location,
        stack,
        recent_actions,
        dev: true,
        local_only: true,
    }
}

/// 追加一条开发态崩溃日志（JSON Lines）：只写本机目录，超长时保留最近 N 条；
/// 已有损坏行会被忽略，不删除用户文件、不上传。
pub fn append_dev_crash_log_in_dir(dir: &Path, entry: DevCrashLogEntry) -> Result<DevCrashLogEntry, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建开发态崩溃日志目录失败：{}", e))?;
    let path = dev_crash_log_path(dir);
    let serialized = serde_json::to_string(&entry).map_err(|e| format!("序列化开发态崩溃日志失败：{}", e))?;
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = existing
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(String::from)
        .collect();
    lines.push(serialized);
    if lines.len() > MAX_DEV_LOG_LINES {
        let cut = lines.len() - MAX_DEV_LOG_LINES;
        lines.drain(0..cut);
    }
    let mut body = lines.join("\n");
    body.push('\n');
    std::fs::write(&path, body).map_err(|e| format!("写入开发态崩溃日志失败：{}", e))?;
    Ok(entry)
}

/// 只读最近开发态崩溃日志（按时间倒序，最近在前）。
pub fn list_dev_crash_logs_in_dir(dir: &Path, limit: usize) -> Vec<DevCrashLogEntry> {
    let text = std::fs::read_to_string(dev_crash_log_path(dir)).unwrap_or_default();
    let mut entries: Vec<DevCrashLogEntry> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<DevCrashLogEntry>(line).ok())
        .collect();
    let take = limit.clamp(1, MAX_DEV_LOG_LINES);
    if entries.len() > take {
        entries.drain(0..entries.len() - take);
    }
    entries.reverse();
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-error-recovery-{}-{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn tdz_error_is_classified_and_extracts_binding() {
        let msg = "ReferenceError: Cannot access 'E' before initialization";
        assert!(is_tdz_error(msg));
        assert_eq!(classify_crash("window-error", msg), CrashKind::TdzError);
        assert_eq!(extract_tdz_binding(msg).as_deref(), Some("E"));
        let code = error_code(CrashKind::TdzError, msg);
        assert!(code.starts_with("FE-TDZ-"), "{}", code);
        assert_eq!(code.len(), "FE-TDZ-".len() + 8);
        let reason = crash_reason(CrashKind::TdzError, &code, msg);
        assert!(reason.contains("E 在声明前被读取"), "{}", reason);
        assert!(reason.contains("重载当前视图"));
        assert!(reason.contains("不会"));
    }

    #[test]
    fn same_error_gets_same_code_and_whitespace_is_normalized() {
        let a = error_code(CrashKind::TdzError, "Cannot access 'E' before initialization");
        let b = error_code(CrashKind::TdzError, "  Cannot   access 'E'\nbefore initialization ");
        let c = error_code(CrashKind::TdzError, "Cannot access 'P' before initialization");
        assert_eq!(a, b, "仅空白不同的同一错误必须合并为同一码");
        assert_ne!(a, c, "不同绑定名应是不同错误码");
        let null = error_code(CrashKind::NullState, "TypeError: null is not an object (evaluating 'e.state')");
        assert!(null.starts_with("FE-NULL-"), "{}", null);
        assert!(error_code(CrashKind::Unknown, "x").starts_with("FE-ERR-"));
        assert!(error_code(CrashKind::PromiseError, "x").starts_with("FE-PROMISE-"));
    }

    #[test]
    fn classification_covers_null_ipc_promise_render_window() {
        assert_eq!(classify_crash("js-error", "TypeError: null is not an object (evaluating 'e.state')"), CrashKind::NullState);
        assert_eq!(classify_crash("state-guard", "任意"), CrashKind::NullState);
        assert_eq!(classify_crash("unhandled-rejection", "boom"), CrashKind::PromiseError);
        assert_eq!(classify_crash("window-error", "invoke failed: IPC unavailable"), CrashKind::IpcError);
        assert_eq!(classify_crash("render-error", "boom"), CrashKind::RenderError);
        assert_eq!(classify_crash("view:proto", "boom"), CrashKind::RenderError);
        assert_eq!(classify_crash("window-error", "普通脚本异常"), CrashKind::WindowError);
        assert_eq!(classify_crash("weird-source", "普通脚本异常"), CrashKind::Unknown);
    }

    #[test]
    fn duplicate_errors_merge_into_one_code_with_count() {
        let mut entries = Vec::new();
        let base = CrashRecord::from_inputs(
            "ReferenceError: Cannot access 'E' before initialization",
            Some("window-error"),
            Some("at app.js:1:1"),
            Some("proto"),
            Some("P.state"),
            Some("idle"),
            Some(&["切到原型页".to_string()]),
            1000,
        );
        let (first, merged1) = merge_record(&mut entries, base.clone());
        assert!(!merged1);
        assert_eq!(first.count, 1);
        let mut second = base.clone();
        second.last_seen = 5000;
        second.view = "ui".to_string();
        let (merged_rec, merged2) = merge_record(&mut entries, second);
        assert!(merged2);
        assert_eq!(merged_rec.code, first.code);
        assert_eq!(merged_rec.count, 2);
        assert_eq!(merged_rec.first_seen, 1000, "首次出现时间应保留");
        assert_eq!(merged_rec.last_seen, 5000);
        assert_eq!(merged_rec.view, "ui");
        assert_eq!(entries.len(), 1, "相同错误只保留一条记录");
        // 不同错误各自一条
        let other = CrashRecord::from_inputs(
            "TypeError: null is not an object (evaluating 'e.state')",
            Some("js-error"),
            None,
            None,
            None,
            None,
            None,
            6000,
        );
        let (_, merged3) = merge_record(&mut entries, other);
        assert!(!merged3);
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn record_and_list_persist_merged_counts_to_local_file() {
        let dir = temp_dir("persist");
        let first = CrashRecord::from_value(
            Some(&json!({
                "message": "ReferenceError: Cannot access 'E' before initialization",
                "source": "window-error",
                "view": "proto",
                "statePath": "P.state",
                "stack": "at main.js:1:1",
                "recentActions": ["a", "b"]
            })),
            100,
        );
        let (rec1, merged1) = record_crash_in_dir(&dir, first).unwrap();
        assert!(!merged1);
        assert_eq!(rec1.count, 1);
        let second = CrashRecord::from_inputs(
            "ReferenceError: Cannot access 'E' before initialization",
            Some("window-error"),
            None,
            Some("proto"),
            Some("P.state"),
            None,
            None,
            200,
        );
        let (rec2, merged2) = record_crash_in_dir(&dir, second).unwrap();
        assert!(merged2);
        assert_eq!(rec2.count, 2);
        assert_eq!(rec2.first_seen, 100);
        assert_eq!(rec2.last_seen, 200);
        assert!(dir.join(FILE_NAME).is_file(), "应写入本机日志文件");
        let listed = list_crashes_in_dir(&dir, 10);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].count, 2);
        assert_eq!(listed[0].code, rec1.code);
        // 外部传入的 code 一律忽略，由本地分类 + 归一化文案重新计算稳定错误码。
        let spoof = CrashRecord::from_value(
            Some(&json!({ "message": "x", "source": "weird-source", "code": "FE-FAKE-00000000" })),
            300,
        );
        let expected = error_code(CrashKind::Unknown, "x");
        assert_ne!(spoof.code, "FE-FAKE-00000000");
        assert_eq!(spoof.code, expected);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_log_file_is_tolerated_and_only_local() {
        let dir = temp_dir("corrupt");
        std::fs::write(dir.join(FILE_NAME), "{ not valid json").unwrap();
        let listed = list_crashes_in_dir(&dir, 10);
        assert!(listed.is_empty());
        let rec = CrashRecord::from_inputs(
            "TypeError: null is not an object (evaluating 'e.state')",
            Some("state-guard"),
            None,
            None,
            None,
            None,
            None,
            10,
        );
        let (merged_rec, merged) = record_crash_in_dir(&dir, rec).unwrap();
        assert!(!merged);
        assert!(merged_rec.code.starts_with("FE-NULL-"));
        assert_eq!(list_crashes_in_dir(&dir, 10).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn value_input_handles_null_and_limits_fields() {
        let rec = CrashRecord::from_value(None, 42);
        assert_eq!(rec.message, "未知错误");
        assert_eq!(rec.kind, "window_error");
        assert!(rec.code.starts_with("FE-WIN-"));
        assert_eq!(rec.view, "boot");
        assert_eq!(rec.state_path, "S");
        let long = "长".repeat(900);
        let rec = CrashRecord::from_value(
            Some(&json!({
                "message": long,
                "source": "window-error",
                "recentActions": (0..20).map(|i| format!("action-{}", i)).collect::<Vec<_>>(),
            })),
            42,
        );
        assert_eq!(rec.message.chars().count(), MAX_MESSAGE);
        assert_eq!(rec.recent_actions.len(), MAX_RECENT_ACTIONS);
        assert!(rec.recent_actions.last().unwrap().contains("19"));
    }

    #[test]
    fn stack_location_parses_chrome_firefox_and_normalizes_paths() {
        let chrome = "ReferenceError: Cannot access 'E' before initialization\n    at boot (http://localhost:1420/src/main.js:2773:9)";
        let loc = parse_stack_location(chrome).expect("应解析首个堆栈帧");
        assert_eq!(loc.module, "src/main.js");
        assert_eq!(loc.line, 2773);
        assert_eq!(loc.column, 9);
        assert_eq!(loc.function, "boot");
        assert_eq!(format_stack_location(&loc), "src/main.js:2773:9 · boot");

        let bare = "ReferenceError: x\n    at file:///Users/me/forge/src/main.js:12:3";
        let loc = parse_stack_location(bare).unwrap();
        assert_eq!(loc.module, "src/main.js");
        assert_eq!(loc.line, 12);
        assert_eq!(loc.column, 3);
        assert!(loc.function.is_empty());

        let firefox = "boot@http://localhost:1420/assets/index-abc.js?v=1:5:7";
        let loc = parse_stack_location(firefox).unwrap();
        assert_eq!(loc.module, "assets/index-abc.js");
        assert_eq!(loc.line, 5);
        assert_eq!(loc.column, 7);
        assert_eq!(loc.function, "boot");

        assert!(parse_stack_location("no stack frames here").is_none());
        assert_eq!(normalize_module_path("main.js"), "main.js");
    }

    #[test]
    fn crash_record_and_dev_log_derive_module_location_from_stack() {
        let stack = "ReferenceError: Cannot access 'E' before initialization\n    at boot (http://localhost:1420/src/main.js:2773:9)";
        let mut rec = CrashRecord::from_value(
            Some(&json!({
                "message": "ReferenceError: Cannot access 'E' before initialization",
                "source": "window-error",
                "stack": stack,
                "view": "boot"
            })),
            100,
        );
        assert_eq!(rec.module_location, "src/main.js:2773:9 · boot");
        let explicit = CrashRecord::from_value(
            Some(&json!({
                "message": "ReferenceError: Cannot access 'E' before initialization",
                "source": "window-error",
                "moduleLocation": "src/main.js:100:2 · render",
                "stack": stack
            })),
            200,
        );
        assert_eq!(explicit.module_location, "src/main.js:100:2 · render");

        let long_msg = "长".repeat(900);
        let entry = dev_entry_from_value(
            Some(&json!({
                "code": "FE-TDZ-DEADBEEF",
                "kind": "tdz_error",
                "source": "window-error",
                "message": long_msg,
                "stack": stack,
                "view": "boot",
                "statePath": "S.boot",
                "taskStage": "boot",
                "recentActions": (0..12).map(|i| format!("action-{}", i)).collect::<Vec<_>>(),
                "at": "2026-12-21T00:00:00.000Z"
            })),
            500,
        );
        assert_eq!(entry.module, "src/main.js");
        assert_eq!(entry.line, 2773);
        assert_eq!(entry.column, 9);
        assert_eq!(entry.function_name, "boot");
        assert_eq!(entry.module_location, "src/main.js:2773:9 · boot");
        assert_eq!(entry.message.chars().count(), MAX_MESSAGE);
        assert_eq!(entry.recent_actions.len(), MAX_RECENT_ACTIONS);
        assert!(entry.recent_actions.last().unwrap().contains("11"));
        assert!(entry.dev && entry.local_only);
        assert!(entry.stack.contains("before initialization"));

        // 合并时补全模块定位（旧记录没有该字段也能被新记录更新）。
        rec.module_location.clear();
        let mut entries = Vec::new();
        let (first, _) = merge_record(&mut entries, rec);
        assert!(first.module_location.is_empty());
        let incoming = CrashRecord::from_value(
            Some(&json!({
                "message": "ReferenceError: Cannot access 'E' before initialization",
                "source": "window-error",
                "moduleLocation": "src/main.js:2773:9 · boot"
            })),
            600,
        );
        let (merged, was_merged) = merge_record(&mut entries, incoming);
        assert!(was_merged);
        assert_eq!(merged.module_location, "src/main.js:2773:9 · boot");
    }

    #[test]
    fn dev_crash_log_appends_jsonl_rotates_and_tolerates_corrupt_lines() {
        let dir = temp_dir("devlog");
        let make = |i: usize| {
            dev_entry_from_value(
                Some(&json!({
                    "code": format!("FE-TDZ-{:08X}", i),
                    "message": "Cannot access 'E' before initialization",
                    "stack": format!("at boot (http://localhost:1420/src/main.js:{}:1)", 100 + i),
                    "recentActions": ["启动"]
                })),
                1000 + i as u64,
            )
        };
        let first = append_dev_crash_log_in_dir(&dir, make(1)).unwrap();
        assert_eq!(first.module, "src/main.js");
        assert!(dev_crash_log_path(&dir).is_file(), "应写入本机 dev-crash-log.jsonl");
        let mut broken = std::fs::OpenOptions::new()
            .append(true)
            .open(dev_crash_log_path(&dir))
            .unwrap();
        broken.write_all(b"{ broken json line\n").unwrap();
        append_dev_crash_log_in_dir(&dir, make(2)).unwrap();
        let listed = list_dev_crash_logs_in_dir(&dir, 10);
        assert_eq!(listed.len(), 2, "损坏行应被忽略且不影响读取");
        assert_eq!(listed[0].line, 102, "最近日志应排在前面");
        assert_eq!(listed[1].line, 101);
        assert_eq!(listed[0].module_location, "src/main.js:102:1 · boot");

        // 超量只保留最近 MAX_DEV_LOG_LINES 行（仍只写本机目录）。
        for i in 3..=(MAX_DEV_LOG_LINES + 5) {
            append_dev_crash_log_in_dir(&dir, make(i)).unwrap();
        }
        let text = std::fs::read_to_string(dev_crash_log_path(&dir)).unwrap();
        assert_eq!(text.lines().count(), MAX_DEV_LOG_LINES);
        let listed = list_dev_crash_logs_in_dir(&dir, 5);
        assert_eq!(listed.len(), 5);
        assert_eq!(listed[0].line, (100 + MAX_DEV_LOG_LINES + 5) as u32);
        let _ = std::fs::remove_dir_all(dir);
    }
}
