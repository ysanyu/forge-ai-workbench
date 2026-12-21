//! 自升级任务心跳互斥 · 独立验收清单（v2.33.114）
//!
//! 真正的断言随 `cargo test --lib` 运行（Rust 集成测试无法直接访问 lib 中的私有模块）。
//! 本文件保留需求到用例的映射，便于按场景复核；运行入口：
//! `cd src-tauri && cargo test --lib self_upgrade_state`。
//!
//! ## 1. 重复启动幂等
//! - 场景：任务运行中再次点击「启动自升级」或重复调用 `start_self_upgrade`。
//! - 断言：`self_upgrade_state::tests::duplicate_start_reports_busy_queued_without_second_holder`
//!   返回 `busy_queued`，仍指向原任务与 PID，`queued=true`、`can_start=false`，
//!   提示语不含「请稍候」也不引导手动释放；
//!   `self_upgrade_state::tests::live_running_task_is_not_retry_reclaimable` 验证心跳正常的
//!   活任务不会被 `retry_self_upgrade` 覆盖；`start` / `retry` 在同一把 Mutex 内读改写锁。
//!
//! ## 2. 心跳超时 → 疑似卡死（只提供取消 / 重试）
//! - 场景：PID 仍存活但心跳超过 TTL（或时钟回拨）。
//! - 断言：`self_upgrade_state::tests::heartbeat_timeout_marks_stuck_with_only_cancel_and_retry`
//!   验证 `reconcile_lock` 落 `stuck / heartbeat_timeout`，保留 `heartbeat_at` 与
//!   `heartbeat_age_ms`，视图 `stuck=true`、`can_cancel=true`、`can_retry=true`、
//!   `can_start=false`，不包含「手动释放」；
//!   `self_upgrade_state::tests::view_exposes_start_and_heartbeat_timestamps` 验证
//!   PID / 启动时间 / 最后心跳字段完整。
//!
//! ## 3. 取消后重启
//! - 场景：疑似卡死后点「取消」，锁释放后再点「重试 / 重新发起」。
//! - 断言：`self_upgrade_state::tests::heartbeat_timeout_cancel_releases_lock_then_restart`
//!   验证取消落 `cancelled / cancelled`、`is_active=false`、`can_start=true`、
//!   `can_retry=true`，`transition(cancelled, "start") == running`；
//!   `self_upgrade_state::tests::cancelling_heartbeat_timeout_cleans_up_as_cancelled`
//!   验证取消收尾超时自动落 `cancelled` 且重复取消幂等；
//!   `self_upgrade_state::tests::cancel_then_finish_maps_to_cancelled_not_failed`
//!   验证带取消令牌时不会谎报 done / failed。
//!
//! ## 4. 进程退出清锁
//! - 场景：任务运行中 PID 退出，或 Forge 正常退出时仍有自升级任务。
//! - 断言：`self_upgrade_state::tests::process_exit_clears_lock_and_allows_restart`
//!   验证 PID 退出自动落 `failed / process_exited`、保留原 PID 供核对、释放单飞槽位、
//!   可重新启动；`self_upgrade_state::tests::app_exit_cleanup_only_clears_owned_lock`
//!   验证 `cleanup_on_exit` 只清理当前进程持有的锁，不误伤其他进程活锁；
//!   启动时 `cleanup_stale_on_start` 回收上次异常退出遗留的锁。
//!
//! ## 5. 设置页 / 顶部状态条 / 任务中心 UI
//! - 设置页展示排队 / 运行 / 取消 / 完成 / 失败 / 疑似卡死及 PID、启动时间、最后心跳；
//!   不再提供「手动释放锁」按钮，心跳超时只展示取消 / 重试 / 本地日志。
//! - 顶部状态条常驻主区（不覆盖原报告 / 工具页），提供刷新、取消、重试、本地日志入口。
//! - `scripts/ui_smoke.py`：断言设置页六态展示、疑似卡死只出现取消 / 重试、
//!   顶部状态条 PID / 启动时间 / 最后心跳、取消 / 重试命令调用与本地日志弹窗，
//!   并断言任务中心原有左右分屏与返回入口保持不变。
