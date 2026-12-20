//! Blender 动作导入质量闸门 · 验收用例（v2.33.63）
//!
//! 与 `motion_gate`（导入后曲线体检）不同，本组用例覆盖「导入前把关」：
//! 骨骼命名一致性、帧率、根节点位移、异常跳跃、空帧五项检查，清理预览与导出前拦截。
//! 用例实现在 `src-tauri/src/motion_import_gate.rs` 的 `#[cfg(test)] mod tests`，
//! 随 `cd src-tauri && cargo test --lib` 运行（Rust 集成测试无法访问 lib 私有模块）。
//!
//! 1. `frame_rate_mismatch_is_reported`
//!    - 输入：BVH FRAME TIME = 0.05（20 fps），目标 30 fps
//!    - 断言：checks.frameRate.status = warn；detail 含 20.00 fps；issues 含 frameRate:mismatch。
//! 2. `root_motion_excess_is_located_to_frame`
//!    - 输入：第 13 帧根节点 x = 40 米（上限 2 米）
//!    - 断言：passed=false；根位移样本定位到第 13 帧、数值 > 30。
//! 3. `jump_detection_points_to_bone_and_frame`
//!    - 输入：第 10 帧位移通道跳变 49.9 米
//!    - 断言：jumpFrames 样本含骨骼名与帧号；issues 含 jumpFrames:spike。
//! 4. `empty_frames_are_not_treated_as_success`
//!    - 输入：30 帧全部静止
//!    - 断言：passed=false；emptyFrames.status = error；issues 含 emptyFrames:stale。
//! 5. `bone_naming_consistency_is_checked`
//!    - 输入：重复骨骼名 Hips + 非法骨骼名 bad/name
//!    - 断言：同时报告 duplicate 与 invalid；checks.boneNaming.status = warn。
//! 6. `export_gate_blocks_and_lists_fixes_without_touching_source`
//!    - 输入：静止 BVH 跑 export_gate
//!    - 断言：blocked=true；summary 含「导出已阻止」与逐条修复项；源文件字节不变。
//! 7. `cleanup_preview_is_text_only_and_never_writes`
//!    - 输入：静止 BVH 跑 cleanup_preview
//!    - 断言：预览文本含「未执行」/「清理」；源文件字节不变；不写任何产物。
//!
//! 运行：`cd src-tauri && cargo test --lib motion_import_gate`
//! 端到端 UI 断言见 `scripts/ui_smoke.py` 的「动作导入质量闸门」段落。
