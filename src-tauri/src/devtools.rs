//! 唤醒本机开发者工具：
//!
//! - 小程序：用微信开发者工具 CLI 打开项目里的 `miniprogram/`；
//! - uni-app：打开 HBuilderX 并载入 `uniapp/`，同时把用户选的运行平台传下去。
//!
//! HBuilderX 的 CLI 只有打开项目的能力，没有「运行到某个平台」的命令行入口
//! （本机客户端里也只暴露了 project open/close/list），所以这里负责把项目打开，
//! 并给出对应平台的菜单指引；平台选择仍然会记录并显示在结果与日志里。

use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchResult {
    pub tool: String,
    pub target: String,
    pub platform: String,
    pub platform_label: String,
    pub path: String,
    pub note: String,
}

const WECHAT_HINT: &str = "请确认已在微信开发者工具「设置 → 安全设置」中开启服务端口，或手动打开开发者工具导入 miniprogram 目录";
const HBUILDERX_HINT: &str = "请确认已安装 HBuilderX，并在「设置 → 开发者工具」中重新检测路径";

/// uni-app 可选运行平台；未知值回落到 H5（和 HBuilderX 的常用默认一致）。
pub fn normalize_uniapp_platform(platform: Option<&str>) -> (&'static str, &'static str) {
    match platform.map(str::trim).unwrap_or("") {
        "mp-weixin" => ("mp-weixin", "微信小程序"),
        "mp-alipay" => ("mp-alipay", "支付宝小程序"),
        "mp-toutiao" => ("mp-toutiao", "抖音小程序"),
        "mp-baidu" => ("mp-baidu", "百度小程序"),
        "h5" => ("h5", "H5 浏览器"),
        "app-android" => ("app-android", "Android 真机 / 模拟器"),
        "app-ios" => ("app-ios", "iOS 真机 / 模拟器"),
        _ => ("h5", "H5 浏览器"),
    }
}

fn hbuilderx_run_hint(platform: &str) -> &'static str {
    match platform {
        "h5" => "在 HBuilderX 中点击「运行 → 运行到浏览器」",
        "app-android" | "app-ios" => "在 HBuilderX 中点击「运行 → 运行到手机或模拟器」",
        _ => "在 HBuilderX 中点击「运行 → 运行到小程序模拟器」",
    }
}

/// 从用户填写的路径解析出微信开发者工具 CLI。
fn resolve_wechat_cli_from(raw: &Path) -> Option<PathBuf> {
    if raw.is_dir() {
        let cands = [
            raw.join("Contents/MacOS/cli"),
            raw.join("cli.bat"),
            raw.join("cli.exe"),
            raw.join("cli"),
        ];
        return cands.into_iter().find(|p| p.is_file());
    }
    if raw.is_file() {
        let name = raw
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(name.as_str(), "cli" | "cli.bat" | "cli.exe") {
            return Some(raw.to_path_buf());
        }
        // 用户选到 .app 内的主程序时，尝试同目录下的 cli。
        if let Some(dir) = raw.parent() {
            for name in ["cli", "cli.bat", "cli.exe"] {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

fn resolve_wechat_cli(configured: Option<&str>) -> Result<PathBuf, String> {
    let mut configured_err = None;
    if let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.exists() {
            if let Some(cli) = resolve_wechat_cli_from(&p) {
                return Ok(cli);
            }
            configured_err = Some(format!("配置的微信开发者工具路径无法识别：{}", raw));
        } else {
            configured_err = Some(format!("配置的微信开发者工具路径不存在：{}", raw));
        }
    }
    if let Some(detected) = crate::config::detect_wechat_devtools() {
        if let Some(cli) = resolve_wechat_cli_from(&PathBuf::from(&detected)) {
            return Ok(cli);
        }
    }
    Err(configured_err.unwrap_or_else(|| {
        "未找到微信开发者工具：请在「设置 → 开发者工具」或新建项目时填写路径（可点「自动检测」）"
            .to_string()
    }))
}

fn resolve_hbuilderx(configured: Option<&str>) -> Result<PathBuf, String> {
    let mut configured_err = None;
    if let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.exists() {
            return Ok(p);
        }
        configured_err = Some(format!("配置的 HBuilderX 路径不存在：{}", raw));
    }
    if let Some(detected) = crate::config::detect_hbuilderx() {
        let p = PathBuf::from(detected);
        if p.exists() {
            return Ok(p);
        }
    }
    Err(configured_err.unwrap_or_else(|| {
        "未找到 HBuilderX：请在「设置 → 开发者工具」或新建项目时填写路径（可点「自动检测」）".to_string()
    }))
}

/// 从可执行文件或 .app 路径往上找 macOS 应用包。
pub fn find_mac_app_bundle(p: &Path) -> Option<PathBuf> {
    let mut cur = if p.is_dir() { Some(p) } else { p.parent() };
    while let Some(c) = cur {
        if c.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("app"))
            .unwrap_or(false)
        {
            return Some(c.to_path_buf());
        }
        cur = c.parent();
    }
    None
}

struct CommandSpec {
    program: PathBuf,
    args: Vec<String>,
    note: String,
    hint: String,
}

fn build_wechat_command(cli: &Path, target: &Path) -> CommandSpec {
    let target_s = target.to_string_lossy().to_string();
    let name = cli
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let (program, args) = if cfg!(windows) && (name.ends_with(".bat") || name.ends_with(".cmd")) {
        (
            PathBuf::from("cmd"),
            vec![
                "/C".to_string(),
                cli.to_string_lossy().to_string(),
                "open".to_string(),
                "--project".to_string(),
                target_s,
            ],
        )
    } else {
        (
            cli.to_path_buf(),
            vec!["open".to_string(), "--project".to_string(), target_s],
        )
    };
    CommandSpec {
        program,
        args,
        note: "已打开微信开发者工具（项目：miniprogram/）".to_string(),
        hint: WECHAT_HINT.to_string(),
    }
}

fn build_hbuilderx_command(tool: &Path, target: &Path, platform: &str) -> Result<CommandSpec, String> {
    let (plat, label) = normalize_uniapp_platform(Some(platform));
    let note = format!(
        "已打开 HBuilderX（项目：uniapp/，目标平台：{}）。{}",
        label,
        hbuilderx_run_hint(plat)
    );
    let target_s = target.to_string_lossy().to_string();

    #[cfg(target_os = "macos")]
    {
        if let Some(app) = find_mac_app_bundle(tool) {
            return Ok(CommandSpec {
                program: PathBuf::from("/usr/bin/open"),
                args: vec![
                    "-a".to_string(),
                    app.to_string_lossy().to_string(),
                    target_s,
                ],
                note,
                hint: HBUILDERX_HINT.to_string(),
            });
        }
    }

    let name = tool
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let (program, args) = if name == "cli" || name == "cli.exe" {
        (tool.to_path_buf(), vec!["open".to_string(), target_s])
    } else if name == "cli.bat" || name == "cli.cmd" {
        (
            PathBuf::from("cmd"),
            vec![
                "/C".to_string(),
                tool.to_string_lossy().to_string(),
                "open".to_string(),
                target_s,
            ],
        )
    } else {
        (tool.to_path_buf(), vec![target_s])
    };
    Ok(CommandSpec {
        program,
        args,
        note,
        hint: HBUILDERX_HINT.to_string(),
    })
}

/// 拉起命令并短等一会儿捕获「立刻失败」（例如路径不对 / 服务端口没开）。
/// 进程仍然在跑说明已经成功唤起，交给后台线程收尸，不阻塞界面。
fn run_spec(spec: CommandSpec, tool_name: &str) -> Result<(), String> {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动{}失败: {}", tool_name, e))?;
    let deadline = Instant::now() + Duration::from_millis(1800);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut err_text = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    let _ = stderr.read_to_string(&mut err_text);
                }
                if status.success() {
                    return Ok(());
                }
                let detail = err_text.trim();
                let msg = if detail.is_empty() {
                    format!("{}打开失败（退出码 {}）", tool_name, status.code().unwrap_or(-1))
                } else {
                    format!("{}打开失败：{}", tool_name, detail)
                };
                return Err(format!("{}；{}", msg, spec.hint));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("等待{}启动失败: {}", tool_name, e)),
        }
    }
}

pub fn launch(
    project_dir: &Path,
    kind: &str,
    platform: Option<&str>,
    configured_tool: Option<&str>,
) -> Result<LaunchResult, String> {
    if !project_dir.is_dir() {
        return Err("项目目录不存在，无法打开开发者工具".to_string());
    }
    match kind {
        "miniprogram" => {
            let target = project_dir.join("miniprogram");
            if !target.is_dir() {
                return Err(
                    "项目里没有 miniprogram/ 目录，请先生成小程序代码或重新生成项目".to_string(),
                );
            }
            let cli = resolve_wechat_cli(configured_tool)?;
            let spec = build_wechat_command(&cli, &target);
            let note = spec.note.clone();
            run_spec(spec, "微信开发者工具")?;
            Ok(LaunchResult {
                tool: "wechat-devtools".to_string(),
                target: "miniprogram".to_string(),
                platform: String::new(),
                platform_label: "微信开发者工具".to_string(),
                path: cli.to_string_lossy().to_string(),
                note,
            })
        }
        "uniapp" => {
            let target = project_dir.join("uniapp");
            if !target.is_dir() {
                return Err(
                    "项目里没有 uniapp/ 目录，请先生成 uni-app 代码或重新生成项目".to_string(),
                );
            }
            let (plat, label) = normalize_uniapp_platform(platform);
            let tool = resolve_hbuilderx(configured_tool)?;
            let spec = build_hbuilderx_command(&tool, &target, plat)?;
            let note = spec.note.clone();
            run_spec(spec, "HBuilderX")?;
            Ok(LaunchResult {
                tool: "hbuilderx".to_string(),
                target: "uniapp".to_string(),
                platform: plat.to_string(),
                platform_label: label.to_string(),
                path: tool.to_string_lossy().to_string(),
                note,
            })
        }
        _ => Err("当前项目类型不需要唤醒开发者工具；PC / 移动端项目请直接一键启动".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-devtools-{}-{}", name, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn platform_labels_cover_common_targets() {
        assert_eq!(normalize_uniapp_platform(Some("mp-weixin")).1, "微信小程序");
        assert_eq!(normalize_uniapp_platform(Some("h5")).1, "H5 浏览器");
        assert_eq!(normalize_uniapp_platform(Some("app-android")).1, "Android 真机 / 模拟器");
        assert_eq!(normalize_uniapp_platform(Some("app-ios")).1, "iOS 真机 / 模拟器");
        assert_eq!(normalize_uniapp_platform(Some("unknown")).0, "h5");
        assert_eq!(normalize_uniapp_platform(None).0, "h5");
    }

    #[test]
    fn wechat_cli_resolves_from_app_bundle_or_cli_file() {
        let dir = tmp("wechat");
        let cli = dir.join("wechatwebdevtools.app/Contents/MacOS/cli");
        fs::create_dir_all(cli.parent().unwrap()).unwrap();
        fs::write(&cli, b"#!/bin/sh\n").unwrap();
        assert_eq!(
            resolve_wechat_cli_from(&dir.join("wechatwebdevtools.app")),
            Some(cli.clone())
        );
        assert_eq!(resolve_wechat_cli_from(&cli), Some(cli.clone()));
        // 选到主程序时找同目录 cli
        let main = cli.parent().unwrap().join("wechatwebdevtools");
        fs::write(&main, b"bin").unwrap();
        assert_eq!(resolve_wechat_cli_from(&main), Some(cli));
        // 无关文件不硬认
        let other = dir.join("README.md");
        fs::write(&other, b"x").unwrap();
        assert_eq!(resolve_wechat_cli_from(&other), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mac_app_bundle_is_found_from_cli_path() {
        let dir = tmp("hbuilder");
        let cli = dir.join("HBuilderX.app/Contents/MacOS/cli");
        fs::create_dir_all(cli.parent().unwrap()).unwrap();
        fs::write(&cli, b"#!/bin/sh\n").unwrap();
        assert_eq!(
            find_mac_app_bundle(&cli),
            Some(dir.join("HBuilderX.app"))
        );
        assert_eq!(
            find_mac_app_bundle(&dir.join("HBuilderX.app")),
            Some(dir.join("HBuilderX.app"))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn launch_rejects_wrong_kind_or_missing_target() {
        let dir = tmp("launch");
        let err = launch(&dir, "pc", None, None).unwrap_err();
        assert!(err.contains("不需要唤醒开发者工具"), "{}", err);
        let err = launch(&dir, "miniprogram", None, None).unwrap_err();
        assert!(err.contains("没有 miniprogram/ 目录"), "{}", err);
        let err = launch(&dir, "uniapp", Some("mp-weixin"), None).unwrap_err();
        assert!(err.contains("没有 uniapp/ 目录"), "{}", err);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hbuilderx_note_mentions_selected_platform_and_menu_hint() {
        let dir = tmp("hbnote");
        let target = dir.join("uniapp");
        fs::create_dir_all(&target).unwrap();
        let tool = dir.join("HBuilderX.app");
        fs::create_dir_all(&tool).unwrap();
        let spec = build_hbuilderx_command(&tool, &target, "mp-weixin").unwrap();
        assert!(spec.note.contains("微信小程序"), "{}", spec.note);
        assert!(spec.note.contains("运行到小程序模拟器"), "{}", spec.note);
        let spec = build_hbuilderx_command(&tool, &target, "h5").unwrap();
        assert!(spec.note.contains("H5 浏览器"), "{}", spec.note);
        assert!(spec.note.contains("运行到浏览器"), "{}", spec.note);
        fs::remove_dir_all(dir).unwrap();
    }
}
