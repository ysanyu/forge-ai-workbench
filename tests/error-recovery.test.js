/**
 * 前端崩溃恢复与 TDZ 防护回归用例（纯函数 / 真实 TDZ 触发，不依赖浏览器 / Tauri）。
 * 覆盖：顶层取值失败（TDZ）、相同错误合并为错误码、恢复按钮行为、本机诊断文本、
 * 卡片 HTML 转义、惰性初始化入口，以及源码 / 样式 / Rust / 冒烟断言守卫。
 */
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  buildDevCrashLogEntry,
  classifyCrash,
  createCrashTracker,
  crashCardHtml,
  crashDiagnosticsText,
  crashRecoveryActions,
  errorCodeFor,
  executeRecoveryAction,
  extractTdzBinding,
  formatCrashLocation,
  isTdzError,
  lazyState,
  lazyValue,
  normalizeCrashModule,
  parseCrashLocation,
  runLazyInit,
} from "../src/error-recovery.js";

// 真实触发一次顶层 const 访问失败（TDZ）：与线上 Cannot access 'E' before initialization 同源。
function simulateTopLevelAccessFailure() {
  const read = () => E;
  const value = read();
  const E = 42;
  return value;
}

let tdzError = null;
try {
  simulateTopLevelAccessFailure();
} catch (e) {
  tdzError = e;
}
assert.ok(tdzError instanceof ReferenceError, "应真实触发 ReferenceError（TDZ）");
assert.match(tdzError.message, /Cannot access 'E' before initialization/i, `真实 TDZ 文案: ${tdzError.message}`);
assert.equal(isTdzError(tdzError.message), true);
assert.equal(extractTdzBinding(tdzError.message), "E");
assert.equal(classifyCrash("window-error", tdzError.message), "tdz_error");
const tdzCode = errorCodeFor("tdz_error", tdzError.message);
assert.match(tdzCode, /^FE-TDZ-[0-9A-F]{8}$/, `TDZ 错误码格式: ${tdzCode}`);
assert.equal(tdzCode, errorCodeFor("tdz_error", `  ${tdzError.message.replace(/ /g, "   ")}  `), "仅空白不同应得到同一个错误码");
assert.notEqual(tdzCode, errorCodeFor("tdz_error", "Cannot access 'P' before initialization"), "不同绑定名应是不同错误码");

// 惰性初始化：顶层只挂工厂，首次使用才执行；失败交给 onError 并回退，不打断模块求值。
let lazyCalls = 0;
const lazy = lazyValue(() => {
  lazyCalls += 1;
  return { ready: true };
});
assert.equal(lazyCalls, 0, "惰性工厂在调用前不应执行");
assert.deepEqual(lazy(), { ready: true });
assert.equal(lazyCalls, 1);
assert.equal(lazy().ready, true);
assert.equal(lazyCalls, 1, "惰性值应缓存");

let stateCalls = 0;
const proxied = lazyState(() => {
  stateCalls += 1;
  return { view: "auto", nested: { count: 1 } };
});
assert.equal(stateCalls, 0, "惰性状态指针在访问属性前不应构造");
assert.equal(proxied.view, "auto");
assert.equal(stateCalls, 1);
proxied.view = "work";
assert.equal(proxied.view, "work");
assert.equal(proxied.nested.count, 1);
assert.equal(stateCalls, 1, "多次读写只构造一次");

const caught = [];
const fallback = runLazyInit("theme.cache", simulateTopLevelAccessFailure, {
  fallback: "fallback",
  onError: (err, label) => caught.push({ err, label }),
});
assert.equal(fallback, "fallback", "顶层初始化失败应返回安全回退值");
assert.equal(caught.length, 1);
assert.equal(caught[0].label, "theme.cache");
assert.equal(isTdzError(caught[0].err.message), true);

// 相同错误合并为同一个错误码：重复出现累计 count / lastSeen，保留首次时间。
const tracker = createCrashTracker({ limit: 5 });
const baseInput = {
  source: "window-error",
  message: tdzError.message,
  stack: "ReferenceError: Cannot access 'E' before initialization\n    at boot (main.js:1:1)",
  view: "boot",
  statePath: "S.boot",
  taskStage: "idle",
  recentActions: ["启动应用", "读取配置"],
};
const first = tracker.record({ ...baseInput, at: 1000 });
assert.equal(first.code, tdzCode);
assert.equal(first.kind, "tdz_error");
assert.equal(first.count, 1);
assert.equal(first.merged, false);
assert.equal(first.merged, false);
const second = tracker.record({ ...baseInput, at: 2000, view: "proto" });
assert.equal(second.code, first.code, "相同错误必须归并到同一错误码");
assert.equal(second.merged, true);
assert.equal(second.count, 2);
assert.equal(second.lastSeen, 2000);
assert.equal(second.firstSeen, 1000, "首次出现时间应保留");
assert.equal(tracker.size(), 1, "相同错误只保留一条合并记录");
const other = tracker.record({ source: "js-error", message: "TypeError: null is not an object (evaluating 'e.state')", at: 3000 });
assert.notEqual(other.code, first.code);
assert.match(other.code, /^FE-NULL-[0-9A-F]{8}$/);
assert.equal(tracker.size(), 2);
assert.equal(tracker.get(first.code).count, 2);

// 恢复卡片固定三个并列动作：重载当前视图 / 回到项目列表 / 复制本机诊断。
const actions = crashRecoveryActions(second);
assert.deepEqual(actions.map((a) => a.id), ["reload_view", "back_to_projects", "copy_diagnostics"]);
assert.deepEqual(actions.map((a) => a.label), ["重载当前视图", "回到项目列表", "复制本机诊断"]);
assert.equal(actions[0].primary, true);
assert.equal(actions[1].primary, false);
assert.equal(actions[2].primary, false);
assert.deepEqual(actions.map((a) => a.buttonId), ["rfReload", "rfBackToProjects", "rfCopyDiagnostics"]);

// 恢复按钮行为：每个动作调用对应处理器；复制带本机诊断文本；未知动作不触发任何处理器。
const calls = [];
let copiedText = "";
const resultReload = await executeRecoveryAction("reload_view", second, {
  reload: (rec) => calls.push(`reload:${rec.code}`),
});
assert.equal(resultReload.ok, true);
const resultBack = await executeRecoveryAction("back_to_projects", second, {
  backToProjects: () => calls.push("back"),
});
assert.equal(resultBack.ok, true);
const resultCopy = await executeRecoveryAction("copy_diagnostics", second, {
  localSummary: "现场摘要",
  diagnosticsExtras: { localSummary: "发生位置：boot · 页面 boot" },
  copy: async (text) => {
    copiedText = text;
    calls.push("copy");
  },
});
assert.equal(resultCopy.ok, true);
assert.deepEqual(calls, [`reload:${tdzCode}`, "back", "copy"]);
assert.ok(copiedText.includes(tdzCode), "复制文本应含错误码");
assert.ok(copiedText.includes("出现次数：2"), `复制文本应含合并次数: ${copiedText}`);
assert.ok(copiedText.includes("仅本机，不上传"), "复制文本应说明仅本机");
assert.ok(copiedText.includes("触发页面：proto"));
assert.ok(copiedText.includes("状态路径：S.boot"));
const resultUnknown = await executeRecoveryAction("nope", second, {
  reload: () => calls.push("should-not-run"),
});
assert.equal(resultUnknown.ok, false);
assert.equal(calls.length, 3);

// 诊断文本 / 卡片 HTML：包含错误码、合并次数、三个按钮，且所有外部文案都转义。
const diagText = crashDiagnosticsText(second, { localSummary: "发生位置：boot" });
assert.ok(diagText.includes(tdzCode) && diagText.includes("出现次数：2"));
const evil = tracker.record({
  source: "window-error",
  message: 'ReferenceError: Cannot access \'E\' before initialization <img src=x onerror=alert(1)>',
  view: "<script>alert(1)</script>",
  statePath: "\"><b>x</b>",
  recentActions: ["<b>操作</b>"],
  at: 4000,
});
const html = crashCardHtml(evil, { dev: false, icon: () => "" });
assert.ok(html.includes(`data-error-code="${evil.code}"`), "卡片应带错误码");
assert.ok(html.includes("rf-error-code") && html.includes("已自动合并"));
assert.ok(html.includes('id="rfReload"') && html.includes('id="rfBackToProjects"') && html.includes('id="rfCopyDiagnostics"'));
assert.ok(html.includes("重载当前视图") && html.includes("回到项目列表") && html.includes("复制本机诊断"));
assert.ok(html.includes("查看本地错误摘要"), "摘要入口仍需保留（作为并列次要入口）");
assert.ok(!html.includes("<script>alert(1)</script>"), "卡片 HTML 必须转义远端 / 错误文案");
assert.ok(!html.includes("<img src=x"), "卡片 HTML 必须转义错误文案里的标签");
assert.ok(html.includes("&lt;script&gt;"), "应保留转义后的可读文本");

// 模块定位：解析 Chrome / Firefox / file:// / 打包产物堆栈首帧，并归一到相对模块路径。
assert.equal(normalizeCrashModule("http://localhost:1420/src/main.js"), "src/main.js");
assert.equal(normalizeCrashModule("file:///Users/me/forge/src/main.js"), "src/main.js");
assert.equal(normalizeCrashModule("http://localhost:1420/assets/index-abc.js?v=1#x"), "assets/index-abc.js");
assert.equal(normalizeCrashModule("main.js"), "main.js");
const loc1 = parseCrashLocation("ReferenceError: Cannot access 'E' before initialization\n    at boot (http://localhost:1420/src/main.js:2773:9)");
assert.deepEqual(loc1, {
  module: "src/main.js",
  file: "src/main.js",
  line: 2773,
  column: 9,
  functionName: "boot",
  raw: "at boot (http://localhost:1420/src/main.js:2773:9)",
});
assert.equal(formatCrashLocation(loc1), "src/main.js:2773:9 · boot");
const loc2 = parseCrashLocation("boot@http://localhost:1420/src/main.js:12:3");
assert.equal(loc2.module, "src/main.js");
assert.equal(loc2.line, 12);
assert.equal(loc2.column, 3);
assert.equal(loc2.functionName, "boot");
const loc3 = parseCrashLocation("", { filename: "http://localhost:1420/src/main.js", line: 20, column: 4 });
assert.equal(formatCrashLocation(loc3), "src/main.js:20:4");
assert.equal(parseCrashLocation("no frames"), null);
assert.equal(formatCrashLocation(null), "");

// 崩溃记录自动带模块定位；相同错误合并时保留 / 更新定位；诊断文本与卡片都展示（并转义）。
const locTracker = createCrashTracker();
const locRec = locTracker.record({
  source: "window-error",
  message: "ReferenceError: Cannot access 'E' before initialization",
  stack: "ReferenceError: Cannot access 'E' before initialization\n    at boot (http://localhost:1420/src/main.js:2773:9)",
  at: 1000,
});
assert.equal(locRec.moduleLocation, "src/main.js:2773:9 · boot");
const locSecond = locTracker.record({
  source: "window-error",
  message: "ReferenceError: Cannot access 'E' before initialization",
  moduleLocation: "src/main.js:3000:2 · render",
  at: 2000,
});
assert.equal(locSecond.merged, true);
assert.equal(locSecond.moduleLocation, "src/main.js:3000:2 · render");
const locDiag = crashDiagnosticsText(locSecond);
assert.ok(locDiag.includes("模块定位：src/main.js:3000:2 · render"), locDiag);
const locCard = crashCardHtml(locSecond, { dev: false, icon: () => "" });
assert.ok(locCard.includes('data-module-location="src/main.js:3000:2 · render"'), "卡片应展示模块定位");
assert.ok(locCard.includes("模块定位："), "卡片应带模块定位文案");
const evilLoc = locTracker.record({
  source: "window-error",
  message: "ReferenceError: Cannot access 'E' before initialization",
  stack: "at boot (http://localhost:1420/src/<img src=x>.js:1:2)",
  at: 3000,
});
const evilLocCard = crashCardHtml(evilLoc, { dev: false, icon: () => "" });
assert.ok(!evilLocCard.includes("<img src=x>"), "模块定位也必须转义");

// 开发态结构化日志条目：原始堆栈 + 模块定位 + 最近操作限长，只标本机。
const devEntry = buildDevCrashLogEntry(
  {
    code: locRec.code,
    kind: "tdz_error",
    source: "window-error",
    message: "Cannot access 'E' before initialization",
    view: "boot",
    statePath: "S.boot",
    taskStage: "boot",
    stack: locRec.stack,
    recentActions: ["启动", "渲染"],
  },
  { at: 1700000000000 },
);
assert.equal(devEntry.code, locRec.code);
assert.equal(devEntry.module, "src/main.js");
assert.equal(devEntry.line, 2773);
assert.equal(devEntry.column, 9);
assert.equal(devEntry.functionName, "boot");
assert.equal(devEntry.moduleLocation, "src/main.js:2773:9 · boot");
assert.equal(devEntry.at, new Date(1700000000000).toISOString());
assert.ok(devEntry.stack.includes("before initialization"));
assert.equal(devEntry.dev, true);
assert.equal(devEntry.localOnly, true);
assert.deepEqual(devEntry.recentActions, ["启动", "渲染"]);
const devCard = crashCardHtml(locRec, { dev: true, icon: () => "" });
assert.ok(devCard.includes("data-dev-log-badge"), "开发态卡片应提示堆栈写入结构化日志");

// 源码守卫：入口接入、统一 showRecoveryNotice、惰性初始化、样式类、Rust 命令与冒烟断言。
const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("../src/main.js", import.meta.url), "utf8");
for (const token of [
  'from "./error-recovery.js"',
  "function recordFrontendCrash(",
  "function showRecoveryNotice(",
  "function patchCrashUi(",
  "record_frontend_crash",
  "crashCardHtml(",
  "executeRecoveryAction(",
  "window.addEventListener(\"error\"",
  "window.addEventListener(\"unhandledrejection\"",
  "let P = lazyState(newProtoState)",
  "let U = lazyState(newUIState)",
  "let C = lazyState(newCodeTabState)",
  "const sysDark = lazyValue(",
  "function initThemeFromCache(",
  "function projectGroupPrefs(",
  "function globalLeaderLines(",
  "lazyValue(() => createToolInvoker(",
  "lazyValue(() => createCrashTracker())",
  "record_dev_crash_log",
  "parseCrashLocation(",
  "buildDevCrashLogEntry(",
  "moduleLocation",
]) {
  assert.ok(main.includes(token), `src/main.js 缺少 ${token}`);
}
for (const forbidden of [
  /^const projectGroupPrefs = loadProjectGroupPrefs\(\);/m,
  /^let globalLeaderLines = readGlobalLeaderLines\(\);/m,
  /^let P = newProtoState\(\);/m,
  /^let U = newUIState\(\);/m,
  /^let C = newCodeTabState\(\);/m,
  /^sysDark\?\.addEventListener/m,
  /^const invokeTool = createToolInvoker\(/m,
  /^const crashTracker = createCrashTracker\(\);/m,
]) {
  assert.ok(!forbidden.test(main), `顶层初始化入口应惰性化，不能再出现：${forbidden}`);
}
const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
for (const sel of [".rf-error-code", ".rf-merge-count", ".rf-diag-summary", ".rf-copy-diagnostics", ".rf-code-row", ".recovery-card.is-merged", ".rf-module-line", ".rf-module-badge"]) {
  assert.ok(css.includes(sel), `src/styles.css 缺少 ${sel}`);
}
const rustErr = readFileSync(new URL("../src-tauri/src/error_recovery.rs", import.meta.url), "utf8");
for (const token of ["pub fn error_code(", "pub fn merge_record(", "pub fn record_crash_in_dir(", "CrashKind::TdzError", "FE-{}-{:08X}", "pub fn parse_stack_location(", "pub fn append_dev_crash_log_in_dir(", "pub struct DevCrashLogEntry", "DEV_LOG_FILE", "module_location"]) {
  assert.ok(rustErr.includes(token), `error_recovery.rs 缺少 ${token}`);
}
const rustCommands = readFileSync(new URL("../src-tauri/src/commands.rs", import.meta.url), "utf8");
assert.ok(rustCommands.includes("pub async fn record_frontend_crash(") && rustCommands.includes("pub async fn list_frontend_crashes("));
assert.ok(rustCommands.includes("pub async fn record_dev_crash_log(") && rustCommands.includes("pub async fn list_dev_crash_logs("));
const rustLib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
assert.ok(rustLib.includes("mod error_recovery;") && rustLib.includes("commands::record_frontend_crash") && rustLib.includes("commands::list_frontend_crashes"));
assert.ok(rustLib.includes("commands::record_dev_crash_log") && rustLib.includes("commands::list_dev_crash_logs"));
const smoke = readFileSync(new URL("../scripts/ui_smoke.py", import.meta.url), "utf8");
for (const token of ["record_frontend_crash", "list_frontend_crashes", "rfCopyDiagnostics", "FE-TDZ-", "__frontendCrashes", "record_dev_crash_log", "list_dev_crash_logs", "__devCrashLogs", "data-module-location", "模块定位"]) {
  assert.ok(smoke.includes(token), `scripts/ui_smoke.py 缺少 ${token}`);
}
assert.ok(root.pathname.length > 0);
console.log("error-recovery: 8 组回归用例通过");
