//! 骨架运动图鉴（火柴人骨骼动作参考库，工具箱「骨架运动图鉴」）。
//!
//! 目标：把市面上成熟的游戏动作参考体系（OpenPose / DWPose 关键点、Mixamo 通用动作分类、
//! CMU MoCap / AMASS / HumanML3D 动作捕捉数据、Spine / DragonBones / Godot Skeleton2D 2D 骨骼、
//! 动画十二法则）整理成一套**火柴人骨骼关键帧**动作图鉴：
//! 1. 每个动作给定髂骨位置 + 躯干 / 头 / 双臂 / 双腿角度关键帧，由前向运动学（FK）解算 15 个关节坐标；
//! 2. 前端工具箱可播放火柴人动画演示（插值关键帧）、查看动作拆解与适用 Forge 动作；
//! 3. 选定动作存进项目 `.forge/motion-refs.json` 后，生成英雄动作 / 技能精灵图时自动把骨架运动参考
//!    （关键姿态与重心轨迹）拼进生图提示词，让 AI 画出的动作节拍更接近真实运动规律。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const MOTION_REFS_REL: &str = ".forge/motion-refs.json";
pub const MAX_REFS: usize = 6;

/// 关节名（OpenPose / 火柴人骨架简化 15 点；屏幕坐标 x 向右、y 向下）。
pub const JOINT_NAMES: [&str; 15] = [
    "head", "neck", "hip", "sh_f", "el_f", "wr_f", "sh_b", "el_b", "wr_b", "hip_f", "kn_f", "an_f",
    "hip_b", "kn_b", "an_b",
];

/// 人体骨骼比例（画面高度归一化为 1.0）。
const TORSO_LEN: f32 = 0.20;
const HEAD_LEN: f32 = 0.085;
const ARM_LEN: f32 = 0.115;
const FOREARM_LEN: f32 = 0.11;
const THIGH_LEN: f32 = 0.17;
const SHIN_LEN: f32 = 0.17;
const SHOULDER_OFF: f32 = 0.036;
const HIP_OFF: f32 = 0.032;

/// 一个关键姿态（角度单位：度；0=向右，90=向下，-90=向上）。
#[derive(Debug, Clone, Copy)]
struct PoseKey {
    hip: [f32; 2],
    spine: f32,
    head: f32,
    arm_f: [f32; 2],
    arm_b: [f32; 2],
    leg_f: [f32; 2],
    leg_b: [f32; 2],
}

fn pk(
    hx: f32,
    hy: f32,
    spine: f32,
    head: f32,
    arm_f: [f32; 2],
    arm_b: [f32; 2],
    leg_f: [f32; 2],
    leg_b: [f32; 2],
) -> PoseKey {
    PoseKey { hip: [hx, hy], spine, head, arm_f, arm_b, leg_f, leg_b }
}

fn rot(deg: f32, len: f32) -> [f32; 2] {
    let r = deg.to_radians();
    [r.cos() * len, r.sin() * len]
}

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

/// 前向运动学：由角度关键帧算出 15 个关节坐标（归一化 0..1）。
fn solve(k: PoseKey) -> Vec<[f32; 2]> {
    let hip = k.hip;
    let neck = add(hip, rot(k.spine, TORSO_LEN));
    let head = add(neck, rot(k.head, HEAD_LEN));
    let sh_f = add(neck, rot(k.spine + 90.0, SHOULDER_OFF));
    let sh_b = add(neck, rot(k.spine - 90.0, SHOULDER_OFF));
    let hip_f = add(hip, rot(k.spine + 90.0, HIP_OFF));
    let hip_b = add(hip, rot(k.spine - 90.0, HIP_OFF));
    let el_f = add(sh_f, rot(k.arm_f[0], ARM_LEN));
    let wr_f = add(el_f, rot(k.arm_f[1], FOREARM_LEN));
    let el_b = add(sh_b, rot(k.arm_b[0], ARM_LEN));
    let wr_b = add(el_b, rot(k.arm_b[1], FOREARM_LEN));
    let kn_f = add(hip_f, rot(k.leg_f[0], THIGH_LEN));
    let an_f = add(kn_f, rot(k.leg_f[1], SHIN_LEN));
    let kn_b = add(hip_b, rot(k.leg_b[0], THIGH_LEN));
    let an_b = add(kn_b, rot(k.leg_b[1], SHIN_LEN));
    let round = |p: [f32; 2]| -> [f32; 2] {
        [(p[0].clamp(0.0, 1.0) * 1000.0).round() / 1000.0, (p[1].clamp(0.0, 1.0) * 1000.0).round() / 1000.0]
    };
    vec![head, neck, hip, sh_f, el_f, wr_f, sh_b, el_b, wr_b, hip_f, kn_f, an_f, hip_b, kn_b, an_b]
        .into_iter()
        .map(round)
        .collect()
}

struct MotionDef {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    fps: u32,
    looping: bool,
    actions: &'static [&'static str],
    description: &'static str,
    source: &'static str,
    key_notes: &'static [&'static str],
    keys: Vec<PoseKey>,
}

fn category_label(cat: &str) -> &'static str {
    match cat {
        "move" => "基础移动",
        "combat" => "战斗动作",
        "skill" => "技能 / 施法",
        "state" => "受击 / 状态",
        _ => "其它",
    }
}

/// 站姿角度速记：直立 = spine -90 / 垂臂 ~82 / 垂腿 ~88。
const STAND_ARM_F: [f32; 2] = [80.0, 84.0];
const STAND_ARM_B: [f32; 2] = [98.0, 92.0];
const STAND_LEG_F: [f32; 2] = [86.0, 90.0];
const STAND_LEG_B: [f32; 2] = [94.0, 90.0];

fn motions() -> Vec<MotionDef> {
    vec![
        // ---------------- 基础移动 ----------------
        MotionDef {
            id: "idle", name: "待机呼吸", category: "move", fps: 8, looping: true, actions: &["idle"],
            description: "自然站姿循环：吸气抬肩身体略升，呼气下沉回中；重心落在双脚之间不晃动。",
            source: "Mixamo Idle · 动画十二法则（呼吸起伏）",
            key_notes: &["中性站姿", "吸气：肩抬、身体略升", "呼气：肩沉、身体微沉", "回中"],
            keys: vec![
                pk(0.50, 0.555, -90.0, -92.0, STAND_ARM_F, STAND_ARM_B, STAND_LEG_F, STAND_LEG_B),
                pk(0.50, 0.548, -89.0, -91.0, [78.0, 82.0], [100.0, 94.0], STAND_LEG_F, STAND_LEG_B),
                pk(0.50, 0.562, -91.0, -93.0, [83.0, 87.0], [97.0, 91.0], [85.0, 91.0], [95.0, 89.0]),
                pk(0.50, 0.555, -90.0, -92.0, STAND_ARM_F, STAND_ARM_B, STAND_LEG_F, STAND_LEG_B),
            ],
        },
        MotionDef {
            id: "walk", name: "走路", category: "move", fps: 10, looping: true, actions: &["walk"],
            description: "原地循环走：前脚跟着地 → 重心下沉 → 后腿过渡抬膝 → 蹬地上升，手臂与对侧腿反向摆动。",
            source: "Mixamo Walk · 接触 / 下沉 / 过渡 / 上升四拍",
            key_notes: &["左脚前接触", "重心下沉", "右腿过渡抬膝", "蹬地上升", "右脚前接触", "重心下沉", "左腿过渡抬膝", "蹬地上升"],
            keys: vec![
                pk(0.50, 0.560, -86.0, -88.0, [118.0, 142.0], [52.0, 26.0], [66.0, 96.0], [112.0, 96.0]),
                pk(0.50, 0.572, -88.0, -90.0, [108.0, 120.0], [72.0, 60.0], [78.0, 100.0], [102.0, 108.0]),
                pk(0.50, 0.556, -86.0, -88.0, [92.0, 78.0], [88.0, 74.0], [86.0, 106.0], [94.0, 118.0]),
                pk(0.50, 0.546, -84.0, -86.0, [78.0, 54.0], [102.0, 124.0], [90.0, 104.0], [88.0, 104.0]),
                pk(0.50, 0.560, -86.0, -88.0, [52.0, 26.0], [118.0, 142.0], [112.0, 96.0], [66.0, 96.0]),
                pk(0.50, 0.572, -88.0, -90.0, [72.0, 60.0], [108.0, 120.0], [102.0, 108.0], [78.0, 100.0]),
                pk(0.50, 0.556, -86.0, -88.0, [88.0, 74.0], [92.0, 78.0], [94.0, 118.0], [86.0, 106.0]),
                pk(0.50, 0.546, -84.0, -86.0, [102.0, 124.0], [78.0, 54.0], [88.0, 104.0], [90.0, 104.0]),
            ],
        },
        MotionDef {
            id: "run", name: "奔跑", category: "move", fps: 14, looping: true, actions: &["run"],
            description: "原地循环跑：身体前倾 15°，脚落地 → 下压蓄力 → 蹬离抬膝 → 腾空，摆臂幅度大、有腾空帧。",
            source: "Mixamo Run · 动画十二法则（挤压 / 伸展 / 腾空）",
            key_notes: &["左脚落地", "下压蓄力", "蹬离 / 右膝前抬", "腾空收腿", "右脚落地", "下压蓄力", "蹬离 / 左膝前抬", "腾空收腿"],
            keys: vec![
                pk(0.50, 0.552, -78.0, -86.0, [128.0, 150.0], [40.0, 8.0], [62.0, 104.0], [120.0, 132.0]),
                pk(0.49, 0.566, -74.0, -84.0, [116.0, 132.0], [64.0, 38.0], [72.0, 112.0], [106.0, 128.0]),
                pk(0.505, 0.540, -76.0, -85.0, [88.0, 62.0], [96.0, 78.0], [84.0, 116.0], [98.0, 138.0]),
                pk(0.50, 0.520, -78.0, -86.0, [64.0, 36.0], [116.0, 134.0], [92.0, 112.0], [86.0, 128.0]),
                pk(0.50, 0.552, -78.0, -86.0, [40.0, 8.0], [128.0, 150.0], [120.0, 132.0], [62.0, 104.0]),
                pk(0.51, 0.566, -74.0, -84.0, [64.0, 38.0], [116.0, 132.0], [106.0, 128.0], [72.0, 112.0]),
                pk(0.495, 0.540, -76.0, -85.0, [96.0, 78.0], [88.0, 62.0], [98.0, 138.0], [84.0, 116.0]),
                pk(0.50, 0.520, -78.0, -86.0, [116.0, 134.0], [64.0, 36.0], [86.0, 128.0], [92.0, 112.0]),
            ],
        },
        MotionDef {
            id: "jump", name: "跳跃", category: "move", fps: 12, looping: false, actions: &["jump"],
            description: "下蹲蓄力 → 蹬地伸展举臂 → 上升收臂 → 滞空收腿；离开地面后的高度由代码重力与初速度控制。",
            source: "Mixamo Jump · 预备（anticipation）→ 蹬伸 → 滞空",
            key_notes: &["屈膝蓄力（下蹲、摆臂后拉）", "蹬地伸展（双腿蹬直、双臂上摆）", "上升收臂（身体拉长）", "滞空顶点收腿张臂", "下落伸腿准备落地"],
            keys: vec![
                pk(0.50, 0.610, -74.0, -82.0, [120.0, 140.0], [60.0, 40.0], [56.0, 118.0], [64.0, 112.0]),
                pk(0.50, 0.520, -88.0, -90.0, [-70.0, -96.0], [-110.0, -84.0], [86.0, 88.0], [94.0, 92.0]),
                pk(0.50, 0.500, -89.0, -90.0, [-40.0, -70.0], [-100.0, -70.0], [82.0, 100.0], [96.0, 104.0]),
                pk(0.50, 0.490, -88.0, -90.0, [14.0, -26.0], [128.0, 150.0], [62.0, 122.0], [100.0, 134.0]),
                pk(0.50, 0.510, -84.0, -88.0, [48.0, 22.0], [120.0, 138.0], [74.0, 104.0], [90.0, 116.0]),
            ],
        },
        MotionDef {
            id: "fall", name: "下落", category: "move", fps: 10, looping: true, actions: &["fall", "jump"],
            description: "空中下落循环：双臂张开保持平衡、双腿微屈分开，身体轻微上下浮动。",
            source: "Mixamo Falling · 空中失衡平衡",
            key_notes: &["空中张臂屈腿", "微抬保持平衡"],
            keys: vec![
                pk(0.50, 0.530, -86.0, -90.0, [24.0, -12.0], [104.0, 136.0], [68.0, 112.0], [96.0, 124.0]),
                pk(0.50, 0.542, -88.0, -92.0, [18.0, -20.0], [110.0, 132.0], [72.0, 108.0], [92.0, 120.0]),
            ],
        },
        MotionDef {
            id: "land", name: "落地缓冲", category: "move", fps: 14, looping: false, actions: &["land"],
            description: "双脚触地深蹲缓冲（挤压）→ 回弹站起；落地冲击由代码叠加尘土 / 震动。",
            source: "动画十二法则（挤压与拉伸）· 落地缓冲",
            key_notes: &["触地深蹲缓冲（重心压低、双臂前伸）", "回弹起身"],
            keys: vec![
                pk(0.50, 0.618, -72.0, -80.0, [62.0, 34.0], [86.0, 64.0], [54.0, 118.0], [66.0, 112.0]),
                pk(0.50, 0.560, -86.0, -90.0, [82.0, 74.0], [96.0, 86.0], [80.0, 98.0], [90.0, 96.0]),
            ],
        },
        MotionDef {
            id: "crouch", name: "下蹲潜行", category: "move", fps: 8, looping: true, actions: &["crouch", "idle"],
            description: "压低重心半蹲，双膝弯曲、躯干前倾，双手收在身前保持戒备。",
            source: "Mixamo Crouch Idle",
            key_notes: &["半蹲戒备", "重心轻微下压"],
            keys: vec![
                pk(0.50, 0.600, -76.0, -84.0, [58.0, 96.0], [92.0, 128.0], [56.0, 118.0], [70.0, 112.0]),
                pk(0.50, 0.606, -75.0, -83.0, [60.0, 94.0], [90.0, 126.0], [55.0, 117.0], [71.0, 113.0]),
            ],
        },
        MotionDef {
            id: "dodge_roll", name: "翻滚闪避", category: "move", fps: 14, looping: false, actions: &["dodge", "roll"],
            description: "下蹲前倾 → 团身向前滚翻（重心压低、四肢收拢）→ 起身；位移方向由 facing 决定。",
            source: "动作游戏翻滚（i-frame roll）· 动画十二法则（挤压）",
            key_notes: &["下蹲前倾蓄势", "团身滚翻（重心最低、四肢收拢）", "滚翻过半", "起身戒备"],
            keys: vec![
                pk(0.53, 0.612, -64.0, -76.0, [60.0, 104.0], [86.0, 120.0], [52.0, 122.0], [66.0, 118.0]),
                pk(0.54, 0.640, -20.0, -44.0, [40.0, -60.0], [70.0, -30.0], [40.0, 150.0], [60.0, 140.0]),
                pk(0.54, 0.620, 40.0, 20.0, [30.0, -100.0], [40.0, -110.0], [50.0, 140.0], [70.0, 130.0]),
                pk(0.50, 0.575, -82.0, -88.0, [82.0, 78.0], [100.0, 92.0], [80.0, 98.0], [92.0, 94.0]),
            ],
        },
        // ---------------- 战斗动作 ----------------
        MotionDef {
            id: "attack_slash", name: "挥砍 / 普攻", category: "combat", fps: 14, looping: false, actions: &["attack", "slash"],
            description: "守备 → 屈膝后仰把武器拉到身后蓄力 → 上步挥砍（身体前压、手臂前挥到接触点）→ 收招回到守备。",
            source: "Mixamo Melee Slash · 预备 → 命中 → 跟随 → 收招",
            key_notes: &["守备站姿", "前摇蓄力（重心后移、武器后拉）", "前摇峰值", "加速挥出（重心前移）", "命中帧（前弓步、手臂前伸到接触点）", "命中跟随", "收招", "回守备"],
            keys: vec![
                pk(0.48, 0.555, -88.0, -90.0, [76.0, 98.0], [104.0, 122.0], [84.0, 92.0], [96.0, 90.0]),
                pk(0.46, 0.580, -98.0, -96.0, [128.0, 168.0], [142.0, 176.0], [78.0, 106.0], [104.0, 116.0]),
                pk(0.455, 0.588, -100.0, -98.0, [148.0, 196.0], [154.0, 188.0], [76.0, 108.0], [106.0, 118.0]),
                pk(0.50, 0.570, -80.0, -86.0, [24.0, -18.0], [72.0, 58.0], [70.0, 106.0], [100.0, 122.0]),
                pk(0.535, 0.556, -68.0, -80.0, [-22.0, -4.0], [52.0, 28.0], [60.0, 112.0], [106.0, 128.0]),
                pk(0.55, 0.560, -64.0, -78.0, [4.0, 44.0], [64.0, 42.0], [58.0, 116.0], [104.0, 126.0]),
                pk(0.52, 0.562, -80.0, -86.0, [58.0, 92.0], [92.0, 106.0], [74.0, 100.0], [98.0, 102.0]),
                pk(0.48, 0.555, -88.0, -90.0, [76.0, 98.0], [104.0, 122.0], [84.0, 92.0], [96.0, 90.0]),
            ],
        },
        MotionDef {
            id: "attack_heavy", name: "重劈 / 蓄力斩", category: "combat", fps: 12, looping: false, actions: &["heavy", "attack", "slash"],
            description: "双手把武器举过头顶后仰蓄力 → 重心前压重劈下砸（弓步、手臂下压到接触点）→ 保持 → 收招。",
            source: "动作游戏重击（heavy cleave）· 预备动作放大",
            key_notes: &["举武器过顶蓄力（后仰）", "蓄力峰值", "前压加速下劈", "重劈命中（弓步、武器下砸）", "命中保持", "收招"],
            keys: vec![
                pk(0.47, 0.565, -96.0, -94.0, [-96.0, -118.0], [-110.0, -86.0], [80.0, 104.0], [102.0, 114.0]),
                pk(0.46, 0.572, -102.0, -96.0, [-110.0, -132.0], [-118.0, -98.0], [78.0, 106.0], [104.0, 116.0]),
                pk(0.49, 0.556, -78.0, -86.0, [-50.0, -14.0], [30.0, 18.0], [70.0, 104.0], [98.0, 120.0]),
                pk(0.55, 0.590, -60.0, -76.0, [48.0, 76.0], [62.0, 76.0], [54.0, 112.0], [100.0, 130.0]),
                pk(0.555, 0.596, -58.0, -74.0, [56.0, 84.0], [68.0, 82.0], [52.0, 114.0], [100.0, 132.0]),
                pk(0.50, 0.560, -86.0, -90.0, [76.0, 96.0], [94.0, 100.0], [76.0, 98.0], [94.0, 94.0]),
            ],
        },
        MotionDef {
            id: "attack_thrust", name: "突刺", category: "combat", fps: 14, looping: false, actions: &["thrust", "attack"],
            description: "屈肘把武器收到腰侧 → 前脚跨步同时手臂直线前刺 → 收回守备。",
            source: "剑术突刺（lunge thrust）· 直线发力",
            key_notes: &["屈肘收武器", "跨步直刺（前腿弓、后腿蹬直）", "命中保持", "收回"],
            keys: vec![
                pk(0.47, 0.570, -86.0, -88.0, [118.0, 12.0], [112.0, 52.0], [76.0, 104.0], [100.0, 112.0]),
                pk(0.555, 0.556, -72.0, -82.0, [-4.0, 0.0], [76.0, 18.0], [52.0, 118.0], [112.0, 132.0]),
                pk(0.560, 0.558, -70.0, -81.0, [-2.0, 2.0], [78.0, 20.0], [50.0, 120.0], [112.0, 134.0]),
                pk(0.49, 0.558, -86.0, -90.0, [80.0, 96.0], [100.0, 110.0], [80.0, 96.0], [96.0, 94.0]),
            ],
        },
        MotionDef {
            id: "attack_spin", name: "回旋斩", category: "combat", fps: 12, looping: false, actions: &["attack", "spin"],
            description: "反向扭身蓄力 → 手臂张开带动身体旋转横扫（重心稳定、躯干先转）→ 继续旋转 → 收势回守。",
            source: "动作游戏旋风斩（spin attack）· 预备反向扭身",
            key_notes: &["反向扭身蓄力", "横扫启动（手臂张开）", "旋转横扫", "旋转收势"],
            keys: vec![
                pk(0.50, 0.560, -94.0, -92.0, [120.0, 150.0], [40.0, 12.0], [80.0, 100.0], [100.0, 104.0]),
                pk(0.50, 0.552, -88.0, -90.0, [8.0, -2.0], [116.0, 140.0], [76.0, 106.0], [102.0, 112.0]),
                pk(0.50, 0.548, -88.0, -90.0, [-104.0, -144.0], [70.0, 22.0], [70.0, 110.0], [104.0, 118.0]),
                pk(0.50, 0.556, -90.0, -90.0, [76.0, 96.0], [98.0, 104.0], [82.0, 96.0], [96.0, 92.0]),
            ],
        },
        MotionDef {
            id: "block", name: "格挡 / 举盾", category: "combat", fps: 10, looping: true, actions: &["block"],
            description: "重心下沉双脚站稳，前臂抬高把盾牌 / 武器挡在身前，身体微含；受击时保持不动。",
            source: "Mixamo Blocking · 防御姿态",
            key_notes: &["举盾格挡蓄势", "稳住防御（轻微下沉）"],
            keys: vec![
                pk(0.49, 0.568, -84.0, -88.0, [22.0, -76.0], [74.0, 22.0], [74.0, 106.0], [102.0, 104.0]),
                pk(0.485, 0.578, -82.0, -87.0, [26.0, -80.0], [78.0, 26.0], [72.0, 108.0], [104.0, 106.0]),
            ],
        },
        // ---------------- 技能 / 施法 ----------------
        MotionDef {
            id: "cast_charge", name: "蓄力施法", category: "skill", fps: 12, looping: false, actions: &["cast", "skill"],
            description: "屈膝下沉、双手收于胸腹聚气 → 蓄力后仰抬臂（蓄满）→ 身体前压双手推出释放。",
            source: "RPG Cast · 蓄力 → 满蓄后仰 → 前推释放",
            key_notes: &["起手屈膝、双手聚气", "蓄力下沉", "蓄满后仰抬臂", "前推释放"],
            keys: vec![
                pk(0.50, 0.570, -86.0, -90.0, [52.0, -52.0], [64.0, -44.0], [78.0, 102.0], [98.0, 104.0]),
                pk(0.50, 0.592, -82.0, -88.0, [58.0, -58.0], [70.0, -50.0], [70.0, 110.0], [92.0, 112.0]),
                pk(0.48, 0.560, -98.0, -94.0, [-72.0, -104.0], [-84.0, -96.0], [82.0, 102.0], [98.0, 104.0]),
                pk(0.53, 0.560, -74.0, -84.0, [-16.0, -8.0], [18.0, -6.0], [62.0, 112.0], [104.0, 126.0]),
            ],
        },
        MotionDef {
            id: "skill_release", name: "大招释放", category: "skill", fps: 12, looping: false, actions: &["skill", "ult"],
            description: "起手守备 → 高举蓄力（武器过顶、身体后仰）→ 前冲下劈释放（命中帧重心前压、手臂挥到最大）→ 命中保持 → 收招回待机。",
            source: "动作游戏大招（ultimate）· 起手 → 蓄力 → 释放最大帧 → 收招",
            key_notes: &["起手守备", "高举蓄力", "释放启动", "释放最大帧（命中点：前倾弓步、手臂前压）", "命中保持", "收招"],
            keys: vec![
                pk(0.48, 0.555, -90.0, -92.0, [82.0, 100.0], [98.0, 118.0], [84.0, 92.0], [96.0, 90.0]),
                pk(0.47, 0.575, -102.0, -96.0, [-104.0, -128.0], [-112.0, -92.0], [78.0, 106.0], [104.0, 116.0]),
                pk(0.50, 0.560, -86.0, -90.0, [-58.0, -26.0], [30.0, 24.0], [70.0, 104.0], [98.0, 120.0]),
                pk(0.56, 0.585, -58.0, -74.0, [40.0, 84.0], [58.0, 74.0], [50.0, 112.0], [102.0, 132.0]),
                pk(0.565, 0.592, -56.0, -72.0, [48.0, 92.0], [64.0, 80.0], [48.0, 114.0], [102.0, 134.0]),
                pk(0.50, 0.560, -86.0, -90.0, [78.0, 98.0], [96.0, 104.0], [78.0, 96.0], [96.0, 94.0]),
            ],
        },
        MotionDef {
            id: "dash_strike", name: "冲刺斩", category: "skill", fps: 14, looping: false, actions: &["dash", "skill"],
            description: "压低重心蓄势 → 前倾冲刺（后腿蹬直、躯干大幅前倾）→ 前跨贯穿斩（命中点）→ 收步站稳。",
            source: "动作游戏突进斩（dash strike）· 蓄势 → 冲刺 → 斩击",
            key_notes: &["压低重心蓄势", "前倾冲刺（后腿蹬直）", "前跨贯穿斩（命中点）", "收步站稳"],
            keys: vec![
                pk(0.52, 0.610, -66.0, -80.0, [104.0, 148.0], [72.0, 96.0], [54.0, 120.0], [100.0, 122.0]),
                pk(0.57, 0.575, -52.0, -72.0, [122.0, 158.0], [30.0, 12.0], [60.0, 104.0], [118.0, 140.0]),
                pk(0.60, 0.560, -64.0, -78.0, [-14.0, -2.0], [70.0, 26.0], [46.0, 118.0], [118.0, 136.0]),
                pk(0.54, 0.560, -84.0, -90.0, [78.0, 96.0], [98.0, 106.0], [76.0, 98.0], [98.0, 94.0]),
            ],
        },
        MotionDef {
            id: "shoot", name: "射击 / 开火", category: "skill", fps: 14, looping: false, actions: &["shoot", "fire"],
            description: "举枪平举瞄准（前臂抬起对准前方）→ 开火瞬间手臂后坐、躯干微后仰 → 回落。",
            source: "Mixamo Shooting · 瞄准 → 后坐 → 回位",
            key_notes: &["举枪瞄准（双臂平举向前）", "开火后坐（手臂上抬、躯干后仰）", "回落恢复"],
            keys: vec![
                pk(0.48, 0.560, -86.0, -88.0, [-6.0, -4.0], [10.0, -2.0], [78.0, 100.0], [98.0, 96.0]),
                pk(0.475, 0.556, -94.0, -92.0, [-24.0, -30.0], [4.0, -18.0], [80.0, 100.0], [98.0, 96.0]),
                pk(0.48, 0.560, -86.0, -88.0, [-6.0, -4.0], [10.0, -2.0], [78.0, 100.0], [98.0, 96.0]),
            ],
        },
        // ---------------- 受击 / 状态 ----------------
        MotionDef {
            id: "hurt", name: "受击后仰", category: "state", fps: 14, looping: false, actions: &["hurt"],
            description: "受击冲击：躯干向后仰、头部后甩、双臂外张 → 踉跄后退半步 → 回正稳住；击退位移由代码按受击方向施加。",
            source: "动作游戏受击（hit reaction）· 冲击 → 后仰 → 回弹",
            key_notes: &["受击冲击（胸口后缩）", "后仰 / 侧扭（躯干大幅后仰、头后甩）", "回弹（重心前收）", "恢复站姿"],
            keys: vec![
                pk(0.49, 0.560, -86.0, -84.0, [46.0, 18.0], [112.0, 132.0], [80.0, 102.0], [100.0, 96.0]),
                pk(0.455, 0.566, -110.0, -104.0, [30.0, -14.0], [136.0, 164.0], [66.0, 100.0], [106.0, 120.0]),
                pk(0.475, 0.566, -96.0, -94.0, [62.0, 44.0], [112.0, 122.0], [74.0, 100.0], [102.0, 104.0]),
                pk(0.50, 0.555, -90.0, -92.0, STAND_ARM_F, STAND_ARM_B, STAND_LEG_F, STAND_LEG_B),
            ],
        },
        MotionDef {
            id: "knockdown", name: "击飞倒地", category: "state", fps: 12, looping: false, actions: &["hurt", "knockdown"],
            description: "受击双脚离地、身体后仰飞起（四肢张开）→ 背部着地 → 弹起回落躺平；水平位移由代码冲量控制。",
            source: "动作游戏击飞（knockback / launch）· 抛物线击飞",
            key_notes: &["受击离地（身体后仰、四肢张开）", "空中后飞", "背部着地", "弹起回落躺地"],
            keys: vec![
                pk(0.48, 0.550, -104.0, -100.0, [26.0, -12.0], [128.0, 152.0], [74.0, 110.0], [96.0, 116.0]),
                pk(0.44, 0.535, -128.0, -118.0, [10.0, -28.0], [146.0, 168.0], [60.0, 104.0], [92.0, 124.0]),
                pk(0.40, 0.600, -166.0, -156.0, [64.0, 96.0], [112.0, 132.0], [52.0, 96.0], [76.0, 104.0]),
                pk(0.38, 0.615, -176.0, -170.0, [70.0, 104.0], [104.0, 120.0], [44.0, 92.0], [66.0, 96.0]),
            ],
        },
        MotionDef {
            id: "death", name: "死亡倒地", category: "state", fps: 10, looping: false, actions: &["death"],
            description: "失衡摇晃 → 屈膝跪地 → 向前 / 侧倾倒下 → 躺地静止停留（最后一格保持不消失、不回环）。",
            source: "Mixamo Death · 失衡 → 跪倒 → 倒地 → 静止",
            key_notes: &["失衡（身体摇晃后仰）", "踉跄", "屈膝跪地", "倾倒", "倒地接触", "落地稳住", "静止", "静止停留"],
            keys: vec![
                pk(0.50, 0.552, -98.0, -96.0, [68.0, 84.0], [110.0, 126.0], [82.0, 96.0], [98.0, 94.0]),
                pk(0.505, 0.565, -92.0, -98.0, [60.0, 88.0], [116.0, 122.0], [78.0, 106.0], [100.0, 102.0]),
                pk(0.51, 0.628, -74.0, -80.0, [66.0, 92.0], [106.0, 114.0], [40.0, 132.0], [94.0, 122.0]),
                pk(0.53, 0.688, -50.0, -66.0, [70.0, 96.0], [100.0, 104.0], [34.0, 140.0], [90.0, 136.0]),
                pk(0.56, 0.710, -22.0, -40.0, [78.0, 96.0], [94.0, 98.0], [38.0, 146.0], [84.0, 142.0]),
                pk(0.60, 0.800, -8.0, -16.0, [60.0, 20.0], [70.0, 30.0], [168.0, 176.0], [150.0, 170.0]),
                pk(0.60, 0.802, -6.0, -12.0, [58.0, 16.0], [68.0, 26.0], [170.0, 176.0], [152.0, 172.0]),
                pk(0.60, 0.802, -6.0, -12.0, [58.0, 16.0], [68.0, 26.0], [170.0, 176.0], [152.0, 172.0]),
            ],
        },
        MotionDef {
            id: "victory", name: "胜利", category: "state", fps: 8, looping: false, actions: &["victory"],
            description: "收招喘息 → 高举武器 / 举拳庆祝（挺胸抬头）→ 保持；可循环轻晃。",
            source: "Mixamo Victory · 举臂庆祝",
            key_notes: &["收招喘息", "高举武器庆祝", "保持"],
            keys: vec![
                pk(0.50, 0.560, -88.0, -90.0, [78.0, 90.0], [100.0, 100.0], [84.0, 94.0], [96.0, 92.0]),
                pk(0.50, 0.548, -90.0, -94.0, [-84.0, -96.0], [-100.0, -88.0], [86.0, 90.0], [94.0, 90.0]),
                pk(0.50, 0.552, -90.0, -93.0, [-80.0, -92.0], [-98.0, -88.0], [86.0, 90.0], [94.0, 90.0]),
            ],
        },
    ]
}

/// 参考资料 / 成熟体系（展示在工具箱页面，说明数据来源与对标标准）。
pub const REFERENCES: [&str; 7] = [
    "OpenPose / DWPose · COCO-18 人体关键点规范（本图鉴 15 关节点 + 骨骼连线）",
    "Mixamo（Adobe）· 游戏角色通用动作库：Idle / Walk / Run / Jump / Fall / Melee / Heavy / Cast / Hit / Death / Victory",
    "CMU Graphics Lab Motion Capture Database · AMASS / HumanML3D 动作捕捉数据集（步态与运动节奏）",
    "Spine / DragonBones / Rive / Godot Skeleton2D · 2D 骨骼动画管线（骨骼 + 关键帧 + 插值）",
    "Disney 动画十二法则 · 预备（anticipation）/ 挤压拉伸 / 跟随与重叠 / 时间与节奏",
    "游戏动作设计惯例 · 接触 → 下沉 → 过渡 → 上升（走跑四拍）、预备 → 命中 → 跟随 → 收招（攻击）",
    "find-skills 社区技能参考：github/awesome-copilot@game-engine（14.1K）、jeffallan/claude-skills@game-developer（7.8K）、mengto/skills@build-rigged-game-assets（2.3K）、el4cteo/blender-skills@blender-animation（3.6K）、meowa-ai/meowa-skills@game-assets（1.5K）",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionView {
    pub id: String,
    pub name: String,
    pub category: String,
    pub category_label: String,
    pub fps: u32,
    pub looping: bool,
    pub frames: u32,
    pub duration_ms: u32,
    pub actions: Vec<String>,
    pub description: String,
    pub key_notes: Vec<String>,
    pub source: String,
    /// 每个关键帧解算出的 15 个关节坐标（归一化 0..1，x 向右 y 向下）。
    pub keyframes: Vec<Vec<[f32; 2]>>,
    /// 可直接复制的动作提示词（用于生成英雄动作 / 技能帧）。
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionAtlas {
    pub joints: Vec<String>,
    pub categories: Vec<CategoryInfo>,
    pub motions: Vec<MotionView>,
    pub references: Vec<String>,
    pub max_refs: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryInfo {
    pub key: String,
    pub label: String,
    pub count: usize,
}

fn motion_prompt(name: &str, def: &MotionDef, looping: bool) -> String {
    format!(
        "【火柴人骨架运动参考：{}（{}，{}fps，{}，关键姿态 {} 个）】\n动作拆解：{}\n关键姿态顺序：{}\n骨架要点：默认面朝画面右侧；重心（髋部）随动作前后 / 上下移动；按以上关节顺序画出起手 → 关键命中 → 收招/缓冲，四肢角度与重心位置参考火柴人骨架；只借鉴动作姿态与节奏，不要画成火柴人（保持角色立绘外观）。",
        name,
        def.id,
        def.fps,
        if looping { "循环" } else { "单次" },
        def.keys.len(),
        def.description,
        def.key_notes.join(" → "),
    )
}

fn build_view(def: &MotionDef) -> MotionView {
    let frames = def.keys.len() as u32;
    let keyframes: Vec<Vec<[f32; 2]>> = def.keys.iter().map(|k| solve(*k)).collect();
    let actions = def.actions.iter().map(|s| s.to_string()).collect();
    MotionView {
        id: def.id.to_string(),
        name: def.name.to_string(),
        category: def.category.to_string(),
        category_label: category_label(def.category).to_string(),
        fps: def.fps,
        looping: def.looping,
        frames,
        duration_ms: ((frames.max(1) as f32 / def.fps.max(1) as f32) * 1000.0).round() as u32,
        actions,
        description: def.description.to_string(),
        key_notes: def.key_notes.iter().map(|s| s.to_string()).collect(),
        source: def.source.to_string(),
        keyframes,
        prompt: motion_prompt(def.name, def, def.looping),
    }
}

/// 完整骨架运动图鉴。
pub fn atlas() -> MotionAtlas {
    let defs = motions();
    let mut cats: Vec<CategoryInfo> = Vec::new();
    for def in &defs {
        if let Some(c) = cats.iter_mut().find(|c| c.key == def.category) {
            c.count += 1;
        } else {
            cats.push(CategoryInfo {
                key: def.category.to_string(),
                label: category_label(def.category).to_string(),
                count: 1,
            });
        }
    }
    MotionAtlas {
        joints: JOINT_NAMES.iter().map(|s| s.to_string()).collect(),
        categories: cats,
        motions: defs.iter().map(build_view).collect(),
        references: REFERENCES.iter().map(|s| s.to_string()).collect(),
        max_refs: MAX_REFS,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct MotionRefsFile {
    #[serde(default)]
    motion_ids: Vec<String>,
    #[serde(default)]
    updated_at: String,
}

fn valid_ids() -> Vec<&'static str> {
    motions().into_iter().map(|m| m.id).collect()
}

/// 图鉴里是否存在该骨架运动 id。
pub fn exists(id: &str) -> bool {
    valid_ids().contains(&id.trim())
}

/// 骨架运动中文名（不存在的 id 返回 None）。
pub fn motion_name(id: &str) -> Option<String> {
    motions().into_iter().find(|m| m.id == id.trim()).map(|m| m.name.to_string())
}

/// 用户为某个资产生成 / 重生成指定的骨架运动参考提示词（强约束：必须按此骨架动作重画）。
pub fn motion_ref_prompt(id: &str) -> Option<String> {
    let def = motions().into_iter().find(|m| m.id == id.trim())?;
    Some(format!(
        "\n\n【骨架运动参考（用户指定：{}；{}，必须按此骨架动作重画）】\n动作拆解：{}\n关键姿态顺序（按顺序对应各格）：{}\n要求：精灵图的逐格姿态、肢体摆动方向、重心（髋部）前后 / 上下移动与命中时机都按此骨架运动安排；保持角色立绘的外观一致，不要画成火柴人。\n",
        def.name,
        def.id,
        def.description,
        def.key_notes.join(" → ")
    ))
}

/// 读取项目已选骨架运动 id 列表（过滤掉图鉴里不存在的 id）。
pub fn selected_ids(project_dir: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(project_dir.join(MOTION_REFS_REL)) else {
        return Vec::new();
    };
    let Ok(file) = serde_json::from_str::<MotionRefsFile>(&raw) else {
        return Vec::new();
    };
    let valid = valid_ids();
    file.motion_ids
        .into_iter()
        .filter(|id| valid.contains(&id.as_str()))
        .take(MAX_REFS)
        .collect()
}

/// 保存项目已选骨架运动列表（去重、过滤未知 id、最多 MAX_REFS 个）。
pub fn set_selected(project_dir: &Path, ids: &[String]) -> Result<Vec<String>, String> {
    let valid = valid_ids();
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        let id = id.trim();
        if valid.contains(&id) && !out.iter().any(|x| x == id) {
            out.push(id.to_string());
        }
    }
    out.truncate(MAX_REFS);
    let file = MotionRefsFile {
        motion_ids: out.clone(),
        updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };
    if let Some(parent) = project_dir.join(MOTION_REFS_REL).parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 .forge 目录失败：{}", e))?;
    }
    fs::write(
        project_dir.join(MOTION_REFS_REL),
        serde_json::to_string_pretty(&file).unwrap_or_default(),
    )
    .map_err(|e| format!("保存骨架运动参考失败：{}；请检查项目目录权限后重试。", e))?;
    Ok(out)
}

/// 生成英雄动作 / 技能精灵图时注入：把项目已选的骨架运动参考拼进提示词。
pub fn selected_refs_prompt(project_dir: &Path) -> String {
    let ids = selected_ids(project_dir);
    if ids.is_empty() {
        return String::new();
    }
    let defs = motions();
    let mut lines: Vec<String> = Vec::new();
    for id in ids {
        if let Some(def) = defs.iter().find(|d| d.id == id) {
            lines.push(format!(
                "- {}（{}，{}fps，{}）：{}；关键姿态：{}",
                def.name,
                def.id,
                def.fps,
                if def.looping { "循环" } else { "单次" },
                def.description,
                def.key_notes.join(" → ")
            ));
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "\n\n【骨架运动参考（工具箱「骨架运动图鉴」已选的成熟火柴人动作，姿态顺序与重心移动按此参考；保持角色外观一致，不要画成火柴人）】\n{}\n",
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_catalog_is_complete_and_joints_stay_inside_frame() {
        let a = atlas();
        assert!(a.motions.len() >= 18, "motions={}", a.motions.len());
        assert_eq!(a.joints.len(), 15);
        assert!(a.categories.len() >= 4);
        // id 唯一
        let mut ids: Vec<&str> = a.motions.iter().map(|m| m.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), a.motions.len());
        for m in &a.motions {
            assert!(m.frames >= 2 && m.fps >= 6, "{}", m.id);
            assert_eq!(m.keyframes.len(), m.keyframes[0].len().min(m.keyframes.len()));
            assert!(m.prompt.contains("火柴人骨架运动参考"));
            for (fi, kf) in m.keyframes.iter().enumerate() {
                assert_eq!(kf.len(), 15, "{} 关键帧 {} 关节数不对", m.id, fi);
                for (ji, p) in kf.iter().enumerate() {
                    assert!(
                        p[0] > 0.02 && p[0] < 0.98 && p[1] > 0.02 && p[1] < 0.98,
                        "{} 关键帧 {} 关节 {} 越界 {:?}",
                        m.id,
                        fi,
                        JOINT_NAMES[ji],
                        p
                    );
                }
            }
        }
        // 待机：头在髋上方、脚在髋下方
        let idle = a.motions.iter().find(|m| m.id == "idle").unwrap();
        let kf = &idle.keyframes[0];
        assert!(kf[0][1] < kf[2][1], "头应在髋上方: head={:?} hip={:?}", kf[0], kf[2]);
        assert!(kf[11][1] > kf[2][1], "脚踝应在髋下方: ankle={:?} hip={:?}", kf[11], kf[2]);
    }

    #[test]
    fn motion_ref_prompt_by_id_is_forced_reference_and_unknown_is_none() {
        assert!(exists("attack_slash") && exists("run"));
        assert!(!exists("not-exist"));
        assert_eq!(motion_name("attack_slash").as_deref(), Some("挥砍 / 普攻"));
        let p = motion_ref_prompt("attack_slash").unwrap();
        assert!(p.contains("用户指定") && p.contains("必须按此骨架动作重画") && p.contains("蓄力") && p.contains("命中帧"));
        assert!(motion_ref_prompt("not-exist").is_none());
    }

    #[test]
    fn selected_refs_prompt_roundtrip_and_filters_unknown_ids() {
        let dir = std::env::temp_dir().join(format!("forge-motion-refs-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        // 默认没有参考
        assert!(selected_refs_prompt(&dir).is_empty());
        let saved = set_selected(&dir, &["run".into(), "attack_slash".into(), "not-exist".into(), "run".into()]).unwrap();
        assert_eq!(saved, vec!["run".to_string(), "attack_slash".to_string()]);
        assert_eq!(selected_ids(&dir), saved);
        let prompt = selected_refs_prompt(&dir);
        assert!(prompt.contains("骨架运动参考") && prompt.contains("奔跑") && prompt.contains("挥砍 / 普攻"), "{}", prompt);
        assert!(!prompt.contains("not-exist"));
        // 清空
        let cleared = set_selected(&dir, &[]).unwrap();
        assert!(cleared.is_empty());
        assert!(selected_refs_prompt(&dir).is_empty());
        let _ = fs::remove_dir_all(dir);
    }
}
