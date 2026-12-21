/**
 * 前端崩溃恢复与 TDZ（Temporal Dead Zone）防护 —— 纯逻辑模块。
 *
 * 背景：WebView 里偶发 `Cannot access 'E' before initialization`（顶层 const/let 在
 * 初始化前被别的初始化入口读到），JS 直接中断执行，页面白屏且没有任何可恢复入口。
 * 这里把「错误分类 / 稳定错误码 / 相同错误合并 / 恢复动作 / 本机诊断」收成不依赖
 * DOM 与 Tauri 的纯函数，便于：
 *   1. src/main.js 集中 showRecoveryNotice 复用；
 *   2. tests/error-recovery.test.js 直接 import 做回归（含真实 TDZ 触发）；
 *   3. Rust 侧 error_recovery.rs 用同一套 FNV-1a 算法生成相同错误码，便于雷达跨端聚合。
 *
 * 约定：所有函数只处理本机内存 / 字符串，不联网、不上传、不删除任何文件。
 */

export const RECOVERY_ACTION_META = Object.freeze({
  reload_view: {
    id: "reload_view",
    buttonId: "rfReload",
    label: "重载当前视图",
    hint: "重新载入工作台，不会删除或改动任何项目文件。",
    icon: "refresh-cw",
    primary: true,
  },
  back_to_projects: {
    id: "back_to_projects",
    buttonId: "rfBackToProjects",
    label: "回到项目列表",
    hint: "只清掉当前项目指针，重新选择项目；注册表与源码原样保留。",
    icon: "arrow-left",
    primary: false,
  },
  copy_diagnostics: {
    id: "copy_diagnostics",
    buttonId: "rfCopyDiagnostics",
    label: "复制本机诊断",
    hint: "复制错误码 / 触发页面 / 状态路径 / 最近操作，仅在本机，不会上传。",
    icon: "clipboard-check",
    primary: false,
  },
});

export const CRASH_KIND_LABEL = Object.freeze({
  tdz_error: "脚本初始化顺序异常（TDZ）",
  null_state: "界面状态错乱",
  ipc_error: "本机服务暂不可用",
  promise_error: "未处理的异步异常",
  render_error: "页面渲染异常",
  window_error: "页面脚本异常",
  unknown: "未预期的错误",
});

const KIND_PREFIX = Object.freeze({
  tdz_error: "TDZ",
  null_state: "NULL",
  ipc_error: "IPC",
  promise_error: "PROMISE",
  render_error: "RENDER",
  window_error: "WIN",
  unknown: "ERR",
});

const MAX_MESSAGE = 400;
const MAX_ENTRIES_DEFAULT = 80;

const TDZ_PATTERN = /cannot access\s+['"`]?([A-Za-z_$][\w$]*)['"`]?\s+before initialization/i;
const TDZ_FALLBACK_PATTERN = /before initialization/i;
const NULL_STATE_PATTERN = /null is not an object|cannot read properties of (null|undefined)|undefined is not an object|e\.state/i;
const IPC_PATTERN = /\bipc\b|invoke|network|fetch|本机服务/i;

/** 只保留前 max 个 Unicode 字符，避免把消息截半（与 Rust chars().take 对齐）。 */
export function clipChars(text, max = MAX_MESSAGE) {
  const chars = Array.from(String(text ?? ""));
  return chars.length > max ? chars.slice(0, max).join("") : chars.join("");
}

/** 判断是否为 TDZ（顶层 / 块级 const、let 在初始化前被访问）错误。 */
export function isTdzError(message) {
  const msg = String(message || "");
  return TDZ_PATTERN.test(msg) || TDZ_FALLBACK_PATTERN.test(msg);
}

/** 从 `Cannot access 'E' before initialization` 提取绑定名（如 E），提不到返回空串。 */
export function extractTdzBinding(message) {
  const msg = String(message || "");
  const m = TDZ_PATTERN.exec(msg);
  if (m && m[1]) return m[1].slice(0, 60);
  const loose = /cannot access\s+([^\s'"]{1,60})/i.exec(msg);
  return loose && loose[1] ? loose[1].replace(/[^A-Za-z0-9_$]/g, "").slice(0, 60) : "";
}

/**
 * 归一化错误文案：压缩空白 + 限长。相同错误（仅空白不同）合并为同一个错误码。
 * 注意：JS 与 Rust 必须用同一套规则，否则雷达聚合会对不上。
 */
export function normalizeCrashMessage(message) {
  const text = String(message ?? "").replace(/\s+/g, " ").trim();
  return clipChars(text, MAX_MESSAGE);
}

// ---------- 模块定位（开发态定位 / 下一轮复现） ----------
// 堆栈可能来自 Vite dev server（http://localhost:1420/src/main.js:1:2）、打包产物
// （assets/index-xxx.js:1:2）、file:// 或 Firefox 的 fn@url:line:col 格式。
// 这里只做纯字符串解析：归一到仓库相对模块路径 + 行 / 列 / 函数名，不访问网络与磁盘。

const LOCATION_FRAME_PATTERNS = [
  { re: /^\s*at\s+(?:async\s+)?(.+?)\s+\((.*?):(\d+):(\d+)\)\s*$/, fn: 1, file: 2, line: 3, col: 4 },
  { re: /^\s*at\s+(?:async\s+)?(.*?):(\d+):(\d+)\s*$/, fn: 0, file: 1, line: 2, col: 3 },
  { re: /^\s*(.*?)@(.*?):(\d+):(\d+)\s*$/, fn: 1, file: 2, line: 3, col: 4 },
];

/** 归一化模块路径：去掉协议 / 主机 / 查询串，优先保留 src/ 或 assets/ 相对路径。 */
export function normalizeCrashModule(raw) {
  let text = String(raw || "").trim();
  if (!text) return "";
  text = text.split("#")[0].split("?")[0];
  const scheme = /^(?:https?|file|tauri|asset|chrome-extension):\/\/(.*)$/i.exec(text);
  if (scheme) {
    const rest = scheme[1];
    const slash = rest.indexOf("/");
    text = slash >= 0 ? rest.slice(slash) : rest;
  } else if (/^[a-z][a-z0-9+.-]*:\/\//i.test(text)) {
    text = text.replace(/^[a-z][a-z0-9+.-]*:\/\/[^/]*/i, "");
  }
  text = text.replace(/\\/g, "/").replace(/\/\.\//g, "/").replace(/^\.\//, "").replace(/\/{2,}/g, "/");
  const srcHit = /(?:^|\/)(src\/.+)$/.exec(text);
  if (srcHit) return clipChars(srcHit[1], 160);
  const assetsHit = /(?:^|\/)(assets\/.+)$/.exec(text);
  if (assetsHit) return clipChars(assetsHit[1], 160);
  const parts = text.replace(/^\/+/, "").split("/").filter(Boolean);
  if (parts.length > 2) {
    const marker = parts.findIndex((p) => p === "dist" || p === "src" || p === "assets" || p === "node_modules");
    if (marker >= 0) return clipChars(parts.slice(marker).join("/"), 160);
    return clipChars(parts.slice(-2).join("/"), 160);
  }
  return clipChars(parts.join("/") || text, 160);
}

/**
 * 从错误堆栈中解析首个可定位帧：模块 / 行 / 列 / 函数名。
 * 解析不到堆栈帧时回退到事件给的 filename / line / column；完全没有位置时返回 null。
 */
export function parseCrashLocation(stack, opts = {}) {
  const lines = String(stack || "").split(/\r?\n/);
  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    for (const pat of LOCATION_FRAME_PATTERNS) {
      const m = pat.re.exec(line);
      if (!m) continue;
      const moduleName = normalizeCrashModule(m[pat.file]);
      if (!moduleName) continue;
      let fn = pat.fn ? String(m[pat.fn] || "").trim() : "";
      fn = fn.replace(/^async\s+/, "");
      if (fn === "async" || fn === "<anonymous>" || fn === "anonymous") fn = "";
      return {
        module: moduleName,
        file: moduleName,
        line: Math.max(0, Number(m[pat.line]) || 0),
        column: Math.max(0, Number(m[pat.col]) || 0),
        functionName: clipChars(fn, 120),
        raw: clipChars(trimmed, 240),
      };
    }
  }
  const fallbackFile = normalizeCrashModule(opts.filename || opts.file || opts.source || "");
  const fbLine = Math.max(0, Number(opts.line ?? opts.lineno) || 0);
  const fbCol = Math.max(0, Number(opts.column ?? opts.colno) || 0);
  if (fallbackFile || fbLine > 0) {
    return {
      module: fallbackFile,
      file: fallbackFile,
      line: fbLine,
      column: fbCol,
      functionName: clipChars(String(opts.functionName || opts.function || "").trim(), 120),
      raw: "",
    };
  }
  return null;
}

/** 给人看的模块定位：`src/main.js:2773:9 · boot`。解析不到返回空串。 */
export function formatCrashLocation(loc) {
  if (!loc) return "";
  const mod = String(loc.module || loc.file || "").trim();
  const line = Math.max(0, Number(loc.line) || 0);
  const col = Math.max(0, Number(loc.column) || 0);
  const fn = String(loc.functionName || "").trim();
  if (!mod && !line) return "";
  let text = mod || "未知模块";
  if (line > 0) text += `:${line}`;
  if (col > 0) text += `:${col}`;
  if (fn) text += ` · ${fn}`;
  return clipChars(text, 220);
}

/**
 * 开发态结构化崩溃日志条目：只含本机排查需要的字段（错误码 / 模块定位 / 原始堆栈 /
 * 触发页面 / 状态路径 / 最近操作），由 Rust `record_dev_crash_log` 追加写入
 * `local-insights/dev-crash-log.jsonl`。不含令牌、不上传、不删除任何文件。
 */
export function buildDevCrashLogEntry(record, extras = {}) {
  const r = record || {};
  const stack = clipChars(r.stack || extras.stack || "", 4000);
  const loc = extras.location || parseCrashLocation(stack, extras);
  const ts = Number(extras.at);
  const atMs = Number.isFinite(ts) && ts > 0 ? ts : Date.now();
  let at = "";
  try {
    at = new Date(atMs).toISOString();
  } catch {
    at = String(atMs);
  }
  const actions = Array.isArray(r.recentActions) && r.recentActions.length
    ? r.recentActions
    : (Array.isArray(extras.recentActions) ? extras.recentActions : []);
  return {
    at,
    code: clipChars(r.code || extras.code || "", 48),
    kind: clipChars(r.kind || extras.kind || "unknown", 40),
    source: clipChars(r.source || extras.source || "window-error", 80),
    message: clipChars(r.message || extras.message || "", MAX_MESSAGE),
    view: clipChars(r.view || extras.view || "boot", 80),
    statePath: clipChars(r.statePath || extras.statePath || "S", 120),
    taskStage: clipChars(r.taskStage || extras.taskStage || "idle", 80),
    module: clipChars(loc?.module || "", 160),
    line: Math.max(0, Number(loc?.line) || 0),
    column: Math.max(0, Number(loc?.column) || 0),
    functionName: clipChars(loc?.functionName || "", 120),
    moduleLocation: formatCrashLocation(loc),
    stack,
    recentActions: actions.slice(-8).map((x) => clipChars(x, 120)),
    dev: true,
    localOnly: true,
  };
}

/** 归类崩溃：TDZ 优先于通用 script error；null state / IPC / Promise 依次识别。 */
export function classifyCrash(source, message) {
  const src = String(source || "").trim().toLowerCase();
  const msg = String(message || "");
  if (isTdzError(msg)) return "tdz_error";
  if (src === "state-guard" || src === "state_guard" || src === "null_state" || NULL_STATE_PATTERN.test(msg)) {
    return "null_state";
  }
  if (src === "unhandled-rejection" || src === "unhandled_rejection" || src === "promise-rejection" || src === "promise_error") {
    return "promise_error";
  }
  if (src === "ipc_error" || src === "ipc-error") return "ipc_error";
  if (IPC_PATTERN.test(msg) && !NULL_STATE_PATTERN.test(msg)) return "ipc_error";
  if (src === "render-error" || src === "render_error" || src.startsWith("render:") || src.startsWith("view:")) {
    return "render_error";
  }
  if (src === "window-error" || src === "window_error" || src === "js-error" || src === "js_error" || src === "boot") {
    return "window_error";
  }
  return "unknown";
}

/** UTF-8 编码 + FNV-1a 32 位（与 Rust error_recovery.rs 保持逐字节一致）。 */
export function fnv1a32(text) {
  const str = String(text || "");
  const bytes = typeof TextEncoder !== "undefined"
    ? new TextEncoder().encode(str)
    : Uint8Array.from(Array.from(str, (c) => c.charCodeAt(0) & 0xff));
  let hash = 0x811c9dc5;
  for (let i = 0; i < bytes.length; i++) {
    hash ^= bytes[i];
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

/** 稳定错误码：`FE-<KIND>-<8位FNV>`；相同错误（归一化后）永远得到同一个码。 */
export function errorCodeFor(kind, message) {
  const k = CRASH_KIND_LABEL[kind] ? kind : "unknown";
  const normalized = normalizeCrashMessage(message);
  const hash = fnv1a32(`${k}|${normalized}`).toString(16).toUpperCase().padStart(8, "0");
  return `FE-${KIND_PREFIX[k] || "ERR"}-${hash}`;
}

/** 给人看的解释：哪里错了 + 可做什么；不摊原始堆栈。 */
export function crashReason(record) {
  const kind = record?.kind || "unknown";
  const code = record?.code || "";
  if (kind === "tdz_error") {
    const binding = extractTdzBinding(record?.message);
    return `页面初始化顺序异常${binding ? `（${binding} 在声明前被读取）` : ""}，脚本中断导致界面没有绘制。错误码 ${code} 已记录到本机；可以先重载当前视图，仍失败再回到项目列表，源码不会被改动。`;
  }
  if (kind === "null_state") {
    return `界面状态读取到了空值，页面暂时无法绘制。错误码 ${code} 已记录到本机；建议先重载当前视图或回到项目列表，项目文件不会被改动。`;
  }
  if (kind === "ipc_error") {
    return `本机服务暂时没有响应（错误码 ${code}）。请先重试或重载当前视图；仍失败可复制本机诊断。`;
  }
  if (kind === "promise_error") {
    return `有一个异步任务失败且没有被处理（错误码 ${code}），页面可能没有刷新完整。建议重载当前视图，项目文件不会被改动。`;
  }
  if (kind === "render_error") {
    return `页面渲染时遇到异常（错误码 ${code}），已记录到本机。可以重载当前视图或回到项目列表。`;
  }
  return `页面脚本遇到异常（错误码 ${code}），已记录到本机。建议先重载当前视图；反复出现可复制本机诊断。`;
}

/** 崩溃恢复卡片固定三个并列动作：重载当前视图 / 回到项目列表 / 复制本机诊断。 */
export function crashRecoveryActions(record) {
  void record;
  return [
    { ...RECOVERY_ACTION_META.reload_view, primary: true },
    { ...RECOVERY_ACTION_META.back_to_projects, primary: false },
    { ...RECOVERY_ACTION_META.copy_diagnostics, primary: false },
  ];
}

/**
 * 进程内崩溃合并器：同一错误码只保留一条记录，重复出现时累计 count / lastSeen，
 * 便于恢复卡片显示「已自动合并 N 次」，也避免日志被同一错误刷屏。
 */
export function createCrashTracker({ limit = MAX_ENTRIES_DEFAULT, now = () => Date.now() } = {}) {
  const entries = new Map();

  function snapshot(entry, merged) {
    return {
      ...entry,
      recentActions: entry.recentActions.slice(),
      merged: !!merged,
    };
  }

  function record(input = {}) {
    const source = String(input.source || input.kind || "window-error").slice(0, 80);
    const rawMessage = clipChars(String(input.message ?? input.error?.message ?? "未知错误").trim(), MAX_MESSAGE) || "未知错误";
    const kind = classifyCrash(source, rawMessage);
    const normalized = normalizeCrashMessage(rawMessage);
    const code = errorCodeFor(kind, rawMessage);
    const at = Number.isFinite(Number(input.at)) && Number(input.at) > 0 ? Number(input.at) : now();
    const existing = entries.get(code);
    if (existing) {
      existing.count += 1;
      existing.lastSeen = at;
      existing.message = rawMessage;
      existing.normalized = normalized;
      if (input.stack) existing.stack = clipChars(input.stack, 2000);
      if (input.moduleLocation) existing.moduleLocation = clipChars(input.moduleLocation, 200);
      if (input.view) existing.view = clipChars(input.view, 80);
      if (input.statePath) existing.statePath = clipChars(input.statePath, 120);
      if (input.taskStage) existing.taskStage = clipChars(input.taskStage, 80);
      if (Array.isArray(input.recentActions) && input.recentActions.length) {
        existing.recentActions = input.recentActions.slice(-8).map((x) => clipChars(x, 120));
      }
      entries.delete(code);
      entries.set(code, existing);
      return snapshot(existing, true);
    }
    const entry = {
      code,
      kind,
      kindLabel: CRASH_KIND_LABEL[kind] || CRASH_KIND_LABEL.unknown,
      source,
      message: rawMessage,
      normalized,
      count: 1,
      firstSeen: at,
      lastSeen: at,
      view: clipChars(input.view || "boot", 80),
      statePath: clipChars(input.statePath || "S", 120),
      taskStage: clipChars(input.taskStage || "idle", 80),
      recentActions: Array.isArray(input.recentActions)
        ? input.recentActions.slice(-8).map((x) => clipChars(x, 120))
        : [],
      stack: clipChars(input.stack || "", 2000),
      moduleLocation: clipChars(input.moduleLocation || formatCrashLocation(parseCrashLocation(input.stack || "", input)), 200),
      hint: "",
    };
    entry.hint = crashReason(entry);
    entries.set(code, entry);
    while (entries.size > limit) {
      const oldestKey = entries.keys().next().value;
      entries.delete(oldestKey);
    }
    return snapshot(entry, false);
  }

  function get(code) {
    const hit = entries.get(String(code || ""));
    return hit ? snapshot(hit, hit.count > 1) : null;
  }

  function list() {
    return Array.from(entries.values()).map((e) => snapshot(e, e.count > 1)).sort((a, b) => b.lastSeen - a.lastSeen);
  }

  return {
    record,
    get,
    list,
    size: () => entries.size,
    clear: () => entries.clear(),
  };
}

function fmtTime(ms) {
  const n = Number(ms);
  if (!Number.isFinite(n) || n <= 0) return "未知";
  try {
    return new Date(n).toLocaleString("zh-CN", { hour12: false });
  } catch {
    return String(n);
  }
}

/** 可复制的本机诊断文本：错误码 / 次数 / 页面 / 状态路径 / 最近操作 / 堆栈。仅本机，不上传。 */
export function crashDiagnosticsText(record, extras = {}) {
  const r = record || {};
  const locationText = r.moduleLocation || formatCrashLocation(parseCrashLocation(r.stack || "", extras));
  const lines = [
    "Forge 前端崩溃诊断（仅本机，不上传）",
    `错误码：${r.code || "未知"}`,
    `类型：${r.kind || "unknown"}（${CRASH_KIND_LABEL[r.kind] || CRASH_KIND_LABEL.unknown}）`,
    `出现次数：${Math.max(1, Number(extras.totalCount || r.count || 1))}（首次 ${fmtTime(r.firstSeen)} / 最近 ${fmtTime(r.lastSeen)}）`,
    `触发页面：${r.view || extras.view || "boot"}`,
    `状态路径：${r.statePath || extras.statePath || "S"}`,
    `任务阶段：${r.taskStage || extras.taskStage || "idle"}`,
    ...(locationText ? [`模块定位：${locationText}`] : []),
    `原因：${r.hint || crashReason(r)}`,
  ];
  const actions = Array.isArray(r.recentActions) && r.recentActions.length
    ? r.recentActions
    : (Array.isArray(extras.recentActions) ? extras.recentActions : []);
  lines.push(`最近操作：${actions.length ? actions.join(" → ") : "（无）"}`);
  if (extras.localSummary) lines.push(`现场摘要：\n${String(extras.localSummary).slice(0, 1200)}`);
  if (r.stack) lines.push(`堆栈：\n${String(r.stack).slice(0, 1600)}`);
  lines.push("说明：诊断文本只用于本地排查与复制给开发工具，不会自动上传。");
  return lines.join("\n");
}

function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}

/**
 * 恢复卡片 HTML（纯字符串，不碰 DOM）。所有来自错误 / 项目的文本都转义；
 * 主操作区固定三个按钮：重载当前视图 / 回到项目列表 / 复制本机诊断。
 */
export function crashCardHtml(record, opts = {}) {
  const r = record || {};
  const actions = crashRecoveryActions(r);
  const icon = typeof opts.icon === "function" ? opts.icon : () => "";
  const reason = opts.reason || r.hint || crashReason(r);
  const summary = opts.localSummary || crashDiagnosticsText(r, opts);
  const escapedSummary = escapeHtml(summary);
  const dev = !!opts.dev;
  const locationText = r.moduleLocation || formatCrashLocation(parseCrashLocation(r.stack || "", opts));
  const locationHtml = locationText
    ? `<p class="rf-module-line" data-module-location="${escapeHtml(locationText)}" title="首个报错位置（仅本机）">${icon("crosshair", 12)} 模块定位：<code>${escapeHtml(locationText)}</code></p>`
    : "";
  const detailText = dev ? (opts.devDetail || r.stack || reason) : (opts.detail || reason);
  const buttons = actions.map((a, i) => `
      <button class="btn${i === 0 ? " btn-primary" : ""}${a.id === "copy_diagnostics" ? " rf-copy-diagnostics" : ""}" id="${escapeHtml(a.buttonId)}" type="button"
        data-recovery-action="${escapeHtml(a.id)}" title="${escapeHtml(a.hint)}">${icon(a.icon, 14)} ${escapeHtml(a.label)}</button>`).join("");
  const count = Math.max(1, Number(r.count || 1));
  return `<div class="render-fallback recovery-card${count > 1 ? " is-merged" : ""}" role="alert"
    data-recovery-label="${escapeHtml(opts.label || r.kind || "error")}"
    data-error-code="${escapeHtml(r.code || "")}"
    data-error-count="${count}"
    data-state-path="${escapeHtml(r.statePath || "S")}"
    data-task-stage="${escapeHtml(r.taskStage || "idle")}"
    data-view="${escapeHtml(r.view || "boot")}"
    data-dev="${dev ? "1" : "0"}">
    <div class="rf-icon">${icon("circle-x", 26)}</div>
    <h2>这个页面暂时没能加载</h2>
    <p>${escapeHtml(reason)}</p>
    <div class="rf-code-row">
      <span class="rf-error-code" data-error-code="${escapeHtml(r.code || "")}" title="相同错误会自动合并到这个错误码">${icon("bug", 13)} ${escapeHtml(r.code || "FE-ERR")}</span>
      <span class="rf-merge-count" data-merge-count="${count}">已自动合并 ${count} 次</span>
      <span class="rf-kind-label">${escapeHtml(CRASH_KIND_LABEL[r.kind] || CRASH_KIND_LABEL.unknown)}</span>
      ${dev ? `<span class="rf-module-badge" data-dev-log-badge="1">开发态 · 堆栈写入本机结构化日志</span>` : ""}
    </div>
    <p class="rf-meta">触发页面：<code>${escapeHtml(r.view || "boot")}</code> · 状态路径：<code>${escapeHtml(r.statePath || "S")}</code> · 任务阶段：<code>${escapeHtml(r.taskStage || "idle")}</code></p>
    ${locationHtml}
    <p class="rf-hint">${escapeHtml(opts.hint || "错误已记录到本机诊断（不上传）。可使用下面三个入口恢复；反复出现可复制本机诊断。")}</p>
    <div class="rf-actions" role="group" aria-label="崩溃恢复入口">${buttons}
    </div>
    <div class="rf-diag-bar">
      <button class="btn-sm rf-summary-toggle" id="rfViewSummary" type="button" title="只读本机错误摘要，不上传任何内容">${icon("file-text", 13)} 查看本地错误摘要</button>
      <span class="rf-copy-status" id="rfCopyStatus" hidden></span>
    </div>
    <details class="rf-detail"><summary>${dev ? "技术细节（开发态：原始堆栈）" : "为什么会出现这个问题"}</summary><pre>${escapeHtml(detailText)}</pre></details>
    <pre class="rf-diag-summary" data-diag-summary>${escapedSummary}</pre>
    <div class="rf-kept-summary" id="rfKeptSummary" data-kept-summary hidden></div>
    ${opts.panelHtml || ""}
    <div class="rf-summary-panel" id="rfSummaryPanel" hidden></div>
  </div>`;
}

/** 纯逻辑的恢复按钮执行器：便于单测模拟三个按钮的行为与事件记录。 */
export async function executeRecoveryAction(actionId, record, handlers = {}) {
  const id = String(actionId || "");
  const rec = record || {};
  if (id === "reload_view") {
    if (typeof handlers.reload !== "function") return { ok: false, action: id, reason: "缺少重载入口" };
    await handlers.reload(rec);
    return { ok: true, action: id };
  }
  if (id === "back_to_projects") {
    if (typeof handlers.backToProjects !== "function") return { ok: false, action: id, reason: "缺少回到项目列表入口" };
    await handlers.backToProjects(rec);
    return { ok: true, action: id };
  }
  if (id === "copy_diagnostics") {
    const text = crashDiagnosticsText(rec, handlers.diagnosticsExtras || {});
    if (typeof handlers.copy === "function") {
      await handlers.copy(text, rec);
    } else if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
    } else {
      return { ok: false, action: id, reason: "当前环境不支持复制", text };
    }
    return { ok: true, action: id, text };
  }
  return { ok: false, action: id, reason: "未知恢复动作" };
}

/** 惰性初始化：首次调用才执行 factory，结果缓存；避免顶层初始化顺序引发 TDZ。 */
export function lazyValue(factory) {
  let ready = false;
  let value;
  return function getLazyValue() {
    if (!ready) {
      value = factory();
      ready = true;
    }
    return value;
  };
}

/**
 * 惰性状态指针：模块顶层只放一个轻量 Proxy，真正状态对象在首次读 / 写属性时才构造。
 * 这样顶层初始化入口不再依赖后续声明的常量；调用方仍可照常 `P.view`、`P = protoState(...)`。
 */
export function lazyState(factory) {
  let target = null;
  const ensure = () => {
    if (!target) target = factory();
    return target;
  };
  return new Proxy({}, {
    get(_t, prop) {
      const base = ensure();
      const value = base[prop];
      return typeof value === "function" ? value.bind(base) : value;
    },
    set(_t, prop, value) {
      ensure()[prop] = value;
      return true;
    },
    has(_t, prop) {
      return prop in ensure();
    },
    deleteProperty(_t, prop) {
      return delete ensure()[prop];
    },
    ownKeys() {
      return Reflect.ownKeys(ensure());
    },
    getOwnPropertyDescriptor(_t, prop) {
      const d = Reflect.getOwnPropertyDescriptor(ensure(), prop);
      return d ? { ...d, configurable: true } : undefined;
    },
  });
}

/**
 * 顶层安全初始化：把可能依赖顺序 / 浏览器存储的初始化包起来；失败时把错误交给
 * onError（例如 showRecoveryNotice）并返回 fallback，不让异常打断整个模块求值。
 */
export function runLazyInit(label, fn, { fallback = null, onError = null } = {}) {
  try {
    return fn();
  } catch (error) {
    if (typeof onError === "function") {
      try { onError(error, label); } catch (_) { /* 上报失败也不能再抛 */ }
    }
    return fallback;
  }
}
