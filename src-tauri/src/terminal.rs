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

fn package_manager(dir: &Path) -> &'static str {
    if dir.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if dir.join("yarn.lock").is_file() {
        "yarn"
    } else if dir.join("bun.lockb").is_file() || dir.join("bun.lock").is_file() {
        "bun"
    } else {
        "npm"
    }
}

/// 安装命令带上「非 TTY 也持续输出」的参数。
/// 内置终端是管道而非 PTY，npm / pnpm 默认检测到非 TTY 后不打印进度，
/// 用户会以为卡住；显式打开逐条日志后安装过程能实时看到。
fn install_command_for(manager: &str) -> String {
    match manager {
        "npm" => format!("{} install --loglevel=http --no-audit --no-fund", manager),
        "pnpm" => format!("{} install --reporter=append-only", manager),
        _ => format!("{} install", manager),
    }
}

fn command_available(name: &str) -> bool {
    let exe = if cfg!(windows) {
        format!("{}.exe", name)
    } else {
        name.to_string()
    };
    let mut dirs: Vec<PathBuf> = std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )
    .collect();
    dirs.extend(crate::path_ext::candidate_dirs());
    dirs.iter().any(|d| d.join(&exe).is_file())
}

/// 检测 backend/ 工程需要补装的依赖步骤（在 backend 目录内执行）。
/// 只返回确实缺少依赖的工程，已装好的不重复安装。
fn backend_install_steps(root: &Path) -> Vec<String> {
    let bd = root.join("backend");
    if !bd.is_dir() {
        return Vec::new();
    }
    let pkg = bd.join("package.json");
    if pkg.is_file() {
        if bd.join("node_modules").is_dir() {
            return Vec::new();
        }
        return vec![format!("{} install", package_manager(&bd))];
    }
    if bd.join("requirements.txt").is_file() {
        if bd.join(".venv").is_dir() {
            return Vec::new();
        }
        #[cfg(windows)]
        let step = "python -m venv .venv && .venv\\Scripts\\python -m pip install -r requirements.txt".to_string();
        #[cfg(not(windows))]
        let step = "python3 -m venv .venv && .venv/bin/python -m pip install -r requirements.txt".to_string();
        return vec![step];
    }
    if bd.join("pom.xml").is_file() && !bd.join("target").is_dir() && command_available("mvn") {
        return vec!["mvn -q -DskipTests dependency:go-offline".to_string()];
    }
    Vec::new()
}

fn cd_command(rel: &str) -> String {
    #[cfg(windows)]
    {
        format!("cd /d \"{}\"", rel)
    }
    #[cfg(not(windows))]
    {
        format!("cd \"{}\"", rel)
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

/// 在 PATH / 常见目录 / macOS .app 包里找 Godot 4 可执行文件。
fn godot_binary() -> Option<PathBuf> {
    if let Ok(p) = which::which("godot") {
        return Some(p);
    }
    if let Some(p) = crate::path_ext::candidate_paths("godot").into_iter().next() {
        return Some(p);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut extra: Vec<PathBuf> = vec![
        PathBuf::from("/Applications/Godot.app/Contents/MacOS/Godot"),
        PathBuf::from("/Applications/Godot_mono.app/Contents/MacOS/Godot"),
    ];
    if let Some(h) = home {
        extra.push(h.join("Applications/Godot.app/Contents/MacOS/Godot"));
    }
    extra.into_iter().find(|p| p.is_file())
}

/// Godot 工程没有 package.json：直接给出 `godot --path frontend` 启动计划。
fn godot_run_plan(root: &Path) -> Result<Option<RunPlan>, String> {
    let rel = if root.join("frontend/project.godot").is_file() {
        "frontend"
    } else if root.join("project.godot").is_file() {
        "."
    } else {
        return Ok(None);
    };
    let bin = godot_binary().ok_or_else(|| {
        "未找到 Godot 4。请先安装 Godot 4 并确保 `godot` 命令在 PATH 中，或把 Godot.app 安装到 /Applications。"
            .to_string()
    })?;
    let start = if rel == "." {
        format!("\"{}\" --path .", bin.display())
    } else {
        format!("\"{}\" --path {}", bin.display(), rel)
    };
    Ok(Some(RunPlan {
        dir: rel.to_string(),
        manager: "godot".to_string(),
        script: String::new(),
        need_install: false,
        install_command: String::new(),
        start_command: start.clone(),
        command: start,
        note: format!(
            "检测到 Godot 4 小游戏工程（{}），直接用本机 Godot 启动；修改代码后重新运行即可。",
            bin.display()
        ),
    }))
}

fn layaair_binary() -> Option<PathBuf> {
    if let Ok(p) = which::which("layaair") {
        return Some(p);
    }
    if let Some(p) = crate::path_ext::candidate_paths("layaair").into_iter().next() {
        return Some(p);
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let p = PathBuf::from(home).join(".layaair").join(if cfg!(windows) { "layaair.cmd" } else { "layaair" });
    p.is_file().then_some(p)
}

/// LayaAir 工程：给出 `layaair run -p .` 启动计划（依赖缺失时先 npm install）。
fn laya_run_plan(root: &Path) -> Result<Option<RunPlan>, String> {
    let rel = if root.join("frontend/project.laya").is_file() {
        "frontend"
    } else if root.join("project.laya").is_file() {
        "."
    } else {
        return Ok(None);
    };
    let bin = layaair_binary().ok_or_else(|| {
        "未找到 LayaAir CLI。请先按官方指引安装：curl -fsSL https://raw.githubusercontent.com/layabox/layaair-cli/master/install.sh | bash && ~/.layaair/layaair install"
            .to_string()
    })?;
    let dir = root.join(rel);
    let manager = package_manager(&dir);
    let need_install = dir.join("package.json").is_file() && !dir.join("node_modules").is_dir();
    let install_command = install_command_for(manager);
    let start_command = format!("\"{}\" run -p .", bin.display());
    let mut parts = Vec::new();
    if rel != "." {
        parts.push(cd_command(rel));
    }
    if need_install {
        parts.push(install_command.clone());
    }
    parts.push(start_command.clone());
    Ok(Some(RunPlan {
        dir: rel.to_string(),
        manager: "layaair".to_string(),
        script: "run".to_string(),
        need_install,
        install_command,
        start_command,
        command: parts.join(" && "),
        note: "检测到 LayaAir 3 小游戏工程，使用 LayaAir CLI 启动预览；修改代码后重新运行即可。".to_string(),
    }))
}

/// 找 Talos Engine CLI（`argus`）：PATH、常见目录，或 Talos Hub 默认安装目录
/// `%LOCALAPPDATA%\Argus\engines\<版本>\bin\argus.exe`（选版本号最大的一个）。
fn talos_binary() -> Option<PathBuf> {
    if let Ok(p) = which::which("argus") {
        return Some(p);
    }
    if let Some(p) = crate::path_ext::candidate_paths("argus").into_iter().next() {
        return Some(p);
    }
    let exe = if cfg!(windows) { "argus.exe" } else { "argus" };
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Argus").join("engines"));
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        roots.push(PathBuf::from(home).join("AppData").join("Local").join("Argus").join("engines"));
    }
    let mut found: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path().join("bin").join(exe);
            if p.is_file() {
                found.push(p);
            }
        }
    }
    found.sort();
    found.pop()
}

/// Talos Engine 工程：给出 `argus run frontend` 启动计划。
fn talos_run_plan(root: &Path) -> Result<Option<RunPlan>, String> {
    let rel = if root.join("frontend/argus.project.json").is_file() {
        "frontend"
    } else if root.join("argus.project.json").is_file() {
        "."
    } else {
        return Ok(None);
    };
    let bin = talos_binary().ok_or_else(|| {
        "未找到 Talos Engine CLI（argus）。Talos Engine 目前仅支持 Windows 10/11（x64）：请先在 Talos Hub 里安装引擎（默认位于 %LOCALAPPDATA%\\Argus\\engines\\<版本>\\bin\\argus.exe），或把 `argus` 加入 PATH。"
            .to_string()
    })?;
    let start = if rel == "." {
        format!("\"{}\" run .", bin.display())
    } else {
        format!("\"{}\" run {}", bin.display(), rel)
    };
    Ok(Some(RunPlan {
        dir: rel.to_string(),
        manager: "talos".to_string(),
        script: "run".to_string(),
        need_install: false,
        install_command: String::new(),
        start_command: start.clone(),
        command: start,
        note: format!(
            "检测到 Talos Engine 小游戏工程（{}），用本机 Talos CLI 启动（仅 Windows 10/11）；修改场景或 behaviours 后重新运行即可。",
            bin.display()
        ),
    }))
}

/// 检测项目可启动的前端/Node 工程，给出依赖安装与启动命令。
pub fn run_plan(project: &Path, key: &str) -> Result<RunPlan, String> {
    let root = std::fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    if let Some(plan) = godot_run_plan(&root)? {
        return Ok(plan);
    }
    if let Some(plan) = laya_run_plan(&root)? {
        return Ok(plan);
    }
    if let Some(plan) = talos_run_plan(&root)? {
        return Ok(plan);
    }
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

    let manager = package_manager(&dir);
    let install_command = install_command_for(manager);
    let start_command = format!("{} run {}", manager, script);
    let need_install = !dir.join("node_modules").is_dir();

    // 有独立后端工程时，先把后端依赖也装上（前端启动命令放在最后，避免互相阻塞）。
    let backend_exists = root.join("backend").is_dir() && dir_rel != "backend";
    let backend_steps = if backend_exists {
        backend_install_steps(&root)
    } else {
        Vec::new()
    };

    let mut parts: Vec<String> = Vec::new();
    if !backend_steps.is_empty() {
        parts.push(cd_command("backend"));
        parts.extend(backend_steps.iter().cloned());
        parts.push(cd_command(".."));
    }
    if !dir_rel.is_empty() {
        parts.push(cd_command(&dir_rel));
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
    if backend_exists {
        if backend_steps.is_empty() {
            note.push_str(" 检测到 backend/ 后端工程，后端依赖已就绪；本按钮先启动前端开发服务。");
        } else {
            note.push_str(" 检测到 backend/ 后端工程，会先安装后端依赖；本按钮先启动前端开发服务。");
        }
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
        assert!(plan.command.contains("npm install"), "{}", plan.command);
        assert!(plan.command.contains("--loglevel=http"), "安装过程要实时输出日志: {}", plan.command);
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
        // 依赖缺失时 pnpm 也要走非 TTY 可实时输出的 reporter
        std::fs::remove_dir_all(fe.join("node_modules")).unwrap();
        let missing = run_plan(&d, "x").unwrap();
        assert!(missing.command.contains("pnpm install --reporter=append-only"), "{}", missing.command);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn run_plan_installs_backend_deps_before_starting_frontend() {
        let d = tmp();
        let fe = d.join("frontend");
        let be = d.join("backend");
        std::fs::create_dir_all(&fe).unwrap();
        std::fs::create_dir_all(&be).unwrap();
        std::fs::write(fe.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        std::fs::write(be.join("package.json"), r#"{"scripts":{"dev":"node src/index.js"}}"#).unwrap();
        let plan = run_plan(&d, "x").unwrap();
        assert!(plan.command.contains("backend"), "{}", plan.command);
        assert!(plan.command.contains("cd \"..\""), "装完后端依赖要回到项目根目录: {}", plan.command);
        assert!(plan.command.contains("npm run dev"), "{}", plan.command);
        let be_at = plan.command.find("backend").unwrap();
        let fe_at = plan.command.rfind("frontend").unwrap();
        assert!(be_at < fe_at, "后端依赖应在前端启动前安装: {}", plan.command);
        assert!(plan.note.contains("会先安装后端依赖"), "{}", plan.note);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn run_plan_skips_backend_install_when_deps_exist() {
        let d = tmp();
        let fe = d.join("frontend");
        let be = d.join("backend");
        std::fs::create_dir_all(&fe).unwrap();
        std::fs::create_dir_all(be.join("node_modules")).unwrap();
        std::fs::write(fe.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        std::fs::write(be.join("package.json"), r#"{"scripts":{"dev":"node src/index.js"}}"#).unwrap();
        let plan = run_plan(&d, "x").unwrap();
        assert!(!plan.command.contains("backend"), "已装好的后端不应重复安装: {}", plan.command);
        assert!(plan.note.contains("后端依赖已就绪"), "{}", plan.note);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn run_plan_python_backend_uses_local_venv() {
        let d = tmp();
        let fe = d.join("frontend");
        let be = d.join("backend");
        std::fs::create_dir_all(&fe).unwrap();
        std::fs::create_dir_all(&be).unwrap();
        std::fs::write(fe.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        std::fs::write(be.join("requirements.txt"), "fastapi==0.115.0
").unwrap();
        let plan = run_plan(&d, "x").unwrap();
        assert!(plan.command.contains("venv"), "{}", plan.command);
        assert!(plan.command.contains("pip install -r requirements.txt"), "{}", plan.command);
        // 已有 .venv 就不再创建 / 安装
        std::fs::create_dir_all(be.join(".venv")).unwrap();
        let again = run_plan(&d, "x").unwrap();
        assert!(!again.command.contains("venv"), "{}", again.command);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn run_plan_recognizes_godot_project_or_explains_missing_engine() {
        let d = tmp();
        let fe = d.join("frontend");
        std::fs::create_dir_all(&fe).unwrap();
        std::fs::write(fe.join("project.godot"), "config_version=5\n").unwrap();
        match run_plan(&d, "g") {
            Ok(plan) => {
                assert_eq!(plan.manager, "godot", "{:?}", plan);
                assert!(plan.command.contains("--path"));
                assert!(!plan.need_install);
            }
            Err(e) => {
                assert!(e.contains("Godot"), "缺引擎时要给可操作提示: {}", e);
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn run_plan_recognizes_talos_project_or_explains_missing_engine() {
        let d = tmp();
        let fe = d.join("frontend");
        std::fs::create_dir_all(&fe).unwrap();
        std::fs::write(fe.join("argus.project.json"), "{\"schemaVersion\":1}").unwrap();
        match run_plan(&d, "g") {
            Ok(plan) => {
                assert_eq!(plan.manager, "talos", "{:?}", plan);
                assert!(plan.command.contains(" run "));
                assert!(!plan.need_install);
            }
            Err(e) => {
                assert!(e.contains("Talos Engine"), "缺引擎时要给可操作提示: {}", e);
            }
        }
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
