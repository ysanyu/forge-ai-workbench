//! 原生菜单栏（中文）。
//!
//! Tauri 不给菜单时会挂上系统默认菜单：标题是 File / Edit / View / Window / Help，
//! 菜单项也全是英文（macOS 的窗口菜单项由 AppKit 就地生成，跟着进程本地化走，
//! dev 模式跑的是裸二进制、没有中文 .lproj，所以永远是英文）。
//! 这里整份菜单自己建：标题与菜单项都写中文，标准项（撤销/复制/粘贴/最小化…）
//! 用 PredefinedMenuItem 保留系统的原生行为，只是把文案换成中文。
//!
//! 业务动作（切页签、主题、新建项目…）不在这层做，统一 emit 一个 `menu` 事件，
//! 由前端 `handleMenuAction` 分发——菜单项和按钮点的是同一套逻辑。

use tauri::menu::{MenuBuilder, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Wry};

/// 菜单项 id → 前端动作名。两边共用同一套字符串，避免一处改名另一处失联。
pub const MENU_EVENT: &str = "forge://menu";

fn item(app: &AppHandle<Wry>, id: &str, text: &str, acc: Option<&str>) -> tauri::Result<MenuItem<Wry>> {
    MenuItem::with_id(app, id, text, true, acc)
}

/// 建菜单并挂到应用上。只在 setup 里调用一次。
pub fn install(app: &AppHandle<Wry>) -> tauri::Result<()> {
    // macOS 的第一项是「应用菜单」，AppKit 会把标题换成进程名，内容归我们填。
    let app_menu = Submenu::with_items(
        app,
        "Forge",
        true,
        &[
            &item(app, "check-update", "检查更新…", None)?,
            &item(app, "about", "关于 Forge", None)?,
            &item(app, "settings", "设置…", Some("CmdOrCtrl+,"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, Some("隐藏 Forge"))?,
            &PredefinedMenuItem::hide_others(app, Some("隐藏其他应用"))?,
            &PredefinedMenuItem::show_all(app, Some("显示全部"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::quit(app, Some("退出 Forge"))?,
        ],
    )?;

    let file_menu = Submenu::with_items(
        app,
        "文件",
        true,
        &[
            &item(app, "new-project", "新建项目", Some("CmdOrCtrl+N"))?,
            &item(app, "import-project", "导入已有项目", Some("CmdOrCtrl+Shift+O"))?,
            &PredefinedMenuItem::separator(app)?,
            &item(app, "record-toggle", "开始 / 停止录制", Some("CmdOrCtrl+Shift+R"))?,
            &PredefinedMenuItem::separator(app)?,
            &item(app, "close-window", "关闭窗口", Some("CmdOrCtrl+W"))?,
        ],
    )?;

    // 标准编辑项必须用 PredefinedMenuItem：它们绑定的是系统的 undo/copy/paste 响应链，
    // 自己造 MenuItem 输入框里就复制粘贴不了了，只能改文案。
    let edit_menu = Submenu::with_items(
        app,
        "编辑",
        true,
        &[
            &PredefinedMenuItem::undo(app, Some("撤销"))?,
            &PredefinedMenuItem::redo(app, Some("重做"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, Some("剪切"))?,
            &PredefinedMenuItem::copy(app, Some("复制"))?,
            &PredefinedMenuItem::paste(app, Some("粘贴"))?,
            &PredefinedMenuItem::select_all(app, Some("全选"))?,
        ],
    )?;

    let theme_menu = Submenu::with_items(
        app,
        "外观",
        true,
        &[
            &item(app, "theme-system", "跟随系统", None)?,
            &item(app, "theme-light", "浅色", None)?,
            &item(app, "theme-dark", "深色", None)?,
        ],
    )?;

    let view_menu = Submenu::with_items(
        app,
        "视图",
        true,
        &[
            &item(app, "tab-chat", "对话", Some("CmdOrCtrl+1"))?,
            &item(app, "tab-proto", "原型", Some("CmdOrCtrl+2"))?,
            &item(app, "tab-ui", "UI 设计", Some("CmdOrCtrl+3"))?,
            &item(app, "tab-code", "代码", Some("CmdOrCtrl+4"))?,
            &item(app, "tab-bugs", "缺陷", Some("CmdOrCtrl+5"))?,
            &item(app, "tab-logs", "日志", Some("CmdOrCtrl+6"))?,
            &PredefinedMenuItem::separator(app)?,
            &theme_menu,
            &PredefinedMenuItem::separator(app)?,
            &item(app, "reload", "刷新界面", Some("CmdOrCtrl+R"))?,
            &item(app, "devtools", "开发者工具", Some("Alt+CmdOrCtrl+I"))?,
            &PredefinedMenuItem::fullscreen(app, Some("全屏"))?,
        ],
    )?;

    let window_menu = Submenu::with_items(
        app,
        "窗口",
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some("最小化"))?,
            &PredefinedMenuItem::maximize(app, Some("缩放"))?,
            &PredefinedMenuItem::separator(app)?,
            &item(app, "close-window-2", "关闭窗口", None)?,
        ],
    )?;

    let help_menu = Submenu::with_items(
        app,
        "帮助",
        true,
        &[
            &item(app, "shortcuts", "快捷键说明", None)?,
            &item(app, "check-update", "检查更新…", None)?,
            &item(app, "about", "关于 Forge", None)?,
        ],
    )?;

    let menu = MenuBuilder::new(app)
        .items(&[
            &app_menu,
            &file_menu,
            &edit_menu,
            &view_menu,
            &window_menu,
            &help_menu,
        ])
        .build()?;

    app.set_menu(menu)?;
    Ok(())
}

/// 菜单事件统一出口：能自己做的就地做（刷新/开发者工具/关窗），
/// 其余交给前端——前端掌握页面状态，Rust 侧不该知道当前在哪个页签。
fn show_main(app: &AppHandle<Wry>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn on_event(app: &AppHandle<Wry>, id: &str) {
    match id {
        // 状态栏工具：常用工作入口（先显示主窗口再通知前端打开对应界面）
        "tray-show-window" => show_main(app),
        "tray-quit" => {
            show_main(app);
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.close();
            }
        }
        "tray-record-toggle" => {
            show_main(app);
            let _ = app.emit(MENU_EVENT, "record-toggle");
        }
        "tray-new-project" => {
            show_main(app);
            let _ = app.emit(MENU_EVENT, "new-project");
        }
        "tray-import-project" => {
            show_main(app);
            let _ = app.emit(MENU_EVENT, "import-project");
        }
        "tray-open-toolbox" => {
            show_main(app);
            let _ = app.emit(MENU_EVENT, "open-toolbox");
        }
        "tray-check-update" => {
            show_main(app);
            let _ = app.emit(MENU_EVENT, "check-update");
        }
        id @ ("tool-video" | "tool-blender" | "tool-sculta" | "tool-creator" | "tool-radar") => {
            show_main(app);
            let _ = app.emit(MENU_EVENT, id);
        }
        "reload" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.eval("location.reload()");
            }
        }
        "devtools" => {
            if let Some(w) = app.get_webview_window("main") {
                w.open_devtools();
            }
        }
        "close-window" | "close-window-2" => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.close();
            }
        }
        other => {
            // 交给前端：页签、主题、新建/导入、设置、关于、快捷键
            let _ = app.emit(MENU_EVENT, other);
        }
    }
}
