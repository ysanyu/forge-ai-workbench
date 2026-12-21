// v2.33.125：角色质量检查「阻断项内联验收清单」回归（纯 Node：node tests/quality-acceptance.test.js）。
// 直接 import 纯逻辑模块校验报告 JSON 解析 / 期望 / 实际 / 证据归一 / 剩余数量统计，
// 再用源码守卫确认 main.js / styles.css / Rust / 冒烟桩串在同一条链路上。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  CHARACTER_CHECK_LABELS,
  buildCharacterAcceptance,
  buildFixPromptText,
  makeBlockerId,
  normalizeCharacterIssues,
  normalizeSeverity,
  parseQualityReportJson,
} from "../src/quality-acceptance.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const blockerReview = readFileSync(new URL("src-tauri/src/blocker_review.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

const REPORT_JSON = JSON.stringify({
  stage: "character-qa",
  passed: false,
  reportPath: "/tmp/forge-角色质量报告-hero.html",
  meta: { source: "/Users/demo/hero.fbx" },
  checks: {
    topology: { status: "fail", summary: "12 非流形边" },
    symmetry: { status: "warn", summary: "对称匹配率 61.0%" },
    skeleton: { status: "pass", summary: "18 根骨骼" },
    weights: { status: "fail", summary: "12 个未加权顶点" },
    deform: { status: "warn", summary: "1 个高风险姿势" },
  },
  issues: [
    { code: "non-manifold", severity: "error", title: "存在非流形边", detail: "非流形边数量：12", fix: "先做网格清理 / 重拓扑，不要直接自动绑骨。" },
    { code: "asymmetry", severity: "warning", title: "左右对称性不足", detail: "对称匹配率：61.0%", fix: "检查参考图是否正侧背齐全。" },
    { code: "unweighted", severity: "error", title: "存在未加权顶点", detail: "<b>12</b> 个顶点未加权", fix: "进入权重绘制模式补全权重并归一化。" },
    { code: "deform-extreme", severity: "warn", title: "极端姿势形变风险", detail: "高风险姿势：arm-up", fix: "" },
  ],
});

// 1) 报告 JSON 解析：合法 / 空 / 非法 / 非对象都给可操作的人话错误
const parsed = parseQualityReportJson(REPORT_JSON);
assert.equal(parsed.stage, "character-qa");
assert.equal(parsed.issues.length, 4);
assert.throws(() => parseQualityReportJson(""), /质量报告 JSON 为空/);
assert.throws(() => parseQualityReportJson("{bad json"), /质量报告 JSON 无法解析/);
assert.throws(() => parseQualityReportJson("[1,2]"), /不是 JSON 对象/);
assert.equal(normalizeSeverity("fail"), "error");
assert.equal(normalizeSeverity("warning"), "warn");
assert.equal(normalizeSeverity(""), "info");

// 2) makeBlockerId：与 Rust blocker_review::make_id 相同结构（前缀 + 稳定 FNV-1a）
const idA = makeBlockerId("character", { code: "non-manifold" }, 0);
const idB = makeBlockerId("character", { code: "non-manifold" }, 0);
const idC = makeBlockerId("character", { code: "unweighted" }, 2);
assert.equal(idA, idB, "同一阻断项 id 必须稳定");
assert.notEqual(idA, idC, "不同阻断项 id 必须区分");
assert.match(idA, /^character-[0-9a-f]+$/);
assert.equal(makeBlockerId("character", { code: "x", key: "weights" }, 1), makeBlockerId("character", { code: "x", key: "weights" }, 1));

// 3) 期望 / 实际 / 证据三段式归一：保留原文（HTML 由界面 esc），证据含检查摘要与路径
const issues = normalizeCharacterIssues(parsed);
assert.equal(issues.length, 4);
const manifold = issues[0];
assert.equal(manifold.checkKey, "topology");
assert.equal(manifold.checkLabel, CHARACTER_CHECK_LABELS.topology);
assert.ok(manifold.expected.includes("非流形边"));
assert.ok(manifold.expected.includes("12 非流形边"), "期望应带当前检查摘要");
assert.equal(manifold.actual, "非流形边数量：12");
assert.ok(manifold.fix.includes("重拓扑"));
assert.equal(manifold.evidence.length, 1);
assert.equal(manifold.evidence[0].path, "/tmp/forge-角色质量报告-hero.html");
assert.ok(manifold.evidence[0].detail.includes("检查摘要：12 非流形边"));
assert.ok(manifold.evidence[0].detail.includes("hero.fbx"));
const unweighted = issues[2];
assert.equal(unweighted.checkKey, "weights");
assert.equal(unweighted.actual, "<b>12</b> 个顶点未加权", "原文保留，渲染层必须 esc()");
assert.equal(issues[1].severity, "warn");
assert.equal(issues[3].checkKey, "deform");
assert.ok(issues[3].fix.includes("高风险关节"), "缺省修复建议应回落到内置建议");

// 4) 内联验收视图：剩余数量 / 必须修复数 / 未勾选高亮状态 / 全部勾选收口
const view = buildCharacterAcceptance(parsed, null, {});
assert.equal(view.total, 4);
assert.equal(view.checkedCount, 0);
assert.equal(view.remaining, 4);
assert.equal(view.mustFixRemaining, 2);
assert.equal(view.allDone, false);
assert.ok(view.items.every((it) => !it.handled), "初始全部未通过（界面高亮）");
assert.ok(view.conclusion.includes("剩余 4 项未通过"));
assert.ok(view.conclusion.includes("其中 2 项必须修复"));
assert.equal(view.reportPath, "/tmp/forge-角色质量报告-hero.html");

const firstId = view.items[0].id;
const oneChecked = buildCharacterAcceptance(parsed, null, { [firstId]: true });
assert.equal(oneChecked.checkedCount, 1);
assert.equal(oneChecked.remaining, 3);
assert.equal(oneChecked.mustFixRemaining, 1);
assert.equal(oneChecked.items[0].handled, true);
assert.ok(oneChecked.conclusion.includes("剩余 3 项未通过"));

const allOverrides = Object.fromEntries(view.items.map((it) => [it.id, true]));
const allDone = buildCharacterAcceptance(parsed, null, allOverrides);
assert.equal(allDone.remaining, 0);
assert.equal(allDone.mustFixRemaining, 0);
assert.equal(allDone.allDone, true);
assert.ok(allDone.conclusion.includes("全部 4 项已勾选验收"));

// 5) 后端 blocker_result_summary 合并：优先后端 id / checkKey / handled，overrides 覆盖
const backend = {
  kind: "character",
  title: "角色质量报告 · 阻断项验收摘要",
  reportPath: "/tmp/forge-角色质量报告-hero.html",
  sourcePath: "/Users/demo/hero.fbx",
  blockers: [
    {
      id: "character-abc",
      code: "unweighted",
      severity: "error",
      title: "存在未加权顶点",
      checkKey: "weights",
      expected: "每个顶点至少属于一个骨骼组",
      actual: "12 个顶点未加权",
      fix: "补全权重",
      evidence: [{ path: "/tmp/forge-角色质量报告-hero.html", label: "角色质量报告", detail: "检查摘要：12 个未加权顶点" }],
      handled: true,
    },
  ],
};
const merged = buildCharacterAcceptance(parsed, backend, {});
assert.equal(merged.total, 1);
assert.equal(merged.items[0].id, "character-abc");
assert.equal(merged.items[0].checkKey, "weights");
assert.equal(merged.items[0].handled, true);
assert.equal(merged.remaining, 0);
assert.equal(merged.allDone, true);
const mergedOff = buildCharacterAcceptance(parsed, backend, { "character-abc": false });
assert.equal(mergedOff.items[0].handled, false);
assert.equal(mergedOff.remaining, 1);

// 6) 应用建议修复兜底提示词：期望 / 实际 / 证据 / 建议修复，明确本机不上传
const fixText = buildFixPromptText(view, firstId);
for (const token of ["应用建议修复", "期望：", "实际：", "建议修复：", "证据：", "不要上传"]) {
  assert.ok(fixText.includes(token), `兜底修复提示词缺少 ${token}`);
}
assert.throws(() => buildFixPromptText(view, "missing-id"), /找不到这条阻断项/);

// 7) 前端源码守卫：内联验收面板、三段式、动作、勾选、转义、报告解析接入
for (const token of [
  'from "./quality-acceptance.js"',
  "buildCharacterAcceptance",
  "buildFixPromptText",
  "parseQualityReportJson",
  'id="cqAcceptancePanel"',
  "cq-acc-card",
  "cq-acc-summary",
  'data-cq-act="locate"',
  'data-cq-act="applyFix"',
  'data-cq-act="openReport"',
  'data-cq-act="check"',
  'invoke("blocker_result_summary"',
  'invoke("blocker_mark_handled"',
  'invoke("blocker_fix_prompt"',
  'command: "blocker_open_evidence"',
  'esc(item.expected || "—")',
  'esc(item.actual || "—")',
  'esc(item.fix || "—")',
  'esc(item.title || item.code || "阻断项")',
  "角色质量检查发现 ${view.remaining} 项阻断项",
]) {
  assert.ok(main.includes(token), `src/main.js 缺少 ${token}`);
}
assert.ok(!main.includes("角色质量检查发现阻断项，请看报告"), "旧的 toast 一句话提示必须升级为内联验收清单");
assert.ok(main.includes("期望</h5>") && main.includes("实际</h5>") && main.includes("证据</h5>"), "三段式标题必须齐全");

// 8) 样式守卫：阻断项卡片、未通过高亮、验收清单、分屏与定位高亮
for (const token of [
  ".cq-result-split",
  ".cq-report-col",
  ".cq-accept-col",
  ".ag-check-card.cq-focus",
  ".cq-acc-card",
  ".cq-acc-card.pending",
  ".cq-acc-card.pending.error",
  ".cq-acc-summary.bad",
  ".cq-acc-summary.ok",
  ".cq-acc-part.expected",
  ".cq-acc-part.actual",
  ".cq-acc-part.evidence",
  ".cq-acc-state.pending",
  ".cq-acc-state.done",
  ".cq-acc-applied",
  ".cq-acc-located",
]) {
  assert.ok(css.includes(token), `src/styles.css 缺少 ${token}`);
}

// 9) Rust：check_key 映射 / 三段式 / fix_prompt / 命令 async + spawn_blocking + lib 注册
for (const token of [
  "pub check_key: String",
  "fn check_key_from_issue",
  '"non-manifold" | "loose-vertices"',
  "pub fn fix_prompt",
  "建议修复：",
  "不要上传或删除用户文件",
  "fix_prompt_contains_three_parts_evidence_and_local_note",
  "character_issues_expand_expected_actual_evidence_and_check_key",
]) {
  assert.ok(blockerReview.includes(token), `src-tauri/src/blocker_review.rs 缺少 ${token}`);
}
const cmdStart = commands.indexOf("pub async fn blocker_fix_prompt");
assert.ok(cmdStart > 0, "commands.rs 缺少 blocker_fix_prompt");
const cmdChunk = commands.slice(cmdStart, cmdStart + 800);
assert.ok(cmdChunk.includes("spawn_blocking"), "blocker_fix_prompt 必须 async + spawn_blocking");
assert.ok(lib.includes("commands::blocker_fix_prompt"), "lib.rs 未注册 blocker_fix_prompt");

// 10) UI 冒烟守卫：角色质量内联验收流程与桩
for (const token of [
  'case "blocker_fix_prompt"',
  "__cqAcceptanceMode",
  "#cqAcceptancePanel",
  "cq-acc-card.pending",
  "剩余 3 项未通过",
  "其中 2 项必须修复",
  'data-cq-act="locate"',
  'data-cq-act="applyFix"',
  "应用建议修复",
  "已复制建议修复步骤",
  "&lt;b&gt;12&lt;/b&gt;",
]) {
  assert.ok(smoke.includes(token), `scripts/ui_smoke.py 缺少 ${token}`);
}
