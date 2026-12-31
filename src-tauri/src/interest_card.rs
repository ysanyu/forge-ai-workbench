//! 工具库 · 抖音兴趣卡（interest-card-cli）。
//!
//! 依据官方《抖音兴趣卡 CLI 安装指南》
//! （`https://lf3-static.bytednsdoc.com/obj/eden-cn/nuptubqnuhbo/interest-card-cli-installation-guide.md?c=zhendi`）：
//! 1. 环境检查：Node.js >= 22、npm / npx、npm 官方源连通性、CLI、技能入口、Claude CLI；
//! 2. 安装 CLI 和配套技能：`npx -y --registry ... --@open-dy:registry=... @open-dy/interest-card-cli@beta install --skip-login --json --channel zhendi`
//!    （`--registry` 与 `--@open-dy:registry` 都不能省，渠道码从指南链接 `?c=` 读取）；
//! 3. 登录：`interest-card-cli login --json`，按返回的 `status` 给出授权链接 / 二维码引导；
//!    授权链接发出后在后台跑 `login --wait --link-sent --json`（最长约 10 分钟），结束后自动继续；
//! 4. 读取技能：直接读安装返回的 `data.entrySkill`（SKILL.md 绝对路径）；
//! 5. 列出兴趣卡：`interest-card-cli list --json`（支持 `--keyword` / `--page`）；
//! 6. 拉取到本地：`interest-card-cli pull <id> ./<目录> --json`（目录重名自动换名，绝不覆盖）；
//! 7. AI 协作：让 Claude Code CLI 在技能约束下生成 / 修改 / 发布兴趣卡。
//!
//! 铁律：不读取、拼接或要求用户提供 Cookie；登录只走 CLI；不删除用户文件；
//! 发布属于对外动作，提示词要求只有用户明确要求时才执行；日志不记录令牌。

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::Manager;

pub const GUIDE_URL: &str = "https://lf3-static.bytednsdoc.com/obj/eden-cn/nuptubqnuhbo/interest-card-cli-installation-guide.md?c=zhendi";
pub const CHANNEL_CODE: &str = "zhendi";
pub const NPM_REGISTRY: &str = "https://registry.npmjs.org/";
pub const CLI_PACKAGE_SPEC: &str = "@open-dy/interest-card-cli@beta";
pub const CLI_BIN: &str = "interest-card-cli";
pub const MIN_NODE_MAJOR: u32 = 22;
pub const SKILL_ENTRY_REL: &str = ".agents/skills/douyin-interest-card-cli/SKILL.md";
pub const CREATOR_CENTER_NEW_URL: &str = "https://creator.douyin.com/creator-micro/ai-application/creator?_withType=true&space=%22ai_ext_personal%22";

const STATE_DIR: &str = "interest-card";
const STATE_FILE: &str = "state.json";
const WORK_ROOT_FOLDER: &str = "ForgeInterestCards";
const MAX_SKILL_BYTES: u64 = 512 * 1024;
const MAX_PULLED: usize = 60;
const MAX_QR_BYTES: u64 = 6 * 1024 * 1024;
const LOGIN_WAIT_TIMEOUT_SECS: u64 = 15 * 60;

#[derive(Serialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum InterestEvent {
    Notice { message: String },
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PulledProject {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub updated_at_text: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub pulled_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct InterestState {
    #[serde(default)]
    pub entry_skill: String,
    #[serde(default)]
    pub cli_version: String,
    #[serde(default)]
    pub skill_agents: Vec<String>,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub installed_at: u64,
    #[serde(default)]
    pub pulled_projects: Vec<PulledProject>,
}

// ---------------------------------------------------------------------------
// 路径 / 状态文件
// ---------------------------------------------------------------------------

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn default_work_root() -> String {
    match home_dir() {
        Some(h) => h
            .join("Documents")
            .join(WORK_ROOT_FOLDER)
            .to_string_lossy()
            .to_string(),
        None => std::env::temp_dir()
            .join(WORK_ROOT_FOLDER)
            .to_string_lossy()
            .to_string(),
    }
}

pub fn default_entry_skill() -> String {
    match home_dir() {
        Some(h) => h.join(SKILL_ENTRY_REL).to_string_lossy().to_string(),
        None => String::new(),
    }
}

fn state_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|p| p.join(STATE_DIR).join(STATE_FILE))
        .map_err(|e| format!("无法获取应用数据目录：{}", e))
}

pub fn load_state_file(path: &Path) -> InterestState {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<InterestState>(&s).ok())
        .unwrap_or_default()
}

fn load_state(app: &tauri::AppHandle) -> InterestState {
    state_path(app).map(|p| load_state_file(&p)).unwrap_or_default()
}

fn save_state(app: &tauri::AppHandle, st: &InterestState) -> Result<(), String> {
    let path = state_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建兴趣卡状态目录失败（{}）：{}", parent.display(), e))?;
    }
    let raw = serde_json::to_string_pretty(st)
        .map_err(|e| format!("序列化兴趣卡状态失败：{}", e))?;
    std::fs::write(&path, raw)
        .map_err(|e| format!("保存兴趣卡状态失败（{}）：{}", path.display(), e))
}

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

fn tail_chars(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        s.to_string()
    } else {
        s.chars().skip(count - n).collect()
    }
}

fn strip_agent_env(cmd: &mut Command) {
    for key in [
        "CLAUDECODE",
        "AI_AGENT",
        "CLAUDE_PID",
        "CLAUDE_CODE_SSE_PORT",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDECODE_CHILD_SESSION",
        "CLAUDE_CODE_CHILD_SESSION",
    ] {
        cmd.env_remove(key);
    }
}

// ---------------------------------------------------------------------------
// 纯逻辑：渠道码 / 安装参数 / JSON 解析 / 输出归一
// ---------------------------------------------------------------------------

/// 从安装指南链接的 `?c=` 读取渠道码；没有就不要加 `--channel`，也不自己编。
pub fn channel_from_guide_url(url: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == "c" {
            let v = v.trim();
            if !v.is_empty()
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// 指南第 1 步的 npx 参数：`--registry` 与 `--@open-dy:registry` 都不能省；
/// 有渠道码时在命令末尾追加 `--channel <码>`。
pub fn install_args(channel: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "-y".to_string(),
        "--registry".to_string(),
        NPM_REGISTRY.to_string(),
        format!("--@open-dy:registry={}", NPM_REGISTRY),
        CLI_PACKAGE_SPEC.to_string(),
        "install".to_string(),
        "--skip-login".to_string(),
        "--json".to_string(),
    ];
    if let Some(c) = channel.map(str::trim).filter(|c| !c.is_empty()) {
        args.push("--channel".to_string());
        args.push(c.to_string());
    }
    args
}

pub fn install_command_line(channel: Option<&str>) -> String {
    format!("npx {}", install_args(channel).join(" "))
}

/// 从混有 npm 警告 / 日志的输出里提取所有 JSON 对象（按出现顺序）。
pub fn extract_json_objects(raw: &str) -> Vec<Value> {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let start = i;
            let mut depth = 0i32;
            let mut in_str = false;
            let mut esc = false;
            let mut end = None;
            let mut j = i;
            while j < bytes.len() {
                let c = bytes[j];
                if in_str {
                    if esc {
                        esc = false;
                    } else if c == b'\\' {
                        esc = true;
                    } else if c == b'"' {
                        in_str = false;
                    }
                } else if c == b'"' {
                    in_str = true;
                } else if c == b'{' {
                    depth += 1;
                } else if c == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(j + 1);
                        break;
                    }
                }
                j += 1;
            }
            if let Some(e) = end {
                if let Ok(v) = serde_json::from_str::<Value>(&raw[start..e]) {
                    out.push(v);
                    i = e;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// CLI 的 JSON 信封：优先取最后一个带 `ok` 字段的对象，否则取最后一个对象。
pub fn pick_cli_json(raw: &str) -> Option<Value> {
    let objs = extract_json_objects(raw);
    objs.iter()
        .rev()
        .find(|v| v.get("ok").is_some())
        .cloned()
        .or_else(|| objs.into_iter().last())
}

fn str_at(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        match v.get(*k) {
            Some(Value::String(s)) => {
                let t = s.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
            Some(Value::Number(n)) => return n.to_string(),
            Some(Value::Bool(b)) => return b.to_string(),
            _ => {}
        }
    }
    String::new()
}

fn string_list(v: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    match v {
        Some(Value::Array(arr)) => {
            for item in arr {
                let s = match item {
                    Value::String(s) => s.trim().to_string(),
                    Value::Object(_) => str_at(item, &["name", "id", "agent", "label"]),
                    _ => String::new(),
                };
                if !s.is_empty() && !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        Some(Value::String(s)) => {
            let s = s.trim();
            if !s.is_empty() {
                out.push(s.to_string());
            }
        }
        _ => {}
    }
    out
}

#[derive(Debug, Clone, Default)]
pub struct InstallOutcome {
    pub ok: bool,
    pub cli_version: String,
    pub agents: Vec<String>,
    pub entry_skill: String,
    pub error_message: String,
    pub error_code: String,
    pub install_command: String,
}

/// 解析第 1 步安装命令的 JSON 输出（指南：`ok:true` 成功；`ok:false` 且带
/// `error.details.installCommand` 时把该命令原样交给用户在终端执行）。
pub fn parse_install_output(raw: &str) -> InstallOutcome {
    let Some(v) = pick_cli_json(raw) else {
        return InstallOutcome::default();
    };
    let ok_flag = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false);
    let data = v.get("data").cloned().unwrap_or(Value::Null);
    let err = v.get("error").cloned().unwrap_or(Value::Null);
    let details = err.get("details").cloned().unwrap_or(Value::Null);
    let cli_version = data
        .get("cli")
        .map(|c| str_at(c, &["version"]))
        .unwrap_or_default();
    let mut outcome = InstallOutcome {
        ok: ok_flag,
        cli_version,
        agents: string_list(data.get("skills").and_then(|s| s.get("agents"))),
        entry_skill: str_at(&data, &["entrySkill", "entry_skill", "skillPath", "skill_path"]),
        error_message: str_at(&err, &["message"]),
        error_code: str_at(&err, &["code"]),
        install_command: str_at(&details, &["installCommand", "install_command", "command"]),
    };
    if !outcome.ok && outcome.error_message.is_empty() {
        outcome.error_message = str_at(&v, &["message"]);
    }
    outcome
}

/// 从一段文本里抠出第一个以 `https://creator.douyin.com/` 开头的完整链接
/// （指南要求回复里不能丢掉这个链接；中文 / 引号 / 括号前截断）。
pub fn extract_creator_url(text: &str) -> Option<String> {
    let idx = text.find("https://creator.douyin.com/")?;
    let rest = &text[idx..];
    let mut url = String::new();
    for c in rest.chars() {
        if c.is_whitespace() || !c.is_ascii() {
            break;
        }
        if matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | '*' | '`') {
            break;
        }
        url.push(c);
    }
    let trimmed = url
        .trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'))
        .to_string();
    if trimmed.len() > "https://creator.douyin.com/".len() {
        Some(trimmed)
    } else {
        None
    }
}

pub fn qr_data_url(path: &str) -> Option<String> {
    let p = Path::new(path);
    let meta = std::fs::metadata(p).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_QR_BYTES {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    let mime = match p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "image/png",
    };
    Some(format!("data:{};base64,{}", mime, B64.encode(&bytes)))
}

pub fn login_error_hint(code: &str, message: &str) -> String {
    let c = format!("{} {}", code, message).to_lowercase();
    if c.contains("browser_launch_failed") || c.contains("passport_qr_init_timeout") {
        return "这台机器出不了二维码：请改用「登录 / 获取授权链接」，在浏览器里打开链接并确认授权。"
            .to_string();
    }
    if c.contains("未登录")
        || c.contains("登录已过期")
        || c.contains("cookie")
        || c.contains("unauthorized")
        || c.contains("not logged")
        || c.contains("login required")
    {
        return "登录态无效或已过期：请重新点「登录 / 获取授权链接」完成授权。".to_string();
    }
    if c.contains("timeout")
        || c.contains("timed out")
        || c.contains("网络")
        || c.contains("network")
        || c.contains("econn")
        || c.contains("fetch failed")
    {
        return "网络请求失败：请检查网络 / 代理能否访问抖音，稍后重试；仍失败时在终端执行 `interest-card-cli login --json` 查看完整错误。"
            .to_string();
    }
    "请稍后重试；仍失败时在终端执行 `interest-card-cli login --json` 查看完整错误信息。"
        .to_string()
}

/// 把 `login --json` / `login --wait --link-sent --json` / `login --qr --json` 的输出
/// 归一成前端状态：`logged_in` / `awaiting_authorization` / `awaiting_scan` / `error`。
/// `userMessage` 必须原样保留（指南要求一字不改地给用户，里面有完整授权链接与有效期）。
pub fn parse_login_output(raw: &str, qr_requested: bool) -> Value {
    let Some(v) = pick_cli_json(raw) else {
        let detail = tail_chars(raw.trim(), 400);
        return json!({
            "ok": false,
            "status": "error",
            "userMessage": "",
            "authUrl": "",
            "expiresAtText": "",
            "qrImagePath": "",
            "qrDataUrl": "",
            "previousAttempt": null,
            "error": if detail.is_empty() {
                "interest-card-cli 没有返回任何内容".to_string()
            } else {
                format!("interest-card-cli 返回了无法识别的内容：{}", detail)
            },
            "errorCode": "",
            "hint": "请在终端执行 `interest-card-cli login --json` 查看完整输出；若提示未安装，先完成第 1 步安装。",
            "qrRequested": qr_requested,
        });
    };
    let ok_flag = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false);
    let data = v.get("data").cloned().unwrap_or(Value::Null);
    let err = v.get("error").cloned().unwrap_or(Value::Null);
    let status_raw = str_at(&data, &["status"]);
    let user_message = str_at(&data, &["userMessage", "user_message", "message"]);
    let expires = str_at(&data, &["expiresAtText", "expires_at_text"]);
    let qr_path = str_at(&data, &["qrImagePath", "qr_image_path"]);
    let previous = data
        .get("previousAttempt")
        .or_else(|| data.get("previous_attempt"))
        .cloned()
        .filter(|x| !x.is_null());
    let auth_url = extract_creator_url(&user_message).unwrap_or_default();

    let mut status = "error".to_string();
    let mut error = String::new();
    let mut hint = String::new();
    let mut error_code = String::new();

    if ok_flag {
        match status_raw.as_str() {
            "awaiting_authorization" => {
                status = "awaiting_authorization".to_string();
                if user_message.is_empty() {
                    hint = "CLI 说正在等待授权，但没有返回授权说明（data.userMessage）：请重新点「重新获取授权链接」；仍不行时在终端执行 `interest-card-cli login --json` 查看输出。".to_string();
                } else if auth_url.is_empty() {
                    hint = "授权说明里没有以 https://creator.douyin.com/ 开头的链接：请按上面的原文操作；链接丢失时重新点「重新获取授权链接」。".to_string();
                }
            }
            "awaiting_scan" => {
                status = "awaiting_scan".to_string();
            }
            _ => {
                status = "logged_in".to_string();
            }
        }
    } else {
        error_code = str_at(&err, &["code"]);
        error = {
            let m = str_at(&err, &["message"]);
            if !m.is_empty() {
                m
            } else if !user_message.is_empty() {
                user_message.clone()
            } else {
                "interest-card-cli 返回 ok:false".to_string()
            }
        };
        hint = login_error_hint(&error_code, &error);
    }

    json!({
        "ok": ok_flag,
        "status": status,
        "userMessage": user_message,
        "authUrl": auth_url,
        "expiresAtText": expires,
        "qrImagePath": qr_path,
        "qrDataUrl": "",
        "previousAttempt": previous,
        "error": error,
        "errorCode": error_code,
        "hint": hint,
        "qrRequested": qr_requested,
    })
}

fn attach_qr(out: &mut Value) {
    if out.get("status").and_then(|s| s.as_str()) != Some("awaiting_scan") {
        return;
    }
    let p = out
        .get("qrImagePath")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    if !p.is_empty() {
        if let Some(data) = qr_data_url(&p) {
            out["qrDataUrl"] = json!(data);
        }
    }
    if out["qrDataUrl"].as_str().unwrap_or("").is_empty() {
        out["hint"] = json!(if p.is_empty() {
            "CLI 没有返回二维码图片路径（data.qrImagePath）：请点「重新生成二维码」，或改用「登录 / 获取授权链接」。".to_string()
        } else {
            format!(
                "二维码图片读取失败（{}）：请点「重新生成二维码」，或改用「登录 / 获取授权链接」。",
                p
            )
        });
    }
}

pub fn parse_node_major(raw: &str) -> Option<u32> {
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty())?;
    let token = line.split_whitespace().next()?;
    let digits: String = token
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u32>().ok()
}

pub fn parse_cli_version(raw: &str) -> String {
    if let Some(v) = pick_cli_json(raw) {
        let data = v.get("data").cloned().unwrap_or(Value::Null);
        let from_cli = data
            .get("cli")
            .map(|c| str_at(c, &["version"]))
            .unwrap_or_default();
        if !from_cli.is_empty() {
            return from_cli;
        }
        let from_data = str_at(&data, &["version"]);
        if !from_data.is_empty() {
            return from_data;
        }
        let from_root = str_at(&v, &["version"]);
        if !from_root.is_empty() {
            return from_root;
        }
    }
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let cleaned = line
        .trim_start_matches("interest-card-cli")
        .trim()
        .trim_start_matches('v')
        .trim();
    if cleaned.chars().any(|c| c.is_ascii_digit()) {
        tail_chars(cleaned, 40)
    } else {
        String::new()
    }
}

pub fn normalize_project(v: &Value) -> Value {
    let id = str_at(v, &["id", "projectId", "project_id", "cardId", "card_id"]);
    let name = str_at(v, &["name", "title", "projectName", "project_name"]);
    let url = str_at(v, &["url", "link", "creatorUrl", "creator_url", "href"]);
    let updated = str_at(
        v,
        &[
            "updatedAtText",
            "updated_at_text",
            "updatedText",
            "updatedAt",
            "updated_at",
        ],
    );
    let mut obj = v.clone();
    if let Some(map) = obj.as_object_mut() {
        map.insert("id".into(), json!(id));
        map.insert("name".into(), json!(name));
        map.insert("url".into(), json!(url));
        map.insert("updatedAtText".into(), json!(updated));
    }
    obj
}

/// 目录名：优先用项目名的英文 / 拼音（这里只保留 ASCII），中文名退回 `card-<id>`；
/// 已存在时由 `unique_child_dir` 换名，绝不覆盖。
pub fn slug_for_dir(name: &str, id: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if (c == '-' || c == '_' || c.is_whitespace())
            && !out.is_empty()
            && !out.ends_with('-')
        {
            out.push('-');
        }
        if out.len() >= 32 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if !trimmed.is_empty() {
        return trimmed;
    }
    let mut id_slug = String::new();
    for c in id.chars() {
        if c.is_ascii_alphanumeric() {
            id_slug.push(c.to_ascii_lowercase());
        }
        if id_slug.len() >= 20 {
            break;
        }
    }
    if id_slug.is_empty() {
        "card".to_string()
    } else {
        format!("card-{}", id_slug)
    }
}

pub fn unique_child_dir(root: &Path, slug: &str) -> PathBuf {
    for n in 1..=999u32 {
        let name = if n == 1 {
            slug.to_string()
        } else {
            format!("{}-{}", slug, n)
        };
        let dir = root.join(&name);
        if !dir.exists() {
            return dir;
        }
    }
    root.join(format!("{}-{}", slug, now_ms()))
}

/// 组装 Claude 协作提示词：先读技能入口文件，再按技能与官方指南操作；
/// 不读 Cookie、发布需用户明确要求、报错要说原因和下一步。
/// `style_block` 非空时（用户在 Claude 输入框选了资产风格预设）注入视觉 / 资产风格要求。
pub fn build_chat_prompt(
    entry_skill: &str,
    request: &str,
    mode_label: &str,
    work_dir: &Path,
    style_block: &str,
) -> String {
    let style = style_block.trim();
    let mut combat_text = request.to_string();
    for rel in [".forge/interest-card-design.md", "DESIGN.md", ".forge/interest-card-balance.json"] {
        if let Ok(t) = std::fs::read_to_string(work_dir.join(rel)) {
            combat_text.push_str("\n");
            combat_text.push_str(&t);
        }
    }
    let combat_section = crate::combat_feel::prompt_block_if_combat(&combat_text, "canvas");
    let style_section = if style.is_empty() {
        String::new()
    } else {
        format!(
            "\n【资产风格（用户在 Claude 输入框选择的风格预设）】\n{}\n\
- 硬性要求：卡面 UI 与所有资产（背景、插画、图标、角色、道具、特效、字体、圆角与配色）必须严格按这份资产风格预设生成：色板 HEX、造型、材质、笔触、光影都要一致，不得混入其它风格或退回技能默认风格。\n\
- 生成任何资产 / 图片前先按该风格确定配色与造型规则；工程「美术资产」页签已有生成 / 确认的素材时必须优先使用这些素材文件。\n\
- 与兴趣卡技能的规范或准入要求冲突时以技能为准（但视觉风格以本预设为准）。\n\
{guard}\n",
            tail_chars(style, 4000),
            guard = crate::style_guard::block()
        )
    };
    format!(
        "你是 Forge「抖音兴趣卡」工具里的协作助手。任务：{mode_label}。\n\n\
【必须遵守：先读兴趣卡技能】\n\
1. 先用 Read 工具读取兴趣卡技能入口文件：{entry}\n\
   之后所有 CLI 与技能用法都以这份 douyin-interest-card-cli skill 为准；skill 里提到的工程内其它技能文件也按说明读取；也可以执行 `interest-card-cli --help` 查看命令。\n\
2. 所有 interest-card-cli 命令都带 `--json`，按返回的 JSON 判断下一步。\n\
3. 修改 / 新建 / 发布前先按技能里的准入校验与确认规则执行；用户需求方向明确且校验通过时直接推进，不要反复让用户确认「建好了」。\n\n\
【当前工程】\n- 工作目录：{dir}\n{style_section}{combat_section}\n\
【默认开启音效（统一纪律）】\n\
- 所有兴趣卡默认开启音效（除非用户本次需求明确写「不要音效 / 静音 / 关闭音效」）：普通兴趣卡在 feed/feed-card.json 配置合规 BgMusicUrl 且 BgmConfig.auto_play=true（宿主播放背景音乐，不在卡内自实现 BGM 播放器）；小游戏 / 有交互的卡片在卡面与落地页默认接入交互音效（切开 / 点击 / 得分 / 失败等关键反馈，可用 WebAudio 合成或平台合规音频，在首次用户手势里解锁），不要默认静音。\n\n\
{ui_rule}\n\n\
{ic_rules}\n\n\
【用户需求】\n{request}\n\n\
【硬性约束】\n\
- 绝不读取、拼接或要求用户提供 Cookie / 登录令牌；登录只走 `interest-card-cli login --json`，需要用户确认时在回复里给出完整授权链接与过期时间，并停下来等用户。\n\
- 发布（publish）属于对外动作：只有用户本次需求明确要求发布时才执行；否则改完后告诉用户如何确认与发布，不要擅自发布。\n\
- 遇到报错要说明原因和用户下一步能做什么，不要静默重试，也不要编造成功。\n\
- 不要删除用户已有文件，不要改动工作目录以外的路径。\n\
- 完成后用中文简明总结：改了什么 / 工程在哪 / 下一步（预览、截图或发布）。",
        entry = entry_skill,
        dir = work_dir.display(),
        style_section = style_section,
        combat_section = combat_section,
        ui_rule = crate::ui_rule::block(),
        ic_rules = crate::interest_card_rules::block(),
        request = request,
        mode_label = mode_label,
    )
}

// ---------------------------------------------------------------------------
// 进程执行
// ---------------------------------------------------------------------------

fn find_tool(name: &str) -> Option<PathBuf> {
    if let Ok(p) = which::which(name) {
        return Some(p);
    }
    if let Some(p) = crate::path_ext::candidate_paths(name).into_iter().next() {
        return Some(p);
    }
    if cfg!(windows) {
        let alt = format!("{}.cmd", name);
        if let Ok(p) = which::which(&alt) {
            return Some(p);
        }
        if let Some(p) = crate::path_ext::candidate_paths(&alt).into_iter().next() {
            return Some(p);
        }
    }
    None
}

pub fn find_cli() -> Option<PathBuf> {
    find_tool(CLI_BIN)
}

fn build_program_cmd(bin: &Path, args: &[String]) -> Command {
    #[cfg(windows)]
    let mut cmd = {
        let ext = bin
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "cmd" || ext == "bat" {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(bin);
            c
        } else {
            Command::new(bin)
        }
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    strip_agent_env(&mut cmd);
    cmd
}

fn cmd_output_line(path: &Path, arg: &str, timeout_secs: u64, label: &str) -> Result<String, String> {
    let mut cmd = build_program_cmd(path, &[arg.to_string()]);
    let out = crate::video_tool::run_cmd_with_timeout(
        &mut cmd,
        Duration::from_secs(timeout_secs),
        label,
    )?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Ok(if !stdout.is_empty() { stdout } else { stderr })
}

fn run_cli_capture(
    bin: &Path,
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
    label: &str,
) -> Result<(bool, String, String), String> {
    let mut cmd = build_program_cmd(bin, args);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let out = crate::video_tool::run_cmd_with_timeout(&mut cmd, timeout, label)?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

fn combine_output(stdout: &str, stderr: &str) -> String {
    if pick_cli_json(stdout).is_some() {
        stdout.to_string()
    } else {
        format!("{}\n{}", stdout, stderr)
    }
}

fn append_log_line(merged: &mut String, raw_line: &str, emit: &dyn Fn(String)) {
    let line = raw_line.replace('\r', "");
    if line.trim().is_empty() {
        return;
    }
    merged.push_str(&line);
    merged.push('\n');
    if merged.len() > 200_000 {
        let mut cut = merged.len() - 120_000;
        while cut < merged.len() && !merged.is_char_boundary(cut) {
            cut += 1;
        }
        merged.drain(..cut);
    }
    emit(line);
}

/// 流式执行命令：stdout / stderr 逐行合并喂给 `emit`，返回 (是否成功, 合并输出)。
fn run_streaming_cmd(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
    emit: &dyn Fn(String),
) -> Result<(bool, String), String> {
    let mut cmd = build_program_cmd(program, args);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let mut child = cmd.spawn().map_err(|e| {
        format!(
            "无法执行 {}：{}。请确认 Node.js / npx 已正确安装后重试。",
            program.display(),
            e
        )
    })?;
    let pid = child.id();
    crate::busy::global().add_pid(pid);

    let (tx, rx) = mpsc::channel::<String>();
    let mut handles = Vec::new();
    if let Some(out) = child.stdout.take() {
        let tx = tx.clone();
        handles.push(std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        }));
    }
    if let Some(err) = child.stderr.take() {
        let tx = tx.clone();
        handles.push(std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        }));
    }
    drop(tx);

    let start = Instant::now();
    let mut merged = String::new();
    let mut timed_out = false;
    let mut exit_ok = false;
    loop {
        while let Ok(line) = rx.try_recv() {
            append_log_line(&mut merged, &line, emit);
        }
        match child.try_wait() {
            Ok(Some(st)) => {
                exit_ok = st.success();
                break;
            }
            Ok(None) => {
                if start.elapsed() > timeout {
                    timed_out = true;
                    let _ = crate::tasks::kill_tree(pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(_) => break,
        }
    }
    for h in handles {
        let _ = h.join();
    }
    while let Ok(line) = rx.try_recv() {
        append_log_line(&mut merged, &line, emit);
    }
    crate::busy::global().remove_pid(pid);
    if timed_out {
        return Err(format!(
            "命令执行超时（超过 {} 秒），已终止进程。请检查网络 / 代理后重试。",
            timeout.as_secs()
        ));
    }
    Ok((exit_ok, merged))
}

// ---------------------------------------------------------------------------
// 环境检查
// ---------------------------------------------------------------------------

fn env_item(id: &str, label: &str, ok: bool, detail: String, next: String) -> Value {
    json!({
        "id": id,
        "label": label,
        "ok": ok,
        "detail": detail,
        "next": next,
    })
}

fn registry_check() -> Value {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build();
    match client {
        Ok(c) => match c
            .get("https://registry.npmjs.org/-/ping")
            .header("Accept", "application/json")
            .send()
        {
            Ok(resp) if resp.status().is_success() => env_item(
                "registry",
                "npm 官方源",
                true,
                "可访问 https://registry.npmjs.org/".to_string(),
                String::new(),
            ),
            Ok(resp) => env_item(
                "registry",
                "npm 官方源",
                false,
                format!(
                    "访问 https://registry.npmjs.org/ 返回 HTTP {}",
                    resp.status().as_u16()
                ),
                "确认网络 / 代理允许访问 npm 官方源后重试；安装命令已显式指定 --registry 与 --@open-dy:registry。".to_string(),
            ),
            Err(e) => env_item(
                "registry",
                "npm 官方源",
                false,
                format!(
                    "无法访问 https://registry.npmjs.org/：{}",
                    tail_chars(&e.to_string(), 160)
                ),
                "请检查网络或代理设置（系统代理 / npm 的 proxy 配置），确认终端里 `curl -I https://registry.npmjs.org/` 能通后重试。".to_string(),
            ),
        },
        Err(e) => env_item(
            "registry",
            "npm 官方源",
            false,
            format!("无法创建 HTTP 客户端：{}", e),
            "请稍后重试。".to_string(),
        ),
    }
}

fn node_check() -> (Value, bool) {
    match find_tool("node") {
        Some(p) => {
            let raw = cmd_output_line(&p, "-v", 8, "检查 Node.js 版本").unwrap_or_default();
            match parse_node_major(&raw) {
                Some(maj) if maj >= MIN_NODE_MAJOR => (
                    env_item(
                        "node",
                        "Node.js",
                        true,
                        format!(
                            "Node.js {}（{}）",
                            raw.lines().next().unwrap_or("").trim(),
                            p.display()
                        ),
                        String::new(),
                    ),
                    true,
                ),
                Some(maj) => (
                    env_item(
                        "node",
                        "Node.js",
                        false,
                        format!(
                            "Node.js 主版本 {} 过低（需要 {} 及以上；{}）",
                            maj,
                            MIN_NODE_MAJOR,
                            p.display()
                        ),
                        format!(
                            "请安装 Node.js {} 及以上：到 https://nodejs.org/ 下载 LTS，或用 nvm 执行 `nvm install {}` 并设为默认后重启 Forge 再点「重新检查环境」。",
                            MIN_NODE_MAJOR, MIN_NODE_MAJOR
                        ),
                    ),
                    false,
                ),
                None => (
                    env_item(
                        "node",
                        "Node.js",
                        false,
                        format!(
                            "找到 Node.js（{}）但无法确认版本：{}",
                            p.display(),
                            if raw.is_empty() {
                                "命令无输出".to_string()
                            } else {
                                tail_chars(&raw, 120)
                            }
                        ),
                        "确认终端 `node -v` 能输出版本号（>= 22）后重启 Forge 重试。".to_string(),
                    ),
                    false,
                ),
            }
        }
        None => (
            env_item(
                "node",
                "Node.js",
                false,
                "未找到 Node.js".to_string(),
                format!(
                    "请安装 Node.js {} 及以上（https://nodejs.org/），安装后重启 Forge（会从常见安装路径重新查找）再点「重新检查环境」。",
                    MIN_NODE_MAJOR
                ),
            ),
            false,
        ),
    }
}

fn npm_check() -> (Value, bool) {
    let npm = find_tool("npm");
    let npx = find_tool("npx");
    let ok = npm.is_some() && npx.is_some();
    let detail = if ok {
        format!(
            "npm：{} · npx：{}",
            npm.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            npx.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
        )
    } else {
        let mut missing = Vec::new();
        if npm.is_none() {
            missing.push("npm");
        }
        if npx.is_none() {
            missing.push("npx");
        }
        format!("未找到：{}", missing.join(" / "))
    };
    (
        env_item(
            "npm",
            "npm / npx",
            ok,
            detail,
            if ok {
                String::new()
            } else {
                "npm 与 npx 随 Node.js 一起安装：请安装 Node.js 22 及以上（https://nodejs.org/）后重启 Forge 再重试。".to_string()
            },
        ),
        ok,
    )
}

/// 完整环境检查：Node.js / npm·npx / npm 官方源 / interest-card-cli / 技能入口 / Claude CLI。
pub fn env_report(app: &tauri::AppHandle) -> Value {
    let cfg = crate::config::load(app);
    let saved = load_state(app);

    let (node_item, node_ok) = node_check();
    let (npm_item, npm_ok) = npm_check();
    let registry_item = registry_check();

    let (cli_item, cli_ok, cli_path, cli_version) = match find_cli() {
        Some(p) => {
            let raw = cmd_output_line(&p, "--version", 15, "检查 interest-card-cli 版本").unwrap_or_default();
            let ver = parse_cli_version(&raw);
            let ver = if ver.is_empty() {
                saved.cli_version.clone()
            } else {
                ver
            };
            let detail = if ver.is_empty() {
                format!("已安装 interest-card-cli（{}）", p.display())
            } else {
                format!("已安装 interest-card-cli {}（{}）", ver, p.display())
            };
            (
                env_item("cli", "interest-card-cli", true, detail, String::new()),
                true,
                p.to_string_lossy().to_string(),
                ver,
            )
        }
        None => (
            env_item(
                "cli",
                "interest-card-cli",
                false,
                "尚未安装 interest-card-cli".to_string(),
                "点击下方「一键安装 CLI 和配套技能」。".to_string(),
            ),
            false,
            String::new(),
            saved.cli_version.clone(),
        ),
    };

    let entry = resolve_entry_skill(&saved);
    let entry_exists = !entry.is_empty() && Path::new(&entry).is_file();
    let skill_item = env_item(
        "skill",
        "兴趣卡技能入口",
        entry_exists,
        if entry_exists {
            format!("技能入口已就绪：{}", entry)
        } else {
            format!(
                "尚未找到技能入口：{}",
                if entry.is_empty() {
                    "~/.agents/skills/douyin-interest-card-cli/SKILL.md"
                } else {
                    &entry
                }
            )
        },
        if entry_exists {
            String::new()
        } else {
            "先完成第 1 步「安装 CLI 和配套技能」；安装成功后会按返回的 data.entrySkill 识别技能入口。".to_string()
        },
    );

    let (claude_item, claude_ok) = match crate::claude_runner::find_claude(cfg.claude_bin.as_deref()) {
        Ok(p) => (
            env_item("claude", "Claude CLI", true, format!("已找到：{}", p), String::new()),
            true,
        ),
        Err(e) => (
            env_item(
                "claude",
                "Claude CLI",
                false,
                e,
                "在「设置」里指定 Claude CLI 路径，或安装 Claude Code 后重启 Forge。".to_string(),
            ),
            false,
        ),
    };

    let registry_ok = registry_item
        .get("ok")
        .and_then(|b| b.as_bool())
        .unwrap_or(false);
    let all_ok = node_ok && npm_ok && registry_ok && cli_ok && entry_exists && claude_ok;

    json!({
        "ok": all_ok,
        "items": [node_item, npm_item, registry_item, cli_item, skill_item, claude_item],
        "nodeOk": node_ok,
        "npmOk": npm_ok,
        "registryOk": registry_ok,
        "cliOk": cli_ok,
        "skillOk": entry_exists,
        "claudeOk": claude_ok,
        "installed": cli_ok && entry_exists,
        "cliPath": cli_path,
        "cliVersion": cli_version,
        "entrySkill": entry,
        "entrySkillExists": entry_exists,
        "workDir": default_work_root(),
        "guideUrl": GUIDE_URL,
        "channel": CHANNEL_CODE,
        "creatorCenterNewUrl": CREATOR_CENTER_NEW_URL,
        "minNodeMajor": MIN_NODE_MAJOR,
    })
}

fn resolve_entry_skill(saved: &InterestState) -> String {
    if !saved.entry_skill.trim().is_empty() {
        saved.entry_skill.trim().to_string()
    } else {
        default_entry_skill()
    }
}

// ---------------------------------------------------------------------------
// 安装（第 1 步）
// ---------------------------------------------------------------------------

/// 第 1 步：按指南安装 CLI 和配套技能（`--skip-login`），成功后校验 CLI 与技能入口并写入状态。
pub fn install(app: &tauri::AppHandle, channel: &Channel<InterestEvent>) -> Result<Value, String> {
    let emit = |m: String| {
        let _ = channel.send(InterestEvent::Notice { message: m });
    };

    let Some(node_bin) = find_tool("node") else {
        return Ok(json!({
            "ok": false,
            "stage": "env",
            "error": format!("未找到 Node.js（需要 {} 及以上），无法安装 interest-card-cli。", MIN_NODE_MAJOR),
            "errorCode": "NODE_MISSING",
            "installCommand": "",
            "hint": format!("请安装 Node.js {} 及以上（https://nodejs.org/），重启 Forge 后回到这里重新点「一键安装 CLI 和配套技能」。", MIN_NODE_MAJOR),
            "log": "",
        }));
    };
    let node_raw = cmd_output_line(&node_bin, "-v", 8, "检查 Node.js 版本").unwrap_or_default();
    if let Some(maj) = parse_node_major(&node_raw) {
        if maj < MIN_NODE_MAJOR {
            return Ok(json!({
                "ok": false,
                "stage": "env",
                "error": format!("Node.js 主版本 {} 过低，interest-card-cli 需要 {} 及以上。", maj, MIN_NODE_MAJOR),
                "errorCode": "NODE_TOO_OLD",
                "installCommand": "",
                "hint": format!("请到 https://nodejs.org/ 安装 Node.js {} 及以上（或用 nvm install {}），重启 Forge 后重试。", MIN_NODE_MAJOR, MIN_NODE_MAJOR),
                "log": "",
            }));
        }
    }
    let Some(npx_bin) = find_tool("npx") else {
        return Ok(json!({
            "ok": false,
            "stage": "env",
            "error": "未找到 npx，无法执行安装命令。".to_string(),
            "errorCode": "NPX_MISSING",
            "installCommand": "",
            "hint": "npx 随 Node.js 22 及以上一起安装（https://nodejs.org/）；安装后重启 Forge 再重试。",
            "log": "",
        }));
    };

    let channel_code = channel_from_guide_url(GUIDE_URL);
    let args = install_args(channel_code.as_deref());
    let cmd_line = install_command_line(channel_code.as_deref());
    emit(format!(
        "环境检查通过：Node.js {}、npx 已就绪",
        node_raw.lines().next().unwrap_or("").trim()
    ));
    emit(format!("$ {}", cmd_line));
    emit("正在通过 npm 官方源安装 interest-card-cli 与配套技能（可能需要几分钟）…".to_string());

    let cwd = home_dir();
    let (process_ok, merged) = match run_streaming_cmd(
        &npx_bin,
        &args,
        cwd.as_deref(),
        Duration::from_secs(900),
        &emit,
    ) {
        Ok(r) => r,
        Err(e) => {
            return Ok(json!({
                "ok": false,
                "stage": "install",
                "error": e,
                "errorCode": "INSTALL_EXEC_FAILED",
                "installCommand": cmd_line,
                "hint": "请检查网络 / 代理能否访问 https://registry.npmjs.org/，或在终端手动执行上面的原始安装命令查看详细输出，然后回到这里重试。",
                "log": "",
            }));
        }
    };

    let outcome = parse_install_output(&merged);
    if !outcome.ok {
        let log_tail = tail_chars(merged.trim(), 1500);
        let has_manual_cmd = !outcome.install_command.is_empty();
        let error = if !outcome.error_message.is_empty() {
            outcome.error_message.clone()
        } else if !process_ok {
            "安装命令没有成功结束，且没有返回可识别的 JSON 结果。".to_string()
        } else {
            "interest-card-cli 返回 ok:false，但没有给出具体错误信息。".to_string()
        };
        let hint = if has_manual_cmd {
            "没有全局安装权限时：把下面的原始安装命令复制到你的终端执行，完成后回到这里重新点「一键安装 CLI 和配套技能」。".to_string()
        } else {
            "请先检查网络 / 代理能否访问 https://registry.npmjs.org/，再重试；仍失败时复制上面的完整安装命令到终端执行，查看详细输出。".to_string()
        };
        return Ok(json!({
            "ok": false,
            "stage": "install",
            "error": error,
            "errorCode": outcome.error_code,
            "installCommand": if has_manual_cmd { outcome.install_command.clone() } else { cmd_line.clone() },
            "hint": hint,
            "log": log_tail,
        }));
    }

    // 安装成功：校验并保存状态（只存版本 / 技能入口 / 已装 Agent，不存任何登录令牌）。
    let entry = if outcome.entry_skill.is_empty() {
        resolve_entry_skill(&load_state(app))
    } else {
        outcome.entry_skill.clone()
    };
    let entry_exists = !entry.is_empty() && Path::new(&entry).is_file();
    let mut saved = load_state(app);
    saved.entry_skill = entry.clone();
    saved.cli_version = outcome.cli_version.clone();
    saved.skill_agents = outcome.agents.clone();
    saved.installed_at = now_ms();
    if let Some(c) = &channel_code {
        saved.channel = c.clone();
    }
    save_state(app, &saved)?;

    let cli_located = find_cli().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let mut version_check = String::new();
    if !cli_located.is_empty() {
        if let Ok(raw) = cmd_output_line(Path::new(&cli_located), "--version", 15, "验证 interest-card-cli 安装") {
            version_check = parse_cli_version(&raw);
        }
    }
    let final_version = if !version_check.is_empty() {
        version_check.clone()
    } else if !outcome.cli_version.is_empty() {
        outcome.cli_version.clone()
    } else {
        saved.cli_version.clone()
    };
    if !final_version.is_empty() && final_version != saved.cli_version {
        saved.cli_version = final_version.clone();
        let _ = save_state(app, &saved);
    }
    let verified = !cli_located.is_empty() && entry_exists;
    let mut message = if final_version.is_empty() {
        "interest-card-cli 已安装".to_string()
    } else {
        format!("已安装 interest-card-cli {}", final_version)
    };
    if !outcome.agents.is_empty() {
        message.push_str(&format!("；技能已装给：{}", outcome.agents.join("、")));
    }
    if entry_exists {
        message.push_str(&format!("；技能入口：{}", entry));
    } else {
        message.push_str("；但还没有找到技能入口文件（data.entrySkill 为空或文件不存在），请查看日志或重新执行安装");
    }
    emit(format!("✓ {}", message));

    Ok(json!({
        "ok": true,
        "stage": "done",
        "cliVersion": final_version,
        "agents": outcome.agents,
        "entrySkill": entry,
        "entryExists": entry_exists,
        "cliPath": cli_located,
        "cliLocated": !cli_located.is_empty(),
        "verified": verified,
        "message": message,
        "log": tail_chars(merged.trim(), 1500),
    }))
}

// ---------------------------------------------------------------------------
// 登录（第 2 步）
// ---------------------------------------------------------------------------

static WAIT_GEN: AtomicU64 = AtomicU64::new(0);
static WAIT_PID: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);

fn cancel_login_wait() {
    WAIT_GEN.fetch_add(1, Ordering::SeqCst);
    let pid = WAIT_PID.lock().ok().and_then(|g| *g);
    if let Some(pid) = pid {
        let _ = crate::tasks::kill_tree(pid);
    }
}

fn cancelled_login_payload() -> Value {
    json!({
        "ok": true,
        "status": "cancelled",
        "userMessage": "",
        "authUrl": "",
        "expiresAtText": "",
        "qrImagePath": "",
        "qrDataUrl": "",
        "previousAttempt": null,
        "error": "",
        "errorCode": "",
        "hint": "",
    })
}

/// 第 2 步：`interest-card-cli login --json`（或用户明确要求扫码时 `--qr --json`）。
/// 命令立刻返回：已登录 / 等待浏览器授权（含 userMessage 原文与授权链接）/ 等待扫码（二维码）。
pub fn login_start(qr: bool) -> Result<Value, String> {
    cancel_login_wait();
    let Some(bin) = find_cli() else {
        return Err(
            "还没有安装 interest-card-cli。请先完成第 1 步「安装 CLI 和配套技能」，装好后再登录。"
                .to_string(),
        );
    };
    let mut args: Vec<String> = vec!["login".into()];
    if qr {
        args.push("--qr".into());
    }
    args.push("--json".into());
    let (_ok, stdout, stderr) = run_cli_capture(
        &bin,
        &args,
        None,
        Duration::from_secs(90),
        if qr {
            "获取扫码登录二维码"
        } else {
            "登录抖音创作者中心"
        },
    )?;
    let raw = combine_output(&stdout, &stderr);
    let mut out = parse_login_output(&raw, qr);
    attach_qr(&mut out);
    Ok(out)
}

/// 授权链接发出后的后台等待：`interest-card-cli login --wait --link-sent --json`。
/// 用户确认 / 拒绝 / 链接过期（最长约 10 分钟）时命令退出，返回与 `login --json` 相同结构的 JSON。
pub fn login_wait(channel: &Channel<InterestEvent>) -> Result<Value, String> {
    let emit = |m: String| {
        let _ = channel.send(InterestEvent::Notice { message: m });
    };
    let Some(bin) = find_cli() else {
        return Err("还没有安装 interest-card-cli，无法等待授权。".to_string());
    };
    cancel_login_wait();
    let my_gen = WAIT_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let args: Vec<String> = vec![
        "login".into(),
        "--wait".into(),
        "--link-sent".into(),
        "--json".into(),
    ];
    let mut cmd = build_program_cmd(&bin, &args);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 interest-card-cli login --wait 失败：{}", e))?;
    let pid = child.id();
    if let Ok(mut g) = WAIT_PID.lock() {
        *g = Some(pid);
    }
    crate::busy::global().add_pid(pid);
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut r) = stdout_pipe {
            let _ = r.read_to_string(&mut buf);
        }
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut r) = stderr_pipe {
            let _ = r.read_to_string(&mut buf);
        }
        buf
    });
    emit("正在等待你在浏览器里确认授权（链接最长约 10 分钟有效）；确认后这里会自动继续。".to_string());

    let start = Instant::now();
    let timeout = Duration::from_secs(LOGIN_WAIT_TIMEOUT_SECS);
    let mut timed_out = false;
    let mut cancelled = false;
    loop {
        if WAIT_GEN.load(Ordering::SeqCst) != my_gen {
            cancelled = true;
            let _ = crate::tasks::kill_tree(pid);
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() > timeout {
                    timed_out = true;
                    let _ = crate::tasks::kill_tree(pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(_) => break,
        }
    }
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if let Ok(mut g) = WAIT_PID.lock() {
        if *g == Some(pid) {
            *g = None;
        }
    }
    crate::busy::global().remove_pid(pid);

    if cancelled || WAIT_GEN.load(Ordering::SeqCst) != my_gen {
        return Ok(cancelled_login_payload());
    }
    if timed_out {
        return Ok(json!({
            "ok": false,
            "status": "error",
            "userMessage": "",
            "authUrl": "",
            "expiresAtText": "",
            "qrImagePath": "",
            "qrDataUrl": "",
            "previousAttempt": null,
            "error": format!("等待授权超时（超过 {} 分钟）", LOGIN_WAIT_TIMEOUT_SECS / 60),
            "errorCode": "WAIT_TIMEOUT",
            "hint": "授权链接可能已过期：请点「重新获取授权链接」拿新链接后再试。",
        }));
    }
    let raw = combine_output(&stdout, &stderr);
    let mut out = parse_login_output(&raw, false);
    if out["status"] == "error" && out["hint"].as_str().unwrap_or("").is_empty() {
        out["hint"] = json!("请重新点「登录 / 获取授权链接」；仍失败时在终端执行 `interest-card-cli login --json` 查看输出。");
    }
    attach_qr(&mut out);
    Ok(out)
}

// ---------------------------------------------------------------------------
// 第 3 步：读取兴趣卡技能
// ---------------------------------------------------------------------------

fn list_skill_files(dir: &Path) -> Vec<Value> {
    fn walk(base: &Path, dir: &Path, depth: usize, out: &mut Vec<Value>) {
        if depth > 3 || out.len() >= 80 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if out.len() >= 80 {
                break;
            }
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                walk(base, &p, depth + 1, out);
            } else if p.is_file() {
                let rel = p
                    .strip_prefix(base)
                    .map(|r| r.to_string_lossy().to_string())
                    .unwrap_or_else(|_| name.clone());
                let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                out.push(json!({ "path": rel, "size": size }));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out);
    out
}

/// 读第 1 步返回的 `data.entrySkill`（默认 `~/.agents/skills/douyin-interest-card-cli/SKILL.md`）。
pub fn read_skill(app: &tauri::AppHandle) -> Result<Value, String> {
    let saved = load_state(app);
    let entry = resolve_entry_skill(&saved);
    let path = PathBuf::from(&entry);
    if entry.is_empty() || !path.is_file() {
        return Err(format!(
            "还没有找到兴趣卡技能入口文件：{}。请先完成第 1 步「安装 CLI 和配套技能」（安装成功后会按返回的 data.entrySkill 识别入口）；若已安装仍找不到，请在终端重新执行技能安装后再点「重新读取技能」。",
            if entry.is_empty() {
                "（未知路径）"
            } else {
                entry.as_str()
            }
        ));
    }
    let meta = std::fs::metadata(&path).map_err(|e| format!("读取技能文件信息失败：{}", e))?;
    if meta.len() > MAX_SKILL_BYTES {
        return Err(format!(
            "技能入口文件过大（{} 字节，上限 {} 字节）：{}",
            meta.len(),
            MAX_SKILL_BYTES,
            path.display()
        ));
    }
    let markdown = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "读取技能入口文件失败：{}（{}）。请检查文件权限，或重新安装技能后再点「重新读取技能」。",
            path.display(),
            e
        )
    })?;
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let files = list_skill_files(&dir);
    Ok(json!({
        "ok": true,
        "path": entry,
        "dir": dir.to_string_lossy(),
        "markdown": markdown,
        "chars": markdown.chars().count(),
        "files": files,
        "exists": true,
    }))
}

// ---------------------------------------------------------------------------
// 第 4 步：列出 / 拉取兴趣卡
// ---------------------------------------------------------------------------

/// 第 4 步：`interest-card-cli list --json`（可按名称加 `--keyword`、翻页 `--page`）。
pub fn list_cards(keyword: Option<&str>, page: Option<u32>) -> Result<Value, String> {
    let Some(bin) = find_cli() else {
        return Err(
            "还没有安装 interest-card-cli。请先在第 1 步点「一键安装 CLI 和配套技能」，装好后再读取我的兴趣卡。"
                .to_string(),
        );
    };
    let kw = keyword
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let page_no = page.filter(|p| *p > 0);
    let mut args: Vec<String> = vec!["list".into(), "--json".into()];
    if let Some(k) = &kw {
        args.push("--keyword".into());
        args.push(k.clone());
    }
    if let Some(p) = page_no {
        args.push("--page".into());
        args.push(p.to_string());
    }
    let (_ok, stdout, stderr) = run_cli_capture(
        &bin,
        &args,
        None,
        Duration::from_secs(60),
        "读取兴趣卡列表",
    )?;
    let raw = combine_output(&stdout, &stderr);
    let Some(v) = pick_cli_json(&raw) else {
        return Err(format!(
            "读取兴趣卡列表失败：interest-card-cli 没有返回 JSON{}。请先检查登录状态（第 2 步），仍失败时在终端执行 `interest-card-cli list --json` 查看输出。",
            if raw.trim().is_empty() {
                String::new()
            } else {
                format!("（输出：{}）", tail_chars(raw.trim(), 300))
            }
        ));
    };
    if v.get("ok").and_then(|b| b.as_bool()) != Some(true) {
        let err = v.get("error").cloned().unwrap_or(Value::Null);
        let msg = {
            let m = str_at(&err, &["message"]);
            if m.is_empty() {
                "未知错误".to_string()
            } else {
                m
            }
        };
        let lower = msg.to_lowercase();
        let hint = if lower.contains("登录")
            || lower.contains("login")
            || lower.contains("授权")
            || lower.contains("unauthorized")
        {
            "请先完成第 2 步「登录抖音创作者中心」，登录态过期时重新登录后再试。"
        } else if lower.contains("timeout")
            || lower.contains("网络")
            || lower.contains("network")
            || lower.contains("econn")
        {
            "请检查网络 / 代理后重试。"
        } else {
            "可在终端执行 `interest-card-cli list --json` 查看完整错误。"
        };
        return Err(format!("读取兴趣卡列表失败：{}。{}", msg, hint));
    }
    let data = v.get("data").cloned().unwrap_or(Value::Null);
    let arr = data
        .get("projects")
        .or_else(|| data.get("list"))
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let projects: Vec<Value> = arr.iter().map(normalize_project).collect();
    let total = data
        .get("total")
        .and_then(|x| x.as_u64())
        .or_else(|| data.get("count").and_then(|x| x.as_u64()))
        .map(|n| n as usize);
    let has_more = data
        .get("hasMore")
        .or_else(|| data.get("has_more"))
        .and_then(|x| x.as_bool())
        .unwrap_or_else(|| match total {
            Some(t) => page_no.unwrap_or(1) as usize * 10 < t,
            None => projects.len() >= 10,
        });
    Ok(json!({
        "ok": true,
        "projects": projects,
        "count": projects.len(),
        "total": total,
        "page": page_no.unwrap_or(1),
        "keyword": kw.unwrap_or_default(),
        "hasMore": has_more,
    }))
}

fn normalize_path_key(p: &str) -> String {
    p.trim_end_matches(['/', '\\']).to_string()
}

fn local_projects(saved: &InterestState) -> Vec<Value> {
    let root = PathBuf::from(default_work_root());
    let mut out: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for p in &saved.pulled_projects {
        if p.dir.trim().is_empty() {
            continue;
        }
        let exists = Path::new(&p.dir).is_dir();
        out.push(json!({
            "id": p.id,
            "name": p.name,
            "url": p.url,
            "updatedAtText": p.updated_at_text,
            "dir": p.dir,
            "pulledAt": p.pulled_at,
            "exists": exists,
            "source": "pulled",
        }));
        seen.push(normalize_path_key(&p.dir));
    }
    if let Ok(entries) = std::fs::read_dir(&root) {
        let mut dirs: Vec<(u64, String, PathBuf)> = Vec::new();
        for e in entries.flatten() {
            let path = e.path();
            if !path.is_dir() {
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            let dir_str = path.to_string_lossy().to_string();
            if seen.contains(&normalize_path_key(&dir_str)) {
                continue;
            }
            let mtime = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            dirs.push((mtime, name, path));
        }
        dirs.sort_by(|a, b| b.0.cmp(&a.0));
        for (mtime, name, path) in dirs.into_iter().take(30) {
            out.push(json!({
                "id": "",
                "name": name,
                "url": "",
                "updatedAtText": "",
                "dir": path.to_string_lossy(),
                "pulledAt": mtime,
                "exists": true,
                "source": "scanned",
            }));
        }
    }
    out
}

/// 拉取到本地：`interest-card-cli pull <id> ./<目录> --json`，目录重名自动换名（绝不覆盖）。
pub fn pull_card(
    app: &tauri::AppHandle,
    id: &str,
    name: &str,
    url: &str,
    updated_at_text: &str,
    dir_name: &str,
) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("缺少要拉取的兴趣卡 id。请先点「读取我的兴趣卡」，在列表里选择要协作的卡片再拉取。".to_string());
    }
    let Some(bin) = find_cli() else {
        return Err("还没有安装 interest-card-cli。请先完成第 1 步「安装 CLI 和配套技能」后再拉取兴趣卡。".to_string());
    };
    let root = PathBuf::from(default_work_root());
    std::fs::create_dir_all(&root)
        .map_err(|e| format!("创建工作目录失败（{}）：{}", root.display(), e))?;
    let slug_src = if dir_name.trim().is_empty() { name } else { dir_name.trim() };
    let slug = slug_for_dir(slug_src, id);
    let target = unique_child_dir(&root, &slug);
    let leaf = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| slug.clone());
    let args: Vec<String> = vec![
        "pull".into(),
        id.to_string(),
        format!("./{}", leaf),
        "--json".into(),
    ];
    let (_ok, stdout, stderr) = run_cli_capture(
        &bin,
        &args,
        Some(&root),
        Duration::from_secs(300),
        "拉取兴趣卡到本地",
    )?;
    let raw = combine_output(&stdout, &stderr);
    let Some(v) = pick_cli_json(&raw) else {
        return Err(format!(
            "拉取兴趣卡失败：interest-card-cli 没有返回 JSON{}。请在终端执行 `interest-card-cli pull {} ./{} --json` 查看输出。",
            if raw.trim().is_empty() {
                String::new()
            } else {
                format!("（输出：{}）", tail_chars(raw.trim(), 300))
            },
            id,
            leaf
        ));
    };
    if v.get("ok").and_then(|b| b.as_bool()) != Some(true) {
        let err = v.get("error").cloned().unwrap_or(Value::Null);
        let msg = {
            let m = str_at(&err, &["message"]);
            if m.is_empty() {
                "未知错误".to_string()
            } else {
                m
            }
        };
        let lower = msg.to_lowercase();
        let hint = if lower.contains("登录")
            || lower.contains("login")
            || lower.contains("授权")
            || lower.contains("unauthorized")
        {
            "请先完成第 2 步「登录抖音创作者中心」，登录态过期时重新登录后再拉取。"
        } else if lower.contains("不存在") || lower.contains("not found") || lower.contains("404") {
            "这张兴趣卡可能已被删除或 id 已变化：请点「读取我的兴趣卡」刷新列表后再选。"
        } else {
            "可在终端执行 `interest-card-cli pull <id> ./<目录> --json` 查看完整错误。"
        };
        return Err(format!("拉取兴趣卡失败：{}。{}", msg, hint));
    }
    let data = v.get("data").cloned().unwrap_or(Value::Null);
    let returned = str_at(&data, &["dir", "path", "workDir", "work_dir"]);
    let dir_path = if returned.is_empty() {
        target.clone()
    } else {
        let p = PathBuf::from(&returned);
        if p.is_absolute() {
            p
        } else {
            root.join(p)
        }
    };
    let dir = dir_path.to_string_lossy().to_string();
    if !dir_path.is_dir() {
        return Err(format!(
            "interest-card-cli 返回 ok:true，但本地目录不存在：{}。请检查工作目录 {} 的写权限，或在终端执行 `interest-card-cli pull {} ./{} --json` 查看输出。",
            dir,
            root.display(),
            id,
            leaf
        ));
    }
    let mut saved = load_state(app);
    let display_name = if name.trim().is_empty() {
        Path::new(&dir)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| id.to_string())
    } else {
        name.trim().to_string()
    };
    saved.pulled_projects.retain(|p| p.id != id);
    saved.pulled_projects.insert(
        0,
        PulledProject {
            id: id.to_string(),
            name: display_name.clone(),
            url: url.trim().to_string(),
            updated_at_text: updated_at_text.trim().to_string(),
            dir: dir.clone(),
            pulled_at: now_ms(),
        },
    );
    saved.pulled_projects.truncate(MAX_PULLED);
    save_state(app, &saved)?;
    Ok(json!({
        "ok": true,
        "id": id,
        "name": display_name,
        "url": url.trim(),
        "dir": dir,
        "message": format!("已拉取到本地：{}", dir),
    }))
}

// ---------------------------------------------------------------------------
// 状态 / 帮助 / AI 协作
// ---------------------------------------------------------------------------

/// 页面状态：环境检查结果 + 本机保存的安装 / 拉取记录 + 本地兴趣卡工程列表。
pub fn state(app: &tauri::AppHandle) -> Value {
    let saved = load_state(app);
    let env = env_report(app);
    let local = local_projects(&saved);
    json!({
        "env": env,
        "installed": env["installed"].clone(),
        "saved": {
            "entrySkill": saved.entry_skill,
            "cliVersion": saved.cli_version,
            "skillAgents": saved.skill_agents,
            "channel": saved.channel,
            "installedAt": saved.installed_at,
            "pulledProjects": saved.pulled_projects,
        },
        "localProjects": local,
        "guideUrl": GUIDE_URL,
        "channel": CHANNEL_CODE,
        "workDir": default_work_root(),
        "creatorCenterNewUrl": CREATOR_CENTER_NEW_URL,
    })
}

/// `interest-card-cli --help` 与版本（给用户看有哪些命令；规则仍以技能为准）。
pub fn cli_help() -> Result<Value, String> {
    let Some(bin) = find_cli() else {
        return Err("还没有安装 interest-card-cli。请先完成第 1 步安装。".to_string());
    };
    let (_ok, stdout, stderr) = run_cli_capture(
        &bin,
        &["--help".into()],
        None,
        Duration::from_secs(30),
        "读取 interest-card-cli 帮助",
    )?;
    let (_vok, vout, verr) = run_cli_capture(
        &bin,
        &["--version".into()],
        None,
        Duration::from_secs(20),
        "读取 interest-card-cli 版本",
    )?;
    let help = if !stdout.trim().is_empty() {
        stdout
    } else if !stderr.trim().is_empty() {
        stderr
    } else {
        "interest-card-cli --help 没有返回内容".to_string()
    };
    let version = parse_cli_version(&combine_output(&vout, &verr));
    Ok(json!({
        "cliPath": bin.to_string_lossy(),
        "version": version,
        "help": help,
    }))
}

/// AI 协作：让 Claude Code CLI 读取兴趣卡技能入口，按技能生成 / 修改 / 发布兴趣卡。
/// `mode = "edit"` 只允许操作工作目录（ForgeInterestCards）下的已拉取工程；`mode = "new"` 在工作目录下新建。
pub fn chat(
    app: &tauri::AppHandle,
    request: &str,
    project_dir: Option<&str>,
    mode: &str,
    style: Option<&str>,
    channel: &Channel<crate::claude_runner::StreamEvent>,
) -> Result<Value, String> {
    let req = request.trim();
    if req.is_empty() {
        return Err("请先写下你想让助手做什么（例如：把卡片主色换成蓝色，答对时加一个撒花动画，改完截个图给我）。".to_string());
    }
    if req.chars().count() > 8000 {
        return Err("需求太长了（超过 8000 字），请精简后再试。".to_string());
    }
    let saved = load_state(app);
    let entry = resolve_entry_skill(&saved);
    if entry.is_empty() || !Path::new(&entry).is_file() {
        return Err(format!(
            "还没有读取到兴趣卡技能（找不到入口文件：{}）。请先完成第 1 步「安装 CLI 和配套技能」和第 2 步登录，并在第 3 步读取技能后再让 Claude 协作。",
            if entry.is_empty() {
                "未知路径"
            } else {
                entry.as_str()
            }
        ));
    }
    let cfg = crate::config::load(app);
    let claude = crate::claude_runner::find_claude(cfg.claude_bin.as_deref())?;
    let root = PathBuf::from(default_work_root());
    let (work_dir, mode_label) = match mode {
        "new" => {
            std::fs::create_dir_all(&root)
                .map_err(|e| format!("创建工作目录失败（{}）：{}", root.display(), e))?;
            (root.clone(), "新建一张兴趣卡")
        }
        _ => {
            let dir = project_dir
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "请先选择或拉取一张兴趣卡工程，再让 Claude 协作修改。".to_string()
                })?;
            let dir_path = PathBuf::from(dir);
            if !dir_path.is_dir() {
                return Err(format!(
                    "兴趣卡工程目录不存在：{}。请先在「我的兴趣卡」里重新拉取，或检查目录是否被移动。",
                    dir
                ));
            }
            let root_canon = std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
            let dir_canon =
                std::fs::canonicalize(&dir_path).unwrap_or_else(|_| dir_path.clone());
            if !dir_canon.starts_with(&root_canon) {
                return Err(format!(
                    "为安全起见，AI 协作只操作工具工作目录 {} 下的兴趣卡工程；当前目录 {} 不在其中。请通过「我的兴趣卡 → 拉取到本地」把卡片拉取到工作目录后再协作。",
                    root.display(),
                    dir_path.display()
                ));
            }
            (dir_canon, "修改已拉取的兴趣卡工程")
        }
    };
    let style_block = style.unwrap_or("");
    let mut prompt = build_chat_prompt(&entry, req, &mode_label, &work_dir, style_block);
    // 选中已有卡片工程时，把 Forge 里维护的玩法设计卡 / 数值卡 / 素材库 / 未完成验收项带给 Claude
    if mode != "new" {
        let extra_block = crate::interest_card_studio::prompt_block(&work_dir);
        if !extra_block.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&extra_block);
        }
    }
    // 只预授权 interest-card-cli 命令（读写文件走 acceptEdits 默认允许的 Edit / Write / Read）。
    let extra = vec![
        "Bash(interest-card-cli:*)".to_string(),
        "Bash(npx interest-card-cli:*)".to_string(),
    ];
    let work_str = work_dir.to_string_lossy().to_string();
    let emit = |e: crate::claude_runner::StreamEvent| {
        let _ = channel.send(e);
    };
    let res = crate::claude_runner::run_chat_agent(
        &claude,
        &work_str,
        &prompt,
        cfg.model.as_deref(),
        Some(("interest-card", &work_str)),
        &extra,
        &emit,
    );
    let (_session, text) = res?;
    let reply = text.trim().to_string();
    Ok(json!({
        "ok": true,
        "mode": if mode == "new" { "new" } else { "edit" },
        "dir": work_str,
        "reply": reply,
        "message": if reply.is_empty() {
            "Claude 已完成，但没有返回文字总结；请打开工程目录查看变化。"
        } else {
            "Claude 已按兴趣卡技能处理完成。"
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_code_comes_from_guide_url_and_install_command_matches_guide() {
        assert_eq!(channel_from_guide_url(GUIDE_URL).as_deref(), Some("zhendi"));
        assert_eq!(
            channel_from_guide_url("https://example.com/guide.md?c=xhs&a=1").as_deref(),
            Some("xhs")
        );
        assert_eq!(channel_from_guide_url("https://example.com/guide.md"), None);
        let line = install_command_line(channel_from_guide_url(GUIDE_URL).as_deref());
        assert_eq!(
            line,
            "npx -y --registry https://registry.npmjs.org/ --@open-dy:registry=https://registry.npmjs.org/ @open-dy/interest-card-cli@beta install --skip-login --json --channel zhendi"
        );
        assert!(!install_command_line(None).contains("--channel"));
        let args = install_args(None);
        assert!(args.contains(&"--registry".to_string()));
        assert!(args.contains(&"https://registry.npmjs.org/".to_string()));
        assert!(args.contains(&"--@open-dy:registry=https://registry.npmjs.org/".to_string()));
        assert!(args.contains(&"@open-dy/interest-card-cli@beta".to_string()));
        assert!(args.windows(2).any(|w| w[0] == "install" && w[1] == "--skip-login"));
    }

    #[test]
    fn parses_install_success_and_manual_install_command() {
        let raw = "npm warn something noisy\n{\"ok\":true,\"data\":{\"cli\":{\"version\":\"1.2.3\"},\"skills\":{\"agents\":[\"claude\",{\"name\":\"codex\"}]},\"entrySkill\":\"/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md\"}}\n";
        let out = parse_install_output(raw);
        assert!(out.ok);
        assert_eq!(out.cli_version, "1.2.3");
        assert_eq!(out.agents, vec!["claude".to_string(), "codex".to_string()]);
        assert_eq!(
            out.entry_skill,
            "/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md"
        );

        let fail = r#"{"ok":false,"error":{"code":"EACCES","message":"没有全局安装权限","details":{"installCommand":"npm install -g @open-dy/interest-card-cli@beta"}}}"#;
        let out = parse_install_output(fail);
        assert!(!out.ok);
        assert_eq!(out.error_code, "EACCES");
        assert_eq!(out.install_command, "npm install -g @open-dy/interest-card-cli@beta");
        assert!(out.error_message.contains("全局安装权限"));

        // 没有任何 JSON → 空结果（调用方会提示网络 / 原始命令）
        let none = parse_install_output("npm ERR! network timeout");
        assert!(!none.ok);
        assert!(none.install_command.is_empty());
        assert!(none.cli_version.is_empty());
    }

    #[test]
    fn login_awaiting_authorization_keeps_user_message_and_extracts_link() {
        let msg = "请先在已登录抖音创作者中心的浏览器里打开 https://creator.douyin.com/creator-micro/ai-application/auth?ticket=abc&from=cli ，在「授权兴趣卡 CLI 登录」弹窗里点击「确认授权」。";
        let raw = json!({
            "ok": true,
            "data": {
                "status": "awaiting_authorization",
                "userMessage": msg,
                "expiresAtText": "10 分钟内有效",
            }
        })
        .to_string();
        let out = parse_login_output(&raw, false);
        assert_eq!(out["status"], "awaiting_authorization");
        assert_eq!(out["userMessage"], msg, "userMessage 必须原样保留");
        assert_eq!(
            out["authUrl"],
            "https://creator.douyin.com/creator-micro/ai-application/auth?ticket=abc&from=cli"
        );
        assert_eq!(out["expiresAtText"], "10 分钟内有效");
        assert_eq!(
            extract_creator_url("[链接](https://creator.douyin.com/x?a=1)").as_deref(),
            Some("https://creator.douyin.com/x?a=1")
        );
        assert_eq!(extract_creator_url("没有链接"), None);
    }

    #[test]
    fn login_logged_in_previous_attempt_and_qr_errors() {
        let ok = r#"{"ok":true,"data":{"status":"authorized"}}"#;
        assert_eq!(parse_login_output(ok, false)["status"], "logged_in");
        // 第一次执行就返回 ok:true 且没有 awaiting → 已经登录过
        assert_eq!(parse_login_output(r#"{"ok":true,"data":{}}"#, false)["status"], "logged_in");
        let prev = r#"{"ok":true,"data":{"status":"awaiting_authorization","userMessage":"新链接 https://creator.douyin.com/new","expiresAtText":"10 分钟","previousAttempt":{"status":"expired"}}}"#;
        let out = parse_login_output(prev, false);
        assert_eq!(out["status"], "awaiting_authorization");
        assert_eq!(out["previousAttempt"]["status"], "expired");
        assert_eq!(out["authUrl"], "https://creator.douyin.com/new");
        let qr_err = r#"{"ok":false,"error":{"code":"BROWSER_LAUNCH_FAILED","message":"无法启动浏览器"}}"#;
        let out = parse_login_output(qr_err, true);
        assert_eq!(out["status"], "error");
        assert_eq!(out["errorCode"], "BROWSER_LAUNCH_FAILED");
        assert!(out["hint"].as_str().unwrap().contains("授权链接"));
        // 非 JSON 输出也要给原因和下一步
        let out = parse_login_output("segfault", false);
        assert_eq!(out["status"], "error");
        assert!(!out["error"].as_str().unwrap().is_empty());
        assert!(!out["hint"].as_str().unwrap().is_empty());
    }

    #[test]
    fn qr_png_is_embedded_as_data_url() {
        let dir = std::env::temp_dir().join(format!("forge-ic-qr-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("qr.png");
        std::fs::write(&p, [0x89u8, 0x50, 0x4e, 0x47]).unwrap();
        let raw = json!({
            "ok": true,
            "data": {
                "status": "awaiting_scan",
                "qrImagePath": p.to_string_lossy(),
                "expiresAtText": "5 分钟",
            }
        })
        .to_string();
        let mut out = parse_login_output(&raw, true);
        attach_qr(&mut out);
        assert_eq!(out["status"], "awaiting_scan");
        assert!(out["qrDataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn node_version_and_cli_version_parsing() {
        assert_eq!(parse_node_major("v22.22.2"), Some(22));
        assert_eq!(parse_node_major("v18.19.0\n"), Some(18));
        assert_eq!(parse_node_major("not a version"), None);
        assert_eq!(
            parse_cli_version("{\"ok\":true,\"data\":{\"cli\":{\"version\":\"0.9.0\"}}}"),
            "0.9.0"
        );
        assert_eq!(parse_cli_version("interest-card-cli 0.9.1"), "0.9.1");
        assert_eq!(parse_cli_version("v1.0.0"), "1.0.0");
    }

    #[test]
    fn project_normalization_and_pull_dir_slug_never_overwrite() {
        let raw = r#"{"ok":true,"data":{"projects":[{"id":"p1","name":"咖啡因知识卡","url":"https://creator.douyin.com/card/p1","updatedAtText":"2 小时前"}]}}"#;
        let v = pick_cli_json(raw).unwrap();
        let p = normalize_project(&v["data"]["projects"][0]);
        assert_eq!(p["id"], "p1");
        assert_eq!(p["name"], "咖啡因知识卡");
        assert_eq!(p["url"], "https://creator.douyin.com/card/p1");
        assert_eq!(p["updatedAtText"], "2 小时前");
        assert_eq!(slug_for_dir("咖啡因知识卡", "p1-abc"), "card-p1abc");
        assert_eq!(slug_for_dir("My Coffee Card!", "x"), "my-coffee-card");
        let root = std::env::temp_dir().join(format!("forge-ic-dir-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("coffee")).unwrap();
        assert_eq!(
            unique_child_dir(&root, "coffee")
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "coffee-2"
        );
        assert_eq!(
            unique_child_dir(&root, "tea")
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "tea"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn chat_prompt_has_skill_entry_constraints() {
        let prompt = build_chat_prompt(
            "/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md",
            "把卡片主色换成蓝色，答对时加一个撒花动画，改完截个图给我",
            "修改已拉取的兴趣卡工程",
            Path::new("/Users/demo/Documents/ForgeInterestCards/coffee"),
            "",
        );
        assert!(prompt.contains("/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md"));
        assert!(prompt.contains("把卡片主色换成蓝色"));
        assert!(prompt.contains("绝不读取、拼接或要求用户提供 Cookie"));
        assert!(prompt.contains("发布（publish）属于对外动作"));
        assert!(prompt.contains("说明原因和用户下一步能做什么"));
        assert!(prompt.contains("--json"));
        assert!(!prompt.contains("【资产风格"), "未选资产风格时不应出现风格段: {}", prompt);
        assert!(prompt.contains("默认开启音效"), "所有兴趣卡默认开启音效应写进提示词: {}", prompt);

        // 选了资产风格：风格预设注入到需求前面，并说明与技能冲突时以技能为准
        let styled = build_chat_prompt(
            "/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md",
            "做一张关于咖啡因的知识卡",
            "新建一张兴趣卡",
            Path::new("/Users/demo/Documents/ForgeInterestCards"),
            "【设计规范预设：水墨写意（大神）】\n中文配方：水墨泼墨留白…",
        );
        assert!(styled.contains("【资产风格（用户在 Claude 输入框选择的风格预设）】"), "{}", styled);
        assert!(styled.contains("水墨写意（大神）"));
        assert!(styled.contains("必须严格按这份资产风格预设生成"), "资产风格必须为硬性要求: {}", styled);
        assert!(styled.contains("冲突时以技能为准"));
        assert!(styled.find("【资产风格").unwrap() < styled.find("【用户需求】").unwrap());
        // 风格块过长会被截断，不会无限膨胀（固定规范块 ui_rule + interest_card_rules 约 6k 字，风格截到 4k）
        let long_style = "风".repeat(6000);
        let clipped = build_chat_prompt("e", "r", "m", Path::new("/tmp"), &long_style);
        assert!(clipped.contains("【资产风格"));
        assert!(clipped.contains(&"风".repeat(4000)), "风格段应保留末尾 4000 字");
        assert!(!clipped.contains(&"风".repeat(4001)), "风格段应截断到 4000 字，不能整段 6000 字塞进来");
        assert!(clipped.chars().count() < 12000, "{}", clipped.chars().count());
    }

    #[test]
    fn state_file_roundtrip_keeps_pulled_projects() {
        let dir = std::env::temp_dir().join(format!("forge-ic-state-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        let mut st = InterestState::default();
        st.entry_skill = "/x/SKILL.md".into();
        st.cli_version = "1.0.0".into();
        st.pulled_projects.push(PulledProject {
            id: "p1".into(),
            name: "咖啡".into(),
            url: "u".into(),
            updated_at_text: "刚刚".into(),
            dir: "/tmp/p1".into(),
            pulled_at: 1,
        });
        std::fs::write(&file, serde_json::to_string_pretty(&st).unwrap()).unwrap();
        let loaded = load_state_file(&file);
        assert_eq!(loaded.entry_skill, "/x/SKILL.md");
        assert_eq!(loaded.cli_version, "1.0.0");
        assert_eq!(loaded.pulled_projects.len(), 1);
        assert_eq!(loaded.pulled_projects[0].dir, "/tmp/p1");
        let _ = std::fs::remove_dir_all(dir);
    }
}
