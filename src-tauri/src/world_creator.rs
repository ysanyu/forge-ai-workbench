//! 工具库 · 抖音造世界（造世界编辑器 / douyin-world CLI）。
//!
//! 依据官方《安装造世界编辑器（给 AI Agent 的说明）》
//! （`https://lf3-creative.dailygn.com/obj/dino/ai-world-creator/agent-install/install.md`）：
//! - 安装：macOS 执行官方 `install.sh`（下载 dmg → 安装到 `/Applications/造世界编辑器.app` → 自带
//!   `awc-cli` 的 `douyin-world` 命令 + `~/.local/bin` 软链）；
//! - 验证：`douyin-world doctor --json`；
//! - 接入 Agent：`douyin-world setup skill install --for claude`（只装给 claude，不用 all）；
//! - 登录：在造世界编辑器里用抖音扫码登录（不读 Cookie / 令牌）；
//! - 创作：Claude CLI 按 `douyin-game-creator` 技能与 `douyin-world guide` 指南调用 CLI。
//!
//! 本模块只做本机只读状态检查 + skill 安装 + 指南读取 + 让 Claude 协作；不修改官方安装脚本。

use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;

pub const INSTALL_GUIDE_URL: &str =
    "https://lf3-creative.dailygn.com/obj/dino/ai-world-creator/agent-install/install.md";
pub const INSTALL_SH_URL: &str =
    "https://lf3-creative.dailygn.com/obj/dino/ai-world-creator/agent-install/install.sh";
pub const SKILL_NAME: &str = "douyin-game-creator";
pub const EDITOR_APP: &str = "/Applications/造世界编辑器.app";
pub const BUNDLED_CLI: &str =
    "/Applications/造世界编辑器.app/Contents/Resources/addon/awc-cli/bin/douyin-world";
const WORK_ROOT_FOLDER: &str = "ForgeWorlds";
pub const NO_CLI_MSG: &str = "还没有安装造世界编辑器（douyin-world）：请先按「官方安装说明」安装造世界编辑器（macOS 在终端执行 `curl -fsSL '…/install.sh' | bash`），装好后点「重新检查」。";

/// `douyin-world guide` 可用主题（白名单，避免乱传参数）。
pub const GUIDE_TOPICS: &[&str] = &[
    "workflow", "visual", "asset", "generation", "map", "prefab", "platform", "design",
    "recipes", "cover", "debug", "coverage", "quality", "building", "skill", "reference",
    "adapter",
];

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

/// CLI 候选路径（按优先级：环境变量覆盖 → 编辑器安装包内 → ~/.local/bin 软链）。
pub fn cli_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(p) = std::env::var("DOUYIN_WORLD_CLI") {
        let p = p.trim();
        if !p.is_empty() {
            out.push(PathBuf::from(p));
        }
    }
    out.push(PathBuf::from(BUNDLED_CLI));
    if let Some(home) = home_dir() {
        out.push(home.join(".local/bin/douyin-world"));
    }
    out
}

pub fn find_cli() -> Option<PathBuf> {
    for c in cli_candidates() {
        if c.is_file() {
            return Some(c);
        }
    }
    which::which("douyin-world").ok()
}

fn clip(s: &str, max: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    let t = clean.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    format!("{}…", t.chars().take(max).collect::<String>())
}

fn tail_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        return s.trim().to_string();
    }
    s.chars().skip(count - max).collect::<String>().trim().to_string()
}

fn str_at(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(|x| x.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    String::new()
}

/// 从命令输出里挑出 JSON（官方 CLI 在 `--json` 下输出一行 JSON；容错前面有噪声行）。
pub fn pick_json(raw: &str) -> Option<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if v.is_object() || v.is_array() {
            return Some(v);
        }
    }
    for line in trimmed.lines().rev() {
        let l = line.trim();
        if (l.starts_with('{') && l.ends_with('}')) || (l.starts_with('[') && l.ends_with(']')) {
            if let Ok(v) = serde_json::from_str::<Value>(l) {
                return Some(v);
            }
        }
    }
    None
}

fn run_cmd_timeout(mut cmd: Command, timeout: Duration) -> Result<(i32, String, String), String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动命令：{}", e))?;
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = out_pipe {
            let _ = r.read_to_string(&mut s);
        }
        s
    });
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = err_pipe {
            let _ = r.read_to_string(&mut s);
        }
        s
    });
    let started = Instant::now();
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if started.elapsed() > timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(_) => break,
        }
    }
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if timed_out {
        return Err(format!("命令超过 {} 秒未结束，已中止", timeout.as_secs()));
    }
    let code = child
        .try_wait()
        .ok()
        .flatten()
        .and_then(|s| s.code())
        .unwrap_or(-1);
    Ok((code, stdout, stderr))
}

fn run_cli(cli: &Path, args: &[&str], timeout: Duration) -> Result<(i32, String, String), String> {
    let mut cmd = Command::new(cli);
    cmd.args(args);
    run_cmd_timeout(cmd, timeout)
}

fn run_cli_json(cli: &Path, args: &[&str], timeout: Duration) -> Result<Value, String> {
    let (code, out, err) = run_cli(cli, args, timeout)?;
    let combined = if out.trim().is_empty() { err.clone() } else { out.clone() };
    if let Some(v) = pick_json(&combined) {
        return Ok(v);
    }
    Err(format!(
        "douyin-world {} 没有返回 JSON（退出码 {}）：{}",
        args.join(" "),
        code,
        clip(&combined, 200)
    ))
}

pub fn version_of(cli: &Path) -> String {
    match run_cli(cli, &["--version"], Duration::from_secs(15)) {
        Ok((_, out, err)) => {
            let line = if !out.trim().is_empty() { out } else { err };
            line.lines()
                .next()
                .map(|l| l.trim().trim_start_matches('v').to_string())
                .unwrap_or_default()
        }
        Err(_) => String::new(),
    }
}

/// doctor 归一：checks 里 `ok` 可能是 true / false / "warn"（原样保留，前端按三态展示）。
pub fn doctor_from_json(v: &Value) -> Value {
    let checks = v
        .pointer("/data/checks")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default();
    let items: Vec<Value> = checks
        .iter()
        .map(|c| {
            json!({
                "label": str_at(c, &["label"]),
                "ok": c.get("ok").cloned().unwrap_or(json!(false)),
                "detail": str_at(c, &["detail"]),
                "code": str_at(c, &["code"]),
            })
        })
        .collect();
    let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false);
    let err = v
        .pointer("/error/message")
        .and_then(|m| m.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    json!({ "ok": ok, "checks": items, "error": err })
}

fn doctor_report(cli: &Path) -> Value {
    match run_cli_json(cli, &["doctor", "--json"], Duration::from_secs(30)) {
        Ok(v) => doctor_from_json(&v),
        Err(e) => json!({ "ok": false, "checks": [], "error": e }),
    }
}

/// 从 `setup skill status --json` 里取 claude 这一项的 skill 状态。
pub fn claude_skill_from_status(v: &Value) -> Value {
    let agents = v
        .pointer("/data/agents")
        .and_then(|a| a.as_array())
        .cloned()
        .unwrap_or_default();
    let claude = agents.iter().find(|a| str_at(a, &["id"]) == "claude");
    match claude {
        Some(a) => {
            let sk = a.get("skill").cloned().unwrap_or(json!({}));
            json!({
                "state": str_at(&sk, &["state"]),
                "path": str_at(a, &["skillFile"]),
                "version": str_at(&sk, &["version"]),
                "current": sk.get("current").and_then(|b| b.as_bool()).unwrap_or(false),
                "connected": a.get("connected").and_then(|b| b.as_bool()).unwrap_or(false),
                "detected": a.get("detected").and_then(|b| b.as_bool()).unwrap_or(false),
            })
        }
        None => json!({
            "state": "missing", "path": "", "version": "", "current": false, "connected": false, "detected": false
        }),
    }
}

fn claude_skill(cli: &Path) -> Value {
    match run_cli_json(cli, &["setup", "skill", "status", "--json"], Duration::from_secs(30)) {
        Ok(v) => claude_skill_from_status(&v),
        Err(_) => json!({
            "state": "unknown", "path": "", "version": "", "current": false, "connected": false, "detected": false
        }),
    }
}

fn list_instances(cli: &Path) -> Vec<Value> {
    match run_cli_json(cli, &["instance", "list", "--json"], Duration::from_secs(20)) {
        Ok(v) => v
            .get("data")
            .and_then(|d| d.get("instances"))
            .and_then(|a| a.as_array())
            .cloned()
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

pub fn projects_from_json(v: &Value) -> Vec<Value> {
    match v.get("data") {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    }
}

fn list_projects(cli: &Path) -> Vec<Value> {
    match run_cli_json(cli, &["project", "list", "--json"], Duration::from_secs(20)) {
        Ok(v) => projects_from_json(&v),
        Err(_) => Vec::new(),
    }
}

/// 页面状态：安装 / doctor / Claude Skill / 实例 / 项目列表（全部本机只读）。
pub fn state() -> Value {
    let Some(cli) = find_cli() else {
        return json!({
            "installed": false,
            "cliPath": "",
            "version": "",
            "appPath": EDITOR_APP,
            "appExists": Path::new(EDITOR_APP).is_dir(),
            "doctor": { "ok": false, "checks": [], "error": NO_CLI_MSG },
            "skill": { "state": "missing", "path": "", "version": "", "current": false, "connected": false, "detected": false },
            "instances": [],
            "projects": [],
            "guideUrl": INSTALL_GUIDE_URL,
            "workDir": default_work_root(),
            "skillName": SKILL_NAME,
        });
    };
    let version = version_of(&cli);
    let doctor = doctor_report(&cli);
    let skill = claude_skill(&cli);
    let instances = list_instances(&cli);
    let projects = list_projects(&cli);
    json!({
        "installed": true,
        "cliPath": cli.to_string_lossy(),
        "version": version,
        "appPath": EDITOR_APP,
        "appExists": Path::new(EDITOR_APP).is_dir(),
        "doctor": doctor,
        "skill": skill,
        "instances": instances,
        "projects": projects,
        "guideUrl": INSTALL_GUIDE_URL,
        "workDir": default_work_root(),
        "skillName": SKILL_NAME,
    })
}

/// 为 Claude 安装 / 修复造世界技能：`douyin-world setup skill install --for claude`。
/// 该命令可能弹出编辑器的授权窗口（需要用户点「授权」），所以给 180 秒超时。
pub fn install_skill() -> Result<Value, String> {
    let Some(cli) = find_cli() else {
        return Ok(json!({
            "ok": false,
            "message": NO_CLI_MSG,
            "output": "",
        }));
    };
    let (code, out, err) = run_cli(
        &cli,
        &["setup", "skill", "install", "--for", "claude"],
        Duration::from_secs(180),
    )
    .map_err(|e| format!("安装 Claude Skill 失败：{}；请在终端执行 `douyin-world setup skill install --for claude` 查看输出。", e))?;
    let combined = if out.trim().is_empty() { err } else if err.trim().is_empty() { out } else { format!("{}\n{}", out, err) };
    let ok = code == 0;
    let message = if ok {
        "已为 Claude 安装造世界技能（douyin-game-creator）；新开会话或重启 Claude 后生效".to_string()
    } else {
        "没有装成功：如果弹出了编辑器授权窗口，请点「授权」后重试；仍失败时在终端执行 `douyin-world setup skill install --for claude` 查看输出。".to_string()
    };
    Ok(json!({
        "ok": ok,
        "code": code,
        "message": message,
        "output": tail_chars(&combined, 2000),
    }))
}

pub fn normalize_topic(raw: Option<&str>) -> Result<&'static str, String> {
    let t = raw.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("workflow");
    GUIDE_TOPICS
        .iter()
        .find(|x| **x == t)
        .copied()
        .ok_or_else(|| {
            format!(
                "不认识的指南主题「{}」；可选：{}",
                t,
                GUIDE_TOPICS.join(" / ")
            )
        })
}

/// 读取 `douyin-world guide <topic> --json` 的 Markdown 文本。
pub fn guide(topic: Option<&str>) -> Result<Value, String> {
    let t = normalize_topic(topic)?;
    let Some(cli) = find_cli() else {
        return Err(NO_CLI_MSG.to_string());
    };
    let v = run_cli_json(&cli, &["guide", t, "--json"], Duration::from_secs(30))?;
    let text = v
        .pointer("/data/text")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    Ok(json!({ "topic": t, "text": text }))
}

/// `douyin-world --help` 与版本。
pub fn help() -> Result<Value, String> {
    let Some(cli) = find_cli() else {
        return Err(NO_CLI_MSG.to_string());
    };
    let (_, out, err) = run_cli(&cli, &["--help"], Duration::from_secs(20))
        .map_err(|e| format!("读取 douyin-world 帮助失败：{}；请在终端执行 `douyin-world --help` 查看。", e))?;
    let help_text = if !out.trim().is_empty() { out } else { err };
    let version = version_of(&cli);
    Ok(json!({
        "cliPath": cli.to_string_lossy(),
        "version": version,
        "help": help_text,
    }))
}

/// 组装 Claude 协作提示词：先读造世界技能，再按 workflow 指南做；非交互场景下把确认事项写进回复等用户答复。
pub fn build_chat_prompt(
    cli_path: &str,
    skill_path: &str,
    request: &str,
    mode_label: &str,
    work_dir: &Path,
) -> String {
    let combat_section = crate::combat_feel::prompt_block_if_combat(request, "world");
    format!(
        "你是 Forge「抖音造世界」工具里的协作助手。任务：{mode_label}。\n\n\
【必须遵守：先读造世界技能】\n\
1. 先用 Read 读取技能入口文件：{skill}\n\
   之后按 douyin-game-creator 技能与 `douyin-world guide` 指南执行；命令帮助用 `douyin-world <命令> --help`。\n\
2. 先跑 `douyin-world doctor --json`、`douyin-world instance list --json`、`douyin-world project list --json` 确认本机环境与实例状态。\n\
   新项目按 `douyin-world guide workflow`：`douyin-world project create <名称>` → 按返回的项目目录 `douyin-world instance start --project <目录> --mode offscreen`（或复用同项目已有实例）；完成时保存并停止本任务启动的后台实例。\n\
3. 命令直接用 PATH 里的 `douyin-world`（编辑器自带 CLI：{cli}）；需要机器可读结果时加 `--json`。\n\n\
【交互约束（重要）】\n\
- 当前是 Forge 里的非交互执行，没有 question 工具：技能要求向用户确认的事项（例如：场景生成模式「高品质模式 / 标准模式」；调用 `generation start model` / `generation start map` 等会消耗星光的服务前的费用确认），请在回复里用文字把选项、费用说明列清楚并停下来，等用户下一条消息确认后再继续；不要替用户擅自选择或绕过确认。\n\
- 用户已在本条需求里明确同意时，可按技能规则继续。\n\n\
{ui_rule}\n\n\
【工作目录】\n- {dir}\n\n\
【用户需求】\n{request}\n{combat_section}\n\
【硬性约束】\n\
- 不要读取、拼接或要求用户提供密码、验证码、Cookie 或令牌；登录只在造世界编辑器里由用户用抖音扫码完成。\n\
- 不要删除用户文件；不要改动当前项目与造世界工作区以外的路径。\n\
- 遇到报错要说明原因和用户下一步能做什么，不要静默重试，也不要编造成功。\n\
- 完成后用中文简明总结：做了什么 / 项目在哪 / 如何预览或交付 / 下一步。",
        skill = skill_path,
        cli = cli_path,
        dir = work_dir.display(),
        request = request,
        mode_label = mode_label,
        combat_section = combat_section,
        ui_rule = crate::ui_rule::block(),
    )
}

/// AI 协作：让 Claude CLI 在工作目录里按造世界技能创建 / 修改游戏与项目（流式事件走 channel）。
/// `mode = "new"` 在工作目录下新建；`mode = "edit"` 修改 `project_dir` 指定的已有项目。
pub fn chat(
    app: &tauri::AppHandle,
    request: &str,
    project_dir: Option<&str>,
    mode: &str,
    channel: &Channel<crate::claude_runner::StreamEvent>,
) -> Result<Value, String> {
    let req = request.trim();
    if req.is_empty() {
        return Err("请先写下你想让造世界做什么（例如：用造世界做一个小游戏）。".to_string());
    }
    if req.chars().count() > 8000 {
        return Err("需求太长了（超过 8000 字），请精简后再试。".to_string());
    }
    let Some(cli) = find_cli() else {
        return Err(NO_CLI_MSG.to_string());
    };
    let cli_str = cli.to_string_lossy().to_string();
    let skill = claude_skill(&cli);
    let skill_path = str_at(&skill, &["path"]);
    if skill_path.is_empty() || !Path::new(&skill_path).is_file() {
        return Err(format!(
            "还没有为 Claude 安装造世界技能（{}）：请在「工具设置 → 接入 Claude Skill」点「安装 Claude Skill」后再协作。",
            SKILL_NAME
        ));
    }
    let cfg = crate::config::load(app);
    let claude = crate::claude_runner::find_claude(cfg.claude_bin.as_deref())?;
    let root = PathBuf::from(default_work_root());
    let (work_dir, mode_label) = match mode {
        "new" => {
            fs::create_dir_all(&root).map_err(|e| {
                format!(
                    "创建工作目录失败（{}）：{}；请检查目录权限后重试。",
                    root.display(),
                    e
                )
            })?;
            (root.clone(), "新建造世界作品")
        }
        _ => {
            let dir = project_dir
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "请先在左侧「我的项目」里选一个项目，再让 Claude 修改。".to_string())?;
            let p = PathBuf::from(dir);
            if !p.is_dir() {
                return Err(format!(
                    "项目目录不存在：{}；请点「重新检查」刷新项目列表后再选。",
                    dir
                ));
            }
            (p, "修改已有造世界项目")
        }
    };
    let prompt = build_chat_prompt(&cli_str, &skill_path, req, &mode_label, &work_dir);
    let extra = vec!["Bash(douyin-world:*)".to_string()];
    let work_str = work_dir.to_string_lossy().to_string();
    let emit = |e: crate::claude_runner::StreamEvent| {
        let _ = channel.send(e);
    };
    let res = crate::claude_runner::run_chat_agent(
        &claude,
        &work_str,
        &prompt,
        cfg.model.as_deref(),
        Some(("world-creator", &work_str)),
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
            "Claude 已完成，但没有返回文字总结；请打开项目目录查看变化。"
        } else {
            "Claude 已按造世界技能处理完成。"
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_json_handles_noisy_output() {
        assert!(pick_json("").is_none());
        let v = pick_json("warning: something\n{\"ok\":true,\"command\":\"doctor\",\"data\":{}}\n").unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(pick_json("[1,2,3]").unwrap()[0], 1);
    }

    #[test]
    fn doctor_parsing_keeps_warn_state() {
        let sample = json!({
            "ok": true,
            "command": "doctor",
            "data": { "checks": [
                { "ok": true, "label": "来源", "detail": "编辑器 1.0.105" },
                { "ok": "warn", "label": "Creator", "detail": "未找到可用的 Creator 实例描述", "code": "INSTANCE_NOT_FOUND" }
            ]}
        });
        let d = doctor_from_json(&sample);
        assert_eq!(d["ok"], true);
        let checks = d["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 2);
        assert_eq!(checks[0]["ok"], true);
        assert_eq!(checks[1]["ok"], "warn");
        assert_eq!(checks[1]["code"], "INSTANCE_NOT_FOUND");
        // 失败结果也带可读 error
        let bad = doctor_from_json(&json!({"ok": false, "error": {"message": "未找到实例"}}));
        assert_eq!(bad["ok"], false);
        assert_eq!(bad["error"], "未找到实例");
        assert_eq!(bad["checks"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn claude_skill_from_status_reads_linked_and_missing() {
        let linked = json!({
            "ok": true, "command": "setup",
            "data": { "agents": [
                { "id": "codex", "detected": true, "skillFile": "/x/codex/SKILL.md", "skill": {"state": "missing"}, "connected": false },
                { "id": "claude", "detected": true, "skillFile": "/Users/demo/.claude/skills/douyin-game-creator/SKILL.md",
                  "skill": {"state": "linked", "version": "1.0.105", "current": true}, "connected": true }
            ]}
        });
        let s = claude_skill_from_status(&linked);
        assert_eq!(s["state"], "linked");
        assert_eq!(s["path"], "/Users/demo/.claude/skills/douyin-game-creator/SKILL.md");
        assert_eq!(s["version"], "1.0.105");
        assert_eq!(s["current"], true);
        assert_eq!(s["connected"], true);

        let none = claude_skill_from_status(&json!({"ok": true, "data": {"agents": []}}));
        assert_eq!(none["state"], "missing");
        assert_eq!(none["path"], "");
    }

    #[test]
    fn projects_from_json_accepts_array_data_only() {
        let list = json!({"ok": true, "data": [{"name": "小森林", "projectPath": "/Users/demo/a"}, {"projectName": "沙漠", "projectRoot": "/Users/demo/b"}]});
        let p = projects_from_json(&list);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0]["name"], "小森林");
        assert!(projects_from_json(&json!({"ok": true, "data": {}})).is_empty());
        assert!(projects_from_json(&json!({"ok": false})).is_empty());
    }

    #[test]
    fn topics_are_whitelisted() {
        assert_eq!(normalize_topic(None).unwrap(), "workflow");
        assert_eq!(normalize_topic(Some(" ")).unwrap(), "workflow");
        assert_eq!(normalize_topic(Some("quality")).unwrap(), "quality");
        assert_eq!(normalize_topic(Some("map")).unwrap(), "map");
        let err = normalize_topic(Some("rm -rf")).unwrap_err();
        assert!(err.contains("不认识的指南主题"), "{}", err);
    }

    #[test]
    fn chat_prompt_has_skill_and_confirmation_rules() {
        let prompt = build_chat_prompt(
            "/Applications/造世界编辑器.app/Contents/Resources/addon/awc-cli/bin/douyin-world",
            "/Users/demo/.claude/skills/douyin-game-creator/SKILL.md",
            "用造世界做一个小游戏",
            "新建造世界作品",
            Path::new("/Users/demo/Documents/ForgeWorlds"),
        );
        assert!(prompt.contains("douyin-game-creator/SKILL.md"));
        assert!(prompt.contains("douyin-world guide workflow"));
        assert!(prompt.contains("用造世界做一个小游戏"));
        assert!(prompt.contains("没有 question 工具"));
        assert!(prompt.contains("高品质模式 / 标准模式"));
        assert!(prompt.contains("消耗星光"));
        assert!(prompt.contains("不要读取、拼接或要求用户提供密码、验证码、Cookie 或令牌"));
        assert!(prompt.contains("不要删除用户文件"));
        assert!(prompt.contains("/Users/demo/Documents/ForgeWorlds"));
    }
}
