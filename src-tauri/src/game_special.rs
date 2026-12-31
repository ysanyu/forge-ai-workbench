//! 小游戏专项检查、产物证据与类型玩法指南（全程本机，仅写项目 `.forge/`，不删除用户文件）。
//!
//! 在玩法设计卡与数值卡之外，补齐小游戏最容易漏掉的专项能力：
//!   - 7 项专项检查：核心循环、关卡与难度曲线、失败与重开、首局引导、存档与恢复、渲染与画质、技能机制与英雄动作；
//!   - 4 类产物证据：通关验证截图或录屏、性能数据、失败与重开流程验证、试玩记录与复现步骤；
//!     自动扫描 `.forge/evidence/`、`evidence/`、`screenshots/`、`recordings/`、
//!     `test-results/`、`docs/`、`prototype/`（只读，不删除任何文件），也可手动登记项目内路径；
//!   - 按小游戏类型（休闲 / 放置 / 塔防 / 跑酷 / 消除 / 射击 / 解谜 / 模拟经营 / 冒险 / 平台跳跃）
//!     给出玩法设计检查清单、常见坑与提示词模板，新建小游戏时自动注入；
//!   - 失败项生成回填对话的提示词（只预填，不自动发送、不联网）。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const GAME_SPECIAL_REL: &str = ".forge/game-special.json";
const MAX_NOTE_CHARS: usize = 400;
const MAX_SCAN_ENTRIES: usize = 400;
const MAX_SCAN_DEPTH: usize = 2;
const MAX_PERF_BYTES: u64 = 16 * 1024;

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn default_local_only() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpecialCheck {
    pub id: String,
    pub label: String,
    pub expected: String,
    pub hint: String,
    /// pass | fail | pending
    pub status: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SpecialEvidence {
    pub id: String,
    pub label: String,
    pub hint: String,
    /// pass | fail
    pub status: String,
    pub path: String,
    pub abs_path: String,
    pub exists: bool,
    pub detail: String,
    pub manual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenreGuide {
    pub id: String,
    pub label: String,
    pub checklist: Vec<String>,
    pub pitfalls: Vec<String>,
    pub prompt_template: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenreBrief {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameSpecialState {
    pub project: String,
    pub genre: String,
    pub genre_label: String,
    pub genres: Vec<GenreBrief>,
    pub checks: Vec<SpecialCheck>,
    pub evidence: Vec<SpecialEvidence>,
    pub done_count: usize,
    pub total: usize,
    pub pass_count: usize,
    pub fail_count: usize,
    pub pending_count: usize,
    pub evidence_pass: usize,
    pub evidence_total: usize,
    pub all_done: bool,
    pub conclusion: String,
    pub guide: GenreGuide,
    pub prompt_preview: String,
    pub updated_at: String,
    pub path: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CheckRecord {
    #[serde(default)]
    id: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct EvidenceRecord {
    #[serde(default)]
    id: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SpecialFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    template: bool,
    /// 用户手动切换的类型；空串表示按项目描述自动识别。
    #[serde(default)]
    genre: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    checks: Vec<CheckRecord>,
    #[serde(default)]
    evidence: Vec<EvidenceRecord>,
}

// ---------------- 7 项专项检查 ----------------

pub const CHECK_DEFS: [(&str, &str, &str, &str); 7] = [
    (
        "coreLoop",
        "核心循环",
        "开始界面 → 核心玩法 → 结算 → 重开可以完整走通，玩家反复做同一动作仍有明确目标与即时反馈。",
        "先跑一遍玩法原型，确认从开始到结算没有死路、卡死或无响应按钮。",
    ),
    (
        "difficultyCurve",
        "关卡与难度曲线",
        "首版至少 1 个可玩关卡 / 波次；难度按数值卡（生命 / 速度 / 刷新间隔 / 奖励成长）逐关或逐波递增，不出现无解或永远太简单。",
        "对照数值卡里的 level.* 难度参数，试玩至少 3 波确认节奏有变化。",
    ),
    (
        "failRestart",
        "失败与重开",
        "失败条件明确（生命归零 / 超时 / 漏怪等）；结算界面显示结果；点重开或按 R 后分数 / 生命 / 位置 / 计时全部重置。",
        "故意触发一次失败，再点重开或按 R，确认所有状态归零且能重新开始。",
    ),
    (
        "firstRunGuide",
        "首局引导",
        "首局 30 秒内给出操作提示与当前目标；引导可跳过或自动消失，不遮挡核心玩法与 HUD。",
        "清空本地存档后首次进入，确认引导出现、看得懂、不挡操作。",
    ),
    (
        "saveRestore",
        "存档与恢复",
        "刷新 / 退出后可以恢复进度，或设计卡明确说明本作无存档且不出现误导性的存档入口；本地存档有版本号与损坏兜底。",
        "刷新页面或重开应用，确认进度能恢复或出现明确的无存档提示。",
    ),
    crate::game_render::RENDER_CHECK_DEF,
    crate::game_skill::SKILL_CHECK_DEF,
];

pub const EVIDENCE_DEFS: [(&str, &str, &str); 4] = [
    (
        "playthrough",
        "通关验证截图或录屏",
        "提供通关 / 结算界面的截图（png / jpg / webp / gif）或录屏（mp4 / webm / mov），放在 .forge/evidence/、evidence/、screenshots/ 或 recordings/ 下，文件名含 playthrough / win / clear / 通关 / 胜利 / 结算。",
    ),
    (
        "performance",
        "性能数据",
        "提供帧率与加载时长数据（perf.json / fps.txt / performance.md 等），放在 .forge/evidence/ 或 evidence/ 下，文件名或内容包含 fps / frameRate / loadTime / 帧率 / 加载时长。",
    ),
    (
        "restart",
        "失败与重开流程验证",
        "提供失败 → 结算 → 重开的验证记录或截图（文件名含 restart / retry / fail / 失败 / 重开），或把专项检查「失败与重开」标记为通过。",
    ),
    (
        "playtest",
        "试玩记录与复现步骤",
        "实际启动游戏按试玩验证走一遍（开始 → 操作 → 失败 → 重开），把发现的问题与复现步骤写成 .forge/evidence/playtest.md（或文件名含 playtest / 试玩 / 复现 的记录 / 截图），写明：问题、复现步骤、期望、实际。",
    ),
];

fn normalize_check_id(raw: &str) -> Option<&'static str> {
    let s = raw.trim();
    CHECK_DEFS
        .iter()
        .find(|(id, label, _, _)| *id == s || *label == s)
        .map(|(id, _, _, _)| *id)
}

fn normalize_evidence_id(raw: &str) -> Option<&'static str> {
    let s = raw.trim();
    EVIDENCE_DEFS
        .iter()
        .find(|(id, label, _)| *id == s || *label == s)
        .map(|(id, _, _)| *id)
}

fn normalize_check_status(raw: &str) -> Option<&'static str> {
    let s = raw.trim().to_lowercase();
    match s.as_str() {
        "pass" | "passed" | "ok" | "done" | "通过" | "已通过" => Some("pass"),
        "fail" | "failed" | "error" | "未通过" | "不通过" | "失败" => Some("fail"),
        "pending" | "todo" | "" | "待验收" | "待检查" => Some("pending"),
        _ => None,
    }
}

fn status_label(status: &str) -> &'static str {
    match status {
        "pass" => "通过",
        "fail" => "未通过",
        _ => "待验收",
    }
}

// ---------------- 类型玩法指南 ----------------

struct GenreDef {
    id: &'static str,
    label: &'static str,
    keywords: &'static [&'static str],
    checklist: &'static [&'static str],
    pitfalls: &'static [&'static str],
    prompt_template: &'static str,
}

static GENRES: [GenreDef; 11] = [
    GenreDef {
        id: "idle",
        label: "放置 / 挂机",
        keywords: &["放置", "挂机", "idle", "离线收益", "挂机收益"],
        checklist: &[
            "离线收益有上限与结算弹窗，回来能看到获得了多少资源",
            "点击 / 挂机产出与升级成本匹配：升级后回本时间可控、不卡死",
            "升级成本按数值卡 cost.* / economy.* 递增，产出按 economy.* 成长",
            "本地存档记录资源 / 等级 / 时间戳，刷新后能恢复，时钟回拨有兜底",
            "首局 30 秒内说明「挂机产出 → 升级 → 更快产出」循环",
        ],
        pitfalls: &[
            "离线收益不设上限导致资源无限膨胀",
            "升级成本成长快于产出成长，玩家很快卡死没得玩",
            "刷新或退出后丢档，没有版本号与损坏兜底",
            "只有一个按钮却没有任何数值反馈，看不出变强",
            "长时间挂机后数字溢出或显示成科学计数法",
        ],
        prompt_template: "按放置 / 挂机小游戏实现：先写清「挂机产出 → 消耗升级 → 产出变快」的核心循环；离线收益设上限并弹结算；成本与产出成长严格读取数值卡 economy.* / cost.*；本地存档带版本号，刷新后恢复；首局给 30 秒引导。",
    },
    GenreDef {
        id: "tower_defense",
        label: "塔防",
        keywords: &["塔防", "tower defense", "tower_defense", "炮塔", "防御塔", "守塔"],
        checklist: &[
            "出怪路线与波次表清晰：每波怪物数量 / 类型 / 间隔 / 血量成长",
            "炮塔有明确差异（射程 / 攻速 / 伤害 / 造价），升级与出售规则清楚",
            "经济循环：击杀产出 → 建塔 / 升级消耗 → 更高波次产出，与数值卡一致",
            "失败条件明确（漏怪扣生命 / 基地血量归零）且结算后可一键重开",
            "首局引导说明建塔位置与升级方式；高波次下帧率与子弹数量可控",
        ],
        pitfalls: &[
            "波次与怪物属性写死在代码里，与数值卡 level.* 不一致",
            "只有一种炮塔或没有克制关系，策略单一",
            "漏怪后不及时结算，玩家不知道已经输了",
            "升级成本与收益不透明，玩家不知道怎么选",
            "只测第 1 波，没有测高波次的经济平衡与性能",
        ],
        prompt_template: "按塔防小游戏实现：波次表与怪物属性读取数值卡 level.*；至少 2 种炮塔并有射程 / 攻速 / 伤害差异；击杀产出与建塔 / 升级消耗按 economy.* / cost.* 执行；漏怪扣生命并在结算界面可重开；首局引导说明建塔与升级。",
    },
    GenreDef {
        id: "runner",
        label: "跑酷 / 无尽跑",
        keywords: &["跑酷", "runner", "无尽跑", "冲刺跑", "横版跑酷"],
        checklist: &[
            "移动 / 跳跃 / 下蹲操作响应及时，落地与碰撞判定不飘",
            "障碍与道具按难度曲线生成：速度与密度随距离 / 分数递增",
            "得分与距离 / 收集物钩子明确，HUD 实时更新",
            "撞障碍后失败结算，按 R 或按钮重开后速度 / 分数 / 障碍全部重置",
            "首局引导给出操作提示；横竖屏分辨率下画面不裁切",
        ],
        pitfalls: &[
            "碰撞盒比画面大很多，看起来没撞却判失败",
            "重开后速度 / 计分 / 障碍队列没清空，越玩越怪",
            "难度只靠加速导致后期无解",
            "只支持键盘，触屏没有点击跳跃",
            "背景滚动与游戏逻辑帧率耦合，低帧率时速度变慢",
        ],
        prompt_template: "按跑酷小游戏实现：操作（键盘 / 触屏）响应及时；障碍密度与速度按数值卡 level.* 递增；碰撞判定贴合画面；失败结算后重开完全重置；首局给出操作引导。",
    },
    GenreDef {
        id: "match",
        label: "消除 / 三消",
        keywords: &["消除", "三消", "match3", "match-3", "连连看", "消消乐"],
        checklist: &[
            "交换 / 点击规则、消除判定与连锁反应稳定，不会出现无法匹配的死局",
            "步数或时间限制、目标分数 / 目标块数量清晰",
            "无解时自动重排或提示，补位动画不卡死",
            "得分与连击倍率读取数值卡 economy.*，目标进度随关卡上升",
            "重开 / 下一关 / 刷新后进度与存档表现明确",
        ],
        pitfalls: &[
            "交换后无法消除却不回退，棋盘状态错乱",
            "出现无解局面没有洗牌，玩家只能重开",
            "连锁动画阻塞输入导致点击无响应",
            "目标与步数不匹配，关卡不可能通关",
            "只测随机点击，没有测重开与下一关状态重置",
        ],
        prompt_template: "按消除 / 三消小游戏实现：交换与消除判定稳定；无解自动重排；目标分数 / 步数读取数值卡 level.*；得分与连击倍率按 economy.* 执行；结算后可重开或进入下一关并重置棋盘。",
    },
    GenreDef {
        id: "shooter",
        label: "射击 / 弹幕",
        keywords: &["射击", "弹幕", "shooter", "打飞机", "飞机大战", "枪战"],
        checklist: &[
            "射击频率、子弹速度、敌人波次与生成间隔读取数值卡",
            "受击 / 无敌帧 / 生命值反馈清晰，失败结算后可重开",
            "敌人难度随波次成长（血量 / 速度 / 数量），有阶段变化",
            "首局引导说明移动 / 射击 / 躲避操作",
            "高弹幕量下帧率稳定，移动端触控拖拽可操作",
        ],
        pitfalls: &[
            "受击后连续掉血没有无敌帧，瞬间死亡",
            "敌人凭空生成在玩家身上，无法躲避",
            "子弹与敌人对象不回收，长时间游玩掉帧",
            "重生后敌人 / 子弹 / 分数没有清空",
            "只支持鼠标，触屏拖拽没有适配",
        ],
        prompt_template: "按射击小游戏实现：射击频率、敌人波次与生命读取数值卡；受击有无敌帧；波次难度递增；失败结算后可重开并清空子弹与敌人；首局给操作引导。",
    },
    GenreDef {
        id: "platformer",
        label: "平台跳跃",
        keywords: &["平台跳跃", "跳跃", "platformer", "马里奥", "闯关"],
        checklist: &[
            "跳跃高度 / 手感、重力与碰撞判定稳定，不会穿墙或卡住",
            "关卡有明确起点、终点与障碍，失败（掉落 / 敌人）后可重开",
            "收集物、检查点或计分规则清晰，HUD 可见",
            "关卡参数（速度 / 跳跃 / 敌人）与数值卡一致",
            "首局引导说明移动与跳跃；不同分辨率下视野合理",
        ],
        pitfalls: &[
            "碰撞检测只判中心点，角色卡进地形",
            "跳跃手感过飘或过重，没有土狼时间 / 缓冲",
            "失败后从关卡中途恢复却没有重置敌人状态",
            "镜头跟随抖动或看不到前方障碍",
            "只有键盘操作，触屏没有虚拟按键",
        ],
        prompt_template: "按平台跳跃小游戏实现：跳跃 / 重力 / 碰撞稳定；关卡有起点终点与失败条件；数值读取数值卡；失败后可重开并重置关卡状态；首局给操作引导。",
    },
    GenreDef {
        id: "puzzle",
        label: "解谜 / 益智",
        keywords: &["解谜", "推箱子", "puzzle", "迷宫", "拼图"],
        checklist: &[
            "关卡目标与规则在首屏说明，玩家知道要做什么",
            "操作可撤销 / 重开，失败或卡关不会只能刷新页面",
            "关卡数据与解法校验（防止无解关卡）",
            "进度存档 / 关卡选择明确，刷新后能继续",
            "提示或步数统计可选，但关键按钮要清晰可点",
        ],
        pitfalls: &[
            "没有撤销 / 重开，走错一步只能刷新页面",
            "关卡数据写死或无法校验，出现无解关卡",
            "操作反馈不明确，不知道是否生效",
            "刷新后进度丢失且没有提示",
            "只适配鼠标，触屏点击区域太小",
        ],
        prompt_template: "按解谜小游戏实现：每关有目标说明与撤销 / 重开；关卡数据可校验避免无解；刷新后恢复进度或明确无存档；首局给规则引导。",
    },
    GenreDef {
        id: "sim",
        label: "模拟经营",
        keywords: &["模拟经营", "经营", "农场", "装修", "simulation", "sim"],
        checklist: &[
            "资源产出 / 消耗 / 升级成本形成闭环，读取数值卡 economy.* / cost.*",
            "订单或阶段目标明确，避免无事可做或资源卡死",
            "时间推进（离线 / 在线）可暂停或有明确结算",
            "本地存档带版本号，刷新 / 退出后恢复进度",
            "首局引导说明第一个赚钱循环，界面信息不拥挤",
        ],
        pitfalls: &[
            "只增不减的资源让经营失去决策",
            "升级成本与产出不匹配，中期必然卡死",
            "时间推进只在动画帧里累加，切后台后进度异常",
            "存档结构改动后老存档读取崩溃",
            "所有系统一次塞进首屏，新手不知道点哪",
        ],
        prompt_template: "按模拟经营小游戏实现：产出 / 消耗 / 升级成本读取数值卡；有阶段目标与首局引导；时间推进与存档带版本号，刷新后能恢复；避免资源无限膨胀与中期卡死。",
    },
    GenreDef {
        id: "rpg",
        label: "冒险 / 角色扮演",
        keywords: &["角色扮演", "rpg", "冒险", "地牢", "装备", "打怪"],
        checklist: &[
            "移动 / 战斗 / 交互操作清晰，战斗数值读取数值卡",
            "关卡或房间推进有目标与难度曲线，失败（死亡）后可重开或复活",
            "装备 / 成长 / 掉落规则明确，与数值卡一致",
            "本地存档记录进度 / 属性 / 背包，刷新后能恢复",
            "首局引导说明操作与目标；HUD 显示生命 / 资源",
        ],
        pitfalls: &[
            "死亡后状态未重置或存档损坏导致无法继续",
            "掉落与成长写死在代码里，和数值卡不一致",
            "战斗无反馈（无受击 / 伤害数字），不知道是否命中",
            "背包 / 属性改动后刷新丢失",
            "只有一条路或一个怪，缺乏目标推进",
        ],
        prompt_template: "按冒险 / 角色扮演小游戏实现：战斗与掉落读取数值卡；有明确关卡目标与失败重开；本地存档记录进度与属性并带版本号；首局给操作与目标引导。",
    },
    GenreDef {
        id: "casual",
        label: "休闲",
        keywords: &["休闲", "casual", "益智", "小游戏", "点击", "躲避", "吃金币", "轻松"],
        checklist: &[
            "30 秒内让玩家理解目标与操作（首局引导）",
            "单局 1~3 分钟，失败后一键重开且状态完全重置",
            "得分 / 进度反馈即时可见（点击、动效或 HUD）",
            "难度随局数 / 波次平滑上升，不出现无解局面",
            "暂停 / 切后台 / 刷新后可继续，或明确提示本作无存档",
        ],
        pitfalls: &[
            "首局没有目标提示，玩家不知道点哪里",
            "失败后重开没有重置分数 / 计时 / 敌人",
            "难度只靠加血导致拖沓，没有节奏变化",
            "坐标按一种分辨率写死，换屏幕就错位",
            "只测过关流程，没有测失败与重开",
        ],
        prompt_template: "按休闲小游戏实现：首屏 30 秒内看懂目标与操作；单局 1~3 分钟；得分与进度实时反馈；难度按数值卡平滑递增；失败后可一键重开并重置全部状态；适配横竖屏。",
    },
    GenreDef {
        id: "generic",
        label: "通用小游戏",
        keywords: &[],
        checklist: &[
            "核心循环闭环：开始界面 → 核心玩法 → 结算 → 重开",
            "操作方式（触控 + 键鼠）在首局引导里说清",
            "失败与胜利条件明确，结算后可一键重开并重置状态",
            "关卡 / 难度参数与数值卡一致，难度逐步上升",
            "本地存档或明确的无存档说明；横竖屏适配与帧率可接受",
        ],
        pitfalls: &[
            "只做了玩法画面，没有开始 / 结算 / 重开闭环",
            "数值写死在代码里，与数值卡不一致",
            "失败后不重置状态，重开仍残留上一局数据",
            "只按一个分辨率测试，换设备错位或被裁切",
            "没提供通关截图 / 性能数据，无法证明可玩性",
        ],
        prompt_template: "按小游戏通用规范实现：先保证开始 → 核心玩法 → 结算 → 重开完整闭环；操作支持触控与键鼠；数值读取数值卡；失败重开状态完全重置；首局给引导；适配锁定方向的分辨率。",
    },
];

pub fn known_genres() -> Vec<GenreBrief> {
    GENRES
        .iter()
        .map(|g| GenreBrief {
            id: g.id.to_string(),
            label: g.label.to_string(),
        })
        .collect()
}

pub fn normalize_genre(raw: &str) -> Option<&'static str> {
    let s = raw.trim().to_lowercase();
    if s.is_empty() {
        return None;
    }
    GENRES
        .iter()
        .find(|g| g.id == s || g.label.to_lowercase() == s || g.label.contains(raw.trim()))
        .map(|g| g.id)
}

fn genre_def(id: &str) -> &'static GenreDef {
    GENRES
        .iter()
        .find(|g| g.id == id)
        .unwrap_or_else(|| GENRES.last().expect("generic genre"))
}

/// 按项目名称 / 描述 / 设计卡内容识别小游戏类型；识别不到时返回 generic。
pub fn detect_genre(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    for g in GENRES.iter() {
        if g.id == "generic" || g.id == "casual" {
            continue;
        }
        if g.keywords.iter().any(|k| lower.contains(&k.to_lowercase())) {
            return g.id;
        }
    }
    let casual = GENRES.iter().find(|g| g.id == "casual");
    if let Some(g) = casual {
        if g.keywords.iter().any(|k| lower.contains(&k.to_lowercase())) {
            return "casual";
        }
    }
    "generic"
}

/// 按关键词命中次数加权识别类型。
/// 玩法设计卡里常提到「挂机 / 离线收益 / 闯关」等后期或局部字眼，首次命中会把主类型判错
/// （例如长期三消 + 客栈经营的设计卡里只提一句「挂机列二期」，就被判成放置）。
/// 这里统计各类型全部关键词的出现次数，取最高分（并列按 GENRES 顺序），没有命中再落 casual / generic。
pub fn detect_genre_weighted(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    let mut best: Option<(&'static str, usize)> = None;
    for g in GENRES.iter() {
        if g.id == "generic" || g.id == "casual" {
            continue;
        }
        let hits: usize = g
            .keywords
            .iter()
            .map(|k| lower.matches(&k.to_lowercase()).count())
            .sum();
        if hits > 0 && best.map(|(_, b)| hits > b).unwrap_or(true) {
            best = Some((g.id, hits));
        }
    }
    if let Some((id, _)) = best {
        return id;
    }
    if let Some(g) = GENRES.iter().find(|g| g.id == "casual") {
        if g.keywords.iter().any(|k| lower.contains(&k.to_lowercase())) {
            return "casual";
        }
    }
    "generic"
}

pub fn genre_guide(id: &str) -> GenreGuide {
    let g = genre_def(id);
    GenreGuide {
        id: g.id.to_string(),
        label: g.label.to_string(),
        checklist: g.checklist.iter().map(|s| s.to_string()).collect(),
        pitfalls: g.pitfalls.iter().map(|s| s.to_string()).collect(),
        prompt_template: g.prompt_template.to_string(),
    }
}

/// 新建小游戏时写进玩法设计卡的「类型玩法检查清单与常见坑」Markdown 段落。
pub fn genre_markdown_block(desc: &str, name: &str) -> String {
    let genre = detect_genre_weighted(&format!("{} {}", name, desc));
    let g = genre_def(genre);
    let mut out = format!(
        "## 10. 类型玩法检查清单与常见坑（自动注入）\n> 识别类型：{}（按项目描述自动识别；可在「专项」页切换类型）\n### 玩法设计检查清单\n",
        g.label
    );
    for item in g.checklist {
        out.push_str(&format!("- [ ] {}\n", item));
    }
    out.push_str("### 常见坑（实现时逐项规避）\n");
    for item in g.pitfalls {
        out.push_str(&format!("- {}\n", item));
    }
    out.push_str(&format!("### 提示词模板\n{}\n", g.prompt_template));
    out
}

pub fn genre_prompt_block(genre_id: &str, prefix: &str) -> String {
    let g = genre_def(genre_id);
    let mut out = format!(
        "\n---\n{}【小游戏类型玩法指南（{}）】\n玩法设计检查清单：\n",
        prefix, g.label
    );
    for item in g.checklist {
        out.push_str(&format!("- {}\n", item));
    }
    out.push_str("常见坑（实现与自检时逐项规避）：\n");
    for item in g.pitfalls {
        out.push_str(&format!("- {}\n", item));
    }
    out.push_str(&format!("提示词模板：{}\n", g.prompt_template));
    out
}

// ---------------- 状态文件 ----------------

fn special_path(project_dir: &Path) -> PathBuf {
    project_dir.join(GAME_SPECIAL_REL)
}

fn read_special_file(project_dir: &Path) -> Result<Option<SpecialFile>, String> {
    let path = special_path(project_dir);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("读取小游戏专项检查失败：{}；请检查项目目录权限后重试。", e))?;
    if raw.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str::<SpecialFile>(&raw).map(Some).map_err(|e| {
        format!(
            "小游戏专项检查文件 .forge/game-special.json 无法解析：{}。请修复该文件内容，或从项目检查点恢复后重试（Forge 不会自动覆盖或删除你的文件）。",
            e
        )
    })
}

fn write_special_file(project_dir: &Path, file: &SpecialFile) -> Result<(), String> {
    crate::generator::ensure_forge_ignored(project_dir);
    let path = special_path(project_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!("创建 .forge 目录失败：{}；请检查项目目录权限后重试。", e)
        })?;
    }
    let text = serde_json::to_string_pretty(file)
        .map_err(|e| format!("整理小游戏专项检查失败：{}；请重试。", e))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp, format!("{}\n", text))
        .map_err(|e| format!("写入小游戏专项检查失败：{}；请检查项目目录权限后重试。", e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("保存小游戏专项检查失败：{}；请重试。", e)
    })
}

/// 新建小游戏时落一份默认专项检查记录；已存在时不覆盖用户文件。
pub fn write_default_special(project_dir: &Path) -> Result<(), String> {
    if special_path(project_dir).exists() {
        return Ok(());
    }
    let file = SpecialFile {
        version: 1,
        template: true,
        genre: String::new(),
        updated_at: String::new(),
        checks: Vec::new(),
        evidence: Vec::new(),
    };
    write_special_file(project_dir, &file)
}

fn require_minigame(project_dir: &Path) -> Result<crate::generator::ProjectMeta, String> {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return Err("小游戏专项检查仅用于小游戏项目".to_string());
    }
    Ok(meta)
}

// ---------------- 证据扫描 ----------------

#[derive(Debug, Clone)]
struct ScannedFile {
    rel: String,
    name_lower: String,
    ext: String,
    _size: u64,
}

const SCAN_DIRS: [&str; 8] = [
    ".forge/evidence",
    "evidence",
    "screenshots",
    "recordings",
    ".forge/checklist/screenshots",
    "test-results",
    "docs",
    "prototype",
];

fn is_media(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "mp4" | "webm" | "mov" | "mkv"
    )
}

fn is_data(ext: &str) -> bool {
    matches!(ext, "json" | "txt" | "md" | "log" | "csv")
}

fn collect_scanned(root: &Path, rel_dir: &str, depth: usize, out: &mut Vec<ScannedFile>) {
    if out.len() >= MAX_SCAN_ENTRIES {
        return;
    }
    let dir_path = root.join(rel_dir);
    let Ok(entries) = fs::read_dir(&dir_path) else {
        return;
    };
    let mut items: Vec<(String, PathBuf, bool)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') && !rel_dir.starts_with(".forge") {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            items.push((name, path, false));
        } else if meta.is_dir() && depth < MAX_SCAN_DEPTH {
            items.push((name, path, true));
        }
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path, is_dir) in items {
        if out.len() >= MAX_SCAN_ENTRIES {
            break;
        }
        if is_dir {
            let sub = format!("{}/{}", rel_dir.trim_end_matches('/'), name);
            collect_scanned(root, &sub, depth + 1, out);
        } else {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let rel = format!("{}/{}", rel_dir.trim_end_matches('/'), name);
            let _size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            out.push(ScannedFile {
                rel,
                name_lower: name.to_lowercase(),
                ext,
                _size,
            });
        }
    }
}

fn scan_project_files(root: &Path) -> Vec<ScannedFile> {
    let mut out = Vec::new();
    for dir in SCAN_DIRS {
        collect_scanned(root, dir, 0, &mut out);
    }
    out
}

fn read_limited(root: &Path, rel: &str) -> String {
    let path = root.join(rel);
    let Ok(meta) = fs::metadata(&path) else {
        return String::new();
    };
    if meta.len() > MAX_PERF_BYTES {
        // 大文件只读前 16KB
        use std::io::Read;
        let Ok(mut f) = fs::File::open(&path) else {
            return String::new();
        };
        let mut buf = vec![0u8; MAX_PERF_BYTES as usize];
        let n = f.read(&mut buf).unwrap_or(0);
        buf.truncate(n);
        return String::from_utf8_lossy(&buf).to_string();
    }
    fs::read_to_string(&path).unwrap_or_default()
}

fn manual_path_ok(root: &Path, raw: &str) -> Option<(String, PathBuf)> {
    let s0 = raw.trim().replace('\\', "/");
    if s0.is_empty() || s0.starts_with("file:") || s0.contains('\0') {
        return None;
    }
    if s0.split('/').any(|seg| seg == "..") {
        return None;
    }
    let mut rel = s0;
    while let Some(rest) = rel.strip_prefix("./") {
        rel = rest.to_string();
    }
    if rel.starts_with('/') {
        let root_norm = root.to_string_lossy().replace('\\', "/");
        let prefix = format!("{}/", root_norm.trim_end_matches('/'));
        if let Some(rest) = rel.strip_prefix(&prefix) {
            rel = rest.to_string();
        } else {
            return None;
        }
    }
    rel = rel.trim_start_matches('/').to_string();
    if rel.is_empty() || rel.split('/').any(|seg| seg == "..") {
        return None;
    }
    let abs = root.join(&rel);
    let meta = fs::metadata(&abs).ok()?;
    if !meta.is_file() {
        return None;
    }
    let canon_root = fs::canonicalize(root).ok()?;
    let canon = fs::canonicalize(&abs).ok()?;
    if !canon.starts_with(&canon_root) {
        return None;
    }
    Some((rel, canon))
}

struct EvidenceScan<'a> {
    files: Vec<ScannedFile>,
    root: &'a Path,
}

impl<'a> EvidenceScan<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            files: scan_project_files(root),
            root,
        }
    }

    fn in_evidence_dir(rel: &str) -> bool {
        rel.starts_with(".forge/evidence/")
            || rel.starts_with("evidence/")
            || rel.starts_with("screenshots/")
            || rel.starts_with("recordings/")
    }

    fn pick_playthrough(&self) -> Option<&ScannedFile> {
        let keywords = ["playthrough", "通关", "win", "victory", "clear", "result", "结算", "胜利"];
        self.files
            .iter()
            .find(|f| is_media(&f.ext) && keywords.iter().any(|k| f.name_lower.contains(k)))
            .or_else(|| {
                self.files
                    .iter()
                    .find(|f| is_media(&f.ext) && Self::in_evidence_dir(&f.rel))
            })
    }

    fn pick_performance(&self) -> Option<&ScannedFile> {
        let name_keys = ["perf", "fps", "frame", "performance", "loadtime", "性能", "帧率", "加载"];
        let content_keys = ["fps", "framerate", "frame_rate", "loadtime", "load_time", "loadms", "帧率", "加载时长", "加载时间"];
        if let Some(f) = self
            .files
            .iter()
            .find(|f| is_data(&f.ext) && name_keys.iter().any(|k| f.name_lower.contains(k)))
        {
            return Some(f);
        }
        self.files.iter().find(|f| {
            if !is_data(&f.ext) {
                return false;
            }
            let text = read_limited(self.root, &f.rel).to_lowercase();
            content_keys.iter().any(|k| text.contains(k))
        })
    }

    fn pick_restart(&self) -> Option<&ScannedFile> {
        let name_keys = ["restart", "retry", "reset", "gameover", "fail", "重开", "失败", "结算"];
        let content_keys = ["restart", "重开", "失败流程", "fail flow", "retry", "reset"];
        if let Some(f) = self.files.iter().find(|f| {
            (is_media(&f.ext) || is_data(&f.ext))
                && name_keys.iter().any(|k| f.name_lower.contains(k))
        }) {
            return Some(f);
        }
        self.files.iter().find(|f| {
            if !is_data(&f.ext) {
                return false;
            }
            let text = read_limited(self.root, &f.rel).to_lowercase();
            content_keys.iter().any(|k| text.contains(k))
        })
    }

    fn pick_playtest(&self) -> Option<&ScannedFile> {
        let name_keys = ["playtest", "play-test", "play_test", "试玩", "复现", "repro", "walkthrough"];
        let content_keys = ["复现步骤", "试玩记录", "试玩验证", "playtest", "repro steps"];
        if let Some(f) = self.files.iter().find(|f| {
            (is_media(&f.ext) || is_data(&f.ext))
                && name_keys.iter().any(|k| f.name_lower.contains(k))
        }) {
            return Some(f);
        }
        self.files.iter().find(|f| {
            if !is_data(&f.ext) {
                return false;
            }
            let text = read_limited(self.root, &f.rel).to_lowercase();
            content_keys.iter().any(|k| text.contains(k))
        })
    }
}

fn make_evidence(
    root: &Path,
    id: &str,
    record: Option<&EvidenceRecord>,
    auto: Option<&ScannedFile>,
    auto_detail: &str,
    manual_problem: Option<String>,
) -> SpecialEvidence {
    let (eid, label, hint) = EVIDENCE_DEFS
        .iter()
        .find(|(x, _, _)| *x == id)
        .map(|(x, l, h)| (*x, *l, *h))
        .unwrap_or((id, id, ""));
    // 1) 手动登记优先
    if let Some(rec) = record {
        let raw = rec.path.trim();
        if !raw.is_empty() {
            if let Some((rel, canon)) = manual_path_ok(root, raw) {
                return SpecialEvidence {
                    id: eid.to_string(),
                    label: label.to_string(),
                    hint: hint.to_string(),
                    status: "pass".to_string(),
                    path: rel,
                    abs_path: canon.to_string_lossy().to_string(),
                    exists: true,
                    detail: format!("已登记本机证据：{}", raw),
                    manual: true,
                };
            }
        }
    }
    // 2) 自动扫描
    if let Some(f) = auto {
        let abs = root.join(&f.rel);
        let canonical = fs::canonicalize(&abs).unwrap_or(abs);
        return SpecialEvidence {
            id: eid.to_string(),
            label: label.to_string(),
            hint: hint.to_string(),
            status: "pass".to_string(),
            path: f.rel.clone(),
            abs_path: canonical.to_string_lossy().to_string(),
            exists: true,
            detail: format!("{}：{}", auto_detail, f.rel),
            manual: false,
        };
    }
    // 3) 缺失
    let detail = match manual_problem {
        Some(msg) => msg,
        None => format!("尚未发现「{}」的本地证据。", label),
    };
    SpecialEvidence {
        id: eid.to_string(),
        label: label.to_string(),
        hint: hint.to_string(),
        status: "fail".to_string(),
        path: String::new(),
        abs_path: String::new(),
        exists: false,
        detail,
        manual: false,
    }
}

fn build_evidence(
    root: &Path,
    records: &[EvidenceRecord],
    checks: &[SpecialCheck],
) -> Vec<SpecialEvidence> {
    let scan = EvidenceScan::new(root);
    let rec_of = |id: &str| records.iter().find(|r| r.id == id);
    let manual_problem = |id: &str| -> Option<String> {
        rec_of(id)
            .map(|r| r.path.trim().to_string())
            .filter(|p| !p.is_empty())
            .map(|p| format!("登记的路径不在当前项目内或文件不存在：{}。请重新登记项目内存在的证据文件。", p))
    };
    let fail_restart_passed = checks.iter().any(|c| c.id == "failRestart" && c.status == "pass");
    let restart_auto = scan.pick_restart();
    let restart = if let Some(f) = restart_auto {
        make_evidence(root, "restart", rec_of("restart"), Some(f), "自动识别重开 / 失败验证", manual_problem("restart"))
    } else if fail_restart_passed && rec_of("restart").map(|r| r.path.trim().is_empty()).unwrap_or(true) {
        SpecialEvidence {
            id: "restart".to_string(),
            label: "失败与重开流程验证".to_string(),
            hint: EVIDENCE_DEFS[2].2.to_string(),
            status: "pass".to_string(),
            path: String::new(),
            abs_path: String::new(),
            exists: true,
            detail: "专项检查「失败与重开」已通过，视为完成失败与重开流程验证。".to_string(),
            manual: false,
        }
    } else {
        make_evidence(root, "restart", rec_of("restart"), None, "", manual_problem("restart"))
    };
    vec![
        make_evidence(
            root,
            "playthrough",
            rec_of("playthrough"),
            scan.pick_playthrough(),
            "自动识别通关截图 / 录屏",
            manual_problem("playthrough"),
        ),
        make_evidence(
            root,
            "performance",
            rec_of("performance"),
            scan.pick_performance(),
            "自动识别性能数据",
            manual_problem("performance"),
        ),
        restart,
        make_evidence(
            root,
            "playtest",
            rec_of("playtest"),
            scan.pick_playtest(),
            "自动识别试玩记录 / 复现步骤",
            manual_problem("playtest"),
        ),
    ]
}

fn build_checks(records: &[CheckRecord]) -> Vec<SpecialCheck> {
    CHECK_DEFS
        .iter()
        .map(|(id, label, expected, hint)| {
            let rec = records.iter().find(|r| r.id == *id);
            let status = rec
                .and_then(|r| normalize_check_status(&r.status))
                .unwrap_or("pending")
                .to_string();
            SpecialCheck {
                id: id.to_string(),
                label: label.to_string(),
                expected: expected.to_string(),
                hint: hint.to_string(),
                status,
                note: rec.map(|r| r.note.trim().to_string()).unwrap_or_default(),
            }
        })
        .collect()
}

fn build_prompt_preview(state: &GameSpecialState) -> String {
    let mut out = format!(
        "【小游戏专项检查（.forge/game-special.json，本机）】\n类型：{}\n专项检查：{}/{} 通过（未通过 {} / 待验收 {}）\n",
        state.genre_label, state.pass_count, state.total, state.fail_count, state.pending_count
    );
    for c in &state.checks {
        out.push_str(&format!("- [{}] {}：{}", status_label(&c.status), c.label, c.expected));
        if !c.note.is_empty() {
            out.push_str(&format!("（备注：{}）", c.note));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "产物证据：{}/{} 已提供\n",
        state.evidence_pass, state.evidence_total
    ));
    for e in &state.evidence {
        out.push_str(&format!(
            "- [{}] {}{}\n",
            if e.status == "pass" { "已提供" } else { "缺失" },
            e.label,
            if e.path.is_empty() { String::new() } else { format!("（{}）", e.path) }
        ));
    }
    out.push_str(&genre_prompt_block(&state.genre, ""));
    out.push_str("硬性要求：实现与修改玩法时逐项满足上述专项检查，补齐通关截图 / 录屏、性能数据与失败重开验证；改动后同步更新 `.forge/game-special.json` 状态与验收清单。\n");
    out
}

/// 读取小游戏专项检查完整视图（扫描项目内证据 + 7 项专项检查 + 类型指南）。
pub fn game_special_state(project_dir: &Path) -> Result<GameSpecialState, String> {
    let meta = require_minigame(project_dir)?;
    let file = read_special_file(project_dir)?.unwrap_or_default();
    let design = fs::read_to_string(project_dir.join(crate::generator::GAME_DESIGN_REL)).unwrap_or_default();
    let detect_text = format!("{} {} {}", meta.name, meta.description, design.chars().take(2000).collect::<String>());
    let genre_override = normalize_genre(&file.genre);
    let genre_id = genre_override
        .map(|s| s.to_string())
        .unwrap_or_else(|| detect_genre_weighted(&detect_text).to_string());
    let guide = genre_guide(&genre_id);
    let checks = build_checks(&file.checks);
    let evidence = build_evidence(project_dir, &file.evidence, &checks);
    let total = checks.len();
    let pass_count = checks.iter().filter(|c| c.status == "pass").count();
    let fail_count = checks.iter().filter(|c| c.status == "fail").count();
    let pending_count = total.saturating_sub(pass_count + fail_count);
    let evidence_total = evidence.len();
    let evidence_pass = evidence.iter().filter(|e| e.status == "pass").count();
    let all_done = pass_count == total && evidence_pass == evidence_total;
    let conclusion = if all_done {
        "小游戏专项检查与产物证据已全部完成；可以继续对话迭代玩法并复跑验收清单。".to_string()
    } else if pass_count == total {
        format!(
            "{} 项专项检查已通过；还缺 {} 类产物证据（{}）。",
            total,
            evidence_total - evidence_pass,
            evidence
                .iter()
                .filter(|e| e.status != "pass")
                .map(|e| e.label.as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        )
    } else {
        format!(
            "专项检查已完成 {}/{} 项，未通过 {} 项、待验收 {} 项；请逐项验证，或把未完成项回填对话修复。",
            pass_count, total, fail_count, pending_count
        )
    };
    let mut state = GameSpecialState {
        project: project_dir.to_string_lossy().to_string(),
        genre: guide.id.clone(),
        genre_label: guide.label.clone(),
        genres: known_genres(),
        checks,
        evidence,
        done_count: pass_count,
        total,
        pass_count,
        fail_count,
        pending_count,
        evidence_pass,
        evidence_total,
        all_done,
        conclusion,
        guide,
        prompt_preview: String::new(),
        updated_at: file.updated_at.clone(),
        path: GAME_SPECIAL_REL.to_string(),
        local_only: true,
    };
    state.prompt_preview = build_prompt_preview(&state);
    Ok(state)
}

/// 标记专项检查：通过 / 未通过 / 待验收，可附备注（只写本机 `.forge/game-special.json`）。
pub fn mark_check(
    project_dir: &Path,
    id: &str,
    status: &str,
    note: Option<&str>,
) -> Result<GameSpecialState, String> {
    let _ = require_minigame(project_dir)?;
    let check_id = normalize_check_id(id)
        .ok_or_else(|| format!("找不到小游戏专项检查项「{}」。请刷新页面后重试。", id.trim()))?;
    let next_status = normalize_check_status(status)
        .ok_or_else(|| "检查状态只能是 通过 / 未通过 / 待验收 三种，请重新选择。".to_string())?;
    let note_text = note.unwrap_or("").trim();
    if note_text.chars().count() > MAX_NOTE_CHARS {
        return Err(format!(
            "专项检查备注太长了（{} 字，最多 {} 字）：请精简后再保存。",
            note_text.chars().count(),
            MAX_NOTE_CHARS
        ));
    }
    let mut file = read_special_file(project_dir)?.unwrap_or_default();
    file.version = 1;
    file.template = false;
    file.updated_at = now_iso();
    if let Some(rec) = file.checks.iter_mut().find(|r| r.id == check_id) {
        rec.status = next_status.to_string();
        if note.is_some() {
            rec.note = note_text.to_string();
        }
    } else {
        file.checks.push(CheckRecord {
            id: check_id.to_string(),
            status: next_status.to_string(),
            note: note_text.to_string(),
        });
    }
    write_special_file(project_dir, &file)?;
    game_special_state(project_dir)
}

/// 手动登记（或清空）某类产物证据的项目内路径；路径必须在当前项目目录内且文件存在。
pub fn attach_evidence(
    project_dir: &Path,
    id: &str,
    path: &str,
) -> Result<GameSpecialState, String> {
    let _ = require_minigame(project_dir)?;
    let ev_id = normalize_evidence_id(id)
        .ok_or_else(|| format!("找不到小游戏证据类型「{}」。请刷新页面后重试。", id.trim()))?;
    let raw = path.trim();
    let rel = if raw.is_empty() {
        String::new()
    } else {
        let (rel, _canon) = manual_path_ok(project_dir, raw).ok_or_else(|| {
            format!(
                "无法登记证据路径「{}」：请填写当前项目目录内存在的文件（相对路径，如 .forge/evidence/playthrough.png），不能使用项目外路径或 ..。",
                raw
            )
        })?;
        rel
    };
    let mut file = read_special_file(project_dir)?.unwrap_or_default();
    file.version = 1;
    file.template = false;
    file.updated_at = now_iso();
    if let Some(rec) = file.evidence.iter_mut().find(|r| r.id == ev_id) {
        rec.path = rel;
    } else {
        file.evidence.push(EvidenceRecord {
            id: ev_id.to_string(),
            path: rel,
            note: String::new(),
        });
    }
    write_special_file(project_dir, &file)?;
    game_special_state(project_dir)
}

/// 切换小游戏类型（传空串或 auto 表示恢复按项目描述自动识别）。
pub fn set_genre(project_dir: &Path, genre: &str) -> Result<GameSpecialState, String> {
    let _ = require_minigame(project_dir)?;
    let raw = genre.trim();
    let value = if raw.is_empty() || raw.eq_ignore_ascii_case("auto") {
        String::new()
    } else {
        normalize_genre(raw)
            .ok_or_else(|| {
                format!(
                    "不认识的小游戏类型「{}」：请从 休闲 / 放置 / 塔防 / 跑酷 / 消除 / 射击 / 解谜 / 模拟经营 / 冒险 / 平台跳跃 / 通用 里选择。",
                    raw
                )
            })?
            .to_string()
    };
    let mut file = read_special_file(project_dir)?.unwrap_or_default();
    file.version = 1;
    file.template = false;
    file.genre = value;
    file.updated_at = now_iso();
    write_special_file(project_dir, &file)?;
    game_special_state(project_dir)
}

/// 失败 / 未完成项回填提示词：只包含未通过 / 待验收的专项检查与缺失证据（本机生成，不自动发送）。
pub fn fail_prompt(
    project_dir: &Path,
    ids: Option<&[String]>,
) -> Result<String, String> {
    let state = game_special_state(project_dir)?;
    let want: Vec<&str> = ids
        .map(|list| list.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let match_id = |id: &str| want.is_empty() || want.iter().any(|w| *w == id);
    let failed_checks: Vec<&SpecialCheck> = state
        .checks
        .iter()
        .filter(|c| c.status != "pass" && match_id(&c.id))
        .collect();
    let missing_evidence: Vec<&SpecialEvidence> = state
        .evidence
        .iter()
        .filter(|e| e.status != "pass" && match_id(&e.id))
        .collect();
    if failed_checks.is_empty() && missing_evidence.is_empty() {
        return Err(
            "当前没有未通过或待完成的小游戏专项检查与证据，无需回填对话。".to_string(),
        );
    }
    let name = Path::new(&state.project)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("当前项目");
    let mut lines = vec![
        "【小游戏专项检查 · 未完成项回填】".to_string(),
        format!("项目：{}", name),
        format!("类型：{}", state.genre_label),
        format!(
            "以下 {} 项未通过 / 待验收或缺少证据，请下一轮只聚焦这些点修复并自检：",
            failed_checks.len() + missing_evidence.len()
        ),
    ];
    let mut idx = 0usize;
    for c in &failed_checks {
        idx += 1;
        lines.push(format!(
            "{}. [专项检查 · {}] {}",
            idx,
            status_label(&c.status),
            c.label
        ));
        lines.push(format!("   期望：{}", c.expected));
        if !c.note.is_empty() {
            lines.push(format!("   当前说明：{}", c.note));
        }
        lines.push(format!("   验证建议：{}", c.hint));
    }
    for e in &missing_evidence {
        idx += 1;
        lines.push(format!("{}. [产物证据 · 未提供] {}", idx, e.label));
        lines.push(format!("   要求：{}", e.hint));
        lines.push(format!("   当前情况：{}", e.detail));
    }
    lines.push(String::new());
    lines.push(format!("类型「{}」常见坑（修完逐项对照，不要重复踩坑）：", state.guide.label));
    for p in &state.guide.pitfalls {
        lines.push(format!("- {}", p));
    }
    lines.push(String::new());
    lines.push("要求：逐项修复后说明改动文件、通关验证方式、性能数据、失败重开验证结果与试玩发现的问题 / 复现步骤（写入 .forge/evidence/playtest.md）；把证据放到项目 .forge/evidence/ 或 evidence/ 下并在「专项」页更新状态；不要改动无关区域与用户文件；全程仅在本机处理，不上传任何内容。".to_string());
    Ok(lines.join("\n"))
}

/// 给对话 / 原型 / UI / 代码提示词注入专项检查状态与类型玩法指南（非小游戏返回空串）。
pub fn game_special_prompt_block(project_dir: &Path) -> String {
    let Ok(state) = game_special_state(project_dir) else {
        return String::new();
    };
    let mut out = String::new();
    out.push_str("\n---\n【小游戏专项检查（.forge/game-special.json，本机）】\n");
    out.push_str(&format!(
        "识别类型：{}；专项检查通过 {}/{}；证据 {}/{}\n",
        state.genre_label, state.pass_count, state.total, state.evidence_pass, state.evidence_total
    ));
    for c in &state.checks {
        if c.status != "pass" {
            out.push_str(&format!("- 待完成 [{}] {}：{}\n", c.label, c.status_label_text(), c.expected));
        }
    }
    for e in &state.evidence {
        if e.status != "pass" {
            out.push_str(&format!("- 缺少证据：{}（{}）\n", e.label, e.hint));
        }
    }
    out.push_str(&genre_prompt_block(&state.genre, ""));
    out.push_str("硬性要求：实现 / 修改玩法时逐项满足上述专项检查；通关截图 / 录屏、性能数据、失败与重开验证缺少时要在本机补齐；常见坑逐条规避。\n");
    out
}

impl SpecialCheck {
    fn status_label_text(&self) -> &'static str {
        status_label(&self.status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_root() -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "forge-game-special-test-{}-{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn make_game_dir(root: &Path, name: &str, desc: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = serde_json::json!({
            "name": name,
            "kind": "minigame",
            "frontend": "phaser",
            "orientation": "landscape",
            "description": desc,
        });
        fs::write(
            dir.join(".forge/project.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
        dir
    }

    fn make_pc_dir(root: &Path) -> PathBuf {
        let dir = root.join("pc-app");
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = serde_json::json!({
            "name": "pc-app",
            "kind": "pc",
            "frontend": "react",
            "description": "普通网页",
        });
        fs::write(
            dir.join(".forge/project.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn weighted_genre_detection_prefers_dominant_match_over_incidental_idle() {
        // 方块斗恶龙式设计卡：只提一句「挂机 / 离线收益列二期」，但通篇是消除 / 三消；
        // 逐词首次命中会误判 idle，加权后应识别 match。
        let doc = "方块斗恶龙：三消核心玩法，消除得分，消除方块，三消连锁，消除金币；挂机 / 离线收益列二期。";
        assert_eq!(detect_genre(doc), "idle", "旧口径仍是首次命中（保留兼容）");
        assert_eq!(detect_genre_weighted(doc), "match");
        assert_eq!(detect_genre_weighted("放置挂机修仙，离线收益"), "idle");
        assert_eq!(detect_genre_weighted("横版跑酷躲障碍吃金币"), "runner");
        assert_eq!(detect_genre_weighted("完全没关键词的描述"), "generic");
    }

    #[test]
    fn genre_detection_and_templates_cover_common_types() {
        assert_eq!(detect_genre("做一个休闲点击小游戏"), "casual");
        assert_eq!(detect_genre("放置挂机修仙，离线收益"), "idle");
        assert_eq!(detect_genre("休闲塔防，建防御塔守家"), "tower_defense");
        assert_eq!(detect_genre("横版跑酷躲障碍"), "runner");
        assert_eq!(detect_genre("三消消除游戏"), "match");
        assert_eq!(detect_genre("完全没关键词的描述"), "generic");
        assert_eq!(normalize_genre("塔防"), Some("tower_defense"));
        assert_eq!(normalize_genre("不存在"), None);
        // 全类型都有检查清单、常见坑与提示词模板
        for g in GENRES.iter() {
            assert!(!g.checklist.is_empty(), "{} 缺检查清单", g.id);
            assert!(!g.pitfalls.is_empty(), "{} 缺常见坑", g.id);
            assert!(!g.prompt_template.is_empty(), "{} 缺提示词模板", g.id);
        }
        let md = genre_markdown_block("放置挂机+离线收益", "idle-game");
        assert!(md.contains("放置 / 挂机"), "{}", md);
        assert!(md.contains("离线收益"), "{}", md);
        assert!(md.contains("常见坑") && md.contains("提示词模板"), "{}", md);
        let block = genre_prompt_block("tower_defense", "按项目规范：");
        assert!(block.contains("塔防") && block.contains("波次") && block.contains("常见坑"), "{}", block);
        assert!(known_genres().iter().any(|g| g.id == "casual"));
        let _ = tmp_root();
    }

    #[test]
    fn state_marks_checks_persists_and_prompt_block_injects() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "idle-demo", "放置挂机小游戏，离线收益");
        // 默认：7 项待验收、4 类证据缺失（模板不落盘）
        let st = game_special_state(&dir).unwrap();
        assert_eq!(st.total, 7);
        assert!(st.checks.iter().any(|c| c.id == "renderQuality" && c.label == "渲染与画质"));
        assert!(st.checks.iter().any(|c| c.id == "skillMechanism" && c.label == "技能机制与英雄动作"));
        assert_eq!(st.pass_count, 0);
        assert_eq!(st.genre, "idle");
        assert!(st.checks.iter().any(|c| c.id == "coreLoop" && c.label == "核心循环"));
        assert!(st.checks.iter().any(|c| c.id == "saveRestore" && c.label == "存档与恢复"));
        assert_eq!(st.evidence.len(), 4);
        assert!(st.evidence.iter().any(|e| e.id == "playtest" && e.label == "试玩记录与复现步骤"));
        assert!(st.evidence.iter().all(|e| e.status == "fail"));
        assert!(!st.all_done);
        assert!(!dir.join(GAME_SPECIAL_REL).exists());

        // 新建写入默认文件；不覆盖用户已保存内容
        write_default_special(&dir).unwrap();
        assert!(dir.join(GAME_SPECIAL_REL).is_file());
        let marked = mark_check(&dir, "coreLoop", "通过", Some("主循环已跑通 <b>可玩</b>")).unwrap();
        assert_eq!(marked.pass_count, 1);
        let core = marked.checks.iter().find(|c| c.id == "coreLoop").unwrap();
        assert_eq!(core.status, "pass");
        assert!(core.note.contains("<b>可玩</b>"));
        write_default_special(&dir).unwrap();
        assert_eq!(game_special_state(&dir).unwrap().pass_count, 1, "默认写入不应覆盖用户状态");

        // 非法 id / 状态 / 过长备注 / 非项目路径都给人话错误
        assert!(mark_check(&dir, "nope", "pass", None).unwrap_err().contains("找不到"));
        assert!(mark_check(&dir, "coreLoop", "weird", None).unwrap_err().contains("三种"));
        let long = "长".repeat(MAX_NOTE_CHARS + 1);
        assert!(mark_check(&dir, "coreLoop", "pass", Some(&long)).unwrap_err().contains("太长"));
        assert!(attach_evidence(&dir, "playthrough", "../secret.png").unwrap_err().contains("项目目录内"));
        assert!(attach_evidence(&dir, "playthrough", "/etc/passwd").unwrap_err().contains("项目目录内"));
        assert!(set_genre(&dir, "unknown-kind").unwrap_err().contains("不认识"));
        let switched = set_genre(&dir, "tower_defense").unwrap();
        assert_eq!(switched.genre, "tower_defense");
        assert!(switched.guide.checklist.iter().any(|s| s.contains("波次")));

        // 提示词注入：状态 + 类型检查清单 + 常见坑
        let prompt = game_special_prompt_block(&dir);
        assert!(prompt.contains("小游戏专项检查"), "{}", prompt);
        assert!(prompt.contains("塔防"), "{}", prompt);
        assert!(prompt.contains("关卡与难度曲线") && prompt.contains("失败与重开"), "{}", prompt);
        assert!(prompt.contains("常见坑") && prompt.contains("硬性要求"), "{}", prompt);

        // 非小游戏：拒绝，提示词为空
        let pc = make_pc_dir(&root);
        assert!(game_special_state(&pc).unwrap_err().contains("仅用于小游戏"));
        assert!(!pc.join(GAME_SPECIAL_REL).exists());
        assert!(game_special_prompt_block(&pc).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn evidence_scan_attach_and_fail_prompt_backfill() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "evidence-game", "塔防小游戏");
        fs::create_dir_all(dir.join(".forge/evidence")).unwrap();
        // 无证据：回填提示词包含 7 项检查与 3 类证据
        let prompt = fail_prompt(&dir, None).unwrap();
        assert!(prompt.contains("未完成项回填"), "{}", prompt);
        assert!(prompt.contains("核心循环") && prompt.contains("失败与重开"), "{}", prompt);
        assert!(prompt.contains("通关验证截图或录屏"), "{}", prompt);
        assert!(prompt.contains("性能数据"), "{}", prompt);
        assert!(prompt.contains("不上传"), "{}", prompt);

        // 写本机证据：截图 + perf.json + 重开记录
        fs::write(dir.join(".forge/evidence/playthrough-win.png"), b"fake-png").unwrap();
        fs::write(
            dir.join(".forge/evidence/perf.json"),
            "{\"fps\":60,\"loadTimeMs\":120}",
        )
        .unwrap();
        fs::write(dir.join(".forge/evidence/restart-check.md"), "失败后重开验证通过").unwrap();
        let st = game_special_state(&dir).unwrap();
        assert_eq!(st.evidence_pass, 3, "{:?}", st.evidence);
        let play = st.evidence.iter().find(|e| e.id == "playthrough").unwrap();
        assert_eq!(play.status, "pass");
        assert!(play.path.ends_with("playthrough-win.png"));
        assert!(play.exists && !play.abs_path.is_empty());
        // 证据只读扫描，不改用户文件
        assert!(dir.join(".forge/evidence/perf.json").is_file());

        // 全部专项检查通过，但还缺「试玩记录与复现步骤」证据 → 仍不算完成
        for (id, _, _, _) in CHECK_DEFS {
            mark_check(&dir, id, "pass", None).unwrap();
        }
        let almost = game_special_state(&dir).unwrap();
        assert!(!almost.all_done, "缺试玩记录证据时不应 allDone");
        assert!(almost.conclusion.contains("试玩记录与复现步骤"), "{}", almost.conclusion);
        // 补上试玩记录 → allDone，回填提示词报「没有未完成」
        fs::write(
            dir.join(".forge/evidence/playtest.md"),
            "试玩记录\n问题：无阻塞问题\n复现步骤：1. 开始 2. 操作两轮 3. 失败后重开\n",
        )
        .unwrap();
        let all = game_special_state(&dir).unwrap();
        assert!(all.all_done, "{:?}", all.conclusion);
        assert_eq!(all.evidence_pass, 4, "{:?}", all.evidence);
        assert!(fail_prompt(&dir, None).unwrap_err().contains("没有未通过"));
        // 手动登记证据（清空自动扫描后仍可通过手动路径）
        let st2 = attach_evidence(&dir, "playthrough", ".forge/evidence/playthrough-win.png").unwrap();
        let manual = st2.evidence.iter().find(|e| e.id == "playthrough").unwrap();
        assert!(manual.manual && manual.status == "pass");

        // 只回填指定 id：把 failRestart 标成 fail 后只回填它
        mark_check(&dir, "failRestart", "fail", Some("重开没清分数")).unwrap();
        let one = fail_prompt(&dir, Some(&["failRestart".to_string()])).unwrap();
        assert!(one.contains("失败与重开") && one.contains("重开没清分数"), "{}", one);
        assert!(!one.contains("核心循环"), "未选中的检查不应回填: {}", one);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn playtest_evidence_is_detected_from_evidence_dir() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "playtest-game", "塔防小游戏");
        fs::create_dir_all(dir.join(".forge/evidence")).unwrap();
        let before = game_special_state(&dir).unwrap();
        let p0 = before.evidence.iter().find(|e| e.id == "playtest").unwrap();
        assert_eq!(p0.status, "fail", "未写试玩记录时应为缺失");
        fs::write(
            dir.join(".forge/evidence/playtest.md"),
            "试玩记录\n问题：无阻塞问题\n复现步骤：1. 开始 2. 操作两轮 3. 失败后重开\n",
        )
        .unwrap();
        let after = game_special_state(&dir).unwrap();
        let playtest = after.evidence.iter().find(|e| e.id == "playtest").unwrap();
        assert_eq!(playtest.status, "pass", "{:?}", after.evidence);
        assert!(playtest.path.ends_with("playtest.md"));
        let _ = fs::remove_dir_all(root);
    }
}
