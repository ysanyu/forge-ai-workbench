//! 工具库 · Sculta 3D 工坊：Sculta 建模 → BoneDry 绑骨 / 动画 → Jolteon 灯光渲染。
//!
//! 三个引擎都是 wrong-nebula 的纯 Rust 无头工具，互相通过 `.glb` 衔接：
//! - Sculta：Claude 写 Sculta-Pipe 声明式建模脚本 → `eval --strict --scene` 导出 model.glb、
//!   4 视图 studio 预览 preview.png 与 SVG 工程蓝图 blueprint.svg；
//! - BoneDry（可选）：Claude 写 BoneDry-Pipe 绑骨 / 动画脚本，`--in model.glb` 输出
//!   animated.glb 与 8 帧动画分镜 motion.png；Claude 脚本不通过时用通用转台动画兜底；
//! - Jolteon（可选）：`jolteon render` 用零 GPU PBR 引擎做灯光渲染输出 render.png。
//!
//! 环境检测与一键安装同工具库其它工具：Sculta / BoneDry 直接下载 GitHub Release 预编译包，
//! Jolteon 目前没有 Release，会按固定 commit 拉源码并用 cargo 构建（缺 cargo 时自动装 rustup
//! minimal）。所有产物写到 `~/Downloads/ForgeSculta/<时间>-<slug>/`，绝不覆盖已有目录。

use chrono::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::ipc::Channel;

const OUTPUT_FOLDER: &str = "ForgeSculta";
const MAX_PROMPT_CHARS: usize = 2000;
const MAX_ATTEMPTS: usize = 3;
const SCULTA_RELEASE: &str = "v0.4.7";
const BONEDRY_RELEASE: &str = "v0.2.0";
/// Jolteon 目前没有 GitHub Release，固定到验证过的 main commit 从源码构建。
const JOLTEON_REV: &str = "211fdc43be42782a6597f5432a77b14f6e5b5b29";

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScultaWork {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub dir: String,
    /// 卡片 / 默认预览图：优先 render.png，其次 motion.png，最后 preview.png
    #[serde(default)]
    pub preview_path: String,
    #[serde(default)]
    pub model_preview_path: String,
    #[serde(default)]
    pub blueprint_path: String,
    /// 白模 vs 渲染对比风格：白模预览图（clay.png）与去材质脚本
    #[serde(default)]
    pub clay_preview_path: String,
    #[serde(default)]
    pub clay_script_path: String,
    #[serde(default)]
    pub style: String,
    /// 白模 → 渲染对比视频（8 秒 9:16，mp4）
    #[serde(default)]
    pub compare_video_path: String,
    #[serde(default)]
    pub model_path: String,
    #[serde(default)]
    pub sculta_script_path: String,
    #[serde(default)]
    pub animate: bool,
    #[serde(default)]
    pub animated_model_path: String,
    #[serde(default)]
    pub motion_preview_path: String,
    #[serde(default)]
    pub bonedry_script_path: String,
    #[serde(default)]
    pub render: bool,
    #[serde(default)]
    pub render_path: String,
    #[serde(default)]
    pub render_mode: String,
    #[serde(default)]
    pub resolution: u32,
    #[serde(default)]
    pub parts: Vec<String>,
    #[serde(default)]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub warnings: Vec<String>,
}

fn emit(channel: &Channel<crate::claude_runner::StreamEvent>, msg: impl Into<String>) {
    use crate::claude_runner::StreamEvent;
    let _ = channel.send(StreamEvent::Notice { message: msg.into() });
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn default_output_dir() -> String {
    match home_dir() {
        Some(h) => h.join("Downloads").join(OUTPUT_FOLDER).to_string_lossy().to_string(),
        None => std::env::temp_dir().join(OUTPUT_FOLDER).to_string_lossy().to_string(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn tail_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        s.to_string()
    } else {
        s.chars().skip(count - max).collect()
    }
}

fn exe_name(name: &str) -> String {
    if cfg!(windows) && !name.ends_with(".exe") {
        format!("{}.exe", name)
    } else {
        name.to_string()
    }
}

fn find_bin(name: &str) -> Option<PathBuf> {
    if let Ok(p) = which::which(name) {
        return Some(p);
    }
    crate::path_ext::candidate_paths(name).into_iter().next()
}

fn local_bin_dir() -> Result<PathBuf, String> {
    let home = home_dir().ok_or_else(|| "无法确定用户主目录".to_string())?;
    let dir = home.join(".local").join("bin");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("创建安装目录 {} 失败：{}", dir.display(), e))?;
    Ok(dir)
}

fn version_of(bin: &Path) -> String {
    let mut cmd = Command::new(bin);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match crate::video_tool::run_cmd_with_timeout(&mut cmd, Duration::from_secs(6), "读取引擎版本") {
        Ok(out) => {
            let text = if out.stdout.is_empty() {
                String::from_utf8_lossy(&out.stderr).to_string()
            } else {
                String::from_utf8_lossy(&out.stdout).to_string()
            };
            let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
            if line.is_empty()
                || line.starts_with("ERR")
                || line.to_lowercase().contains("unknown command")
                || line.to_lowercase().contains("error")
            {
                String::new()
            } else {
                truncate_chars(line, 60)
            }
        }
        Err(_) => String::new(),
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

fn engine_info(name: &str) -> Value {
    match find_bin(name) {
        Some(bin) => {
            let raw = version_of(&bin);
            let version = match raw.split_once(' ') {
                Some((first, rest)) if first.eq_ignore_ascii_case(name) => rest.trim().to_string(),
                _ => raw,
            };
            serde_json::json!({
                "available": true,
                "path": bin.to_string_lossy().to_string(),
                "version": version,
            })
        }
        None => serde_json::json!({
            "available": false,
            "path": "",
            "version": "",
        }),
    }
}

fn rust_info() -> Value {
    match find_bin("cargo") {
        Some(bin) => {
            let raw = version_of(&bin);
            let version = raw
                .split_once(' ')
                .map(|(_, rest)| rest.trim().to_string())
                .unwrap_or(raw);
            serde_json::json!({
                "cargo": true,
                "path": bin.to_string_lossy().to_string(),
                "version": version,
            })
        }
        None => serde_json::json!({ "cargo": false, "path": "", "version": "" }),
    }
}

/// 检测 Claude / Sculta / BoneDry / Jolteon / Rust 工具链 / 输出目录。
pub fn state(app: &tauri::AppHandle) -> Value {
    let cfg = crate::config::load(app);
    let claude_ok = crate::claude_runner::find_claude(cfg.claude_bin.as_deref()).is_ok();
    serde_json::json!({
        "claude": { "available": claude_ok },
        "engines": {
            "sculta": engine_info("sculta"),
            "bonedry": engine_info("bonedry"),
            "jolteon": engine_info("jolteon"),
        },
        "rust": rust_info(),
        "outputDir": default_output_dir(),
    })
}

// ---------- 下载 / 解压 / 安装 ----------

fn download_urls(primary: &str) -> Vec<String> {
    let mut urls = vec![primary.to_string()];
    if primary.starts_with("https://github.com/") {
        urls.push(format!("https://ghfast.top/{}", primary));
        urls.push(format!("https://gh-proxy.com/{}", primary));
    }
    urls
}

fn download_file(
    urls: &[String],
    dest: &Path,
    label: &str,
    timeout_secs: u64,
    emit: &dyn Fn(String),
) -> Result<(), String> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Forge-EngineInstaller/1.0")
        .build()
        .map_err(|e| format!("创建下载客户端失败：{}", e))?;
    let mut last_err = String::new();
    for url in urls {
        emit(format!("[{}] 下载 {} …", label, url));
        let mut resp = match client.get(url).send() {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last_err = format!("HTTP {}", r.status());
                emit(format!("[{}] 下载失败（{}），尝试下一个线路…", label, last_err));
                continue;
            }
            Err(e) => {
                last_err = format!("{}", e);
                emit(format!("[{}] 下载失败（{}），尝试下一个线路…", label, last_err));
                continue;
            }
        };
        let total = resp.content_length().unwrap_or(0);
        let mut file = match std::fs::File::create(dest) {
            Ok(f) => f,
            Err(e) => return Err(format!("创建下载文件失败：{}", e)),
        };
        let mut copied: u64 = 0;
        let mut last_report: u64 = 0;
        let mut buf = [0u8; 64 * 1024];
        let mut io_err: Option<String> = None;
        loop {
            match resp.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if let Err(e) = file.write_all(&buf[..n]) {
                        io_err = Some(format!("写入下载文件失败：{}", e));
                        break;
                    }
                    copied += n as u64;
                    if copied - last_report >= 1024 * 1024 {
                        last_report = copied;
                        let pct = if total > 0 { format!(" · {}%", copied * 100 / total) } else { String::new() };
                        emit(format!(
                            "[{}] 已下载 {:.1} MB{}",
                            label,
                            copied as f64 / 1048576.0,
                            pct
                        ));
                    }
                }
                Err(e) => {
                    io_err = Some(format!("下载中断：{}", e));
                    break;
                }
            }
        }
        drop(file);
        if io_err.is_none() && copied > 0 && (total == 0 || copied == total) {
            emit(format!(
                "[{}] 下载完成（{:.2} MB）",
                label,
                copied as f64 / 1048576.0
            ));
            return Ok(());
        }
        let _ = std::fs::remove_file(dest);
        last_err = io_err.unwrap_or_else(|| format!("下载不完整（{}/{} 字节）", copied, total));
        emit(format!("[{}] 下载失败（{}），尝试下一个线路…", label, last_err));
    }
    Err(format!("{} 下载失败：{}", label, last_err))
}

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("创建解压目录失败：{}", e))?;
    let out = Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(dest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    if let Ok(o) = &out {
        if o.status.success() {
            return Ok(());
        }
    }
    if cfg!(windows) {
        let is_zip = archive
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("zip"))
            .unwrap_or(false);
        if is_zip {
            let script = format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                ps_escape(&archive.to_string_lossy()),
                ps_escape(&dest.to_string_lossy())
            );
            let out2 = Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output();
            if let Ok(o2) = &out2 {
                if o2.status.success() {
                    return Ok(());
                }
            }
        }
    }
    let detail = out
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stderr).to_string())
        .unwrap_or_default();
    Err(format!(
        "解压 {} 失败：{}",
        archive.display(),
        if detail.trim().is_empty() {
            "请确认系统带有 tar 命令".to_string()
        } else {
            tail_chars(detail.trim(), 300)
        }
    ))
}

fn find_in_tree(dir: &Path, want: &str, depth: usize) -> Option<PathBuf> {
    let mut subdirs = Vec::new();
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name == want || (cfg!(windows) && name.eq_ignore_ascii_case(want)) {
                    return Some(p);
                }
            }
        } else if p.is_dir() && depth > 0 {
            subdirs.push(p);
        }
    }
    for d in subdirs {
        if let Some(f) = find_in_tree(&d, want, depth - 1) {
            return Some(f);
        }
    }
    None
}

fn install_binary(src: &Path, dest_dir: &Path, name: &str) -> Result<PathBuf, String> {
    let dest = dest_dir.join(exe_name(name));
    std::fs::copy(src, &dest).map_err(|e| {
        format!(
            "复制 {} 到 {} 失败（可能有旧进程占用，请关闭正在运行的 {} 后重试）：{}",
            src.display(),
            dest.display(),
            name,
            e
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
    }
    Ok(dest)
}

fn target_tag() -> Result<&'static str, String> {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            Ok("macos-aarch64")
        } else if cfg!(target_arch = "x86_64") {
            Ok("macos-x86_64")
        } else {
            Err("不支持的 macOS 架构，请手动安装引擎后重试".into())
        }
    } else if cfg!(target_os = "windows") {
        if cfg!(target_arch = "x86_64") {
            Ok("windows-x86_64")
        } else {
            Err("暂不支持当前 Windows 架构，请手动安装引擎后重试".into())
        }
    } else if cfg!(target_os = "linux") {
        if cfg!(target_arch = "x86_64") {
            Ok("linux-x86_64")
        } else if cfg!(target_arch = "aarch64") {
            Ok("linux-aarch64")
        } else {
            Err("暂不支持当前 Linux 架构，请手动安装引擎后重试".into())
        }
    } else {
        Err("当前系统暂不支持一键安装，请手动安装 Sculta / BoneDry / Jolteon".into())
    }
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_base(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("forge-{}-{}", tag, uuid::Uuid::new_v4()))
}

fn install_from_release(
    label: &str,
    asset: &str,
    edition: &str,
    repo: &str,
    binaries: &[(&str, bool)],
    emit: &dyn Fn(String),
) -> Result<(), String> {
    let url = format!(
        "https://github.com/wrong-nebula/{}/releases/download/{}/{}",
        repo, edition, asset
    );
    let tmp = temp_base(&format!("{}-install", repo));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败：{}", e))?;
    let _guard = TempDirGuard(tmp.clone());
    let archive = tmp.join(asset);
    download_file(&download_urls(&url), &archive, label, 300, emit)?;
    emit(format!("[{}] 解压 {} …", label, asset));
    let extract_dir = tmp.join("extract");
    extract_archive(&archive, &extract_dir)?;
    let dest_dir = local_bin_dir()?;
    for (name, required) in binaries {
        let want = exe_name(name);
        match find_in_tree(&extract_dir, &want, 6) {
            Some(src) => {
                let dest = install_binary(&src, &dest_dir, name)?;
                emit(format!("[{}] 已安装 {}", label, dest.display()));
            }
            None if !*required => {}
            None => {
                return Err(format!(
                    "{} 安装包已下载，但解压后没找到 {}",
                    label, want
                ))
            }
        }
    }
    Ok(())
}

fn install_sculta(emit: &dyn Fn(String)) -> Result<(), String> {
    let tag = target_tag()?;
    let asset = match tag {
        "macos-aarch64" => "sculta-macos-aarch64.tar.gz",
        "macos-x86_64" => "sculta-macos-x86_64.tar.gz",
        "windows-x86_64" => "sculta-windows-x86_64.zip",
        "linux-x86_64" => "sculta-linux-x86_64-musl.tar.gz",
        "linux-aarch64" => "sculta-linux-aarch64-musl.tar.gz",
        _ => return Err("当前平台没有可用的 Sculta 安装包".into()),
    };
    install_from_release(
        "Sculta",
        asset,
        SCULTA_RELEASE,
        "sculta",
        &[("sculta", true), ("sculta-mcp", false)],
        emit,
    )
}

fn install_bonedry(emit: &dyn Fn(String)) -> Result<(), String> {
    let tag = target_tag()?;
    let asset = match tag {
        "macos-aarch64" => "bonedry-macos-arm64.tar.gz",
        "macos-x86_64" => "bonedry-macos-x86_64.tar.gz",
        "windows-x86_64" => "bonedry-windows-x86_64.zip",
        "linux-x86_64" => "bonedry-linux-x86_64.tar.gz",
        "linux-aarch64" => "bonedry-linux-arm64.tar.gz",
        _ => return Err("当前平台没有可用的 BoneDry 安装包".into()),
    };
    install_from_release(
        "BoneDry",
        asset,
        BONEDRY_RELEASE,
        "bonedry",
        &[("bonedry", true)],
        emit,
    )
}

fn ensure_cargo(emit: &dyn Fn(String)) -> Result<PathBuf, String> {
    if let Some(c) = find_bin("cargo") {
        return Ok(c);
    }
    emit("[Jolteon] 未检测到 Rust 工具链（cargo），正在安装 rustup minimal…".to_string());
    let tmp = temp_base("rustup");
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败：{}", e))?;
    let _guard = TempDirGuard(tmp.clone());
    if cfg!(windows) {
        let exe = tmp.join("rustup-init.exe");
        download_file(
            &download_urls("https://win.rustup.rs/x86_64"),
            &exe,
            "rustup",
            300,
            emit,
        )?;
        let mut cmd = Command::new(&exe);
        cmd.args(["-y", "--profile", "minimal", "--no-modify-path"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let out = crate::video_tool::run_cmd_with_timeout(&mut cmd, Duration::from_secs(600), "安装 Rust")
            .map_err(|e| format!("安装 Rust 失败：{}", e))?;
        if !out.status.success() {
            return Err(format!(
                "安装 Rust 失败：{}。请手动安装 Rust（https://rustup.rs）后重试",
                tail_chars(
                    &format!(
                        "{}\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    ),
                    500
                )
                .trim()
            ));
        }
    } else {
        let script = tmp.join("rustup-init.sh");
        download_file(&download_urls("https://sh.rustup.rs"), &script, "rustup", 120, emit)?;
        let mut cmd = Command::new("sh");
        cmd.arg(&script)
            .args(["-y", "--profile", "minimal", "--no-modify-path"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let out = crate::video_tool::run_cmd_with_timeout(&mut cmd, Duration::from_secs(600), "安装 Rust")?;
        if !out.status.success() {
            return Err(format!(
                "安装 Rust 失败：{}。请手动安装 Rust（https://rustup.rs）后重试",
                tail_chars(
                    &format!(
                        "{}\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    ),
                    500
                )
                .trim()
            ));
        }
    }
    find_bin("cargo").ok_or_else(|| {
        "Rust 安装脚本已结束，但仍未找到 cargo。请重开 Forge 后再点「一键安装环境」，或手动安装 Rust（https://rustup.rs）".to_string()
    })
}

/// 边跑边把输出喂给 emit；支持工作目录与额外环境变量。
fn run_streaming(
    program: &Path,
    args: &[String],
    cwd: Option<&Path>,
    envs: &[(&str, String)],
    emit: &dyn Fn(String),
) -> Result<(bool, String), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法执行 {}：{}", program.display(), e))?;
    // 同一 taskId 的取消操作必须能结束这棵进程树；退出后立刻回收登记。
    let pid = child.id();
    crate::busy::global().add_pid(pid);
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
    for (_is_err, line) in rx {
        let line = line.replace('\r', "");
        if line.trim().is_empty() {
            continue;
        }
        merged.push_str(&line);
        merged.push('\n');
        emit(line);
        if merged.len() > 12000 {
            merged = merged.chars().rev().take(6000).collect::<Vec<_>>().into_iter().rev().collect();
        }
    }
    for h in handles {
        let _ = h.join();
    }
    let ok = child.wait().map(|s| s.success()).unwrap_or(false);
    crate::busy::global().remove_pid(pid);
    Ok((ok, merged))
}

fn find_jolteon_root(dir: &Path) -> Option<PathBuf> {
    if dir.join("Cargo.toml").is_file() && dir.join("crates/jolteon-cli").is_dir() {
        return Some(dir.to_path_buf());
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() && p.join("Cargo.toml").is_file() && p.join("crates/jolteon-cli").is_dir() {
                return Some(p);
            }
        }
    }
    None
}

fn install_jolteon(emit: &dyn Fn(String)) -> Result<(), String> {
    let cargo = ensure_cargo(emit)?;
    let url = format!(
        "https://github.com/wrong-nebula/jolteon/archive/{}.tar.gz",
        JOLTEON_REV
    );
    let tmp = temp_base("jolteon-install");
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败：{}", e))?;
    let _guard = TempDirGuard(tmp.clone());
    let archive = tmp.join("jolteon-src.tar.gz");
    download_file(&download_urls(&url), &archive, "Jolteon 源码", 1800, emit)?;
    emit("[Jolteon] 解压源码…".to_string());
    let extract_dir = tmp.join("src");
    extract_archive(&archive, &extract_dir)?;
    let root = find_jolteon_root(&extract_dir)
        .ok_or_else(|| "Jolteon 源码包结构不符合预期（缺少 Cargo.toml / crates/jolteon-cli）".to_string())?;
    let cargo_dir = cargo.parent().map(|p| p.to_path_buf());
    let mut envs: Vec<(&str, String)> = Vec::new();
    if let Some(dir) = &cargo_dir {
        let sep = if cfg!(windows) { ';' } else { ':' };
        let old = std::env::var("PATH").unwrap_or_default();
        envs.push(("PATH", format!("{}{}{}", dir.to_string_lossy(), sep, old)));
    }
    emit("[Jolteon] 正在从源码构建（纯 Rust、无外部 crate，首次约 1~3 分钟）…".to_string());
    emit("$ cargo build --release --bin jolteon".to_string());
    let args = vec![
        "build".to_string(),
        "--release".to_string(),
        "--bin".to_string(),
        "jolteon".to_string(),
    ];
    let (ok, out) = run_streaming(&cargo, &args, Some(&root), &envs, emit)?;
    if !ok {
        let hint = if cfg!(windows) {
            "。Windows 构建 Jolteon 需要安装 Visual Studio C++ 生成工具（Build Tools）；装好后重试，或把 jolteon.exe 手动放到 ~/.local/bin"
        } else {
            "。请检查网络/终端输出后重试"
        };
        return Err(format!(
            "Jolteon 构建失败：\n{}{}",
            tail_chars(&out, 700).trim(),
            hint
        ));
    }
    let built = root
        .join("target")
        .join("release")
        .join(exe_name("jolteon"));
    if !built.is_file() {
        return Err(format!("Jolteon 构建结束但没有找到产物 {}", built.display()));
    }
    let dest_dir = local_bin_dir()?;
    let dest = install_binary(&built, &dest_dir, "jolteon")?;
    emit(format!("[Jolteon] 已安装 {}", dest.display()));
    Ok(())
}

fn engine_label(name: &str) -> &'static str {
    match name {
        "sculta" => "Sculta",
        "bonedry" => "BoneDry",
        "jolteon" => "Jolteon",
        _ => "引擎",
    }
}

/// 一键安装所有缺失的引擎（已有的跳过）。单个失败不影响其它引擎，最后统一返回错误列表。
pub fn install_all(app: &tauri::AppHandle, emit: &dyn Fn(String)) -> Value {
    let steps: [(&str, fn(&dyn Fn(String)) -> Result<(), String>); 3] = [
        ("sculta", install_sculta),
        ("bonedry", install_bonedry),
        ("jolteon", install_jolteon),
    ];
    let mut errors: Vec<String> = Vec::new();
    emit("开始检查并安装 Sculta 3D 工坊环境（已有的引擎会跳过）…".to_string());
    for (name, installer) in steps {
        let label = engine_label(name);
        if let Some(bin) = find_bin(name) {
            let ver = version_of(&bin);
            emit(format!(
                "{} 已安装{}，跳过",
                label,
                if ver.is_empty() { String::new() } else { format!("（{}）", ver) }
            ));
            continue;
        }
        emit(format!("=== 安装 {} ===", label));
        match installer(emit) {
            Ok(()) => emit(format!("✓ {} 安装完成", label)),
            Err(e) => {
                emit(format!("✕ {} 安装失败：{}", label, e));
                errors.push(format!("{}：{}", label, e));
            }
        }
    }
    let st = state(app);
    emit(if errors.is_empty() {
        "✓ 环境准备完成".to_string()
    } else {
        format!("环境安装完成，但有 {} 项失败，详见上方日志", errors.len())
    });
    serde_json::json!({ "state": st, "errors": errors })
}

// ---------- Claude / 引擎调用 ----------

fn run_claude(
    claude_bin: &str,
    model: Option<&str>,
    prompt: &str,
    work_dir: &Path,
    label: &str,
    channel: &Channel<crate::claude_runner::StreamEvent>,
) -> Result<String, String> {
    crate::claude_runner::run_claude_text_once(
        claude_bin,
        model,
        prompt,
        work_dir,
        label,
        Duration::from_secs(900),
        &|msg| emit(channel, msg),
    )
}

fn capture_cmd(bin: &Path, args: &[&str], timeout_secs: u64, label: &str) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = crate::video_tool::run_cmd_with_timeout(
        &mut cmd,
        Duration::from_secs(timeout_secs),
        label,
    )?;
    if !out.status.success() {
        return Err(format!(
            "{}失败：{}",
            label,
            tail_chars(
                &format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ),
                400
            )
            .trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn run_engine(
    bin: &Path,
    args: &[String],
    cwd: &Path,
    timeout_secs: u64,
    label: &str,
) -> Result<(bool, String, String), String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = crate::video_tool::run_cmd_with_timeout(
        &mut cmd,
        Duration::from_secs(timeout_secs),
        label,
    )?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

fn bone_dry_args(input: &Path, motion: &Path, anim: &Path, script: &Path, strict: bool) -> Vec<String> {
    let mut v = vec!["eval".to_string()];
    if strict {
        v.push("--strict".to_string());
    }
    v.extend([
        "--in".to_string(),
        input.to_string_lossy().to_string(),
        "--out".to_string(),
        motion.to_string_lossy().to_string(),
        "--out".to_string(),
        anim.to_string_lossy().to_string(),
        script.to_string_lossy().to_string(),
    ]);
    v
}

/// Sculta 导出的多个零件常常本来就贴合 / 嵌套在一起，BoneDry 的 swept 碰撞检查
/// 会把 gap=0 的接触件报成 SWEPT_INTERPENETRATION。严格模式因此失败时，
/// 去掉 --strict 用同一份脚本再跑一次，避免动画生成被误判卡死。
fn run_bonedry_eval(
    bd: &Path,
    input: &Path,
    motion: &Path,
    anim: &Path,
    script: &Path,
    cwd: &Path,
    strict_first: bool,
) -> Result<(bool, String, String), String> {
    let args = bone_dry_args(input, motion, anim, script, strict_first);
    let mut res = run_engine(bd, &args, cwd, 180, "BoneDry 绑骨 / 动画")?;
    if strict_first
        && !res.0
        && (res.1.contains("SWEPT_INTERPENETRATION") || res.2.contains("SWEPT_INTERPENETRATION"))
    {
        let _ = std::fs::remove_file(motion);
        let _ = std::fs::remove_file(anim);
        let lenient = bone_dry_args(input, motion, anim, script, false);
        res = run_engine(bd, &lenient, cwd, 180, "BoneDry 绑骨 / 动画（宽松模式）")?;
    }
    Ok(res)
}

fn extract_script(raw: &str) -> String {
    let text = raw.trim();
    if let Some(start) = text.find("```") {
        let after = &text[start + 3..];
        let mut lines = after.lines();
        let first = lines.next().unwrap_or("");
        let mut body = String::new();
        let lang_only = !first.trim().is_empty()
            && first
                .trim()
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '+');
        if !lang_only {
            body.push_str(first);
            body.push('\n');
        }
        for line in lines {
            if line.trim_start().starts_with("```") {
                break;
            }
            body.push_str(line);
            body.push('\n');
        }
        return body.trim().to_string();
    }
    // 没有代码块时，去掉开头的解释性文字，从第一条像代码的行开始
    let lines: Vec<&str> = text.lines().collect();
    if let Some(idx) = lines.iter().position(|l| {
        let t = l.trim();
        t.starts_with('#')
            || t.starts_with("def ")
            || t.starts_with("del(")
            || t.starts_with("units(")
            || t.starts_with("load(")
            || (t.contains('=') && !t.starts_with("说明") && !t.starts_with("注意") && !t.starts_with("解释"))
    }) {
        return lines[idx..].join("\n").trim().to_string();
    }
    text.to_string()
}

/// 从 Sculta 的 stdout / stderr 里挑出真正的报错行（运算符列表很长，不能只取末尾）。
fn sculta_error_summary(stdout: &str, stderr: &str) -> String {
    let combined = format!("{}\n{}", stderr.trim(), stdout.trim());
    let lines: Vec<&str> = combined.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let pick: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| {
            let low = l.to_lowercase();
            low.contains("error")
                || low.contains("unknown")
                || low.contains("invalid")
                || low.contains("unexpected")
                || low.contains("expected")
                || low.contains("parse")
                || low.contains("syntax")
                || low.contains("not found")
                || low.contains("不支持")
                || l.contains("错误")
                || l.contains("未知")
                || l.contains("未通过")
        })
        .take(4)
        .collect();
    if pick.is_empty() {
        tail_chars(combined.trim(), 700)
    } else {
        truncate_chars(&pick.join("\n"), 900)
    }
}

fn parse_parts(stdout: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for line in stdout.lines() {
        let l = line.trim_start();
        if let Some(rest) = l.strip_prefix("- ") {
            if let Some((name, _)) = rest.split_once(':') {
                let name = name.trim();
                if !name.is_empty() && !parts.iter().any(|p| p == name) {
                    parts.push(name.to_string());
                }
            }
        }
    }
    parts
}

/// 从 GLB 的 JSON chunk 读顶层 mesh 节点名，作为部件列表的可靠来源。
fn glb_node_names(path: &Path) -> Vec<String> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Vec::new();
    }
    let len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let end = (20 + len).min(bytes.len());
    let Ok(v) = serde_json::from_slice::<Value>(&bytes[20..end]) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    if let Some(nodes) = v.get("nodes").and_then(|n| n.as_array()) {
        for n in nodes {
            if n.get("mesh").is_none() {
                continue;
            }
            if let Some(name) = n.get("name").and_then(|s| s.as_str()) {
                if !name.is_empty()
                    && !name.starts_with("UCX_")
                    && !name.contains("_LOD")
                    && !names.iter().any(|x| x == name)
                {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
}

fn slugify_prompt(prompt: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in prompt.chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
            last_dash = false;
        } else if c.is_whitespace() || c == '-' || c == '/' || c == '\\' {
            if !out.is_empty() && !last_dash {
                out.push('-');
                last_dash = true;
            }
        } else if !out.is_empty() && !last_dash {
            // 其它标点直接跳过，不让目录名变碎
        }
        if out.chars().count() >= 26 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "model".to_string()
    } else {
        trimmed
    }
}

fn prompt_title(prompt: &str) -> String {
    let one: String = prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate_chars(one.trim(), 24)
}

fn create_work_dir(root: &Path, prompt: &str) -> Result<(String, PathBuf), String> {
    let now = now_ms();
    let stamp = chrono::Local
        .timestamp_millis_opt(now as i64)
        .single()
        .map(|d| d.format("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_else(|| format!("{}", now));
    let slug = slugify_prompt(prompt);
    for n in 1..=50 {
        let id = if n == 1 {
            format!("{}-{}", stamp, slug)
        } else {
            format!("{}-{}-{}", stamp, slug, n)
        };
        let dir = root.join(&id);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok((id, dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("创建作品目录失败：{}", e)),
        }
    }
    Err("创建作品目录失败：同名目录太多，请稍后重试".into())
}

fn build_sculta_prompt(prompt: &str, spec: &str, style: &str, previous: Option<(&str, &str)>) -> String {
    let desc = prompt.replace("```", " ");
    let style_block = if style == "clay_compare" {
        "\n额外风格要求（参考 NINE STEAK_ 的「白模 vs 渲染」8 秒对比片）：\n\
- 单一主色 + 一个高饱和跳色锚点：大部分部件用相近主色的 mat，只给关键小部件（如苹果 / 灯 / 花 / 猫眼）一个高饱和跳色。\n\
- 主体造型要有精细轮廓与辨识度：灰模状态下剪影也要一眼看懂主体；主部件可用多层结构（底座 / 框景 / 立柱 / 拱形 / 前景叶片）制造前中后层次。\n\
- 竖屏强构图：整体高度明显大于宽度（如 9:16 比例），主体居中偏下或位于对角线一侧；可在主体前方加一个较低的框景/前景部件形成暗前景与框景感。\n\
- 画面不要依赖文字；报告会用「白模」与「着色渲染」两种预览对比，所以几何与材质都要各自成立。\n"
    } else {
        ""
    };
    let mut p = format!(
        "你是 3D 建模工程师。请根据用户描述，只输出一段可直接运行的 Sculta-Pipe 脚本（不要 markdown 代码块、不要任何解释文字）。\n\
重要范围：Sculta 是零件 / 道具 / 机械装配的无头建模引擎，不是整幅场景渲染器。如果用户描述是完整场景（人物、街道、多栋建筑、天气氛围），请收敛为 1 个可辨识的主体道具 + 2~4 个简单环境 / 框景部件（底座、门框、树枝、窗台等），不要试图还原整条街道或多人角色。\n\
要求：\n\
- 用命名 part 组织模型（例如 base、lid、bolt），每个顶层赋值的 part 都会导出到 scene；不要只写一个匿名 result。\n\
- 默认单位用米，整体尺寸约 0.2~2 米；Z 轴向上，模型底部尽量落在 z=0 附近（用 z0=0 或 align_z0(0)）。\n\
- 每个 part 配一个 mat(\"name\", color=(r,g,b), metallic=..., roughness=...) 材质，颜色用 0~1 浮点。\n\
- 尽量做出细节：倒角 bevel、抽壳 shell、打孔 cut、阵列 array/radial、齿轮 gear、螺纹 thread 等，并保证水密（strict 模式）。\n\
- 脚本尽量控制在 80 行内，用 def / 列表推导复用重复部件，避免冗长重复代码（模型一次生成太长容易超时）。\n\
- 不要使用 load() 读外部文件，不要写任何文件或 shell 命令，只输出几何建模脚本。\n\
Sculta-Pipe 语言参考：\n{}\n\n用户描述：{}\n",
        truncate_chars(spec.trim(), 12000),
        desc
    );
    if !style_block.is_empty() {
        p.push_str(style_block);
    }
    if let Some((raw, err)) = previous {
        p.push_str("\n上一次脚本执行失败，请修正后重新输出完整脚本（仍然只输出脚本）：\n错误：\n");
        p.push_str(&truncate_chars(err, 1500));
        p.push_str("\n上一次的输出（仅供修正参考）：\n");
        p.push_str(&truncate_chars(raw, 3500));
        p.push('\n');
    }
    p
}

/// 去掉 Sculta-Pipe 脚本里的 `| mat(...)` 材质赋值，用来渲染「白模」预览。
/// 只处理管道调用（支持括号嵌套和字符串），没找到材质调用时返回 None。
/// 粗检 BoneDry 绑骨脚本：关节太多容易把整机转散（例如把底座、螺丝都做成铰链）。
fn validate_bone_dry_script(script: &str) -> Result<(), String> {
    let joints = script.matches("| joint(").count();
    if joints > 8 {
        return Err(format!(
            "脚本包含 {} 个 joint 关节，太多会把模型转散：请只保留 3~5 个真正需要活动的关节，刚性底座 / 螺丝 / 装饰件不要加 joint，锚点放在真实连接处，摆动幅度控制在 ±15° 内；不确定结构就只用 turntable(turns=1) 整机缓慢旋转",
            joints
        ));
    }
    Ok(())
}

fn strip_material_pipes(script: &str) -> Option<String> {
    let chars: Vec<char> = script.chars().collect();
    let n = chars.len();
    let mut out = String::with_capacity(script.len());
    let mut i = 0usize;
    let mut removed = false;
    while i < n {
        if chars[i] == '|' {
            let mut j = i + 1;
            while j < n && chars[j].is_whitespace() && chars[j] != '\n' {
                j += 1;
            }
            if j + 4 <= n && chars[j..j + 4].iter().collect::<String>() == "mat(" {
                let mut depth = 0usize;
                let mut k = j;
                let mut quote: Option<char> = None;
                let mut escape = false;
                let mut end: Option<usize> = None;
                while k < n {
                    let c = chars[k];
                    if let Some(q) = quote {
                        if escape {
                            escape = false;
                        } else if c == '\\' {
                            escape = true;
                        } else if c == q {
                            quote = None;
                        }
                    } else if c == '"' || c == '\'' {
                        quote = Some(c);
                    } else if c == '(' {
                        depth += 1;
                    } else if c == ')' {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            end = Some(k + 1);
                            break;
                        }
                    }
                    k += 1;
                }
                if let Some(e) = end {
                    if out.ends_with(' ') && i > 0 && chars[i - 1] == ' ' {
                        out.pop();
                    }
                    removed = true;
                    i = e;
                    while i < n && chars[i] == ' ' {
                        i += 1;
                    }
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    if removed { Some(out) } else { None }
}

fn build_bonedry_prompt(
    prompt: &str,
    parts: &[String],
    spec: &str,
    previous: Option<(&str, &str)>,
) -> String {
    let desc = prompt.replace("```", " ");
    let parts_line = if parts.is_empty() {
        "（部件名未知，可在脚本里先用 load() 读取）".to_string()
    } else {
        parts.join("、")
    };
    let mut p = format!(
        "你是 3D 绑定与动画工程师。Sculta 已把模型导出为 model.glb，包含部件：{}。\n\
请写一段可直接运行的 BoneDry-Pipe 脚本，只输出脚本本身（不要 markdown 代码块和解释）：\n\
- 运行时通过 `--in model.glb` 传入模型，脚本里用 `asm = load()` 读取。\n\
- 多部件模型：`rig = asm | rig_from_parts(root=\"<根部件>\", name=\"rig\") | joint(\"j\", parent=\"<父部件>\", child=\"<子部件>\", type=\"hinge\"|\"slider\", anchor=(x,y,z), axis=(0,0,1))`，再用 `clip = rig | animate(name=\"anim\", duration=2.0, fps=30, loop=true) | actuate(\"j\", from=0, to=90)` 驱动；\n\
- 动作必须自然、克制：默认最多 3~5 个关节，只给真正需要活动的部件加关节；底座 / 桌面 / 螺丝 / 装饰件等刚性部件不要加 joint；每个 joint 的 anchor 必须放在两个部件的真实连接位置，切勿把整根立柱或整机当关节旋转；摆动幅度控制在 ±10°~20°，不要多个关节同时大角度乱转；\n\
- 只有齿轮 / 转动副适合 gear_couple 联动；不确定结构时宁可只用 `turntable(turns=1)` 让整机缓慢旋转一圈，也不要硬编一堆关节把模型转散。\n\
- 只有一个部件或不好分关节时：`rig = asm | rig_from_parts(root=\"<部件>\", name=\"rig\")` + `clip = rig | animate(name=\"spin\", duration=2.0, fps=30, loop=true) | turntable(turns=1)`。\n\
- 部件名必须来自上面的列表；坐标 Z-up 米；不要读写其它文件或执行命令。\n\
BoneDry-Pipe 参考：\n{}\n\n用户描述：{}\n",
        parts_line,
        truncate_chars(spec.trim(), 10000),
        desc
    );
    if let Some((raw, err)) = previous {
        p.push_str("\n上一次脚本执行失败，请修正后重新输出完整脚本（只输出脚本）：\n错误：\n");
        p.push_str(&truncate_chars(err, 1500));
        p.push_str("\n上一次的输出：\n");
        p.push_str(&truncate_chars(raw, 3500));
        p.push('\n');
    }
    p
}

fn refresh_paths(w: &mut ScultaWork, dir: &Path) {
    let fix = |slot: &mut String, rel: &str| {
        let candidate = dir.join(rel);
        if candidate.is_file() {
            *slot = candidate.to_string_lossy().to_string();
        }
    };
    fix(&mut w.model_path, "model.glb");
    fix(&mut w.model_preview_path, "preview.png");
    fix(&mut w.blueprint_path, "blueprint.svg");
    fix(&mut w.clay_preview_path, "clay.png");
    fix(&mut w.clay_script_path, "model_clay.sculta");
    fix(&mut w.compare_video_path, "compare.mp4");
    fix(&mut w.sculta_script_path, "model.sculta");
    fix(&mut w.animated_model_path, "animated.glb");
    fix(&mut w.motion_preview_path, "motion.png");
    fix(&mut w.bonedry_script_path, "rig.bd");
    fix(&mut w.render_path, "render.png");
    for cand in [&w.render_path, &w.motion_preview_path, &w.model_preview_path] {
        if !cand.is_empty() && Path::new(cand).is_file() {
            w.preview_path = cand.clone();
            break;
        }
    }
}

// ---------- 生成流程 ----------

pub fn generate(
    app: &tauri::AppHandle,
    prompt: &str,
    animate: bool,
    render: bool,
    render_mode: &str,
    resolution: u32,
    style: &str,
    channel: &Channel<crate::claude_runner::StreamEvent>,
) -> Result<ScultaWork, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err("请先输入想生成的 3D 模型描述，例如：一个带 6 个安装孔的金属法兰盘".to_string());
    }
    if prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(format!(
            "描述太长了（{} 字），请精简到 {} 字以内再试",
            prompt.chars().count(),
            MAX_PROMPT_CHARS
        ));
    }
    let sculta = find_bin("sculta")
        .ok_or_else(|| "未检测到 Sculta。请先点「一键安装环境」安装 Sculta / BoneDry / Jolteon。".to_string())?;
    let cfg = crate::config::load(app);
    let claude = crate::claude_runner::find_claude(cfg.claude_bin.as_deref())
        .map_err(|e| format!("生成 3D 模型需要 Claude CLI：{}", e))?;
    let bonedry = if animate {
        Some(find_bin("bonedry").ok_or_else(|| {
            "已勾选「BoneDry 绑骨 / 动画」，但未检测到 BoneDry。请先点「一键安装环境」。".to_string()
        })?)
    } else {
        None
    };
    let jolteon = if render {
        Some(find_bin("jolteon").ok_or_else(|| {
            "已勾选「Jolteon 灯光渲染」，但未检测到 Jolteon。请先点「一键安装环境」。".to_string()
        })?)
    } else {
        None
    };
    let mode = match render_mode {
        "pt" => "pt",
        "realtime" => "realtime",
        _ => "fast",
    };
    let style = if style == "clay_compare" { "clay_compare" } else { "standard" };
    let res = resolution.clamp(512, 2048);
    let started = Instant::now();

    let tmp = temp_base("sculta");
    std::fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败：{}", e))?;
    let _guard = TempDirGuard(tmp.clone());

    emit(channel, "正在读取 Sculta 语言参考（sculta spec）…");
    let spec = capture_cmd(&sculta, &["spec"], 20, "读取 Sculta 语言参考").unwrap_or_default();

    // ---- 阶段 1：Sculta 建模 ----
    let script_path = tmp.join("model.sculta");
    let model_glb = tmp.join("model.glb");
    let model_preview = tmp.join("preview.png");
    let blueprint = tmp.join("blueprint.svg");
    let mut previous: Option<(String, String)> = None;
    let mut last_err = String::new();
    let mut parts: Vec<String> = Vec::new();
    let mut sculta_ok = false;
    for attempt in 1..=MAX_ATTEMPTS {
        let msg = if attempt == 1 {
            "阶段 1/3 · Claude 正在设计 Sculta-Pipe 建模脚本…".to_string()
        } else {
            format!("建模脚本需要调整，Claude 正在重写（第 {} 次重试）…", attempt - 1)
        };
        emit(channel, msg);
        let p = build_sculta_prompt(
            prompt,
            &spec,
            style,
            previous.as_ref().map(|(s, e)| (s.as_str(), e.as_str())),
        );
        let raw = run_claude(&claude, cfg.model.as_deref(), &p, &tmp, "Claude 设计 Sculta 建模脚本", channel)?;
        let script = extract_script(&raw);
        if script.trim().is_empty() {
            last_err = "Claude 没有返回 Sculta-Pipe 脚本".to_string();
            previous = Some((raw, last_err.clone()));
            continue;
        }
        std::fs::write(&script_path, &script)
            .map_err(|e| format!("写入建模脚本失败：{}", e))?;
        let _ = std::fs::remove_file(&model_glb);
        let _ = std::fs::remove_file(&model_preview);
        let _ = std::fs::remove_file(&blueprint);
        emit(channel, "正在运行 Sculta 严格建模（水密校验 + 4 视图预览 + 工程蓝图）…");
        let size_arg = format!("{}", res);
        let args: Vec<String> = vec![
            "eval".into(),
            "--strict".into(),
            "--critique".into(),
            "--scene".into(),
            "--size".into(),
            size_arg,
            "--out".into(),
            model_glb.to_string_lossy().to_string(),
            "--render".into(),
            model_preview.to_string_lossy().to_string(),
            "--draw".into(),
            blueprint.to_string_lossy().to_string(),
            script_path.to_string_lossy().to_string(),
        ];
        match run_engine(&sculta, &args, &tmp, 180, "Sculta 建模") {
            Ok((true, stdout, stderr)) if model_glb.is_file() && model_preview.is_file() => {
                let mut names = glb_node_names(&model_glb);
                if names.is_empty() {
                    names = parse_parts(&stdout);
                }
                parts = names;
                if !stderr.trim().is_empty() {
                    emit(channel, format!("Sculta 提示：{}", tail_chars(stderr.trim(), 300)));
                }
                emit(channel, format!(
                    "Sculta 建模完成：{} 个部件{}",
                    parts.len(),
                    if parts.is_empty() { String::new() } else { format!("（{}）", parts.join("、")) }
                ));
                sculta_ok = true;
                break;
            }
            Ok((_, stdout, stderr)) => {
                let detail = format!("{}{}", stdout, stderr);
                last_err = if detail.trim().is_empty() {
                    "Sculta 退出异常，且没有生成 model.glb / preview.png".to_string()
                } else {
                    sculta_error_summary(&stdout, &stderr)
                };
                emit(channel, format!("Sculta 建模未通过：{}", tail_chars(&last_err.replace('\n', " · "), 260)));
                previous = Some((script, last_err.clone()));
            }
            Err(e) => {
                last_err = e.clone();
                emit(channel, format!("Sculta 建模失败：{}", e));
                previous = Some((script, e));
            }
        }
    }
    if !sculta_ok {
        return Err(format!(
            "Sculta 建模失败（已重试 {} 次）：{}",
            MAX_ATTEMPTS - 1,
            tail_chars(last_err.trim(), 800)
        ));
    }

    // ---- 白模预览（白模 vs 渲染对比风格）----
    let clay_script = tmp.join("model_clay.sculta");
    let clay_preview = tmp.join("clay.png");
    let mut clay_ok = false;
    if style == "clay_compare" {
        let src = std::fs::read_to_string(&script_path).unwrap_or_default();
        if let Some(clay_src) = strip_material_pipes(&src) {
            if std::fs::write(&clay_script, &clay_src).is_ok() {
                emit(channel, "正在渲染白模预览（去掉材质后的对比图）…");
                let size_arg = format!("{}", res);
                let args: Vec<String> = vec![
                    "render".into(),
                    "--strict".into(),
                    "--scene".into(),
                    "--size".into(),
                    size_arg,
                    "--out".into(),
                    clay_preview.to_string_lossy().to_string(),
                    clay_script.to_string_lossy().to_string(),
                ];
                match run_engine(&sculta, &args, &tmp, 180, "Sculta 白模渲染") {
                    Ok((true, _, _)) if clay_preview.is_file() => clay_ok = true,
                    Ok((_, stdout, stderr)) => emit(
                        channel,
                        format!("白模预览渲染失败（不影响主流程）：{}", tail_chars(format!("{}{}", stdout, stderr).trim(), 200)),
                    ),
                    Err(e) => emit(channel, format!("白模预览渲染失败（不影响主流程）：{}", e)),
                }
            }
        } else {
            emit(channel, "当前脚本没有 mat() 材质调用，白模与着色预览一致");
        }
    }

    // ---- 阶段 2：BoneDry 绑骨 / 动画（可选）----
    let mut animated_glb: Option<PathBuf> = None;
    let mut motion_png: Option<PathBuf> = None;
    let mut rig_script_path: Option<PathBuf> = None;
    if let Some(bd) = bonedry.as_ref() {
        emit(channel, "正在读取 BoneDry 语言参考（bonedry spec）…");
        let bd_spec = capture_cmd(bd, &["spec"], 20, "读取 BoneDry 语言参考").unwrap_or_default();
        let rig_path = tmp.join("rig.bd");
        let anim_path = tmp.join("animated.glb");
        let motion_path = tmp.join("motion.png");
        let mut bd_prev: Option<(String, String)> = None;
        let mut bd_ok = false;
        for attempt in 1..=2 {
            emit(channel, if attempt == 1 {
                "阶段 2/3 · Claude 正在设计 BoneDry 绑骨 / 动画脚本…".to_string()
            } else {
                "绑骨脚本需要调整，Claude 正在重写（第 1 次重试）…".to_string()
            });
            let p = build_bonedry_prompt(
                prompt,
                &parts,
                &bd_spec,
                bd_prev.as_ref().map(|(s, e)| (s.as_str(), e.as_str())),
            );
            let raw = match run_claude(&claude, cfg.model.as_deref(), &p, &tmp, "Claude 设计 BoneDry 绑骨脚本", channel) {
                Ok(v) => v,
                Err(e) => {
                    bd_prev = Some((String::new(), e));
                    continue;
                }
            };
            let script = extract_script(&raw);
            if script.trim().is_empty() {
                bd_prev = Some((raw, "输出为空".into()));
                continue;
            }
            if let Err(e) = validate_bone_dry_script(&script) {
                emit(channel, format!("BoneDry 脚本动作过于复杂：{}", tail_chars(&e, 180)));
                bd_prev = Some((script, e));
                continue;
            }
            std::fs::write(&rig_path, &script)
                .map_err(|e| format!("写入 BoneDry 脚本失败：{}", e))?;
            let _ = std::fs::remove_file(&anim_path);
            let _ = std::fs::remove_file(&motion_path);
            emit(channel, "正在运行 BoneDry 严格校验（绑定 / 动画 / 碰撞检查 + 8 帧分镜）…");
            match run_bonedry_eval(bd, &model_glb, &motion_path, &anim_path, &rig_path, &tmp, true) {
                Ok((true, _stdout, _stderr)) if anim_path.is_file() && motion_path.is_file() => {
                    emit(channel, "BoneDry 绑骨 / 动画完成（已输出 animated.glb 与 8 帧分镜）");
                    bd_ok = true;
                    break;
                }
                Ok((_, stdout, stderr)) => {
                    let detail = tail_chars(format!("{}{}", stdout, stderr).trim(), 1000);
                    emit(channel, format!("BoneDry 脚本未通过：{}", tail_chars(detail.lines().next().unwrap_or("").trim(), 160)));
                    bd_prev = Some((script, detail));
                }
                Err(e) => {
                    emit(channel, format!("BoneDry 运行失败：{}", e));
                    bd_prev = Some((script, e));
                }
            }
        }
        if !bd_ok {
            emit(channel, "Claude 绑骨脚本未通过，改用通用转台动画兜底…");
            let root = parts
                .first()
                .cloned()
                .unwrap_or_else(|| "result".to_string());
            let fallback = format!(
                "rig = load() | rig_from_parts(root=\"{}\", name=\"rig\")\nclip = rig | animate(name=\"spin\", duration=2.0, fps=30, loop=true) | turntable(turns=1)\n",
                root.replace('"', "")
            );
            std::fs::write(&rig_path, &fallback)
                .map_err(|e| format!("写入 BoneDry 兜底脚本失败：{}", e))?;
            let _ = std::fs::remove_file(&anim_path);
            let _ = std::fs::remove_file(&motion_path);
            match run_bonedry_eval(bd, &model_glb, &motion_path, &anim_path, &rig_path, &tmp, false) {
                Ok((true, _, _)) if anim_path.is_file() && motion_path.is_file() => {
                    emit(channel, "已用通用转台动画兜底完成（animated.glb + 8 帧分镜）");
                    bd_ok = true;
                }
                Ok((_, stdout, stderr)) => {
                    let detail = tail_chars(format!("{}{}", stdout, stderr).trim(), 600);
                    return Err(format!("BoneDry 兜底动画也失败：{}", detail));
                }
                Err(e) => return Err(format!("BoneDry 兜底动画也失败：{}", e)),
            }
        }
        if bd_ok {
            animated_glb = Some(anim_path);
            motion_png = Some(motion_path);
            rig_script_path = Some(rig_path);
        }
    }

    // ---- 阶段 3：Jolteon 灯光渲染（可选）----
    let mut render_png: Option<PathBuf> = None;
    if let Some(jt) = jolteon.as_ref() {
        let mode_label = match mode {
            "pt" => "路径追踪",
            "realtime" => "实时",
            _ => "快速",
        };
        emit(channel, format!("阶段 3/3 · Jolteon 灯光渲染（{} · {}×{}）…", mode_label, res, res));
        let input = animated_glb.as_ref().unwrap_or(&model_glb);
        let out_png = tmp.join("render.png");
        let _ = std::fs::remove_file(&out_png);
        let res_arg = format!("{}x{}", res, res);
        let args: Vec<String> = vec![
            "render".into(),
            input.to_string_lossy().to_string(),
            "--mode".into(),
            mode.into(),
            "--res".into(),
            res_arg,
            "--spp".into(),
            "16".into(),
            "--env".into(),
            "studio_3point".into(),
            "--tone".into(),
            "agx".into(),
            "--az".into(),
            "32".into(),
            "--el".into(),
            "22".into(),
            "--fill".into(),
            "0.72".into(),
            "--no-strict".into(),
            "--out".into(),
            out_png.to_string_lossy().to_string(),
        ];
        match run_engine(jt, &args, &tmp, 300, "Jolteon 灯光渲染") {
            Ok((true, stdout, stderr)) if out_png.is_file() => {
                let summary = stdout
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("渲染完成");
                emit(channel, format!("Jolteon 渲染完成：{}", tail_chars(summary, 120)));
                if !stderr.trim().is_empty() {
                    emit(channel, format!("Jolteon 提示：{}", tail_chars(stderr.trim(), 200)));
                }
                render_png = Some(out_png);
            }
            Ok((_, stdout, stderr)) => {
                let detail = format!("{}{}", stdout, stderr);
                return Err(format!(
                    "Jolteon 灯光渲染失败：{}",
                    tail_chars(detail.trim(), 800)
                ));
            }
            Err(e) => return Err(format!("Jolteon 灯光渲染失败：{}", e)),
        }
    }

    // ---- 白模 → 渲染 对比视频（8 秒，9:16 竖屏）----
    let compare_video = tmp.join("compare.mp4");
    let mut compare_ok = false;
    if style == "clay_compare" && clay_ok && clay_preview.is_file() {
        let final_img = if let Some(p) = render_png.as_ref() {
            Some(p.clone())
        } else if model_preview.is_file() {
            Some(model_preview.clone())
        } else {
            None
        };
        if let Some(final_img) = final_img {
            match crate::video_tool::find_ffmpeg() {
                Some(ffmpeg) => {
                    emit(channel, "正在生成「白模 → 渲染」8 秒对比视频（9:16 · 24fps）…");
                    let filter = "[0:v]scale=720:1280:force_original_aspect_ratio=decrease,pad=720:1280:(ow-iw)/2:(oh-ih)/2:color=0x0b0f17,setsar=1,fps=24[a];[1:v]scale=720:1280:force_original_aspect_ratio=decrease,pad=720:1280:(ow-iw)/2:(oh-ih)/2:color=0x0b0f17,setsar=1,fps=24[b];[a][b]concat=n=2:v=1:a=0[v]";
                    let mut cmd = Command::new(&ffmpeg);
                    cmd.args(["-hide_banner", "-loglevel", "error", "-y"])
                        .args(["-loop", "1", "-framerate", "24", "-t", "2.5", "-i"])
                        .arg(&clay_preview)
                        .args(["-loop", "1", "-framerate", "24", "-t", "5.5", "-i"])
                        .arg(&final_img)
                        .args(["-filter_complex", filter, "-map", "[v]", "-t", "8"])
                        .args([
                            "-c:v", "libx264", "-preset", "veryfast", "-crf", "20",
                            "-pix_fmt", "yuv420p", "-movflags", "+faststart",
                        ])
                        .arg(&compare_video)
                        .stdin(Stdio::null())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::piped());
                    match crate::video_tool::run_cmd_with_timeout(
                        &mut cmd,
                        Duration::from_secs(120),
                        "生成白模到渲染对比视频",
                    ) {
                        Ok(out) if out.status.success() && compare_video.is_file() => {
                            compare_ok = true;
                            emit(channel, "对比视频已生成（前 2.5 秒白模 → 硬切成渲染，共 8 秒）");
                        }
                        Ok(out) => emit(
                            channel,
                            format!("对比视频生成失败（不影响主流程）：{}", tail_chars(&String::from_utf8_lossy(&out.stderr), 240)),
                        ),
                        Err(e) => emit(channel, format!("对比视频生成失败（不影响主流程）：{}", e)),
                    }
                }
                None => emit(channel, "未安装 ffmpeg，跳过白模 → 渲染对比视频导出"),
            }
        }
    }

    // ---- 落盘保存 ----
    let root = PathBuf::from(default_output_dir());
    std::fs::create_dir_all(&root).map_err(|e| format!("创建输出目录失败：{}", e))?;
    let (id, dir) = create_work_dir(&root, prompt)?;
    let copy_into = |src: &Path, name: &str| -> Result<String, String> {
        let dst = dir.join(name);
        std::fs::copy(src, &dst)
            .map_err(|e| format!("保存 {} 失败：{}", dst.display(), e))?;
        Ok(dst.to_string_lossy().to_string())
    };
    let sculta_script_path = copy_into(&script_path, "model.sculta")?;
    let model_path = copy_into(&model_glb, "model.glb")?;
    let model_preview_path = copy_into(&model_preview, "preview.png")?;
    let blueprint_path = if blueprint.is_file() {
        copy_into(&blueprint, "blueprint.svg")?
    } else {
        String::new()
    };
    let clay_preview_path = if clay_ok && clay_preview.is_file() {
        copy_into(&clay_preview, "clay.png")?
    } else {
        String::new()
    };
    let clay_script_path = if clay_ok && clay_script.is_file() {
        copy_into(&clay_script, "model_clay.sculta")?
    } else {
        String::new()
    };
    let compare_video_path = if compare_ok && compare_video.is_file() {
        copy_into(&compare_video, "compare.mp4")?
    } else {
        String::new()
    };
    let mut warnings: Vec<String> = Vec::new();
    if !blueprint.is_file() {
        warnings.push("Sculta 未生成工程蓝图".to_string());
    }
    let mut animated_model_path = String::new();
    let mut motion_preview_path = String::new();
    let mut bonedry_script_path = String::new();
    if let Some(p) = animated_glb.as_ref() {
        animated_model_path = copy_into(p, "animated.glb")?;
    }
    if let Some(p) = motion_png.as_ref() {
        motion_preview_path = copy_into(p, "motion.png")?;
    }
    if let Some(p) = rig_script_path.as_ref() {
        bonedry_script_path = copy_into(p, "rig.bd")?;
    }
    let mut render_path = String::new();
    if let Some(p) = render_png.as_ref() {
        render_path = copy_into(p, "render.png")?;
    }
    let preview_path = if !render_path.is_empty() {
        render_path.clone()
    } else if !motion_preview_path.is_empty() {
        motion_preview_path.clone()
    } else {
        model_preview_path.clone()
    };
    let work = ScultaWork {
        id,
        title: prompt_title(prompt),
        prompt: prompt.to_string(),
        dir: dir.to_string_lossy().to_string(),
        preview_path,
        model_preview_path,
        blueprint_path,
        clay_preview_path,
        clay_script_path,
        compare_video_path,
        style: style.to_string(),
        model_path,
        sculta_script_path,
        animate,
        animated_model_path,
        motion_preview_path,
        bonedry_script_path,
        render,
        render_path,
        render_mode: mode.to_string(),
        resolution: res,
        parts,
        elapsed_ms: started.elapsed().as_millis() as u64,
        created_at: now_ms(),
        warnings,
    };
    let meta = serde_json::to_string_pretty(&work).unwrap_or_else(|_| "{}".to_string());
    std::fs::write(dir.join("meta.json"), meta)
        .map_err(|e| format!("写入作品元数据失败：{}", e))?;
    emit(channel, format!("✓ 作品已保存：{}（耗时 {:.1}s）", work.dir, work.elapsed_ms as f64 / 1000.0));
    Ok(work)
}

pub fn history() -> Value {
    let root = PathBuf::from(default_output_dir());
    let mut works: Vec<ScultaWork> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&root) {
        for entry in rd.flatten() {
            let dir = entry.path();
            if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(dir.join("meta.json")) else {
                continue;
            };
            let Ok(mut work) = serde_json::from_str::<ScultaWork>(&text) else {
                continue;
            };
            refresh_paths(&mut work, &dir);
            if !work.model_path.is_empty() || !work.preview_path.is_empty() {
                works.push(work);
            }
        }
    }
    works.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let count = works.len();
    if works.len() > 300 {
        works.truncate(300);
    }
    serde_json::json!({
        "dir": root.to_string_lossy().to_string(),
        "exists": root.is_dir(),
        "works": works,
        "count": count,
    })
}

/// 把本地图片 / SVG 读成 data URL 给前端 <img> 显示。
pub fn preview(path: &str) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let p = Path::new(path);
    let bytes = std::fs::read(p).map_err(|e| format!("读取预览文件失败：{}", e))?;
    if bytes.len() > 40 * 1024 * 1024 {
        return Err("预览文件太大，请直接打开文件查看".to_string());
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "svg" => "image/svg+xml",
        "jpg" | "jpeg" => "image/jpeg",
        "mp4" => "video/mp4",
        _ => "image/png",
    };
    Ok(format!("data:{};base64,{}", mime, STANDARD.encode(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_fenced_scripts() {
        assert_eq!(extract_script("```sculta\nbox(1,1,1)\n```"), "box(1,1,1)");
        assert_eq!(extract_script("```\na = box(1,1,1)\n```\n说明"), "a = box(1,1,1)");
        assert_eq!(extract_script("raw = box(1,1,1)"), "raw = box(1,1,1)");
    }

    #[test]
    fn strips_material_pipes_for_clay_preview() {
        let src = "part = box(1,1,1)\n  | bevel(top_rim, 2)\n  | mat(\"steel\", color=(0.5,0.5,0.5))\nother = cyl(1,2) | mat(\"red\", color=(1,0,0))\n";
        let clay = strip_material_pipes(src).expect("应能去掉 mat");
        assert!(!clay.contains("mat("), "{}", clay);
        assert!(clay.contains("bevel(top_rim, 2)"), "{}", clay);
        assert!(clay.contains("other = cyl(1,2)"), "{}", clay);
        assert!(strip_material_pipes("part = box(1,1,1)\n").is_none());
        let p = build_sculta_prompt("草坡少女", "spec", "clay_compare", None);
        assert!(p.contains("白模") && p.contains("跳色") && p.contains("NINE STEAK_"), "{}", p);
    }

    #[test]
    fn extracts_script_and_summarizes_sculta_errors() {
        let raw = "好的，下面是建模脚本：\n\npart = box(1,1,1)\n  | mat(\"red\", color=(1,0,0))\n";
        let code = extract_script(raw);
        assert!(code.starts_with("part = box"), "{}", code);
        let err = sculta_error_summary(
            "error: unknown operator `chamfer`\n     available: pattern_linear, pattern_radial, radial, decimate, lod, smooth, flat, solidify, deform, unwrap, uv, tangents, decal_anchor, anchor, vcolor, bake_color, remesh, bisect, pivot, group\n",
            "",
        );
        assert!(err.contains("unknown operator `chamfer`"), "{}", err);
        assert!(!err.starts_with("tern_radial"), "{}", err);
    }

    #[test]
    fn rejects_bone_dry_script_with_too_many_joints() {
        let mut s = String::from("rig = load()\n");
        for i in 0..4 {
            s.push_str(&format!("  | joint(\"j{}\", parent=\"a\", child=\"b\")\n", i));
        }
        assert!(validate_bone_dry_script(&s).is_ok());
        for i in 0..6 {
            s.push_str(&format!("  | joint(\"k{}\", parent=\"a\", child=\"b\")\n", i));
        }
        let err = validate_bone_dry_script(&s).unwrap_err();
        assert!(err.contains("10 个 joint"), "{}", err);
        assert!(err.contains("turntable"), "{}", err);
    }

    #[test]
    fn parses_sculta_part_listing() {
        let out = "OK [15ms] parts=2\n- base: V=8 F=6 WT=ok\n- lid: V=8 F=6 WT=ok\ndiff: +base";
        assert_eq!(parse_parts(out), vec!["base".to_string(), "lid".to_string()]);
    }

    #[test]
    fn slugify_handles_chinese_and_punctuation() {
        let s = slugify_prompt("一个 5 孔安装法兰盘！");
        assert!(s.contains("一个"), "{}", s);
        assert!(!s.contains('！'), "{}", s);
        assert_eq!(slugify_prompt("!!!"), "model");
    }

    #[test]
    fn jolteon_commit_is_pinned_sha() {
        assert_eq!(JOLTEON_REV.len(), 40);
        assert!(JOLTEON_REV.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
