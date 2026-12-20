//! 短视频转写结构化导出包 · 验收用例（v2.33.59）
//!
//! 这些场景在 `src-tauri/src/transcript_pack.rs` 的 `#[cfg(test)] mod tests` 中实现并随
//! `cargo test --lib` 运行（Rust 集成测试无法直接访问 lib 内部的私有模块）。
//! 本文件保留完整验收清单，便于回归对照：
//!
//! 1. `timestamps_are_valid_and_monotonic_in_srt_and_vtt`
//!    - 输入：两条字幕 1000→3000 / 3000→6000
//!    - 断言：SRT 含 `00:00:01,000 --> 00:00:03,000`；VTT 以 `WEBVTT` 开头且用点号毫秒；
//!      时间轴单调递增，不出现倒流。
//! 2. `chapters_and_timeline_are_clickable_anchors`
//!    - 输入：两段不同主题的字幕
//!    - 断言：生成 2 章、时间轴 2 条、锚点 `t-1` / `t-2`、Markdown 时间戳目录存在。
//! 3. `empty_transcript_returns_readable_error`
//!    - 输入：`{"subtitles":[]}`
//!    - 断言：返回人话错误，不空指针、不生成空包。
//! 4. `long_transcript_produces_multiple_chapters`
//!    - 输入：40 条字幕、每章 8 条
//!    - 断言：5 章、40 条字幕、VTT 40 个 `-->`。
//! 5. `theme_and_density_modes_split_on_topic_and_density_changes`
//!    - 输入：产品设计 / 火箭发射两个主题
//!    - 断言：theme 模式切出 ≥2 章；density 模式正常返回。
//! 6. `normalize_sorts_dedups_and_drops_bad_ranges`
//!    - 输入：乱序 + 重复时间戳 + 结束早于开始的坏片段
//!    - 断言：稳定排序、同起点合并、坏片段丢弃。
//! 7. `quotes_respect_length_limit`
//!    - 输入：短句 + 含观点词的长句
//!    - 断言：只选长句、金句 Markdown 带标题。
//! 8. `export_files_map_formats_to_expected_names`
//!    - 输入：srt/vtt/markdown/quotes/unknown
//!    - 断言：产出 4 个文件，扩展名与内容正确，unknown 静默忽略。
//!
//! 运行方式：`cd src-tauri && cargo test --lib transcript_pack`
//! 端到端 UI 断言见 `scripts/ui_smoke.py` 的「结构化导出」段落。
