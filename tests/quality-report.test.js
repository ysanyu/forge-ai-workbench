// v2.33.129：阻断项验收工作台回归（纯 Node：node tests/quality-report.test.js）。
// 覆盖：阻断态分组 / 输入资产 / 检查规则 / 证据类型 / 修复摘要；复跑成功态摘要自动更新；
// 复跑未通过与请求失败态保留摘要；以及 main.js / styles.css / Rust / 冒烟桩的源码守卫。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  GROUP_META,
  applyRerunOutcome,
  buildLocalFixSummary,
  buildRerunArgs,
  evidenceKindFromPath,
  evidenceKindLabel,
  failedRerunState,
  findFinding,
  groupFindings,
  groupSummaryText,
  normalizeWorkbenchSummary,
  workflowCheckLabel,
} from "../src/quality-workbench.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const blockerReview = readFileSync(new URL("src-tauri/src/blocker_review.rs", root), "utf8");
const qualityRs = readFileSync(new URL("src-tauri/src/quality.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

const SUMMARY = {
  kind: "animation",
  title: "动作质量门禁 · 阻断项验收摘要",
  reportPath: "/Users/demo/quality-reports/walk.html",
  sourcePath: "/Users/demo/walk.bvh",
  inputAsset: "/Users/demo/walk.bvh",
  createdAt: "2026-12-21 10:00:00",
  passed: false,
  canContinue: false,
  blockingCount: 2,
  errorCount: 2,
  warnCount: 1,
  handledCount: 0,
  conclusion: "发现 2 项阻断（其中 2 项必须修复），当前不可继续。",
  groupCounts: { blocking: 2, warning: 1, passed: 2 },
  passedChecks: [
    { key: "curveNoise", label: "曲线噪声", summary: "曲线平滑", status: "pass" },
    { key: "boneNaming", label: "骨骼命名规范", summary: "17 根骨骼", status: "pass" },
  ],
  blockers: [
    {
      id: "br-foot",
      findingId: "br-foot",
      code: "FOOT_SLIP",
      severity: "warn",
      title: "足部滑移",
      checkKey: "footSlip",
      inputAsset: "/Users/demo/walk.bvh",
      checkRule: "足部贴地时水平位移不超过 0.035 m",
      evidencePath: "/Users/demo/quality-reports/walk.html",
      evidenceKind: "log",
      expected: "足部贴地时水平位移不超过 0.035 m；检查摘要：2 处",
      actual: "<b>12 帧</b>滑移 0.12 m",
      fix: "锁定接触帧水平位移",
      evidence: [
        {
          path: "/Users/demo/quality-reports/walk.html",
          label: "LeftFoot 第 42 帧",
          bone: "LeftFoot",
          frame: 42,
          channel: "XZposition",
          detail: "实测 0.12 / 阈值 0.035",
          kind: "log",
          openable: true,
        },
      ],
      handled: false,
    },
    {
      id: "br-mapping",
      findingId: "br-mapping",
      code: "BONE_MAPPING_MISSING",
      severity: "error",
      title: "骨骼映射缺失",
      checkKey: "boneMapping",
      inputAsset: "/Users/demo/walk.bvh",
      checkRule: "源骨骼可完整映射到标准人形骨架",
      evidencePath: "/Users/demo/quality-reports/walk.html",
      evidenceKind: "log",
      expected: "源骨骼可完整映射到标准人形骨架",
      actual: "缺少 Chest、LeftHand",
      fix: "统一成 Mixamo 风格命名",
      evidence: [{ path: "/Users/demo/quality-reports/walk.html", label: "Chest", kind: "log", openable: true }],
      handled: false,
    },
    {
      id: "br-roots",
      findingId: "br-roots",
      code: "ROOT_DRIFT",
      severity: "error",
      title: "根位移出现跳变",
      checkKey: "rootDrift",
      inputAsset: "/Users/demo/walk.bvh",
      checkRule: "根骨骼 X/Z 位移逐帧跳变不超过阈值（默认 0.12 m）",
      evidencePath: "/Users/demo/quality-reports/roots-shot.png",
      evidenceKind: "screenshot",
      expected: "根骨骼 X/Z 位移不超过 0.12 m",
      actual: "Hips 第 88 帧跳变 0.3 m",
      fix: "平滑 Hips 的 X/Z 位移曲线",
      evidence: [{ path: "/Users/demo/quality-reports/roots-shot.png", label: "Hips 第 88 帧", kind: "screenshot", openable: true }],
      handled: false,
    },
  ],
  localOnly: true,
};

// 1) 阻断态：报告首页按阻断 / 警告 / 通过分组，并带输入资产 / 检查规则 / 证据类型
const grouped = groupFindings(SUMMARY);
assert.deepEqual(grouped.counts, { blocking: 2, warning: 1, passed: 2 });
assert.equal(grouped.blocking.length, 2);
assert.equal(grouped.warning.length, 1);
assert.equal(grouped.passed.length, 2);
assert.equal(grouped.blocking[0].title, "骨骼映射缺失");
assert.equal(grouped.warning[0].title, "足部滑移");
assert.equal(grouped.passed[0].label, "曲线噪声");
assert.equal(GROUP_META.blocking.label, "阻断");
assert.equal(GROUP_META.warning.label, "警告");
assert.equal(GROUP_META.passed.label, "通过");
assert.equal(groupSummaryText(grouped.counts), "阻断 2 · 警告 1 · 通过 2");
const normalized = normalizeWorkbenchSummary(SUMMARY);
for (const item of normalized.blockers) {
  assert.ok(item.findingId, "每条阻断项必须有 findingId");
  assert.equal(item.inputAsset, "/Users/demo/walk.bvh");
  assert.ok(item.checkRule.length > 0 && !item.checkRule.includes("检查摘要"), "检查规则应是基线规则");
  assert.ok(item.evidencePath, "每条阻断项必须有 evidencePath");
  assert.ok(["log", "screenshot", "report"].includes(item.evidenceKind));
}
assert.equal(normalized.blockers[0].evidenceKind, "log");
assert.equal(normalized.blockers[2].evidenceKind, "screenshot");
assert.equal(evidenceKindFromPath("/tmp/a.PNG"), "screenshot");
assert.equal(evidenceKindFromPath("/tmp/a.log"), "log");
assert.equal(evidenceKindFromPath("/tmp/a.html"), "report");
assert.equal(evidenceKindLabel("screenshot"), "截图");
assert.equal(evidenceKindLabel("log"), "日志");
assert.equal(workflowCheckLabel("rootDrift"), "根位移漂移");
assert.equal(findFinding(normalized, "br-mapping").title, "骨骼映射缺失");
assert.equal(findFinding(normalized, "br-mapping").checkLabel, "骨骼映射完整性");

// 旧版后端缺字段时也能归一：从 expected 去摘要反推 checkRule、从路径推证据类型
const legacy = normalizeWorkbenchSummary({
  reportPath: "/tmp/forge-角色质量报告-hero.html",
  sourcePath: "/Users/demo/hero.fbx",
  blockers: [{ id: "legacy-1", code: "unweighted", severity: "error", title: "未加权顶点", expected: "每个顶点至少属于一个骨骼组；检查摘要：12 个", actual: "12", fix: "补权重", evidence: [{ path: "/tmp/forge-角色质量报告-hero.html" }] }],
});
assert.equal(legacy.blockers[0].findingId, "legacy-1");
assert.equal(legacy.blockers[0].checkRule, "每个顶点至少属于一个骨骼组");
assert.equal(legacy.blockers[0].inputAsset, "/Users/demo/hero.fbx");
assert.equal(legacy.blockers[0].evidenceKind, "report");

// 2) 可复制的本地修复摘要：期望 / 实际 / 证据 / 修复动作 / 本机不上传
const fixAll = buildLocalFixSummary(SUMMARY);
for (const token of ["本地修复摘要", "输入资产：/Users/demo/walk.bvh", "分组：阻断 2 · 警告 1 · 通过 2", "期望：", "实际：", "证据：", "修复动作：", "LeftFoot", "第 42 帧", "不要上传或删除用户文件"]) {
  assert.ok(fixAll.includes(token), `本地修复摘要缺少 ${token}`);
}
const fixOne = buildLocalFixSummary(SUMMARY, "br-mapping");
assert.ok(fixOne.includes("骨骼映射缺失"));
assert.ok(!fixOne.includes("足部滑移"), "指定条目时只输出该阻断项");
assert.throws(() => buildLocalFixSummary(SUMMARY, "missing"), /找不到这条阻断项/);

// 3) 复跑成功态：单项通过后摘要自动更新、分组计数重算、选中下一条剩余项
const passedSummary = {
  ...SUMMARY,
  blockingCount: 1,
  errorCount: 1,
  warnCount: 1,
  conclusion: "发现 1 项阻断（其中 1 项必须修复），当前不可继续。",
  groupCounts: { blocking: 1, warning: 1, passed: 3 },
  passedChecks: [...SUMMARY.passedChecks, { key: "boneMapping", label: "骨骼映射完整性", summary: "17/17 已映射", status: "pass" }],
  blockers: SUMMARY.blockers.filter((b) => b.id !== "br-mapping"),
};
const state0 = { summary: normalized, selected: "br-mapping" };
const afterPass = applyRerunOutcome(state0, {
  findingId: "br-mapping",
  status: "passed",
  resolved: true,
  message: "单项复跑通过：已不再出现在最新结果中；摘要已自动更新。",
  ranAt: "2026-12-21 10:30:00",
  summary: passedSummary,
});
assert.equal(afterPass.rerun.status, "passed");
assert.equal(afterPass.rerun.resolved, true);
assert.equal(afterPass.rerun.message.includes("复跑通过"), true);
assert.equal(afterPass.summary.blockers.length, 2, "通过项应从阻断列表移除");
assert.equal(afterPass.summary.groupCounts.blocking, 1);
assert.equal(afterPass.summary.groupCounts.warning, 1);
assert.equal(afterPass.summary.groupCounts.passed, 3);
assert.equal(afterPass.selected, "br-foot", "选中项应自动落到下一条剩余项");
assert.equal(afterPass.rerun.ranAt, "2026-12-21 10:30:00");

// 4) 复跑未通过态：最新证据写入摘要，仍未通过项保持可定位
const stillFailing = {
  ...SUMMARY,
  blockers: SUMMARY.blockers.map((b) => (b.id === "br-roots" ? { ...b, actual: "<b>仍存在</b>：复跑后仍为 0.09 m" } : b)),
};
const afterFail = applyRerunOutcome(
  { summary: normalized, selected: "br-roots" },
  { findingId: "br-roots", status: "failed", resolved: false, message: "单项复跑未通过：仍然存在", ranAt: "2026-12-21 10:31:00", summary: stillFailing }
);
assert.equal(afterFail.rerun.status, "failed");
assert.equal(afterFail.rerun.resolved, false);
assert.equal(afterFail.summary.blockers.length, 3);
assert.equal(afterFail.selected, "br-roots");
assert.equal(afterFail.summary.blockers.find((b) => b.id === "br-roots").actual, "<b>仍存在</b>：复跑后仍为 0.09 m", "原文保留，由界面 esc() 转义");
assert.equal(afterFail.summary.groupCounts.blocking, 2);

// 5) 复跑请求失败态：保留当前摘要与选中项，给出人话错误，不丢报告
const failState = failedRerunState({ summary: normalized, selected: "br-roots" }, new Error("当前摘要只有 HTML 报告，没有可复跑的结果 JSON。"));
assert.equal(failState.summary, normalized, "失败时摘要对象应保持不变");
assert.equal(failState.selected, "br-roots");
assert.equal(failState.rerun.status, "error");
assert.ok(failState.rerun.message.includes("复跑单项检查失败"));
assert.ok(failState.rerun.message.includes("已保留当前摘要"));
assert.throws(() => applyRerunOutcome(state0, { status: "passed" }), /缺少更新后的摘要/);

// 6) 复跑参数：传 normalized summary + findingId + 最新 result / path
const args = buildRerunArgs(SUMMARY, "br-mapping", { result: { stage: "animation-gate" }, path: "/Users/demo/quality-reports/walk.html" });
assert.equal(args.id, "br-mapping");
assert.equal(args.path, "/Users/demo/quality-reports/walk.html");
assert.deepEqual(args.result, { stage: "animation-gate" });
assert.equal(args.summary.blockers.length, 3);
assert.equal(args.summary.blockers[0].findingId, "br-foot");
assert.throws(() => buildRerunArgs(SUMMARY, "missing"), /找不到这条阻断项/);

// 7) 前端源码守卫：findingsWorkbench 分组、资产 / 规则 / 证据、动作、复跑与转义
for (const token of [
  'from "./quality-workbench.js"',
  "groupFindings",
  "normalizeWorkbenchSummary",
  "findFinding",
  "buildRerunArgs",
  "applyRerunOutcome",
  "failedRerunState",
  "buildLocalFixSummary",
  'data-fw-group="${esc(groupKey)}"',
  'data-fw-group="${esc(key)}"',
  "fw-group-stats",
  "fw-finding-meta",
  "输入资产",
  "检查规则",
  "证据类型",
  "fw-evidence-panel",
  "fw-evidence-log",
  "fw-evidence-img",
  "fw-rerun-banner",
  'data-br-act="viewEvidence"',
  'data-br-act="locateArtifact"',
  'data-br-act="rerunCheck"',
  'data-br-act="localFixSummary"',
  'data-br-act="localFixSummaryAll"',
  'invoke("quality_evidence_preview"',
  'invoke("quality_rerun_check"',
  'invoke("quality_fix_summary"',
  'esc(item.inputAsset || "未记录")',
  'esc(item.checkRule || "—")',
  'esc(item.actual || "—")',
  'esc(p.preview || "证据内容为空")',
  'esc(BR.evidenceError)',
  'esc(r.message || "")',
  "BR.summary = next.summary",
  "BR.selected = next.selected",
  "BR.rerunState = failed.rerun",
  "BR.result = next.freshResult || null",
]) {
  assert.ok(main.includes(token), `src/main.js 缺少 ${token}`);
}
for (const old of ["data-br-act=\"select\"", "data-br-act=\"openEvidence\"", "data-br-act=\"copyEvidence\"", "data-br-act=\"toggleHandled\"", "data-br-act=\"recheck\"", 'class="vt-split br-split"', 'id="brBack"']) {
  assert.ok(main.includes(old), `旧版能力必须保留：${old}`);
}
assert.ok(!main.includes("innerHTML = `<pre class=\"fw-evidence-log\">${p.preview"), "证据日志必须 esc 转义");
assert.ok(!main.includes("fw-evidence-log\">${p.preview}"), "证据日志不能直接插值原文");

// 8) 样式守卫：分组卡片 / 证据预览 / 状态标签
for (const token of [
  ".fw-group",
  ".fw-group.blocking",
  ".fw-group.warning",
  ".fw-group.passed",
  ".fw-stat.blocking",
  ".fw-stat.warning",
  ".fw-stat.passed",
  ".fw-finding-meta",
  ".fw-evidence-kind.screenshot",
  ".fw-evidence-kind.log",
  ".fw-evidence-kind.report",
  ".fw-pass-item",
  ".fw-rerun-banner.ok",
  ".fw-rerun-banner.bad",
  ".fw-rerun-banner.error",
  ".fw-evidence-panel",
  ".fw-evidence-img",
  ".fw-evidence-log",
  ".fw-evidence-error",
]) {
  assert.ok(css.includes(token), `src/styles.css 缺少 ${token}`);
}

// 9) Rust 守卫：数据字段 / 工作台函数 / 命令 async + spawn_blocking + 注册 + 单测
for (const token of [
  "pub kind: String",
  "pub finding_id: String",
  "pub input_asset: String",
  "pub check_rule: String",
  "pub evidence_path: String",
  "pub evidence_kind: String",
  "pub struct PassedCheck",
  "pub struct BlockerGroupCounts",
  "pub passed_checks: Vec<PassedCheck>",
  "pub group_counts: BlockerGroupCounts",
  "pub fn is_allowed_evidence",
  "pub fn load_result_json",
]) {
  assert.ok(blockerReview.includes(token), `src-tauri/src/blocker_review.rs 缺少 ${token}`);
}
for (const token of [
  "pub fn finding_id",
  "pub fn evidence_path",
  "pub struct EvidencePreview",
  "pub fn evidence_preview",
  "pub struct RerunCheckOutcome",
  "pub fresh_result: Option<serde_json::Value>",
  "fresh_result: Some(fresh.clone())",
  "rerun_check_returns_fresh_result_for_chained_reruns",
  "pub fn resolve_fresh_result",
  "pub fn rerun_check_with_result",
  "pub fn rerun_check",
  "pub fn fix_summary",
  "data:{};base64,",
  "期望：",
  "实际：",
  "证据：",
  "修复动作：",
  "不要上传或删除用户文件",
  "summary_exposes_finding_id_asset_rule_evidence_and_groups",
  "rerun_check_success_updates_summary_and_marks_resolved",
  "rerun_check_failure_keeps_finding_and_updates_evidence",
  "rerun_check_rejects_missing_target_or_bad_result",
  "evidence_preview_reads_screenshot_and_log_and_rejects_arbitrary_paths",
  "fix_summary_contains_expected_actual_evidence_and_fix_action",
]) {
  assert.ok(qualityRs.includes(token), `src-tauri/src/quality.rs 缺少 ${token}`);
}
assert.ok(lib.includes("mod quality;"), "lib.rs 未注册 quality 模块");
for (const name of ["quality_rerun_check", "quality_evidence_preview", "quality_fix_summary"]) {
  const start = commands.indexOf(`pub async fn ${name}`);
  assert.ok(start > 0, `commands.rs 缺少 ${name}`);
  const chunk = commands.slice(start, start + 700);
  assert.ok(chunk.includes("spawn_blocking"), `${name} 必须 async + spawn_blocking`);
  assert.ok(lib.includes(`commands::${name}`), `lib.rs 未注册 ${name}`);
}
assert.ok(!commands.includes("std::process::Command::new(\"rm\""), "工作台不得删除用户文件");
assert.ok(!qualityRs.includes("reqwest") && !qualityRs.includes("http://") && !qualityRs.includes("https://"), "工作台必须纯本机不联网");

// 10) 冒烟守卫：桩命令、分组 / 证据预览 / 复跑成功 / 未通过 / 失败态 / 修复摘要
for (const token of [
  'case "quality_evidence_preview"',
  'case "quality_rerun_check"',
  'case "quality_fix_summary"',
  "window.__evidencePreviewArgs",
  "window.__rerunArgs",
  "window.__rerunMode",
  "window.__fixSummaryArgs",
  "window.__freshResult",
  'data-br-act="viewEvidence"',
  'data-br-act="locateArtifact"',
  'data-br-act="rerunCheck"',
  'data-br-act="localFixSummaryAll"',
  'data-fw-group="blocking"',
  'data-fw-group="passed"',
  ".fw-rerun-banner.ok",
  ".fw-rerun-banner.bad",
  ".fw-rerun-banner.error",
  "单项复跑通过",
  "单项复跑未通过",
  "已保留当前摘要",
  "本地修复摘要",
  "仅显示前段摘录",
  "evidenceKind",
  "findingId",
]) {
  assert.ok(smoke.includes(token), `scripts/ui_smoke.py 缺少 ${token}`);
}

// 11) 复跑串联：带回复跑后的最新结果 JSON，下一次复跑不回放旧结果
const carriedFresh = { stage: "animation-gate", checks: { boneMapping: { status: "pass" } }, issues: [] };
const chained = applyRerunOutcome(state0, {
  findingId: "br-mapping",
  status: "passed",
  resolved: true,
  message: "单项复跑通过",
  ranAt: "2026-12-21 10:32:00",
  summary: passedSummary,
  freshResult: carriedFresh,
});
assert.equal(chained.freshResult, carriedFresh, "应带回复跑后的最新结果 JSON");
const legacyOutcome = applyRerunOutcome(state0, {
  findingId: "br-mapping",
  status: "passed",
  summary: passedSummary,
});
assert.equal(legacyOutcome.freshResult, null, "旧后端未带 freshResult 时为 null，前端清空旧结果避免回放");
assert.equal(applyRerunOutcome(state0, { status: "passed", summary: passedSummary, freshResult: [1, 2] }).freshResult, null, "非对象 freshResult 必须丢弃");

console.log("quality-report: 11 组回归用例通过");
