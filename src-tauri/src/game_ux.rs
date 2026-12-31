//! 小游戏交互体验补充规范（v2.33.201）。
//!
//! 借鉴「游戏创作十大神级 Skill」里的四个 skill（game-feel / game-ui-ux /
//! threejs-game-ui-designer / game-playtest），补在「战斗打击感 6 层规范」（combat_feel.rs）之外：
//! 1. 事件分级反馈：战斗命中外的事件（跳跃、拾取、升级、开箱、UI 点击…）也按重要程度分级给反馈，不能一个强度或零反馈；
//! 2. 键盘 / 手柄导航 + HUD 状态更新：键盘、触控、手柄都能操作菜单与玩法，焦点可见，HUD 随状态实时刷新；
//! 3. Three.js HUD 遮挡 / 文字溢出：3D 游戏的 HUD 用独立 DOM 浮层，不挡关键玩法区，文字不溢出，触控按钮 ≥ 44px；
//! 4. 试玩验证：实际启动 → 操作 → 截图 → 检查场景切换 / HUD / 移动端 → 记录问题与复现步骤
//!    （对应 `game_special` 第 4 类证据「试玩记录与复现步骤」）。
//!
//! 注入位置：`generator::game_design_prompt_block`（小游戏对话 / 原型 / UI / 代码 / 一条龙提示词）
//! 与 `game_asset_library::build_ui_prompt`（小游戏 UI 设计稿提示词），不要手写第二份。

/// ① 非战斗事件分级反馈（game-feel：按事件重要程度控制强度）。
pub const EVENT_FEEDBACK_BLOCK: &str = "\
【事件分级反馈（非战斗事件也要有手感）】
- 战斗命中走「战斗打击感 6 层规范」；战斗之外的事件同样要有反馈，并按重要程度分级（不要所有事件同一强度，也不要零反馈）：
  · 重事件（过关 / 升级 / 破纪录 / 开宝箱）：音效 + 粒子或光效 + 短暂停顿或慢镜头 + 缩放 / 缓动，数字或文案高亮；
  · 中事件（拾取道具 / 金币 / 跳跃落地 / 撞击障碍 / 连击达成）：短音效 + 小粒子或冲击环 + 轻微缩放回弹（ease-out / back），拾取物飞向计数条；
  · 轻事件（按钮 / 开关 / 选项 / 悬停）：短促点击音（可选）+ 80~150ms 的缩放 / 颜色 / 位移缓动。
- 事件触发时同步更新 HUD（分数 / 血量 / 能量 / 进度），不要整屏重绘闪一下；
- 反馈可叠加不阻塞：连续拾取不卡顿，缓动只改 transform / opacity，不触发布局抖动；同一事件不要叠加多个重复音效；
- 冷却 / 不可用 / 失败 / 成功都要有状态反馈，按钮不能点了没反应。";

/// ② 键盘 / 手柄导航 + HUD 状态更新（game-ui-ux）。
pub const INPUT_NAV_BLOCK: &str = "\
【键盘 / 手柄导航与 HUD 状态更新】
- 菜单、结算、重开等界面除点击 / 触控外还要能纯键盘操作：方向键 / WASD 移动焦点，Enter / 空格确认，Esc / P 暂停或返回；当前焦点有清晰高亮（`:focus-visible`），并随按键顺序移动；
- 支持手柄时（`navigator.getGamepads()` 或引擎 input）：左摇杆 / 十字键移动、A 确认、B 返回 / 暂停；没有手柄或断开时自动回退键盘 / 触控，不影响游戏；
- 触控按钮 ≥ 44×44、避开刘海与安全区（`env(safe-area-inset-*)`）；窗口缩放 / 横竖屏切换后重新布局，按钮不被压住、不飞出屏幕；
- HUD 在每帧或状态变化时同步刷新（分数 / 血量 / 时间 / 连击 / 冷却），数值变化有滚动或高亮；暂停 / 恢复 / 结算时 HUD 不残影、不闪烁。";

/// ③ Three.js HUD 遮挡 / 文字溢出（threejs-game-ui-designer，仅 three 引擎）。
pub const THREE_HUD_BLOCK: &str = "\
【Three.js HUD / 浮层规范（3D 游戏必须遵守）】
- HUD、按钮、浮层用独立 DOM 层叠在 canvas 之上（绝对定位，`pointer-events` 只给可交互元素），不要画进 3D 场景当贴图；浮层不遮挡关键玩法区与角色视线；
- 文字不溢出 / 不截断：按钮与 HUD 文案设最大宽度，超出就换行或省略（`text-overflow: ellipsis`），不同窗口尺寸下逐项检查，不超出屏幕、不盖住相邻元素；
- 触控按钮 ≥ 44×44、放在拇指区并避开安全区；鼠标点击 / 键盘快捷键与触控按钮等效；
- 遮挡关系清楚：模态浮层（加载 / 暂停 / 结算 / 设置）出现时遮住并暂停 canvas 的输入与动画，关闭后恢复；
- HUD 由状态或 requestAnimationFrame 驱动更新，不要每帧重建 DOM 节点；浮层不叠大面积 blur / 强发光，避免拖低帧率。";

/// ④ 试玩验证（game-playtest：实际启动 → 操作 → 截图 → 问题 + 复现步骤）。
pub const PLAYTEST_BLOCK: &str = "\
【试玩验证（交付 / 验收前必须实际启动走一遍，不许只看代码或静态截图）】
1) 打开页面 → 等待加载完成 → 截图首屏；
2) 按首局引导或开始按钮进入玩法 → 用键鼠和触控各操作至少 2 轮核心动作 → 截图；
3) 触发一次失败 → 点重开（或按 R）→ 确认分数 / 生命 / 位置 / 计时全部重置 → 截图；
4) 逐项检查：场景切换（开始 → 玩法 → 结算 → 重开）、HUD（数值同步、不残影）、移动端视口（390×844 不溢出、按钮可点、不被遮挡）、键鼠 / 手柄导航可用；
5) 记录发现的问题与复现步骤：`问题：…；复现步骤：1. … 2. …；期望：…；实际：…`。
- 试玩记录写进 `.forge/evidence/playtest.md`（或含 playtest / 试玩 关键字的截图 / 文本），对应小游戏专项第 4 类证据「试玩记录与复现步骤」；
- 能当场修的问题先修再重跑一轮试玩；不能修的写进交付说明（问题 + 复现步骤 + 影响范围），不要隐瞒。";

fn project_engine(project_dir: &std::path::Path) -> Option<&'static str> {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return None;
    }
    Some(crate::generator::normalize_game_engine(&meta.frontend))
}

/// 小游戏对话 / 原型 / UI / 代码 / 一条龙提示词：四条都注入；Three.js 才注入 3D HUD 规范。
/// 非小游戏返回空串。
pub fn prompt_block(project_dir: &std::path::Path) -> String {
    let Some(engine) = project_engine(project_dir) else {
        return String::new();
    };
    let mut out = String::from("\n\n---\n");
    out.push_str(EVENT_FEEDBACK_BLOCK);
    out.push_str("\n\n");
    out.push_str(INPUT_NAV_BLOCK);
    if engine == "three" {
        out.push_str("\n\n");
        out.push_str(THREE_HUD_BLOCK);
    }
    out.push_str("\n\n");
    out.push_str(PLAYTEST_BLOCK);
    out
}

/// 小游戏 UI 设计稿提示词：界面层要体现键盘 / 手柄导航 + Three.js HUD 规范（不注入试玩流程）。
/// 非小游戏返回空串。
pub fn ui_prompt_block(project_dir: &std::path::Path) -> String {
    let Some(engine) = project_engine(project_dir) else {
        return String::new();
    };
    let mut out = String::from("\n\n");
    out.push_str(INPUT_NAV_BLOCK);
    if engine == "three" {
        out.push_str("\n\n");
        out.push_str(THREE_HUD_BLOCK);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_dir(kind: &str, frontend: &str) -> std::path::PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "forge-game-ux-test-{}-{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = serde_json::json!({
            "name": "ux-test",
            "kind": kind,
            "frontend": frontend,
            "description": "小游戏",
        });
        fs::write(dir.join(".forge/project.json"), meta.to_string()).unwrap();
        dir
    }

    #[test]
    fn minigame_prompt_block_has_all_four_norms_and_three_hud_only_for_three() {
        let phaser = tmp_dir("minigame", "phaser");
        let block = prompt_block(&phaser);
        for want in [
            "【事件分级反馈（非战斗事件也要有手感）】",
            "【键盘 / 手柄导航与 HUD 状态更新】",
            "【试玩验证（交付 / 验收前必须实际启动走一遍，不许只看代码或静态截图）】",
            "重事件",
            "中事件",
            "轻事件",
            "getGamepads",
            "44×44",
            "playtest.md",
            "复现步骤",
        ] {
            assert!(block.contains(want), "小游戏交互体验规范缺少：{want}\n{block}");
        }
        assert!(!block.contains("Three.js HUD / 浮层规范"), "非 three 引擎不应注入 Three.js HUD 规范");

        let three = tmp_dir("minigame", "three");
        let three_block = prompt_block(&three);
        assert!(three_block.contains("【Three.js HUD / 浮层规范（3D 游戏必须遵守）】"), "{}", three_block);
        assert!(three_block.contains("text-overflow: ellipsis") && three_block.contains("pointer-events"), "{}", three_block);

        let _ = fs::remove_dir_all(&phaser);
        let _ = fs::remove_dir_all(&three);
    }

    #[test]
    fn non_minigame_gets_empty_block_and_ui_block_is_subset() {
        let pc = tmp_dir("pc", "react");
        assert!(prompt_block(&pc).is_empty(), "非小游戏不应注入小游戏规范");
        assert!(ui_prompt_block(&pc).is_empty());
        let _ = fs::remove_dir_all(&pc);

        let game = tmp_dir("minigame", "phaser");
        let ui = ui_prompt_block(&game);
        assert!(ui.contains("【键盘 / 手柄导航与 HUD 状态更新】"), "{}", ui);
        assert!(!ui.contains("【试玩验证"), "UI 设计稿提示词不需要试玩流程");
        let _ = fs::remove_dir_all(&game);
    }

    #[test]
    fn game_design_prompt_block_includes_ux_norms() {
        let game = tmp_dir("minigame", "phaser");
        let block = crate::generator::game_design_prompt_block(&game);
        assert!(block.contains("【事件分级反馈（非战斗事件也要有手感）】"), "game_design_prompt_block 应注入事件分级反馈：{}", block);
        assert!(block.contains("【键盘 / 手柄导航与 HUD 状态更新】"), "game_design_prompt_block 应注入键盘 / 手柄导航规范");
        assert!(block.contains("【试玩验证"), "game_design_prompt_block 应注入试玩验证");
        let _ = fs::remove_dir_all(&game);
    }
}
