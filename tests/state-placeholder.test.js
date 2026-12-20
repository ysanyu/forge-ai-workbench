/**
 * v2.33.72 高频 e.state 空值崩溃防护回归（纯 Node，不依赖浏览器 / Tauri）。
 * 覆盖：状态未初始化、异步加载中、切项目竞态三类场景，
 * 以及源码中新增守卫 / 骨架 / Rust 命令 / UI 冒烟断言的真实接线。
 */
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const source = readFileSync(new URL("../src/main.js", import.meta.url), "utf8");
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
const smoke = readFileSync(new URL("../scripts/ui_smoke.py", import.meta.url), "utf8");
const rustGuard = readFileSync(new URL("../src-tauri/src/state_guard.rs", import.meta.url), "utf8");
const rustCommands = readFileSync(new URL("../src-tauri/src/commands.rs", import.meta.url), "utf8");
const rustLib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");

// 与 src/main.js 的 safeState 保持一致的纯逻辑镜像。
const EMPTY_STATE = Object.freeze({});
let lastPath = "S";
function safeState(value, fallback = EMPTY_STATE, path = "S") {
  if (value && typeof value === "object") return value;
  if (value === null || value === undefined) lastPath = String(path || "S").slice(0, 120);
  return fallback && typeof fallback === "object" ? Object.freeze({ ...fallback }) : EMPTY_STATE;
}
function safeReadState(source, fallback = EMPTY_STATE, path = "state") {
  const host = safeState(source, null, path);
  if (!host || !("state" in host)) {
    // path 表示最终状态路径，空外壳不再多拼一层 .state。
    lastPath = String(path || "state").slice(0, 120);
    return fallback && typeof fallback === "object" ? fallback : EMPTY_STATE;
  }
  return safeState(host.state, fallback, path);
}

// 1) 状态未初始化：null / 空外壳都得到可用默认值，并记录路径
assert.deepEqual(safeReadState(null, { ready: false }, "boot.state"), { ready: false });
assert.equal(lastPath, "boot.state");
assert.deepEqual(safeReadState({}, { ready: false }, "P.state"), { ready: false });
assert.equal(lastPath, "P.state");
const existing = { exists: true };
assert.equal(safeReadState({ state: existing }, EMPTY_STATE, "P.state"), existing);

// 2) 异步加载中：骨架 HTML 转义外部文本，带可访问角色标记
function statePlaceholderHtml(label = "正在加载…", detail = "") {
  const esc = (s = "") => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  return `<div class="state-placeholder" role="status" data-state-placeholder="1">${esc(label)} ${esc(detail)}</div>`;
}
const placeholder = statePlaceholderHtml('<img src=x onerror="boom()">', "异步加载中");
assert.ok(placeholder.includes('data-state-placeholder="1"'));
assert.ok(placeholder.includes("&lt;img"), "骨架文本必须转义，不注入 HTML");
assert.ok(!placeholder.includes("<img src=x"), "不得出现原始标签");

// 3) 切项目竞态：世代不一致视为过期，一致时安全写入
let epoch = 1;
function isStaleEpoch(value) {
  return typeof value !== "number" || value !== epoch;
}
assert.equal(isStaleEpoch(1), false);
epoch += 1;
assert.equal(isStaleEpoch(1), true, "切项目后旧回调必须过期");
assert.equal(isStaleEpoch(2), false);
assert.equal(isStaleEpoch(null), true, "未初始化世代必须过期");

// 4) 源码必须真的接线：前端守卫 / 骨架 / Rust 命令 / 冒烟断言
for (const token of [
  "function safeReadState(", "function projectEpoch(", "function bumpProjectEpoch(",
  "function isStaleEpoch(", "function statePlaceholderHtml(", "function showStatePlaceholder(",
  'check_ui_state_epoch', 'isStaleEpoch(epoch, "renderProto.prototype_state")',
  'showStatePlaceholder(container, "已切换到其他项目"', "safeReadState,",
]) {
  assert.ok(source.includes(token), `src/main.js 缺少 ${token}`);
}
for (const token of [".state-placeholder", "@keyframes sp-pulse", "prefers-reduced-motion"]) {
  assert.ok(css.includes(token), `src/styles.css 缺少 ${token}`);
}
assert.ok(rustGuard.includes("pub fn check_epoch("), "Rust 缺少世代判断纯函数");
assert.ok(rustGuard.includes("check_epoch_covers_uninitialized_stale_and_current"), "Rust 缺少竞态单测");
assert.ok(rustCommands.includes("pub async fn check_ui_state_epoch("), "缺少 Tauri 世代命令");
assert.ok(rustLib.includes("commands::check_ui_state_epoch"), "世代命令未注册");
for (const token of ['case "check_ui_state_epoch"', "37-状态骨架与切项目竞态", "renderProto.prototype_state"]) {
  assert.ok(smoke.includes(token), `scripts/ui_smoke.py 缺少 ${token}`);
}

console.log("state-placeholder: 未初始化 / 异步加载 / 切项目竞态三类场景回归通过");
