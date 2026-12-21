//! 本地产物打开兜底 · 独立验收清单（v2.33.116，v2.33.126 增补）
//!
//! 真正的断言随 `cargo test --lib` 运行（Rust 集成测试无法直接访问 lib 中的私有模块）。
//! 本文件保留需求到用例的映射，便于按场景复核；运行入口：
//! `cd src-tauri && cargo test --lib local_artifact`。
//!
//! ## 1. 打开前校验路径存在、可读、长度
//! - 场景：报告 / 3D / 视频路径从本地或远端复制而来，可能不存在、无读取权限或超长。
//! - 断言：
//!   - `local_artifact::tests::missing_file_reports_not_found_with_recovery_actions`
//!     验证不存在路径返回 `code = not_found` 与 `actions = reveal_parent / copy_path / rescan`；
//!   - `local_artifact::tests::unreadable_file_reports_permission_denied`
//!     验证 chmod 000 的报告返回 `code = permission_denied` 且提示检查 Finder 权限；
//!   - `local_artifact::tests::too_long_path_and_component_report_path_too_long`
//!     验证整体超长与单组件超长均返回 `code = path_too_long`；
//!   - `local_artifact::tests::spaces_and_ellipsis_path_is_readable`
//!     验证含空格 / 中文省略号的路径可正常通过存在性与可读性校验；
//!   - `local_artifact::tests::chinese_punctuation_and_colon_stay_literal`
//!     验证中文标点 / 冒号文件名按原文解析，不被改写或截断；
//!   - `local_artifact::tests::special_chars_report_explicit_reason`
//!     验证换行 / 空字符路径返回 `code = special_chars` 并给出明确原因；
//!   - `local_artifact::tests::invalid_paths_report_invalid_path_code`
//!     验证 URL / 空路径返回 `code = invalid_path`，不交给系统打开；
//!   - `local_artifact::tests::missing_path_message_truncates_display_but_keeps_full_path`
//!     验证提示文案只截断显示长路径，而 `path` 字段与 JSON 保留完整真实路径。
//!
//! ## 2. 超长路径自动使用应用内短别名
//! - 场景：中文超长路径导致 `/usr/bin/open`（Launcher）失败。
//! - 断言：
//!   - `local_artifact::tests::long_chinese_path_uses_short_alias_and_maps_back`
//!     验证 `needs_short_alias` 判定超长路径；`ensure_short_alias` 在应用别名目录创建
//!     指向原路径的短符号链接（路径长度 < 220 字节），并写入 `aliases.json`
//!     记录「短别名 → 原路径」映射；重复调用复用同一别名。
//!   - 命令层 `open_local_artifact` / `reveal_artifact_parent` / `reveal_in_finder` / `blocker_open_evidence`
//!     均把应用数据目录下的 `artifact-aliases/` 传入；系统打开失败时也会回退到短别名。
//!
//! ## 3. 失败区分三类原因，并提供同一套可执行恢复动作
//! - 界面（`src/main.js` 本地产物侧栏）：
//!   - 状态区显示错误码标签（文件不存在 / 路径过长 / 特殊字符 / 权限不足 / 打开失败）与中文下一步；
//!   - 常驻按钮：打开产物、在 Finder 中显示、复制完整路径、重新扫描产物；
//!   - 错误前缀去重：双层「打开失败：打开失败: Launcher ...」只保留一层，Toast 不再叠加；
//!   - 长文件名 / 长路径只截断显示，输入框、复制与命令调用始终使用完整真实路径；
//!   - 重新扫描结果列出候选产物（名称经 `esc()` 转义），可直接「打开」或「复制路径」；
//!   - 通过应用内短别名打开时展示短别名路径。
//! - 纯逻辑 / 命令层断言：
//!   - `tests/local-artifact.test.js` 直接校验 `src/local-artifact.js` 的归类、去重、截断与兜底动作；
//!   - `local_artifact::tests::error_prefix_is_deduped_to_single_layer` 与
//!     `local_artifact::tests::reveal_in_finder_reports_not_found_when_parent_missing`；
//!   - `local_artifact::tests::reveal_command_spec_selects_item_without_shell` 校验 `open -R` 参数不经 shell。
//! - `scripts/ui_smoke.py`：断言中文长路径 / Launcher 错误映射、权限不足错误码与三个恢复按钮、
//!   不存在时「重新扫描产物」候选列表 / HTML 转义 / 点击候选再次安全打开、
//!   「在 Finder 中显示」调用 `reveal_in_finder`、长文件名截断显示且完整路径不变、双层前缀 Toast 只留一层。
//!
//! ## 4. 报告打开失败与角色质量检查报告共用同一套本地恢复入口
//! - 断言：
//!   - `src/main.js`：普通报告 / 验收报告 / 质量报告 / 产物清单统一调用 `openLocalArtifact`；
//!     角色质量页「打开 HTML 报告」同样走 `openLocalArtifact`；
//!     角色质量报告证据（阻断项摘要页）以 `command: "blocker_open_evidence"` 复用同一侧栏与错误码解析；
//!   - `local_artifact::tests::missing_file_reports_not_found_with_recovery_actions`
//!     验证结构化错误 JSON 字段 `code / message / path / actions / recoverable`；
//!   - `scripts/ui_smoke.py`：阻断项摘要页模拟打开失败后断言出现同一 `.artifact-open-host`
//!     恢复侧栏、`data-code = not_found` 以及打开所在目录 / 复制路径 / 重新扫描产物按钮。
