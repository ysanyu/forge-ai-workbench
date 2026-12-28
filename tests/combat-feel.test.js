// 战斗打击感 6 层规范 · 回归（node tests/combat-feel.test.js）
// 覆盖：规范文档内容、Rust 模块 / 提示词注入点 / 代码核对接入 / 设计卡模板 / 冒烟桩与断言同步。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const doc = readFileSync(new URL("docs/combat-feel-6-layers.md", root), "utf8");
const rs = readFileSync(new URL("src-tauri/src/combat_feel.rs", root), "utf8");
const gen = readFileSync(new URL("src-tauri/src/generator.rs", root), "utf8");
const skill = readFileSync(new URL("src-tauri/src/game_skill.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const ic = readFileSync(new URL("src-tauri/src/interest_card.rs", root), "utf8");
const wc = readFileSync(new URL("src-tauri/src/world_creator.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 规范文档：6 层 + 关键参数 / 参考实现
for (const want of [
  "战斗打击感 6 层规范", "01 顿帧（Hit Stop）", "02 震屏（Screen Shake）", "03 受击闪白（Hit Flash）",
  "04 击退 + 形变（Knockback & Squash）", "05 粒子 + 跳字（Particles & Numbers）", "06 分层音效（Layered SFX）",
  "6 层效果 = 6 行调用", "Engine.time_scale = 0.0", "create_timer(duration, true, false, true)",
  "trauma = maxf(trauma - delta * 1.5, 0.0)", "var s := trauma * trauma", "hit_flash.gdshader",
  "COLOR = vec4(mix(c.rgb, vec3(1.0), flash), c.a)", "velocity = dir * 700.0", "scale = Vector2(1.4, 0.6)",
  "GPUParticles2D", "dmg_label", "Thump", "Crack", "Swish", "pitch_scale = randf_range(0.9, 1.1)",
  "缺一层不算完成", "combatHitStop", "combatSfx",
]) {
  assert.ok(doc.includes(want), `规范文档缺少「${want}」`);
}
assert.ok(doc.includes("所有涉及战斗的项目与工具"), "规范需写明适用范围（所有涉及战斗的项目与工具）");
assert.ok(doc.includes("非战斗项目"), "规范需说明非战斗项目不强行套用");

// 2) Rust combat_feel 模块
assert.ok(lib.includes("mod combat_feel;"), "lib.rs 未注册 combat_feel 模块");
for (const want of [
  'include_str!("../../docs/combat-feel-6-layers.md")', "COMBAT_FEEL_SHORT_RULE", "缺一层不算完成",
  "pub fn is_combat_text(", "pub fn is_combat_project(", "pub fn prompt_block_for_engine(",
  "pub fn prompt_block_if_combat(", "pub fn combat_feel_prompt_block(", "pub fn design_card_block(",
  "pub fn code_checks(", "pub fn spec_json(",
]) {
  assert.ok(rs.includes(want), `combat_feel.rs 缺少 ${want}`);
}
for (const id of ["combatHitStop", "combatShake", "combatFlash", "combatKnockback", "combatParticles", "combatSfx"]) {
  assert.ok(rs.includes(`"${id}"`), `combat_feel.rs 缺少核对项 ${id}`);
}
for (const label of ["打击感 01 顿帧（Hit Stop）", "打击感 02 震屏（Screen Shake）", "打击感 03 受击闪白（Hit Flash）", "打击感 04 击退 + 形变（Knockback & Squash）", "打击感 05 粒子 + 跳字（Particles & Numbers）", "打击感 06 分层音效（Layered SFX）"]) {
  assert.ok(rs.includes(label), `combat_feel.rs 缺少层名 ${label}`);
}
// 英文关键词按单词边界，避免 shop / ship 误判 hp
assert.ok(rs.includes("fn has_ascii_word("), "is_combat_text 应对英文短词做单词边界判断");

// 3) 注入点：小游戏提示词 / 对话 / 一条龙 / 文档提炼 / 兴趣卡 / 造世界 / 设计卡模板 / 代码核对
assert.ok(gen.includes("combat_feel::combat_feel_prompt_block(project_dir)"), "generator::game_design_prompt_block 应注入 6 层规范");
assert.ok(skill.includes("crate::combat_feel::design_card_block(engine)"), "skill_markdown_block（设计卡模板）应含第 11 节 6 层规范");
assert.ok(skill.includes("crate::combat_feel::code_checks(&code, engine)"), "code_action_report 应追加 6 层代码核对");
assert.ok(skill.includes("crate::combat_feel::is_combat_project(project_dir)"), "code_action_report 应按战斗项目启用核对");
assert.ok(skill.includes("战斗打击感 6 层规范 · 涉及战斗时全部落地"), "RUNTIME_CODE_REQUIREMENTS 需写明 6 层强制");
assert.ok((commands.match(/combat_feel::prompt_block_if_combat/g) || []).length >= 3, "commands.rs 对话 / 文档提炼 / 一条龙设计卡都应注入 6 层规范");
assert.ok(commands.includes("game_design.push_str(&crate::combat_feel::prompt_block_if_combat(&prompt"), "小游戏对话提示词应按本次需求注入 6 层");
assert.ok(ic.includes('combat_feel::prompt_block_if_combat(&combat_text, "canvas")'), "兴趣卡聊天应注入 6 层规范");
assert.ok(wc.includes("combat_feel::prompt_block_if_combat(request"), "造世界聊天应注入 6 层规范");

// 4) 冒烟：桩与断言都追加 6 个打击感核对标签
for (const label of ["打击感 01 顿帧（Hit Stop）", "打击感 02 震屏（Screen Shake）", "打击感 03 受击闪白（Hit Flash）", "打击感 04 击退 + 形变（Knockback & Squash）", "打击感 05 粒子 + 跳字（Particles & Numbers）", "打击感 06 分层音效（Layered SFX）"]) {
  assert.ok((smoke.match(new RegExp(label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "g")) || []).length >= 2, `冒烟桩与断言都应包含「${label}」`);
}
for (const id of ["combatHitStop", "combatShake", "combatFlash", "combatKnockback", "combatParticles", "combatSfx"]) {
  assert.ok(smoke.includes(`"${id}"`), `冒烟桩缺少 ${id}`);
}

console.log("combat-feel tests passed");
