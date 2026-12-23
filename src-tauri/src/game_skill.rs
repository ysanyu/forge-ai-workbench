//! 小游戏技能机制与英雄动作（技能 = 英雄动作关键帧 + 独立特效层 + 命中反馈，不是整张精灵图贴图）。
//!
//! 调研来源（find-skills 找的公开技能文档）：
//! - scenario-sprite-animation：精灵图要有明确网格（行列 / 帧数 / 固定格）、无文字水印、单帧可切，单动作一张表；
//! - game-character-sprites：固定帧尺寸、逐动作条带、动作单独生成与 QA；
//! - meowa game-assets（frame-animation / game-integration / vfx）：
//!   动作元数据（anchor / 关键帧 / 攻击距离 / 事件帧）、状态机（锁定 / 输入缓冲 / 取消窗口）、
//!   命中反馈（hitstop / 受击闪白 / 屏幕震动 / 命中火花 / 击退）、
//!   VFX 归属拆分（贴身的火花 / 发光可烘焙进角色帧；大面积冲击波 / 剑气 / 地面波用独立 VFX 精灵由代码控制位置 / 缩放 / 淡出）；
//! - twglhk skill-design / fx-craft：技能是「停止普攻、做一件标志性的事」，前摇 → 命中 → 收招分段，画面与音效同帧命中。

use std::path::Path;

/// 技能机制通用说明（供提示词与设计卡复用）。
pub const SKILL_MECHANISM_PROMPT: &str = "技能不是一张铺满屏幕的贴图，而是「英雄动作关键帧 + 独立特效层 + 命中反馈」的组合：角色切到技能动作（精灵图逐帧或骨骼 clip，按时间轴分 前摇 → 命中 → 收招 三段，命中帧单独标出），命中瞬间在命中点生成独立特效（刀光弧线 / 冲击波 / 粒子 / 屏幕震动 / 命中停顿 hitstop / 伤害飘字），并锁定该帧触发伤害判定、特效与音效；技能期间锁定移动输入，收招后可衔接取消 / 连招。精灵图必须按固定网格（行列 × 帧）单帧裁切使用，严禁把整张精灵图放大当技能底图或全屏特效。";

/// 专项检查定义（id, 名称, 期望, 验证建议）。
pub const SKILL_CHECK_DEF: (&str, &str, &str, &str) = (
    "skillMechanism",
    "技能机制与英雄动作",
    "每个技能由英雄动作（精灵图逐帧或骨骼动画）按 前摇 → 命中 → 收招 分段驱动，命中帧触发独立特效层与伤害判定；精灵图按固定网格单帧裁切，整张精灵图不能当技能 / 特效底图；技能期间锁定输入、收招可衔接连招，命中帧有 hitstop / 闪烁 / 震动 / 飘字等反馈。",
    "逐帧检查技能演出：英雄是否实际播放技能动作（不是静图 / 整表拉伸）、命中帧是否与特效 / 伤害 / 音效同帧、特效是否独立分层（而非整张精灵图铺满）、技能结束后能否正常回到待机 / 连招。",
);

/// 玩法设计卡里的「技能机制与英雄动作」Markdown 段落（自动注入）。
pub fn skill_markdown_block(engine: &str) -> String {
    let (_, label, expected, hint) = SKILL_CHECK_DEF;
    let engine_note = match engine.trim() {
        "three" => "Three.js（3D）落地要点：角色用 GLB 动画（`AnimationMixer` + `clipAction`，按 `attack / slash / skill` clip 名前查找）或精灵图帧序列；技能分段用 `mixer` 的 `crossFadeTo` 或在 `update` 里按 clip 时间判断命中帧（`clip.duration * 0.35~0.5`），命中帧调用 `applySkillDamage()` 并生成独立特效（`Mesh`/`Sprite` + 代码粒子 + 短暂 `hitstop` + 相机震动）；大面积刀光 / 冲击波用独立特效模型或贴图由代码控制位置 / 缩放 / 淡出，不要把角色动作表贴满全屏。",
        _ => "2D 引擎（Phaser / PixiJS / 原生 Canvas）落地要点：角色用精灵图帧序列或骨骼（Spine / DragonBones / 代码骨骼）；技能分 前摇 → 命中 → 收招 三帧区间（`frames: attack 4-7` 等），命中帧回调里生成独立特效（Additive 精灵 / 粒子 / 刀光弧线 / 冲击波），加 `hitstop` 冻结 60~120ms、目标闪烁、相机震动、伤害飘字；角色精灵用 `setFrame` / 帧矩形从固定网格里取单帧，禁止用整张精灵图当背景或全屏特效。",
    };
    format!(
        "## 9. 技能机制与英雄动作（自动注入）\n{}\n### 落地要点（按当前引擎）\n{}\n### 专项检查：{}\n- 期望：{}\n- 验证：{}\n",
        SKILL_MECHANISM_PROMPT, engine_note, label, expected, hint
    )
}

/// 给对话 / 原型 / 代码提示词注入技能机制要求（仅小游戏；非小游戏返回空串）。
pub fn skill_mechanism_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    let (_, label, _, _) = SKILL_CHECK_DEF;
    format!(
        "\n\n---\n【小游戏技能机制与英雄动作（专项检查「{label}」，仅本机）】\n{}\n{}\n硬性要求：技能 / 劈砍必须由英雄动作关键帧驱动（精灵图按固定网格逐帧取单帧，或骨骼 clip 播放），并按 前摇 → 命中 → 收招 分段；命中帧同帧触发伤害判定、独立特效层（刀光 / 冲击波 / 粒子）与音效，配 hitstop / 受击闪烁 / 屏幕震动 / 伤害飘字；不要用整张精灵图铺满当技能特效或背景，也不要用静态图代替动作；精灵图不能带文字 / 水印，格子要等宽等高、动作连续。\n",
        SKILL_MECHANISM_PROMPT,
        engine_note(engine),
        label = label,
    )
}

fn engine_note(engine: &str) -> String {
    match engine.trim() {
        "three" => "Three.js 落地：GLB 动画 clip（attack / slash / skill）+ AnimationMixer，命中帧由 clip 时间换算，特效用独立 Mesh / Sprite / 粒子并叠加 hitstop 与相机震动；本地无 HDRI 或动画素材时用代码骨骼 / 帧序列兜底，不引用联网资源。".to_string(),
        _ => "2D 引擎落地：精灵图帧区间（如 attack 4-7）+ 命中帧回调 + 独立特效层（Additive 刀光 / 粒子 / 冲击波）+ hitstop / 闪烁 / 震动 / 飘字；禁用整张精灵图做全屏背景。".to_string(),
    }
}

/// 检查设计稿 / 原型里是否把已确认的精灵图 / 骨骼动画整张当技能或全屏特效底图。
/// 只做保守的静态扫描：命中「背景里引用了动画资产 + 尺寸铺满（cover / ≥ 90% / 100%）」才报。
/// 返回问题列表。
pub fn spritesheet_fullbleed_issues(html: &str, anim_file_names: &[String]) -> Vec<String> {
    let mut issues = Vec::new();
    if anim_file_names.is_empty() {
        return issues;
    }
    let lower = html.to_lowercase();
    for name in anim_file_names {
        let n = name.to_lowercase();
        if n.is_empty() || !lower.contains(&n) {
            continue;
        }
        // 逐个出现位置检查它是否处在「铺满」的 background 简写里
        let mut from = 0usize;
        let mut hit = false;
        while let Some(pos) = lower[from..].find(&n) {
            let abs = from + pos;
            from = abs + n.len();
            let line_start = lower[..abs].rfind(';').map(|i| i + 1).unwrap_or(0);
            let snippet = &lower[line_start..(abs + 180).min(lower.len())];
            let is_bg_url = snippet.contains("url(") || snippet.contains("background");
            if !is_bg_url {
                continue;
            }
            // background 简写里 "/" 后面的尺寸，或 background-size 单独声明
            let full = snippet.contains("/cover")
                || snippet.contains("/100%")
                || snippet.contains("/ 100%")
                || snippet.contains("background-size:cover")
                || snippet.contains("background-size: cover")
                || snippet.contains("background-size:100%")
                || snippet.contains("background-size: 100%")
                || snippet.contains("background-size:90%")
                || snippet.contains("background-size:con");
            if full {
                hit = true;
                break;
            }
            // 百分比尺寸：/NN% 中 90 <= NN <= 130 视为铺满（≈单张全图）；
            // 200% / 300% / 400% / 500% 是精灵图网格取单帧（background-size 放大取格），不算铺满
            for m in snippet.match_indices('/') {
                let rest = &snippet[m.0 + 1..];
                let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(v) = num.parse::<u32>() {
                    if (90..=130).contains(&v) {
                        hit = true;
                        break;
                    }
                }
            }
            if hit {
                break;
            }
        }
        if hit {
            issues.push(format!(
                "设计稿把动画资产「{}」整张铺满当技能 / 全屏特效底图：精灵图 / 骨骼图只能按固定网格单帧裁切给角色动作用（background-position / 帧矩形），技能特效要用独立特效层（刀光 / 冲击波 / 粒子 / 代码绘制），不能整张贴满画面。",
                name
            ));
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_game_dir(root: &Path, engine: &str) -> std::path::PathBuf {
        let dir = root.join(format!("skill-{}", engine));
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = serde_json::json!({
            "name": "技能测试",
            "kind": "minigame",
            "frontend": engine,
            "orientation": "landscape",
            "description": "技能机制测试",
        });
        fs::write(
            dir.join(".forge/project.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn skill_prompt_is_minigame_only_and_forbids_sheet_as_vfx() {
        let root = std::env::temp_dir().join(format!("forge-skill-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let three = make_game_dir(&root, "three");
        let block = skill_mechanism_prompt_block(&three);
        assert!(block.contains("技能机制与英雄动作"), "{}", block);
        assert!(block.contains("前摇 → 命中 → 收招"), "{}", block);
        assert!(block.contains("不要用整张精灵图铺满"), "{}", block);
        assert!(block.contains("AnimationMixer"), "{}", block);
        let phaser = make_game_dir(&root, "phaser");
        let block2 = skill_mechanism_prompt_block(&phaser);
        assert!(block2.contains("frame") || block2.contains("帧区间"), "{}", block2);

        let pc = root.join("pc-app");
        fs::create_dir_all(pc.join(".forge")).unwrap();
        fs::write(pc.join(".forge/project.json"), r#"{"name":"pc","kind":"pc"}"#).unwrap();
        assert!(skill_mechanism_prompt_block(&pc).is_empty());

        let md = skill_markdown_block("three");
        assert!(md.contains("## 9. 技能机制与英雄动作"), "{}", md);
        assert!(md.contains("hitstop"), "{}", md);
        let (id, label, expected, hint) = SKILL_CHECK_DEF;
        assert_eq!(id, "skillMechanism");
        assert_eq!(label, "技能机制与英雄动作");
        assert!(expected.contains("前摇") && hint.contains("命中帧"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fullbleed_spritesheet_usage_is_flagged_but_frame_crop_is_not() {
        let names = vec!["gen-action-skill.png".to_string(), "gen-fx-slash.png".to_string()];
        // 整张铺满（复现炫酷打斗设计稿 .radial 的写法）→ 报错
        let bad = ".ultfx .radial{background:url(../../game-asset-previews/gen-action-skill.png) 50% 50%/118% no-repeat}";
        let issues = spritesheet_fullbleed_issues(bad, &names);
        assert_eq!(issues.len(), 1, "{:?}", issues);
        assert!(issues[0].contains("整张铺满"), "{:?}", issues);
        // cover 也报
        assert_eq!(
            spritesheet_fullbleed_issues(
                ".fx{background:url(gen-fx-slash.png) center/cover no-repeat}",
                &names
            )
            .len(),
            1
        );
        // 单帧裁切（300% 网格取帧）不报；整张图用于普通 <img> 角色展示也不报
        let good = ".hero-ent.ult{background:url(../../game-asset-previews/gen-action-skill.png) 50% 50%/300% no-repeat}";
        assert!(spritesheet_fullbleed_issues(good, &names).is_empty());
        let img = "<img src=\"../../game-asset-previews/gen-action-skill.png\" alt=\"技能动作\">";
        assert!(spritesheet_fullbleed_issues(img, &names).is_empty());
        // 未引用动画资产不报
        assert!(spritesheet_fullbleed_issues(".x{background:url(gen-scene-main.png) center/cover}", &names).is_empty());
    }
}
