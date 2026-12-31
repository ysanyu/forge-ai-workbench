//! 界面信息克制规范（项目铁律 · UI 要求，2026-12-31 用户定的后续项目铁律）。
//!
//! 用户原文：
//! - 减少多余的辅助文字，把注意力放回布局和交互设计上。
//! - 减少重复说明，按钮和功能已经表达清楚的内容，不必反复解释。
//! - 让布局承担信息传达，通过图标、层级和交互引导用户。
//! - 把界面空间留给核心功能，提升整体视觉和使用体验。
//!
//! 所有会「生成界面」的提示词都必须带上这一块，不要手写一份：
//! - 原型：`prototype.rs::need_first_lead()`（全部 build_* 原型提示词）
//! - UI 设计 / 复刻：`ui_design.rs::design_quality_guide()`（5 处）
//! - 兴趣卡协作：`interest_card.rs::build_chat_prompt`
//! - 抖音造世界：`world_creator.rs::build_chat_prompt`
//! - 小游戏 UI 设计稿：`game_asset_library.rs::build_ui_prompt`

/// 规范正文（提示词片段；以「【界面信息克制」开头，测试按这个标记查）。
pub const UI_RESTRAINT_RULE: &str = "\
【界面信息克制（项目硬性 UI 规范）】
- 减少多余的辅助文字，把注意力放回布局和交互设计上。
- 减少重复说明：按钮和功能已经表达清楚的内容，不必反复解释。
- 让布局承担信息传达：通过图标、层级和交互引导用户。
- 把界面空间留给核心功能，提升整体视觉和使用体验。
- 落地要求：界面默认只放必要元素，不要堆大段说明文案、副标题、功能介绍或重复提示；必须说明的内容收进图标提示（悬停 / 点击展开）或帮助弹窗；空状态、工具栏与按钮优先用图标 + 极短文案，靠层级、留白和交互本身说清用途；每次产出界面前用这四条自查一遍。";

/// 供提示词拼接使用的规范块。
pub fn block() -> &'static str {
    UI_RESTRAINT_RULE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_covers_all_four_user_points() {
        for key in [
            "减少多余的辅助文字",
            "减少重复说明",
            "让布局承担信息传达",
            "把界面空间留给核心功能",
        ] {
            assert!(block().contains(key), "缺少用户原文要点：{key}");
        }
        assert!(block().starts_with("【界面信息克制"), "{}", block());
    }

    #[test]
    fn prototype_prompts_include_ui_restraint_rule() {
        let p = crate::prototype::build_skeleton_prompt("一个记账应用", "web", "desktop");
        assert!(p.contains("【界面信息克制（项目硬性 UI 规范）】"), "首版原型骨架提示词缺少界面信息克制规范");
        let crash = crate::prototype::build_brief_prompt("一个待办应用", "web", "desktop");
        assert!(crash.contains("【界面信息克制（项目硬性 UI 规范）】"), "一句话原型提示词缺少界面信息克制规范");
    }

    #[test]
    fn ui_design_guide_includes_ui_restraint_rule() {
        let g = crate::ui_design::design_quality_guide();
        assert!(g.contains("【界面信息克制（项目硬性 UI 规范）】"), "UI 设计 / 复刻提示词缺少界面信息克制规范");
    }

    #[test]
    fn interest_card_world_creator_and_game_ui_prompts_include_rule() {
        let ic = crate::interest_card::build_chat_prompt(
            "/tmp/skill/SKILL.md",
            "把按钮文案精简一下",
            "修改一张兴趣卡",
            std::path::Path::new("/tmp/no-such-interest-card"),
            "",
        );
        assert!(ic.contains("【界面信息克制（项目硬性 UI 规范）】"), "兴趣卡协作提示词缺少界面信息克制规范");

        let wc = crate::world_creator::build_chat_prompt(
            "/usr/local/bin/douyin-world",
            "/tmp/skill/SKILL.md",
            "做一个新的小游戏",
            "新建项目",
            std::path::Path::new("/tmp/no-such-world"),
        );
        assert!(wc.contains("【界面信息克制（项目硬性 UI 规范）】"), "造世界协作提示词缺少界面信息克制规范");
    }
}
