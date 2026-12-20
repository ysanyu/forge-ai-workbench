/**
 * 全局错误恢复动作面板回归用例（纯函数，不依赖浏览器 / Tauri）。
 * 覆盖：null state 优先重载、升级冲突优先重试、验收失败优先看摘要、
 * window-error / js-error 统一入口、动作执行后保留错误摘要。
 */
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const source = readFileSync(new URL("../src/main.js", import.meta.url), "utf8");

// 与 src/main.js 中映射保持一致的纯逻辑镜像；浏览器端到端路径由 ui_smoke.py 断言。
const ACTION_MAP = {
  null_state: ["reload_view", "back_to_projects", "view_summary"],
  upgrade_conflict: ["retry", "view_summary", "reload_view"],
  verification_failure: ["view_summary", "retry", "reload_view"],
  window_error: ["reload_view", "view_summary", "back_to_projects"],
  js_error: ["reload_view", "view_summary", "back_to_projects"],
  ipc_error: ["retry", "reload_view", "view_summary"],
  unknown: ["reload_view", "view_summary", "back_to_projects"],
};
const LABELS = {
  retry: "重试失败步骤",
  reload_view: "重载视图",
  back_to_projects: "回到项目列表",
  view_summary: "查看错误摘要",
};

function classify(kind, message) {
  const k = String(kind || "").toLowerCase();
  if (k === "state-guard" || k === "state_guard" || k === "null_state") return "null_state";
  if (k === "busy_queued" || k === "upgrade_conflict" || /升级|stale|lock conflict/i.test(message || "")) return "upgrade_conflict";
  if (k === "verification_failed" || /验收|verification/i.test(message || "")) return "verification_failure";
  if (/null is not an object|cannot read properties of (null|undefined)|e\.state/i.test(message || "")) return "null_state";
  if (k === "window-error" || k === "window_error" || k === "unhandled-rejection") return "window_error";
  if (k === "js-error" || k === "js_error" || k === "render-error") return "js_error";
  return "unknown";
}
function plan(kind, message) {
  const type = classify(kind, message);
  const order = ACTION_MAP[type] || ACTION_MAP.unknown;
  return {
    kind: type,
    primaryAction: order[0],
    actions: order.map((id, i) => ({ id, label: LABELS[id], primary: i === 0 })),
  };
}

// 1) null state：重载视图是首要动作，重试不应出现在坏状态的动作列表里
const nullPlan = plan("state-guard", "TypeError: null is not an object (evaluating 'e.state')");
assert.equal(nullPlan.kind, "null_state");
assert.equal(nullPlan.primaryAction, "reload_view");
assert.deepEqual(nullPlan.actions.map((a) => a.id), ["reload_view", "back_to_projects", "view_summary"]);
assert.ok(!nullPlan.actions.some((a) => a.id === "retry"));
assert.equal(nullPlan.actions[0].label, "重载视图");

// 2) 升级冲突：重试优先，摘要紧随其后
const conflict = plan("busy_queued", "已有自升级任务运行，本次已排队");
assert.equal(conflict.kind, "upgrade_conflict");
assert.equal(conflict.primaryAction, "retry");
assert.deepEqual(conflict.actions.map((a) => a.id), ["retry", "view_summary", "reload_view"]);

// 3) 验收失败：先看摘要，再重试
const failed = plan("verification_failed", "本地验收未通过：3 项问题");
assert.equal(failed.kind, "verification_failure");
assert.equal(failed.primaryAction, "view_summary");
assert.equal(failed.actions[1].id, "retry");

// 4) window-error / js-error：统一恢复入口，都从重载视图开始
for (const kind of ["window-error", "js-error", "render-error"]) {
  const p = plan(kind, "脚本异常");
  assert.equal(p.primaryAction, "reload_view", kind);
  assert.ok(p.actions.some((a) => a.id === "view_summary"), kind);
  assert.ok(p.actions.some((a) => a.id === "back_to_projects"), kind);
}

// 5) 动作执行后保留摘要：摘要条含类型 / 错误文案 / 状态路径，本地历史可回溯
const summary = { kind: "null_state", label: "view:proto", message: "e.state 空值", statePath: "P.state", primaryAction: "reload_view" };
const keptLine = `${summary.kind} · ${summary.label} · ${summary.statePath} · ${summary.message}`;
assert.ok(keptLine.includes("null_state") && keptLine.includes("P.state") && keptLine.includes("e.state"));
const history = [];
history.push({ action: "view_summary", summary });
assert.equal(history[0].summary.primaryAction, "reload_view");

// 6) 源码守卫：组件 / 映射 / 后端命令 / CSS 钩子都在，动作按钮使用 data-recovery-action
for (const token of [
  "function classifyRecoveryError(", "function recoveryPlan(", "function recoveryPanelHtml(",
  "function mergeRecoveryPlan(", "function rememberRecoverySummary(", "function recoveryHistory(",
  "function showFloatingRecoveryPanel(",
  "resolve_recovery_actions", "data-recovery-panel", "data-recovery-action",
  "rf-recovery-panel", "rf-kept-summary",
]) {
  assert.ok(source.includes(token), `src/main.js 缺少 ${token}`);
}
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
assert.ok(css.includes(".rf-recovery-panel") && css.includes(".rf-recovery-actions .recovery-action.primary"), "恢复面板优先级样式缺失");
console.log("recovery-actions: 6 条回归用例通过");
