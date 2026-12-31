//! 画风硬约束（v2.33.203）。
//!
//! 用户反馈：选了画风志「欧式手绘电影」，结果兴趣卡落地页是 Canvas 几块几何图形拼的
//! 「贴片假人」+ 通用深色圆角卡片 HUD，完全看不出画风；小游戏同样。
//! 根因：画风只写在 DESIGN.md 里当参考，提示词没有禁止「程序化绘制」「贴片假人」「默认 UI」，
//! 也没把 UI 与所有资产绑到画风色板 / 质感上。
//!
//! 规范正文只写一份，注入两处（选了画风才有）：
//! - `interest_card.rs::build_chat_prompt` 的【资产风格】段（兴趣卡 Claude 协作）
//! - `game_asset_library.rs::style_prompt_block`（小游戏资产生图提示词 + UI 设计稿提示词）

/// 规范正文（标题固定为 `【画风硬约束（选了画风 = 硬门禁，不是参考）】`）。
pub const STYLE_GUARD_BLOCK: &str = "\
【画风硬约束（选了画风 = 硬门禁，不是参考）】
- 同一画风贯穿整张卡 / 整个游戏：角色、敌人、场景、道具、HUD、按钮、图标、面板，全部按所选画风的色板 HEX、笔触 / 材质 / 光影与造型语言呈现；UI 的轮廓线、面板形态、字体气质也从画风配方提炼，先写进 DESIGN.md 的「视觉方向」。
- 禁止「贴片假人」：不得用几何图形拼的小人 / 火柴人 / 简单色块剪影 / emoji / 现成通用图标充当角色、敌人或素材；角色与场景必须按画风生图（生图 → 抠透明底 → transfer-file 转存）后在界面里真实引用。
- 禁止「默认 UI」：不得用通用深色圆角卡片 + 纯色按钮 + 系统字体糊弄 HUD / 面板 / 弹窗；面板、按钮、徽章、进度条都要有画风的描边 / 纸质 / 笔触 / 材质。
- 素材计划不得用「程序化绘制」整包跳过生图：角色 / 敌人 / 场景 / 道具 / HUD 图标按清单逐项生图（可用「美术资产」页签批量生成 / 确认）；只有粒子 / 光效 / 过渡动画可用代码绘制，且颜色必须来自画风色板。
- 色板锁定：只允许画风预设的 HEX 色及由其压暗 / 混色得到的明暗；不得引入与色板无关的色相（例如默认深蓝紫发光、荧光青）。
- 交付前对照画风预设的参考图做画风自检：没有贴片假人 / emoji / 默认卡片；颜色全部出自色板；角色 / 场景 / HUD 都有画风质感；任一项不达标先改再交。";

/// 供提示词拼接使用的规范块。
pub fn block() -> &'static str {
    STYLE_GUARD_BLOCK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_guard_covers_the_four_failure_points() {
        for want in [
            "【画风硬约束（选了画风 = 硬门禁，不是参考）】",
            "贴片假人",
            "默认 UI",
            "程序化绘制",
            "色板锁定",
            "emoji",
            "画风自检",
        ] {
            assert!(block().contains(want), "画风硬约束缺少：{want}");
        }
    }

    #[test]
    fn interest_card_chat_prompt_injects_style_guard_only_when_style_selected() {
        let no_style = crate::interest_card::build_chat_prompt(
            "/tmp/skill/SKILL.md",
            "做一张兴趣卡",
            "新建兴趣卡",
            std::path::Path::new("/tmp/no-such-interest-card"),
            "",
        );
        assert!(!no_style.contains("【画风硬约束（选了画风 = 硬门禁，不是参考）】"), "没选画风时不应注入画风硬约束");

        let with_style = crate::interest_card::build_chat_prompt(
            "/tmp/skill/SKILL.md",
            "做一张兴趣卡",
            "新建兴趣卡",
            std::path::Path::new("/tmp/no-such-interest-card"),
            "【画风志 Frame Atlas：欧式手绘电影 · European Painterly Animation】（二维动画）\n色彩倾向：#D66D38 #344436 #F3C38B #743A29",
        );
        assert!(with_style.contains("【画风硬约束（选了画风 = 硬门禁，不是参考）】"), "选了资产风格时必须注入画风硬约束");
        assert!(with_style.contains("禁止「贴片假人」") && with_style.contains("程序化绘制"), "{}", with_style);
        // 画风硬约束要跟在资产风格段里（在用户需求之前）
        assert!(with_style.find("【资产风格").unwrap() < with_style.find("【画风硬约束").unwrap());
        assert!(with_style.find("【画风硬约束").unwrap() < with_style.find("【用户需求】").unwrap());
    }
}
