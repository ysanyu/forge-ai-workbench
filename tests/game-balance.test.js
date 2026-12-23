// v2.33.136：小游戏数值卡 + 流程条回归（纯 Node：node tests/game-balance.test.js）。
// 覆盖数值校验口径（空 key / 重复 key / 非数字 / 上下限倒置 / 越界 / 提醒）、
// 状态归一、分组、提示词预览、小游戏流程归一与前后端源码守卫。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  BALANCE_CATEGORIES,
  MAX_BALANCE_NOTES,
  balanceCategoryLabel,
  balanceParamPayload,
  buildBalancePromptPreview,
  formatBalanceNumber,
  gameFlowSummary,
  groupBalanceParams,
  makeEmptyBalanceParam,
  nextFlowStep,
  normalizeBalanceCategory,
  normalizeBalanceParam,
  normalizeBalanceState,
  normalizeGameFlow,
  parseBalanceNumber,
  validateBalanceParams,
} from "../src/game-balance.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const balanceRs = readFileSync(new URL("src-tauri/src/game_balance.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const generator = readFileSync(new URL("src-tauri/src/generator.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 基础归一 / 分组 / 格式化 / 解析
assert.equal(normalizeBalanceCategory("玩家"), "player");
assert.equal(normalizeBalanceCategory("Enemy"), "enemy");
assert.equal(normalizeBalanceCategory("score"), "economy");
assert.equal(normalizeBalanceCategory("未知分组"), "other");
assert.equal(balanceCategoryLabel("player"), "玩家");
assert.equal(balanceCategoryLabel("economy"), "得分与经济");
assert.equal(BALANCE_CATEGORIES.length, 5);
assert.equal(parseBalanceNumber("3.5"), 3.5);
assert.ok(Number.isNaN(parseBalanceNumber("")));
assert.ok(Number.isNaN(parseBalanceNumber("abc")));
assert.equal(formatBalanceNumber(3), "3");
assert.equal(formatBalanceNumber(0.15000000000000002), "0.15");
assert.equal(formatBalanceNumber(NaN), "—");
const p = normalizeBalanceParam({ category: "玩家", key: " player.maxHp ", label: "初始生命", value: "3", min: "1", max: "99" });
assert.equal(p.category, "player");
assert.equal(p.value, 3);
assert.equal(p.min, 1);
const empty = makeEmptyBalanceParam("enemy");
assert.equal(empty.category, "enemy");
assert.equal(empty.key, "");
assert.equal(empty.min, null);
const payload = balanceParamPayload({ category: "玩家", key: " player.hp ", label: " 生命 ", value: 3, min: null, max: 9, note: " x " });
assert.deepEqual(payload, { category: "player", key: "player.hp", label: "生命", value: 3, unit: "", min: null, max: 9, note: "x" });

// 2) 校验口径与 Rust 对齐：合法模板通过
const good = [
  { category: "player", key: "player.maxHp", label: "初始生命", value: 3, unit: "点", min: 1, max: 99, note: "" },
  { category: "enemy", key: "enemy.hp", label: "敌人生命", value: 30, unit: "点", min: 1, max: 9999, note: "" },
];
const okv = validateBalanceParams(good, "成长公式");
assert.equal(okv.ok, true);
assert.equal(okv.errorCount, 0);
assert.equal(okv.issues.length, 0);

// 3) 错误：空 key / 空名称 / 空格 key / 重复 key / 非数字 / 上下限倒置 / 越界
const bad = [
  { category: "player", key: "", label: "", value: 3, min: 1, max: 9 },
  { category: "player", key: "player.hp", label: "生命", value: 20, min: 1, max: 9 },
  { category: "enemy", key: "PLAYER.HP", label: "生命", value: NaN, min: 10, max: 1 },
  { category: "level", key: "bad key", label: "带空格", value: 1, min: null, max: null },
  { category: "level", key: "level.Upper", label: "带空格", value: 1, min: null, max: null },
];
const v = validateBalanceParams(bad, "");
assert.equal(v.ok, false);
const msgs = v.issues.map((i) => `${i.level}:${i.message}`);
assert.ok(msgs.some((m) => m.startsWith("error:参数 key 不能为空")), msgs.join("\n"));
assert.ok(msgs.some((m) => m.startsWith("error:参数名称不能为空")), msgs.join("\n"));
assert.ok(msgs.some((m) => m.includes("当前值 20 大于上限 9")), msgs.join("\n"));
assert.ok(msgs.some((m) => m.includes("数值必须是有效数字")), msgs.join("\n"));
assert.ok(msgs.some((m) => m.includes("下限 10 大于上限 1")), msgs.join("\n"));
assert.ok(msgs.some((m) => m.includes("参数 key 不能包含空格")), msgs.join("\n"));
assert.ok(msgs.some((m) => m.includes("重复")), msgs.join("\n"));
assert.ok(msgs.some((m) => m.includes("同名参数") && m.startsWith("warn:")), msgs.join("\n"));
assert.ok(msgs.some((m) => m.includes("建议只用小写英文")), msgs.join("\n"));
assert.ok(v.issues.every((it) => Number.isInteger(it.index) && it.index >= 0));
// 越界 / 下限为 NaN
const boundBad = validateBalanceParams(
  [{ category: "economy", key: "drop.chance", label: "掉落", value: 2, min: 0, max: 1, unit: "", note: "" }],
  ""
);
assert.ok(boundBad.issues.some((it) => it.message.includes("大于上限 1")));
const nanBound = validateBalanceParams(
  [{ category: "economy", key: "drop.chance", label: "掉落", value: 0.5, min: NaN, max: 1, unit: "", note: "" }],
  ""
);
assert.ok(nanBound.issues.some((it) => it.message.includes("下限必须是有效数字")));
// 说明过长
const longNotes = validateBalanceParams(good, "长".repeat(MAX_BALANCE_NOTES + 1));
assert.ok(longNotes.issues.some((it) => it.index === -1 && it.message.includes("数值说明太长")));
// 跨参数提醒：难度系数不大于 1 / 成本成长低于产出成长 / 掉落为 0 / 波次非整数
const cross = validateBalanceParams(
  [
    { category: "level", key: "level.difficultyStep", label: "难度成长", value: 1, unit: "倍", min: 1, max: 3, note: "" },
    { category: "level", key: "level.totalWaves", label: "波次总数", value: 3.5, unit: "波", min: 1, max: 200, note: "" },
    { category: "economy", key: "economy.outputGrowth", label: "产出成长", value: 1.5, unit: "倍", min: 1, max: 3, note: "" },
    { category: "economy", key: "cost.upgradeGrowth", label: "成本成长", value: 1.2, unit: "倍", min: 1, max: 5, note: "" },
    { category: "economy", key: "drop.chance", label: "掉落概率", value: 0, unit: "", min: 0, max: 1, note: "" },
  ],
  ""
);
assert.equal(cross.ok, true, "跨参数问题只应是提醒，不阻断保存");
const crossMsgs = cross.issues.map((i) => `${i.level}:${i.message}`);
assert.ok(crossMsgs.some((m) => m.startsWith("warn:") && m.includes("不大于 1")), crossMsgs.join("\n"));
assert.ok(crossMsgs.some((m) => m.startsWith("warn:") && m.includes("不是整数")), crossMsgs.join("\n"));
assert.ok(crossMsgs.some((m) => m.startsWith("warn:") && m.includes("快于升级成本成长")), crossMsgs.join("\n"));
assert.ok(crossMsgs.some((m) => m.startsWith("warn:") && m.includes("不会掉落")), crossMsgs.join("\n"));
assert.ok(cross.issues.every((it) => it.fix), "提醒应给修复建议");
const goodCross = validateBalanceParams(
  [
    { category: "level", key: "level.difficultyStep", label: "难度成长", value: 1.15, unit: "倍", min: 1, max: 3, note: "" },
    { category: "level", key: "level.totalWaves", label: "波次总数", value: 10, unit: "波", min: 1, max: 200, note: "" },
    { category: "economy", key: "economy.outputGrowth", label: "产出成长", value: 1.12, unit: "倍", min: 1, max: 3, note: "" },
    { category: "economy", key: "cost.upgradeGrowth", label: "成本成长", value: 1.4, unit: "倍", min: 1, max: 5, note: "" },
    { category: "economy", key: "drop.chance", label: "掉落概率", value: 0.2, unit: "", min: 0, max: 1, note: "" },
  ],
  ""
);
assert.equal(goodCross.issues.length, 0, goodCross.issues.map((i) => i.message).join("\n"));

// 4) 分组保留原始索引
const grouped = groupBalanceParams([
  { category: "economy", key: "a", label: "A", value: 1 },
  { category: "player", key: "b", label: "B", value: 2 },
  { category: "weird", key: "c", label: "C", value: 3 },
]);
assert.deepEqual(grouped.map((g) => g.id), ["player", "enemy", "level", "economy", "other"]);
assert.deepEqual(grouped[0].items.map((x) => x.index), [1]);
assert.deepEqual(grouped[3].items.map((x) => x.index), [0]);
assert.deepEqual(grouped[4].items.map((x) => x.index), [2]);

// 5) 状态归一与提示词预览
const state = normalizeBalanceState({
  engine: "phaser",
  engineLabel: "Phaser 3",
  orientationLabel: "横屏 16:9",
  notes: "成长公式",
  fromTemplate: true,
  params: good,
  issues: [{ index: null, key: "k", label: "L", level: "warn", message: "提醒", fix: "改" }],
  errorCount: 0,
  warnCount: 1,
});
assert.equal(state.fromTemplate, true);
assert.equal(state.issues[0].index, -1);
assert.equal(state.issues[0].level, "warn");
assert.equal(state.params[0].category, "player");
const computed = normalizeBalanceState({ params: bad, notes: "" });
assert.ok(computed.errorCount > 0, "未带 issues 时应本地重算");
const preview = buildBalancePromptPreview({ notes: "成长公式", params: good, fromTemplate: true });
for (const want of ["小游戏数值卡", "默认模板", "player.maxHp", "初始生命", "范围 1 ~ 99", "硬性要求", "硬编码", "经济系统", "难度曲线"]) {
  assert.ok(preview.includes(want), `提示词预览缺少「${want}」: ${preview}`);
}
const previewDone = buildBalancePromptPreview({ notes: "公式", params: good, fromTemplate: false });
assert.ok(!previewDone.includes("默认模板"));

// 6) 流程归一：下一步 / 进度 / 可选步骤
const flowRaw = {
  project: "/Users/demo/shop",
  steps: [
    { id: "design", label: "玩法设计卡", hint: "h", done: true, optional: false, tab: "design", action: "去写玩法设计卡" },
    { id: "balance", label: "数值卡", hint: "h", done: false, optional: false, tab: "balance", action: "去填数值卡" },
    { id: "proto", label: "玩法原型", hint: "h", done: false, optional: false, tab: "proto", action: "去玩法原型" },
    { id: "ui", label: "界面 / HUD", hint: "h", done: false, optional: true, tab: "ui", action: "去界面 / HUD" },
    { id: "checklist", label: "验收清单", hint: "h", done: false, optional: false, tab: "checklist", action: "去验收清单" },
  ],
  doneCount: 1,
  percent: 20,
};
const flow = normalizeGameFlow(flowRaw);
assert.equal(flow.total, 5);
assert.equal(flow.checks.length, 0);
assert.equal(flow.checksTotal, 0);
assert.equal(flow.doneCount, 1);
assert.equal(flow.percent, 20);
assert.equal(flow.nextStepId, "balance");
assert.equal(flow.nextTab, "balance");
assert.equal(flow.nextAction, "去填数值卡");
assert.equal(flow.allDone, false);
assert.ok(gameFlowSummary(flow).includes("下一步：数值卡"));
assert.equal(nextFlowStep(flow).id, "balance");
assert.equal(normalizeGameFlow(null), null);
// 必选完成后下一步指向可选 UI；全部完成 allDone
const reqDone = normalizeGameFlow({
  steps: flowRaw.steps.map((s) => ({ ...s, done: !s.optional })),
});
assert.equal(reqDone.requiredDone, true);
assert.equal(reqDone.allDone, false);
assert.equal(reqDone.nextStepId, "ui");
const allDone = normalizeGameFlow({ steps: flowRaw.steps.map((s) => ({ ...s, done: true })) });
assert.equal(allDone.allDone, true);
assert.equal(allDone.percent, 100);
assert.equal(allDone.nextStep, null);
assert.ok(allDone.conclusion.includes("全部完成"));
// 后端 nextStep 缺失时按步骤回退；有 nextStep 时以其为准
const fallbackNext = normalizeGameFlow({ steps: flowRaw.steps });
assert.equal(fallbackNext.nextStepId, "balance");
const backendNext = normalizeGameFlow({ steps: flowRaw.steps, nextStep: "proto", nextTab: "proto", nextAction: "去玩法原型" });
assert.equal(backendNext.nextStepId, "proto");
assert.equal(backendNext.nextAction, "去玩法原型");
// 流程条专项检查归一：7 项检查与完成数，流程条可见
const flowWithChecks = normalizeGameFlow({
  ...flowRaw,
  checks: [
    { id: "coreLoop", label: "核心循环", hint: "h", status: "pass", done: true },
    { id: "difficultyCurve", label: "关卡与难度曲线", hint: "h", status: "fail", done: false },
    { id: "failRestart", label: "失败与重开", hint: "h", status: "pending", done: false },
    { id: "firstRunGuide", label: "首局引导", hint: "h", status: "pending" },
    { id: "saveRestore", label: "存档与恢复", hint: "h", status: "pass", done: true },
    { id: "renderQuality", label: "渲染与画质", hint: "h", status: "fail", done: false },
    { id: "skillMechanism", label: "技能机制与英雄动作", hint: "h", status: "pending", done: false },
  ],
});
assert.equal(flowWithChecks.checksTotal, 7);
assert.equal(flowWithChecks.checksDone, 2);
assert.equal(flowWithChecks.checks.find((c) => c.id === "difficultyCurve").status, "fail");
assert.equal(flowWithChecks.checks.find((c) => c.id === "saveRestore").done, true);

// 7) 源码守卫：前端页签 / 分屏 / 转义 / 命令注册 / prompt 注入 / 样式 / 冒烟桩
for (const token of [
  'from "./game-balance.js"',
  'data-tab="balance"',
  "function renderBalance",
  "function gameFlowHtml",
  "function loadGameFlow",
  'invoke("game_balance_read"',
  'invoke("game_balance_save"',
  'invoke("game_flow_state"',
  "balanceEditorHtml",
  "balanceIssuesHtml",
  "validateBalanceParams",
  "buildBalancePromptPreview",
  "esc(p.key)",
  "esc(p.label)",
  "esc(it.message)",
  "esc(s.label)",
  "previewBox.textContent = buildBalancePromptPreview",
  'data-tab="balance"',
  "gb-flow-slot",
  "gdFlowSlot",
  "gbFlowSlot",
  'S.tab === "balance"',
  'switchTab("proto")',
  "数值卡只用于小游戏项目",
  "玩法设计卡与数值卡已生成",
]) {
  assert.ok(main.includes(token), `main.js 缺少 ${token}`);
}
for (const token of [".gb-flow", ".gb-flow-steps", ".gb-flow-checks", ".gb-flow-check", ".gb-split", ".gb-row.has-error", ".gb-issues", ".gb-preview"]) {
  assert.ok(css.includes(token), `styles.css 缺少 ${token}`);
}
for (const token of [
  "GAME_BALANCE_REL",
  "pub fn game_balance_state",
  "pub fn save_game_balance",
  "pub fn game_balance_prompt_block",
  "pub fn game_flow_state",
  "pub fn write_default_balance",
  "pub fn validate_balance",
  "数值卡保存失败",
  "小游戏流程",
  "GameFlowCheck",
  "pub checks: Vec<GameFlowCheck>",
  "cost.upgradeGrowth",
  "level.totalWaves",
  "产出成长",
]) {
  assert.ok(balanceRs.includes(token), `game_balance.rs 缺少 ${token}`);
}
for (const token of ["game_balance_read", "game_balance_save", "game_flow_state"]) {
  assert.ok(commands.includes(`pub async fn ${token}`), `commands.rs 缺少 ${token}`);
  assert.ok(commands.includes(`spawn_blocking`), "命令必须 async + spawn_blocking");
  assert.ok(lib.includes(`commands::${token}`), `lib.rs 未注册 ${token}`);
  assert.ok(smoke.includes(`case "${token}"`), `ui_smoke.py 缺少 ${token} 桩`);
}
assert.ok(generator.includes("write_default_balance"), "新建小游戏应落默认数值卡");
assert.ok(generator.includes("game_balance_prompt_block"), "game_design_prompt_block 应注入数值卡");
assert.ok(generator.includes("game-balance.json"), "README 模板应提到数值卡");

console.log("game-balance: all assertions passed");
