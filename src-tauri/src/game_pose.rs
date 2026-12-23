//! 小游戏角色 / 怪物动作姿态规范（find-skills 调研：meowa game-assets frame-animation、
//! wu-haotian34/2dimg2motion motion-prompt-patterns、layerai layer-sprite-animation、
//! scenario-labs scenario-sprite-animation；仅提炼为可执行的提示词与验收要求）。
//!
//! 覆盖主角 / NPC / 普通怪 / 精英 Boss 的：
//! 待机 idle、走路 walk、奔跑 run、跳跃 jump、普攻 / 劈砍 attack / slash、
//! 释放技能 / 大招 skill / ult、受击 hurt、死亡 death，以及闪避 / 格挡 / 出生 / 胜利等补充动作。

use std::path::Path;

/// 通用姿态锁定 + 全部动作的姿态节拍（完整版，注入设计卡 / 原型 / 代码提示词）。
pub const CHARACTER_ACTION_POSES_PROMPT: &str = "\
【角色 / 怪物动作姿态规范（精灵图与 2D 骨骼通用，硬性）】
A. 通用锁定（所有动作每帧都必须满足）：
1. 身份锁：同一角色的发型 / 脸 / 配色 / 盔甲服装 / 武器 / 比例 / 描边粗细在每一帧保持不变；只改变姿态、挤压拉伸、前后遮挡与节奏，不重画、不增减配饰、不换武器。
2. 朝向与镜像：素材只画一个朝向（横版默认面向屏幕右侧），程序按朝向在锚点处水平翻转；不要把每一帧画成左右翻面，不要镜像换手。
3. 固定画布与网格：一个动作一张精灵图，推荐 4 列 × 2 行 = 8 帧（技能 / 大招可用 4 列 × 4 行 = 16 帧）；每格等宽等高、角色完整在格内（武器 / 披风 / 尾巴 / 角 / 发丝不裁切、不跨格），安全留白约 8%；不要缩小角色去塞格子——攻击伸展需要空间时扩大整张画布 / 预留格子，不缩放角色。
4. 固定锚点与比例：脚底 / 底部基线在每格同一高度（anchor 约 x=50%、y=92%），同一格内角色大小一致；攻击可以更宽更低，但不能逐帧缩放；循环动作原地播放，位移由代码推进（root motion 解耦）。
5. 道具归属：声明并锁定 activeWeapon（主手固定屏幕左 / 右侧握持，手柄始终在该手，长度与样式不变）、carriedProp（背包 / 火把跟随手或腰微摆）、passiveAccessory（披风 / 项链 / 头盔冠饰贴在身体表面，不变成武器）、detachedProp（飞出物写清释放帧、轨迹、是否回收）；空手 / 盾牌保持原角色，不交换、不消失、不凭空多出第二把武器。
6. 背景与特效分离：纯白或单一纯色干净底（无地面投影、无场景、无渐变、无烟雾、无文字 / 水印 / 边框），供 Forge 自动抠成透明 PNG；大范围刀光 / 冲击波 / 粒子 / 尘土由独立特效层或代码绘制，不画进角色帧（贴身微光可烘焙但不得外溢）；受击闪白、残影、hitstop 由代码完成。
7. 节拍原则：不要每帧等量变化——蓄力 / 接触 / 停顿 / 收招要有明显快慢与停顿；接触帧剪影必须最清晰；循环动作首尾帧可无缝衔接；非循环动作最后一帧停在可读的收招 / 静止姿态。
B. 动作清单与姿态要点：
- 待机 idle（循环 2~4 帧，8~12fps）：小幅呼吸起伏（胸口 / 肩 ±2~4px，整体宽高变化 ≤5%），脚底基线不动，重心落在双脚间，武器自然垂放或轻握；可加眨眼 / 轻微浮动 / 披风尾巴轻摆；不要大位移或转圈。
- 走路 walk（循环 6~8 帧，10~12fps）：接触 → 下沉 → 过渡（passing，一腿支撑一腿抬膝）→ 上升 → 反向接触；双脚交替明显、支撑脚贴地不滑、身体小幅上下起伏；手臂与对侧腿反向摆动；重心略前倾；原地循环，披风 / 尾巴 / 长发滞后跟随。
- 奔跑 run（循环 6~8 帧，12~16fps）：身体前倾 10~20°，步幅更大、摆臂幅度大；含腾空帧（双脚离地）与落地压缩帧；抬膝明显、脚底基线仍固定；比 walk 节奏更快、更有冲势，原地循环。
- 跳跃 jump（起跳 → 上升 → 滞空 → 下落 → 落地，4~6 帧或分段）：起跳屈膝蓄力后蹬地伸展；滞空收腿 / 屈膝、双臂张开保持平衡；下落伸腿准备落地；落地深蹲缓冲再回到待机 / 奔跑。高度由代码物理控制，美术只表现各阶段剪影与起跳 / 落地事件帧；角色仍在格内基线附近，不要整张画布上下漂移。
- 普攻 / 劈砍 attack / slash（非循环 8 帧）：守备 → 前摇蓄力 2~4 帧（膝盖弯曲、躯干后仰、持武器手向后上方拉起、另一手平衡）→ 加速挥出 1~3 帧（武器沿弧线划过身体前方）→ 命中帧（伸展最大、剪影最清晰、武器 / 拳 / 爪 / 角到达接触点、身体前倾、前脚支撑）→ 命中停顿 / 跟随 2~5 帧（保持一致或微变、可压低重心）→ 收招 3~6 帧回到守备。标记命中帧（命中帧 = 事件帧，触发伤害 / 特效 / 音效 / hitstop）；连续技每段独立且回到同一守备姿态，段间留 0.15~0.3s 停顿。
- 释放技能 / 大招 skill / ult（非循环 8~16 帧或拆 2~3 段）：起手蓄力（下蹲 / 收剑 / 聚气 / 抬手 2~4 帧，衣摆披风向外鼓）→ 释放帧（动作幅度最大：跃起 / 前冲 / 双臂或双手举武器 / 掌心推出，剪影最大最清晰，明确技能方向）→ 命中 / 持续帧（保持姿态 2~4 帧、身体前倾）→ 收招回到待机 / 守备。技能姿态要与普攻明显区分（标志性的蓄力 / 跃起 / 展臂 / 全屏挥砍）；技能期间锁定移动输入，收招后可衔接连招；大范围技能特效、震屏、hitstop 由独立特效层 / 代码完成，角色帧只负责动作本身。
- 受击 hurt（非循环 3~5 帧）：冲击 → 后仰 / 侧扭 / 缩身（头与躯干后倾、双臂张开或护胸、可后退半步但脚不离开基线）→ 轻微回弹 → 恢复待机；脸 / 眼可夸张但身份不变；配饰滞后；不要整帧透明消失或被打飞超出格子（击退位移与闪白由代码完成）。
- 死亡 death（非循环 5~8 帧）：失衡 → 倒下（屈膝跪地 / 侧倒 / 武器脱手或插地）→ 落地 / 扬起尘土（尘土特效分离）→ 最后一帧静止停留数帧、姿态完整可读；不要回环，不要最后一帧突然消失（消散由代码或独立特效负责）。
- 补充动作（按玩法需要登记）：闪避 / 冲刺 dodge（压低重心前倾冲刺，残影由代码生成）；格挡 block（举盾 / 横剑护身，脚不动，剪影清晰保持数帧）；眩晕 stagger（摇晃低头）；出生 spawn（从小 / 蜷缩 → 展开到待机）；胜利 victory（收招举武器 / 回望）。
- 怪物 / NPC：非人形态先声明 activeFeature（角 / 爪 / 颚 / 尾 / 壳 / 腹 / 全身）与 anchorSurface（脚底 / 底部肉垫 / 四足 / 尾根），不要凭空加人形手臂；四足怪用前后脚接触 / 过渡节奏；飞行怪保持悬停基线；Boss 体型大但脚底锚点不变；普通怪动作更简单直接，精英怪可加蓄力与咆哮起手；NPC 可只做待机 / 交互 / 受击，不做攻击。
C. 交付规格：动作表写清 动作名 / 帧区间 / fps / 是否循环 / 命中或事件帧 / 攻击距离 / 锚点；精灵图按固定网格排帧（约定 4 列 × 2 行 = 8 帧、每格一个完整动作帧），实际网格以资产库实测 `demoRows × demoCols` 为准，代码禁止硬编码 5×5 猜测。
D. 验收：连续播放检查身份不漂移、脚底不滑不缩放、武器手不换、接触帧最清晰、接触 / 停顿 / 收招有节奏、循环首尾无缝、受击 / 死亡不穿帮；主角与敌人都要有完整姿态，至少覆盖待机 / 移动 / 攻击 / 受击 / 死亡（有技能则技能）。";

/// 按动作名挑出对应姿态提示（用于资产生图提示词，避免每张动画图都塞完整清单）。
pub fn pose_spec_for_actions(actions: &str, name: &str, usage: &str) -> String {
    let hay = format!("{} {} {}", actions, name, usage).to_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| hay.contains(k));
    let mut out: Vec<&str> = Vec::new();
    if has(&["idle", "待机", "站立", "呼吸"]) {
        out.push("待机 idle（2~4 帧循环）：小幅呼吸起伏（整体宽高变化 ≤5%），脚底基线不动，重心落在双脚间，武器自然垂放 / 轻握，披风尾巴轻摆，不要大位移。");
    }
    if has(&["walk", "走路", "行走", "移动"]) {
        out.push("走路 walk（6~8 帧循环）：接触 → 下沉 → 过渡抬膝 → 上升 → 反向接触；双脚交替、支撑脚贴地不滑、身体小幅起伏，手臂与对侧腿反向摆动，原地循环。");
    }
    if has(&["run", "奔跑", "跑步", "冲刺"]) {
        out.push("奔跑 run（6~8 帧循环）：身体前倾 10~20°、步幅与摆臂更大、含双脚离地的腾空帧与落地压缩帧，抬膝明显，脚底基线固定，原地循环。");
    }
    if has(&["jump", "跳跃", "跳"]) {
        out.push("跳跃 jump（起跳 → 上升 → 滞空 → 下落 → 落地 4~6 帧）：起跳屈膝蓄力后蹬地伸展；滞空收腿屈膝、双臂张开平衡；下落伸腿准备；落地深蹲缓冲；高度由代码物理控制，角色仍在基线附近。");
    }
    if has(&["attack", "slash", "劈砍", "攻击", "普攻", "挥砍", "斩"]) {
        out.push("普攻 / 劈砍 attack/slash（非循环 8 帧）：守备 → 前摇蓄力 2~4 帧（屈膝、躯干后仰、持武器手向后上方拉起、另一手平衡）→ 加速挥出 1~3 帧 → 命中帧（伸展最大、剪影最清晰、武器到接触点、身体前倾、前脚支撑）→ 命中停顿 / 跟随 2~5 帧 → 收招回到守备；主手固定、武器长度不变，命中帧最清晰。");
    }
    if has(&["skill", "ult", "技能", "大招", "觉醒"]) {
        out.push("释放技能 / 大招 skill/ult（非循环 8~16 帧或分段）：起手蓄力 2~4 帧（下蹲 / 收剑 / 聚气 / 抬手、披风外鼓）→ 释放帧（动作最大：跃起 / 前冲 / 双手举武器 / 掌推，剪影最大最清晰、方向明确）→ 命中 / 持续帧 2~4 帧 → 收招回到待机；姿态要与普攻明显区分，大范围特效与震屏由独立层完成，不画进角色帧。");
    }
    if has(&["hurt", "受击", "被打", "受伤"]) {
        out.push("受击 hurt（非循环 3~5 帧）：冲击 → 后仰 / 侧扭 / 缩身（双臂张开或护胸、可后退半步但脚不离基线）→ 回弹 → 恢复待机；身份不变，闪白与击退位移由代码完成，不消失不出格。");
    }
    if has(&["death", "die", "dead", "死亡", "倒下"]) {
        out.push("死亡 death（非循环 5~8 帧）：失衡 → 倒下（屈膝跪地 / 侧倒 / 武器脱手插地）→ 落地 → 最后一帧静止停留数帧、姿态完整可读；不回环，最后一帧不突然消失。");
    }
    if has(&["dodge", "闪避", "闪身"]) {
        out.push("闪避 dodge（3~5 帧）：压低重心前倾快速位移姿态，残影由代码生成。");
    }
    if has(&["block", "格挡", "防御", "举盾"]) {
        out.push("格挡 block（3~5 帧）：举盾 / 横剑护身，脚不动，守护剪影清晰保持数帧。");
    }
    if has(&["spawn", "born", "出生", "登场"]) {
        out.push("出生 spawn（5~8 帧）：从小 / 蜷缩 / 传送门 → 展开到待机最终与待机帧一致。");
    }
    if out.is_empty() {
        out.push("按动作名选择：待机呼吸 / 走路交替 / 奔跑前倾腾空 / 攻击前摇-命中-收招 / 技能蓄力-释放-收招 / 受击后仰回弹 / 死亡倒下静止，并写清帧区间与命中事件帧。");
    }
    format!(
        "【动作姿态（{actions}）】每张图一个动作（若一张表含多个动作，按行分区并写清起止帧）；{}\n通用锁定：同一角色每帧身份 / 服装 / 武器不变；单一朝向；固定 4 列 × 2 行网格、每格等大完整不裁切；脚底基线固定、角色大小一致（允许更宽更低，不缩小角色）；主手固定握持武器不换手；纯白或纯色干净底（无地面投影 / 无文字 / 无边框 / 无场景，自动抠成透明 PNG）；大范围刀光 / 粒子和受击闪白不画进角色帧；接触帧剪影最清晰，动作有蓄力 / 停顿 / 收招节奏。",
        out.join(" ")
    )
}

/// 给设计卡 / 原型 / 代码提示词注入完整姿态规范（仅小游戏；非小游戏返回空串）。
pub fn pose_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    format!("\n\n---\n{}\n", CHARACTER_ACTION_POSES_PROMPT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn pose_specs_cover_core_actions_and_prompt_block_is_minigame_only() {
        let all = pose_spec_for_actions("idle, walk, run, jump, attack, slash, skill, ult, hurt, death", "主角动作", "");
        for want in ["待机", "走路", "奔跑", "跳跃", "劈砍", "释放技能", "受击", "死亡", "4 列 × 2 行", "主手固定"] {
            assert!(all.contains(want), "缺少 {}: {}", want, all);
        }
        let attack = pose_spec_for_actions("attack, slash", "主角劈砍 / 攻击动作", "");
        assert!(attack.contains("前摇蓄力") && attack.contains("命中帧") && attack.contains("收招"), "{}", attack);
        assert!(!attack.contains("死亡 death"), "{}", attack);
        let hurt = pose_spec_for_actions("attack, hurt", "敌人攻击 / 受击动作", "");
        assert!(hurt.contains("受击 hurt") && hurt.contains("普攻 / 劈砍"), "{}", hurt);
        assert!(CHARACTER_ACTION_POSES_PROMPT.contains("怪物 / NPC") && CHARACTER_ACTION_POSES_PROMPT.contains("activeFeature"));

        let root = std::env::temp_dir().join(format!("forge-pose-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join(".forge")).unwrap();
        fs::write(root.join(".forge/project.json"), r#"{"name":"姿态","kind":"minigame","frontend":"phaser","orientation":"landscape"}"#).unwrap();
        let block = pose_prompt_block(&root);
        assert!(block.contains("角色 / 怪物动作姿态规范"), "{}", block);
        let pc = root.join("pc");
        fs::create_dir_all(pc.join(".forge")).unwrap();
        fs::write(pc.join(".forge/project.json"), r#"{"name":"pc","kind":"pc"}"#).unwrap();
        assert!(pose_prompt_block(&pc).is_empty());
        let _ = fs::remove_dir_all(root);
    }
}
