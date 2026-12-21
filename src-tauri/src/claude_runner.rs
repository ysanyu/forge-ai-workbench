use serde::Serialize;
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use tauri::ipc::Channel;

/// 退出码 143 = 128 + SIGTERM。自定义模型网关在会话被中断后会顺手打一行
/// `unrecognized_model`，把它当主因会误导用户；这里单独识别中断退出。
fn is_sigterm_exit(status: std::process::ExitStatus) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal() == Some(15) || status.code() == Some(143)
    }
    #[cfg(not(unix))]
    {
        status.code() == Some(143)
    }
}

fn format_claude_exit(status: std::process::ExitStatus, stderr: &str) -> String {
    if is_sigterm_exit(status) {
        return "claude 进程被中断（SIGTERM）；可能是任务被停止、应用重启或外部进程结束，可重新推进该项".into();
    }
    let msg = format!("claude 退出码 {:?}", status.code());
    if stderr.trim().is_empty() {
        msg
    } else {
        format!("{}: {}", msg, stderr.trim())
    }
}

/// 要注入给 Claude 的 MCP 配置。
///
/// 只在需要 Claude 自己去读写外部系统（如 TAPD 缺陷）时传。普通对话传 None，
/// 避免每次启动都去拉起 MCP 子进程、拖慢首字。
#[derive(Clone, Debug)]
pub struct McpOptions {
    /// `--mcp-config` 指向的 JSON 文件路径
    pub config_path: String,
    /// 预授权工具前缀，如 `mcp__tapd`。`-p` 非交互模式没人能点「允许」，
    /// 不预先放行的话第一次 MCP 调用就被权限拦掉。
    pub allowed_tools: String,
}

/// 单次 `claude -p` 生成纯文本（禁工具、单轮），带等待心跳与较长超时。
/// Blender / Sculta 这类要模型一次性写长脚本的工具共用，避免 240 秒就被误判超时。
pub fn run_claude_text_once(
    claude_bin: &str,
    model: Option<&str>,
    prompt: &str,
    work_dir: &std::path::Path,
    label: &str,
    timeout: std::time::Duration,
    heartbeat: &dyn Fn(String),
) -> Result<String, String> {
    let mut cmd = Command::new(claude_bin);
    cmd.arg("-p")
        .arg(prompt)
        .args(["--output-format", "text"])
        .args(["--tools", ""])
        .args(["--strict-mcp-config"])
        .args(["--no-session-persistence"])
        .args(["--max-turns", "1"])
        .args(["--effort", "low"])
        .current_dir(work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for key in [
        "CLAUDECODE",
        "AI_AGENT",
        "CLAUDE_PID",
        "CLAUDE_EFFORT",
        "CLAUDE_CODE_SSE_PORT",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_CODE_CHILD_SESSION",
        "CLAUDE_CODE_MESSAGING_SOCKET",
        "CLAUDE_CODE_MESSAGING_TOKEN",
        "CLAUDE_CODE_CHILD_NOTES_DIR",
        "CLAUDE_CODE_AUTO_MODE_SERVER",
        "CLAUDE_CODE_SESSION_ATTENDED",
    ] {
        cmd.env_remove(key);
    }
    if let Some(m) = model {
        if !m.trim().is_empty() {
            cmd.arg("--model").arg(m.trim());
        }
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动{}失败：{}", label, e))?;
    let pid = child.id();
    crate::busy::global().add_pid(pid);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let started = std::time::Instant::now();
    let mut last_beat = 0u64;
    let timeout_secs = timeout.as_secs().max(1);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                let secs = started.elapsed().as_secs();
                if secs >= timeout_secs {
                    let _ = child.kill();
                    let _ = child.wait();
                    crate::busy::global().remove_pid(pid);
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    return Err(format!(
                        "{}超时（超过 {} 秒）。说明 Claude CLI / 模型侧响应太慢或任务过于复杂：可以换更快的模型、精简描述，或稍后重试",
                        label, timeout_secs
                    ));
                }
                if secs >= last_beat + 15 {
                    last_beat = secs;
                    heartbeat(format!(
                        "{}仍在进行，已等待 {} 秒（Claude 正在思考 / 生成脚本，请稍候）…",
                        label, secs
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            Err(e) => {
                crate::busy::global().remove_pid(pid);
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err(format!("等待{}失败：{}", label, e));
            }
        }
    };
    crate::busy::global().remove_pid(pid);
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    if !status.success() {
        let err_text = String::from_utf8_lossy(&err);
        let tail: String = err_text
            .chars()
            .rev()
            .take(500)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        return Err(format!(
            "{}失败：{}",
            label,
            if tail.trim().is_empty() {
                "命令行退出异常，请确认 Claude CLI 可正常登录使用后重试"
            } else {
                tail.trim()
            }
        ));
    }
    Ok(String::from_utf8_lossy(&out).to_string())
}

/// 发送给前端的流式事件
#[derive(Serialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum StreamEvent {
    /// 会话初始化，携带 sessionId 与模型
    Init { session_id: String, model: String },
    /// 助手文本增量
    Text { text: String },
    /// 思考过程增量（不进入正文，前端折叠展示）
    Thinking { text: String },
    /// 工具调用
    Tool { name: String, input: String },
    /// 一轮完成
    Result { text: String, session_id: String, is_error: bool },
    /// Claude CLI 汇报的本轮模型用量（input/output/cache），用于更准的上下文预算
    Usage {
        input_tokens: u32,
        output_tokens: u32,
        cache_read_input_tokens: u32,
        cache_creation_input_tokens: u32,
    },
    /// 提示（如会话失效已重建）
    Notice { message: String },
    /// 错误
    Error { message: String },
}

/// 解析一条 assistant 消息里的 content 块，分发为流式事件。
/// 抽成独立函数便于用构造数据做确定性测试（不依赖真实 CLI）。
fn emit_assistant_blocks(
    content: &serde_json::Value,
    result_text: &mut String,
    emit: &dyn Fn(StreamEvent),
) {
    let arr = match content.as_array() {
        Some(a) => a,
        None => return,
    };
    for block in arr {
        let btype = block.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match btype {
            "text" => {
                if let Some(text) = block.get("text").and_then(|v| v.as_str()) {
                    result_text.push_str(text);
                    emit(StreamEvent::Text {
                        text: text.to_string(),
                    });
                }
            }
            // 思考过程：单独成事件，前端折叠展示，不进入正文
            "thinking" => {
                if let Some(t) = block.get("thinking").and_then(|v| v.as_str()) {
                    if !t.trim().is_empty() {
                        emit(StreamEvent::Thinking {
                            text: t.to_string(),
                        });
                    }
                }
            }
            "tool_use" => {
                let name = block
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("tool")
                    .to_string();
                let input = block.get("input").map(|v| v.to_string()).unwrap_or_default();
                emit(StreamEvent::Tool { name, input });
            }
            _ => {}
        }
    }
}

/// 从 stream-json 的 result / assistant 消息里提取模型真实用量。
/// 字段名同时兼容 Claude CLI 的 `input_tokens` / `cache_read_input_tokens` 与
/// Anthropic API 风格的别名；拿不到时返回 None，前端继续用字符估算兜底。
pub fn parse_usage(value: &serde_json::Value) -> Option<(u32, u32, u32, u32)> {
    // 按层级从具体到外层：message.usage > message > usage > 顶层
    let mut candidates = vec![value];
    if let Some(u) = value.get("usage") {
        candidates.push(u);
    }
    if let Some(m) = value.get("message") {
        if let Some(u) = m.get("usage") {
            candidates.push(u);
        }
        candidates.push(m);
    }
    let num = |keys: &[&str]| -> u32 {
        for c in candidates.iter().rev() {
            for k in keys {
                if let Some(v) = c.get(*k).and_then(|v| v.as_u64()) {
                    return v.min(u32::MAX as u64) as u32;
                }
            }
        }
        0
    };
    let input = num(&["input_tokens", "inputTokens"]);
    let output = num(&["output_tokens", "outputTokens"]);
    if input == 0 && output == 0 {
        return None;
    }
    Some((
        input,
        output,
        num(&["cache_read_input_tokens", "cacheReadInputTokens"]),
        num(&["cache_creation_input_tokens", "cacheCreationInputTokens"]),
    ))
}

/// 处理 CLI 的 system 消息：只有 `subtype == "init"` 需要告诉前端会话信息。
///
/// 注意 CLI 在 `--verbose` 下会为**每个思考 token** 推一条
/// `{"type":"system","subtype":"thinking_tokens",...}`（一次长思考几万条）。
/// 之前这里对任何 system 消息都发 `Init`，前端每个事件都会重设整段思考文本、
/// 重建工具列表，并读 `scrollHeight` 强制整页 layout；几万次事件叠加后 WebView
/// 主线程被 layout 打满，整个窗口表现为卡死（系统 cpu_resource 诊断里能看到
/// RunJavaScript → scrollHeight → RenderFlexibleBox 的堆栈）。这些进度消息对
/// 界面没有任何用处，直接丢掉。
fn emit_system_event(value: &serde_json::Value, sid: &str, emit: &dyn Fn(StreamEvent)) {
    let subtype = value
        .get("subtype")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if subtype != "init" {
        return;
    }
    let model = value
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    emit(StreamEvent::Init {
        session_id: sid.to_string(),
        model,
    });
}

/// 判断错误文本是否表示"会话不存在/失效"。
fn is_session_not_found(text: &str) -> bool {
    let s = text.to_lowercase();
    s.contains("no conversation found")
        || s.contains("session not found")
        || (s.contains("session id") && s.contains("not found"))
        || s.contains("does not exist")
        || s.contains("resume_target_not_found")
}

/// 定位 claude 可执行文件
pub fn find_claude(explicit: Option<&str>) -> Result<String, String> {
    if let Some(p) = explicit {
        if !p.trim().is_empty() {
            return Ok(p.to_string());
        }
    }
    if let Ok(path) = which::which("claude") {
        return Ok(path.to_string_lossy().to_string());
    }
    // GUI 应用启动自 Finder / Dock 时只拿到系统 PATH，shell 里的
    // ~/.npm-global/bin、~/.local/bin、Homebrew、nvm 全都不可见。
    // 按常见安装目录兜底，别把装好的 CLI 误报成「未安装」。
    if let Some(path) = crate::path_ext::candidate_paths("claude").into_iter().next() {
        return Ok(path.to_string_lossy().to_string());
    }
    Err("未找到 claude CLI，请确认已安装 Claude Code 并在 PATH 中，或在设置里指定路径".to_string())
}

/// 同步运行一次对话，流式事件通过 channel 推送。
/// 返回最终 session_id（用于下一轮继续）。
///
/// 若传入的 session_id 在 Claude 侧不存在（会话被清理 / 换机器 / 脏数据），
/// 会自动降级为新建会话重试一次，保证对话可用。
pub fn run_chat(
    claude_bin: &str,
    project_path: &str,
    prompt: &str,
    session_id: Option<&str>,
    model: Option<&str>,
    mcp: Option<&McpOptions>,
    channel: &Channel<StreamEvent>,
) -> Result<String, String> {
    run_chat_inner(
        claude_bin,
        project_path,
        prompt,
        session_id,
        model,
        mcp,
        Some(("chat", project_path)),
        &|e| { let _ = channel.send(e); },
        &[],
    )
}

/// 与 run_chat 相同，但额外收集助手正文一起返回。
/// 用于「解析原型」这类场景：既要把过程流式推给前端，又要在 Claude 没写文件时
/// 从回复文本里抠出 HTML 兜底。
pub fn run_chat_collect(
    claude_bin: &str,
    project_path: &str,
    prompt: &str,
    model: Option<&str>,
    task: Option<(&str, &str)>,
    channel: &Channel<StreamEvent>,
) -> Result<(String, String), String> {
    run_chat_collect_mcp(claude_bin, project_path, prompt, model, None, task, channel)
}

/// 与 `run_chat_collect` 相同，但可注入 MCP 配置。
/// 用于「UI 设计稿分析 / 一键复刻」这类必须让 Claude 调用设计平台 MCP 的场景。
pub fn run_chat_collect_mcp(
    claude_bin: &str,
    project_path: &str,
    prompt: &str,
    model: Option<&str>,
    mcp: Option<&McpOptions>,
    task: Option<(&str, &str)>,
    channel: &Channel<StreamEvent>,
) -> Result<(String, String), String> {
    let text = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let text2 = text.clone();
    // 原型 / UI / 缺陷修复这类「一次性任务」也要默认开启内置技能：
    // find-skills 先搜合适的做法，grilling 在关键决策没定时追问。
    let prompt = if prompt.contains("【技能使用约定")
        || prompt.contains(crate::builtin_skills::SKIP_POLICY_MARKER)
    {
        prompt.to_string()
    } else {
        format!("{}\n\n---\n\n{}", crate::builtin_skills::policy_block(), prompt)
    };
    let session = run_chat_inner(
        claude_bin,
        project_path,
        &prompt,
        None,
        model,
        mcp,
        task,
        &|e| {
            match &e {
                StreamEvent::Text { text: t } => {
                    if let Ok(mut g) = text2.lock() {
                        g.push_str(t);
                    }
                }
                StreamEvent::Result { text: t, .. } => {
                    if let Ok(mut g) = text2.lock() {
                        if g.is_empty() {
                            g.push_str(t);
                        }
                    }
                }
                _ => {}
            }
            let _ = channel.send(e);
        },
        &[],
    )?;
    let collected = text.lock().map(|g| g.clone()).unwrap_or_default();
    Ok((session, collected))
}

/// 供「自升级」这类需要改仓库代码的后台任务使用：事件走闭包、不经过 Tauri Channel，
/// 额外预授权一组只读 / 本地构建命令（绝不含 git push / gh / 上传类命令）。
pub fn run_chat_agent(
    claude_bin: &str,
    project_path: &str,
    prompt: &str,
    model: Option<&str>,
    task: Option<(&str, &str)>,
    extra_allowed: &[String],
    emit: &dyn Fn(StreamEvent),
) -> Result<(String, String), String> {
    let text = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let text2 = text.clone();
    let session = run_chat_inner(
        claude_bin,
        project_path,
        prompt,
        None,
        model,
        None,
        task,
        &|e| {
            match &e {
                StreamEvent::Text { text: t } => {
                    if let Ok(mut g) = text2.lock() {
                        g.push_str(t);
                    }
                }
                StreamEvent::Result { text: t, .. } => {
                    if let Ok(mut g) = text2.lock() {
                        if g.is_empty() {
                            g.push_str(t);
                        }
                    }
                }
                _ => {}
            }
            emit(e);
        },
        extra_allowed,
    )?;
    let collected = text.lock().map(|g| g.clone()).unwrap_or_default();
    Ok((session, collected))
}

/// 与 run_chat 相同，但事件通过闭包发出（便于测试）。
fn run_chat_inner(
    claude_bin: &str,
    project_path: &str,
    prompt: &str,
    session_id: Option<&str>,
    model: Option<&str>,
    mcp: Option<&McpOptions>,
    task: Option<(&str, &str)>,
    emit: &dyn Fn(StreamEvent),
    extra_allowed: &[String],
) -> Result<String, String> {
    let sid = session_id.unwrap_or("");

    // 第一次尝试：按传入的 session_id 续接（或新建）
    match run_once(claude_bin, project_path, prompt, sid, model, mcp, task, emit, false, extra_allowed) {
        Ok(final_sid) => return Ok(final_sid),
        Err((msg, recoverable)) => {
            if recoverable && !sid.is_empty() {
                // 会话失效 → 通知前端并用新会话重试
                emit(StreamEvent::Notice {
                    message: "检测到原会话已失效，已自动为你开启新会话继续对话。".to_string(),
                });
                match run_once(claude_bin, project_path, prompt, "", model, mcp, task, emit, true, extra_allowed) {
                    Ok(new_sid) => return Ok(new_sid),
                    Err((msg2, _)) => return Err(msg2),
                }
            }
            Err(msg)
        }
    }
}

/// `-p` 非交互模式没人能点「允许」：这些工具必须预授权。
/// `npx skills` 有的模型会写成 `npx -y skills` / `npx --yes skills`，三种都放行；
/// 注意权限规则只匹配单条命令，提示词里已要求不要用 `;` / `&&` / `|` 拼接。
fn base_allowed_tools() -> Vec<String> {
    vec![
        "Skill".to_string(),
        "Bash(npx skills:*)".to_string(),
        "Bash(npx -y skills:*)".to_string(),
        "Bash(npx --yes skills:*)".to_string(),
    ]
}

/// 单次执行。成功返回最终 session_id。
/// 失败返回 (错误信息, 是否为"会话失效"可恢复错误)。
/// emit_error 控制是否推送 Error 事件（失效重试的第一次不推，避免误导）。
fn run_once(
    claude_bin: &str,
    project_path: &str,
    prompt: &str,
    session_id: &str,
    model: Option<&str>,
    mcp: Option<&McpOptions>,
    task: Option<(&str, &str)>,
    emit: &dyn Fn(StreamEvent),
    emit_error: bool,
    extra_allowed: &[String],
) -> Result<String, (String, bool)> {
    let mut cmd = Command::new(claude_bin);
    cmd.arg("-p")
        .arg(prompt)
        .arg("--output-format")
        .arg("stream-json")
        .arg("--permission-mode")
        .arg("acceptEdits")
        .arg("--verbose")
        .current_dir(project_path)
        // stdin 置空：防止 -p 模式下 claude 等待 stdin EOF 而挂起。
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if !session_id.is_empty() {
        cmd.arg("--resume").arg(session_id);
    }
    if let Some(m) = model {
        if !m.is_empty() {
            cmd.arg("--model").arg(m);
        }
    }
    // -p 非交互模式没人能点「允许」：Skill 与 `npx skills` 必须预授权，
    // 否则内置的 grilling / find-skills 实际调不起来。
    let mut allowed = base_allowed_tools();
    allowed.extend(extra_allowed.iter().cloned());
    // MCP 注入：配置从文件读，工具按前缀预授权。
    // --strict-mcp-config 保证只加载我们给的那一份，不吃用户全局 ~/.claude.json 里
    // 已有的 MCP 配置——否则同一台机器上跑出来的行为会随用户环境漂移。
    if let Some(m) = mcp {
        cmd.arg("--mcp-config").arg(&m.config_path);
        cmd.arg("--strict-mcp-config");
        if !m.allowed_tools.is_empty() {
            allowed.push(m.allowed_tools.clone());
        }
    }
    cmd.arg("--allowedTools").args(&allowed);

    let mut child = cmd.spawn().map_err(|e| {
        // 最常见的一种：npm 装的 CLI 里 bin/claude 是个 644 的占位脚本
        // （postinstall 没跑完），GUI 一 spawn 就是 Permission denied。
        let msg = if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!(
                "启动 claude 失败：{}（CLI 文件不可执行，通常是 npm 安装残留的占位脚本）。\
                 请在终端运行 `claude --version` 确认，必要时重装 Claude Code。",
                e
            )
        } else {
            format!("启动 claude 失败: {}", e)
        };
        (msg, false)
    })?;
    let stdout = child.stdout.take().ok_or(("无法读取 claude 输出".to_string(), false))?;

    // 登记 pid：用户确认退出时要把这些 claude 子进程一起结束掉，
    // 否则关掉窗口它们还在后台跑（继续烧 token，而且没人能看到结果）。
    let child_pid = child.id();
    crate::busy::global().add_pid(child_pid);
    if let Some((kind, task_project)) = task {
        crate::busy::global().register_task_pid(kind, task_project, child_pid);
    }

    // 关键：stderr 必须在读取 stdout 的同时被持续消费，否则 claude 往 stderr
    // 写入超过管道缓冲区（~64KB）时会阻塞，导致 stdout 读端与 stderr 写端互相等待 → 卡死。
    // 用独立线程把 stderr 收进缓冲区，wait 后再 join 取回。
    let stderr_handle = child.stderr.take().map(|mut s| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = String::new();
            let _ = s.read_to_string(&mut buf);
            buf
        })
    });

    let reader = BufReader::new(stdout);

    let mut final_session = session_id.to_string();
    let mut result_text = String::new();
    let mut startup_resume_not_found = false;

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue,
        };
        if line.trim().is_empty() {
            continue;
        }
        let value: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let kind = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let sid = value
            .get("session_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !sid.is_empty() {
            final_session = sid.clone();
        }
        if let Some((input, output, cache_read, cache_creation)) = parse_usage(&value) {
            emit(StreamEvent::Usage {
                input_tokens: input,
                output_tokens: output,
                cache_read_input_tokens: cache_read,
                cache_creation_input_tokens: cache_creation,
            });
        }

        match kind {
            "system" => emit_system_event(&value, &sid, emit),
            "assistant" => {
                if let Some(content) = value.get("message").and_then(|m| m.get("content")) {
                    emit_assistant_blocks(content, &mut result_text, emit);
                }
            }
            "result" => {
                let is_error = value
                    .get("is_error")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                // 启动即失败（如 resume 目标不存在）：错误文本在 errors 数组里，
                // result 字段为空。不要向前端推空 result，交给外层走恢复逻辑。
                let reason = value
                    .get("startup_failure_reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if reason == "resume_target_not_found" {
                    startup_resume_not_found = true;
                    continue;
                }
                let text = value
                    .get("result")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&result_text)
                    .to_string();
                if !text.is_empty() && result_text.is_empty() {
                    emit(StreamEvent::Text { text: text.clone() });
                }
                emit(StreamEvent::Result {
                    text,
                    session_id: sid,
                    is_error,
                });
            }
            _ => {}
        }
    }

    let status = child
        .wait()
        .map_err(|e| (format!("等待 claude 结束失败: {}", e), false))?;
    crate::busy::global().remove_pid(child_pid);
    if let Some((kind, task_project)) = task {
        crate::busy::global().unregister_task_pid(kind, task_project, child_pid);
    }
    let stopped = crate::busy::global().take_stopped(child_pid);
    let stderr = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    if stopped {
        // 用户主动停止：不要把 SIGTERM 后的 stderr 当成错误吓人
        return Err(("已停止当前任务".to_string(), false));
    }
    if !status.success() {
        let recoverable = startup_resume_not_found
            || is_session_not_found(&stderr)
            || is_sigterm_exit(status);
        let msg = format_claude_exit(status, &stderr);
        if emit_error && !recoverable {
            emit(StreamEvent::Error { message: msg.clone() });
        }
        return Err((msg, recoverable));
    }

    Ok(final_session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn sigterm_exit_is_not_blamed_on_model() {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            let status = std::process::ExitStatus::from_raw(15);
            assert!(is_sigterm_exit(status));
            let msg = format_claude_exit(status, "[claude-code:unrecognized_model] {\"model\":\"cn:hy4flash[1m]\"}");
            assert!(msg.contains("SIGTERM"), "{}", msg);
            assert!(!msg.contains("unrecognized_model"), "{}", msg);
        }
        let code143 = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("exit 143")
            .status()
            .unwrap();
        assert!(is_sigterm_exit(code143));
        assert!(format_claude_exit(code143, "").contains("SIGTERM"));
    }

    #[test]
    fn detects_missing_session_errors() {
        assert!(is_session_not_found("Error: No conversation found with session ID: bab30b1a-xxx"));
        assert!(is_session_not_found("Session not found: abc123"));
        assert!(is_session_not_found("The session id does not exist"));
        assert!(is_session_not_found("resume_target_not_found"));
        // 普通错误不应被误判为会话失效
        assert!(!is_session_not_found("permission denied"));
        assert!(!is_session_not_found("rate limit exceeded"));
        assert!(!is_session_not_found("network timeout"));
    }

    #[test]
    fn parses_thinking_and_text_blocks() {
        let content = serde_json::json!([
            { "type": "thinking", "thinking": "先看目录结构，再决定改哪个文件。" },
            { "type": "text", "text": "好的，我来改首页。" },
            { "type": "tool_use", "name": "Read", "input": { "file_path": "src/App.jsx" } },
            { "type": "redacted_thinking", "data": "xxx" }
        ]);

        let events = Mutex::new(Vec::<StreamEvent>::new());
        let mut result_text = String::new();
        emit_assistant_blocks(&content, &mut result_text, &|e| {
            events.lock().unwrap().push(e)
        });

        let ev = events.lock().unwrap();
        // 思考块必须以 Thinking 事件单独出现
        assert!(
            ev.iter().any(|e| matches!(e, StreamEvent::Thinking { text } if text.contains("目录结构"))),
            "应产生 Thinking 事件"
        );
        assert!(ev.iter().any(|e| matches!(e, StreamEvent::Text { text } if text.contains("改首页"))));
        assert!(ev.iter().any(|e| matches!(e, StreamEvent::Tool { name, .. } if name == "Read")));
        // 正文不吸收思考内容
        assert_eq!(result_text, "好的，我来改首页。");
        assert!(!result_text.contains("目录结构"));
        assert_eq!(ev.len(), 3, "redacted_thinking 等未知块应被忽略");
    }

    #[test]
    fn usage_is_parsed_from_result_and_assistant_shapes() {
        let result = serde_json::json!({
            "type": "result",
            "usage": { "input_tokens": 1200, "output_tokens": 300, "cache_read_input_tokens": 4000 },
        });
        assert_eq!(parse_usage(&result), Some((1200, 300, 4000, 0)));
        let assistant = serde_json::json!({
            "type": "assistant",
            "message": { "usage": { "inputTokens": 50, "outputTokens": 9, "cacheCreationInputTokens": 7 } },
        });
        assert_eq!(parse_usage(&assistant), Some((50, 9, 0, 7)));
        assert_eq!(parse_usage(&serde_json::json!({"type": "system"})), None);
    }

    #[test]
    fn system_thinking_token_noise_is_ignored() {
        let events = Mutex::new(Vec::<StreamEvent>::new());
        let emit = |e| events.lock().unwrap().push(e);

        // --verbose 下每个思考 token 都会推一条 thinking_tokens：不能变成前端事件
        emit_system_event(
            &serde_json::json!({
                "type": "system", "subtype": "thinking_tokens",
                "estimated_tokens": 1234, "estimated_tokens_delta": 1
            }),
            "sid-1",
            &emit,
        );
        assert!(events.lock().unwrap().is_empty(), "thinking_tokens 不应推送事件");

        emit_system_event(
            &serde_json::json!({
                "type": "system", "subtype": "init", "model": "claude-sonnet-5"
            }),
            "sid-2",
            &emit,
        );
        let ev = events.lock().unwrap();
        assert_eq!(ev.len(), 1, "init 仍应推送一次");
        assert!(matches!(
            &ev[0],
            StreamEvent::Init { session_id, model }
                if session_id == "sid-2" && model == "claude-sonnet-5"
        ));
    }

    #[test]
    fn empty_thinking_is_skipped() {
        let content = serde_json::json!([{ "type": "thinking", "thinking": "   " }]);
        let events = Mutex::new(Vec::<StreamEvent>::new());
        let mut result_text = String::new();
        emit_assistant_blocks(&content, &mut result_text, &|e| {
            events.lock().unwrap().push(e)
        });
        assert!(events.lock().unwrap().is_empty(), "空白思考块不应推送事件");
    }

    #[test]
    fn allows_skill_and_npx_skills_variants() {
        let allowed = base_allowed_tools();
        assert!(allowed.iter().any(|a| a == "Skill"));
        assert!(allowed.iter().any(|a| a == "Bash(npx skills:*)"));
        assert!(allowed.iter().any(|a| a == "Bash(npx -y skills:*)"));
        assert!(allowed.iter().any(|a| a == "Bash(npx --yes skills:*)"));
    }

    /// 真实端到端：传入一个不存在的 session_id，应自动重建并返回有效 session。
    /// 需要本机 claude CLI 可用；不可用时跳过。
    #[test]
    fn bad_session_auto_recovers_e2e() {
        let claude_bin = match find_claude(None) {
            Ok(p) => p,
            Err(_) => {
                eprintln!("跳过：本机无 claude CLI");
                return;
            }
        };
        let tmp = std::env::temp_dir().join(format!("forge-recover-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let events = Mutex::new(Vec::<StreamEvent>::new());
        let result = run_chat_inner(
            &claude_bin,
            &tmp.to_string_lossy(),
            "只回复两个字：收到",
            Some("bab30b1a-5bf5-46bd-8efc-c351d99e61c1"),
            None,
            None,
            None,
            &|e| { events.lock().unwrap().push(e); },
            &[],
        );

        std::fs::remove_dir_all(&tmp).ok();

        let sid = result.expect("坏 session 应自动恢复，不应返回 Err");
        assert!(!sid.is_empty());
        assert_ne!(sid, "bab30b1a-5bf5-46bd-8efc-c351d99e61c1");
        let ev = events.lock().unwrap();
        assert!(ev.iter().any(|e| matches!(e, StreamEvent::Notice { .. })), "应推送会话重建提示");
        assert!(ev.iter().any(|e| matches!(e, StreamEvent::Text { .. })), "应收到助手回复");
    }
}
