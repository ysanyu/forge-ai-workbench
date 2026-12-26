//! 小游戏资产规划（归类）：资产生成前先根据玩法设计卡 / 上传文档，把「需要生成哪些资产」
//! 归成具体清单（角色 / 场景 / 道具 / 界面 / 动画 / 音效 + 外观描述 + 动画形态 / 动作 + 参考角色 +
//! 画面美术风格），落盘 `.forge/game-asset-plan.json`，再按清单生成，而不是套固定模板。
//!
//! Claude 不可用 / 返回不可解析时由调用方回退到按类型的默认模板（`template_asset_plan`），
//! 并在 `source` 标注 `template`，避免把模板冒充成 AI 归类结果。

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// 资产规划落盘位置（相对项目根，随 `.forge/` 被忽略）。
pub const ASSET_PLAN_REL: &str = ".forge/game-asset-plan.json";
/// 单次规划最多生成的资产条目（控制一条龙耗时；英雄 / Boss / 方块 / 配套动作尽量列全）。
pub const MAX_PLAN_ITEMS: usize = 44;
pub const MAX_CHARACTERS: usize = 12;
pub const MAX_SCENES: usize = 3;
pub const MAX_PROPS: usize = 10;
pub const MAX_UI: usize = 4;
pub const MAX_ANIMATIONS: usize = 18;
pub const MAX_AUDIO: usize = 2;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssetPlanItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub name: String,
    /// 外观 + 用途描述（直接进生图提示词；应写清发型 / 服装 / 配色 / 武器 / 体型 / 画风）。
    #[serde(default)]
    pub usage: String,
    /// 动画形态：spritesheet / skeleton / effect；非动画为空。
    #[serde(default)]
    pub anim_type: String,
    /// 动画覆盖的动作名（idle / attack / skill / hurt / death / clear 等）。
    #[serde(default)]
    pub actions: String,
    /// 动画参考的角色资产 id（归一后保存 id，生图时用 `[ref:<id>]` 精确绑定角色立绘）。
    #[serde(default)]
    pub ref_character: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetPlan {
    /// claude | template
    #[serde(default)]
    pub source: String,
    /// 识别出的小游戏类型 id（match / idle / runner ...）
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub summary: String,
    /// 从设计卡 / 文档提炼的「游戏画面」美术风格（UI / HUD 仍遵守设计预设令牌）。
    #[serde(default)]
    pub art_direction: String,
    #[serde(default)]
    pub items: Vec<AssetPlanItem>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub note: String,
}

pub fn plan_path(project_dir: &Path) -> PathBuf {
    project_dir.join(ASSET_PLAN_REL)
}

/// 读取已保存的资产规划；文件缺失 / 解析失败 / 没有条目时返回 None。
pub fn read_plan(project_dir: &Path) -> Option<AssetPlan> {
    let raw = fs::read_to_string(plan_path(project_dir)).ok()?;
    if raw.trim().is_empty() {
        return None;
    }
    let mut plan: AssetPlan = serde_json::from_str(&raw).ok()?;
    if plan.items.is_empty() {
        return None;
    }
    Some(plan)
}

pub fn write_plan(project_dir: &Path, plan: &AssetPlan) -> Result<(), String> {
    crate::generator::ensure_forge_ignored(project_dir);
    let path = plan_path(project_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 .forge 目录失败：{}", e))?;
    }
    let text = serde_json::to_string_pretty(plan).map_err(|e| format!("整理资产规划失败：{}", e))?;
    fs::write(&path, format!("{}\n", text))
        .map_err(|e| format!("保存资产规划失败（{}）：{}；请检查项目目录权限后重试。", path.display(), e))
}

fn clip(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

fn max_for_category(category: &str) -> usize {
    match category {
        "character" => MAX_CHARACTERS,
        "scene" => MAX_SCENES,
        "prop" => MAX_PROPS,
        "ui" => MAX_UI,
        "animation" => MAX_ANIMATIONS,
        "audio" => MAX_AUDIO,
        _ => 0,
    }
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn fnv1a(s: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for b in s.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}

fn unique_id(category: &str, name: &str, used: &HashSet<String>) -> String {
    let short = match category {
        "character" => "char",
        "animation" => "anim",
        other => other,
    };
    let h = fnv1a(&format!("{}|{}", category, name));
    let mut id = format!("plan-{}-{:08x}", short, h);
    let mut n = 2usize;
    while used.contains(&id) {
        id = format!("plan-{}-{:08x}-{}", short, h, n);
        n += 1;
    }
    id
}

/// 动作名归一：中英文 / 常见别名 → PosePlan 动作 key（未知返回 None）。
fn normalize_action(raw: &str) -> Option<String> {
    let t = raw.trim().to_ascii_lowercase();
    if t.is_empty() {
        return None;
    }
    let hit = match t.as_str() {
        "idle" | "stand" | "standing" | "待机" | "站立" | "站立待机" | "待机站立" => "idle",
        "walk" | "walking" | "行走" | "走路" | "移动" => "walk",
        "run" | "running" | "奔跑" | "跑步" => "run",
        "jump" | "跳跃" | "起跳" => "jump",
        "attack" | "slash" | "攻击" | "普攻" | "劈砍" | "挥砍" | "攻击动作" => "attack",
        "skill" | "ult" | "技能" | "大招" | "技能动作" => "skill",
        "hurt" | "受击" | "受伤" => "hurt",
        "death" | "die" | "死亡" | "倒下" => "death",
        "clear" | "消除" | "爆闪" | "消除爆闪" => "clear",
        "spawn" | "掉落" | "出现" | "掉落出现" => "spawn",
        "fire" | "开火" | "炮塔开火" => "fire",
        "upgrade" | "升级" | "建造" => "upgrade",
        "interact" | "交互" => "interact",
        "work" | "工作" | "生产" => "work",
        "shoot" | "射击" | "开火射击" => "shoot",
        "reload" | "换弹" => "reload",
        "slide" | "滑铲" | "下蹲" => "slide",
        "dodge" | "闪避" => "dodge",
        "victory" | "胜利" => "victory",
        "hit" | "命中" => "hit",
        "effect" | "特效" => "effect",
        _ => return None,
    };
    Some(hit.to_string())
}

fn split_actions(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split(|c: char| c == ',' || c == '，' || c == '/' || c == '、' || c == ';' || c == '；' || c == ' ' || c == '|') {
        if let Some(a) = normalize_action(part) {
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

fn action_label(action: &str) -> &'static str {
    match action {
        "idle" => "待机（站立）",
        "walk" => "行走",
        "run" => "奔跑",
        "jump" => "跳跃",
        "attack" => "攻击",
        "skill" => "技能",
        "hurt" => "受击",
        "death" => "死亡",
        "clear" => "消除爆闪",
        "spawn" => "掉落出现",
        "fire" => "开火",
        "upgrade" => "升级",
        "interact" => "交互",
        "work" => "工作",
        "shoot" => "射击",
        "reload" => "换弹",
        "slide" => "滑铲",
        "dodge" => "闪避",
        "victory" => "胜利",
        "hit" => "命中",
        "effect" => "特效",
        _ => "动作",
    }
}

fn infer_actions(name: &str, usage: &str) -> String {
    let hay = format!("{} {}", name, usage).to_lowercase();
    let rules: [(&str, &[&str]); 10] = [
        ("idle", &["待机", "idle"]),
        ("walk", &["行走", "走路", "walk"]),
        ("run", &["奔跑", "run"]),
        ("attack", &["攻击", "普攻", "劈砍", "attack", "slash"]),
        ("skill", &["技能", "大招", "skill", "ult"]),
        ("hurt", &["受击", "hurt"]),
        ("death", &["死亡", "倒下", "death"]),
        ("clear", &["消除", "爆闪", "clear"]),
        ("spawn", &["掉落", "出现", "spawn"]),
        ("hit", &["命中", "hit"]),
    ];
    let mut out: Vec<&str> = Vec::new();
    for (key, kws) in rules {
        if kws.iter().any(|k| hay.contains(k)) && !out.contains(&key) {
            out.push(key);
        }
    }
    if out.is_empty() {
        "idle".to_string()
    } else {
        out.join(", ")
    }
}

fn pick_str(o: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> String {
    for k in keys {
        if let Some(s) = o.get(*k).and_then(|v| v.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    String::new()
}

fn infer_category(raw_cat: &str, anim_type: &str, name: &str, usage: &str) -> Option<&'static str> {
    if let Some(c) = crate::game_asset_library::parse_category(raw_cat) {
        return Some(c);
    }
    let raw_l = raw_cat.trim().to_lowercase();
    if !raw_l.is_empty() {
        if ["enemy", "boss", "monster", "npc", "人物", "敌", "怪", "首领"].iter().any(|k| raw_l.contains(k)) {
            return Some("character");
        }
        if ["effect", "fx", "vfx", "skill", "anim", "motion", "动作", "技能", "特效"].iter().any(|k| raw_l.contains(k)) {
            return Some("animation");
        }
        if ["environment", "scenery", "背景", "环境"].iter().any(|k| raw_l.contains(k)) {
            return Some("scene");
        }
        if ["button", "panel", "popup", "弹窗", "按钮", "面板"].iter().any(|k| raw_l.contains(k)) {
            return Some("ui");
        }
        if ["sound", "voice", "音频"].iter().any(|k| raw_l.contains(k)) {
            return Some("audio");
        }
        // 明确写了但不认识的分类：丢弃，避免把未知条目当道具硬生成。
        return None;
    }
    if !anim_type.trim().is_empty() {
        return Some("animation");
    }
    let hay = format!("{} {}", name, usage).to_lowercase();
    if ["角色", "立绘", "侠客", "敌人", "怪物", "boss", "首领", "主角", "少东家"].iter().any(|k| hay.contains(k)) {
        return Some("character");
    }
    if ["场景", "背景", "地图", "客栈", "棋盘场景"].iter().any(|k| hay.contains(k)) {
        return Some("scene");
    }
    if ["hud", "界面", "按钮", "图标", "面板", "弹窗", "ui"].iter().any(|k| hay.contains(k)) {
        return Some("ui");
    }
    if ["音效", "音乐", "bgm", "sfx", "音频"].iter().any(|k| hay.contains(k)) {
        return Some("audio");
    }
    if ["动作", "技能", "特效", "序列帧", "精灵图"].iter().any(|k| hay.contains(k)) {
        return Some("animation");
    }
    if !hay.trim().is_empty() {
        return Some("prop");
    }
    None
}

/// 解析 Claude 返回的资产规划 JSON（容忍代码块围栏与前后说明文字）。
pub fn parse_plan(raw: &str) -> Option<AssetPlan> {
    let slice = crate::architect::json_slice(raw)?;
    let v: serde_json::Value = serde_json::from_str(slice).ok()?;
    let arr = v
        .get("items")
        .or_else(|| v.get("assets"))
        .or_else(|| v.get("list"))
        .or_else(|| v.get("plan"))
        .and_then(|x| x.as_array())?;
    let mut items: Vec<AssetPlanItem> = Vec::new();
    for it in arr {
        let Some(o) = it.as_object() else { continue };
        let anim_type_raw = pick_str(o, &["animType", "anim_type", "anim", "animKind"]);
        let name = pick_str(o, &["name", "title", "名称"]);
        let usage = pick_str(o, &["usage", "desc", "description", "visual", "appearance", "用途", "描述", "外观"]);
        let raw_cat = pick_str(o, &["category", "kind", "type", "类别"]);
        let Some(category) = infer_category(&raw_cat, &anim_type_raw, &name, &usage) else {
            continue;
        };
        items.push(AssetPlanItem {
            id: pick_str(o, &["id"]),
            category: category.to_string(),
            name,
            usage,
            anim_type: anim_type_raw,
            actions: pick_str(o, &["actions", "action", "动作"]),
            ref_character: pick_str(
                o,
                &["refCharacter", "ref_character", "ref", "character", "参考角色", "对应角色"],
            ),
        });
    }
    let root = v.as_object()?;
    let summary = pick_str(root, &["summary", "overview", "总结"]);
    let art_direction = pick_str(
        root,
        &["artDirection", "art_direction", "artStyle", "art_style", "style", "美术风格"],
    );
    Some(AssetPlan {
        source: "claude".to_string(),
        summary,
        art_direction,
        items,
        ..Default::default()
    })
}

/// 归一资产规划：分类 / 形态 / 动作名归一、去重、截断、每类上限、参考角色绑定、排序
/// （角色先于动画，保证生成动作时角色立绘已存在）。
pub fn normalize_plan(mut plan: AssetPlan, genre: &str) -> AssetPlan {
    plan.genre = genre.to_string();
    if plan.source.trim().is_empty() {
        plan.source = "claude".to_string();
    }
    plan.summary = clip(plan.summary.trim(), 220);
    plan.art_direction = clip(plan.art_direction.trim(), 520);

    let mut out: Vec<AssetPlanItem> = Vec::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    for raw in plan.items.into_iter() {
        let cat_owned = crate::game_asset_library::normalize_category(&raw.category);
        let category = crate::game_asset_library::parse_category(&cat_owned).unwrap_or("prop");
        if counts.get(category).copied().unwrap_or(0) >= max_for_category(category) {
            continue;
        }
        let name: String = raw.name.trim().chars().take(48).collect();
        if name.is_empty() {
            continue;
        }
        let mut usage = clip(raw.usage.trim(), 760);
        if usage.is_empty() {
            usage = format!(
                "{}（{}）",
                name,
                crate::game_asset_library::category_label(category)
            );
        }
        let (anim_type, actions, ref_raw) = if category == "animation" {
            let t = crate::game_asset_library::normalize_anim_type(&raw.anim_type);
            let t = if !t.is_empty() {
                t
            } else if raw.usage.contains("特效") || name.contains("特效") || name.contains("刀光") {
                "effect".to_string()
            } else {
                "spritesheet".to_string()
            };
            let norm_actions = split_actions(&raw.actions);
            let a = if !norm_actions.is_empty() {
                norm_actions.join(", ")
            } else if !raw.actions.trim().is_empty() {
                clip(&raw.actions.trim().to_ascii_lowercase(), 80)
            } else if t == "effect" {
                "hit, clear".to_string()
            } else {
                infer_actions(&name, &usage)
            };
            let r = if t == "effect" {
                String::new()
            } else {
                raw.ref_character.trim().to_string()
            };
            (t, a, r)
        } else {
            // 角色 / 道具可在 actions 里声明需要搭配的动作（站立 / 行走 / 攻击 / 消除…），后续自动展开成动作资产。
            (String::new(), split_actions(&raw.actions).join(", "), String::new())
        };
        let dedupe_key = format!(
            "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
            category,
            name.to_lowercase(),
            anim_type,
            actions,
            ref_raw.to_lowercase()
        );
        if !seen.insert(dedupe_key) {
            continue;
        }
        let raw_id = raw.id.trim();
        let id = if is_valid_id(raw_id) && !used_ids.contains(raw_id) {
            raw_id.to_string()
        } else {
            unique_id(category, &name, &used_ids)
        };
        used_ids.insert(id.clone());
        *counts.entry(category).or_insert(0) += 1;
        out.push(AssetPlanItem {
            id,
            category: category.to_string(),
            name,
            usage,
            anim_type,
            actions,
            ref_character: ref_raw,
        });
    }

    // 动画项绑定参考角色：先按名称 / id 精确匹配，再按唯一出现的角色名兜底。
    let chars: Vec<(String, String)> = out
        .iter()
        .filter(|i| i.category == "character")
        .map(|i| (i.id.clone(), i.name.to_lowercase()))
        .collect();
    let resolve_ref = |raw: &str, name: &str, usage: &str| -> String {
        let key = raw.trim().to_lowercase();
        let key = key.trim_start_matches("ref:").trim().to_string();
        if !key.is_empty() {
            if let Some((id, _)) = chars.iter().find(|(id, n)| {
                id.eq_ignore_ascii_case(&key)
                    || *n == key
                    || (!n.is_empty() && (n.contains(&key) || key.contains(n.as_str())))
            }) {
                return id.clone();
            }
        }
        let hay = format!("{} {}", name, usage).to_lowercase();
        let hits: Vec<&(String, String)> = chars
            .iter()
            .filter(|(_, n)| !n.is_empty() && hay.contains(n.as_str()))
            .collect();
        if hits.len() == 1 {
            return hits[0].0.clone();
        }
        String::new()
    };
    for item in out.iter_mut() {
        if item.category != "animation" || item.anim_type == "effect" {
            item.ref_character.clear();
            continue;
        }
        item.ref_character = resolve_ref(&item.ref_character, &item.name, &item.usage);
    }

    // 原型 / 设计卡给角色、方块等写出的「需要搭配的动作」（actions: idle / walk / attack / skill / hurt / death / clear…）
    // 在这里展开成独立的动作精灵图资产（refCharacter 指向对应角色，生成时自动带角色立绘做身份参考）。
    let anim_count = out.iter().filter(|i| i.category == "animation").count();
    let anim_left = MAX_ANIMATIONS.saturating_sub(anim_count);
    if anim_left > 0 {
        let mut covered: HashSet<String> = HashSet::new();
        for a in out.iter().filter(|i| i.category == "animation") {
            let owner = a.ref_character.trim();
            for act in split_actions(&a.actions) {
                covered.insert(format!("owner:{}|{}", owner, act));
                covered.insert(format!("name:{}|{}", a.name.to_lowercase(), act));
            }
        }
        let char_names: Vec<(String, String)> = out
            .iter()
            .filter(|i| i.category == "character")
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect();
        let snapshot: Vec<AssetPlanItem> = out.clone();
        let mut additions: Vec<AssetPlanItem> = Vec::new();
        for item in snapshot.iter() {
            if item.category == "animation" || item.actions.trim().is_empty() {
                continue;
            }
            let acts = split_actions(&item.actions);
            if acts.is_empty() {
                continue;
            }
            let owner_id = if item.category == "character" {
                item.id.clone()
            } else {
                String::new()
            };
            for act in acts {
                if additions.len() >= anim_left {
                    break;
                }
                let owner_key = if owner_id.is_empty() {
                    String::new()
                } else {
                    format!("owner:{}|{}", owner_id, act)
                };
                let name_key = format!("name:{}|{}", item.name.to_lowercase(), act);
                let already_by_name = snapshot.iter().any(|a| {
                    a.category == "animation"
                        && a.name.to_lowercase().contains(&item.name.to_lowercase())
                        && split_actions(&a.actions).iter().any(|x| x == &act)
                });
                if (!owner_key.is_empty() && covered.contains(&owner_key))
                    || covered.contains(&name_key)
                    || already_by_name
                {
                    continue;
                }
                if !owner_key.is_empty() {
                    covered.insert(owner_key);
                }
                covered.insert(name_key);
                let label = action_label(&act);
                let ref_name = if owner_id.is_empty() {
                    String::new()
                } else {
                    char_names
                        .iter()
                        .find(|(id, _)| id == &owner_id)
                        .map(|(_, n)| n.clone())
                        .unwrap_or_default()
                };
                let owner_label = if ref_name.is_empty() {
                    item.name.clone()
                } else {
                    ref_name
                };
                let usage = format!(
                    "{}（{}）的{}动作；角色 / 造型设定：{}",
                    item.name,
                    owner_label,
                    label,
                    clip(&item.usage, 360)
                );
                let id = unique_id("animation", &format!("{}|{}", item.name, act), &used_ids);
                used_ids.insert(id.clone());
                additions.push(AssetPlanItem {
                    id,
                    category: "animation".to_string(),
                    name: format!("{}·{}动作", item.name, label),
                    usage,
                    anim_type: "spritesheet".to_string(),
                    actions: act.clone(),
                    ref_character: owner_id.clone(),
                });
            }
        }
        out.extend(additions);
    }
    // 非动画资产不保留 actions（动作已展开成动画资产）。
    for item in out.iter_mut() {
        if item.category != "animation" {
            item.actions.clear();
            item.anim_type.clear();
            item.ref_character.clear();
        }
    }

    // 角色 / 场景 / 道具 / 界面 / 动画 / 音效 顺序生成（角色立绘先落盘，动作再引用）。
    let rank = |c: &str| match c {
        "character" => 0,
        "scene" => 1,
        "prop" => 2,
        "ui" => 3,
        "animation" => 4,
        "audio" => 5,
        _ => 9,
    };
    out.sort_by_key(|it| rank(&it.category));
    out.truncate(MAX_PLAN_ITEMS);
    plan.items = out;
    plan.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    plan
}

/// 资产计划摘要（界面 chip / 一条龙进度提示）。
pub fn counts_summary(plan: &AssetPlan) -> String {
    let order = ["character", "scene", "prop", "ui", "animation", "audio"];
    let mut parts: Vec<String> = Vec::new();
    for cat in order {
        let n = plan.items.iter().filter(|i| i.category == cat).count();
        if n > 0 {
            parts.push(format!("{} {}", crate::game_asset_library::category_label(cat), n));
        }
    }
    if parts.is_empty() {
        "0 项".to_string()
    } else {
        format!("{} 项（{}）", plan.items.len(), parts.join(" / "))
    }
}

/// 原型阶段（小游戏）必须出具的资产需求清单说明：写进 `prototype/index.html` 的
/// `<script type="application/json" id="forge-asset-manifest">`，供资产规划直接读取。
pub fn prototype_manifest_rule(kind: &str) -> String {
    if crate::generator::normalize_kind(kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    r#"
【资产需求清单（硬性｜小游戏原型必须出具）】
原型不仅要画出画面与交互，还要在 `prototype/index.html` 末尾（`</body>` 前）输出一个 JSON 资产需求清单，供后续资产生成前归类（必须按本原型 + 设计卡 / 文档的真实元素，不要套固定模板）：
<script type="application/json" id="forge-asset-manifest">
{"artDirection":"从设计卡 / 文档提炼的游戏画面美术风格（配色 / 造型 / 描边 / 画风，如国风剪纸皮影）","assets":[{"category":"character","name":"具体角色名（如 少东家·阿栈 / 各侠客 / 山贼喽啰 / 山贼头目 / 冰龙·霜息）","usage":"外观（发型 / 服装 / 配色 / 武器 / 体型）+ 用途；单一姿势全身立绘","actions":"idle, walk, attack, skill, hurt, death"},{"category":"prop","name":"不同颜色 / 类型的方块（逐色 1 条，或「六色方块图集」并写清 6 色与色值）","usage":"外观与用途","actions":"clear, spawn"},{"category":"animation","name":"纯特效条目（如 技能命中刀光）","usage":"形状 / 颜色 / 层级","animType":"effect","actions":"hit"},{"category":"ui","name":"HUD / 开始结算 / 按钮图标组","usage":"部件说明"}]}
</script>
清单硬性要求：
- 必须覆盖原型与设计卡里出现的全部游戏元素：英雄 / 主角 / 可操作角色、普通怪、精英怪、Boss、**不同颜色或类型的方块 / 棋盘元素**、道具、场景、HUD / 界面、音效；不能只写一个笼统的「主角」「敌人」「可收集道具」。
- 每个角色（英雄 / 敌人 / 精英 / Boss）必须写 `actions`：按玩法取舍列出需要的动作，例如 `idle`（站立）/ `walk`（行走）/ `run`（奔跑）/ `attack`（攻击）/ `skill`（技能）/ `hurt`（受击）/ `death`（死亡）；方块 / 道具如需要动画写 `clear`（消除爆闪）/ `spawn`（掉落出现）等（系统会自动展开成 4×2 8 帧动作精灵图，不需要你画帧数）。
- 纯特效写 `category=animation` + `animType=effect`（如技能命中刀光 / 连击特效）；角色动作由角色条目的 `actions` 自动展开，不用重复列。
- `usage` 写具体外观与画风，可直接作为生图提示词；禁止「待补充」「占位」等词。
"#
    .to_string()
}

/// 读取原型 HTML 里 `<script id="forge-asset-manifest">` 的 JSON 文本。
pub fn prototype_manifest_json(project_dir: &Path) -> Option<String> {
    let html = fs::read_to_string(project_dir.join("prototype/index.html")).ok()?;
    let lower = html.to_ascii_lowercase();
    let marker = "forge-asset-manifest";
    let pos = lower.find(marker)?;
    let after = &html[pos + marker.len()..];
    let gt = after.find('>')?;
    let rest = &after[gt + 1..];
    let end = rest.to_ascii_lowercase().find("</script>")?;
    let json = rest[..end].trim().to_string();
    if json.is_empty() {
        None
    } else {
        Some(json)
    }
}

/// 解析原型出具的资产需求清单（结构同 AssetPlan：artDirection + assets[]）。
pub fn prototype_manifest(project_dir: &Path) -> Option<AssetPlan> {
    let raw = prototype_manifest_json(project_dir)?;
    parse_plan(&raw).filter(|p| !p.items.is_empty())
}

/// 原型 HTML 的可见文字摘录（去掉 script / style 与标签），供资产归类提示词参考。
fn prototype_excerpt(project_dir: &Path) -> String {
    let html = fs::read_to_string(project_dir.join("prototype/index.html")).unwrap_or_default();
    if html.trim().is_empty() {
        return String::new();
    }
    let lower = html.to_ascii_lowercase();
    let mut no_script = String::new();
    let mut i = 0usize;
    while i < html.len() {
        let rest_lower = &lower[i..];
        let next_script = rest_lower.find("<script");
        let next_style = rest_lower.find("<style");
        let next = match (next_script, next_style) {
            (Some(a), Some(b)) => Some((a.min(b), if a <= b { "script" } else { "style" })),
            (Some(a), None) => Some((a, "script")),
            (None, Some(b)) => Some((b, "style")),
            (None, None) => None,
        };
        let Some((rel, tag)) = next else {
            no_script.push_str(&html[i..]);
            break;
        };
        let start = i + rel;
        no_script.push_str(&html[i..start]);
        let close = format!("</{}>", tag);
        let after = &lower[start..];
        let end = after
            .find(&close)
            .map(|e| start + e + close.len())
            .unwrap_or(html.len());
        i = end;
    }
    let mut out = String::new();
    let mut in_tag = false;
    for ch in no_script.chars() {
        match ch {
            '<' => {
                in_tag = true;
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    clip(&collapsed, 2600)
}

fn action_suite_guide(genre: &str) -> String {
    let profile = crate::game_pose::genre_action_profile(genre);
    let rows: [(&str, &str, &str); 12] = [
        ("idle", "站立 / 待机", "idle"),
        ("walk", "行走", "walk"),
        ("run", "奔跑", "run"),
        ("jump", "跳跃", "jump"),
        ("attack", "攻击", "attack"),
        ("skill", "技能", "skill"),
        ("hurt", "受击", "hurt"),
        ("death", "死亡", "death"),
        ("clear", "消除爆闪", "clear"),
        ("spawn", "掉落出现", "spawn"),
        ("fire", "开火", "fire"),
        ("upgrade", "升级", "upgrade"),
    ];
    let mut lines: Vec<String> = Vec::new();
    for (act, label, kw) in rows {
        let plan = crate::game_pose::plan_for_actions(act, label, kw, "spritesheet");
        lines.push(format!(
            "- {}（{}）：{}",
            act,
            label,
            crate::game_pose::plan_summary(&plan)
        ));
    }
    format!(
        "【本类型（{}）动作搭配参考】\n核心动作：{}\n可选动作：{}\n不需要硬做：{}\n落地提示：{}\n动作计划（PosePlan，系统会按这个网格 / fps / 命中帧生成并质检）：\n{}",
        profile.label,
        profile.core_actions,
        profile.optional_actions,
        profile.not_needed,
        profile.guidance,
        lines.join("\n")
    )
}

/// 资产生成前的归类提示词：先分析原型 + 设计卡 + 上传文档，再输出项目专属资产清单 JSON。
pub fn build_plan_prompt(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    let genre = crate::game_pose::project_genre(project_dir);
    let genre_label = crate::game_special::genre_guide(genre).label;
    let design = fs::read_to_string(project_dir.join(crate::generator::GAME_DESIGN_REL))
        .unwrap_or_default();
    let design_excerpt = clip(design.trim(), 5200);
    let docs = crate::brief_docs::combined_text(project_dir, 2600);
    let docs_names = crate::brief_docs::archived_names(project_dir);
    let docs_meta = if docs_names.is_empty() {
        "（无上传文档）".to_string()
    } else {
        format!("{}（位于 .forge/brief-docs/）", docs_names.join("、"))
    };
    let style_name = crate::game_asset_library::library_state(project_dir)
        .ok()
        .and_then(|s| s.style.map(|st| st.preset_name))
        .unwrap_or_default();
    let proto_path = project_dir.join("prototype/index.html");
    let proto_exists = proto_path.is_file();
    let proto_size = fs::metadata(&proto_path).map(|m| m.len()).unwrap_or(0);
    let manifest_json = prototype_manifest_json(project_dir);
    let manifest_parsed = manifest_json
        .as_deref()
        .and_then(parse_plan)
        .filter(|p| !p.items.is_empty());
    let manifest_block = if let Some(parsed) = manifest_parsed {
        let mut lines: Vec<String> = Vec::new();
        for it in &parsed.items {
            let mut line = format!("- [{}] {}", it.category, it.name);
            if !it.actions.trim().is_empty() {
                line.push_str(&format!("（actions: {}）", it.actions.trim()));
            }
            if !it.anim_type.trim().is_empty() {
                line.push_str(&format!("（animType: {}）", it.anim_type.trim()));
            }
            if !it.ref_character.trim().is_empty() {
                line.push_str(&format!("（refCharacter: {}）", it.ref_character.trim()));
            }
            if !it.usage.trim().is_empty() {
                line.push_str(&format!(" — {}", clip(it.usage.trim(), 140)));
            }
            lines.push(line);
        }
        format!(
            "原型 `prototype/index.html` 已出具 `#forge-asset-manifest`（{} 条，必须逐项覆盖，可对照设计卡 / 文档补全外观 / 动作细节）：\n{}",
            parsed.items.len(),
            lines.join("\n")
        )
    } else if let Some(raw) = manifest_json.as_deref() {
        format!(
            "原型 `prototype/index.html` 里有 `#forge-asset-manifest` 但解析失败，原文摘录（必须按它覆盖）：\n{}",
            clip(raw, 3500)
        )
    } else {
        "原型还没有出具 `#forge-asset-manifest`：请直接 Read `prototype/index.html`，从原型画面 / 交互里分析需要的资产与动作。"
            .to_string()
    };
    let excerpt = prototype_excerpt(project_dir);
    let proto_block = format!(
        "【原型必须一起分析（prototype/index.html）】\n原型文件：{}（{}）\n{}\n原型画面可见文字 / 元素摘录（完整内容请 Read `prototype/index.html` 与 `.forge/prototype/tags.json` / `clues.json`）：\n{}",
        if proto_exists { "存在" } else { "不存在（老项目 / 无原型）" },
        if proto_exists {
            format!("{:.1} KB", proto_size as f64 / 1024.0)
        } else {
            "跳过".to_string()
        },
        manifest_block,
        if excerpt.is_empty() {
            "（无可见文字摘录）".to_string()
        } else {
            excerpt
        }
    );
    let action_guide = action_suite_guide(genre);
    let need_first = crate::need_first::lead(
        "资产",
        "先回答：我需要出具哪些美术资产（英雄 / 主角 / 可操作角色 / 普通怪 / 精英怪 / Boss / 不同颜色或类型的方块 / 道具 / 场景 / HUD 界面 / 特效 / 音效）以及每个角色 / 方块要搭配哪些动作（idle 站立 / walk 行走 / run 奔跑 / attack 攻击 / skill 技能 / hurt 受击 / death 死亡 / clear 消除爆闪 / spawn 掉落出现 等）",
    );
    format!(
        r#"{need_first}【资产规划 / 归类｜资产生成前必须先做】
我需要什么？请先回答：我需要出具哪些资产？（按下面原型 + 设计卡 / 上传文档归类；不要套固定模板的「主角 / 敌人 / 可收集道具」）
项目：{name}（{kind}，类型：{genre_label} / {genre}，方向：{orientation}）
当前界面风格预设：{style}（只用于界面 / HUD 的令牌；游戏画面美术风格请从设计卡 / 文档 / 原型里的「美术风格 / 配色 / 造型」提炼到 artDirection）
项目描述：{desc}
上传文档：{docs_meta}

请先用 Read 读取三处依据，再按原型 + 设计卡 / 文档归类「需要生成哪些美术资产」，只输出一个 JSON 对象（不要解释、不要 Markdown 代码块）：
1) `prototype/index.html`（原型，必须先分析）：原型画面 / 交互里真正出现的英雄 / 主角 / 敌人 / 精英 / Boss / 不同颜色或类型的方块 / 棋盘元素 / 道具 / 场景 / HUD / 界面 / 按钮图标 / 音效，一个都不能漏；原型出具的 `#forge-asset-manifest` 作为底稿必须逐项覆盖，再对照设计卡 / 文档补齐外观、配色、画风与动作细节（冲突时以设计卡 / 文档为准）。
2) `.forge/game-design.md`（玩法设计卡）：角色 / 敌人 / Boss 设定、美术风格、动作与技能、关卡与界面。
3) `.forge/brief-docs/`（上传的原型骨架 / 需求文档，如有）。

{proto_block}

{action_guide}

输出 JSON 格式：
{{"summary":"一句话概括这份资产规划","artDirection":"从设计卡 / 文档 / 原型提炼的游戏画面美术风格（配色 / 造型 / 描边 / 材质 / 画风，例如：国风剪纸皮影、暖黄宣纸底 + 朱红 / 靛蓝 / 墨黑 + 烫金，角色 3/4 侧面剪影、描边 3px；界面 / HUD 仍用当前设计预设令牌）","assets":[{{"id":"","category":"character","name":"具体角色名（如 少东家·阿栈 / 屠夫 / 山贼喽啰 / 冰龙·霜息）","usage":"外观 + 用途：发型 / 服装 / 配色 / 武器 / 体型 / 画风 + 游戏内用途；单一姿势全身立绘","actions":"idle, walk, attack, skill, hurt, death","animType":"","refCharacter":""}},{{"id":"","category":"character","name":"冰龙·霜息（Boss）","usage":"外观 + 用途","actions":"idle, skill, hurt, death"}},{{"id":"","category":"prop","name":"赤色方块","usage":"国风剪纸方块：朱红 #e34b3f，圆角 60×60，带宣纸纹理","actions":"clear, spawn"}},{{"id":"","category":"prop","name":"青色方块","usage":"靛青 #2f6b8a，圆角 60×60","actions":"clear, spawn"}},{{"id":"","category":"animation","name":"技能命中刀光特效","usage":"纯特效序列帧：弧形刀光 + 粒子，颜色 / 层级 / 时长","animType":"effect","actions":"hit","refCharacter":""}}]}}

归类硬性规则（逐条做到）：
1. 先归类再写：不要套固定模板的笼统名字（不要写「主角（玩家角色）」「敌人（关卡敌人）」「可收集道具」「障碍 / 危险物」这类泛称），要用原型 / 设计卡 / 文档里真实出现的具体名字。
2. 角色（category=character）：把原型 + 设计卡里真实出现的英雄 / 主角 / 老板 / 可操作角色（如 5 侠客）、普通怪、精英怪、Boss 逐条列出；每个角色 1 条立绘，`usage` 写清外观（发型 / 服装 / 配色 / 武器 / 体型 / 画风）与单姿势全身立绘要求。
3. 角色必须搭配动作（关键）：每个角色条目都在 `actions` 写清需要的动作集合——英雄 / 可操作角色至少 `idle`（站立）、必要的 `walk`（行走）/ `run`（奔跑）、`attack`（攻击）/ `skill`（技能）、按玩法取舍 `hurt`（受击）/ `death`（死亡）；Boss / 精英至少 `idle` + 核心 `attack` / `skill` + `hurt` + `death`；系统会把角色 `actions` 自动展开成 4×2 8 帧动作精灵图资产（`refCharacter` 指向该角色立绘，生成时带角色身份参考），不要只出立绘不写动作，也不要给不需要动作的 NPC 乱塞。
4. 不同方块 / 棋盘元素（关键，二选一、必须自洽）：
   - 方案 A（推荐）：每种颜色 / 类型 1 条独立方块 —— 每条是**单张独立图**，usage 写清颜色 / 色值 / 造型，并明确「只画 1 个完整方块，纯色干净底，禁止多格 / 多副本」；**不要在单色条目的 usage 里抄设计卡的「3 列 × 2 行图集 / 整图 384×256 / 第 N 格」等图集规格**（那会让生图模型把单个方块画成多份复制 / 网格拼图）。
   - 方案 B：合并成 1 条图集（如「六色方块图集」），usage 写清整图 3 列 × 2 行 = 6 格、每格颜色 / 造型与顺序；只能列这 1 条，不能同时再列单个方块条目。
   - 不许只写一个笼统「可收集道具」省略方块；需要消除 / 掉落动画的在 `actions` 写 `clear, spawn`。
5. 场景（category=scene）：1~3 条（核心玩法场景、主界面 / 客栈 / 结算背景等），写清氛围与构图。
6. 道具（category=prop）：方块 / 棋子以外的道具 / 收集物 / 障碍 / 奖励等按设计卡列出，同类可合并成图集或图标组，写清数量与配色；需要动画的写 `actions`。
7. 界面（category=ui）：2~4 条（HUD、开始 / 结算界面组件、按钮 / 图标组）；按等距网格排部件，不要整页截图。
8. 纯特效（category=animation，animType=effect）：技能命中刀光 / 连击 / 消除 / 撞击等独立特效序列 1~3 条；角色动作不要重复列（由角色 actions 自动展开）。
9. 音效（category=audio）：1~2 条（BGM / 交互与得分音效图标）。
10. 数量：按原型 + 设计卡列全首版必需项（英雄 / Boss / 不同方块 / 配套动作优先）；总数 20~36 条（硬上限 {max_total}；分类上限：角色 {max_char} / 场景 {max_scene} / 道具 {max_prop} / 界面 {max_ui} / 动画（含展开后的动作）{max_anim} / 音效 {max_audio}）；设计卡标「首版必做」的角色 / 资产不能漏，原型 / 设计卡没有的不要编造。
11. 每个 `usage` 都要具体到可以直接当生图提示词（含角色名、外观特征、配色、材质、构图要求）；不要写「待补充」「占位」这类空话。

设计卡节选（完整内容请 Read `.forge/game-design.md`）：
{design}

上传文档节选（完整内容请 Read `.forge/brief-docs/`）：
{docs}
"#,
        need_first = need_first,
        name = meta.name,
        kind = crate::generator::kind_label(&meta.kind),
        orientation = if meta.orientation.trim().is_empty() {
            "未设置".to_string()
        } else {
            crate::generator::orientation_label(&meta.orientation).to_string()
        },
        style = if style_name.trim().is_empty() {
            "未选择".to_string()
        } else {
            style_name
        },
        desc = if meta.description.trim().is_empty() {
            "（未填写）".to_string()
        } else {
            meta.description.trim().to_string()
        },
        max_total = MAX_PLAN_ITEMS,
        max_char = MAX_CHARACTERS,
        max_scene = MAX_SCENES,
        max_prop = MAX_PROPS,
        max_ui = MAX_UI,
        max_anim = MAX_ANIMATIONS,
        max_audio = MAX_AUDIO,
        proto_block = proto_block,
        action_guide = action_guide,
        design = if design_excerpt.trim().is_empty() {
            "（暂无玩法设计卡）".to_string()
        } else {
            design_excerpt
        },
        docs = if docs.trim().is_empty() {
            "（无）".to_string()
        } else {
            docs
        },
    )
}

/// 在 plan 的 usage 文本里提取 `[ref:<角色资产 id>]`（生图时精确找角色立绘做身份参考）。
pub fn extract_ref_id(usage: &str) -> Option<String> {
    let start = usage.find("[ref:")? + 5;
    let rest = &usage[start..];
    let end = rest.find(']')?;
    let id = rest[..end].trim();
    if id.is_empty() {
        None
    } else {
        Some(id.to_string())
    }
}

/// 生成提示词时去掉内部参考标记 `；参考角色：[ref:xxx]`，身份参考信息由专门的身份锁定段承载。
pub fn strip_ref_token(usage: &str) -> String {
    let mut out = usage.to_string();
    while let Some(start) = out.find("；参考角色：[ref:") {
        if let Some(rel_end) = out[start..].find(']') {
            out.replace_range(start..start + rel_end + 1, "");
        } else {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes_plan_binds_refs_and_caps_categories() {
        let raw = r#"```json
{"summary":"国风三消资产","artDirection":"国风剪纸皮影，暖黄宣纸 + 朱红/靛蓝/墨黑 + 烫金",
 "items":[
  {"category":"角色","name":"少东家·阿栈","usage":"国风剪纸年轻掌柜，青衫小帽，打算盘"},
  {"category":"character","name":"名伶","usage":"国风剪纸花旦女侠，水袖、团扇，朱红配色"},
  {"category":"character","name":"山贼喽啰","usage":"灰布头巾、褐色短打、缺口朴刀"},
  {"category":"char","name":"少东家·阿栈","usage":"重复条目应去掉"},
  {"category":"animation","name":"名伶技能「移花接木」动作","usage":"名伶释放技能的前摇 → 命中 → 收招","animType":"精灵图","actions":"","refCharacter":"名伶"},
  {"category":"animation","name":"刀光特效","usage":"技能命中刀光特效序列帧","animType":"","refCharacter":"名伶"},
  {"category":"animation","name":"少东家待机动作","usage":"少东家待机呼吸","animType":"spritesheet","actions":"idle","refCharacter":"少东家·阿栈"},
  {"category":"scene","name":"客栈大堂","usage":"国风客栈暖黄宣纸背景"},
  {"category":"prop","name":"六色方块图集","usage":"6 种颜色方块各 1 个"},
  {"category":"ui","name":"HUD 状态栏","usage":"金币 / 体力 / 步数 HUD 部件"},
  {"category":"audio","name":"BGM 古风","usage":"客栈与棋盘循环背景音乐图标"},
  {"category":"unknown","name":"未知分类","usage":"应丢弃"}
 ]}
```"#;
        let plan = parse_plan(raw).expect("应能解析");
        assert!(plan.art_direction.contains("国风剪纸皮影"), "{}", plan.art_direction);
        let plan = normalize_plan(plan, "match");
        assert_eq!(plan.genre, "match");
        // 去重后：3 角色 + 3 动画 + 1 场景 + 1 道具 + 1 界面 + 1 音效 = 10
        assert_eq!(plan.items.len(), 10, "{:?}", plan.items);
        // 角色排在动画前面
        let first_anim = plan.items.iter().position(|i| i.category == "animation").unwrap();
        let last_char = plan.items.iter().rposition(|i| i.category == "character").unwrap();
        assert!(last_char < first_anim, "角色必须先于动画生成: {:?}", plan.items.iter().map(|i| (&i.category, &i.name)).collect::<Vec<_>>());
        let chars: Vec<_> = plan.items.iter().filter(|i| i.category == "character").collect();
        assert_eq!(chars.len(), 3);
        assert_eq!(chars[0].id, plan.items[0].id, "角色排在第一位");
        let anim = plan.items.iter().find(|i| i.name.contains("移花接木")).unwrap();
        assert_eq!(anim.anim_type, "spritesheet");
        assert!(anim.actions.contains("skill"), "动作名应从名称 / 描述推断: {}", anim.actions);
        let mingling = chars.iter().find(|c| c.name == "名伶").unwrap();
        assert_eq!(anim.ref_character, mingling.id, "refCharacter 应绑定为角色资产 id");
        let fx = plan.items.iter().find(|i| i.name == "刀光特效").unwrap();
        assert_eq!(fx.anim_type, "effect");
        assert!(fx.ref_character.is_empty(), "特效不绑定角色");
        let xiaozhan = chars.iter().find(|c| c.name == "少东家·阿栈").unwrap();
        let idle = plan.items.iter().find(|i| i.name.contains("少东家待机")).unwrap();
        assert_eq!(idle.ref_character, xiaozhan.id);
        // 所有 id 合法且唯一
        let ids: HashSet<_> = plan.items.iter().map(|i| i.id.clone()).collect();
        assert_eq!(ids.len(), plan.items.len());
        assert!(plan.items.iter().all(|i| is_valid_id(&i.id)), "{:?}", plan.items.iter().map(|i| &i.id).collect::<Vec<_>>());
        let summary = counts_summary(&plan);
        assert!(summary.starts_with("10 项") && summary.contains("角色 3") && summary.contains("动画 3"), "{}", summary);
    }

    #[test]
    fn plan_prompt_lists_classification_rules_and_design_context() {
        let root = std::env::temp_dir().join(format!("forge-asset-plan-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join(".forge")).unwrap();
        fs::write(
            root.join(".forge/project.json"),
            r#"{"name":"方块斗恶龙","kind":"minigame","frontend":"three","orientation":"portrait","description":"国风三消"}"#,
        )
        .unwrap();
        fs::write(
            root.join(".forge/game-design.md"),
            "# 方块斗恶龙\n5 侠客：屠夫 / 书生 / 镖师 / 名伶 / 方士；敌人：山贼喽啰、山贼头目、冰龙·霜息。美术：国风剪纸皮影。",
        )
        .unwrap();
        let prompt = build_plan_prompt(&root);
        assert!(prompt.contains("方块斗恶龙") && prompt.contains("资产规划 / 归类"), "{}", prompt);
        assert!(prompt.contains("不要套固定模板") && prompt.contains("不要写「主角（玩家角色）」"), "{}", prompt);
        assert!(prompt.contains("refCharacter") && prompt.contains("artDirection"), "{}", prompt);
        assert!(prompt.contains("5 侠客：屠夫 / 书生 / 镖师 / 名伶 / 方士"), "{}", prompt);
        assert!(
            prompt.contains(&format!("角色 {}", MAX_CHARACTERS))
                && prompt.contains(&format!("动画（含展开后的动作）{}", MAX_ANIMATIONS)),
            "{}",
            prompt
        );
        assert!(prompt.contains("Read `.forge/game-design.md`"), "{}", prompt);
        assert!(extract_ref_id("技能动作；参考角色：[ref:plan-char-abc123]") == Some("plan-char-abc123".to_string()));
        assert!(extract_ref_id("无参考").is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn prototype_manifest_rule_and_prompt_require_prototype_assets_and_actions() {
        let rule = prototype_manifest_rule("minigame");
        assert!(rule.contains("forge-asset-manifest") && rule.contains("不同颜色或类型的方块"), "{}", rule);
        assert!(rule.contains("actions") && rule.contains("idle") && rule.contains("walk") && rule.contains("attack"), "{}", rule);
        assert!(rule.contains("Boss") && rule.contains("普通怪") && rule.contains("精英怪"), "{}", rule);
        assert!(prototype_manifest_rule("pc").is_empty(), "非小游戏不要求资产清单");

        let root = std::env::temp_dir().join(format!("forge-asset-plan3-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join(".forge")).unwrap();
        fs::create_dir_all(root.join("prototype")).unwrap();
        fs::write(
            root.join(".forge/project.json"),
            r#"{"name":"方块斗恶龙","kind":"minigame","frontend":"three","orientation":"portrait","description":"国风三消"}"#,
        )
        .unwrap();
        fs::write(
            root.join("prototype/index.html"),
            r#"<!doctype html><html><body><h1>方块斗恶龙</h1><p>侠客：少东家·阿栈、名伶、山贼喽啰；Boss：冰龙·霜息</p>
<script type="application/json" id="forge-asset-manifest">
{"artDirection":"国风剪纸皮影","assets":[
 {"category":"character","name":"少东家·阿栈","usage":"年轻掌柜，青衫小帽，打算盘","actions":"idle, walk, attack"},
 {"category":"character","name":"名伶","usage":"花旦女侠，水袖团扇","actions":"idle, skill"},
 {"category":"character","name":"冰龙·霜息","usage":"Boss 冰龙，鹿角冰晶背脊","actions":"idle, skill, hurt, death"},
 {"category":"prop","name":"赤色方块","usage":"朱红 #e34b3f 圆角方块","actions":"clear, spawn"},
 {"category":"prop","name":"青色方块","usage":"靛青 #2f6b8a 圆角方块","actions":"clear"},
 {"category":"animation","name":"技能刀光特效","usage":"弧形刀光与粒子","animType":"effect","actions":"hit"}
]}
</script></body></html>"#,
        )
        .unwrap();
        let manifest = prototype_manifest(&root).expect("应能解析原型出具的资产需求清单");
        assert_eq!(manifest.items.len(), 6, "{:?}", manifest.items);
        assert_eq!(manifest.art_direction, "国风剪纸皮影");
        let prompt = build_plan_prompt(&root);
        assert!(prompt.contains("已出具 `#forge-asset-manifest`（6 条"), "{}", prompt);
        assert!(prompt.contains("少东家·阿栈（actions: idle, walk, attack）"), "{}", prompt);
        assert!(prompt.contains("赤色方块"), "{}", prompt);
        assert!(prompt.contains("侠客：少东家·阿栈、名伶、山贼喽罗") || prompt.contains("侠客：少东家·阿栈、名伶"), "{}", prompt);
        assert!(prompt.contains("角色必须搭配动作（关键）"), "{}", prompt);
        assert!(prompt.contains("不同方块 / 棋盘元素"), "{}", prompt);
        assert!(prompt.contains("动作计划（PosePlan"), "{}", prompt);

        let plan = normalize_plan(manifest, "match");
        let chars: Vec<_> = plan.items.iter().filter(|i| i.category == "character").collect();
        assert_eq!(chars.len(), 3);
        let xiaozhan = chars.iter().find(|c| c.name == "少东家·阿栈").unwrap();
        let dragon = chars.iter().find(|c| c.name == "冰龙·霜息").unwrap();
        let anims: Vec<_> = plan.items.iter().filter(|i| i.category == "animation").collect();
        // 1 条纯特效 + 少东家(3) + 名伶(2) + 冰龙(4) + 赤色方块(2) + 青色方块(1) = 13 条动作 / 特效
        assert_eq!(anims.len(), 13, "{:?}", anims.iter().map(|a| (&a.name, &a.actions, &a.ref_character)).collect::<Vec<_>>());
        let hero_acts: Vec<&str> = anims
            .iter()
            .filter(|a| a.ref_character == xiaozhan.id)
            .map(|a| a.actions.as_str())
            .collect();
        assert!(hero_acts.contains(&"idle") && hero_acts.contains(&"walk") && hero_acts.contains(&"attack"), "{:?}", hero_acts);
        let boss_acts: Vec<&str> = anims
            .iter()
            .filter(|a| a.ref_character == dragon.id)
            .map(|a| a.actions.as_str())
            .collect();
        assert!(boss_acts.contains(&"idle") && boss_acts.contains(&"skill") && boss_acts.contains(&"hurt") && boss_acts.contains(&"death"), "{:?}", boss_acts);
        let block_anim = anims.iter().find(|a| a.name.contains("赤色方块") && a.actions == "clear").expect("方块应展开消除动作");
        assert!(block_anim.ref_character.is_empty(), "道具 / 方块动作不绑定角色立绘");
        assert!(block_anim.anim_type == "spritesheet");
        let fx = anims.iter().find(|a| a.name == "技能刀光特效").unwrap();
        assert_eq!(fx.anim_type, "effect");
        assert!(fx.ref_character.is_empty());
        // 动作资产排在角色后面
        let first_anim = plan.items.iter().position(|i| i.category == "animation").unwrap();
        let last_char = plan.items.iter().rposition(|i| i.category == "character").unwrap();
        assert!(last_char < first_anim);
        let summary = counts_summary(&plan);
        assert!(summary.contains("角色 3") && summary.contains("道具 2") && summary.contains("动画 13"), "{}", summary);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn plan_roundtrips_on_disk_and_ignores_empty() {
        let root = std::env::temp_dir().join(format!("forge-asset-plan2-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join(".forge")).unwrap();
        assert!(read_plan(&root).is_none());
        let plan = normalize_plan(
            AssetPlan {
                summary: "测试".into(),
                items: vec![AssetPlanItem {
                    id: String::new(),
                    category: "prop".into(),
                    name: "聚财符".into(),
                    usage: "国风剪纸聚财符道具".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            "match",
        );
        write_plan(&root, &plan).unwrap();
        let back = read_plan(&root).unwrap();
        assert_eq!(back.items.len(), 1);
        assert_eq!(back.items[0].name, "聚财符");
        assert!(plan_path(&root).ends_with("game-asset-plan.json"));
        assert!(root.join(".forge/brief-docs").exists() == false);
        // .forge 忽略规则已在项目内补上
        let gi = fs::read_to_string(root.join(".gitignore")).unwrap_or_default();
        assert!(gi.contains(".forge/"), "{}", gi);
        fs::remove_dir_all(root).unwrap();
    }
}
