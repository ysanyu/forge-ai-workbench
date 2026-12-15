//! 代码 tab 内置终端：每个项目一个常驻 shell 会话 + 一键启动计划。
//!
//! - shell 使用管道读输出、写输入，不依赖 PTY（跨平台零额外依赖）；
//! - 输出通过 `forge://terminal` 事件推给前端，结束/退出时也会推事件；
//! - 退出应用时统一收掉所有子进程（Unix 发进程组 TERM/KILL，Windows taskkill /T）。

use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::Emitter;

struct Session {
    id: u64,
    child: Arc<Mutex<Child>>,
    stdin: Arc<Mutex<ChildStdin>>,
}

static SESSIONS: OnceLock<Mutex<HashMap<String, Session>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn registry() -> &'static Mutex<HashMap<String, Session>> {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalEvent {
    pub project: String,
    pub session_id: u64,
    pub kind: String,
    pub data: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPlan {
    pub dir: String,
    pub manager: String,
    pub script: String,
    pub need_install: bool,
    pub install_command: String,
    pub start_command: String,
    pub command: String,
    pub note: String,
}

fn emit(app: &tauri::AppHandle, project: &str, session_id: u64, kind: &str, data: String) {
    let _ = app.emit(
        "forge://terminal",
        &TerminalEvent {
            project: project.to_string(),
            session_id,
            kind: kind.to_string(),
            data,
        },
    );
}

fn shell_command() -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        let shell = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
        (shell, vec!["/Q".to_string()])
    }
    #[cfg(not(windows))]
    {
        if let Ok(sh) = std::env::var("SHELL") {
            if !sh.trim().is_empty() && Path::new(&sh).is_file() {
                return (sh, Vec::new());
            }
        }
        if Path::new("/bin/zsh").is_file() {
            ("/bin/zsh".to_string(), Vec::new())
        } else {
            ("/bin/sh".to_string(), Vec::new())
        }
    }
}

fn emit_stream<R: Read + Send + 'static>(
    app: tauri::AppHandle,
    project: String,
    session_id: u64,
    mut reader: R,
) {
    let mut buf = [0u8; 4096];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                pending.extend_from_slice(&buf[..n]);
                let text = match std::str::from_utf8(&pending) {
                    Ok(s) => {
                        let out = s.to_string();
                        pending.clear();
                        out
                    }
                    Err(e) => {
                        let valid = e.valid_up_to();
                        if valid == 0 {
                            // 还没收全一个 UTF-8 字符：继续读
                            continue;
                        }
                        let out = String::from_utf8_lossy(&pending[..valid]).to_string();
                        pending.drain(..valid);
                        out
                    }
                };
                if !text.is_empty() {
                    emit(&app, &project, session_id, "output", text);
                }
            }
            Err(_) => break,
        }
    }
    if !pending.is_empty() {
        emit(
            &app,
            &project,
            session_id,
            "output",
            String::from_utf8_lossy(&pending).to_string(),
        );
    }
}

fn terminate(child: &mut Child) {
    let pid = child.id();
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .arg("-TERM")
            .arg("--")
            .arg(format!("-{}", pid))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        let _ = Command::new("/bin/kill")
            .arg("-KILL")
            .arg("--")
            .arg(format!("-{}", pid))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// 打开（或复用）项目的交互式终端。返回 shell 名称、工作目录、会话 id。
pub fn open(app: &tauri::AppHandle, project: &str, dir: &Path) -> Result<serde_json::Value, String> {
    if !dir.is_dir() {
        return Err(format!("项目目录不存在: {}", dir.display()));
    }
    let mut reg = registry()
        .lock()
        .map_err(|_| "终端登记表被占用，请重试".to_string())?;
    if let Some(s) = reg.get(project) {
        let alive = s
            .child
            .lock()
            .ok()
            .and_then(|mut c| c.try_wait().ok())
            .map(|o| o.is_none())
            .unwrap_or(false);
        if alive {
            let (shell, _) = shell_command();
            let name = Path::new(&shell)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or(shell);
            return Ok(serde_json::json!({
                "sessionId": s.id,
                "shell": name,
                "cwd": dir.to_string_lossy().to_string(),
                "reused": true,
            }));
        }
        reg.remove(project);
    }

    let (shell, args) = shell_command();
    let mut cmd = Command::new(&shell);
    cmd.args(&args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动终端失败（找不到 shell {}）: {}", shell, e))?;
    let stdout = child.stdout.take().ok_or("无法读取终端输出")?;
    let stderr = child.stderr.take().ok_or("无法读取终端错误输出")?;
    let stdin = child.stdin.take().ok_or("无法写入终端输入")?;
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let child = Arc::new(Mutex::new(child));
    let stdin = Arc::new(Mutex::new(stdin));

    let key = project.to_string();
    reg.insert(
        key.clone(),
        Session {
            id,
            child: child.clone(),
            stdin,
        },
    );
    drop(reg);

    let app_out = app.clone();
    let key_out = key.clone();
    std::thread::spawn(move || emit_stream(app_out, key_out, id, stdout));
    let app_err = app.clone();
    let key_err = key.clone();
    std::thread::spawn(move || emit_stream(app_err, key_err, id, stderr));

    // 轮询子进程是否退出：退出时从登记表移除并通知前端
    let app_wait = app.clone();
    let key_wait = key.clone();
    let child_wait = child.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(300));
        let status = child_wait
            .lock()
            .ok()
            .and_then(|mut c| c.try_wait().ok().flatten());
        if let Some(st) = status {
            if let Ok(mut reg) = registry().lock() {
                if reg.get(&key_wait).map(|s| s.id) == Some(id) {
                    reg.remove(&key_wait);
                }
            }
            let code = st
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "未知".to_string());
            emit(&app_wait, &key_wait, id, "exit", code);
            break;
        }
    });

    let shell_name = Path::new(&shell)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or(shell);
    Ok(serde_json::json!({
        "sessionId": id,
        "shell": shell_name,
        "cwd": dir.to_string_lossy().to_string(),
        "reused": false,
    }))
}

/// 把输入写入终端 stdin（前端负责附带换行符）。
pub fn input(project: &str, data: &str) -> Result<(), String> {
    let stdin = {
        let reg = registry()
            .lock()
            .map_err(|_| "终端登记表被占用，请重试".to_string())?;
        let session = reg
            .get(project)
            .ok_or_else(|| "终端还没打开，请先点击终端图标。".to_string())?;
        session.stdin.clone()
    };
    let mut w = stdin
        .lock()
        .map_err(|_| "终端输入通道被占用，请重试".to_string())?;
    w.write_all(data.as_bytes())
        .map_err(|e| format!("写入终端失败（终端可能已退出）: {}", e))?;
    w.flush()
        .map_err(|e| format!("写入终端失败（终端可能已退出）: {}", e))?;
    Ok(())
}

/// 结束指定项目的终端会话。
pub fn stop(project: &str) -> Result<(), String> {
    let session = registry()
        .lock()
        .map_err(|_| "终端登记表被占用，请重试".to_string())?
        .remove(project);
    if let Some(s) = session {
        if let Ok(mut child) = s.child.lock() {
            terminate(&mut child);
        }
    }
    Ok(())
}

/// 退出应用时收掉全部终端。
pub fn stop_all() {
    let all: Vec<Session> = registry()
        .lock()
        .map(|mut reg| reg.drain().map(|(_, s)| s).collect())
        .unwrap_or_default();
    for s in all {
        if let Ok(mut child) = s.child.lock() {
            terminate(&mut child);
        }
    }
}

fn read_scripts(pkg_path: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(pkg_path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let scripts = v.get("scripts")?.as_object()?;
    let pick = |name: &str| -> Option<String> {
        scripts
            .get(name)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
    };
    if let Some(dev) = pick("dev") {
        return Some(("dev".to_string(), dev));
    }
    if let Some(start) = pick("start") {
        return Some(("start".to_string(), start));
    }
    None
}

/// 检测项目可启动的前端/Node 工程，给出依赖安装与启动命令。
pub fn run_plan(project: &Path, key: &str) -> Result<RunPlan, String> {
    let root = std::fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    let candidates: [&str; 6] = ["frontend", "web", "client", "", "backend", "."];
    let mut chosen: Option<(String, PathBuf, String)> = None;
    for c in candidates {
        let dir = if c.is_empty() || c == "." {
            root.clone()
        } else {
            root.join(c)
        };
        let pkg = dir.join("package.json");
        if !pkg.is_file() {
            continue;
        }
        if let Some((script, _)) = read_scripts(&pkg) {
            chosen = Some((if c == "." { String::new() } else { c.to_string() }, dir, script));
            break;
        }
    }
    let Some((dir_rel, dir, script)) = chosen else {
        return Err("没有找到可启动的项目：需要 frontend/（或根目录 / backend/）下存在带 dev / start 脚本的 package.json。".to_string());
    };

    let manager = if dir.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if dir.join("yarn.lock").is_file() {
        "yarn"
    } else if dir.join("bun.lockb").is_file() || dir.join("bun.lock").is_file() {
        "bun"
    } else {
        "npm"
    };
    let install_command = format!("{} install", manager);
    let start_command = format!("{} run {}", manager, script);
    let need_install = !dir.join("node_modules").is_dir();

    let mut parts: Vec<String> = Vec::new();
    if !dir_rel.is_empty() {
        #[cfg(windows)]
        parts.push(format!("cd /d \"{}\"", dir_rel));
        #[cfg(not(windows))]
        parts.push(format!("cd \"{}\"", dir_rel));
    }
    if need_install {
        parts.push(install_command.clone());
    }
    parts.push(start_command.clone());
    let command = parts.join(" && ");

    let dir_label = if dir_rel.is_empty() { "项目根目录" } else { dir_rel.as_str() };
    let mut note = if need_install {
        format!("未检测到 {} 依赖，先自动安装依赖再启动。", dir_label)
    } else {
        format!("已检测到 {} 依赖，直接启动。", dir_label)
    };
    if root.join("backend").is_dir() && dir_rel != "backend" {
        note.push_str(" 检测到 backend/ 后端工程，本按钮先启动前端开发服务。");
    }
    let _ = key;

    Ok(RunPlan {
        dir: if dir_rel.is_empty() { ".".to_string() } else { dir_rel },
        manager: manager.to_string(),
        script,
        need_install,
        install_command,
        start_command,
        command,
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let p = std::env::temp_dir().join(format!("forge-term-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn run_plan_detects_missing_deps_install_and_start() {
        let d = tmp();
        let fe = d.join("frontend");
        std::fs::create_dir_all(&fe).unwrap();
        std::fs::write(
            fe.join("package.json"),
            r#"{"name":"fe","scripts":{"dev":"vite","start":"vite preview"}}"#,
        )
        .unwrap();
        let plan = run_plan(&d, &d.to_string_lossy()).unwrap();
        assert_eq!(plan.dir, "frontend");
        assert_eq!(plan.manager, "npm");
        assert_eq!(plan.script, "dev");
        assert!(plan.need_install);
        assert!(plan.command.contains("npm install"));
        assert!(plan.command.contains("npm run dev"));
        assert!(plan.command.contains("cd \"frontend\"") || plan.command.contains("cd /d \"frontend\""));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn run_plan_skips_install_when_node_modules_exists_and_reads_pnpm() {
        let d = tmp();
        let fe = d.join("frontend");
        std::fs::create_dir_all(fe.join("node_modules")).unwrap();
        std::fs::write(fe.join("pnpm-lock.yaml"), "").unwrap();
        std::fs::write(
            fe.join("package.json"),
            r#"{"name":"fe","scripts":{"start":"node index.js"}}"#,
        )
        .unwrap();
        let plan = run_plan(&d, "x").unwrap();
        assert_eq!(plan.manager, "pnpm");
        assert_eq!(plan.script, "start");
        assert!(!plan.need_install);
        assert!(!plan.command.contains("pnpm install"));
        assert!(plan.command.contains("pnpm run start"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn run_plan_reports_missing_package_json() {
        let d = tmp();
        let err = run_plan(&d, "x").unwrap_err();
        assert!(err.contains("没有找到可启动的项目"), "{}", err);
        std::fs::remove_dir_all(d).unwrap();
    }
}
