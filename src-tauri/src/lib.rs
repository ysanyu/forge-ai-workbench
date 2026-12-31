mod architect;
mod brief_docs;
mod cloud_deploy;
mod world_creator;
mod zero_anim;
mod combat_feel;
mod wardrobe;
mod wardrobe_hanfu;
mod wardrobe_h5;
mod makeup;
mod wardrobe_tunnel;
mod workbuddy_panel;
mod need_first;
mod artifact_manifest;
mod artifact_qa;
mod artifact_registry;
mod acceptance_evidence;
mod acceptance_gate;
mod acceptance_report;
mod acceptance_report_ex;
mod animation_gate;
mod blender_quality_gate;
mod blocker_review;
mod checklist;
mod checkpoint;
mod quality;
mod motion_gate;
mod motion_import_gate;
mod character_qa;
mod blender_tool;
mod sculta_tool;
mod radar_tool;
mod self_upgrade;
mod self_upgrade_state;
mod status_bar;
mod creator_tool;
mod interest_card;
mod interest_card_rules;
mod interest_card_studio;
mod builtin_skills;
mod recipes;
mod recovery_actions;
mod error_recovery;
mod busy;
mod canvas;
mod code;
mod chat_history;
mod claude_runner;
mod commands;
mod config;
mod context;
mod agent_gate;
mod design_presets;
mod design_review;
mod diagnostics;
mod disk_scan;
mod failure_snapshot;
mod verification;
mod tasks;
mod task_flight;
mod tool_task_protocol;
mod tool_task_error;
mod tool_contract;
mod ui_audit;
mod devtools;
mod doctor;
mod generator;
mod game_balance;
mod game_pose;
mod game_render;
mod game_skill;
mod game_visual;
mod game_physics;
mod game_platform;
mod game_ux;
mod motion_atlas;
mod game_special;
mod game_anim_demo;
mod game_asset_plan;
mod game_asset_library;
mod game_cutout;
mod hook_recipes;
mod jobs;
mod game_assets;
mod import;
mod import_preflight;
mod installer;
mod logger;
mod local_artifact;
mod mcp_probe;
mod memory_skill;
mod menu;
mod path_ext;
mod preview;
mod project_readiness;
mod prototype;
mod quality_report;
mod recording;
mod restart_flow;
mod spec;
mod state_guard;
mod tapd;
mod terminal;
mod ui_design;
mod ui_rule;
mod style_guard;
mod update;
mod upgrade_gate;
mod upgrade_lock;
mod upgrade_state;
mod verify;
mod video_tool;
mod whisper_transcribe;
mod beat_grid;
mod transcript_chapters;
mod transcript_export;
mod transcript_pack;
mod transcript_qa;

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
        // 小游戏美术资产本地预览协议：只放行已登记项目 .forge/game-asset-previews/ 下的图片，
        // data:text/html 预览 iframe 里相对路径会裂图，由这里提供可显示地址。
        .register_uri_scheme_protocol(game_asset_library::ASSET_PROTOCOL, |ctx, req| {
            let cfg = config::load(ctx.app_handle());
            let path = req.uri().path().to_string();
            let query = req.uri().query().map(|q| q.to_string());
            let range = req
                .headers()
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            let (status, mime, body, content_range, accept_ranges) =
                game_asset_library::asset_protocol_response_range(
                    &cfg.projects,
                    &path,
                    query.as_deref(),
                    range.as_deref(),
                );
            let mut builder = tauri::http::Response::builder()
                .status(status)
                .header("Content-Type", mime)
                .header("Access-Control-Allow-Origin", "*");
            if accept_ranges {
                builder = builder.header("Accept-Ranges", "bytes");
            }
            if let Some(cr) = content_range {
                builder = builder.header("Content-Range", cr);
            }
            builder
                .body(body)
                .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
        })
        .manage(Logger::new())
        // 菜单项一律走这里：自己能做到就地做掉，剩下的转给前端
        .on_menu_event(|app, event| menu::on_event(app, event.id().as_ref()))
        // 关窗前拦一次：还有对话/解析在跑时不能直接退出（会留下后台进程继续烧 token）
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // 录制倒计时是独立置顶小窗，它每轮自动关闭不应触发「还有任务没跑完」。
                // 只有主窗口的关闭请求才需要拦截退出。
                if window.label() != "main" {
                    return;
                }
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
            // 自升级单飞锁：先回收上次异常退出遗留的锁，再启动后台续心跳
            // （只在有活任务时写 lock.json），避免长任务被 TTL 误判卡死
            let _ = self_upgrade_state::cleanup_stale_on_start(app.handle());
            self_upgrade_state::spawn_heartbeat(app.handle().clone());
            // 工具任务注册表：加载持久化状态，回收上次异常退出遗留的 running 任务
            tasks::init(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::disk_scan_overview,
            commands::disk_delete_items,
            commands::plan_architecture,
            commands::read_brief_document,
            commands::generate_project,
            commands::distill_project_docs,
            commands::detect_project,
            commands::preflight_project_import,
            commands::scan_import_target,
            commands::preflight_diagnostic_text,
            commands::save_preflight_note,
            commands::save_preflight_json,
            commands::get_preflight_json,
            commands::get_preflight_note,
            commands::create_local_snapshot,
            commands::list_local_snapshots,
            commands::rollback_snapshot,
            commands::verify_import_result,
            commands::import_project,
            commands::check_project_readiness,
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
            commands::game_balance_read,
            commands::game_balance_save,
            commands::game_flow_state,
            commands::game_special_read,
            commands::game_special_mark,
            commands::game_special_attach_evidence,
            commands::game_special_set_genre,
            commands::game_special_fail_prompt,
            commands::game_action_code_check,
            commands::motion_atlas_list,
            commands::motion_atlas_state,
            commands::motion_atlas_set_refs,
            commands::game_action_code_fix_prompt,
            commands::asset_library_doubao_status,
            commands::asset_library_set_doubao,
            commands::asset_library_state,
            commands::asset_library_plan,
            commands::asset_library_regenerate_with_motion,
            commands::asset_library_set_style,
            commands::asset_library_generate,
            commands::asset_library_regenerate,
            commands::asset_library_save_asset,
            commands::asset_library_import_video,
            commands::asset_library_set_video,
            commands::asset_library_build_demo,
            commands::asset_library_remove_asset,
            commands::asset_library_confirm,
            commands::asset_library_confirm_ready,
            commands::asset_library_cutout_all,
            commands::minigame_onestop_run,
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
            commands::open_local_artifact,
            commands::reveal_artifact_parent,
            commands::reveal_in_finder,
            commands::rescan_local_artifact,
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
            commands::animation_gate_state,
            commands::animation_gate_check,
            commands::animation_gate_export,
            commands::run_blender_quality_gate,
            commands::animation_gate_recipe,
            commands::animation_gate_report_html,
            commands::blocker_report_summary,
            commands::blocker_result_summary,
            commands::blocker_mark_handled,
            commands::blocker_open_evidence,
            commands::blocker_evidence_text,
            commands::blocker_recheck_prompt,
            commands::blocker_fix_prompt,
            commands::quality_rerun_check,
            commands::quality_evidence_preview,
            commands::quality_fix_summary,
            commands::checklist_load,
            commands::checklist_save,
            commands::checklist_mark,
            commands::checklist_link_artifacts,
            commands::checklist_link_artifact,
            commands::checklist_artifact_preview,
            commands::checklist_fail_prompt,
            commands::checkpoint_load,
            commands::checkpoint_create,
            commands::checkpoint_rename,
            commands::checkpoint_restore,
            commands::checkpoint_compare,
            commands::quality_report_load,
            commands::quality_report_mark,
            commands::quality_report_rerun_prompt,
            commands::mocap_health_state,
            commands::mocap_health_check,
            commands::mocap_cleanup_preview,
            commands::mocap_cleanup_apply,
            commands::mocap_follow_up_prompt,
            commands::mocap_report_html,
            commands::motion_gate_state,
            commands::motion_gate_inspect,
            commands::motion_gate_apply,
            commands::motion_gate_export,
            commands::motion_gate_summary,
            commands::motion_import_gate_state,
            commands::motion_import_gate_inspect,
            commands::motion_import_gate_preview,
            commands::motion_import_gate_export,
            commands::character_qa_catalog,
            commands::character_qa_run,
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
            commands::start_self_upgrade,
            commands::cancel_self_upgrade,
            commands::retry_self_upgrade,
            commands::get_self_upgrade_status,
            commands::self_upgrade_task_status,
            commands::self_upgrade_task_cancel,
            commands::self_upgrade_task_cleanup_stale,
            commands::self_upgrade_task_heartbeat,
            commands::get_upgrade_status,
            commands::upgrade_machine_state,
            commands::upgrade_machine_try_start,
            commands::upgrade_machine_request_cancel,
            commands::upgrade_machine_mark_done,
            commands::upgrade_machine_mark_failed,
            commands::start_upgrade,
            commands::retry_upgrade,
            commands::cancel_upgrade,
            commands::cleanup_upgrade_lock,
            commands::begin_upgrade_verification,
            commands::finish_upgrade,
            commands::get_upgrade_failures,
            commands::upgrade_run_summary,
            commands::upgrade_status,
            commands::upgrade_cancel,
            commands::upgrade_queue_restart,
            commands::upgrade_force_restart,
            commands::upgrade_release_lock,
            commands::acquire_upgrade_lock,
            commands::release_upgrade_task_lock,
            commands::cancel_upgrade_task,
            commands::retry_upgrade_step,
            commands::upgrade_recovery_actions,
            commands::save_verification_evidence,
            commands::get_verification_evidence,
            commands::upgrade_gate_status,
            commands::upgrade_task_state,
            commands::release_stale_lock,
            commands::task_flight_status,
            commands::task_flight_start,
            commands::task_flight_heartbeat,
            commands::task_flight_finish,
            commands::task_flight_stop,
            commands::task_flight_recover,
            commands::get_restart_status,
            commands::get_restart_diagnostics,
            commands::release_self_upgrade_lock,
            commands::restart_self_upgrade,
            commands::tick_restart_countdown,
            commands::hook_recipes_recommend,
            commands::hook_recipes_from_sniff,
            commands::hook_recipes_apply_sniff,
            commands::hook_recipes_restore_sniff,
            commands::hook_recipes_preview,
            commands::hook_recipes_apply,
            commands::hook_recipes_rollback,
            commands::recipe_create,
            commands::recipe_run,
            commands::recipe_score,
            commands::list_local_recipes,
            commands::recipe_promote,
            commands::self_upgrade_set_enabled,
            commands::self_upgrade_sniff_now,
            commands::self_upgrade_confirm,
            commands::self_upgrade_dismiss,
            commands::self_upgrade_install_update,
            commands::self_upgrade_release_start,
            commands::self_upgrade_updates,
            commands::self_upgrade_logs,
            commands::self_upgrade_log_read,
            commands::self_upgrade_todos,
            commands::self_upgrade_todo_prepare,
            commands::self_upgrade_todo_add,
            commands::self_upgrade_todo_toggle,
            commands::self_upgrade_todo_start,
            commands::self_upgrade_todo_retry,
            commands::self_upgrade_retry_log,
            commands::local_insights_state,
            commands::local_insights_set,
            commands::local_record_bug,
            commands::record_render_error,
            commands::record_local_error_context,
            commands::record_ui_state_diagnostic,
            commands::record_ui_error_event,
            commands::list_ui_error_events,
            commands::validate_state_snapshot,
            commands::check_ui_state_epoch,
            commands::check_view_mount,
            commands::resolve_recovery_actions,
            commands::record_frontend_crash,
            commands::list_frontend_crashes,
            commands::record_dev_crash_log,
            commands::list_dev_crash_logs,
            commands::creator_tool_state,
            commands::creator_douyin_login,
            commands::creator_douyin_install,
            commands::creator_history,
            commands::creator_analyze,
            commands::creator_report,
            commands::interest_card_state,
            commands::interest_card_install,
            commands::interest_card_login_start,
            commands::interest_card_login_wait,
            commands::interest_card_skill,
            commands::interest_card_list,
            commands::interest_card_pull,
            commands::interest_card_help,
            commands::interest_card_chat,
            commands::interest_card_design_read,
            commands::interest_card_design_save,
            commands::interest_card_design_from_design_md,
            commands::interest_card_balance_read,
            commands::interest_card_balance_save,
            commands::interest_card_assets_state,
            commands::interest_card_design_assets,
            commands::interest_card_assets_plan,
            commands::interest_card_assets_generate,
            commands::interest_card_assets_add,
            commands::interest_card_assets_remove,
            commands::interest_card_assets_confirm,
            commands::interest_card_qc_state,
            commands::interest_card_qc_verify,
            commands::interest_card_qc_shot,
            commands::interest_card_qc_checklist_save,
            commands::workbuddy_deploy_state,
            commands::workbuddy_deploy_set_config,
            commands::workbuddy_deploy,
            commands::world_creator_state,
            commands::world_creator_skill_install,
            commands::world_creator_guide,
            commands::world_creator_help,
            commands::world_creator_chat,
            commands::zero_anim_state,
            commands::zero_anim_create,
            commands::zero_anim_read,
            commands::zero_anim_chat,
            commands::zero_anim_save_check,
            commands::zero_anim_write_frames,
            commands::zero_anim_encode_video,
            commands::wardrobe_state,
            commands::wardrobe_import_photo,
            commands::wardrobe_item_png,
            commands::wardrobe_item_thumb,
            commands::wardrobe_set_item_color,
            commands::wardrobe_update_item,
            commands::wardrobe_remove_item,
            commands::wardrobe_save_profile,
            commands::wardrobe_record_outfit,
            commands::wardrobe_model_generate,
            commands::wardrobe_model_upload,
            commands::wardrobe_model_select,
            commands::wardrobe_model_remove,
            commands::wardrobe_model_png,
            commands::wardrobe_tryon,
            commands::wardrobe_hanfu_asset,
            commands::wardrobe_hanfu_tryon,
            commands::makeup_state,
            commands::makeup_set_color,
            commands::makeup_set_selected,
            commands::makeup_generate,
            commands::makeup_look_png,
            commands::makeup_archive,
            commands::makeup_set_painting,
            commands::makeup_save_painting,
            commands::wardrobe_favorite_add,
            commands::wardrobe_favorite_pin,
            commands::wardrobe_favorite_remove,
            commands::wardrobe_h5_start,
            commands::wardrobe_h5_status,
            commands::wardrobe_h5_stop,
            commands::wardrobe_tunnel_status,
            commands::wardrobe_tunnel_set_config,
            commands::wardrobe_tunnel_start,
            commands::wardrobe_tunnel_stop,
            commands::workbuddy_panel_status,
            commands::workbuddy_panel_badge,
            commands::workbuddy_panel_login_start,
            commands::workbuddy_panel_login_poll,
            commands::workbuddy_panel_add_apikey,
            commands::workbuddy_panel_account_action,
            commands::workbuddy_panel_account_remove,
            commands::workbuddy_panel_set_schedule,
            commands::workbuddy_panel_run_task,
            commands::run_verification,
            commands::verify_config_get,
            commands::verify_config_save,
            commands::run_verify_command,
            commands::run_project_verification,
            commands::verify_trend,
            commands::verify_skip_once,
            commands::verify_failure_summary,
            commands::run_local_acceptance,
            commands::retry_acceptance_item,
            commands::acceptance_report,
            commands::acceptance_gate_from_report,
            commands::acceptance_report_view,
            commands::acceptance_report_history,
            commands::acceptance_report_history_detail,
            commands::acceptance_report_compare,
            commands::acceptance_fix_prompt,
            commands::acceptance_failure_evidence,
            commands::acceptance_failure_details,
            commands::acceptance_failure_history,
            commands::acceptance_failure_compare,
            commands::acceptance_check_detail,
            commands::acceptance_last_report,
            commands::acceptance_gate,
            commands::acceptance_checklist_load,
            commands::acceptance_checklist_save,
            commands::acceptance_checklist_update,
            commands::acceptance_checklist_from_report,
            commands::acceptance_checklist_finish,
            commands::acceptance_inheritance_prompt,
            commands::ui_audit_fix_prompt,
            commands::estimate_context,
            commands::preview_context_compression,
            commands::compress_context,
            commands::context_segments_list,
            commands::context_segment_detail,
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
            commands::tool_job_events,
            commands::tool_job_cancel,
            commands::tool_job_retry_payload,
            commands::tool_job_diagnostic,
            commands::tool_job_log,
            commands::tool_diagnostic_report,
            commands::tool_job_open_dir,
            commands::tool_job_open_log_dir,
            commands::tool_task_state,
            commands::export_diagnostics,
            commands::diagnostics_system_info,
            commands::diagnostics_record_error,
            commands::diagnostics_view,
            commands::diagnostics_attach_to_failure,
            commands::verify_failure_snapshot,
            commands::verify_save_failure_snapshot,
            commands::verify_attach_failure_context,
            commands::verify_clear_failure_snapshot,
            commands::verify_failure_clusters,
            commands::verify_gate_check,
            commands::verify_fix_context,
            commands::verify_ignore_list,
            commands::verify_item_fix_context,
            commands::verify_ignore_add,
            commands::verify_ignore_remove,
            commands::verify_whitelist_set,
            commands::verify_pass_checklist,
            commands::failure_repro_load,
            commands::failure_repro_save,
            commands::failure_repro_from_verification,
            commands::failure_repro_screenshot,
            commands::failure_repro_rerun_ids,
            commands::failure_repro_export,
            commands::failure_repro_clear,
            commands::run_design_review,
            commands::design_review_tracks,
            commands::design_review_iterations,
            commands::design_review_iteration_save,
            commands::capture_design_snapshot,
            commands::inspect_design_review,
            commands::save_design_review,
            commands::load_design_review,
            commands::design_review_fix_prompt,
            commands::recheck_design_review_category,
            commands::design_review_recheck_item,
            commands::video_subtitle_generate,
            commands::video_subtitle_save,
            commands::video_whisper_status,
            commands::video_whisper_config,
            commands::video_whisper_transcribe,
            commands::video_subtitle_export,
            commands::video_transcript_chapters,
            commands::video_transcript_export,
            commands::video_transcript_structure,
            commands::video_transcript_export_categories,
            commands::video_transcript_pack_build,
            commands::video_transcript_pack_export,
            commands::video_transcript_qa_check,
            commands::video_transcript_qa_fix_export,
            commands::video_detect_silence,
            commands::video_rough_cut_analysis,
            commands::video_export_cut_points,
            commands::video_import_subtitle,
            commands::video_normalize_cues,
            commands::video_timeline_preview,
            commands::video_cut_export,
            commands::video_export_cut_bundle,
            commands::video_probe_media,
            commands::video_segment_thumbnail,
            commands::video_export_templates,
            commands::video_normalize_segments,
            commands::video_segment_preview,
            commands::video_segments_from_silence,
            commands::video_export_plan,
            commands::video_template_export,
            commands::analyze_audio_beats,
            commands::export_beat_segments,
            commands::design_presets_list,
            commands::design_presets_save_custom,
            commands::design_presets_delete_custom,
            commands::design_preset_prompt,
            commands::check_design_presets,
            commands::artifact_manifest,
            commands::verify_artifacts,
            commands::artifact_qa_inspect,
            commands::artifact_qa_prompt,
            commands::artifact_register,
            commands::artifact_review_list,
            commands::artifact_review_detail,
            commands::artifact_rerun_context,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    // app.exit(0) 会带着 code 进来（用户已确认），这里只拦「无 code」的退出请求：
    // 例如 ⌘Q / 菜单退出，此时同样要先问一句。
    app.run(|_app, event| {
        // 退出前收掉 UI 页启动的 dev server，别在后台留 vite
        if let tauri::RunEvent::Exit = event {
            // 进程退出统一清锁：只清理当前进程持有的自升级任务锁，避免残留锁卡住下次启动
            let _ = self_upgrade_state::cleanup_on_exit(_app);
            preview::stop_all();
            terminal::stop_all();
            recording::stop_all();
            // 退出时把手机 H5 服务与外网穿透（内网穿透子进程）一起停掉，别在后台留穿透进程
            let _ = crate::wardrobe_h5::stop_now();
            let _ = crate::wardrobe_tunnel::stop_now();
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
