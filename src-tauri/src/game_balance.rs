//! 小游戏数值卡（`.forge/game-balance.json`，全程本机，不联网、不删除用户文件）。
//!
//! 小游戏除了玩法设计卡，还需要一张可校验的「数值卡」：
//!   - 结构化维护玩家 / 敌人 / 关卡 / 得分与经济数值（数值、单位、上下限、备注）；
//!   - 新建小游戏时自动落默认模板（`template: true`），用户保存后标记为已完善；
//!   - 校验空 key、重复 key、空名称、非数字、上下限倒置、越界等，并在保存前拦截；
//!   - 数值卡会注入对话 / 玩法原型 / 原型修改 / 代码提示词，保证代码与数值一致；
//!   - 同时提供小游戏流程进度（玩法设计卡 → 数值卡 → 玩法原型 → 界面/HUD → 验收清单）。

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

pub const GAME_BALANCE_REL: &str = ".forge/game-balance.json";
const MAX_PARAMS: usize = 80;
const MAX_PARAM_TEXT: usize = 200;
const MAX_KEY_CHARS: usize = 120;
const MAX_LABEL_CHARS: usize = 120;
const MAX_NOTES_CHARS: usize = 4000;
const MAX_PROMPT_PARAMS: usize = 60;

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn default_local_only() -> bool {
    true
}

/// 一条数值参数：分组 / key / 显示名 / 数值 / 单位 / 上下限 / 备注。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BalanceParam {
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: f64,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub note: String,
}

/// 一条校验结果：index 指向参数行（全局问题为 None）。
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BalanceIssue {
    pub index: Option<usize>,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    /// error | warn
    pub level: String,
    pub message: String,
    #[serde(default)]
    pub fix: String,
}

/// 数值卡完整视图：参数 + 校验结果 + 状态。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameBalanceState {
    pub project: String,
    pub engine: String,
    pub engine_label: String,
    pub orientation: String,
    pub orientation_label: String,
    pub notes: String,
    pub params: Vec<BalanceParam>,
    pub issues: Vec<BalanceIssue>,
    pub error_count: usize,
    pub warn_count: usize,
    pub from_template: bool,
    pub updated_at: String,
    pub path: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct BalanceFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    template: bool,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    params: Vec<BalanceParam>,
}

// ---------------- 小游戏流程进度 ----------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameFlowStep {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub done: bool,
    pub optional: bool,
    pub tab: String,
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameFlowState {
    pub project: String,
    pub steps: Vec<GameFlowStep>,
    /// 小游戏专项检查（核心循环 / 难度曲线 / 失败重开 / 首局引导 / 存档恢复），在流程条上可见。
    #[serde(default)]
    pub checks: Vec<GameFlowCheck>,
    #[serde(default)]
    pub checks_done: usize,
    #[serde(default)]
    pub checks_total: usize,
    pub done_count: usize,
    pub total: usize,
    pub percent: u32,
    pub next_step: String,
    pub next_label: String,
    pub next_tab: String,
    pub next_action: String,
    pub all_done: bool,
    pub required_done: bool,
    pub conclusion: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameFlowCheck {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub done: bool,
    /// pass | fail | pending
    pub status: String,
}

pub fn normalize_balance_category(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "player" | "玩家" | "角色" => "player",
        "enemy" | "敌人" | "怪物" => "enemy",
        "level" | "关卡" | "难度" => "level",
        "economy" | "score" | "经济" | "得分" | "奖励" => "economy",
        _ => "other",
    }
    .to_string()
}

pub fn balance_category_label(cat: &str) -> &'static str {
    match normalize_balance_category(cat).as_str() {
        "player" => "玩家",
        "enemy" => "敌人",
        "level" => "关卡",
        "economy" => "得分与经济",
        _ => "其他",
    }
}

fn param(category: &str, key: &str, label: &str, value: f64, unit: &str, min: f64, max: f64, note: &str) -> BalanceParam {
    BalanceParam {
        category: category.to_string(),
        key: key.to_string(),
        label: label.to_string(),
        value,
        unit: unit.to_string(),
        min: Some(min),
        max: Some(max),
        note: note.to_string(),
    }
}

/// 默认数值模板参数：玩家 / 敌人 / 关卡 / 得分与经济四类核心数值。
pub fn default_balance_params() -> Vec<BalanceParam> {
    vec![
        param("player", "player.maxHp", "初始生命", 3.0, "点", 1.0, 99.0, "归零即失败；受击按敌人伤害扣血"),
        param("player", "player.moveSpeed", "移动速度", 320.0, "px/s", 60.0, 1200.0, "键盘 / 触屏移动的基准速度"),
        param("player", "player.attack", "攻击伤害", 10.0, "点", 1.0, 999.0, "命中敌人一次造成的伤害"),
        param("player", "player.hurtInvincibleMs", "受击无敌时间", 800.0, "ms", 0.0, 5000.0, "受击后短暂无敌，避免连续掉血"),
        param("enemy", "enemy.hp", "基础敌人生命", 30.0, "点", 1.0, 9999.0, "第一波敌人的生命值"),
        param("enemy", "enemy.moveSpeed", "敌人移动速度", 120.0, "px/s", 10.0, 1200.0, "追击 / 移动速度基准"),
        param("enemy", "enemy.spawnInterval", "刷新间隔", 1.5, "秒", 0.1, 30.0, "波次内敌人生成间隔"),
        param("enemy", "enemy.damage", "敌人伤害", 1.0, "点", 1.0, 99.0, "撞到玩家时造成的伤害"),
        param("level", "level.targetScore", "过关目标分数", 100.0, "分", 10.0, 100000.0, "达到该分数即过关或进入结算"),
        param("level", "level.timeLimit", "单局时限", 60.0, "秒", 10.0, 600.0, "超时未过关按失败结算"),
        param("level", "level.totalWaves", "关卡 / 波次总数", 10.0, "波", 1.0, 200.0, "首版关卡或波次总数；整数"),
        param("level", "level.difficultyStep", "难度成长系数", 1.15, "倍", 1.0, 3.0, "每波 / 每关敌人属性乘以该系数"),
        param("level", "level.hpScale", "敌人生命成长", 1.15, "倍", 1.0, 3.0, "每波 / 每关敌人生命乘以该系数"),
        param("level", "level.speedScale", "敌人速度成长", 1.05, "倍", 1.0, 2.0, "每波 / 每关敌人移动速度乘以该系数"),
        param("level", "level.rewardScale", "关卡奖励成长", 1.1, "倍", 1.0, 3.0, "每关产出 / 奖励随关卡乘以该系数"),
        param("economy", "score.perHit", "每次命中得分", 10.0, "分", 1.0, 1000.0, "命中一次敌人的基础得分"),
        param("economy", "score.comboBonus", "连击额外倍率", 0.1, "倍", 0.0, 5.0, "连击 N 次后得分 ×(1 + N × 该值)"),
        param("economy", "economy.outputBase", "基础产出", 20.0, "金币/波", 0.0, 100000.0, "每波 / 每分钟基础产出（产出）"),
        param("economy", "economy.outputGrowth", "产出成长系数", 1.12, "倍", 1.0, 3.0, "每波 / 每关产出乘以该系数"),
        param("economy", "cost.upgradeBase", "升级基础成本", 30.0, "金币", 0.0, 1000000.0, "第一次升级 / 建造的消耗"),
        param("economy", "cost.upgradeGrowth", "升级成本成长", 1.4, "倍", 1.0, 5.0, "每次升级成本乘以该系数"),
        param("economy", "drop.chance", "道具掉落概率", 0.15, "", 0.0, 1.0, "0~1 之间；1 表示必掉"),
        param("economy", "drop.value", "掉落物价值", 5.0, "金币", 0.0, 10000.0, "掉落道具折算价值 / 直接收益"),
    ]
}

pub fn default_balance_notes() -> String {
    "成长公式：敌人生命 / 伤害每波乘以 level.difficultyStep；得分 = score.perHit × (1 + 连击数 × score.comboBonus)；经济循环：产出 = economy.outputBase × economy.outputGrowth^波次，升级成本 = cost.upgradeBase × cost.upgradeGrowth^等级。\n调整数值时同步更新「玩法」页第 5 节与「数值」页，代码里不要另写一套硬编码。".to_string()
}

fn template_file() -> BalanceFile {
    BalanceFile {
        version: 1,
        template: true,
        updated_at: String::new(),
        notes: default_balance_notes(),
        params: default_balance_params(),
    }
}

/// 新建小游戏时写入默认数值卡模板；已存在时不覆盖用户文件。
pub fn write_default_balance(project_dir: &Path) -> Result<(), String> {
    let path = project_dir.join(GAME_BALANCE_REL);
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建小游戏数值卡目录失败：{}；请检查项目目录权限后重试。", e))?;
    }
    let file = template_file();
    let text = serde_json::to_string_pretty(&file)
        .map_err(|e| format!("生成默认数值卡失败：{}", e))?;
    fs::write(&path, format!("{}\n", text))
        .map_err(|e| format!("写入默认数值卡失败：{}；请检查项目目录权限后重试。", e))
}

fn read_balance_file(project_dir: &Path) -> Result<Option<BalanceFile>, String> {
    let path = project_dir.join(GAME_BALANCE_REL);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("读取数值卡失败：{}；请检查项目目录权限后重试。", e))?;
    if raw.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str::<BalanceFile>(&raw).map(Some).map_err(|e| {
        format!(
            "数值卡文件 .forge/game-balance.json 无法解析：{}。请修复该文件内容，或从项目检查点恢复后重试（Forge 不会自动覆盖或删除你的文件）。",
            e
        )
    })
}

fn normalize_param(mut p: BalanceParam) -> BalanceParam {
    p.category = normalize_balance_category(&p.category);
    p.key = p.key.trim().to_string();
    p.label = p.label.trim().to_string();
    p.unit = p.unit.trim().to_string();
    p.note = p.note.trim().to_string();
    p
}

fn issue(
    index: Option<usize>,
    p: &BalanceParam,
    level: &str,
    message: String,
    fix: &str,
) -> BalanceIssue {
    BalanceIssue {
        index,
        key: p.key.trim().to_string(),
        label: p.label.trim().to_string(),
        level: level.to_string(),
        message,
        fix: fix.to_string(),
    }
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{:.0}", v)
    } else {
        format!("{}", v)
    }
}

/// 校验参数与说明；错误必须修正后才能保存，提醒不阻断保存。
pub fn validate_balance(notes: &str, params: &[BalanceParam]) -> Vec<BalanceIssue> {
    let mut issues: Vec<BalanceIssue> = Vec::new();
    if params.is_empty() {
        issues.push(BalanceIssue {
            index: None,
            key: String::new(),
            label: String::new(),
            level: "error".to_string(),
            message: "数值卡至少需要一个参数".to_string(),
            fix: "先在默认模板上修改，或点击分组里的「添加参数」".to_string(),
        });
    }
    if params.len() > MAX_PARAMS {
        issues.push(BalanceIssue {
            index: None,
            key: String::new(),
            label: String::new(),
            level: "error".to_string(),
            message: format!("参数太多（{} 个，最多 {} 个）", params.len(), MAX_PARAMS),
            fix: "合并或删除部分参数后再保存".to_string(),
        });
    }
    if notes.chars().count() > MAX_NOTES_CHARS {
        issues.push(BalanceIssue {
            index: None,
            key: String::new(),
            label: String::new(),
            level: "error".to_string(),
            message: format!(
                "数值说明太长（{} 字，最多 {} 字）",
                notes.chars().count(),
                MAX_NOTES_CHARS
            ),
            fix: "精简成长公式 / 说明后再保存".to_string(),
        });
    }

    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut seen_labels: HashSet<(String, String)> = HashSet::new();
    for (i, p) in params.iter().enumerate() {
        let key = p.key.trim();
        let label = p.label.trim();
        if key.is_empty() {
            issues.push(issue(
                Some(i),
                p,
                "error",
                "参数 key 不能为空".to_string(),
                "填一个英文 key（如 player.maxHp），方便代码引用",
            ));
        } else {
            if key.chars().count() > MAX_KEY_CHARS {
                issues.push(issue(
                    Some(i),
                    p,
                    "error",
                    format!("参数 key 太长（最多 {} 个字符）", MAX_KEY_CHARS),
                    "缩短为简短的英文 key，如 player.maxHp",
                ));
            }
            if key.chars().any(|c| c.is_whitespace()) {
                issues.push(issue(
                    Some(i),
                    p,
                    "error",
                    "参数 key 不能包含空格".to_string(),
                    "改用英文 / 数字 / 点号，如 player.maxHp",
                ));
            }
            if !seen_keys.insert(key.to_lowercase()) {
                issues.push(issue(
                    Some(i),
                    p,
                    "error",
                    format!("参数 key「{}」重复", key),
                    "同一个 key 只能出现一次；请改名或删除重复行",
                ));
            }
            let style_ok = key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
            if !style_ok {
                issues.push(issue(
                    Some(i),
                    p,
                    "warn",
                    "参数 key 建议只用小写英文 / 数字 / 点号 / 下划线".to_string(),
                    "如 player.maxHp，便于和代码里的常量一一对应",
                ));
            }
        }
        if label.is_empty() {
            issues.push(issue(
                Some(i),
                p,
                "error",
                "参数名称不能为空".to_string(),
                "填一个中文显示名，如「初始生命」",
            ));
        } else if label.chars().count() > MAX_LABEL_CHARS {
            issues.push(issue(
                Some(i),
                p,
                "error",
                format!("参数名称太长（最多 {} 个字符）", MAX_LABEL_CHARS),
                "缩短为简洁的中文名称，如「初始生命」",
            ));
        }
        if p.unit.chars().count() > MAX_PARAM_TEXT || p.note.chars().count() > MAX_PARAM_TEXT {
            issues.push(issue(
                Some(i),
                p,
                "error",
                format!("单位或备注太长（最多 {} 个字符）", MAX_PARAM_TEXT),
                "精简单位 / 备注后再保存",
            ));
        }
        if !p.value.is_finite() {
            issues.push(issue(
                Some(i),
                p,
                "error",
                "数值必须是有效数字".to_string(),
                "填数字（可以是小数），不要留空或写文字",
            ));
        }
        match (p.min, p.max) {
            (Some(min), Some(max)) if !min.is_finite() || !max.is_finite() => {
                issues.push(issue(
                    Some(i),
                    p,
                    "error",
                    "上下限必须是有效数字".to_string(),
                    "下限 / 上限留空表示不限制，或填有效数字",
                ));
            }
            (Some(min), Some(max)) if min > max => {
                issues.push(issue(
                    Some(i),
                    p,
                    "error",
                    format!("下限 {} 大于上限 {}，范围不成立", fmt_num(min), fmt_num(max)),
                    "把下限改小或上限改大",
                ));
            }
            (Some(min), _) if !min.is_finite() => {
                issues.push(issue(
                    Some(i),
                    p,
                    "error",
                    "下限必须是有效数字".to_string(),
                    "下限留空表示不限制，或填有效数字",
                ));
            }
            (_, Some(max)) if !max.is_finite() => {
                issues.push(issue(
                    Some(i),
                    p,
                    "error",
                    "上限必须是有效数字".to_string(),
                    "上限留空表示不限制，或填有效数字",
                ));
            }
            _ => {}
        }
        if p.value.is_finite() {
            if let Some(min) = p.min {
                if min.is_finite() && p.value < min {
                    issues.push(issue(
                        Some(i),
                        p,
                        "error",
                        format!("当前值 {} 小于下限 {}", fmt_num(p.value), fmt_num(min)),
                        "把数值调到下限以上，或调整下限",
                    ));
                }
            }
            if let Some(max) = p.max {
                if max.is_finite() && p.value > max {
                    issues.push(issue(
                        Some(i),
                        p,
                        "error",
                        format!("当前值 {} 大于上限 {}", fmt_num(p.value), fmt_num(max)),
                        "把数值调到上限以下，或调整上限",
                    ));
                }
            }
        }
        if !label.is_empty() {
            let cat = normalize_balance_category(&p.category);
            if !seen_labels.insert((cat.clone(), label.to_string())) {
                issues.push(issue(
                    Some(i),
                    p,
                    "warn",
                    format!("「{}」分组里还有同名参数「{}」", balance_category_label(&cat), label),
                    "建议改名区分用途，避免代码引用时混淆",
                ));
            }
        }
    }

    // 跨参数提醒：经济系统（产出 / 消耗 / 掉落 / 升级成本）与关卡难度曲线。
    let val_of = |key: &str| -> Option<f64> {
        params
            .iter()
            .find(|p| p.key.trim() == key)
            .map(|p| p.value)
            .filter(|v| v.is_finite())
    };
    let cross_warn = |issues: &mut Vec<BalanceIssue>, key: &str, message: String, fix: &str| {
        issues.push(BalanceIssue {
            index: params.iter().position(|p| p.key.trim() == key),
            key: key.to_string(),
            label: params
                .iter()
                .find(|p| p.key.trim() == key)
                .map(|p| p.label.trim().to_string())
                .unwrap_or_default(),
            level: "warn".to_string(),
            message,
            fix: fix.to_string(),
        });
    };
    if let Some(step) = val_of("level.difficultyStep") {
        if step <= 1.0 {
            cross_warn(
                &mut issues,
                "level.difficultyStep",
                format!("难度成长系数 {} 不大于 1，关卡 / 波次不会变难", fmt_num(step)),
                "把难度成长系数调到大于 1（如 1.15），让敌人逐波变强",
            );
        }
    }
    for key in ["level.hpScale", "level.speedScale", "level.rewardScale", "economy.outputGrowth", "cost.upgradeGrowth"] {
        if let Some(v) = val_of(key) {
            if v < 1.0 {
                cross_warn(
                    &mut issues,
                    key,
                    format!("成长系数 {} 小于 1，数值会随关卡倒退", fmt_num(v)),
                    "把成长系数调到 1 以上（如 1.1 ~ 1.5）",
                );
            }
        }
    }
    if let (Some(out_g), Some(cost_g)) = (val_of("economy.outputGrowth"), val_of("cost.upgradeGrowth")) {
        if out_g > cost_g {
            cross_warn(
                &mut issues,
                "cost.upgradeGrowth",
                format!(
                    "产出成长 {} 快于升级成本成长 {}，后期资源会溢出、失去消耗压力",
                    fmt_num(out_g),
                    fmt_num(cost_g)
                ),
                "把升级成本成长调高到不低于产出成长，或调低产出成长",
            );
        }
    }
    if let Some(chance) = val_of("drop.chance") {
        if chance <= 0.0 {
            cross_warn(
                &mut issues,
                "drop.chance",
                "道具掉落概率不大于 0，游戏里不会掉落任何道具".to_string(),
                "调到 0.05 ~ 0.5 之间，或在设计卡里明确本作无掉落",
            );
        }
    }
    if let Some(waves) = val_of("level.totalWaves") {
        if waves >= 1.0 && (waves - waves.round()).abs() > 1e-9 {
            cross_warn(
                &mut issues,
                "level.totalWaves",
                format!("关卡 / 波次总数 {} 不是整数", fmt_num(waves)),
                "填整数（如 10 波），避免最后一波只取整导致少一波",
            );
        }
    }
    issues
}

fn summarize_issues(issues: &[BalanceIssue]) -> String {
    let errors: Vec<&BalanceIssue> = issues.iter().filter(|i| i.level == "error").collect();
    let mut parts: Vec<String> = Vec::new();
    for it in errors.iter().take(3) {
        let who = if !it.key.is_empty() {
            it.key.clone()
        } else if !it.label.is_empty() {
            it.label.clone()
        } else if let Some(idx) = it.index {
            format!("第 {} 行", idx + 1)
        } else {
            "数值卡".to_string()
        };
        parts.push(format!("{}：{}", who, it.message));
    }
    let more = if errors.len() > 3 {
        format!("；另有 {} 项", errors.len() - 3)
    } else {
        String::new()
    };
    format!("{} 项校验未通过：{}{}", errors.len(), parts.join("；"), more)
}

/// 读取数值卡（仅小游戏）；文件不存在时返回默认模板（不落盘）。
pub fn game_balance_state(project_dir: &Path) -> Result<GameBalanceState, String> {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return Err("数值卡仅用于小游戏项目".to_string());
    }
    let loaded = read_balance_file(project_dir)?;
    let (notes, params, from_template, updated_at) = match loaded {
        Some(f) => {
            let normalized: Vec<BalanceParam> =
                f.params.into_iter().map(normalize_param).collect();
            (f.notes, normalized, f.template, f.updated_at)
        }
        None => {
            let t = template_file();
            (t.notes, t.params, true, String::new())
        }
    };
    let issues = validate_balance(&notes, &params);
    let error_count = issues.iter().filter(|i| i.level == "error").count();
    let warn_count = issues.iter().filter(|i| i.level == "warn").count();
    Ok(GameBalanceState {
        project: project_dir.to_string_lossy().to_string(),
        engine: crate::generator::normalize_game_engine(&meta.frontend).to_string(),
        engine_label: crate::generator::game_engine_label(&meta.frontend).to_string(),
        orientation: crate::generator::normalize_orientation(&meta.orientation).to_string(),
        orientation_label: crate::generator::orientation_label(&meta.orientation).to_string(),
        notes,
        params,
        issues,
        error_count,
        warn_count,
        from_template,
        updated_at,
        path: GAME_BALANCE_REL.to_string(),
        local_only: true,
    })
}

fn write_balance_file(project_dir: &Path, file: &BalanceFile) -> Result<(), String> {
    crate::generator::ensure_forge_ignored(project_dir);
    let path = project_dir.join(GAME_BALANCE_REL);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!("创建 .forge 目录失败：{}；请检查项目目录权限后重试。", e)
        })?;
    }
    let text = serde_json::to_string_pretty(file)
        .map_err(|e| format!("整理数值卡失败：{}；请重试。", e))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp, format!("{}\n", text))
        .map_err(|e| format!("写入数值卡失败：{}；请检查项目目录权限后重试。", e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("保存数值卡失败：{}；请重试。", e)
    })
}

/// 保存数值卡（仅小游戏；有校验错误时拒绝保存并返回人话错误）。
pub fn save_game_balance(
    project_dir: &Path,
    notes: &str,
    params: Vec<BalanceParam>,
) -> Result<GameBalanceState, String> {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return Err("数值卡仅用于小游戏项目".to_string());
    }
    if params.is_empty() {
        return Err(
            "数值卡至少需要一个参数：请先在默认模板上修改，或点击分组里的「添加参数」。"
                .to_string(),
        );
    }
    if params.len() > MAX_PARAMS {
        return Err(format!(
            "数值卡参数太多（{} 个，最多 {} 个）：请合并或删除部分参数后再保存。",
            params.len(),
            MAX_PARAMS
        ));
    }
    let trimmed_notes = notes.trim();
    if trimmed_notes.chars().count() > MAX_NOTES_CHARS {
        return Err(format!(
            "数值说明太长了（最多 {} 字）：请精简后再保存。",
            MAX_NOTES_CHARS
        ));
    }
    let normalized: Vec<BalanceParam> = params.into_iter().map(normalize_param).collect();
    let issues = validate_balance(trimmed_notes, &normalized);
    let errors = issues.iter().filter(|i| i.level == "error").count();
    if errors > 0 {
        return Err(format!(
            "数值卡保存失败（{}）。请修正后重试，不会改动磁盘上的数值卡。",
            summarize_issues(&issues)
        ));
    }
    let file = BalanceFile {
        version: 1,
        template: false,
        updated_at: now_iso(),
        notes: trimmed_notes.to_string(),
        params: normalized,
    };
    write_balance_file(project_dir, &file)?;
    game_balance_state(project_dir)
}

/// 给对话 / 原型 / 代码提示词注入数值卡（非小游戏返回空串）。
pub fn game_balance_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let file = match read_balance_file(project_dir) {
        Ok(Some(f)) => BalanceFile {
            version: f.version,
            template: f.template,
            updated_at: f.updated_at,
            notes: f.notes,
            params: f.params.into_iter().map(normalize_param).collect(),
        },
        Ok(None) => template_file(),
        Err(_) => return String::new(),
    };
    let hint = if file.template {
        "（当前还是默认模板：对话里如果用户明确了数值，请同步把数值卡补全写回 `.forge/game-balance.json`）"
    } else {
        ""
    };
    let mut out = format!(
        "\n\n---\n【小游戏数值卡（.forge/game-balance.json，玩法 / 原型 / 代码里的数值必须与它一致）】{}\n",
        hint
    );
    if !file.notes.trim().is_empty() {
        out.push_str("成长公式 / 说明：\n");
        out.push_str(&clip_chars(file.notes.trim(), 1200));
        out.push('\n');
    }
    out.push_str(&format!("当前数值（共 {} 项）：\n", file.params.len()));
    let mut shown = 0usize;
    for p in file.params.iter().take(MAX_PROMPT_PARAMS) {
        if out.chars().count() > 3600 {
            break;
        }
        let mut line = format!(
            "- [{}] {} ({}) = {}",
            balance_category_label(&p.category),
            if p.label.is_empty() { "未命名" } else { p.label.as_str() },
            if p.key.is_empty() { "?" } else { p.key.as_str() },
            fmt_num(p.value)
        );
        if !p.unit.is_empty() {
            line.push(' ');
            line.push_str(&p.unit);
        }
        if p.min.is_some() || p.max.is_some() {
            let lo = p.min.map(fmt_num).unwrap_or_else(|| "不限".to_string());
            let hi = p.max.map(fmt_num).unwrap_or_else(|| "不限".to_string());
            line.push_str(&format!("（范围 {} ~ {}）", lo, hi));
        }
        if !p.note.is_empty() {
            line.push_str(&format!("：{}", clip_chars(&p.note, 80)));
        }
        out.push_str(&line);
        out.push('\n');
        shown += 1;
    }
    if shown < file.params.len() {
        out.push_str("- …（其余参数见 `.forge/game-balance.json`）\n");
    }
    out.push_str(
        "硬性要求：实现与修改玩法时，初始值 / 速度 / 伤害 / 得分 / 掉落 / 刷新间隔 / 难度成长等数值必须按这张数值卡执行（或从配置读取），不要另写一套硬编码；经济系统（产出 economy.* / 消耗 cost.* / 掉落 drop.*）与关卡难度曲线（level.totalWaves / level.*Scale / level.difficultyStep）必须按数值卡逐波或逐关计算；用户要求改数值时同步更新 `.forge/game-balance.json` 与玩法设计卡第 5 节，并在验收清单里核对数值是否一致。\n",
    );
    out
}

fn clip_chars(value: &str, max: usize) -> String {
    let v = value.trim();
    if v.chars().count() <= max {
        return v.to_string();
    }
    let mut out: String = v.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn has_nonempty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

fn has_ui_designs(project_dir: &Path) -> bool {
    let dir = project_dir.join(".forge/ui/designs");
    let Ok(entries) = fs::read_dir(&dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let p = e.path();
        if !p.is_file()
            || !p
                .extension()
                .and_then(|x| x.to_str())
                .map(|x| x.eq_ignore_ascii_case("html"))
                .unwrap_or(false)
        {
            return false;
        }
        let Ok(html) = fs::read_to_string(&p) else {
            return false;
        };
        crate::game_asset_library::validate_ui_html(&html).is_empty()
    })
}

/// 小游戏 6 步流程：玩法设计卡 → 数值卡 → 玩法原型 → 美术资产（风格 → 资产 → 确认）→ 界面/HUD（可选）→ 验收清单。
pub fn game_flow_state(project_dir: &Path) -> Result<GameFlowState, String> {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return Err("小游戏流程仅用于小游戏项目".to_string());
    }

    // 1) 玩法设计卡：文件存在且不是原样默认模板
    let design_path = project_dir.join(crate::generator::GAME_DESIGN_REL);
    let design_content = fs::read_to_string(&design_path).unwrap_or_default();
    let pages = crate::generator::design_page_names(project_dir);
    let design_template = crate::generator::game_design_template(
        &meta.name,
        &meta.description,
        &meta.frontend,
        &meta.orientation,
        &pages,
        &meta.platforms,
        &meta.platform_strategy,
    );
    let design_done = has_nonempty_file(&design_path)
        && design_content.trim() != design_template.trim();

    // 2) 数值卡：已保存（非模板）且没有校验错误
    let balance_done = match read_balance_file(project_dir) {
        Ok(Some(f)) => {
            let params: Vec<BalanceParam> = f.params.iter().cloned().map(normalize_param).collect();
            let errors = validate_balance(&f.notes, &params)
                .iter()
                .filter(|i| i.level == "error")
                .count();
            !f.template && errors == 0
        }
        _ => false,
    };

    // 3) 玩法原型：prototype/index.html 有内容
    let proto_done = has_nonempty_file(&crate::prototype::preview_path(project_dir));

    // 4) 界面 / HUD 设计稿（可选）
    let ui_done = has_ui_designs(project_dir);

    // 5) 验收清单：至少一条且全部通过；同时需要 7 项小游戏专项检查全部通过
    let checklist_base_done = crate::checklist::load_checklist(project_dir, &meta.name)
        .map(|c| c.total > 0 && c.remaining == 0 && c.failed == 0)
        .unwrap_or(false);
    let special_checks: Vec<crate::game_special::SpecialCheck> =
        crate::game_special::game_special_state(project_dir)
            .map(|s| s.checks)
            .unwrap_or_default();
    let special_ok = !special_checks.is_empty()
        && special_checks.iter().all(|c| c.status == "pass");
    let checklist_done = checklist_base_done && special_ok;
    let flow_checks: Vec<GameFlowCheck> = special_checks
        .iter()
        .map(|c| GameFlowCheck {
            id: c.id.clone(),
            label: c.label.clone(),
            hint: c.hint.clone(),
            done: c.status == "pass",
            status: c.status.clone(),
        })
        .collect();
    let checks_total = flow_checks.len();
    let checks_done = flow_checks.iter().filter(|c| c.done).count();
    let checklist_hint = if checklist_done {
        format!("验收清单全部通过，{} 项小游戏专项检查已通过", checks_total)
    } else if checklist_base_done && !special_ok {
        format!(
            "验收清单已通过；还差 {} 项小游戏专项检查（核心循环 / 难度曲线 / 失败重开 / 首局引导 / 存档恢复 / 渲染与画质 / 技能机制）",
            checks_total.saturating_sub(checks_done)
        )
    } else {
        format!("对话后生成验收清单并逐项确认通过，并在「专项」页完成 {} 项小游戏专项检查", checks_total)
    };

    let asset_summary =
        crate::game_asset_library::asset_flow_summary(project_dir).unwrap_or_default();
    let asset_hint = asset_summary.hint.clone();

    let mut steps = vec![
        GameFlowStep {
            id: "design".into(),
            label: "玩法设计卡".into(),
            hint: if design_done {
                "核心循环 / 操作 / 胜负 / 验收已明确".into()
            } else {
                "写清核心循环、操作方式、胜负条件与验收清单".into()
            },
            done: design_done,
            optional: false,
            tab: "design".into(),
            action: "去写玩法设计卡".into(),
        },
        GameFlowStep {
            id: "balance".into(),
            label: "数值卡".into(),
            hint: if balance_done {
                "数值已保存并通过校验".into()
            } else {
                "确认玩家 / 敌人 / 关卡 / 得分与经济数值并通过校验".into()
            },
            done: balance_done,
            optional: false,
            tab: "balance".into(),
            action: "去填数值卡".into(),
        },
        GameFlowStep {
            id: "proto".into(),
            label: "玩法原型".into(),
            hint: if proto_done {
                "玩法原型已生成，可在浏览器试玩".into()
            } else {
                "用一句话生成可点击的玩法原型（开始 → 玩法 → 结算 → 重开）".into()
            },
            done: proto_done,
            optional: false,
            tab: "proto".into(),
            action: "去玩法原型".into(),
        },
        GameFlowStep {
            id: "assets".into(),
            label: "美术资产".into(),
            hint: asset_hint,
            done: asset_summary.ready,
            optional: false,
            tab: "assets".into(),
            action: "去美术资产".into(),
        },
        GameFlowStep {
            id: "ui".into(),
            label: "界面 / HUD".into(),
            hint: if ui_done {
                "已有界面 / HUD 设计稿".into()
            } else if !asset_summary.ready {
                "可选：先完成「风格 → 资产 → 确认」，再把玩法原型整理成界面 / HUD 设计稿".into()
            } else {
                "可选：把玩法原型整理成界面 / HUD 设计稿再复刻进代码".into()
            },
            done: ui_done,
            optional: true,
            tab: "ui".into(),
            action: "去界面 / HUD".into(),
        },
        GameFlowStep {
            id: "checklist".into(),
            label: "验收清单".into(),
            hint: checklist_hint,
            done: checklist_done,
            optional: false,
            tab: "checklist".into(),
            action: "去验收清单".into(),
        },
    ];

    let done_count = steps.iter().filter(|s| s.done).count();
    let total = steps.len();
    let required_done = steps.iter().filter(|s| !s.optional).all(|s| s.done);
    let all_done = steps.iter().all(|s| s.done);
    let next = steps
        .iter()
        .find(|s| !s.done && !s.optional)
        .or_else(|| steps.iter().find(|s| !s.done));
    let percent = if total == 0 {
        0
    } else {
        ((done_count as f64 / total as f64) * 100.0).round() as u32
    };
    let conclusion = if all_done {
        "小游戏流程已全部完成；可以继续对话迭代玩法并复跑验收清单。".to_string()
    } else if required_done {
        "核心流程已完成；可选补充：界面 / HUD 设计稿。".to_string()
    } else if let Some(n) = next {
        format!(
            "已完成 {}/{} 步，下一步：{}。点任意步骤可跳转。",
            done_count, total, n.label
        )
    } else {
        format!("已完成 {}/{} 步。", done_count, total)
    };
    let next_step = next.map(|s| s.id.clone()).unwrap_or_default();
    let next_label = next.map(|s| s.label.clone()).unwrap_or_default();
    let next_tab = next.map(|s| s.tab.clone()).unwrap_or_default();
    let next_action = next.map(|s| s.action.clone()).unwrap_or_default();
    // 避免未使用变量警告
    steps.shrink_to_fit();
    Ok(GameFlowState {
        project: project_dir.to_string_lossy().to_string(),
        steps,
        checks: flow_checks,
        checks_done,
        checks_total,
        done_count,
        total,
        percent,
        next_step,
        next_label,
        next_tab,
        next_action,
        all_done,
        required_done,
        conclusion,
        local_only: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_root() -> std::path::PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "forge-game-balance-test-{}-{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn make_game_dir(root: &Path, name: &str) -> std::path::PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = serde_json::json!({
            "name": name,
            "kind": "minigame",
            "frontend": "phaser",
            "orientation": "landscape",
            "description": "小游戏数值卡测试",
        });
        fs::write(
            dir.join(".forge/project.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
        dir
    }

    fn make_pc_dir(root: &Path) -> std::path::PathBuf {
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
    fn template_state_save_roundtrip_and_prompt_injection() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "demo-game");
        // 没有文件时返回默认模板（不落盘）
        let st = game_balance_state(&dir).unwrap();
        assert!(st.from_template, "缺少文件时应标记默认模板");
        assert!(st.error_count == 0, "{:?}", st.issues);
        assert!(st.params.iter().any(|p| p.key == "player.maxHp"));
        assert!(st.params.iter().any(|p| p.key == "enemy.spawnInterval"));
        assert!(!dir.join(GAME_BALANCE_REL).exists());
        let prompt = game_balance_prompt_block(&dir);
        assert!(prompt.contains("小游戏数值卡") && prompt.contains("player.maxHp"), "{}", prompt);
        assert!(prompt.contains("默认模板"), "{}", prompt);

        // 新建时写默认模板 → template=true；保存后 template=false
        write_default_balance(&dir).unwrap();
        assert!(game_balance_state(&dir).unwrap().from_template);
        let mut params = default_balance_params();
        params[0].value = 5.0;
        params[1].note = "带空格备注 <b>测试</b>".into();
        let saved = save_game_balance(&dir, "成长公式：每波 HP × 1.2", params).unwrap();
        assert!(!saved.from_template);
        assert_eq!(saved.error_count, 0);
        assert_eq!(saved.params[0].value, 5.0);
        assert_eq!(saved.notes, "成长公式：每波 HP × 1.2");
        assert!(dir.join(GAME_BALANCE_REL).exists());
        // 再次 write_default_balance 不覆盖用户已保存的数值
        write_default_balance(&dir).unwrap();
        let reloaded = game_balance_state(&dir).unwrap();
        assert_eq!(reloaded.params[0].value, 5.0);
        assert!(!reloaded.from_template);
        let prompt2 = game_balance_prompt_block(&dir);
        assert!(prompt2.contains("成长公式：每波 HP × 1.2"), "{}", prompt2);
        assert!(prompt2.contains("硬性要求") && prompt2.contains("player.maxHp"), "{}", prompt2);
        assert!(!prompt2.contains("默认模板"), "已保存后不应再提示模板");

        // 非小游戏：读取 / 保存都拒绝，提示词为空
        let pc = make_pc_dir(&root);
        assert!(game_balance_state(&pc).unwrap_err().contains("仅用于小游戏"));
        assert!(save_game_balance(&pc, "x", default_balance_params()).unwrap_err().contains("仅用于小游戏"));
        assert!(game_balance_prompt_block(&pc).is_empty());
        assert!(!pc.join(GAME_BALANCE_REL).exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn validation_blocks_invalid_params_with_human_errors() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "bad-game");
        let mut params = vec![
            BalanceParam {
                category: "player".into(),
                key: "".into(),
                label: "".into(),
                value: 3.0,
                unit: "点".into(),
                min: Some(1.0),
                max: Some(9.0),
                note: String::new(),
            },
            BalanceParam {
                category: "player".into(),
                key: "player.hp".into(),
                label: "生命".into(),
                value: 20.0,
                unit: "点".into(),
                min: Some(1.0),
                max: Some(9.0),
                note: String::new(),
            },
            BalanceParam {
                category: "enemy".into(),
                key: "PLAYER.HP".into(),
                label: "生命".into(),
                value: f64::NAN,
                unit: String::new(),
                min: Some(10.0),
                max: Some(1.0),
                note: String::new(),
            },
            BalanceParam {
                category: "level".into(),
                key: "level.step".into(),
                label: "成长".into(),
                value: 1.2,
                unit: "倍".into(),
                min: None,
                max: None,
                note: String::new(),
            },
        ];
        let issues = validate_balance("", &params);
        let msgs: Vec<String> = issues.iter().map(|i| format!("{}:{}", i.level, i.message)).collect();
        assert!(msgs.iter().any(|m| m.starts_with("error:参数 key 不能为空")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.starts_with("error:参数名称不能为空")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.starts_with("error:当前值 20 大于上限 9")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.starts_with("error:数值必须是有效数字")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.starts_with("error:下限 10 大于上限 1")), "{:?}", msgs);
        // 重复 key 大小写不敏感；同名参数同一分组给出提醒
        assert!(msgs.iter().any(|m| m.contains("重复")), "{:?}", msgs);
        assert!(msgs.iter().any(|m| m.starts_with("warn:")), "{:?}", msgs);

        let err = save_game_balance(&dir, "", params).unwrap_err();
        assert!(err.contains("数值卡保存失败"), "{}", err);
        assert!(err.contains("请修正"), "{}", err);
        assert!(!dir.join(GAME_BALANCE_REL).exists(), "校验失败不应落盘");

        // 空参数 / 说明过长也有明确错误
        assert!(save_game_balance(&dir, "", vec![]).unwrap_err().contains("至少需要一个参数"));
        let long_notes = "长".repeat(MAX_NOTES_CHARS + 1);
        assert!(save_game_balance(&dir, &long_notes, default_balance_params()).unwrap_err().contains("数值说明太长"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn flow_tracks_six_steps_and_next_action() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "flow-game");
        // 写入默认设计卡 → 设计卡未完善（仍是模板）
        let template = crate::generator::game_design_template(
            "flow-game",
            "小游戏数值卡测试",
            "phaser",
            "landscape",
            &[],
            &[],
            "",
        );
        fs::write(dir.join(crate::generator::GAME_DESIGN_REL), template).unwrap();
        write_default_balance(&dir).unwrap();

        let flow = game_flow_state(&dir).unwrap();
        assert_eq!(flow.total, 6);
        assert_eq!(flow.done_count, 0);
        assert_eq!(flow.next_step, "design");
        assert_eq!(flow.next_tab, "design");
        assert!(!flow.required_done && !flow.all_done);
        assert!(flow.conclusion.contains("下一步：玩法设计卡"), "{}", flow.conclusion);
        let ui_step = flow.steps.iter().find(|s| s.id == "ui").unwrap();
        assert!(ui_step.optional);
        let assets_step = flow.steps.iter().find(|s| s.id == "assets").unwrap();
        assert!(!assets_step.optional);
        assert_eq!(assets_step.tab, "assets");

        // 完善设计卡 + 保存数值卡
        fs::write(
            dir.join(crate::generator::GAME_DESIGN_REL),
            "# 玩法设计卡\n\n## 1. 核心循环\n- 自定义玩法\n",
        )
        .unwrap();
        save_game_balance(&dir, "成长公式", default_balance_params()).unwrap();
        let flow = game_flow_state(&dir).unwrap();
        assert_eq!(flow.done_count, 2);
        assert_eq!(flow.next_step, "proto");
        assert!(flow.steps.iter().find(|s| s.id == "design").unwrap().done);
        assert!(flow.steps.iter().find(|s| s.id == "balance").unwrap().done);

        // 原型存在 → 下一步进入美术资产（未生成 / 未确认资产不允许跳 UI）
        fs::create_dir_all(dir.join("prototype")).unwrap();
        fs::write(dir.join("prototype/index.html"), "<html><body>game</body></html>").unwrap();
        let flow = game_flow_state(&dir).unwrap();
        assert_eq!(flow.done_count, 3);
        assert_eq!(flow.next_step, "assets");
        assert_eq!(flow.next_tab, "assets");
        assert!(!flow.required_done);
        let assets_step = flow.steps.iter().find(|s| s.id == "assets").unwrap();
        assert!(!assets_step.done);
        assert!(assets_step.hint.contains("风格"), "{}", assets_step.hint);

        // 验收清单仍有待验收 → 不通过；全部通过后也还要等资产确认
        crate::checklist::save_checklist(
            &dir,
            "flow-game",
            vec![crate::checklist::ChecklistItem {
                id: "cl-1".into(),
                title: "核心循环可玩".into(),
                category: "interaction".into(),
                status: "pending".into(),
                ..Default::default()
            }],
            None,
            None,
        )
        .unwrap();
        let flow = game_flow_state(&dir).unwrap();
        assert!(!flow.required_done);
        assert_eq!(flow.next_step, "assets");
        crate::checklist::mark_item(&dir, "flow-game", "cl-1", Some(true), Some("pass".into())).unwrap();
        // 验收清单通过但 7 项小游戏专项检查未完成 → 验收步骤仍未完成
        let flow = game_flow_state(&dir).unwrap();
        assert!(!flow.required_done);
        assert_eq!(flow.checks_total, 7);
        assert_eq!(flow.checks_done, 0);
        let checklist_step = flow.steps.iter().find(|s| s.id == "checklist").unwrap();
        assert!(!checklist_step.done);
        assert!(checklist_step.hint.contains("小游戏专项检查"), "{}", checklist_step.hint);
        for (id, _, _, _) in crate::game_special::CHECK_DEFS {
            crate::game_special::mark_check(&dir, id, "pass", None).unwrap();
        }
        let flow = game_flow_state(&dir).unwrap();
        assert_eq!(flow.checks_done, 7);
        assert!(flow.steps.iter().find(|s| s.id == "checklist").unwrap().done);
        // 资产还没生成 / 确认 → 仍不算必选完成
        assert!(!flow.required_done);
        assert_eq!(flow.next_step, "assets");

        // 选风格 → 生成资产 → 确认资产后，资产步骤完成，下一步指向可选 UI
        crate::game_asset_library::set_style(&dir, "editorial", None).unwrap();
        crate::game_asset_library::generate_assets(&dir, None, None, None).unwrap();
        let flow = game_flow_state(&dir).unwrap();
        assert!(!flow.required_done, "已生成但未确认时资产步骤不应完成");
        crate::game_asset_library::confirm_assets(&dir, None, true).unwrap();
        let flow = game_flow_state(&dir).unwrap();
        assert!(flow.required_done);
        assert!(!flow.all_done);
        assert_eq!(flow.next_step, "ui", "核心完成后下一步指向可选 UI");
        assert!(flow.conclusion.contains("核心流程已完成"), "{}", flow.conclusion);

        // UI 设计稿需通过非空白 / 非占位校验：空白片段不算完成
        fs::create_dir_all(dir.join(".forge/ui/designs")).unwrap();
        fs::write(dir.join(".forge/ui/designs/home.html"), "<html></html>").unwrap();
        let flow = game_flow_state(&dir).unwrap();
        assert!(!flow.all_done, "空白 UI 设计稿不能算完成");
        let good_ui = format!(
            "<!doctype html><html><head><style>:root{{--a:#111;--b:#222;--c:#333}}</style></head><body><h1>开始游戏</h1><p>点击开始按钮进入关卡，收集道具并结算。</p><img src=\"../../game-asset-previews/gen-ui-hud.png\" alt=\"HUD\"><img src=\"../../game-asset-previews/gen-ui-screens.png\" alt=\"开始界面\">{}</body></html>",
            "真实玩法内容 ".repeat(60)
        );
        fs::write(dir.join(".forge/ui/designs/home.html"), good_ui).unwrap();
        let flow = game_flow_state(&dir).unwrap();
        assert!(flow.all_done);
        assert_eq!(flow.done_count, 6);
        assert_eq!(flow.percent, 100);
        assert!(flow.next_step.is_empty());

        // 非小游戏拒绝
        let pc = make_pc_dir(&root);
        assert!(game_flow_state(&pc).unwrap_err().contains("仅用于小游戏"));
        let _ = fs::remove_dir_all(root);
    }
}
