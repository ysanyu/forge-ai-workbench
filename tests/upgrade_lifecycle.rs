//! 自升级任务状态机 · 验收用例（v2.33.66）
//!
//! 对外状态固定为 `idle / running / verifying / succeeded / failed`；运行中重复启动返回
//! `busy_queued` 回执（排队 / 查看进度 / 取消），陈旧锁由 PID + 心跳识别并可清理，
//! 取消 / 失败保留失败摘要供下一次重试。所有断言随 `cargo test --lib` 运行。
//!
//! 1. `upgrade_state::tests::busy_start_returns_queued_state_not_error`
//!    - 输入：任务运行中重复启动
//!    - 断言：返回 `busy_queued` 与持有任务信息，不返回「请稍候」错误；提供查看进度 / 取消入口。
//! 2. `upgrade_state::tests::five_states_and_failure_summary_are_stable`
//!    - 输入：五态 + 验收失败项
//!    - 断言：底层 done/cancelled/stale 归一为 succeeded/failed，失败摘要可读。
//! 3. `upgrade_state::tests::cancel_keeps_failure_summary_and_allows_retry`
//!    - 输入：取消任务且存在验收失败项
//!    - 断言：槽位释放、允许重新发起与失败项重试，取消后保留失败明细。
//! 4. `upgrade_state::tests::verification_failure_exposes_expected_actual_artifacts_reason`
//!    - 输入：验收失败项（Expected: 3 / Received: 2 + 关键文件 + 截图）
//!    - 断言：期望 / 实际 / 产物路径 / 原因完整，且生成可直接粘进对话的修复上下文。
//! 5. `upgrade_gate::tests::stale_lock_is_reclaimable_and_live_lock_is_not`
//!    - 输入：心跳超时、时钟回拨、PID 为 0 / 失效的锁
//!    - 断言：陈旧锁可抢占；活锁拒绝并发重试。
//! 6. `upgrade_lock::tests::stale_lock_recovers_after_ttl`
//!    - 输入：30 秒无心跳 / PID 消失的重启锁
//!    - 断言：超过 TTL 自动回收，异常退出不会永久占用自升级任务。
//! 7. `upgrade_gate::tests::retry_step_keeps_passed_evidence_and_rejects_unknown_id`
//!    - 输入：两个失败项 + 一个通过项，仅重试其中一项
//!    - 断言：已通过项保留，另一失败项不被误标通过，未知 id 被拒绝。
//! 8. `upgrade_gate::tests::task_lock_cancel_receipt_releases_only_local_lock`
//!    - 输入：仅含本应用锁文件与一个用户文件的临时目录
//!    - 断言：取消只释放本机锁文件，用户文件原样保留。
//! 9. `upgrade_lock::tests::release_decision_rejects_live_lock_but_allows_stale`
//!    - 输入：活锁 / 陈旧锁 / 无锁
//!    - 断言：活锁拒绝手动清理，陈旧锁可清理，清理只作用于本机锁文件。
//!
//! 运行方式：`cd src-tauri && cargo test --lib upgrade`
//! 端到端 UI 断言见 `scripts/ui_smoke.py` 的「统一状态机 + 验收失败明细」段落。
