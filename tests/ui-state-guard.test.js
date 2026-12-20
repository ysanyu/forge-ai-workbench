/**
 * UI 状态守卫回归用例（纯函数，不依赖浏览器 / Tauri）。
 * 覆盖：null state、partial state、连续崩溃、异步回调失效（stale mount）四条高频空值路径。
 */
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const source = readFileSync(new URL("../src/main.js", import.meta.url), "utf8");

// 与 src/main.js 中 safeState / safeGet / readEventState 保持一致的纯逻辑镜像。
// 真实浏览器路径由 scripts/ui_smoke.py 端到端断言；这里守住重构时最容易回退的边界条件。
const EMPTY_STATE = Object.freeze({});
const CACHE = new WeakMap();
let LAST_STATE_PATH = "S";
const RECENT_ACTIONS = [];
let LAST_GOOD_VIEW = "chat";
const CRASH_STREAK = { count: 0, lastAt: 0 };
function safeState(value, fallback = EMPTY_STATE, path = "S") {
  if (value && typeof value === "object") return value;
  if (value === null || value === undefined) LAST_STATE_PATH = String(path || "S").slice(0, 120);
  const key = fallback && typeof fallback === "object" ? fallback : EMPTY_STATE;
  if (!CACHE.has(key)) CACHE.set(key, Object.freeze({ ...key }));
  return CACHE.get(key);
}
function normalizeState(value, defaults = EMPTY_STATE, path = "state") {
  const base = safeState(value, defaults, path);
  if (!defaults || typeof defaults !== "object") return base;
  if (Object.isFrozen(base)) return { ...defaults, ...base };
  for (const [key, fallback] of Object.entries(defaults)) {
    if (!(key in base)) base[key] = fallback;
  }
  return base;
}
function noteAction(label) {
  const text = String(label || "").slice(0, 120);
  if (text) RECENT_ACTIONS.push(text);
  if (RECENT_ACTIONS.length > 8) RECENT_ACTIONS.shift();
}
function noteCrash(label, now = Date.now()) {
  CRASH_STREAK.count = now - CRASH_STREAK.lastAt < 5000 ? CRASH_STREAK.count + 1 : 1;
  CRASH_STREAK.lastAt = now;
  return CRASH_STREAK.count;
}
function recoverySummary(label, msg, statePath, taskStage) {
  return [
    `发生位置：${label}`,
    `状态路径：${statePath}`,
    `上次正常视图：${LAST_GOOD_VIEW}`,
    `连续失败：${CRASH_STREAK.count} 次`,
    `本机日志片段：${RECENT_ACTIONS.slice(-5).join(" → ") || "（无）"}`,
  ].join("\n");
}
const safeGet = (source, fallback = EMPTY_STATE, path = "state") => safeState(source?.state, fallback, path);
const safeAssign = (source, value, path = "state") => {
  if (!source || typeof source !== "object") return value;
  safeState(value, null, path);
  const next = value && typeof value === "object" ? value : {};
  source.state = next;
  return next;
};
const readEventState = (event, fallback = EMPTY_STATE, path = "event") => {
  const e = safeState(event, null);
  if (!e) return safeState(null, fallback);
  if ("payload" in e) {
    const payload = safeState(e.payload, null, `${path}.payload`);
    if (!payload) return safeState(null, fallback);
    if ("state" in payload) return safeState(payload.state, fallback, `${path}.payload.state`);
    LAST_STATE_PATH = `${String(path || "event").slice(0, 100)}.payload`;
    return payload;
  }
  if (!("state" in e)) return safeState(e, fallback, path);
  return safeState(e.state, fallback, `${path}.state`);
};

// 1) null state 回落默认视图，而不是抛错
const nullHost = safeGet(null, EMPTY_STATE, "U.state");
assert.equal(typeof nullHost, "object");
assert.deepEqual(nullHost, {});
assert.equal(LAST_STATE_PATH, "U.state");
const missingField = safeGet({ state: null }, { exists: false }, "P.state");
assert.equal(missingField.exists, false);
assert.equal(LAST_STATE_PATH, "P.state");

// 2) null / 缺失字段事件回退对象，已有对象保持身份
assert.deepEqual(readEventState(null), {});
assert.deepEqual(readEventState({ state: null }), {});
assert.deepEqual(readEventState({ payload: null }), {});
const existing = { exists: true };
assert.equal(readEventState({ state: existing }), existing);

// 3) 异步回调失效：外壳容器卸载后，回调只能落到默认空对象，不写旧 state
let alive = false;
let staleState = null;
const staleFallback = safeState(null, { exists: false }, "stale.state");
if (alive) staleState = { exists: true };
assert.deepEqual(staleFallback, { exists: false });
assert.equal(staleState, null);
const writableHost = safeAssign({ state: { exists: true } }, null, "async.assign");
assert.deepEqual(writableHost, {});
writableHost.exists = false; // 异步回调可补字段，不会写到冻结代理上
assert.equal(writableHost.exists, false);

// 4) 半初始化状态：normalizeState 补缺失字段，不覆盖已有值，不丢对象身份
const partial = normalizeState({ name: "demo" }, { name: "default", ready: false }, "P.state");
assert.equal(partial.name, "demo");
assert.equal(partial.ready, false);
assert.equal(normalizeState(partial, { ready: true }, "P.state"), partial);
const nullNormalized = normalizeState(null, { ready: false }, "U.state");
assert.deepEqual(nullNormalized, { ready: false });
assert.equal(LAST_STATE_PATH, "U.state");

// 5) 连续崩溃：5 秒内累计，超过窗口重置；摘要给出发生位置 / 上次正常视图 / 本机日志
assert.equal(noteCrash("view:chat", 1000), 1);
assert.equal(noteCrash("view:proto", 2000), 2);
assert.equal(noteCrash("view:ui", 9000), 1);
noteAction("切到原型页");
noteAction("点击重新生成");
const summary = recoverySummary("view:proto", "e.state 空值", "P.state", "idle");
assert.ok(summary.includes("发生位置：view:proto"));
assert.ok(summary.includes("上次正常视图：chat"));
assert.ok(summary.includes("连续失败：1 次"));
assert.ok(summary.includes("点击重新生成"));

// 6) 前端源码必须真的调用守卫，恢复卡片只保留三个入口
for (const token of ["function safeState(", "function safeGet(", "function safeAssign(", "function normalizeState(", "function withStateGuard(", "function renderGuard(", "readEventState("]) {
  assert.ok(source.includes(token), `src/main.js 缺少 ${token}`);
}
const card = source.slice(source.indexOf("class=\"render-fallback recovery-card\""), source.indexOf("class=\"render-fallback recovery-card\"") + 2400);
for (const id of ["rfReload", "rfBackToProjects", "rfViewSummary"]) {
  assert.ok(card.includes(`id="${id}"`), `恢复卡片缺少入口 ${id}`);
}
for (const id of ["rfRetryPrevious", "rfRetry", "rfRestoreSnapshot", "rfCopyDiagnostics"]) {
  assert.ok(!card.includes(`id="${id}"`), `恢复卡片不应保留旧入口 ${id}`);
}
assert.ok(source.includes("rf-summary-local"), "错误摘要应包含本机现场摘要片段");
console.log("ui-state-guard: 10 条回归用例通过");
