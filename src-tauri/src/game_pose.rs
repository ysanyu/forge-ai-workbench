//! 小游戏角色 / 怪物动作姿态规范（find-skills 调研：meowa game-assets frame-animation、
//! wu-haotian34/2dimg2motion motion-prompt-patterns、layerai layer-sprite-animation、
//! scenario-labs scenario-sprite-animation；仅提炼为可执行的逐格帧计划与验收要求）。
//!
//! v2.33.161 修正：规范里的节拍不再是「2~4 帧 + 1~3 帧 + …」这种加起来超过实际精灵图格数的区间，
//! 而是每个动作一份**精确到每一格**的帧计划（PosePlan）：多少列 × 多少行、每格画哪个姿态、
//! 第几格命中、fps、是否循环。生图提示词逐格列出画面；演示动图直接按计划网格切帧；
//! 生成后逐格结构质检（空格 / 多格几乎相同）不过关就打回重出。

use serde::{Deserialize, Serialize};
use std::path::Path;

/// 通用姿态锁定 + 全部动作的逐格帧计划说明（注入设计卡 / 原型 / 代码提示词）。
pub const CHARACTER_ACTION_POSES_PROMPT: &str = "\
【角色 / 怪物动作姿态规范（精灵图与 2D 骨骼通用，硬性）】
A. 通用锁定（所有动作每帧都必须满足）：
1. 身份锁：同一角色的发型 / 脸 / 配色 / 盔甲服装 / 武器 / 比例 / 描边粗细在每一帧保持不变；只改变姿态、挤压拉伸、前后遮挡与节奏，不重画、不增减配饰、不换武器。
2. 朝向与镜像：素材只画一个朝向（横版默认面向屏幕右侧），程序按朝向在脚底锚点处水平翻转；不要把每一帧画成左右翻面，不要镜像换手。
3. 固定画布与网格：一个动作一张精灵图，帧数与网格按下面动作计划固定（默认 4×2 = 8 帧，或 2×2 = 4 帧 / 4×3 = 12 帧）；每格等宽等高、角色完整在格内（武器 / 披风 / 尾巴 / 角 / 发丝不裁切、不跨格）；不要缩小角色去塞格子——需要更大伸展就扩大整张画布，不缩放角色。
4. 固定锚点与比例：脚底 / 底部基线在每格同一高度（anchor 约 x=50%、y=92%），同一格内角色大小一致；攻击可以更宽更低，但不能逐帧缩放；循环动作原地播放，位移由代码推进。
5. 道具归属：锁定 activeWeapon（主手固定屏幕一侧握持，手柄始终在该手，长度样式不变）、carriedProp（跟随手 / 腰微摆）、passiveAccessory（披风 / 头盔冠饰贴身体表面，不变武器）、detachedProp（飞出物写清释放帧与轨迹）；空手 / 盾牌保持原角色，不交换、不消失、不凭空多出武器。
6. 背景与特效分离：纯白或单一纯色干净底（无地面投影 / 无场景 / 无渐变 / 无烟雾 / 无文字 / 无水印 / 无边框），供 Forge 自动抠成透明 PNG；大范围刀光 / 冲击波 / 粒子 / 尘土由独立特效层或代码绘制，不画进角色帧；受击闪白、残影、hitstop 由代码完成。
7. 节拍原则：按逐格计划画出「蓄力 / 接触 / 停顿 / 收招」的明显变化；接触帧剪影最清晰；循环动作首尾可衔接；非循环动作最后一格停在可读的收招 / 静止姿态；相邻格不得完全一样（计划里的静止停留格除外）。
B. 动作逐格帧计划（每格对应精灵图上的一个格子，按从左到右、从上到下编号）：
- 待机 idle（2×2 = 4 帧循环，8fps）：① 中性站姿 ② 吸气 / 肩微抬 ③ 呼气 / 身体微沉 ④ 回中（整体幅度 ≤5%，脚底不动）。
- 走路 walk（4×2 = 8 帧循环，10fps）：① 左脚前接触 ② 重心下沉 ③ 右腿过渡抬膝 ④ 蹬地上升 ⑤ 右脚前接触 ⑥ 重心下沉 ⑦ 左腿过渡抬膝 ⑧ 蹬地上升（支撑脚贴地不滑、手臂与对侧腿反向）。
- 奔跑 run（4×2 = 8 帧循环，14fps）：① 左脚落地接触 ② 下压蓄力 ③ 蹬离 / 右膝前抬 ④ 腾空 ⑤ 右脚落地接触 ⑥ 下压蓄力 ⑦ 蹬离 / 左膝前抬 ⑧ 腾空（身体前倾 10~20°、摆臂大）。
- 跳跃 jump（4×2 = 8 帧单次，12fps）：① 屈膝蓄力 ② 蹬地伸展 ③ 上升收臂 ④ 滞空收腿张臂 ⑤ 滞空顶点 ⑥ 下落伸腿 ⑦ 落地压缩 ⑧ 缓冲回稳（高度由代码物理控制）。
- 普攻 / 劈砍 attack（4×2 = 8 帧单次，14fps，命中帧 = 第 5 格）：① 守备站姿 ② 前摇蓄力（屈膝后仰、武器后拉）③ 前摇峰值 ④ 加速挥出 ⑤ 命中帧（伸展最大、剪影最清晰、武器到接触点）⑥ 命中停顿 / 跟随 ⑦ 收招 ⑧ 回守备。
- 技能 / 大招 skill（4×2 = 8 帧单次，12fps，命中帧 = 第 5 格）：① 起手守备 ② 蓄力下沉 ③ 蓄力峰值（聚气 / 举武器）④ 释放启动 ⑤ 释放最大帧（跃起 / 前冲 / 双臂推出，命中点）⑥ 命中 / 持续保持 ⑦ 收招 ⑧ 回待机。
- 受击 hurt（2×2 = 4 帧单次，14fps）：① 受击冲击 ② 后仰 / 侧扭 ③ 回弹 ④ 恢复待机（脚不离基线，闪白击退由代码）。
- 死亡 death（4×2 = 8 帧单次，10fps）：① 失衡 ② 踉跄 ③ 屈膝 ④ 倾倒 ⑤ 倒地接触 ⑥ 落地稳住 ⑦ 静止 ⑧ 静止停留（不回环、最后一帧不消失）。
- 特效序列 effect（4×2 = 8 帧单次，16fps，命中帧 = 第 5 格）：① 起手细弧 ② 弧光展开 ③ 主弧成形 ④ 刀光加速 ⑤ 命中爆点 ⑥ 余光扩散 ⑦ 消散 ⑧ 只剩微弱余辉。
- 敌人攻击 + 受击（合并表 4×3 = 12 帧单次，12fps，攻击命中帧 = 第 5 格）：第 1 行 ① 守备 ② 攻击前摇 ③ 前摇峰值 ④ 加速挥出；第 2 行 ⑤ 命中帧 ⑥ 命中停顿 ⑦ 收招 ⑧ 回守备；第 3 行 ⑨ 受击冲击 ⑩ 后仰 ⑪ 回弹 ⑫ 受击恢复。
- 补充动作（按玩法需要）：闪避 dodge 2×2 = 4 帧（压低冲刺 → 残影位移 → 回位）；格挡 block 2×2 = 4 帧（起手 → 举盾护身 → 保持 → 放下）；出生 spawn 4×2 = 8 帧（蜷缩 / 种子 → 展开 → 待机）；胜利 victory 2×2 = 4 帧（收招 → 举武器 → 保持）。
- 怪物 / NPC：非人形态先声明 activeFeature（角 / 爪 / 颚 / 尾 / 壳 / 腹 / 全身）与 anchorSurface（脚底 / 底部肉垫 / 四足 / 尾根），不要凭空加人形手臂；四足怪用前后脚接触 / 过渡节奏；飞行怪保持悬停基线；Boss 体型大但脚底锚点不变；普通怪动作更简单直接，精英怪可加蓄力与咆哮起手；NPC 可只做待机 / 交互 / 受击，不做攻击。
C. 交付规格：每张精灵图按 PosePlan 的列 × 行与逐格列表生成，不得改格数；资产库记录 `demoRows × demoCols` 与帧计划，代码按实测网格切帧（禁止硬编码 5×5 猜测），命中帧按计划第 N 格绑定伤害 / 特效 / 音效 / hitstop。
D. 验收：逐格检查每一格都有完整姿态且相邻格变化清楚（不能空格 / 多格几乎相同）；连续播放检查身份不漂移、脚底不滑不缩放、武器手不换、接触帧最清晰、循环首尾无缝；主角与敌人 / 普通怪 / 精英怪都要有可见立绘与对应动作。";

/// 一个动作的精确逐格帧计划。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PosePlan {
    /// attack / skill / walk / run / jump / idle / hurt / death / effect / enemy_attack_hurt / generic …
    pub action: String,
    pub label: String,
    /// 精灵图行数（纵向格数）。
    pub rows: u32,
    /// 精灵图列数（每行格数）。
    pub cols: u32,
    pub frames: u32,
    pub fps: u32,
    pub looping: bool,
    /// 命中帧（1 为 first frame；0 = 无命中帧）。
    pub hit_frame: u32,
    /// 每一格画面说明（长度 = rows * cols）。
    pub cells: Vec<String>,
}

fn cell_list(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|s| s.to_string()).collect()
}

fn plan(
    action: &str,
    label: &str,
    rows: u32,
    cols: u32,
    fps: u32,
    looping: bool,
    hit_frame: u32,
    cells: &[&str],
) -> PosePlan {
    let mut cells = cell_list(cells);
    let frames = rows * cols;
    // 兜底：cell 数与网格不一致时截断 / 补齐为「延续上一格姿态」
    cells.resize(frames as usize, "保持上一格姿态".to_string());
    PosePlan {
        action: action.to_string(),
        label: label.to_string(),
        rows,
        cols,
        frames,
        fps,
        looping,
        hit_frame,
        cells,
    }
}

pub fn idle_plan() -> PosePlan {
    plan(
        "idle",
        "待机 idle",
        2,
        2,
        8,
        true,
        0,
        &["中性站姿", "吸气 / 肩微抬", "呼气 / 身体微沉", "回中站姿"],
    )
}

pub fn walk_plan() -> PosePlan {
    plan(
        "walk",
        "走路 walk",
        2,
        4,
        10,
        true,
        0,
        &[
            "左脚前接触", "重心下沉", "右腿过渡抬膝", "蹬地上升",
            "右脚前接触", "重心下沉", "左腿过渡抬膝", "蹬地上升",
        ],
    )
}

pub fn run_plan() -> PosePlan {
    plan(
        "run",
        "奔跑 run",
        2,
        4,
        14,
        true,
        0,
        &[
            "左脚落地接触", "下压蓄力", "蹬离 / 右膝前抬", "腾空",
            "右脚落地接触", "下压蓄力", "蹬离 / 左膝前抬", "腾空",
        ],
    )
}

pub fn jump_plan() -> PosePlan {
    plan(
        "jump",
        "跳跃 jump",
        2,
        4,
        12,
        false,
        0,
        &[
            "屈膝蓄力", "蹬地伸展", "上升收臂", "滞空收腿张臂",
            "滞空顶点", "下落伸腿", "落地压缩", "缓冲回稳",
        ],
    )
}

pub fn attack_plan() -> PosePlan {
    plan(
        "attack",
        "普攻 / 劈砍 attack",
        2,
        4,
        14,
        false,
        5,
        &[
            "守备站姿", "前摇蓄力（屈膝后仰、武器后拉）", "前摇峰值", "加速挥出",
            "命中帧（伸展最大、剪影最清晰）", "命中停顿 / 跟随", "收招", "回守备",
        ],
    )
}

pub fn skill_plan() -> PosePlan {
    plan(
        "skill",
        "技能 / 大招 skill",
        2,
        4,
        12,
        false,
        5,
        &[
            "起手守备", "蓄力下沉", "蓄力峰值（聚气 / 举武器）", "释放启动",
            "释放最大帧（命中点）", "命中 / 持续保持", "收招", "回待机",
        ],
    )
}

pub fn hurt_plan() -> PosePlan {
    plan(
        "hurt",
        "受击 hurt",
        2,
        2,
        14,
        false,
        0,
        &["受击冲击", "后仰 / 侧扭", "回弹", "恢复待机"],
    )
}

pub fn death_plan() -> PosePlan {
    plan(
        "death",
        "死亡 death",
        2,
        4,
        10,
        false,
        0,
        &[
            "失衡", "踉跄", "屈膝", "倾倒",
            "倒地接触", "落地稳住", "静止", "静止停留",
        ],
    )
}

pub fn effect_plan() -> PosePlan {
    plan(
        "effect",
        "特效序列 effect",
        2,
        4,
        16,
        false,
        5,
        &[
            "起手细弧", "弧光展开", "主弧成形", "刀光加速",
            "命中爆点", "余光扩散", "消散", "只剩微弱余辉",
        ],
    )
}

pub fn enemy_attack_hurt_plan() -> PosePlan {
    plan(
        "enemyAttackHurt",
        "敌人攻击 + 受击",
        3,
        4,
        12,
        false,
        5,
        &[
            "守备站姿", "攻击前摇", "前摇峰值", "加速挥出",
            "命中帧", "命中停顿", "收招", "回守备",
            "受击冲击", "后仰 / 侧扭", "受击回弹", "受击恢复",
        ],
    )
}

pub fn dodge_plan() -> PosePlan {
    plan("dodge", "闪避 dodge", 2, 2, 14, false, 0, &["压低重心", "前冲", "残影位移", "回位"])
}

pub fn block_plan() -> PosePlan {
    plan("block", "格挡 block", 2, 2, 10, false, 0, &["起手", "举盾护身", "保持护身", "放下"])
}

pub fn spawn_plan() -> PosePlan {
    plan(
        "spawn",
        "出生 spawn",
        2,
        4,
        10,
        false,
        0,
        &["蜷缩 / 种子", "微光展开", "半身展开", "起身", "完全展开", "调整站姿", "待机衔接", "待机"],
    )
}

pub fn victory_plan() -> PosePlan {
    plan("victory", "胜利 victory", 2, 2, 8, false, 0, &["收招", "举武器", "保持欢呼", "回待机"])
}

/// 通用兜底：4×2 = 8 帧的起手 → 蓄力 → 释放 → 命中 → 收招。
pub fn generic_plan(label: &str) -> PosePlan {
    plan(
        "generic",
        label,
        2,
        4,
        12,
        false,
        5,
        &[
            "守备", "蓄力", "蓄力峰值", "发动",
            "动作最大帧（命中 / 关键帧）", "保持", "收招", "回到待机",
        ],
    )
}

fn hay_has(hay: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| hay.contains(k))
}

/// 按资产动作 / 名称 / 用途 / 形态挑选精确的逐格帧计划。
pub fn plan_for_actions(actions: &str, name: &str, usage: &str, anim_type: &str) -> PosePlan {
    let hay = format!("{} {} {}", actions, name, usage).to_lowercase();
    let at = anim_type.trim().to_lowercase();
    if at == "effect" {
        return effect_plan();
    }
    let has_attack = hay_has(&hay, &["attack", "slash", "劈砍", "攻击", "普攻", "挥砍"]);
    let has_skill = hay_has(&hay, &["skill", "ult", "技能", "大招", "觉醒"]);
    let has_hurt = hay_has(&hay, &["hurt", "受击", "受伤", "被打"]);
    let has_death = hay_has(&hay, &["death", "dead", "die", "死亡", "倒下"]);
    let has_jump = hay_has(&hay, &["jump", "跳跃", "起跳"]);
    let has_run = hay_has(&hay, &["run", "奔跑", "跑步"]);
    let has_walk = hay_has(&hay, &["walk", "走路", "行走"]);
    let has_idle = hay_has(&hay, &["idle", "待机", "站立", "呼吸"]);
    let has_dodge = hay_has(&hay, &["dodge", "闪避", "冲刺"]);
    let has_block = hay_has(&hay, &["block", "格挡", "防御"]);
    let has_spawn = hay_has(&hay, &["spawn", "born", "出生", "登场"]);
    let has_victory = hay_has(&hay, &["victory", "胜利", "欢呼"]);
    // 敌人攻击 + 受击：合并为 4×3 = 12 帧（前 8 帧攻击、后 4 帧受击）
    if has_attack && has_hurt && hay_has(&hay, &["敌人", "怪物", "enemy", "monster"]) {
        return enemy_attack_hurt_plan();
    }
    if has_skill {
        skill_plan()
    } else if has_attack {
        attack_plan()
    } else if has_death {
        death_plan()
    } else if has_hurt {
        hurt_plan()
    } else if has_jump {
        jump_plan()
    } else if has_dodge {
        dodge_plan()
    } else if has_block {
        block_plan()
    } else if has_spawn {
        spawn_plan()
    } else if has_victory {
        victory_plan()
    } else if has_idle {
        idle_plan()
    } else if has_walk {
        walk_plan()
    } else if has_run {
        run_plan()
    } else if has_attack {
        attack_plan()
    } else {
        generic_plan("动作表")
    }
}

/// 紧凑帧计划（列 × 行 = 帧 / fps / 循环 / 命中帧）。
pub fn plan_summary(plan: &PosePlan) -> String {
    let mut s = format!(
        "{} 列 × {} 行 = {} 帧 · {}fps · {}",
        plan.cols, plan.rows, plan.frames, plan.fps,
        if plan.looping { "循环" } else { "单次" }
    );
    if plan.hit_frame > 0 {
        s.push_str(&format!(" · 命中帧第 {} 格", plan.hit_frame));
    }
    s
}

/// 帧计划的一行摘要（给资产 / UI / 代码提示词与界面提示）。
pub fn plan_brief(plan: &PosePlan) -> String {
    let mut out = format!(
        "{} 列 × {} 行 = {} 帧 · {}fps · {}",
        plan.cols,
        plan.rows,
        plan.frames,
        plan.fps,
        if plan.looping { "循环" } else { "单次" }
    );
    if plan.hit_frame > 0 {
        out.push_str(&format!(" · 命中帧第 {} 格", plan.hit_frame));
    }
    out.push_str("；逐格：");
    out.push_str(&plan.cells.join(" / "));
    out
}

/// 把帧计划展开为提示词块（编号逐格列出，按行分组）。
pub fn plan_prompt(plan: &PosePlan) -> String {
    let mut lines: Vec<String> = Vec::new();
    for r in 0..plan.rows {
        let mut row = format!("第 {} 行：", r + 1);
        for c in 0..plan.cols {
            let idx = (r * plan.cols + c) as usize;
            if idx >= plan.cells.len() {
                break;
            }
            let n = idx + 1;
            let mark = if plan.hit_frame == n as u32 { "【命中帧】" } else { "" };
            if c > 0 {
                row.push(' ');
            }
            row.push_str(&format!("{} {}{}", n, plan.cells[idx], mark));
        }
        lines.push(row);
    }
    format!(
        "【动作姿态计划：{}｜{} 列 × {} 行 = {} 帧｜{}fps｜{}｜命中帧：{}】\n{}\n网格与格数必须严格按此计划（不要多画 / 少画 / 改行列出）；每格只画对应姿态、角色完整在格内、脚底基线一致、同一身份不漂移。",
        plan.label,
        plan.cols,
        plan.rows,
        plan.frames,
        plan.fps,
        if plan.looping { "循环" } else { "单次" },
        if plan.hit_frame > 0 {
            format!("第 {} 格", plan.hit_frame)
        } else {
            "无".to_string()
        },
        lines.join("\n"),
    )
}

/// 按动作名生成精确逐格姿态提示（生图提示词用，逐格列出画面）。
pub fn pose_spec_for_actions(actions: &str, name: &str, usage: &str) -> String {
    pose_spec_for_actions_with_type(actions, name, usage, "")
}

/// 带动画形态（effect 走特效序列计划）。
pub fn pose_spec_for_actions_with_type(actions: &str, name: &str, usage: &str, anim_type: &str) -> String {
    let plan = plan_for_actions(actions, name, usage, anim_type);
    format!(
        "{}\n通用锁定：同一角色每帧身份 / 服装 / 武器不变；单一朝向；每格等大完整不裁切；脚底基线固定、角色大小一致（允许更宽更低，不缩小角色）；主手固定握持武器不换手；纯白或纯色干净底（无地面投影 / 无文字 / 无边框 / 无场景，自动抠成透明 PNG）；大范围刀光 / 粒子和受击闪白不画进角色帧；相邻格姿态要有明显变化（静止停留格除外），命中帧剪影最清晰。",
        plan_prompt(&plan)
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
    fn pose_plans_are_exact_cell_counts_and_cover_core_actions() {
        let cases: Vec<(&str, &str, &str, (u32, u32), u32, bool)> = vec![
            ("idle", "主角待机", "", (2, 2), 0, true),
            ("walk", "主角走路", "", (4, 2), 0, true),
            ("run", "主角奔跑", "", (4, 2), 0, true),
            ("jump", "主角跳跃", "", (4, 2), 0, false),
            ("attack, slash", "主角劈砍 / 攻击动作", "", (4, 2), 5, false),
            ("skill, ult", "技能 / 大招动作", "", (4, 2), 5, false),
            ("hurt", "主角受击", "", (2, 2), 0, false),
            ("death", "主角死亡", "", (4, 2), 0, false),
        ];
        for (actions, name, usage, (cols, rows), hit, looping) in cases {
            let p = plan_for_actions(actions, name, usage, "");
            assert_eq!((p.cols, p.rows, p.frames), (cols, rows, cols * rows), "{}", actions);
            assert_eq!(p.cells.len(), p.frames as usize, "{}", actions);
            assert_eq!(p.hit_frame, hit, "{}", actions);
            assert_eq!(p.looping, looping, "{}", actions);
            let spec = pose_spec_for_actions(actions, name, usage);
            assert!(spec.contains(&format!("{} 列 × {} 行 = {} 帧", cols, rows, cols * rows)), "{}", spec);
            assert!(spec.contains("第 1 行") && spec.contains("第 2 行"), "{}", spec);
            if hit > 0 {
                assert!(spec.contains(&format!("命中帧：第 {} 格", hit)), "{}", spec);
            }
        }
        // 敌人攻击 + 受击：4×3 = 12 帧（前 8 帧攻击、后 4 帧受击）
        let eh = plan_for_actions("attack, hurt", "敌人攻击 / 受击动作", "敌人 / Boss", "spritesheet");
        assert_eq!((eh.cols, eh.rows, eh.frames), (4, 3, 12));
        assert_eq!(eh.hit_frame, 5);
        assert!(eh.cells[8].contains("受击冲击") && eh.cells[0].contains("守备"), "{:?}", eh.cells);
        let eh_spec = pose_spec_for_actions("attack, hurt", "敌人攻击 / 受击动作", "");
        assert!(eh_spec.contains("第 3 行") && eh_spec.contains("受击冲击"), "{}", eh_spec);
        // 特效序列
        let fx = plan_for_actions("slash, hit", "劈砍刀光 / 斩击特效", "", "effect");
        assert_eq!((fx.cols, fx.rows, fx.frames, fx.hit_frame), (4, 2, 8, 5));
        // 逐格列表与全量规范里的动作节拍一致（不再出现超出格数的帧区间）
        for want in ["2×2 = 4 帧循环", "4×2 = 8 帧循环", "4×2 = 8 帧单次", "4×3 = 12 帧单次", "命中帧 = 第 5 格"] {
            assert!(CHARACTER_ACTION_POSES_PROMPT.contains(want), "缺少 {}: {}", want, CHARACTER_ACTION_POSES_PROMPT);
        }
    }

    #[test]
    fn pose_prompt_block_is_minigame_only() {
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
