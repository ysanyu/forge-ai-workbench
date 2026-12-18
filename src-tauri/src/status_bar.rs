//! 系统状态栏工具（macOS 菜单栏 / Windows 系统托盘）。
//!
//! 把常用工作放到状态栏：录制开关与计时、新建 / 导入项目、工具库快捷入口、
//! 显示主窗口、检查更新、退出。录制状态由前端通过 `tray_set_recording` 同步，
//! 这里负责更新状态栏图标、标题（macOS 显示 `● 00:12`）、提示与菜单文案。

use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{MenuBuilder, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub const TRAY_ID: &str = "forge-status-bar";
/// 全局录制快捷键默认值（macOS ⌘⌥R / Windows Ctrl+Alt+R）。
pub const DEFAULT_RECORDING_SHORTCUT: &str = "CommandOrControl+Alt+R";

pub struct StatusBar {
    tray: TrayIcon<Wry>,
    status_item: MenuItem<Wry>,
    record_item: MenuItem<Wry>,
    recording: AtomicBool,
    shortcut: Mutex<Option<Shortcut>>,
}

fn tray_icon_image(recording: bool) -> Image<'static> {
    let (w, h) = (32u32, 32u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let color = if recording { (255u8, 92u8, 92u8) } else { (91u8, 140u8, 255u8) };

    let dist_seg = |px: f32, py: f32, a: (f32, f32), b: (f32, f32)| -> f32 {
        let vx = b.0 - a.0;
        let vy = b.1 - a.1;
        let wx = px - a.0;
        let wy = py - a.1;
        let len2 = (vx * vx + vy * vy).max(1e-6);
        let t = ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0);
        let cx = a.0 + t * vx;
        let cy = a.1 + t * vy;
        ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
    };

    let mut paint = |x: i32, y: i32, alpha: f32| {
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            return;
        }
        let a = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
        let idx = ((y as u32 * w + x as u32) * 4) as usize;
        if a > rgba[idx + 3] {
            rgba[idx] = color.0;
            rgba[idx + 1] = color.1;
            rgba[idx + 2] = color.2;
            rgba[idx + 3] = a;
        }
    };

    if recording {
        // 录音/录屏圆点：外环 + 实心圆
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let dx = x as f32 + 0.5 - 16.0;
                let dy = y as f32 + 0.5 - 16.0;
                let d = (dx * dx + dy * dy).sqrt();
                let ring = (1.6 - (d - 11.5).abs()).clamp(0.0, 1.0);
                let dot = if d <= 5.4 { 1.0 } else { (6.2 - d).clamp(0.0, 1.0) };
                let alpha = ring.max(dot);
                if alpha > 0.0 {
                    paint(x, y, alpha);
                }
            }
        }
    } else {
        // Forge 立方体轮廓（等距六边形 + 内部三条棱）
        let pts = [
            (16.0f32, 4.5f32),
            (27.0, 10.8),
            (27.0, 21.6),
            (16.0, 27.9),
            (5.0, 21.6),
            (5.0, 10.8),
        ];
        let center = (16.0f32, 16.2f32);
        let segs = [
            (pts[0], pts[1]),
            (pts[1], pts[2]),
            (pts[2], pts[3]),
            (pts[3], pts[4]),
            (pts[4], pts[5]),
            (pts[5], pts[0]),
            (pts[0], center),
            (center, pts[4]),
            (center, pts[2]),
        ];
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let mut best = f32::MAX;
                for (a, b) in segs {
                    let d = dist_seg(px, py, a, b);
                    if d < best {
                        best = d;
                    }
                }
                let alpha = (1.9 - best).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    paint(x, y, alpha);
                }
            }
        }
    }
    Image::new_owned(rgba, w, h)
}

/// 创建状态栏图标与菜单。只在 setup 里调用一次。
pub fn install(app: &AppHandle<Wry>) -> tauri::Result<()> {
    let status_item = MenuItem::with_id(app, "tray-status", "空闲 · 未在录制", false, None::<&str>)?;
    let record_item = MenuItem::with_id(app, "tray-record-toggle", "开始录制", true, None::<&str>)?;

    let tools_menu = Submenu::with_items(
        app,
        "工具库",
        true,
        &[
            &MenuItem::with_id(app, "tray-open-toolbox", "工具箱首页", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "tool-video", "短视频解析导出", true, None::<&str>)?,
            &MenuItem::with_id(app, "tool-blender", "Blender 3D 渲染", true, None::<&str>)?,
            &MenuItem::with_id(app, "tool-sculta", "Sculta 3D 工坊", true, None::<&str>)?,
            &MenuItem::with_id(app, "tool-creator", "UP 主作品解析", true, None::<&str>)?,
            &MenuItem::with_id(app, "tool-radar", "技能 / 工具嗅探", true, None::<&str>)?,
        ],
    )?;

    let menu = MenuBuilder::new(app)
        .items(&[
            &status_item,
            &record_item,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "tray-new-project", "新建项目…", true, None::<&str>)?,
            &MenuItem::with_id(app, "tray-import-project", "导入项目…", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &tools_menu,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "tray-show-window", "显示 Forge 窗口", true, None::<&str>)?,
            &MenuItem::with_id(app, "tray-check-update", "检查更新…", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "tray-quit", "退出 Forge", true, None::<&str>)?,
        ])
        .build()?;

    let tray = tauri::tray::TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(tray_icon_image(false))
        .tooltip("Forge 状态栏工具")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .build(app)?;

    app.manage(StatusBar {
        tray,
        status_item,
        record_item,
        recording: AtomicBool::new(false),
        shortcut: Mutex::new(None),
    });

    // 注册全局录制快捷键：配置里没有就用默认值；旧配置失效时回落默认值
    let configured = crate::config::load(app)
        .recording_shortcut
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RECORDING_SHORTCUT.to_string());
    if set_shortcut(app, &configured).is_err() {
        let _ = set_shortcut(app, DEFAULT_RECORDING_SHORTCUT);
    }
    Ok(())
}

fn bind_shortcut(app: &AppHandle<Wry>, shortcut: Shortcut) -> Result<(), String> {
    app.global_shortcut()
        .on_shortcut(shortcut, |app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let _ = app.emit(crate::menu::MENU_EVENT, "record-toggle");
            }
        })
        .map_err(|e| format!("注册录制快捷键失败（可能被其他应用占用）：{}", e))
}

/// 更换全局录制快捷键（空串恢复默认）。成功返回规范化后的 accelerator。
pub fn set_shortcut(app: &AppHandle<Wry>, accelerator: &str) -> Result<String, String> {
    let trimmed = accelerator.trim();
    let text = if trimmed.is_empty() { DEFAULT_RECORDING_SHORTCUT } else { trimmed };
    let parsed = Shortcut::from_str(text)
        .map_err(|e| format!("快捷键格式不正确（示例：CommandOrControl+Alt+R）：{}", e))?;
    let Some(state) = app.try_state::<StatusBar>() else {
        return Err("状态栏工具尚未初始化".to_string());
    };
    let old = state.shortcut.lock().ok().and_then(|mut g| g.take());
    if let Some(old_sc) = old.as_ref() {
        let _ = app.global_shortcut().unregister(old_sc.clone());
    }
    match bind_shortcut(app, parsed) {
        Ok(()) => {
            if let Ok(mut g) = state.shortcut.lock() {
                *g = Some(parsed);
            }
            Ok(parsed.into_string())
        }
        Err(e) => {
            if let Some(old_sc) = old {
                if bind_shortcut(app, old_sc.clone()).is_ok() {
                    if let Ok(mut g) = state.shortcut.lock() {
                        *g = Some(old_sc);
                    }
                }
            }
            Err(e)
        }
    }
}

/// 由前端同步录制状态（开始/停止 + 已录制时长）；增量更新菜单文案、图标与标题。
pub fn set_recording(app: &AppHandle<Wry>, active: bool, elapsed: &str, busy: bool) {
    let Some(state) = app.try_state::<StatusBar>() else {
        return;
    };
    let elapsed = elapsed.trim();
    let (status, record_label, title, tip) = if active {
        let e = if elapsed.is_empty() { "00:00" } else { elapsed };
        (
            format!("● 正在录制 {}", e),
            "停止录制".to_string(),
            Some(format!("● {}", e)),
            format!("Forge 状态栏工具 · 录制中 {}", e),
        )
    } else if busy {
        (
            "正在准备 / 停止录制…".to_string(),
            "处理中…".to_string(),
            None,
            "Forge 状态栏工具 · 处理中".to_string(),
        )
    } else {
        (
            "空闲 · 未在录制".to_string(),
            "开始录制".to_string(),
            None,
            "Forge 状态栏工具".to_string(),
        )
    };
    let _ = state.status_item.set_text(&status);
    let _ = state.record_item.set_text(&record_label);
    let _ = state.tray.set_title(title);
    let _ = state.tray.set_tooltip(Some(tip));
    let was = state.recording.swap(active, Ordering::SeqCst);
    if was != active {
        let _ = state.tray.set_icon_templated(Some(tray_icon_image(active)));
    }
}
