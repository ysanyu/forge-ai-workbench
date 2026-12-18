//! 高清录制本项目操作：录屏先落盘到项目 `.forge/recordings/`，停止后由前端弹保存位置选择。
//!
//! - macOS：调用系统 `/usr/sbin/screencapture -v -C -D 1`（原生视网膜画质 QuickTime `.mov`），
//!   停止时发送 SIGINT 让文件正常收尾；
//! - Windows：调用 ffmpeg（gdigrab 桌面采集 + H.264 高清 `.mp4`），停止时向 stdin 写 `q`；
//!   没有安装 ffmpeg 时给出可操作的提示。
//!
//! 录制文件是应用产物：临时文件只放在 `.forge/recordings/`，用户取消保存时保留在那里不丢。

use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
#[cfg(target_os = "macos")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
static SCREEN_PERMISSION_REQUESTED: AtomicBool = AtomicBool::new(false);

/// 前端据此识别「需要先授权屏幕录制」，弹出授权引导而不是普通报错。
pub const SCREEN_PERMISSION_MARKER: &str = "SCREEN_PERMISSION_REQUIRED:";

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// 当前是否已获得屏幕录制权限（非 macOS 不需要系统授权，恒为 true）。
pub fn screen_permission_granted() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe { CGPreflightScreenCaptureAccess() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// 请求屏幕录制权限：已授权直接 true；未授权时每个应用进程只触发一次系统授权提示。
pub fn request_screen_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        if unsafe { CGPreflightScreenCaptureAccess() } {
            return true;
        }
        if SCREEN_PERMISSION_REQUESTED.swap(true, Ordering::SeqCst) {
            return false;
        }
        unsafe { CGRequestScreenCaptureAccess() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionState {
    pub granted: bool,
    pub platform: String,
}

pub fn permission_state(request: bool) -> PermissionState {
    let granted = if request {
        request_screen_permission()
    } else {
        screen_permission_granted()
    };
    PermissionState {
        granted,
        platform: if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(windows) {
            "windows"
        } else {
            "other"
        }
        .to_string(),
    }
}

fn permission_error_message() -> String {
    format!(
        "{}需要系统屏幕录制权限：请点击「打开系统设置」，在「隐私与安全性 → 屏幕录制」中允许 Forge 后重试",
        SCREEN_PERMISSION_MARKER
    )
}

struct Active {
    child: Child,
    path: PathBuf,
    started_at: Instant,
}

static SESSIONS: OnceLock<Mutex<HashMap<String, Active>>> = OnceLock::new();

fn sessions() -> &'static Mutex<HashMap<String, Active>> {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingStopped {
    pub path: String,
    pub size: u64,
    pub duration_ms: u64,
}

pub fn recordings_dir(dir: &Path) -> PathBuf {
    dir.join(".forge/recordings")
}

fn key_of(dir: &Path) -> String {
    fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .to_string()
}

fn file_ext() -> &'static str {
    if cfg!(windows) { "mp4" } else { "mov" }
}

#[cfg(windows)]
fn find_ffmpeg() -> Result<PathBuf, String> {
    if let Ok(p) = which::which("ffmpeg") {
        return Ok(p);
    }
    crate::path_ext::candidate_paths("ffmpeg")
        .into_iter()
        .next()
        .ok_or_else(|| {
            "录制需要 ffmpeg：请先安装 ffmpeg（例如 winget install ffmpeg）后重试".to_string()
        })
}

/// 开始录制到指定项目目录（兼容旧调用：录到项目 `.forge/recordings/`）。
pub fn start(dir: &Path) -> Result<String, String> {
    if !dir.is_dir() {
        return Err("项目目录不存在，无法开始录制".to_string());
    }
    let out_dir = recordings_dir(dir);
    fs::create_dir_all(&out_dir).map_err(|e| format!("创建录制目录失败: {}", e))?;
    // 录制文件放在 .forge 下，确保不进版本库
    crate::generator::ensure_forge_ignored(dir);
    start_in(&out_dir, key_of(dir))
}

/// 全局录制（不绑定项目）：临时文件直接放到应用数据目录的录制目录里。
pub fn start_global(out_dir: &Path) -> Result<String, String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("创建录制目录失败: {}", e))?;
    start_in(out_dir, key_of(out_dir))
}

fn start_in(out_dir: &Path, key: String) -> Result<String, String> {
    if sessions()
        .lock()
        .map(|g| g.contains_key(&key))
        .unwrap_or(false)
    {
        return Err("已经在录制中，再点一次录制按钮即可停止".to_string());
    }
    if !screen_permission_granted() {
        return Err(permission_error_message());
    }

    let now = chrono::Local::now();
    let mut file = out_dir.join(format!("rec-{}.{}", now.format("%Y%m%d-%H%M%S"), file_ext()));
    let mut n = 1;
    while file.exists() {
        n += 1;
        file = out_dir.join(format!("rec-{}-{}.{}", now.format("%Y%m%d-%H%M%S"), n, file_ext()));
    }

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let exe = if Path::new("/usr/sbin/screencapture").is_file() {
            PathBuf::from("/usr/sbin/screencapture")
        } else {
            which::which("screencapture")
                .map_err(|_| "找不到系统 screencapture，无法录制屏幕".to_string())?
        };
        let mut c = Command::new(exe);
        // -v 录视频 / -C 带鼠标指针 / -D 1 主显示器
        c.args(["-v", "-C", "-D", "1"]).arg(&file);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let exe = find_ffmpeg()?;
        let mut c = Command::new(exe);
        c.args([
            "-y",
            "-f", "gdigrab",
            "-framerate", "30",
            "-i", "desktop",
            "-c:v", "libx264",
            "-preset", "veryfast",
            "-crf", "18",
            "-pix_fmt", "yuv420p",
        ])
        .arg(&file)
        .stdin(Stdio::piped());
        c
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (&out_dir, &file);
        return Err("当前平台暂不支持屏幕录制".to_string());
    }

    #[cfg(not(target_os = "windows"))]
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| format!("启动录制失败: {}", e))?;

    // 权限不足时 screencapture / ffmpeg 会立刻退出：稍等一下就能发现
    std::thread::sleep(Duration::from_millis(250));
    if let Ok(Some(status)) = child.try_wait() {
        let _ = fs::remove_file(&file);
        if !screen_permission_granted() {
            return Err(permission_error_message());
        }
        return Err(format!(
            "录制未能启动（进程提前退出 {}）；请确认系统已授予屏幕录制权限后重试",
            status
        ));
    }

    if let Ok(mut g) = sessions().lock() {
        g.insert(
            key,
            Active {
                child,
                path: file.clone(),
                started_at: Instant::now(),
            },
        );
    }
    Ok(file.to_string_lossy().to_string())
}

/// 停止录制并收尾文件，返回临时录制文件信息；随后前端弹保存位置选择。
pub fn stop(dir: &Path) -> Result<RecordingStopped, String> {
    stop_by_key(&key_of(dir))
}

/// 停止全局录制。
pub fn stop_global(out_dir: &Path) -> Result<RecordingStopped, String> {
    stop_by_key(&key_of(out_dir))
}

fn stop_by_key(key: &str) -> Result<RecordingStopped, String> {
    let active = sessions().lock().ok().and_then(|mut g| g.remove(key));
    let Some(mut a) = active else {
        return Err("当前没有正在进行的录制".to_string());
    };

    #[cfg(target_os = "windows")]
    {
        use std::io::Write;
        if let Some(mut si) = a.child.stdin.take() {
            let _ = si.write_all(b"q\n");
            let _ = si.flush();
        }
    }
    if cfg!(unix) {
        // 发 SIGINT 让 screencapture 正常收尾（直接 kill 可能写出不完整的 moov 原子）
        let _ = Command::new("kill")
            .args(["-INT", &a.child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match a.child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = a.child.kill();
                    let _ = a.child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(_) => break,
        }
    }

    let size = fs::metadata(&a.path).map(|m| m.len()).unwrap_or(0);
    if !a.path.is_file() || size == 0 {
        return Err(
            "录制文件没有生成成功；请确认系统已授予屏幕录制权限后重试".to_string(),
        );
    }
    Ok(RecordingStopped {
        path: a.path.to_string_lossy().to_string(),
        size,
        duration_ms: a.started_at.elapsed().as_millis() as u64,
    })
}

/// 把录制临时文件移动到用户选择的保存位置。
pub fn save_file(dir: &Path, src: &str, target: &str) -> Result<String, String> {
    save_file_in(&recordings_dir(dir), src, target, "录制源文件不在项目录制目录内，拒绝移动")
}

/// 把全局录制临时文件保存到用户选择的位置。
pub fn save_file_global(out_dir: &Path, src: &str, target: &str) -> Result<String, String> {
    save_file_in(out_dir, src, target, "录制源文件不在录制目录内，拒绝移动")
}

fn save_file_in(allowed_dir: &Path, src: &str, target: &str, outside_msg: &str) -> Result<String, String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("请选择录制视频的保存位置".to_string());
    }
    let target_path = PathBuf::from(target);
    if !target_path.is_absolute() {
        return Err("保存位置必须是绝对路径".to_string());
    }
    let src_path = PathBuf::from(src);
    let src_canon = fs::canonicalize(&src_path)
        .map_err(|_| "找不到录制临时文件（可能已被移走）".to_string())?;
    let rec_dir = fs::canonicalize(allowed_dir).unwrap_or_else(|_| allowed_dir.to_path_buf());
    if !src_canon.starts_with(&rec_dir) {
        return Err(outside_msg.to_string());
    }
    if src_canon == target_path {
        return Ok(target.to_string());
    }
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建保存目录失败: {}", e))?;
    }
    if fs::rename(&src_canon, &target_path).is_err() {
        // 跨分区 / Windows 目标已存在时回退：复制后删除临时文件
        fs::copy(&src_canon, &target_path).map_err(|e| format!("保存录制视频失败: {}", e))?;
        let _ = fs::remove_file(&src_canon);
    }
    Ok(target_path.to_string_lossy().to_string())
}

/// 应用退出时收掉所有仍在进行的录制，避免留下残缺文件或后台进程。
pub fn stop_all() {
    let keys: Vec<String> = sessions()
        .lock()
        .map(|g| g.keys().cloned().collect())
        .unwrap_or_default();
    for k in keys {
        let _ = stop_by_key(&k);
    }
}

/// 全局录制临时目录（不绑定项目）。
pub fn global_recordings_dir(app: &tauri::AppHandle) -> PathBuf {
    use tauri::Manager;
    app.path()
        .app_data_dir()
        .map(|d| d.join("recordings"))
        .unwrap_or_else(|_| std::env::temp_dir().join("forge-recordings"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-rec-{}-{}", name, uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".forge/recordings")).unwrap();
        dir
    }

    #[test]
    fn save_moves_temp_recording_into_chosen_target() {
        let dir = tmp("save");
        let src = recordings_dir(&dir).join("rec.mov");
        fs::write(&src, b"fake-mov-bytes").unwrap();
        let target = dir.join("output").join("我的录制.mov");
        let out = save_file(&dir, &src.to_string_lossy(), &target.to_string_lossy()).unwrap();
        assert_eq!(PathBuf::from(&out), target);
        assert!(target.is_file(), "目标文件应存在");
        assert!(!src.exists(), "移动后临时文件应清理");
        assert_eq!(fs::read(&target).unwrap(), b"fake-mov-bytes");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn save_rejects_source_outside_recordings_dir_and_relative_target() {
        let dir = tmp("reject");
        let outside = dir.join("prototype").join("index.html");
        fs::create_dir_all(outside.parent().unwrap()).unwrap();
        fs::write(&outside, "<html></html>").unwrap();
        let err = save_file(
            &dir,
            &outside.to_string_lossy(),
            &dir.join("out.mov").to_string_lossy(),
        )
        .unwrap_err();
        assert!(err.contains("录制目录"), "{}", err);

        let src = recordings_dir(&dir).join("rec.mov");
        fs::write(&src, b"x").unwrap();
        let err = save_file(&dir, &src.to_string_lossy(), "relative/out.mov").unwrap_err();
        assert!(err.contains("绝对路径"), "{}", err);
        assert!(src.is_file(), "校验失败不能动临时文件");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stop_without_active_session_is_human_readable() {
        let dir = tmp("stop");
        let err = stop(&dir).unwrap_err();
        assert!(err.contains("没有正在进行的录制"), "{}", err);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn permission_marker_and_state_are_well_formed() {
        assert!(SCREEN_PERMISSION_MARKER.ends_with(':'));
        let msg = permission_error_message();
        assert!(msg.starts_with(SCREEN_PERMISSION_MARKER), "{}", msg);
        assert!(msg.contains("屏幕录制"), "{}", msg);
        let st = permission_state(false);
        assert!(!st.platform.is_empty());
    }
}
