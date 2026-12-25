// 「运行前先问：我需要什么？」回归守卫：资产 / 原型 / UI / 代码 / 玩法数值等 tab 的 AI 提示词都先问需要什么再产出。
// 运行：node tests/need-first.test.js
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const needRs = readFileSync(new URL("src-tauri/src/need_first.rs", root), "utf8");
const planRs = readFileSync(new URL("src-tauri/src/game_asset_plan.rs", root), "utf8");
const protoRs = readFileSync(new URL("src-tauri/src/prototype.rs", root), "utf8");
const commandsRs = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const generatorRs = readFileSync(new URL("src-tauri/src/generator.rs", root), "utf8");
const libRs = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const main = readFileSync(new URL("src/main.js", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

assert.ok(libRs.includes("mod need_first;"), "lib.rs 应注册 need_first");
assert.ok(needRs.includes("pub fn lead") && needRs.includes("pub fn block"), "need_first 应提供 lead / block");
assert.ok(needRs.includes("我需要什么？") && needRs.includes("运行前先问"), "need_first 应明确先问「我需要什么？」");

// 资产 tab：第一句就问需要出具哪些资产；归类计划也先问我需要什么
assert.ok(planRs.includes("crate::need_first::lead(\n        \"资产\""), "资产归类应使用 need_first::lead(资产)");
assert.ok(planRs.includes("我需要什么？请先回答：我需要出具哪些资产？"), "资产归类提示词第一句应问需要出具哪些资产");
assert.ok(planRs.includes("我需要出具哪些美术资产") && planRs.includes("每个角色 / 方块要搭配哪些动作"), "资产归类问题应覆盖资产 + 动作搭配");
const promptStart = planRs.indexOf("r#\"{need_first}【资产规划 / 归类");
assert.ok(promptStart > 0, "资产归类提示词应以 need_first 开头");

// 原型 tab：所有原型提示词（导入 / 修补 / 复刻 / 修改 / 一句话 / 骨架 / 逐页）都带先问需要什么
assert.ok(protoRs.includes("fn need_first_lead()"), "prototype.rs 应有 need_first_lead");
assert.ok(protoRs.includes("小游戏还要在 prototype/index.html 出具 #forge-asset-manifest"), "原型先问需要什么应包含资产清单");
const protoNeedCount = (protoRs.match(/need_first = need_first_lead\(\)/g) || []).length;
assert.ok(protoNeedCount >= 7, `原型提示词都应注入 need_first：实际 ${protoNeedCount}`);
for (const token of [
  'r##"{marker}\n{need_first}用户导入了一份原型来源',
  'r##"{marker}\n{need_first}上一轮生成 `index.html`',
  'r##"{need_first}上一步已经导入了原型',
  'r##"{marker}\n{need_first}用户要在**现有原型**上做一次可视化修改',
  'r##"{marker}{gate}\n{need_first}用户用一句话描述了一个产品原型',
  'r##"{marker}{gate}\n{need_first}用户用一句话描述了一个产品。请快速产出',
  'r##"{marker}{gate}\n{need_first}用户用一句话描述了一个产品：{brief}',
]) {
  assert.ok(protoRs.includes(token), `原型提示词缺少 need_first: ${token}`);
}

// UI tab：原型转 UI 以先问需要什么开头
assert.ok(commandsRs.includes('crate::need_first::lead(\n        "UI 设计稿（原型转 UI）"'), "原型转 UI 应注入 need_first");
assert.ok(commandsRs.includes("先列出本步需要整理的页面 / 业务状态 / 弹窗 / HUD / 要引用的已确认资产与缺失项"), "UI 先问应覆盖页面 / 状态 / HUD / 资产");

// 玩法数值 / 代码 / 对话
assert.ok(commandsRs.includes('"玩法设计卡与数值卡"'), "玩法数值自查应注入 need_first");
assert.ok(commandsRs.includes('"代码生成 / 修复"'), "一条龙代码修复应注入 need_first");
assert.ok(commandsRs.includes('"代码动作落地（小游戏）"'), "代码动作缺失回填提示词应注入 need_first");
assert.ok(generatorRs.includes("crate::need_first::block("), "game_design_prompt_block / product_spec_prompt_block 应注入 need_first 约束");
assert.ok(generatorRs.includes('"本步骤（对话 / 玩法 / 原型 / 资产 / UI / 代码）"'), "小游戏通用提示词应注入 need_first");
assert.ok(generatorRs.includes('"本步骤（对话 / 原型 / UI / 代码）"'), "非小游戏通用提示词应注入 need_first");

// 前端资产页暴露「我需要什么？」文案；冒烟保持
assert.ok(main.includes("运行前先问「我需要什么？」——按玩法设计卡 / 上传文档 / 原型归类需要出具哪些角色"), "资产页提示应说明先问我需要什么");
assert.ok(main.includes("运行前先问「我需要什么？」：先按玩法设计卡 / 上传文档 / 原型归类需要出具哪些资产"), "资产页说明应展示先问我需要什么");
assert.ok(smoke.includes("资产规划"), "UI 冒烟已有资产规划覆盖");

console.log("need-first.test.js: all assertions passed");
