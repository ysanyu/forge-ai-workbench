mod architect;
mod blender_tool;
mod sculta_tool;
mod radar_tool;
mod self_upgrade;
mod status_bar;
mod creator_tool;
mod builtin_skills;
mod busy;
mod canvas;
mod code;
mod chat_history;
mod claude_runner;
mod commands;
mod config;
mod context;
mod design_presets;
mod design_review;
mod diagnostics;
mod verification;
mod tasks;
mod ui_audit;
mod devtools;
mod doctor;
mod generator;
mod hook_recipes;
mod game_assets;
mod import;
mod installer;
mod logger;
mod mcp_probe;
mod memory_skill;
mod menu;
mod path_ext;
mod preview;
mod prototype;
mod recording;
mod spec;
mod tapd;
mod terminal;
mod ui_design;
mod update;
mod upgrade_lock;
mod verify;
mod video_tool;

use logger::Logger;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // GUI 应用从 Finder / Dock 启动时只拿到系统 PATH，shell 里的 ~/.local/bin、
    // ~/.npm-global/bin、Homebrew、nvm 全都不可见——CLI 明明装了却被报「未安装」。
    // 必须在任何 which::which 调用之前补全。
    path_ext::extend_process_path();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // 统一工具任务事件通道 + 取消回收：启动时清理上次异常退出遗留的进行中状态
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        // 应用内更新：下载 → 校验签名 → 替换 → 重启，全部由插件完成
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(Logger::new())
        // 菜单项一律走这里：自己能做到就地做掉，剩下的转给前端
        .on_menu_event(|app, event| menu::on_event(app, event.id().as_ref()))
        // 关窗前拦一次：还有对话/解析在跑时不能直接退出（会留下后台进程继续烧 token）
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if busy::should_block_exit() {
                    api.prevent_close();
                    let list = busy::global().snapshot();
                    let _ = tauri::Emitter::emit(window, "forge://quit-request", &list);
                }
            }
        })
        .setup(|app| {
            // 初始化日志目录（固定在应用日志目录，不再跟随项目总目录）
            let logger = app.state::<Logger>();
            if let Ok(log_dir) = app.path().app_log_dir() {
                logger.set_dir(log_dir);
            }
            logger.log("INFO", "app", "Forge 启动");
            // 覆盖 Tauri 的默认英文菜单（File / Edit / View / Window / Help）
            if let Err(e) = menu::install(app.handle()) {
                logger.log("WARN", "app", &format!("中文菜单创建失败，回落到默认菜单: {}", e));
            }
            if let Err(e) = status_bar::install(app.handle()) {
                logger.log("WARN", "app", &format!("状态栏工具创建失败: {}", e));
            }
            // 自升级 + 本地洞察（bug 收集 / 优秀轮子沉淀）：恢复状态并启动后台线程；全程仅本机
            self_upgrade::init(app.handle().clone());
            // 工具任务注册表：加载持久化状态，回收上次异常退出遗留的 running 任务
            tasks::init(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::plan_architecture,
            commands::generate_project,
            commands::detect_project,
            commands::import_project,
            commands::bind_project_tapd,
            commands::analyze_project,
            commands::project_specs,
            commands::list_projects,
            commands::select_project,
            commands::get_project_meta,
            commands::load_canvas,
            commands::save_canvas,
            commands::export_prototype,
            commands::prototype_state,
            commands::prototype_clues,
            commands::prototype_tags,
            commands::prototype_tags_save,
            commands::prototype_skeleton_state,
            commands::prototype_skeleton_save,
            commands::read_prototype_html,
            commands::prototype_versions,
            commands::read_prototype_version,
            commands::restore_prototype_version,
            commands::clear_prototype,
            commands::import_prototype,
            commands::prototype_replicate,
            commands::prototype_edit,
            commands::prototype_page_task,
            commands::prototype_create_brief,
            commands::game_design_read,
            commands::game_design_save,
            commands::game_assets_state,
            commands::game_assets_import,
            commands::game_assets_save_meta,
            commands::product_spec_read,
            commands::product_spec_save,
            commands::verify_project,
            commands::verify_project_fix,
            commands::rename_project,
            commands::pin_project,
            commands::remove_project,
            commands::ui_state,
            commands::ui_preview_start,
            commands::ui_preview_stop,
            commands::ui_read_analysis,
            commands::ui_pages,
            commands::ui_page_image,
            commands::ui_page_design,
            commands::ui_save_page_image,
            commands::ui_page_task,
            commands::ui_clear,
            commands::ui_save_credentials,
            commands::ui_analyze,
            commands::prototype_to_ui,
            commands::ui_redesign,
            commands::ui_replicate,
            commands::chat,
            commands::code_tree,
            commands::code_read,
            commands::code_write,
            commands::code_create,
            commands::code_rename,
            commands::code_delete,
            commands::code_reveal,
            commands::terminal_open,
            commands::terminal_input,
            commands::terminal_exec,
            commands::terminal_stop,
            commands::terminal_run_plan,
            commands::launch_developer_tools,
            commands::recording_permission,
            commands::open_screen_recording_settings,
            commands::recording_default_dir,
            commands::recording_countdown,
            commands::recording_countdown_cancel,
            commands::recording_countdown_status,
            commands::recording_start,
            commands::recording_stop,
            commands::recording_save,
            commands::tray_set_recording,
            commands::show_main_window,
            commands::code_git_info,
            commands::code_preflight,
            commands::code_git_push,
            commands::code_review,
            commands::code_fix,
            commands::code_review_reports,
            commands::code_review_report_read,
            commands::stop_task,
            commands::chat_history_load,
            commands::chat_history_append,
            commands::chat_history_clear,
            commands::save_paste_image,
            commands::get_logs,
            commands::clear_logs,
            commands::open_path,
            commands::open_external,
            commands::update_settings,
            commands::detect_developer_tools,
            commands::credential_test,
            commands::claude_status,
            commands::install_claude,
            commands::tapd_save_config,
            commands::tapd_projects,
            commands::tapd_bugs,
            commands::tapd_bug_detail,
            commands::tapd_save_filter,
            commands::tapd_fix_bug,
            commands::busy_state,
            commands::app_version,
            commands::check_update,
            commands::prepare_update,
            commands::install_update,
            commands::quit_app,
            commands::video_tool_state,
            commands::video_tool_save_config,
            commands::video_parse,
            commands::video_export,
            commands::video_history,
            commands::video_history_detail,
            commands::video_history_parse,
            commands::video_thumbnail,
            commands::blender_tool_state,
            commands::blender_history,
            commands::blender_generate,
            commands::blender_thumbnail,
            commands::blender_preview,
            commands::blender_live_artifacts,
            commands::blender_live_image,
            commands::sculta_tool_state,
            commands::sculta_install_engines,
            commands::sculta_history,
            commands::sculta_generate,
            commands::sculta_preview,
            commands::radar_tool_state,
            commands::radar_search,
            commands::radar_history,
            commands::radar_report,
            commands::self_upgrade_state,
            commands::upgrade_status,
            commands::upgrade_cancel,
            commands::upgrade_queue_restart,
            commands::upgrade_force_restart,
            commands::hook_recipes_recommend,
            commands::hook_recipes_preview,
            commands::hook_recipes_apply,
            commands::hook_recipes_rollback,
            commands::self_upgrade_set_enabled,
            commands::self_upgrade_sniff_now,
            commands::self_upgrade_confirm,
            commands::self_upgrade_dismiss,
            commands::self_upgrade_install_update,
            commands::self_upgrade_logs,
            commands::self_upgrade_log_read,
            commands::self_upgrade_todos,
            commands::self_upgrade_todo_toggle,
            commands::self_upgrade_todo_start,
            commands::self_upgrade_todo_retry,
            commands::self_upgrade_retry_log,
            commands::local_insights_state,
            commands::local_insights_set,
            commands::local_record_bug,
            commands::creator_tool_state,
            commands::creator_douyin_login,
            commands::creator_douyin_install,
            commands::creator_history,
            commands::creator_analyze,
            commands::creator_report,
            commands::run_verification,
            commands::acceptance_check_detail,
            commands::acceptance_last_report,
            commands::acceptance_gate,
            commands::ui_audit_fix_prompt,
            commands::estimate_context,
            commands::generate_context_summary,
            commands::context_summary_read,
            commands::context_summary_save,
            commands::context_summary_clear,
            commands::generate_project_brief,
            commands::project_brief_read,
            commands::project_brief_save,
            commands::project_brief_clear,
            commands::task_list,
            commands::task_cancel,
            commands::task_progress,
            commands::task_diagnostic,
            commands::task_clear_history,
            commands::task_remove,
            commands::task_events,
            commands::export_diagnostics,
            commands::verify_failure_snapshot,
            commands::verify_save_failure_snapshot,
            commands::verify_attach_failure_context,
            commands::verify_clear_failure_snapshot,
            commands::run_design_review,
            commands::design_review_tracks,
            commands::inspect_design_review,
            commands::save_design_review,
            commands::load_design_review,
            commands::design_review_fix_prompt,
            commands::recheck_design_review_category,
            commands::video_subtitle_generate,
            commands::video_subtitle_save,
            commands::video_detect_silence,
            commands::video_timeline_preview,
            commands::video_cut_export,
            commands::design_presets_list,
            commands::design_presets_save_custom,
            commands::design_presets_delete_custom,
            commands::design_preset_prompt,
            commands::check_design_presets,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    // app.exit(0) 会带着 code 进来（用户已确认），这里只拦「无 code」的退出请求：
    // 例如 ⌘Q / 菜单退出，此时同样要先问一句。
    app.run(|_app, event| {
        // 退出前收掉 UI 页启动的 dev server，别在后台留 vite
        if let tauri::RunEvent::Exit = event {
            preview::stop_all();
            terminal::stop_all();
            recording::stop_all();
        }
        if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() && busy::should_block_exit() {
                api.prevent_exit();
                let list = busy::global().snapshot();
                if let Some(w) = _app.get_webview_window("main") {
                    let _ = tauri::Emitter::emit(&w, "forge://quit-request", &list);
                }
            }
        }
    });
}
