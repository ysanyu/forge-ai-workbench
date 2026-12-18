//! Claude CLI 的检测与「一键安装」。
//!
//! 用户机器上没装 CLI 时，设置页直接给一个按钮，把官方安装脚本跑起来，
//! 安装过程的输出原样流到界面上——不要黑箱等待，用户得看见它在下载什么。
//!
//! 安装脚本是官方渠道（`claude.ai/install.sh` / `install.ps1`），
//! npm 那条只作为兜底（2.1.15 起官方已把 npm 安装标为弃用）。

use serde::Serialize;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeStatus {
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    /// Node.js 版本；MCP 通道要用
    pub node: Option<String>,
    pub npm: bool,
    pub npx: bool,
    /// macos | linux | windows
    pub platform: String,
    /// 将要执行的安装命令（给用户看的原文）
    pub install_cmd: String,
}

pub fn platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// 官方安装脚本。(程序, 参数, 展示用的命令原文)
pub fn install_command() -> (String, Vec<String>, String) {
    if cfg!(target_os = "windows") {
        (
            "powershell".to_string(),
            vec![
                "-NoProfile".to_string(),
                "-ExecutionPolicy".to_string(),
                "Bypass".to_string(),
                "-Command".to_string(),
                "irm https://claude.ai/install.ps1 | iex".to_string(),
            ],
            "irm https://claude.ai/install.ps1 | iex".to_string(),
        )
    } else {
        let sh = "curl -fsSL https://claude.ai/install.sh | bash";
        (
            "bash".to_string(),
            vec!["-lc".to_string(), sh.to_string()],
            sh.to_string(),
        )
    }
}

/// 兜底：npm 全局安装（官方已弃用，但某些环境只有这条路通）。
pub fn npm_install_command() -> (String, Vec<String>, String) {
    let cmd = "npm install -g @anthropic-ai/claude-code";
    (
        if cfg!(target_os = "windows") { "npm.cmd".to_string() } else { "npm".to_string() },
        vec!["install".to_string(), "-g".to_string(), "@anthropic-ai/claude-code".to_string()],
        cmd.to_string(),
    )
}

/// 从 `claude --version` 的输出里取版本号（`1.2.3` 这种）。
/// 输出形态不稳（有的带 "claude " 前缀、有的带括号），所以只抓第一个数字串。
pub(crate) fn first_version(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let start = bytes.iter().position(|b| b.is_ascii_digit())?;
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
        end += 1;
    }
    let v = &s[start..end];
    let v = v.trim_end_matches('.');
    if v.is_empty() {
        None
    } else {
        Some(v.to_string())
    }
}

fn version_of(bin: &str) -> Option<String> {
    let out = Command::new(bin).arg("--version").output().ok()?;
    let text = if out.stdout.is_empty() {
        String::from_utf8_lossy(&out.stderr).to_string()
    } else {
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    first_version(&text)
}

/// 安装脚本常把 claude 装到这些位置，但当前进程的 PATH 是旧的。
/// 装完直接按路径找，避免"装好了却还显示未安装"。
pub(crate) fn candidate_paths() -> Vec<String> {
    // 统一走 path_ext：覆盖 ~/.npm-global/bin、nvm、fnm、Homebrew 等位置。
    // 保留这里的历史签名供 install() 与测试使用。
    let mut v: Vec<String> = crate::path_ext::candidate_paths("claude")
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    // Windows 官方安装脚本还可能落到 AppData\Local\Programs\claude
    if cfg!(windows) {
        if let Some(home) = std::env::var_os("USERPROFILE") {
            let p = std::path::PathBuf::from(home)
                .join("AppData/Local/Programs/claude/claude.exe");
            if p.is_file() {
                v.push(p.to_string_lossy().to_string());
            }
        }
    }
    v
}

/// 定位可执行文件。
///
/// 和 `claude_runner::find_claude` 的区别：这里会**校验**用户手填的路径真的存在，
/// 否则填错一个路径也会显示"已安装"，然后在真正调用时才炸。
pub fn resolve_bin(explicit: Option<&str>) -> Option<String> {
    let typed = explicit.map(|s| s.trim()).filter(|s| !s.is_empty());
    if let Some(p) = typed {
        if std::path::Path::new(p).is_file() {
            return Some(p.to_string());
        }
    }
    crate::claude_runner::find_claude(None)
        .ok()
        .or_else(|| candidate_paths().into_iter().next())
}

/// 在 PATH 之外再按常见目录找一次（GUI 应用的 PATH 被裁剪过）。
fn find_tool(name: &str) -> Option<std::path::PathBuf> {
    which::which(name).ok().or_else(|| {
        crate::path_ext::candidate_paths(name)
            .into_iter()
            .next()
    })
}

/// 当前状态：已装 / 版本 / Node 生态 / 平台 / 安装命令预览。
pub fn status(explicit: Option<&str>) -> ClaudeStatus {
    let path = resolve_bin(explicit);
    let version = path.as_deref().and_then(version_of);
    let node = find_tool("node")
        .and_then(|p| Command::new(p).arg("--version").output().ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    let (_, _, cmd) = install_command();

    ClaudeStatus {
        installed: path.is_some(),
        path,
        version,
        node,
        npm: find_tool("npm").is_some(),
        npx: find_tool("npx").is_some(),
        platform: platform().to_string(),
        install_cmd: cmd,
    }
}

/// 跑一条命令，边跑边把输出喂给 `emit`。返回 (是否成功, 合并输出)。
pub(crate) fn run_streaming(
    program: &str,
    args: &[String],
    emit: &dyn Fn(String),
) -> Result<(bool, String), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("无法执行 {}：{}", program, e))?;

    let (tx, rx) = mpsc::channel::<(bool, String)>();
    let mut handles = Vec::new();
    if let Some(out) = child.stdout.take() {
        let tx = tx.clone();
        handles.push(std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send((false, line)).is_err() {
                    break;
                }
            }
        }));
    }
    if let Some(err) = child.stderr.take() {
        let tx = tx.clone();
        handles.push(std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if tx.send((true, line)).is_err() {
                    break;
                }
            }
        }));
    }
    drop(tx);

    let mut merged = String::new();
    for (is_err, line) in rx {
        // 安装脚本的进度条会刷大量 \r 覆盖行，压成一行的同时别丢掉内容
        let line = line.replace('\r', "");
        if line.trim().is_empty() {
            continue;
        }
        if is_err {
            merged.push_str(&line);
            merged.push('\n');
        }
        emit(line);
        if merged.len() > 8000 {
            merged = merged.chars().rev().take(4000).collect::<Vec<_>>().into_iter().rev().collect();
        }
    }
    for h in handles {
        let _ = h.join();
    }

    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    Ok((ok, merged))
}

/// 一键安装。成功返回装好之后的状态（含真实路径，调用方负责写回配置）。
pub fn install(explicit: Option<&str>, emit: &dyn Fn(String)) -> Result<ClaudeStatus, String> {
    let (program, args, cmd) = install_command();
    emit(format!("开始安装 Claude CLI（{}）…", platform()));
    emit(format!("$ {}", cmd));

    let (ok, out) = run_streaming(&program, &args, emit)?;

    if !ok {
        // 官方脚本失败时，如果本机有 npm，再试一次 npm 那条老路
        let (npm_prog, npm_args, npm_cmd) = npm_install_command();
        if which::which(&npm_prog).is_ok() {
            emit("官方脚本没有成功，改用 npm 兜底…".to_string());
            emit(format!("$ {}", npm_cmd));
            let (ok2, out2) = run_streaming(&npm_prog, &npm_args, emit)?;
            if !ok2 {
                return Err(format!(
                    "安装失败。\n官方脚本输出：{}\nnpm 输出：{}",
                    out.trim(),
                    out2.trim()
                ));
            }
        } else {
            return Err(format!(
                "安装失败，且本机没有 npm 可以兜底。\n安装脚本输出：{}",
                out.trim()
            ));
        }
    }

    // 装完立刻复检：脚本装的路径通常还没进当前进程的 PATH
    let st = status(explicit);
    if st.installed {
        emit(format!(
            "安装完成：{} {}",
            st.path.clone().unwrap_or_default(),
            st.version.clone().unwrap_or_default()
        ));
        Ok(st)
    } else {
        Err("安装脚本跑完了，但没找到 claude 可执行文件。请重开一个终端执行 `claude --version` 确认，或在设置里手动填路径。".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_version_from_typical_outputs() {
        assert_eq!(first_version("1.2.3 (Claude Code)").as_deref(), Some("1.2.3"));
        assert_eq!(first_version("claude 2.1.15").as_deref(), Some("2.1.15"));
        assert_eq!(first_version("v0.9.0").as_deref(), Some("0.9.0"));
        // 结尾的点不该留在版本号里
        assert_eq!(first_version("1.2.3.").as_deref(), Some("1.2.3"));
    }

    #[test]
    fn version_parsing_handles_garbage() {
        assert_eq!(first_version("no numbers here"), None);
        assert_eq!(first_version(""), None);
    }

    #[test]
    fn install_command_targets_official_script() {
        let (program, args, shown) = install_command();
        if cfg!(target_os = "windows") {
            assert_eq!(program, "powershell");
            assert!(shown.contains("install.ps1"), "{}", shown);
        } else {
            assert_eq!(program, "bash");
            assert!(shown.contains("claude.ai/install.sh"), "{}", shown);
            assert!(args.iter().any(|a| a.contains("install.sh")));
        }
    }

    #[test]
    fn npm_fallback_is_global_install_of_official_package() {
        let (program, args, shown) = npm_install_command();
        assert!(program.starts_with("npm"), "{}", program);
        assert!(args.contains(&"-g".to_string()));
        assert!(args.iter().any(|a| a == "@anthropic-ai/claude-code"));
        assert!(shown.contains("@anthropic-ai/claude-code"));
    }

    #[test]
    fn candidates_are_absolute_and_only_existing_files() {
        // 这条只验证"过滤器真的在过滤"，具体路径随机器而变
        let c = candidate_paths();
        for p in &c {
            assert!(std::path::Path::new(p).is_absolute(), "{} 不是绝对路径", p);
            assert!(std::path::Path::new(p).is_file(), "{} 不该出现在结果里", p);
        }
    }

    #[test]
    fn bogus_explicit_path_is_not_trusted() {
        // 手填错路径时不能当作"已安装"，要回落到自动检测
        let r = resolve_bin(Some("/nonexistent/definitely-not-claude"));
        assert_ne!(
            r.as_deref(),
            Some("/nonexistent/definitely-not-claude"),
            "不存在的路径不该被采信"
        );
    }

    #[test]
    fn blank_explicit_path_falls_back_to_detection() {
        assert_eq!(resolve_bin(Some("   ")).is_some(), crate::claude_runner::find_claude(None).is_ok());
    }

    #[test]
    fn status_reports_platform_and_command_even_when_missing() {
        let st = status(Some("/nonexistent/definitely-not-claude"));
        assert!(!st.platform.is_empty());
        assert!(!st.install_cmd.is_empty());
        // 未安装时不该编造版本号
        if !st.installed {
            assert!(st.version.is_none());
            assert!(st.path.is_none());
        }
    }
}
