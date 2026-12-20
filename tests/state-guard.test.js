/**
 * state-guard.test.js — 全局空状态护栏与恢复动作回归（纯 Node，不依赖浏览器）。
 * 覆盖：e.state 为 null、三类恢复动作（重载视图 / 回到项目列表 / 查看本地错误摘要）、
 * 连续崩溃计数与本机日志约束。纯逻辑镜像与源码断言结合；浏览器端到端见 scripts/ui_smoke.py。
 */
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const source = readFileSync(new URL("../src/main.js", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const smoke = readFileSync(new URL("../scripts/ui_smoke.py", import.meta.url), "utf8");

const EMPTY_STATE = Object.freeze({});
const cache = new WeakMap();
let lastPath = "S";
function safeState(value, fallback = EMPTY_STATE, path = "S") {
  if (value && typeof value === "object") return value;
  if (value === null || value === undefined) lastPath = String(path || "S").slice(0, 120);
  const key = fallback && typeof fallback === "object" ? fallback : EMPTY_STATE;
  if (!cache.has(key)) cache.set(key, Object.freeze({ ...key }));
  return cache.get(key);
}
function renderGuard(source, fallback = EMPTY_STATE, path = "render.state") {
  const host = safeState(source, null, path);
  if (host) return safeState(host.state, fallback, `${path}.state`);
  return safeState(null, fallback, path);
}
function readEventState(event, fallback = EMPTY_STATE, path = "event") {
  const e = safeState(event, null, path);
  if (!e) return safeState(null, fallback, path);
  if ("payload" in e) {
    const payload = safeState(e.payload, null, `${path}.payload`);
    if (!payload) return safeState(null, fallback, `${path}.payload`);
    if ("state" in payload) return safeState(payload.state, fallback, `${path}.payload.state`);
    lastPath = `${path}.payload`;
    return payload;
  }
  if (!("state" in e)) return safeState(e, fallback, path);
  return safeState(e.state, fallback, `${path}.state`);
}

// 1) e.state = null：事件读取与 render 入口都不再向下访问 null。
assert.deepEqual(readEventState({ state: null }, EMPTY_STATE, "popstate"), EMPTY_STATE);
assert.equal(lastPath, "popstate.state");
assert.deepEqual(readEventState(null, EMPTY_STATE, "event:forge://menu"), EMPTY_STATE);
assert.equal(lastPath, "event:forge://menu");
assert.deepEqual(renderGuard(null, EMPTY_STATE, "renderApp.S"), EMPTY_STATE);
assert.equal(lastPath, "renderApp.S");
const good = { state: { active: "demo" } };
assert.equal(renderGuard(good, EMPTY_STATE, "renderApp.S"), good.state);

// 2) 三类恢复动作都是本地动作：重载视图 / 回到项目列表 / 查看本地错误摘要。
const actions = ["rfReload", "rfBackToProjects", "rfViewSummary"];
const cardStart = source.indexOf('class="render-fallback recovery-card"');
assert.ok(cardStart >= 0, "恢复卡片必须存在");
const card = source.slice(cardStart, cardStart + 3200);
for (const id of actions) assert.ok(card.includes(`id="${id}"`), `恢复卡片缺少 ${id}`);
assert.equal((card.match(/<button class="btn/g) || []).length, 3, "恢复卡片只保留三个入口");
assert.ok(card.includes("rf-summary-panel"), "错误摘要并列面板必须存在");
assert.ok(source.includes('invokeCommand("list_ui_error_events"'), "摘要只读本机事件");
assert.ok(source.includes('invokeCommand("record_ui_error_event"'), "恢复动作写本机 bug 日志");
assert.ok(source.includes('invokeCommand("validateStateSnapshot"'), "重载动作校验本机快照");
for (const token of ["不上传", "不删用户文件", "不删除任何项目文件"]) {
  assert.ok(source.includes(token), `恢复入口必须说明本地边界：${token}`);
}

// 3) 全局 error / unhandledrejection 统一走恢复卡片，且恢复卡片自身有二次兜底。
for (const token of [
  'window.addEventListener("error"',
  'window.addEventListener("unhandledrejection"',
  'renderFailureUi("window-error"',
  'renderFailureUi("unhandled-rejection"',
  "function renderGuard(",
  "function withRenderBoundary(",
  "function renderFailureUi(",
]) {
  assert.ok(source.includes(token), `src/main.js 缺少 ${token}`);
}
assert.ok(css.includes(".render-fallback.recovery-card"), "恢复卡片样式必须存在");
assert.ok(css.includes(".rf-summary-panel"), "摘要并列面板样式必须存在");
assert.ok(smoke.includes("35-本地错误摘要"), "UI 冒烟必须检查恢复卡片与摘要");

// 4) 连续崩溃计数：5 秒内累计，窗口外重置；摘要可读且不含上传意图。
const streak = { count: 0, lastAt: 0 };
function noteCrash(now) {
  streak.count = now - streak.lastAt < 5000 ? streak.count + 1 : 1;
  streak.lastAt = now;
  return streak.count;
}
assert.equal(noteCrash(1000), 1);
assert.equal(noteCrash(4000), 2);
assert.equal(noteCrash(10000), 1);
assert.ok(source.includes("连续失败："), "摘要必须说明连续失败次数");
assert.ok(source.includes("上次正常视图："), "摘要必须说明上次正常视图");

console.log("state-guard: 全局空状态护栏与三类恢复动作回归通过");
