//! 项目导入预检报告 · 验收用例（v2.33.60）
//!
//! 这些场景在 `src-tauri/src/import_preflight.rs` 的 `#[cfg(test)] mod tests` 中实现并随
//! `cargo test --lib` 运行（Rust 集成测试无法直接访问 lib 项目里的私有模块）。
//! 本文件保留完整验收清单，便于回归对照：
//!
//! 1. `scan_import_target_classifies_conflicts_large_files_and_missing_deps`
//!    - 输入：已有 `.forge/project.json` + `.gitignore`、60MB 稀疏文件、无锁文件
//!    - 断言：level=warn；冲突 / 大文件 / 缺失锁文件均被分类；原文件只读不改。
//! 2. `preflight_handles_empty_chinese_and_spaced_paths`
//!    - 输入：空目录；含中文与空格的目录和文件名
//!    - 断言：空目录提示缺入口；中文/空格不算异常路径；文件数与条目正确。
//! 3. `preflight_reports_large_files_and_kind_mismatch`
//!    - 输入：60MB 稀疏文件、预期类型与实际结构不符
//!    - 断言：大文件阈值 50MB 命中；类型不符给人话提醒。
//! 4. `conflict_decisions_skip_overwrite_rename_without_deleting_user_files`
//!    - 输入：两个冲突文件，一个 skip、一个 rename，再追加 overwrite
//!    - 断言：skip 恢复原内容；rename 原内容保留、导入版本另存 `.forge/import-rename/` 且同名加序号；
//!      用户文件不被删除；未提交决策的冲突默认跳过。
//! 5. `conflict_decisions_reject_invalid_paths_and_actions`
//!    - 输入：`../evil` / 非冲突文件 / 未知动作 / 含 `..` 的重命名 / 空名字 / 重复决策
//!    - 断言：全部返回人话错误，不执行文件操作。
//! 6. `preflight_json_report_roundtrip_includes_decisions`
//!    - 输入：带决策与中文/空格路径的报告
//!    - 断言：写 `.forge/import-preflight.json` 后读回，决策与冲突一致，中文路径不损坏。
//!
//! 运行方式：`cd src-tauri && cargo test --lib import_preflight`
//! 端到端 UI 断言见 `scripts/ui_smoke.py` 的「导入预检」段落。
