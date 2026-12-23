// v2.33.141：小游戏专项检查 / 产物证据 / 类型玩法指南回归（纯 Node：node tests/game-special.test.js）。
// 覆盖：状态归一（7 项专项检查 + 3 类证据）、汇总与未完成 id、提示词预览兜底、
// 未完成项回填提示词、以及前后端源码守卫（命令注册 / 流程条 / 冒烟桩 / 样式）。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  SPECIAL_CHECK_IDS,
  SPECIAL_EVIDENCE_IDS,
  buildSpecialBackfillPrompt,
  buildSpecialPromptPreview,
  normalizeGameSpecialState,
  normalizeSpecialCheck,
  normalizeSpecialStatus,
  specialCheckStatusLabel,
  specialEvidenceStatusLabel,
  summarizeGameSpecial,
} from "../src/game-special.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const specialRs = readFileSync(new URL("src-tauri/src/game_special.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const generator = readFileSync(new URL("src-tauri/src/generator.rs", root), "utf8");
const checklistJs = readFileSync(new URL("src/acceptance-checklist.js", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 归一与状态标签
assert.deepEqual([...SPECIAL_CHECK_IDS], ["coreLoop", "difficultyCurve", "failRestart", "firstRunGuide", "saveRestore", "renderQuality", "skillMechanism"]);
assert.deepEqual([...SPECIAL_EVIDENCE_IDS], ["playthrough", "performance", "restart"]);
assert.equal(normalizeSpecialStatus("通过"), "pass");
assert.equal(normalizeSpecialStatus("未通过"), "fail");
assert.equal(normalizeSpecialStatus("pending"), "pending");
assert.equal(specialCheckStatusLabel("pass"), "通过");
assert.equal(specialCheckStatusLabel("fail"), "未通过");
assert.equal(specialCheckStatusLabel("pending"), "待验收");
assert.equal(specialEvidenceStatusLabel("pass"), "已提供");
assert.equal(specialEvidenceStatusLabel("fail"), "缺失");
const check = normalizeSpecialCheck({ id: "coreLoop", label: "核心循环", status: "通过" });
assert.equal(check.done, true);
assert.equal(check.status, "pass");

// 2) 完整状态归一：7 项检查 + 3 类证据 + 类型指南
const raw = {
  project: "/Users/demo/Projects/shop",
  genre: "tower_defense",
  genreLabel: "塔防",
  genres: [{ id: "casual", label: "休闲" }, { id: "tower_defense", label: "塔防" }],
  checks: [
    { id: "coreLoop", label: "核心循环", expected: "完整走通", hint: "跑一遍", status: "pass", done: true },
    { id: "difficultyCurve", label: "关卡与难度曲线", expected: "逐波递增", hint: "试 3 波", status: "fail", note: "第 3 波太难" },
    { id: "failRestart", label: "失败与重开", expected: "重开重置", hint: "触发失败", status: "pending" },
    { id: "firstRunGuide", label: "首局引导", expected: "30 秒引导", hint: "清存档", status: "pass", done: true },
    { id: "saveRestore", label: "存档与恢复", expected: "可恢复", hint: "刷新页面", status: "pending" },
    { id: "renderQuality", label: "渲染与画质", expected: "AAA 渲染管线", hint: "对照渲染清单", status: "fail", note: "没有阴影" },
    { id: "skillMechanism", label: "技能机制与英雄动作", expected: "前摇→命中→收招", hint: "逐帧检查", status: "pending" },
  ],
  evidence: [
    { id: "playthrough", label: "通关验证截图或录屏", hint: "h", status: "pass", path: ".forge/evidence/win.png", absPath: "/tmp/win.png", exists: true, detail: "自动识别通关截图 / 录屏：.forge/evidence/win.png" },
    { id: "performance", label: "性能数据", hint: "h", status: "fail", detail: "尚未发现性能数据" },
    { id: "restart", label: "失败与重开流程验证", hint: "h", status: "fail", detail: "尚未发现失败重开验证" },
  ],
  guide: {
    id: "tower_defense",
    label: "塔防",
    checklist: ["出怪路线与波次表清晰", "炮塔有明确差异"],
    pitfalls: ["波次写死在代码里", "漏怪后不及时结算"],
    promptTemplate: "按塔防小游戏实现：波次读取数值卡…",
  },
  updatedAt: "2026-12-21 12:00:00",
};
const st = normalizeGameSpecialState(raw);
assert.equal(st.total, 7);
assert.equal(st.passCount, 2);
assert.equal(st.failCount, 2);
assert.equal(st.pendingCount, 3);
assert.equal(st.evidenceTotal, 3);
assert.equal(st.evidencePass, 1);
assert.equal(st.allDone, false);
assert.equal(st.checks.find((c) => c.id === "difficultyCurve").note, "第 3 波太难");
assert.equal(st.evidence.find((e) => e.id === "playthrough").absPath, "/tmp/win.png");
assert.equal(st.guide.pitfalls.length, 2);
assert.equal(st.genres.length, 2);

// 3) 汇总：未完成项与回填 id
const summary = summarizeGameSpecial(st);
assert.equal(summary.remaining, 7, "5 项检查 + 2 类证据未完成");
assert.deepEqual(summary.failedIds, ["difficultyCurve", "failRestart", "saveRestore", "renderQuality", "skillMechanism", "performance", "restart"]);
assert.deepEqual(summary.failedChecks.map((c) => c.id), ["difficultyCurve", "failRestart", "saveRestore", "renderQuality", "skillMechanism"]);
assert.deepEqual(summary.missingEvidence.map((e) => e.id), ["performance", "restart"]);
assert.equal(summary.allDone, false);

// 4) 提示词预览兜底（不带 promptPreview 时本地生成）
const preview = buildSpecialPromptPreview(raw);
for (const want of ["小游戏专项检查", "塔防", "专项检查：2/7", "产物证据：1/3", "玩法设计检查清单", "常见坑", "提示词模板", "硬性要求"]) {
  assert.ok(preview.includes(want), `提示词预览缺少「${want}」: ${preview}`);
}
const customPreview = buildSpecialPromptPreview({ ...raw, promptPreview: "后端生成的预览" });
assert.equal(customPreview, "后端生成的预览");

// 5) 未完成项回填提示词：只回填未完成项，带期望 / 常见坑 / 本机约束
const prompt = buildSpecialBackfillPrompt(raw, { projectName: "塔防示例" });
assert.ok(prompt.includes("未完成项回填"));
assert.ok(prompt.includes("塔防示例"));
assert.ok(prompt.includes("塔防"));
assert.ok(prompt.includes("关卡与难度曲线") && prompt.includes("第 3 波太难"));
assert.ok(prompt.includes("性能数据") && prompt.includes("失败与重开流程验证"));
assert.ok(prompt.includes("波次写死在代码里"));
assert.ok(prompt.includes("不上传"));
assert.ok(!prompt.includes("[专项检查 · 通过] 核心循环"), "已通过项不应回填");
// 指定 id 只回填指定项
const one = buildSpecialBackfillPrompt(raw, { projectName: "塔防示例", ids: ["performance"] });
assert.ok(one.includes("性能数据"));
assert.ok(!one.includes("关卡与难度曲线") && !one.includes("失败与重开流程验证"));
// 全部完成时抛错
const allDone = normalizeGameSpecialState({
  ...raw,
  checks: raw.checks.map((c) => ({ ...c, status: "pass", done: true })),
  evidence: raw.evidence.map((e) => ({ ...e, status: "pass" })),
});
assert.equal(summarizeGameSpecial(allDone).allDone, true);
assert.throws(() => buildSpecialBackfillPrompt(allDone, {}), /没有未通过/);

// 6) 源码守卫：模块 / 页签 / 分屏 / 转义 / 命令 / 注册 / 注入 / 样式 / 冒烟桩
for (const token of [
  'from "./game-special.js"',
  'data-tab="special"',
  'S.tab === "special"',
  "function renderGameSpecial",
  "function loadGameSpecial",
  "function gameSpecialBackfill",
  "function gsChecksHtml",
  "function gsEvidenceHtml",
  "function gsGuideHtml",
  'invoke("game_special_read"',
  'invoke("game_special_mark"',
  'invoke("game_special_attach_evidence"',
  'invoke("game_special_set_genre"',
  'invoke("game_special_fail_prompt"',
  "esc(c.label)",
  "esc(c.expected)",
  "esc(e.detail || e.hint)",
  "esc(e.path)",
  "esc(t)",
  "gsFlowSlot",
  "gs-split",
  "gsChecks",
  "gsEvidence",
  "gsGuide",
  "gsPreview",
  "gb-flow-checks",
  "gb-flow-check",
  "小游戏专项检查只用于小游戏项目",
  "amSpecialEvidenceHtml",
  "AQ_TOOLS",
  'key: "minigame"',
  "checklistFillChatPrompt",
]) {
  assert.ok(main.includes(token), `main.js 缺少 ${token}`);
}
for (const token of [".gs-split", ".gs-checks", ".gs-check", ".gs-evidence-item", ".gs-guide", ".gs-preview", ".am-special-section", ".gb-flow-checks", ".gb-flow-check"]) {
  assert.ok(css.includes(token), `styles.css 缺少 ${token}`);
}
for (const token of [
  "GAME_SPECIAL_REL",
  "pub fn game_special_state",
  "pub fn mark_check",
  "pub fn attach_evidence",
  "pub fn set_genre",
  "pub fn fail_prompt",
  "pub fn game_special_prompt_block",
  "pub fn detect_genre",
  "pub fn genre_markdown_block",
  "pub fn write_default_special",
  "CHECK_DEFS",
  "EVIDENCE_DEFS",
  "核心循环",
  "关卡与难度曲线",
  "失败与重开",
  "首局引导",
  "存档与恢复",
  "渲染与画质",
  "renderQuality",
  "技能机制与英雄动作",
  "skillMechanism",
  "通关验证截图或录屏",
  "性能数据",
  "失败与重开流程验证",
  "塔防",
  "放置 / 挂机",
  "常见坑",
  "提示词模板",
  "仅用于小游戏",
  "#[test]",
]) {
  assert.ok(specialRs.includes(token), `game_special.rs 缺少 ${token}`);
}
const skillRs = readFileSync(new URL("src-tauri/src/game_skill.rs", root), "utf8");
for (const token of [
  "pub const SKILL_MECHANISM_PROMPT",
  "pub const SKILL_CHECK_DEF",
  "pub fn skill_markdown_block",
  "pub fn skill_mechanism_prompt_block",
  "pub fn spritesheet_fullbleed_issues",
  "前摇 → 命中 → 收招",
  "整张精灵图铺满",
  "hitstop",
  "AnimationMixer",
]) {
  assert.ok(skillRs.includes(token), `game_skill.rs 缺少 ${token}`);
}
assert.ok(specialRs.includes("game_skill::SKILL_CHECK_DEF"), "专项检查应包含技能机制");
assert.ok(generator.includes("skill_mechanism_prompt_block"), "game_design_prompt_block 应注入技能机制");
assert.ok(generator.includes("skill_markdown_block"), "玩法设计卡应写入技能机制段");
assert.ok(smoke.includes("技能机制与英雄动作"), "冒烟应覆盖技能机制专项检查");
for (const token of [
  "game_special_read",
  "game_special_mark",
  "game_special_attach_evidence",
  "game_special_set_genre",
  "game_special_fail_prompt",
]) {
  assert.ok(commands.includes(`pub async fn ${token}`), `commands.rs 缺少 ${token}`);
  assert.ok(commands.includes("spawn_blocking"), "命令必须 async + spawn_blocking");
  assert.ok(lib.includes(`commands::${token}`), `lib.rs 未注册 ${token}`);
  assert.ok(smoke.includes(`case "${token}"`), `ui_smoke.py 缺少 ${token} 桩`);
}
assert.ok(lib.includes("mod game_special;"), "lib.rs 缺少 mod game_special");
assert.ok(generator.includes("write_default_special"), "新建小游戏应落默认专项检查");
assert.ok(generator.includes("game_special_prompt_block"), "game_design_prompt_block 应注入专项检查");
assert.ok(generator.includes("genre_markdown_block"), "设计卡模板应自动注入类型检查清单");
for (const token of ["gameplay", "controls", "adapt", "performance", "render", "save", "MINIGAME_CHECKLIST_DEFS", "可玩性", "触控与键鼠操作", "分辨率适配", "帧率与加载时长", "渲染与画质", "重开与存档"]) {
  assert.ok(checklistJs.includes(token), `acceptance-checklist.js 缺少 ${token}`);
}

console.log("game-special: 专项检查 / 证据 / 类型指南 / 回填提示词 / 源码守卫 通过");
