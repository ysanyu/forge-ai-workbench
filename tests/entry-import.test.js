/**
 * 入口导入冒烟测试：按真实模块初始化顺序执行 src/main.js 的顶层初始化，
 * 覆盖 TDZ（Cannot access 'E' before initialization）与跨模块常量初始化顺序回归。
 *
 * 做法：先按 main.js 的 import 顺序加载纯逻辑模块，再把入口里的 import 改写成
 * 沙箱内模块引用 + 最小 DOM / Tauri 桩，在独立 vm 上下文里真正执行一遍顶层脚本。
 * 顶层初始化完成后 boot() 停在 bootstrap IPC 上（不进入真实渲染），因此任何
 * 顶层 ReferenceError / TDZ 都会直接抛出导致测试失败。
 */
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import vm from "node:vm";

const root = new URL("../", import.meta.url);
const mainSource = readFileSync(new URL("../src/main.js", import.meta.url), "utf8");
const helperFiles = [
  ["icons", "src/icons.js"],
  ["tool-contract", "src/tool-contract.js"],
  ["error-recovery", "src/error-recovery.js"],
  ["quality-acceptance", "src/quality-acceptance.js"],
  ["quality-workbench", "src/quality-workbench.js"],
  ["local-artifact", "src/local-artifact.js"],
  ["acceptance-checklist", "src/acceptance-checklist.js"],
  ["flow-checkpoint", "src/flow-checkpoint.js"],
  ["game-balance", "src/game-balance.js"],
  ["game-special", "src/game-special.js"],
  ["game-asset-library", "src/game-asset-library.js"],
  ["interest-card", "src/interest-card.js"],
  ["world-creator", "src/world-creator.js"],
  ["frame-atlas", "src/frame-atlas.js"],
  ["zero-anim", "src/zero-anim.js"],
  ["wardrobe", "src/wardrobe.js"],
  ["wardrobe-art", "src/wardrobe-art.js"],
  ["makeup-art", "src/makeup-art.js"],
  ["makeup-brush", "src/makeup-brush.js"],
  ["workbuddy-panel", "src/workbuddy-panel.js"],
];

// 1) 纯逻辑模块不能互相 import（无循环依赖），且按 main.js 的声明顺序加载成功。
for (const [, file] of helperFiles) {
  const text = readFileSync(new URL("../" + file, import.meta.url), "utf8");
  assert.ok(!/^\s*import\s+/m.test(text), `${file} 不应有顶层 import（避免循环依赖 / 初始化顺序问题）`);
}
const helperSpecifiers = [...mainSource.matchAll(/^import\s+(?:\{[^}]*\}|\w+)\s+from\s+["'](\.\/[^"']+\.js)["'];/gm)].map((m) => m[1]);
assert.deepEqual(
  helperSpecifiers,
  helperFiles.map(([, file]) => "./" + file.slice("src/".length)),
  "入口导入顺序应与 test 的模块初始化顺序一致",
);

const order = [];
const loadHelper = async (key) => {
  order.push(key);
  return import(`../src/${key}.js`);
};
const actualMods = {};
for (const [key] of helperFiles) actualMods[key] = await loadHelper(key);
assert.deepEqual(order, helperFiles.map(([key]) => key), "模块应按依赖顺序初始化");

// 2) 最小 DOM / Tauri 桩：只需让入口顶层与 boot() 的同步部分跑通。
function makeElement(tag = "div") {
  const el = {
    tagName: String(tag).toUpperCase(),
    id: "",
    className: "",
    dataset: {},
    style: {},
    hidden: false,
    disabled: false,
    value: "",
    title: "",
    textContent: "",
    innerHTML: "",
    children: [],
    classList: { add() {}, remove() {}, toggle() {}, contains() { return false; } },
    setAttribute() {},
    removeAttribute() {},
    getAttribute() { return null; },
    addEventListener() {},
    removeEventListener() {},
    appendChild() {},
    remove() {},
    querySelector() { return null; },
    querySelectorAll() { return []; },
    closest() { return null; },
    focus() {},
    blur() {},
    click() {},
    getBoundingClientRect() { return { left: 0, top: 0, right: 0, bottom: 0, width: 390, height: 844 }; },
    getContext() { return null; },
    offsetWidth: 390,
    offsetHeight: 844,
  };
  return el;
}

function makeSandbox({ dev = false } = {}) {
  const appEl = makeElement("div");
  const document = {
    readyState: "complete",
    body: makeElement("body"),
    documentElement: makeElement("html"),
    getElementById(id) { return id === "app" ? appEl : null; },
    querySelector() { return null; },
    querySelectorAll() { return []; },
    createElement(tag) { return makeElement(tag); },
    createElementNS(_ns, tag) { return makeElement(tag); },
    addEventListener() {},
    removeEventListener() {},
  };
  const mql = { matches: false, addEventListener() {}, removeEventListener() {} };
  const storage = new Map();
  const invokeCalls = [];
  const stubInvoke = (cmd, args) => {
    invokeCalls.push({ cmd, args });
    // 停在 bootstrap：不触发真实渲染（也不需要完整 DOM），但保留 IPC 调用证据。
    if (cmd === "bootstrap" || cmd === "list_projects") return new Promise(() => {});
    return Promise.resolve(null);
  };
  class Channel {
    constructor() {}
    onmessage() {}
  }
  const listen = async () => () => {};
  const sandbox = {
    console,
    setTimeout,
    clearTimeout,
    setInterval,
    clearInterval,
    requestAnimationFrame: (fn) => setTimeout(fn, 0),
    cancelAnimationFrame: clearTimeout,
    queueMicrotask,
    TextEncoder,
    TextDecoder,
    URL,
    URLSearchParams,
    encodeURIComponent,
    decodeURIComponent,
    atob: (s) => Buffer.from(String(s), "base64").toString("binary"),
    btoa: (s) => Buffer.from(String(s), "binary").toString("base64"),
    performance,
    navigator: { userAgent: "node-entry-import-smoke", clipboard: { writeText: async () => {} } },
    location: { href: "http://localhost/", protocol: "http:", host: "localhost" },
    localStorage: {
      getItem: (k) => (storage.has(k) ? storage.get(k) : null),
      setItem: (k, v) => storage.set(k, String(v)),
      removeItem: (k) => storage.delete(k),
    },
    document,
    matchMedia: () => mql,
    getComputedStyle: () => ({ getPropertyValue: () => "" }),
    addEventListener() {},
    removeEventListener() {},
    dispatchEvent() { return true; },
    __importMeta: { env: { DEV: !!dev } },
    __assets: new Proxy({}, { get: () => "" }),
    __entryMocks: { invokeCalls },
    __mods: {},
  };
  sandbox.window = sandbox;
  sandbox.self = sandbox;
  sandbox.globalThis = sandbox;
  const stubs = {
    "@tauri-apps/api/core": { invoke: stubInvoke, Channel },
    "@tauri-apps/api/event": { listen },
    "@tauri-apps/api/app": { getVersion: async () => "0.0.0" },
    "@tauri-apps/plugin-dialog": { open: async () => null, save: async () => null },
    "@tauri-apps/plugin-process": { relaunch: async () => {} },
  };
  sandbox.__stubs = stubs;
  return { sandbox, invokeCalls };
}

function rewriteImports(source) {
  let out = source.replace(/import\s+([^;"']+?)\s+from\s+["']([^"']+)["'];?/g, (_match, clause, spec) => {
    const trimmed = clause.trim();
    const names = trimmed.startsWith("{") && trimmed.endsWith("}")
      ? trimmed.slice(1, -1).split(",").map((s) => s.trim()).filter(Boolean).map((s) => {
        const parts = s.split(/\s+as\s+/);
        return parts.length === 2 ? `${parts[0]}: ${parts[1]}` : parts[0];
      }).join(", ")
      : "";
    if (spec.startsWith("@tauri-apps/")) {
      return names ? `const { ${names} } = __stubs[${JSON.stringify(spec)}];` : `const ${trimmed} = __stubs[${JSON.stringify(spec)}].default;`;
    }
    if (spec.startsWith("./assets/")) {
      return `const ${trimmed} = __assets[${JSON.stringify(spec)}] || "";`;
    }
    if (spec.startsWith("./") && spec.endsWith(".js")) {
      const key = spec.replace(/^\.\//, "").replace(/\.js$/, "");
      if (names) return `const { ${names} } = __mods[${JSON.stringify(key)}];`;
      return `const ${trimmed} = __mods[${JSON.stringify(key)}];`;
    }
    throw new Error(`未处理的 import：${spec}`);
  });
  out = out.replace(/import\s+["']([^"']+)["'];?/g, (_match, spec) => {
    if (spec.endsWith(".css")) return "";
    throw new Error(`未处理的副作用 import：${spec}`);
  });
  out = out.replace(/import\.meta/g, "__importMeta");
  // 最后一行 boot() 改成保留 Promise，便于捕获 boot() 同步段里的异步异常。
  out = out.replace(/\nboot\(\);\s*$/, "\nglobalThis.__entryBootPromise = boot();\n");
  assert.ok(out.includes("__entryBootPromise = boot()"), "入口末尾的 boot() 应被捕获为 Promise");
  return out;
}

async function runEntry({ dev = false } = {}) {
  const calls = { createCrashTracker: 0, createToolInvoker: 0 };
  const realErrorRecovery = actualMods["error-recovery"];
  const realToolContract = actualMods["tool-contract"];
  const mods = {
    ...actualMods,
    "error-recovery": {
      ...realErrorRecovery,
      createCrashTracker: (...args) => {
        calls.createCrashTracker += 1;
        return realErrorRecovery.createCrashTracker(...args);
      },
      lazyValue: realErrorRecovery.lazyValue,
    },
    "tool-contract": {
      ...realToolContract,
      createToolInvoker: (...args) => {
        calls.createToolInvoker += 1;
        return realToolContract.createToolInvoker(...args);
      },
    },
  };
  const { sandbox, invokeCalls } = makeSandbox({ dev });
  sandbox.__mods = mods;
  const context = vm.createContext(sandbox);
  vm.runInContext(rewriteImports(mainSource), context, { filename: "src/main.js" });
  // 等一轮微任务：boot() 的同步段若抛 TDZ 会落到 __entryBootPromise 上。
  const bootPromise = sandbox.__entryBootPromise;
  assert.ok(bootPromise && typeof bootPromise.then === "function", "入口应启动 boot()");
  let bootError = null;
  bootPromise.catch((err) => { bootError = err; });
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(bootError, null, `入口初始化 / boot 同步段不应抛错：${bootError?.stack || bootError}`);
  return { sandbox, calls, invokeCalls };
}

const prod = await runEntry({ dev: false });
assert.equal(prod.calls.createCrashTracker, 0, "入口顶层不应立即调用 createCrashTracker（应首次崩溃时惰性创建）");
assert.equal(prod.calls.createToolInvoker, 0, "入口顶层不应立即调用 createToolInvoker（应首次工具调用时惰性创建）");
assert.equal(prod.sandbox.__forgeStateGuard.isDev(), false, "生产态 isDev 应为 false");
assert.equal(prod.sandbox.__forgeStateGuard.view(), "boot");
assert.ok(prod.invokeCalls.some((c) => c.cmd === "bootstrap"), "boot() 应发出 bootstrap 调用");
// 惰性合并器首次查询才真正创建一次，之后复用同一实例。
assert.deepEqual(prod.sandbox.__forgeStateGuard.crashInfo(), []);
assert.deepEqual(prod.sandbox.__forgeStateGuard.crashInfo(), []);
assert.equal(prod.calls.createCrashTracker, 1, "崩溃合并器应只惰性创建一次并缓存");

const devRun = await runEntry({ dev: true });
assert.equal(devRun.sandbox.__forgeStateGuard.isDev(), true, "开发态 isDev 应为 true");
assert.equal(devRun.calls.createCrashTracker, 0, "开发态入口顶层同样不应立即创建崩溃合并器");
assert.equal(devRun.calls.createToolInvoker, 0, "开发态入口顶层同样不应立即创建工具调用器");

console.log("entry-import: 入口导入冒烟（模块初始化顺序 / 惰性跨模块常量 / prod & dev）通过");
