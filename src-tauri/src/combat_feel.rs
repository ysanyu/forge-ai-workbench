//! 战斗打击感 6 层规范（Forge 强制规范）。
//!
//! 来源：抖音 @还没醒er《Godot 打击感怎么做？把这一刀拆成 6 层》逐帧拆解：
//! 00 基线只有 `hp -= dmg` → 01 顿帧 Hit Stop → 02 震屏 Screen Shake（trauma²）→ 03 受击闪白 Hit Flash
//! → 04 击退 + 形变 Knockback & Squash → 05 粒子 + 跳字 Particles & Numbers → 06 分层音效 Layered SFX
//! → 全部叠加（6 层效果 = 6 行调用）。
//!
//! 本模块把 6 层做成「规范 + 强制」：
//! 1. 规范全文：`docs/combat-feel-6-layers.md`（`SPEC_MD` 直接内嵌，文档 / 提示词同一份）；
//! 2. 提示词注入：`prompt_block_for_engine` / `prompt_block_if_combat` / `combat_feel_prompt_block` /
//!    `design_card_block`——小游戏（对话 / 原型 / UI / 代码 / 一条龙 / 文档提炼）、兴趣卡小游戏、抖音造世界
//!    只要检测到战斗内容就注入；
//! 3. 战斗识别：`is_combat_text`（需求文本）/ `is_combat_project`（项目描述 + 正式玩法设计卡 + 原型 + 源码）；
//! 4. 代码核对：`code_checks` 6 项（并入 `game_skill::code_action_report` 的 `game_action_code_check`）。
//!
//! 非战斗项目（消消乐 / 跑酷 / 解谜等）不受影响：装备 / 界面 / 通用模板里的「敌人 / 攻击」占位不会误判。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

/// 规范全文（docs/combat-feel-6-layers.md）。
pub const SPEC_MD: &str = include_str!("../../docs/combat-feel-6-layers.md");

pub const COMBAT_FEEL_HEADER: &str = "【战斗打击感 6 层规范（硬性 · 涉及战斗必做，缺一层不算完成）】";

/// 一句话强制规则（可嵌进设计卡 / 任意提示词）。
pub const COMBAT_FEEL_SHORT_RULE: &str = "若本作涉及战斗（攻击 / 受击 / 敌人 / 怪物 / 伤害 / 血量 / 命中 / 击杀 / 技能伤害 / 射击 / 劈砍等），命中反馈必须按【战斗打击感 6 层规范】全部实现：01 顿帧（Hit Stop，0.05~0.2s，真实时间恢复）→ 02 震屏（trauma 累加 + 衰减 + trauma² 幅度）→ 03 受击闪白（受击者变白 0.1~0.12s，保留 alpha 轮廓）→ 04 击退 + 形变（沿命中方向速度 / 冲量 + 阻尼，压扁拉伸后弹性回弹）→ 05 粒子 + 跳字（命中点一次性火花 + 冲击波 + 伤害数字，暴击更大更黄）→ 06 分层音效（低频重击 + 中频碎裂 + 高频风声三层叠加，音高每次随机 0.9~1.1）；6 层在同一个命中处理函数里按顺序触发（如 hit_stop(0.1); camera.shake(0.6); flash(); take_hit(dir); spawn_hit_fx(pos, dmg); play_hit_sfx()），轻 / 重 / 暴击分层调参；缺一层不算完成。";

/// 6 层定义：(id, 名称, 协议说明（提示词用）, 代码核对缺项特征（细节由 code_checks 生成）)。
pub const COMBAT_LAYERS: &[(&str, &str, &str)] = &[
    (
        "combatHitStop",
        "打击感 01 顿帧（Hit Stop）",
        "命中瞬间整个世界停住一下（轻击 0.04~0.06s / 普攻 0.1s / 重击 0.12~0.15s / 暴击·大招 0.16~0.22s）：冻结游戏时间（Godot `Engine.time_scale = 0.0`；Web 全局 timeScale = 0 乘到实体 dt），用不受时间缩放影响的真实时间 / 定时器恢复（`create_timer(duration, true, false, true)` / setTimeout / performance.now），顿帧期间输入 / UI / 音频不能卡死，time_scale 必须恢复 1.0、可重入不永久冻结",
    ),
    (
        "combatShake",
        "打击感 02 震屏（Screen Shake）",
        "镜头跟着一起疼：`trauma = minf(trauma + amount, 1.0)` 累加（轻击 0.25~0.35 / 普攻 0.5~0.6 / 重击 0.7~0.8 / 大招 0.9~1.0），按 `trauma = maxf(trauma - delta * 1.5, 0.0)` 衰减，幅度用平方曲线 `s = trauma * trauma`，偏移 = `Vector2(randf()-0.5, randf()-0.5) * 60.0 * s`（±30px）叠加在相机基准位置上；连续命中可叠加、结束回正，不抖 HUD",
    ),
    (
        "combatFlash",
        "打击感 03 受击闪白（Hit Flash）",
        "被打中那一帧受击者整个变白（只亮 0.1~0.12s，最清楚的「打中了」）：受击方 shader / 材质 `COLOR = vec4(mix(c.rgb, vec3(1.0), flash), c.a)`（保留 alpha 轮廓）或叠白 / 白 tint，flash 从 1.0 在 0.12s 内 tween 回 0.0 并恢复原色；不要刷成不透明矩形、不要盖住 UI",
    ),
    (
        "combatKnockback",
        "打击感 04 击退 + 形变（Knockback & Squash）",
        "力量必须有去处：沿命中方向 `velocity = dir * 700.0`（轻击 350~450 / 普攻 600~700 / 重击 900~1100）或物理冲量 `apply_impulse`，带阻尼衰减不瞬移、撞墙停下；同时 squash & stretch：先 `scale = Vector2(1.4, 0.6)` 压扁（沿击退方向拉长、垂直压扁），再用 Tween（BACK / ELASTIC，0.25~0.35s）弹回 `(1, 1)`；重击更夸张",
    ),
    (
        "combatParticles",
        "打击感 05 粒子 + 跳字（Particles & Numbers）",
        "把能量炸出来：命中点（hit_pos）一次性 one_shot 火花粒子（12~30 粒、0.25~0.45s、暖橙 + 白，`emitting = true`）+ 快速扩散淡出的冲击波环；伤害数字从命中点上方弹出（`pos + Vector2(0, -80)`，`str(dmg)`），向上飘 + 淡出 0.6~0.9s 自动销毁（对象池不泄漏）；暴击 / 弱点显示 CRITICAL 更大更黄",
    ),
    (
        "combatSfx",
        "打击感 06 分层音效（Layered SFX）",
        "打击感一半在耳朵里：每一下命中三层同时播——低频重击 Thump（50~120Hz 重、闷）+ 中频碎裂 Crack + 高频风声 Swish（快扫 / 风噪）；每层 `pitch_scale = randf_range(0.9, 1.1)`（Web：playbackRate / detune ±10%）每次略不同；可叠放音源连打不吞音、互不打断；缺失时静音降级不报错",
    ),
];

/// 战斗关键词（中文按子串，英文按单词边界）。
const COMBAT_KEYWORDS: &[&str] = &[
    "攻击", "战斗", "打怪", "怪物", "敌人", "精英怪", "受击", "受伤", "伤害", "血量", "命中", "劈砍",
    "挥砍", "挥剑", "射击", "开火", "子弹", "弹幕", "击杀", "暴击", "击退", "连招", "格挡", "闪避",
    "打斗", "对打", "打击感", "砍怪", "挥刀", "塔防", "枪战", "对战", "战斗系统", "打Boss", "Boss战",
    "attack", "enemy", "enemies", "combat", "hitstop", "hit stop", "hit_stop", "damage", "knockback",
    "sword", "slash", "shoot", "bullet", "battle", "fight", "boss", "hp", "hurt", "melee", "crit",
    "critical", "weapon", "swing",
];

fn has_ascii_word(hay: &str, kw: &str) -> bool {
    let bytes = hay.as_bytes();
    let kb = kw.as_bytes();
    if kb.is_empty() {
        return false;
    }
    let mut start = 0usize;
    while let Some(pos) = hay[start..].find(kw) {
        let i = start + pos;
        let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        let after = i + kb.len();
        let after_ok = after >= bytes.len() || !bytes[after].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = i + 1;
    }
    false
}

/// 文本是否涉及战斗（需求 / 玩法描述 / 设计卡）。
pub fn is_combat_text(text: &str) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    for kw in COMBAT_KEYWORDS {
        let k = kw.to_lowercase();
        if k.is_ascii() {
            if has_ascii_word(&lower, &k) {
                return true;
            }
        } else if lower.contains(&k) {
            return true;
        }
    }
    false
}

fn design_card_user_text(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    let Ok(state) = crate::generator::game_design_state(project_dir) else {
        return String::new();
    };
    if state.from_template {
        return String::new();
    }
    // 重算默认模板，逐行剔除与模板相同的行——模板本身含通用「攻击 / 敌人 / 顿帧 / 击退」等字样，不能算战斗内容。
    let template = crate::generator::game_design_template(
        &meta.name,
        &meta.description,
        &meta.frontend,
        &meta.orientation,
        &crate::generator::design_page_names(project_dir),
        &meta.platforms,
        &meta.platform_strategy,
    );
    let norm = |l: &str| l.trim().split_whitespace().collect::<Vec<_>>().join(" ");
    let tpl: std::collections::HashSet<String> = template.lines().map(|l| norm(l)).collect();
    let mut extra = String::new();
    let mut in_auto_section = false;
    for line in state.content.lines() {
        let t = line.trim();
        // 第 9 / 10 / 11 节是自动注入的规范段落（技能 / 姿态 / 战斗打击感 6 层等模板文案），不参与战斗判定；
        // 之后若出现新的自定义章节（## 自定义玩法…）恢复扫描。
        if t.starts_with("## ") {
            in_auto_section = t.starts_with("## 9.") || t.starts_with("## 10.") || t.starts_with("## 11.") || t.contains("（自动注入）");
            continue;
        }
        if in_auto_section {
            continue;
        }
        if t.contains("（必填）") || t.contains("按玩法取舍") || t.contains("动作类项目填写") {
            continue;
        }
        let n = norm(line);
        if n.is_empty() || tpl.contains(&n) {
            continue;
        }
        extra.push_str(line);
        extra.push('\n');
    }
    extra
}

/// 项目是否涉及战斗：描述 / 正式玩法设计卡（剔除模板行）/ 原型 / 前端源码。
pub fn is_combat_project(project_dir: &Path) -> bool {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if is_combat_text(&format!("{} {}\n{}", meta.name, meta.description, meta.platform_strategy)) {
        return true;
    }
    if is_combat_text(&design_card_user_text(project_dir)) {
        return true;
    }
    if let Ok(html) = std::fs::read_to_string(project_dir.join("prototype/index.html")) {
        let clipped: String = html.chars().take(80_000).collect();
        if is_combat_text(&clipped) {
            return true;
        }
    }
    let (code, _files) = crate::game_skill::collect_code_text(project_dir);
    if !code.is_empty() && is_combat_text(&code) {
        return true;
    }
    false
}

/// 6 层一句话清单（Markdown 列表，用于设计卡 / 提示词）。
pub fn layers_markdown_list() -> String {
    COMBAT_LAYERS
        .iter()
        .map(|(id, label, desc)| format!("- **{}**（{}）：{}", label, id, desc))
        .collect::<Vec<_>>()
        .join("\n")
}

fn engine_combat_note(engine: &str) -> &'static str {
    match engine.trim() {
        "godot" => "Godot 4 落地：顿帧 `Engine.time_scale = 0.0` + `await get_tree().create_timer(dur, true, false, true).timeout` 后恢复 1.0；震屏 `Camera2D.offset = Vector2(randf()-0.5, randf()-0.5) * 60.0 * trauma * trauma`（trauma += amount clamp 1、`trauma -= delta * 1.5`）；闪白 `hit_flash.gdshader`（`canvas_item`：`COLOR = vec4(mix(c.rgb, vec3(1.0), flash), c.a)`）+ `create_tween().tween_property(material, \"shader_parameter/flash\", 0.0, 0.12).from(1.0)`；击退 `velocity = dir * 700.0`、`scale = Vector2(1.4, 0.6)` + `create_tween().tween_property(self, \"scale\", Vector2.ONE, 0.28).set_trans(Tween.TRANS_BACK).set_ease(Tween.EASE_OUT)`；粒子 `GPUParticles2D` one_shot + 伤害数字 `pos + Vector2(0, -80)`；音效 `$Thump` / `$Crack` / `$Swish` 三个 `AudioStreamPlayer2D` 同时 `pitch_scale = randf_range(0.9, 1.1); play()`。",
        "phaser" => "Phaser 3 落地：全局 `timeScale` 乘到实体 dt / 物理步进，`setTimeout` 真实时间恢复；`this.cameras.main.setScroll(baseX + ox, baseY + oy)`，`ox/oy = (Math.random()-0.5) * 60 * trauma * trauma`（trauma 累加 clamp 1、`trauma -= dt * 1.5`）；受击 `setTintFill(0xffffff)` 0.12s 后 `clearTint()`；物理 body `setVelocity` / `applyImpulse` 击退 + `setScale(1.4, 0.6)` 后 tween 回 `(1, 1)`；`this.add.particles(x, y, tex, { emitting: false }).explode(18)` + 冲击波环 + `this.add.text` 伤害数字上飘淡出；3 个 Sound 同时 `play()` 并随机 `rate`（或 WebAudio 三层合成）。",
        "three" => "Three.js 落地：实体更新 `dt *= timeScale`（顿帧 0 冻结，`setTimeout` 恢复）；相机基准位置 + trauma² 随机偏移；受击材质 / shader `mix(rgb, vec3(1.0), flash)` 保留 alpha，0.12s 回 0；matter-js / rapier / cannon-es 给速度 / `applyImpulse` + 阻尼击退，`mesh.scale.set(1.4, 0.6, 1)` tween 回 `(1, 1, 1)`；`THREE.Points` / 粒子池一次性爆发 + 冲击波环 + 伤害数字（Sprite / DOM）；WebAudio 三层或 3 音效叠加 + 随机播放速率。",
        "pixi" => "PixiJS 落地：全局 timeScale 冻结实体 dt（真实时间恢复）；世界容器偏移叠加 trauma² 随机抖动；受击 tint 0xffffff / ColorMatrixFilter 0.12s 回退；matter-js 速度 / 冲量击退 + `sprite.scale.set(1.4, 0.6)` 缓动回 `(1, 1)`；ParticleContainer / 自绘粒子 + 伤害文字上飘；WebAudio 三层音效 + 音高随机。",
        "laya" => "LayaAir 落地：timeScale 冻结 + 真实时间恢复；相机偏移 trauma²；受击闪白（滤镜 / 白 tint / 叠加白色精灵保 alpha）0.12s 回退；matter-js 速度击退 + scale 压扁回弹；一次性粒子 + 伤害数字；多音源三层音效 + 随机音高。",
        "talos" => "Talos 落地：在 behaviours 里等价实现 6 层——世界更新 timeScale 冻结 + 真实时间恢复；相机 trauma² 偏移；受击精灵闪白保 alpha 0.12s；沿命中方向速度击退 + squash/stretch 回弹；一次性粒子 + 伤害数字；三层音效叠加 + 随机音高。",
        _ => "Canvas 2D / Web 小游戏落地：实体更新乘全局 timeScale（顿帧 = 0 冻结，setTimeout / performance.now 真实时间恢复）；`ctx.translate` / 相机基址叠加 `(Math.random()-0.5) * 60 * trauma²` 偏移；受击精灵 `source-atop` 叠白或白 tint 0.12s 淡出（保留 alpha）；沿命中方向速度 + 阻尼（物理库冲量）+ `scale(1.4, 0.6)` 缓动回 `(1, 1)`；命中点一次性粒子数组爆发 + 扩散冲击波环 + 伤害数字上飘淡出；WebAudio 三层（低频振荡器 80~140Hz + 中频裂噪声 + 高频风声，音高 / detune 随机 ±10%）或 3 个音效同时 `play()`。",
    }
}

/// 完整 6 层规范提示词块（按引擎给落地要点 + 6 个代码核对项）。
pub fn prompt_block_for_engine(engine: &str) -> String {
    let checks = COMBAT_LAYERS
        .iter()
        .map(|(id, label, _)| format!("{}（{}）", label, id))
        .collect::<Vec<_>>()
        .join("；");
    format!(
        "\n\n---\n{}\n{}\n\n【6 层必须落在同一个命中处理函数里（一次命中 = 6 行调用，例）】\n```gdscript\nfunc _on_hurtbox_hit(dir: Vector2, dmg: int) -> void:\n    hit_stop(0.1)                 # 01 顿帧\n    camera.shake(0.6)             # 02 震屏\n    flash_hit(0.12)               # 03 受击闪白\n    take_hit(dir)                 # 04 击退 + 形变（velocity = dir * 700；scale = (1.4, 0.6) → 弹回）\n    spawn_hit_fx(hit_pos, dmg)    # 05 粒子 + 跳字\n    play_hit_sfx()                # 06 分层音效\n```\n\n【本项目引擎落地要点】{}\n\n【分级调参（轻 / 重有层次，写进玩法设计卡 / 数值卡）】\n- 轻击：顿帧 0.04~0.06s · shake 0.3 · 闪白 0.1s · 击退 350~450 · scale (1.15, 0.88) · 10~14 粒\n- 普攻：顿帧 0.08~0.1s · shake 0.5~0.6 · 闪白 0.1~0.12s · 击退 600~700 · scale (1.4, 0.6) · 16~24 粒\n- 重击：顿帧 0.12~0.15s · shake 0.7~0.8 · 闪白 0.12~0.15s · 击退 900~1100 · scale (1.5, 0.55) · 24~36 粒 + 冲击波\n- 暴击 / 大招：顿帧 0.16~0.22s · shake 0.9~1.0 · 闪白 0.18s + 全屏短闪 · 击退 1200+ / 击飞 · scale (1.6, 0.5) · 36~48 粒 + 大冲击波 + 最重低频\n\n【硬性要求】\n- 6 层全部实现，缺一层不算完成；禁止只写 `hp -= dmg`（没有反馈 = 像砍空气）。\n- 代码动作核对会逐项检查：{}。\n- 产物：命中处理函数里 6 层调用齐全；顿帧用真实时间恢复；震屏 trauma² 且周期性回正；闪白保留 alpha；击退沿命中方向且带阻尼；粒子一次性 + 伤害数字自动销毁；三层音效同时播且音高随机。\n- 完整规范见 Forge 文档 `docs/combat-feel-6-layers.md`（与本段同源）。",
        COMBAT_FEEL_HEADER,
        COMBAT_FEEL_SHORT_RULE,
        engine_combat_note(engine),
        checks,
    )
}

/// 若文本涉及战斗，返回完整 6 层规范提示词块；否则空串（用于对话 / 需求 / 文档提炼 / 兴趣卡 / 造世界）。
pub fn prompt_block_if_combat(text: &str, engine: &str) -> String {
    if !is_combat_text(text) {
        return String::new();
    }
    prompt_block_for_engine(engine)
}

/// 小游戏项目（元数据 + 设计卡 + 原型 + 源码）涉及战斗时注入；非小游戏 / 非战斗返回空串。
pub fn combat_feel_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    if !is_combat_project(project_dir) {
        return String::new();
    }
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    prompt_block_for_engine(engine)
}

/// 设计卡自动注入段落（写进每个小游戏设计卡模板：规范常驻可见）。
pub fn design_card_block(engine: &str) -> String {
    let list = COMBAT_LAYERS
        .iter()
        .map(|(id, label, _)| format!("- **{}**（{}）", label, id))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "## 11. 战斗打击感 6 层规范（涉及战斗时必须全部落地 · 自动注入）\n{}\n{}\n{}\n- [ ] 战斗命中反馈 6 层齐全（顿帧 / 震屏 / 受击闪白 / 击退 + 形变 / 粒子 + 跳字 / 分层音效），在同一个命中处理函数里依次触发；代码核对逐项检查，缺一层不算完成\n\n",
        COMBAT_FEEL_SHORT_RULE,
        list,
        format!("落地要点（{}）：{}", crate::generator::game_engine_label(engine), engine_combat_note(engine)),
    )
}

// ---------------------------------------------------------------------------
// 代码核对（6 层）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CombatCheck {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: String,
    pub hint: String,
}

fn has_any(lower: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| lower.contains(&k.to_lowercase()))
}

fn count_groups(lower: &str, groups: &[&[&str]]) -> usize {
    groups.iter().filter(|keys| has_any(lower, keys)).count()
}

/// 战斗打击感 6 层代码核对（命中处理函数 / 特效 / 音效里逐层找实现证据）。
pub fn code_checks(code: &str, engine: &str) -> Vec<CombatCheck> {
    let lower = code.to_lowercase();
    let mut out = Vec::new();

    // 01 顿帧
    let hitstop_keys = [
        "hitstop", "hit_stop", "hit-stop", "hitpause", "hit_pause", "hit pause", "timescale = 0",
        "timescale=0", "time_scale = 0", "time_scale=0", "time_scale = 0.0", "engine.time_scale",
        "globaltimescale", "timefreeze", "time_freeze", "freeze_time", "freezetime", "顿帧", "停帧", "冻结",
    ];
    let hitstop_ok = has_any(&lower, &hitstop_keys);
    out.push(CombatCheck {
        id: "combatHitStop".into(),
        label: COMBAT_LAYERS[0].1.into(),
        ok: hitstop_ok,
        detail: if hitstop_ok {
            "源码里有顿帧 / 命中冻结逻辑（hitstop / time_scale = 0 等）".into()
        } else {
            "源码里没有顿帧（Hit Stop）：命中瞬间要冻结游戏时间 0.05~0.2s（普攻 0.1s）并用真实时间恢复".into()
        },
        hint: "在命中处理函数里调用 hit_stop(0.1)：Godot `Engine.time_scale = 0.0` + `await get_tree().create_timer(0.1, true, false, true).timeout` 后恢复 1.0；Web 用全局 timeScale = 0 乘到实体 dt，`setTimeout` 真实时间恢复（不卡输入 / UI）。".into(),
    });

    // 02 震屏
    let shake_keys = [
        "trauma", "shake", "camerashake", "camera_shake", "screen_shake", "screenshake", "震屏", "镜头震",
        "镜头抖", "屏幕震",
    ];
    let shake_ok = has_any(&lower, &shake_keys);
    out.push(CombatCheck {
        id: "combatShake".into(),
        label: COMBAT_LAYERS[1].1.into(),
        ok: shake_ok,
        detail: if shake_ok {
            "源码里有震屏逻辑（trauma / shake / camera offset）".into()
        } else {
            "源码里没有震屏（Screen Shake）：命中帧要给相机叠加 trauma² 随机偏移（轻击微颤、重击猛震）".into()
        },
        hint: "命中帧调用 camera.shake(0.6)：`trauma = minf(trauma + amount, 1.0)`，每帧 `trauma = maxf(trauma - delta * 1.5, 0.0)`，`offset = Vector2(randf()-0.5, randf()-0.5) * 60.0 * trauma * trauma` 叠加在相机基准位置（不抖 HUD，结束回正）。".into(),
    });

    // 03 受击闪白
    let flash_keys = [
        "hitflash", "hit_flash", "hit flash", "flash", "shader_parameter/flash", "shaderparameter/flash",
        "闪白", "受击闪白", "settintfill",
    ];
    let flash_ok = has_any(&lower, &flash_keys);
    out.push(CombatCheck {
        id: "combatFlash".into(),
        label: COMBAT_LAYERS[2].1.into(),
        ok: flash_ok,
        detail: if flash_ok {
            "源码里有受击闪白逻辑（flash / shader_parameter/flash / tint）".into()
        } else {
            "源码里没有受击闪白（Hit Flash）：被打中的那一帧受击者要整个变白约 0.1~0.12s 再恢复".into()
        },
        hint: "受击方 shader `COLOR = vec4(mix(c.rgb, vec3(1.0), flash), c.a)`（保留 alpha 轮廓）或叠白色 / 白 tint，tween `flash` 1.0 → 0.0 0.12s；不要刷成不透明矩形、不要长期改材质原色。".into(),
    });

    // 04 击退 + 形变
    let knock_keys = [
        "knockback", "knock_back", "knock-back", "击退", "velocity = dir", "velocity = attackdir",
        "velocity.x = dir", "velocity.x=dir", "applyimpulse", "apply_impulse", "setvelocity", "knockdir",
        "knock_dir",
    ];
    let squash_keys = [
        "squash", "stretch", "压扁", "形变", "挤压", "scale = vector2(1.", "scale.set(", "scale.setall(",
        "scalex = 1.", "scaley = 0.", "scale.x = 1.", "scale.y = 0.", "scaleto(", "tween_scale", "scale tween",
        "enemy.scale", "e.scale", "target.scale", "victim.scale",
    ];
    let knock_ok = has_any(&lower, &knock_keys);
    let squash_ok = has_any(&lower, &squash_keys);
    let knockback_ok = knock_ok && squash_ok;
    out.push(CombatCheck {
        id: "combatKnockback".into(),
        label: COMBAT_LAYERS[3].1.into(),
        ok: knockback_ok,
        detail: if knockback_ok {
            "源码里有击退 + 形变（沿命中方向速度 / 冲量 + 压扁拉伸回弹）".into()
        } else if !knock_ok && !squash_ok {
            "源码里没有击退 + 形变：命中要沿方向给击退速度（如 dir * 700）并先压扁拉伸再弹回".into()
        } else if !knock_ok {
            "源码里有受击形变，但没有沿命中方向的击退（velocity / applyImpulse / 击退速度 + 阻尼）".into()
        } else {
            "源码里有击退，但没有受击形变（squash & stretch：scale = Vector2(1.4, 0.6) → tween 回 (1, 1)）".into()
        },
        hint: "命中帧 `velocity = dir * 700.0`（带阻尼不瞬移）+ `scale = Vector2(1.4, 0.6)` 压扁，`create_tween().tween_property(self, \"scale\", Vector2.ONE, 0.28).set_trans(Tween.TRANS_BACK).set_ease(Tween.EASE_OUT)` 弹回；Web 用物理速度 / 冲量 + scale 缓动回 (1, 1)。".into(),
    });

    // 05 粒子 + 跳字
    let particle_keys = [
        "particle", "particles", "gpuparticles", "sparks", "spark", "粒子", "火花", "shockwave", "冲击波",
        "hitfx", "hit_fx", "impactfx", "spawnhitfx", "burst",
    ];
    let number_keys = [
        "dmg_label", "dmglabel", "damage number", "damagenumber", "floatingtext", "floating_text",
        "floattext", "float_text", "showfloatingtext", "popupdamage", "damage_popup", "dmgpopup", "dmgtext",
        "damagetext", "damage_text", "伤害数字", "跳字", "飘字", "dmg_num", "damage_label", "crittext",
    ];
    let particle_ok = has_any(&lower, &particle_keys);
    let number_ok = has_any(&lower, &number_keys);
    let particles_ok = particle_ok && number_ok;
    out.push(CombatCheck {
        id: "combatParticles".into(),
        label: COMBAT_LAYERS[4].1.into(),
        ok: particles_ok,
        detail: if particles_ok {
            "源码里有命中粒子 + 伤害跳字（一次性火花 / 冲击波 + 伤害数字）".into()
        } else if !particle_ok && !number_ok {
            "源码里没有命中粒子 + 伤害跳字：命中点要生成一次性火花 + 冲击波和伤害数字".into()
        } else if !particle_ok {
            "源码里有伤害跳字，但命中点没有一次性火花 / 冲击波粒子".into()
        } else {
            "源码里有命中粒子，但没有伤害跳字（伤害数字从命中点上方弹出，暴击更大更黄）".into()
        },
        hint: "命中帧 `spawn_hit_fx(hit_pos, dmg)`：一次性 one_shot 火花粒子（GPUParticles2D emitting = true / `add.particles(...).explode(18)`）+ 冲击波环；伤害数字 `pos + Vector2(0, -80)` 上飘淡出自动销毁，暴击 CRITICAL 更大更黄。".into(),
    });

    // 06 分层音效
    let audio_keys = [
        "audiostreamplayer", "audioplayer", "new audio", "audiocontext", "oscillator", "playsfx",
        "playsound", "playhit", "audio.play", "sfx", "sound", "音效",
    ];
    let layer_groups: &[&[&str]] = &[
        &["thump", "低频", "重击音", "bass", "subhit", "hit_low", "lowhit", "low_hit"],
        &["crack", "碎裂", "中频", "snap", "hit_mid", "midtone", "mid_hit"],
        &["swish", "风声", "高频", "whoosh", "hiss", "hit_high", "highhit", "high_hit"],
    ];
    let pitch_keys = [
        "pitch_scale", "pitchscale", "pitch.value", "playbackrate", "detune", "randf_range(0.9",
        "random(0.9", "0.9, 1.1", "0.9,1.1", "0.9~1.1",
    ];
    let audio_ok = has_any(&lower, &audio_keys);
    let mut groups = count_groups(&lower, layer_groups);
    let pitch_ok = has_any(&lower, &pitch_keys);
    let synth_two = audio_ok && lower.contains("oscillator") && (lower.contains("noise") || lower.contains("audiobuffer") || lower.contains("createbuffer"));
    if groups == 0 && synth_two {
        groups = 2;
    }
    let sfx_ok = audio_ok && groups >= 2 && pitch_ok;
    out.push(CombatCheck {
        id: "combatSfx".into(),
        label: COMBAT_LAYERS[5].1.into(),
        ok: sfx_ok,
        detail: if sfx_ok {
            format!("源码里有分层音效（命中音 {} 层叠加{}）", groups.max(1), if pitch_ok { " + 音高随机" } else { "" })
        } else if !audio_ok {
            "源码里没有命中音效：命中帧要同时播放低频重击 + 中频碎裂 + 高频风声三层".into()
        } else if groups < 2 {
            "源码里有音效，但不是分层叠加（需要低频重击 Thump + 中频碎裂 Crack + 高频风声 Swish 三层一起播）".into()
        } else {
            "源码里有分层音效，但没有音高随机（每层 pitch_scale / playbackRate 0.9~1.1，每次略不同）".into()
        },
        hint: "命中帧 `play_hit_sfx()`：`$Thump`（低频重击）+ `$Crack`（中频碎裂）+ `$Swish`（高频风声）三个 AudioStreamPlayer2D 同时 `pitch_scale = randf_range(0.9, 1.1); play()`；Web 用 WebAudio 三层（低频振荡器 + 裂噪声 + 风声，detune 随机 ±10%）或 3 个音效同时 play 并随机 rate；连打不吞音。".into(),
    });

    let _ = engine;
    out
}

/// 规范摘要 JSON（给 UI / 诊断 / 测试）。
pub fn spec_json() -> Value {
    json!({
        "title": "战斗打击感 6 层规范",
        "source": "抖音 @还没醒er《Godot 打击感怎么做？把这一刀拆成 6 层》",
        "doc": "docs/combat-feel-6-layers.md",
        "shortRule": COMBAT_FEEL_SHORT_RULE,
        "layers": COMBAT_LAYERS.iter().map(|(id, label, desc)| json!({ "id": id, "label": label, "rule": desc })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_doc_and_layers_cover_six_layers() {
        for want in [
            "战斗打击感 6 层规范", "顿帧", "震屏", "受击闪白", "击退 + 形变", "粒子 + 跳字", "分层音效",
            "trauma", "hit_flash.gdshader", "pitch_scale", "Vector2(1.4, 0.6)", "create_timer(duration, true, false, true)",
        ] {
            assert!(SPEC_MD.contains(want), "规范文档缺少「{}」", want);
        }
        assert_eq!(COMBAT_LAYERS.len(), 6);
        assert_eq!(COMBAT_LAYERS[0].0, "combatHitStop");
        assert_eq!(COMBAT_LAYERS[5].0, "combatSfx");
        let md = layers_markdown_list();
        for want in ["01 顿帧", "02 震屏", "03 受击闪白", "04 击退 + 形变", "05 粒子 + 跳字", "06 分层音效"] {
            assert!(md.contains(want), "{}", md);
        }
        let j = spec_json();
        assert_eq!(j["layers"].as_array().unwrap().len(), 6);
        assert!(j["shortRule"].as_str().unwrap().contains("缺一层不算完成"));
    }

    #[test]
    fn combat_text_detection_is_reasonable() {
        assert!(is_combat_text("做一个挥剑劈砍史莱姆的动作小游戏"));
        assert!(is_combat_text("塔防：敌人沿路径进攻，炮塔射击"));
        assert!(is_combat_text("boss战要有打击感"));
        assert!(is_combat_text("player can attack enemies with a sword"));
        assert!(!is_combat_text("消消乐：交换相邻水果，三连消除得分"));
        assert!(!is_combat_text("跑酷小游戏：跳跃躲避障碍，吃金币"));
        assert!(!is_combat_text("给小兔子种花的小动画"));
        assert!(!is_combat_text(""));
        // 英文按单词边界：shop / ship 不应命中 hp
        assert!(!is_combat_text("shop ship php"));
    }

    #[test]
    fn prompt_block_contains_all_six_layers_and_engine_notes() {
        let block = prompt_block_for_engine("godot");
        for want in [
            "战斗打击感 6 层规范", "combatHitStop", "combatShake", "combatFlash", "combatKnockback",
            "combatParticles", "combatSfx", "Engine.time_scale = 0.0", "shader_parameter/flash",
            "randf_range(0.9, 1.1)", "缺一层不算完成", "hit_stop(0.1)", "camera.shake(0.6)",
        ] {
            assert!(block.contains(want), "Godot 提示词缺少「{}」", want);
        }
        assert!(block.contains("Phaser") == false);
        for engine in ["phaser", "three", "pixi", "laya", "talos", "canvas"] {
            let b = prompt_block_for_engine(engine);
            assert!(b.contains("06 分层音效") && b.contains("【本项目引擎落地要点】"), "{} 提示词应含 6 层与落地要点", engine);
            assert!(b.contains("combatHitStop") && b.contains("combatSfx"), "{} 提示词应列出核对项", engine);
        }
        assert!(prompt_block_if_combat("消消乐", "phaser").is_empty());
        assert!(prompt_block_if_combat("打怪动作游戏", "phaser").contains("战斗打击感 6 层规范"));
        let card = design_card_block("godot");
        assert!(card.contains("## 11. 战斗打击感 6 层规范") && card.contains("combatHitStop") && card.contains("缺一层不算完成"));
    }

    fn complete_combat_code() -> &'static str {
        r#"
        let timeScale = 1;
        let trauma = 0;
        function hitStop(dur = 0.1) { timeScale = 0; setTimeout(() => { timeScale = 1; }, dur * 1000); }
        function cameraShake(amount) { trauma = Math.min(trauma + amount, 1); }
        function updateShake(dt) {
          trauma = Math.max(trauma - dt * 1.5, 0);
          const s = trauma * trauma;
          camera.offsetX = (Math.random() - 0.5) * 60 * s;
        }
        function hitFlash(enemy) { enemy.flash = 1; createTween(enemy, 'flash', 0, 0.12); }
        function onHurtboxHit(enemy, dir, dmg) {
          hitStop(0.1);
          cameraShake(0.6);
          hitFlash(enemy);
          enemy.velocity = dir * 700;
          enemy.scale.set(1.4, 0.6);
          createTween(enemy.scale, 'one', 1, 0.28);
          spawnHitParticles(hitPos(enemy));
          spawnDamageNumber(str(dmg), hitPos(enemy) + (0, -80));
          playHitSfx();
        }
        const hitSfx = { thump: new Audio('thump.wav'), crack: new Audio('crack.wav'), swish: new Audio('swish.wav') };
        function playHitSfx() { for (const p of [hitSfx.thump, hitSfx.crack, hitSfx.swish]) { p.playbackRate = 0.9 + Math.random() * 0.2; p.play(); } }
        function spawnHitParticles(pos) { spawnParticles(pos, 18); spawnShockwave(pos); }
        "#
    }

    #[test]
    fn code_checks_pass_full_six_layer_code() {
        let checks = code_checks(complete_combat_code(), "phaser");
        assert_eq!(checks.len(), 6);
        assert!(checks.iter().all(|c| c.ok), "{:?}", checks.iter().filter(|c| !c.ok).map(|c| (&c.label, &c.detail)).collect::<Vec<_>>());
        let ids: Vec<&str> = checks.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["combatHitStop", "combatShake", "combatFlash", "combatKnockback", "combatParticles", "combatSfx"]);
    }

    #[test]
    fn code_checks_flag_missing_layers_like_video_baseline() {
        let baseline = "function _on_hurtbox_hit(dir, dmg) { hp -= dmg; // ……然后就没有然后了\n }";
        let checks = code_checks(baseline, "godot");
        assert_eq!(checks.iter().filter(|c| !c.ok).count(), 6, "{:?}", checks);
        // 只漏一层（有击退没形变）也要报
        let no_squash = complete_combat_code().replace("enemy.scale.set(1.4, 0.6);", "").replace("createTween(enemy.scale, 'one', 1, 0.28);", "");
        let cs = code_checks(&no_squash, "phaser");
        let kb = cs.iter().find(|c| c.id == "combatKnockback").unwrap();
        assert!(!kb.ok && kb.detail.contains("形变"), "{}", kb.detail);
        // 只有单个音效、没有分层 → 报
        let one_sfx = complete_combat_code().replace("hitSfx.crack, hitSfx.swish", "").replace("crack: new Audio('crack.wav'), swish: new Audio('swish.wav')", "");
        let cs2 = code_checks(&one_sfx, "phaser");
        assert!(!cs2.iter().find(|c| c.id == "combatSfx").unwrap().ok);
    }

    fn tmp_game(root: &Path, name: &str, desc: &str) -> std::path::PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join(".forge")).unwrap();
        std::fs::create_dir_all(dir.join("frontend/src")).unwrap();
        std::fs::write(
            dir.join(".forge/project.json"),
            serde_json::json!({"name": name, "kind": "minigame", "frontend": "phaser", "orientation": "landscape", "description": desc}).to_string(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn code_action_report_adds_six_combat_checks_only_for_combat_projects() {
        let root = std::env::temp_dir().join(format!("forge-combat-report-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        // 战斗项目：缺 6 层 → 报告缺失里出现 6 个打击感核对项
        let combat = tmp_game(&root, "sword", "横版动作：挥剑劈砍怪物，打 Boss");
        std::fs::write(
            combat.join("frontend/src/main.ts"),
            "function onHurtboxHit(enemy, dir, dmg) { enemy.hp -= dmg; }
",
        )
        .unwrap();
        let r = crate::game_skill::code_action_report(&combat);
        let ids: Vec<&str> = r.checks.iter().map(|c| c.id.as_str()).collect();
        for id in ["combatHitStop", "combatShake", "combatFlash", "combatKnockback", "combatParticles", "combatSfx"] {
            assert!(ids.contains(&id), "战斗项目核对应包含 {}: {:?}", id, ids);
            assert!(
                r.missing.iter().any(|m| m.contains("打击感")),
                "缺失项应包含打击感: {:?}",
                r.missing
            );
        }
        assert_eq!(r.checks.iter().filter(|c| c.id.starts_with("combat")).count(), 6);
        // 补齐 6 层后 6 项核对全部通过
        let complete = format!(
            "const enemy = {{}};\nlet trauma = 0;\nlet timeScale = 1;\n{}\nfunction onHurtboxHit(enemy, dir, dmg) {{}}\n",
            complete_combat_code()
        );
        std::fs::write(combat.join("frontend/src/main.ts"), complete).unwrap();
        let r2 = crate::game_skill::code_action_report(&combat);
        let combat_checks: Vec<_> = r2.checks.iter().filter(|c| c.id.starts_with("combat")).collect();
        assert_eq!(combat_checks.len(), 6);
        assert!(combat_checks.iter().all(|c| c.ok), "{:?}", combat_checks.iter().filter(|c| !c.ok).map(|c| (&c.label, &c.detail)).collect::<Vec<_>>());
        // 非战斗项目：不追加 6 个打击感核对
        let casual = tmp_game(&root, "match3b", "竖屏消消乐：交换相邻水果三连消除");
        std::fs::write(casual.join("frontend/src/main.ts"), "function swap(a, b) { return [b, a]; }\n").unwrap();
        let r3 = crate::game_skill::code_action_report(&casual);
        assert!(r3.checks.iter().all(|c| !c.id.starts_with("combat")), "{:?}", r3.checks.iter().map(|c| c.id.clone()).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prompts_and_design_card_inject_six_layers_for_combat_only() {
        let root = std::env::temp_dir().join(format!("forge-combat-prompt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let combat = tmp_game(&root, "dungeon2", "动作冒险：挥剑劈砍史莱姆");
        // 设计卡模板本身含第 11 节规范；提示词（game_design_prompt_block）注入完整 6 层规范
        let template = crate::generator::game_design_template("dungeon2", "动作冒险：挥剑劈砍史莱姆", "phaser", "landscape", &[], &[], "");
        assert!(template.contains("## 11. 战斗打击感 6 层规范"), "设计卡模板应包含第 11 节 6 层规范");
        assert!(template.contains("缺一层不算完成"));
        let block = crate::generator::game_design_prompt_block(&combat);
        for want in ["战斗打击感 6 层规范", "combatHitStop", "combatShake", "combatFlash", "combatKnockback", "combatParticles", "combatSfx"] {
            assert!(block.contains(want), "game_design_prompt_block 应注入 6 层规范（缺 {}）", want);
        }
        // 非战斗小游戏不注入完整规范块（只保留设计卡模板自身）
        let casual = tmp_game(&root, "casual2", "休闲：点击泡泡得分");
        let block2 = crate::generator::game_design_prompt_block(&casual);
        assert!(!block2.contains("【战斗打击感 6 层规范（硬性"), "非战斗小游戏不应注入完整 6 层规范块");
        // 兴趣卡 / 造世界：需求涉及战斗时注入
        let tmp = root.join("card");
        std::fs::create_dir_all(&tmp).unwrap();
        let p1 = crate::interest_card::build_chat_prompt("skill.md", "做一个挥剑打怪的战斗兴趣卡小游戏", "新建兴趣卡", &tmp, "");
        assert!(p1.contains("战斗打击感 6 层规范") && p1.contains("combatHitStop"), "兴趣卡战斗需求应注入 6 层规范");
        let p2 = crate::interest_card::build_chat_prompt("skill.md", "做一个消消乐兴趣卡", "新建兴趣卡", &tmp, "");
        assert!(!p2.contains("【战斗打击感 6 层规范（硬性"), "兴趣卡非战斗需求不应注入");
        let w1 = crate::world_creator::build_chat_prompt("/bin/douyin-world", "/skills/douyin-game-creator/SKILL.md", "用造世界做一个打怪挥剑冒险小游戏", "新建造世界作品", &tmp);
        assert!(w1.contains("战斗打击感 6 层规范") && w1.contains("combatSfx"), "造世界战斗需求应注入 6 层规范");
        let w2 = crate::world_creator::build_chat_prompt("/bin/douyin-world", "/skills/douyin-game-creator/SKILL.md", "做个森林散步解压世界", "新建造世界作品", &tmp);
        assert!(!w2.contains("【战斗打击感 6 层规范（硬性"), "造世界非战斗需求不应注入");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn combat_project_detection_ignores_generic_template_but_catches_real_combat() {
        let root = std::env::temp_dir().join(format!("forge-combat-detect-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        // 1) 非战斗（消消乐）：默认设计卡模板含通用「攻击 / 敌人」字样，但不应误判
        let casual = tmp_game(&root, "match3", "竖屏消消乐：交换相邻水果三连消除得分");
        let gen = crate::generator::game_design_template(
            "match3", "竖屏消消乐：交换相邻水果三连消除得分", "phaser", "landscape", &[], &[], "",
        );
        std::fs::write(casual.join(".forge/game-design.md"), gen).unwrap();
        std::fs::write(casual.join("frontend/src/main.ts"), "function swap(a, b) { return [b, a]; } // match three\n").unwrap();
        assert!(!is_combat_project(&casual), "消消乐不应被识别为战斗项目");
        assert!(combat_feel_prompt_block(&casual).is_empty());
        // 2) 战斗项目：描述即战斗
        let combat = tmp_game(&root, "dungeon", "横版动作：挥剑劈砍史莱姆，打 Boss");
        assert!(is_combat_project(&combat));
        assert!(combat_feel_prompt_block(&combat).contains("战斗打击感 6 层规范"));
        // 3) 描述中性，但在设计卡里写了战斗内容（非模板行）→ 识别
        let neutral = tmp_game(&root, "adventure", "休闲冒险");
        let mut design = crate::generator::game_design_template("adventure", "休闲冒险", "phaser", "landscape", &[], &[], "");
        design.push_str("\n## 自定义玩法\n- 主角拿木剑劈砍小怪，被打中会掉血\n");
        std::fs::write(neutral.join(".forge/game-design.md"), design).unwrap();
        assert!(is_combat_project(&neutral));
        // 4) 描述中性、无设计卡，但源码里有战斗逻辑 → 识别
        let code_only = tmp_game(&root, "arena", "休闲竞技");
        std::fs::write(code_only.join("frontend/src/main.ts"), "function attack(enemy) { enemy.hp -= 10; spawnHitFx(enemy); }\n").unwrap();
        assert!(is_combat_project(&code_only));
        // 5) 非小游戏：不注入
        let pc = root.join("web");
        std::fs::create_dir_all(pc.join(".forge")).unwrap();
        std::fs::write(pc.join(".forge/project.json"), r#"{"name":"web","kind":"pc","frontend":"react"}"#).unwrap();
        assert!(combat_feel_prompt_block(&pc).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
