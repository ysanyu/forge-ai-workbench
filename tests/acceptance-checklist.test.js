// v2.33.130：原型 / UI 验收清单闭环回归（纯 Node：node tests/acceptance-checklist.test.js）。
// 覆盖：对话结构化清单解析、解析失败回退默认检查项、勾选合并保留、
// 汇总统计、未通过项回填提示词，以及前端 / Rust / 样式 / 冒烟桩的源码守卫。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  CHECKLIST_CATEGORIES,
  buildBackfillPrompt,
  buildChecklistSummary,
  categoryLabel,
  extractChecklistFromText,
  fallbackChecklistItems,
  filterChecklistItems,
  mergeChecklistItems,
  normalizeArtifactPath,
  normalizeChecklistItems,
  normalizeChecklistStatus,
  parseChecklistJsonFromText,
  statusLabel,
} from "../src/acceptance-checklist.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const checklistRs = readFileSync(new URL("src-tauri/src/checklist.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

const ARTIFACTS = [
  { path: "prototype/index.html", kind: "prototype", exists: true },
  { path: ".forge/ui/designs/home.html", kind: "ui", exists: true },
  { path: ".forge/ui/pages/01-home.png", kind: "screenshot", exists: true },
];

// 1) 结构化 JSON：```json 代码块里的验收清单可解析并绑定原型 / UI 文件与截图
const reply = `已完成本轮修改：首页标题与任务列表已按设计稿更新。

\`\`\`json
{
  "acceptanceChecklist": {
    "items": [
      { "title": "首页布局对齐", "category": "布局", "expected": "区块顺序一致", "artifact": "prototype/index.html" },
      { "title": "按钮跳转", "category": "interaction", "status": "fail", "detail": "点击无响应", "target": "prototype/index.html" },
      { "title": "文字对比度", "category": "无障碍", "status": "pass", "screenshot": ".forge/ui/pages/01-home.png" },
      { "title": "图标资源引用", "category": "资产引用", "artifact": ".forge/ui/designs/home.html" }
    ]
  }
}
\`\`\``;
const extracted = extractChecklistFromText(reply, { artifacts: ARTIFACTS });
assert.equal(extracted.source, "claude-json");
assert.equal(extracted.found, true);
assert.equal(extracted.parseError, "");
assert.equal(extracted.items.length, 4);
const byTitle = Object.fromEntries(extracted.items.map((it) => [it.title, it]));
assert.equal(byTitle["首页布局对齐"].category, "layout");
assert.equal(byTitle["首页布局对齐"].categoryLabel, "布局");
assert.equal(byTitle["首页布局对齐"].artifact, "prototype/index.html");
assert.equal(byTitle["首页布局对齐"].artifactKind, "prototype");
assert.equal(byTitle["首页布局对齐"].artifactExists, true);
assert.equal(byTitle["按钮跳转"].category, "interaction");
assert.equal(byTitle["按钮跳转"].status, "fail");
assert.equal(byTitle["按钮跳转"].checked, false);
assert.equal(byTitle["按钮跳转"].note, "点击无响应");
assert.equal(byTitle["文字对比度"].category, "accessibility");
assert.equal(byTitle["文字对比度"].status, "pass");
assert.equal(byTitle["文字对比度"].checked, true);
assert.equal(byTitle["文字对比度"].screenshot, ".forge/ui/pages/01-home.png");
assert.equal(byTitle["图标资源引用"].category, "asset");
assert.equal(byTitle["图标资源引用"].artifactKind, "ui");
assert.ok(extracted.items.every((it) => it.id.startsWith("cl-") && it.expected));

// 2) 结构化解析失败：回退到 布局 / 交互 / 可访问性 / 资产引用 默认检查项
const badReply = `已改好了。\n\`\`\`json\n{"acceptanceChecklist": {"items": [{"title": "布局" \n\`\`\``;
const parsedBad = parseChecklistJsonFromText(badReply);
assert.equal(parsedBad.found, false);
assert.ok(parsedBad.parseError.length > 0, "坏 JSON 必须给出解析失败原因");
const fallback = extractChecklistFromText(badReply, { artifacts: ARTIFACTS });
assert.equal(fallback.source, "fallback");
assert.equal(fallback.found, false);
assert.ok(fallback.parseError.length > 0);
assert.equal(fallback.items.length, 4);
assert.deepEqual(
  fallback.items.map((it) => it.category),
  ["layout", "interaction", "accessibility", "asset"]
);
assert.equal(fallback.items[0].artifact, "prototype/index.html");
assert.equal(fallback.items[2].artifact, ".forge/ui/designs/home.html");
assert.equal(fallback.items[3].screenshot, ".forge/ui/pages/01-home.png");
assert.ok(fallback.items.every((it) => it.status === "pending" && !it.checked));
assert.ok(fallback.items.every((it) => it.title && it.expected && it.categoryLabel));

// 普通文字回复 / 无关 JSON：不误报解析失败，走默认检查项
assert.equal(parseChecklistJsonFromText("已经改好了，你可以看预览。").parseError, "");
assert.equal(parseChecklistJsonFromText('{"foo": 1}').found, false);
const plain = extractChecklistFromText("已经改好了，你可以看预览。", { artifacts: ARTIFACTS });
assert.equal(plain.source, "fallback");
assert.equal(plain.parseError, "");
assert.equal(plain.items.length, 4);
// 小游戏项目：额外生成可玩性 / 触控与键鼠操作 / 分辨率适配 / 帧率与加载时长 / 渲染与画质 / 动作与技能 / 技能机制 / 重开与存档 8 项专项
const gameFallback = fallbackChecklistItems({ artifacts: ARTIFACTS, kind: "minigame" });
assert.equal(gameFallback.length, 12);
assert.deepEqual(
  gameFallback.slice(4).map((it) => it.category),
  ["gameplay", "controls", "adapt", "performance", "render", "animation", "skill", "save"]
);
for (const label of ["可玩性", "触控与键鼠操作", "分辨率适配", "帧率与加载时长", "渲染与画质", "动作与技能", "技能机制", "重开与存档"]) {
  assert.ok(gameFallback.some((it) => it.categoryLabel === label), `小游戏验收项缺少「${label}」`);
}
assert.equal(gameFallback[0].category, "layout");
assert.ok(gameFallback.slice(4).every((it) => it.status === "pending" && it.expected));
const gameExtracted = extractChecklistFromText("普通回复没有 JSON", { artifacts: ARTIFACTS, kind: "minigame" });
assert.equal(gameExtracted.items.length, 12);
assert.equal(extractChecklistFromText("普通回复", { artifacts: ARTIFACTS }).items.length, 4, "非小游戏仍为 4 项");
const gamePrompt = buildBackfillPrompt(gameFallback, { projectName: "小游戏示例" });
assert.ok(gamePrompt.includes("可玩性") && gamePrompt.includes("重开与存档"), gamePrompt);
// 分类别名
assert.equal(categoryLabel("可玩性"), "可玩性");
assert.equal(categoryLabel("触控与键鼠操作"), "触控与键鼠操作");
assert.equal(categoryLabel("分辨率适配"), "分辨率适配");
assert.equal(categoryLabel("帧率与加载时长"), "帧率与加载时长");
assert.equal(categoryLabel("重开与存档"), "重开与存档");
assert.equal(categoryLabel("渲染与画质"), "渲染与画质");
assert.equal(categoryLabel("画质"), "渲染与画质");
assert.equal(categoryLabel("动作与技能"), "动作与技能");
assert.equal(categoryLabel("劈砍"), "动作与技能");
assert.equal(categoryLabel("精灵图"), "动作与技能");
assert.equal(categoryLabel("技能机制"), "技能机制");
assert.equal(categoryLabel("前摇"), "技能机制");
assert.equal(categoryLabel("hitstop"), "技能机制");
// 只有产物、没有原型 / UI 文件时也能生成可勾选检查项
const onlyShot = fallbackChecklistItems({ artifacts: [{ path: ".forge/ui/pages/01-home.png", kind: "screenshot", exists: true }] });
assert.equal(onlyShot.length, 4);
assert.ok(onlyShot.some((it) => it.screenshot === ".forge/ui/pages/01-home.png"));

// 3) 归一化：分类别名 / 状态 / 产物路径边界
assert.equal(normalizeChecklistStatus("未通过"), "fail");
assert.equal(normalizeChecklistStatus("通过"), "pass");
assert.equal(normalizeChecklistStatus("pending"), "pending");
assert.equal(normalizeChecklistStatus("", true), "pass");
assert.equal(statusLabel("fail"), "未通过");
assert.equal(categoryLabel("a11y"), "可访问性");
assert.equal(normalizeArtifactPath("./prototype/index.html"), "prototype/index.html");
assert.equal(normalizeArtifactPath("/Users/demo/shop/.forge/ui/designs/home.html"), ".forge/ui/designs/home.html");
assert.equal(normalizeArtifactPath("../secret.txt"), "");
assert.equal(normalizeArtifactPath("file:///etc/passwd"), "");
assert.equal(CHECKLIST_CATEGORIES.layout.label, "布局");

// 4) 重新生成时合并：同 id 保留旧勾选 / 未通过状态与备注；新项默认待验收
const existing = normalizeChecklistItems([
  { id: "cl-1", category: "layout", title: "布局", expected: "布局一致", status: "pass", checked: true },
  { id: "cl-2", category: "interaction", title: "交互", expected: "可点击", status: "fail", checked: false, note: "点击无响应" },
]);
const incoming = normalizeChecklistItems([
  { id: "cl-1", category: "layout", title: "布局", expected: "布局一致", status: "pending" },
  { id: "cl-2", category: "interaction", title: "交互", expected: "可点击", status: "pending" },
  { id: "cl-3", category: "asset", title: "资产引用", expected: "资源存在", status: "pending" },
]);
const merged = mergeChecklistItems(incoming, existing);
assert.equal(merged.length, 3);
assert.equal(merged.find((it) => it.id === "cl-1").status, "pass");
assert.equal(merged.find((it) => it.id === "cl-1").checked, true, "勾选状态应持久保留");
assert.equal(merged.find((it) => it.id === "cl-2").status, "fail");
assert.equal(merged.find((it) => it.id === "cl-2").note, "点击无响应");
assert.equal(merged.find((it) => it.id === "cl-3").status, "pending");

// 5) 汇总与筛选：失败项高亮计数、剩余数量与通过结论
const summary = buildChecklistSummary(merged);
assert.equal(summary.total, 3);
assert.equal(summary.passed, 1);
assert.equal(summary.failed, 1);
assert.equal(summary.pending, 1);
assert.equal(summary.remaining, 2);
assert.equal(summary.allPassed, false);
assert.ok(summary.conclusion.includes("1 项未通过") && summary.conclusion.includes("待验收"));
assert.equal(filterChecklistItems(merged, "fail").length, 1);
assert.equal(filterChecklistItems(merged, "pass").length, 1);
assert.equal(filterChecklistItems(merged, "layout").length, 1);
const allPassed = buildChecklistSummary([
  { id: "a", category: "layout", title: "a", status: "pass", checked: true },
]);
assert.equal(allPassed.allPassed, true);
assert.equal(allPassed.remaining, 0);
assert.ok(allPassed.conclusion.includes("全部 1 项已通过"));

// 6) 未通过项回填：只包含未通过 / 待验收项，带期望 / 产物 / 本机约束
const prompt = buildBackfillPrompt(merged, { projectName: "示例商城" });
assert.ok(prompt.includes("未通过项回填"));
assert.ok(prompt.includes("示例商城"));
assert.ok(prompt.includes("交互"));
assert.ok(prompt.includes("点击无响应"));
assert.ok(prompt.includes("可点击"));
assert.ok(prompt.includes("资产引用"));
assert.ok(prompt.includes("不上传"));
assert.ok(!prompt.includes("布局一致"), "已通过项不应回填");
assert.throws(
  () => buildBackfillPrompt([{ id: "p", category: "layout", title: "通过项", status: "pass", checked: true }]),
  /没有未通过/
);

// 7) 源码守卫：前端页签 / 自动生成 / 回填 / 转义，Rust 命令与注册，样式与冒烟桩
for (const token of [
  'from "./acceptance-checklist.js"',
  'data-tab="checklist"',
  "function renderChecklist",
  "function autoGenerateChecklistAfterChat",
  "autoGenerateChecklistAfterChat(projectPath, assistantMsg)",
  'kind: isMinigame ? "minigame" : ""',
  "小游戏会额外生成可玩性",
  "function checklistBackfill",
  "checklistFillChatPrompt",
  'invoke("checklist_load"',
  'invoke("checklist_save"',
  'invoke("checklist_mark"',
  'invoke("checklist_link_artifact"',
  'invoke("checklist_artifact_preview"',
  'invoke("checklist_fail_prompt"',
  "esc(state.parseError)",
  "esc(item.title)",
  "esc(selected.expected",
  "esc(pv.dataUrl)",
  "esc(pv.preview)",
]) {
  assert.ok(main.includes(token), `main.js 缺少 ${token}`);
}
for (const token of [
  "pub fn load_checklist",
  "pub fn save_checklist",
  "pub fn mark_item",
  "pub fn link_artifacts",
  "pub fn link_artifact",
  "pub fn artifact_preview",
  "pub fn fail_prompt",
  "rel_inside_project",
  "resolve_artifact_path",
  "可玩性",
  "触控与键鼠操作",
  "分辨率适配",
  "帧率与加载时长",
  "重开与存档",
  "#[test]",
]) {
  assert.ok(checklistRs.includes(token), `checklist.rs 缺少 ${token}`);
}
for (const token of [
  "pub async fn checklist_load",
  "pub async fn checklist_save",
  "pub async fn checklist_mark",
  "pub async fn checklist_link_artifacts",
  "pub async fn checklist_link_artifact",
  "pub async fn checklist_artifact_preview",
  "pub async fn checklist_fail_prompt",
  "spawn_blocking",
]) {
  assert.ok(commands.includes(token), `commands.rs 缺少 ${token}`);
}
for (const token of [
  "mod checklist;",
  "commands::checklist_load",
  "commands::checklist_save",
  "commands::checklist_mark",
  "commands::checklist_link_artifacts",
  "commands::checklist_link_artifact",
  "commands::checklist_artifact_preview",
  "commands::checklist_fail_prompt",
]) {
  assert.ok(lib.includes(token), `lib.rs 缺少 ${token}`);
}
for (const token of [
  ".cl-split",
  ".cl-item.fail",
  ".cl-status.fail",
  ".cl-status.pass",
  ".cl-status.pending",
  ".cl-preview-img",
  ".cl-actions",
]) {
  assert.ok(css.includes(token), `styles.css 缺少 ${token}`);
}
for (const token of [
  'case "checklist_load":',
  'case "checklist_save":',
  'case "checklist_mark":',
  'case "checklist_link_artifacts":',
  'case "checklist_link_artifact":',
  'case "checklist_artifact_preview":',
  'case "checklist_fail_prompt":',
]) {
  assert.ok(smoke.includes(token), `ui_smoke.py 缺少桩 ${token}`);
}

console.log("acceptance-checklist: 结构化解析 / 失败回退 / 勾选合并 / 回填提示词 / 源码守卫 通过");
