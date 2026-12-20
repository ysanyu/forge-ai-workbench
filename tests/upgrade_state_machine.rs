//! 自升级任务互斥状态机 · 独立验收清单（v2.33.66）
//!
//! 真正的断言随 `cargo test --lib` 运行（Rust 集成测试无法直接访问 lib 中的私有模块）。
//! 本文件保留需求到用例的映射，便于按场景复核；运行入口：`cd src-tauri && cargo test --lib upgrade`。
//!
//! ## 1. 重复启动 / 并发互斥
//! - 场景：任务运行中再次点「启动自升级」。
//! - 断言：`upgrade_state::tests::busy_start_returns_queued_state_not_error` 返回 `busy_queued`，
//!   状态仍为 `running`，带 holder（任务 / 阶段 / 失败 id），`canStart=false`，提示可查看进度或取消；
//!   `upgrade_gate::tests::concurrent_acquire_only_one_task_runs` 验证 8 个并发请求只保留一个活任务。
//!
//! ## 2. 陈旧锁识别 / 心跳 / 清理
//! - 场景：PID 已退出、心跳超时、时钟回拨或 PID=0。
//! - 断言：`upgrade_lock::tests::stale_lock_recovers_after_ttl`、
//!   `upgrade_lock::tests::stale_lock_file_is_reclaimed_once`、
//!   `upgrade_gate::tests::stale_lock_is_reclaimable_and_live_lock_is_not` 判定陈旧锁可自动回收；
//!   `upgrade_lock::tests::release_decision_rejects_live_lock_but_allows_stale` 验证活锁拒绝手动清理。
//!   清理只删除应用数据目录里的本机锁文件，不碰用户项目文件。
//!
//! ## 3. 取消任务并保留失败摘要
//! - 场景：运行中取消，且上一轮验收有失败项。
//! - 断言：`upgrade_state::tests::cancel_keeps_failure_summary_and_allows_retry` 验证槽位释放、
//!   `canStart/canRetry=true`、`failureSummary` 非空、失败明细仍可查看；
//!   `upgrade_gate::tests::task_lock_cancel_receipt_releases_only_local_lock` 验证用户文件原样保留。
//!
//! ## 4. 失败重试保留已通过项
//! - 场景：两个失败项 + 一个通过项，仅重试其中一项。
//! - 断言：`upgrade_gate::tests::retry_step_keeps_passed_evidence_and_rejects_unknown_id`
//!   验证已通过项保留、另一失败项不被误标通过、未知 id 被拒绝。
//!
//! ## 5. 五态对外契约
//! - 场景：idle / running / verifying / succeeded / failed。
//! - 断言：`upgrade_state::tests::five_states_and_failure_summary_are_stable` 验证底层
//!   `done` 归一为 `succeeded`，`cancelled/stale` 归一为 `failed`；阶段文案可读。
//!
//! ## 6. UI 冒烟
//! - `scripts/ui_smoke.py`：设置页展示五态 + 阶段 + 失败摘要，手动清理调用统一命令；
//!   任务中心保留左右分屏与返回入口，统一状态栏常驻，排队回执无「请稍候」。
