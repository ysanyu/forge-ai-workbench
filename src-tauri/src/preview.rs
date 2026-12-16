//! 项目前端预览：在本机启动 dev server（当前骨架都是 Vite），把地址交给应用内 iframe。
//!
//! 设计约束：
//! - 只监听 `127.0.0.1`，不对外网暴露；
//! - 进程按项目登记，关闭预览 / 退出应用时结束，不在后台留 dev server；
//! - GUI 启动的 PATH 已由 `path_ext` 补全，npm 通常能直接找到；
//! - 失败时把 dev server 的 stderr 尾巴带回去，界面才能给出「为什么起不来」。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

struct Preview {
    dir: PathBuf,
    url: String,
    port: u16,
    child: Child,
}

static PREVIEWS: OnceLock<Mutex<HashMap<String, Preview>>> = OnceLock::new();
const START_TIMEOUT: Duration = Duration::from_secs(40);
const PORT_RANGE: std::ops::RangeInclusive<u16> = 5173..=5199;

fn registry() -> &'static Mutex<HashMap<String, Preview>> {
    PREVIEWS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 找到前端目录：优先 `frontend/`，其次常见别名，最后项目根。
fn frontend_dir(project: &Path) -> Result<PathBuf, String> {
    for name in ["frontend", "web", "client"] {
        let d = project.join(name);
        if d.join("package.json").is_file() {
            return Ok(d);
        }
    }
    if project.join("package.json").is_file() {
        return Ok(project.to_path_buf());
    }
    Err("项目里没有可启动的 Web 前端工程（找不到 frontend/package.json）。\
         uni-app 项目请用 HBuilderX 运行，微信小程序请用微信开发者工具打开 miniprogram/；\
         Godot / LayaAir / Talos Engine 小游戏请改用代码页「一键启动」。"
        .to_string())
}

fn pick_port() -> u16 {
    for p in PORT_RANGE {
        if std::net::TcpListener::bind(("127.0.0.1", p)).is_ok() {
            return p;
        }
    }
    *PORT_RANGE.start()
}

fn dev_script(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("package.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("scripts")?.get("dev")?.as_str().map(|s| s.to_string()))
        .unwrap_or_default()
}

fn pump<R: Read + Send + 'static>(r: R, tx: mpsc::Sender<String>) {
    let reader = BufReader::new(r);
    for line in reader.lines().map_while(Result::ok) {
        if tx.send(line).is_err() {
            // 调用方已经拿到地址，但这里还要继续把管道读空，否则 dev server 会写满阻塞
            continue;
        }
    }
}

fn find_url(line: &str) -> Option<String> {
    for prefix in ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"] {
        let Some(i) = line.find(prefix) else { continue };
        let rest = &line[i..];
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '\u{1b}' || c == '"' || c == '\'' || c == '<')
            .unwrap_or(rest.len());
        let u = rest[..end].trim_end_matches(['.', ',']).to_string();
        if u.len() > prefix.len() {
            return Some(u);
        }
    }
    None
}

fn tail(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut start = s.len() - max;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &s[start..])
}

/// 从 dev server 打印的地址里取端口（非 Vite 脚手架可能用 3000 等默认端口）。
fn port_from_url(url: &str) -> Option<u16> {
    url.trim_end_matches('/')
        .rsplit(':')
        .next()
        .and_then(|p| p.parse::<u16>().ok())
}

/// 结束 dev server。Unix 下先按进程组发 TERM（npm 会再起 vite / esbuild），
/// 2 秒内没退就强杀，避免留下后台进程。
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

/// 启动（或复用）项目的前端 dev server，返回 `(url, port, dir)`。
pub fn start(project: &Path) -> Result<(String, u16, PathBuf), String> {
    let dir = frontend_dir(project)?;
    if !dir.join("node_modules").is_dir() {
        return Err(format!(
            "前端依赖还没安装。先在 {} 目录执行 npm install，再点「查看页面」。",
            dir.display()
        ));
    }

    let key = project.to_string_lossy().to_string();
    {
        let mut reg = registry()
            .lock()
            .map_err(|_| "预览进程登记表被占用，请重试".to_string())?;
        if let Some(p) = reg.get_mut(&key) {
            if p.child.try_wait().ok().flatten().is_none() {
                return Ok((p.url.clone(), p.port, p.dir.clone()));
            }
            reg.remove(&key);
        }
    }

    let port = pick_port();
    let script = dev_script(&dir);
    #[cfg(windows)]
    let mut cmd = {
        // Windows 上 npm 是 npm.cmd，CreateProcess 不能直接执行批处理，走 cmd /C
        let mut c = Command::new("cmd");
        c.arg("/C").arg("npm");
        c
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new("npm");
    cmd.arg("run").arg("dev");
    // 骨架统一是 Vite；其它脚手架不硬塞参数，等它自己打印地址
    if script.contains("vite") {
        cmd.arg("--")
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("--strictPort");
    }
    cmd.current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // 单独进程组，关闭时能连 vite / esbuild 一起收掉
        cmd.process_group(0);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动前端开发服务失败（npm 是否在 PATH 里？）: {}", e))?;
    let stdout = child.stdout.take().ok_or("无法读取前端服务输出")?;
    let stderr = child.stderr.take().ok_or("无法读取前端服务错误输出")?;
    let (tx, rx) = mpsc::channel::<String>();
    let tx2 = tx.clone();
    std::thread::spawn(move || pump(stdout, tx));
    std::thread::spawn(move || pump(stderr, tx2));

    let deadline = Instant::now() + START_TIMEOUT;
    let mut output = String::new();
    let mut url: Option<String> = None;
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(line) => {
                if !line.trim().is_empty() {
                    output.push_str(&line);
                    output.push('\n');
                }
                if let Some(u) = find_url(&line) {
                    url = Some(u);
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait().ok().flatten() {
                    // 进程已经退出，把剩下的输出收一下再报错
                    std::thread::sleep(Duration::from_millis(200));
                    while let Ok(line) = rx.try_recv() {
                        output.push_str(&line);
                        output.push('\n');
                    }
                    return Err(format!(
                        "前端开发服务启动后立即退出（退出码 {}）。\n{}",
                        status.code().map(|c| c.to_string()).unwrap_or_else(|| "未知".into()),
                        tail(&output, 1600)
                    ));
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    let Some(url) = url else {
        terminate(&mut child);
        return Err(format!(
            "等了 {} 秒还没看到前端服务地址。\n{}",
            START_TIMEOUT.as_secs(),
            if output.trim().is_empty() {
                "（开发服务没有输出任何内容）".to_string()
            } else {
                tail(&output, 1600)
            }
        ));
    };
    let port = port_from_url(&url).unwrap_or(port);

    let mut reg = registry()
        .lock()
        .map_err(|_| "预览进程登记表被占用，请重试".to_string())?;
    reg.insert(
        key,
        Preview {
            dir: dir.clone(),
            url: url.clone(),
            port,
            child,
        },
    );
    Ok((url, port, dir))
}

/// 停止某个项目的 dev server（没有在跑就什么都不做）。
pub fn stop(project: &Path) {
    let key = project.to_string_lossy().to_string();
    let preview = registry()
        .lock()
        .ok()
        .and_then(|mut reg| reg.remove(&key));
    if let Some(mut p) = preview {
        terminate(&mut p.child);
    }
}

/// 退出应用时统一收掉所有 dev server。
pub fn stop_all() {
    let all: Vec<Preview> = registry()
        .lock()
        .map(|mut reg| reg.drain().map(|(_, v)| v).collect())
        .unwrap_or_default();
    for mut p in all {
        terminate(&mut p.child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_vite_url_in_common_output() {
        assert_eq!(
            find_url("  ➜  Local:   http://localhost:5173/"),
            Some("http://localhost:5173/".to_string())
        );
        assert_eq!(
            find_url("  ➜  Network: http://10.0.0.2:5173/"),
            None // 非本机地址不认
        );
        assert_eq!(
            find_url("ready at http://127.0.0.1:5201"),
            Some("http://127.0.0.1:5201".to_string())
        );
    }

    #[test]
    fn tail_keeps_char_boundaries() {
        let s = "中文输出".repeat(100);
        let t = tail(&s, 10);
        assert!(t.starts_with('…'));
        assert!(t.chars().count() <= 11);
    }

    #[test]
    fn parses_port_from_url() {
        assert_eq!(port_from_url("http://127.0.0.1:5173/"), Some(5173));
        assert_eq!(port_from_url("http://localhost:3000"), Some(3000));
        assert_eq!(port_from_url("http://[::1]:8080/"), Some(8080));
        assert_eq!(port_from_url("nope"), None);
    }
}
