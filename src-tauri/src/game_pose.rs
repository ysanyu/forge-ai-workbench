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
3. 固定画布与网格：一个动作一张精灵图，帧数与网格按下面动作计划固定（默认 4×2 = 8 帧，或 2×2 = 4 帧 / 4×3 = 12 帧）；每格等宽等高、角色居中且完整在格内，四周至少留 8% 纯背景安全空白（武器 / 披风 / 尾巴 / 角 / 发丝 / 刀光不贴格边、不裁切、不跨格，否则按网格切帧会被切掉、人物不完整）；格子之间不要画任何分隔线 / 网格线 / 边框；不要缩小角色去塞格子——需要更大伸展就扩大整张画布，不缩放角色。
4. 固定锚点与比例：脚底 / 底部基线在每格同一高度（anchor 约 x=50%、y=92%），同一格内角色大小一致；攻击可以更宽更低，但不能逐帧缩放；帧与帧之间角色重心（头部水平位置）不要左右漂移，否则播放时人物会「跳格子」；循环动作原地播放，位移 / 朝向翻转由代码按 facing 推进。
5. 道具归属：锁定 activeWeapon（主手固定屏幕一侧握持，手柄始终在该手，长度样式不变）、carriedProp（跟随手 / 腰微摆）、passiveAccessory（披风 / 头盔冠饰贴身体表面，不变武器）、detachedProp（飞出物写清释放帧与轨迹）；空手 / 盾牌保持原角色，不交换、不消失、不凭空多出武器。
6. 背景与特效分离：纯白或单一纯色干净底（无地面投影 / 无场景 / 无渐变 / 无烟雾 / 无文字 / 无水印 / 无边框），供 Forge 自动抠成透明 PNG；大范围刀光 / 冲击波 / 粒子 / 尘土由独立特效层或代码绘制，不画进角色帧；受击闪白、残影、hitstop 由代码完成。
7. 节拍原则：按逐格计划画出「蓄力 / 接触 / 停顿 / 收招」的明显变化；接触帧剪影最清晰；循环动作首尾可衔接；非循环动作最后一格停在可读的收招 / 静止姿态；相邻格不得完全一样（计划里的静止停留格除外）。
B. 动作逐格帧计划（每格对应精灵图上的一个格子，按从左到右、从上到下编号）：
- 待机 idle（2×2 = 4 帧循环，8fps）：① 中性站姿（基准） ② 吸气：双肩明显上抬、胸口挺起、身体略升 ③ 呼气：双肩下沉、身体微沉、头略低 ④ 回中：重心回正接近基准（幅度肉眼可辨但脚底不动、角色大小不变）。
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
        &["中性站姿（基准）", "吸气：双肩明显上抬、胸口挺起、身体略升", "呼气：双肩下沉、身体微沉、头略低", "回中：重心回正接近基准"],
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

pub fn slide_plan() -> PosePlan {
    plan("slide", "滑铲 / 下蹲 slide", 2, 2, 14, false, 0, &["站立预备", "下蹲压低", "滑铲前冲", "起身回位"])
}

pub fn aim_plan() -> PosePlan {
    plan("aim", "瞄准 aim", 2, 2, 10, true, 0, &["举枪瞄准", "微调准星", "稳定瞄准", "呼吸回正"])
}

pub fn shoot_plan() -> PosePlan {
    plan(
        "shoot",
        "射击 / 开火 shoot",
        2,
        4,
        16,
        false,
        3,
        &[
            "举枪瞄准", "扣扳机预备", "开火瞬间（枪口闪光 / 后坐启动）", "后坐峰值",
            "回正枪口", "二次瞄准", "收枪", "回待机",
        ],
    )
}

pub fn reload_plan() -> PosePlan {
    plan("reload", "换弹 / 装填 reload", 2, 2, 12, false, 0, &["收枪", "退弹匣 / 取弹", "装填上膛", "回位瞄准"])
}

pub fn cast_plan() -> PosePlan {
    plan(
        "cast",
        "施法 / 技能 cast",
        2,
        4,
        12,
        false,
        5,
        &["起手吟唱", "聚气下沉", "法阵 / 蓄力峰值", "施法推出", "技能释放最大帧（命中点）", "命中 / 持续", "收招", "回待机"],
    )
}

pub fn interact_plan() -> PosePlan {
    plan("interact", "交互 / 采集 interact", 2, 2, 12, false, 0, &["接近预备", "伸手交互", "操作 / 采集", "收回待机"])
}

pub fn work_plan() -> PosePlan {
    plan("work", "工作 / 生产 work", 2, 2, 10, true, 0, &["准备工具", "操作 / 挥动", "产出 / 敲击", "回位"])
}

pub fn clear_plan() -> PosePlan {
    plan("clear", "消除 / 清除 clear", 2, 2, 16, false, 3, &["正常待机", "选中放大", "爆闪 / 命中帧", "消散消失"])
}

pub fn squash_plan() -> PosePlan {
    plan("squash", "按压 / 点击 squash", 2, 2, 14, false, 0, &["正常待机", "按压变形", "回弹拉伸", "恢复待机"])
}

pub fn fire_plan() -> PosePlan {
    plan("fire", "炮塔 / 发射 fire", 2, 2, 14, false, 3, &["待机", "锁定 / 蓄能预警", "开火 / 炮口闪光", "后坐回正"])
}

pub fn upgrade_plan() -> PosePlan {
    plan("upgrade", "建造 / 升级 upgrade", 2, 2, 12, false, 0, &["待机", "升级光效启动", "光效峰值", "升级完成"])
}

pub fn enemy_shoot_hurt_plan() -> PosePlan {
    plan(
        "enemyShootHurt",
        "敌人射击 + 受击",
        3,
        4,
        14,
        false,
        3,
        &[
            "待机瞄准", "蓄能 / 压枪", "开火 / 发射（命中帧）", "后坐",
            "回正枪口", "装填 / 微调", "二次瞄准", "回待机",
            "受击冲击", "后仰 / 侧扭", "受击回弹", "受击恢复",
        ],
    )
}

/// 按资产动作 / 名称 / 用途 / 形态挑选精确的逐格帧计划。
pub fn plan_for_actions(actions: &str, name: &str, usage: &str, anim_type: &str) -> PosePlan {
    let hay = format!("{} {} {}", actions, name, usage).to_lowercase();
    let at = anim_type.trim().to_lowercase();
    if at == "effect" {
        return effect_plan();
    }
    let has_reload = hay_has(&hay, &["reload", "换弹", "装填", "上膛"]);
    let has_shoot = hay_has(&hay, &["shoot", "射击", "开火", "开炮", "发射", "枪", "gun", "bullet", "子弹", "弹幕"]);
    let has_aim = hay_has(&hay, &["aim", "瞄准", "举枪"]);
    let has_fire = hay_has(&hay, &["炮塔", "tower", "cannon", "加农", "炮击"]);
    let has_upgrade = hay_has(&hay, &["upgrade", "升级", "建造", "build"]);
    let has_slide = hay_has(&hay, &["slide", "滑铲", "下蹲", "duck"]);
    let has_interact = hay_has(&hay, &["interact", "交互", "采集", "拾取", "开门", "对话", "use"]);
    let has_work = hay_has(&hay, &["work", "工作", "生产", "挖掘", "采集工作", "打工"]);
    let has_clear = hay_has(&hay, &["clear", "消除", "清除", "爆破", "爆闪", "match"]);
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
    let has_squash = hay_has(&hay, &["squash", "按压", "点击", "tap", "弹压"]);
    let has_cast = hay_has(&hay, &["cast", "施法", "吟唱"]);
    let enemy_ctx = hay_has(&hay, &["敌人", "怪物", "enemy", "monster"]);
    // 敌人射击 + 受击：4×3 = 12 帧（前 8 帧射击、后 4 帧受击）
    if has_shoot && has_hurt && enemy_ctx {
        return enemy_shoot_hurt_plan();
    }
    // 敌人攻击 + 受击：合并为 4×3 = 12 帧（前 8 帧攻击、后 4 帧受击）
    if has_attack && has_hurt && enemy_ctx {
        return enemy_attack_hurt_plan();
    }
    if has_reload {
        reload_plan()
    } else if has_upgrade {
        upgrade_plan()
    } else if has_fire {
        fire_plan()
    } else if has_shoot {
        shoot_plan()
    } else if has_aim {
        aim_plan()
    } else if has_slide {
        slide_plan()
    } else if has_clear {
        clear_plan()
    } else if has_squash {
        squash_plan()
    } else if has_work {
        work_plan()
    } else if has_interact {
        interact_plan()
    } else if has_cast {
        cast_plan()
    } else if has_skill {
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
        "{}\n通用锁定：同一角色每帧身份 / 服装 / 武器不变；统一面朝画面右侧（朝左由游戏按 facing 翻转精灵，不要画反向帧）；每格等大、角色居中完整不裁切，四周至少留 8% 纯背景安全空白（武器 / 披风 / 刀光 / 盾牌不贴格边、不跨格），格子之间不画网格线 / 分隔线；脚底基线固定、角色大小一致、帧间重心不左右漂移（允许更宽更低，不缩小角色）；主手固定握持武器不换手；纯白或纯色干净底（无地面投影 / 无文字 / 无边框 / 无场景，自动抠成透明 PNG）；大范围刀光 / 粒子和受击闪白不画进角色帧；相邻格姿态要有明显变化（静止停留格除外），命中帧剪影最清晰。",
        plan_prompt(&plan)
    )
}

/// 给设计卡 / 原型 / 代码提示词注入完整姿态规范（仅小游戏；非小游戏返回空串）。
pub fn pose_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    format!(
        "\n\n---\n{}\n{}",
        CHARACTER_ACTION_POSES_PROMPT,
        genre_action_prompt_block(project_dir)
    )
}

/* ------------------------------------------------------------------ */
/* 按小游戏类型定制动作清单                                             */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GenreActionProfile {
    pub genre: String,
    pub label: String,
    /// 该类型核心动作（建议都有独立帧表或程序姿态）。
    pub core_actions: String,
    /// 可选动作（玩法需要时再加）。
    pub optional_actions: String,
    /// 不需要硬做的动作（避免浪费生图 / 错配动作）。
    pub not_needed: String,
    /// 落地提示。
    pub guidance: String,
}

/// 识别项目的小游戏类型（项目名 / 描述 / 玩法设计卡；不把泛称「小游戏」当休闲类型）。
pub fn project_genre(project_dir: &Path) -> &'static str {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    let design = std::fs::read_to_string(project_dir.join(".forge/game-design.md")).unwrap_or_default();
    let raw = format!("{} {} {}", meta.name, meta.description, design);
    let text = raw.replace("小游戏", " ");
    let g = crate::game_special::detect_genre_weighted(&text);
    if g != "generic" && g != "casual" {
        return g;
    }
    let lower = text.to_lowercase();
    // 只有具备强休闲特征词时才按休闲处理；泛称「小游戏」按通用 / 横版默认
    if ["休闲", "casual", "轻松", "躲避", "吃金币", "点击"].iter().any(|k| lower.contains(k)) {
        return "casual";
    }
    "generic"
}

/// 各小游戏类型的动作定制清单。
pub fn genre_action_profile(genre: &str) -> GenreActionProfile {
    let (label, core, optional, not_needed, guidance) = match genre {
        "runner" => (
            "跑酷 / 无尽跑",
            "主角：奔跑 run、跳跃 jump、滑铲 / 下蹲 slide、闪避 / 冲刺 dodge、受击 / 撞障碍 hurt；障碍 / 道具：静止或简单 spin",
            "如果跑酷带攻击：普攻 attack；复活 / 无敌：idle 或胜利",
            "不需要多段技能 / 大招精灵图、不需要格挡 block、不需要敌人受击 / 死亡精灵图（障碍物撞飞由特效完成）",
            "动作重点是 run 循环 → jump 起落 → slide 压低过障碍；碰撞与得分特效用独立 effect 帧（hit / clear），角色只按脚本姿态切帧。",
        ),
        "shooter" => (
            "射击 / 弹幕",
            "主角：idle、run、aim 瞄准、shoot / fire 开火（命中帧=第 3 格）、reload 换弹、dodge 翻滚、hurt、death；敌人：shoot / fire + hurt（合并表）+ death",
            "近战副武器 attack / slash、skill / ult、jump（横版射击）",
            "不需要走路 / 奔跑两套（run 可兼用）；没有近战玩法就不做劈砍 attack / block",
            "子弹、枪口闪光、弹幕命中用独立特效层；射击动作按 shoot / fire 帧计划，开火帧与子弹生成同步。",
        ),
        "tower_defense" => (
            "塔防",
            "敌人：walk 行进、hurt 受击、death 死亡（可加 fly / hover 用 idle 代替走）；炮塔：fire 开火（锁定预警 → 炮口闪光 → 后坐回正）、upgrade 升级光效；弹道 / 爆炸用 effect 帧",
            "英雄 / 指挥官 idle（头像或场上单位）、敌人 boss 技能 cast",
            "不需要玩家主角 walk / run / jump / attack / skill 精灵图；炮塔不做受击 / 死亡（被打爆用特效）",
            "塔防重点是敌人成队行进 + 炮塔 fire 锁定 → 开火 → 回正 + upgrade 升级；动作帧与波次、射程、攻击间隔无关，数值仍读数值卡。",
        ),
        "match" => (
            "消除 / 三消",
            "棋盘元素：normal 待机（静态图标即可）、clear 消除（选中放大 → 爆闪 → 消散）、spawn 掉落 / 出现；连击 / 消除特效 effect",
            "特殊道具特效（炸弹 / 彩虹球）、棋盘装饰 idle",
            "不需要主角 / 敌人 humanoid walk / run / jump / attack / hurt / death / skill 精灵图（有剧情角色另加 idle / interact）",
            "消除类不靠角色动作，重点是元素 clear 帧 + 下落缓动 + 连击特效；角色立绘可只做头像 / 主题插画。",
        ),
        "puzzle" => (
            "解谜 / 益智",
            "主角：idle、interact 交互 / 推拉 / 拾取；机关 / 道具：idle、clear / 开启状态、spawn 出现",
            "walk / run（俯视或横版移动）、slide、victory、hurt（陷阱）",
            "不需要连续攻击 attack / skill / 死亡精灵图（除非有战斗解谜）；不需要格挡 / 闪避",
            "解谜重点是 interact 伸手 → 操作 → 收回与机关状态变化（clear / spawn / upgrade 帧）；镜头静止，动作节奏可慢一些。",
        ),
        "sim" => (
            "模拟经营",
            "角色 / 员工：idle、walk、work 工作 / 生产、interact 交互（接待 / 烹饪 / 收银）；升级 / 建造阶段可用 upgrade 帧",
            "run、carry 搬运（可用 hand prop 叠在 work / walk）、顾客 idle / interact",
            "不需要攻击 attack / skill / 受击 hurt / 死亡 death 精灵图（有战斗玩法再另加）",
            "经营类重点是 work 循环（准备 → 操作 → 产出）+ interact 接待；建筑 / 地块升级用 upgrade 光效帧，不产出战斗动作。",
        ),
        "idle" => (
            "放置 / 挂机",
            "主角（如自动战斗）：idle、attack、skill；敌人：walk（可选）、hurt、death；自动战斗可复用 attack / skill 表",
            "run、dodge、block、victory",
            "不需要玩家手动 jump / slide / aim 等操作型动作；不需要逐帧换弹 reload",
            "挂机类角色多在原地循环：idle 呼吸 + 自动攻击 / 技能循环 + 怪物受击 / 死亡；升级反馈用 upgrade / 光效帧，不依赖复杂移动。",
        ),
        "rpg" => (
            "冒险 / 角色扮演",
            "主角：idle、walk、run、jump（可选）、attack、cast / skill、hurt、death、interact；敌人 / NPC：idle、walk、attack 或 cast、hurt、death、interact",
            "dodge、block、spawn 登场、victory",
            "不需要枪械 shoot / reload（除非有远程武器）",
            "RPG 重点覆盖待机 / 走路 / 攻击 / 施法 / 受击 / 死亡 / 交互；敌人与 NPC 至少 idle / walk / hurt / death。",
        ),
        "platformer" => (
            "平台跳跃",
            "主角：idle、run、jump、attack、skill、hurt、death、dodge；敌人：walk、attack、hurt、death",
            "block、slide、spawn",
            "不需要枪械 shoot / reload、炮塔 fire",
            "平台跳跃重点是 run / jump / 下劈或攻击三套帧表，脚底基线与跳跃阶段要清楚。",
        ),
        "casual" => (
            "休闲",
            "主角 / 可点对象：idle、squash 按压 / 点击、clear 消失 / 得分、spawn 出现；有移动时加 run / jump",
            "attack / skill / hurt / death（有战斗 / 失败表现时）",
            "不需要复杂连招、多段技能、逐帧换弹、格挡",
            "休闲类以点击反馈 / 按压形变 / 消失得分 / 出现为主；一个 idle + squash + clear 就能覆盖大多数交互。",
        ),
        _ => (
            "通用 / 横版动作（默认）",
            "主角：idle、walk、run、jump、attack、skill、hurt、death、dodge / block；敌人：idle / walk、attack、hurt、death；特效：slash / hit effect",
            "spawn、victory、spawn / interact",
            "如果玩法不是横版战斗，请按实际玩法替换（射击→aim / shoot、跑酷→slide、消除→clear、经营→work 等）",
            "默认按横版动作 / 平台战斗给完整动作表；其它玩法按上面类型定制，不硬塞不需要的动作。",
        ),
    };
    GenreActionProfile {
        genre: genre.to_string(),
        label: label.to_string(),
        core_actions: core.to_string(),
        optional_actions: optional.to_string(),
        not_needed: not_needed.to_string(),
        guidance: guidance.to_string(),
    }
}

/// 给设计卡 / 资产 / UI / 代码提示词注入按类型定制的动作清单（仅小游戏；非小游戏返回空串）。
pub fn genre_action_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let genre = project_genre(project_dir);
    let p = genre_action_profile(genre);
    format!(
        "【按小游戏类型定制的动作清单（识别类型：{}）】\n- 核心动作：{}\n- 可选动作：{}\n- 不需要硬做：{}\n- 落地提示：{}\n说明：以上按当前玩法识别，实际项目可按需增减；每个动作按对应的逐格帧计划（PosePlan）生成（射击→shoot / reload，跑酷→run / jump / slide，塔防→fire / upgrade，消除→clear / spawn，经营→work / interact，战斗→attack / skill），不要为了凑动作表生成与玩法无关的动作。\n",
        p.label, p.core_actions, p.optional_actions, p.not_needed, p.guidance
    )
}

/// 该类型是否需要「主角攻击 / 技能」这类默认战斗动作。
pub fn genre_requires_battle_actions(genre: &str) -> bool {
    matches!(
        genre,
        "generic" | "platformer" | "rpg" | "casual" | "idle"
    )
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
    fn extra_action_plans_and_genre_profiles_are_tailored() {
        let cases: Vec<(&str, &str, (u32, u32), u32)> = vec![
            ("slide", "主角滑铲", (2, 2), 0),
            ("aim", "主角瞄准", (2, 2), 0),
            ("shoot", "主角射击", (4, 2), 3),
            ("reload", "主角换弹", (2, 2), 0),
            ("fire", "炮塔开火", (2, 2), 3),
            ("upgrade", "炮塔升级", (2, 2), 0),
            ("clear", "消除元素", (2, 2), 3),
            ("work", "员工工作", (2, 2), 0),
            ("interact", "主角交互", (2, 2), 0),
            ("squash", "点击按钮", (2, 2), 0),
        ];
        for (actions, name, (cols, rows), hit) in cases {
            let p = plan_for_actions(actions, name, "", "spritesheet");
            assert_eq!((p.cols, p.rows, p.frames), (cols, rows, cols * rows), "{}", actions);
            assert_eq!(p.hit_frame, hit, "{}", actions);
        }
        let esh = plan_for_actions("shoot, hurt", "敌人射击 / 受击动作", "敌人", "spritesheet");
        assert_eq!((esh.cols, esh.rows, esh.frames, esh.hit_frame), (4, 3, 12, 3));
        assert!(esh.cells[8].contains("受击冲击"), "{:?}", esh.cells);

        // 类型识别：泛称「小游戏」不误判为休闲；强关键词按对应类型
        let root = std::env::temp_dir().join(format!("forge-genre-test-{}", uuid::Uuid::new_v4()));
        let mk = |name: &str, desc: &str| {
            let d = root.join(name);
            fs::create_dir_all(d.join(".forge")).unwrap();
            fs::write(d.join(".forge/project.json"), serde_json::json!({"name": name, "kind": "minigame", "frontend": "phaser", "orientation": "landscape", "description": desc}).to_string()).unwrap();
            d
        };
        let generic = mk("g", "小游戏美术资产库测试");
        assert_eq!(project_genre(&generic), "generic");
        assert_eq!(project_genre(&mk("r", "横版跑酷：躲避障碍吃金币")), "runner");
        assert_eq!(project_genre(&mk("t", "塔防：建炮塔守基地")), "tower_defense");
        assert_eq!(project_genre(&mk("s", "射击弹幕：打飞机")), "shooter");
        assert_eq!(project_genre(&mk("m", "消除三消玩法")), "match");
        assert_eq!(project_genre(&mk("sm", "模拟经营农场")), "sim");
        assert_eq!(project_genre(&mk("c", "休闲点击小游戏")), "casual");
        // 设计卡顺带提一句「挂机列二期」不能被误判成放置（方块斗恶龙实测问题）
        let heavy = mk("match-heavy", "方块斗恶龙：国风三消");
        fs::write(
            heavy.join(".forge/game-design.md"),
            "# 方块斗恶龙\n8×8 三消棋盘，消除得分，消除方块，三消连锁；挂机 / 离线收益列二期。",
        )
        .unwrap();
        assert_eq!(project_genre(&heavy), "match");
        // 配置清单：不同类型给不同核心 / 不需要动作
        let run = genre_action_profile("runner");
        assert!(run.core_actions.contains("奔跑") && run.core_actions.contains("滑铲"));
        assert!(run.not_needed.contains("技能"));
        let tower = genre_action_profile("tower_defense");
        assert!(tower.core_actions.contains("fire") && tower.not_needed.contains("不需要玩家主角"));
        let matchp = genre_action_profile("match");
        assert!(matchp.core_actions.contains("clear") && matchp.not_needed.contains("不需要主角"));
        let block = genre_action_prompt_block(&root.join("r"));
        assert!(block.contains("按小游戏类型定制的动作清单") && block.contains("跑酷"), "{}", block);
        assert!(!genre_requires_battle_actions("runner") && !genre_requires_battle_actions("tower_defense"));
        assert!(genre_requires_battle_actions("platformer") && genre_requires_battle_actions("generic"));
        let _ = fs::remove_dir_all(root);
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
