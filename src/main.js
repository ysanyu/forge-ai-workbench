import "./styles.css";
import { invoke, Channel } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getVersion } from "@tauri-apps/api/app";
import { open, save } from "@tauri-apps/plugin-dialog";
import { relaunch } from "@tauri-apps/plugin-process";
import appIcon from "./assets/app-icon.png";
import workspaceHero from "./assets/workspace-hero.jpg";
import codeHero from "./assets/code-hero.jpg";
import uiAuditScript from "./assets/ui-audit.js?raw";
import { icon } from "./icons.js";

const app = document.getElementById("app");

// 新命令统一用 snake_case 命名；这里集中做 camelCase → snake_case 别名，
// 让界面代码和 Rust 命令保持同一套名字，冒烟桩也只需拦一个名字。
const invokeCommand = (name, args = {}) => invoke(
  name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase(),
  args
);


// 每个项目独立的对话状态。原来对话消息和「正在回答」都挂在全局 S 上，
// 切项目会把上一个项目的问答记录清空，而且所有项目会共用同一个运行态。
const chatByPath = new Map();
function newChatState() {
  return { messages: [], chatting: false, stopping: false, loaded: false, summary: "", compressed: false, estimate: null };
}
function chatState(path) {
  if (!path) return newChatState();
  if (!chatByPath.has(path)) chatByPath.set(path, newChatState());
  return chatByPath.get(path);
}
function activeChatState() {
  return chatState(S.active?.path);
}
/** 用某个项目自己的状态重置对话（新建项目 / 清空历史时用）。 */
function resetChatState(path, loaded = true) {
  chatByPath.set(path, { messages: [], chatting: false, stopping: false, loaded, summary: "", compressed: false, estimate: null });
}

// 全局状态
const S = {
  boot: null,
  projects: [],
  active: null,
  tab: "chat",
  toolsOpen: false, // 右侧主面板切到「工具库」工具箱版面
  toolPage: "", // 工具箱内的当前工具应用："" = 工具箱首页，"video" = 短视频解析导出
  generating: false,
  closedThinking: new Set(), // 被用户手动折叠的思考块 id（默认全部展开）
  closedAskDates: new Set(), // 被用户收起的提问记录日期（默认全部展开）
  pastedImages: [], // 输入框里粘贴的截图：{path, name, dataUrl}
};
// messages / chatting / stopping 都指向「当前项目」的对话状态。
// 切项目只换指针，另一个项目的消息和运行态原样留在 chatByPath 里。
Object.defineProperties(S, {
  messages: {
    get: () => activeChatState().messages,
    set: (v) => { activeChatState().messages = v; },
  },
  chatting: {
    get: () => !!activeChatState().chatting,
    set: (v) => { activeChatState().chatting = !!v; },
  },
  stopping: {
    get: () => !!activeChatState().stopping,
    set: (v) => { activeChatState().stopping = !!v; },
  },
});

// 最近发起过对话的项目：切走之后页签忙碌指示和「停止」仍能找到它
let chatProject = "";
// 非对话任务（原型 / UI）的停止防重点：按 kind|项目 区分，避免和对话运行态混用
const stoppingTasks = new Set();

// ---------- 工具函数 ----------
function esc(s = "") {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}
// 本地 bug 收集（默认开启）：只写本机应用数据目录，绝不上传 GitHub。
// 同一类错误前端先去重，后端再按 1 小时窗口去重；关闭收集开关后后端直接忽略。
const localBugSeen = new Set();
function reportLocalBug(kind, message, context = "") {
  const msg = String(message || "").trim().slice(0, 400);
  if (!msg) return;
  const sig = `${kind}|${msg}`;
  if (localBugSeen.has(sig)) return;
  if (localBugSeen.size > 100) localBugSeen.clear();
  localBugSeen.add(sig);
  invoke("local_record_bug", {
    kind: String(kind || "ui-error"),
    message: msg,
    context: String(context || "").slice(0, 400),
  }).catch(() => {});
}
function toast(msg, type = "") {
  document.querySelector(".toast")?.remove();
  const el = document.createElement("div");
  el.className = `toast ${type}`;
  const toastIco = type === "success" ? "circle-check" : type === "error" ? "circle-x" : "info";
  el.innerHTML = `<span class="toast-ico">${icon(toastIco, 16)}</span><span>${esc(msg)}</span>`;
  document.body.appendChild(el);
  setTimeout(() => el.remove(), 3200);
  if (type === "error") reportLocalBug("ui-error", msg, "toast");
}
function fmtDate(iso) {
  if (!iso) return "";
  const d = new Date(iso);
  if (isNaN(d)) return "";
  return `${d.getMonth() + 1}/${d.getDate()} ${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}
/** 消息气泡上的时间：MM-DD HH:MM（日期 + 时分） */
function fmtMsgTime(ts) {
  if (!ts) return "";
  const d = new Date(ts);
  if (isNaN(d)) return "";
  const p = (n) => String(n).padStart(2, "0");
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}
/** 本地日期分组键：YYYY-MM-DD */
function localDateKey(ts) {
  if (!ts) return "未知日期";
  const d = new Date(ts);
  if (isNaN(d)) return "未知日期";
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** 停止当前项目正在跑的某一类任务（chat / prototype / ui）。 */
async function stopTask(kind) {
  // 对话按项目隔离：优先停「当前项目正在跑的那轮」，否则停最近发起对话的项目
  const path = kind === "chat"
    ? (S.active?.path && chatState(S.active.path).chatting ? S.active.path : chatProject || S.active?.path)
    : S.active?.path;
  if (!path) return;
  const session = kind === "chat" ? chatState(path) : null;
  const key = `${kind}|${path}`;
  if (stoppingTasks.has(key) || session?.stopping) return;
  const label = { chat: "对话", prototype: "原型任务", ui: "UI 任务", code: "代码任务" }[kind] || "任务";
  stoppingTasks.add(key);
  if (session) {
    session.stopping = true;
    if (S.active?.path === path && kind === "chat") updateComposerState();
  }
  try {
    const stopped = await invoke("stop_task", { project: path, kind });
    if (stopped) toast(`正在停止${label}…`);
    else toast(`没有正在跑的${label}`, "error");
  } catch (e) {
    toast(`停止失败：${e}`, "error");
  } finally {
    stoppingTasks.delete(key);
    if (session) {
      session.stopping = false;
      if (S.active?.path === path && kind === "chat") updateComposerState();
    }
  }
}

// 原型 / UI 进度面板里的「停止」按钮（面板重绘频繁，用事件委托）
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-stop-task]");
  if (!b) return;
  e.preventDefault();
  stopTask(b.dataset.stopTask);
});
// 预览区左侧「思考过程」浮窗：可以往左收成窄条，不挡原型预览
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-proto-fold]");
  if (!b) return;
  e.preventDefault();
  P.overlayCollapsed = !P.overlayCollapsed;
  const overlay = document.getElementById("protoProgressOverlay");
  if (!overlay) return;
  overlay.classList.toggle("is-collapsed", P.overlayCollapsed);
  const toggle = document.getElementById("protoOverlayToggle");
  if (toggle) {
    toggle.textContent = P.overlayCollapsed ? "›" : "‹";
    toggle.title = P.overlayCollapsed ? "展开思考过程" : "收起思考过程（往左）";
  }
});
// 首版骨架失败后，点右侧「重试」从失败页继续跑；已完成的页面不重复
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-skel-retry]");
  if (!b) return;
  e.preventDefault();
  const path = S.active?.path;
  if (path) void retrySkeletonTask(path);
});
// 首版骨架完成后，小任务列表会收起；点「展开/收起小任务」就地重绘线索目录
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-skel-toggle]");
  if (!b) return;
  e.preventDefault();
  const p = protoState(S.active?.path);
  if (!p.skeletonTask) return;
  p.skeletonTask.collapsed = !p.skeletonTask.collapsed;
  updateProtoCluesDom(p);
});
function avatarColor(name = "") {
  const colors = ["#3a7bd5", "#5b8cff", "#7b5bff", "#2e9e7b", "#c9782a", "#b84b8a"];
  let h = 0;
  for (const c of name) h = c.charCodeAt(0) + ((h << 5) - h);
  return colors[Math.abs(h) % colors.length];
}
function projectName(path) {
  return S.projects.find((p) => p.path === path)?.name || "项目";
}

// ---------- 主题（浅色 / 深色 / 跟随系统） ----------
// 真值存本机配置（update_settings 的 theme），localStorage 只是首屏缓存：
// 不等 bootstrap 回来就先把 <html data-theme> 定好，避免启动时闪一下深色。
const THEME_MODES = ["system", "light", "dark"];
const THEME_LABEL = { system: "跟随系统", light: "浅色", dark: "深色" };
const THEME_KEY = "forge.theme";
const sysDark = window.matchMedia?.("(prefers-color-scheme: dark)") || null;

let themeMode = "system";

function resolveTheme(mode = themeMode) {
  if (mode === "light" || mode === "dark") return mode;
  return sysDark?.matches ? "dark" : "light";
}

/** 应用主题。persist=true 时同步写回本机配置（菜单/设置里点的那次）。 */
function applyTheme(mode, { persist = false } = {}) {
  themeMode = THEME_MODES.includes(mode) ? mode : "system";
  document.documentElement.dataset.theme = resolveTheme();
  try {
    localStorage.setItem(THEME_KEY, themeMode);
  } catch {
    /* 隐私模式写不进去也不影响使用 */
  }
  // 设置页若开着，把分段控件的高亮跟上
  document.querySelectorAll(".theme-seg .seg-btn").forEach((b) => {
    b.classList.toggle("on", b.dataset.themeMode === themeMode);
  });
  if (persist) invoke("update_settings", { theme: themeMode }).catch(() => {});
}

// 系统外观变了：只有「跟随系统」才需要跟着重算，手选的浅/深不动
sysDark?.addEventListener?.("change", () => {
  if (themeMode === "system") applyTheme("system");
});

// 首屏先套缓存值（bootstrap 回来后会以配置为准再套一次）
try {
  const cached = localStorage.getItem(THEME_KEY);
  if (cached) applyTheme(cached);
} catch {
  /* 读不到就按跟随系统走 */
}

function themeBtnIcon() {
  if (themeMode === "system") return icon("sun-moon", 18);
  return themeMode === "light" ? icon("sun", 18) : icon("moon", 18);
}

/** 换页签。原生菜单、顶栏按钮、快捷键都走这里，行为只有一份。 */
function switchTab(name) {
  if (!["chat", "spec", "design", "proto", "ui", "code", "bugs", "logs"].includes(name)) return;
  if (name === "design" && S.active?.kind !== "minigame") {
    toast("玩法设计卡只用于小游戏项目", "info");
    return;
  }
  if (name === "spec" && S.active?.kind === "minigame") {
    toast("小游戏请使用「玩法」页的玩法设计卡", "info");
    return;
  }
  S.toolsOpen = false;
  S.toolPage = "";
  S.tab = name;
  // 点页签视作「离开当前面板」，下次回来直接看列表/预览而不是停留在子页面
  T.settings = false;
  T.detail = null;
  P.view = "auto";
  U.view = "auto";
  renderApp();
}

/** 原生菜单（Rust 侧 emit 的 forge://menu）→ 前端动作 */
async function handleMenuAction(id) {
  if (!id) return;
  if (id.startsWith("tab-")) return switchTab(id.slice(4));
  if (id.startsWith("theme-")) {
    const mode = id.slice(6);
    applyTheme(mode, { persist: true });
    renderApp();
    toast(`主题：${THEME_LABEL[mode] || "跟随系统"}`, "success");
    return;
  }
  if (id === "new-project") return openGenerator();
  if (id === "import-project") return openImport();
  if (id === "record-toggle") return toggleRecording();
  if (id === "open-toolbox") {
    S.toolsOpen = true;
    S.toolPage = "";
    renderApp();
    return;
  }
  if (id.startsWith("tool-")) {
    const tool = id.slice(5);
    if (["video", "blender", "sculta", "creator", "radar"].includes(tool)) {
      S.toolsOpen = true;
      S.toolPage = tool;
      renderApp();
      return;
    }
  }
  if (id === "settings") return openSettings();
  if (id === "about") return openAbout();
  if (id === "check-update") return checkUpdateManually();
  if (id === "shortcuts") return openShortcuts();
}

let menuBound = false;
function bindNativeMenu() {
  if (menuBound) return;
  menuBound = true;
  // 浏览器里跑（桩/预览）没有 event 插件，失败就算了，不影响页面
  listen("forge://menu", (e) => handleMenuAction(e.payload)).catch(() => {});
  // 后端拦截了关闭动作（还有任务在跑）→ 弹中文确认框
  listen("forge://quit-request", (e) => showQuitConfirm(e.payload)).catch(() => {});
  // 代码页内置终端输出 / 退出事件
  listen("forge://terminal", (e) => handleTerminalEvent(e.payload)).catch(() => {});
}

// ---------- 页签忙碌指示 ----------
// 三个页签各自对应一件事在做：对话生成、原型解析、UI 分析/复刻。
// 转圈跟着「这个页签的业务真的在跑」走，而不是跟着当前停留的页签走——
// 用户在原型页等解析时，对话页签如果真在跑也应该转。
function tabBusyState() {
  const path = S.active?.path;
  const p = path ? protoState(path) : null;
  const u = path ? uiState(path) : null;
  const c = path ? codeState(path) : null;
  const v = path ? verifyState(path) : null;
  return {
    chat: !!S.chatting || !!S.generating,
    proto: !!(p && (p.importing || p.editing || p.replicating || protoTaskActive(p))),
    ui: !!(u && (u.analyzing || u.replicating || u.pageWorking || u.designing)),
    code: !!(c && (c.reviewing || c.fixing)) || !!(v && v.busy),
  };
}

/** 只改 class、不重绘整页：重绘会打断正在输出的界面 */
function syncTabBusy() {
  const busy = tabBusyState();
  document.querySelectorAll(".tab[data-tab]").forEach((el) => {
    el.classList.toggle("loading", !!busy[el.dataset.tab]);
  });
}

// ---------- 完成通知 ----------
/**
 * 解析/对话跑完时发系统通知。
 * 只在窗口不在前台时发：用户正盯着屏幕看的时候再弹一条横幅纯属打扰。
 */
async function notifyDone(title, body) {
  try {
    const { isPermissionGranted, requestPermission, sendNotification } = await import(
      "@tauri-apps/plugin-notification"
    );
    let granted = await isPermissionGranted();
    if (!granted) granted = (await requestPermission()) === "granted";
    if (granted) sendNotification({ title, body });
  } catch {
    /* 通知插件不可用（浏览器预览 / 未授权）：静默跳过，不影响结果 */
  }
}

// ---------- 解析耗时 ----------
/** 38 秒 / 1 分 12 秒 / 1 小时 3 分 */
function fmtDuration(ms) {
  if (!ms || ms < 0) return "";
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s} 秒`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} 分 ${s % 60} 秒`;
  return `${Math.floor(m / 60)} 小时 ${m % 60} 分`;
}

/** 项目条目的耗时徽标：原型解析 / UI 分析各自的用时 */
function durationBadges(p) {
  const out = [];
  if (p?.protoDurationMs) out.push(`<span class="p-dur" title="上次原型解析用时">${icon("clock", 11)} 原型 ${esc(fmtDuration(p.protoDurationMs))}</span>`);
  if (p?.uiDurationMs) out.push(`<span class="p-dur" title="上次 UI 设计稿分析用时">${icon("clock", 11)} UI ${esc(fmtDuration(p.uiDurationMs))}</span>`);
  return out.join("");
}

// ---------- 退出确认 ----------
let quitDialog = null;

/**
 * 后端在关窗时发现还有任务在跑，会拦下来并把这个清单发过来。
 * 这里把「会被中止的东西」一条条列清楚，确认后才真正退出（子进程也一并结束）。
 */
function showQuitConfirm(tasks) {
  const list = Array.isArray(tasks) ? tasks : [];
  quitDialog?.remove();
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal" style="width:440px">
      <div class="modal-head">
        <h2>还有任务没跑完</h2>
        <button class="icon-btn" id="qClose">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="cf-msg">
          现在退出会<b>中止下面这些正在进行的工作</b>，已经生成的部分会保留，没生成的不会补：
        </div>
        <div class="quit-list">
          ${list
            .map(
              (t) =>
                `<div class="quit-row"><span class="quit-dot"></span><span class="quit-label">${esc(t.label || t.kind || "任务")}</span><span class="quit-time">已 ${esc(fmtDuration((t.secs || 0) * 1000)) || "0 秒"}</span></div>`
            )
            .join("") || `<div class="quit-row"><span class="quit-label">有任务正在运行</span></div>`}
        </div>
        <div class="cf-msg" style="margin-top:12px;color:var(--muted-2);font-size:12px">
          对应的 claude 进程也会一起结束，不会留在后台继续跑。
        </div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="qCancel">继续等待</button>
        <button class="btn btn-danger" id="qQuit">退出并中止</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  quitDialog = overlay;
  const close = () => {
    overlay.remove();
    quitDialog = null;
  };
  document.getElementById("qClose").onclick = close;
  document.getElementById("qCancel").onclick = close;
  document.getElementById("qQuit").onclick = async () => {
    const btn = document.getElementById("qQuit");
    btn.disabled = true;
    btn.textContent = "正在结束…";
    try {
      await invoke("quit_app");
    } catch (e) {
      close();
      toast(`退出失败：${e}`, "error");
    }
  };
  // 默认焦点给「继续等待」：误按回车不该把正在跑的活掐掉
  document.getElementById("qCancel").focus();
}

// ---------- 版本更新 ----------
// 只做「检查 + 告知 + 打开下载页」，不做静默替换二进制：包没做代码签名时
// 自动覆盖安装很容易留下个半残的 app，用户下次直接起不来，代价远大于手动点两下。
// 用户点过「忽略此版本」就把版本号记在本地，同一个版本不再自动打扰；
// 手动检查不受这个限制——主动点说明他就是想知道。
const UPDATE_SKIP_KEY = "forge.skipUpdate";

/** 极简 markdown：只认标题、列表、加粗、行内代码。
 *  Release 说明就那么几种写法，上完整解析器反而多一份注入面和几百 KB。 */
function renderNotes(md) {
  const inline = (s) =>
    esc(s)
      .replace(/\*\*(.+?)\*\*/g, "<b>$1</b>")
      .replace(/`([^`]+)`/g, "<code>$1</code>");
  const out = [];
  let inList = false;
  const closeList = () => {
    if (inList) {
      out.push("</ul>");
      inList = false;
    }
  };
  for (const raw of md.split("\n")) {
    const line = raw.trimEnd();
    const li = line.match(/^\s*[-*]\s+(.*)$/);
    if (li) {
      if (!inList) {
        out.push("<ul>");
        inList = true;
      }
      out.push(`<li>${inline(li[1])}</li>`);
      continue;
    }
    closeList();
    const h = line.match(/^#{1,6}\s+(.*)$/);
    if (h) {
      out.push(`<div class="upd-notes-h">${inline(h[1])}</div>`);
      continue;
    }
    if (!line.trim()) continue;
    out.push(`<div>${inline(line)}</div>`);
  }
  closeList();
  return out.join("");
}

/** 把 Promise 包一层超时，避免「检查更新包」在弱网/404 时无限转圈。 */
function withTimeout(promise, ms, message) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(message)), ms);
    promise.then(
      (v) => {
        clearTimeout(timer);
        resolve(v);
      },
      (e) => {
        clearTimeout(timer);
        reject(e);
      }
    );
  });
}

function fmtBytes(n) {
  if (!n || n < 0) return "0 B";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/**
 * 应用内更新：清单和安装包都从 `api.github.com` 取（不经过 github.com），
 * 下载 / 验签 / 替换由 Rust 侧 updater 完成，进度用 `forge://update-progress` 推过来。
 *
 * 获取清单最多等 20 秒，避免弱网时按钮永远停在「检查安装包…」；失败时明确报错，
 * 发布页按钮始终还在，可以手动下载。
 */
async function installUpdate(btn, info, channel) {
  const label = btn.textContent;
  const overlay = btn.closest(".upd-overlay");
  const prog = document.getElementById("updProg");
  const bar = document.getElementById("updProgBar");
  const pct = document.getElementById("updProgPct");
  const text = document.getElementById("updProgText");
  const setProg = (msg, percent = null, indeterminate = false, failed = false) => {
    if (prog) prog.hidden = false;
    if (text) text.textContent = msg;
    if (pct) pct.textContent = failed ? "失败" : percent == null ? "" : `${Math.round(percent)}%`;
    if (bar) {
      bar.classList.toggle("indet", indeterminate && !failed);
      bar.classList.toggle("err", failed);
      bar.style.width = failed ? "100%" : indeterminate ? "" : `${Math.max(0, Math.min(100, percent || 0))}%`;
    }
  };
  const finish = () => {
    btn.disabled = false;
    btn.textContent = label;
    if (overlay) delete overlay.dataset.installing;
  };

  btn.disabled = true;
  btn.textContent = "检查更新包…";
  setProg("正在获取更新清单…", null, true);
  if (overlay) overlay.dataset.installing = "1";

  let unlisten = null;
  try {
    const manifest = await withTimeout(
      invoke("prepare_update"),
      20000,
      "获取更新清单超时：网络或 GitHub 响应太慢，请稍后重试，或点「发布页」手动下载"
    );
    setProg("准备下载…", 0);
    btn.textContent = "下载中…";

    let total = 0;
    let got = 0;
    let downloadHost = "";
    // Rust 侧下载时逐块发进度；事件名是应用私有前缀，不用通配
    unlisten = await listen("forge://update-progress", (e) => {
      const p = e.payload || {};
      if (p.event === "Progress") {
        got = p.got || got + (p.chunk || 0);
        if (p.total) total = p.total;
        if (p.channel) downloadHost = p.channel;
        const via = downloadHost ? ` · ${downloadHost}` : "";
        if (total) {
          const percent = Math.min(99, Math.round((got / total) * 100));
          btn.textContent = `下载中 ${percent}%`;
          setProg(`正在下载 ${fmtBytes(got)} / ${fmtBytes(total)}${via}`, percent);
        } else {
          btn.textContent = `下载中 · ${fmtBytes(got)}`;
          setProg(`正在下载 · ${fmtBytes(got)}${via}`, null, true);
        }
      } else if (p.event === "Notice") {
        setProg(String(p.message || ""), null, true);
      } else if (p.event === "Finished") {
        btn.textContent = "正在安装…";
        setProg("下载完成，正在安装…", 100);
      }
    });

    await invoke("install_update", { manifest, channel: channel || "github" });
    btn.textContent = "重启生效…";
    setProg("安装完成，正在重启应用…", 100);
    // 替换完必须重启，旧进程还在跑老的二进制
    await relaunch();
  } catch (e) {
    setProg(`更新失败：${e}`, null, false, true);
    finish();
    toast(`自动更新失败：${e}`, "error");
  } finally {
    if (unlisten) unlisten();
  }
}

/** 弹更新窗。`manual` 为真时连「已是最新」也显示；自动检查只在新版时弹。 */
function showUpdateDialog(info, manual = false) {
  if (!info || (!info.has_update && !manual)) return;
  document.querySelector(".overlay.upd-overlay")?.remove();

  const notes = (info.notes || "").trim();
  const releasedOn = info.published_at ? String(info.published_at).slice(0, 10) : "";
  const overlay = document.createElement("div");
  overlay.className = "overlay upd-overlay";
  overlay.innerHTML = `
    <div class="modal upd-modal">
      <div class="modal-head">
        <h2>${info.has_update ? "发现新版本" : "检查更新"}</h2>
        <button class="icon-btn" id="updClose">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="upd-head">
          <div class="upd-badge${info.has_update ? "" : " same"}">v${esc(info.has_update ? info.latest : info.current)}</div>
          <div class="upd-head-text">
            <div class="upd-line">${
              info.has_update
                ? `当前 v${esc(info.current)}，线上已发布 v${esc(info.latest)}`
                : `已是最新版本（v${esc(info.current)}）`
            }</div>
            ${releasedOn ? `<div class="upd-date">${esc(releasedOn)} 发布</div>` : ""}
          </div>
        </div>
        ${notes ? `<div class="upd-sub">更新说明</div><div class="upd-notes">${renderNotes(notes)}</div>` : ""}
        ${
          info.has_update
            ? `<div class="upd-channel">
                 <label for="updChannel">下载线路</label>
                 <select id="updChannel">
                   <option value="github" selected>GitHub 官方（默认）</option>
                   <option value="gitee">Gitee 镜像（国内推荐）</option>
                   <option value="ghfast">ghfast 加速</option>
                   <option value="ghproxy">gh-proxy 加速</option>
                 </select>
               </div>`
            : ""
        }
        <div class="upd-hint">点「立即更新」会在应用内下载、校验并安装，完成后自动重启；项目目录与配置不受影响。下载慢或连不上时，可在上面换一条线路重试（国内推荐 Gitee 镜像）。若该版本还没生成自动更新包，会退回发布页。</div>
        <div class="upd-progress" id="updProg" hidden>
          <div class="upd-progress-head">
            <span id="updProgText">准备下载…</span>
            <span id="updProgPct"></span>
          </div>
          <div class="upd-progress-track"><div class="upd-progress-bar" id="updProgBar"></div></div>
        </div>
      </div>
      <div class="modal-foot upd-foot">
        ${
          info.has_update
            ? `<button class="link-btn" id="updSkip">忽略此版本</button>
               <div class="upd-foot-right">
                 <button class="btn" id="updLater">稍后</button>
                 <button class="btn" id="updPage">发布页</button>
                 <button class="btn btn-primary" id="updDl">立即更新</button>
               </div>`
            : `<span></span><div class="upd-foot-right"><button class="btn btn-primary" id="updLater">知道了</button></div>`
        }
      </div>
    </div>`;
  document.body.appendChild(overlay);

  const close = () => {
    if (overlay.dataset.installing === "1") {
      toast("正在下载 / 安装更新，请等待完成", "error");
      return;
    }
    overlay.remove();
  };
  const openUrl = (url) => {
    if (!url) return;
    invoke("open_external", { url }).catch((e) => toast(String(e), "error"));
  };
  overlay.querySelector("#updClose").onclick = close;
  overlay.querySelector("#updLater").onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay) close();
  };
  // 「已是最新」时这几个按钮整块不渲染，逐个判空，别在没更新时抛错
  const page = overlay.querySelector("#updPage");
  if (page) page.onclick = () => openUrl(info.url);
  const dl = overlay.querySelector("#updDl");
  if (dl) {
    // 用户选的线路直接传给 Rust；默认 GitHub，下载失败不会再偷偷自动切换
    dl.onclick = () => {
      const sel = overlay.querySelector("#updChannel");
      installUpdate(dl, info, sel ? sel.value : "github");
    };
  }
  const skip = overlay.querySelector("#updSkip");
  if (skip) {
    skip.onclick = () => {
      localStorage.setItem(UPDATE_SKIP_KEY, info.latest);
      close();
      toast(`已忽略 v${info.latest}，该版本不再提示`, "success");
    };
  }
  // Esc 关掉：自动弹的窗不该拦住用户干活；下载/安装中不允许关闭
  const onKey = (e) => {
    if (e.key === "Escape") {
      close();
      if (overlay.dataset.installing !== "1") {
        document.removeEventListener("keydown", onKey, true);
      }
    }
  };
  document.addEventListener("keydown", onKey, true);
}

/** 启动后静默检查一次。断网、限流、还没发版都当没发生——启动时弹错误框最烦人。 */
async function autoCheckUpdate(tries = 0) {
  // 用户正开着别的弹窗（新建项目 / 设置）就先别盖上去，等他关掉再说
  if (document.querySelector(".overlay")) {
    if (tries < 6) setTimeout(() => autoCheckUpdate(tries + 1), 5000);
    return;
  }
  let info;
  try {
    info = await invoke("check_update");
  } catch {
    return;
  }
  if (!info?.has_update) return;
  if (localStorage.getItem(UPDATE_SKIP_KEY) === info.latest) return;
  showUpdateDialog(info, false);
}

/** 用户主动点「检查更新」：结果无论新旧都要有回音。 */
async function checkUpdateManually() {
  toast("正在检查更新…");
  try {
    showUpdateDialog(await invoke("check_update"), true);
  } catch (e) {
    toast(String(e), "error");
  }
}

/**
 * 关于：显示真实版本 + 检查更新。
 *
 * 版本来自 Rust 侧的包元信息（`tauri.conf.json` → 应用包 version），
 * 不再写死兜底值——写死的话改了版本号这里永远显示旧值，最容易被当成"没更新成功"。
 */
async function openAbout() {
  let info = { version: "", repo: "ysanyu/forge-ai-workbench", tauriVersion: "", platform: "" };
  try {
    info = await invoke("app_version");
  } catch {
    // 浏览器预览 / 桩环境拿不到，退到 @tauri-apps/api 或占位
    try {
      info.version = await getVersion();
    } catch {
      info.version = "dev";
    }
  }
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal" style="max-width:440px">
      <div class="modal-head"><h2>关于 Forge</h2><button class="icon-btn" id="abClose">${icon("x", 16)}</button></div>
      <div class="modal-body">
        <div class="about-block">
          <img class="about-logo" src="${appIcon}" alt="Forge" />
          <div>
            <div class="about-name">Forge · AI 项目工作台</div>
            <div class="about-ver">版本 <b>v${esc(info.version || "dev")}</b>${
              info.platform ? ` · ${esc(info.platform)}` : ""
            }</div>
          </div>
        </div>
        <div class="cf-msg" style="margin-top:14px">用对话直接开发项目：原型、UI 设计稿、缺陷修复都在这一个窗口里完成。内核是 Claude CLI，代码读写发生在你自己的项目目录里。</div>

        <div class="upd-card">
          <div class="upd-top">
            <div class="upd-title">版本更新</div>
            <button class="btn-sm" id="abCheck">检查更新</button>
          </div>
          <div class="upd-msg" id="abUpdMsg">有新版本时启动会自动提示，也可以现在手动检查</div>
        </div>

        <div class="about-meta">
          <span>发布仓库</span>
          <button class="link-btn" id="abRepo">github.com/${esc(info.repo || "")}</button>
        </div>
      </div>
      <div class="modal-foot"><button class="btn btn-primary" id="abOk">知道了</button></div>
    </div>`;
  document.body.appendChild(overlay);
  const close = () => overlay.remove();
  overlay.querySelector("#abClose").onclick = close;
  overlay.querySelector("#abOk").onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay) close();
  };
  overlay.querySelector("#abRepo").onclick = () =>
    invoke("open_external", { url: `https://github.com/${info.repo}` }).catch((e) => toast(String(e), "error"));

  // 复用统一的更新弹窗：关于页只负责入口，检查结果的展示与下载动作只有一处实现
  overlay.querySelector("#abCheck").onclick = () => {
    overlay.remove();
    checkUpdateManually();
  };
}


async function openShortcuts() {
  const rows = [
    ["⌘ N", "新建项目"],
    ["⌘ ⇧ O", "导入已有项目"],
    ["⌘ ,", "设置"],
    ["⌘ 1 ~ 6", "切换对话 / 原型 / UI / 代码 / 缺陷 / 日志"],
    ["⌘ R", "刷新界面"],
    ["⌥ ⌘ I", "开发者工具"],
    ["Enter", "发送消息"],
    ["⇧ Enter", "输入框内换行"],
  ];
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal" style="max-width:430px">
      <div class="modal-head"><h2>快捷键说明</h2><button class="icon-btn" id="skClose">${icon("x", 16)}</button></div>
      <div class="modal-body">
        <div class="sk-list">
          ${rows.map(([k, d]) => `<div class="sk-row"><kbd>${esc(k)}</kbd><span>${esc(d)}</span></div>`).join("")}
        </div>
      </div>
      <div class="modal-foot"><button class="btn btn-primary" id="skOk">关闭</button></div>
    </div>`;
  document.body.appendChild(overlay);
  const close = () => overlay.remove();
  overlay.querySelector("#skClose").onclick = close;
  overlay.querySelector("#skOk").onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay) close();
  };
}


// ---------- 启动 ----------
async function boot() {
  try {
    S.boot = await invoke("bootstrap");
    // 配置里的主题是最终依据（可能是另一台机器上改过的）
    applyTheme(S.boot.theme || themeMode);
    // 上次的筛选条件（存本机），没有就用默认值
    const f = S.boot.tapdFilter;
    if (f) {
      T.filter = {
        status: f.status || "open",
        priority: f.priority || "",
        mine: !!f.mine,
        keyword: f.keyword || "",
      };
    }
    S.projects = await invoke("list_projects");
    if (S.boot.activeProject) {
      // activeProject 现在是项目目录的绝对路径
      S.active = S.projects.find((p) => p.path === S.boot.activeProject) || null;
    }
    bindNativeMenu();
    initBackgroundDock();
    initTaskCenter();
    initSelfUpgrade();
    await loadDesignPresets();
    render();
    // 恢复上次项目的对话历史（消息跟着项目走，不跨项目串）
    if (S.active) await loadChatHistory(S.active.path);
    // 按用户要求：去掉启动时自动弹出的更新提醒弹窗（设置 / 关于 / 菜单里仍可手动检查更新）
  } catch (e) {
    app.innerHTML = `<div class="setup"><div class="setup-card"><h1>启动失败</h1><p class="lead">${esc(String(e))}</p></div></div>`;
  }
}

// ---------- 渲染 ----------
function render() {
  // 不再有「先选一个产物总目录」这一步：项目可以放在任意位置，直接进主界面
  renderApp();
}

/** 项目类型 → 中文标签（老项目没有 kind，按 PC 显示） */
const KIND_LABEL = { pc: "PC", mobile: "移动端", miniprogram: "小程序", uniapp: "uni-app", minigame: "小游戏" };
const GAME_ENGINE_SHORT = {
  phaser: "Phaser 3",
  pixi: "PixiJS",
  three: "Three.js",
  canvas: "Canvas",
  godot: "Godot 4",
  laya: "LayaAir 3",
  talos: "Talos Engine",
  cocos: "Cocos Creator",
  unity: "Unity",
};
const ORIENTATION_LABEL = { landscape: "横屏 16:9", portrait: "竖屏 9:16" };
function kindLabel(k) {
  return KIND_LABEL[k] || "PC";
}

/** 一行技术栈摘要，用于顶栏与项目卡片 */
function stackLine(p) {
  if (!p) return "";
  const parts = [kindLabel(p.kind)];
  if (p.kind === "minigame" && GAME_ENGINE_SHORT[p.frontend]) {
    parts.push(GAME_ENGINE_SHORT[p.frontend]);
    if (ORIENTATION_LABEL[p.orientation]) parts.push(ORIENTATION_LABEL[p.orientation]);
  } else if (p.frontend) parts.push(p.frontend.toUpperCase());
  if (p.ui && p.ui !== "native" && p.ui !== "none") parts.push(p.ui.toUpperCase());
  if (p.backend && p.backend !== "none") {
    parts.push(p.backend.toUpperCase());
    if (p.database) parts.push(p.database.toUpperCase());
  }
  return parts.join(" · ");
}

// ---------- 全局高清录制（不绑定项目，侧栏小部件 + 菜单开关） ----------
const SCREEN_PERMISSION_MARKER = "SCREEN_PERMISSION_REQUIRED:";
const REC = { active: false, busy: false, startedAt: 0, timer: null, tempPath: "" };
let recPermissionGuideOpen = false;
let recordingPermissionPrompted = false;

function isScreenPermissionError(e) {
  const s = String(e || "");
  return s.includes(SCREEN_PERMISSION_MARKER) || s.includes("屏幕录制权限");
}

/** 系统级录制倒计时：置顶小窗在任何应用前台时都可见；后端失败时退回应用内蒙版。 */
async function runRecordCountdown() {
  try {
    const r = await invoke("recording_countdown");
    const wait = Math.max(80, Number(r?.waitMs) || 3650);
    const end = Date.now() + wait;
    while (Date.now() < end) {
      await new Promise((resolve) => setTimeout(resolve, 90));
      try {
        const st = await invoke("recording_countdown_status");
        if (st === "cancelled") return false;
      } catch (_) {}
    }
    return true;
  } catch (_) {
    return runLocalRecordCountdown();
  }
}

/** 兜底：应用内全屏蒙版 3 → 2 → 1 → 开始，Esc 可取消。 */
function runLocalRecordCountdown() {
  return new Promise((resolve) => {
    const ov = document.createElement("div");
    ov.className = "record-countdown-overlay";
    ov.innerHTML = `<div class="rc-num pop" id="rcNum">3</div><div class="rc-tip">录制即将开始 · 按 Esc 取消</div>`;
    document.body.appendChild(ov);
    const num = ov.querySelector("#rcNum");
    let n = 3;
    let done = false;
    let timer = 0;
    let startTimer = 0;
    const cleanup = (ok) => {
      if (done) return;
      done = true;
      clearInterval(timer);
      clearTimeout(startTimer);
      document.removeEventListener("keydown", onKey, true);
      ov.remove();
      resolve(ok);
    };
    const onKey = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        cleanup(false);
      }
    };
    document.addEventListener("keydown", onKey, true);
    timer = setInterval(() => {
      n -= 1;
      if (n >= 1) {
        num.textContent = String(n);
        num.classList.remove("pop");
        void num.offsetWidth;
        num.classList.add("pop");
      } else {
        clearInterval(timer);
        num.textContent = "开始";
        num.classList.add("go");
        startTimer = setTimeout(() => cleanup(true), 420);
      }
    }, 1000);
  });
}

function openRecordingPermissionGuide(onGranted) {
  if (recPermissionGuideOpen) return;
  recPermissionGuideOpen = true;
  const ov = document.createElement("div");
  ov.className = "overlay rec-perm-overlay";
  ov.innerHTML = `
    <div class="modal" style="width:500px">
      <div class="modal-head"><h2>需要屏幕录制权限</h2><button class="icon-btn" id="rpClose">${icon("x", 16)}</button></div>
      <div class="modal-body">
        <div class="rec-perm-lead">Forge 需要系统的「屏幕录制」权限才能高清录制屏幕。</div>
        <ol class="rec-perm-steps">
          <li>点击下方「打开系统设置」</li>
          <li>在「隐私与安全性 → 屏幕录制」里勾选 <b>Forge</b></li>
          <li>回到这里点击「我已授权，重试」</li>
        </ol>
        <div class="rec-perm-note">系统里已经勾选 Forge 却仍提示未授权时，点「重启 Forge」即可让权限生效；之后更新版本不会再重复授权。</div>
        <div class="rec-perm-status" id="rpStatus" hidden></div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="rpCancel">取消</button>
        <button class="btn btn-ghost" id="rpOpen">打开系统设置</button>
        <button class="btn btn-ghost" id="rpRestart" hidden>重启 Forge</button>
        <button class="btn btn-primary" id="rpRetry">我已授权，重试</button>
      </div>
    </div>`;
  document.body.appendChild(ov);
  const close = () => {
    recPermissionGuideOpen = false;
    ov.remove();
  };
  ov.querySelector("#rpClose").onclick = close;
  ov.querySelector("#rpCancel").onclick = close;
  ov.addEventListener("click", (e) => {
    if (e.target === ov) close();
  });
  ov.querySelector("#rpOpen").onclick = async () => {
    try {
      await invoke("open_screen_recording_settings");
    } catch (e) {
      toast(`打开系统设置失败: ${e}`, "error");
    }
  };
  const restart = ov.querySelector("#rpRestart");
  restart.onclick = async () => {
    restart.disabled = true;
    try {
      await relaunch();
    } catch (e) {
      restart.disabled = false;
      toast(`重启失败，请手动退出并重新打开 Forge: ${e}`, "error");
    }
  };
  const retry = ov.querySelector("#rpRetry");
  retry.onclick = async () => {
    const status = ov.querySelector("#rpStatus");
    retry.disabled = true;
    try {
      let perm = await invoke("recording_permission", { request: false });
      // 刚从系统设置勾选回来时，系统偶尔会晚一点才把新权限同步给当前进程
      if (!perm?.granted) {
        await new Promise((r) => setTimeout(r, 350));
        perm = await invoke("recording_permission", { request: false });
      }
      if (perm?.granted) {
        close();
        await onGranted?.();
        return;
      }
      status.hidden = false;
      status.textContent =
        "仍未获得屏幕录制权限：请确认已在系统设置中勾选 Forge；若已勾选，请点「重启 Forge」。";
      restart.hidden = false;
    } catch (e) {
      status.hidden = false;
      status.textContent = `检查权限失败: ${e}`;
    } finally {
      retry.disabled = false;
    }
  };
}

function recElapsed(ms) {
  const total = Math.max(0, Math.floor(ms / 1000));
  const mm = String(Math.floor(total / 60)).padStart(2, "0");
  const ss = String(total % 60).padStart(2, "0");
  return `${mm}:${ss}`;
}

/** 把全局录制状态同步给系统状态栏工具（图标 / 计时标题 / 菜单文案）。
 *  由状态栏菜单或全局快捷键触发录制开关；应用内不再单独放录制按钮。 */
let lastTrayRecSig = "";
function syncRecordBtn() {
  const active = !!REC.active;
  const elapsed = active ? recElapsed(Date.now() - REC.startedAt) : "";
  // 侧栏原位置的录制图标（不绑定项目，0 项目也可用）
  const btn = document.getElementById("recordBtn");
  if (btn) {
    const state = active ? "on" : "off";
    btn.classList.toggle("active", active);
    btn.disabled = !!REC.busy;
    if (btn.dataset.state !== state) {
      btn.innerHTML = icon(active ? "circle-stop" : "disc", 18);
      btn.dataset.state = state;
    }
    btn.title = REC.busy
      ? (active ? "正在停止录制…" : "正在准备录制…")
      : active
        ? `正在录制屏幕 ${elapsed}，点击停止并选择保存位置`
        : "高清录制屏幕（不绑定项目；状态栏工具 / 全局快捷键也可切换）";
  }
  const sig = `${REC.busy ? 1 : 0}|${active ? 1 : 0}|${elapsed}`;
  if (sig === lastTrayRecSig) return;
  lastTrayRecSig = sig;
  invoke("tray_set_recording", { active, elapsed, busy: !!REC.busy }).catch(() => {});
}

async function beginRecordingStart() {
  if (REC.busy || REC.active) return;
  REC.busy = true;
  syncRecordBtn();
  try {
    // 每个应用进程只触发一次系统授权弹窗；授权后再点录制不会重复弹窗
    const perm = await invoke("recording_permission", { request: !recordingPermissionPrompted });
    if (!perm?.granted) {
      recordingPermissionPrompted = true;
      REC.busy = false;
      syncRecordBtn();
      invoke("show_main_window").catch(() => {});
      openRecordingPermissionGuide(() => beginRecordingStart());
      return;
    }
    const go = await runRecordCountdown();
    if (!go) {
      REC.busy = false;
      syncRecordBtn();
      toast("已取消录制", "info");
      return;
    }
    const tempPath = await invoke("recording_start");
    REC.active = true;
    REC.busy = false;
    REC.startedAt = Date.now();
    REC.tempPath = tempPath || "";
    if (REC.timer) clearInterval(REC.timer);
    REC.timer = setInterval(() => syncRecordBtn(), 1000);
    syncRecordBtn();
    toast("开始高清录制屏幕，再点录制小组件或菜单项停止", "success");
  } catch (e) {
    REC.busy = false;
    syncRecordBtn();
    if (isScreenPermissionError(e)) {
      invoke("show_main_window").catch(() => {});
      openRecordingPermissionGuide(() => beginRecordingStart());
      return;
    }
    toast(`开始录制失败: ${e}`, "error");
  }
}

async function stopRecording() {
  if (REC.busy || !REC.active) return;
  REC.busy = true;
  syncRecordBtn();
  try {
    const stopped = await invoke("recording_stop");
    REC.active = false;
    REC.busy = false;
    if (REC.timer) clearInterval(REC.timer);
    REC.timer = null;
    syncRecordBtn();
    const tempPath = stopped?.path || REC.tempPath;
    REC.tempPath = "";
    if (!tempPath) {
      toast("录制已停止，但没有拿到录制文件", "error");
      return;
    }
    const base = tempPath.split(/[\\/]/).pop() || "forge-recording";
    const ext = (base.split(".").pop() || "mov").toLowerCase();
    const d = new Date();
    const stamp = `${d.getFullYear()}${String(d.getMonth() + 1).padStart(2, "0")}${String(d.getDate()).padStart(2, "0")}-${String(d.getHours()).padStart(2, "0")}${String(d.getMinutes()).padStart(2, "0")}${String(d.getSeconds()).padStart(2, "0")}`;
    let defaultDir = "";
    try {
      defaultDir = String(await invoke("recording_default_dir") || "");
    } catch (_) {
      defaultDir = "";
    }
    const sep = tempPath.includes("\\") ? "\\" : "/";
    const suggested = defaultDir
      ? `${defaultDir.replace(/[\\/]+$/, "")}${sep}forge-录制-${stamp}.${ext}`
      : `forge-录制-${stamp}.${ext}`;
    let target = null;
    try {
      await invoke("show_main_window").catch(() => {});
      target = await save({
        title: "保存录制视频",
        defaultPath: suggested,
        filters: [{ name: ext === "mp4" ? "MP4 视频" : "QuickTime 视频", extensions: [ext] }],
      });
    } catch (e) {
      target = null;
    }
    if (!target) {
      toast(`未选择保存位置，录制已暂存到 ${tempPath}`, "info");
      return;
    }
    try {
      const savedTo = await invoke("recording_save", { src: tempPath, target });
      toast(`录制已保存: ${savedTo}`, "success");
    } catch (e) {
      toast(`保存录制失败（临时文件在 ${tempPath}）: ${e}`, "error");
    }
  } catch (e) {
    REC.active = false;
    REC.busy = false;
    if (REC.timer) clearInterval(REC.timer);
    REC.timer = null;
    syncRecordBtn();
    toast(`停止录制失败: ${e}`, "error");
  }
}

async function toggleRecording() {
  if (REC.busy) return;
  if (REC.active) await stopRecording();
  else await beginRecordingStart();
}

function renderApp() {
  const active = S.active;
  const isGame = active?.kind === "minigame";
  // 切页 / 切项目时收起项目级弹窗（验收 / 素材动画）；正在跑的任务状态仍保留在内存里
  document.querySelectorAll(".overlay.verify-overlay, .overlay.ga-overlay").forEach((el) => el.remove());
  // 「玩法」页签只属于小游戏项目，「需求/验收」只属于非小游戏项目；切到不匹配的项目时回到对话页
  if (S.tab === "design" && !isGame) S.tab = "chat";
  if (S.tab === "spec" && (isGame || !active)) S.tab = "chat";
  app.innerHTML = `
    <div class="app">
      <aside class="sidebar">
        <div class="sidebar-head">
          <div class="brand"><img class="logo" src="${appIcon}" alt="Forge" /> Forge</div>
          <div class="head-actions">
            <button class="icon-btn rec-btn ${REC.active ? "active" : ""}" id="recordBtn" data-state="${REC.active ? "on" : "off"}" title="${REC.active ? "正在录制屏幕，点击停止并选择保存位置" : "高清录制屏幕（不绑定项目；状态栏工具 / 全局快捷键也可切换）"}" ${REC.busy ? "disabled" : ""}>${icon(REC.active ? "circle-stop" : "disc", 18)}</button>
            <button class="icon-btn" id="themeBtn" title="主题：${THEME_LABEL[themeMode]}（点击切换）">${themeBtnIcon()}</button>
            <button class="icon-btn" id="settingsBtn" title="设置">${icon("settings", 18)}</button>
          </div>
        </div>
        <div class="sidebar-actions">
          <button class="new-project-btn" id="newProjectBtn" title="新建项目">${icon("plus", 16)}<span>新建项目</span></button>
          <button class="side-action" id="importProjectBtn" title="导入已有项目，自动识别架构">${icon("upload", 15)}<span>导入项目</span></button>
        </div>
        <div class="project-label">项目列表</div>
        <div class="project-list" id="projectList"></div>
        <div class="sidebar-foot">
          <div class="tool-lib">
            <button class="tool-lib-head ${S.toolsOpen && S.toolPage === "tasks" ? "active" : ""}" id="taskCenterBtn" type="button" title="任务中心：自升级待办 / 已办 / 失败&取消、工具任务统一进度与嗅探日志">
              ${icon("list-tree", 16)}<span>任务中心</span><span class="tool-lib-tag" id="taskCenterCount">0 待办</span>
            </button>
            <button class="tool-lib-head ${S.toolsOpen && S.toolPage !== "tasks" ? "active" : ""}" id="toolLibBtn" type="button" aria-pressed="${S.toolsOpen && S.toolPage !== "tasks" ? "true" : "false"}" title="工具库：提效小工具，不绑定项目随开随用">
              ${icon("wrench", 16)}<span>工具库</span><span class="tool-lib-tag">5 个工具</span>
            </button>
          </div>
          <div class="side-foot-info">
            <div class="side-foot-meta">
              <span class="side-version" id="sideVersion">v—</span>
              <span class="side-author">作者 ysanyu</span>
            </div>
            <button class="side-repo" id="sideRepo" type="button" title="GitHub：github.com/ysanyu/forge-ai-workbench">
              ${icon("external-link", 12)}<span>github.com/ysanyu/forge-ai-workbench</span>
            </button>
          </div>
        </div>
      </aside>
      <main class="main ${S.toolsOpen ? "toolbox-main" : ""}">
        <div class="topbar">
          <div>
            <div class="t-title">${active ? esc(active.name) : "未选择项目"}</div>
            <div class="t-sub">${active ? esc(stackLine(active)) : "新建或导入一个项目开始对话"}</div>
            ${active ? `<div class="t-spec" id="specBadge" title="对话与一键修复时会自动加载这些规范，并要求 Claude 严格遵守"></div>` : ""}
          </div>
          <div class="t-spacer"></div>
          ${isGame ? `<button class="btn-sm topbar-link" id="openGameAssetsBtn" title="导入小游戏素材、登记角色动作 / 精灵图帧规格，并检查加载问题">${icon("image", 15)}<span class="btn-label">素材/动画</span></button>` : ""}
          ${active ? `<button class="btn-sm topbar-link" id="openBriefBtn" title="项目速览卡：技术栈 / 入口文件 / 运行构建命令 / 目录地图">${icon("file-text", 15)}<span class="btn-label">速览卡</span></button><button class="btn-sm topbar-link" id="openProtoBtn" title="在浏览器打开原型">${icon("globe", 15)}<span class="btn-label">预览原型</span></button><button class="btn-sm topbar-link" id="openDirBtn" title="打开项目目录">${icon("folder-open", 15)}<span class="btn-label">目录</span></button>` : ""}
          <div class="tabs">
            <button class="tab ${S.tab === "chat" ? "active" : ""}" data-tab="chat">${icon("message-square", 15)}<span>对话</span></button>
            ${active && !isGame ? `<button class="tab ${S.tab === "spec" ? "active" : ""}" data-tab="spec" title="需求 / 验收卡（.forge/product-spec.md），对话、原型、UI 与验收都会读取">${icon("file-text", 15)}<span>需求/验收</span></button>` : ""}
            ${isGame ? `<button class="tab ${S.tab === "design" ? "active" : ""}" data-tab="design" title="小游戏玩法设计卡：核心循环 / 操作 / 胜负 / 验收">${icon("ruler", 15)}<span>玩法</span></button>` : ""}
            <button class="tab ${S.tab === "proto" ? "active" : ""}" data-tab="proto">${icon("layout-template", 15)}<span>${isGame ? "玩法原型" : "原型"}</span></button>
            <button class="tab ${S.tab === "ui" ? "active" : ""}" data-tab="ui">${icon("palette", 15)}<span>${isGame ? "界面/HUD" : "UI 设计"}</span></button>
            <button class="tab ${S.tab === "code" ? "active" : ""}" data-tab="code">${icon("code-2", 15)}<span>代码</span></button>
            <button class="tab ${S.tab === "bugs" ? "active" : ""}" data-tab="bugs">${icon("bug", 15)}<span>缺陷</span></button>
            <button class="tab ${S.tab === "logs" ? "active" : ""}" data-tab="logs">${icon("scroll-text", 15)}<span>日志</span></button>
          </div>
        </div>
        <div id="setupBanner"></div>
        <div id="viewContainer"></div>
      </main>
    </div>`;

  renderProjectList();
  document.getElementById("newProjectBtn").onclick = openGenerator;
  document.getElementById("importProjectBtn").onclick = openImport;
  document.getElementById("taskCenterBtn")?.addEventListener("click", () => {
    if (S.toolsOpen && S.toolPage === "tasks") openTaskCenter(false);
    else openTaskCenter(true);
  });
  updateTaskCenterUi();
  document.getElementById("recordBtn").onclick = toggleRecording;
  syncRecordBtn();
  document.getElementById("settingsBtn").onclick = openSettings;
  document.getElementById("themeBtn").onclick = () => {
    // 跟系统 → 浅色 → 深色 → 跟系统，一眼能看到当前是哪种
    const next = themeMode === "system" ? "light" : themeMode === "light" ? "dark" : "system";
    applyTheme(next, { persist: true });
    renderApp();
    toast(`主题：${THEME_LABEL[next]}`, "success");
  };
  document.querySelectorAll(".tab").forEach((t) => {
    t.onclick = () => switchTab(t.dataset.tab);
  });
  document.getElementById("openBriefBtn")?.addEventListener("click", () => {
    if (S.active?.path) void openBriefModal(S.active.path);
  });
  document.getElementById("openProtoBtn")?.addEventListener("click", () => {
    invoke("open_path", { path: `${S.active.path}/prototype/index.html` }).catch((e) => toast(String(e), "error"));
  });
  document.getElementById("openDirBtn")?.addEventListener("click", () => {
    invoke("open_path", { path: S.active.path }).catch((e) => toast(String(e), "error"));
  });
  document.getElementById("openGameAssetsBtn")?.addEventListener("click", openGameAssetsModal);
  bindSidebarFooter();

  // 工具库打开时，右侧主面板整体切换成工具箱 / 当前工具应用版面（不渲染项目顶栏 / 业务视图）
  if (S.toolsOpen) {
    const host = document.getElementById("viewContainer");
    if (host) {
      if (S.toolPage === "tasks") {
        mountTaskCenterPage(host);
      } else if (S.toolPage === "video") {
        mountVideoToolPage(host);
      } else if (S.toolPage === "blender") {
        mountBlenderToolPage(host);
      } else if (S.toolPage === "sculta") {
        mountScultaToolPage(host);
      } else if (S.toolPage === "radar") {
        mountRadarToolPage(host);
      } else if (S.toolPage === "creator") {
        mountCreatorToolPage(host);
      } else {
        host.innerHTML = toolboxPageHtml(active);
        bindToolboxPage();
      }
    }
    return;
  }

  // 首次启动引导：Claude CLI 是内核，没它对话/分析全是空转。
  // 装好或用户主动关掉后不再打扰（localStorage 只存「不再提示」这个意图）。
  renderSetupBanner();
  renderView();
  syncTabBusy();

  // 项目规范徽标：异步补充（扫描很快，失败就当没有）
  if (active) {
    invoke("project_specs", { path: active.path })
      .then((specs) => {
        const el = document.getElementById("specBadge");
        if (!el) return;
        if (specs?.files?.length || specs?.skills) {
          el.innerHTML = `${icon("file-text", 13)}<span>项目规范：${esc(specs.summary)}</span>`;
        }
      })
      .catch(() => {});
  }
}

// ---------- 侧边栏页脚：工具库占位 + 版本号 / GitHub / 作者 ----------
let sideInfoPromise = null;
function bindSidebarFooter() {
  const toolBtn = document.getElementById("toolLibBtn");
  if (toolBtn) {
    toolBtn.onclick = () => {
      if (S.toolsOpen && S.toolPage) {
        // 在工具应用内再次点「工具库」：回到工具箱首页
        if (S.toolPage === "tasks") taskCenter.open = false;
        S.toolPage = "";
      } else {
        S.toolsOpen = !S.toolsOpen;
        S.toolPage = "";
      }
      renderApp();
    };
  }
  const repoBtn = document.getElementById("sideRepo");
  if (repoBtn) {
    repoBtn.onclick = () => {
      const url = repoBtn.dataset.url || "https://github.com/ysanyu/forge-ai-workbench";
      invoke("open_external", { url }).catch((e) => toast(`打开 GitHub 失败：${e}`, "error"));
    };
  }
  if (!sideInfoPromise) sideInfoPromise = invoke("app_version").catch(() => null);
  sideInfoPromise.then((info) => {
    if (!info) return;
    const ver = document.getElementById("sideVersion");
    if (ver && info.version) ver.textContent = `v${info.version}`;
    if (repoBtn && info.repo) {
      repoBtn.dataset.url = `https://github.com/${info.repo}`;
      repoBtn.title = `GitHub：github.com/${info.repo}`;
      const label = repoBtn.querySelector("span");
      if (label) label.textContent = `github.com/${info.repo}`;
    }
  });
}

/** 置顶优先，其次置顶时间倒序，最后创建时间倒序（与后端 list_projects 的规则一致） */
function orderProjects(list) {
  return [...list].sort((a, b) => {
    if (!!a.pinned !== !!b.pinned) return b.pinned ? 1 : -1;
    const t = String(b.pinnedAt || "").localeCompare(String(a.pinnedAt || ""));
    if (t) return t;
    return String(b.createdAt || "").localeCompare(String(a.createdAt || ""));
  });
}

// ---------- 项目列表：按项目类型分类归档（可折叠手风琴 + 分类置顶 / 拖拽排序） ----------
const PROJECT_GROUPS_KEY = "forge.projectGroups.v1";
const PROJECT_GROUP_KINDS = ["pc", "mobile", "miniprogram", "uniapp", "minigame"];
const PROJECT_GROUP_LABEL = {
  pc: "PC Web",
  mobile: "移动端 App",
  miniprogram: "微信小程序",
  uniapp: "uni-app",
  minigame: "小游戏",
};
const DRAG_GRIP_SVG = '<svg class="ic" width="13" height="13" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="9" cy="6" r="1.6"/><circle cx="15" cy="6" r="1.6"/><circle cx="9" cy="12" r="1.6"/><circle cx="15" cy="12" r="1.6"/><circle cx="9" cy="18" r="1.6"/><circle cx="15" cy="18" r="1.6"/></svg>';

function loadProjectGroupPrefs() {
  let raw = null;
  try {
    raw = JSON.parse(localStorage.getItem(PROJECT_GROUPS_KEY) || "null");
  } catch {
    raw = null;
  }
  const known = (v) => PROJECT_GROUP_KINDS.includes(v);
  const order = [];
  for (const k of Array.isArray(raw?.order) ? raw.order : []) {
    if (known(k) && !order.includes(k)) order.push(k);
  }
  for (const k of PROJECT_GROUP_KINDS) if (!order.includes(k)) order.push(k);
  const pinned = [];
  for (const k of Array.isArray(raw?.pinned) ? raw.pinned : []) {
    if (known(k) && !pinned.includes(k)) pinned.push(k);
  }
  const collapsed = [];
  for (const k of Array.isArray(raw?.collapsed) ? raw.collapsed : []) {
    if (known(k) && !collapsed.includes(k)) collapsed.push(k);
  }
  return { order, pinned, collapsed };
}
const projectGroupPrefs = loadProjectGroupPrefs();
function saveProjectGroupPrefs() {
  try {
    localStorage.setItem(PROJECT_GROUPS_KEY, JSON.stringify(projectGroupPrefs));
  } catch {
    /* localStorage 不可用时只在本次运行内生效 */
  }
}
function projectKindKey(kind) {
  return PROJECT_GROUP_KINDS.includes(kind) ? kind : "pc";
}
function toggleCollapseProjectGroup(kind) {
  const list = projectGroupPrefs.collapsed;
  projectGroupPrefs.collapsed = list.includes(kind) ? list.filter((k) => k !== kind) : [...list, kind];
  saveProjectGroupPrefs();
  renderProjectList();
}
function togglePinProjectGroup(kind) {
  const pinned = projectGroupPrefs.pinned;
  if (pinned.includes(kind)) {
    projectGroupPrefs.pinned = pinned.filter((k) => k !== kind);
    toast(`已取消置顶「${PROJECT_GROUP_LABEL[kind] || kind}」分类`, "success");
  } else {
    projectGroupPrefs.pinned = [kind, ...pinned.filter((k) => k !== kind)];
    projectGroupPrefs.order = [kind, ...projectGroupPrefs.order.filter((k) => k !== kind)];
    toast(`已置顶「${PROJECT_GROUP_LABEL[kind] || kind}」分类`, "success");
  }
  saveProjectGroupPrefs();
  renderProjectList();
}

// 左右滑动露出的操作按钮宽度；当前打开的那一行记在 swipeState 里
const SWIPE_W = 78;
const swipeState = { path: null, offset: 0 };

function projectRowHtml(p) {
  return `
      <div class="project-row" data-path="${esc(p.path)}">
        <button class="swipe-btn pin" data-act="pin" title="${p.pinned ? "取消置顶" : "置顶"}">${icon("pin", 16)}<span>${p.pinned ? "取消置顶" : "置顶"}</span></button>
        <button class="swipe-btn del" data-act="remove" title="从列表移除">${icon("trash-2", 16)}<span>移除</span></button>
        <div class="project-item ${S.active?.path === p.path ? "active" : ""}">
          <div class="p-avatar" style="background:${avatarColor(p.name)}">${esc(p.name[0] || "P")}</div>
          <div class="p-info">
            <div class="p-name" title="${esc(p.path)}">${esc(p.name)}</div>
            <div class="p-meta">${esc(kindLabel(p.kind))} · ${esc(p.kind === "minigame" && GAME_ENGINE_SHORT[p.frontend] ? `${GAME_ENGINE_SHORT[p.frontend]}${ORIENTATION_LABEL[p.orientation] ? ` · ${ORIENTATION_LABEL[p.orientation]}` : ""}` : (p.frontend || "未识别").toUpperCase())} · ${fmtDate(p.createdAt)}</div>
            ${
              p.protoDurationMs || p.uiDurationMs
                ? `<div class="p-durations">${durationBadges(p)}</div>`
                : ""
            }
          </div>
          <div class="p-tail">${p.pinned ? `<span class="p-star" title="已置顶">${icon("pin", 13)}</span>` : ""}<span class="p-dot"></span></div>
        </div>
      </div>`;
}

function renderProjectList() {
  const list = document.getElementById("projectList");
  if (!list) return;
  if (S.projects.length === 0) {
    list.innerHTML = `<div class="empty-projects">${icon("folder-plus", 26)}<b>还没有项目</b><span>新建一个，或导入已有目录</span></div>`;
    return;
  }
  // 列表重建了，之前滑开的那一行也就不存在了
  swipeState.path = null;
  swipeState.offset = 0;

  const byKind = new Map(PROJECT_GROUP_KINDS.map((k) => [k, []]));
  for (const p of S.projects) {
    byKind.get(projectKindKey(p.kind))?.push(p);
  }
  const groups = [];
  for (const kind of projectGroupPrefs.order) {
    const items = byKind.get(kind) || [];
    if (!items.length) continue;
    groups.push({
      kind,
      items: orderProjects(items),
      pinned: projectGroupPrefs.pinned.includes(kind),
      collapsed: projectGroupPrefs.collapsed.includes(kind),
    });
  }
  // 置顶分类排在前面（保持手动拖拽后的相对顺序），其余按手动顺序
  groups.sort((a, b) => Number(b.pinned) - Number(a.pinned));

  list.innerHTML = groups
    .map(
      (g) => `
      <section class="project-group ${g.pinned ? "pinned" : ""} ${g.collapsed ? "collapsed" : ""}" data-kind="${esc(g.kind)}" data-pinned="${g.pinned ? "1" : "0"}">
        <div class="project-group-head" role="button" tabindex="0" aria-expanded="${g.collapsed ? "false" : "true"}" title="${g.collapsed ? "展开" : "收起"}「${esc(PROJECT_GROUP_LABEL[g.kind] || g.kind)}」分类">
          <span class="pgroup-chev">${icon("chevron-down", 14)}</span>
          <span class="pgroup-name">${esc(PROJECT_GROUP_LABEL[g.kind] || g.kind)}</span>
          <span class="pgroup-count">${g.items.length}</span>
          <button class="pgroup-btn pgroup-pin ${g.pinned ? "on" : ""}" type="button" data-act="pin" title="${g.pinned ? "取消置顶该分类" : "置顶该分类"}" aria-label="${g.pinned ? "取消置顶该分类" : "置顶该分类"}">${icon("pin", 13)}</button>
          <button class="pgroup-btn pgroup-drag" type="button" title="拖拽调整分类顺序" aria-label="拖拽调整分类顺序">${DRAG_GRIP_SVG}</button>
        </div>
        <div class="project-group-body"${g.collapsed ? " hidden" : ""}>
          ${g.items.map(projectRowHtml).join("")}
        </div>
      </section>`
    )
    .join("");

  list.querySelectorAll(".project-row").forEach((row) => bindProjectRow(row, list));
  list.querySelectorAll(".project-group").forEach((group) => {
    const kind = group.dataset.kind;
    const head = group.querySelector(".project-group-head");
    const pinBtn = group.querySelector(".pgroup-pin");
    const dragBtn = group.querySelector(".pgroup-drag");
    pinBtn?.addEventListener("click", (e) => {
      e.stopPropagation();
      togglePinProjectGroup(kind);
    });
    head?.addEventListener("click", (e) => {
      if (e.target.closest("button")) return;
      toggleCollapseProjectGroup(kind);
    });
    head?.addEventListener("keydown", (e) => {
      if (e.target !== head) return;
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        toggleCollapseProjectGroup(kind);
      }
    });
    bindProjectGroupDrag(group, list, dragBtn);
  });
}

/** 拖动分类标题右侧的把手调整顺序：只能在「置顶区 / 非置顶区」内部拖，跨区请用置顶按钮 */
function bindProjectGroupDrag(group, list, handle) {
  if (!handle) return;
  handle.addEventListener("pointerdown", (e) => {
    if (e.button === 2 || e.button === 1) return;
    e.preventDefault();
    e.stopPropagation();
    const pointerId = e.pointerId;
    const startY = e.clientY;
    let moved = false;
    group.classList.add("dragging");
    document.body.classList.add("pg-dragging");
    try {
      handle.setPointerCapture?.(pointerId);
    } catch {
      /* 合成事件可能没有有效 pointerId */
    }
    const siblings = () =>
      [...list.querySelectorAll(".project-group")].filter(
        (g) => g !== group && g.dataset.pinned === group.dataset.pinned
      );
    const onMove = (ev) => {
      if (ev.pointerId !== pointerId) return;
      if (!moved && Math.abs(ev.clientY - startY) < 4) return;
      moved = true;
      const others = siblings();
      if (!others.length) return;
      let before = null;
      for (const g of others) {
        const r = g.getBoundingClientRect();
        if (ev.clientY < r.top + r.height / 2) {
          before = g;
          break;
        }
      }
      if (before) {
        if (group.nextElementSibling !== before) list.insertBefore(group, before);
      } else {
        const last = others[others.length - 1];
        const afterLast = last.nextElementSibling;
        if (afterLast !== group) list.insertBefore(group, afterLast);
      }
    };
    const finish = (ev) => {
      if (ev && ev.pointerId !== undefined && ev.pointerId !== pointerId) return;
      document.removeEventListener("pointermove", onMove, true);
      document.removeEventListener("pointerup", finish, true);
      document.removeEventListener("pointercancel", finish, true);
      group.classList.remove("dragging");
      document.body.classList.remove("pg-dragging");
      try {
        handle.releasePointerCapture?.(pointerId);
      } catch {
        /* ignore */
      }
      if (!moved) return;
      const domKinds = [...list.querySelectorAll(".project-group")].map((g) => g.dataset.kind);
      const rest = projectGroupPrefs.order.filter((k) => !domKinds.includes(k));
      projectGroupPrefs.order = [...domKinds, ...rest];
      saveProjectGroupPrefs();
      swipeState.path = null;
      swipeState.offset = 0;
    };
    document.addEventListener("pointermove", onMove, true);
    document.addEventListener("pointerup", finish, true);
    document.addEventListener("pointercancel", finish, true);
  });
}

/** 重读项目列表：解析完成后要立刻显示最新耗时与排序 */
async function refreshProjects() {
  try {
    S.projects = await invoke("list_projects");
    if (S.active) S.active = S.projects.find((p) => p.path === S.active.path) || S.active;
    renderProjectList();
    syncTabBusy();
  } catch {
    /* 列表刷新失败不影响主流程，下次 renderApp 会再来一次 */
  }
}

/** 一行的滑动手势：右滑露出「置顶」，左滑露出「移除」 */
function bindProjectRow(row, list) {
  const path = row.dataset.path;
  const item = row.querySelector(".project-item");
  let startX = 0;
  let startY = 0;
  let base = 0;
  let dx = 0;
  let dragging = false;
  let moved = false;
  let finished = false;
  let pointerId = null;

  const settle = (offset, animate = true) => {
    item.style.transition = animate ? "transform .18s cubic-bezier(.22,.61,.36,1)" : "none";
    item.style.transform = `translateX(${offset}px)`;
    row.classList.toggle("open", offset !== 0);
    swipeState.path = offset === 0 ? null : path;
    swipeState.offset = offset;
    // 打开一行时把别的行合上，避免列表里同时摊着好几个按钮
    list.querySelectorAll(".project-row.open").forEach((other) => {
      if (other !== row) {
        other.classList.remove("open");
        const oi = other.querySelector(".project-item");
        if (oi) {
          oi.style.transition = "transform .18s cubic-bezier(.22,.61,.36,1)";
          oi.style.transform = "translateX(0)";
        }
      }
    });
  };

  item.addEventListener("pointerdown", (e) => {
    if (e.button === 2) return; // 右键走上下文菜单
    if (e.target.closest(".swipe-btn")) return;
    dragging = true;
    moved = false;
    finished = false;
    pointerId = e.pointerId;
    startX = e.clientX;
    startY = e.clientY;
    base = swipeState.path === path ? swipeState.offset : 0;
    dx = base;
    // 手指/鼠标在条目外松开时条目收不到 pointerup，状态会卡在 dragging，
    // 之后再划过这一行就会莫名其妙地开始滑——所以在文档层兜一次。
    const onUp = (ev) => {
      if (ev.pointerId !== pointerId) return;
      document.removeEventListener("pointerup", onUp, true);
      document.removeEventListener("pointercancel", onUp, true);
      finish();
    };
    document.addEventListener("pointerup", onUp, true);
    document.addEventListener("pointercancel", onUp, true);
  });

  item.addEventListener("pointermove", (e) => {
    if (!dragging || e.pointerId !== pointerId) return;
    const mx = e.clientX - startX;
    const my = e.clientY - startY;
    // 先判方向：竖向为主就把手势让给列表滚动，不抢
    if (!moved && Math.abs(mx) < 8) return;
    if (!moved && Math.abs(mx) < Math.abs(my)) {
      dragging = false;
      return;
    }
    if (!moved) {
      moved = true;
      item.classList.add("swiping");
      // 行上也标一份：背后的操作按钮只在滑动/展开时显形（见 styles.css）
      row.classList.add("swiping");
      try {
        item.setPointerCapture?.(pointerId);
      } catch {
        /* 合成事件/异常指针 id 会抛 NotFoundError，捕获与否都不影响滑动 */
      }
      item.style.transition = "none";
    }
    // 超出边界带一点阻尼，手感上有"到头了"的反馈
    let next = base + mx;
    if (next > SWIPE_W) next = SWIPE_W + (next - SWIPE_W) * 0.28;
    if (next < -SWIPE_W) next = -SWIPE_W + (next + SWIPE_W) * 0.28;
    dx = next;
    item.style.transform = `translateX(${next}px)`;
  });

  const finish = () => {
    if (finished) return;
    finished = true;
    const wasMoved = moved;
    dragging = false;
    if (!wasMoved) return;
    item.classList.remove("swiping");
    row.classList.remove("swiping");
    const offset = dx <= -SWIPE_W * 0.45 ? -SWIPE_W : dx >= SWIPE_W * 0.45 ? SWIPE_W : 0;
    settle(offset);
    // 拖完紧跟的那次 click 不能当"点选项目"
    setTimeout(() => {
      moved = false;
    }, 0);
  };

  item.addEventListener("pointerup", finish);
  item.addEventListener("pointercancel", finish);

  item.addEventListener("click", (e) => {
    if (moved) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    // 滑开状态下点正文：先合上，不切项目（避免误触）
    if (swipeState.path === path) {
      settle(0);
      return;
    }
    selectProject(path);
  });

  item.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    const p = S.projects.find((x) => x.path === path);
    if (p) openProjectMenu(e.clientX, e.clientY, p);
  });

  row.querySelectorAll(".swipe-btn").forEach((btn) => {
    btn.addEventListener("click", async (e) => {
      e.stopPropagation();
      const p = S.projects.find((x) => x.path === path);
      settle(0);
      if (!p) return;
      if (btn.dataset.act === "pin") await togglePinProject(p);
      else if (btn.dataset.act === "remove") await removeProjectFlow(p);
    });
  });
}

async function selectProject(path) {
  const wasTools = S.toolsOpen;
  S.toolsOpen = false;
  S.toolPage = "";
  if (S.active?.path === path) {
    if (wasTools) renderApp();
    return;
  }
  await invoke("select_project", { project: path });
  S.active = S.projects.find((p) => p.path === path);
  S.pastedImages = [];
  // 换了项目：缺陷列表与打开中的详情都属于上一个项目，清干净
  resetBugState();
  // 原型/UI/对话状态都按项目隔离：不清、不打断各自项目正在跑的任务，
  // renderApp() 会把 P/U 和 S.messages 重新绑定到新项目的状态对象上
  renderApp();
  // 已加载过的会话直接复用内存里的消息（可能还有一轮对话在跑），不要再读盘覆盖
  await loadChatHistory(path);
  resumeChatTypewriter(path);
}

async function togglePinProject(p) {
  try {
    const meta = await invoke("pin_project", { path: p.path, pinned: !p.pinned });
    const local = S.projects.find((x) => x.path === p.path);
    if (local) {
      local.pinned = meta.pinned;
      local.pinnedAt = meta.pinnedAt;
    }
    renderProjectList();
    toast(meta.pinned ? `已置顶「${p.name}」` : `已取消置顶「${p.name}」`, "success");
  } catch (e) {
    toast(`置顶失败：${e}`, "error");
  }
}

async function removeProjectFlow(p) {
  const ok = await confirmDialog({
    title: "从列表移除项目",
    message: `「${p.name}」将从左侧项目列表里移除，**磁盘上的项目文件不会被删除**。\n\n目录：${p.path}`,
    okText: "从列表移除",
    danger: true,
  });
  if (!ok) return;
  try {
    await invoke("remove_project", { path: p.path });
    const wasActive = S.active?.path === p.path;
    S.projects = S.projects.filter((x) => x.path !== p.path);
    if (wasActive) {
      S.active = null;
      S.pastedImages = [];
      resetBugState();
    }
    // 项目从列表移除后，它的对话缓存在本次运行内也没必要留着
    chatByPath.delete(p.path);
    renderApp();
    toast("已从列表移除（文件仍在原目录）", "success");
  } catch (e) {
    toast(`移除失败：${e}`, "error");
  }
}

// ---------- 项目操作：右键中文菜单 ----------
let projMenuEl = null;
function closeProjectMenu() {
  projMenuEl?.remove();
  projMenuEl = null;
  document.removeEventListener("mousedown", onProjMenuOutside, true);
  document.removeEventListener("keydown", onProjMenuEsc, true);
}
function onProjMenuOutside(e) {
  if (projMenuEl && !projMenuEl.contains(e.target)) closeProjectMenu();
}
function onProjMenuEsc(e) {
  if (e.key === "Escape") closeProjectMenu();
}

function openProjectMenu(x, y, project) {
  closeProjectMenu();
  const items = [
    { id: "pin", label: project.pinned ? "取消置顶" : "置顶", icon: icon("pin", 15) },
    { id: "rename", label: "重命名", icon: icon("pencil", 15) },
    { id: "openDir", label: "在访达中打开目录", icon: icon("folder-open", 15) },
    { id: "select", label: "切换到该项目", icon: icon("corner-down-left", 15) },
    { id: "remove", label: "从列表移除（不删文件）", icon: icon("trash-2", 15), danger: true },
  ];
  projMenuEl = document.createElement("div");
  projMenuEl.className = "ctx-menu";
  projMenuEl.innerHTML = `
    <div class="ctx-title" title="${esc(project.path)}">${esc(project.name)}</div>
    ${items
      .map(
        (it) => `<button class="ctx-item ${it.danger ? "danger" : ""}" data-act="${it.id}">
          <span class="ctx-ico">${it.icon}</span><span>${esc(it.label)}</span>
        </button>`
      )
      .join("")}
  `;
  document.body.appendChild(projMenuEl);
  // 贴边修正，避免超出视口
  const rect = projMenuEl.getBoundingClientRect();
  const left = Math.min(x, window.innerWidth - rect.width - 8);
  const top = Math.min(y, window.innerHeight - rect.height - 8);
  projMenuEl.style.left = `${Math.max(8, left)}px`;
  projMenuEl.style.top = `${Math.max(8, top)}px`;

  projMenuEl.querySelectorAll(".ctx-item").forEach((btn) => {
    btn.onclick = async () => {
      const act = btn.dataset.act;
      closeProjectMenu();
      if (act === "pin") await togglePinProject(project);
      else if (act === "rename") await promptRenameProject(project);
      else if (act === "openDir")
        invoke("open_path", { path: project.path }).catch((e) => toast(String(e), "error"));
      else if (act === "remove") await removeProjectFlow(project);
      else if (act === "select") await selectProject(project.path);
    };
  });
  setTimeout(() => {
    document.addEventListener("mousedown", onProjMenuOutside, true);
    document.addEventListener("keydown", onProjMenuEsc, true);
  }, 0);
}

/** 通用确认弹窗。返回 Promise<boolean>，取消/关闭都是 false。
 *  不用 window.confirm：Tauri 的 WebView 不保证实现它，而且样式不可控。 */
function confirmDialog({ title, message, okText = "确定", cancelText = "取消", danger = false }) {
  return new Promise((resolve) => {
    const overlay = document.createElement("div");
    overlay.className = "overlay";
    const body = esc(message)
      .replace(/\*\*(.+?)\*\*/g, "<b>$1</b>")
      .replace(/\n/g, "<br>");
    overlay.innerHTML = `
      <div class="modal" style="max-width:440px">
        <div class="modal-head"><h2>${esc(title)}</h2><button class="icon-btn" id="cfClose">${icon("x", 16)}</button></div>
        <div class="modal-body"><div class="cf-msg">${body}</div></div>
        <div class="modal-foot">
          <button class="btn btn-ghost" id="cfCancel">${esc(cancelText)}</button>
          <button class="btn ${danger ? "btn-danger" : "btn-primary"}" id="cfOk">${esc(okText)}</button>
        </div>
      </div>`;
    document.body.appendChild(overlay);
    const done = (v) => {
      document.removeEventListener("keydown", onKey, true);
      overlay.remove();
      resolve(v);
    };
    const onKey = (e) => {
      // 只认 Esc：回车交给聚焦的按钮自己触发（危险操作默认聚焦「取消」，
      // 全局拦回车会把"我按回车是取消"变成确认，正好反了）
      if (e.key === "Escape") done(false);
    };
    document.addEventListener("keydown", onKey, true);
    overlay.querySelector("#cfClose").onclick = () => done(false);
    overlay.querySelector("#cfCancel").onclick = () => done(false);
    overlay.querySelector("#cfOk").onclick = () => done(true);
    overlay.onclick = (e) => {
      if (e.target === overlay) done(false);
    };
    // 危险操作默认聚焦在「取消」，免得一个回车就把项目移出去了
    overlay.querySelector(danger ? "#cfCancel" : "#cfOk").focus();
  });
}

// 重命名：只改显示名，不动项目目录
async function promptRenameProject(project) {
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal" style="max-width:440px">
      <div class="modal-head">
        <h2>重命名项目</h2>
        <button class="icon-btn" id="renameClose">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="field">
          <label>显示名称</label>
          <input type="text" id="renameInput" value="${esc(project.name)}" placeholder="输入新的项目名称" />
          <div class="field-hint">只修改左侧列表显示的名称，<b>不会改动项目目录</b>（目录：${esc(project.path)}）</div>
        </div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="renameCancel">取消</button>
        <button class="btn btn-primary" id="renameOk">保存</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const $ = (id) => overlay.querySelector(`#${id}`);
  const input = $("renameInput");
  input.focus();
  input.select();
  const close = () => overlay.remove();
  $("renameClose").onclick = close;
  $("renameCancel").onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay) close();
  };
  const submit = async () => {
    const name = input.value.trim();
    if (!name) {
      toast("项目名称不能为空", "error");
      return;
    }
    try {
      const meta = await invoke("rename_project", { path: project.path, name });
      const local = S.projects.find((p) => p.path === project.path);
      if (local) local.name = meta.name;
      if (S.active?.path === project.path) S.active.name = meta.name;
      close();
      renderProjectList();
      renderApp();
      toast("项目已重命名（目录未变）", "success");
    } catch (e) {
      toast(`重命名失败: ${e}`, "error");
    }
  };
  $("renameOk").onclick = submit;
  input.onkeydown = (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      submit();
    } else if (e.key === "Escape") {
      close();
    }
  };
}

/** 异步任务完成时页面可能已经重绘过（切 tab / 切项目），调用方捕获的旧容器
 *  已经脱离 DOM，往里写入用户看不到。统一换成当前仍挂载的 #viewContainer。 */
function ensureViewContainer(container) {
  const live = document.getElementById("viewContainer");
  return live && live.isConnected ? live : container;
}

function renderView() {
  const c = document.getElementById("viewContainer");
  if (S.tab === "logs") {
    renderLogs(c);
  } else if (S.tab === "design" && S.active?.kind === "minigame") {
    renderDesign(c);
  } else if (S.tab === "spec" && S.active && S.active.kind !== "minigame") {
    renderProductSpec(c);
  } else if (S.tab === "proto") {
    renderProto(c);
  } else if (S.tab === "ui") {
    renderUI(c);
  } else if (S.tab === "code") {
    renderCode(c);
  } else if (S.tab === "bugs") {
    renderBugs(c);
  } else {
    renderChat(c);
  }
}

// ---------- 小游戏：玩法设计卡 ----------

const gameDesignByPath = new Map();
function gameDesignState(path) {
  if (!gameDesignByPath.has(path)) {
    gameDesignByPath.set(path, {
      content: "",
      fromTemplate: false,
      loaded: false,
      loading: false,
      saving: false,
      dirty: false,
      error: "",
    });
  }
  return gameDesignByPath.get(path);
}

async function renderDesign(container) {
  container = ensureViewContainer(container);
  if (!S.active || S.active.kind !== "minigame") {
    renderChat(container);
    return;
  }
  const path = S.active.path;
  const gd = gameDesignState(path);
  const active = S.active;
  if (!gd.loaded && !gd.loading) {
    gd.loading = true;
    try {
      const st = await invoke("game_design_read", { project: path });
      if (S.active?.path === path) {
        gd.content = st?.content || "";
        gd.fromTemplate = !!st?.fromTemplate;
        gd.dirty = false;
        gd.error = "";
      }
    } catch (e) {
      gd.error = String(e);
    }
    gd.loaded = true;
    gd.loading = false;
    if (S.active?.path === path && S.tab === "design") renderDesign(container);
    return;
  }
  if (gd.loading) {
    container.innerHTML = `<div class="gd-view"><div class="gd-loading"><span class="spinner"></span> 正在读取玩法设计卡…</div></div>`;
    return;
  }
  if (gd.error) {
    container.innerHTML = `
      <div class="gd-view">
        <div class="pi-head">
          <div class="pi-icon">${icon("ruler", 22)}</div>
          <h2>玩法设计卡</h2>
        </div>
        <div class="pi-card gd-error">
          <p>读取失败：${esc(gd.error)}</p>
          <button class="btn-sm" id="gdRetry">重试</button>
        </div>
      </div>`;
    document.getElementById("gdRetry").onclick = () => {
      gd.loaded = false;
      gd.error = "";
      renderDesign(container);
    };
    return;
  }
  const engineLabel = GAME_ENGINE_SHORT[active.frontend] || active.frontend || "未识别";
  const orientationLabel = ORIENTATION_LABEL[active.orientation] || "未设置方向";
  container.innerHTML = `
    <div class="gd-view">
      <div class="pi-head">
        <div class="pi-icon">${icon("ruler", 22)}</div>
        <h2>玩法设计卡</h2>
        <p>先把核心循环、操作、胜负条件和验收清单写清楚；之后「玩法原型」与对话改代码都会读取并遵守这张卡。</p>
      </div>
      <div class="gd-meta">
        <span class="gd-chip">引擎：${esc(engineLabel)}</span>
        <span class="gd-chip">方向：${esc(orientationLabel)}</span>
        <span class="gd-chip" id="gdStatus">${gd.fromTemplate ? "默认模板 · 尚未保存" : "已保存到 .forge/game-design.md"}</span>
      </div>
      <div class="pi-card gd-card">
        <div class="gd-split">
          <div class="gd-pane gd-pane-edit">
            <div class="gd-pane-head"><span>Markdown 编辑</span><span class="gd-pane-hint">保存后对话与原型会按它对齐</span></div>
            <textarea class="gd-editor" id="gdContent" spellcheck="false" placeholder="在这里写玩法设计卡（Markdown）…">${esc(gd.content)}</textarea>
          </div>
          <div class="gd-pane gd-pane-preview">
            <div class="gd-pane-head"><span>实时预览</span><span class="gd-pane-hint">左侧编辑，右侧同步高亮渲染</span></div>
            <div class="gd-preview" id="gdPreview"></div>
          </div>
        </div>
        <div class="gd-foot">
          <span class="field-hint">保存后立即生效：对话、原型骨架和原型修改都会带上这张设计卡。</span>
          <div class="gd-actions">
            <button class="btn-sm" id="gdGoProto">${icon("layout-template", 14)} 去玩法原型</button>
            <button class="btn btn-sm btn-primary" id="gdSave">${icon("save", 14)} 保存设计卡</button>
          </div>
        </div>
      </div>
    </div>`;
  const editor = document.getElementById("gdContent");
  const preview = document.getElementById("gdPreview");
  const saveBtn = document.getElementById("gdSave");
  const renderPreview = () => {
    if (!preview) return;
    const html = renderClueMarkdown(gd.content);
    preview.innerHTML = html || '<p class="gd-preview-empty">还没有内容——在左侧写 Markdown，这里会实时渲染。</p>';
  };
  renderPreview();
  editor.oninput = () => {
    gd.content = editor.value;
    gd.dirty = true;
    renderPreview();
  };
  // 左右同步滚动（按比例），长文档对照着改更顺手
  editor.onscroll = () => {
    if (!preview) return;
    const max = editor.scrollHeight - editor.clientHeight;
    const ratio = max > 0 ? editor.scrollTop / max : 0;
    preview.scrollTop = ratio * (preview.scrollHeight - preview.clientHeight);
  };
  document.getElementById("gdGoProto").onclick = () => switchTab("proto");
  saveBtn.onclick = async () => {
    if (gd.saving) return;
    gd.saving = true;
    saveBtn.disabled = true;
    saveBtn.innerHTML = '<span class="spinner"></span> 保存中…';
    try {
      const st = await invoke("game_design_save", { project: path, content: gd.content });
      gd.content = st?.content ?? gd.content;
      gd.fromTemplate = false;
      gd.dirty = false;
      const status = document.getElementById("gdStatus");
      if (status) status.textContent = "已保存到 .forge/game-design.md";
      if (editor && editor.value !== gd.content) editor.value = gd.content;
      if (preview) {
        const html = renderClueMarkdown(gd.content);
        preview.innerHTML = html || '<p class="gd-preview-empty">还没有内容——在左侧写 Markdown，这里会实时渲染。</p>';
      }
      toast("玩法设计卡已保存，对话和原型会按它对齐", "success");
    } catch (e) {
      toast(`保存玩法设计卡失败：${e}`, "error");
    } finally {
      gd.saving = false;
      saveBtn.disabled = false;
      saveBtn.innerHTML = `${icon("save", 14)} 保存设计卡`;
    }
  };
}

// ---------- 通用需求 / 验收卡（非小游戏）：与玩法页同样的左右分屏编辑 ----------

const productSpecByPath = new Map();
function productSpecState(path) {
  if (!productSpecByPath.has(path)) {
    productSpecByPath.set(path, {
      content: "",
      fromTemplate: false,
      loaded: false,
      loading: false,
      saving: false,
      dirty: false,
      error: "",
    });
  }
  return productSpecByPath.get(path);
}

const SPEC_SAVED_TEXT = "已保存到 .forge/product-spec.md";

async function renderProductSpec(container) {
  container = ensureViewContainer(container);
  const active = S.active;
  if (!active || active.kind === "minigame") {
    renderChat(container);
    return;
  }
  const path = active.path;
  const ps = productSpecState(path);
  if (!ps.loaded && !ps.loading) {
    ps.loading = true;
    try {
      const st = await invoke("product_spec_read", { project: path });
      if (S.active?.path === path) {
        ps.content = st?.content || "";
        ps.fromTemplate = !!st?.fromTemplate;
        ps.dirty = false;
        ps.error = "";
      }
    } catch (e) {
      ps.error = String(e);
    }
    ps.loaded = true;
    ps.loading = false;
    if (S.active?.path === path && S.tab === "spec") renderProductSpec(container);
    return;
  }
  if (ps.loading) {
    container.innerHTML = `<div class="gd-view"><div class="gd-loading"><span class="spinner"></span> 正在读取需求 / 验收卡…</div></div>`;
    return;
  }
  if (ps.error) {
    container.innerHTML = `
      <div class="gd-view">
        <div class="pi-head">
          <div class="pi-icon">${icon("file-text", 22)}</div>
          <h2>需求 / 验收卡</h2>
        </div>
        <div class="pi-card gd-error">
          <p>读取失败：${esc(ps.error)}</p>
          <button class="btn-sm" id="psRetry">重试</button>
        </div>
      </div>`;
    document.getElementById("psRetry").onclick = () => {
      ps.loaded = false;
      ps.error = "";
      renderProductSpec(container);
    };
    return;
  }
  container.innerHTML = `
    <div class="gd-view spec-view">
      <div class="pi-head">
        <div class="pi-icon">${icon("file-text", 22)}</div>
        <h2>需求 / 验收卡</h2>
        <p>先把产品目标、核心流程、业务规则和验收清单写清楚；之后「原型」「UI 设计」、对话改代码与项目验收都会读取并遵守这张卡。</p>
      </div>
      <div class="gd-meta">
        <span class="gd-chip">${esc(kindLabel(active.kind))}</span>
        <span class="gd-chip" id="psStatus">${ps.fromTemplate ? "默认模板 · 尚未保存" : SPEC_SAVED_TEXT}</span>
      </div>
      <div class="pi-card gd-card">
        <div class="gd-split">
          <div class="gd-pane gd-pane-edit">
            <div class="gd-pane-head"><span>Markdown 编辑</span><span class="gd-pane-hint">保存后对话、原型与验收会按它对齐</span></div>
            <textarea class="gd-editor" id="psContent" spellcheck="false" placeholder="在这里写需求 / 验收卡（Markdown）…">${esc(ps.content)}</textarea>
          </div>
          <div class="gd-pane gd-pane-preview">
            <div class="gd-pane-head"><span>实时预览</span><span class="gd-pane-hint">左侧编辑，右侧同步高亮渲染</span></div>
            <div class="gd-preview" id="psPreview"></div>
          </div>
        </div>
        <div class="gd-foot">
          <span class="field-hint">保存在 .forge/product-spec.md；保存后立即生效：对话、原型、UI 与验收修复都会带上它。</span>
          <div class="gd-actions">
            <button class="btn-sm" id="psGoProto">${icon("layout-template", 14)} 去原型</button>
            <button class="btn btn-sm btn-primary" id="psSave">${icon("save", 14)} 保存需求卡</button>
          </div>
        </div>
      </div>
    </div>`;
  const editor = document.getElementById("psContent");
  const preview = document.getElementById("psPreview");
  const status = document.getElementById("psStatus");
  const saveBtn = document.getElementById("psSave");
  const renderPreview = () => {
    if (!preview) return;
    const html = renderClueMarkdown(ps.content);
    preview.innerHTML = html || '<p class="gd-preview-empty">还没有内容——在左侧写 Markdown，这里会实时渲染。</p>';
  };
  renderPreview();
  editor.oninput = () => {
    ps.content = editor.value;
    ps.dirty = true;
    if (status) status.textContent = "有未保存修改";
    renderPreview();
  };
  editor.onscroll = () => {
    if (!preview) return;
    const max = editor.scrollHeight - editor.clientHeight;
    const ratio = max > 0 ? editor.scrollTop / max : 0;
    preview.scrollTop = ratio * (preview.scrollHeight - preview.clientHeight);
  };
  document.getElementById("psGoProto").onclick = () => switchTab("proto");
  saveBtn.onclick = async () => {
    if (ps.saving) return;
    if (!ps.content.trim()) {
      toast("需求 / 验收卡不能为空：请至少写清产品目标与验收清单", "error");
      return;
    }
    ps.saving = true;
    saveBtn.disabled = true;
    saveBtn.innerHTML = '<span class="spinner"></span> 保存中…';
    try {
      const st = await invoke("product_spec_save", { project: path, content: ps.content });
      ps.content = st?.content ?? ps.content;
      ps.fromTemplate = false;
      ps.dirty = false;
      if (status) status.textContent = SPEC_SAVED_TEXT;
      if (editor && editor.value !== ps.content) editor.value = ps.content;
      if (preview) {
        const html = renderClueMarkdown(ps.content);
        preview.innerHTML = html || '<p class="gd-preview-empty">还没有内容——在左侧写 Markdown，这里会实时渲染。</p>';
      }
      toast("需求 / 验收卡已保存，对话与验收会按它执行", "success");
    } catch (e) {
      if (status) status.textContent = "保存失败，请重试";
      toast(`保存需求 / 验收卡失败：${e}`, "error");
    } finally {
      ps.saving = false;
      saveBtn.disabled = false;
      saveBtn.innerHTML = `${icon("save", 14)} 保存需求卡`;
    }
  };
}

// ---------- 小游戏素材 / 动画：导入、帧规格登记与校验问题 ----------

const ASSET_KIND_OPTIONS = [
  ["", "自动识别"],
  ["spritesheet", "精灵图"],
  ["skeleton", "骨骼 / 图集"],
  ["image", "图片"],
  ["model", "3D 模型"],
  ["audio", "音频"],
  ["font", "字体"],
  ["json", "JSON"],
  ["other", "其他"],
];
const ASSET_KIND_LABEL_MAP = Object.fromEntries(ASSET_KIND_OPTIONS.filter(([v]) => v));

function openGameAssetsModal() {
  const active = S.active;
  if (!active) return;
  if (active.kind !== "minigame") {
    toast("素材 / 动画管理仅用于小游戏项目", "info");
    return;
  }
  document.querySelector(".overlay.ga-overlay")?.remove();
  const overlay = document.createElement("div");
  overlay.className = "overlay ga-overlay";
  overlay.innerHTML = `
    <div class="modal ga-modal">
      <div class="modal-head">
        <div>
          <h2>素材 / 动画</h2>
          <div class="ga-sub" id="gaSub">正在读取素材目录…</div>
        </div>
        <button class="icon-btn" id="gaClose" type="button" title="关闭">${icon("x", 16)}</button>
      </div>
      <div class="modal-body ga-body" id="gaBody">
        <div class="gd-loading"><span class="spinner"></span> 正在扫描素材目录…</div>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const path = active.path;
  let state = null;
  let loading = false;
  let importing = false;
  let loadError = "";
  let notes = [];

  const body = () => overlay.querySelector("#gaBody");
  const sub = () => overlay.querySelector("#gaSub");
  const close = () => {
    document.removeEventListener("keydown", onKey, true);
    overlay.remove();
  };
  const onKey = (e) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      close();
    }
  };
  document.addEventListener("keydown", onKey, true);
  overlay.addEventListener("mousedown", (e) => {
    if (e.target === overlay) close();
  });
  overlay.querySelector("#gaClose").onclick = close;

  const updateSub = () => {
    const el = sub();
    if (!el) return;
    if (!state) {
      el.textContent = loading ? "正在读取素材目录…" : "小游戏素材与动作规格";
      return;
    }
    el.textContent = `引擎：${state.engineLabel || state.engine || "—"} · 素材目录：${state.assetDir} · 运行时前缀：${state.runtimePrefix}`;
  };

  const assetFileHtml = (f) => {
    const kindValue = f.kind !== f.autoKind && ASSET_KIND_LABEL_MAP[f.kind] ? f.kind : "";
    const options = ASSET_KIND_OPTIONS.map(
      ([v, label]) =>
        `<option value="${v}"${kindValue === v ? " selected" : ""}>${v === "" ? `自动识别（${esc(f.kindLabel || "其他")}）` : esc(label)}</option>`
    ).join("");
    const spec = [];
    if (f.width && f.height) spec.push(`${f.width}×${f.height}`);
    if (f.frameWidth && f.frameHeight) spec.push(`帧 ${f.frameWidth}×${f.frameHeight}`);
    if (f.fps) spec.push(`${f.fps}fps`);
    spec.push(fmtBytes(f.size || 0));
    return `
      <div class="ga-file" data-file="${esc(f.file)}">
        <div class="ga-file-head">
          <div class="ga-file-title">
            <span class="ga-file-name" title="${esc(f.file)}">${esc(f.file)}</span>
            <span class="gd-chip">${esc(f.kindLabel || "其他")}</span>
            <span class="ga-file-meta">${esc(spec.join(" · "))}</span>
          </div>
          <button class="btn btn-sm btn-primary ga-save" type="button" title="保存这个素材的规格">${icon("save", 13)} 保存</button>
        </div>
        <div class="ga-grid">
          <label class="ga-field">
            <span>类型</span>
            <select class="ga-select ga-kind">${options}</select>
          </label>
          <label class="ga-field">
            <span>角色 / 用途</span>
            <input class="ga-input ga-role" type="text" value="${esc(f.role || "")}" placeholder="player / enemy / coin" autocomplete="off" spellcheck="false" />
          </label>
          <label class="ga-field ga-span2">
            <span>动作 / 裁剪名</span>
            <input class="ga-input ga-anim" type="text" value="${esc(f.animation || "")}" placeholder="idle:0-3; run:4-7 或 GLB clip 名" autocomplete="off" spellcheck="false" />
          </label>
          <label class="ga-field">
            <span>帧宽</span>
            <input class="ga-input ga-fw" type="number" min="1" max="8192" step="1" value="${f.frameWidth ?? ""}" placeholder="48" />
          </label>
          <label class="ga-field">
            <span>帧高</span>
            <input class="ga-input ga-fh" type="number" min="1" max="8192" step="1" value="${f.frameHeight ?? ""}" placeholder="48" />
          </label>
          <label class="ga-field">
            <span>帧率 fps</span>
            <input class="ga-input ga-fps" type="number" min="0.1" max="240" step="0.1" value="${f.fps ?? ""}" placeholder="12" />
          </label>
          <div class="ga-field"></div>
          <label class="ga-field ga-span-full">
            <span>说明</span>
            <input class="ga-input ga-note" type="text" value="${esc(f.note || "")}" placeholder="给后续对话 / 原型生成看的备注" autocomplete="off" />
          </label>
        </div>
      </div>`;
  };

  const render = () => {
    if (!overlay.isConnected) return;
    updateSub();
    const b = body();
    if (!state) {
      if (loadError) {
        b.innerHTML = `<div class="gd-error"><span>读取素材失败：${esc(loadError)}</span><button class="btn-sm" id="gaRetryBtn" type="button">重试</button></div>`;
        b.querySelector("#gaRetryBtn").onclick = () => load();
      } else {
        b.innerHTML = `<div class="gd-loading"><span class="spinner"></span> 正在扫描素材目录…</div>`;
      }
      return;
    }
    const files = state.files || [];
    const issues = state.issues || [];
    const warnings = state.warnings || [];
    b.innerHTML = `
      <div class="ga-toolbar">
        <div class="ga-stats">
          <span class="gd-chip">${icon("image", 12)} ${files.length} 个素材</span>
          <span class="gd-chip">${esc(fmtBytes(state.totalBytes || 0))}</span>
          <span class="gd-chip" title="运行时引用前缀：${esc(state.runtimePrefix || "")}">${esc(state.assetDir || "")}</span>
        </div>
        <div class="ga-toolbar-actions">
          <button class="btn-sm" id="gaRefreshBtn" type="button" ${loading ? "disabled" : ""} title="重新扫描素材目录并校验">${icon("refresh-cw", 13)} 刷新</button>
          <button class="btn btn-sm btn-primary" id="gaImportBtn" type="button" ${importing || loading ? "disabled" : ""}>${
            importing ? '<span class="spinner"></span> 导入中…' : `${icon("upload", 13)} 导入素材`
          }</button>
        </div>
      </div>
      <div class="ga-hint">导入只把选中的本机文件复制到项目素材目录；同名但内容不同的文件不会覆盖，会另存为带编号的新文件，也不会删除任何文件。登记好的角色 / 动作 / 帧规格会随玩法设计卡一起进入对话、原型与验收提示词。</div>
      ${
        notes.length
          ? `<div class="ga-banner info">${notes.map((n) => `<div>${esc(n)}</div>`).join("")}</div>`
          : ""
      }
      ${
        issues.length
          ? `<div class="ga-banner error"><div class="ga-banner-title">${icon("triangle-alert", 14)} 校验发现 ${issues.length} 个问题</div><ul>${issues
              .map((i) => `<li>${esc(i)}</li>`)
              .join("")}</ul></div>`
          : ""
      }
      ${
        warnings.length
          ? `<div class="ga-banner warn"><div class="ga-banner-title">${icon("triangle-alert", 14)} 提醒 ${warnings.length} 条</div><ul>${warnings
              .map((i) => `<li>${esc(i)}</li>`)
              .join("")}</ul></div>`
          : ""
      }
      ${
        files.length
          ? `<div class="ga-list">${files.map(assetFileHtml).join("")}</div>`
          : `<div class="ga-empty">${icon("image", 26)}<b>还没有素材文件</b><span>点击「导入素材」选择本机图片 / 精灵图 / 图集 / 骨骼 / GLB / 音频 / 字体；<br/>未导入前代码会按玩法设计卡使用代码绘制占位。</span><button class="btn btn-sm btn-primary" id="gaEmptyImportBtn" type="button">${icon("upload", 13)} 导入素材</button></div>`
      }`;
    const refreshBtn = b.querySelector("#gaRefreshBtn");
    if (refreshBtn) refreshBtn.onclick = () => load();
    const importBtn = b.querySelector("#gaImportBtn");
    if (importBtn) importBtn.onclick = importFiles;
    const emptyImport = b.querySelector("#gaEmptyImportBtn");
    if (emptyImport) emptyImport.onclick = importFiles;
    b.querySelectorAll(".ga-save").forEach((btn) => {
      btn.onclick = () => saveFileMeta(btn);
    });
  };

  const load = async () => {
    if (loading) return;
    loading = true;
    loadError = "";
    if (state) render();
    try {
      const st = await invoke("game_assets_state", { project: path });
      if (!overlay.isConnected) return;
      state = st;
    } catch (e) {
      if (!overlay.isConnected) return;
      loadError = String(e);
    } finally {
      loading = false;
      if (overlay.isConnected) render();
    }
  };

  const importFiles = async () => {
    if (importing || loading) return;
    let picked;
    try {
      picked = await open({
        multiple: true,
        title: "选择要导入的素材文件",
        filters: [
          {
            name: "素材文件",
            extensions: [
              "png", "jpg", "jpeg", "webp", "gif", "svg", "json", "atlas", "skel", "glb", "gltf", "bin",
              "mp3", "ogg", "wav", "m4a", "flac", "aac", "fnt", "ttf", "otf", "woff", "woff2", "csv", "txt",
            ],
          },
        ],
      });
    } catch (e) {
      toast(`打开文件选择失败：${e}`, "error");
      return;
    }
    const paths = (Array.isArray(picked) ? picked : picked ? [picked] : []).map(String).filter(Boolean);
    if (!paths.length) return;
    importing = true;
    notes = [];
    render();
    try {
      const res = await invoke("game_assets_import", { project: path, paths });
      if (!overlay.isConnected) return;
      state = res?.state || state;
      notes = Array.isArray(res?.notes) ? res.notes : [];
      const imported = Array.isArray(res?.imported) ? res.imported : [];
      if (imported.length) {
        toast(`已导入 ${imported.length} 个素材，记得登记角色 / 动作 / 帧规格`, "success");
      } else if (notes.length) {
        toast(notes[0], "info");
      }
    } catch (e) {
      toast(`导入素材失败：${e}`, "error");
    } finally {
      importing = false;
      if (overlay.isConnected) render();
    }
  };

  const saveFileMeta = async (btn) => {
    const card = btn.closest(".ga-file");
    const file = card?.dataset.file;
    if (!file || btn.disabled) return;
    const val = (sel) => card.querySelector(sel)?.value ?? "";
    const parseOptInt = (raw) => {
      const t = String(raw).trim();
      if (!t) return null;
      const n = Number(t);
      if (!Number.isFinite(n) || !Number.isInteger(n) || n <= 0) return NaN;
      return n;
    };
    const parseOptFps = (raw) => {
      const t = String(raw).trim();
      if (!t) return null;
      const n = Number(t);
      return Number.isFinite(n) ? n : NaN;
    };
    const frameWidth = parseOptInt(val(".ga-fw"));
    const frameHeight = parseOptInt(val(".ga-fh"));
    const fps = parseOptFps(val(".ga-fps"));
    if (Number.isNaN(frameWidth) || Number.isNaN(frameHeight)) {
      toast("帧宽 / 帧高请填写正整数，或都留空", "error");
      return;
    }
    if ((frameWidth === null) !== (frameHeight === null)) {
      toast("帧宽和帧高要同时填写，或都留空", "error");
      return;
    }
    if (Number.isNaN(fps)) {
      toast("帧率请填写数字（0.1 ~ 240），或留空", "error");
      return;
    }
    const meta = {
      kind: val(".ga-kind"),
      role: val(".ga-role"),
      animation: val(".ga-anim"),
      frameWidth,
      frameHeight,
      fps,
      note: val(".ga-note"),
    };
    btn.disabled = true;
    const old = btn.innerHTML;
    btn.innerHTML = '<span class="spinner"></span> 保存中…';
    try {
      const st = await invoke("game_assets_save_meta", { project: path, file, meta });
      if (!overlay.isConnected) return;
      state = st || state;
      notes = [];
      toast(`已保存 ${file} 的素材信息`, "success");
      render();
    } catch (e) {
      toast(`保存素材信息失败：${e}`, "error");
      if (btn.isConnected) {
        btn.disabled = false;
        btn.innerHTML = old;
      }
    }
  };

  render();
  void load();
}

// ---------- 原型：导入 / 预览 ----------

// 原型面板状态：按项目隔离，切项目不会打断进行中的解析，切回来能看到进度/结果
function newProtoState() {
  return {
    view: "auto", // auto | import | preview
    state: null,
    source: "file", // file | url
    pickType: "file", // file | dir（本地来源时选单个文件还是整个文件夹）
    filePath: "",
    url: "",
    importing: false,
    editing: false, // 是否正在可视化修改原型（只能改 prototype 目录）
    editText: "", // 原型底部对话框输入
    presetId: "", // 设计规范预设 id（空 = 使用全局默认）
    pastedImages: [], // 原型对话框粘贴的截图：{path,name,dataUrl}
    brief: "", // 一句话创建骨架输入
    replicating: false, // 是否正在「按 UI 规范生成代码」
    progress: "",
    thinking: "",
    tools: [],
    notices: [],
    collapsed: false,
    versions: [], // 原型历史版本（新版本在前）
    viewVersion: "", // 非空 = 正在预览某个历史版本
    clues: [], // 每次修改原型后由 Claude 提炼的线索
    cluesOpen: true, // 左侧线索浮窗是否展开（用户可手动收起）
    tags: [], // 用户标注的标签 / 需求文本（等同项目需求，落盘 .forge/prototype/tags.json，清空/重导入不丢）
    activePage: "", // 当前预览 iframe 实际显示的页面名（由注入脚本上报；不同页面显示各自的标签 / 说明）
    tagsLoadError: "", // 标签文件读取失败时置位：防止前端拿内存数据覆盖原文件
    noteDraft: null, // 正在录入 / 修改需求文本的草稿：{id,path,text,x,y,isNew}
    overlayCollapsed: false, // 预览区左侧「思考过程」浮窗是否往左收成窄条
    // 修改队列：{id,text,status:"running"|"queued",createdAt,steps:[string]}
    // steps 是从这句话里拆出的需求点，左侧按「1 父线索 + n 子线索」展示
    editQueue: [],
    editSeq: 0,
    editPumping: false, // 正在串行处理队列（同一时间只跑一条修改）
    // 首版骨架的大任务：{ brief, status: planning|running|done|failed, tasks: [{title,page,blocks,status}], collapsed }
    skeletonTask: null,
  };
}
const protoByPath = new Map();
function protoState(path) {
  if (!path) return newProtoState();
  if (!protoByPath.has(path)) protoByPath.set(path, newProtoState());
  return protoByPath.get(path);
}
let P = newProtoState(); // 当前展示项目的原型状态指针（renderProto 重新绑定）

function resetProtoImport(p) {
  p.pickType = "file";
  p.filePath = "";
  p.url = "";
  p.brief = "";
  p.progress = "";
  p.thinking = "";
  p.tools = [];
  p.notices = [];
  p.collapsed = false;
  p.importing = false;
  p.viewVersion = "";
  p.versions = [];
}

async function renderProto(container) {
  container = ensureViewContainer(container);
  if (!S.active) {
    container.innerHTML = `
      <div class="chat-view"><div class="chat-main"><div class="messages"><div class="chat-empty">
        <div class="ce-icon">${icon("layout-template", 32)}</div><h2>还没有选择项目</h2>
        <p>先在左侧新建或选择一个项目，然后把原型文件导入进来，或直接粘贴原型地址。</p>
      </div></div></div></div>`;
    return;
  }

  // P 指向当前展示项目的状态对象；切项目时各自独立，互不打断
  const path = S.active.path;
  P = protoState(path);
  // 每次都读一次状态：可能在对话区导出过、或换过项目
  try {
    P.state = await invoke("prototype_state", { project: path });
  } catch (e) {
    P.state = null;
  }
  try {
    P.versions = (await invoke("prototype_versions", { project: path })) || [];
  } catch (e) {
    P.versions = [];
  }
  try {
    P.clues = (await invoke("prototype_clues", { project: path }))?.clues || [];
  } catch (e) {
    P.clues = [];
  }
  try {
    P.tags = (await invoke("prototype_tags", { project: path })) || [];
    P.tagsLoadError = "";
  } catch (e) {
    // 读取失败保留内存里的旧值，但置错误位：保存会被拦下，避免误覆盖原文件
    if (!P.tagsLoadError) toast(`读取功能标签失败: ${e}`, "error");
    P.tagsLoadError = String(e);
  }
  // 重新打开项目 / 重启应用后，优先读落盘的骨架进度（含每页 done/failed/paused）；
  // 老项目没有进度文件时由后端从项目日志还原，仍读不到才退回「已归档」的历史线索
  if (!P.skeletonTask) {
    try {
      const saved = await invoke("prototype_skeleton_state", { project: path });
      if (saved && Array.isArray(saved.tasks) && saved.tasks.length) {
        P.skeletonTask = {
          brief: saved.brief || "",
          status: saved.status || "done",
          tasks: saved.tasks,
          collapsed: false,
        };
      }
    } catch {
      /* 读取失败不阻断原型页 */
    }
  }
  if (!P.skeletonTask) P.skeletonTask = skeletonTaskFromClues(P);
  if (P.viewVersion && !P.versions.some((v) => v.id === P.viewVersion)) P.viewVersion = "";
  if (P.view === "auto") P.view = P.state?.exists ? "preview" : "import";

  if (P.view === "import") {
    renderProtoImport(container);
  } else if (P.view === "replicate") {
    renderProtoReplicate(container);
  } else {
    renderProtoPreview(container);
  }
}

function renderProtoImport(container) {
  container = ensureViewContainer(container);
  const hasExisting = !!(P.state && P.state.exists);
  container.innerHTML = `
    <div class="proto-import-view">
      <div class="pi-head">
        <div class="pi-icon">${icon("layout-template", 22)}</div>
        <h2>导入原型</h2>
        <p>导入原型文件，或粘贴原型地址。Claude 会解析内容，生成一份可在本应用内直接预览的高保真原型。</p>
      </div>
      <div class="pi-card">
        <div class="pi-seg">
          <button class="pi-seg-btn ${P.source === "file" ? "active" : ""}" data-src="file">${icon("file-text", 14)} 本地文件</button>
          <button class="pi-seg-btn ${P.source === "url" ? "active" : ""}" data-src="url">${icon("link", 14)} 原型地址</button>
          <button class="pi-seg-btn ${P.source === "brief" ? "active" : ""}" data-src="brief">${icon("message-square", 14)} 一句话创建</button>
        </div>
        <div class="pi-body">
          ${P.source === "brief" ? `
            <textarea class="pi-url pi-brief" id="protoBrief" rows="3" placeholder="${S.active?.kind === "minigame" ? "例如：横版跑酷：开始界面 → 跳跃躲障碍吃金币 → 撞障碍扣血 → 到达终点结算，按 R 重开；操作：空格跳跃" : "例如：一个在线课程 App，有首页、课程列表、课程详情、视频播放、会员中心和我的学习"}">${esc(P.brief)}</textarea>
            <div class="field-hint">${S.active?.kind === "minigame" ? "描述核心玩法循环、操作和胜负条件；Claude 会按游戏画面生成可点击的玩法原型（开始 / 玩法 / 结算），不套 App 底栏。可先去「玩法」页完善设计卡。" : "用一句话描述你的产品，Claude 会据此生成可预览的原型骨架（无需素材或链接）"}</div>
            ${S.active?.kind === "minigame" ? `<div class="gd-inline-link"><button class="btn-sm" id="protoOpenDesign">${icon("ruler", 14)} 打开玩法设计卡</button></div>` : ""}
          ` : P.source === "file" ? `
            <div class="pi-pick-mode">
              <button class="pi-mode-btn ${P.pickType === "file" ? "active" : ""}" data-pick="file">${icon("file-text", 14)} 单个文件</button>
              <button class="pi-mode-btn ${P.pickType === "dir" ? "active" : ""}" data-pick="dir">${icon("folder", 14)} 整个文件夹</button>
            </div>
            <button class="pi-pick ${P.filePath ? "has-file" : ""}" id="protoPickFile">${P.filePath ? `已选：${esc(P.filePath)}` : P.pickType === "dir" ? "选择原型文件夹…" : "选择原型文件…"}</button>
            <div class="field-hint">${P.pickType === "dir" ? "选择整个文件夹，自动读取其中的 HTML 及关联资源（跳过依赖、构建等目录）" : "支持 HTML / Markdown / 图片 / PDF / 代码文件等（≤8MB）"}</div>
          ` : `
            <input class="pi-url" id="protoUrl" placeholder="https://example.com/prototype" value="${esc(P.url)}" />
            <div class="field-hint">填入在线原型地址，Claude 会抓取并解析为预览文件</div>
          `}
        </div>
        <div class="pi-foot">
          ${hasExisting ? `<button class="btn-sm" id="protoCancel">取消，返回预览</button>` : ""}
          <button class="btn btn-primary" id="protoDo" ${P.importing ? "disabled" : ""}>
            ${P.importing ? '<span class="spinner"></span> 生成中…' : P.source === "brief" ? "一句话创建原型" : "解析并生成预览"}
          </button>
        </div>
      </div>
      ${P.importing ? protoProgressHtml() : ""}
    </div>`;

  container.querySelectorAll(".pi-seg-btn").forEach((b) => {
    b.onclick = () => {
      P.source = b.dataset.src;
      renderProtoImport(container);
    };
  });
  container.querySelectorAll(".pi-mode-btn").forEach((b) => {
    b.onclick = () => {
      P.pickType = b.dataset.pick;
      P.filePath = "";
      renderProtoImport(container);
    };
  });
  const pick = document.getElementById("protoPickFile");
  if (pick) {
    pick.onclick = async () => {
      try {
        const isDir = P.pickType === "dir";
        const selected = await open(
          isDir
            ? { directory: true, multiple: false, title: "选择原型文件夹" }
            : {
                multiple: false,
                title: "选择原型文件",
                filters: [
                  {
                    name: "原型 / 文档 / 图片",
                    extensions: [
                      "html", "htm", "md", "txt", "pdf", "png", "jpg", "jpeg", "webp", "svg",
                      "json", "vue", "tsx", "jsx", "js", "css",
                    ],
                  },
                ],
              }
        );
        if (!selected) return;
        P.filePath = Array.isArray(selected) ? selected[0] : selected;
        renderProtoImport(container);
      } catch (e) {
        toast(`选择失败: ${e}`, "error");
      }
    };
  }
  const urlInput = document.getElementById("protoUrl");
  if (urlInput) {
    urlInput.oninput = () => {
      P.url = urlInput.value;
    };
  }
  const briefInput = document.getElementById("protoBrief");
  if (briefInput) {
    briefInput.oninput = () => {
      P.brief = briefInput.value;
    };
  }
  document.getElementById("protoCancel")?.addEventListener("click", () => {
    P.view = "preview";
    resetProtoImport(P);
    renderProto(container);
  });
  document.getElementById("protoOpenDesign")?.addEventListener("click", () => switchTab("design"));
  document.getElementById("protoDo").onclick = () =>
    P.source === "brief" ? doCreateBrief(container) : doImportPrototype(container);
}

/** 一句话创建原型骨架：Claude 直接生成首版，流程与导入共用进度面板。 */
async function doCreateBrief(container) {
  const path = S.active.path;
  const projectLabel = projectName(path);
  const p = P;
  const brief = (p.brief || "").trim();
  if (!brief) {
    toast("请先用一句话描述你想要的原型", "error");
    return;
  }
  p.importing = true;
  p.progress = "";
  p.thinking = "";
  p.tools = [];
  p.notices = [];
  p.collapsed = false;
  if (p === P) renderProtoImport(container);
  syncTabBusy();

  const channel = protoProgressChannel(p, path);
  try {
    const st = await invoke("prototype_create_brief", { project: path, brief, channel, skeleton: false });
    p.state = st;
    p.importing = false;
    p.view = "preview";
    resetProtoImport(p);
    syncTabBusy();
    if (S.active?.path === path && S.tab === "proto") {
      renderProto(container);
      toast("原型骨架已生成，可直接预览和继续修改", "success");
    } else {
      toast(`${projectLabel}：原型骨架已生成`, "success");
    }
    notifyDone("原型骨架已生成", `${projectLabel}：可以预览并继续让 Claude 修改`);
  } catch (e) {
    p.importing = false;
    updateProtoProgress(p);
    syncTabBusy();
    toast(`${projectLabel} 创建失败: ${e}`, "error");
  }
}

/** 新建项目后的首版骨架：按架构规划拆成页面小任务，Claude 逐项重做，
 *  每完成一项立刻刷新预览；全部完成后收起小任务列表，大任务显示「已完成」。 */
async function generateSkeletonForProject(path, brief, plan) {
  // 没有 Claude CLI 时不打扰用户：保留项目生成时的可预览模板
  if (!S.boot?.claudeOk) return;
  const p = protoState(path);
  const view = () => document.getElementById("viewContainer");
  p.source = "brief";
  p.brief = brief;
  p.view = "preview";
  p.importing = false;
  p.progress = "";
  p.thinking = "";
  p.tools = [];
  p.notices = [];
  p.collapsed = false;

  // 小任务直接来自已经规划好的页面；模型规划失败时退化成单任务，走原来的整份骨架
  const pages = (plan?.pages || []).filter((x) => String(x?.name || "").trim());
  const tasks = pages.map((x) => ({
    title: String(x.name).trim(),
    page: String(x.name).trim(),
    blocks: (x.blocks || []).map((b) => String(b).trim()).filter(Boolean),
    status: "queued",
    fallback: false,
  }));
  if (!tasks.length) {
    tasks.push({ title: "生成首版骨架", page: "", blocks: [], status: "queued", fallback: true });
  }
  p.skeletonTask = { brief, status: "planning", tasks, collapsed: false };
  persistSkeleton(path);
  syncTabBusy();
  if (S.active?.path === path && S.tab === "proto") {
    renderProto(view());
    ensureProtoEditOverlay(p);
  }
  // 让「拆解任务中」有可感知的一拍，再进入逐页实现
  await new Promise((r) => setTimeout(r, 600));
  if (!p.skeletonTask || p.skeletonTask.status !== "planning") return;
  await runSkeletonTasks(path);
}

/** 逐页执行首版骨架任务：首次生成和失败重试共用，已完成的页面直接跳过。
 *  失败时把当前页标成「失败」、其余未跑页面标成「已暂停」，等用户点重试。 */
async function runSkeletonTasks(path) {
  const p = protoState(path);
  const s = p.skeletonTask;
  if (!s) return;
  const tasks = s.tasks || [];
  const view = () => document.getElementById("viewContainer");
  const projectLabel = projectName(path);
  // 重试时把上次失败的页和暂停的页重新排进队列
  for (const t of tasks) {
    if (t.status === "failed" || t.status === "paused") t.status = "queued";
  }
  const first = tasks.findIndex((t) => t.status !== "done");
  if (first < 0) {
    s.status = "done";
    s.collapsed = false;
    updateProtoCluesDom(p);
    syncTabBusy();
    return;
  }
  s.status = "running";
  s.collapsed = false;
  p.view = "preview";
  p.progress = "";
  p.thinking = "";
  p.tools = [];
  p.notices = [];
  persistSkeleton(path);
  syncTabBusy();
  updateProtoCluesDom(p);
  if (S.active?.path === path && S.tab === "proto") {
    renderProto(view());
    ensureProtoEditOverlay(p);
  }

  try {
    for (let i = first; i < tasks.length; i++) {
      const task = tasks[i];
      if (task.status === "done") continue;
      task.status = "running";
      // 多页生成时预览自动切到正在生成的页面；标签 / 说明也跟着这一页显示
      if (normalizeProtoPageName(task.page)) {
        p.activePage = normalizeProtoPageName(task.page);
        if (S.active?.path === path && S.tab === "proto") {
          renderProtoTags(p);
          sendProtoGoto(p.activePage);
        }
      }
      persistSkeleton(path);
      p.progress = "";
      p.thinking = "";
      p.tools = [];
      p.notices = [`第 ${i + 1}/${tasks.length} 项：${task.title}`];
      updateProtoProgress(p);
      updateProtoCluesDom(p);
      if (S.active?.path === path && S.tab === "proto") ensureProtoEditOverlay(p);

      const channel = protoProgressChannel(p, path);
      const st = task.fallback
        ? await invoke("prototype_create_brief", { project: path, brief: s.brief, channel, skeleton: true })
        : await invoke("prototype_page_task", {
            project: path,
            brief: s.brief,
            page: task.page,
            blocks: task.blocks,
            index: i,
            total: tasks.length,
            channel,
          });
      p.state = st;
      task.status = "done";
      persistSkeleton(path);
      // 完成一项就同步刷新预览 + 标签：标签 / 说明按页逐个补齐
      await refreshProtoFrame(path);
      await reloadProtoTags(path, p);
      // 该页原型出完后，把自动标签逐个模拟用户点选绑定到具体元素；匹配不到元素的转为说明
      await resolveProtoTagsNow(path, p, task.page || p.activePage);
      updateProtoCluesDom(p);
    }
  } catch (e) {
    const failed = tasks.find((t) => t.status === "running");
    if (failed) failed.status = "failed";
    // 还没跑的页面标成「已暂停」，重试时从失败页继续，不再显示成永远排队
    for (const t of tasks) if (t.status === "queued") t.status = "paused";
    s.status = "failed";
    s.collapsed = false;
    persistSkeleton(path);
    p.importing = false;
    syncTabBusy();
    removeProtoEditOverlay();
    updateProtoCluesDom(p);
    if (S.active?.path === path && S.tab === "proto") renderProto(view());
    const at = tasks.findIndex((t) => t.status === "failed") + 1;
    toast(`${projectLabel}：首版骨架第 ${at}/${tasks.length} 项失败（${e}），已保留已完成页面`, "error");
    return;
  }

  s.status = "done";
  // 完成后保留「1 父线索 + n 子线索」的展开状态，用户仍能看到首版骨架包含哪些页面
  s.collapsed = false;
  persistSkeleton(path);
  p.importing = false;
  p.view = "preview";
  syncTabBusy();
  removeProtoEditOverlay();
  await refreshProtoFrame(path);
  updateProtoCluesDom(p);
  // 原型耗时写进了 meta，刷新左侧列表才有「原型 N 秒」
  void refreshProjects();
  if (S.active?.path === path && S.tab === "proto") {
    renderProto(view());
    toast(`首版骨架已生成（${tasks.length} 项任务）`, "success");
  } else {
    toast(`${projectLabel}：首版骨架已生成`, "success");
  }
  notifyDone("原型骨架已生成", `${projectLabel}：${tasks.length} 项任务已完成`);
  // 生成完成后自动跑反模板化检查 + 本地验收
  try {
    const html = await invoke("read_prototype_html", { project: path });
    if (html) void runDesignCheck(path, "proto", html, p.activePage || "原型", p.presetId || defaultDesignPresetId());
  } catch (e) {
    /* 忽略 */
  }
  if (S.boot?.verifyAuto !== false) setTimeout(() => void runChatVerify(path, { auto: true }), 300);
}

/** 失败后重试：从第一个失败 / 暂停的页面继续跑，已完成的页面不重复。 */
async function retrySkeletonTask(path) {
  const p = protoState(path);
  const s = p.skeletonTask;
  if (!p || !s || protoTaskActive(p)) return;
  const next = (s.tasks || []).find((t) => t.status === "failed" || t.status === "paused");
  if (!next) return;
  await runSkeletonTasks(path);
}

/** tool 项可能是老的字符串，也可能是 {name, input}，统一取显示名 */
function toolLabel(t) {
  return typeof t === "string" ? t : (t?.name || "tool");
}

/** 从 tool 事件的 input（JSON 字符串）里解析写文件信息。
 *  返回 { path, lang, content } 或 null。只关心 Write/Edit/MultiEdit 这类写操作。 */
function parseWriteTool(t) {
  if (typeof t !== "object" || !t) return null;
  const name = String(t.name || "");
  if (!/^(Write|Edit|MultiEdit|NotebookEdit)$/i.test(name)) return null;
  let input = t.input;
  if (typeof input === "string") {
    try { input = JSON.parse(input); } catch { return null; }
  }
  if (!input || typeof input !== "object") return null;
  let path = input.file_path || input.filePath || input.notebook_path || input.path || "";
  let content = input.content ?? input.new_string ?? input.newString ?? input.edits ?? "";
  if (typeof content !== "string") content = JSON.stringify(content, null, 2);
  if (!path && !content) return null;
  const ext = String(path).split(".").pop()?.toLowerCase() || "";
  const langMap = { vue: "html", js: "javascript", jsx: "javascript", ts: "typescript", tsx: "typescript", html: "html", htm: "html", css: "css", scss: "css", less: "css", json: "json", md: "markdown", py: "python", java: "java", go: "go", rs: "rust", php: "php" };
  return { path: String(path), lang: langMap[ext] || ext || "text", content: String(content), op: name };
}

/** 把进度浮窗内的滚动区钉在最下面（思考内容/正文/通知各自独立）。 */
function stickProgressToBottom(root, ids = ["protoProgThink", "protoProgText", "protoProgNotices"]) {
  if (!root) return;
  // 思考块 / 回复正文 / 提示各自滚动，始终露出最新一行
  for (const id of ids) {
    const el = root.querySelector(`#${id}`);
    if (el) el.scrollTop = el.scrollHeight;
  }
  // 外层浮窗或进度卡片本身在长内容下也会滚动，同样钉到底部
  for (const el of [root, root.querySelector(".pi-progress")]) {
    if (el) el.scrollTop = el.scrollHeight;
  }
}

/** UI 页的进度面板：思考过程、回复正文、左栏分析区都跟随最新内容滚动。 */
function stickUiProgressToBottom() {
  for (const id of ["uiProgThink", "uiProgText", "uiProgNotices"]) {
    const el = document.getElementById(id);
    if (el) el.scrollTop = el.scrollHeight;
  }
  const scroller = document.querySelector(".ui-left-pane .ui-analyze-top");
  if (scroller) scroller.scrollTop = scroller.scrollHeight;
}

/** 线索用的 Markdown 渲染：标题 / 列表 / 引用 / 代码块 / 粗体 / 行内代码 / ==高亮==。
 *  线索来自模型输出，先 esc 再套标签；链接只放行 http(s)，避免远端内容注入。 */
function renderClueMarkdown(md = "") {
  const inline = (s) => {
    const codes = [];
    let out = esc(s).replace(/`([^`]+)`/g, (_, code) => {
      codes.push(`<code>${code}</code>`);
      return `\u0000${codes.length - 1}\u0000`;
    });
    out = out
      .replace(/==([^=]+)==/g, '<mark class="md-hl">$1</mark>')
      .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
      .replace(/__([^_]+)__/g, "<strong>$1</strong>")
      .replace(/(^|[^*])\*([^*\n]+)\*/g, "$1<em>$2</em>")
      .replace(/~~([^~]+)~~/g, "<del>$1</del>")
      .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noreferrer">$1</a>');
    for (let k = 0; k < 3 && out.includes("\u0000"); k++) {
      out = out.replace(/\u0000(\d+)\u0000/g, (_, i) => codes[Number(i)]);
    }
    return out;
  };
  const lines = String(md || "").replace(/\r\n?/g, "\n").split("\n");
  const out = [];
  let list = "";
  let quote = false;
  let code = null;
  const closeBlocks = () => {
    if (list) { out.push(`</${list}>`); list = ""; }
    if (quote) { out.push("</blockquote>"); quote = false; }
  };
  for (const raw of lines) {
    const line = raw.trimEnd();
    const fence = line.match(/^```\s*([\w+-]*)\s*$/);
    if (fence) {
      if (code) {
        out.push(`<pre class="md-pre"><code>${highlightCode(code.lines.join("\n"), code.lang)}</code></pre>`);
        code = null;
      } else {
        closeBlocks();
        code = { lang: fence[1] || "", lines: [] };
      }
      continue;
    }
    if (code) { code.lines.push(raw); continue; }
    if (!line.trim()) { closeBlocks(); continue; }
    const task = line.match(/^\s*[-*+]\s+\[([ xX])\]\s+(.*)$/);
    if (task) {
      if (quote) { out.push("</blockquote>"); quote = false; }
      if (list && list !== "ul") { out.push(`</${list}>`); list = ""; }
      if (!list) { out.push("<ul>"); list = "ul"; }
      const done = task[1].toLowerCase() === "x";
      out.push(`<li class="md-task${done ? " done" : ""}"><span class="md-check" aria-hidden="true">${done ? "✓" : ""}</span><span>${inline(task[2])}</span></li>`);
      continue;
    }
    const ul = line.match(/^\s*[-*+]\s+(.*)$/);
    const ol = line.match(/^\s*\d+[.)]\s+(.*)$/);
    if (ul || ol) {
      const want = ul ? "ul" : "ol";
      if (quote) { out.push("</blockquote>"); quote = false; }
      if (list && list !== want) { out.push(`</${list}>`); list = ""; }
      if (!list) { out.push(`<${want}>`); list = want; }
      out.push(`<li>${inline((ul || ol)[1])}</li>`);
      continue;
    }
    if (list) { out.push(`</${list}>`); list = ""; }
    const h = line.match(/^(#{1,6})\s+(.*)$/);
    if (h) {
      if (quote) { out.push("</blockquote>"); quote = false; }
      out.push(`<div class="md-h md-h${h[1].length}">${inline(h[2])}</div>`);
      continue;
    }
    const bq = line.match(/^\s*>\s?(.*)$/);
    if (bq) {
      if (!quote) { out.push("<blockquote>"); quote = true; }
      out.push(`<div>${inline(bq[1])}</div>`);
      continue;
    }
    if (quote) { out.push("</blockquote>"); quote = false; }
    out.push(`<p>${inline(line)}</p>`);
  }
  if (code) out.push(`<pre class="md-pre"><code>${highlightCode(code.lines.join("\n"), code.lang)}</code></pre>`);
  closeBlocks();
  return out.join("");
}

/** 首版骨架任务是否正在进行（拆解中 / 逐页实现中）。 */
function protoTaskActive(p = P) {
  const s = p.skeletonTask;
  return !!s && (s.status === "planning" || s.status === "running");
}

/** 没有进度文件、也没有项目日志可还原时，用线索搭一棵「已归档」的骨架树：
 *  只说明规划过哪些页面，不声称已经生成完成（避免把失败 / 没跑到的页误标成已完成）。 */
function skeletonTaskFromClues(p) {
  const clues = p.clues || [];
  const parent = clues.find((c) => c.source === "新建项目时的原型骨架描述");
  const pages = clues.filter((c) => c.source === "新建项目时的页面规划");
  if (!parent || !pages.length) return null;
  return {
    brief: parent.text || "",
    status: "archived",
    collapsed: false,
    tasks: pages.map((c) => ({
      title: String(c.page || "").trim() || "页面",
      page: String(c.page || "").trim(),
      blocks: String(c.text || "")
        .split(/\s*·\s*/)
        .map((s) => s.trim())
        .filter(Boolean),
      status: "archived",
      fallback: false,
    })),
  };
}

/** 把首版骨架进度落盘（每页开始 / 完成 / 失败时调用），保证重启后状态真实。 */
function persistSkeleton(path) {
  const s = protoState(path).skeletonTask;
  if (!s) return;
  const skeleton = {
    brief: s.brief || "",
    status: s.status || "",
    tasks: (s.tasks || []).map((t) => ({
      title: t.title || "",
      page: t.page || "",
      blocks: t.blocks || [],
      status: t.status || "",
      fallback: !!t.fallback,
    })),
  };
  invoke("prototype_skeleton_save", { project: path, skeleton }).catch(() => {
    /* 进度落盘失败不阻断生成 */
  });
}

/** 线索总数：按「1 父线索 + n 子线索」的可见条目统计，和左侧目录保持一致。 */
function protoClueCount(p = P) {
  const owned = (c) =>
    !!p.skeletonTask &&
    (c.source === "新建项目时的原型骨架描述" || c.source === "新建项目时的页面规划");
  const visible = (p.clues || []).filter((c) => !owned(c)).length;
  let n = visible;
  if (p.skeletonTask) n += 1 + (p.skeletonTask.tasks || []).length;
  for (const e of p.editQueue || []) {
    const steps = (e.steps || []).filter(Boolean);
    n += steps.length >= 1 ? 1 + steps.length : 1;
  }
  return n;
}

/** 线索状态徽标：已完成 / 实现中 / 队列中（同时排队多条时从 1 开始带序号）。 */
function clueStatusBadge(status, queueNo = 0, queueTotal = 0) {
  if (status === "running") {
    return `<span class="pc-badge running"><span class="spinner pc-spin"></span>实现中</span>`;
  }
  if (status === "queued") {
    const showNo = queueTotal > 1 || queueNo > 1;
    return `<span class="pc-badge queued">队列中${showNo ? ` ${queueNo}` : ""}</span>`;
  }
  if (status === "failed") {
    return `<span class="pc-badge failed">失败</span>`;
  }
  if (status === "paused") {
    return `<span class="pc-badge queued">已暂停</span>`;
  }
  if (status === "waiting") {
    return `<span class="pc-badge queued">待执行</span>`;
  }
  if (status === "archived") {
    return `<span class="pc-badge">已归档</span>`;
  }
  return `<span class="pc-badge done">已完成</span>`;
}

/** 大任务状态：拆解任务中 / 实现中 / 已完成 / 生成失败。 */
function skeletonTaskBadge(status) {
  if (status === "planning") {
    return `<span class="pc-badge running"><span class="spinner pc-spin"></span>拆解任务中</span>`;
  }
  if (status === "running") {
    return `<span class="pc-badge running"><span class="spinner pc-spin"></span>实现中</span>`;
  }
  if (status === "failed") {
    return `<span class="pc-badge failed">生成失败</span>`;
  }
  if (status === "archived") {
    return `<span class="pc-badge">已归档</span>`;
  }
  return `<span class="pc-badge done">已完成</span>`;
}

/** 首版骨架的「大任务 → 小任务」树：拆解完成后列出 1..N 页，
 *  全部完成后自动收起小任务，只保留大任务的「已完成」。 */
function skeletonTaskHtml(p) {
  const s = p.skeletonTask;
  if (!s) return "";
  const tasks = s.tasks || [];
  const planning = s.status === "planning";
  // 拆解阶段先不展开队列：拆解完成后再一次性列出 1..N 个小任务
  const open = planning ? false : protoTaskActive(p) || !s.collapsed;
  const failed = s.status === "failed";
  const queuedTotal = tasks.filter((t) => t.status === "queued").length;
  let queuedNo = 0;
  const children = tasks
    .map((t, i) => {
      const running = t.status === "running";
      const queued = t.status === "queued";
      if (queued) queuedNo += 1;
      const blocks = (t.blocks || []).join(" · ");
      return `<li class="pc-item pc-sub-item ${running ? "pc-item-running" : queued ? "pc-item-queued" : ""}">
        <span class="pc-idx">${String(i + 1).padStart(2, "0")}</span>
        <div class="pc-main">
          <div class="pc-text">${esc(t.title)}</div>
          ${blocks ? `<div class="pc-src" title="${esc(blocks)}">${esc(blocks)}</div>` : ""}
          <div class="pc-foot">
            ${clueStatusBadge(t.status, queuedNo, queuedTotal)}
            ${t.status === "failed" ? `<button class="pc-retry" type="button" data-skel-retry="1">${icon("refresh-cw", 11)} 重试</button>` : ""}
          </div>
        </div>
      </li>`;
    })
    .join("");
  const summary =
    planning
      ? "正在拆解页面与区块…"
      : s.status === "done"
      ? `1 父线索 · ${tasks.length} 子线索已完成`
      : failed
      ? "失败页可重试"
      : s.status === "archived"
      ? `1 父线索 · ${tasks.length} 子线索（历史记录，生成状态未保存）`
      : tasks.length
      ? `1 父线索 · ${tasks.length} 子线索`
      : "";
  return `
  <div class="pc-group pc-skel-group">
    <div class="pc-group-head pc-group-toggle" data-skel-toggle="1" role="button"
      title="${open ? "收起首版骨架小任务" : "展开首版骨架小任务"}">
      <span class="pc-folder">${icon(open ? "chevron-down" : "chevron-right", 12)}</span>
      <span class="pc-group-name">首版骨架</span>
      <span class="pc-count">${tasks.length}</span>
    </div>
    <ul class="pc-list">
      <li class="pc-item ${protoTaskActive(p) ? "pc-item-running" : ""}">
        <span class="pc-idx">${protoTaskActive(p) ? '<span class="spinner pc-spin"></span>' : failed ? icon("circle-x", 13) : icon("circle-check", 13)}</span>
        <div class="pc-main">
          <div class="pc-text md">${renderClueMarkdown(s.brief || "按一句话生成首版原型")}</div>
          <div class="pc-foot">
            ${skeletonTaskBadge(s.status)}
            ${summary ? `<span class="pc-src">${esc(summary)}</span>` : ""}
            ${failed ? `<button class="pc-retry" type="button" data-skel-retry="1">${icon("refresh-cw", 11)} 重试</button>` : ""}
            ${protoTaskActive(p) ? "" : `<button class="pc-skel-toggle" type="button" data-skel-toggle="1">${open ? "收起小任务" : "展开小任务"}</button>`}
          </div>
        </div>
      </li>
      ${open ? children : ""}
    </ul>
  </div>`;
}

/** 左侧线索目录：按页面分组，像文件树一样列出；文本按 Markdown 渲染并高亮关键约束。
 *  首版骨架的大/小任务排在最上面；正在跑的修改带实现中 / 队列中状态。 */
function protoCluesHtml(p) {
  const queue = p.editQueue || [];
  // 首版骨架任务已经接管大任务 + 每页小任务，归档的原始描述/页面规划不再重复显示
  const ownedByTask = (c) =>
    !!p.skeletonTask &&
    (c.source === "新建项目时的原型骨架描述" || c.source === "新建项目时的页面规划");
  const clues = (p.clues || []).filter((c) => !ownedByTask(c));
  const taskHtml = skeletonTaskHtml(p);
  if (!clues.length && !queue.length && !taskHtml) {
    return `<div class="pc-empty">还没有线索。每次让 Claude 修改原型后，这里会自动列出从你的要求里提炼出的关键点，供后续修改延续。</div>`;
  }

  // 修改队列：实现中的排最前，其次排队，已完成沉底；多条排队时带「队列中 1/2/3」
  const queueRank = (e) => (e.status === "running" ? 0 : e.status === "queued" ? 1 : 2);
  const queueView = [...queue].sort((a, b) => queueRank(a) - queueRank(b) || a.createdAt - b.createdAt);
  const queuedTotal = queueView.filter((e) => e.status === "queued").length;
  const queueHtml = queue.length
    ? (() => {
        let queuedNo = 0;
        return `
        <details class="pc-group pc-queue-group" open>
          <summary class="pc-group-head">
            <span class="pc-folder">${icon("chevron-down", 12)}</span>
            <span class="pc-group-name">本次修改</span>
            <span class="pc-count">${queue.length}</span>
          </summary>
          <ul class="pc-list">
            ${queueView
              .map((e) => {
                const running = e.status === "running";
                const queued = e.status === "queued";
                if (queued) queuedNo += 1;
                const steps = (e.steps || []).filter(Boolean);
                const hasChildren = steps.length > 0;
                const summary = hasChildren
                  ? `1 父线索 · ${steps.length} 子线索`
                  : running
                  ? "Claude 正在分析需求…"
                  : "";
                const parent = `<li class="pc-item ${running ? "pc-item-running" : queued ? "pc-item-queued" : "pc-item-done"}">
                  <span class="pc-idx">${running ? '<span class="spinner pc-spin"></span>' : queued ? icon("clock", 13) : icon("circle-check", 13)}</span>
                  <div class="pc-main">
                    <div class="pc-text md">${renderClueMarkdown(e.text)}</div>
                    <div class="pc-foot">
                      ${clueStatusBadge(e.status, queuedNo, queuedTotal)}
                      ${summary ? `<span class="pc-src">${esc(summary)}</span>` : ""}
                    </div>
                  </div>
                </li>`;
                if (!hasChildren) return parent;
                // 子线索来自 Claude 对需求的先行分析（<<<TASKS>>>），不是按句子硬拆
                const childStatus = e.status === "done" ? "done" : "waiting";
                const children = steps
                  .map(
                    (s, i) => `<li class="pc-item pc-sub-item ${childStatus === "done" ? "pc-item-done" : ""}">
                      <span class="pc-idx">${String(i + 1).padStart(2, "0")}</span>
                      <div class="pc-main">
                        <div class="pc-text">${esc(s)}</div>
                        <div class="pc-foot">${clueStatusBadge(childStatus)}</div>
                      </div>
                    </li>`
                  )
                  .join("");
                return parent + children;
              })
              .join("")}
          </ul>
        </details>`;
      })()
    : "";

  const groups = new Map();
  // 线索倒序排列：最新归档的排在最上面（同页内也是新的在前），
  // 页分组顺序也跟着最新线索走
  [...clues].reverse().forEach((c, i) => {
    const page = (c.page || "").trim() || "全局";
    if (!groups.has(page)) groups.set(page, []);
    groups.get(page).push({ c, i });
  });
  const doneHtml = [...groups]
    .map(
      ([page, items]) => `
      <details class="pc-group" open>
        <summary class="pc-group-head">
          <span class="pc-folder">${icon("chevron-down", 12)}</span>
          <span class="pc-group-name">${esc(page)}</span>
          <span class="pc-count">${items.length}</span>
        </summary>
        <ul class="pc-list">
          ${items
            .map(
              ({ c, i }) => `<li class="pc-item">
                <span class="pc-idx">${String(i + 1).padStart(2, "0")}</span>
                <div class="pc-main">
                  <div class="pc-text md">${renderClueMarkdown(c.text)}</div>
                  <div class="pc-foot">
                    ${clueStatusBadge(c.status || "done")}
                    ${c.source ? `<span class="pc-src" title="${esc(c.source)}">${icon("corner-down-left", 11)} ${esc(c.source)}</span>` : ""}
                  </div>
                </div>
              </li>`
            )
            .join("")}
        </ul>
      </details>`
    )
    .join("");
  return `<div class="pc-tree">${taskHtml}${queueHtml}${doneHtml}</div>`;
}

/** 只重绘左侧线索目录，不打断输入框和预览 iframe。 */
function updateProtoCluesDom(p = P) {
  if (p !== P || S.tab !== "proto") return;
  const box = document.getElementById("protoClues");
  if (box) box.innerHTML = protoCluesHtml(p);
  // 只改顶部的总数与收起后的竖排计数，不要碰各分组自己的 pc-count
  document
    .querySelectorAll("#protoSidebar .ps-head .pc-count, #protoCluesRail .pc-count")
    .forEach((el) => { el.textContent = String(protoClueCount(p)); });
}

/**
 * 原型预览页里的过程浮窗：浮在预览框左侧空白处，不占布局高度、不压缩 iframe。
 * 分析文案与代码区沿用的 .pi-progress 样式在这里复用，只是位置和宽度不同。
 */
function protoOverlayProgressHtml(title) {
  const collapsed = !!P.overlayCollapsed;
  return `<div class="proto-progress-overlay ${collapsed ? "is-collapsed" : ""}" id="protoProgressOverlay">
    <button class="ppo-toggle" id="protoOverlayToggle" type="button" data-proto-fold="1"
      title="${collapsed ? "展开思考过程" : "收起思考过程（往左）"}">${collapsed ? "›" : "‹"}</button>
    <div class="ppo-rail" data-proto-fold="1" title="展开思考过程">
      <span class="spinner pc-spin"></span><span class="ppo-rail-text">思考过程</span>
    </div>
    <div class="ppo-body">${protoProgressHtml(title)}</div>
  </div>`;
}

/** 给代码做极简语法高亮（转义 + 关键字/字符串/注释/标签着色）。
 *  用占位符先把字符串与注释保护起来，避免后面的关键字/标签正则命中 span 属性造成嵌套错乱。 */
function highlightCode(code, lang = "") {
  const escHtml = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  let s = escHtml(String(code ?? ""));
  if (!s) return "";
  const id = String(lang || "").toLowerCase();
  const hashComment = /^(py|python|sh|bash|zsh|shell|yaml|yml|toml|rb|ruby|dockerfile|makefile|conf|ini|env)$/.test(id);
  const htmlLike = /^(html|htm|vue|svelte|xml|svg)$/.test(id);
  const cssLang = /^(css|scss|less|sass)$/.test(id);
  const jsComments = !hashComment && !cssLang && !/^(html|htm|xml|svg|md|markdown|json)$/.test(id);
  const STASH = "\u0000";
  const store = [];
  const stash = (html) => {
    store.push(html);
    return `${STASH}x${store.length - 1}${STASH}`;
  };
  // 1. HTML 注释（&lt;!-- ... --&gt;）
  if (htmlLike) {
    s = s.replace(/(&lt;!--[\s\S]*?--&gt;)/g, (m) => stash(`<span class="tok-com">${m}</span>`));
  }
  // 2. 字符串与注释一次扫描：谁先出现谁优先，避免字符串里的 http:// 被误判成行注释
  const strSrc = '"(?:[^"\\\\]|\\\\.){0,2000}"|\'(?:[^\'\\\\]|\\\\.){0,2000}\'|`(?:[^`\\\\]|\\\\.){0,2000}`';
  let combined;
  if (hashComment) combined = new RegExp(`#[^\\n]*|${strSrc}`, "g");
  else if (cssLang) combined = new RegExp(`/\\*[\\s\\S]*?\\*/|${strSrc}`, "g");
  else if (jsComments) combined = new RegExp(`//[^\\n]*|/\\*[\\s\\S]*?\\*/|${strSrc}`, "g");
  else combined = new RegExp(strSrc, "g");
  s = s.replace(combined, (m) => {
    const isComment =
      (hashComment && m.startsWith("#")) ||
      (cssLang && m.startsWith("/*")) ||
      (jsComments && (m.startsWith("//") || m.startsWith("/*")));
    return stash(`<span class="${isComment ? "tok-com" : "tok-str"}">${m}</span>`);
  });
  // 3. HTML / JSX 标签整段保护，避免关键字/数字正则命中标签内部属性
  s = s.replace(/&lt;\/?[a-zA-Z](?:(?!&gt;)[\s\S])*?&gt;/g, (m) => stash(`<span class="tok-tag">${m}</span>`));
  // 4. 关键字 / 字面量
  const kw = /\b(const|let|var|function|return|if|else|elif|for|while|do|switch|case|break|continue|class|new|this|super|import|export|from|as|default|async|await|try|catch|finally|throw|typeof|instanceof|in|of|void|delete|yield|def|lambda|pass|with|struct|enum|impl|trait|pub|fn|mut|match|use|mod|crate|self|where|unsafe|loop|package|interface|type|extends|implements|public|private|protected|static|final|abstract|synchronized|volatile|transient|native|func|go|defer|chan|select|map|range|true|false|null|undefined|nil|None|True|False|template|script|style)\b/g;
  s = s.replace(kw, '<span class="tok-kw">$1</span>');
  // 5. 数字（十六进制 / 小数 / 整数）
  s = s.replace(/\b(0x[0-9a-fA-F]+|\d+(?:\.\d+)?)\b/g, '<span class="tok-num">$1</span>');
  // 6. 还原被保护内容（字符串/注释/标签）；标签里可能嵌着字符串占位符，循环到干净为止
  const placeholder = new RegExp(`${STASH}x(\\d+)${STASH}`, "g");
  for (let k = 0; k < 12 && s.includes(STASH); k++) {
    s = s.replace(placeholder, (_, i) => store[Number(i)]);
  }
  return s;
}

/** 思考文本可能几万字。浮窗只展示末尾一段：既够看「现在在想什么」，
 *  又不会让每次 DOM 更新都去重排整段文本（WebKit 里会拖垮整个窗口）。 */
const THINK_RENDER_LIMIT = 20000;
function thinkingToRender(text) {
  const t = String(text || "");
  if (t.length <= THINK_RENDER_LIMIT) return t;
  const hidden = t.length - THINK_RENDER_LIMIT;
  return `…（前 ${hidden} 字已折叠）\n${t.slice(-THINK_RENDER_LIMIT)}`;
}

function protoProgressHtml(title = "Claude 正在解析原型…") {
  const open = P.collapsed ? "" : "open";
  return `
    <div class="pi-progress">
      <div class="pip-head"><span class="spinner"></span> ${esc(title)}<button class="btn-sm pip-stop" type="button" data-stop-task="prototype">${icon("square", 11)} 停止</button></div>
      <details class="think-block" id="protoThink" ${open}>
        <summary>思考过程 <span class="think-caret">${icon("chevron-down", 13)}</span></summary>
        <div class="think-body" id="protoProgThink">${esc(thinkingToRender(P.thinking) || "（暂无思考内容）")}</div>
      </details>
      <div class="pip-tools" id="protoProgTools">${(P.tools || []).map((t) => `<span class="pip-tool">${icon("wrench", 12)} ${esc(toolLabel(t))}</span>`).join("")}</div>
      <div class="pip-text" id="protoProgText">${esc(P.progress || "")}</div>
      <div class="pip-notices" id="protoProgNotices">${(P.notices || []).map((n) => `<div>ℹ️ ${esc(n)}</div>`).join("")}</div>
    </div>`;
}

/** 原型/创建/修改共用的流式进度 channel。tool 事件带 name+input。 */
function protoProgressChannel(p, path, onProgress) {
  const channel = new Channel();
  channel.onmessage = (e) => {
    if (e.type === "text") {
      p.progress += String(e.text || "");
    } else if (e.type === "thinking") {
      const t = String(e.text || "");
      if (p.thinking && !p.thinking.endsWith("\n") && t && !t.startsWith("\n")) p.thinking += "\n\n";
      p.thinking += t;
    } else if (e.type === "tool") {
      const name = String(e.name || "tool");
      p.tools.push({ name, input: e.input || "" });
      // 写文件 / 执行命令时一边生成一边刷新预览：不用等整页任务结束，也不用切 tab
      if (/^(Write|Edit|MultiEdit|NotebookEdit|Bash)$/i.test(name)) {
        scheduleProtoPreviewRefresh(p, path);
      }
    } else if (e.type === "notice") {
      p.notices.push(String(e.message || ""));
    } else if (e.type === "error") {
      p.notices.push(`⚠️ ${e.message || ""}`);
    } else if (e.type === "result") {
      if (!p.progress && e.text) p.progress = String(e.text);
    }
    if (onProgress) onProgress();
    scheduleProtoProgressUpdate(p);
  };
  return channel;
}

/** 生成 / 修改过程中边写边预览：写文件事件后最多每 1.5s 读一次原型并刷进 iframe。
 *  之前只在整页任务结束时刷新，Claude 写文件后还要等很久（甚至要切 tab）才看得到。 */
const protoPreviewRefreshTimers = new WeakMap();
function scheduleProtoPreviewRefresh(p, path) {
  if (protoPreviewRefreshTimers.has(p)) return;
  protoPreviewRefreshTimers.set(
    p,
    setTimeout(() => {
      protoPreviewRefreshTimers.delete(p);
      void refreshProtoFrame(path);
    }, 1500)
  );
}

/** 读取当前原型 HTML 并刷进预览 iframe；不在原型页时静默跳过。 */
async function refreshProtoFrame(path) {
  if (S.active?.path !== path || S.tab !== "proto") return;
  try {
    const html = await invoke("read_prototype_html", { project: path });
    if (S.active?.path !== path || S.tab !== "proto") return;
    const frame = document.getElementById("protoFrame");
    const p = protoState(path);
    if (frame) setProtoFrameHtml(frame, injectStageEnhancements(html, { proto: true, page: p.activePage }));
    const time = document.querySelector(".pb-time");
    const st = p.state;
    if (time) time.textContent = st?.updatedAt || "";
  } catch {
    /* 生成过程中文件可能还没落盘 / 正被写入，下一次事件再试 */
  }
}

/** 过程浮窗重绘节流：流事件再密，也最多每 80ms 重排一次。
 *  updateProtoProgress 为了贴底会读 scrollHeight，浏览器会因此同步做整页 layout；
 *  长思考时一次 layout 就不便宜，逐事件做会把 WebView 主线程打满、窗口卡死。 */
const protoProgressTimers = new WeakMap();
function scheduleProtoProgressUpdate(p) {
  if (p !== P || S.tab !== "proto") return;
  if (protoProgressTimers.has(p)) return;
  protoProgressTimers.set(
    p,
    setTimeout(() => {
      protoProgressTimers.delete(p);
      updateProtoProgress(p);
    }, 80)
  );
}

function updateProtoProgress(p = P) {
  // 只刷新当前正在展示的项目，切到别的项目后不覆盖别处 DOM
  if (p !== P || S.tab !== "proto") return;
  const think = document.getElementById("protoProgThink");
  if (think) think.textContent = thinkingToRender(p.thinking) || "（暂无思考内容）";
  const txt = document.getElementById("protoProgText");
  if (txt) txt.textContent = p.progress || "";
  const tools = document.getElementById("protoProgTools");
  if (tools) tools.innerHTML = (p.tools || []).map((t) => `<span class="pip-tool">${icon("wrench", 12)} ${esc(toolLabel(t))}</span>`).join("");
  const nt = document.getElementById("protoProgNotices");
  if (nt) nt.innerHTML = (p.notices || []).map((n) => `<div>ℹ️ ${esc(n)}</div>`).join("");
  // 像对话一样，新内容来了始终显示最下面
  stickProgressToBottom(document.getElementById("protoProgressOverlay"));
}

async function doImportPrototype(container) {
  // 捕获发起时的项目与状态对象：切换项目不影响这里，结果一定写回原项目
  const path = S.active.path;
  const projectLabel = projectName(path);
  const p = P;
  const src = p.source === "file" ? p.filePath : (p.url || "").trim();
  if (!src) {
    toast(p.source === "file" ? (p.pickType === "dir" ? "请先选择原型文件夹" : "请先选择原型文件") : "请输入原型地址", "error");
    return;
  }
  const source = p.source === "file"
    ? { kind: p.pickType === "dir" ? "dir" : "file", path: src }
    : { kind: "url", url: src };
  p.importing = true;
  p.progress = "";
  p.thinking = "";
  p.tools = [];
  p.notices = [];
  p.collapsed = false;
  if (p === P) renderProtoImport(container);
  syncTabBusy();

  const channel = protoProgressChannel(p, path);

  try {
    const st = await invoke("import_prototype", {
      project: path,
      source,
      channel,
    });
    p.state = st;
    p.importing = false;
    p.view = "preview";
    resetProtoImport(p);
    syncTabBusy();
    // 耗时是后端刚写进 meta 的，这里重读一次左侧列表才有「原型 38 秒」
    await refreshProjects();
    const took = fmtDuration(st.durationMs);
    // 只有用户仍停留在发起项目且仍在原型页时才重渲染；否则状态已存好，切回来自然可见
    if (S.active?.path === path && S.tab === "proto") {
      renderProto(container);
      toast(`原型已解析完成${took ? `（用时 ${took}）` : ""}，可直接预览`, "success");
    } else {
      toast(`${projectLabel}：原型解析已完成${took ? `（用时 ${took}）` : ""}，切回原型页可预览`, "success");
    }
    notifyDone(
      "原型解析完成",
      `${projectLabel}${took ? ` · 用时 ${took}` : ""}${st.pageCount ? ` · ${st.pageCount} 页` : ""}，可以预览了`
    );
  } catch (e) {
    p.importing = false;
    updateProtoProgress(p);
    syncTabBusy();
    toast(`${projectLabel} 原型解析失败: ${e}`, "error");
    notifyDone("原型解析失败", `${projectLabel}：${String(e).split("\n")[0]}`);
  }
}

/**
 * 给原型 iframe 填 HTML。
 *
 * 不能用 srcdoc：原型里常有 `if (!location.hash) location.replace('#/home')`，
 * 在 srcdoc 文档里 replace 会把文档导航成 about:blank，预览直接变白。
 * data: URL 会保留文档本身，hash 路由仍能正常工作；sandbox 照旧不加 allow-same-origin。
 */
function setProtoFrameHtml(frame, html) {
  frame.removeAttribute("srcdoc");
  frame.src = "data:text/html;charset=utf-8," + encodeURIComponent(html);
  const activePath = S.active?.path;
  if (activePath) scheduleProtoTagResolve(activePath, 700);
}

/** 给原型 iframe 内的注入脚本发切页指令（切到正在生成的页面 / 保留当前页）。 */
function sendProtoGoto(page) {
  const name = normalizeProtoPageName(page);
  const frame = document.getElementById("protoFrame");
  if (!name || !frame?.contentWindow) return;
  try {
    frame.contentWindow.postMessage({ type: "forge-proto-goto", page: name }, "*");
  } catch (e) {
    /* iframe 还没加载好时忽略，后续注入脚本会按 INITIAL_PAGE 切页 */
  }
}

function sendProtoHighlight(hit) {
  const frame = document.getElementById("protoFrame");
  if (!frame?.contentWindow) return;
  try {
    frame.contentWindow.postMessage({ type: "forge-proto-highlight", hit: hit || null }, "*");
  } catch (e) {}
}

let protoHitSeq = 0;
const protoHitPending = new Map();

/** 向 iframe 内脚本询问坐标最近的元素并高亮；超时返回 null，不阻塞拖拽。 */
function requestProtoHit(x, y, timeoutMs = 180) {
  return new Promise((resolve) => {
    const frame = document.getElementById("protoFrame");
    if (!frame?.contentWindow) {
      resolve(null);
      return;
    }
    const id = ++protoHitSeq;
    const timer = setTimeout(() => {
      protoHitPending.delete(id);
      resolve(null);
    }, timeoutMs);
    protoHitPending.set(id, (hit) => {
      clearTimeout(timer);
      resolve(hit || null);
    });
    try {
      frame.contentWindow.postMessage(
        { type: "forge-proto-hittest", id, x: clampNum(Number(x) || 0, 0, 1), y: clampNum(Number(y) || 0, 0, 1) },
        "*"
      );
    } catch (e) {
      clearTimeout(timer);
      protoHitPending.delete(id);
      resolve(null);
    }
  });
}

let protoTagResolveSeq = 0;
const protoTagResolvePending = new Map();

/** 请 iframe 里的脚本按选择器 / 文案，模拟用户点选把标签绑定到具体元素；返回 null 表示 iframe 未就绪。 */
function requestProtoResolveTags(items, timeoutMs = 1200) {
  return new Promise((resolve) => {
    const frame = document.getElementById("protoFrame");
    if (!frame?.contentWindow || !items?.length) {
      resolve({});
      return;
    }
    const id = ++protoTagResolveSeq;
    const timer = setTimeout(() => {
      protoTagResolvePending.delete(id);
      resolve(null);
    }, timeoutMs);
    protoTagResolvePending.set(id, (hits) => {
      clearTimeout(timer);
      resolve(hits || {});
    });
    try {
      frame.contentWindow.postMessage({ type: "forge-proto-resolve-tags", id, items }, "*");
    } catch (e) {
      clearTimeout(timer);
      protoTagResolvePending.delete(id);
      resolve(null);
    }
  });
}

function protoHitPos(hit, fallback) {
  if (!hit) return fallback;
  return {
    x: clampNum(Number(hit.x) || 0, 0, 1),
    y: clampNum(Number(hit.y) || 0.035, 0, 1),
  };
}

function protoHitAnchor(hit) {
  return {
    anchorSelector: String(hit?.selector || "").trim().slice(0, 400),
    anchorLabel: String(hit?.label || "").trim().slice(0, 120),
  };
}

function applyProtoHitToTag(tag, hit) {
  if (!tag || !hit) return false;
  tag.x = clampNum(Number(hit.x) || 0, 0, 1);
  tag.y = clampNum(Number(hit.y) || 0.035, 0, 1);
  Object.assign(tag, protoHitAnchor(hit));
  return true;
}

let protoPickingPath = "";
function setProtoPickMode(path, on) {
  protoPickingPath = on ? path : "";
  const frame = document.getElementById("protoFrame");
  try {
    frame?.contentWindow?.postMessage({ type: "forge-proto-pick", on: !!on }, "*");
  } catch (e) {}
  const btn = document.getElementById("protoAddTag");
  if (btn) {
    btn.classList.toggle("is-picking", !!on);
    btn.title = on
      ? "正在点选元素：在预览里点击要绑定标签的元素（Esc 取消）"
      : "在预览里点选元素添加标签（也可直接在元素上右键）";
  }
}

function renderProtoPreview(container) {
  container = ensureViewContainer(container);
  if (protoPickingPath) setProtoPickMode(protoPickingPath, false);
  const st = P.state || {};
  const done = !!st.replicaAt;
  const versionOpts = (P.versions || [])
    .map((v) => {
      const when = (v.createdAt || "").slice(5, 16); // 12-10 18:30
      return `<option value="${esc(v.id)}" ${P.viewVersion === v.id ? "selected" : ""}>${esc(when)} · ${esc(v.label)}</option>`;
    })
    .join("");
  container.innerHTML = `
    <div class="proto-view">
      <div class="proto-bar">
        <div class="pb-info">
          <span class="pb-badge">已导入原型</span>
          ${protoTaskActive(P) ? `<span class="pb-badge running" title="Claude 正在按页面逐项生成首版骨架，完成一项会立即刷新预览"><span class="spinner pc-spin"></span>首版骨架生成中</span>` : ""}
          <span class="pb-src" title="${esc(st.sourceLabel || "")}">${esc(st.sourceLabel || "原型预览")}</span>
          <span class="pb-time">${esc(st.updatedAt || "")}</span>
          ${done ? `<span class="pb-badge done" title="${esc(st.replicaAt)}">已按 UI 规范生成代码</span>` : ""}
        </div>
        <div class="pb-actions">
          ${versionOpts ? `<select class="pb-version" id="protoVersion" title="查看原型历史版本">
            <option value="">当前版本</option>${versionOpts}
          </select>` : ""}
          <button class="btn-sm" id="protoRestore" title="把当前原型恢复成选中的历史版本" ${P.viewVersion ? "" : "hidden"}>恢复此版本</button>
          <button class="btn-sm" id="protoReupload">重新上传原型</button>
          <button class="btn-sm" id="protoToUi" title="把原型按页整理成 UI 设计页，之后可逐页复刻/修改">${icon("layout-template", 14)} 生成 UI 设计页</button>
          <button class="btn-sm btn-replicate" id="protoReplicate" title="按项目 UI 规范把原型落成源码，不照搬原型视觉">${icon("zap", 14)} 按 UI 规范生成代码</button>
          <button class="btn-sm" id="protoOpen">${icon("globe", 14)} 浏览器打开</button>
          <button class="btn-sm proto-add-tag" id="protoAddNote" title="在预览区添加说明（补充需求，便于后端理解功能）">${icon("message-square", 14)} 添加说明</button>
          <button class="btn-sm proto-add-tag" id="protoAddTag" title="在预览里点选元素添加标签（也可直接在元素上右键）">${icon("tag", 14)} 添加标签</button>
          <button class="btn-sm" id="protoAuditBtn" title="本地审查当前页面：对比度 / ARIA / 横向溢出 / 点击区 / 固定宽度">${icon("scan-line", 14)} UI 审查</button>
          <button class="btn-sm" id="protoDesignCheckBtn" title="按设计规范预设检查字号层级 / 间距刻度 / 颜色 / 动效">${icon("ruler", 14)} 设计检查</button>
          <button class="btn-sm btn-review" id="protoReviewBtn" title="本地验收审查：分项评分 / 反模板化 / 逐条定位 / 回灌修复">${icon("clipboard-check", 14)} 验收审查</button>
        </div>
      </div>
      <div class="proto-stage">
        <aside class="proto-sidebar ${P.cluesOpen === false ? "is-collapsed" : ""}" id="protoSidebar">
          <div class="ps-head">
            <span class="ps-title">原型线索</span>
            <span class="pc-count">${protoClueCount(P)}</span>
            <button class="ps-toggle" id="protoCluesToggle" type="button"
              title="${P.cluesOpen === false ? "展开线索目录" : "收起线索目录（往左）"}">${P.cluesOpen === false ? icon("chevron-right", 15) : icon("chevron-left", 15)}</button>
          </div>
          <div class="ps-body" id="protoClues">${protoCluesHtml(P)}</div>
          <div class="ps-rail" id="protoCluesRail" title="展开线索目录">
            <span class="ps-rail-text">原型线索</span>
            <span class="pc-count">${protoClueCount(P)}</span>
          </div>
        </aside>
        <div class="proto-canvas">
          <iframe id="protoFrame" class="proto-frame" title="原型预览"
            sandbox="allow-scripts allow-forms allow-popups allow-modals"></iframe>
          <div class="proto-tags-layer" id="protoTagsLayer"></div>
          <div class="ui-audit-host" id="protoAuditHost"></div>
          <div class="design-check-host" id="protoDesignCheckHost"></div>
          ${P.editing ? protoOverlayProgressHtml("Claude 正在修改原型…") : protoTaskActive(P) ? protoOverlayProgressHtml("Claude 正在生成首版骨架…") : ""}
        </div>
      </div>
      <div class="proto-edit-bar">
        <div class="peb-preset-row">
          <span class="peb-preset-label">${icon("palette", 13)} 设计规范预设</span>
          <select id="protoPresetSel" data-preset-select>${presetOptionsHtml(P.presetId)}</select>
          <button class="btn-sm" id="protoPresetNew" type="button">＋ 自定义预设</button>
          <span class="peb-preset-hint">自动拼入 Claude 修改提示词，减少临时手写样式规范</span>
        </div>
        <div class="peb-hint">${icon("message-square", 14)} 让 Claude 修改原型 · 仅可改 prototype 目录，不动项目源码 · 可直接粘贴截图 · Claude 会先分析需求再拆成子线索</div>
        <div class="paste-strip" id="protoPasteStrip" hidden></div>
        <div class="peb-row">
          <textarea class="peb-input" id="protoEditInput" rows="3" placeholder="例如：把首页的卡片改成三列，主色调换成橙色，加一个搜索框…（可直接粘贴截图；修改进行中时提交会加入队列）">${esc(P.editText || "")}</textarea>
          <button class="btn btn-primary btn-sm" id="protoEditDo" ${protoTaskActive(P) ? "disabled" : ""}>
            ${protoTaskActive(P) ? "首版骨架生成中…" : P.editing ? "＋ 加入队列" : "修改原型"}
          </button>
        </div>
      </div>
    </div>`;

  document.getElementById("protoReupload").onclick = () => {
    resetProtoImport(P);
    P.view = "import";
    renderProto(container);
  };
  document.getElementById("protoReplicate").onclick = () => {
    P.view = "replicate";
    doProtoReplicate(container);
  };
  document.getElementById("protoToUi").onclick = () => {
    const path = S.active.path;
    switchTab("ui");
    setTimeout(() => {
      if (S.active?.path === path && S.tab === "ui") {
        doPrototypeToUI(document.getElementById("viewContainer"));
      }
    }, 80);
  };
  document.getElementById("protoOpen").onclick = () => {
    if (P.viewVersion) {
      toast("正在看历史版本；先点「恢复此版本」再在浏览器打开", "error");
      return;
    }
    invoke("open_path", { path: `${S.active.path}/prototype/index.html` }).catch((e) => toast(String(e), "error"));
  };
  document.getElementById("protoAuditBtn")?.addEventListener("click", () => {
    const path = S.active?.path;
    if (!path) return;
    toggleUiAudit(path, "protoFrame", "proto", P.activePage || "原型");
  });
  document.getElementById("protoDesignCheckBtn")?.addEventListener("click", async () => {
    const path = S.active?.path;
    if (!path) return;
    try {
      const html = P.viewVersion
        ? await invoke("read_prototype_version", { project: path, id: P.viewVersion })
        : await invoke("read_prototype_html", { project: path });
      await runProtoDesignCheck(path, html);
    } catch (e) {
      toast(`设计检查失败：${e}`, "error");
    }
  });
  document.getElementById("protoReviewBtn")?.addEventListener("click", () => {
    const path = S.active?.path;
    if (path) void openDesignReview(path, "proto", P.presetId || defaultDesignPresetId());
  });
  const protoPresetSel = document.getElementById("protoPresetSel");
  if (protoPresetSel) {
    protoPresetSel.onchange = () => {
      P.presetId = protoPresetSel.value;
      setDesignPresetId(P.presetId);
      toast("已切换设计规范预设", "success");
    };
  }
  document.getElementById("protoPresetNew")?.addEventListener("click", () => {
    openCustomPresetModal((id) => {
      P.presetId = id;
      setDesignPresetId(id);
      if (S.active?.path === S.active?.path && S.tab === "proto") renderProtoPreview(container);
    });
  });
  void loadDesignPresets().then(() => {
    const sel = document.getElementById("protoPresetSel");
    if (sel && !sel.options.length) sel.innerHTML = presetOptionsHtml(P.presetId);
  });
  renderAuditPanel(S.active?.path);
  renderDesignCheckPanel(S.active?.path, "proto");

  const editInput = document.getElementById("protoEditInput");
  renderProtoPasteStrip();
  if (editInput) {
    // 和对话输入框同高：默认三行、随内容长到 240px
    const autoGrow = () => {
      editInput.style.height = "auto";
      editInput.style.height = Math.min(editInput.scrollHeight, 240) + "px";
    };
    autoGrow();
    editInput.oninput = () => {
      P.editText = editInput.value;
      autoGrow();
    };
    editInput.onkeydown = (ev) => {
      if (ev.key === "Enter" && !ev.shiftKey) {
        ev.preventDefault();
        doProtoEdit(container);
      }
    };
    // 粘贴截图：存到项目 .forge/paste/，提交时把路径交给 Claude Read（和对话 tab 一致）
    editInput.addEventListener("paste", async (e) => {
      const item = [...(e.clipboardData?.items || [])].find(
        (it) => it.kind === "file" && it.type.startsWith("image/")
      );
      if (!item) return;
      e.preventDefault();
      const file = item.getAsFile();
      const projectPath = S.active?.path;
      if (!file || !projectPath) return;
      try {
        const saved = await savePastedImageFile(file, projectPath);
        if (S.active?.path !== projectPath) return;
        const p = protoState(projectPath);
        p.pastedImages = p.pastedImages || [];
        p.pastedImages.push(saved);
        if (p === P && S.tab === "proto") renderProtoPasteStrip();
        toast("截图已附加，提交后会交给 Claude 查看", "success");
      } catch (err) {
        toast(`截图保存失败: ${err}`, "error");
      }
    });
  }
  document.getElementById("protoEditDo")?.addEventListener("click", () => doProtoEdit(container));
  const clueToggle = document.getElementById("protoCluesToggle");
  if (clueToggle) {
    const applyClueSide = () => {
      const collapsed = P.cluesOpen === false;
      document.getElementById("protoSidebar")?.classList.toggle("is-collapsed", collapsed);
      clueToggle.textContent = collapsed ? "›" : "‹";
      clueToggle.title = collapsed ? "展开线索目录" : "收起线索目录（往左）";
    };
    clueToggle.addEventListener("click", () => {
      P.cluesOpen = P.cluesOpen === false;
      applyClueSide();
    });
    // 收起成窄条后，点竖排标题也能展开
    document.getElementById("protoCluesRail")?.addEventListener("click", () => {
      if (P.cluesOpen === false) {
        P.cluesOpen = true;
        applyClueSide();
      }
    });
  }

  const path = S.active.path;

  const versionSel = document.getElementById("protoVersion");
  if (versionSel) {
    versionSel.onchange = async () => {
      const id = versionSel.value;
      P.viewVersion = id;
      renderProtoTags(P);
      const restoreBtn = document.getElementById("protoRestore");
      if (restoreBtn) restoreBtn.hidden = !id;
      try {
        const html = id
          ? await invoke("read_prototype_version", { project: path, id })
          : await invoke("read_prototype_html", { project: path });
        if (S.active?.path !== path || S.tab !== "proto") return;
        const frame = document.getElementById("protoFrame");
        if (frame) setProtoFrameHtml(frame, injectStageEnhancements(html, { proto: true, page: P.activePage }));
        if (id) toast("正在预览历史版本；确认后可点「恢复此版本」", "success");
      } catch (e) {
        toast(`切换版本失败: ${e}`, "error");
      }
    };
  }

  document.getElementById("protoRestore")?.addEventListener("click", async () => {
    const id = P.viewVersion;
    if (!id) return;
    const item = (P.versions || []).find((v) => v.id === id);
    const when = item ? `${item.createdAt}（${item.label}）` : "该";
    if (!confirm(`恢复到 ${when} 的版本？\n当前内容会先自动备份，之后仍可切回来。`)) return;
    try {
      const st = await invoke("restore_prototype_version", { project: path, id });
      P.state = st;
      P.viewVersion = "";
      P.versions = (await invoke("prototype_versions", { project: path })) || [];
      if (S.active?.path === path && S.tab === "proto") renderProtoPreview(container);
      toast("已恢复到该历史版本", "success");
    } catch (e) {
      toast(`恢复失败: ${e}`, "error");
    }
  });

  const load = P.viewVersion
    ? invoke("read_prototype_version", { project: path, id: P.viewVersion })
    : invoke("read_prototype_html", { project: path });
  load
    .then((html) => {
      if (S.active?.path !== path || S.tab !== "proto") return;
      const frame = document.getElementById("protoFrame");
      if (frame) setProtoFrameHtml(frame, injectStageEnhancements(html, { proto: true, page: P.activePage }));
      // 审查面板开着时刷新后自动重新扫描
      const as = auditState(path);
      if (as.open && as.scope === "proto") {
        setTimeout(() => {
          if (S.active?.path === path && S.tab === "proto" && auditState(path).open) {
            runUiAudit(path, "protoFrame", "proto", P.activePage || "原型");
          }
        }, 350);
      }
    })
    .catch((e) => toast(`加载预览失败: ${e}`, "error"));

  // 功能标签：加载由 renderProto 完成，这里只负责画出来 + 接交互
  renderProtoTags(P);
  bindProtoTagsLayer(path, P);
  bindProtoTagActions(container, path);
  ensureProtoTagContextListener();
}

// ---------- 原型标签 / 录入需求文本（等同项目需求，落盘 .forge/prototype/tags.json） ----------
// 两种形态共用 tags.json：
// - pin  「标签」：编号钉，悬浮显示描述，点击/右键菜单修改，拖动移动
// - note 「说明」：粉色虚线文本框（默认只读，右键菜单「修改」才变输入框）；新增时居中/点击处带蒙版输入，Enter 保存
// 两者本质一致，都是补充需求的表现形式

const PROTO_NOTE_PLACEHOLDER = "输入说明，例如：1、显示用户头像和昵称；2、点击可查看条形数据";

function protoTagKind(t) {
  return t && t.kind === "note" ? "note" : "pin";
}

function normalizeProtoPageName(name) {
  return String(name || "").trim();
}

/** 当前预览实际显示的页面（生成时也会切到正在生成的页），新标签 / 说明挂到这一页。 */
function protoFocusPage(p = P) {
  return normalizeProtoPageName(p?.activePage);
}

/** 标签 / 说明按所属页面归属：空 page 视为全局（兼容老数据）。 */
function protoTagMatchesPage(tag, page) {
  const want = normalizeProtoPageName(page);
  if (!want) return true;
  const own = normalizeProtoPageName(tag?.page);
  return !own || own === want;
}

function visibleProtoTags(p = P) {
  const page = normalizeProtoPageName(p?.activePage);
  return (p?.tags || []).filter((t) => protoTagMatchesPage(t, page));
}

async function reloadProtoTags(path, p) {
  if (p.tagsLoadError) return;
  try {
    const tags = (await invoke("prototype_tags", { project: path })) || [];
    if (p.tagsLoadError) return;
    p.tags = tags;
    if (p === P && S.tab === "proto") renderProtoTags(p);
  } catch {
    /* 标签读取失败不打断预览 / 生成 */
  }
}

function clampNum(v, min, max) {
  return Math.min(max, Math.max(min, v));
}

function protoTagId() {
  return `tag-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

/** 保存标签：先记录回滚快照，后端失败时还原内存态，绝不静默丢失。 */
async function saveProtoTags(path, p, next, prevSnapshot) {
  if (p.tagsLoadError) {
    toast(`标签文件读取失败，为防覆盖暂不能保存：${p.tagsLoadError}`, "error");
    return false;
  }
  const prev = prevSnapshot ? prevSnapshot.slice() : (p.tags || []).slice();
  try {
    const saved = await invoke("prototype_tags_save", { project: path, tags: next });
    p.tags = saved || [];
    p.tagsLoadError = "";
    if (p === P && S.tab === "proto") renderProtoTags(p);
    return true;
  } catch (e) {
    p.tags = prev;
    if (p === P && S.tab === "proto") renderProtoTags(p);
    toast(`标签保存失败（已还原，内容未丢）: ${e}`, "error");
    return false;
  }
}

/** 把自动标签（以及历史遗留未绑定标签）逐个模拟用户点选，绑定到当前页的具体元素；
 *  找不到元素的标签钉自动降级为说明（不绑定元素就必须使用说明）。 */
async function resolveProtoTagsForPage(path, p, pageName = null) {
  if (S.active?.path !== path || S.tab !== "proto" || p.viewVersion) return 0;
  const page = normalizeProtoPageName(pageName == null ? p.activePage : pageName);
  const tags = (p.tags || []).slice();
  const need = tags.filter(
    (t) =>
      protoTagMatchesPage(t, page) &&
      protoTagKind(t) === "pin" &&
      (t.source === "auto" || !t.anchorSelector || !t.anchorLabel)
  );
  if (!need.length) return 0;
  const items = need.map((t) => ({
    id: t.id,
    selector: t.anchorSelector || "",
    label: t.anchorLabel || "",
    text: t.text || "",
  }));
  const hits = await requestProtoResolveTags(items);
  if (hits === null) return null; // iframe 未就绪：保持现状，稍后重试
  if (S.active?.path !== path || S.tab !== "proto" || p.viewVersion) return 0;
  const ids = new Set(need.map((t) => t.id));
  const current = (p.tags || []).slice();
  let bound = 0;
  let converted = 0;
  const next = current.map((t) => {
    if (!ids.has(t.id)) return t;
    const hit = hits[t.id];
    if (hit && hit.selector) {
      const x = clampNum(Number(hit.x) || 0, 0, 1);
      const y = clampNum(Number(hit.y) || 0.035, 0, 1);
      const selector = String(hit.selector || "").trim().slice(0, 400);
      const label = String(hit.label || "").trim().slice(0, 120);
      const same =
        protoTagKind(t) === "pin" &&
        Math.abs((Number(t.x) || 0) - x) < 0.001 &&
        Math.abs((Number(t.y) || 0) - y) < 0.001 &&
        (t.anchorSelector || "") === selector &&
        (t.anchorLabel || "") === label;
      if (same) return t;
      bound++;
      return { ...t, kind: "pin", x, y, anchorSelector: selector, anchorLabel: label };
    }
    if (protoTagKind(t) === "pin") {
      converted++;
      return { ...t, kind: "note", anchorSelector: "", anchorLabel: "" };
    }
    return t;
  });
  const changed = next.some((t, i) => t !== current[i]);
  if (!changed) return 0;
  const prev = current;
  p.tags = next;
  if (p === P && S.tab === "proto") renderProtoTags(p);
  const ok = await saveProtoTags(path, p, next, prev);
  if (ok && (bound || converted)) {
    const msg = converted
      ? `已自动绑定 ${bound} 条标签到界面元素，${converted} 条未匹配元素的转为说明`
      : `已自动绑定 ${bound} 条标签到界面元素`;
    toast(msg, "success");
  }
  return { bound, converted };
}

async function resolveProtoTagsNow(path, p, pageName = null) {
  for (let attempt = 0; attempt < 3; attempt++) {
    if (S.active?.path !== path || S.tab !== "proto" || p.viewVersion) return null;
    const res = await resolveProtoTagsForPage(path, p, pageName);
    if (res !== null) return res;
    await new Promise((r) => setTimeout(r, 450));
  }
  return null;
}

const protoTagResolveTimers = new Map();
function scheduleProtoTagResolve(path, delay = 650) {
  if (!path) return;
  const old = protoTagResolveTimers.get(path);
  if (old) clearTimeout(old);
  const timer = setTimeout(async () => {
    protoTagResolveTimers.delete(path);
    if (S.active?.path !== path || S.tab !== "proto") return;
    const p = protoState(path);
    if (p.importing || p.viewVersion) return;
    if (p.skeletonTask && p.skeletonTask.status === "running") return;
    await resolveProtoTagsNow(path, p);
  }, delay);
  protoTagResolveTimers.set(path, timer);
}

/** 编号钉点按钮新增时的默认落点：按当前页已有数量往下错开，避免叠在一起。 */
function defaultTagPos(p) {
  const n = visibleProtoTags(p).length;
  return { x: 0.5, y: 0.3 + (n % 6) * 0.07 };
}

function protoNoteDraftVisible(p, d) {
  if (!d) return false;
  return protoTagMatchesPage({ page: d.page }, p.activePage);
}

function protoTagsVisible(p) {
  return (
    !p.viewVersion &&
    (visibleProtoTags(p).length > 0 || (!!p.noteDraft && protoNoteDraftVisible(p, p.noteDraft)))
  );
}

function renderProtoTags(p = P) {
  const layer = document.getElementById("protoTagsLayer");
  if (!layer) return;
  if (!protoTagsVisible(p)) {
    layer.innerHTML = "";
    layer.hidden = true;
    return;
  }
  layer.hidden = false;
  let pinNo = 0;
  const parts = [];
  if (p.noteDraft && p.noteDraft.isNew && protoNoteDraftVisible(p, p.noteDraft)) {
    const d = p.noteDraft;
    parts.push(`<div class="proto-tag-mask" data-forge-mask="1"></div>`);
    parts.push(`<div class="proto-note is-editing is-new" data-draft="1" style="left:${(Number(d.x) * 100).toFixed(2)}%;top:${(Number(d.y) * 100).toFixed(2)}%">
      <textarea class="proto-note-input" placeholder="${esc(PROTO_NOTE_PLACEHOLDER)}">${esc(d.text || "")}</textarea>
      <div class="proto-note-hint">Enter 保存 · Shift+Enter 换行 · Esc 取消</div>
    </div>`);
  }
  const page = normalizeProtoPageName(p.activePage);
  const pageTip = page ? ` · 页面「${page}」` : "";
  const bindTip = t => (t.anchorLabel ? ` · 绑定「${t.anchorLabel}」` : "");
  for (const t of visibleProtoTags(p)) {
    const kind = protoTagKind(t);
    const auto = t.source === "auto";
    const srcAttr = auto ? ` data-source="auto"` : "";
    const autoClass = auto ? " is-auto" : "";
    const srcTip = auto ? "自动提炼 · " : "";
    const style = `left:${(Number(t.x) * 100).toFixed(2)}%;top:${(Number(t.y) * 100).toFixed(2)}%`;
    if (kind === "note") {
      const editing = p.noteDraft && !p.noteDraft.isNew && p.noteDraft.id === t.id;
      if (editing) {
        parts.push(`<div class="proto-note is-editing${autoClass}" data-id="${esc(t.id)}"${srcAttr} style="${style}">
          <textarea class="proto-note-input" placeholder="${esc(PROTO_NOTE_PLACEHOLDER)}">${esc(p.noteDraft.text || "")}</textarea>
          <div class="proto-note-hint">Enter 保存 · Shift+Enter 换行 · Esc 取消</div>
        </div>`);
      } else {
        parts.push(`<div class="proto-note${autoClass}" data-id="${esc(t.id)}"${srcAttr} style="${style}" title="${srcTip}${esc(pageTip)}${esc(bindTip(t))}右键可修改或删除，拖动可移动">${esc(t.text)}</div>`);
      }
    } else {
      pinNo += 1;
      parts.push(`<div class="proto-pin${autoClass}" data-id="${esc(t.id)}"${srcAttr} style="${style}" title="${srcTip}标签 ${pinNo}${esc(pageTip)}${esc(bindTip(t))}（点击查看 / 编辑，拖动可移动，右键可修改 / 删除）">
        <span class="proto-pin-dot">${pinNo}</span>
        <span class="proto-pin-tip">${esc(t.text)}</span>
      </div>`);
    }
  }
  layer.innerHTML = parts.join("");
  if (p.noteDraft && protoNoteDraftVisible(p, p.noteDraft)) bindProtoNoteEditor(p);
}

/** 所有正在编辑的需求文本 textarea 绑定：自动增高、Enter 保存、Esc 取消、失焦保存。 */
function bindProtoNoteEditor(p) {
  const layer = document.getElementById("protoTagsLayer");
  const ta = layer?.querySelector(".proto-note.is-editing .proto-note-input");
  const d = p.noteDraft;
  if (!ta || !d) return;
  const grow = () => {
    ta.style.height = "auto";
    ta.style.height = Math.min(ta.scrollHeight, 360) + "px";
  };
  grow();
  ta.focus();
  try { ta.setSelectionRange(ta.value.length, ta.value.length); } catch (e) {}
  requestAnimationFrame(() => {
    grow();
    if (document.activeElement !== ta && p.noteDraft === d) ta.focus();
  });
  ta.oninput = () => {
    d.text = ta.value;
    grow();
  };
  ta.onkeydown = (ev) => {
    if (ev.key === "Escape") {
      ev.preventDefault();
      ev.stopPropagation();
      cancelProtoNoteDraft(p);
      return;
    }
    if (ev.key === "Enter" && !ev.shiftKey && !ev.isComposing) {
      ev.preventDefault();
      ev.stopPropagation();
      commitProtoNoteDraft(d.path, p);
    }
  };
  ta.onblur = () => {
    if (p.noteDraft !== d) return;
    const text = String(ta.value || "").trim();
    if (!text) {
      // 空白输入：取消；编辑已有需求文本时保留原内容
      if (d.isNew) cancelProtoNoteDraft(p);
      else cancelProtoNoteDraft(p);
      return;
    }
    commitProtoNoteDraft(d.path, p);
  };
}

function cancelProtoNoteDraft(p) {
  if (!p.noteDraft) return;
  p.noteDraft = null;
  if (p === P && S.tab === "proto") renderProtoTags(p);
}

/** 新建并立刻进入带蒙版的居中 / 指定位置输入框。 */
function startNewProtoNote(path, p, pos) {
  if (p.viewVersion) {
    toast("正在看历史版本；切回当前版本再添加说明", "info");
    return;
  }
  closeProtoCtxMenu();
  const base = pos || { x: 0.5, y: 0.5 };
  p.noteDraft = {
    id: null,
    path,
    text: "",
    x: clampNum(Number(base.x) || 0, 0, 1),
    y: clampNum(Number(base.y) || 0, 0, 1),
    page: protoFocusPage(p),
    isNew: true,
  };
  if (p === P && S.tab === "proto") renderProtoTags(p);
}

/** 右键菜单点「修改」：就地变回输入框（无蒙版）。 */
function startEditProtoNote(path, p, tag) {
  if (p.viewVersion) return;
  closeProtoCtxMenu();
  p.noteDraft = {
    id: tag.id,
    path,
    text: tag.text || "",
    x: Number(tag.x) || 0.5,
    y: Number(tag.y) || 0.5,
    page: normalizeProtoPageName(tag.page),
    isNew: false,
  };
  if (p === P && S.tab === "proto") renderProtoTags(p);
}

/** Enter / 失焦保存需求文本：成功后立即变回只读文本框；失败恢复草稿，内容不丢。 */
async function commitProtoNoteDraft(path, p) {
  const d = p.noteDraft;
  if (!d || p.noteCommitting) return;
  const text = String(d.text || "").trim();
  if (!text) {
    toast("说明不能为空；按 Esc 取消", "error");
    const layer = document.getElementById("protoTagsLayer");
    layer?.querySelector(".proto-note.is-editing .proto-note-input")?.focus();
    return;
  }
  const prevTags = (p.tags || []).slice();
  p.noteCommitting = true;
  p.noteDraft = null;
  let next;
  if (d.isNew) {
    next = [
      ...prevTags,
      {
        id: protoTagId(),
        kind: "note",
        text,
        x: clampNum(d.x, 0, 1),
        y: clampNum(d.y, 0, 1),
        createdAt: "",
        page: normalizeProtoPageName(d.page || protoFocusPage(p)),
      },
    ];
  } else {
    next = prevTags.map((t) => (t.id === d.id ? { ...t, text } : t));
  }
  p.tags = next;
  if (p === P && S.tab === "proto") renderProtoTags(p);
  const ok = await saveProtoTags(path, p, next, prevTags);
  p.noteCommitting = false;
  if (!ok) {
    // 保存失败：恢复草稿，避免用户刚输入的内容丢失
    p.noteDraft = d;
    if (p === P && S.tab === "proto") renderProtoTags(p);
    return;
  }
  toast(d.isNew ? "已添加说明" : "说明已更新", "success");
}

/** 解绑保存的标签钉拖动 + 点击；需求文本只允许拖动（修改必须走右键菜单）。 */
function bindProtoTagsLayer(path, p) {
  const layer = document.getElementById("protoTagsLayer");
  if (!layer || layer.__tagBound) return;
  layer.__tagBound = true;
  let drag = null;
  layer.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    if (ev.target.closest(".proto-note.is-editing")) return;
    const pin = ev.target.closest(".proto-pin");
    const note = pin ? null : ev.target.closest(".proto-note");
    if (!pin && !note) return;
    const el = pin || note;
    const tag = (p.tags || []).find((t) => t.id === el.dataset.id);
    if (!tag) return;
    const frame = document.getElementById("protoFrame");
    const rect = (frame || layer).getBoundingClientRect();
    drag = {
      el, tag, rect,
      kind: pin ? "pin" : "note",
      moved: false,
      startX: ev.clientX,
      startY: ev.clientY,
      originX: Number(tag.x) || 0,
      originY: Number(tag.y) || 0,
      rawX: Number(tag.x) || 0,
      rawY: Number(tag.y) || 0,
      originAnchorSelector: tag.anchorSelector || "",
      originAnchorLabel: tag.anchorLabel || "",
      hit: null,
      hitTimer: null,
    };
    try { el.setPointerCapture(ev.pointerId); } catch (e) { /* 老内核没有就靠 move 目标兜底 */ }
    ev.preventDefault();
  });
  layer.addEventListener("pointermove", (ev) => {
    if (!drag) return;
    if (!drag.moved && Math.hypot(ev.clientX - drag.startX, ev.clientY - drag.startY) < 4) return;
    drag.moved = true;
    drag.el.classList.add("dragging");
    const rect = drag.rect;
    const dx = (ev.clientX - drag.startX) / rect.width;
    const dy = (ev.clientY - drag.startY) / rect.height;
    let x = drag.originX + dx;
    let y = drag.originY + dy;
    if (drag.kind === "note") {
      // 需求文本框以中心定位：夹住边界避免整块跑出预览区
      const w = drag.el.offsetWidth || 240;
      const h = drag.el.offsetHeight || 60;
      const hw = Math.min(0.5, w / (2 * rect.width));
      const hh = Math.min(0.5, h / (2 * rect.height));
      x = clampNum(x, hw, Math.max(hw, 1 - hw));
      y = clampNum(y, hh, Math.max(hh, 1 - hh));
    } else {
      x = clampNum(x, 0, 1);
      y = clampNum(y, 0, 1);
    }
    if (drag.kind === "pin") {
      // 标签钉不直接跟随指针：向 iframe 询问最近元素，吸附到元素上方并高亮
      drag.rawX = x;
      drag.rawY = y;
      if (!drag.hitTimer) {
        drag.hitTimer = setTimeout(async () => {
          const d = drag;
          if (!d) return;
          d.hitTimer = null;
          const hit = await requestProtoHit(d.rawX, d.rawY, 120);
          if (drag !== d) return;
          if (!hit) return;
          d.hit = hit;
          applyProtoHitToTag(d.tag, hit);
          d.el.style.left = (d.tag.x * 100).toFixed(2) + "%";
          d.el.style.top = (d.tag.y * 100).toFixed(2) + "%";
        }, 35);
      }
    } else {
      drag.tag.x = x;
      drag.tag.y = y;
      drag.el.style.left = (x * 100).toFixed(2) + "%";
      drag.el.style.top = (y * 100).toFixed(2) + "%";
    }
  });
  const finish = async () => {
    if (!drag) return;
    const d = drag;
    drag = null;
    if (d.hitTimer) {
      clearTimeout(d.hitTimer);
      d.hitTimer = null;
    }
    d.el.classList.remove("dragging");
    if (d.moved) {
      let pinBound = true;
      if (d.kind === "pin") {
        let finalHit = await requestProtoHit(d.rawX, d.rawY, 180);
        if (!finalHit && d.hit) finalHit = d.hit;
        if (finalHit) {
          applyProtoHitToTag(d.tag, finalHit);
        } else {
          // 背景区域不算项目内容，不能绑定标签：恢复到拖动前的位置与绑定
          pinBound = false;
          d.tag.x = clampNum(d.originX, 0, 1);
          d.tag.y = clampNum(d.originY, 0, 1);
          d.tag.anchorSelector = d.originAnchorSelector;
          d.tag.anchorLabel = d.originAnchorLabel;
          toast("背景区域不能绑定标签，已放回原位；整体说明请用「添加说明」", "info");
        }
        d.el.style.left = (d.tag.x * 100).toFixed(2) + "%";
        d.el.style.top = (d.tag.y * 100).toFixed(2) + "%";
        sendProtoHighlight(null);
      }
      saveProtoTags(path, p, (p.tags || []).slice()).then((ok) => {
        if (!ok) return;
        if (d.kind === "note") toast("说明位置已保存", "success");
        else if (pinBound) toast("标签已吸附元素并保存", "success");
      });
    } else if (d.kind === "pin") {
      openProtoTagDialog(path, p, d.tag);
    }
    // 说明文本框单击保持不变，修改只能通过右键菜单
  };
  layer.addEventListener("pointerup", finish);
  layer.addEventListener("pointercancel", () => {
    if (drag) {
      if (drag.hitTimer) clearTimeout(drag.hitTimer);
      drag.el.classList.remove("dragging");
      drag = null;
      if (S.tab === "proto") sendProtoHighlight(null);
    }
  });
}

// ---------- 原型自定义右键菜单（压掉浏览器默认菜单） ----------

let protoCtxMenuEl = null;
function closeProtoCtxMenu(keepHighlight = false) {
  if (protoCtxMenuEl) protoCtxMenuEl.remove();
  protoCtxMenuEl = null;
  document.removeEventListener("mousedown", onProtoCtxOutside, true);
  document.removeEventListener("keydown", onProtoCtxEsc, true);
  window.removeEventListener("blur", closeProtoCtxMenu);
  if (!keepHighlight && S.tab === "proto") sendProtoHighlight(null);
}
function onProtoCtxOutside(ev) {
  if (protoCtxMenuEl && !protoCtxMenuEl.contains(ev.target)) closeProtoCtxMenu();
}
function onProtoCtxEsc(ev) {
  if (ev.key === "Escape") closeProtoCtxMenu();
}
function openProtoCtxMenu(x, y, items) {
  closeProtoCtxMenu(true);
  protoCtxMenuEl = document.createElement("div");
  protoCtxMenuEl.className = "ctx-menu proto-ctx-menu";
  protoCtxMenuEl.innerHTML = items
    .map(
      (it, i) => `<button class="ctx-item ${it.danger ? "danger" : ""}" data-idx="${i}">
        <span class="ctx-ico">${it.icon || ""}</span><span>${esc(it.label)}</span>
      </button>`
    )
    .join("");
  document.body.appendChild(protoCtxMenuEl);
  const rect = protoCtxMenuEl.getBoundingClientRect();
  protoCtxMenuEl.style.left = `${Math.max(8, Math.min(x, window.innerWidth - rect.width - 8))}px`;
  protoCtxMenuEl.style.top = `${Math.max(8, Math.min(y, window.innerHeight - rect.height - 8))}px`;
  protoCtxMenuEl.querySelectorAll(".ctx-item").forEach((btn) => {
    btn.onclick = () => {
      const it = items[Number(btn.dataset.idx)];
      closeProtoCtxMenu();
      if (it && it.onClick) it.onClick();
    };
  });
  setTimeout(() => {
    document.addEventListener("mousedown", onProtoCtxOutside, true);
    document.addEventListener("keydown", onProtoCtxEsc, true);
    window.addEventListener("blur", closeProtoCtxMenu);
  }, 0);
}

/** 展示区右键菜单：右键在元素上可选「添加标签 / 添加说明」，空白处只能添加说明。 */
function openProtoCanvasMenu(path, p, norm, clientX, clientY, hit = null) {
  const items = [];
  if (hit) {
    items.push({
      label: "添加标签",
      icon: icon("tag", 15),
      onClick: () => openProtoTagDialog(path, p, null, protoHitPos(hit, norm), hit),
    });
  }
  items.push({
    label: "添加说明",
    icon: icon("message-square", 15),
    onClick: () => startNewProtoNote(path, p, norm),
  });
  openProtoCtxMenu(clientX, clientY, items);
}

/** 标签 / 说明自身的右键菜单：修改 / 删除。 */
function openProtoTagMenu(path, p, tag, clientX, clientY) {
  if (protoTagKind(tag) === "note") {
    openProtoCtxMenu(clientX, clientY, [
      { label: "修改", icon: icon("pencil", 15), onClick: () => startEditProtoNote(path, p, tag) },
      { label: "删除", icon: icon("trash-2", 15), danger: true, onClick: () => deleteProtoTagFlow(path, p, tag) },
    ]);
  } else {
    openProtoCtxMenu(clientX, clientY, [
      { label: "修改标签", icon: icon("pencil", 15), onClick: () => openProtoTagDialog(path, p, tag) },
      { label: "转为说明", icon: icon("message-square", 15), onClick: () => convertProtoPinToNote(path, p, tag) },
      { label: "删除标签", icon: icon("trash-2", 15), danger: true, onClick: () => deleteProtoTagFlow(path, p, tag) },
    ]);
  }
}

/** 标签钉转为说明：不绑定元素的整体逻辑必须用说明表达。 */
async function convertProtoPinToNote(path, p, tag) {
  const ok = await saveProtoTags(
    path,
    p,
    (p.tags || []).map((t) =>
      t.id === tag.id ? { ...t, kind: "note", anchorSelector: "", anchorLabel: "" } : t
    )
  );
  if (ok) toast("已转为说明（不绑定元素）", "success");
}

/** 删除标签 / 说明：二次确认（危险操作默认焦点在「取消」）。 */
async function deleteProtoTagFlow(path, p, tag) {
  const isNote = protoTagKind(tag) === "note";
  const label = isNote ? "说明" : "标签";
  const brief = tag.text.length > 40 ? `${tag.text.slice(0, 40)}…` : tag.text;
  const sure = await confirmDialog({
    title: `删除${label}`,
    message: `确定删除「${brief}」？\n${label}和标签本质一致，都是补充需求；删除后 Claude 理解原型时会少掉这条描述。`,
    okText: "删除",
    danger: true,
  });
  if (!sure) return;
  const ok = await saveProtoTags(path, p, (p.tags || []).filter((t) => t.id !== tag.id));
  if (ok) toast(`${label}已删除`, "success");
}

/** 预览区标题右侧按钮 + 画布右键（iframe 外区域）：压掉默认菜单再开自定义菜单。 */
function bindProtoTagActions(container, path) {
  const bindBtn = (id, fn) => {
    const btn = document.getElementById(id);
    if (!btn || btn.__tagBound) return;
    btn.__tagBound = true;
    btn.addEventListener("click", () => {
      const p = protoState(path);
      if (p.viewVersion) {
        toast("正在看历史版本；切回当前版本再标注", "info");
        return;
      }
      fn(p);
    });
  };
  bindBtn("protoAddTag", () => {
    const activePath = S.active?.path || path;
    if (protoPickingPath === activePath) {
      setProtoPickMode(activePath, false);
      toast("已取消标签点选", "info");
      return;
    }
    setProtoPickMode(activePath, true);
    toast("请在原型预览里点击要绑定标签的元素（Esc 取消）", "info");
  });
  bindBtn("protoAddNote", (p) => startNewProtoNote(path, p, { x: 0.5, y: 0.5 }));
  const canvas = container.querySelector(".proto-canvas");
  if (canvas && !canvas.__tagBound) {
    canvas.__tagBound = true;
    canvas.addEventListener("contextmenu", (ev) => {
      if (ev.target.closest?.(".proto-note-input")) return; // 输入框内保留系统菜单，方便粘贴
      ev.preventDefault();
      ev.stopPropagation();
      const p = protoState(path);
      if (p.noteDraft) return; // 正在编辑说明时不再叠一层菜单
      if (p.viewVersion) {
        toast("正在看历史版本；切回当前版本再标注", "info");
        return;
      }
      const el = ev.target.closest?.(".proto-pin, .proto-note");
      const tag = el ? (p.tags || []).find((t) => t.id === el.dataset.id) : null;
      if (tag) {
        openProtoTagMenu(path, p, tag, ev.clientX, ev.clientY);
        return;
      }
      const frame = document.getElementById("protoFrame");
      const rect = (frame || canvas).getBoundingClientRect();
      const x = clampNum((ev.clientX - rect.left) / rect.width, 0, 1);
      const y = clampNum((ev.clientY - rect.top) / rect.height, 0, 1);
      // iframe 外属于非元素区域：只能添加说明
      openProtoCanvasMenu(path, p, { x, y }, ev.clientX, ev.clientY, null);
    });
  }
}

/** iframe 是跨源沙箱，内部右键 / 点选 / 页面切换 / 命中元素都靠注入脚本 postMessage 上来。全局只绑一次。 */
let protoTagContextBound = false;
function ensureProtoTagContextListener() {
  if (protoTagContextBound) return;
  protoTagContextBound = true;
  const allowed = new Set([
    "forge-proto-context",
    "forge-proto-page",
    "forge-proto-hittest-result",
    "forge-proto-resolve-tags-result",
    "forge-proto-pick-result",
    "forge-proto-pick-cancel",
  ]);
  window.addEventListener("message", (ev) => {
    if (!ev.data || !allowed.has(ev.data.type)) return;
    if (S.tab !== "proto" || !S.active) return;
    const frame = document.getElementById("protoFrame");
    if (!frame || !ev.source || ev.source !== frame.contentWindow) return;
    const path = S.active.path;
    const p = protoState(path);
    if (ev.data.type === "forge-proto-hittest-result") {
      const id = ev.data.id;
      const pending = protoHitPending.get(id);
      if (pending) {
        protoHitPending.delete(id);
        pending(ev.data.hit && typeof ev.data.hit === "object" ? ev.data.hit : null);
      }
      return;
    }
    if (ev.data.type === "forge-proto-resolve-tags-result") {
      const id = ev.data.id;
      const pending = protoTagResolvePending.get(id);
      if (pending) {
        protoTagResolvePending.delete(id);
        pending(ev.data.hits && typeof ev.data.hits === "object" ? ev.data.hits : {});
      }
      return;
    }
    if (ev.data.type === "forge-proto-pick-cancel") {
      setProtoPickMode(path, false);
      return;
    }
    if (ev.data.type === "forge-proto-pick-result") {
      setProtoPickMode(path, false);
      const hit = ev.data.hit && typeof ev.data.hit === "object" ? ev.data.hit : null;
      if (!hit) {
        toast("这里没有可绑定的元素，请点击界面里的按钮、卡片或文字", "info");
        return;
      }
      if (p.viewVersion) {
        toast("正在看历史版本；切回当前版本再标注", "info");
        return;
      }
      const pos = protoHitPos(hit, defaultTagPos(p));
      openProtoTagDialog(path, p, null, pos, hit);
      return;
    }
    if (ev.data.type === "forge-proto-page") {
      const page = normalizeProtoPageName(ev.data.page).slice(0, 80);
      if (p.activePage !== page) {
        p.activePage = page;
        if (
          p.noteDraft &&
          normalizeProtoPageName(p.noteDraft.page) &&
          page &&
          normalizeProtoPageName(p.noteDraft.page) !== page
        ) {
          p.noteDraft = null;
        }
        renderProtoTags(p);
      }
      scheduleProtoTagResolve(path, 320);
      return;
    }
    const x = Number(ev.data.x);
    const y = Number(ev.data.y);
    if (!Number.isFinite(x) || !Number.isFinite(y)) return;
    if (p.noteDraft) return;
    if (p.viewVersion) {
      toast("正在看历史版本；切回当前版本再标注", "info");
      return;
    }
    const nx = clampNum(x, 0, 1);
    const ny = clampNum(y, 0, 1);
    const hit = ev.data.hit && typeof ev.data.hit === "object" ? ev.data.hit : null;
    const rect = frame.getBoundingClientRect();
    openProtoCanvasMenu(path, p, { x: nx, y: ny }, rect.left + nx * rect.width, rect.top + ny * rect.height, hit);
  });
  window.addEventListener("keydown", (ev) => {
    if (ev.key !== "Escape" || !protoPickingPath || S.tab !== "proto") return;
    if (S.active?.path !== protoPickingPath) return;
    setProtoPickMode(protoPickingPath, false);
    toast("已取消标签点选", "info");
  });
}

/** 新增 / 编辑编号标签弹窗；editing 传已有标签，defaults 传右键落点。 */
function openProtoTagDialog(path, p, tag = null, defaults = null, hit = null) {
  const editing = !!tag;
  const rawPos = editing ? { x: Number(tag.x) || 0.5, y: Number(tag.y) || 0.5 } : defaults || defaultTagPos(p);
  const pos = editing ? rawPos : protoHitPos(hit, rawPos);
  const tagPage = editing ? normalizeProtoPageName(tag.page) : protoFocusPage(p);
  const anchor = editing
    ? { anchorSelector: tag.anchorSelector || "", anchorLabel: tag.anchorLabel || "" }
    : protoHitAnchor(hit);
  const hasAnchor = !!(anchor.anchorSelector || anchor.anchorLabel);
  if (!editing && !hasAnchor) {
    toast("标签必须绑定到具体界面元素：请在预览里点击按钮、卡片或文字；整体说明请用「添加说明」", "error");
    return;
  }
  if (!editing && hit) sendProtoHighlight(hit);
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal" style="max-width:520px">
      <div class="modal-head"><h2>${editing ? "编辑标签" : "添加标签"}</h2><button class="icon-btn" id="protoTagClose">${icon("x", 16)}</button></div>
      <div class="modal-body">
        <div class="field">
          <label>功能描述</label>
          <textarea id="protoTagText" rows="4" placeholder="例如：点击提交后校验手机号，成功后跳转到订单详情页；列表支持下拉刷新…">${editing ? esc(tag.text) : ""}</textarea>
          <div class="field-hint">标签钉<b>必须绑定到预览里的具体元素</b>（按钮、卡片、输入框、文字等），不能绑定背景、页面根容器或手机画框；拖动时自动吸附元素并高亮。没有具体元素承载的整体逻辑请用「添加说明」。两者都是<b>补充需求</b>，一起落盘到项目 <code>.forge/prototype/tags.json</code>。Claude 生成的逻辑标签（标注「自动提炼」）也会逐个绑定到对应元素，匹配不到元素的会自动转为说明。</div>
        </div>
        <div class="field-hint" style="margin-top:10px">${tagPage ? `所属页面：<b>${esc(tagPage)}</b> · ` : ""}${hasAnchor ? `绑定元素：<b>${esc(anchor.anchorLabel || anchor.anchorSelector)}</b> · ` : "尚未绑定元素（请取消后把标签拖到具体元素上，或改为说明） · "}标注位置：横向 ${(pos.x * 100).toFixed(0)}% · 纵向 ${(pos.y * 100).toFixed(0)}%；保存后可在预览区直接拖动调整。</div>
      </div>
      <div class="modal-foot">
        ${editing ? `<button class="btn btn-danger-ghost" id="protoTagDelete">${icon("trash-2", 14)} 删除标签</button>` : ""}
        <button class="btn btn-ghost" id="protoTagCancel">取消</button>
        <button class="btn btn-primary" id="protoTagOk">${editing ? "保存" : "添加标签"}</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const $ = (id) => overlay.querySelector(`#${id}`);
  const input = $("protoTagText");
  input.focus();
  input.setSelectionRange(input.value.length, input.value.length);
  const close = () => {
    document.removeEventListener("keydown", onKey, true);
    overlay.remove();
    sendProtoHighlight(null);
  };
  const onKey = (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      submit();
    }
  };
  document.addEventListener("keydown", onKey, true);
  $("protoTagClose").onclick = close;
  $("protoTagCancel").onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay) close();
  };

  const submit = async () => {
    const text = input.value.trim();
    if (!text) {
      toast("请填写功能描述；标签是补充需求，不能是空的", "error");
      input.focus();
      return;
    }
    let ok = false;
    if (editing) {
      if (protoTagKind(tag) === "pin" && !hasAnchor) {
        toast("该标签未绑定元素：请取消后把它拖到具体元素上，或右键「转为说明」", "error");
        return;
      }
      ok = await saveProtoTags(path, p, (p.tags || []).map((t) => (t.id === tag.id ? { ...t, text } : t)));
      if (ok) toast("标签已更新", "success");
    } else {
      if (!hasAnchor) {
        toast("标签必须绑定到具体界面元素：请取消后重新点选元素；整体说明请用「添加说明」", "error");
        return;
      }
      ok = await saveProtoTags(path, p, [
        ...(p.tags || []),
        {
          id: protoTagId(),
          kind: "pin",
          text,
          x: pos.x,
          y: pos.y,
          createdAt: "",
          page: normalizeProtoPageName(tagPage || protoFocusPage(p)),
          ...anchor,
        },
      ]);
      if (ok) toast("已添加标签", "success");
    }
    if (ok) close();
  };
  $("protoTagOk").onclick = submit;
  input.onkeydown = (e) => {
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      submit();
    }
  };
  const del = $("protoTagDelete");
  if (del) {
    del.onclick = async () => {
      close();
      await deleteProtoTagFlow(path, p, tag);
    };
  }
}

function renderProtoPasteStrip() {
  const host = document.getElementById("protoPasteStrip");
  if (!host) return;
  const list = P.pastedImages || [];
  renderAttachStrip(host, list, () => renderProtoPasteStrip());
}

/** 提交一条修改；如果上一条还在实现中，就排进队列，由 pumpProtoEditQueue 串行执行。 */
function doProtoEdit(container) {
  const path = S.active?.path;
  if (!path) return;
  const p = protoState(path);
  if (protoTaskActive(p)) {
    toast("首版骨架还在生成，等它完成后再修改", "info");
    return;
  }
  const input = document.getElementById("protoEditInput");
  const raw = ((input?.value ?? p.editText) || "").trim();
  const images = (p.pastedImages || []).slice();
  if (!raw && !images.length) {
    toast("请先输入想改什么，或粘贴一张截图", "error");
    return;
  }
  // 把当前选中的设计规范预设拼进提示词，减少每次手写样式规范
  const presetBlock = presetPromptBlockSync(p.presetId);
  const basePrompt = withImageAttachments(raw, images);
  p.editSeq += 1;
  p.editQueue.push({
    id: `edit-${p.editSeq}`,
    text: raw || "按截图调整原型",
    prompt: presetBlock ? `${basePrompt}\n\n${presetBlock}` : basePrompt,
    status: "queued",
    createdAt: Date.now(),
    steps: [], // 由 Claude 先分析需求再产出（见 <<<TASKS>>> 解析）
  });
  p.editText = "";
  p.pastedImages = [];
  if (input) {
    input.value = "";
    input.style.height = "";
  }
  renderProtoPasteStrip();
  updateProtoCluesDom(p);
  updateProtoEditButton(p);
  pumpProtoEditQueue(path);
}

/** 输入框右侧按钮：首版骨架生成中禁用；空闲「修改原型」；修改中「加入队列」。 */
function updateProtoEditButton(p = P) {
  const btn = document.getElementById("protoEditDo");
  if (!btn) return;
  const taskActive = protoTaskActive(p);
  btn.innerHTML = taskActive ? "首版骨架生成中…" : p.editing ? `${icon("plus", 13)} 加入队列` : "修改原型";
  btn.disabled = taskActive;
}

/** 修改 / 首版骨架生成进行中时，把预览区左侧的实时进度浮窗补上。 */
function ensureProtoEditOverlay(p = P) {
  if (p !== P || S.tab !== "proto" || (!p.editing && !protoTaskActive(p))) return;
  const canvas = document.querySelector(".proto-canvas");
  if (!canvas || document.getElementById("protoProgressOverlay")) return;
  const title = p.editing ? "Claude 正在修改原型…" : "Claude 正在生成首版骨架…";
  canvas.insertAdjacentHTML("beforeend", protoOverlayProgressHtml(title));
}

function removeProtoEditOverlay() {
  document.getElementById("protoProgressOverlay")?.remove();
}

/** 解析 Claude 在回复开头输出的任务拆解块：
 *  `<<<TASKS>>>["子任务1","子任务2"]<<<END>>>`。必须完整闭合才采用，
 *  流式输出到一半时返回 null，等下一个 text 事件再试。 */
function parseProtoTaskList(text) {
  const raw = String(text || "");
  const start = raw.indexOf("<<<TASKS>>>");
  if (start < 0) return null;
  const rest = raw.slice(start + "<<<TASKS>>>".length);
  const end = rest.indexOf("<<<END>>>");
  if (end < 0) return null;
  const body = rest
    .slice(0, end)
    .trim()
    .replace(/^```(?:json)?\s*/i, "")
    .replace(/\s*```$/i, "")
    .trim();
  try {
    const arr = JSON.parse(body);
    if (!Array.isArray(arr)) return null;
    return arr
      .map((s) => (typeof s === "string" ? s : s && (s.title || s.text || "")))
      .map((s) => String(s || "").trim())
      .filter(Boolean)
      .slice(0, 8);
  } catch {
    return null;
  }
}

/** 串行处理修改队列：同一时间只跑一条，跑完自动接上下一条。 */
async function pumpProtoEditQueue(path) {
  const p = protoState(path);
  if (!p || p.editPumping) return;
  const next = (p.editQueue || []).find((e) => e.status === "queued");
  if (!next) {
    p.editing = false;
    syncTabBusy();
    updateProtoCluesDom(p);
    updateProtoEditButton(p);
    removeProtoEditOverlay();
    return;
  }

  p.editPumping = true;
  next.status = "running";
  p.editing = true;
  p.progress = "";
  p.thinking = "";
  p.tools = [];
  p.notices = [];
  p.collapsed = false;
  syncTabBusy();
  updateProtoCluesDom(p);
  updateProtoEditButton(p);
  ensureProtoEditOverlay(p);

  // Claude 会在回复开头先分析需求并输出子任务；流式收到后立刻更新左侧线索树
  const syncTasks = () => {
    if ((next.steps || []).length) return;
    const tasks = parseProtoTaskList(p.progress);
    if (tasks && tasks.length) {
      next.steps = tasks;
      updateProtoCluesDom(p);
    }
  };
  const projectLabel = projectName(path);
  let ok = false;
  const channel = protoProgressChannel(p, path, syncTasks);
  try {
    const st = await invoke("prototype_edit", {
      project: path,
      instruction: next.prompt || next.text,
      channel,
    });
    ok = true;
    p.state = st;
    p.viewVersion = "";
    try {
      p.versions = (await invoke("prototype_versions", { project: path })) || [];
    } catch (e) {
      p.versions = [];
    }
    try {
      p.clues = (await invoke("prototype_clues", { project: path }))?.clues || [];
    } catch (e) {
      // 线索读取失败不影响原型本身；本地补一条归档线索，避免修改记录凭空消失
      p.clues = [
        ...(p.clues || []),
        {
          id: `edit-${next.id}`,
          createdAt: "",
          source: next.text,
          text: next.text,
          page: "",
          applied: true,
          status: "done",
        },
      ];
    }
    // 改完后同步一次自动标签（可能随本轮修改更新），再刷新 iframe
    await reloadProtoTags(path, p);
    // 只刷新 iframe 与顶栏时间，保留用户正在输入的队列草稿
    if (S.active?.path === path && S.tab === "proto") {
      const html = await invoke("read_prototype_html", { project: path });
      if (S.active?.path === path && S.tab === "proto") {
        const frame = document.getElementById("protoFrame");
        if (frame) setProtoFrameHtml(frame, injectStageEnhancements(html, { proto: true, page: p.activePage }));
        const time = document.querySelector(".pb-time");
        if (time) time.textContent = p.state?.updatedAt || "";
        // 生成完成后自动跑一次反模板化检查
        void runDesignCheck(path, "proto", html, p.activePage || "原型", p.presetId || defaultDesignPresetId());
      }
      toast("原型已更新，预览已同步", "success");
    } else {
      toast(`${projectLabel}：原型已更新`, "success");
    }
    notifyDone("原型修改完成", `${projectLabel}：Claude 已更新原型预览`);
    // 原型生成后也自动跑本地验收（可在设置里关闭）
    if (S.boot?.verifyAuto !== false) setTimeout(() => void runChatVerify(path, { auto: true }), 300);
  } catch (e) {
    // 失败后不再连续跑后面的队列，避免一串报错；剩余排队项一并取消
    const dropped = (p.editQueue || []).filter((x) => x.status === "queued").length;
    p.editQueue = p.editQueue.filter((x) => x.id === next.id);
    if (dropped) toast(`修改失败，已取消队列中剩余 ${dropped} 条`, "error");
    else toast(`${projectLabel} 修改失败: ${e}`, "error");
  } finally {
    if (ok) syncTasks();
    // 无论成功失败都从「本次修改」移出：成功 → 后端已把本轮修改归档成线索
    // （clues.json），不再同时保留临时队列条目；失败 → 报错后不保留。
    p.editQueue = (p.editQueue || []).filter((x) => x.id !== next.id);
    p.editPumping = false;
    p.editing = (p.editQueue || []).some((x) => x.status === "running" || x.status === "queued");
    updateProtoCluesDom(p);
    updateProtoEditButton(p);
    syncTabBusy();
    if (!p.editing && !protoTaskActive(p)) removeProtoEditOverlay();
    if (p.editing) void pumpProtoEditQueue(path);
  }
}

// 复刻视图：复用原型进度面板，展示「按 UI 规范生成代码」的流式过程
function renderProtoReplicate(container) {
  container = ensureViewContainer(container);
  const st = P.state || {};
  container.innerHTML = `
    <div class="proto-import-view">
      <div class="pi-head">
        <div class="pi-icon">${icon("zap", 22)}</div>
        <h2>按项目 UI 规范生成代码</h2>
        <p>不是 1:1 还原原型视觉。Claude 会读取 ${esc(st.sourceLabel || "原型")} 的结构与交互意图，
           按项目既有的 UI 规范 / 组件库 / 设计令牌，把页面落成真实源码。</p>
      </div>
      ${P.replicating ? protoProgressHtml("正在按项目 UI 规范生成源码…") : ""}
      <div class="pi-foot" style="margin-top:18px;justify-content:center">
        <button class="btn-sm" id="protoRepBack" ${P.replicating ? "disabled" : ""}>${P.replicating ? "生成中…" : `${icon("arrow-left", 14)} 返回预览`}</button>
      </div>
    </div>`;
  document.getElementById("protoRepBack").onclick = () => {
    if (P.replicating) return;
    P.view = "preview";
    renderProto(container);
  };
}

async function doProtoReplicate(container) {
  const path = S.active.path;
  const projectLabel = projectName(path);
  const p = P;
  p.replicating = true;
  p.progress = "";
  p.thinking = "";
  p.tools = [];
  p.notices = [];
  p.collapsed = false;
  if (p === P) renderProtoReplicate(container);
  syncTabBusy();

  const channel = new Channel();
  channel.onmessage = (e) => {
    if (e.type === "text") {
      p.progress += String(e.text || "");
    } else if (e.type === "thinking") {
      const t = String(e.text || "");
      if (p.thinking && !p.thinking.endsWith("\n") && t && !t.startsWith("\n")) p.thinking += "\n\n";
      p.thinking += t;
    } else if (e.type === "tool") {
      p.tools.push(String(e.name || "tool"));
    } else if (e.type === "notice") {
      p.notices.push(String(e.message || ""));
    } else if (e.type === "error") {
      p.notices.push(`⚠️ ${e.message || ""}`);
    } else if (e.type === "result") {
      if (!p.progress && e.text) p.progress = String(e.text);
    }
    updateProtoProgress(p);
  };

  try {
    const st = await invoke("prototype_replicate", { project: path, channel });
    p.state = st;
    p.replicating = false;
    p.view = "preview";
    syncTabBusy();
    if (S.active?.path === path && S.tab === "proto") {
      renderProto(container);
      toast("已按项目 UI 规范生成代码", "success");
    } else {
      toast(`${projectLabel}：原型已按 UI 规范生成代码，切回原型页可查看`, "success");
    }
    notifyDone("原型复刻完成", `${projectLabel}：已按项目 UI 规范把原型落成源码`);
  } catch (e) {
    p.replicating = false;
    updateProtoProgress(p);
    syncTabBusy();
    toast(`${projectLabel} 生成代码失败: ${e}`, "error");
  }
}

// ---------- UI 设计稿：蓝湖 / CoDesign / Figma ----------
// 独立状态，不参与对话消息流
const UI_TYPES = [
  { id: "lanhu", icon: "layout-template", name: "蓝湖", desc: "lanhuapp.com 设计稿", cls: "lanhu" },
  { id: "codesign", icon: "palette", name: "CoDesign", desc: "腾讯 CoDesign 设计稿", cls: "codesign" },
  { id: "figma", icon: "pencil", name: "Figma", desc: "Figma 设计文件", cls: "figma" },
  // 不出现在平台卡片里：由「从原型生成」入口进入
  { id: "prototype", icon: "layout-template", name: "原型", desc: "项目内原型", cls: "prototype", hidden: true },
];

// 牵引线开关是全局偏好：记住用户最后一次选择，后续所有项目与重启后都沿用
const LEADER_LINES_KEY = "forge.uiLeaderLines";
function readGlobalLeaderLines() {
  try {
    return localStorage.getItem(LEADER_LINES_KEY) === "1";
  } catch (e) {
    return false;
  }
}
let globalLeaderLines = readGlobalLeaderLines();
function setGlobalLeaderLines(on) {
  globalLeaderLines = !!on;
  try {
    localStorage.setItem(LEADER_LINES_KEY, globalLeaderLines ? "1" : "0");
  } catch (e) {
    /* localStorage 不可用时仅本次生效 */
  }
  for (const state of uiByPath.values()) state.leaderLines = globalLeaderLines;
}

// UI 分析状态：按项目隔离，切项目不会打断进行中的分析/复刻，切回来能看到进度/结果
function newUIState() {
  return {
    view: "auto", // auto | picker | work
    state: null,
    kind: "", // lanhu | codesign | figma | prototype
    link: "",
    analyzing: false,
    replicating: false,
    progress: "",
    thinking: "",
    tools: [],
    writes: [], // 码字机：Claude 写文件时逐条记录 {path, lang, content, op}
    activeFile: "", // 当前正在写的文件（含路径）
    notices: [],
    collapsed: false,
    analysisText: "",
    pages: [], // 分析阶段产出的页面/画板清单 [{name,id,note,image,width,height,status,updatedAt,report}]
    selected: null, // 勾选了哪几页；null = 还没挑过（视作全选），[] = 用户全取消了
    activePage: 0, // 页面画廊里当前预览/操作的是哪一页
    pageImages: {}, // 页面名 → 预览图 data URL（按项目状态缓存）
    pageWorking: false, // 单页复刻/修改是否在进行
    pageMode: "", // replicate | modify
    pageInstruction: "", // 单页指令框内容（重渲染不丢）
    pagePastes: {}, // 页面名 → 指令框粘贴的截图 [{path,name,dataUrl}]
    presetId: "", // 设计规范预设 id（空 = 使用全局默认）
    pageError: "", // 单页任务失败原因
    protoHtml: "", // 原型 HTML 缓存：还没生成 UI 设计稿时的兜底预览
    pageDesigns: {}, // 页面名 → { rel, html }：按 UI 规范重绘的设计稿缓存
    designing: false, // 是否正在生成 UI 设计稿
    designDirty: false, // 生成过程中设计稿文件被重写，需清缓存重读
    leaderLines: globalLeaderLines, // 设计稿预览是否开启牵引线（悬停元素显示具体 CSS，全局记忆）
  };
}
const uiByPath = new Map();
function uiState(path) {
  if (!path) return newUIState();
  if (!uiByPath.has(path)) uiByPath.set(path, newUIState());
  return uiByPath.get(path);
}
let U = newUIState(); // 当前展示项目的 UI 状态指针（renderUI 重新绑定）

function resetUIProgress(u) {
  u.progress = "";
  u.thinking = "";
  u.tools = [];
  u.writes = [];
  u.activeFile = "";
  u.notices = [];
  u.collapsed = false;
  u.error = "";
}

function uProgressChannel(u, path) {
  const channel = new Channel();
  channel.onmessage = (e) => {
    if (e.type === "text") {
      u.progress += String(e.text || "");
    } else if (e.type === "thinking") {
      const t = String(e.text || "");
      if (u.thinking && !u.thinking.endsWith("\n") && t && !t.startsWith("\n")) u.thinking += "\n\n";
      u.thinking += t;
    } else if (e.type === "tool") {
      const tool = { name: String(e.name || "tool"), input: e.input || "" };
      u.tools.push(tool);
      // 写文件时记进码字机：一个文件一条，重复写同一文件则更新其内容
      const w = parseWriteTool(tool);
      if (w) {
        u.activeFile = w.path || u.activeFile;
        const existing = u.writes.findIndex((x) => x.path === w.path && x.path);
        if (existing >= 0) u.writes[existing] = w;
        else u.writes.push(w);
        // 设计稿 / 页面清单一落盘就立刻刷新右侧预览，不等整个任务结束
        const wp = String(w.path || "").replace(/\\/g, "/");
        if (/(?:^|\/)\.forge\/ui\/designs\/[^/]+\.html$/i.test(wp)) u.designDirty = true;
        if (/(?:^|\/)\.forge\/ui\/(?:pages\.json|designs\/|pages\/)/i.test(wp)) {
          if (typeof u._artifactTick === "function") u._artifactTick();
        }
      }
    } else if (e.type === "notice") {
      u.notices.push(String(e.message || ""));
    } else if (e.type === "error") {
      u.notices.push(`⚠️ ${e.message || ""}`);
    } else if (e.type === "result") {
      if (!u.progress && e.text) u.progress = String(e.text);
    }
    updateUIProgress(u, path);
    updateCodeTypewriter(u);
  };
  return channel;
}

/** 分析 / 生成设计稿期间实时盯产物：`pages.json` 或 `designs/*.html` 一出现，
 *  就把页面清单和设计稿刷进左侧画廊与右侧预览（不用等任务结束，也不用切 tab）。 */
function startUIArtifactWatch(u, path, container) {
  let stopped = false;
  let busy = false;
  let pending = false;
  let lastSig = "";
  const tick = async () => {
    if (stopped || busy) {
      if (busy) pending = true;
      return;
    }
    if (!u.analyzing && !u.designing && !u.pageWorking) return;
    busy = true;
    try {
      const list = await invoke("ui_pages", { project: path });
      if (stopped || !Array.isArray(list) || !list.length) return;
      const sig = list.map((p) => `${p.name}|${p.design}|${p.image}|${p.status}`).join("\n");
      const dirty = !!u.designDirty;
      if (sig === lastSig && !dirty) return;
      lastSig = sig;
      u.pages = list;
      if (u.selected === null) u.selected = list.map((p) => p.name);
      u.activePage = Math.min(Math.max(0, u.activePage || 0), list.length - 1);
      if (dirty) {
        u.designDirty = false;
        u.pageDesigns = {};
      }
      if (u === U && S.active?.path === path && S.tab === "ui") {
        renderUIWork(container || document.getElementById("viewContainer"));
      }
    } catch {
      /* 文件可能正写到一半 / 还没落盘，下一次轮询或写入事件再试 */
    } finally {
      busy = false;
      if (pending) {
        pending = false;
        void tick();
      }
    }
  };
  u._artifactTick = () => {
    const dirtyNow = !!u.designDirty;
    void tick();
    // tool 事件往往在文件真正落盘前就到：稍后再清一次缓存重读，拿到写完的内容
    if (dirtyNow) {
      setTimeout(() => {
        if (stopped) return;
        u.designDirty = true;
        void tick();
      }, 800);
    }
  };
  const timer = setInterval(tick, 700);
  return {
    stop() {
      stopped = true;
      clearInterval(timer);
      if (u._artifactTick) u._artifactTick = null;
    },
  };
}

/** 复刻失败时留在左栏的提示：比一闪而过的 toast 更容易看清原因。 */
function uiErrorHtml(msg) {
  return `<div class="pip-fail">
    <b>${icon("triangle-alert", 14)} 复刻没有完成</b>
    <div>${esc(msg)}</div>
    <div class="pip-fail-hint">修好上面的问题后再点「一键复刻」；已经写入的文件不会回滚。</div>
  </div>`;
}

function uProgressHtml(title, u = U) {
  const open = u.collapsed ? "" : "open";
  return `
    <div class="pi-progress">
      <div class="pip-head"><span class="spinner"></span> ${esc(title)}<button class="btn-sm pip-stop" type="button" data-stop-task="ui">${icon("square", 11)} 停止</button></div>
      <details class="think-block" id="uiThink" ${open}>
        <summary>思考过程 <span class="think-caret">${icon("chevron-down", 13)}</span></summary>
        <div class="think-body" id="uiProgThink">${esc(u.thinking || "（暂无思考内容）")}</div>
      </details>
      <div class="pip-tools" id="uiProgTools">${(u.tools || []).map((t) => `<span class="pip-tool">${icon("wrench", 12)} ${esc(toolLabel(t))}</span>`).join("")}</div>
      <div class="pip-text" id="uiProgText">${esc(u.progress || "")}</div>
      <div class="pip-notices" id="uiProgNotices">${(u.notices || []).map((n) => `<div>ℹ️ ${esc(n)}</div>`).join("")}</div>
    </div>`;
}

/** 把 UI 复刻过程中 Claude 写的文件渲染成"码字机"：文件名(含路径) + 语法高亮代码。 */
function renderCodeTypewriter(u) {
  const box = document.getElementById("codeTypewriter");
  if (!box) return;
  // 只有本来就贴在底部时才自动跟随；用户往上翻看旧文件时别把他拽回去
  const stick = box.scrollHeight - box.scrollTop - box.clientHeight < 120;
  const title = document.getElementById("codeFileTitle");
  const badge = document.getElementById("codeFileBadge");
  const writes = u.writes || [];
  if (badge) badge.textContent = writes.length ? `${writes.length} 个文件` : "等待 Claude 写入";
  if (!writes.length) {
    box.innerHTML = `<div class="ct-empty"><div class="ct-empty-icon">${icon("terminal", 28)}</div><p>点击「一键复刻」后，Claude 写入的每个文件会实时显示在这里</p></div>`;
    return;
  }
  box.innerHTML = writes
    .map((w, i) => {
      const isLast = i === writes.length - 1;
      const lines = w.content.split("\n");
      const preview = lines.slice(0, isLast ? 400 : 120).join("\n");
      return `<div class="ct-file ${isLast ? "active" : ""}" data-path="${esc(w.path)}">
        <div class="ct-file-head"><span class="ct-op">${esc(w.op || "Write")}</span><span class="ct-path">${esc(w.path || "(未命名)")}</span></div>
        <pre class="ct-code"><code>${highlightCode(preview, w.lang)}</code></pre>
      </div>`;
    })
    .join("");
  if (title) title.textContent = u.activeFile || writes[writes.length - 1]?.path || "代码写入";
  // 刚换完 innerHTML 时 scrollHeight 还是旧值，等一帧再滚，否则滚不到底
  if (stick) {
    requestAnimationFrame(() => {
      box.scrollTop = box.scrollHeight;
    });
  }
}

let ctTimer = null;
function updateCodeTypewriter(u) {
  if (u !== U || S.tab !== "ui") return;
  // 节流：流式事件很密，60ms 内合并成一次渲染
  if (ctTimer) return;
  ctTimer = setTimeout(() => {
    ctTimer = null;
    renderCodeTypewriter(u);
  }, 60);
}

function updateUIProgress(u = U, path) {
  // 只刷新当前正在展示的项目，避免切项目后把别的项目进度写进当前 DOM
  if (u !== U || S.tab !== "ui" || (path && S.active?.path !== path)) return;
  const think = document.getElementById("uiProgThink");
  if (think) think.textContent = u.thinking || "（暂无思考内容）";
  const txt = document.getElementById("uiProgText");
  if (txt) txt.textContent = u.progress || "";
  const tools = document.getElementById("uiProgTools");
  if (tools) tools.innerHTML = (u.tools || []).map((t) => `<span class="pip-tool">${icon("wrench", 12)} ${esc(toolLabel(t))}</span>`).join("");
  const nt = document.getElementById("uiProgNotices");
  if (nt) nt.innerHTML = (u.notices || []).map((n) => `<div>ℹ️ ${esc(n)}</div>`).join("");
  // 思考和回复都始终显示最下面的最新内容，跟着流式文字滚动
  stickUiProgressToBottom();
}

async function renderUI(container) {
  container = ensureViewContainer(container);
  if (!S.active) {
    container.innerHTML = `
      <div class="chat-view"><div class="chat-main"><div class="messages"><div class="chat-empty">
        <div class="ce-icon">${icon("palette", 32)}</div><h2>还没有选择项目</h2>
        <p>先在左侧新建或选择一个项目，再把蓝湖 / CoDesign / Figma 设计稿复刻进去。</p>
      </div></div></div></div>`;
    return;
  }
  const path = S.active.path;
  U = uiState(path);
  try {
    const state = await invoke("ui_state", { project: path });
    if (S.active?.path !== path) return;
    U.state = state;
  } catch (e) {
    if (S.active?.path !== path) return;
    U.state = null;
  }
  // 有分析结果就进工作区，否则进选择面板
  if (U.view === "auto") U.view = U.state?.hasAnalysis ? "work" : "picker";

  // 页面清单只在分析过之后才有；老项目的分析结果没有这份文件，拿到空数组就回落到整份复刻
  if (U.state?.hasAnalysis && !U.pages.length) {
    U.pages = await invoke("ui_pages", { project: path }).catch(() => []);
    if (S.active?.path !== path) return;
  }
  if (U.pages.length && U.selected === null) {
    U.selected = U.pages.map((p) => p.name); // 默认全选
  }
  if (U.pages.length) {
    U.activePage = Math.min(Math.max(0, U.activePage || 0), U.pages.length - 1);
  }

  if (U.view === "picker") renderUIPicker(container);
  else renderUIWork(container);
}

function renderUIPicker(container) {
  container = ensureViewContainer(container);
  const types = UI_TYPES.filter((t) => !t.hidden).map((t) => `
    <button class="ui-type-card ${U.kind === t.id ? "selected" : ""} ${t.cls}" data-kind="${t.id}">
      <span class="utc-icon">${icon(t.icon, 22)}</span>
      <span class="utc-name">${esc(t.name)}</span>
      <span class="utc-desc">${esc(t.desc)}</span>
      <span class="utc-check">${icon("check", 13)}</span>
    </button>`).join("");

  const configured = U.kind === "lanhu" ? S.boot.uiLanhuConfigured
    : U.kind === "codesign" ? S.boot.uiCodesignConfigured : true;

  const isGame = S.active?.kind === "minigame";
  container.innerHTML = `
    <div class="ui-import-view">
      <div class="pi-head">
        <div class="pi-icon">${icon("palette", 22)}</div>
        <h2>${isGame ? "游戏界面 / HUD 设计稿 → 代码" : "UI 设计稿 → 代码"}</h2>
        <p>${isGame ? "小游戏只做开始 / 暂停 / 结算界面与 HUD，不套通用 App 页面模板。选设计平台粘贴地址，Claude 会读取设计稿并把界面 / HUD 样式改到游戏渲染代码里。" : "先选设计平台，粘贴设计稿地址。Claude 会通过对应 MCP 读取设计，产出还原分析与页面清单，再按项目组件库和大厂 UI 规范复刻到当前项目。"}</p>
      </div>
      <div class="pi-card">
        <div class="ui-type-grid">${types}</div>
        ${U.kind ? `
          <div class="ui-config">
            <div class="field">
              <label>设计稿地址</label>
              <input class="pi-url" id="uiLink" placeholder="${U.kind === "figma" ? "https://www.figma.com/design/.../file?node-id=..." : U.kind === "codesign" ? "https://codesign.qq.com/app/s/..." : "https://lanhuapp.com/web#/item/..."}" value="${esc(U.link)}" />
              <div class="field-hint">${U.kind === "figma" ? "建议指向具体画板（右键 Copy link to selection）" : "粘贴项目/画板的分享链接"}</div>
            </div>
            ${U.kind === "lanhu" ? `
              <div class="ui-cred">
                <span>蓝湖 Cookie：${configured ? '<b style="color:var(--green)">已配置</b>' : '<b style="color:var(--red)">未配置</b>'}</span>
                <button class="btn-sm" id="uiSetCred">${configured ? "更新" : "去设置"}</button>
              </div>` : ""}
            ${U.kind === "codesign" ? `
              <div class="ui-cred">
                <span>CoDesign：${configured ? "已配置 Cookie" : "使用扫码登录（首次需在弹出的浏览器扫码）"}</span>
                <button class="btn-sm" id="uiSetCred">设置 Cookie</button>
              </div>` : ""}
            ${U.kind === "figma" ? `
              <div class="field">
                <label>Figma MCP 模式</label>
                <div class="pi-seg" id="uiFigmaMode">
                  <button class="pi-seg-btn ${(S.boot.uiFigmaMode || "remote") === "remote" ? "active" : ""}" data-mode="remote">官方远程（需浏览器授权）</button>
                  <button class="pi-seg-btn ${S.boot.uiFigmaMode === "desktop" ? "active" : ""}" data-mode="desktop">桌面端（3845）</button>
                </div>
              </div>` : ""}
            <div class="pi-foot">
              <button class="btn btn-primary" id="uiDoAnalyze">${U.analyzing ? '<span class="spinner"></span> 分析中…' : "分析设计稿"}</button>
            </div>
          </div>` : ""}
      </div>
      <div class="pi-card ui-from-proto">
        <div class="ufp-text">
          <b>已有${isGame ? "玩法原型" : "原型"}？</b>
          <span>${isGame ? "把玩法原型里的开始 / 玩法 / 结算画面整理成界面清单，再按 HUD 与菜单样式逐页微调。" : "把原型里的页面整理成 UI 设计页，之后可以逐页预览、复刻、修改，不用重新分析设计稿。"}</span>
        </div>
        <button class="btn-sm" id="uiFromPrototype" ${U.analyzing || U.replicating || U.pageWorking ? "disabled" : ""}>${icon("layout-template", 14)} 从原型生成</button>
      </div>
      ${U.analyzing ? uProgressHtml("Claude 正在整理原型页面…") : ""}
    </div>`;

  container.querySelectorAll(".ui-type-card").forEach((b) => {
    b.onclick = () => {
      U.kind = b.dataset.kind;
      U.link = "";
      resetUIProgress(U);
      renderUIPicker(container);
    };
  });
  const linkInput = document.getElementById("uiLink");
  if (linkInput) linkInput.oninput = () => { U.link = linkInput.value; };
  const setCred = document.getElementById("uiSetCred");
  if (setCred) setCred.onclick = () => openUICredSettings(U.kind);
  container.querySelectorAll("#uiFigmaMode .pi-seg-btn").forEach((b) => {
    b.onclick = async () => {
      try {
        await invoke("ui_save_credentials", { figmaMode: b.dataset.mode });
        S.boot = await invoke("bootstrap");
        renderUIPicker(container);
      } catch (e) { toast(String(e), "error"); }
    };
  });
  document.getElementById("uiDoAnalyze")?.addEventListener("click", () => doUIAnalyze(container));
  document.getElementById("uiFromPrototype")?.addEventListener("click", () => doPrototypeToUI(container));
}

async function doUIAnalyze(container) {
  // 捕获发起时的项目与状态对象：切换项目不影响这里，结果一定写回原项目
  const path = S.active.path;
  const projectLabel = projectName(path);
  const u = U;
  const link = (u.link || "").trim();
  if (!u.kind) { toast("请先选择设计平台", "error"); return; }
  if (!link) { toast("请填写设计稿地址", "error"); return; }
  u.analyzing = true;
  // 点下分析就进入分析页：上半部分显示 Claude 分析，产物一出来右侧立刻可见
  u.view = "work";
  u.pages = [];
  u.selected = null;
  u.activePage = 0;
  u.pageImages = {};
  u.pageDesigns = {};
  u.protoHtml = "";
  u.pageInstruction = "";
  u.pageError = "";
  u.error = "";
  u.designDirty = false;
  resetUIProgress(u);
  const watch = startUIArtifactWatch(u, path, container);
  if (u === U) renderUI(container);
  syncTabBusy();

  try {
    const channel = uProgressChannel(u, path);
    const state = await invoke("ui_analyze", {
      project: path,
      kind: u.kind,
      link,
      channel,
    });
    u.state = state;
    u.analyzing = false;
    u.view = "work";
    u.analysisText = "";
    u.link = "";
    // 分析可能产出了新的页面清单和预览图，重新拉一次
    u.pages = await invoke("ui_pages", { project: path }).catch(() => []);
    u.selected = null;
    u.activePage = 0;
    u.pageImages = {};
    u.pageDesigns = {};
    u.protoHtml = "";
    u.pageInstruction = "";
    u.pageError = "";
    syncTabBusy();
    await refreshProjects();
    const took = fmtDuration(state?.durationMs);
    if (S.active?.path === path && S.tab === "ui") {
      renderUI(container);
      toast(`设计稿分析完成${took ? `（用时 ${took}）` : ""}，可以一键复刻了`, "success");
    } else {
      toast(`${projectLabel}：设计稿分析已完成${took ? `（用时 ${took}）` : ""}，切回 UI 页可复刻`, "success");
    }
    notifyDone("设计稿分析完成", `${projectLabel}${took ? ` · 用时 ${took}` : ""}，可以一键复刻了`);
  } catch (e) {
    u.analyzing = false;
    const msg = String(e);
    if (msg.includes("已停止当前任务")) {
      u.notices.push("已停止当前任务");
      toast(`${projectLabel}：已停止分析`, "info");
    } else {
      u.error = msg;
      toast(`${projectLabel} 分析失败: ${msg}`, "error");
    }
    // 失败时回读可能已恢复的旧页面清单，避免界面残留空列表
    u.pages = await invoke("ui_pages", { project: path }).catch(() => u.pages || []);
    if (S.active?.path === path && S.tab === "ui") renderUI(container);
    else updateUIProgress(u, path);
    syncTabBusy();
  } finally {
    watch.stop();
  }
}

/** 原型 → UI 设计页：整理页面清单后直接进 UI 工作区，可逐页预览/复刻/修改。 */
async function doPrototypeToUI(container) {
  const path = S.active?.path;
  if (!path) return;
  const projectLabel = projectName(path);
  const u = uiState(path);
  if (u.analyzing || u.replicating || u.pageWorking || u.designing) {
    toast("当前有 UI 任务在跑，等它结束再试", "error");
    return;
  }
  u.analyzing = true;
  // 点下生成就进入分析页：立即切到工作区，上半部分显示 Claude 分析，
  // 右侧在产物（pages.json / 设计稿）一落盘就实时渲染出来
  u.view = "work";
  u.error = "";
  u.pageError = "";
  u.pageInstruction = "";
  u.pagePastes = {};
  u.pages = [];
  u.selected = null;
  u.activePage = 0;
  u.pageImages = {};
  u.pageDesigns = {};
  u.protoHtml = "";
  u.designDirty = false;
  resetUIProgress(u);
  const view = container || document.getElementById("viewContainer");
  const watch = startUIArtifactWatch(u, path, view);
  if (u === U && S.tab === "ui") renderUI(view);
  syncTabBusy();

  try {
    const channel = uProgressChannel(u, path);
    const state = await invoke("prototype_to_ui", { project: path, channel });
    u.state = state;
    u.analyzing = false;
    u.view = "work";
    u.analysisText = "";
    u.pages = await invoke("ui_pages", { project: path }).catch(() => []);
    u.selected = null;
    u.activePage = 0;
    u.pageImages = {};
    u.protoHtml = "";
    u.pageDesigns = {};
    u.pageInstruction = "";
    u.pageError = "";
    syncTabBusy();
    await refreshProjects();
    const designed = u.pages.filter((p) => p.design).length;
    const msg = designed > 0
      ? `已从原型生成 ${designed} 页 UI 设计稿，可以逐页复刻或修改`
      : "页面清单已生成，但 UI 设计稿没生成成功，可点「生成 UI 设计稿」重试";
    if (S.active?.path === path && S.tab === "ui") {
      renderUI(view);
      toast(msg, designed > 0 ? "success" : "error");
    } else {
      toast(`${projectLabel}：${msg}`, designed > 0 ? "success" : "error");
    }
    notifyDone(
      "原型转 UI 完成",
      `${projectLabel}：${designed > 0 ? `已生成 ${designed} 页 UI 设计稿` : "页面清单已生成，设计稿待重试"}`
    );
  } catch (e) {
    u.analyzing = false;
    const msg = String(e);
    const stopped = msg.includes("已停止当前任务");
    if (stopped) {
      u.notices.push("已停止当前任务");
      toast(`${projectLabel}：已停止原型转 UI`, "info");
    } else {
      u.error = msg;
      toast(`${projectLabel} 原型转 UI 失败: ${msg}`, "error");
    }
    // 失败时后端已恢复旧产物：回读页面清单，别让分析页只剩空列表
    u.pages = await invoke("ui_pages", { project: path }).catch(() => u.pages || []);
    u.selected = null;
    u.activePage = 0;
    if (u === U && S.active?.path === path && S.tab === "ui") renderUI(view);
    else updateUIProgress(u, path);
    syncTabBusy();
  } finally {
    watch.stop();
  }
}

function uiStatusLabel(s) {
  return s === "done" ? "已复刻" : s === "modified" ? "已修改" : "未复刻";
}

/** 左侧页面画廊：按分析产出的 pages.json 画出每页缩略图 + 状态。 */
function uiGalleryHtml() {
  if (!U.pages.length) return "";
  const done = U.pages.filter((p) => p.status === "done" || p.status === "modified").length;
  const designed = U.pages.filter((p) => p.design).length;
  const protoSource = U.state?.kind === "prototype";
  const hint = designed === 0
    ? (protoSource
      ? "当前显示的是原型预览。点右上角「生成 UI 设计稿」，Claude 会按项目 UI 规范重新设计页面，而不是复制原型。"
      : "还没有生成 UI 设计稿，点右上角「生成 UI 设计稿」按项目规范重绘页面。")
    : designed < U.pages.length
      ? `还有 ${U.pages.length - designed} 页没生成 UI 设计稿，点「生成 UI 设计稿」补齐；缩略图带「UI」的才是按规范重绘的版本。`
      : "";
  return `
    <div class="ui-gallery">
      <div class="ui-gallery-head">
        <span>设计稿页面</span>
        <span class="ui-gallery-count">${designed}/${U.pages.length} 设计稿 · ${done}/${U.pages.length} 已复刻</span>
      </div>
      ${hint ? `<div class="ui-gallery-hint">${hint}</div>` : ""}
      <div class="ui-gallery-grid">
        ${U.pages
          .map((p, i) => {
            const img = U.pageImages[p.name];
            const live = !img && (p.design || p.route || p.target || protoSource);
            return `<button class="ui-gcard ${i === U.activePage ? "active" : ""}" data-index="${i}" title="${esc(p.note || p.name)}">
              <span class="ui-gthumb ${live ? "ui-gthumb-live" : ""}" data-page="${esc(p.name)}"
                data-design="${esc(p.design || "")}"
                data-route="${esc(p.route || "")}" data-target="${esc(p.target || "")}"
                data-w="${Number(p.width) || 390}" data-h="${Number(p.height) || 844}"
                ${live ? `style="aspect-ratio:${Number(p.width) || 390}/${Number(p.height) || 844}"` : ""}>${
                  img
                    ? `<img src="${img}" alt="">`
                    : live
                      ? `<iframe class="ui-gframe" sandbox="allow-scripts allow-forms allow-popups allow-modals"
                           loading="lazy" title="${esc(p.name)}"></iframe><span class="ui-gthumb-tag ${p.design ? "design" : ""}">${p.design ? "UI" : "原型"}</span>`
                      : `<span class="ui-gph">${icon("image", 26)}</span>`
                }</span>
              <span class="ui-gmeta">
                <b>${esc(p.name)}</b>
                ${p.state ? `<span class="ui-state-tag">${esc(p.state)}</span>` : ""}
                <span class="ui-gstatus ${esc(p.status || "")}">${uiStatusLabel(p.status)}</span>
              </span>
            </button>`;
          })
          .join("")}
      </div>
    </div>`;
}

/** 右侧页面 tab：和原型预览一样，点页名就地切换，不用回左侧画廊、也不重绘整个 UI 页。 */
function uiPageTabsHtml() {
  const pages = U.pages || [];
  if (pages.length < 2) return "";
  return `<div class="ui-page-tabs" role="tablist">
    ${pages
      .map(
        (p, i) => `<button class="ui-page-tab ${i === U.activePage ? "active" : ""}" type="button"
          role="tab" aria-selected="${i === U.activePage}" data-page-tab="${i}"
          title="${esc(p.note || p.name)}">${esc(p.name)}</button>`
      )
      .join("")}
  </div>`;
}

function uiStageHtml(page, img, protoSource) {
  if (!page) {
    const busy = U.analyzing || U.designing;
    return `<div class="ui-stage ui-stage-empty"><div class="ui-stage-ph"><span>${icon("layout-template", 34)}</span><p>${
      busy ? "Claude 正在分析，产物生成后会立即显示在这里" : "分析完成后，这里按页展示设计图"
    }</p></div></div>`;
  }
  const canFrame = !img && (page.design || page.route || page.target || protoSource);
  const frameTip = page.design
    ? "UI 设计稿 · 已按项目 UI 规范重绘"
    : page.route
      ? `原型实时预览 · ${page.route}`
      : page.target
        ? "原型实时预览 · 已定位到本页"
        : "原型默认页 · 还没生成 UI 设计稿";
  return `
    <div class="ui-stage">
      <div class="ui-stage-head">
        <b>${esc(page.name)}</b>
        ${page.state ? `<span class="ui-state-tag">${esc(page.state)}</span>` : ""}
        ${page.design ? `<span class="ui-src-tag design">UI 设计稿</span>` : protoSource ? `<span class="ui-src-tag proto">原型预览</span>` : ""}
        <span class="ui-stage-note">${esc(page.note || "")}</span>
        ${canFrame ? `<button class="btn-sm ui-leader-toggle ${U.leaderLines ? "active" : ""}" id="uiLeaderToggle" type="button"
          title="牵引线：悬停设计稿里的元素，查看它的具体 CSS">${icon("ruler", 14)} 牵引线</button>` : ""}
        ${canFrame ? `<button class="btn-sm" id="uiAuditBtn" type="button" title="本地审查当前页面：对比度 / ARIA / 溢出 / 点击区 / 固定宽度">${icon("scan-line", 14)} UI 审查</button>` : ""}
        ${canFrame ? `<button class="btn-sm" id="uiDesignCheckBtn" type="button" title="按设计规范预设检查字号 / 间距 / 颜色 / 动效">${icon("ruler", 14)} 设计检查</button>` : ""}
        ${canFrame ? `<button class="btn-sm btn-review" id="uiStageReviewBtn" type="button" title="对当前页做验收审查：分项评分 / 反模板化 / 逐条定位 / 回灌修复">${icon("clipboard-check", 14)} 验收审查</button>` : ""}
        <button class="btn-sm" id="uiRedesignPage">${page.design ? "重绘本页" : "生成本页设计"}</button>
        <button class="btn btn-primary btn-sm" id="uiPageReplicate" title="把这一页 UI 复刻成项目源码" ${U.pageWorking || U.replicating || U.analyzing || U.designing ? "disabled" : ""}>${icon("zap", 13)} 复刻此页</button>
      </div>
      <div class="ui-stage-img ${canFrame ? "has-frame" : ""}" data-page="${esc(page.name)}">${
        img
          ? `<img src="${img}" alt="${esc(page.name)}">`
          : canFrame
            ? `<iframe class="ui-stage-frame" id="uiStageFrame" data-page="${esc(page.name)}"
                 sandbox="allow-scripts allow-forms allow-popups allow-modals" title="${esc(page.name)}"></iframe>
               <div class="ui-stage-frame-tip">${esc(frameTip)}</div>`
            : `<div class="ui-stage-ph"><span>${icon("image", 34)}</span><p>这一页还没有预览图</p><small>可在下方指令框粘贴截图给 Claude 参考</small></div>`
      }</div>
      <div class="ui-audit-host" id="uiStageAuditHost"></div>
      <div class="design-check-host" id="uiDesignCheckHost"></div>
    </div>`;
}

function uiPagePastes(cur, name) {
  return (cur.pagePastes && cur.pagePastes[name]) || [];
}

function renderUIPasteStrip(cur, page) {
  const host = document.getElementById("uiPasteStrip");
  if (!host || !page) return;
  const pageName = page.name;
  const syncModifyBtn = () => {
    const modify = document.getElementById("uiPageModify");
    if (modify) {
      modify.disabled =
        cur.pageWorking || cur.replicating || cur.analyzing || cur.designing ||
        (!String(cur.pageInstruction || "").trim() && !uiPagePastes(cur, pageName).length);
    }
  };
  renderAttachStrip(host, uiPagePastes(cur, pageName), () => {
    renderUIPasteStrip(cur, cur.pages[cur.activePage] || page);
    syncModifyBtn();
  });
  syncModifyBtn();
}

function uiComposerHtml(page, img, cur, working, protoSource) {
  if (!page) return "";
  const designPage = !img && page.design;
  const protoPage = !img && !designPage && (page.route || page.target || protoSource);
  const pastes = uiPagePastes(cur, page.name);
  const noInstruction = !String(cur.pageInstruction || "").trim() && !pastes.length;
  return `
    <div class="ui-composer">
      <div class="ui-composer-attach" data-page="${esc(page.name)}">
        ${img ? `<img src="${img}" alt="">` : `<span class="ui-ca-ph">${designPage || protoPage ? icon("layout-template", 16) : icon("image", 16)}</span>`}
        <span class="ui-ca-name">${esc(page.name)}</span>
        ${designPage ? `<span class="ui-ca-hint design">UI 设计稿</span>` : protoPage ? `<span class="ui-ca-hint">原型页</span>` : ""}
      </div>
      <div class="paste-strip" id="uiPasteStrip" hidden></div>
      <div class="ui-preset-row">
        <span class="peb-preset-label">${icon("palette", 13)} 设计规范预设</span>
        <select id="uiPresetSel" data-preset-select>${presetOptionsHtml(cur.presetId)}</select>
        <button class="btn-sm" id="uiPresetNew" type="button">＋ 自定义预设</button>
      </div>
      <textarea id="uiPageInput" class="ui-composer-input" rows="2"
        placeholder="这一页 UI 要怎么改？只修改设计稿；要落成源码点「复刻此页」">${esc(cur.pageInstruction || "")}</textarea>
      <div class="ui-composer-actions">
        <button class="btn-sm" id="uiPageModify" title="只修改 UI 设计稿，不改项目源码；源码由「复刻此页 / 一键复刻」更新"
          ${noInstruction || working ? "disabled" : ""}>${icon("send", 13)} 修改设计稿</button>
      </div>
    </div>`;
}

/** 图片是二进制，不走渲染模板：按需从后端读成 data URL，再填到对应 <img>。 */
const uiImgPending = new Set();
function hydratePageImages(container, path, cur) {
  (cur.pages || []).forEach((p, i) => {
    if (!p.image || cur.pageImages[p.name]) return;
    const key = `${path}|${p.name}|${p.image}`;
    if (uiImgPending.has(key)) return;
    uiImgPending.add(key);
    invoke("ui_page_image", { project: path, index: i })
      .then((url) => {
        cur.pageImages[p.name] = url;
        if (S.active?.path === path && S.tab === "ui" && cur === U) {
          setPageImageDom(container, p.name, url);
        }
      })
      .catch(() => {})
      .finally(() => uiImgPending.delete(key));
  });
}

/** 原型页没有静态图：把 `prototype/index.html` 塞进 iframe，再追加该页的 hash 路由。 */
function protoRouteHash(route) {
  const r = String(route || "").trim();
  if (!r) return "";
  if (r.startsWith("#")) return r;
  if (r.startsWith("/")) return `#${r}`;
  return `#/${r.replace(/^#?\/+/, "")}`;
}

/** 只允许 CSS 选择器：注入一小段点击脚本，让 iframe 自己切到这一页。 */
function injectPrototypeTarget(html, target) {
  const sel = String(target || "").trim();
  if (!sel) return html;
  const lit = JSON.stringify(sel).replace(/</g, "\\u003c");
  const script = `<script>(function(){function go(){try{var el=document.querySelector(${lit});if(el)el.click();}catch(e){}}` +
    `if(document.readyState==="loading"){document.addEventListener("DOMContentLoaded",function(){setTimeout(go,80);setTimeout(go,500);});}` +
    `else{setTimeout(go,80);setTimeout(go,500);}})();<\/script>`;
  return /<\/body\s*>/i.test(html)
    ? html.replace(/<\/body\s*>/i, () => script + "</body>")
    : html + script;
}

/** iframe 内注入两段增强脚本（sandbox 没有 allow-same-origin，父页面拿不到 contentDocument）：
 *  1) 设计稿放大适配：把 .device 画布按可用区域等比放大（最高 1.35×），固定画布再用 body zoom 放大；
 *  2) 牵引线：开启后悬停元素，用引线连到 CSS 面板，展示该元素的具体样式。
 *  开关通过 postMessage({type:"forge-leader", on}) 实时切换。 */
function injectStageEnhancements(html, opts = {}) {
  const design = !!opts.design;
  const leaderOn = !!opts.leaderOn;
  const proto = !!opts.proto;
  const protoPage = String(opts.page || "").trim();
  const initialPageJson = JSON.stringify(protoPage).replace(/</g, "\\u003c");
  const script = `<script>(function(){
var IS_DESIGN = ${design ? "true" : "false"};
var LEADER_ON = ${leaderOn ? "true" : "false"};
var PROTO_BRIDGE = ${proto ? "true" : "false"};
var INITIAL_PAGE = ${initialPageJson};
function fitDesign(){
  if (!IS_DESIGN) return;
  var dev = document.querySelector('.device');
  var wrap = document.querySelector('.device-wrap');
  if (dev && wrap) {
    var bw = dev.offsetWidth || 390, bh = dev.offsetHeight || 844;
    var s = Math.min((window.innerWidth - 24) / bw, (window.innerHeight - 40) / bh, 1.35);
    if (!(s > 0)) s = 1;
    dev.style.transformOrigin = 'top left';
    dev.style.transform = 'scale(' + s + ')';
    wrap.style.width = (bw * s) + 'px';
    wrap.style.height = (bh * s) + 'px';
    return;
  }
  var body = document.body;
  if (!body) return;
  body.style.zoom = '';
  var kids = Array.prototype.filter.call(body.children, function(el){
    if (/^(SCRIPT|STYLE|LINK|META|P|H1|H2)$/i.test(el.tagName)) return false;
    var r = el.getBoundingClientRect();
    return r.width >= 240 && r.width <= 760 && r.height >= 300;
  });
  kids.sort(function(a, b){ return b.offsetWidth * b.offsetHeight - a.offsetWidth * a.offsetHeight; });
  var shell = kids[0];
  if (!shell) return;
  var bw = shell.offsetWidth, bh = shell.offsetHeight;
  if (!bw || !bh) return;
  var z = Math.min((window.innerWidth - 16) / bw, (window.innerHeight - 20) / bh, 1.4);
  if (z > 1.02) {
    body.style.zoom = z;
    body.style.minHeight = '0';
    body.style.paddingTop = '8px';
    body.style.paddingBottom = '8px';
    var note = body.querySelector('.canvas-note');
    if (note) note.style.display = 'none';
  }
}
window.addEventListener('resize', function(){ setTimeout(fitDesign, 0); });
if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', fitDesign); else fitDesign();
(function(){
  var host, line, dot, box, panel, last = null;
  var NS = 'http://www.w3.org/2000/svg';
  function ensure(){
    if (host) return;
    host = document.createElement('div');
    host.setAttribute('data-forge-leader', '1');
    host.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483647;display:none;font-family:-apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif;';
    var svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('width', '100%'); svg.setAttribute('height', '100%');
    svg.style.cssText = 'position:absolute;inset:0;overflow:visible;';
    line = document.createElementNS(NS, 'line');
    line.setAttribute('stroke', '#5b8cff'); line.setAttribute('stroke-width', '1.5'); line.setAttribute('stroke-dasharray', '4 3');
    dot = document.createElementNS(NS, 'circle'); dot.setAttribute('r', '3.5'); dot.setAttribute('fill', '#5b8cff');
    svg.appendChild(line); svg.appendChild(dot);
    box = document.createElement('div');
    box.style.cssText = 'position:absolute;border:1.5px solid #5b8cff;background:rgba(91,140,255,.12);border-radius:2px;box-sizing:border-box;';
    panel = document.createElement('div');
    panel.style.cssText = 'position:absolute;max-width:320px;background:#0f172a;color:#e6edf7;border:1px solid #5b8cff;border-radius:8px;padding:8px 10px;font-size:11px;line-height:1.55;box-shadow:0 8px 24px rgba(0,0,0,.35);white-space:pre-wrap;word-break:break-all;';
    host.appendChild(svg); host.appendChild(box); host.appendChild(panel);
    document.documentElement.appendChild(host);
  }
  function selectorOf(el){
    var tag = el.tagName.toLowerCase();
    var cls = typeof el.className === 'string' ? el.className.trim().split(/\\s+/).filter(Boolean).slice(0, 3).join('.') : '';
    return tag + (el.id ? '#' + el.id : '') + (cls ? '.' + cls : '');
  }
  function cssTextOf(el){
    var cs = getComputedStyle(el);
    var r = el.getBoundingClientRect();
    var out = ['元素: ' + selectorOf(el), '尺寸: ' + Math.round(r.width) + ' × ' + Math.round(r.height)];
    var keys = ['display','position','width','height','padding','margin','font-family','font-size','font-weight','line-height','letter-spacing','color','background-color','background-image','border','border-radius','box-shadow','opacity','flex-direction','gap','justify-content','align-items','grid-template-columns'];
    for (var i = 0; i < keys.length; i++) {
      var v = cs.getPropertyValue(keys[i]);
      if (v && v !== 'none' && v !== 'normal' && v !== '0px' && v !== 'auto' && v !== 'rgba(0, 0, 0, 0)') {
        out.push(keys[i] + ': ' + v);
      }
    }
    return out.join('\\n');
  }
  function hide(){ if (host) host.style.display = 'none'; }
  function paint(el){
    if (!el || el.nodeType !== 1 || el.closest('[data-forge-leader]') || el === document.documentElement || el === document.body) return;
    var r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return;
    ensure();
    host.style.display = 'block';
    box.style.left = r.left + 'px'; box.style.top = r.top + 'px';
    box.style.width = r.width + 'px'; box.style.height = r.height + 'px';
    panel.textContent = cssTextOf(el);
    var pw = panel.offsetWidth || 260, ph = panel.offsetHeight || 120;
    var vw = window.innerWidth, vh = window.innerHeight;
    var px = r.right + 16;
    if (px + pw > vw - 8) px = r.left - pw - 16;
    if (px < 8) px = Math.max(8, Math.min(vw - pw - 8, r.right + 16));
    var py = Math.max(8, Math.min(vh - ph - 8, r.top));
    panel.style.left = px + 'px'; panel.style.top = py + 'px';
    var sx = px >= r.right ? r.right : px + pw <= r.left ? r.left : r.left + r.width / 2;
    var sy = r.top + Math.min(r.height / 2, 18);
    var ex = px >= r.right ? px : px + pw <= r.left ? px + pw : px + pw / 2;
    var ey = py + Math.min(ph / 2, 22);
    line.setAttribute('x1', sx); line.setAttribute('y1', sy);
    line.setAttribute('x2', ex); line.setAttribute('y2', ey);
    dot.setAttribute('cx', sx); dot.setAttribute('cy', sy);
  }
  document.addEventListener('mouseover', function(e){
    if (!LEADER_ON) return;
    last = e.target;
    paint(last);
  }, true);
  document.addEventListener('mousemove', function(e){
    if (!LEADER_ON) return;
    if (e.target !== last) { last = e.target; paint(last); }
  }, true);
  document.addEventListener('mouseleave', hide);
  window.addEventListener('message', function(e){
    if (!e.data || e.data.type !== 'forge-leader') return;
    LEADER_ON = !!e.data.on;
    if (!LEADER_ON) hide();
  });
  window.addEventListener('blur', hide);
})();
if (PROTO_BRIDGE) {
  // ---- 元素吸附 / 高亮 / 点选：标签钉强绑定预览里的元素，说明不强绑定 ----
  var anchorHost = null, anchorBox = null;
  var PICKING = false;
  function ensureAnchorHost(){
    if (anchorHost) return;
    anchorHost = document.createElement('div');
    anchorHost.setAttribute('data-forge-anchor-hl', '1');
    anchorHost.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483646;display:none;';
    anchorBox = document.createElement('div');
    anchorBox.style.cssText = 'position:absolute;border:2px solid #f97316;background:rgba(249,115,22,.14);border-radius:6px;box-sizing:border-box;box-shadow:0 0 0 3px rgba(249,115,22,.18);';
    anchorHost.appendChild(anchorBox);
    document.documentElement.appendChild(anchorHost);
  }
  function hideProtoHighlight(){
    if (anchorHost) anchorHost.style.display = 'none';
  }
  function showProtoHighlight(hit){
    if (!hit || !hit.rect) { hideProtoHighlight(); return; }
    ensureAnchorHost();
    var vw = window.innerWidth || 1, vh = window.innerHeight || 1;
    anchorHost.style.display = 'block';
    anchorBox.style.left = (Math.max(0, Math.min(1, hit.rect.x)) * vw) + 'px';
    anchorBox.style.top = (Math.max(0, Math.min(1, hit.rect.y)) * vh) + 'px';
    anchorBox.style.width = (Math.max(0, Math.min(1, hit.rect.w)) * vw) + 'px';
    anchorBox.style.height = (Math.max(0, Math.min(1, hit.rect.h)) * vh) + 'px';
  }
  function protoActiveRoot(){
    var f = document.querySelector('.frame.on:not(.ov)');
    if (!f) f = document.querySelector('.frame.on');
    return f || null;
  }
  function protoIsPageBackground(el){
    if (!el || el.nodeType !== 1) return true;
    if (el === document.body || el === document.documentElement) return true;
    if (el.closest && el.closest('[data-forge-leader],[data-forge-anchor-hl],[data-forge-chrome],.bar,.backdrop')) return true;
    if (el.classList && el.classList.contains('frame')) return true;
    var root = protoActiveRoot();
    if (root && (el === root || !root.contains(el))) return true;
    var tag = el.tagName.toUpperCase();
    var interactive = /^(BUTTON|A|INPUT|TEXTAREA|SELECT|IMG|LABEL)$/.test(tag) || el.hasAttribute('data-go') || el.hasAttribute('onclick') || el.getAttribute('role');
    var clsTokens = typeof el.className === 'string' ? el.className.trim().toLowerCase().split(/\\s+/) : [];
    if (!interactive && clsTokens.length) {
      var bgTokens = { bg: 1, background: 1, backdrop: 1, scrim: 1, canvas: 1, stage: 1, screen: 1, wrapper: 1, viewport: 1, shell: 1, device: 1, phone: 1, frame: 1, overlay: 1, mask: 1, app: 1, page: 1, ph: 1, mobile: 1 };
      for (var ci = 0; ci < clsTokens.length; ci++) {
        var tok = clsTokens[ci];
        if (bgTokens[tok] || tok.indexOf('bg-') === 0) return true;
      }
    }
    var r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return true;
    // 页面根容器 / 大块背景：覆盖可视内容区大部分、且只是结构包裹层，不算项目元素
    var host = root || document.body;
    var hr = host ? host.getBoundingClientRect() : null;
    var refW = hr && hr.width > 0 ? hr.width : (window.innerWidth || 1);
    var refH = hr && hr.height > 0 ? hr.height : (window.innerHeight || 1);
    if (!interactive && el.children && el.children.length > 0) {
      var left = hr ? hr.left : 0, top = hr ? hr.top : 0;
      var right = hr ? hr.right : refW, bottom = hr ? hr.bottom : refH;
      var cov = (Math.max(0, Math.min(r.right, right) - Math.max(r.left, left)) *
                 Math.max(0, Math.min(r.bottom, bottom) - Math.max(r.top, top))) / Math.max(1, refW * refH);
      if (cov >= 0.82) {
        var ownText = false;
        for (var i = 0; i < el.childNodes.length; i++) {
          var n = el.childNodes[i];
          if (n.nodeType === 3 && String(n.textContent || '').trim()) { ownText = true; break; }
        }
        if (!ownText) return true;
      }
    }
    return false;
  }
  function protoLooksLikeElement(el){
    if (!el || el.nodeType !== 1) return false;
    if (protoIsPageBackground(el)) return false;
    var tag = el.tagName.toUpperCase();
    if (/^(BUTTON|A|INPUT|TEXTAREA|SELECT|IMG|SVG|LABEL|SUMMARY|LI|H1|H2|H3|H4|H5|H6|P|SPAN|STRONG|EM|TD|TH)$/.test(tag)) return true;
    if (el.hasAttribute('data-go') || el.hasAttribute('onclick') || el.getAttribute('role')) return true;
    if (el.classList && /(card|item|cell|row|btn|button|tab|chip|tag|list|product|goods|entry|tile|block|box|panel|hero|banner|cover|thumb|field|form|group|nav|title|subtitle|price|avatar|icon)/i.test(String(el.className || ''))) return true;
    if (el.children && el.children.length === 0 && String(el.textContent || '').trim()) return true;
    for (var i = 0; i < (el.childNodes || []).length; i++) {
      var n = el.childNodes[i];
      if (n.nodeType === 3 && String(n.textContent || '').trim()) return true;
    }
    return false;
  }
  function protoElementAt(px, py){
    var raw = document.elementFromPoint(px, py);
    if (!raw) return null;
    var root = protoActiveRoot();
    if (root && (raw === root || !root.contains(raw))) return null;
    var el = raw;
    while (el && el !== document.body && el !== document.documentElement && el !== root) {
      if (protoLooksLikeElement(el)) return el;
      el = el.parentElement;
    }
    return null;
  }
  function protoSelectorOf(el){
    if (!el || el.nodeType !== 1) return '';
    if (el.id) return '#' + String(el.id).replace(/[^a-zA-Z0-9_-]/g, '_');
    var parts = [], cur = el, guard = 0;
    while (cur && cur.nodeType === 1 && cur !== document.body && guard++ < 8) {
      var tag = cur.tagName.toLowerCase();
      if (cur.id) { parts.unshift('#' + cur.id); break; }
      var classes = typeof cur.className === 'string'
        ? cur.className.trim().split(/\\s+/).filter(function(c){ return c && !/^forge/.test(c); }).slice(0, 2)
        : [];
      var part = tag + (classes.length ? '.' + classes.join('.') : '');
      var parent = cur.parentElement;
      if (parent) {
        var sibs = Array.prototype.filter.call(parent.children, function(x){ return x.tagName === cur.tagName; });
        if (sibs.length > 1) part += ':nth-of-type(' + (sibs.indexOf(cur) + 1) + ')';
      }
      parts.unshift(part);
      if (cur.classList && cur.classList.contains('frame')) break;
      cur = cur.parentElement;
    }
    return parts.join(' > ');
  }
  function protoLabelText(el){
    var label = String(
      el.getAttribute('aria-label') || el.getAttribute('title') || el.getAttribute('placeholder') ||
      el.getAttribute('alt') || el.textContent || ''
    ).replace(/\\s+/g, ' ').trim();
    return label || el.tagName.toLowerCase();
  }
  function protoHitInfo(el){
    if (!el) return null;
    var r = el.getBoundingClientRect();
    var vw = window.innerWidth || 1, vh = window.innerHeight || 1;
    if (r.width < 2 || r.height < 2) return null;
    var label = protoLabelText(el);
    return {
      x: Math.max(0, Math.min(1, (r.left + r.width / 2) / vw)),
      y: Math.max(0.035, Math.min(1, r.top / vh)),
      rect: { x: r.left / vw, y: r.top / vh, w: r.width / vw, h: r.height / vh },
      selector: protoSelectorOf(el),
      label: label.slice(0, 60),
      tag: el.tagName.toLowerCase()
    };
  }
  function protoFindTagElement(item){
    var root = protoActiveRoot() || document.body;
    if (!root) return null;
    var sel = String(item.selector || '').trim();
    if (sel) {
      try {
        var matched = root.querySelectorAll(sel);
        for (var i = 0; i < matched.length; i++) {
          if (protoLooksLikeElement(matched[i])) return matched[i];
        }
      } catch (err) { /* 非法选择器时退回按文案匹配 */ }
    }
    var rawText = String(item.label || '') + ' ' + String(item.text || '');
    var phrases = [];
    var qre = /[「“"'‘]([^」”"'’]{1,40})[」”"'’]/g;
    var m;
    while ((m = qre.exec(rawText))) {
      var q = String(m[1] || '').trim();
      if (q) phrases.push(q);
    }
    if (item.label) {
      var l = String(item.label).replace(/^(点击|单击|双击|输入|选择|滑动|长按|拖动|右键)/, '').trim();
      if (l && l.length >= 2) phrases.push(l);
    }
    var seen = {};
    phrases = phrases.filter(function(x){ if (!x || seen[x]) return false; seen[x] = 1; return true; });
    phrases.sort(function(a, b){ return b.length - a.length; });
    for (var p = 0; p < phrases.length; p++) {
      var needle = phrases[p].toLowerCase();
      var nodes = root.querySelectorAll('*');
      var best = null, bestScore = Infinity;
      for (var j = 0; j < nodes.length; j++) {
        var el = nodes[j];
        if (!protoLooksLikeElement(el)) continue;
        var txt = protoLabelText(el).toLowerCase();
        if (!txt) continue;
        var exact = txt === needle;
        if (!exact && txt.indexOf(needle) < 0) continue;
        var r = el.getBoundingClientRect();
        if (r.width < 4 || r.height < 4) continue;
        var cs = window.getComputedStyle ? getComputedStyle(el) : null;
        if (cs && (cs.display === 'none' || cs.visibility === 'hidden' || cs.opacity === '0')) continue;
        var score = (exact ? 0 : 1000) + Math.sqrt(Math.max(0, r.width * r.height)) / Math.max(1, Math.max(window.innerWidth, window.innerHeight)) * 2;
        if (score < bestScore) { bestScore = score; best = el; }
      }
      if (best) return best;
    }
    return null;
  }
  function protoNearestHit(px, py){
    var direct = protoElementAt(px, py);
    if (direct) return protoHitInfo(direct);
    var root = protoActiveRoot();
    if (root) {
      var raw = document.elementFromPoint(px, py);
      if (!raw || raw === root || !root.contains(raw)) return null;
    }
    var host = root || document.body;
    var nodes = host ? host.querySelectorAll('*') : [];
    var vw = window.innerWidth || 1, vh = window.innerHeight || 1;
    var best = null, bestScore = Infinity;
    for (var i = 0; i < nodes.length; i++) {
      var el = nodes[i];
      if (!protoLooksLikeElement(el)) continue;
      var r = el.getBoundingClientRect();
      if (r.width < 6 || r.height < 6) continue;
      if (r.right < 0 || r.left > vw || r.bottom < 0 || r.top > vh) continue;
      var cs = window.getComputedStyle ? getComputedStyle(el) : null;
      if (cs && (cs.display === 'none' || cs.visibility === 'hidden' || cs.opacity === '0')) continue;
      var dx = px < r.left ? r.left - px : px > r.right ? px - r.right : 0;
      var dy = py < r.top ? r.top - py : py > r.bottom ? py - r.bottom : 0;
      var dist = Math.sqrt(dx * dx + dy * dy);
      // 背景不算项目内容：离元素太远不吸附
      if (dist > 36) continue;
      // 越远越差；同等距离时优先面积更小、更贴近具体控件的元素
      var score = dist + Math.sqrt(Math.max(0, r.width * r.height)) / Math.max(vw, vh) * 2;
      if (score < bestScore) { bestScore = score; best = el; }
    }
    return protoHitInfo(best);
  }
  function setProtoPicking(on){
    PICKING = !!on;
    document.documentElement.style.cursor = PICKING ? 'crosshair' : '';
    if (!PICKING) hideProtoHighlight();
  }

  // 原型标注：iframe 内右键压掉默认菜单；元素上带吸附信息，空白处只有说明可选
  document.addEventListener('contextmenu', function(e){
    e.preventDefault();
    var vw = window.innerWidth || 1, vh = window.innerHeight || 1;
    var hitEl = protoElementAt(e.clientX, e.clientY);
    var hit = hitEl ? protoHitInfo(hitEl) : null;
    if (hit) showProtoHighlight(hit); else hideProtoHighlight();
    try {
      window.parent.postMessage({
        type: 'forge-proto-context',
        x: Math.max(0, Math.min(1, e.clientX / vw)),
        y: Math.max(0, Math.min(1, e.clientY / vh)),
        hit: hit
      }, '*');
    } catch (err) { /* 沙箱里 postMessage 失败就当没点 */ }
  }, true);

  // 页面归属：上报当前页面，并支持父页面在逐页生成时把预览切到对应页面
  var lastPagePosted = null;
  var pageNotifyTimer = 0;
  function pageNameOf(el){
    return el ? String(el.getAttribute('data-page') || '').trim() : '';
  }
  function pageFrames(){
    return Array.prototype.slice.call(document.querySelectorAll('.frame[data-page]'));
  }
  function currentProtoPage(){
    var fs = pageFrames(), i;
    for (i = 0; i < fs.length; i++) {
      if (fs[i].classList.contains('on') && !fs[i].classList.contains('ov')) return pageNameOf(fs[i]);
    }
    for (i = 0; i < fs.length; i++) {
      if (fs[i].classList.contains('on')) return pageNameOf(fs[i]);
    }
    if (!fs.length) {
      var nodes = Array.prototype.slice.call(document.querySelectorAll('[data-page]'));
      for (i = 0; i < nodes.length; i++) {
        var el = nodes[i];
        if (el === document.body || el === document.documentElement) continue;
        var r = el.getBoundingClientRect ? el.getBoundingClientRect() : null;
        if (!r || r.width < 40 || r.height < 40) continue;
        var cs = window.getComputedStyle ? getComputedStyle(el) : null;
        if (cs && (cs.display === 'none' || cs.visibility === 'hidden' || cs.opacity === '0')) continue;
        return pageNameOf(el);
      }
    }
    return '';
  }
  function clickBarTab(idx){
    var tabs = Array.prototype.slice.call(document.querySelectorAll('.bar [data-p]'));
    for (var i = 0; i < tabs.length; i++) {
      if (Number(tabs[i].getAttribute('data-p')) === idx) { tabs[i].click(); return true; }
    }
    return false;
  }
  function switchProtoPage(name){
    name = String(name || '').trim();
    if (!name) return false;
    var fs = pageFrames(), idx = -1, i;
    for (i = 0; i < fs.length; i++) {
      if (pageNameOf(fs[i]) === name) { idx = i; break; }
    }
    if (idx >= 0) {
      if (clickBarTab(idx)) return true;
      var named = document.querySelector('.bar [data-p="' + name.replace(/"/g, '') + '"]');
      if (named) { named.click(); return true; }
      // 有些原型用 data-page 直接做切页按钮
      var btns = Array.prototype.slice.call(document.querySelectorAll('.bar button, .bar [role="tab"]'));
      for (i = 0; i < btns.length; i++) {
        if (String(btns[i].getAttribute('data-page') || '').trim() === name) { btns[i].click(); return true; }
      }
    }
    var cands = Array.prototype.slice.call(document.querySelectorAll('.bar button, .bar [role="tab"], nav button, [data-forge-chrome] button, .tabs button, .tabbar button, .tabbar div'));
    for (i = 0; i < cands.length; i++) {
      if (String(cands[i].textContent || '').trim() === name) { cands[i].click(); return true; }
    }
    return false;
  }
  function postProtoPage(){
    pageNotifyTimer = 0;
    var p = currentProtoPage();
    if (p === lastPagePosted) return;
    lastPagePosted = p;
    try { window.parent.postMessage({ type: 'forge-proto-page', page: p }, '*'); } catch (err) {}
  }
  function scheduleProtoPage(){
    if (pageNotifyTimer) return;
    pageNotifyTimer = setTimeout(postProtoPage, 40);
  }
  window.addEventListener('message', function(e){
    var d = e.data;
    if (!d || !d.type) return;
    if (d.type === 'forge-proto-goto') {
      var want = String(d.page || '').trim();
      if (!want) return;
      var tries = 0;
      (function attempt(){
        if (switchProtoPage(want)) {
          postProtoPage();
          setTimeout(scheduleProtoPage, 120);
          setTimeout(scheduleProtoPage, 360);
          return;
        }
        if (tries++ < 6) setTimeout(attempt, 80);
      })();
      return;
    }
    if (d.type === 'forge-proto-hittest') {
      var vw = window.innerWidth || 1, vh = window.innerHeight || 1;
      var hit = protoNearestHit((Number(d.x) || 0) * vw, (Number(d.y) || 0) * vh);
      if (hit) showProtoHighlight(hit); else hideProtoHighlight();
      try { window.parent.postMessage({ type: 'forge-proto-hittest-result', id: d.id, hit: hit }, '*'); } catch (err) {}
      return;
    }
    if (d.type === 'forge-proto-highlight') {
      if (d.hit) showProtoHighlight(d.hit); else hideProtoHighlight();
      return;
    }
    if (d.type === 'forge-proto-pick') {
      setProtoPicking(!!d.on);
      return;
    }
    if (d.type === 'forge-proto-resolve-tags') {
      var items = Array.isArray(d.items) ? d.items : [];
      var hits = {};
      // 模拟用户一个个点选元素：只认当前页内容区里的具体元素，背景 / 根容器直接判空
      for (var ri = 0; ri < items.length; ri++) {
        var item = items[ri] || {};
        var targetEl = protoFindTagElement(item);
        hits[String(item.id)] = targetEl ? protoHitInfo(targetEl) : null;
      }
      try {
        window.parent.postMessage({ type: 'forge-proto-resolve-tags-result', id: d.id, hits: hits }, '*');
      } catch (err) {}
      return;
    }
  });
  document.addEventListener('mousemove', function(e){
    if (!PICKING) return;
    var el = protoElementAt(e.clientX, e.clientY);
    var hit = el ? protoHitInfo(el) : null;
    if (hit) showProtoHighlight(hit); else hideProtoHighlight();
  }, true);
  document.addEventListener('keydown', function(e){
    if (PICKING && e.key === 'Escape') {
      e.preventDefault();
      setProtoPicking(false);
      try { window.parent.postMessage({ type: 'forge-proto-pick-cancel' }, '*'); } catch (err) {}
    }
  }, true);
  document.addEventListener('click', function(e){
    if (PICKING) {
      e.preventDefault();
      e.stopPropagation();
      var el = protoElementAt(e.clientX, e.clientY);
      if (!el) return;
      var hit = protoHitInfo(el);
      if (hit) showProtoHighlight(hit);
      setProtoPicking(false);
      try { window.parent.postMessage({ type: 'forge-proto-pick-result', hit: hit }, '*'); } catch (err) {}
      return;
    }
    scheduleProtoPage();
    setTimeout(scheduleProtoPage, 120);
  }, true);
  window.addEventListener('hashchange', scheduleProtoPage);
  window.addEventListener('popstate', scheduleProtoPage);
  try {
    var protoObserver = new MutationObserver(function(){ scheduleProtoPage(); });
    protoObserver.observe(document.documentElement, {
      subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'style', 'hidden']
    });
  } catch (err) {}
  function bootProtoPage(){
    if (INITIAL_PAGE && switchProtoPage(INITIAL_PAGE)) {
      // 等原型自身脚本完成切页后统一上报
    }
    setTimeout(scheduleProtoPage, 0);
    setTimeout(scheduleProtoPage, 180);
    setTimeout(scheduleProtoPage, 500);
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', bootProtoPage);
  } else {
    bootProtoPage();
  }
}
})();<\/script>`;
  const enhanced = /<\/body\s*>/i.test(html)
    ? html.replace(/<\/body\s*>/i, () => script + "</body>")
    : html + script;
  // 同时注入本地 UI 审查脚本（只在父页面发 postMessage 时才扫描 DOM）
  return withUiAudit(enhanced);
}

const uiProtoLoads = new Map();
function loadProtoHtml(path, cur) {
  if (cur.protoHtml) return Promise.resolve(cur.protoHtml);
  if (!uiProtoLoads.has(path)) {
    const p = invoke("read_prototype_html", { project: path })
      .then((html) => {
        cur.protoHtml = html;
        return html;
      })
      .finally(() => uiProtoLoads.delete(path));
    uiProtoLoads.set(path, p);
  }
  return uiProtoLoads.get(path);
}

const uiDesignLoads = new Map();
function loadDesignHtml(path, cur, page) {
  const cached = cur.pageDesigns[page.name];
  if (cached && cached.rel === page.design) return Promise.resolve(cached.html);
  const idx = (cur.pages || []).findIndex((p) => p.name === page.name);
  const key = `${path}|${page.name}|${page.design}`;
  if (!uiDesignLoads.has(key)) {
    const p = invoke("ui_page_design", { project: path, index: idx })
      .then((html) => {
        cur.pageDesigns[page.name] = { rel: page.design, html };
        return html;
      })
      .finally(() => uiDesignLoads.delete(key));
    uiDesignLoads.set(key, p);
  }
  return uiDesignLoads.get(key);
}

function hydratePrototypeFrame(container, path, cur, page, protoSource) {
  if (!page || page.image) return;
  if (!page.design && !page.route && !page.target && !protoSource) return;
  const frame = container.querySelector(".ui-stage-frame");
  if (!frame) return;
  const apply = (html, isDesign) => {
    if (S.active?.path !== path || S.tab !== "ui" || cur !== U) return;
    // 加载期间可能已经切到别的页：只把结果填回它自己那一页
    if (cur.pages[cur.activePage]?.name !== page.name) return;
    const live = container.querySelector(".ui-stage-frame");
    if (!live) return;
    let doc = isDesign ? html : (page.target ? injectPrototypeTarget(html, page.target) : html);
    doc = injectStageEnhancements(doc, { design: isDesign, leaderOn: !!cur.leaderLines });
    live.src = "data:text/html;charset=utf-8," + encodeURIComponent(doc) + (isDesign ? "" : protoRouteHash(page.route));
  };
  const load = page.design ? loadDesignHtml(path, cur, page).then((h) => apply(h, true)) : loadProtoHtml(path, cur).then((h) => apply(h, false));
  load.catch((e) => {
    // 设计稿坏了但还有原型可看：先回落原型，别让右侧直接变错误占位
    if (page.design && (page.route || page.target || protoSource)) {
      return loadProtoHtml(path, cur).then((h) => apply(h, false)).catch(() => showFrameError(e));
    }
    showFrameError(e);
  });
  function showFrameError(e) {
    if (cur.pages[cur.activePage]?.name !== page.name) return;
    const live = container.querySelector(".ui-stage-frame");
    if (live) live.replaceWith(Object.assign(document.createElement("div"), {
      className: "ui-stage-ph",
      innerHTML: `<span>${icon("triangle-alert", 28)}</span><p>${page.design ? "UI 设计稿" : "原型"}加载失败</p><small>${esc(String(e))}</small>`,
    }));
  }
}

/** 画廊缩略图也用原型 iframe 实时渲染：按页面尺寸缩放，只加载可见卡片。 */
function scaleProtoThumb(thumb) {
  const frame = thumb.querySelector(".ui-gframe");
  const w = Number(thumb.dataset.w) || 390;
  const avail = thumb.clientWidth;
  if (!frame || !w || !avail) return;
  frame.style.width = `${w}px`;
  frame.style.height = `${Number(thumb.dataset.h) || 844}px`;
  frame.style.transform = `scale(${avail / w})`;
}

function hydratePrototypeThumbs(container, path, cur) {
  const thumbs = [...container.querySelectorAll(".ui-gthumb-live")];
  if (!thumbs.length) return;
  thumbs.forEach((thumb) => {
    const page = (cur.pages || []).find((p) => p.name === thumb.dataset.page);
    const frame = thumb.querySelector(".ui-gframe");
    if (!page || !frame) return;
    const apply = (html, isDesign) => {
      if (!thumb.isConnected) return;
      const doc = isDesign ? html : (page.target ? injectPrototypeTarget(html, page.target) : html);
      frame.src = "data:text/html;charset=utf-8," + encodeURIComponent(doc) + (isDesign ? "" : protoRouteHash(page.route));
      requestAnimationFrame(() => scaleProtoThumb(thumb));
    };
    const load = page.design ? loadDesignHtml(path, cur, page).then((h) => apply(h, true)) : loadProtoHtml(path, cur).then((h) => apply(h, false));
    load.catch(() => {
      if (page.design && (page.route || page.target)) {
        return loadProtoHtml(path, cur).then((h) => apply(h, false)).catch(showThumbPlaceholder);
      }
      showThumbPlaceholder();
    });
    function showThumbPlaceholder() {
      if (thumb.isConnected) thumb.innerHTML = `<span class="ui-gph ui-gph-proto">${icon("layout-template", 22)}<small>${page.design ? "设计稿" : "原型页"}</small></span>`;
    }
  });
}

window.addEventListener("resize", () => {
  document.querySelectorAll(".ui-gthumb-live").forEach(scaleProtoThumb);
});

function setPageImageDom(container, name, url) {
  container.querySelectorAll(".ui-gthumb[data-page]").forEach((el) => {
    if (el.dataset.page === name) el.innerHTML = `<img src="${url}" alt="">`;
  });
  const stage = container.querySelector(".ui-stage-img[data-page]");
  if (stage && stage.dataset.page === name) {
    stage.innerHTML = `<img src="${url}" alt="${esc(name)}">`;
  }
  const attach = container.querySelector(".ui-composer-attach");
  if (attach && attach.dataset.page === name) {
    const ph = attach.querySelector(".ui-ca-ph");
    if (ph) {
      const img = document.createElement("img");
      img.src = url;
      img.alt = "";
      ph.replaceWith(img);
    }
  }
}

/** 右上角「分析报告」：整份分析文档放在弹窗里看，工作区不再常驻这块长文。 */
async function openUIReport(path, u) {
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal ui-report-modal" role="dialog" aria-label="设计稿分析报告">
      <div class="modal-head"><h2>设计稿分析报告</h2><button class="icon-btn" id="urClose">${icon("x", 16)}</button></div>
      <div class="modal-body"><div class="ui-analysis-text" id="uiReportText">正在读取分析文档…</div></div>
      <div class="modal-foot"><button class="btn btn-primary" id="urOk">关闭</button></div>
    </div>`;
  document.body.appendChild(overlay);
  const close = () => overlay.remove();
  document.getElementById("urClose").onclick = close;
  document.getElementById("urOk").onclick = close;
  overlay.addEventListener("click", (e) => { if (e.target === overlay) close(); });
  try {
    const text = await invoke("ui_read_analysis", { project: path });
    u.analysisText = text;
    const el = document.getElementById("uiReportText");
    // 分析报告是 Markdown：渲染标题 / 列表 / 代码块，并高亮 `==关键结论==`
    if (el) el.innerHTML = renderClueMarkdown(text || "（暂无分析内容）");
  } catch (e) {
    const el = document.getElementById("uiReportText");
    if (el) el.textContent = `读取分析失败: ${e}`;
  }
}

async function renderUIWork(container) {
  container = ensureViewContainer(container);
  const st = U.state || {};
  const kindMeta = UI_TYPES.find((t) => t.id === st.kind) || UI_TYPES.find((t) => t.id === U.kind) || UI_TYPES[2];
  const cur = U;
  const path = S.active.path;
  const pages = cur.pages || [];
  if (pages.length) {
    cur.activePage = Math.min(Math.max(0, cur.activePage || 0), pages.length - 1);
  }
  const page = pages[cur.activePage];
  const img = page ? cur.pageImages[page.name] : "";
  const working = cur.replicating || cur.pageWorking || cur.analyzing || cur.designing;
  const progressTitle = cur.designing
    ? "Claude 正在按 UI 规范重绘页面…"
    : cur.analyzing
    ? "Claude 正在分析原型并生成 UI 设计稿…"
    : cur.pageWorking
      ? cur.pageMode === "modify"
        ? `Claude 正在修改「${page?.name || ""}」…`
        : `Claude 正在复刻「${page?.name || ""}」…`
      : "Claude 正在把设计复刻进项目…";

  container.innerHTML = `
    <div class="ui-work">
      <div class="ui-bar">
        <div class="pb-info">
          <span class="pb-badge ${working ? "" : st.hasReplica ? "done" : ""}">${
            working
              ? (cur.analyzing || cur.designing ? '<span class="spinner"></span> 分析中' : "处理中")
              : st.hasReplica ? "已复刻" : "已分析"
          }</span>
          <span class="ui-kind-tag ${kindMeta.cls}">${esc(st.kindLabel || kindMeta.name)}</span>
          <span class="pb-src" title="${esc(st.link || "")}">${esc(st.link || "设计稿")}</span>
          <span class="pb-time">${esc(st.updatedAt || "")}</span>
        </div>
        <div class="pb-actions">
          <button class="btn-sm" id="uiOpenReport" title="查看完整设计稿分析报告">${icon("file-text", 14)} 分析报告</button>
          <button class="btn-sm btn-review" id="uiReviewBtn" title="本地验收审查：分项评分 / 反模板化 / 逐条定位 / 回灌修复">${icon("clipboard-check", 14)} 验收审查</button>
          ${st.hasReplica ? `<button class="btn-sm btn-preview" id="uiPreview">${icon("play", 14)} 查看页面</button>` : ""}
          <button class="btn-sm" id="uiReanalyze">重新上传</button>
          <button class="btn-sm" id="uiFromPrototype" title="重新整理原型页面清单" ${working ? "disabled" : ""}>${icon("layout-template", 14)} 原型转 UI</button>
          <button class="btn-sm" id="uiRedesign" title="按项目 UI 规范重绘静态设计稿" ${working ? "disabled" : ""}>
            ${cur.designing ? '<span class="spinner"></span> 生成中…' : `${icon("sparkles", 14)} 生成 UI 设计稿`}
          </button>
          <button class="btn btn-primary btn-sm" id="uiReplicate" title="把 UI 设计稿复刻成项目源码"
            ${working ? "disabled" : ""}>
            ${cur.replicating ? '<span class="spinner"></span> 复刻中…' : `${icon("zap", 14)} 一键复刻`}
          </button>
        </div>
      </div>
      <div class="ui-work-body">
        <div class="ui-pane ui-left-pane">
          ${working
            ? `<div class="ui-analyze-top">${uProgressHtml(progressTitle, cur)}</div>`
            : `${uiGalleryHtml()}${cur.error ? uiErrorHtml(cur.error) : ""}`}
          ${cur.pageError ? uiErrorHtml(cur.pageError) : ""}
          ${uiComposerHtml(page, img, cur, working, st.kind === "prototype")}
          <details class="ui-code-dock" ${working && (cur.writes || []).length ? "open" : ""}>
            <summary>本次改动 <span class="ui-code-count">${(cur.writes || []).length ? `${cur.writes.length} 个文件` : "等待写入"}</span></summary>
            <div class="ui-pane-head code-pane-head">
              <span class="cph-title" id="codeFileTitle">${cur.activeFile ? esc(cur.activeFile) : "代码写入"}</span>
              <span class="cph-badge" id="codeFileBadge">${cur.writes?.length ? `${cur.writes.length} 个文件` : "等待 Claude 写入"}</span>
            </div>
            <div class="code-typewriter" id="codeTypewriter"></div>
          </details>
        </div>
        <div class="ui-pane ui-right-pane">
          ${uiPageTabsHtml()}
          ${uiStageHtml(page, img, st.kind === "prototype")}
        </div>
      </div>
    </div>`;
  // 初次渲染时把已记录的写文件填进码字机（复刻进行中切回来也能看到）
  renderCodeTypewriter(cur);

  document.getElementById("uiReanalyze").onclick = async () => {
    try { await invoke("ui_clear", { project: path }); } catch (e) { /* 忽略：马上重新分析也会覆盖 */ }
    if (S.active?.path !== path) return;
    cur.kind = st.kind === "prototype" ? "" : st.kind || cur.kind;
    cur.link = "";
    cur.protoHtml = "";
    cur.view = "picker";
    cur.analysisText = "";
    cur.pages = [];
    cur.selected = null;
    cur.activePage = 0;
    cur.pageImages = {};
    cur.pageDesigns = {};
    cur.pageInstruction = "";
    cur.pagePastes = {};
    cur.pageError = "";
    resetUIProgress(cur);
    renderUI(container);
  };
  document.getElementById("uiReplicate").onclick = () => doUIReplicate(container);
  document.getElementById("uiFromPrototype")?.addEventListener("click", () => doPrototypeToUI(container));
  document.getElementById("uiRedesign")?.addEventListener("click", () => doUIRedesign(container));
  document.getElementById("uiPreview")?.addEventListener("click", openUIPreview);
  document.getElementById("uiOpenReport")?.addEventListener("click", () => openUIReport(path, cur));
  document.getElementById("uiReviewBtn")?.addEventListener("click", () => void openDesignReview(path, "ui", cur.presetId || defaultDesignPresetId()));

  // 页面画廊 / 右侧页面 tab：点一页只在原地切换右侧舞台 + 指令条，不重绘整个 UI 页
  container.querySelectorAll(".ui-gcard").forEach((b) => {
    b.onclick = () => {
      const i = Number(b.dataset.index);
      if (Number.isFinite(i)) switchUIPage(container, path, cur, i);
    };
  });
  container.querySelectorAll("[data-page-tab]").forEach((b) => {
    b.onclick = () => switchUIPage(container, path, cur, Number(b.dataset.pageTab));
  });
  bindUIPageControls(container, path, cur);

  hydratePageImages(container, path, cur);
  hydratePrototypeThumbs(container, path, cur);
  hydratePrototypeFrame(container, path, cur, page, st.kind === "prototype");
  renderAuditPanel(path);
  renderDesignCheckPanel(path, "ui");
}

/** 切换当前页：只替换右侧舞台和底部指令条，左侧画廊缩略图与本次改动面板保持不动。 */
function switchUIPage(container, path, cur, index) {
  const pages = cur.pages || [];
  if (!pages.length || index < 0 || index >= pages.length) return;
  cur.activePage = index;
  const page = pages[index];
  const img = cur.pageImages[page.name] || "";
  const protoSource = cur.state?.kind === "prototype";
  const working = cur.replicating || cur.pageWorking || cur.analyzing || cur.designing;
  container.querySelectorAll(".ui-gcard").forEach((b, i) => {
    b.classList.toggle("active", i === index);
  });
  container.querySelectorAll("[data-page-tab]").forEach((b, i) => {
    b.classList.toggle("active", i === index);
    b.setAttribute("aria-selected", i === index ? "true" : "false");
  });
  const stage = container.querySelector(".ui-stage");
  const composer = container.querySelector(".ui-composer");
  if (stage) stage.outerHTML = uiStageHtml(page, img, protoSource);
  if (composer) composer.outerHTML = uiComposerHtml(page, img, cur, working, protoSource);
  bindUIPageControls(container, path, cur);
  hydratePrototypeFrame(container, path, cur, page, protoSource);
  renderAuditPanel(path);
  renderDesignCheckPanel(path, "ui");
  const as = auditState(path);
  if (as.open && as.scope === "ui") {
    setTimeout(() => {
      if (S.active?.path === path && S.tab === "ui" && auditState(path).open) {
        runUiAudit(path, "uiStageFrame", "ui", page.name);
      }
    }, 450);
  }
}

/** 绑定当前页专属的按钮与指令框（切换页面后重新绑定一次）。 */
function bindUIPageControls(container, path, cur) {
  const working = cur.replicating || cur.pageWorking || cur.analyzing || cur.designing;
  document.getElementById("uiRedesignPage")?.addEventListener("click", () => doUIRedesign(container, cur.activePage));
  const leaderBtn = document.getElementById("uiLeaderToggle");
  if (leaderBtn) {
    leaderBtn.onclick = () => {
      setGlobalLeaderLines(!cur.leaderLines);
      cur.leaderLines = globalLeaderLines;
      leaderBtn.classList.toggle("active", cur.leaderLines);
      leaderBtn.title = cur.leaderLines
        ? "牵引线已开启：悬停设计稿元素查看 CSS，再点一次关闭"
        : "牵引线：悬停设计稿里的元素，查看它的具体 CSS";
      const frame = container.querySelector(".ui-stage-frame");
      try {
        frame?.contentWindow?.postMessage({ type: "forge-leader", on: cur.leaderLines }, "*");
      } catch (e) {
        /* iframe 还没加载完时忽略，切页重新加载会带上当前开关状态 */
      }
    };
  }

  const pageInput = document.getElementById("uiPageInput");
  renderUIPasteStrip(cur, cur.pages[cur.activePage]);
  if (pageInput) {
    pageInput.oninput = () => {
      cur.pageInstruction = pageInput.value;
      const modify = document.getElementById("uiPageModify");
      if (modify) {
        modify.disabled =
          working ||
          (!pageInput.value.trim() && !uiPagePastes(cur, cur.pages[cur.activePage]?.name || "").length);
      }
    };
    // 粘贴截图：和对话 tab / 原型对话框一样，存到 .forge/paste/ 后随指令交给 Claude Read
    pageInput.addEventListener("paste", async (e) => {
      const item = [...(e.clipboardData?.items || [])].find(
        (x) => x.kind === "file" && x.type.startsWith("image/")
      );
      if (!item) return;
      e.preventDefault();
      const file = item.getAsFile();
      const page = cur.pages[cur.activePage];
      if (!file || !page) return;
      const pageName = page.name;
      try {
        const saved = await savePastedImageFile(file, path);
        if (S.active?.path !== path) return;
        cur.pagePastes = cur.pagePastes || {};
        const list = (cur.pagePastes[pageName] = cur.pagePastes[pageName] || []);
        list.push(saved);
        if (cur.pages[cur.activePage]?.name === pageName && S.active?.path === path && S.tab === "ui") {
          renderUIPasteStrip(cur, page);
        }
        toast("截图已附加，提交后会交给 Claude 查看", "success");
      } catch (err) {
        toast(`截图保存失败: ${err}`, "error");
      }
    });
  }
  document.getElementById("uiPageReplicate")?.addEventListener("click", () => doUIPageTask(container, "replicate"));
  document.getElementById("uiPageModify")?.addEventListener("click", () => doUIPageTask(container, "modify"));
  document.getElementById("uiAuditBtn")?.addEventListener("click", () => {
    const page = cur.pages[cur.activePage];
    if (!page) return;
    toggleUiAudit(path, "uiStageFrame", "ui", page.name);
  });
  document.getElementById("uiDesignCheckBtn")?.addEventListener("click", () => {
    const page = cur.pages[cur.activePage];
    if (!page) return;
    void runUiDesignCheck(path, page.name);
  });
  document.getElementById("uiStageReviewBtn")?.addEventListener("click", () => {
    void openDesignReview(path, "ui", cur.presetId || defaultDesignPresetId());
  });
  const uiPresetSel = document.getElementById("uiPresetSel");
  if (uiPresetSel) {
    uiPresetSel.onchange = () => {
      cur.presetId = uiPresetSel.value;
      setDesignPresetId(cur.presetId);
      toast("已切换设计规范预设", "success");
    };
  }
  document.getElementById("uiPresetNew")?.addEventListener("click", () => {
    openCustomPresetModal((id) => {
      cur.presetId = id;
      setDesignPresetId(id);
      if (S.active?.path === path && S.tab === "ui") renderUIWork(container);
    });
  });
}

/** 生成 / 重绘 UI 设计稿：`index` 为空 = 全部页面。 */
async function doUIRedesign(container, index = null) {
  const path = S.active?.path;
  if (!path) return;
  const projectLabel = projectName(path);
  const u = uiState(path);
  if (u.analyzing || u.replicating || u.pageWorking || u.designing) {
    toast("当前有 UI 任务在跑，等它结束再试", "error");
    return;
  }
  const label = index === null ? "全部页面" : u.pages[index]?.name || "这一页";
  u.designing = true;
  u.error = "";
  u.pageError = "";
  u.designDirty = false;
  resetUIProgress(u);
  const watch = startUIArtifactWatch(u, path, container);
  if (u === U && S.tab === "ui") renderUIWork(container);
  syncTabBusy();

  try {
    const channel = uProgressChannel(u, path);
    const state = await invoke("ui_redesign", { project: path, index, channel });
    u.state = state;
    u.designing = false;
    u.pages = await invoke("ui_pages", { project: path }).catch(() => u.pages);
    u.pageDesigns = {};
    syncTabBusy();
    const designed = u.pages.filter((p) => p.design).length;
    if (S.active?.path === path && S.tab === "ui") {
      renderUIWork(container);
      toast(`已生成 ${designed} 页 UI 设计稿`, "success");
      const curPage = u.pages[u.activePage];
      if (curPage) void runUiDesignCheck(path, curPage.name);
    } else {
      toast(`${projectLabel}：已生成 ${designed} 页 UI 设计稿，切回 UI 页可查看`, "success");
    }
    notifyDone("UI 设计稿完成", `${projectLabel}：${label}已按 UI 规范重绘`);
  } catch (e) {
    u.designing = false;
    const msg = String(e);
    const stopped = msg.includes("已停止当前任务");
    if (stopped) {
      u.notices.push("已停止当前任务");
      toast(`${projectLabel}：已停止生成设计稿`, "info");
    } else {
      u.error = msg;
      toast(`生成 UI 设计稿失败: ${msg}`, "error");
    }
    updateUIProgress(u, path);
    syncTabBusy();
    if (u === U && S.active?.path === path && S.tab === "ui") renderUIWork(container);
  } finally {
    watch.stop();
  }
}

/** 单页复刻 / 修改：底部指令条默认携带当前页的预览图。 */
async function doUIPageTask(container, mode) {
  const path = S.active.path;
  const projectLabel = projectName(path);
  const u = U;
  const page = u.pages[u.activePage];
  if (!page) {
    toast("先选一个页面", "error");
    return;
  }
  const rawInstruction = String(u.pageInstruction || "").trim();
  const images = uiPagePastes(u, page.name).slice();
  if (mode === "modify" && !rawInstruction && !images.length) {
    toast("要修改这一页，请先写清楚想改什么，或粘贴一张截图", "error");
    return;
  }
  // 把当前设计规范预设拼进本页指令，减少临时手写规范
  const presetText = await presetPromptFor(u.presetId || defaultDesignPresetId());
  const instruction = withImageAttachments(rawInstruction, images) + (presetText ? `\n\n${presetText}` : "");
  u.pageWorking = true;
  u.pageMode = mode;
  u.pageError = "";
  u.error = "";
  u.designDirty = false;
  resetUIProgress(u);
  const watch = startUIArtifactWatch(u, path, container);
  if (u === U) renderUIWork(container);
  syncTabBusy();
  const channel = uProgressChannel(u, path);
  const label = mode === "modify" ? "修改" : "复刻";
  try {
    const state = await invoke("ui_page_task", {
      project: path,
      index: u.activePage,
      mode,
      instruction,
      channel,
    });
    u.state = state;
    u.pageWorking = false;
    u.pageMode = "";
    u.pageInstruction = "";
    if (u.pagePastes) delete u.pagePastes[page.name];
    u.pages = await invoke("ui_pages", { project: path }).catch(() => u.pages);
    if (mode === "modify") u.pageDesigns = {};
    syncTabBusy();
    if (S.active?.path === path && S.tab === "ui") {
      renderUIWork(container);
      toast(`「${page.name}」已${label}`, "success");
      void runUiDesignCheck(path, page.name);
    } else {
      toast(`${projectLabel}：「${page.name}」已${label}，切回 UI 页可查看`, "success");
    }
    notifyDone(`UI 单页${label}完成`, `${projectLabel}：「${page.name}」已${label}`);
  } catch (e) {
    u.pageWorking = false;
    u.pageMode = "";
    const msg = String(e);
    if (msg.includes("已停止当前任务")) {
      u.notices.push("已停止当前任务");
      toast(`${projectLabel}：已停止「${page.name}」`, "info");
    } else {
      u.pageError = msg;
      toast(`「${page.name}」${label}失败: ${msg}`, "error");
    }
    updateUIProgress(u, path);
    syncTabBusy();
    if (S.active?.path === path && S.tab === "ui") renderUIWork(container);
  } finally {
    watch.stop();
  }
}

async function doUIReplicate(container) {
  const path = S.active.path;
  const projectLabel = projectName(path);
  const u = U;
  // 勾选范围只在有页面清单时存在；没清单 = 整份复刻，传空数组
  const all = u.pages.map((p) => p.name);
  const chosen = u.selected === null ? all : u.selected;
  if (all.length && !chosen.length) {
    toast("至少勾选一个页面", "error");
    return;
  }
  // 全选时按「整份」传，让提示词走全量分支（避免把 8 个页面名逐个列一遍）
  const scope = chosen.length === all.length ? [] : chosen;
  u.replicating = true;
  u.error = "";
  resetUIProgress(u);
  if (u === U) renderUIWork(container);
  syncTabBusy();
  const channel = uProgressChannel(u, path);
  try {
    const state = await invoke("ui_replicate", { project: path, pages: scope, channel });
    u.state = state;
    u.replicating = false;
    u.error = "";
    u.pages = await invoke("ui_pages", { project: path }).catch(() => u.pages);
    syncTabBusy();
    if (S.active?.path === path && S.tab === "ui") {
      renderUI(container);
      toast("一键复刻完成，改动已写入项目源码", "success");
    } else {
      toast(`${projectLabel}：一键复刻已完成，切回 UI 页可查看`, "success");
    }
    notifyDone("UI 复刻完成", `${projectLabel}：设计稿已复刻进项目源码`);
  } catch (e) {
    u.replicating = false;
    const msg = String(e);
    const stopped = msg.includes("已停止当前任务");
    u.error = stopped ? "" : msg;
    if (stopped) u.notices.push("已停止当前任务");
    updateUIProgress(u, path);
    syncTabBusy();
    // 只更新进度区不够：按钮还停在「复刻中…」，看起来像卡死。整块重绘一次，
    // 把错误留在左栏，用户能看清原因并直接重试。
    if (u === U && S.active?.path === path && S.tab === "ui") renderUI(container);
    toast(stopped ? `${projectLabel}：已停止复刻` : `${projectLabel} 复刻失败: ${msg}`, stopped ? "info" : "error");
  }
}

// 页面预览窗口：启动项目前端的 dev server，用 VSCode 风格的内嵌窗口查看。
// 服务按项目登记在 Rust 侧，关闭窗口时结束，不在后台留 vite。
let uiPreview = { open: false, project: "", loading: false, url: "", port: 0, dir: "", error: "" };
let uiPreviewEsc = null;
// 关闭时停止服务是异步的；再次打开前先等它停完，避免「刚启动又被上一次的 stop 杀掉」
let uiPreviewStop = Promise.resolve();

async function openUIPreview() {
  if (!S.active) return;
  const path = S.active.path;
  if (uiPreview.open && uiPreview.project === path) return;
  if (uiPreview.open) closeUIPreview(true);
  uiPreview = { open: true, project: path, loading: true, url: "", port: 0, dir: "", error: "" };
  renderUIPreview();
  uiPreviewEsc = (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      closeUIPreview(true);
    }
  };
  document.addEventListener("keydown", uiPreviewEsc, true);
  startUIPreview(path);
}

async function startUIPreview(path) {
  await uiPreviewStop;
  try {
    const r = await invoke("ui_preview_start", { project: path });
    if (!uiPreview.open || uiPreview.project !== path) {
      invoke("ui_preview_stop", { project: path }).catch(() => {});
      return;
    }
    uiPreview.loading = false;
    uiPreview.url = r.url;
    uiPreview.port = r.port;
    uiPreview.dir = r.dir;
    uiPreview.error = "";
    renderUIPreview();
  } catch (e) {
    if (!uiPreview.open || uiPreview.project !== path) return;
    uiPreview.loading = false;
    uiPreview.error = String(e);
    renderUIPreview();
  }
}

function closeUIPreview(stopServer = true) {
  const project = uiPreview.project;
  uiPreview.open = false;
  document.getElementById("pvOverlay")?.remove();
  if (uiPreviewEsc) {
    document.removeEventListener("keydown", uiPreviewEsc, true);
    uiPreviewEsc = null;
  }
  if (stopServer && project) {
    uiPreviewStop = invoke("ui_preview_stop", { project }).catch(() => {});
  }
}

function renderUIPreview() {
  document.getElementById("pvOverlay")?.remove();
  if (!uiPreview.open) return;
  const overlay = document.createElement("div");
  overlay.className = "pv-overlay";
  overlay.id = "pvOverlay";
  const loading = uiPreview.loading;
  const err = uiPreview.error;
  const url = uiPreview.url;
  overlay.innerHTML = `
    <div class="pv-window" role="dialog" aria-label="页面预览">
      <div class="pv-titlebar">
        <div class="pv-dots"><i></i><i></i><i></i></div>
        <div class="pv-tabs"><span class="pv-tab active"><span class="pv-tab-dot"></span>页面预览</span></div>
        <div class="pv-url" id="pvUrl" title="${esc(url || uiPreview.dir || "")}">${esc(url || (loading ? "正在启动本地开发服务…" : "预览"))}</div>
        <div class="pv-actions">
          <button class="pv-btn" id="pvReload" title="刷新" ${url ? "" : "disabled"}>${icon("refresh-cw", 14)}</button>
          <button class="pv-btn" id="pvBrowser" title="在浏览器打开" ${url ? "" : "disabled"}>${icon("external-link", 14)}</button>
          <button class="pv-btn pv-close" id="pvClose" title="关闭并停止开发服务">${icon("x", 16)}</button>
        </div>
      </div>
      <div class="pv-body">
        ${loading ? `<div class="pv-loading"><span class="spinner"></span><div><b>正在启动前端开发服务</b><p>首次启动 Vite 可能需要几秒…</p></div></div>` : ""}
        ${err ? `<div class="pv-error">
          <div class="pv-error-icon">${icon("triangle-alert", 28)}</div>
          <h3>没能启动页面预览</h3>
          <pre>${esc(err)}</pre>
          <p>确认前端依赖已安装（在 <code>frontend</code> 目录执行 <code>npm install</code>），再重试。</p>
          <div class="pv-error-actions">
            <button class="btn-sm" id="pvRetry">重试</button>
            <button class="btn-sm" id="pvErrOpen">打开前端目录</button>
          </div>
        </div>` : ""}
        ${url ? `<iframe id="pvFrame" class="pv-frame" src="${esc(url)}"
          sandbox="allow-scripts allow-forms allow-popups allow-modals allow-same-origin"
          title="页面预览"></iframe>` : ""}
      </div>
      <div class="pv-status">
        <span>${url ? "前端开发服务已就绪 · 改代码自动热更新" : "Forge 页面预览"}</span>
        <span class="pv-status-right">${url ? esc(`127.0.0.1:${uiPreview.port}`) : ""}</span>
      </div>
    </div>`;
  document.body.appendChild(overlay);

  overlay.addEventListener("mousedown", (e) => {
    if (e.target === overlay) closeUIPreview(true);
  });
  document.getElementById("pvClose").onclick = () => closeUIPreview(true);
  document.getElementById("pvReload").onclick = () => {
    const frame = document.getElementById("pvFrame");
    if (!frame || !uiPreview.url) return;
    try {
      frame.contentWindow.location.reload();
    } catch (e) {
      frame.src = uiPreview.url;
    }
  };
  document.getElementById("pvBrowser").onclick = () => {
    if (uiPreview.url) invoke("open_external", { url: uiPreview.url }).catch((e) => toast(String(e), "error"));
  };
  document.getElementById("pvRetry")?.addEventListener("click", async () => {
    const path = uiPreview.project;
    try { await invoke("ui_preview_stop", { project: path }); } catch (e) { /* 没在跑也无妨 */ }
    uiPreview = { open: true, project: path, loading: true, url: "", port: 0, dir: "", error: "" };
    renderUIPreview();
    startUIPreview(path);
  });
  document.getElementById("pvErrOpen")?.addEventListener("click", () => {
    const dir = uiPreview.dir || (S.active ? `${S.active.path}/frontend` : "");
    if (dir) invoke("open_path", { path: dir }).catch((e) => toast(String(e), "error"));
  });
}

function openUICredSettings(kind) {
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  const isLanhu = kind === "lanhu";
  const name = isLanhu ? "蓝湖" : "CoDesign";
  overlay.innerHTML = `
    <div class="modal" style="width:500px">
      <div class="modal-head"><h2>${name} 凭证</h2><button class="icon-btn" id="uccClose">${icon("x", 16)}</button></div>
      <div class="modal-body">
        <div class="field">
          <label>Cookie</label>
          <textarea id="uccCookie" rows="4" placeholder="登录 ${name} 后，F12 打开开发者工具 → Network，复制任意请求的 Cookie 请求头"></textarea>
          <div class="field-hint">只保存在本机配置目录，不进项目仓库。留空保存即清除。</div>
        </div>
        <div class="chk-box" id="uccCheck" hidden></div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="uccCancel">取消</button>
        <button class="btn btn-ghost" id="uccTest">测试</button>
        <button class="btn btn-primary" id="uccSave">保存</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const close = () => overlay.remove();
  const box = document.getElementById("uccCheck");
  const testBtn = document.getElementById("uccTest");
  document.getElementById("uccClose").onclick = close;
  document.getElementById("uccCancel").onclick = close;

  // 测的是输入框里这一份（可能是刚粘的新 Cookie），不必先保存
  testBtn.onclick = () => {
    const v = document.getElementById("uccCookie").value.trim();
    if (!v) {
      renderCheck(box, {
        level: "warn",
        summary: "输入框是空的",
        detail: "空 Cookie 保存等于清除凭证" + (isLanhu ? "，蓝湖必须有 Cookie 才能读稿" : "；CoDesign 会退回扫码登录"),
        hint: "粘贴一条 Cookie 再点测试",
      });
      return;
    }
    runCredTest(isLanhu ? "lanhu" : "codesign", v, box, testBtn);
  };

  document.getElementById("uccSave").onclick = async () => {
    try {
      const cookie = document.getElementById("uccCookie").value.trim();
      await invoke("ui_save_credentials", isLanhu
        ? { lanhuCookie: cookie }
        : { codesignCookie: cookie });
      S.boot = await invoke("bootstrap");
      close();
      renderApp();
      toast(`${name} 凭证已保存`, "success");
    } catch (e) { toast(String(e), "error"); }
  };
}

// ---------- 缺陷（TAPD） ----------
// 独立状态：缺陷面板的列表/控制台不参与对话的消息流，互不干扰重绘。
const T = {
  projects: [],
  bugs: [],
  loadingBugs: false,
  loaded: false, // 是否已拉过一次；空列表时避免 render→load→render 无限循环
  // status = open（未关闭，默认）/ all；其余条件在本地过滤，不需要每次重拉
  filter: { status: "open", priority: "", mine: false, keyword: "" },
  detail: null, // { id, loading, bug, err }：打开中的缺陷详情
  fixingId: "",
  console: null, // { text, thinking, tools, pending }
  err: "",
  settings: false, // 打开 TAPD 设置页（只读进入，不改任何已保存配置）
  picking: false, // 正在选择 TAPD 项目（缺陷页内嵌列表）
  // 进选择列表前记住原「项目级」绑定，选项目因此可取消
  revertWs: null, // { id, name } | null（null 表示进来前项目未绑定）
};

/** 当前生效的 TAPD 绑定：只认项目级（.forge/project.json）。
 *  没绑定就是没绑定——绝不回落全局残留，否则新建项目会指向上一个项目（v1.0.2 修复）。
 *  返回 { id, name, from } 或 null。 */
function wsBinding() {
  if (S.active?.tapdWorkspaceId) {
    return {
      id: S.active.tapdWorkspaceId,
      name: S.active.tapdWorkspaceName || S.active.tapdWorkspaceId,
      from: "project",
    };
  }
  return null;
}

const PRIORITY_STYLE = {
  紧急: "p-urgent",
  高: "p-high",
  中: "p-mid",
  低: "p-low",
  无关紧要: "p-none",
};

function priorityChip(label) {
  if (!label) return "";
  const cls = PRIORITY_STYLE[label] || "p-mid";
  return `<span class="chip ${cls}">${esc(label)}</span>`;
}

function statusChip(b) {
  const text = b.statusLabel || b.status || "未知";
  const s = (b.status || "").toLowerCase();
  const cls = s.includes("closed") || s.includes("rejected")
    ? "s-closed"
    : s.includes("resolved") || s.includes("verified")
      ? "s-done"
      : s.includes("progress") || s.includes("review")
        ? "s-doing"
        : "s-new";
  return `<span class="chip ${cls}">${esc(text)}</span>`;
}

function severityChip(code) {
  if (!code) return "";
  const map = { fatal: "致命", serious: "严重", normal: "一般", prompt: "提示", advice: "建议" };
  const cls = code === "fatal" || code === "serious" ? "p-urgent" : "p-low";
  return `<span class="chip ${cls}">${esc(map[code] || code)}</span>`;
}

async function renderBugs(container) {
  if (!S.active) {
    container.innerHTML = `
      <div class="chat-view"><div class="chat-main"><div class="messages"><div class="chat-empty">
        <div class="ce-icon">${icon("bug", 32)}</div><h2>还没有选择项目</h2>
        <p>缺陷修复要落到具体项目的代码里，先在左侧选一个项目，再回来关联 TAPD。</p>
      </div></div></div></div>`;
    return;
  }

  if (!S.boot?.tapdConfigured) {
    renderTapdSetup(container);
    return;
  }

  // 已配置时点 ⚙ 进设置页：只是「看一眼 / 换一个」，绝不顺手把令牌清掉
  if (T.settings) {
    renderTapdSettings(container);
    return;
  }

  container.innerHTML = `
    <div class="bug-view">
      ${T.picking ? wsPickerPaneHtml() : T.detail ? bugDetailHtml() : bugListPaneHtml()}
      <aside class="fix-pane" id="fixPane">
        ${fixConsoleHtml()}
      </aside>
    </div>`;

  bindBugEvents();
  bindWsPickerEvents();
  // 没绑定时列表里就有「绑定 TAPD 项目」按钮，不自动拉取也不自动弹列表
  if (!T.picking && !T.detail && wsBinding() && !T.loaded && !T.loadingBugs && !T.err) loadBugs();
}

const PRIORITY_OPTIONS = ["紧急", "高", "中", "低"];

/** 本地过滤：状态走服务端，其余三项在当前列表上筛，切条件不用重新请求 */
function visibleBugs() {
  const kw = T.filter.keyword.trim().toLowerCase();
  return T.bugs.filter((b) => {
    if (T.filter.priority && (b.priorityLabel || "") !== T.filter.priority) return false;
    if (T.filter.mine && (b.owner || "") !== (S.boot.tapdNick || "")) return false;
    if (kw) {
      const hit = `${b.title || ""}`.toLowerCase().includes(kw) || String(b.id || "").includes(kw);
      if (!hit) return false;
    }
    return true;
  });
}

function bugRowsHtml(list) {
  return list
    .map(
      (b) => `
      <div class="bug-row ${T.fixingId === b.id ? "fixing" : ""}" data-bug="${esc(b.id)}" title="点击查看详情">
        <div class="bug-main">
          <div class="bug-title">${esc(b.title || "(无标题)")}</div>
          <div class="bug-meta">
            ${priorityChip(b.priorityLabel)}${severityChip(b.severity)}${statusChip(b)}
            <span class="bug-id">#${esc(b.id)}</span>
            ${b.owner ? `<span class="bug-owner">${esc(b.owner)}</span>` : ""}
            ${b.module ? `<span class="bug-mod">${esc(b.module)}</span>` : ""}
          </div>
        </div>
        <button class="bug-fix" data-fix="${esc(b.id)}" ${T.fixingId ? "disabled" : ""}>
          ${T.fixingId === b.id ? "修复中…" : "一键修复"}
        </button>
      </div>`
    )
    .join("");
}

function bugListPaneHtml() {
  const binding = wsBinding();
  const list = visibleBugs();
  const nick = S.boot.tapdNick || "";
  const filtered = T.filter.priority || T.filter.mine || T.filter.keyword.trim();
  const wsLabel = binding
    ? `${esc(binding.name)}${binding.from === "global" ? ' <span class="ws-src" title="本项目未单独绑定，用的是全局默认">全局</span>' : ""}`
    : "";
  const rows = bugRowsHtml(list);
  return `
      <div class="bug-list-pane">
        <div class="bug-toolbar">
          <span class="bt-title">缺陷</span>
          ${binding ? `<span class="bt-sep">/</span><span class="bt-ws" title="${esc(binding.name)}">${wsLabel}</span>` : ""}
          ${nick ? `<span class="bt-sep">·</span><span class="bt-nick" title="令牌已保存，重启后仍然有效">${esc(nick)}</span>` : ""}
          <span class="bt-spacer"></span>
          ${binding
            ? `<select id="bugStatus" class="btn-sm">
            <option value="open" ${T.filter.status === "open" ? "selected" : ""}>未关闭</option>
            <option value="all" ${T.filter.status === "all" ? "selected" : ""}>全部</option>
          </select>
          <button class="btn-sm" id="bugRefresh" ${T.loadingBugs ? "disabled" : ""}>刷新</button>`
            : ""}
          <button class="btn-sm" id="bugSettings" title="TAPD 设置">${icon("settings", 14)}</button>
        </div>
        ${
          binding
            ? `
        <div class="bug-filters">
          <input class="bf-search" id="bugSearch" type="search" placeholder="搜索标题或 ID" value="${esc(T.filter.keyword)}" />
          <select class="bf-sel" id="bugPriority" title="按优先级筛选">
            <option value="">优先级：全部</option>
            ${PRIORITY_OPTIONS.map(
              (p) => `<option value="${p}" ${T.filter.priority === p ? "selected" : ""}>优先级：${p}</option>`
            ).join("")}
          </select>
          <button class="bf-toggle ${T.filter.mine ? "on" : ""}" id="bugMine" ${nick ? "" : 'disabled title="令牌没取到身份，无法按处理人筛选"'}>
            只看我的
          </button>
          ${filtered ? `<button class="bf-clear" id="bugClear">清空筛选</button>` : ""}
          <span class="bf-count">${list.length}/${T.bugs.length}</span>
        </div>
        ${T.err ? `<div class="bug-err">${esc(T.err)}</div>` : ""}
        <div class="bug-list" id="bugList">
          ${T.loadingBugs
            ? `<div class="bug-hint"><span class="spinner"></span> 正在拉取缺陷…</div>`
            : rows ||
              (filtered
                ? `<div class="bug-hint">当前筛选下没有缺陷。<br><span style="color:var(--muted-2)">点上面「清空筛选」看全部 ${T.bugs.length} 条。</span></div>`
                : `<div class="bug-hint">没有符合条件的缺陷。<br><span style="color:var(--muted-2)">切到「全部」看看，或确认项目关联是否正确。</span></div>`)}
        </div>`
            : `
        <div class="bug-bind">
          <div class="ce-icon">${icon("link", 30)}</div>
          <h3>还没绑定 TAPD 项目</h3>
          <p>绑定后，这个项目的缺陷列表、筛选和一键修复都直接对准选中的 TAPD 工作区。</p>
          <button class="btn-primary" id="bindTapd">绑定 TAPD 项目</button>
        </div>`
        }
      </div>`;
}

/** 选择 TAPD 项目的内嵌面板（缺陷页里，替换列表位置） */
function wsPickerPaneHtml() {
  const canCancel = true; // 有「绑定按钮」入口就有取消，取消=回到未绑定/原绑定
  return `
      <div class="bug-list-pane">
        <div class="bug-toolbar">
          <span class="bt-title">选择 TAPD 项目</span>
          <span class="bt-sep">·</span>
          <span class="ws-count">${T.projects.length} 个</span>
          <span class="bt-spacer"></span>
          ${canCancel ? '<button class="btn-sm" id="wsCancel">取消</button>' : ""}
        </div>
        ${T.err ? `<div class="bug-err">${esc(T.err)}</div>` : ""}
        <div class="ws-picker" id="wsPicker">
          ${T.projects
            .map(
              (p) => `<button class="ws-item" data-ws="${esc(p.id)}" data-wsname="${esc(p.name)}">
            <span class="ws-name">${esc(p.name)}</span>
            <span class="ws-id">${esc(p.id)}</span>
          </button>`
            )
            .join("") ||
            `<div class="bug-hint"><span class="spinner"></span> 正在拉取项目列表…</div>`}
        </div>
      </div>`;
}

/** 缺陷详情。描述是 TAPD 返回的富文本，按纯文本展示（不注入 HTML）。 */
function bugDetailHtml() {
  const d = T.detail;
  const back = `<button class="btn-sm" id="bdBack">${icon("arrow-left", 14)} 返回列表</button>`;
  if (d.loading) {
    return `<div class="bug-list-pane"><div class="bug-detail">
      <div class="bd-head">${back}<span class="bd-id">#${esc(d.id)}</span></div>
      <div class="bug-hint"><span class="spinner"></span> 正在读取缺陷详情…</div>
    </div></div>`;
  }
  if (d.err) {
    return `<div class="bug-list-pane"><div class="bug-detail">
      <div class="bd-head">${back}<span class="bd-id">#${esc(d.id)}</span></div>
      <div class="bug-err">${esc(d.err)}</div>
      <div class="bd-actions"><button class="btn-sm" id="bdRetry">重试</button></div>
    </div></div>`;
  }
  const b = d.bug || {};
  return `<div class="bug-list-pane"><div class="bug-detail">
      <div class="bd-head">${back}<span class="bd-id">#${esc(b.id)}</span></div>
      <h3 class="bd-title">${esc(b.title || "(无标题)")}</h3>
      <div class="bd-chips">
        ${priorityChip(b.priorityLabel)}${severityChip(b.severity)}${statusChip(b)}
        ${b.owner ? `<span class="bug-owner">${esc(b.owner)}</span>` : ""}
        ${b.module ? `<span class="bug-mod">${esc(b.module)}</span>` : ""}
      </div>
      <div class="bd-sec">
        <div class="bd-sec-title">描述 / 复现步骤</div>
        <pre class="bd-desc">${esc(htmlToText(b.description) || "（这条缺陷没有填写描述）")}</pre>
      </div>
      <div class="bd-actions">
        <button class="bug-fix" data-fix="${esc(b.id)}" ${T.fixingId ? "disabled" : ""}>
          ${T.fixingId === b.id ? "修复中…" : "一键修复这条缺陷"}
        </button>
        ${b.created ? `<span class="bd-time">创建于 ${esc(b.created)}</span>` : ""}
      </div>
    </div></div>`;
}

/** TAPD 描述是 HTML 富文本，转成纯文本展示——不把远端 HTML 直接塞进 webview */
function htmlToText(s = "") {
  return String(s)
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(/<\/(p|div|li|h[1-6]|tr)>/gi, "\n")
    .replace(/<li[^>]*>/gi, "· ")
    .replace(/<[^>]+>/g, "")
    .replace(/&nbsp;/gi, " ")
    .replace(/&lt;/gi, "<")
    .replace(/&gt;/gi, ">")
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
    .replace(/&amp;/gi, "&")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function fixConsoleHtml() {
  const c = T.console;
  if (!c) {
    return `<div class="fix-empty">
      <div class="ce-icon">${icon("wrench", 30)}</div>
      <h3>一键修复</h3>
      <p>点右侧列表里任意缺陷的「一键修复」。Claude 会读取缺陷详情、在项目里定位代码、改完后
      自动到 TAPD 写修复评论并把状态流转为已解决。</p>
      <p class="fix-tip">修复过程会实时显示在这里，不用离开当前页面。</p>
    </div>`;
  }
  const think = c.thinking || c.pending
    ? `<div class="think ${c.openThink ? "open" : ""}" id="fThink">
         <button class="think-head" type="button" id="fThinkHead">
           <span class="think-icon">${icon("sparkles", 14)}</span>
           <span class="think-label">${c.thinking ? "思考过程" : "正在思考"}</span>
           ${c.thinking ? `<span class="think-meta">${c.thinking.length} 字</span>` : '<span class="think-dots"><i></i><i></i><i></i></span>'}
           <span class="think-chev">${icon("chevron-right", 13)}</span>
         </button>
         <div class="think-body" id="fThinkBody">${esc(c.thinking || "")}</div>
       </div>`
    : "";
  const tools = (c.tools || []).map((t) => `<div class="tool-call">${icon("wrench", 13)}<span>${esc(t.name)}</span></div>`).join("");
  // 提示（如"已拉取缺陷…"）单独成行，别和回复正文混在一起
  const notices = (c.notices || []).map((n) => `<div class="fix-notice">${esc(n)}</div>`).join("");
  const body = c.pending && !c.text ? '<span class="typing"></span>' : esc(c.text);
  return `<div class="fix-console" id="fixMessages">
    <div class="msg">
      <div class="msg-avatar">${icon("sparkles", 15)}</div>
      <div class="msg-body">
        <div class="msg-name">Claude · 修复 ${esc(c.bugTitle || "")}</div>
        ${think}${notices}${tools}
        <div class="bubble" id="fBubble">${body}</div>
      </div>
    </div>
  </div>`;
}

function updateFixConsole() {
  const pane = document.getElementById("fixPane");
  if (!pane || !T.console) return;
  const c = T.console;
  // 思考块可能在首次出现时才需要插入，整体重绘最简单，且控制台内容量小
  const stick = pane.scrollHeight - pane.scrollTop - pane.clientHeight < 140;
  pane.innerHTML = fixConsoleHtml();
  const body = document.getElementById("fThinkBody");
  if (body) body.textContent = c.thinking || "";
  if (stick) pane.scrollTop = pane.scrollHeight;
  document.getElementById("fThinkHead")?.addEventListener("click", () => {
    c.openThink = !c.openThink;
    document.getElementById("fThink")?.classList.toggle("open", c.openThink);
  });
}

function renderTapdSetup(container) {
  container.innerHTML = `
    <div class="bug-view">
      <div class="tapd-setup">
        <h2>接入 TAPD</h2>
        <p class="lead">填一个 TAPD 个人访问令牌，Forge 就能拉取你的缺陷列表，并让 Claude 修完后自动回写评论和状态。</p>
        <div class="ts-step">
          <span class="ts-num">1</span>
          <div>
            <b>创建令牌</b>
            <p>TAPD 右上角头像 → 我的设置 → 个人访问令牌 → 创建。令牌只显示一次，注意保存。</p>
          </div>
        </div>
        <div class="ts-step">
          <span class="ts-num">2</span>
          <div>
            <b>粘贴到这里</b>
            <div class="ts-input-row">
              <input type="password" id="tapdToken" placeholder="粘贴个人访问令牌" autocomplete="off" />
              <button class="btn-primary" id="tapdSave">验证并保存</button>
            </div>
            <p class="ts-hint">令牌只存在本机应用配置目录，不会写进项目仓库；修复时的临时 MCP 配置在跑完后立刻删除。</p>
          </div>
        </div>
        <div class="ts-step">
          <span class="ts-num">3</span>
          <div>
            <b>选择项目</b>
            <p>保存成功后这里会列出你参与的项目，选中一个即可开始拉缺陷。</p>
          </div>
        </div>
        <div class="ts-error" id="tsError"></div>
      </div>
    </div>`;

  const btn = document.getElementById("tapdSave");
  const input = document.getElementById("tapdToken");
  const err = document.getElementById("tsError");
  btn.onclick = async () => {
    const token = input.value.trim();
    if (!token) { err.textContent = "请先粘贴令牌"; return; }
    btn.disabled = true;
    btn.textContent = "验证中…";
    err.textContent = "";
    try {
      const r = await invoke("tapd_save_config", { token });
      S.boot = { ...S.boot, tapdConfigured: true, tapdNick: r.nick || "" };
      // 令牌能用但读不到身份：照常往下走，只是把限制说清楚，别让用户卡在这一步
      if (r.warning) toast(r.warning, "error");
      else toast(r.nick ? `令牌有效，已连接到 ${r.nick}` : "令牌已保存", "success");
      renderView();
    } catch (e) {
      err.textContent = String(e);
      btn.disabled = false;
      btn.textContent = "验证并保存";
    }
  };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") btn.click();
  });
  input.focus();
}

/** 已连接状态下的设置页：更新令牌 / 换项目 / 显式断开。进来本身不改任何东西。 */
function renderTapdSettings(container) {
  const nick = S.boot.tapdNick || "";
  const binding = wsBinding();
  const ws = binding ? binding.name : "未选择";
  const wsSrc = binding
    ? binding.from === "project"
      ? "项目绑定"
      : "全局默认"
    : "";
  container.innerHTML = `
    <div class="bug-view">
      <div class="tapd-setup">
        <h2>TAPD 设置</h2>
        <div class="ts-status">
          <span class="ts-dot"></span>
          <b>已连接</b>
          <span class="ts-who">${nick ? esc(nick) : "令牌已保存（未取到昵称）"}</span>
          <span class="ts-ws">项目：${esc(ws)}${wsSrc ? `（${wsSrc}）` : ""}</span>
        </div>
        <p class="lead">令牌存在本机应用配置目录，重启 Forge 后自动生效，不需要每次重新填。</p>
        <div class="ts-step">
          <span class="ts-num">1</span>
          <div>
            <b>更新令牌</b>
            <p>令牌过期或换账号时在这里粘贴新的。留空不会覆盖旧令牌，也不会断开连接。</p>
            <div class="ts-input-row">
              <input type="password" id="tapdToken" placeholder="粘贴新的个人访问令牌（留空则保持不变）" autocomplete="off" />
              <button class="btn-sm" id="tapdTest">测试</button>
              <button class="btn-primary" id="tapdUpdate">更新令牌</button>
            </div>
            <div class="chk-box" id="tapdCheck" hidden></div>
          </div>
        </div>
        <div class="ts-step">
          <span class="ts-num">2</span>
          <div>
            <b>绑定 TAPD 项目</b>
            <p>绑定写在当前项目上（跟着项目走），绑定后缺陷列表、筛选和一键修复都对准它；没绑定的项目用全局默认「${esc(ws)}」。</p>
            <button class="btn-sm" id="tapdPickWs">绑定 / 更换项目</button>
          </div>
        </div>
        <div class="ts-danger">
          <button class="btn-sm danger" id="tapdClear">清除令牌并断开</button>
          <span>清除后回到接入引导页，需要重新粘贴令牌。此操作需要点两次确认。</span>
        </div>
        <div class="ts-error" id="tsError"></div>
        <div class="ts-foot"><button class="btn-sm" id="tapdBack">${icon("arrow-left", 14)} 返回缺陷列表</button></div>
      </div>
    </div>`;

  const input = document.getElementById("tapdToken");
  const err = document.getElementById("tsError");
  const btn = document.getElementById("tapdUpdate");
  const testBtn = document.getElementById("tapdTest");
  const checkBox = document.getElementById("tapdCheck");

  // 只测不存：输入框里有新值就测新的，没填就测当前在用的
  testBtn.onclick = () =>
    runCredTest("tapd", input.value.trim(), checkBox, testBtn);

  btn.onclick = async () => {
    const token = input.value.trim();
    // 空输入 = 什么都不做。这是「更新」不是「清空」，清空有独立按钮。
    if (!token) {
      err.textContent = "没有填写新令牌。这里只用于替换，清除请点下方「清除令牌并断开」。";
      input.focus();
      return;
    }
    btn.disabled = true;
    btn.textContent = "验证中…";
    err.textContent = "";
    try {
      const r = await invoke("tapd_save_config", { token });
      S.boot = { ...S.boot, tapdConfigured: true, tapdNick: r.nick || "" };
      T.settings = false;
      resetBugState();
      if (r.warning) toast(r.warning, "error");
      else toast(r.nick ? `令牌已更新，当前身份 ${r.nick}` : "令牌已更新", "success");
      renderView();
    } catch (e) {
      err.textContent = String(e);
      btn.disabled = false;
      btn.textContent = "更新令牌";
    }
  };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") btn.click();
    if (e.key === "Escape") {
      T.settings = false;
      renderView();
    }
  });

  document.getElementById("tapdPickWs").onclick = () => {
    // 绑定写进当前项目；取消可以还原到进来之前的状态
    T.settings = false;
    T.projects = [];
    openWsPicker();
  };

  const clear = document.getElementById("tapdClear");
  let armed = false;
  clear.onclick = async () => {
    if (!armed) {
      armed = true;
      clear.textContent = "再点一次确认清除";
      clear.classList.add("armed");
      setTimeout(() => {
        if (!armed) return;
        armed = false;
        clear.textContent = "清除令牌并断开";
        clear.classList.remove("armed");
      }, 4000);
      return;
    }
    armed = false;
    clear.disabled = true;
    clear.textContent = "清除中…";
    await invoke("tapd_save_config", { token: "" }).catch(() => {});
    S.boot = { ...S.boot, tapdConfigured: false, tapdNick: "", tapdWorkspaceId: null, tapdWorkspaceName: null };
    T.settings = false;
    resetBugState();
    toast("已清除 TAPD 令牌", "success");
    renderView();
  };

  document.getElementById("tapdBack").onclick = () => {
    T.settings = false;
    renderView();
  };
}

// 进入「选择 TAPD 项目」列表。绑定写到当前项目（.forge/project.json），跟着项目走。
async function openWsPicker() {
  if (T.picking) return; // 防重入：双击/重复触发只算一次
  // 记住进来之前的项目级绑定：取消时还原；null 表示进来前未绑定（取消=仍不绑定）
  T.revertWs = S.active?.tapdWorkspaceId
    ? { id: S.active.tapdWorkspaceId, name: S.active.tapdWorkspaceName || S.active.tapdWorkspaceId }
    : null;
  T.picking = true;
  T.err = "";
  if (!T.projects.length) {
    try {
      T.projects = await invoke("tapd_projects");
    } catch (e) {
      T.picking = false;
      T.err = String(e);
      renderView();
      toast(String(e), "error");
      return;
    }
    if (!T.projects.length) {
      T.picking = false;
      T.err = "这个账号没有参与任何 TAPD 项目。";
      renderView();
      return;
    }
  }
  renderView();
}

/** 选择列表里的事件（renderBugs 后调用；列表在 T.picking 时渲染） */
function bindWsPickerEvents() {
  if (!T.picking) return;
  document.getElementById("wsCancel")?.addEventListener("click", cancelWorkspacePick);
  document.querySelectorAll("#wsPicker [data-ws]").forEach((el) => {
    el.onclick = async () => {
      try {
        const meta = await invoke("bind_project_tapd", {
          workspaceId: el.dataset.ws,
          workspaceName: el.dataset.wsname,
        });
        applyProjectMeta(meta);
        T.picking = false;
        T.revertWs = null;
        resetBugState();
        renderView();
        toast(`已绑定「${el.dataset.wsname}」，缺陷对准这个项目`, "success");
      } catch (e) {
        toast(String(e), "error");
      }
    };
  });
}

/** 放弃这次选择，还原到进来之前的项目级绑定（Esc / 「取消」共用）。
 *  进来前未绑定 → 取消就是清掉（写空），回落到全局默认。 */
async function cancelWorkspacePick() {
  if (!T.picking) return;
  const back = T.revertWs;
  T.revertWs = null;
  T.picking = false;
  if (S.active) {
    try {
      const meta = await invoke("bind_project_tapd", {
        workspaceId: back?.id || "",
        workspaceName: back?.name || "",
      });
      applyProjectMeta(meta);
    } catch (e) {
      toast(String(e), "error");
    }
  }
  resetBugState();
  renderView();
}

/** 项目元数据更新后同步到内存里的项目列表（S.active 与左栏列表用同一份数据） */
function applyProjectMeta(meta) {
  S.active = meta;
  const i = S.projects.findIndex((p) => p.path === meta.path);
  if (i >= 0) S.projects[i] = meta;
}

/** 列表数据连同打开中的详情一起作废（换项目 / 换账号时必须清，否则会看到上一个上下文的缺陷） */
function resetBugState() {
  T.bugs = [];
  T.loaded = false;
  T.detail = null;
  T.err = "";
}

function bindBugEvents() {
  document.getElementById("bugRefresh")?.addEventListener("click", () => loadBugs());
  document.getElementById("bugSettings")?.addEventListener("click", () => {
    // 只是进设置页看一眼：以前这里会顺手把已保存的令牌删掉，
    // 导致「点一下齿轮就得重新填令牌」，等于令牌没被记住。
    T.settings = true;
    renderView();
  });
  // 未绑定时的入口按钮：进入选择列表（绑定写到当前项目上）
  document.getElementById("bindTapd")?.addEventListener("click", openWsPicker);
  // 状态会影响服务端查询，得重新拉
  document.getElementById("bugStatus")?.addEventListener("change", (e) => {
    T.filter.status = e.target.value;
    resetBugState();
    scheduleFilterSave();
    loadBugs();
  });

  // 以下三项只在本地过滤，不重新请求，所以只重绘列表（保留搜索框焦点与光标）
  document.getElementById("bugSearch")?.addEventListener("input", (e) => {
    T.filter.keyword = e.target.value;
    refreshBugList();
    scheduleFilterSave();
  });
  document.getElementById("bugPriority")?.addEventListener("change", (e) => {
    T.filter.priority = e.target.value;
    refreshBugList();
    scheduleFilterSave();
  });
  document.getElementById("bugMine")?.addEventListener("click", () => {
    // 整体重绘一次：除了列表，还要让「清空筛选」按钮随之出现/消失
    T.filter.mine = !T.filter.mine;
    scheduleFilterSave();
    renderView();
  });
  document.getElementById("bugClear")?.addEventListener("click", () => {
    T.filter.priority = "";
    T.filter.mine = false;
    T.filter.keyword = "";
    scheduleFilterSave();
    renderView();
  });

  // 详情的返回 / 重试
  document.getElementById("bdBack")?.addEventListener("click", closeBugDetail);
  document.getElementById("bdRetry")?.addEventListener("click", () => T.detail && openBugDetail(T.detail.id));

  // 行点击与「一键修复」都走委托：列表局部刷新后不必重新绑定
  const pane = document.querySelector(".bug-list-pane");
  pane?.addEventListener("click", (e) => {
    const fix = e.target.closest("[data-fix]");
    if (fix) {
      e.stopPropagation();
      fixBug(fix.dataset.fix);
      return;
    }
    const row = e.target.closest("[data-bug]");
    if (row) openBugDetail(row.dataset.bug);
  });
}

// 关掉详情回到列表。列表数据还在内存里，返回是瞬时的。
function closeBugDetail() {
  T.detail = null;
  renderView();
}

async function openBugDetail(bugId) {
  T.detail = { id: bugId, loading: true, bug: null, err: "" };
  renderView();
  try {
    const bug = await invoke("tapd_bug_detail", { bugId });
    // 期间用户可能已经返回或点了别的缺陷，别把旧结果盖上去
    if (!T.detail || T.detail.id !== bugId) return;
    T.detail = { id: bugId, loading: false, bug, err: "" };
  } catch (e) {
    if (!T.detail || T.detail.id !== bugId) return;
    T.detail = { id: bugId, loading: false, bug: null, err: String(e) };
  }
  renderView();
}

// 筛选条件落盘（防抖），下次打开应用沿用
let filterTimer = 0;
function scheduleFilterSave() {
  clearTimeout(filterTimer);
  filterTimer = setTimeout(() => {
    invoke("tapd_save_filter", { filter: { ...T.filter } }).catch(() => {});
  }, 600);
}

/** 只重绘列表区域，不动工具栏——否则每敲一个字都丢焦点 */
function refreshBugList() {
  const box = document.getElementById("bugList");
  if (!box) return;
  const list = visibleBugs();
  const filtered = T.filter.priority || T.filter.mine || T.filter.keyword.trim();
  box.innerHTML =
    list.length > 0
      ? bugRowsHtml(list)
      : filtered
        ? `<div class="bug-hint">当前筛选下没有缺陷。<br><span style="color:var(--muted-2)">点「清空筛选」看全部 ${T.bugs.length} 条。</span></div>`
        : `<div class="bug-hint">没有符合条件的缺陷。<br><span style="color:var(--muted-2)">切到「全部」看看，或确认项目关联是否正确。</span></div>`;
  const cnt = document.querySelector(".bf-count");
  if (cnt) cnt.textContent = `${list.length}/${T.bugs.length}`;
}

async function loadBugs() {
  if (!S.active) return;
  // 没绑定时列表里已经放了「绑定 TAPD 项目」按钮，这里不再自动拉也不自动弹列表
  if (!wsBinding()) {
    renderView();
    return;
  }
  T.loadingBugs = true;
  T.loaded = true;
  T.err = "";
  renderView();
  try {
    const status = T.filter.status === "all" ? "" : "~closed|rejected";
    T.bugs = await invoke("tapd_bugs", { status });
  } catch (e) {
    T.err = String(e);
    T.bugs = [];
  } finally {
    T.loadingBugs = false;
    renderView();
  }
}

async function fixBug(bugId) {
  if (T.fixingId || !S.active) return;
  const bug = T.bugs.find((b) => b.id === bugId);
  T.fixingId = bugId;
  T.console = {
    bugTitle: bug?.title || bugId,
    text: "",
    thinking: "",
    tools: [],
    notices: [],
    pending: true,
    openThink: true, // 思考过程默认展开
  };
  renderView();

  // 先让“修复中”状态真正上屏，再发起可能很慢的后端调用
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

  const channel = new Channel();
  channel.onmessage = (event) => {
    const c = T.console;
    if (!c) return;
    if (event.type === "text") {
      c.text += event.text;
      c.pending = false;
    } else if (event.type === "thinking") {
      const t = String(event.text || "");
      if (c.thinking && !c.thinking.endsWith("\n") && t && !t.startsWith("\n")) c.thinking += "\n\n";
      c.thinking += t;
    } else if (event.type === "tool") {
      c.tools.push({ name: event.name });
      c.pending = false;
    } else if (event.type === "notice") {
      (c.notices = c.notices || []).push(event.message);
    } else if (event.type === "error") {
      c.pending = false;
      c.text += `\n\n⚠️ ${event.message}`;
    } else if (event.type === "result") {
      c.pending = false;
      if (!c.text && event.text) c.text = event.text;
    }
    updateFixConsole();
  };

  try {
    await invoke("tapd_fix_bug", {
      bugId,
      project: S.active.path,
      channel,
    });
    if (T.console) T.console.pending = false;
    updateFixConsole();
    toast(`缺陷 ${bugId} 修复完成`, "success");
    notifyDone("TAPD 缺陷修复完成", `${projectName(S.active.path)}：缺陷 ${bugId} 已修复`);
    // 修复后状态改了，刷新列表
    T.loadingBugs = false;
    try {
      T.bugs = await invoke("tapd_bugs", { status: T.status === "all" ? "" : "~closed|rejected" });
    } catch { /* 列表刷新失败不影响修复结果展示 */ }
  } catch (e) {
    if (T.console) {
      T.console.pending = false;
      T.console.text += `${T.console.text ? "\n\n" : ""}⚠️ ${e}`;
    }
    updateFixConsole();
    toast(String(e), "error");
    notifyDone("TAPD 缺陷修复失败", String(e).split("\n")[0]);
  } finally {
    T.fixingId = "";
    renderView();
  }
}

// ---------- 对话 ----------
function thinkHtml(m) {
  if (!m.thinking) {
    if (!m.pending) return "";
    return `<div class="think thinking ${S.closedThinking.has(m.id) ? "" : "open"}" id="think-${m.id}" data-id="${m.id}">
      <button class="think-head" type="button" data-think="${m.id}">
        <span class="think-icon">${icon("sparkles", 14)}</span><span class="think-label">正在思考</span>
        <span class="think-dots"><i></i><i></i><i></i></span>
        <span class="think-chev">${icon("chevron-right", 13)}</span>
      </button>
      <div class="think-body"></div>
    </div>`;
  }
  // 默认展开：只有用户手动折叠过的消息才收起
  const open = S.closedThinking.has(m.id) ? "" : "open";
  // 打字机进行中只显示已经打出的部分，避免重绘时一下子跳到全文
  const shown = m.thinkShown ?? m.thinking;
  const chars = shown.length;
  return `<div class="think ${open}" id="think-${m.id}" data-id="${m.id}">
    <button class="think-head" type="button" data-think="${m.id}">
      <span class="think-icon">${icon("sparkles", 14)}</span><span class="think-label">思考过程</span>
      <span class="think-meta">${chars} 字</span>
      ${m.pending ? '<span class="think-dots"><i></i><i></i><i></i></span>' : ""}
      <span class="think-chev">${icon("chevron-right", 13)}</span>
    </button>
    <div class="think-body">${esc(shown)}</div>
  </div>`;
}

function msgHtml(m) {
  const when = fmtMsgTime(m.ts);
  const timeHtml = when ? `<span class="msg-time">${esc(when)}</span>` : "";
  if (m.role === "user") {
    const imgs = (m.images || [])
      .map(
        (im) =>
          `<img class="msg-img" src="${esc(im.dataUrl || "")}" alt="${esc(im.name || "截图")}" />`
      )
      .join("");
    const body = `${m.text ? esc(m.text) : ""}${imgs ? `<div class="msg-imgs">${imgs}</div>` : ""}`;
    return `<div class="msg user" id="msg-${m.id}"><div class="msg-avatar">${icon("user", 15)}</div><div class="msg-body"><div class="msg-name">你${timeHtml}</div><div class="bubble">${body}</div></div></div>`;
  }
  const tools = (m.tools || []).map((t) => `<div class="tool-call">${icon("wrench", 13)}<span>${esc(t.name)}</span></div>`).join("");
  const shown = m.textShown ?? m.text;
  const body = m.pending && !shown ? '<span class="typing"></span>' : esc(shown);
  return `<div class="msg" id="msg-${m.id}"><div class="msg-avatar">${icon("sparkles", 15)}</div><div class="msg-body"><div class="msg-name">Claude${timeHtml}</div>${thinkHtml(m)}${tools}<div class="bubble" id="bubble-${m.id}">${body}</div></div></div>`;
}

function emptyChatHtml(active) {
  return `<div class="chat-empty project-ready">
    <div class="pr-media"><img src="${codeHero}" alt="代码工作台" /></div>
    <div class="pr-copy">
      <span class="pr-kicker">${icon("circle-check", 13)} 项目已就绪</span>
      <h2>${esc(active.name)}</h2>
      <p>直接告诉 Claude 你想做什么，或从下方快捷指令开始。例如「把首页改成深色卡片风格」或「给后端加一个用户列表接口」。</p>
      <div class="pr-chips">
        <span>${icon("message-square", 13)} 读写代码</span>
        <span>${icon("image", 13)} 粘贴截图</span>
        <span>${icon("git-branch", 13)} 版本可回溯</span>
      </div>
    </div>
  </div>`;
}

/** 读 File 为纯 base64（去掉 data: 前缀）。 */
function fileToBase64(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const s = String(reader.result || "");
      resolve(s.slice(s.indexOf(",") + 1));
    };
    reader.onerror = () => reject(reader.error || new Error("读取图片失败"));
    reader.readAsDataURL(file);
  });
}

/** 重绘输入框上方的截图缩略图条。移除某张后只重绘这一条，不动输入框内容。 */
function renderPasteStrip() {
  const host = document.getElementById("pasteStrip");
  if (!host) return;
  if (!S.pastedImages.length) {
    host.hidden = true;
    host.innerHTML = "";
    return;
  }
  host.hidden = false;
  host.innerHTML = S.pastedImages
    .map(
      (im, i) => `<div class="paste-chip" title="${esc(im.path || im.name)}">
        <img src="${esc(im.dataUrl || "")}" alt="${esc(im.name || "截图")}" />
        <button class="paste-x" type="button" data-paste-remove="${i}" title="移除这张截图">${icon("x", 11)}</button>
      </div>`
    )
    .join("");
  host.querySelectorAll("[data-paste-remove]").forEach((b) => {
    b.onclick = () => {
      S.pastedImages.splice(Number(b.dataset.pasteRemove), 1);
      renderPasteStrip();
    };
  });
}

/** 把剪贴板图片存进项目 `.forge/paste/`，返回 {path,name,dataUrl}（原型 / UI 指令框共用）。 */
async function savePastedImageFile(file, projectPath) {
  const b64 = await fileToBase64(file);
  const ext = (file.type.split("/")[1] || "png").replace("jpeg", "jpg");
  const saved = await invoke("save_paste_image", { project: projectPath, data: b64, ext });
  return {
    path: saved.path,
    name: saved.name,
    dataUrl: `data:${file.type || "image/png"};base64,${b64}`,
  };
}

/** 通用截图缩略图条：原型 / UI 对话框和对话 tab 一样的可移除 chip。 */
function renderAttachStrip(host, list, onChange) {
  if (!host) return;
  if (!list.length) {
    host.hidden = true;
    host.innerHTML = "";
    return;
  }
  host.hidden = false;
  host.innerHTML = list
    .map(
      (im, i) => `<div class="paste-chip" title="${esc(im.path || im.name)}">
        <img src="${esc(im.dataUrl || "")}" alt="${esc(im.name || "截图")}" />
        <button class="paste-x" type="button" data-paste-remove="${i}" title="移除这张截图">${icon("x", 11)}</button>
      </div>`
    )
    .join("");
  host.querySelectorAll("[data-paste-remove]").forEach((b) => {
    b.onclick = () => {
      list.splice(Number(b.dataset.pasteRemove), 1);
      onChange?.();
    };
  });
}

/** 文本 + 截图路径：发给 Claude 时附上图片路径，让它先 Read 再看图。 */
function withImageAttachments(text, images) {
  if (!images || !images.length) return text;
  return `${text || "请查看我粘贴的截图。"}\n\n【截图附件】\n${images
    .map((im, i) => `${i + 1}. ${im.path}`)
    .join("\n")}\n请先用 Read 工具逐张打开这些图片，看清内容后再执行。`;
}

// =====================================================================
// 新能力：对话验收闭环 / UI 审查 / 上下文预算与速览卡 / 工具任务中心 / 设计规范预设
// =====================================================================

/** 把一段文本填进对话输入框并切到对话页（UI 审查 / 设计检查回填用）。 */
function fillChatPrompt(text, okMsg = "") {
  if (!S.active) {
    toast("请先选择项目", "error");
    return;
  }
  S.toolsOpen = false;
  S.toolPage = "";
  S.tab = "chat";
  renderApp();
  requestAnimationFrame(() => {
    const input = document.getElementById("promptInput");
    if (!input) return;
    input.value = text;
    input.style.height = "auto";
    input.style.height = Math.min(input.scrollHeight, 240) + "px";
    input.focus();
    input.setSelectionRange(0, 0);
    input.scrollTop = 0;
    if (okMsg) toast(okMsg, "success");
  });
}

// ---------- 1. 对话验收闭环 ----------
const acceptByPath = new Map();
function acceptState(path) {
  if (!acceptByPath.has(path)) {
    acceptByPath.set(path, { report: null, prev: null, busy: false, error: "", fixing: false, compare: null });
  }
  return acceptByPath.get(path);
}
function fmtMs(ms) {
  const n = Math.max(0, Number(ms) || 0);
  return n >= 1000 ? `${(n / 1000).toFixed(1)}s` : `${n}ms`;
}
function verifyStatusLabel(s) {
  return s === "pass" ? "通过" : s === "fail" ? "失败" : "跳过";
}
function renderChatVerifyCard(path) {
  const host = document.getElementById("chatVerifyCard");
  if (!host) return;
  if (S.active?.path !== path) {
    host.innerHTML = "";
    host.hidden = true;
    return;
  }
  const st = acceptState(path);
  const r = st.report;
  host.hidden = false;
  if (!r && !st.busy && !st.error) {
    host.innerHTML = "";
    host.hidden = true;
    return;
  }
  let body = "";
  if (st.busy) {
    body += `<div class="acc-running"><span class="spinner"></span> 正在执行本地构建 / 测试 / lint（离线）…</div>`;
  }
  if (st.error) {
    body += `<div class="acc-error">${icon("triangle-alert", 14)} ${esc(st.error)}</div>`;
  }
  if (r) {
    const checks = Array.isArray(r.checks) ? r.checks : [];
    const compare = st.compare;
    body += `<div class="acc-verdict ${r.ok ? "pass" : "fail"}">
      ${icon(r.ok ? "circle-check" : "circle-x", 15)}
      <b>${r.ok ? "本地验收通过" : `${r.failed} 项未通过`}</b>
      <span class="acc-meta">${esc(r.projectTypeLabel || r.projectType || "")} · 通过 ${r.passed} · 失败 ${r.failed} · 跳过 ${r.skipped} · 用时 ${esc(fmtMs(r.durationMs))}${r.ranAt ? ` · ${esc(r.ranAt)}` : ""}</span>
    </div>`;
    if (compare) {
      const delta = (compare.beforeFailed || 0) - (compare.afterFailed || 0);
      const fixed = compare.fixed || [];
      const still = compare.stillFailed || [];
      body += `<div class="acc-compare ${delta > 0 ? "better" : delta < 0 ? "worse" : ""}">
        ${icon(delta > 0 ? "circle-check" : "history", 13)}
        <span>修复对比：上次失败 ${compare.beforeFailed} 项 → 本次失败 ${compare.afterFailed} 项${delta > 0 ? `（已修复 ${fixed.length} 项）` : delta < 0 ? `（新增失败 ${Math.abs(delta)} 项）` : "（失败数未变）"}</span>
        ${fixed.length ? `<div class="acc-compare-list">已修复：${fixed.map((x) => `<span>${esc(x)}</span>`).join("")}</div>` : ""}
        ${still.length ? `<div class="acc-compare-list bad">仍失败：${still.map((x) => `<span>${esc(x)}</span>`).join("")}</div>` : ""}
      </div>`;
    }
    body += `<div class="acc-checks">${checks.map((c) => {
      const cls = c.status === "pass" ? "ok" : c.status === "fail" ? "bad" : "skip";
      const ico = c.status === "pass" ? "circle-check" : c.status === "fail" ? "circle-x" : "info";
      const hasOut = !!(c.output && String(c.output).trim());
      return `<div class="acc-check ${cls}">
        <span class="acc-ico">${icon(ico, 14)}</span>
        <div class="acc-body">
          <div class="acc-row"><b>${esc(c.label || c.id)}</b><span class="acc-st">${verifyStatusLabel(c.status)}${c.timedOut ? " · 超时" : ""}</span><span class="acc-dur">${esc(fmtMs(c.durationMs))}</span></div>
          <div class="acc-cmd"><code>${esc(c.command || "")}</code>${c.exitCode != null ? ` · 退出码 ${esc(String(c.exitCode))}` : ""}</div>
          ${c.hint ? `<div class="acc-hint">${esc(c.hint)}</div>` : ""}
          ${c.status === "fail" ? `<button class="btn-sm acc-item-retry" type="button" data-acc="retry-one" data-id="${esc(c.id)}" ${st.busy ? "disabled" : ""}>${icon("rotate-ccw", 11)} 单项重跑</button>` : ""}
          ${hasOut ? `<details class="acc-out"><summary>查看命令 / 退出码 / 日志片段</summary><pre>${esc(String(c.output))}</pre></details>` : ""}
        </div>
      </div>`;
    }).join("")}</div>`;
  }
  const failed = !!(r && !r.ok);
  body += `<div class="acc-actions">
    <button class="btn-sm" data-acc="run" ${st.busy ? "disabled" : ""}>${icon("refresh-cw", 12)} ${r ? "重跑" : "开始验收"}</button>
    ${failed ? `<button class="btn-sm" data-acc="run-failed" ${st.busy ? "disabled" : ""}>${icon("rotate-ccw", 12)} 仅重跑失败项</button>` : ""}
    ${failed ? `<button class="btn btn-primary btn-sm" data-acc="fix" ${st.busy || chatState(path).chatting ? "disabled" : ""}>${icon("wrench", 13)} 发给 Claude 修复</button>` : ""}
    <span class="acc-note">${r ? esc(r.summary || "") : "验收只执行项目本地命令，不联网"}</span>
  </div>
  ${failed ? `<div class="acc-gate">${icon("triangle-alert", 13)} 本地验收未通过：${r.failed} 项。修复或重跑失败项后再收尾，门禁会阻止带失败项结束迭代。</div>` : ""}`;
  host.innerHTML = `<div class="acc-card">
    <div class="acc-head"><span class="acc-title">${icon("shield-check", 14)} 对话验收</span><span class="acc-sub">自动运行构建 / 测试 / lint</span></div>
    ${body}
  </div>`;
  host.querySelector('[data-acc="run"]')?.addEventListener("click", () => void runChatVerify(path));
  host.querySelector('[data-acc="run-failed"]')?.addEventListener("click", () => {
    const ids = (r?.checks || []).filter((c) => c.status === "fail").map((c) => c.id);
    void runChatVerify(path, { onlyIds: ids });
  });
  host.querySelectorAll('[data-acc="retry-one"]').forEach((btn) => {
    btn.addEventListener("click", () => void runChatVerify(path, { onlyIds: [btn.dataset.id] }));
  });
  host.querySelector('[data-acc="fix"]')?.addEventListener("click", () => sendVerifyFix(path));
}

function buildVerifyFixPrompt(report) {
  const failed = (report.checks || []).filter((c) => c.status === "fail");
  let out = "本地验收（构建 / 测试 / lint）发现以下失败项，请逐项定位并修复，修完自检不要破坏已有功能：\n\n";
  for (const c of failed) {
    out += `### ${c.label}（\`${c.command || ""}\`）\n`;
    out += c.timedOut ? "- 结果：超时被中止\n" : `- 退出码：${c.exitCode != null ? c.exitCode : "未知"}\n`;
    const txt = String(c.output || "").trim();
    if (txt) {
      const clipped = txt.length > 1800 ? `${txt.slice(0, 600)}\n…\n${txt.slice(-1100)}` : txt;
      out += `- 输出：\n\`\`\`\n${clipped}\n\`\`\`\n`;
    }
    out += "\n";
  }
  out += "修复后我会重新运行验收对比结果。只修改必要代码，不要删除测试或绕过检查。";
  return out;
}

async function runChatVerify(path, { auto = false, compareBase = null, onlyIds = null } = {}) {
  if (!path) return;
  const st = acceptState(path);
  if (st.busy) return;
  const before = compareBase || st.report;
  if (before && !before.ok && compareBase === null && st.report) st.prev = st.report;
  st.busy = true;
  st.error = "";
  st.compare = null;
  renderChatVerifyCard(path);
  try {
    const report = await invoke("run_verification", {
      project: path,
      timeoutSecs: Number(S.boot?.verifyTimeoutSecs) || 180,
      onlyIds: onlyIds && onlyIds.length ? onlyIds : null,
    });
    if (before && before.ranAt && before !== report) {
      const beforeMap = new Map((before.checks || []).map((c) => [c.id, c]));
      const afterMap = new Map((report.checks || []).map((c) => [c.id, c]));
      const fixed = [];
      const still = [];
      for (const [id, c] of beforeMap) {
        if (c.status !== "fail") continue;
        const now = afterMap.get(id);
        if (now && now.status === "pass") fixed.push(c.label || id);
        else if (now && now.status === "fail") still.push(c.label || id);
      }
      const newFailed = [];
      for (const [id, c] of afterMap) {
        if (c.status === "fail" && beforeMap.get(id)?.status !== "fail") newFailed.push(c.label || id);
      }
      st.compare = {
        beforeFailed: before.failed || 0,
        afterFailed: report.failed || 0,
        fixed,
        stillFailed: [...still, ...newFailed],
      };
    }
    st.report = report;
    st.prev = before || null;
    st.fixing = false;
    if (report.ok) {
      if (!auto) toast("本地验收通过", "success");
    } else if (!auto) {
      toast(`本地验收未通过：${report.failed} 项`, "error");
    } else {
      toast(`自动验收：${report.failed} 项失败，可一键发给 Claude 修复`, "error");
      notifyDone("本地验收未通过", `${projectName(path)}：${report.summary || ""}`);
    }
    if (auto && report.ok) notifyDone("本地验收通过", `${projectName(path)}：${report.summary || ""}`);
  } catch (e) {
    st.error = String(e);
    st.fixing = false;
    toast(`本地验收失败：${String(e).split("\n")[0]}`, "error");
  } finally {
    st.busy = false;
    renderChatVerifyCard(path);
  }
}

function sendVerifyFix(path) {
  const st = acceptState(path);
  if (!st.report || st.report.ok) {
    toast("当前没有需要修复的失败项", "info");
    return;
  }
  if (chatState(path).chatting) {
    toast("当前对话还在进行中，等这一轮结束再发给 Claude 修复", "info");
    return;
  }
  if (S.active?.path !== path) {
    toast("请先切回该项目再修复", "error");
    return;
  }
  const input = document.getElementById("promptInput");
  if (!input) return;
  st.fixing = true;
  input.value = buildVerifyFixPrompt(st.report);
  input.style.height = "auto";
  input.style.height = Math.min(input.scrollHeight, 240) + "px";
  input.focus();
  toast("已把失败项与输出填入对话，正在发给 Claude 修复", "success");
  sendMessage();
}

/** 对话 / 原型生成结束后自动验收（受设置页开关控制）。 */
function autoVerifyAfterTurn(path) {
  if (!path) return;
  const st = acceptState(path);
  const should = S.boot?.verifyAuto !== false || st.fixing;
  if (!should) {
    st.fixing = false;
    return;
  }
  setTimeout(() => {
    if (!S.projects.some((p) => p.path === path)) return;
    void runChatVerify(path, { auto: true });
  }, 350);
}

// ---------- 2. 上下文预算与摘要压缩 ----------
function roughTokens(text) {
  let cjk = 0;
  let other = 0;
  for (const ch of String(text || "")) {
    const c = ch.codePointAt(0);
    if ((c >= 0x2e80 && c <= 0x9fff) || (c >= 0xff00 && c <= 0xffef) || (c >= 0x3000 && c <= 0x303f)) cjk++;
    else if (!/\s/.test(ch)) other++;
  }
  return cjk + Math.ceil(other / 4);
}
function localEstimateContext(session, budget, summary) {
  let user = 0, assistant = 0, thinking = 0;
  for (const m of session.messages || []) {
    const t = roughTokens(m.text || "");
    if (m.role === "user") user += t; else assistant += t;
    thinking += roughTokens(m.thinking || "");
  }
  const sum = roughTokens(summary || "");
  const overhead = (session.messages || []).length * 12 + 1600;
  const used = user + assistant + thinking + sum + overhead;
  const b = Math.max(1000, Number(budget) || 200000);
  const percent = Math.round((used / b) * 1000) / 10;
  return {
    usedTokens: used,
    budget: b,
    percent,
    thresholdPercent: 70,
    overThreshold: percent >= 70,
    messageCount: (session.messages || []).length,
    suggestion: percent >= 90
      ? "上下文接近上限：建议立即生成摘要并压缩历史，保留最近轮次与关键结论。"
      : percent >= 70
        ? "上下文已超过提醒阈值：建议生成摘要并压缩较早的对话记录。"
        : "上下文用量正常。",
  };
}
function fmtTokens(n) {
  const v = Number(n) || 0;
  return v >= 1000 ? `${(v / 1000).toFixed(1)}K` : String(v);
}
function renderContextBudgetDom(path) {
  const el = document.getElementById("ctxBudget");
  if (!el || S.active?.path !== path) return;
  const session = chatState(path);
  const est = session.estimate;
  if (!est) {
    el.innerHTML = `<div class="ctxbar-top"><span class="ctxbar-label">${icon("list-tree", 13)} 上下文预算</span><span class="ctxbar-num">估算中…</span></div><div class="ctxbar-track"><div class="ctxbar-fill" style="width:0%"></div></div>`;
    return;
  }
  const pct = Math.max(0, Math.min(100, Number(est.percent) || 0));
  const over = !!est.overThreshold;
  el.innerHTML = `<div class="ctxbar-top">
      <span class="ctxbar-label">${icon("list-tree", 13)} 上下文预算</span>
      <span class="ctxbar-num ${over ? "over" : ""}">≈ ${esc(fmtTokens(est.usedTokens))} / ${esc(fmtTokens(est.budget))} tokens · ${esc(String(est.percent))}%</span>
    </div>
    <div class="ctxbar-track" title="提醒阈值 ${esc(String(est.thresholdPercent || 70))}%">
      <div class="ctxbar-fill ${over ? "over" : pct >= 45 ? "warn" : ""}" style="width:${pct}%"></div>
      <div class="ctxbar-thresh" style="left:${esc(String(est.thresholdPercent || 70))}%"></div>
    </div>
    ${over ? `<div class="ctxbar-warn">${icon("triangle-alert", 12)} ${esc(est.suggestion || "上下文已超过阈值，建议压缩历史")}<button class="ctxbar-link" type="button" id="ctxWarnCompress">立即压缩</button></div>` : ""}`;
  el.querySelector("#ctxWarnCompress")?.addEventListener("click", () => void compressContext(path));
  const btn = document.getElementById("chatCompressBtn");
  if (btn) {
    btn.classList.toggle("attention", over);
    btn.title = over ? "上下文已超过阈值：生成摘要并压缩历史" : "生成摘要并压缩较早的历史";
  }
}
async function refreshContextBudget(path) {
  if (!path) return;
  const session = chatState(path);
  const messages = (session.messages || []).map((m) => ({ role: m.role || "assistant", text: String(m.text || ""), thinking: String(m.thinking || "") }));
  const budget = Number(S.boot?.contextBudget) || 200000;
  session.estimate = localEstimateContext(session, budget, session.summary);
  renderContextBudgetDom(path);
  try {
    const est = await invoke("estimate_context", { messages, budget, summary: session.summary || "" });
    if (est && typeof est === "object") {
      session.estimate = est;
      if (S.active?.path === path) renderContextBudgetDom(path);
    }
  } catch (e) {
    /* 用本地估算兜底 */
  }
}
const ctxBudgetTimers = new Map();
function scheduleContextBudget(path, delay = 250) {
  if (!path) return;
  clearTimeout(ctxBudgetTimers.get(path));
  ctxBudgetTimers.set(path, setTimeout(() => {
    ctxBudgetTimers.delete(path);
    void refreshContextBudget(path);
  }, delay));
}
function renderCtxSummaryBox(path) {
  const box = document.getElementById("ctxSummaryBox");
  if (!box) return;
  const session = chatState(path);
  if (!session.summary) {
    box.hidden = true;
    box.innerHTML = "";
    return;
  }
  const preview = session.summary.replace(/^#.*$/gm, "").replace(/\s+/g, " ").trim().slice(0, 120);
  box.hidden = false;
  box.innerHTML = `<div class="ctxsum-head">${icon("file-text", 13)} <b>已压缩的历史摘要</b><span>较早消息已折叠为下面的摘要</span>
      <span class="ctxsum-actions"><button class="btn-sm" id="ctxSumView">查看/编辑</button><button class="btn-sm" id="ctxSumClear">清除摘要</button></span>
    </div>
    <div class="ctxsum-preview">${esc(preview || "（摘要为空）")}…</div>`;
  box.querySelector("#ctxSumView")?.addEventListener("click", () => openSummaryModal(path));
  box.querySelector("#ctxSumClear")?.addEventListener("click", async () => {
    try {
      await invoke("context_summary_clear", { project: path });
      if (S.active?.path === path) {
        session.summary = "";
        session.compressed = false;
        renderCtxSummaryBox(path);
        void refreshContextBudget(path);
      }
      toast("已清除本地对话摘要", "success");
    } catch (e) {
      toast(`清除摘要失败：${e}`, "error");
    }
  });
}
async function compressContext(path) {
  const session = chatState(path);
  if (!path) return;
  if (session.chatting) {
    toast("对话进行中，等这一轮结束再压缩", "info");
    return;
  }
  const messages = (session.messages || []).map((m) => ({ role: m.role || "assistant", text: String(m.text || ""), thinking: String(m.thinking || "") }));
  if (messages.length <= 4) {
    toast("对话还很短，不需要压缩", "info");
    return;
  }
  const btn = document.getElementById("chatCompressBtn");
  if (btn) btn.disabled = true;
  try {
    const keepRecent = 4;
    const res = await invoke("generate_context_summary", { project: path, messages, keepRecent });
    if (S.active?.path !== path) return;
    const keep = Math.min(keepRecent, session.messages.length);
    session.messages = session.messages.slice(session.messages.length - keep);
    session.summary = res?.summary || "";
    session.compressed = true;
    renderChat(document.getElementById("viewContainer"));
    toast(`已生成摘要并压缩 ${res?.droppedCount ?? 0} 条较早消息`, "success");
  } catch (e) {
    toast(`压缩上下文失败：${e}`, "error");
  } finally {
    if (btn) btn.disabled = false;
  }
}
function openSummaryModal(path) {
  const session = chatState(path);
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `<div class="modal" style="width:640px">
    <div class="modal-head"><div><h2>对话摘要</h2><div class="field-hint">保存在项目 .forge/context/summary.md，可查看、编辑、清除</div></div><button class="icon-btn" id="sumClose">${icon("x", 16)}</button></div>
    <div class="modal-body">
      <textarea id="sumEditor" class="brief-editor" rows="16">${esc(session.summary || "")}</textarea>
    </div>
    <div class="modal-foot">
      <button class="btn btn-ghost" id="sumClear">清除</button>
      <div style="flex:1"></div>
      <button class="btn btn-ghost" id="sumCancel">取消</button>
      <button class="btn btn-primary" id="sumSave">保存</button>
    </div>
  </div>`;
  document.body.appendChild(overlay);
  const close = () => overlay.remove();
  overlay.querySelector("#sumClose").onclick = close;
  overlay.querySelector("#sumCancel").onclick = close;
  overlay.querySelector("#sumSave").onclick = async () => {
    const md = overlay.querySelector("#sumEditor").value;
    try {
      await invoke("context_summary_save", { project: path, markdown: md });
      if (S.active?.path === path) {
        session.summary = md.trim();
        session.compressed = !!session.summary;
        renderCtxSummaryBox(path);
        void refreshContextBudget(path);
      }
      close();
      toast("对话摘要已保存", "success");
    } catch (e) {
      toast(`保存摘要失败：${e}`, "error");
    }
  };
  overlay.querySelector("#sumClear").onclick = async () => {
    try {
      await invoke("context_summary_clear", { project: path });
      if (S.active?.path === path) {
        session.summary = "";
        session.compressed = false;
        renderCtxSummaryBox(path);
        void refreshContextBudget(path);
      }
      close();
      toast("已清除对话摘要", "success");
    } catch (e) {
      toast(`清除摘要失败：${e}`, "error");
    }
  };
}

// ---------- 3. 项目速览卡 ----------
const briefByPath = new Map();
async function readProjectBrief(path, { generate = false } = {}) {
  if (!path) return null;
  if (!generate && briefByPath.has(path)) return briefByPath.get(path);
  try {
    let data = await invoke("project_brief_read", { project: path });
    if (!data || !data.exists) {
      if (!generate && briefByPath.has(path)) return briefByPath.get(path);
      const g = await invoke("generate_project_brief", { project: path });
      data = { exists: true, markdown: g?.markdown || "", path: g?.path || "", updatedAt: g?.generatedAt || "" };
    }
    briefByPath.set(path, data);
    return data;
  } catch (e) {
    return briefByPath.get(path) || { exists: false, markdown: "", path: "", updatedAt: "", error: String(e) };
  }
}
async function refreshChatBriefMini(path) {
  const el = document.getElementById("ctxBriefMini");
  if (!el || S.active?.path !== path) return;
  const data = await readProjectBrief(path);
  if (S.active?.path !== path) return;
  if (!data || !data.exists || !data.markdown) {
    el.hidden = true;
    el.innerHTML = "";
    return;
  }
  const lines = String(data.markdown).split("\n");
  const stackIdx = lines.findIndex((l) => /^##\s*技术栈/.test(l));
  let stack = "";
  if (stackIdx >= 0) {
    const picked = [];
    for (let i = stackIdx + 1; i < lines.length && picked.length < 3; i++) {
      const l = lines[i].trim();
      if (l.startsWith("## ")) break;
      if (l.startsWith("- ")) picked.push(l.slice(2));
    }
    stack = picked.join(" · ");
  }
  if (!stack) {
    const firstBody = lines.find((l) => l.trim() && !l.startsWith("#") && !l.startsWith(">"));
    stack = String(firstBody || "本地扫描生成的项目速览").slice(0, 80);
  }
  el.hidden = false;
  el.innerHTML = `<div class="brief-mini-main">${icon("file-text", 14)}<b>项目速览卡</b><span title="${esc(stack)}">${esc(stack)}</span></div>
    <div class="brief-mini-actions"><button class="btn-sm" id="briefMiniOpen">查看 / 编辑</button><button class="btn-sm" id="briefMiniInsert">插入对话</button></div>`;
  el.querySelector("#briefMiniOpen")?.addEventListener("click", () => openBriefModal(path));
  el.querySelector("#briefMiniInsert")?.addEventListener("click", () => insertBriefPrompt(path));
}
function insertBriefPrompt(path) {
  const data = briefByPath.get(path);
  if (!data || !data.exists || !data.markdown) {
    toast("还没有项目速览卡，请先查看并生成", "info");
    return;
  }
  fillChatPrompt(`【项目速览卡】\n${data.markdown}\n\n请先阅读这份项目速览，再按我的需求继续。`, "项目速览卡已插入对话输入框");
}
async function openBriefModal(path) {
  const data = await readProjectBrief(path, { generate: true });
  const overlay = document.createElement("div");
  overlay.className = "overlay brief-overlay";
  overlay.innerHTML = `<div class="modal" style="width:720px">
    <div class="modal-head">
      <div><h2>项目速览卡</h2><div class="field-hint">本地只读扫描生成 · 保存在项目 .forge/project-brief.md${data?.updatedAt ? ` · 更新于 ${esc(data.updatedAt)}` : ""}</div></div>
      <button class="icon-btn" id="briefClose">${icon("x", 16)}</button>
    </div>
    <div class="modal-body">
      <div class="brief-toolbar">
        <button class="btn-sm" id="briefRegen">${icon("refresh-cw", 13)} 重新扫描生成</button>
        <button class="btn-sm" id="briefInsert">${icon("message-square", 13)} 插入对话</button>
        <button class="btn-sm danger" id="briefDel">${icon("trash-2", 13)} 清除速览卡</button>
        <span class="brief-path">${esc(data?.path || "")}</span>
      </div>
      <textarea id="briefEditor" class="brief-editor" rows="20" placeholder="还没有项目速览卡，点「重新扫描生成」即可扫描本地文件生成">${esc(data?.markdown || "")}</textarea>
    </div>
    <div class="modal-foot">
      <div style="flex:1"></div>
      <button class="btn btn-ghost" id="briefCancel">关闭</button>
      <button class="btn btn-primary" id="briefSave">${icon("save", 14)} 保存</button>
    </div>
  </div>`;
  document.body.appendChild(overlay);
  const close = () => overlay.remove();
  const editor = overlay.querySelector("#briefEditor");
  overlay.querySelector("#briefClose").onclick = close;
  overlay.querySelector("#briefCancel").onclick = close;
  overlay.querySelector("#briefRegen").onclick = async () => {
    try {
      const g = await invoke("generate_project_brief", { project: path });
      const next = { exists: true, markdown: g?.markdown || "", path: g?.path || "", updatedAt: g?.generatedAt || "" };
      briefByPath.set(path, next);
      editor.value = next.markdown;
      toast("已重新扫描并生成速览卡", "success");
      void refreshChatBriefMini(path);
    } catch (e) {
      toast(`生成速览卡失败：${e}`, "error");
    }
  };
  overlay.querySelector("#briefInsert").onclick = () => {
    const md = editor.value.trim();
    if (!md) return toast("速览卡是空的", "info");
    briefByPath.set(path, { ...(briefByPath.get(path) || {}), exists: true, markdown: md });
    close();
    insertBriefPrompt(path);
  };
  overlay.querySelector("#briefDel").onclick = async () => {
    try {
      await invoke("project_brief_clear", { project: path });
      briefByPath.set(path, { exists: false, markdown: "", path: data?.path || "", updatedAt: "" });
      editor.value = "";
      void refreshChatBriefMini(path);
      toast("已清除项目速览卡", "success");
    } catch (e) {
      toast(`清除速览卡失败：${e}`, "error");
    }
  };
  overlay.querySelector("#briefSave").onclick = async () => {
    const md = editor.value;
    try {
      const saved = await invoke("project_brief_save", { project: path, markdown: md });
      briefByPath.set(path, { exists: true, markdown: md, path: saved?.path || data?.path || "", updatedAt: saved?.updatedAt || "" });
      void refreshChatBriefMini(path);
      toast("项目速览卡已保存", "success");
    } catch (e) {
      toast(`保存速览卡失败：${e}`, "error");
    }
  };
}

// ---------- 4. UI 审查（本地注入脚本） ----------
const auditByPath = new Map();
let auditReqSeq = 0;
const UI_AUDIT_RULE_LABEL = {
  contrast: "对比度",
  "image-alt": "图片 alt",
  "aria-name": "ARIA 名称",
  "form-label": "表单标签",
  overflow: "横向溢出",
  "tap-target": "点击区",
  "fixed-width": "响应式",
};
function auditState(path) {
  if (!auditByPath.has(path)) {
    auditByPath.set(path, { open: false, loading: false, issues: [], total: 0, counts: {}, activeIndex: -1, requestId: "", error: "", scope: "proto", frameId: "protoFrame", pageLabel: "" });
  }
  return auditByPath.get(path);
}
function withUiAudit(html) {
  if (!html || String(html).includes("data-forge-ui-audit")) return html;
  const safe = String(uiAuditScript || "").replace(/<\/script/gi, "<\\/script");
  if (!safe) return html;
  const tag = `<script data-forge-ui-audit="1">${safe}<\/script>`;
  return /<\/body\s*>/i.test(html)
    ? html.replace(/<\/body\s*>/i, () => tag + "</body>")
    : html + tag;
}
function auditHostFor(scope) {
  return document.getElementById(scope === "proto" ? "protoAuditHost" : "uiStageAuditHost");
}
function postToFrame(frameId, msg) {
  const frame = document.getElementById(frameId);
  if (!frame || !frame.contentWindow) return false;
  try {
    frame.contentWindow.postMessage(msg, "*");
    return true;
  } catch (e) {
    return false;
  }
}
function auditPanelHtml(st) {
  let body = "";
  if (st.loading) {
    body = `<div class="uap-empty"><span class="spinner"></span> 正在扫描页面 DOM…</div>`;
  } else if (st.error) {
    body = `<div class="uap-error">${icon("triangle-alert", 14)} ${esc(st.error)}</div>`;
  } else if (!st.issues.length) {
    body = `<div class="uap-empty ok">${icon("circle-check", 16)} 没有发现明显问题（对比度 / ARIA / 溢出 / 点击区 / 响应式都已检查）</div>`;
  } else {
    body = st.issues.map((it, i) => `<button class="uap-issue ${it.severity === "error" ? "err" : "warn"} ${st.activeIndex === i ? "active" : ""}" data-audit-index="${i}" type="button">
        <span class="uap-issue-top"><span class="uap-rule">${esc(UI_AUDIT_RULE_LABEL[it.rule] || it.rule)}</span><b>${esc(it.title || it.rule)}</b></span>
        <span class="uap-msg">${esc(it.message || "")}</span>
        <span class="uap-sel">${esc(it.selector || it.tag || "")}${it.rect ? ` · ${it.rect.width}×${it.rect.height}` : ""}</span>
        <span class="uap-sug">建议：${esc(it.suggestion || "")}</span>
      </button>`).join("");
  }
  return `<aside class="ui-audit-panel" aria-label="UI 审查结果">
    <div class="uap-head">
      <b>${icon("scan-line", 14)} UI 审查</b>
      <span class="uap-count">${st.issues.length ? `${st.issues.length} 个问题` : ""}</span>
      <button class="icon-btn" data-audit-act="close" title="关闭">${icon("x", 14)}</button>
    </div>
    <div class="uap-actions">
      <button class="btn-sm" data-audit-act="run" type="button">${icon("refresh-cw", 12)} 重新扫描</button>
      <button class="btn-sm" data-audit-act="clear-hl" type="button">清除高亮</button>
      <span class="uap-scope">${esc(st.pageLabel || "")}</span>
    </div>
    <div class="uap-body">${body}</div>
    <div class="uap-foot">
      <button class="btn btn-primary btn-sm" data-audit-act="fix" type="button" ${st.issues.length && !st.loading ? "" : "disabled"}>${icon("wrench", 13)} 让 Claude 按清单修复</button>
      <span class="uap-note">点击问题高亮定位对应元素；审查脚本随应用本地打包</span>
    </div>
  </aside>`;
}
function renderAuditPanel(path) {
  if (!path) return;
  const st = auditState(path);
  for (const scope of ["proto", "ui"]) {
    const host = auditHostFor(scope);
    if (!host) continue;
    if (st.open && st.scope === scope && S.active?.path === path) {
      host.classList.add("open");
      host.innerHTML = auditPanelHtml(st);
      host.querySelectorAll("[data-audit-act]").forEach((btn) => {
        btn.onclick = () => {
          const act = btn.dataset.auditAct;
          if (act === "close") {
            st.open = false;
            postToFrame(st.frameId, { type: "forge-ui-audit-clear" });
            renderAuditPanel(path);
          } else if (act === "run") {
            runUiAudit(path, st.frameId, st.scope, st.pageLabel);
          } else if (act === "clear-hl") {
            postToFrame(st.frameId, { type: "forge-ui-audit-clear" });
            st.activeIndex = -1;
            renderAuditPanel(path);
          } else if (act === "fix") {
            void applyAuditFix(path);
          }
        };
      });
      host.querySelectorAll(".uap-issue").forEach((el) => {
        el.onclick = () => {
          const idx = Number(el.dataset.auditIndex);
          st.activeIndex = idx;
          const issue = st.issues[idx];
          postToFrame(st.frameId, { type: "forge-ui-audit-highlight", index: idx, label: issue?.title || "" });
          renderAuditPanel(path);
        };
      });
    } else {
      host.classList.remove("open");
      host.innerHTML = "";
    }
  }
}
function runUiAudit(path, frameId, scope, pageLabel) {
  if (!path) return;
  const st = auditState(path);
  st.open = true;
  st.loading = true;
  st.error = "";
  st.issues = [];
  st.total = 0;
  st.counts = {};
  st.activeIndex = -1;
  st.scope = scope;
  st.frameId = frameId;
  st.pageLabel = pageLabel || "";
  st.requestId = `audit-${Date.now()}-${++auditReqSeq}`;
  const reqId = st.requestId;
  const ok = postToFrame(frameId, { type: "forge-ui-audit-run", requestId: reqId });
  if (!ok) {
    st.loading = false;
    st.error = "预览还没加载完成，等页面显示出来后再点「UI 审查」";
  }
  renderAuditPanel(path);
  setTimeout(() => {
    if (st.requestId === reqId && st.loading) {
      st.loading = false;
      st.error = "审查脚本没有响应（预览 iframe 可能还在加载或已被刷新），请稍后重新扫描";
      if (S.active?.path === path) renderAuditPanel(path);
    }
  }, 5000);
}
function toggleUiAudit(path, frameId, scope, pageLabel) {
  const st = auditState(path);
  if (st.open && st.scope === scope) {
    st.open = false;
    postToFrame(frameId, { type: "forge-ui-audit-clear" });
    renderAuditPanel(path);
    return;
  }
  runUiAudit(path, frameId, scope, pageLabel);
}
async function applyAuditFix(path) {
  const st = auditState(path);
  if (!st.issues.length) return;
  try {
    const prompt = await invoke("ui_audit_fix_prompt", {
      issues: st.issues,
      pageLabel: st.pageLabel || "",
    });
    fillChatPrompt(String(prompt || ""), "UI 审查问题与元素信息已填入对话");
  } catch (e) {
    toast(`生成修复清单失败：${e}`, "error");
  }
}
function handleUiAuditMessage(d) {
  if (!d || typeof d !== "object") return;
  if (d.type === "forge-ui-audit-result") {
    const path = S.active?.path;
    if (!path) return;
    const st = auditState(path);
    if (!st.open) return;
    if (st.requestId && d.requestId && st.requestId !== d.requestId) return;
    st.loading = false;
    st.issues = Array.isArray(d.issues) ? d.issues : [];
    st.total = Number(d.total) || st.issues.length;
    st.counts = d.counts || {};
    st.error = d.error ? String(d.error) : "";
    st.activeIndex = -1;
    renderAuditPanel(path);
  } else if (d.type === "forge-ui-audit-highlighted") {
    const path = S.active?.path;
    if (!path) return;
    const st = auditState(path);
    st.activeIndex = Number(d.index);
    renderAuditPanel(path);
  }
}

// ---------- 5. 任务中心（右侧主面板：待办 / 已办 / 失败&取消 + 工具任务 + 嗅探日志归档 + 自升级开关） ----------
const taskCenter = {
  open: false,
  items: [],
  seen: false,
  renderQueued: false,
  view: "tasks", // tasks | logs
  tab: "todo", // todo | done | failed
  pageEl: null,
  mountSeq: 0,
  busy: false,
  logs: [],
  logsDir: "",
  logsLoading: false,
  logsLoaded: false,
  logsError: "",
  selectedLogId: "",
  logData: null,
  upgrade: null,
};
const UPGRADE_STATE_LABEL = {
  idle: "空闲", running: "运行中", queued: "已排队", done: "已完成", failed: "失败", cancelled: "已取消", stale: "陈旧锁",
};
const TASK_KIND_LABEL = { video: "短视频", blender: "Blender 3D", sculta: "Sculta 3D", creator: "UP 主解析", radar: "技能 / 工具嗅探" };
const TODO_CATEGORY_LABEL = { feature: "功能类", tool: "工具类", bugfix: "Bug 类", optimize: "优化类" };
const TOOL_CATEGORY_LABEL = {
  video: "工具任务 · 短视频",
  blender: "工具任务 · Blender 3D",
  sculta: "工具任务 · Sculta 3D",
  creator: "工具任务 · UP 主解析",
  radar: "工具任务 · 技能嗅探",
  other: "工具任务 · 其他",
};
const TC_CATEGORY_ORDER = [
  "todo-feature", "todo-tool", "todo-bugfix", "todo-optimize",
  "tool-video", "tool-blender", "tool-sculta", "tool-creator", "tool-radar", "tool-other",
];
const taskProgressThrottle = {};

function taskSort(list) {
  return [...list].sort((a, b) => (Number(b.seq) || 0) - (Number(a.seq) || 0));
}
function scheduleTaskCenterRender() {
  if (taskCenter.renderQueued) return;
  if (!(S.toolsOpen && S.toolPage === "tasks" && taskCenter.pageEl?.isConnected)) return;
  taskCenter.renderQueued = true;
  requestAnimationFrame(() => {
    taskCenter.renderQueued = false;
    if (S.toolsOpen && S.toolPage === "tasks" && taskCenter.pageEl?.isConnected) {
      renderTaskCenterDynamic();
      renderTaskCenterSelfExtras();
    }
  });
}
function upsertTask(rec) {
  if (!rec || !rec.id) return;
  const idx = taskCenter.items.findIndex((t) => t.id === rec.id);
  if (idx >= 0) taskCenter.items[idx] = { ...taskCenter.items[idx], ...rec };
  else taskCenter.items.unshift(rec);
  taskCenter.items = taskSort(taskCenter.items).slice(0, 80);
  updateTaskCenterUi();
  scheduleTaskCenterRender();
}
async function refreshTaskCenter() {
  try {
    const list = await invoke("task_list", { limit: 80 });
    if (Array.isArray(list)) {
      taskCenter.items = taskSort(list);
      updateTaskCenterUi();
      scheduleTaskCenterRender();
    }
  } catch (e) {
    /* 读取失败沿用本地缓存 */
  }
}
function taskStatusText(t) {
  if (t.status === "running") return t.stage || "运行中";
  if (t.status === "done") return t.summary || "已完成";
  if (t.status === "cancelled") return "已取消";
  return t.error?.title || "失败";
}
function taskElapsed(t) {
  if (t.status !== "running") return fmtMs(t.durationMs || 0);
  return `${Math.max(0, Math.round((Date.now() - (Number(t.startedAt) || Date.now())) / 1000))}s`;
}
async function refreshUpgradeStatus() {
  try {
    taskCenter.upgrade = await invokeCommand("upgradeStatus");
  } catch (e) {
    taskCenter.upgrade = { state: "failed", reason: String(e), phase: "", queued: false, canForce: false };
  }
  scheduleTaskCenterRender();
  return taskCenter.upgrade;
}

function upgradeStatusHtml() {
  const u = taskCenter.upgrade || { state: "idle", phase: "", reason: "", queued: false, canForce: false };
  const state = UPGRADE_STATE_LABEL[u.state] || u.state || "空闲";
  return `<div class="us-status ${esc(u.state || "idle")}" id="usStatus">
    <span class="us-badge">${icon(u.state === "running" ? "loader" : u.state === "failed" ? "circle-x" : "circle-check", 13)} ${esc(state)}</span>
    <span class="us-phase">${esc(u.phase ? `阶段：${u.phase}` : "当前没有自升级任务")}</span>
    <span class="us-reason">${esc(u.reason || "")}</span>
    <span class="us-actions-spacer"></span>
    ${u.state === "running" ? `<button class="btn-sm" type="button" data-tc-act="upgrade-queue">${icon("clock", 12)} 排队重启</button><button class="btn-sm danger" type="button" data-tc-act="upgrade-cancel">取消任务</button>` : ""}
    ${u.canForce || u.state === "stale" ? `<button class="btn-sm danger" type="button" data-tc-act="upgrade-force">确认强制重启</button>` : `<button class="btn-sm" type="button" data-tc-act="upgrade-restart">${icon("rotate-ccw", 12)} 重启应用</button>`}
    ${u.queued ? `<span class="us-queued">已排队：任务结束或取消后立即重启</span>` : ""}
  </div>`;
}

function taskCenterUnifiedItems() {
  const out = [];
  const todos = Array.isArray(selfUpgradeUi.todos?.todos) ? selfUpgradeUi.todos.todos : [];
  for (const t of todos) {
    const cat = suTodoCategory(t);
    const st = t.status || "todo";
    const group = st === "done" ? "done" : st === "failed" ? "failed" : "todo";
    const isQueued = st === "todo" && t.selected && ["implementing", "building"].includes((selfUpgradeUi.state || {}).phase);
    const statusLabel = isQueued ? "排队中" : st === "todo" ? "未开始" : st === "running" ? "进行中" : st === "done" ? "已完成" : "失败";
    out.push({
      source: "todo",
      id: t.id,
      raw: t,
      title: t.title || "未命名待办",
      summary: t.summary || "",
      features: Array.isArray(t.features) ? t.features : [],
      categoryKey: `todo-${cat}`,
      categoryLabel: TODO_CATEGORY_LABEL[cat] || "功能类",
      group,
      status: st,
      statusLabel,
      createdAt: Number(t.createdAt) || 0,
    });
  }
  for (const t of taskCenter.items) {
    const status = t.status || "running";
    const group = status === "done" ? "done" : (status === "failed" || status === "cancelled") ? "failed" : "todo";
    const statusLabel = status === "running" ? "进行中" : status === "done" ? "已完成" : status === "cancelled" ? "已取消" : "失败";
    const kind = ["video", "blender", "sculta", "creator", "radar"].includes(t.kind) ? t.kind : "other";
    out.push({
      source: "tool",
      id: t.id,
      raw: t,
      title: t.label || t.kind || "工具任务",
      summary: t.summary || "",
      features: [],
      categoryKey: `tool-${kind}`,
      categoryLabel: TOOL_CATEGORY_LABEL[kind] || TOOL_CATEGORY_LABEL.other,
      group,
      status,
      statusLabel,
      createdAt: Number(t.seq) || 0,
    });
  }
  return out;
}
function taskCenterSelectedTodoIds() {
  // 待办与失败项都可勾选，分别在自己的 tab 下排队处理。
  return (Array.isArray(selfUpgradeUi.todos?.todos) ? selfUpgradeUi.todos.todos : [])
    .filter((t) => ["todo", "failed"].includes(t.status || "todo") && t.selected)
    .map((t) => t.id);
}
function updateTaskCenterUi() {
  const todos = Array.isArray(selfUpgradeUi.todos?.todos) ? selfUpgradeUi.todos.todos : [];
  let pending = 0;
  let failed = 0;
  for (const t of todos) {
    if (t.status === "failed") failed += 1;
    else if (t.status !== "done") pending += 1;
  }
  for (const t of taskCenter.items) {
    if (t.status === "running") pending += 1;
    else if (t.status === "failed" || t.status === "cancelled") failed += 1;
  }
  const badge = document.getElementById("taskCenterCount");
  if (badge) {
    if (pending) badge.textContent = `待办 ${pending}`;
    else if (failed) badge.textContent = `失败 ${failed}`;
    else badge.textContent = "0 待办";
    badge.classList.toggle("bad", failed > 0 && pending === 0);
    badge.title = `待办 ${pending} · 失败/取消 ${failed}`;
  }
}

function taskCenterGrouped(items) {
  const groups = new Map();
  for (const it of items) {
    if (!groups.has(it.categoryKey)) groups.set(it.categoryKey, { key: it.categoryKey, label: it.categoryLabel, items: [] });
    groups.get(it.categoryKey).items.push(it);
  }
  const ordered = [...groups.values()].sort((a, b) => {
    const ia = TC_CATEGORY_ORDER.indexOf(a.key);
    const ib = TC_CATEGORY_ORDER.indexOf(b.key);
    return (ia < 0 ? 99 : ia) - (ib < 0 ? 99 : ib);
  });
  for (const g of ordered) g.items.sort((a, b) => (b.createdAt || 0) - (a.createdAt || 0));
  return ordered;
}

function taskCenterTodoRow(it, tab) {
  const t = it.raw || {};
  const st = selfUpgradeUi.state || {};
  const status = it.status;
  const feats = it.features || [];
  const canCheck = (tab === "todo" && status === "todo") || (tab === "failed" && status === "failed");
  return `<div class="tc-row todo status-${esc(status)} ${t.selected && canCheck ? "selected" : ""}" data-todo-id="${esc(it.id)}">
    ${(tab === "todo" || tab === "failed") ? `<input type="checkbox" class="tc-check" data-todo-id="${esc(it.id)}" ${t.selected ? "checked" : ""} ${canCheck ? "" : "disabled"} />` : ""}
    <div class="tc-row-main">
      <div class="tc-row-head">
        <b>${esc(it.title)}</b>
        <span class="tc-status-badge ${esc(status)}">${esc(it.statusLabel)}</span>
        <span class="tc-tag">${esc(it.categoryLabel)}</span>
        ${t.effort ? `<span class="tc-tag subtle">${esc(t.effort)}</span>` : ""}
        ${Number(t.attempts) > 0 ? `<span class="tc-attempts">已尝试 ${Number(t.attempts)} 次</span>` : ""}
      </div>
      ${it.summary ? `<div class="tc-summary">${esc(it.summary)}</div>` : ""}
      ${feats.length ? `<ul class="tc-feats">${feats.map((f) => `<li>${esc(f)}</li>`).join("")}</ul>` : ""}
      ${status === "failed" && t.lastError ? `<div class="tc-error">失败原因：${esc(t.lastError)}</div>` : ""}
      ${status === "running" ? `<div class="tc-running-line"><span class="spinner"></span> 正在本机实现 / 构建…${Number(st.todoQueueTotal) > 1 ? `（队列 1 / ${Number(st.todoQueueTotal)}，逐个处理）` : ""}</div>` : ""}
      ${status === "done" ? `<div class="tc-done-line">已完成${t.newVersion ? ` · v${esc(t.newVersion)}` : ""}${t.completedAt ? ` · ${esc(fmtSuLogDate(t.completedAt))}` : ""}${t.result ? ` · ${esc(String(t.result).split("\n")[0].slice(0, 120))}` : ""}</div>` : ""}
    </div>
    ${status === "failed" ? `<button class="btn-sm tc-restart" type="button" data-tc-act="retry-todo" data-id="${esc(it.id)}">${icon("rotate-ccw", 12)} 重新启动</button>` : ""}
  </div>`;
}

function taskCenterToolRow(it) {
  const t = it.raw || {};
  const status = it.status || "running";
  const ico = status === "running" ? '<span class="spinner"></span>' : status === "done" ? icon("circle-check", 14) : status === "cancelled" ? icon("square", 13) : icon("circle-x", 14);
  const err = t.error;
  const pct = t.progress != null ? Math.max(0, Math.min(100, Number(t.progress) || 0)) : null;
  const canRestart = status === "failed" || status === "cancelled";
  return `<div class="tc-row tool status-${esc(status)}" data-task-id="${esc(it.id)}">
    <div class="tc-row-ico">${ico}</div>
    <div class="tc-row-main">
      <div class="tc-row-head">
        <b>${esc(it.title)}</b>
        <span class="tc-status-badge ${esc(status)}">${esc(it.statusLabel)}</span>
        <span class="tc-tag subtle">${esc(TASK_KIND_LABEL[t.kind] || t.kind || "任务")}</span>
        <span class="tc-time" data-task-time="${esc(it.id)}">${esc(taskElapsed(t))}</span>
      </div>
      <div class="tc-stage">${esc(taskStatusText(t))}</div>
      ${status === "running" ? `<div class="task-prog"><div class="task-prog-fill" style="width:${pct ?? 35}%"></div></div>` : ""}
      ${err ? `<div class="task-err"><b>${esc(err.title || "失败")}</b><span class="task-code">${esc(err.code || "")}</span><div>${esc(err.message || "")}</div><div class="task-sug">建议：${esc(err.suggestion || "")}</div></div>` : ""}
      ${t.summary ? `<div class="tc-summary">${esc(t.summary)}</div>` : ""}
      <div class="tc-row-actions">
        ${status === "running" ? `<button class="btn-sm danger" type="button" data-tc-act="cancel-task" data-id="${esc(it.id)}">${icon("square", 11)} 取消</button>` : ""}
        ${canRestart ? `<button class="btn-sm primary" type="button" data-tc-act="retry-task" data-id="${esc(it.id)}">${icon("rotate-ccw", 12)} 重新启动</button>` : ""}
        ${status !== "running" ? `<button class="btn-sm" type="button" data-tc-act="diag" data-id="${esc(it.id)}">复制诊断</button>` : ""}
        <button class="btn-sm" type="button" data-tc-act="open" data-id="${esc(it.id)}">${icon("arrow-right", 12)} 打开工具</button>
      </div>
    </div>
  </div>`;
}

function taskCenterTasksHtml() {
  const all = taskCenterUnifiedItems();
  const counts = {
    todo: all.filter((x) => x.group === "todo").length,
    done: all.filter((x) => x.group === "done").length,
    failed: all.filter((x) => x.group === "failed").length,
  };
  const tab = ["todo", "done", "failed"].includes(taskCenter.tab) ? taskCenter.tab : "todo";
  const st = selfUpgradeUi.state || {};
  const list = all.filter((x) => x.group === tab);
  const groups = taskCenterGrouped(list);
  const selected = taskCenterSelectedTodoIds();
  const active = ["sniffing", "implementing", "building", "updating"].includes(st.phase);
  const startDisabled = !selected.length || !st.enabled || active || taskCenter.busy;
  let toolbar = "";
  const startLabel = tab === "failed" ? "重新迭代所选" : "开始迭代所选";
  if (tab === "todo" || tab === "failed") {
    toolbar = `
      <button class="btn-sm" type="button" data-tc-act="select-all-todo" data-id="${tab}">${tab === "failed" ? "全选失败项" : "全选待办"}</button>
      <button class="btn-sm" type="button" data-tc-act="clear-sel" data-id="${tab}">清空勾选</button>
      <span class="tc-sel-count">已选 ${selected.length} 项</span>
      <button class="btn btn-primary btn-sm" id="tcStartBtn" type="button" data-tc-act="start-todo" ${startDisabled ? "disabled" : ""}>${icon("play", 12)} ${startLabel}${selected.length ? `（${selected.length} 项）` : ""}</button>
      <span class="tc-toolbar-note">${!st.enabled ? "请先开启上方「开启自升级」开关" : active ? "自升级任务进行中…" : "勾选后可多选；系统会排队逐个处理，一次只跑一项（失败项会从待办队列继续）"}</span>`;
  } else if (tab === "done") {
    toolbar = `<span class="tc-toolbar-note">已完成的自升级待办与工具任务；待办完成后会保留结果与版本号</span>
      <button class="btn-sm" type="button" data-tc-act="clear-history">${icon("trash-2", 12)} 清空工具任务历史</button>`;
  }
  const emptyText = tab === "todo"
    ? "待办为空：开启自升级后嗅探到的候选会自动全部进入这里；工具运行中的任务也会出现在这里。"
    : tab === "done"
      ? "还没有已办项：待办完成实现并构建后会自动标记为「已完成」。"
      : "没有失败或取消的任务。";
  const sections = groups.length ? groups.map((g) => `
    <section class="tc-group" data-cat="${esc(g.key)}">
      <div class="tc-group-head"><b>${esc(g.label)}</b><span class="tc-group-count">${g.items.length}</span></div>
      <div class="tc-group-body">${g.items.map((it) => it.source === "todo" ? taskCenterTodoRow(it, tab) : taskCenterToolRow(it)).join("")}</div>
    </section>`).join("") : `<div class="tc-empty">${icon("list-tree", 26)}<p>${emptyText}</p></div>`;
  return `
    ${upgradeStatusHtml()}
    <div class="tc-status-tabs" role="tablist">
      <button class="tc-ftab ${tab === "todo" ? "active" : ""}" type="button" data-tc-act="ftab" data-id="todo">待办<span class="tc-ftab-count">${counts.todo}</span></button>
      <button class="tc-ftab ${tab === "done" ? "active" : ""}" type="button" data-tc-act="ftab" data-id="done">已办<span class="tc-ftab-count">${counts.done}</span></button>
      <button class="tc-ftab ${tab === "failed" ? "active" : ""}" type="button" data-tc-act="ftab" data-id="failed">失败 &amp; 取消<span class="tc-ftab-count ${counts.failed ? "bad" : ""}">${counts.failed}</span></button>
    </div>
    <div class="tc-toolbar">${toolbar}</div>
    <div class="tc-list">${sections}</div>`;
}

function taskCenterLogsHtml() {
  const logs = Array.isArray(taskCenter.logs) ? taskCenter.logs : [];
  const sel = taskCenter.selectedLogId;
  const data = taskCenter.logData;
  const listHtml = logs.length ? logs.map((l) => `
    <div class="su-log-row ${l.id === sel ? "active" : ""}" role="button" tabindex="0" data-tc-act="log-select" data-id="${esc(l.id)}">
      <div class="su-log-row-top">
        <span class="su-log-title">${esc(l.title || "自升级记录")}</span>
        <span class="su-log-status ${esc(l.status || "")}">${esc(SU_LOG_STATUS_LABEL[l.status] || l.status || "")}</span>
      </div>
      <div class="su-log-row-meta">${esc(fmtSuLogDate(l.createdAt))}${l.newVersion ? ` · v${esc(l.newVersion)}` : ""} · ${Number(l.eventCount) || 0} 条记录</div>
      ${l.summary ? `<div class="su-log-row-sum">${esc(l.summary)}</div>` : ""}
      ${l.status === "error" ? `<button class="btn-sm su-log-row-retry" type="button" data-tc-act="retry-log" data-id="${esc(l.id)}">重新推进</button>` : ""}
    </div>`).join("") : `<div class="su-log-empty">${taskCenter.logsLoading ? "加载中…" : "还没有嗅探日志。开启自升级并开始嗅探 / 迭代后，完整过程会归档在这里。"}</div>`;
  let detailHtml = `<div class="su-log-empty">选择左侧一条日志查看详细过程。</div>`;
  if (data) {
    const meta = data.meta || {};
    const events = Array.isArray(data.events) ? data.events : [];
    const head = `<div class="su-log-detail-head">
      <div class="su-log-detail-title">
        <b>${esc(meta.title || "自升级记录")}</b>
        <span class="su-log-status ${esc(meta.status || "")}">${esc(SU_LOG_STATUS_LABEL[meta.status] || meta.status || "")}</span>
      </div>
      <div class="su-log-detail-meta">${esc(fmtSuLogDate(meta.createdAt))}${meta.oldVersion ? ` · v${esc(meta.oldVersion)}${meta.newVersion ? ` → v${esc(meta.newVersion)}` : ""}` : ""} · ${events.length} 条过程记录</div>
      ${meta.summary ? `<div class="su-log-detail-sum">${esc(meta.summary)}</div>` : ""}
      ${meta.status === "error" ? `<div class="su-log-detail-actions"><button class="btn-sm primary su-log-retry" type="button" data-tc-act="retry-log" data-id="${esc(meta.id)}">重新推进失败项</button></div>` : ""}
    </div>`;
    detailHtml = head + (events.length ? `<div class="su-log-events">${events.map((ev) => `
      <div class="su-log-ev ${esc(ev.kind || "")}">
        <div class="su-log-ev-head">
          <span class="su-log-ev-time">${esc(fmtSuLogDate(ev.at))}</span>
          <span class="su-log-ev-phase">${esc(SU_LOG_PHASE_LABEL[ev.phase] || ev.phase || "")}</span>
          <span class="su-log-ev-kind k-${esc(ev.kind || "")}">${esc(SU_LOG_KIND_LABEL[ev.kind] || ev.kind || "")}</span>
        </div>
        <pre class="su-log-ev-text">${esc(ev.text || "")}</pre>
      </div>`).join("")}</div>` : `<div class="su-log-empty">这条日志还没有过程记录。</div>`);
  } else if (taskCenter.logsError) {
    detailHtml = `<div class="su-log-empty">读取日志失败：${esc(taskCenter.logsError)}</div>`;
  } else if (sel && taskCenter.logsLoading) {
    detailHtml = `<div class="su-log-empty">加载中…</div>`;
  }
  return `
    <div class="tc-logs-view">
      <div class="su-logs-toolbar">
        <span class="su-logs-note">${icon("lock", 12)} 日志归档在任务中心 · 仅保存在本机应用数据目录，不进版本包、不上传 GitHub</span>
        <button class="btn-sm" type="button" data-tc-act="logs-refresh">${icon("refresh-cw", 12)} 刷新</button>
        <button class="btn-sm" type="button" data-tc-act="logs-open-dir">打开日志目录</button>
      </div>
      <div class="su-logs-layout">
        <div class="su-logs-list" id="tcLogsList">${listHtml}</div>
        <div class="su-log-detail" id="tcLogDetail">${detailHtml}</div>
      </div>
    </div>`;
}

function renderTaskCenterDynamic() {
  const host = taskCenter.pageEl;
  if (!host || !host.isConnected) return;
  const main = host.querySelector("#tcMain");
  if (!main) return;
  const prevScroll = main.scrollTop;
  main.innerHTML = taskCenter.view === "logs" ? taskCenterLogsHtml() : taskCenterTasksHtml();
  main.scrollTop = prevScroll;
}

function renderTaskCenterSelfExtras() {
  const host = taskCenter.pageEl;
  if (!host || !host.isConnected) return;
  const st = selfUpgradeUi.state || {};
  const dismissBtn = host.querySelector("#tcDismissBtn");
  if (dismissBtn) {
    dismissBtn.hidden = st.phase !== "pending_confirm";
    dismissBtn.disabled = !st.enabled;
  }
  const nb = host.querySelector("#tcNewVersionBox");
  if (nb) {
    if (st.phase === "pending_update") {
      const sel = Array.isArray(st.selectedIds) ? st.selectedIds : [];
      const items = (Array.isArray(st.items) ? st.items : []).filter((it) => sel.includes(it.id));
      const shown = items.length
        ? items
        : (Array.isArray(st.intro) ? st.intro : []).map((t) => ({ title: t, summary: "", features: [] }));
      nb.hidden = false;
      nb.innerHTML = `<div class="tc-newver-head">${icon("sparkles", 15)}<b>新版本${st.newVersion ? ` v${esc(st.newVersion)}` : ""} 已在本机构建完成</b><span>确认后才替换本地 Forge.app，不上传 GitHub</span></div>
        <div class="tc-newver-list">${shown.map((it) => `<div class="tc-newver-item">
          <div class="tc-newver-title"><b>${esc(it.title || "")}</b></div>
          ${it.summary ? `<div class="tc-newver-sum">${esc(it.summary)}</div>` : ""}
          ${Array.isArray(it.features) && it.features.length ? `<ul class="tc-feats">${it.features.map((f) => `<li>${esc(f)}</li>`).join("")}</ul>` : ""}
        </div>`).join("")}</div>
        ${st.result ? `<details class="tc-newver-result"><summary>查看实现摘要</summary><pre>${esc(st.result)}</pre></details>` : ""}
        <div class="tc-newver-actions">
          <button class="btn btn-primary btn-sm" type="button" data-tc-act="confirm-update" id="tcUpdateConfirm">${icon("circle-check", 13)} 确认并更新版本</button>
          <span>更新后应用会自动重启；对应待办已标记为已完成</span>
        </div>`;
    } else {
      nb.hidden = true;
      nb.innerHTML = "";
    }
  }
  const logsToggle = host.querySelector("#tcLogsToggle");
  if (logsToggle) {
    logsToggle.classList.toggle("primary", taskCenter.view === "logs");
    logsToggle.innerHTML = `${icon("scroll-text", 14)} ${taskCenter.view === "logs" ? "返回任务列表" : "嗅探日志"}`;
  }
}

async function refreshTaskCenterLogs(forceDetail = false) {
  if (taskCenter.logsLoading) return;
  taskCenter.logsLoading = true;
  taskCenter.logsError = "";
  try {
    const r = await invoke("self_upgrade_logs");
    const logs = Array.isArray(r?.logs) ? r.logs : [];
    taskCenter.logs = logs;
    if (r?.dir) taskCenter.logsDir = r.dir;
    taskCenter.logsLoaded = true;
    if (!taskCenter.selectedLogId || !logs.some((l) => l.id === taskCenter.selectedLogId)) {
      taskCenter.selectedLogId = logs[0]?.id || "";
      taskCenter.logData = null;
      forceDetail = true;
    }
    if (taskCenter.selectedLogId) await loadTaskCenterLog(taskCenter.selectedLogId, forceDetail);
    else taskCenter.logData = null;
  } catch (e) {
    taskCenter.logsError = String(e);
  } finally {
    taskCenter.logsLoading = false;
    if (S.toolsOpen && S.toolPage === "tasks" && taskCenter.view === "logs") scheduleTaskCenterRender();
  }
}
async function loadTaskCenterLog(id, force = false) {
  if (!id) return;
  const meta = (taskCenter.logs || []).find((l) => l.id === id);
  if (!force && taskCenter.logData?.meta?.id === id && meta && taskCenter.logData.meta.updatedAt === meta.updatedAt) return;
  try {
    const data = await invoke("self_upgrade_log_read", { id });
    if (taskCenter.selectedLogId === id) taskCenter.logData = data;
  } catch (e) {
    if (taskCenter.selectedLogId === id) taskCenter.logData = { meta: meta || { id }, events: [], error: String(e) };
  }
}

function confirmSelfUpgradeToggle(want) {
  return new Promise((resolve) => {
    const overlay = document.createElement("div");
    overlay.className = "overlay tc-confirm-overlay";
    const title = want ? "开启自升级？" : "关闭自升级？";
    const msg = want
      ? "开启后会在本机持续嗅探新技术 / 新功能，嗅探结果自动全部进入任务中心「待办」，由你自主勾选；只有你确认后才会在本机修改代码并构建新版本，再确认后才替换本地应用。全程不上传 GitHub。"
      : "关闭自升级后，后台不再自动嗅探新技术 / 新功能；如果正在嗅探或自我迭代，会立即停止并把进行中的待办标为失败。更新待办和嗅探日志会继续保留在任务中心。";
    const okText = want ? "确认开启" : "确认关闭";
    const okCls = want ? "btn btn-primary" : "btn btn-danger";
    overlay.innerHTML = `<div class="modal" style="width:440px">
      <div class="modal-head"><h2>${title}</h2><button class="icon-btn" id="tcConfirmX">${icon("x", 16)}</button></div>
      <div class="modal-body">
        <div class="cf-msg">${msg}</div>
      </div>
      <div class="modal-foot">
        <button class="btn" id="tcConfirmCancel" type="button">取消</button>
        <button class="${okCls}" id="tcConfirmOk" type="button">${okText}</button>
      </div>
    </div>`;
    document.body.appendChild(overlay);
    const close = (v) => {
      document.removeEventListener("keydown", onKey, true);
      overlay.remove();
      resolve(v);
    };
    const onKey = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        close(false);
      }
    };
    document.addEventListener("keydown", onKey, true);
    overlay.querySelector("#tcConfirmX").onclick = () => close(false);
    overlay.querySelector("#tcConfirmCancel").onclick = () => close(false);
    overlay.querySelector("#tcConfirmOk").onclick = () => close(true);
    overlay.onclick = (e) => { if (e.target === overlay) close(false); };
    overlay.querySelector("#tcConfirmCancel").focus();
  });
}

async function toggleTaskCenterTodo(id, selected, cb) {
  if (taskCenter.busy) {
    if (cb) cb.checked = !selected;
    return;
  }
  taskCenter.busy = true;
  if (cb) cb.disabled = true;
  try {
    const r = await invoke("self_upgrade_todo_toggle", { id, selected: !!selected });
    if (r && typeof r === "object" && Array.isArray(r.todos)) selfUpgradeUi.todos = r;
    renderSelfUpgradeCard();
    updateTaskCenterUi();
    renderTaskCenterDynamic();
  } catch (e) {
    if (cb) {
      cb.checked = !selected;
      cb.disabled = false;
    }
    toast(`保存勾选失败：${e}`, "error");
  } finally {
    taskCenter.busy = false;
  }
}

async function taskCenterStartSelected() {
  const ids = taskCenterSelectedTodoIds();
  if (!ids.length || taskCenter.busy) return;
  taskCenter.busy = true;
  try {
    const next = await invoke("self_upgrade_todo_start", { ids });
    if (next && typeof next === "object") handleSelfUpgradeState(next);
    await refreshSelfUpgradeTodos();
    renderTaskCenterDynamic();
    updateTaskCenterUi();
    toast(`已开始迭代所选 ${ids.length} 项待办，可在上方进度条查看`, "success");
  } catch (e) {
    toast(`无法开始迭代：${e}`, "error");
  } finally {
    taskCenter.busy = false;
    renderTaskCenterDynamic();
  }
}

async function taskCenterRetryTodo(id) {
  if (taskCenter.busy) return;
  taskCenter.busy = true;
  try {
    const next = await invoke("self_upgrade_todo_retry", { id });
    if (next && typeof next === "object") handleSelfUpgradeState(next);
    taskCenter.tab = "todo";
    await refreshSelfUpgradeTodos();
    renderTaskCenterDynamic();
    updateTaskCenterUi();
    toast("已重新启动失败待办，移入待办并开始迭代", "success");
  } catch (e) {
    toast(`重新启动失败：${e}`, "error");
  } finally {
    taskCenter.busy = false;
    renderTaskCenterDynamic();
  }
}

async function taskCenterRetryTool(id) {
  const task = taskCenter.items.find((t) => t.id === id);
  if (!task) return;
  const cmd = task.retry?.command || "";
  const supported = ["video_parse", "video_export", "blender_generate", "sculta_generate", "creator_analyze", "radar_search"].includes(cmd);
  const exportReady = cmd !== "video_export" || !!task.retry?.info;
  if (supported && exportReady) {
    // 重新启动：旧失败 / 取消记录移出历史，新任务会出现在「待办 → 进行中」
    const rec = await retryCenterTask(task);
    if (rec !== false) {
      taskCenter.items = taskCenter.items.filter((t) => t.id !== id);
      taskCenter.tab = "todo";
      invoke("task_remove", { id }).catch(() => {});
      updateTaskCenterUi();
      toast("已重新启动，移入待办执行", "success");
    }
  } else {
    await retryCenterTask(task);
  }
}

async function taskCenterRetryLog(id, btn) {
  if (!id) return;
  const oldText = btn?.textContent || "重新推进";
  if (btn) {
    btn.disabled = true;
    btn.textContent = "正在重新推进…";
  }
  try {
    const next = await invoke("self_upgrade_retry_log", { id });
    if (next && typeof next === "object") handleSelfUpgradeState(next);
    await refreshSelfUpgradeTodos();
    toast("已重新推进失败项，开始新的本地尝试", "success");
    await refreshTaskCenterLogs(true);
    scheduleTaskCenterRender();
  } catch (e) {
    if (btn) {
      btn.disabled = false;
      btn.textContent = oldText;
    }
    toast(`重新推进失败：${e}`, "error");
  }
}

async function handleTaskCenterAction(act, id, el) {
  const st = selfUpgradeUi.state || {};
  if (act === "close") {
    taskCenter.open = false;
    S.toolsOpen = false;
    S.toolPage = "";
    renderApp();
  } else if (act === "upgrade-queue" || act === "upgrade-restart") {
    try {
      const next = await invokeCommand("upgradeQueueRestart");
      taskCenter.upgrade = next;
      toast(next?.queued || next?.state === "running" ? "已排队重启，任务结束后立即执行" : "已开始本机重启", "success");
    } catch (e) { toast(`排队重启失败：${e}`, "error"); }
    renderTaskCenterDynamic();
  } else if (act === "upgrade-cancel") {
    try {
      taskCenter.upgrade = await invokeCommand("upgradeCancel");
      toast("自升级任务已取消，可以重启了", "success");
      await refreshSelfUpgradeState();
    } catch (e) { toast(`取消失败：${e}`, "error"); }
    renderTaskCenterDynamic();
  } else if (act === "upgrade-force") {
    const ok = await confirmDialog({ title: "强制重启 Forge？", message: "这将中断正在运行的自升级任务并立即重启应用；已产生的本地源码改动不会回滚。确定继续？", okText: "确认强制重启" });
    if (!ok) return;
    try {
      taskCenter.upgrade = await invokeCommand("upgradeForceRestart");
      toast("已中断任务并开始重启", "success");
      setTimeout(() => { invoke("quit_app").catch(() => {}); }, 650);
    } catch (e) { toast(`强制重启失败：${e}`, "error"); }
    renderTaskCenterDynamic();
  } else if (act === "refresh") {
    await Promise.all([refreshSelfUpgradeState(), refreshSelfUpgradeTodos(), refreshLocalInsights(), refreshTaskCenter(), refreshUpgradeStatus()]);
    if (taskCenter.view === "logs") await refreshTaskCenterLogs(true);
    renderTaskCenterDynamic();
    renderTaskCenterSelfExtras();
  } else if (act === "toggle-logs") {
    taskCenter.view = taskCenter.view === "logs" ? "tasks" : "logs";
    renderTaskCenterSelfExtras();
    renderTaskCenterDynamic();
    if (taskCenter.view === "logs") void refreshTaskCenterLogs(true);
  } else if (act === "ftab") {
    taskCenter.tab = ["todo", "done", "failed"].includes(id) ? id : "todo";
    renderTaskCenterDynamic();
  } else if (act === "select-all-todo") {
    if (taskCenter.busy) return;
    taskCenter.busy = true;
    try {
      const wanted = id === "failed" ? "failed" : "todo";
      const todos = (selfUpgradeUi.todos?.todos || []).filter((t) => (t.status || "todo") === wanted);
      for (const t of todos) {
        if (!t.selected) {
          const r = await invoke("self_upgrade_todo_toggle", { id: t.id, selected: true });
          if (r && Array.isArray(r.todos)) selfUpgradeUi.todos = r;
        }
      }
    } catch (e) {
      toast(`全选失败：${e}`, "error");
    } finally {
      taskCenter.busy = false;
      await refreshSelfUpgradeTodos();
      renderTaskCenterDynamic();
    }
  } else if (act === "clear-sel") {
    if (taskCenter.busy) return;
    taskCenter.busy = true;
    try {
      for (const t of (selfUpgradeUi.todos?.todos || [])) {
        if (t.selected && (t.status === "todo" || t.status === "failed")) {
          const r = await invoke("self_upgrade_todo_toggle", { id: t.id, selected: false });
          if (r && Array.isArray(r.todos)) selfUpgradeUi.todos = r;
        }
      }
    } catch (e) {
      toast(`清空勾选失败：${e}`, "error");
    } finally {
      taskCenter.busy = false;
      await refreshSelfUpgradeTodos();
      renderTaskCenterDynamic();
    }
  } else if (act === "start-todo") {
    void taskCenterStartSelected();
  } else if (act === "retry-todo") {
    void taskCenterRetryTodo(id);
  } else if (act === "dismiss-pending") {
    if (taskCenter.busy) return;
    taskCenter.busy = true;
    try {
      const next = await invoke("self_upgrade_dismiss");
      if (next && typeof next === "object") handleSelfUpgradeState(next);
      await refreshSelfUpgradeTodos();
      toast("已保留待办，稍后将继续嗅探");
    } catch (e) {
      toast(`操作失败：${e}`, "error");
    } finally {
      taskCenter.busy = false;
      renderTaskCenterDynamic();
      renderTaskCenterSelfExtras();
    }
  } else if (act === "confirm-update") {
    if (el) {
      el.disabled = true;
      el.textContent = "正在准备更新…";
    }
    try {
      const next = await invoke("self_upgrade_install_update");
      if (next && typeof next === "object") handleSelfUpgradeState(next);
      toast("正在本机替换新版本并重启…", "success");
      setTimeout(() => { invoke("quit_app").catch(() => {}); }, 650);
    } catch (e) {
      if (el) {
        el.disabled = false;
        el.textContent = "确认并更新版本";
      }
      toast(`更新失败：${e}`, "error");
    }
  } else if (act === "cancel-task") {
    await cancelCenterTask(id);
    renderTaskCenterDynamic();
  } else if (act === "retry-task") {
    await taskCenterRetryTool(id);
  } else if (act === "diag") {
    await copyTaskDiagnostic(id);
  } else if (act === "open") {
    const task = taskCenter.items.find((t) => t.id === id);
    if (task) openTaskTool(task);
  } else if (act === "clear-history") {
    try {
      await invoke("task_clear_history");
      taskCenter.items = taskCenter.items.filter((t) => t.status === "running");
      updateTaskCenterUi();
      renderTaskCenterDynamic();
      toast("已清空已结束的工具任务历史", "success");
    } catch (e) {
      toast(`清空历史失败：${e}`, "error");
    }
  } else if (act === "logs-refresh") {
    await refreshTaskCenterLogs(true);
    renderTaskCenterDynamic();
  } else if (act === "logs-open-dir") {
    if (!taskCenter.logsDir) return toast("还没有日志目录可打开", "error");
    invoke("open_path", { path: taskCenter.logsDir }).catch((e) => toast(`打开日志目录失败：${e}`, "error"));
  } else if (act === "log-select") {
    taskCenter.selectedLogId = id;
    renderTaskCenterDynamic();
    await loadTaskCenterLog(id, false);
    if (taskCenter.selectedLogId === id) renderTaskCenterDynamic();
  } else if (act === "retry-log") {
    await taskCenterRetryLog(id, el);
  }
}

function mountTaskCenterPage(host) {
  const session = ++taskCenter.mountSeq;
  host.dataset.tcSession = String(session);
  taskCenter.pageEl = host;
  taskCenter.open = true;
  selfUpgradeUi.card = host;
  const backLabel = S.active ? "返回项目" : "返回工作台";
  host.innerHTML = `
    <div class="tc-page">
      <div class="toolbox-head tc-head">
        <div>
          <div class="toolbox-title">${icon("list-tree", 21)}<span>任务中心</span></div>
          <div class="toolbox-sub">自升级待办 / 已办 / 失败&取消 · 工具任务统一进度 · 本地嗅探日志归档</div>
        </div>
        <div class="tc-head-actions">
          <button class="btn-sm" id="tcLogsToggle" type="button" data-tc-act="toggle-logs">${icon("scroll-text", 14)} 嗅探日志</button>
          <button class="btn-sm" id="tcRefresh" type="button" data-tc-act="refresh">${icon("refresh-cw", 13)} 刷新</button>
          <button class="toolbox-back" id="taskCenterBack" type="button" data-tc-act="close" title="关闭任务中心，${backLabel}">${icon("arrow-left", 14)}<span>${backLabel}</span></button>
        </div>
      </div>
      <div class="su-card tc-selfup" id="suCard">
        <div class="su-row">
          <label class="su-switch">
            <input type="checkbox" id="setSelfUpgrade" />
            <span class="su-switch-ui"></span>
            <b>开启自升级</b>
          </label>
          <span class="su-badge" id="suPhase">检测中…</span>
        </div>
        <div class="su-progress" id="suProgress" hidden>
          <div class="su-progress-head">
            <span class="su-progress-label" id="suProgressLabel"></span>
            <span class="su-progress-pct" id="suProgressPct"></span>
          </div>
          <div class="su-progress-track"><div class="su-progress-bar" id="suProgressBar"></div></div>
        </div>
        <div class="su-msg" id="suMsg">开启后会在本机持续嗅探新技术 / 新功能，发现候选自动全部进入下方「待办」，由你勾选后确认开始迭代。</div>
        <pre class="su-detail" id="suDetail" hidden></pre>
        <div class="su-error" id="suError" hidden></div>
        <div class="su-source" id="suSource"></div>
        <div class="su-actions">
          <button class="btn-sm" id="suSniffNow" type="button" hidden>${icon("search", 12)} 立即嗅探</button>
          <button class="btn-sm" id="tcDismissBtn" type="button" data-tc-act="dismiss-pending" hidden>稍后 / 继续嗅探</button>
        </div>
        <div class="tc-newver" id="tcNewVersionBox" hidden></div>
        <details class="tc-insights-details">
          <summary>本地洞察（默认开启，仅本机，不上传 GitHub）</summary>
          <div class="su-insights">
            <label class="su-check"><input type="checkbox" id="setBugCollect" checked /> 本地 bug 收集（默认开启）</label>
            <label class="su-check"><input type="checkbox" id="setWheelCollect" checked /> 优秀轮子沉淀（默认开启）</label>
            <div class="su-insights-count" id="suInsightsCount">本机已记录 0 条 bug · 已沉淀 0 个优秀轮子（仅本机，不上传）</div>
            <div class="field-hint">只写本机应用数据目录，绝不上传 GitHub；自升级嗅探时会结合这些记录自主提出修复与项目 / 工具流程优化候选。</div>
          </div>
        </details>
      </div>
      <div class="tc-main" id="tcMain"></div>
    </div>`;
  const alive = () => host.isConnected && S.toolsOpen && S.toolPage === "tasks" && host.dataset.tcSession === String(session);
  const box = host.querySelector("#setSelfUpgrade");
  box?.addEventListener("change", async () => {
    const want = !!box.checked;
    // 开启 / 关闭都做二次确认防误触：先恢复开关原状态，确认后再真正切换
    box.checked = !want;
    const ok = await confirmSelfUpgradeToggle(want);
    if (!ok || !alive()) return;
    box.checked = want;
    selfUpgradeUi.toggleBusy = true;
    box.disabled = true;
    try {
      const next = await invoke("self_upgrade_set_enabled", { enabled: want });
      selfUpgradeUi.toggleBusy = false;
      box.disabled = false;
      handleSelfUpgradeState(next);
      toast(want ? "已开启自升级：将在本机嗅探新技术 / 新功能（不上传 GitHub）" : "已关闭自升级", "success");
      if (want) refreshLocalInsights();
      await refreshSelfUpgradeTodos();
      renderTaskCenterSelfExtras();
    } catch (e) {
      selfUpgradeUi.toggleBusy = false;
      box.checked = !want;
      box.disabled = false;
      toast(`切换自升级失败：${e}`, "error");
    }
  });
  host.querySelector("#suSniffNow")?.addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    btn.disabled = true;
    try {
      const next = await invoke("self_upgrade_sniff_now");
      handleSelfUpgradeState(next);
      toast("已开始嗅探新技术 / 新功能…");
    } catch (err) {
      toast(`无法开始嗅探：${err}`, "error");
      renderSelfUpgradeCard();
    } finally {
      btn.disabled = false;
    }
  });
  const bugBox = host.querySelector("#setBugCollect");
  const wheelBox = host.querySelector("#setWheelCollect");
  const saveInsights = async () => {
    const wantBug = !!bugBox?.checked;
    const wantWheel = !!wheelBox?.checked;
    selfUpgradeUi.insightsBusy = true;
    try {
      const r = await invoke("local_insights_set", { bugCollect: wantBug, wheelCollect: wantWheel });
      selfUpgradeUi.insightsBusy = false;
      if (r && typeof r === "object") selfUpgradeUi.insights = r;
      renderLocalInsightsCard();
      toast("本地洞察设置已保存（仅本机，不上传）", "success");
    } catch (e) {
      selfUpgradeUi.insightsBusy = false;
      if (bugBox) bugBox.checked = !wantBug;
      if (wheelBox) wheelBox.checked = !wantWheel;
      toast(`保存失败：${e}`, "error");
    }
  };
  bugBox?.addEventListener("change", saveInsights);
  wheelBox?.addEventListener("change", saveInsights);
  host.addEventListener("click", (e) => {
    const actEl = e.target.closest("[data-tc-act]");
    if (!actEl || !host.contains(actEl)) return;
    if (actEl.dataset.tcAct === "confirm-update" && !alive()) return;
    void handleTaskCenterAction(actEl.dataset.tcAct, actEl.dataset.id || "", actEl);
  });
  host.addEventListener("change", (e) => {
    const cb = e.target.closest(".tc-check");
    if (cb && cb.dataset.todoId) void toggleTaskCenterTodo(cb.dataset.todoId, cb.checked, cb);
  });
  renderSelfUpgradeCard();
  renderLocalInsightsCard();
  renderTaskCenterDynamic();
  renderTaskCenterSelfExtras();
  refreshSelfUpgradeState();
  refreshSelfUpgradeTodos();
  refreshLocalInsights();
  void refreshTaskCenter();
  if (taskCenter.view === "logs") void refreshTaskCenterLogs(true);
}

function initTaskCenter() {
  if (taskCenter.seen) return;
  taskCenter.seen = true;
  listen("forge://task", (e) => {
    if (e.payload) upsertTask(e.payload);
  }).catch(() => {});
  listen("forge://upgrade-status", (e) => {
    if (e.payload) { taskCenter.upgrade = e.payload; scheduleTaskCenterRender(); }
  }).catch(() => {});
  listen("acceptance:result", (e) => {
    if (e.payload && S.active?.path === e.payload.project) {
      const st = acceptState(e.payload.project);
      st.report = e.payload;
      st.busy = false;
      renderChatVerifyCard(e.payload.project);
    }
  }).catch(() => {});
  void refreshUpgradeStatus();
  taskCenter.timer = setInterval(() => {
    if (S.toolsOpen && S.toolPage === "tasks" && taskCenter.pageEl?.isConnected) {
      if (taskCenter.view === "tasks") {
        taskCenter.pageEl.querySelectorAll("[data-task-time]").forEach((n) => {
          const t = taskCenter.items.find((x) => x.id === n.dataset.taskTime);
          if (t && t.status === "running") n.textContent = taskElapsed(t);
        });
      } else if (taskCenter.view === "logs") {
        void refreshTaskCenterLogs(false);
      }
    }
    if (taskCenter.items.some((t) => t.status === "running")) void refreshTaskCenter();
  }, 1500);
  void refreshTaskCenter();
}
function openTaskCenter(open) {
  const want = open !== false;
  taskCenter.open = want;
  if (want) {
    if (!selfUpgradeUi.todos) refreshSelfUpgradeTodos();
    S.toolsOpen = true;
    S.toolPage = "tasks";
    renderApp();
  } else if (S.toolPage === "tasks") {
    S.toolsOpen = false;
    S.toolPage = "";
    renderApp();
  }
}
async function cancelCenterTask(id) {
  try {
    const rec = await invoke("task_cancel", { id });
    if (rec) upsertTask(rec);
    toast("已取消任务", "success");
  } catch (e) {
    toast(`取消失败：${e}`, "error");
  }
}
async function copyTaskDiagnostic(id) {
  try {
    const text = await invoke("task_diagnostic", { id });
    try {
      await navigator.clipboard.writeText(String(text || ""));
    } catch (e) {
      const ta = document.createElement("textarea");
      ta.value = String(text || "");
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      ta.remove();
    }
    toast("诊断文本已复制到剪贴板", "success");
  } catch (e) {
    toast(`复制诊断失败：${e}`, "error");
  }
}
function openTaskTool(task) {
  const kind = task?.kind || "";
  const page = kind === "video" ? "video" : kind === "blender" ? "blender" : kind === "sculta" ? "sculta" : kind === "creator" ? "creator" : "radar";
  S.toolsOpen = true;
  S.toolPage = page;
  renderApp();
}
/** 重新启动工具任务。返回 false 表示没有真正重新启动（缺少参数 / 不支持）。 */
async function retryCenterTask(task) {
  const r = task?.retry;
  if (!r || !r.command) {
    toast("这条任务没有保存可重试的输入参数，请打开对应工具重新发起", "info");
    return false;
  }
  const cmd = r.command;
  const startTool = (page) => {
    S.toolsOpen = true;
    S.toolPage = page;
    renderApp();
  };
  if (cmd === "video_parse") {
    startTool("video");
    const s = videoUiState();
    s.input = r.input || "";
    s.retryFn?.();
    return true;
  } else if (cmd === "video_export") {
    const info = r.info || null;
    if (!info) {
      toast("重试导出缺少解析信息，请重新解析链接", "info");
      return false;
    }
    startTool("video");
    const ch = new Channel();
    ch.onmessage = (e) => {
      if (e?.type === "progress") {
        reportTaskProgress("video", `正在导出 ${e.file || ""} ${Number(e.percent) ? Number(e.percent).toFixed(0) + "%" : ""}`.trim(), Math.min(95, 40 + (Number(e.percent) || 0) * 0.55));
      } else if (e?.type === "notice") {
        reportTaskProgress("video", String(e.message || "正在处理…"), null);
      }
    };
    invoke("video_export", { info, channel: ch })
      .then(() => {
        toast("导出重试完成", "success");
        notifyDone("短视频导出完成", "重试导出已完成");
      })
      .catch((e) => {
        toast(`导出重试失败：${String(e).split("\n")[0]}`, "error");
      });
    return true;
  } else if (cmd === "blender_generate") {
    startTool("blender");
    const s = blenderUiState();
    const a = r.args || {};
    Object.assign(s, {
      input: a.prompt || s.input,
      aspect: a.aspect || s.aspect,
      quality: a.quality || s.quality,
      mode: a.mode || s.mode,
      seconds: a.seconds ?? s.seconds,
      fps: a.fps ?? s.fps,
      device: a.device || s.device,
      rig: a.rig ?? s.rig,
      style: a.style || s.style,
      direct: a.direct ?? s.direct,
    });
    s.retryFn?.();
    return true;
  } else if (cmd === "sculta_generate") {
    startTool("sculta");
    const s = scultaUiState();
    const a = r.args || {};
    Object.assign(s, {
      input: a.prompt || s.input,
      animate: a.animate ?? s.animate,
      render: a.render ?? s.render,
      renderMode: a.renderMode || s.renderMode,
      resolution: a.resolution ?? s.resolution,
      style: a.style || s.style,
    });
    s.retryFn?.();
    return true;
  } else if (cmd === "creator_analyze") {
    startTool("creator");
    const s = creatorUiState();
    s.inputs = Array.isArray(r.inputs) ? r.inputs : s.inputs;
    if (Array.isArray(r.inputs)) s.input = r.inputs.join("\n");
    s.retryFn?.();
    return true;
  } else if (cmd === "radar_search") {
    startTool("radar");
    const s = radarUiState();
    s.input = r.query || s.input;
    s.retryFn?.();
    return true;
  }
  toast("不支持直接重试该类型任务，请打开对应工具重新发起", "info");
  return false;
}
function reportTaskProgress(kind, stage, percent) {
  if (!stage) return;
  const now = Date.now();
  const item = taskCenter.items.find((t) => t.kind === kind && t.status === "running");
  if (!item) {
    // 任务开始事件可能还在路上：低频同步一次列表
    const key = `__sync_${kind}`;
    if (now - (taskProgressThrottle[key] || 0) > 1500) {
      taskProgressThrottle[key] = now;
      void refreshTaskCenter();
    }
    return;
  }
  if (now - (taskProgressThrottle[kind] || 0) < 450) return;
  taskProgressThrottle[kind] = now;
  item.stage = String(stage).slice(0, 160);
  if (percent != null) item.progress = Math.max(0, Math.min(100, Number(percent) || 0));
  scheduleTaskCenterRender();
  invoke("task_progress", { id: item.id, stage: item.stage, percent: percent ?? null }).catch(() => {});
}

// ---------- 6. 设计规范预设与反模板化检查 ----------
let designPresetsData = null;
const designCheckByPath = new Map();
function defaultDesignPresetId() {
  try {
    return localStorage.getItem("forge.designPreset") || S.boot?.designPreset || "editorial";
  } catch (e) {
    return S.boot?.designPreset || "editorial";
  }
}
function setDesignPresetId(id) {
  if (!id) return;
  try { localStorage.setItem("forge.designPreset", id); } catch (e) {}
  invoke("update_settings", { designPreset: id }).catch(() => {});
}
async function loadDesignPresets(force = false) {
  if (designPresetsData && !force) return designPresetsData;
  try {
    const data = await invoke("design_presets_list");
    if (data && Array.isArray(data.presets)) designPresetsData = data;
  } catch (e) {
    /* 保留已有缓存或空列表 */
  }
  if (!designPresetsData) {
    designPresetsData = { presets: [{ id: "editorial", name: "编辑部极简", prompt: "字号 12/14/16/20/25/31px，间距 4/8/12/16/24/32px，单一主色。" }], rules: {} };
  }
  return designPresetsData;
}
function presetOptionsHtml(selectedId) {
  const data = designPresetsData || { presets: [] };
  const cur = selectedId || defaultDesignPresetId();
  return data.presets.map((p) => `<option value="${esc(p.id)}" ${p.id === cur ? "selected" : ""}>${esc(p.name || p.id)}${p.custom ? "（自定义）" : ""}</option>`).join("");
}
function presetPromptBlockSync(id) {
  const pid = id || defaultDesignPresetId();
  const p = (designPresetsData?.presets || []).find((x) => x.id === pid);
  if (!p) return "";
  let out = `【设计规范预设：${p.name || pid}】\n`;
  if (p.description) out += `${p.description}\n`;
  if (p.prompt) out += `${p.prompt}\n`;
  if (p.spacing?.scalePx) out += `间距刻度(px)：${JSON.stringify(p.spacing.scalePx)}\n`;
  return out;
}
async function presetPromptFor(id) {
  const pid = id || defaultDesignPresetId();
  if (!designPresetsData) await loadDesignPresets();
  try {
    const text = await invoke("design_preset_prompt", { presetId: pid });
    if (text) return String(text);
  } catch (e) { /* 回落到本地缓存 */ }
  return presetPromptBlockSync(pid);
}
function openCustomPresetModal(onSaved) {
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `<div class="modal" style="width:560px">
    <div class="modal-head"><div><h2>自定义设计规范预设</h2><div class="field-hint">保存在本机配置目录，不上传网络</div></div><button class="icon-btn" id="cpClose">${icon("x", 16)}</button></div>
    <div class="modal-body">
      <div class="field"><label>预设名称</label><input id="cpName" type="text" placeholder="例如：我的品牌蓝" /></div>
      <div class="field"><label>说明</label><input id="cpDesc" type="text" placeholder="一句话描述这个预设的风格" /></div>
      <div class="field"><label>给 Claude 的规范提示词</label><textarea id="cpPrompt" class="brief-editor" rows="5" placeholder="例如：主色 #ff6600，圆角 10px，间距只使用 4/8/12/16/24/32px…"></textarea></div>
      <div class="field"><label>间距刻度（px，逗号分隔）</label><input id="cpScale" type="text" value="0,4,8,12,16,24,32,48,64" /></div>
      <div class="field"><label>字号刻度（px，逗号分隔）</label><input id="cpFonts" type="text" value="12,14,16,20,24,32" /></div>
    </div>
    <div class="modal-foot"><div style="flex:1"></div><button class="btn btn-ghost" id="cpCancel">取消</button><button class="btn btn-primary" id="cpSave">保存预设</button></div>
  </div>`;
  document.body.appendChild(overlay);
  const close = () => overlay.remove();
  overlay.querySelector("#cpClose").onclick = close;
  overlay.querySelector("#cpCancel").onclick = close;
  overlay.querySelector("#cpSave").onclick = async () => {
    const name = overlay.querySelector("#cpName").value.trim();
    if (!name) return toast("请填写预设名称", "error");
    const numList = (v, def) => String(v || "").split(/[,，\s]+/).map((x) => Number(x)).filter((n) => Number.isFinite(n) && n >= 0);
    const slug = name.toLowerCase().replace(/[^a-z0-9\u4e00-\u9fa5]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 20) || "custom";
    const preset = {
      id: `custom-${slug}-${Date.now().toString(36).slice(-4)}`,
      name,
      description: overlay.querySelector("#cpDesc").value.trim(),
      prompt: overlay.querySelector("#cpPrompt").value.trim(),
      spacing: { scalePx: numList(overlay.querySelector("#cpScale").value, [0, 4, 8, 16, 24, 32]) },
      typography: { sizesPx: numList(overlay.querySelector("#cpFonts").value, [12, 14, 16, 20, 24, 32]) },
      rules: {},
    };
    try {
      await invoke("design_presets_save_custom", { preset });
      await loadDesignPresets(true);
      close();
      toast("自定义预设已保存", "success");
      if (typeof onSaved === "function") onSaved(preset.id);
    } catch (e) {
      toast(`保存自定义预设失败：${e}`, "error");
    }
  };
}
function designCheckKey(path, scope) {
  return `${path}|${scope}`;
}
function designCheckState(path, scope) {
  return designCheckByPath.get(designCheckKey(path, scope)) || null;
}
function renderDesignCheckPanel(path, scope) {
  const host = document.getElementById(scope === "proto" ? "protoDesignCheckHost" : "uiDesignCheckHost");
  if (!host) return;
  const st = designCheckState(path, scope);
  if (!st || S.active?.path !== path) {
    host.classList.remove("open");
    host.innerHTML = "";
    return;
  }
  const r = st.report || {};
  const issues = Array.isArray(r.issues) ? r.issues : [];
  host.classList.add("open");
  host.innerHTML = `<aside class="design-check-panel">
    <div class="dcp-head">
      <b>${icon("ruler", 14)} 反模板化检查</b>
      <span class="dcp-badge ${r.ok ? "ok" : "warn"}">${r.ok ? "通过" : `${issues.length} 项待优化`}</span>
      <button class="icon-btn" data-dc-act="close" title="关闭">${icon("x", 14)}</button>
    </div>
    <div class="dcp-sub">${esc(st.pageLabel || "")}${r.presetId ? ` · 预设 ${esc(r.presetId)}` : ""}</div>
    <div class="dcp-body">
      ${r.ok ? `<div class="dcp-ok">${icon("circle-check", 15)} 字号层级、间距刻度、颜色数量、圆角阴影与动效都符合规范</div>` : issues.map((it) => `<div class="dcp-issue ${esc(it.severity || "warn")}">
          <div class="dcp-issue-head"><b>${esc(it.title || it.id)}</b><span>${esc(it.id)}</span></div>
          <div class="dcp-detail">${esc(it.detail || "")}</div>
          <div class="dcp-sug">${esc(it.suggestion || "")}</div>
          ${(it.evidence || []).length ? `<div class="dcp-evidence">${(it.evidence || []).slice(0, 10).map((x) => `<code>${esc(String(x))}</code>`).join("")}</div>` : ""}
        </div>`).join("")}
      ${r.stats ? `<div class="dcp-stats">字号 ${r.stats.fontSizes?.length || 0} 档 · 颜色 ${r.stats.colorCount || 0} 个 · 间距越界 ${r.stats.spacingOffScale?.length || 0} 个 · 动效 ${r.stats.transitionRules || 0} 处</div>` : ""}
    </div>
    <div class="dcp-foot">
      <button class="btn btn-primary btn-sm" data-dc-act="fix" type="button" ${issues.length ? "" : "disabled"}>${icon("wrench", 13)} 一键调整</button>
      <span class="dcp-note">把问题清单填进${scope === "proto" ? "原型修改" : "本页 UI"}输入框</span>
    </div>
  </aside>`;
  host.querySelectorAll("[data-dc-act]").forEach((btn) => {
    btn.onclick = () => {
      if (btn.dataset.dcAct === "close") {
        designCheckByPath.delete(designCheckKey(path, scope));
        renderDesignCheckPanel(path, scope);
      } else if (btn.dataset.dcAct === "fix") {
        void applyDesignCheckFix(path, scope);
      }
    };
  });
}
async function applyDesignCheckFix(path, scope) {
  const st = designCheckState(path, scope);
  if (!st || !st.report || !st.report.issues?.length) return;
  const presetText = await presetPromptFor(st.presetId || defaultDesignPresetId());
  let prompt = `请按以下设计规范问题调整当前页面，保留功能与结构不变，只收敛视觉系统：\n${presetText}\n`;
  for (const it of st.report.issues) {
    prompt += `- [${it.severity || "warn"}] ${it.title || it.id}：${it.detail || ""}\n  建议：${it.suggestion || ""}`;
    if (it.evidence?.length) prompt += `\n  证据：${it.evidence.join("、")}`;
    prompt += "\n";
  }
  if (scope === "proto") {
    const input = document.getElementById("protoEditInput");
    if (input) {
      input.value = prompt;
      input.dispatchEvent(new Event("input"));
      input.focus();
      toast("已将调整要求填入原型修改输入框，点「修改原型」执行", "success");
    } else {
      const p = protoState(path);
      p.editText = prompt;
      toast("已填入原型修改指令，切回原型页即可看到", "success");
    }
  } else {
    const input = document.getElementById("uiPageInput");
    if (input) {
      const u = uiState(path);
      u.pageInstruction = prompt;
      input.value = prompt;
      input.dispatchEvent(new Event("input"));
      input.focus();
      toast("已将调整要求填入本页 UI 输入框，点「修改设计稿」执行", "success");
    } else {
      toast("请回到 UI 页本页输入框后重试", "info");
    }
  }
}
async function runDesignCheck(path, scope, html, pageLabel, presetId) {
  if (!path || !html) return null;
  try {
    const report = await invoke("check_design_presets", {
      html,
      css: null,
      presetId: presetId || defaultDesignPresetId(),
    });
    designCheckByPath.set(designCheckKey(path, scope), { report, scope, pageLabel: pageLabel || "", presetId: presetId || defaultDesignPresetId() });
    if (S.active?.path === path) renderDesignCheckPanel(path, scope);
    return report;
  } catch (e) {
    toast(`设计检查失败：${e}`, "error");
    return null;
  }
}
async function runProtoDesignCheck(path, html) {
  const p = protoState(path);
  const label = p.viewVersion ? "历史版本" : p.activePage || "原型";
  const report = await runDesignCheck(path, "proto", html, label, p.presetId || defaultDesignPresetId());
  if (report && S.active?.path === path && S.tab === "proto") {
    toast(report.ok ? "设计检查通过" : `设计检查发现 ${report.issues.length} 项可优化`, report.ok ? "success" : "info");
  }
  return report;
}
async function runUiDesignCheck(path, pageName) {
  const u = uiState(path);
  const pages = u.pages || [];
  const idx = pageName ? pages.findIndex((p) => p.name === pageName) : u.activePage;
  const page = pages[idx];
  if (!page) return null;
  try {
    let html = "";
    if (page.design) {
      html = await loadDesignHtml(path, u, page);
    } else {
      html = await invoke("read_prototype_html", { project: path });
    }
    const report = await runDesignCheck(path, "ui", html, page.name, u.presetId || defaultDesignPresetId());
    if (report && S.active?.path === path && S.tab === "ui") {
      toast(report.ok ? "设计检查通过" : `设计检查发现 ${report.issues.length} 项可优化`, report.ok ? "success" : "info");
    }
    return report;
  } catch (e) {
    toast(`设计检查失败：${e}`, "error");
    return null;
  }
}

// ---------- 6b. 验收审查：分项评分 / 反模板化 / 问题定位 / 回灌修复 ----------
const designReviewByKey = new Map();
function designReviewKey(path, scope) {
  return `${path}|${scope}`;
}
function designReviewState(path, scope) {
  return designReviewByKey.get(designReviewKey(path, scope)) || null;
}

/** 从原型 / UI 复刻结果页打开验收审查弹窗。scope: proto | ui */
async function openDesignReview(path, scope, presetId = "") {
  if (!path) return;
  const key = designReviewKey(path, scope);
  const u = scope === "ui" ? uiState(path) : null;
  const label = scope === "ui"
    ? (u?.pages?.[u.activePage]?.name || "当前设计稿")
    : (protoState(path).activePage || "当前原型");
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `<div class="modal dr-modal" style="width:min(980px,94vw)">
    <div class="modal-head">
      <h2>${icon("clipboard-check", 17)} 验收审查 · ${esc(label)}</h2>
      <button class="icon-btn" id="drClose" title="关闭">${icon("x", 16)}</button>
    </div>
    <div class="modal-body dr-body" id="drBody">
      <div class="dr-loading"><span class="spinner"></span> 正在本地静态扫描产物，生成评分与问题清单…</div>
    </div>
    <div class="modal-foot dr-foot" id="drFoot" hidden></div>
  </div>`;
  document.body.appendChild(overlay);
  const body = overlay.querySelector("#drBody");
  const foot = overlay.querySelector("#drFoot");
  const close = () => overlay.remove();
  overlay.querySelector("#drClose").onclick = close;
  overlay.addEventListener("click", (e) => { if (e.target === overlay) close(); });

  const run = async () => {
    body.innerHTML = `<div class="dr-loading"><span class="spinner"></span> 正在本地静态扫描产物，生成评分与问题清单…</div>`;
    try {
      const report = await invoke("inspect_design_review", {
        project: path,
        scope,
        pageIndex: scope === "ui" ? (u?.activePage || 0) : null,
      });
      const comparison = await invoke("save_design_review", { project: path, report });
      let tracks = null;
      try { tracks = await invokeCommand("designReviewTracks", { report }); } catch (_) { /* 旧版本后端没有双轨命令时仍展示六维 */ }
      designReviewByKey.set(key, { report, comparison, tracks, scope, label, presetId });
      body.innerHTML = designReviewHtml(report, comparison, label, scope);
      foot.hidden = false;
      foot.innerHTML = `
        <button class="btn btn-primary btn-sm" id="drFixAll" type="button" ${report.blockingCount + report.warnCount ? "" : "disabled"}>${icon("wrench", 13)} 一键生成修复提示词</button>
        <span class="dr-foot-note">提示词会回填到${scope === "proto" ? "原型修改" : "本页 UI 修改"}输入框，由你确认后执行</span>`;
      bindDesignReviewEvents(overlay, path, scope, close, run);
    } catch (e) {
      body.innerHTML = `<div class="dr-error">${icon("triangle-alert", 16)} ${esc(String(e))}</div>
        <div class="dr-error-hint">请确认项目里已有原型或设计稿产物后再审查；重新生成后可以再点一次。</div>`;
    }
  };
  await run();
}

function designReviewStateFromReport() {
  const vals = [...designReviewByKey.values()];
  return vals.length ? vals[vals.length - 1].tracks : null;
}
function designTracksHtml(tracks) {
  if (!tracks) return "";
  const card = (id, title, score, items) => `<div class="dr-track ${score >= 80 ? "pass" : score >= 60 ? "warn" : "fail"}">
    <div class="dr-track-head"><b>${icon(id === "structure" ? "layout" : "palette", 14)} ${title}</b><span>${Number(score) || 0}<small>/100</small></span></div>
    <div class="dr-bar"><i style="width:${Math.max(0, Math.min(100, Number(score) || 0))}%"></i></div>
    <div class="dr-track-items">${(items || []).map((i) => `<span class="dr-track-pill" title="${esc(i.summary || "")}">${esc(i.label || i.id)} ${Number(i.score) || 0}</span>`).join("")}</div>
  </div>`;
  const list = Array.isArray(tracks.improvements) ? tracks.improvements : [];
  return `<section class="dr-dual">
    <div class="dr-dual-head">${icon("split", 14)} 双轨自检评分 <span>结构还原与视觉规范分开看，逐条改进</span></div>
    <div class="dr-track-row">
      ${card("structure", "结构还原", tracks.structureScore, tracks.structure)}
      ${card("visual", "视觉规范", tracks.visualScore, tracks.visual)}
    </div>
    ${list.length ? `<div class="dr-improve"><b>改进清单（按严重度排序）</b>${list.slice(0, 12).map((f) => `<div class="dr-improve-item ${esc(f.severity || "")}"><span class="dr-sev">${esc(f.severity === "blocking" ? "阻断" : f.severity === "warn" ? "建议" : "提示")}</span><span>${esc(f.title || f.id)}</span><code>${esc(f.file || "")}${f.line ? `:${f.line}` : ""}</code></div>`).join("")}</div>` : ""}
  </section>`;
}

function collectDesignFindings(report) {
  const out = [
    ...(report?.categories || []).flatMap((c) => (c.findings || []).map((f) => ({ ...f, categoryLabel: c.label }))),
    ...(report?.template?.findings || []).map((f) => ({ ...f, categoryLabel: "反模板化" })),
  ];
  const sevRank = { blocking: 0, warn: 1, info: 2 };
  out.sort((a, b) => (sevRank[a.severity] ?? 9) - (sevRank[b.severity] ?? 9));
  return out;
}

function designReviewHtml(r, cmp, label, scope) {
  if (!r) return `<div class="dr-error">审查没有返回结果，请重试。</div>`;
  const cats = Array.isArray(r.categories) ? r.categories : [];
  const allFindings = collectDesignFindings(r);
  const delta = Number(cmp?.overallDelta || 0);
  const deltaHtml = cmp?.hasPrevious
    ? `<span class="dr-delta ${delta > 0 ? "up" : delta < 0 ? "down" : ""}">${delta > 0 ? "+" : ""}${delta} 分<span class="dr-delta-label">较上次 ${Number(cmp.previousOverall || 0)} 分</span></span>`
    : `<span class="dr-delta-label">首次审查，保存为本次基线</span>`;
  const tracks = designReviewStateFromReport();
  return `
    ${designTracksHtml(tracks)}
    <div class="dr-summary ${r.ok ? "pass" : "blocked"}">
      <div class="dr-score"><b>${Number(r.overall || 0)}</b><span>/100</span></div>
      <div class="dr-grade">${esc(r.grade || "-")}</div>
      <div class="dr-summary-text">
        <b>${r.ok ? "通过验收审查" : "存在阻断问题"}</b>
        <span>阻断 ${Number(r.blockingCount || 0)} 项 · 提醒 ${Number(r.warnCount || 0)} 项 · ${esc(label)}</span>
        ${deltaHtml}
      </div>
      ${r.blocked ? `<span class="dr-badge">未通过</span>` : `<span class="dr-badge ok">可交付</span>`}
    </div>
    ${cmp?.hasPrevious && (cmp.fixed?.length || cmp.added?.length) ? `<div class="dr-compare">
      ${cmp.fixed?.length ? `<div><b class="dr-fixed">已修复 ${cmp.fixed.length} 项</b>：${esc(cmp.fixed.slice(0, 12).join("、"))}</div>` : ""}
      ${cmp.added?.length ? `<div><b class="dr-added">新增 ${cmp.added.length} 项</b>：${esc(cmp.added.slice(0, 12).join("、"))}</div>` : ""}
    </div>` : ""}
    <div class="dr-section-title">分项评分</div>
    <div class="dr-cards">${cats.map((c) => designReviewCardHtml(c)).join("")}</div>
    <div class="dr-section-title">反模板化检查 <span class="dr-section-sub">典型 AI 模板特征告警</span></div>
    <div class="dr-template ${r.template?.blocked ? "blocked" : ""}">
      <div class="dr-template-head"><b>模板化评分 ${Number(r.template?.score || 0)}/100</b><span>${r.template?.blocked ? "命中阻断特征，建议重做主视觉" : (r.template?.findings || []).length ? "有模板化倾向，建议人工确认" : "无明显模板化特征"}</span></div>
      ${(r.template?.findings || []).length ? `<div class="dr-template-list">${r.template.findings.map((f) => `<span class="dr-template-tag">${esc(f.title || f.id)}</span>`).join("")}</div>` : ""}
    </div>
    <div class="dr-section-title">逐条问题 <span class="dr-section-sub">点「定位」复制选择器与行号，点「回填」生成修复提示词</span></div>
    ${allFindings.length ? `<div class="dr-issues">${allFindings.map((f, i) => `
      <div class="dr-issue sev-${esc(f.severity || "info")}" data-dr-index="${i}">
        <div class="dr-issue-top">
          <span class="dr-sev">${f.severity === "blocking" ? "阻断" : f.severity === "warn" ? "提醒" : "提示"}</span>
          <b>${esc(f.title || f.id)}</b>
          <span class="dr-cat">${esc(f.categoryLabel || f.category || "")}</span>
        </div>
        <div class="dr-detail">${esc(f.detail || "")}</div>
        <div class="dr-loc"><code>${esc(f.selector || "body")}</code><span>${esc(f.file || "当前产物")}${f.line ? ` : L${Number(f.line)}` : ""}</span></div>
        <div class="dr-sug">${icon("lightbulb", 12)} ${esc(f.suggestion || "")}</div>
        <div class="dr-issue-actions">
          <button class="btn-sm" data-dr-act="locate" data-dr-index="${i}" type="button">${icon("crosshair", 12)} 定位</button>
          <button class="btn-sm" data-dr-act="fix" data-dr-index="${i}" type="button">${icon("wrench", 12)} 回填此条</button>
        </div>
      </div>`).join("")}</div>` : `<div class="dr-empty">${icon("circle-check", 18)} 没有发现问题，这份产物可以交付。</div>`}
    <div class="dr-local-note">审查全程在本机完成，报告保存在项目 <code>.forge/design-review/</code>，不联网、不上传、不删除你的源文件。</div>`;
}

function designReviewCardHtml(c) {
  const score = Number(c.score || 0);
  const cls = c.status === "pass" ? "pass" : c.status === "fail" || score < 70 ? "fail" : "warn";
  const pct = Math.max(0, Math.min(100, score));
  return `<div class="dr-card ${cls}">
    <div class="dr-card-head"><span>${esc(c.label || c.id)}</span><b>${score}<small>/100</small></b></div>
    <div class="dr-bar"><i style="width:${pct}%"></i></div>
    <div class="dr-card-sum">${esc(c.summary || "")}${c.blocking ? `<span class="dr-card-block">阻断</span>` : ""}</div>
  </div>`;
}

function bindDesignReviewEvents(overlay, path, scope, close, rerun) {
  const st = designReviewState(path, scope);
  if (!st) return;
  const allFindings = collectDesignFindings(st.report);
  const fillFix = async (issues, message) => {
    try {
      // 单条回填时只把这一条交给 Rust 生成提示词；全部回填才用完整报告。
      const report = issues && issues.length < allFindings.length && issues.length === 1
        ? {
            ...st.report,
            categories: (st.report?.categories || []).map((c) => ({
              ...c,
              findings: (c.findings || []).filter((f) => f.id === issues[0].id && f.category === issues[0].category),
            })),
            template: {
              ...(st.report?.template || { score: 0, blocked: false }),
              findings: (st.report?.template?.findings || []).filter((f) => f.id === issues[0].id && f.category === "template"),
            },
          }
        : st.report;
      const prompt = await invoke("design_review_fix_prompt", {
        report,
        pageLabel: st.label,
        scope,
      });
      // 回填走现有统一入口：切到对话页并把提示词放进输入框，由用户确认后发送。
      fillChatPrompt(prompt, message);
      close();
    } catch (e) {
      toast(`生成修复提示词失败：${e}`, "error");
    }
  };
  overlay.querySelectorAll("[data-dr-act]").forEach((btn) => {
    btn.onclick = async () => {
      const idx = Number(btn.dataset.drIndex);
      const f = allFindings[idx];
      if (!f) return;
      if (btn.dataset.drAct === "locate") {
        const loc = `${f.file || "当前产物"}${f.line ? `:${f.line}` : ""} · ${f.selector || "body"}`;
        try {
          await navigator.clipboard.writeText(loc);
          toast(`已复制定位：${loc}`, "success");
        } catch (e) {
          toast(`定位信息：${loc}`, "info");
        }
      } else if (btn.dataset.drAct === "fix") {
        await fillFix([f], "已把这一条的修复要求填入对话输入框，确认后发送");
      }
    };
  });
  overlay.querySelector("#drFixAll")?.addEventListener("click", () => {
    void fillFix(allFindings, "已把全部审查问题填入对话输入框，确认后发送");
  });
}

function renderChat(container) {
  const active = S.active;
  if (!active) {
    container.innerHTML = `
      <div class="chat-view">
        <div class="chat-main">
          <div class="messages">
            <div class="chat-empty chat-empty-welcome">
              <div class="we-hero">
                <img src="${workspaceHero}" alt="开发者工作台" />
                <span class="we-badge">${icon("sparkles", 13)} Forge AI Workbench</span>
              </div>
              <div class="we-copy">
                <h2>开始用对话开发</h2>
                <p>先创建一个项目，或选择已有项目。Forge 会把项目目录注入对话，Claude 将直接在项目里读写代码。</p>
                <div class="we-steps">
                  <div class="we-step"><span class="we-step-ico">${icon("folder-plus", 16)}</span><b>新建 / 导入项目</b><small>任意目录，自动识别技术栈</small></div>
                  <div class="we-step"><span class="we-step-ico">${icon("message-square", 16)}</span><b>对话生成与修改</b><small>Claude 直接读写项目代码</small></div>
                  <div class="we-step"><span class="we-step-ico">${icon("layout-template", 16)}</span><b>原型 / UI / 代码 / 缺陷</b><small>一条线完成开发与交付</small></div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>`;
    return;
  }

  const msgsHtml = S.messages.map(msgHtml).join("");

  container.innerHTML = `
    <div class="chat-view">
      <div class="chat-main">
        <div class="chat-head" id="chatHead">
          <div class="ctx-budget" id="ctxBudget"></div>
          <div class="chat-head-actions">
            <button class="btn-sm" id="chatBriefBtn" type="button" title="查看 / 编辑项目速览卡（技术栈、入口、命令、目录地图）">${icon("file-text", 14)} 速览卡</button>
            <button class="btn-sm" id="chatVerifyBtn" type="button" title="运行本地构建 / 测试 / lint 验收（离线）">${icon("shield-check", 14)} 验收</button>
            <button class="btn-sm" id="chatCompressBtn" type="button" title="生成摘要并压缩较早的历史">${icon("list-tree", 14)} 压缩上下文</button>
          </div>
        </div>
        <div class="ctx-brief-mini" id="ctxBriefMini" hidden></div>
        <div class="ctx-summary-box" id="ctxSummaryBox" hidden></div>
        <div class="msg-wrap">
          <div class="messages" id="messages">${msgsHtml || emptyChatHtml(active)}</div>
          <button class="scroll-bottom" id="scrollBottom">${icon("arrow-down", 14)}<span>回到底部</span></button>
        </div>
        <div class="chat-verify-card" id="chatVerifyCard" hidden></div>
        <div class="composer">
          <div class="preset-row">
            <button class="preset-btn" data-preset="proto">${icon("layout-template", 15)}<span>生成原型</span></button>
            <button class="preset-btn" data-preset="fe">${icon("palette", 15)}<span>改前端</span></button>
            <button class="preset-btn" data-preset="be">${icon("code-2", 15)}<span>改后端</span></button>
            <button class="preset-btn" data-preset="analyze">${icon("search", 15)}<span>分析项目</span></button>
          </div>
          <div class="paste-strip" id="pasteStrip" hidden></div>
          <div class="composer-box">
            <textarea id="promptInput" rows="3" placeholder="输入指令，让 Claude 直接在项目里开发…（可直接粘贴截图）"></textarea>
            <button class="send-btn" id="sendBtn" title="发送">${icon("send", 18)}</button>
          </div>
          <div class="composer-hint">Enter 发送 · Shift+Enter 换行 · 可直接粘贴截图 · 默认使用 Claude CLI</div>
        </div>
      </div>
      <aside class="ask-index">
        <div class="ai-head"><span>提问记录</span><span class="ai-count" id="askCount">0</span><button class="ai-clear" id="clearChatBtn" type="button" title="清空当前项目的对话历史">清空</button></div>
        <div class="ai-list" id="askList"></div>
      </aside>
    </div>`;

  bindChatEvents();
  renderPasteStrip();
  renderAskIndex();
  renderChatVerifyCard(active.path);
  renderCtxSummaryBox(active.path);
  renderContextBudgetDom(active.path);
  void refreshContextBudget(active.path);
  void refreshChatBriefMini(active.path);
  void loadDesignPresets().then(() => {
    if (S.active?.path === active.path && S.tab === "chat") renderContextBudgetDom(active.path);
  });
  document.getElementById("clearChatBtn")?.addEventListener("click", clearChatHistory);
  document.getElementById("chatVerifyBtn")?.addEventListener("click", () => {
    const path = S.active?.path;
    if (!path) return;
    if (acceptState(path).report) {
      // 已有结果时先把卡片滚到视野里，再重跑
      document.getElementById("chatVerifyCard")?.scrollIntoView({ block: "nearest" });
    }
    void runChatVerify(path);
  });
  document.getElementById("chatCompressBtn")?.addEventListener("click", () => {
    if (S.active?.path) void compressContext(S.active.path);
  });
  document.getElementById("chatBriefBtn")?.addEventListener("click", () => {
    if (S.active?.path) void openBriefModal(S.active.path);
  });
  scrollMessages(true);
  // 首屏就把按钮状态摆对（新渲染的对话默认贴底，按钮不显示）
  updateScrollBtn();
  updateComposerState();

  const input = document.getElementById("promptInput");
  const sendBtn = document.getElementById("sendBtn");
  // 预设按钮：点一下把对应指令模板填进输入框（生成原型直接切到原型面板）
  container.querySelectorAll(".preset-btn").forEach((b) => {
    b.onclick = () => {
      const kind = b.dataset.preset;
      if (kind === "proto") {
        S.tab = "proto";
        renderApp();
        return;
      }
      const tpl =
        kind === "fe"
          ? "请修改当前项目的前端：\n- 页面/组件：\n- 期望效果：\n"
          : kind === "be"
          ? "请修改当前项目的后端：\n- 接口/模块：\n- 期望逻辑：\n"
          : "请分析当前项目：\n- 技术栈与目录结构\n- 主要模块与职责\n- 潜在问题与改进建议\n";
      input.value = tpl;
      input.focus();
      input.setSelectionRange(tpl.length, tpl.length);
      input.style.height = "auto";
      input.style.height = Math.min(input.scrollHeight, 240) + "px";
    };
  });
  input?.addEventListener("input", () => {
    input.style.height = "auto";
    input.style.height = Math.min(input.scrollHeight, 240) + "px";
  });
  input?.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      sendMessage();
    }
  });
  // 粘贴截图：有图片时拦住默认行为（否则会往输入框里塞一串文件名），
  // 存到项目 .forge/paste/ 后以缩略图挂在输入框上方，发送时把路径交给 Claude Read。
  input?.addEventListener("paste", async (e) => {
    const items = Array.from(e.clipboardData?.items || []);
    const item = items.find((it) => it.kind === "file" && it.type.startsWith("image/"));
    if (!item) return; // 普通文本粘贴保持原样
    e.preventDefault();
    if (!S.active) {
      toast("请先选择项目，再粘贴截图", "error");
      return;
    }
    const file = item.getAsFile();
    if (!file) return;
    const projectPath = S.active.path;
    try {
      const b64 = await fileToBase64(file);
      const ext = (file.type.split("/")[1] || "png").replace("jpeg", "jpg");
      const saved = await invoke("save_paste_image", {
        project: projectPath,
        data: b64,
        ext,
      });
      // 保存期间切了项目：这张图属于上一个项目，不能挂到新项目的输入框
      if (S.active?.path !== projectPath) return;
      S.pastedImages.push({
        path: saved.path,
        name: saved.name,
        dataUrl: `data:${file.type || "image/png"};base64,${b64}`,
      });
      renderPasteStrip();
      toast("截图已附加，发送后会交给 Claude 查看", "success");
    } catch (err) {
      toast(`截图保存失败: ${err}`, "error");
    }
  });
  sendBtn?.addEventListener("click", () => {
    // 对话进行中，同一个按钮变成「停止」，不用再放一个容易误点的按钮
    if (S.chatting) stopTask("chat");
    else sendMessage();
  });
  input?.focus();
}

// 思考过程折叠、提问记录定位等交互（事件委托，避免每次重绘重复绑定）
function bindChatEvents() {
  const msgs = document.getElementById("messages");
  msgs?.addEventListener("click", (e) => {
    const head = e.target.closest("[data-think]");
    if (!head) return;
    const id = Number(head.dataset.think);
    const box = document.getElementById(`think-${id}`);
    if (!box) return;
    const opened = box.classList.toggle("open");
    if (opened) S.closedThinking.delete(id);
    else S.closedThinking.add(id);
  });

  // 跟随滚动的判定：用户自己滚出底部就停，滚回底部就恢复
  msgs?.addEventListener(
    "scroll",
    () => {
      // 流式输出期间强制贴底：用户上翻也不会被留在中途
      if (S.chatting) { followScroll = true; updateScrollBtn(); return; }
      if (Date.now() - progScrollAt < 150) return; // 这是代码滚的，不算用户离开底部
      followScroll = isNearBottom(msgs);
      updateScrollBtn();
    },
    { passive: true }
  );
  // 滚轮立刻停跟随（scroll 事件要等一帧，流式输出时容易先被拽回去一次）
  msgs?.addEventListener(
    "wheel",
    (e) => {
      if (S.chatting) return; // 输出期间始终贴底
      if (e.deltaY < 0) {
        followScroll = false;
        updateScrollBtn();
      }
    },
    { passive: true }
  );
  document.getElementById("scrollBottom")?.addEventListener("click", () => {
    scrollMessages(true);
  });

  const list = document.getElementById("askList");
  list?.addEventListener("click", (e) => {
    const head = e.target.closest("[data-ask-date]");
    if (head) {
      const day = head.dataset.askDate;
      const closed = !S.closedAskDates.has(day);
      if (closed) S.closedAskDates.add(day);
      else S.closedAskDates.delete(day);
      head.closest(".ai-date")?.classList.toggle("closed", closed);
      return;
    }
    const item = e.target.closest("[data-target]");
    if (!item) return;
    focusMessage(Number(item.dataset.target));
  });
}

// 右侧提问记录：按日期 YYYY-MM-DD 分组，默认全部展开；每条左边问题、右边时间
function renderAskIndex() {
  const list = document.getElementById("askList");
  const count = document.getElementById("askCount");
  if (!list) return;
  const asks = S.messages.filter((m) => m.role === "user");
  if (count) count.textContent = String(asks.length);
  if (asks.length === 0) {
    list.innerHTML = `<div class="ai-empty">还没有提问<br>发出第一条指令试试</div>`;
    return;
  }
  // 先按消息顺序编号（与对话气泡一致），再按日期分组
  const groups = new Map();
  asks.forEach((m, i) => {
    const day = localDateKey(m.ts);
    if (!groups.has(day)) groups.set(day, []);
    groups.get(day).push({ m, n: i + 1 });
  });
  // 日期倒序（最近的在前）；没有时间的旧记录放最后
  const days = [...groups.keys()].sort((a, b) => {
    if (a === "未知日期") return 1;
    if (b === "未知日期") return -1;
    return b.localeCompare(a);
  });
  list.innerHTML = days
    .map((day) => {
      const items = groups.get(day);
      const closed = S.closedAskDates.has(day);
      const rows = items
        .map(
          ({ m, n }) =>
            `<button class="ai-item" type="button" data-target="${m.id}" title="${esc(m.text || "（截图）")}"><span class="ai-num">${n}</span><span class="ai-text">${esc((m.text || "（截图）").split("\n")[0])}</span><span class="ai-time">${esc(fmtMsgTime(m.ts).split(" ")[1] || "")}</span></button>`
        )
        .join("");
      return `<div class="ai-date ${closed ? "closed" : ""}">
        <button class="ai-date-head" type="button" data-ask-date="${esc(day)}">
          <span class="ai-date-label">${esc(day)}</span>
          <span class="ai-date-count">${items.length}</span>
          <span class="ai-date-chev">${icon("chevron-down", 12)}</span>
        </button>
        <div class="ai-date-body">${rows}</div>
      </div>`;
    })
    .join("");
}

// 点击提问记录 → 滚动定位并高亮该条提问
function focusMessage(id) {
  const el = document.getElementById(`msg-${id}`);
  if (!el) return;
  // 跳到中间某条提问，说明用户在看历史——先停跟随，否则下一条流式输出又把人拽回底部
  followScroll = false;
  el.scrollIntoView({ block: "center", behavior: "smooth" });
  el.classList.add("flash");
  setTimeout(() => el.classList.remove("flash"), 1500);
  document.querySelectorAll(".ai-item.active").forEach((x) => x.classList.remove("active"));
  document.querySelector(`.ai-item[data-target="${id}"]`)?.classList.add("active");
  updateScrollBtn();
}

async function loadChatHistory(path) {
  if (!path) {
    renderView();
    return;
  }
  const session = chatState(path);
  // 内存里已经有这个项目的对话（可能还在跑）：直接复用，绝不再读盘覆盖
  if (session.loaded || session.messages.length) return;
  try {
    const hist = await invoke("chat_history_load", { project: path });
    // id 从当前 SEQ 往后排：若另一个项目还有一轮对话在跑，它的 aid 不会被历史消息复用，
    // 避免流式回调/打字机按 id 找到新项目的消息、把内容写串。
    const loaded = hist.map((m) => ({
      ...m,
      id: ++SEQ,
      // 后端只存工具名，渲染层要的是 {name}
      tools: (m.tools || []).map((t) => (typeof t === "string" ? { name: t } : t)),
      textShown: m.text || "",
      thinkShown: m.thinking || "",
      pending: false,
      done: true,
      visualDone: true,
      chatDone: true,
      persisted: true,
    }));
    // 读盘期间用户可能已经在这个项目里发了消息：历史插到前面，不能覆盖新对话
    session.messages = session.messages.length ? [...loaded, ...session.messages] : loaded;
    session.loaded = true;
    // 历史里的思考过程默认收起，避免一进项目就被大段思考刷屏
    session.messages.forEach((m) => {
      if (m.thinking) S.closedThinking.add(m.id);
    });
  } catch (e) {
    session.loaded = true; // 失败也标记，避免每次切回来都弹一次错
    toast(`读取对话历史失败：${e}`, "error");
  }
  // 同时读回本地的对话摘要（.forge/context/summary.md），预算条会把它计入用量
  try {
    const sum = await invoke("context_summary_read", { project: path });
    if (sum?.exists) {
      session.summary = sum.markdown || "";
      session.compressed = !!session.summary;
    }
  } catch (e) {
    /* 没有摘要不影响对话 */
  }
  // 只有用户还停在这个项目时才重绘；否则消息已存在会话里，切回来直接可见
  if (S.active?.path === path) renderView();
}

/** 切回一个项目时，把还在跑的对话打字机接上；已完成的直接补齐定稿内容。 */
function resumeChatTypewriter(path) {
  const session = chatState(path);
  if (!session.chatting) {
    session.messages.forEach((m) => {
      if (m.done) {
        m.textShown = m.text || "";
        m.thinkShown = m.thinking || "";
      }
    });
    return;
  }
  const pending = session.messages.find((m) => hasTypewriterBacklog(m));
  if (pending) startTypewriter(pending.id);
}

/** 清空当前项目的对话历史（只删 .forge/chat/，并重置 Claude 会话）。 */
async function clearChatHistory() {
  const path = S.active?.path;
  if (!path) return;
  if (chatState(path).chatting) {
    toast("Claude 正在回复，等这一轮结束再清空", "error");
    return;
  }
  const ok = await confirmDialog({
    title: "清空对话历史",
    message: `会删除当前项目 \`.forge/chat/\` 里的对话记录，并重置 Claude 会话（下一条消息从新会话开始）。\n\n项目代码、原型和 UI 产物都不会动。`,
    okText: "清空",
    cancelText: "取消",
    danger: true,
  });
  if (!ok) return;
  try {
    await invoke("chat_history_clear", { project: path });
    invoke("context_summary_clear", { project: path }).catch(() => {});
    resetChatState(path);
    if (S.active?.path !== path) return;
    S.closedThinking = new Set();
    // 不要重置 SEQ：消息 id 还要跨项目保持唯一，否则后台项目的流式回调
    // 可能按 id 命中当前项目里新生成的消息。
    // 会话已重置，项目元数据里的 sessionId 也要刷新
    S.projects = await invoke("list_projects");
    const fresh = S.projects.find((p) => p.path === path);
    if (fresh) S.active = fresh;
    renderView();
    toast("已清空当前项目的对话历史", "success");
  } catch (e) {
    toast(`清空失败：${e}`, "error");
  }
}

/** 把一条消息追加到当前项目的历史文件（失败只记控制台，不影响对话）。 */
function persistChatMessage(path, msg) {
  if (!path || !msg || msg.persisted) return;
  if (!msg.text && !msg.thinking && !(msg.tools || []).length && !(msg.images || []).length) return;
  msg.persisted = true;
  const payload = { role: msg.role, text: msg.text || "", ts: msg.ts || new Date().toISOString() };
  if (msg.thinking) payload.thinking = msg.thinking;
  if (msg.tools?.length) payload.tools = msg.tools.map((t) => ({ name: t.name }));
  // 截图只记项目 .forge/paste/ 里的路径：base64 太大，读历史时再从文件还原
  if (msg.images?.length) payload.images = msg.images.map((im) => ({ name: im.name, path: im.path }));
  invoke("chat_history_append", { project: path, message: payload }).catch((e) => {
    console.warn("保存对话历史失败", e);
  });
}

async function sendMessage() {
  const input = document.getElementById("promptInput");
  const text = input?.value.trim();
  const images = S.pastedImages.slice();
  // 允许只发截图：一句话都不写也能让 Claude 看图
  if (!text && !images.length) return;
  if (!S.active) { toast("请先选择项目", "error"); return; }
  // 对话跟着发起时的项目走：中途切项目也不能把回复写进新项目
  const projectPath = S.active.path;
  // 忙碌状态按项目判断：别的项目在回答不影响当前项目发消息
  const session = chatState(projectPath);
  if (session.chatting) return;

  const promptForClaude = images.length
    ? `${text || "请查看我粘贴的截图。"}\n\n【截图附件】\n${images
        .map((im, i) => `${i + 1}. ${im.path}`)
        .join("\n")}\n请先用 Read 工具逐张打开这些图片，看清内容后再执行。`
    : text;

  input.value = "";
  input.style.height = "auto";
  const userMsg = {
    role: "user",
    id: nextMsgId(),
    text,
    ts: new Date().toISOString(),
    images: images.map((im) => ({ name: im.name, dataUrl: im.dataUrl, path: im.path })),
  };
  session.messages.push(userMsg);
  persistChatMessage(projectPath, userMsg);
  scheduleContextBudget(projectPath, 120);
  S.pastedImages = [];
  renderPasteStrip();
  const aid = nextMsgId();
  const assistantMsg = {
    role: "assistant",
    id: aid,
    projectPath,
    ts: new Date().toISOString(),
    text: "",
    thinking: "",
    tools: [],
    pending: true,
    // 打字机：textShown / thinkShown 是「已经打到屏幕上的部分」，
    // text / thinking 是 Claude 已经送到的全文。
    textShown: "",
    thinkShown: "",
    resultReceived: false,
    done: false,
    visualDone: false,
    chatDone: false,
  };
  session.messages.push(assistantMsg);
  session.chatting = true;
  session.stopping = false;
  chatProject = projectPath;
  updateComposerState();
  syncTabBusy();
  // 自己发的消息一定想看：强制恢复跟随并滚到底
  followScroll = true;
  renderChatMessagesOnly();
  renderAskIndex();

  // 先把用户消息与“正在输入”状态真正绘制到屏幕，再发起（可能耗时的）后端调用，
  // 避免用户觉得“点了没反应、卡住”。
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

  const channel = new Channel();
  channel.onmessage = (event) => {
    // 中途切了项目：消息仍然留在这个项目自己的会话里（S.messages 已指向别的项目），
    // 继续收内容，结束时照样写回原项目的对话历史；只有用户还停在这个项目时才动 DOM。
    const visible = S.active?.path === projectPath;
    const live = session.messages.find((m) => m.id === aid);
    const msg = live === assistantMsg ? live : assistantMsg;
    if (!msg) return;
    if (event.type === "text") {
      msg.text += event.text;
      msg.pending = false;
      if (visible) {
        if (!document.getElementById(`bubble-${aid}`)) renderChatMessagesOnly();
        startTypewriter(aid);
      }
    } else if (event.type === "thinking") {
      // 思考过程单独累积，不进入正文
      const t = String(event.text || "");
      if (msg.thinking && !msg.thinking.endsWith("\n") && t && !t.startsWith("\n")) msg.thinking += "\n\n";
      msg.thinking += t;
      if (visible) {
        if (!document.getElementById(`think-${aid}`)) {
          // 首次出现思考块，需要补插 DOM
          renderChatMessagesOnly();
        } else {
          updateThinking(aid, msg);
        }
        startTypewriter(aid);
      }
      return;
    } else if (event.type === "tool") {
      msg.tools.push({ name: event.name });
      msg.pending = false;
      if (visible) {
        if (!document.getElementById(`bubble-${aid}`)) renderChatMessagesOnly();
        scrollMessages(true);
      }
    } else if (event.type === "result") {
      msg.resultReceived = true;
      if (!msg.text && event.text) msg.text = event.text;
      if (event.sessionId && S.active?.path === projectPath) S.active.sessionId = event.sessionId;
      if (visible) startTypewriter(aid);
      // 没有待打字内容时直接收尾（例如只回了很短一句）
      if (!hasTypewriterBacklog(msg)) maybeFinishMessage(msg);
    } else if (event.type === "notice") {
      // 会话失效等提示，作为轻量提示展示
      msg.text += (msg.text ? "\n\n" : "") + `ℹ️ ${event.message}`;
      if (visible) startTypewriter(aid);
    } else if (event.type === "error") {
      msg.pending = false;
      msg.text += `\n\n⚠️ ${event.message}`;
      if (visible) startTypewriter(aid);
    }
    if (visible) updateBubble(aid, msg);
  };

  try {
    await invoke("chat", { prompt: promptForClaude, project: projectPath, channel });
    assistantMsg.done = true;
    // 打字机还有积压就让它在 drain 后收尾；没有积压则立即收尾
    maybeFinishMessage(assistantMsg);
    // 刷新项目元数据（session_id 已回写）
    S.projects = await invoke("list_projects");
    const fresh = S.projects.find((p) => p.path === projectPath);
    if (fresh && S.active?.path === projectPath) S.active = fresh;
  } catch (e) {
    assistantMsg.pending = false;
    assistantMsg.text += `\n\n⚠️ ${e}`;
    startTypewriter(aid);
    updateBubble(aid, assistantMsg);
    toast(String(e), "error");
  } finally {
    assistantMsg.done = true;
    // 还有别的项目在跑时不要把「停止」指向清空，否则那个项目就停不掉了
    if (chatProject === projectPath) {
      const still = [...chatByPath.entries()].find(([, s]) => s.chatting);
      chatProject = still ? still[0] : "";
    }
    // 中途切走项目时打字机不会跑（消息不在当前列表），这里直接把定稿补上；
    // 该项目的 chatting 也要收掉，否则切回来输入框永远不可用。
    if (!session.messages.includes(assistantMsg)) {
      assistantMsg.textShown = assistantMsg.text || "";
      assistantMsg.thinkShown = assistantMsg.thinking || "";
    }
    maybeFinishMessage(assistantMsg);
    updateComposerState();
    // 对话历史按「发起时的项目」落盘，切项目也不会写串
    persistChatMessage(projectPath, assistantMsg);
    scheduleContextBudget(projectPath, 120);
    // 每轮对话结束后自动跑一次本地验收（设置页可关闭；修复流程中会对比前后结果）
    autoVerifyAfterTurn(projectPath);
  }
}

// ---------- 对话打字机 ----------
// Claude 的流式事件可能一次给一大段。把「已收到的全文」当目标，由定时器
// 按积压量自适应地逐字打出来：少量积压时慢（像打字），大段思考积压时加速
// 追上，避免 1.8 万字要打几分钟。
const TYPE_INTERVAL = 16;
const typewriter = { id: 0, timer: 0 };

function hasTypewriterBacklog(msg) {
  if (!msg) return false;
  return (msg.thinkShown || "").length < (msg.thinking || "").length
    || (msg.textShown || "").length < (msg.text || "").length;
}

/** 每 tick 打出的字数：积压越多越快，保证既像打字又不会永远追不上。 */
function typewriterChunk(backlog) {
  if (backlog <= 6) return 1;
  if (backlog <= 24) return 2;
  if (backlog <= 120) return 4;
  if (backlog <= 600) return 12;
  if (backlog <= 3000) return 32;
  return Math.min(80, Math.ceil(backlog / 40));
}

/** 从 pos 开始取 n 个字符；不要把 emoji 的代理对劈开。 */
function takeChars(s, pos, n) {
  let end = Math.min(s.length, pos + n);
  if (end < s.length) {
    const code = s.charCodeAt(end - 1);
    if (code >= 0xd800 && code <= 0xdbff) end -= 1;
  }
  if (end <= pos) end = Math.min(s.length, pos + 2);
  return s.slice(pos, end);
}

function advanceTyped(msg, targetKey, shownKey) {
  const target = msg[targetKey] || "";
  const shown = msg[shownKey] || "";
  if (shown.length >= target.length) return false;
  const n = typewriterChunk(target.length - shown.length);
  msg[shownKey] = shown + takeChars(target, shown.length, n);
  return true;
}

/** 更新已打出的思考 / 正文，并把两处滚动都钉在底部。 */
function updateTypedDom(msg) {
  const thinkBody = document.querySelector(`#think-${msg.id} .think-body`);
  if (thinkBody) {
    thinkBody.textContent = msg.thinkShown || "";
    thinkBody.scrollTop = thinkBody.scrollHeight; // 思考块内部也始终显示最新
  }
  const meta = document.querySelector(`#think-${msg.id} .think-meta`);
  if (meta) meta.textContent = `${(msg.thinkShown || "").length} 字`;
  const bubble = document.getElementById(`bubble-${msg.id}`);
  if (bubble) {
    const shown = msg.textShown || "";
    if (!shown && msg.pending) bubble.innerHTML = '<span class="typing"></span>';
    else bubble.textContent = shown;
  }
}

function startTypewriter(id) {
  const msg = S.messages.find((m) => m.id === id);
  if (!msg || !hasTypewriterBacklog(msg)) return;
  // 同一时间只跑一条消息的打字机；切换时把上一条直接补全，避免交错
  if (typewriter.id && typewriter.id !== id) {
    const prev = S.messages.find((m) => m.id === typewriter.id);
    if (prev) {
      prev.thinkShown = prev.thinking;
      prev.textShown = prev.text;
      maybeFinishMessage(prev);
    }
  }
  typewriter.id = id;
  if (!typewriter.timer) typewriter.timer = setInterval(typewriterTick, TYPE_INTERVAL);
}

function stopTypewriter() {
  if (typewriter.timer) clearInterval(typewriter.timer);
  typewriter.timer = 0;
}

function typewriterTick() {
  const msg = S.messages.find((m) => m.id === typewriter.id);
  if (!msg) { stopTypewriter(); return; }
  let moved = advanceTyped(msg, "thinking", "thinkShown");
  moved = advanceTyped(msg, "text", "textShown") || moved;
  if (moved) {
    updateTypedDom(msg);
    scrollMessages(true); // 输出期间始终贴底
    return;
  }
  stopTypewriter();
  maybeFinishMessage(msg);
}

/** 打完后：自动收起思考过程、滚到底；等 invoke 真正结束再释放输入框。 */
function maybeFinishMessage(msg) {
  if (!msg || hasTypewriterBacklog(msg)) return;
  msg.textShown = msg.text || "";
  msg.thinkShown = msg.thinking || "";
  msg.pending = false;
  const msgPath = msg.projectPath || S.active?.path;
  const visible = !msgPath || S.active?.path === msgPath;
  // 完整输出后自动收起思考过程（用户之后仍可手动展开）
  if (msg.thinking && !msg.visualDone) {
    msg.visualDone = true;
    S.closedThinking.add(msg.id);
    if (visible && S.tab === "chat") {
      followScroll = true;
      renderChatMessagesOnly();
    }
  }
  if (visible) {
    updateTypedDom(msg);
    scrollMessages(true);
  }
  if (msg.done && !msg.chatDone) {
    msg.chatDone = true;
    // 只释放这条消息所属项目的运行态；切走的项目仍然各自独立
    const session = chatState(msgPath);
    session.chatting = false;
    if (visible) {
      updateComposerState();
      syncTabBusy();
    }
    notifyDone("对话完成", `${projectName(msgPath)}：Claude 已回复，可以看结果了`);
  }
}

function updateComposerState() {
  const btn = document.getElementById("sendBtn");
  const input = document.getElementById("promptInput");
  if (btn) {
    btn.classList.toggle("is-stop", S.chatting);
    btn.innerHTML = S.chatting ? (S.stopping ? '<span class="spinner"></span>' : icon("square", 15)) : icon("send", 18);
    btn.title = S.chatting ? "停止本轮对话" : "发送";
    btn.disabled = !!S.stopping;
  }
  if (input) input.disabled = S.chatting;
}

let SEQ = 0;
function nextMsgId() {
  SEQ += 1;
  return SEQ;
}

function renderChatMessagesOnly() {
  // 仅重绘消息区，保持输入框焦点
  const container = document.getElementById("messages");
  if (!container) return;
  const follow = followScroll;
  const prevTop = container.scrollTop;
  container.innerHTML = S.messages.map(msgHtml).join("") || `<div class="chat-empty"><div class="ce-icon">${icon("sparkles", 34)}</div><h2>开始对话</h2></div>`;
  if (follow) {
    scrollMessages(true);
  } else {
    // 不跟随时保持用户当前看的位置，别把视野拽回顶部
    progScrollAt = Date.now();
    container.scrollTop = prevTop;
    updateScrollBtn();
  }
}

function updateBubble(id, msg) {
  const el = document.getElementById(`bubble-${id}`);
  if (!el) return;
  // 只显示打字机已经打出的部分；全文由 typewriterTick 逐步补上
  const shown = msg.textShown ?? msg.text;
  if (msg.pending && !shown) el.innerHTML = '<span class="typing"></span>';
  else el.textContent = shown;
  scrollMessages();
}

function updateThinking(id, msg) {
  // 正文由打字机逐字更新，这里只维护「正在思考 → 思考过程」的标题状态
  const meta = document.querySelector(`#think-${id} .think-meta`);
  if (meta) meta.textContent = `${(msg.thinkShown || "").length} 字`;
  const box = document.getElementById(`think-${id}`);
  if (box?.classList.contains("thinking")) {
    box.classList.remove("thinking");
    const label = box.querySelector(".think-label");
    if (label) label.textContent = "思考过程";
  }
  scrollMessages();
}

/** 是否贴着底部。阈值 160 而不是几十像素：一次流式输出可能瞬间长高上百像素，
 *  太紧会在"其实还在看最新内容"的时候误判成用户已经离开底部。 */
function isNearBottom(el, threshold = 160) {
  if (!el) return true;
  return el.scrollHeight - el.scrollTop - el.clientHeight < threshold;
}

// 对话是否跟随到底部。用户主动往上翻就停（否则永远拽不回来看历史），
// 滚回底部或点「回到底部」恢复。
let followScroll = true;
// 上一次由代码设置 scrollTop 的时间：用来把"自己滚的"和"用户滚的"分开，
// 否则重绘时 scrollTop 归零会误判成用户往上翻了。
let progScrollAt = 0;

function scrollMessages(force = false) {
  const el = document.getElementById("messages");
  if (!el) return;
  if (force) followScroll = true;
  if (!followScroll) return;
  progScrollAt = Date.now();
  el.scrollTop = el.scrollHeight;
  updateScrollBtn();
}

function updateScrollBtn() {
  const btn = document.getElementById("scrollBottom");
  // 输出期间始终贴底，不显示「回到底部」
  if (btn) btn.classList.toggle("show", !S.chatting && !followScroll);
}

// ---------- 代码 tab（VS Code 风格文件树 / 编辑器 / 审查 / Git 推送） ----------
const CODE_EXT_STYLE = {
  js: { t: "JS", c: "#f1e05a" },
  mjs: { t: "JS", c: "#f1e05a" },
  cjs: { t: "JS", c: "#f1e05a" },
  jsx: { t: "JSX", c: "#61dafb" },
  ts: { t: "TS", c: "#3178c6" },
  tsx: { t: "TSX", c: "#3178c6" },
  vue: { t: "V", c: "#41b883" },
  py: { t: "PY", c: "#3572a5" },
  json: { t: "{}", c: "#cbcb41" },
  css: { t: "#", c: "#a074c4" },
  scss: { t: "S", c: "#c6538c" },
  less: { t: "L", c: "#5b9bd5" },
  html: { t: "<>", c: "#e34c26" },
  htm: { t: "<>", c: "#e34c26" },
  xml: { t: "<>", c: "#e37933" },
  md: { t: "M↓", c: "#519aba" },
  rs: { t: "RS", c: "#dea584" },
  go: { t: "GO", c: "#00add8" },
  java: { t: "J", c: "#b07219" },
  kt: { t: "KT", c: "#a97bff" },
  yml: { t: "Y", c: "#cb171e" },
  yaml: { t: "Y", c: "#cb171e" },
  sh: { t: "$", c: "#89e051" },
  sql: { t: "DB", c: "#e38c00" },
  txt: { t: "≡", c: "#9aa4b2" },
  svg: { t: "◇", c: "#ffb13b" },
  lock: { t: "🔒", c: "#8b949e" },
};
const CODE_LANG_NAMES = {
  js: "JavaScript",
  mjs: "JavaScript",
  cjs: "JavaScript",
  jsx: "JavaScript (JSX)",
  ts: "TypeScript",
  tsx: "TypeScript (TSX)",
  vue: "Vue",
  py: "Python",
  json: "JSON",
  css: "CSS",
  scss: "SCSS",
  less: "Less",
  html: "HTML",
  htm: "HTML",
  xml: "XML",
  md: "Markdown",
  rs: "Rust",
  go: "Go",
  java: "Java",
  kt: "Kotlin",
  yml: "YAML",
  yaml: "YAML",
  sh: "Shell",
  sql: "SQL",
  svg: "SVG",
  toml: "TOML",
  ini: "INI",
  txt: "纯文本",
};

function newCodeTabState() {
  return {
    tree: [],
    treeLoaded: false,
    treeLoading: false,
    treeError: "",
    collapsed: new Set(),
    filter: "",
    tabs: [],
    active: "",
    files: {},
    git: null,
    gitLoading: false,
    reviewing: false,
    reviewOpen: false,
    reviewText: "",
    reviewThinking: "",
    reviewTools: [],
    reviewNotices: [],
    reviewError: "",
    reviewPreflight: null,
    reviewDone: false,
    reviewVerdict: false,
    reviewPassed: false,
    reviewForPush: false,
    reviewWaitPush: false,
    reviewRecheck: false,
    reviewFileName: "",
    reviewHistory: [],
    _reviewTimer: 0,
    _reviewLoadingText: "",
    fixing: false,
    fixText: "",
    fixThinking: "",
    fixTools: [],
    fixNotices: [],
    fixError: "",
    pushing: false,
    // 代码页内置终端（按项目保留输出与会话）
    terminalOpen: false,
    terminalText: "",
    terminalSessionId: 0,
    terminalAlive: false,
    terminalShell: "",
    terminalStarting: false,
    terminalHistory: [],
    terminalHistoryIdx: -1,
    terminalHeight: 320,
    terminalMax: false,
  };
}
const codeByPath = new Map();
function codeState(path) {
  if (!path) return newCodeTabState();
  if (!codeByPath.has(path)) codeByPath.set(path, newCodeTabState());
  return codeByPath.get(path);
}

// 项目验收（非小游戏）状态：按项目保留最近一次报告与自动修复进度
const verifyByPath = new Map();
function newVerifyState() {
  return {
    report: null,
    busy: false,
    fixing: false,
    error: "",
    summary: "",
    rounds: 0,
    notices: [],
    fixText: "",
    fixTools: [],
    _timer: 0,
  };
}
function verifyState(path) {
  if (!path) return newVerifyState();
  if (!verifyByPath.has(path)) verifyByPath.set(path, newVerifyState());
  return verifyByPath.get(path);
}
let C = newCodeTabState(); // 当前展示项目的代码状态指针（renderCode 重新绑定）

function codeFileState(st, rel) {
  if (!st.files[rel]) {
    st.files[rel] = {
      content: "",
      saved: "",
      loaded: false,
      loading: false,
      error: "",
      saving: false,
    };
  }
  return st.files[rel];
}

function codeFileDirty(st, rel) {
  const f = st.files[rel];
  return !!(f && f.loaded && !f.error && f.content !== f.saved);
}

function codeLangFor(rel) {
  const name = String(rel || "").split("/").pop() || "";
  const ext = name.includes(".") ? name.split(".").pop().toLowerCase() : "";
  return { id: ext, label: CODE_LANG_NAMES[ext] || (ext ? ext.toUpperCase() : "文本") };
}

function codeFileBadge(name) {
  const ext = String(name || "").includes(".") ? String(name).split(".").pop().toLowerCase() : "";
  const style = CODE_EXT_STYLE[ext] || { t: ext ? ext.slice(0, 2).toUpperCase() : "·", c: "#8b949e" };
  return `<span class="ct-file-ext" style="color:${style.c}">${esc(style.t)}</span>`;
}

function lineNumbersHtml(count) {
  let out = "";
  for (let i = 1; i <= Math.max(1, count); i++) out += `<div>${i}</div>`;
  return out;
}

function isCurrentCode(path, st) {
  return S.active?.path === path && S.tab === "code" && C === st && !!document.getElementById("codeShell");
}

function codeTreeMatches(st) {
  const q = String(st.filter || "").trim().toLowerCase();
  if (!q) return st.tree;
  return st.tree.filter((p) => p.toLowerCase().includes(q));
}

function buildCodeTree(paths) {
  const root = { dirs: new Map(), files: [] };
  for (const raw of paths) {
    const rel = String(raw || "").replace(/\\/g, "/").replace(/^\/+/, "");
    if (!rel) continue;
    const parts = rel.split("/");
    let node = root;
    for (let i = 0; i < parts.length; i++) {
      const part = parts[i];
      const last = i === parts.length - 1;
      if (last) {
        node.files.push({ name: part, path: parts.slice(0, i + 1).join("/") });
      } else {
        if (!node.dirs.has(part)) {
          node.dirs.set(part, {
            name: part,
            path: parts.slice(0, i + 1).join("/"),
            dirs: new Map(),
            files: [],
          });
        }
        node = node.dirs.get(part);
      }
    }
  }
  return root;
}

const CODE_TREE_CHEVRON =
  '<svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true"><path d="M5.5 3.5 10 8l-4.5 4.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>';
const CODE_TREE_FOLDER_CLOSED =
  '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M1.5 3.25A1.25 1.25 0 0 1 2.75 2h3.19c.33 0 .65.13.88.37L8.06 3.5h5.19A1.25 1.25 0 0 1 14.5 4.75v7.5A1.25 1.25 0 0 1 13.25 13.5H2.75A1.25 1.25 0 0 1 1.5 12.25v-9z"/></svg>';
const CODE_TREE_FOLDER_OPEN =
  '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M1.5 3.25A1.25 1.25 0 0 1 2.75 2h3.19c.33 0 .65.13.88.37L8.06 3.5h5.19A1.25 1.25 0 0 1 14.5 4.75v1.13l-1.72 6.55A1.25 1.25 0 0 1 11.57 13.5H2.75A1.25 1.25 0 0 1 1.5 12.25v-9z"/></svg>';

function renderCodeTreeNodes(node, depth, st) {
  let out = "";
  const dirs = [...node.dirs.values()].sort((a, b) => a.name.localeCompare(b.name));
  const files = [...node.files].sort((a, b) => a.name.localeCompare(b.name));
  const indent = `<span class="ct-indent" style="width:${depth * 12}px"></span>`;
  for (const d of dirs) {
    const collapsed = st.collapsed.has(d.path);
    out += `<button class="code-tree-row dir ${collapsed ? "collapsed" : ""}" type="button" data-code-dir="${esc(d.path)}" title="${esc(d.path)}">
      ${indent}
      <span class="ct-chev ${collapsed ? "" : "open"}">${CODE_TREE_CHEVRON}</span>
      <span class="ct-dir-ico">${collapsed ? CODE_TREE_FOLDER_CLOSED : CODE_TREE_FOLDER_OPEN}</span>
      <span class="ct-name">${esc(d.name)}</span>
    </button>`;
    if (!collapsed) out += renderCodeTreeNodes(d, depth + 1, st);
  }
  for (const f of files) {
    out += `<button class="code-tree-row file ${st.active === f.path ? "active" : ""}" type="button" data-code-file="${esc(f.path)}" title="${esc(f.path)}">
      ${indent}
      <span class="ct-chev-spacer"></span>
      ${codeFileBadge(f.name)}
      <span class="ct-name">${esc(f.name)}</span>
      ${codeFileDirty(st, f.path) ? '<span class="ct-dirty" title="未保存">●</span>' : ""}
    </button>`;
  }
  return out;
}

function renderCodeExplorer() {
  const st = C;
  const treeEl = document.getElementById("codeTree");
  if (!treeEl) return;
  if (!S.active?.path || st !== codeState(S.active.path) || S.tab !== "code") return;
  const q = String(st.filter || "").trim().toLowerCase();
  let html = "";
  if (st.treeLoading && !st.treeLoaded) {
    html = `<div class="ce-empty"><span class="spinner"></span> 加载文件列表…</div>`;
  } else if (st.treeError) {
    html = `<div class="ce-empty err"><div>${esc(st.treeError)}</div><button class="btn-sm" type="button" id="codeTreeRetry">重试</button></div>`;
  } else if (!st.tree.length) {
    html = `<div class="ce-empty">还没有可浏览的文件<br><span>点击右上角新建文件按钮开始</span></div>`;
  } else if (q) {
    const matches = codeTreeMatches(st);
    html = matches.length
      ? matches
          .slice(0, 800)
          .map(
            (p) => `<button class="code-tree-row file ${st.active === p ? "active" : ""}" type="button" data-code-file="${esc(p)}" title="${esc(p)}">
              <span class="ct-chev-spacer"></span>
              ${codeFileBadge(p.split("/").pop())}
              <span class="ct-name">${esc(p)}</span>
              ${codeFileDirty(st, p) ? '<span class="ct-dirty" title="未保存">●</span>' : ""}
            </button>`
          )
          .join("")
      : `<div class="ce-empty">没有匹配「${esc(st.filter.trim())}」的文件</div>`;
  } else {
    html = renderCodeTreeNodes(buildCodeTree(st.tree), 0, st);
  }
  treeEl.innerHTML = html;
  const count = q ? codeTreeMatches(st).length : st.tree.length;
  const foot = document.getElementById("codeTreeFoot");
  if (foot) foot.textContent = `${count} 个文件${q ? "（筛选）" : ""}`;
  const retry = document.getElementById("codeTreeRetry");
  if (retry) retry.onclick = () => S.active?.path && loadCodeTree(S.active.path);
}

function renderCodeTabs() {
  const st = C;
  const tabsEl = document.getElementById("codeTabs");
  if (!tabsEl) return;
  tabsEl.innerHTML = st.tabs.length
    ? st.tabs
        .map((rel) => {
          const name = rel.split("/").pop() || rel;
          const dirty = codeFileDirty(st, rel);
          return `<div class="code-tab ${rel === st.active ? "active" : ""}" role="button" tabindex="0" data-code-tab="${esc(rel)}" title="${esc(rel)}">
            <span class="code-tab-name">${esc(name)}</span>
            ${dirty ? '<span class="code-tab-dirty" title="未保存">●</span>' : ""}
            <button class="code-tab-close" type="button" data-code-close="${esc(rel)}" title="关闭文件">${icon("x", 12)}</button>
          </div>`;
        })
        .join("")
    : `<span class="code-tabs-empty">未打开文件</span>`;
}

function updateCodeTabDirtyDom(rel, dirty) {
  const tab = [...document.querySelectorAll("#codeTabs [data-code-tab]")].find(
    (el) => el.dataset.codeTab === rel
  );
  if (!tab) return;
  const exists = !!tab.querySelector(".code-tab-dirty");
  if (dirty && !exists) {
    const close = tab.querySelector(".code-tab-close");
    const dot = document.createElement("span");
    dot.className = "code-tab-dirty";
    dot.title = "未保存";
    dot.textContent = "●";
    if (close) tab.insertBefore(dot, close);
    else tab.appendChild(dot);
  } else if (!dirty && exists) {
    tab.querySelector(".code-tab-dirty")?.remove();
  }
}

function updateCodeHighlightDom(st, rel) {
  const pre = document.getElementById("codeHighlight");
  if (!pre) return;
  const f = st.files[rel];
  if (!f) return;
  const lang = codeLangFor(rel);
  const codeEl = pre.querySelector("code") || pre;
  codeEl.innerHTML = highlightCode(f.content, lang.id) + "\n";
}

function updateCodeGutterDom(rel) {
  const gutter = document.getElementById("codeGutter");
  const f = C.files[rel];
  if (!gutter || !f) return;
  const scrollTop = gutter.scrollTop;
  const lines = Math.max(1, String(f.content || "").split("\n").length);
  gutter.innerHTML = lineNumbersHtml(lines);
  gutter.scrollTop = scrollTop;
}

function updateCodeSaveButton() {
  const btn = document.getElementById("codeSaveBtn");
  if (!btn) return;
  const f = C.active ? codeFileState(C, C.active) : null;
  const dirty = !!(C.active && codeFileDirty(C, C.active));
  const can = !!(f && f.loaded && !f.error && !f.saving && dirty);
  btn.disabled = !can;
  btn.textContent = f?.saving ? "保存中…" : "保存";
  btn.title = can ? "保存（⌘S / Ctrl+S）" : "没有未保存的修改";
}

function updateCodeStatus() {
  const pathEl = document.getElementById("codeStatusPath");
  if (!pathEl) return;
  const st = C;
  if (!st.active) {
    pathEl.textContent = "未打开文件";
    const dirtyEl = document.getElementById("codeStatusDirty");
    if (dirtyEl) dirtyEl.textContent = "";
    updateCodeSaveButton();
    return;
  }
  const f = codeFileState(st, st.active);
  const lang = codeLangFor(st.active);
  const lines = Math.max(1, String(f.content || "").split("\n").length);
  if (f.loading && !f.loaded) {
    pathEl.textContent = `正在读取 ${st.active}`;
  } else if (f.error) {
    pathEl.textContent = `${st.active} · 读取失败`;
  } else {
    pathEl.textContent = `${st.active} · ${lines} 行 · ${lang.label} · UTF-8`;
  }
  const dirtyEl = document.getElementById("codeStatusDirty");
  if (dirtyEl) {
    if (f.saving) {
      dirtyEl.textContent = "保存中…";
      dirtyEl.className = "cs-dirty saving";
    } else if (f.error) {
      dirtyEl.textContent = "无法编辑";
      dirtyEl.className = "cs-dirty err";
    } else if (codeFileDirty(st, st.active)) {
      dirtyEl.textContent = "● 未保存";
      dirtyEl.className = "cs-dirty dirty";
    } else {
      dirtyEl.textContent = "已保存";
      dirtyEl.className = "cs-dirty";
    }
  }
  const badge = document.getElementById("codeLangBadge");
  if (badge) badge.textContent = lang.label;
  updateCodeSaveButton();
}

function updateCodeBreadcrumb(rel) {
  const el = document.getElementById("codeBreadcrumb");
  if (!el) return;
  if (!rel) {
    el.innerHTML = `<span class="cb-part">未打开文件</span>`;
    return;
  }
  const parts = rel.split("/");
  el.innerHTML = parts
    .map((part, i) => {
      const isLast = i === parts.length - 1;
      const sep = i ? `<span class="cb-sep">›</span>` : "";
      return isLast
        ? `${sep}<span class="cb-file">${codeFileBadge(part)}<span>${esc(part)}</span></span>`
        : `${sep}<span class="cb-part">${esc(part)}</span>`;
    })
    .join("");
  el.title = rel;
}

function renderCodeEditor() {
  const host = document.getElementById("codeEditorHost");
  if (!host) return;
  const st = C;
  const rel = st.active;
  updateCodeBreadcrumb(rel);
  if (!rel) {
    host.innerHTML = `<div class="code-empty-editor">
      <div class="cev-icon">${icon("terminal", 30)}</div>
      <div class="cev-title">选择一个文件开始编辑</div>
      <div class="cev-hint">从左侧资源管理器打开文件，或点击「新建文件」按钮。支持修改后保存、插入新文件。</div>
      <div class="cev-keys"><span>⌘S / Ctrl+S 保存</span><span>Tab 缩进 2 空格</span></div>
    </div>`;
    updateCodeStatus();
    return;
  }
  const f = codeFileState(st, rel);
  if (f.loading && !f.loaded) {
    host.innerHTML = `<div class="code-empty-editor"><span class="spinner"></span><div class="cev-hint">正在读取 ${esc(rel)}…</div></div>`;
    updateCodeStatus();
    return;
  }
  if (f.error) {
    host.innerHTML = `<div class="code-empty-editor">
      <div class="cev-icon err">!</div>
      <div class="cev-title">无法打开这个文件</div>
      <div class="cev-hint err">${esc(f.error)}</div>
      <button class="btn-sm" type="button" id="codeFileRetry">重新读取</button>
    </div>`;
    const retry = document.getElementById("codeFileRetry");
    if (retry) retry.onclick = () => S.active?.path && loadCodeFile(S.active.path, rel);
    updateCodeStatus();
    return;
  }
  const lang = codeLangFor(rel);
  const content = String(f.content || "");
  const lines = Math.max(1, content.split("\n").length);
  host.innerHTML = `<div class="code-edit-wrap">
    <div class="code-gutter" id="codeGutter" aria-hidden="true">${lineNumbersHtml(lines)}</div>
    <div class="code-editor-stack">
      <pre class="code-highlight" id="codeHighlight" aria-hidden="true"><code>${highlightCode(content, lang.id)}\n</code></pre>
      <textarea class="code-edit-area" id="codeEditArea" spellcheck="false" wrap="off" autocomplete="off" autocorrect="off" autocapitalize="off" aria-label="代码编辑器">${esc(content)}</textarea>
    </div>
  </div>`;
  const ta = host.querySelector("#codeEditArea");
  const pre = host.querySelector("#codeHighlight");
  const gutter = host.querySelector("#codeGutter");
  const syncScroll = () => {
    if (!ta || !pre || !gutter) return;
    pre.scrollTop = ta.scrollTop;
    pre.scrollLeft = ta.scrollLeft;
    gutter.scrollTop = ta.scrollTop;
  };
  ta.addEventListener("scroll", syncScroll);
  ta.addEventListener("input", () => {
    const oldDirty = codeFileDirty(st, rel);
    f.content = ta.value;
    const nowDirty = codeFileDirty(st, rel);
    updateCodeHighlightDom(st, rel);
    updateCodeGutterDom(rel);
    if (oldDirty !== nowDirty) updateCodeTabDirtyDom(rel, nowDirty);
    updateCodeStatus();
    syncScroll();
  });
  ta.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      e.stopPropagation();
      void saveActiveCodeFile();
      return;
    }
    if (e.key === "Tab" && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      const start = ta.selectionStart;
      const end = ta.selectionEnd;
      ta.value = ta.value.slice(0, start) + "  " + ta.value.slice(end);
      ta.selectionStart = ta.selectionEnd = start + 2;
      ta.dispatchEvent(new Event("input", { bubbles: true }));
    }
  });
  updateCodeStatus();
  syncScroll();
}

function updateCodeGitStatus() {
  const el = document.getElementById("codeStatusGit");
  if (!el) return;
  const g = C.git;
  if (!g) {
    el.textContent = C.gitLoading ? "Git 检查中…" : "Git";
    el.title = "";
    return;
  }
  if (!g.isRepo) {
    el.textContent = "未初始化 Git";
    el.title = "点击右上角「git推送」会自动初始化并创建 forge-dev 分支";
    return;
  }
  const branch = g.branch || "（无分支）";
  const changes = g.changes ? ` · ${g.changes} 处改动` : " · 无改动";
  el.textContent = `${branch}${changes}${g.remote ? " · 远程已配置" : ""}`;
  el.title = g.remote ? `origin: ${g.remote}` : "还没有填写 Git 仓库地址（调用 git推送 时会要求填写）";
}

// ---------- 代码页：内置终端 + 一键启动 ----------
function stripTerminalAnsi(text) {
  return String(text || "")
    .replace(/\x1b\][^\x07]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "")
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n");
}

/** 把终端纯文本渲染成可点击链接的 HTML（类似 VS Code：Ctrl / ⌘ + 点击打开）。
 *  只识别 http(s) 链接，其余文本一律转义，避免终端输出里的 HTML 被当成标签执行。 */
function renderTerminalHtml(text) {
  const src = String(text || "");
  const re = /https?:\/\/[^\s<>"'`]+/g;
  let out = "";
  let last = 0;
  let m;
  while ((m = re.exec(src))) {
    let url = m[0].replace(/[.,;:!?)\]]+$/, "");
    if (!url) continue;
    const start = m.index;
    out += esc(src.slice(last, start));
    out += `<span class="ctm-link" data-url="${esc(url)}" title="Ctrl / ⌘ + 点击打开链接">${esc(url)}</span>`;
    last = start + url.length;
    re.lastIndex = last;
  }
  out += esc(src.slice(last));
  return out;
}

function appendCodeTerminal(path, st, text, forceScroll = false) {
  const clean = stripTerminalAnsi(text);
  if (!clean) return;
  st.terminalText = (st.terminalText || "") + clean;
  if (st.terminalText.length > 300000) st.terminalText = st.terminalText.slice(-240000);
  if (S.active?.path !== path || S.tab !== "code" || codeState(path) !== st) return;
  const out = document.getElementById("codeTerminalOut");
  const body = document.getElementById("codeTerminalBody");
  if (!out) return;
  const stick = body ? body.scrollHeight - body.scrollTop - body.clientHeight < 60 : true;
  out.innerHTML = renderTerminalHtml(st.terminalText);
  if (body && (stick || forceScroll)) body.scrollTop = body.scrollHeight;
}

function handleTerminalEvent(ev) {
  if (!ev || !ev.project) return;
  const st = codeState(ev.project);
  if (ev.sessionId && st.terminalSessionId && ev.sessionId !== st.terminalSessionId) return;
  if (ev.kind === "output") {
    appendCodeTerminal(ev.project, st, ev.data || "");
  } else if (ev.kind === "exit") {
    st.terminalAlive = false;
    st.terminalSessionId = 0;
    appendCodeTerminal(ev.project, st, `\n[终端进程已退出，退出码 ${ev.data || "0"}]\n`);
    syncCodeTerminalDom(ev.project, st);
  }
}

function syncCodeTerminalDom(path, st, focusInput = false) {
  if (S.active?.path !== path || S.tab !== "code" || codeState(path) !== st) return;
  const panel = document.getElementById("codeTerminal");
  if (!panel) return;
  panel.hidden = !st.terminalOpen;
  const main = document.getElementById("codeMain");
  if (main) main.classList.toggle("terminal-max", !!st.terminalMax);
  if (!st.terminalMax) panel.style.height = `${st.terminalHeight || 320}px`;
  const maxBtn = document.getElementById("codeTerminalMax");
  if (maxBtn) {
    maxBtn.innerHTML = icon(st.terminalMax ? "minimize-2" : "maximize", 13);
    maxBtn.title = st.terminalMax ? "退出终端全屏" : "终端全屏（只占代码区域，不遮挡左侧目录）";
  }
  const toggle = document.getElementById("codeTerminalToggle");
  if (toggle) {
    toggle.classList.toggle("active", !!st.terminalOpen);
    toggle.title = st.terminalOpen ? "收起集成终端" : "打开集成终端";
  }
  const title = document.getElementById("codeTerminalTitle");
  if (title) title.textContent = st.terminalShell || "shell";
  const out = document.getElementById("codeTerminalOut");
  const body = document.getElementById("codeTerminalBody");
  if (out) out.innerHTML = renderTerminalHtml(st.terminalText || "");
  if (body && st.terminalOpen) body.scrollTop = body.scrollHeight;
  const runBtn = document.getElementById("codeRunBtn");
  if (runBtn) {
    runBtn.disabled = !!st.terminalStarting;
    runBtn.innerHTML = st.terminalStarting
      ? '<span class="spinner"></span> 启动中…'
      : `${icon("play", 14)} 一键启动`;
  }
  const stopBtn = document.getElementById("codeTerminalStop");
  if (stopBtn) stopBtn.disabled = !st.terminalAlive;
  if (st.terminalOpen && focusInput) {
    setTimeout(() => document.getElementById("codeTerminalInput")?.focus(), 0);
  }
}

async function ensureCodeTerminal(path, st) {
  if (st.terminalSessionId && st.terminalAlive) return true;
  try {
    const info = await invoke("terminal_open", { project: path });
    st.terminalSessionId = Number(info?.sessionId) || 0;
    st.terminalShell = info?.shell || "shell";
    st.terminalAlive = true;
    syncCodeTerminalDom(path, st);
    return true;
  } catch (e) {
    st.terminalAlive = false;
    st.terminalSessionId = 0;
    const prefix = st.terminalText && !st.terminalText.endsWith("\n") ? "\n" : "";
    appendCodeTerminal(path, st, `${prefix}[无法打开终端] ${e}\n`, true);
    toast(`无法打开终端: ${e}`, "error");
    syncCodeTerminalDom(path, st);
    return false;
  }
}

async function openCodeTerminal(path, st, { focus = true } = {}) {
  st.terminalOpen = true;
  syncCodeTerminalDom(path, st, false);
  const ok = await ensureCodeTerminal(path, st);
  if (st === codeState(path)) {
    if (S.active?.path === path && S.tab === "code") syncCodeTerminalDom(path, st, focus && ok);
  }
  return ok;
}

async function sendCodeTerminalLine(path, st, line, { echo = true } = {}) {
  const ok = await ensureCodeTerminal(path, st);
  if (!ok) return false;
  if (echo) {
    const prefix = st.terminalText && !st.terminalText.endsWith("\n") ? "\n" : "";
    appendCodeTerminal(path, st, `${prefix}$ ${line}\n`, true);
  }
  try {
    await invoke("terminal_input", { project: path, data: `${line}\n` });
    return true;
  } catch (e) {
    st.terminalAlive = false;
    st.terminalSessionId = 0;
    appendCodeTerminal(path, st, `\n[写入终端失败] ${e}\n`, true);
    syncCodeTerminalDom(path, st);
    return false;
  }
}

const UNIAPP_PLATFORMS = [
  { v: "mp-weixin", label: "微信小程序", hint: "在 HBuilderX 中运行到微信开发者工具", icon: "message-square" },
  { v: "h5", label: "H5 浏览器", hint: "在浏览器中运行 H5 页面", icon: "globe" },
  { v: "app-android", label: "Android", hint: "运行到 Android 真机 / 模拟器", icon: "monitor" },
  { v: "app-ios", label: "iOS", hint: "运行到 iOS 真机 / 模拟器", icon: "monitor" },
  { v: "mp-alipay", label: "支付宝小程序", hint: "编译到支付宝小程序开发者工具", icon: "message-square" },
  { v: "mp-toutiao", label: "抖音小程序", hint: "编译到抖音小程序开发者工具", icon: "message-square" },
];

function pickUniappPlatform() {
  return new Promise((resolve) => {
    const ov = document.createElement("div");
    ov.className = "overlay uniapp-platform-overlay";
    ov.innerHTML = `
      <div class="modal" style="width:500px">
        <div class="modal-head"><h2>选择 uni-app 运行平台</h2><button class="icon-btn" id="upClose">${icon("x", 16)}</button></div>
        <div class="modal-body">
          <div class="field-hint" style="margin-bottom:12px">选择后会在 HBuilderX 中打开 uniapp/ 项目，并按对应平台给出运行入口。</div>
          <div class="platform-pick">
            ${UNIAPP_PLATFORMS.map(
              (p) => `<button class="platform-item" data-platform="${p.v}" type="button">
                <span class="platform-ico">${icon(p.icon, 18)}</span>
                <span class="platform-info"><b>${esc(p.label)}</b><span>${esc(p.hint)}</span></span>
              </button>`
            ).join("")}
          </div>
        </div>
        <div class="modal-foot"><button class="btn btn-ghost" id="upCancel">取消</button></div>
      </div>`;
    document.body.appendChild(ov);
    const close = (val) => {
      ov.remove();
      resolve(val);
    };
    ov.querySelector("#upClose").onclick = () => close(null);
    ov.querySelector("#upCancel").onclick = () => close(null);
    ov.addEventListener("click", (e) => {
      if (e.target === ov) close(null);
    });
    ov.querySelectorAll("[data-platform]").forEach((b) => {
      b.onclick = () => close(b.dataset.platform);
    });
  });
}

async function launchDevtoolsFromCode(path, kind) {
  const st = codeState(path);
  if (st.terminalStarting) return;
  st.terminalStarting = true;
  syncCodeTerminalDom(path, st, true);
  try {
    let platform = null;
    if (kind === "uniapp") {
      platform = await pickUniappPlatform();
      if (!platform) return;
    }
    const result = await invoke("launch_developer_tools", { project: path, platform });
    const msg = result?.note || "已打开开发者工具";
    toast(msg, "success");
    if (st.terminalOpen) appendCodeTerminal(path, st, `[开发者工具] ${msg}\n`, true);
  } catch (e) {
    toast(`${kind === "uniapp" ? "打开 HBuilderX 失败" : "打开微信开发者工具失败"}: ${e}`, "error");
  } finally {
    st.terminalStarting = false;
    syncCodeTerminalDom(path, st, true);
  }
}

async function startProjectFromCode(container, path) {
  const active = S.active?.path === path ? S.active : S.projects.find((p) => p.path === path);
  const kind = active?.kind || "";
  if (kind === "miniprogram" || kind === "uniapp") {
    return launchDevtoolsFromCode(path, kind);
  }
  const st = codeState(path);
  if (st.terminalStarting) return;
  st.terminalStarting = true;
  st.terminalOpen = true;
  syncCodeTerminalDom(path, st, true);
  try {
    const ok = await ensureCodeTerminal(path, st);
    if (!ok) return;
    const plan = await invoke("terminal_run_plan", { project: path });
    const prefix = st.terminalText && !st.terminalText.endsWith("\n") ? "\n" : "";
    appendCodeTerminal(path, st, `${prefix}[一键启动] ${plan.note || ""}\n$ ${plan.command}\n`, true);
    try {
      await invoke("terminal_exec", { project: path, command: plan.command });
    } catch (e) {
      st.terminalAlive = false;
      st.terminalSessionId = 0;
      appendCodeTerminal(path, st, `\n[执行启动命令失败] ${e}\n`, true);
      syncCodeTerminalDom(path, st);
      return;
    }
  } catch (e) {
    appendCodeTerminal(path, st, `\n[一键启动失败] ${e}\n`, true);
    toast(`一键启动失败: ${e}`, "error");
  } finally {
    st.terminalStarting = false;
    syncCodeTerminalDom(path, st, true);
  }
}

// ---------- 代码页：资源管理器右键菜单（参考 VS Code，保留常用项） ----------
let codeMenuEl = null;
function closeCodeTreeMenu() {
  codeMenuEl?.remove();
  codeMenuEl = null;
  document.removeEventListener("mousedown", onCodeMenuOutside, true);
  document.removeEventListener("keydown", onCodeMenuEsc, true);
}
function onCodeMenuOutside(e) {
  if (codeMenuEl && !codeMenuEl.contains(e.target)) closeCodeTreeMenu();
}
function onCodeMenuEsc(e) {
  if (e.key === "Escape") closeCodeTreeMenu();
}

async function copyCodeText(text, label) {
  try {
    await navigator.clipboard.writeText(text);
    toast(`已复制${label}`, "success");
  } catch (e) {
    toast(`复制失败: ${e}`, "error");
  }
}

function openCodeTreeMenu(x, y, project, rel, isDir) {
  closeCodeTreeMenu();
  const name = rel.split("/").pop() || rel;
  const items = [];
  if (!isDir) items.push({ id: "open", label: "打开", icon: icon("file-code", 15) });
  items.push({ id: "reveal", label: "在访达中显示", icon: icon("folder-open", 15) });
  items.push({ id: "terminal", label: "在集成终端中打开", icon: icon("terminal", 15) });
  items.push({ id: "copyPath", label: "复制路径", icon: icon("copy", 15) });
  items.push({ id: "copyRel", label: "复制相对路径", icon: icon("copy", 15) });
  items.push({ id: "rename", label: "重命名…", icon: icon("pencil", 15) });
  items.push({ id: "delete", label: "删除", icon: icon("trash-2", 15), danger: true });

  codeMenuEl = document.createElement("div");
  codeMenuEl.className = "ctx-menu code-tree-menu";
  codeMenuEl.innerHTML = `
    <div class="ctx-title" title="${esc(rel)}">${esc(name)}</div>
    ${items
      .map(
        (it) => `<button class="ctx-item ${it.danger ? "danger" : ""}" data-act="${it.id}">
          <span class="ctx-ico">${it.icon}</span><span>${esc(it.label)}</span>
        </button>`
      )
      .join("")}
  `;
  document.body.appendChild(codeMenuEl);
  const rect = codeMenuEl.getBoundingClientRect();
  const left = Math.min(x, window.innerWidth - rect.width - 8);
  const top = Math.min(y, window.innerHeight - rect.height - 8);
  codeMenuEl.style.left = `${Math.max(8, left)}px`;
  codeMenuEl.style.top = `${Math.max(8, top)}px`;

  codeMenuEl.querySelectorAll(".ctx-item").forEach((btn) => {
    btn.onclick = async () => {
      const act = btn.dataset.act;
      closeCodeTreeMenu();
      const st = codeState(project);
      if (act === "open") openCodeFile(rel);
      else if (act === "reveal")
        invoke("code_reveal", { project, rel }).catch((e) => toast(`打开路径失败: ${e}`, "error"));
      else if (act === "terminal") {
        const dirRel = isDir ? rel : rel.split("/").slice(0, -1).join("/");
        const ok = await openCodeTerminal(project, st, { focus: true });
        if (ok && dirRel) {
          const quoted = dirRel.replace(/"/g, '\\"');
          await sendCodeTerminalLine(project, st, `cd "${quoted}"`, { echo: true });
        }
      } else if (act === "copyPath") await copyCodeText(`${project.replace(/[\\/]+$/, "")}/${rel}`, "路径");
      else if (act === "copyRel") await copyCodeText(rel, "相对路径");
      else if (act === "rename") openRenameCodeDialog(project, rel, isDir);
      else if (act === "delete") await deleteCodePathFlow(project, rel, isDir);
    };
  });
  setTimeout(() => {
    document.addEventListener("mousedown", onCodeMenuOutside, true);
    document.addEventListener("keydown", onCodeMenuEsc, true);
  }, 0);
}

function remapCodeStateAfterRename(st, oldRel, newRel) {
  const match = (p) => p === oldRel || p.startsWith(`${oldRel}/`);
  const map = (p) => (p === oldRel ? newRel : `${newRel}${p.slice(oldRel.length)}`);
  const tabs = [];
  const files = {};
  for (const rel of st.tabs) {
    const nr = match(rel) ? map(rel) : rel;
    if (!tabs.includes(nr)) tabs.push(nr);
    if (st.files[rel]) files[nr] = st.files[rel];
  }
  st.tabs = tabs;
  st.files = files;
  if (st.active && match(st.active)) st.active = map(st.active);
  const collapsed = new Set();
  for (const p of st.collapsed) collapsed.add(match(p) ? map(p) : p);
  st.collapsed = collapsed;
}

function removeCodeStatePaths(st, rel) {
  const match = (p) => p === rel || p.startsWith(`${rel}/`);
  const idx = st.tabs.findIndex(match);
  st.tabs = st.tabs.filter((t) => !match(t));
  for (const k of Object.keys(st.files)) {
    if (match(k)) delete st.files[k];
  }
  for (const p of [...st.collapsed]) {
    if (match(p)) st.collapsed.delete(p);
  }
  if (st.active && match(st.active)) {
    st.active = st.tabs[Math.min(Math.max(idx, 0), st.tabs.length - 1)] || "";
  }
}

async function reloadCodeAfterFsChange(project, st) {
  st.treeLoaded = false;
  await loadCodeTree(project);
  if (!isCurrentCode(project, st)) return;
  renderCodeTabs();
  renderCodeExplorer();
  renderCodeEditor();
  updateCodeStatus();
  void refreshCodeGitInfo(project);
  if (st.active) {
    const f = codeFileState(st, st.active);
    if (!f.loaded && !f.loading) void loadCodeFile(project, st.active);
  }
}

function openRenameCodeDialog(project, rel, isDir) {
  const oldName = rel.split("/").pop() || rel;
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal" style="max-width:440px">
      <div class="modal-head">
        <h2>重命名${isDir ? "目录" : "文件"}</h2>
        <button class="icon-btn" id="crnClose">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="field">
          <label>新名称</label>
          <input type="text" id="crnInput" value="${esc(oldName)}" placeholder="输入新的名称" />
          <div class="field-hint">原路径：${esc(rel)}</div>
        </div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="crnCancel">取消</button>
        <button class="btn btn-primary" id="crnOk">保存</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const input = overlay.querySelector("#crnInput");
  input.focus();
  input.select();
  const close = () => overlay.remove();
  overlay.querySelector("#crnClose").onclick = close;
  overlay.querySelector("#crnCancel").onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay) close();
  };
  const submit = async () => {
    const name = input.value.trim();
    if (!name) {
      toast("名称不能为空", "error");
      return;
    }
    if (name === oldName) {
      close();
      return;
    }
    try {
      const newRel = await invoke("code_rename", { project, rel, newName: name });
      const st = codeState(project);
      remapCodeStateAfterRename(st, rel, newRel);
      close();
      await reloadCodeAfterFsChange(project, st);
      toast(`已重命名为 ${newRel.split("/").pop()}`, "success");
    } catch (e) {
      toast(`重命名失败: ${e}`, "error");
    }
  };
  overlay.querySelector("#crnOk").onclick = submit;
  input.onkeydown = (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      submit();
    } else if (e.key === "Escape") {
      close();
    }
  };
}

async function deleteCodePathFlow(project, rel, isDir) {
  const ok = await confirmDialog({
    title: `删除${isDir ? "目录" : "文件"}`,
    message: `确定要删除 \`${rel}\` 吗？\n\n此操作**不可撤销**，${isDir ? "目录内的所有文件都会一并删除" : "文件将从磁盘移除"}。`,
    okText: "删除",
    cancelText: "取消",
    danger: true,
  });
  if (!ok) return;
  try {
    await invoke("code_delete", { project, rel });
    const st = codeState(project);
    removeCodeStatePaths(st, rel);
    await reloadCodeAfterFsChange(project, st);
    toast(`已删除 ${rel}`, "success");
  } catch (e) {
    toast(`删除失败: ${e}`, "error");
  }
}

function renderCode(container) {
  const active = S.active;
  if (!active) {
    container.innerHTML = `<div class="empty-state"><h2>选择一个项目</h2><p>选择或新建项目后即可查看和修改前后端代码。</p></div>`;
    return;
  }
  const path = active.path;
  C = codeState(path);
  const st = C;
  container.innerHTML = `<div class="code-view">
    <div class="code-top">
      <div class="ctb-info">
        <span class="ctb-icon">&lt;/&gt;</span>
        <div>
          <div class="ctb-title">代码</div>
          <div class="ctb-sub">${esc(active.name)} · 前端 / 后端源码 · 可直接修改与插入文件</div>
        </div>
      </div>
      <div class="ctb-actions">
        <button class="btn-sm code-action-btn run" id="codeRunBtn" type="button" title="${active.kind === "miniprogram" ? "一键启动：唤醒微信开发者工具打开 miniprogram/" : active.kind === "uniapp" ? "一键启动：选择运行平台并在 HBuilderX 中打开 uniapp/" : active.kind === "minigame" ? (active.frontend === "godot" ? "一键启动：用本机 Godot 4 运行小游戏（需已安装 Godot）" : active.frontend === "laya" ? "一键启动：用 LayaAir CLI 启动小游戏预览（需已安装 layaair CLI）" : active.frontend === "talos" ? "一键启动：用本机 Talos CLI（argus）运行小游戏（仅 Windows 10/11，需安装 Talos Hub）" : `一键启动：在浏览器运行小游戏（${GAME_ENGINE_SHORT[active.frontend] || "Vite"}，自动安装依赖并启动开发服务）`) : "一键启动项目：自动拉起终端，检测依赖，缺少依赖时自动安装后启动"}">${st.terminalStarting ? '<span class="spinner"></span> 启动中…' : `${icon("play", 14)} 一键启动`}</button>
        ${active.kind !== "minigame" ? `<button class="btn-sm code-action-btn verify" id="codeVerifyBtn" type="button" title="确定性验收：静态检查 + 构建 / 语法检查，未通过可用 Claude 自动修复（最多 2 轮）">${icon("circle-check", 14)} 验收</button>` : ""}
        <button class="btn-sm code-action-btn history" id="codeReviewHistoryTopBtn" type="button" title="查看历史审查与复查报告（保存在 .forge/code-reviews/）">${icon("history", 14)} 审查历史</button>
        <button class="btn-sm code-action-btn review" id="codeReviewBtn" type="button" title="强制只读审查：合规性 / 漏洞与 Bug / 敏感信息泄露 / .gitignore">${icon("shield-check", 14)} 审查代码</button>
        <button class="btn-sm code-action-btn push" id="codeGitPushBtn" type="button" title="推送前强制执行代码审查，合格后才允许提交并推送到 forge-dev">${icon("cloud-upload", 14)} git推送</button>
      </div>
    </div>
    <div class="code-shell ${st.reviewOpen ? "with-review" : ""}" id="codeShell">
      <aside class="code-explorer">
        <div class="ce-head">
          <span class="ce-title">资源管理器</span>
          <div class="ce-head-btns">
            <button class="ce-icon-btn" id="codeNewFileBtn" type="button" title="新建文件">${icon("file-plus-2", 15)}</button>
            <button class="ce-icon-btn" id="codeRefreshBtn" type="button" title="刷新文件列表">${icon("refresh-cw", 15)}</button>
          </div>
        </div>
        <div class="ce-search-wrap">
          <span class="ce-search-ico">${icon("search", 14)}</span>
          <input id="codeTreeFilter" type="text" placeholder="筛选文件…" value="${esc(st.filter || "")}" autocomplete="off" spellcheck="false" />
        </div>
        <div class="ce-tree" id="codeTree"></div>
        <div class="ce-foot" id="codeTreeFoot"></div>
      </aside>
      <section class="code-main ${st.terminalMax ? "terminal-max" : ""}" id="codeMain">
        <div class="code-tabbar">
          <div class="code-tabs" id="codeTabs"></div>
          <div class="code-tabbar-actions">
            <span class="code-lang" id="codeLangBadge"></span>
            <button class="btn-sm code-save-btn" id="codeSaveBtn" type="button" disabled>保存</button>
          </div>
        </div>
        <div class="code-breadcrumb" id="codeBreadcrumb"></div>
        <div class="code-editor-host" id="codeEditorHost"></div>
        <div class="code-terminal" id="codeTerminal" ${st.terminalOpen ? "" : "hidden"} style="height:${st.terminalHeight || 320}px">
          <div class="ctm-resizer" id="codeTerminalResizer" title="拖动调整终端高度"></div>
          <div class="ctm-head">
            <div class="ctm-title">
              <span class="ctm-ico">${icon("terminal", 14)}</span>
              <span class="ctm-tab">终端</span>
              <span class="ctm-shell" id="codeTerminalTitle">${esc(st.terminalShell || "shell")}</span>
            </div>
            <div class="ctm-actions">
              <button class="ctm-btn" id="codeTerminalMax" type="button" title="${st.terminalMax ? "退出终端全屏" : "终端全屏（只占代码区域，不遮挡左侧目录）"}">${icon(st.terminalMax ? "minimize-2" : "maximize", 13)}</button>
              <button class="ctm-btn" id="codeTerminalStop" type="button" title="结束终端进程">${icon("square", 11)} 结束</button>
              <button class="ctm-btn" id="codeTerminalClear" type="button" title="清空终端输出">${icon("trash-2", 13)}</button>
              <button class="ctm-btn" id="codeTerminalClose" type="button" title="关闭终端面板">${icon("x", 13)}</button>
            </div>
          </div>
          <div class="code-terminal-body" id="codeTerminalBody"><pre class="code-terminal-out" id="codeTerminalOut">${renderTerminalHtml(st.terminalText || "")}</pre></div>
          <div class="code-terminal-input-row">
            <span class="ctm-prompt" id="codeTerminalPrompt">$</span>
            <input id="codeTerminalInput" type="text" placeholder="输入命令后回车执行（↑ / ↓ 查看历史）" autocomplete="off" spellcheck="false" />
          </div>
        </div>
        <div class="code-status">
          <span class="cs-path" id="codeStatusPath">未打开文件</span>
          <button class="cs-term-btn ${st.terminalOpen ? "active" : ""}" id="codeTerminalToggle" type="button" title="切换集成终端">${icon("terminal", 13)}</button>
          <span class="cs-spacer"></span>
          <span class="cs-dirty" id="codeStatusDirty"></span>
          <span class="cs-git" id="codeStatusGit">Git</span>
        </div>
      </section>
      <aside class="code-review-panel" id="codeReviewPanel" ${st.reviewOpen ? "" : "hidden"}>
        <div class="crp-head">
          <div class="crp-head-title">
            <span class="crp-head-ico">${icon("shield-check", 18)}</span>
            <div>
              <div class="crp-title" id="codeReviewTitle">代码审查</div>
              <div class="crp-state" id="codeReviewState">只读审查 · 不改动任何文件</div>
            </div>
          </div>
          <div class="crp-head-btns">
            <button class="btn-sm crp-history-btn" id="codeReviewHistoryBtn" type="button" title="查看历史审查与复查报告">历史</button>
            <button class="btn-sm crp-stop" id="codeReviewStop" type="button" data-stop-task="code" hidden>${icon("square", 11)} 停止</button>
            <button class="ce-icon-btn" id="codeReviewClose" type="button" title="关闭审查面板">${icon("x", 16)}</button>
          </div>
        </div>
        <div class="crp-body" id="codeReviewBody"></div>
      </aside>
    </div>
  </div>`;

  // 顶部操作
  const reviewBtn = container.querySelector("#codeReviewBtn");
  if (reviewBtn) reviewBtn.onclick = () => void startCodeReview(container, { forPush: false });
  const historyTopBtn = container.querySelector("#codeReviewHistoryTopBtn");
  if (historyTopBtn)
    historyTopBtn.onclick = () => {
      if (S.active?.path) void openCodeReviewHistoryModal(S.active.path);
    };
  const pushBtn = container.querySelector("#codeGitPushBtn");
  if (pushBtn) pushBtn.onclick = () => void doCodeGitPushFlow(container);
  const runBtn = container.querySelector("#codeRunBtn");
  if (runBtn) runBtn.onclick = () => void startProjectFromCode(container, path);
  const verifyBtn = container.querySelector("#codeVerifyBtn");
  if (verifyBtn) verifyBtn.onclick = () => openVerifyModal(path);
  const termToggle = container.querySelector("#codeTerminalToggle");
  if (termToggle)
    termToggle.onclick = () => {
      if (st.terminalOpen) {
        st.terminalOpen = false;
        syncCodeTerminalDom(path, st);
      } else {
        void openCodeTerminal(path, st, { focus: true });
      }
    };
  const termClose = container.querySelector("#codeTerminalClose");
  if (termClose)
    termClose.onclick = () => {
      st.terminalOpen = false;
      syncCodeTerminalDom(path, st);
    };
  const termMax = container.querySelector("#codeTerminalMax");
  if (termMax)
    termMax.onclick = () => {
      st.terminalMax = !st.terminalMax;
      syncCodeTerminalDom(path, st, true);
    };
  const termResizer = container.querySelector("#codeTerminalResizer");
  if (termResizer)
    termResizer.onpointerdown = (e) => {
      if (st.terminalMax) return;
      e.preventDefault();
      const startY = e.clientY;
      const startH = st.terminalHeight || 320;
      const main = document.getElementById("codeMain");
      const maxH = Math.max(180, (main?.clientHeight || 600) - 96);
      const onMove = (ev) => {
        st.terminalHeight = Math.max(160, Math.min(maxH, startH - (ev.clientY - startY)));
        const panel = document.getElementById("codeTerminal");
        if (panel) panel.style.height = `${st.terminalHeight}px`;
      };
      const onUp = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
      };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    };
  const termClear = container.querySelector("#codeTerminalClear");
  if (termClear)
    termClear.onclick = () => {
      st.terminalText = "";
      syncCodeTerminalDom(path, st);
    };
  const termStop = container.querySelector("#codeTerminalStop");
  if (termStop)
    termStop.onclick = () => {
      void invoke("terminal_stop", { project: path }).catch(() => {});
      st.terminalAlive = false;
      st.terminalSessionId = 0;
      appendCodeTerminal(path, st, `${st.terminalText && !st.terminalText.endsWith("\n") ? "\n" : ""}[已结束终端进程]\n`, true);
      syncCodeTerminalDom(path, st);
    };
  const termInput = container.querySelector("#codeTerminalInput");
  const termBody = container.querySelector("#codeTerminalBody");
  if (termBody)
    termBody.onclick = (e) => {
      const link = e.target.closest?.(".ctm-link");
      if (link && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        e.stopPropagation();
        const url = link.dataset.url;
        if (url) invoke("open_external", { url }).catch((err) => toast(`打开链接失败: ${err}`, "error"));
        return;
      }
      document.getElementById("codeTerminalInput")?.focus();
    };
  if (termInput) {
    termInput.onkeydown = (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        const line = termInput.value;
        if (!line.trim()) return;
        termInput.value = "";
        if (st.terminalHistory[st.terminalHistory.length - 1] !== line) st.terminalHistory.push(line);
        if (st.terminalHistory.length > 100) st.terminalHistory.shift();
        st.terminalHistoryIdx = st.terminalHistory.length;
        void sendCodeTerminalLine(path, st, line);
      } else if (e.key === "ArrowUp") {
        if (!st.terminalHistory.length) return;
        e.preventDefault();
        st.terminalHistoryIdx = Math.max(0, (st.terminalHistoryIdx < 0 ? st.terminalHistory.length : st.terminalHistoryIdx) - 1);
        termInput.value = st.terminalHistory[st.terminalHistoryIdx] || "";
        termInput.setSelectionRange(termInput.value.length, termInput.value.length);
      } else if (e.key === "ArrowDown") {
        if (!st.terminalHistory.length) return;
        e.preventDefault();
        const next = Math.min(st.terminalHistory.length, (st.terminalHistoryIdx < 0 ? st.terminalHistory.length - 1 : st.terminalHistoryIdx) + 1);
        st.terminalHistoryIdx = next;
        termInput.value = next >= st.terminalHistory.length ? "" : st.terminalHistory[next] || "";
        termInput.setSelectionRange(termInput.value.length, termInput.value.length);
      } else if (e.ctrlKey && e.key.toLowerCase() === "l") {
        e.preventDefault();
        st.terminalText = "";
        syncCodeTerminalDom(path, st);
      }
    };
  }
  const newBtn = container.querySelector("#codeNewFileBtn");
  if (newBtn) newBtn.onclick = () => openNewCodeFileDialog();
  const refreshBtn = container.querySelector("#codeRefreshBtn");
  if (refreshBtn)
    refreshBtn.onclick = () => {
      st.treeLoaded = false;
      void loadCodeTree(path);
    };

  // 资源管理器筛选 / 点击
  const filterInput = container.querySelector("#codeTreeFilter");
  if (filterInput) {
    filterInput.oninput = () => {
      st.filter = filterInput.value;
      renderCodeExplorer();
    };
  }
  const treeEl = container.querySelector("#codeTree");
  if (treeEl) {
    treeEl.onclick = (e) => {
      const dirBtn = e.target.closest("[data-code-dir]");
      if (dirBtn) {
        const p = dirBtn.dataset.codeDir;
        if (!p) return;
        if (st.collapsed.has(p)) st.collapsed.delete(p);
        else st.collapsed.add(p);
        renderCodeExplorer();
        return;
      }
      const fileBtn = e.target.closest("[data-code-file]");
      if (fileBtn) openCodeFile(fileBtn.dataset.codeFile);
    };
    treeEl.oncontextmenu = (e) => {
      const dirBtn = e.target.closest("[data-code-dir]");
      const fileBtn = e.target.closest("[data-code-file]");
      if (!dirBtn && !fileBtn) return;
      e.preventDefault();
      const rel = dirBtn ? dirBtn.dataset.codeDir : fileBtn.dataset.codeFile;
      if (!rel) return;
      openCodeTreeMenu(e.clientX, e.clientY, path, rel, !!dirBtn);
    };
  }

  // 编辑器页签 / 保存
  const tabsEl = container.querySelector("#codeTabs");
  if (tabsEl) {
    tabsEl.onclick = (e) => {
      const closeBtn = e.target.closest("[data-code-close]");
      if (closeBtn) {
        e.stopPropagation();
        void closeCodeTab(closeBtn.dataset.codeClose);
        return;
      }
      const tab = e.target.closest("[data-code-tab]");
      if (tab) openCodeFile(tab.dataset.codeTab);
    };
    tabsEl.onkeydown = (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      const tab = e.target.closest("[data-code-tab]");
      if (!tab) return;
      e.preventDefault();
      openCodeFile(tab.dataset.codeTab);
    };
  }
  const saveBtn = container.querySelector("#codeSaveBtn");
  if (saveBtn) saveBtn.onclick = () => void saveActiveCodeFile();

  // 审查面板关闭 / 历史报告
  const reviewClose = container.querySelector("#codeReviewClose");
  if (reviewClose)
    reviewClose.onclick = () => {
      st.reviewOpen = false;
      renderCodeReviewPanel();
    };
  const reviewHistoryBtn = container.querySelector("#codeReviewHistoryBtn");
  if (reviewHistoryBtn)
    reviewHistoryBtn.onclick = () => {
      const cur = S.active?.path;
      if (cur) void openCodeReviewHistoryModal(cur);
    };

  renderCodeExplorer();
  renderCodeTabs();
  renderCodeEditor();
  renderCodeReviewPanel();
  updateCodeGitStatus();
  syncCodeTerminalDom(path, st, st.terminalOpen);
  if (!st.treeLoaded && !st.treeLoading) void loadCodeTree(path);
  if (st.active) {
    const f = codeFileState(st, st.active);
    if (!f.loaded && !f.loading) void loadCodeFile(path, st.active);
  }
  void refreshCodeGitInfo(path);
}

async function loadCodeTree(path) {
  const st = codeState(path);
  if (st.treeLoading) return;
  st.treeLoading = true;
  st.treeError = "";
  if (isCurrentCode(path, st)) renderCodeExplorer();
  try {
    const list = await invoke("code_tree", { project: path });
    if (st !== codeState(path)) return;
    st.tree = Array.isArray(list) ? list.map((x) => String(x)) : [];
    st.treeLoaded = true;
    st.treeLoading = false;
    if (isCurrentCode(path, st)) renderCodeExplorer();
  } catch (e) {
    if (st !== codeState(path)) return;
    st.treeLoading = false;
    st.treeError = String(e);
    if (isCurrentCode(path, st)) renderCodeExplorer();
  }
}

async function loadCodeFile(path, rel) {
  const st = codeState(path);
  const f = codeFileState(st, rel);
  if (f.loading || (f.loaded && !f.error)) {
    if (f.loaded && isCurrentCode(path, st) && st.active === rel) document.getElementById("codeEditArea")?.focus();
    return;
  }
  f.loading = true;
  f.error = "";
  if (isCurrentCode(path, st) && st.active === rel) renderCodeEditor();
  try {
    const content = await invoke("code_read", { project: path, rel });
    f.content = String(content ?? "");
    f.saved = f.content;
    f.loaded = true;
    f.loading = false;
    f.error = "";
    if (isCurrentCode(path, st) && st.active === rel) {
      renderCodeTabs();
      renderCodeEditor();
      document.getElementById("codeEditArea")?.focus({ preventScroll: true });
    } else if (isCurrentCode(path, st)) {
      renderCodeTabs();
    }
  } catch (e) {
    f.loading = false;
    f.error = String(e);
    if (isCurrentCode(path, st) && st.active === rel) {
      renderCodeTabs();
      renderCodeEditor();
    }
  }
}

function openCodeFile(rel) {
  if (!rel) return;
  const st = C;
  if (!st.tabs.includes(rel)) st.tabs.push(rel);
  st.active = rel;
  renderCodeTabs();
  renderCodeExplorer();
  renderCodeEditor();
  const f = codeFileState(st, rel);
  if (!f.loaded && !f.loading) void loadCodeFile(S.active.path, rel);
  else document.getElementById("codeEditArea")?.focus({ preventScroll: true });
}

async function closeCodeTab(rel) {
  if (!rel) return;
  const st = C;
  if (!st.tabs.includes(rel)) return;
  if (codeFileDirty(st, rel)) {
    const ok = await confirmDialog({
      title: "关闭未保存的文件",
      message: `\`${rel}\` 有**未保存的修改**，关闭后会丢失。确定放弃修改并关闭吗？`,
      okText: "放弃修改",
      cancelText: "取消",
      danger: true,
    });
    if (!ok) return;
  }
  const idx = st.tabs.indexOf(rel);
  st.tabs.splice(idx, 1);
  delete st.files[rel];
  if (st.active === rel) {
    st.active = st.tabs[Math.min(idx, st.tabs.length - 1)] || "";
    if (st.active) {
      const nf = codeFileState(st, st.active);
      if (!nf.loaded && !nf.loading) void loadCodeFile(S.active.path, st.active);
    }
  }
  if (isCurrentCode(S.active?.path, st)) {
    renderCodeTabs();
    renderCodeExplorer();
    renderCodeEditor();
  }
}

async function saveActiveCodeFile() {
  const path = S.active?.path;
  if (!path) return;
  const st = C;
  const rel = st.active;
  if (!rel) return;
  const f = codeFileState(st, rel);
  if (!f.loaded || f.error || f.saving) return;
  if (!codeFileDirty(st, rel)) {
    updateCodeStatus();
    return;
  }
  f.saving = true;
  const sent = f.content;
  updateCodeStatus();
  renderCodeTabs();
  try {
    const bytes = await invoke("code_write", { project: path, rel, content: sent });
    f.saved = sent;
    f.saving = false;
    const dirty = codeFileDirty(st, rel);
    if (isCurrentCode(path, st)) {
      if (st.active === rel) updateCodeTabDirtyDom(rel, dirty);
      renderCodeTabs();
      if (st.active === rel) updateCodeStatus();
      renderCodeExplorer();
    }
    toast(`已保存 ${rel.split("/").pop()}（${bytes} 字节）`, "success");
    void refreshCodeGitInfo(path);
  } catch (e) {
    f.saving = false;
    if (isCurrentCode(path, st) && st.active === rel) {
      updateCodeStatus();
      renderCodeTabs();
    }
    toast(`保存失败：${e}`, "error");
  }
}

async function refreshCodeGitInfo(path) {
  const st = codeState(path);
  if (st.gitLoading) return;
  st.gitLoading = true;
  if (C === st && S.tab === "code") updateCodeGitStatus();
  try {
    const info = await invoke("code_git_info", { project: path });
    st.git = info;
    st.gitLoading = false;
    if (C === st && S.tab === "code") updateCodeGitStatus();
  } catch {
    st.gitLoading = false;
    if (C === st && S.tab === "code") updateCodeGitStatus();
  }
}

function openNewCodeFileDialog() {
  const path = S.active?.path;
  if (!path) return;
  const st = C;
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal code-new-modal" style="max-width:480px">
      <div class="modal-head">
        <h2>插入新文件</h2>
        <button class="icon-btn" id="cnClose" type="button">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="field">
          <label>项目内相对路径</label>
          <input type="text" id="cnPath" placeholder="例如 src/components/NewPanel.vue" autocomplete="off" spellcheck="false" />
          <div class="field-hint">会自动创建所在目录；已存在的文件不会被覆盖。支持前端 / 后端任意文本文件。</div>
          <div class="cn-error" id="cnError" hidden></div>
        </div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="cnCancel" type="button">取消</button>
        <button class="btn btn-primary" id="cnOk" type="button">创建并打开</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const $ = (id) => overlay.querySelector(`#${id}`);
  const input = $("cnPath");
  const errEl = $("cnError");
  const okBtn = $("cnOk");
  const close = () => overlay.remove();
  input.focus();
  $("cnClose").onclick = close;
  $("cnCancel").onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay) close();
  };
  const showErr = (msg) => {
    errEl.textContent = msg;
    errEl.hidden = false;
  };
  const submit = async () => {
    const rel = input.value.trim().replace(/\\/g, "/");
    if (!rel) {
      showErr("请输入文件路径，例如 src/app.js");
      input.focus();
      return;
    }
    okBtn.disabled = true;
    okBtn.textContent = "创建中…";
    errEl.hidden = true;
    try {
      const created = String(await invoke("code_create", { project: path, rel }));
      close();
      if (st === codeState(path)) {
        if (!st.tree.includes(created)) {
          st.tree.push(created);
          st.tree.sort();
        }
        st.treeLoaded = true;
        st.treeError = "";
        if (isCurrentCode(path, st)) {
          renderCodeExplorer();
          openCodeFile(created);
        }
        void refreshCodeGitInfo(path);
      }
      toast(`已新建 ${created}`, "success");
    } catch (e) {
      okBtn.disabled = false;
      okBtn.textContent = "创建并打开";
      showErr(String(e));
    }
  };
  okBtn.onclick = submit;
  input.onkeydown = (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void submit();
    } else if (e.key === "Escape") {
      close();
    }
  };
}

// ---------- 代码审查（推送前强制）+ Git 推送 ----------

function parseCodeReviewVerdict(report) {
  const text = String(report || "").trim();
  if (!text) return false;
  const upper = text.toUpperCase();
  for (const line of upper.split("\n")) {
    const pos = line.indexOf("REVIEW_VERDICT");
    if (pos < 0) continue;
    const rest = line
      .slice(pos + "REVIEW_VERDICT".length)
      .replace(/^[\s:`*#\->]+/, "");
    if (rest.startsWith("FAIL")) return false;
    if (rest.startsWith("PASS")) return true;
    if (rest.includes("FAIL")) return false;
    if (rest.includes("PASS")) return true;
  }
  for (const raw of text.split("\n")) {
    const l = raw.trim();
    if (!l.includes("结论")) continue;
    if (/需修复|不通过|未通过|失败/.test(l)) return false;
    if (l.includes("通过")) return true;
  }
  return false;
}

function scheduleCodeReviewDom(st) {
  if (st._reviewTimer) return;
  st._reviewTimer = setTimeout(() => {
    st._reviewTimer = 0;
    updateCodeReviewDom(st);
  }, 60);
}

function renderCodeReviewPanel() {
  const st = C;
  const panel = document.getElementById("codeReviewPanel");
  const shell = document.getElementById("codeShell");
  if (panel) panel.hidden = !st.reviewOpen;
  if (shell) shell.classList.toggle("with-review", !!st.reviewOpen);
  updateCodeReviewDom(st);
}

function codePreflightHtml(pf) {
  if (!pf) return "";
  const gitignoreOk = !!pf.gitignoreExists;
  const sensitive = Array.isArray(pf.sensitiveFiles) ? pf.sensitiveFiles : [];
  const okChecks = [
    { ok: gitignoreOk, label: ".gitignore 存在", bad: "缺少 .gitignore" },
    { ok: !sensitive.length, label: "敏感信息检查", bad: `发现 ${sensitive.length} 个敏感文件` },
  ];
  return `<div class="crp-preflight ${pf.ok ? "ok" : "bad"}">
    <div class="crp-pf-title">推送前检查</div>
    ${okChecks
      .map(
        (c) => `<div class="crp-pf-item ${c.ok ? "ok" : "bad"}">
          <span class="crp-pf-mark">${c.ok ? icon("circle-check", 14) : icon("circle-x", 14)}</span>
          <span>${esc(c.ok ? c.label : c.bad)}</span>
        </div>`
      )
      .join("")}
    ${
      Array.isArray(pf.issues) && pf.issues.length
        ? `<ul class="crp-pf-issues">${pf.issues.map((x) => `<li>${esc(x)}</li>`).join("")}</ul>`
        : ""
    }
    <div class="crp-pf-meta">已检查 ${Number(pf.checkedFiles || 0)} 个待提交文件</div>
  </div>`;
}

function updateCodeReviewDom(st) {
  if (st !== C) return;
  const path = S.active?.path;
  if (!path || S.tab !== "code" || codeState(path) !== st) return;
  const body = document.getElementById("codeReviewBody");
  if (!body) return;
  const stateEl = document.getElementById("codeReviewState");
  const titleEl = document.getElementById("codeReviewTitle");
  const stopBtn = document.getElementById("codeReviewStop");
  const reviewLabel = st.reviewRecheck ? "复查" : "审查";
  if (titleEl) titleEl.textContent = st.reviewRecheck ? "代码复查" : "代码审查";
  if (stateEl) {
    if (st.fixing) stateEl.textContent = "正在一键修复审查报告中的问题…";
    else if (st.reviewing)
      stateEl.textContent = `正在${st.reviewRecheck ? "复查" : "只读审查"}：重点检查敏感信息泄露 / .gitignore / 合规 / 漏洞与 Bug`;
    else if (st.reviewError) stateEl.textContent = `${reviewLabel}失败`;
    else if (st.reviewDone)
      stateEl.textContent = st.reviewPassed
        ? `${reviewLabel}通过 · 允许提交`
        : `${reviewLabel}未通过 · 已阻止提交`;
    else stateEl.textContent = "只读审查 · 重点检查敏感信息泄露";
  }
  if (stopBtn) stopBtn.hidden = !(st.reviewing || st.fixing);

  let html = "";
  if (st.reviewPreflight) html += codePreflightHtml(st.reviewPreflight);
  if (st.reviewNotices.length) {
    html += `<div class="crp-notices">${st.reviewNotices
      .map((n) => `<div class="crp-notice">ℹ️ ${esc(n)}</div>`)
      .join("")}</div>`;
  }
  if (st.fixing) {
    html += `<div class="crp-fix-box">
      <div class="crp-fix-head"><span class="spinner"></span> Claude 正在一键修复，完成后会自动复查并生成复查报告…</div>
      ${
        st.fixNotices.length
          ? `<div class="crp-notices">${st.fixNotices
              .map((n) => `<div class="crp-notice">ℹ️ ${esc(n)}</div>`)
              .join("")}</div>`
          : ""
      }
      ${
        st.fixThinking
          ? `<details class="crp-think" ${st.fixThinking.length < 3000 ? "open" : ""}>
              <summary>修复思考过程 <span class="think-caret">${icon("chevron-down", 13)}</span></summary>
              <pre>${esc(thinkingToRender(st.fixThinking))}</pre>
            </details>`
          : ""
      }
      ${
        st.fixTools.length
          ? `<div class="crp-tools">${st.fixTools
              .slice(-8)
              .map((t) => `<span class="crp-tool">${icon("wrench", 12)} ${esc(t.name || "tool")}</span>`)
              .join("")}</div>`
          : ""
      }
      ${st.fixText ? `<div class="crp-fix-text">${esc(st.fixText.slice(-800))}</div>` : ""}
    </div>`;
  }
  if (st.reviewing) {
    const label = st.reviewText
      ? "正在生成审查报告…"
      : st.reviewThinking
        ? "Claude 正在阅读代码并检查敏感信息泄露…"
        : "Claude 正在审查项目代码…";
    html += `<div class="crp-progress"><span class="spinner"></span> ${esc(label)}</div>`;
  }
  if (st.reviewThinking && st.reviewing) {
    html += `<details class="crp-think" ${st.reviewThinking.length < 4000 ? "open" : ""}>
      <summary>思考过程 <span class="think-caret">${icon("chevron-down", 13)}</span></summary>
      <pre>${esc(thinkingToRender(st.reviewThinking))}</pre>
    </details>`;
  }
  if (st.reviewTools.length) {
    html += `<div class="crp-tools">${st.reviewTools
      .slice(-8)
      .map((t) => `<span class="crp-tool">${icon("wrench", 12)} ${esc(t.name || "tool")}</span>`)
      .join("")}</div>`;
  }
  if (st.reviewDone && st.reviewText) {
    html += st.reviewPassed
      ? `<div class="crp-verdict pass">${icon("circle-check", 15)} ${esc(reviewLabel)}合格，允许提交</div>`
      : `<div class="crp-verdict fail">${icon("circle-x", 15)} ${esc(reviewLabel)}不合格，已阻止提交代码</div>`;
    if (!st.reviewing && !st.fixing) {
      html += `<div class="crp-actions">
        <button class="btn-sm crp-fix-btn" id="codeReviewFixBtn" type="button" title="按当前报告自动修复问题，完成后自动复查">${icon("wrench", 14)} 一键修复</button>
        ${st.reviewFileName ? `<span class="crp-saved" title=".forge/code-reviews/${esc(st.reviewFileName)}">已保存：${esc(st.reviewFileName)}</span>` : ""}
      </div>`;
    }
  }
  if (st.fixError) {
    html += `<div class="crp-error">${esc(st.fixError)}</div>`;
  }
  if (st.reviewText) {
    html += `<div class="md-report crp-report">${renderClueMarkdown(st.reviewText)}</div>`;
    if (st.reviewing) html += `<span class="crp-cursor">▍</span>`;
  } else if (!st.reviewing && !st.reviewError && !st.reviewDone) {
    html += `<div class="crp-empty">点击右上角「审查代码」或「git推送」开始审查；重点检查敏感信息泄露与 .gitignore。</div>`;
  }
  if (st.reviewError) {
    html += `<div class="crp-error">${esc(st.reviewError)}</div>`;
  }
  body.innerHTML = html || `<div class="crp-empty">等待审查…</div>`;
  const fixBtn = body.querySelector("#codeReviewFixBtn");
  if (fixBtn) fixBtn.onclick = () => void startCodeReviewFix();
  body.scrollTop = body.scrollHeight;
}

async function startCodeReview(container, { forPush = false, recheck = false } = {}) {
  const active = S.active;
  if (!active) return;
  const path = active.path;
  const st = C;
  if (st.fixing) {
    st.reviewOpen = true;
    renderCodeReviewPanel();
    toast("正在一键修复中，修复完成后会自动复查");
    return;
  }
  if (st.reviewing) {
    st.reviewOpen = true;
    if (forPush) {
      st.reviewForPush = true;
      st.reviewWaitPush = true;
      toast("代码审查进行中，审查通过后将自动继续推送");
    }
    renderCodeReviewPanel();
    return;
  }
  st.reviewing = true;
  st.reviewDone = false;
  st.reviewOpen = true;
  st.reviewForPush = !!forPush;
  st.reviewWaitPush = false;
  st.reviewRecheck = !!recheck;
  st.reviewFileName = "";
  st.reviewText = "";
  st.reviewThinking = "";
  st.reviewTools = [];
  st.reviewNotices = [];
  st.reviewError = "";
  st.reviewPreflight = null;
  st.reviewVerdict = false;
  st.reviewPassed = false;
  st.fixError = "";
  st.fixNotices = [];
  st.fixThinking = "";
  st.fixTools = [];
  st.fixText = "";
  if (st._reviewTimer) {
    clearTimeout(st._reviewTimer);
    st._reviewTimer = 0;
  }
  syncTabBusy();
  if (isCurrentCode(path, st)) {
    renderCodeReviewPanel();
  }

  // 先做确定性检查：.gitignore 是否存在 + 待提交内容敏感信息扫描
  try {
    const pf = await invoke("code_preflight", { project: path });
    st.reviewPreflight = pf;
    if (st === C && S.tab === "code") scheduleCodeReviewDom(st);
  } catch (e) {
    st.reviewNotices.push(`推送前检查失败：${e}`);
    if (st === C && S.tab === "code") scheduleCodeReviewDom(st);
  }

  const channel = new Channel();
  channel.onmessage = (e) => {
    if (e.type === "text") {
      st.reviewText += String(e.text || "");
    } else if (e.type === "thinking") {
      const t = String(e.text || "");
      if (st.reviewThinking && !st.reviewThinking.endsWith("\n") && t && !t.startsWith("\n")) {
        st.reviewThinking += "\n\n";
      }
      st.reviewThinking += t;
    } else if (e.type === "tool") {
      st.reviewTools.push({ name: String(e.name || "tool"), input: e.input || "" });
    } else if (e.type === "notice") {
      st.reviewNotices.push(String(e.message || ""));
    } else if (e.type === "error") {
      st.reviewNotices.push(`⚠️ ${e.message || ""}`);
    } else if (e.type === "result") {
      if (!st.reviewText && e.text) st.reviewText = String(e.text);
    }
    if (st === C && S.tab === "code") scheduleCodeReviewDom(st);
  };

  try {
    const report = await invoke("code_review", { project: path, channel, recheck: !!recheck });
    if (report) st.reviewText = String(report);
    st.reviewing = false;
    st.reviewDone = true;
    st.reviewVerdict = parseCodeReviewVerdict(st.reviewText);
    const preflightOk = !st.reviewPreflight || !!st.reviewPreflight.ok;
    st.reviewPassed = st.reviewVerdict && preflightOk;
    void loadCodeReviewHistory(path, st);
    if (!preflightOk) {
      const issues = (st.reviewPreflight?.issues || []).join("；");
      st.reviewNotices.push(`推送前检查未通过：${issues || "请检查 .gitignore 与敏感信息"}`);
    }
    if (!st.reviewPassed) {
      st.reviewNotices.push(`${recheck ? "复查" : "审查"}不合格：已阻止提交代码，请修复后重新发起`);
      toast(recheck ? "代码复查未通过，已阻止提交" : "代码审查未通过，已阻止提交", "error");
      notifyDone(recheck ? "代码复查未通过" : "代码审查未通过", `${projectName(path)}：已阻止提交，请修复后重试`);
      if (st._reviewTimer) {
        clearTimeout(st._reviewTimer);
        st._reviewTimer = 0;
      }
      if (isCurrentCode(path, st)) {
        renderCodeReviewPanel();
        const body = document.getElementById("codeReviewBody");
        if (body) body.scrollTop = body.scrollHeight;
      }
      return;
    }
    if (st._reviewTimer) {
      clearTimeout(st._reviewTimer);
      st._reviewTimer = 0;
    }
    if (isCurrentCode(path, st)) renderCodeReviewPanel();
    toast(
      forPush || st.reviewWaitPush
        ? "代码审查合格，继续 Git 推送"
        : recheck
          ? "代码复查合格"
          : "代码审查合格",
      "success"
    );
    notifyDone(recheck ? "代码复查完成" : "代码审查完成", `${projectName(path)}：审查合格`);
    if (forPush || st.reviewWaitPush) {
      st.reviewWaitPush = false;
      st.reviewForPush = false;
      if (S.active?.path === path && codeState(path) === st) await openCodePushFlow(path, st);
    }
  } catch (e) {
    st.reviewing = false;
    st.reviewDone = true;
    st.reviewPassed = false;
    const msg = String(e);
    if (/停止|已取消|aborted|cancel/i.test(msg)) {
      st.reviewNotices.push("已停止代码审查");
    } else {
      st.reviewError = msg;
    }
    if (st._reviewTimer) {
      clearTimeout(st._reviewTimer);
      st._reviewTimer = 0;
    }
    if (isCurrentCode(path, st)) renderCodeReviewPanel();
    toast(
      /停止|已取消|aborted|cancel/i.test(msg) ? "已停止代码审查" : `代码审查失败：${msg}`,
      "error"
    );
    if (!/停止|已取消|aborted|cancel/i.test(msg)) {
      notifyDone("代码审查失败", `${projectName(path)}：${msg.split("\n")[0]}`);
    }
  } finally {
    if (st === C) syncTabBusy();
  }
}

async function loadCodeReviewHistory(path, st) {
  st = st || codeState(path);
  try {
    const list = await invoke("code_review_reports", { project: path });
    if (codeState(path) !== st) return;
    st.reviewHistory = Array.isArray(list) ? list : [];
    if (st.reviewDone && !st.reviewing && !st.fixing && st.reviewHistory.length) {
      const want = st.reviewRecheck ? "recheck" : "review";
      const match = st.reviewHistory.find((r) => r && r.kind === want) || st.reviewHistory[0];
      st.reviewFileName = match?.name || "";
    }
    if (isCurrentCode(path, st)) scheduleCodeReviewDom(st);
  } catch {
    /* 历史报告读取失败不影响审查和推送 */
  }
}

async function startCodeReviewFix() {
  const active = S.active;
  if (!active) return;
  const path = active.path;
  const st = C;
  if (st.fixing || st.reviewing) return;
  if (!st.reviewDone || !String(st.reviewText || "").trim()) {
    toast("请先完成代码审查，再使用一键修复", "error");
    return;
  }
  const report = st.reviewText;
  st.fixing = true;
  st.reviewOpen = true;
  st.fixText = "";
  st.fixThinking = "";
  st.fixTools = [];
  st.fixNotices = [];
  st.fixError = "";
  if (st._reviewTimer) {
    clearTimeout(st._reviewTimer);
    st._reviewTimer = 0;
  }
  syncTabBusy();
  if (isCurrentCode(path, st)) renderCodeReviewPanel();

  const channel = new Channel();
  channel.onmessage = (e) => {
    if (e.type === "text") {
      st.fixText += String(e.text || "");
    } else if (e.type === "thinking") {
      const t = String(e.text || "");
      if (st.fixThinking && !st.fixThinking.endsWith("\n") && t && !t.startsWith("\n")) {
        st.fixThinking += "\n\n";
      }
      st.fixThinking += t;
    } else if (e.type === "tool") {
      st.fixTools.push({ name: String(e.name || "tool"), input: e.input || "" });
    } else if (e.type === "notice") {
      st.fixNotices.push(String(e.message || ""));
    } else if (e.type === "error") {
      st.fixNotices.push(`⚠️ ${e.message || ""}`);
    } else if (e.type === "result") {
      if (!st.fixText && e.text) st.fixText = String(e.text);
    }
    if (isCurrentCode(path, st)) scheduleCodeReviewDom(st);
  };

  try {
    const summary = await invoke("code_fix", { project: path, report, channel });
    if (summary) st.fixText = String(summary);
    st.fixing = false;
    if (st._reviewTimer) {
      clearTimeout(st._reviewTimer);
      st._reviewTimer = 0;
    }
    if (isCurrentCode(path, st)) renderCodeReviewPanel();
    toast("修复完成，正在自动复查并生成复查报告…", "success");
    await reloadCodeAfterFix(path, st);
    if (S.active?.path === path && codeState(path) === st) {
      await startCodeReview(null, { forPush: false, recheck: true });
    }
  } catch (e) {
    st.fixing = false;
    const msg = String(e);
    if (st._reviewTimer) {
      clearTimeout(st._reviewTimer);
      st._reviewTimer = 0;
    }
    if (/停止|已取消|aborted|cancel/i.test(msg)) {
      st.fixNotices.push("已停止一键修复");
    } else {
      st.fixError = msg;
    }
    if (isCurrentCode(path, st)) renderCodeReviewPanel();
    toast(
      /停止|已取消|aborted|cancel/i.test(msg) ? "已停止一键修复" : `一键修复失败：${msg}`,
      "error"
    );
  } finally {
    if (st === C) syncTabBusy();
  }
}

async function reloadCodeAfterFix(path, st) {
  st.treeLoaded = false;
  await loadCodeTree(path);
  for (const rel of [...st.tabs]) {
    const f = st.files[rel];
    if (!f || !f.loaded || f.saving) continue;
    if (f.content !== f.saved) continue; // 保留用户未保存的手动修改
    try {
      const content = await invoke("code_read", { project: path, rel });
      f.content = String(content ?? "");
      f.saved = f.content;
      f.loaded = true;
      f.error = "";
    } catch (e) {
      f.error = String(e);
      f.loaded = false;
      f.content = "";
      f.saved = "";
    }
  }
  if (isCurrentCode(path, st)) {
    renderCodeExplorer();
    renderCodeTabs();
    renderCodeEditor();
  }
  void refreshCodeGitInfo(path);
}

// ---------- 项目验收（非小游戏）+ 需求 / 验收卡 ----------

function fmtVerifyTime(report) {
  const ms = Number(report?.durationMs || 0);
  return ms >= 1000 ? `${(ms / 1000).toFixed(1)} 秒` : `${ms} 毫秒`;
}

function openVerifyModal(path) {
  const active = S.active;
  if (!active || active.path !== path) return;
  if (active.kind === "minigame") {
    toast("小游戏请在「玩法」页按玩法设计卡验收", "info");
    return;
  }
  const v = verifyState(path);
  document.querySelector(".overlay.verify-overlay")?.remove();
  const overlay = document.createElement("div");
  overlay.className = "overlay verify-overlay";
  overlay.innerHTML = `<div class="modal verify-modal" id="verifyModalBox"></div>`;
  document.body.appendChild(overlay);
  overlay.addEventListener("mousedown", (e) => {
    if (e.target === overlay && !verifyState(path).busy) closeVerifyModal();
  });
  renderVerifyModal();
  if (!v.report && !v.busy) void runProjectVerify();
}

function closeVerifyModal() {
  const path = S.active?.path;
  const v = path ? verifyState(path) : null;
  if (v?.busy) {
    toast("验收任务进行中，请等待完成或先点击停止", "info");
    return;
  }
  document.querySelector(".overlay.verify-overlay")?.remove();
}

function scheduleVerifyRender(v) {
  if (v._timer) return;
  v._timer = setTimeout(() => {
    v._timer = 0;
    renderVerifyModal();
  }, 120);
}

function renderVerifyModal() {
  const overlay = document.querySelector(".overlay.verify-overlay");
  if (!overlay) return;
  const active = S.active;
  if (!active) {
    overlay.remove();
    return;
  }
  const path = active.path;
  const v = verifyState(path);
  const box = overlay.querySelector("#verifyModalBox");
  if (!box) return;
  const r = v.report;
  const busy = !!v.busy;
  const statusLine = busy
    ? (v.fixing ? "Claude 正在按验收问题自动修复（最多 2 轮）…" : "正在执行静态检查与构建…")
    : r
      ? (r.ok ? "验收通过" : "验收未通过")
      : "等待验收";
  let body = "";
  if (busy && !v.fixing && !r) {
    body = `<div class="verify-empty"><span class="spinner"></span> 正在检查项目结构与构建，首次运行会自动安装前端依赖，请稍候…</div>`;
  }
  if (r) {
    body += `<div class="verify-verdict ${r.ok ? "pass" : "fail"}">${icon(r.ok ? "circle-check" : "circle-x", 16)} ${r.ok ? "全部检查通过，可以交付" : `发现 ${(r.issues || []).length} 项问题需要修复`}</div>`;
    body += `<div class="verify-meta">${esc(r.kindLabel || r.kind || "")} · 检查 ${(r.checks || []).length} 项 · 用时 ${esc(fmtVerifyTime(r))}${r.buildCommand ? ` · 构建 ${esc(r.buildCommand)}` : ""}${r.verifiedAt ? ` · ${esc(r.verifiedAt)}` : ""}</div>`;
    body += `<div class="verify-checks">${(r.checks || []).map((c) => `
      <div class="verify-check ${c.ok ? "ok" : "bad"}">
        <span class="vico">${icon(c.ok ? "circle-check" : "circle-x", 15)}</span>
        <div class="vbody">
          <div class="vlabel">${esc(c.label || c.id || "检查项")}</div>
          <div class="vdetail">${esc(c.detail || "")}</div>
        </div>
      </div>`).join("")}</div>`;
    if (Array.isArray(r.warnings) && r.warnings.length) {
      body += `<div class="verify-section-title">提醒（不阻断验收）</div><ul class="verify-list warn">${r.warnings.map((w) => `<li>${esc(w)}</li>`).join("")}</ul>`;
    }
    if (!r.ok && Array.isArray(r.issues) && r.issues.length) {
      body += `<div class="verify-section-title">待修复问题</div><ul class="verify-list">${r.issues.map((x) => `<li>${esc(x)}</li>`).join("")}</ul>`;
    }
  }
  if (busy && v.fixing) {
    const notices = (v.notices || []).map((n) => `<div>ℹ️ ${esc(n)}</div>`).join("");
    const tools = (v.fixTools || []).slice(-8).map((t) => `<span class="verify-tool">${icon("wrench", 12)} ${esc(t)}</span>`).join("");
    body += `<div class="verify-progress">
      ${notices ? `<div class="vp-notices">${notices}</div>` : ""}
      ${tools ? `<div class="vp-tools">${tools}</div>` : ""}
      <div class="vp-text">${esc(v.fixText || "等待 Claude 输出修复过程…")}</div>
    </div>`;
  } else if (!busy && v.summary) {
    body += `<div class="verify-section-title">修复结果</div><div class="verify-summary">${esc(v.summary)}</div>`;
  }
  if (v.error) body += `<div class="verify-error">${esc(v.error)}</div>`;
  if (!r && !busy && !v.error) {
    body = `<div class="verify-empty">点击「开始验收」执行静态检查与构建；未通过时可用 Claude 自动修复（最多 2 轮）。</div>`;
  }
  const showFix = !!(r && !r.ok && !busy);
  const footNote = busy
    ? "验收任务运行中，关闭前请等待完成或点击停止"
    : "验收只做检查，不会修改文件；自动修复会调用 Claude（最多 2 轮）";
  box.innerHTML = `
    <div class="modal-head">
      <div class="verify-head">
        <h2>项目验收</h2>
        <div class="verify-sub">${esc(active.name)} · ${esc(statusLine)}</div>
      </div>
      <button class="icon-btn" id="verifyClose" type="button" ${busy ? "disabled" : ""} title="关闭">${icon("x", 16)}</button>
    </div>
    <div class="modal-body verify-body" id="verifyBody">${body}</div>
    <div class="modal-foot verify-foot">
      <span class="verify-foot-note">${esc(footNote)}</span>
      ${busy && v.fixing ? `<button class="btn btn-danger verify-stop" id="verifyStopBtn" type="button" data-stop-task="code">${icon("square", 11)} 停止</button>` : ""}
      <button class="btn btn-ghost" id="verifyCloseBtn" type="button" ${busy ? "disabled" : ""}>关闭</button>
      <button class="btn" id="verifyRunBtn" type="button" ${busy ? "disabled" : ""}>${r ? "重新验收" : "开始验收"}</button>
      ${showFix ? `<button class="btn btn-primary" id="verifyFixBtn" type="button">${icon("wrench", 14)} 自动修复（Claude）</button>` : ""}
    </div>`;
  box.querySelector("#verifyClose")?.addEventListener("click", closeVerifyModal);
  box.querySelector("#verifyCloseBtn")?.addEventListener("click", closeVerifyModal);
  box.querySelector("#verifyRunBtn")?.addEventListener("click", () => void runProjectVerify());
  box.querySelector("#verifyFixBtn")?.addEventListener("click", () => void runProjectVerifyFix());
  const bodyEl = box.querySelector("#verifyBody");
  if (bodyEl && busy && v.fixing) bodyEl.scrollTop = bodyEl.scrollHeight;
}

async function runProjectVerify() {
  const active = S.active;
  if (!active) return;
  const path = active.path;
  const v = verifyState(path);
  if (v.busy) return;
  v.busy = true;
  v.fixing = false;
  v.error = "";
  v.summary = "";
  v.rounds = 0;
  v.notices = [];
  v.fixText = "";
  v.fixTools = [];
  syncTabBusy();
  renderVerifyModal();
  try {
    const report = await invoke("verify_project", { project: path });
    v.report = report;
    if (report?.ok) {
      toast("项目验收通过", "success");
      notifyDone("项目验收完成", `${projectName(path)}：验收通过`);
    } else {
      toast(`项目验收未通过：${(report?.issues || []).length} 项问题`, "error");
      notifyDone("项目验收完成", `${projectName(path)}：未通过，${(report?.issues || []).length} 项问题`);
    }
  } catch (e) {
    const msg = String(e);
    v.error = msg;
    toast(`项目验收失败：${msg}`, "error");
    notifyDone("项目验收失败", `${projectName(path)}：${msg.split("\n")[0]}`);
  } finally {
    v.busy = false;
    v.fixing = false;
    syncTabBusy();
    renderVerifyModal();
  }
}

async function runProjectVerifyFix() {
  const active = S.active;
  if (!active) return;
  const path = active.path;
  const v = verifyState(path);
  if (v.busy) return;
  if (!v.report || v.report.ok) {
    toast("当前验收已通过，无需自动修复", "info");
    return;
  }
  v.busy = true;
  v.fixing = true;
  v.error = "";
  v.summary = "";
  v.rounds = 0;
  v.notices = [];
  v.fixText = "";
  v.fixTools = [];
  syncTabBusy();
  renderVerifyModal();

  const channel = new Channel();
  channel.onmessage = (e) => {
    if (e.type === "notice") v.notices.push(String(e.message || ""));
    else if (e.type === "text") v.fixText += String(e.text || "");
    else if (e.type === "tool") v.fixTools.push(String(e.name || "tool"));
    else if (e.type === "error") v.notices.push(`⚠️ ${e.message || ""}`);
    else if (e.type === "result") {
      if (!v.fixText && e.text) v.fixText = String(e.text);
    }
    scheduleVerifyRender(v);
  };
  try {
    const res = await invoke("verify_project_fix", { project: path, channel });
    if (res?.report) v.report = res.report;
    v.summary = res?.summary || "";
    v.rounds = Number(res?.rounds || 0);
    if (v.report?.ok) {
      toast(`自动修复完成，验收通过（${v.rounds} 轮）`, "success");
      notifyDone("项目验收修复完成", `${projectName(path)}：验收通过（${v.rounds} 轮）`);
    } else {
      toast(`自动修复完成，但仍有 ${(v.report?.issues || []).length} 项问题`, "error");
      notifyDone("项目验收修复完成", `${projectName(path)}：仍有 ${(v.report?.issues || []).length} 项问题`);
    }
    if (path === S.active?.path) {
      const st = codeState(path);
      await reloadCodeAfterFix(path, st).catch(() => {});
    }
  } catch (e) {
    const msg = String(e);
    if (/停止|已取消|aborted|cancel/i.test(msg)) {
      v.notices.push("已停止自动修复");
      toast("已停止自动修复", "info");
    } else {
      v.error = msg;
      toast(`自动修复失败：${msg}`, "error");
      notifyDone("项目验收修复失败", `${projectName(path)}：${msg.split("\n")[0]}`);
    }
  } finally {
    v.busy = false;
    v.fixing = false;
    syncTabBusy();
    renderVerifyModal();
  }
}

async function openCodeReviewHistoryModal(path) {
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal code-review-history-modal">
      <div class="modal-head">
        <div>
          <h2>历史审查报告</h2>
          <div class="crh-sub">保存在 \`.forge/code-reviews/\`，默认随 \`.forge/\` 被 git 忽略</div>
        </div>
        <button class="icon-btn" id="crhClose" type="button">${icon("x", 16)}</button>
      </div>
      <div class="modal-body crh-modal-body">
        <div class="crh-layout">
          <div class="crh-list" id="crhList"><div class="crh-empty"><span class="spinner"></span> 加载中…</div></div>
          <div class="crh-preview" id="crhPreview"><div class="crh-empty">选择左侧报告查看内容</div></div>
        </div>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const $ = (id) => overlay.querySelector(`#${id}`);
  const listEl = $("crhList");
  const previewEl = $("crhPreview");
  const close = () => {
    document.removeEventListener("keydown", onEsc, true);
    overlay.remove();
  };
  const onEsc = (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    }
  };
  document.addEventListener("keydown", onEsc, true);
  $("crhClose").onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay) close();
  };

  let reports = [];
  const showReport = async (name, title) => {
    previewEl.innerHTML = `<div class="crh-empty"><span class="spinner"></span> 读取报告…</div>`;
    try {
      const text = await invoke("code_review_report_read", { project: path, name });
      previewEl.innerHTML = `<div class="crh-preview-head">${esc(title || name)}<span>${esc(name)}</span></div>
        <div class="md-report crh-report">${renderClueMarkdown(String(text || ""))}</div>`;
      previewEl.scrollTop = 0;
    } catch (e) {
      previewEl.innerHTML = `<div class="crh-empty err">${esc(String(e))}</div>`;
    }
  };

  try {
    reports = await invoke("code_review_reports", { project: path });
  } catch (e) {
    listEl.innerHTML = `<div class="crh-empty err">${esc(String(e))}</div>`;
    return;
  }
  if (!Array.isArray(reports)) reports = [];
  if (!reports.length) {
    listEl.innerHTML = `<div class="crh-empty">还没有历史审查报告。完成一次代码审查后会自动保存到这里。</div>`;
    return;
  }
  listEl.innerHTML = reports
    .map((r, i) => {
      const kindLabel = r.kind === "recheck" ? "复查" : "审查";
      const verdict = r.passed === true ? `${icon("circle-check", 12)} 通过` : r.passed === false ? `${icon("circle-x", 12)} 未通过` : "—";
      return `<button class="crh-item ${i === 0 ? "active" : ""}" type="button" data-crh-i="${i}" title="${esc(r.name || "")}">
        <span class="crh-item-title">${esc(r.title || r.name || "")}</span>
        <span class="crh-item-meta">
          <span class="crh-kind ${r.kind === "recheck" ? "recheck" : "review"}">${kindLabel}</span>
          <span class="crh-verdict ${r.passed === true ? "pass" : r.passed === false ? "fail" : ""}">${verdict}</span>
        </span>
      </button>`;
    })
    .join("");
  listEl.onclick = (e) => {
    const btn = e.target.closest("[data-crh-i]");
    if (!btn) return;
    const idx = Number(btn.dataset.crhI);
    const r = reports[idx];
    if (!r) return;
    listEl.querySelectorAll(".crh-item").forEach((el) => el.classList.toggle("active", el === btn));
    void showReport(r.name, r.title || r.name);
  };
  const first = reports[0];
  if (first) void showReport(first.name, first.title || first.name);
}

async function doCodeGitPushFlow(container) {
  const active = S.active;
  if (!active) return;
  const path = active.path;
  const st = C;
  if (st.pushing) return;
  if (st.reviewing) {
    st.reviewOpen = true;
    st.reviewForPush = true;
    st.reviewWaitPush = true;
    renderCodeReviewPanel();
    toast("代码审查进行中，审查通过后将自动继续推送");
    return;
  }
  // 推送前必须重新进行代码审查（不沿用旧结论）
  await startCodeReview(container, { forPush: true });
}

async function openCodePushFlow(path, st) {
  let info;
  try {
    info = await invoke("code_git_info", { project: path });
    st.git = info;
    if (C === st && S.tab === "code") updateCodeGitStatus();
  } catch (e) {
    toast(`读取 Git 状态失败：${e}`, "error");
    return;
  }
  openGitPushModal(path, info, st);
}

function openGitPushModal(path, info, st) {
  const report = st.reviewText || "";
  const hasRemote = !!(info?.remote && String(info.remote).trim());
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal git-push-modal" style="max-width:560px">
      <div class="modal-head">
        <h2>Git 推送</h2>
        <button class="icon-btn" id="gmClose" type="button">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="gm-review-ok">${icon("circle-check", 15)} 推送前代码审查已通过</div>
        <div class="field">
          <label>Git 仓库地址</label>
          <input type="text" id="gmUrl" placeholder="https://github.com/user/repo.git 或 git@github.com:user/repo.git" value="${esc(info?.remote || "")}" autocomplete="off" spellcheck="false" ${hasRemote ? "" : ""} />
          <div class="field-hint">${
            hasRemote
              ? "已保存 origin；可直接推送到 forge-dev 分支，也可以修改地址后重新保存。"
              : "还没有填写 Git 地址，填写后会自动保存为 origin，并推送到 forge-dev 分支。"
          }</div>
        </div>
        <div class="gm-info-grid">
          <div class="gm-info-cell"><span>推送分支</span><b>forge-dev</b></div>
          <div class="gm-info-cell"><span>待提交改动</span><b>${info?.changes ? `${info.changes} 个文件` : "无未提交改动"}</b></div>
        </div>
        <div class="gm-summary" id="gmSummary"></div>
        <div class="gm-status" id="gmStatus"></div>
        <div class="gm-error" id="gmError" hidden></div>
        <div class="gm-result" id="gmResult" hidden></div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="gmCancel" type="button">取消</button>
        <button class="btn btn-primary" id="gmOk" type="button">${hasRemote ? "开始推送" : "保存并推送"}</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const $ = (id) => overlay.querySelector(`#${id}`);
  const urlInput = $("gmUrl");
  const statusEl = $("gmStatus");
  const errEl = $("gmError");
  const resultEl = $("gmResult");
  const okBtn = $("gmOk");
  const cancelBtn = $("gmCancel");
  const close = () => overlay.remove();
  let finished = false;
  $("gmClose").onclick = close;
  cancelBtn.onclick = close;
  overlay.onclick = (e) => {
    if (e.target === overlay && !st.pushing) close();
  };
  urlInput.onkeydown = (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      if (!okBtn.disabled) void submit();
    } else if (e.key === "Escape" && !st.pushing) {
      close();
    }
  };

  const showError = (msg) => {
    errEl.textContent = msg;
    errEl.hidden = false;
  };
  const submit = async () => {
    if (st.pushing) return;
    const rawUrl = urlInput.value.trim();
    if (!rawUrl && !hasRemote) {
      showError("请先填写 Git 仓库地址，例如 https://github.com/user/repo.git");
      urlInput.focus();
      return;
    }
    const urlToSend = rawUrl || null;
    errEl.hidden = true;
    resultEl.hidden = true;
    statusEl.innerHTML = `<span class="spinner"></span> 正在归纳改动、创建 forge-dev 分支并推送…`;
    cancelBtn.disabled = true;
    urlInput.disabled = true;
    okBtn.disabled = true;
    okBtn.textContent = "推送中…";
    st.pushing = true;
    try {
      const res = await invoke("code_git_push", {
        project: path,
        url: urlToSend,
        reviewReport: report,
      });
      st.pushing = false;
      finished = true;
      statusEl.innerHTML = `<span class="gm-ok-mark">${icon("circle-check", 16)}</span> 已成功推送到 forge-dev 分支`;
      resultEl.hidden = false;
      const files = Array.isArray(res?.files) ? res.files : [];
      resultEl.innerHTML = `
        <div class="gm-result-row"><span>分支</span><b>${esc(res?.branch || "forge-dev")}</b></div>
        <div class="gm-result-row"><span>改动归纳</span><b>${esc(res?.summary || "")}</b></div>
        <div class="gm-result-row"><span>提交</span><b>${res?.committed ? `已创建 ${esc(res?.commit || "")}` : "没有新的改动，未创建新提交"}</b></div>
        <div class="gm-result-row"><span>仓库地址</span><b class="gm-remote">${esc(res?.remote || rawUrl || "")}</b></div>
        ${files.length ? `<div class="gm-result-files">${files.slice(0, 12).map((f) => `<span>${esc(f)}</span>`).join("")}${files.length > 12 ? `<span>… 等 ${files.length} 个文件</span>` : ""}</div>` : ""}
      `;
      cancelBtn.hidden = true;
      okBtn.disabled = false;
      okBtn.textContent = "完成";
      okBtn.onclick = close;
      urlInput.disabled = true;
      toast("已推送到 forge-dev 分支", "success");
      st.git = { ...(st.git || {}), isRepo: true, remote: res?.remote || rawUrl || info?.remote || "", branch: "forge-dev", changes: 0, files: [] };
      if (C === st && S.tab === "code") updateCodeGitStatus();
      void refreshCodeGitInfo(path);
    } catch (e) {
      st.pushing = false;
      const msg = String(e);
      statusEl.innerHTML = "";
      showError(msg);
      toast(`推送失败：${msg}`, "error");
      cancelBtn.disabled = false;
      urlInput.disabled = false;
      okBtn.disabled = false;
      okBtn.textContent = "重试推送";
    }
  };
  okBtn.onclick = submit;
  if (hasRemote) {
    // 已填写过 Git 地址：打开即开始推送，不再让用户多点一次
    void submit();
  } else {
    urlInput.focus();
  }
}

// ---------- 日志 / 本地诊断包 ----------
const logFilter = { level: "ALL", since: "", until: "" };
async function renderLogs(container) {
  const active = S.active;
  container.innerHTML = `
    <div class="log-view">
      <div class="log-toolbar">
        <span class="lt-title">${active ? `日志 · ${esc(active.name)}` : "日志"}</span>
        <span class="lt-hint">${active ? "按项目保存，永久保留在 .forge/logs/" : "全局日志（选择项目后只看该项目）"}</span>
        <span class="lt-spacer"></span>
        <button class="btn-sm" id="refreshLogs">刷新</button>
        ${active ? '<button class="btn-sm" id="clearLogs">清空</button>' : ""}
      </div>
      <div class="log-filters">
        <label class="log-filter">级别
          <select id="logLevel">
            <option value="ALL">全部</option>
            <option value="INFO">INFO</option>
            <option value="WARN">WARN</option>
            <option value="ERROR">ERROR</option>
            <option value="DEBUG">DEBUG</option>
          </select>
        </label>
        <label class="log-filter">起
          <input id="logSince" type="date" aria-label="起始日期" />
        </label>
        <label class="log-filter">止
          <input id="logUntil" type="date" aria-label="结束日期" />
        </label>
        <span class="log-filter-spacer"></span>
        <button class="btn-sm" id="exportDiagnostics" title="仅在本机生成诊断包：日志 + 工具任务事件 + 验收失败快照">${icon("download", 13)} 导出诊断包</button>
      </div>
      <div class="log-local-note">${icon("lock", 12)} 诊断包只写入你选择的本机目录，不含任何上传 / 外传步骤。</div>
      <div id="diagResult" class="diag-result" hidden></div>
      <div class="log-list" id="logList"><div style="padding:20px;color:var(--muted)"><span class="spinner"></span> 加载中…</div></div>
    </div>`;
  const level = document.getElementById("logLevel");
  const since = document.getElementById("logSince");
  const until = document.getElementById("logUntil");
  level.value = logFilter.level;
  since.value = logFilter.since;
  until.value = logFilter.until;
  level.onchange = () => { logFilter.level = level.value; loadLogs(); };
  since.onchange = () => { logFilter.since = since.value; loadLogs(); };
  until.onchange = () => { logFilter.until = until.value; loadLogs(); };
  document.getElementById("refreshLogs").onclick = loadLogs;
  document.getElementById("exportDiagnostics").onclick = exportDiagnostics;
  document.getElementById("clearLogs")?.addEventListener("click", async () => {
    const path = S.active?.path;
    if (!path) return;
    const ok = await confirmDialog({
      title: "清空日志",
      message: `会删除当前项目 \`.forge/logs/\` 下的日志文件。项目代码、原型和 UI 产物都不会动。`,
      okText: "清空",
      cancelText: "取消",
      danger: true,
    });
    if (!ok) return;
    try {
      await invoke("clear_logs", { project: path });
      loadLogs();
    } catch (e) {
      toast(`清空失败：${e}`, "error");
    }
  });
  loadLogs();
}

async function loadLogs() {
  const el = document.getElementById("logList");
  if (!el) return;
  const want = S.active?.path || null;
  const { level, since, until } = logFilter;
  try {
    // 后端已按最新在前返回，并按级别 / 日期筛选；只看当前项目，避免 A 项目的日志串到 B 项目
    const logs = await invoke("get_logs", {
      project: want,
      limit: 300,
      level,
      since: since || null,
      until: until || null,
    });
    // 加载期间切了项目或改了筛选：晚到的结果不能渲染到新视图
    if ((S.active?.path || null) !== want || logFilter.level !== level || logFilter.since !== since || logFilter.until !== until) return;
    el.innerHTML = logs.length
      ? logs
          .map(
            (l) => `<div class="log-row ${l.scope === "user" ? "log-user" : ""}" title="${esc(l.time)} ${esc(l.level)} ${esc(l.scope)} · ${esc(l.message)}"><span class="log-time">${esc(l.time)}</span><span class="log-level ${esc(l.level)}">${esc(l.level)}</span><span class="log-scope scope-${esc(l.scope)}">${esc(l.scope)}</span><span class="log-msg">${esc(l.message)}</span></div>`
          )
          .join("")
      : `<div style="padding:20px;color:var(--muted)">${S.active ? "这个项目还没有日志" : "暂无日志"}</div>`;
    // 倒序展示：最新的在最上面
    el.scrollTop = 0;
  } catch (e) {
    if ((S.active?.path || null) !== want) return;
    el.innerHTML = `<div style="padding:20px;color:var(--red)">${esc(String(e))}</div>`;
  }
}

/** 导出诊断包：用户先选本机目录，后端只写文件、不联网。 */
async function exportDiagnostics() {
  const result = document.getElementById("diagResult");
  const btn = document.getElementById("exportDiagnostics");
  if (!result || !btn) return;
  let dest = null;
  try {
    await invoke("show_main_window").catch(() => {});
    dest = await open({
      directory: true,
      multiple: false,
      title: "选择诊断包导出目录（仅写入本机）",
    });
  } catch (e) {
    toast(`打开目录选择失败：${e}`, "error");
    return;
  }
  if (!dest) return;
  result.hidden = false;
  result.className = "diag-result diag-pending";
  result.innerHTML = `<span class="spinner"></span> 正在本机生成诊断包…`;
  btn.disabled = true;
  try {
    const bundle = await invoke("export_diagnostics", { project: S.active?.path || null, dest: String(dest) });
    const files = Array.isArray(bundle?.files) ? bundle.files : [];
    result.className = "diag-result diag-ok";
    result.innerHTML = `
      <div class="diag-head">${icon("check", 14)} 诊断包已在本机生成（未上传）</div>
      <div class="diag-line">位置：<code>${esc(bundle?.dir || "")}</code></div>
      <div class="diag-line">日志 ${esc(bundle?.logCount ?? 0)} 条 · 任务 ${esc(bundle?.taskCount ?? 0)} 条 · 事件 ${esc(bundle?.eventCount ?? 0)} 条 · 失败项 ${esc(bundle?.failureCount ?? 0)} 条</div>
      <div class="diag-files">${files.map((f) => `<code>${esc(f)}</code>`).join("")}</div>`;
    toast("诊断包已生成，仅保存在本机", "success");
  } catch (e) {
    result.className = "diag-result diag-error";
    result.innerHTML = `<div class="diag-head">导出失败</div><div class="diag-line">${esc(String(e))}</div><div class="diag-line">请确认所选目录可写后重试。</div>`;
    toast(`导出诊断包失败：${e}`, "error");
  } finally {
    btn.disabled = false;
  }
}

// ---------- 项目生成器 ----------
const KIND_OPTS = [
  { v: "pc", label: "PC" },
  { v: "mobile", label: "移动端" },
  { v: "miniprogram", label: "小程序" },
  { v: "uniapp", label: "uni-app" },
  { v: "minigame", label: "小游戏" },
];
const KIND_HINT = {
  pc: "桌面 Web（后台 / 官网），原型画板 1280×800",
  mobile: "手机 H5：锁死视口，UI 只给移动端组件库，原型画板 390×844",
  miniprogram: "微信原生小程序：rpx（750rpx 标准视图），顶部预留状态栏与胶囊；开发者工具打开 miniprogram/",
  uniapp: "uni-app：rpx（750rpx 标准视图），顶部预留状态栏与胶囊；HBuilderX 打开 uniapp/",
  minigame: "小游戏：完整可玩循环（开始 → 玩法 → 胜负结算 → 重开），可选纯代码 / 命令行引擎（含 Godot、LayaAir；Cocos / Unity / Talos Engine 待开发），需选择横屏 16:9 或竖屏 9:16；默认不生成后端",
};
const FE_LABEL = {
  react: "React",
  vue: "Vue",
  "wechat-native": "微信原生（WXML）",
  "uni-app": "uni-app（Vue 3）",
  phaser: "Phaser 3",
  pixi: "PixiJS",
  three: "Three.js",
  canvas: "原生 Canvas",
  godot: "Godot 4",
  laya: "LayaAir 3",
  talos: "Talos Engine",
  cocos: "Cocos Creator",
  unity: "Unity",
};
/** 置灰待开发的游戏引擎：点击只提示，不改变当前选择 */
const GAME_ENGINE_PENDING = ["cocos", "unity", "talos"];
const GAME_ENGINE_HINT = {
  phaser: "Phaser 3：2D 完整游戏框架（场景 / 物理 / 输入 / 动画），推荐，AI 可全程生成",
  pixi: "PixiJS：2D 高性能渲染（精灵 / 粒子 / 滤镜），适合画面密集的 2D 玩法",
  three: "Three.js：3D 场景与玩法（WebGL），适合 3D 小游戏",
  canvas: "原生 Canvas 2D + TypeScript：零运行时依赖，最轻量、最稳",
  godot: "Godot 4：GDScript + 纯文本场景（.tscn/.gd），支持无头 CLI；社区 MCP / 技能生态最成熟，需本机安装 Godot 4",
  laya: "LayaAir 3：TypeScript + 官方 layaair CLI / 官方 Skills / 官方 MCP，2D/3D 与多端发布；需安装 LayaAir CLI",
  talos: "Talos Engine：AI 原生引擎（TypeScript behaviours + 场景 JSON + 内置 MCP），但引擎目前仅支持 Windows 10/11 且邀请制内测，暂不开放，待支持 macOS / 开放使用后启用",
  cocos: "Cocos Creator：微信小游戏生态强，但引擎待开发",
  unity: "Unity：编辑器 / 资产管线较重，引擎待开发",
};
const GAME_ENGINE_NOTE = "已支持引擎均为纯代码 / 命令行方案：不需要打开可视化编辑器，Claude 可直接生成 / 修改玩法与资源代码；代码页「一键启动」可运行（Godot / LayaAir 需先安装对应引擎）。";
const ORIENTATION_HINT = {
  landscape: "横屏 16:9（逻辑画布 960×540）· 适合横版动作 / 平台 / 竞速",
  portrait: "竖屏 9:16（逻辑画布 540×960）· 手机竖握，适合休闲 / 跑酷 / 消除",
};
const UI_LABEL = {
  tailwind: "Tailwind",
  antd: "Ant Design",
  "element-plus": "Element Plus",
  vant: "Vant",
  nutui: "NutUI",
  "antd-mobile": "Ant Design Mobile",
  native: "原生样式",
  none: "无",
};
const BE_LABEL = {
  "node-express": "Node (Express)",
  "python-fastapi": "Python (FastAPI)",
  "java-spring": "Java (Spring Boot)",
  php: "PHP",
  none: "无",
};

/** 该类型能选哪些前端（小程序/uni-app 的形态是固定的，不给选） */
function frontendOptionsFor(kind) {
  if (kind === "miniprogram") return ["wechat-native"];
  if (kind === "uniapp") return ["uni-app"];
  if (kind === "minigame") return ["phaser", "pixi", "three", "canvas", "godot", "laya", "talos", "cocos", "unity"];
  return ["react", "vue"];
}

/**
 * UI 组件库绑定的框架。Element Plus / Vant / NutUI 只活在 Vue 生态，
 * antd 系只活在 React 生态——所以选项按「类型」给，选了 UI 就把框架定下来，
 * 不能因为先点了 React 就让 Element / Vant 整个消失。
 */
const UI_FE = { "element-plus": "vue", vant: "vue", nutui: "vue", antd: "react", "antd-mobile": "react" };

/** 类型决定能选哪些 UI（移动端绝不出现 antd / element-plus 这类桌面库） */
function uiOptionsFor(kind) {
  if (kind === "mobile") return ["vant", "antd-mobile", "nutui", "none"];
  if (kind === "miniprogram" || kind === "uniapp") return ["native"];
  if (kind === "minigame") return ["none"];
  return ["tailwind", "antd", "element-plus", "none"];
}

/** 换框架时该落到哪个默认 UI：Vue→Element Plus / Vant，React→Tailwind / antd-mobile */
function defaultUiFor(kind, frontend) {
  if (kind === "mobile") return frontend === "vue" ? "vant" : "antd-mobile";
  if (kind === "miniprogram" || kind === "uniapp") return "native";
  if (kind === "minigame") return "none";
  return frontend === "vue" ? "element-plus" : "tailwind";
}

/** 弹窗里选 TAPD 项目（新建/导入的选填绑定共用）。没配令牌时提示但不阻断流程。 */
async function pickTapdInModal(onPick) {
  let projects;
  try {
    projects = T.projects.length ? T.projects : await invoke("tapd_projects");
  } catch (e) {
    toast(`需要先配置 TAPD 令牌（缺陷页 ⚙ 设置）。本次跳过绑定，之后可随时绑。`, "error");
    return;
  }
  T.projects = projects;
  if (!projects.length) {
    toast("这个账号没有参与任何 TAPD 项目", "error");
    return;
  }
  const ov = document.createElement("div");
  ov.className = "overlay";
  ov.innerHTML = `
    <div class="modal" style="width:520px">
      <div class="modal-head"><h2>选择 TAPD 项目</h2><button class="icon-btn" id="tClose">${icon("x", 16)}</button></div>
      <div class="modal-body"><div class="ws-picker" style="max-height:50vh" id="tList">
        ${projects
          .map(
            (p) => `<button class="ws-item" data-ws="${esc(p.id)}" data-wsname="${esc(p.name)}"><span class="ws-name">${esc(p.name)}</span><span class="ws-id">${esc(p.id)}</span></button>`
          )
          .join("")}
      </div></div>
      <div class="modal-foot"><button class="btn btn-ghost" id="tCancel">不绑定</button></div>
    </div>`;
  document.body.appendChild(ov);
  const close = () => ov.remove();
  ov.querySelector("#tClose").onclick = close;
  ov.querySelector("#tCancel").onclick = () => {
    close();
    onPick(null);
  };
  ov.addEventListener("click", (e) => {
    if (e.target === ov) close();
  });
  ov.querySelectorAll("[data-ws]").forEach((el) => {
    el.onclick = () => {
      close();
      onPick({ id: el.dataset.ws, name: el.dataset.wsname });
    };
  });
}

async function saveDevtoolsPathInGenerator(kind, value) {
  const trimmed = String(value || "").trim();
  try {
    if (kind === "miniprogram") {
      S.boot = { ...S.boot, wechatDevtoolsPath: trimmed };
      await invoke("update_settings", { wechatDevtoolsPath: trimmed });
    } else if (kind === "uniapp") {
      S.boot = { ...S.boot, hbuilderxPath: trimmed };
      await invoke("update_settings", { hbuilderxPath: trimmed });
    }
  } catch (e) {
    console.warn("保存开发者工具路径失败", e);
  }
}

function devtoolsFieldFor(kind) {
  if (kind === "miniprogram") {
    return {
      key: "wechatDevtoolsPath",
      label: "微信开发者工具路径",
      placeholder: "微信开发者工具 .app / cli 路径（留空自动检测）",
      tip: "代码页「一键启动」会唤醒微信开发者工具打开 miniprogram/；路径只保存在本机配置",
    };
  }
  if (kind === "uniapp") {
    return {
      key: "hbuilderxPath",
      label: "HBuilderX 路径",
      placeholder: "HBuilderX .app / 可执行文件路径（留空自动检测）",
      tip: "代码页「一键启动」会唤醒 HBuilderX 打开 uniapp/，并让你选择运行平台；路径只保存在本机配置",
    };
  }
  return null;
}

function openGenerator() {
  const state = {
    kind: "pc",
    frontend: "react",
    ui: "tailwind",
    orientation: "landscape",
    backend: "node-express",
    dir: S.boot?.lastProjectDir || S.boot?.defaultProjectDir || "",
    wechatDevtoolsPath: S.boot?.wechatDevtoolsPath || "",
    hbuilderxPath: S.boot?.hbuilderxPath || "",
    tapd: null, // 选填：{ id, name }
  };
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal">
      <div class="modal-head">
        <h2>新建项目</h2>
        <button class="icon-btn" id="closeModal">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="field">
          <label>项目名称</label>
          <input type="text" id="gName" placeholder="例如：电商后台" />
        </div>
        <div class="field">
          <label>存放位置</label>
          <div class="dir-row">
            <input type="text" id="gDir" value="${esc(state.dir)}" placeholder="选择或直接输入目录" />
            <button class="btn-sm" id="pickDir">选择…</button>
          </div>
          <div class="field-hint" id="dirHint"></div>
        </div>
        <div class="field">
          <label>项目类型</label>
          <div class="seg" id="segKind">
            ${KIND_OPTS.map(
              (k) => `<button data-v="${k.v}" class="${k.v === state.kind ? "active" : ""}">${k.label}</button>`
            ).join("")}
          </div>
          <div class="field-hint" id="kindHint">${esc(KIND_HINT[state.kind])}</div>
        </div>
        <div id="dynDevtools"></div>
        <div id="dynFrontend"></div>
        <div id="dynOrientation"></div>
        <div id="dynUi"></div>
        <div class="field">
          <label>后端</label>
          <div class="seg" id="segBackend">
            ${["node-express", "python-fastapi", "java-spring", "php", "none"]
              .map(
                (b) =>
                  `<button data-v="${b}" class="${b === state.backend ? "active" : ""}">${esc(
                    BE_LABEL[b]
                  )}</button>`
              )
              .join("")}
          </div>
        </div>
        <div class="field">
          <label>数据库</label>
          <div class="db-line" id="dbLine"></div>
        </div>
        <div class="field">
          <label>原型骨架 <span class="opt-tag">选填</span></label>
          <textarea id="gBrief" rows="3" placeholder="（选填）一句话说清第一版骨架，例如：单页待办 App，只有待办首页，不要底部 tab"></textarea>
          <div class="field-hint" id="gBriefHint">填了就由 Claude 先搭出原型骨架；留空会直接生成无原型项目，之后可在原型页用「一句话创建」补充</div>
          <div class="field-hint"><b>选型硬门禁：</b>项目类型 / 引擎 / 方向以你上面的选择为准，即使描述里写了别的形态（如选 PC 却写小程序、选小程序却写小游戏），也严格按所选类型生成，不会改类型。</div>
        </div>
        <div class="field">
          <label>绑定 TAPD 项目 <span class="opt-tag">选填</span></label>
          <div id="tapdPickRow"></div>
          <div class="field-hint">绑定后缺陷页直接显示这个项目的缺陷；不绑定之后也能在缺陷页绑</div>
        </div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="cancelGen">取消</button>
        <button class="btn btn-primary" id="doGen">生成项目</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);

  const $ = (id) => overlay.querySelector(`#${id}`);

  const bindSeg = (el, key, after) => {
    el.querySelectorAll("button").forEach((b) => {
      b.onclick = () => {
        el.querySelectorAll("button").forEach((x) => x.classList.remove("active"));
        b.classList.add("active");
        state[key] = b.dataset.v;
        after?.();
      };
    });
  };

  const updateDirHint = () => {
    const dir = $("gDir").value.trim();
    const name = $("gName").value.trim();
    const folder = name.replace(/[^\p{L}\p{N}_-]/gu, "-");
    $("dirHint").textContent = dir ? `项目会创建在 ${dir}/${folder || "<项目名>"}` : "请选择项目存放位置";
  };

  // 类型/前端会互相牵制：换了类型，前端和 UI 的候选都要重算
  // 类型/前端/UI 互相牵制：换类型重算候选，换框架把 UI 换成该生态的默认库
  const syncChoices = () => {
    const fes = frontendOptionsFor(state.kind);
    const uis = uiOptionsFor(state.kind);
    if (!uis.includes(state.ui)) state.ui = defaultUiFor(state.kind, state.frontend);
    // UI 绑定了框架（Element/Vant → Vue，antd 系 → React），框架跟着它走
    const bound = UI_FE[state.ui];
    if (bound && fes.includes(bound)) state.frontend = bound;
    if (!fes.includes(state.frontend)) state.frontend = fes[0];
  };

  const renderDevtoolsField = () => {
    const host = $("dynDevtools");
    const dt = devtoolsFieldFor(state.kind);
    if (!dt) {
      host.innerHTML = "";
      return;
    }
    const val = state[dt.key] || "";
    host.innerHTML = `
      <div class="field" id="devtoolsField">
        <label>${esc(dt.label)}</label>
        <div class="dir-row">
          <input type="text" id="gDevtoolsPath" placeholder="${esc(dt.placeholder)}" value="${esc(val)}" />
          <button class="btn-sm" id="detectDevtoolsPath" type="button">自动检测</button>
        </div>
        <div class="field-hint">${esc(dt.tip)}</div>
      </div>`;
    const input = overlay.querySelector("#gDevtoolsPath");
    input.addEventListener("input", () => {
      state[dt.key] = input.value;
    });
    input.addEventListener("blur", () => {
      void saveDevtoolsPathInGenerator(state.kind, input.value);
    });
    overlay.querySelector("#detectDevtoolsPath").onclick = async () => {
      const btn = overlay.querySelector("#detectDevtoolsPath");
      btn.disabled = true;
      try {
        const d = await invoke("detect_developer_tools");
        const found = state.kind === "miniprogram" ? d?.wechatDevtoolsPath : d?.hbuilderxPath;
        const toolName = state.kind === "miniprogram" ? "微信开发者工具" : "HBuilderX";
        if (found) {
          input.value = found;
          state[dt.key] = found;
          await saveDevtoolsPathInGenerator(state.kind, found);
          toast(`已检测到${toolName}`, "success");
        } else {
          toast(`没有在常见位置找到${toolName}，请手动填写路径`, "info");
        }
      } catch (e) {
        toast(`检测失败: ${e}`, "error");
      } finally {
        btn.disabled = false;
      }
    };
  };

  const renderDynamic = () => {
    syncChoices();
    const fes = frontendOptionsFor(state.kind);
    const isGame = state.kind === "minigame";
    const briefInput = $("gBrief");
    const briefHint = $("gBriefHint");
    if (briefInput) {
      briefInput.placeholder = isGame
        ? "例如：横版跑酷：开始界面 → 跳跃躲障碍吃金币 → 撞障碍扣血 → 到达终点结算，按 R 重开；操作：空格跳跃"
        : "（选填）一句话说清第一版骨架，例如：单页待办 App，只有待办首页，不要底部 tab";
    }
    if (briefHint) {
      briefHint.textContent = isGame
        ? "填了会生成玩法设计卡（.forge/game-design.md）+ 可点击的玩法原型骨架；留空会直接生成可玩起手小游戏，之后可在「玩法」页补设计卡。"
        : "填了就由 Claude 先搭出原型骨架；留空会直接生成无原型项目，之后可在原型页用「一句话创建」补充";
    }
    const gameHintText = (engine) =>
      `${GAME_ENGINE_HINT[engine] || ""}；${GAME_ENGINE_NOTE}`;
    $("dynFrontend").innerHTML =
      fes.length <= 1
        ? `<div class="field"><label>前端</label><div class="static-val">${esc(FE_LABEL[fes[0]])}</div></div>`
        : `<div class="field"><label>${isGame ? "游戏引擎" : "前端框架"}</label><div class="seg" id="segFrontend">
             ${fes
               .map((v) => {
                 const pending = isGame && GAME_ENGINE_PENDING.includes(v);
                 return `<button data-v="${v}" class="${v === state.frontend ? "active" : ""}${pending ? " pending" : ""}"${pending ? ` aria-disabled="true" title="${esc(FE_LABEL[v])} 引擎待开发"` : ""}>${esc(FE_LABEL[v])}${pending ? ' <span class="seg-pending">待开发</span>' : ""}</button>`;
               })
               .join("")}
           </div>${isGame ? `<div class="field-hint" id="gameEngineHint">${esc(gameHintText(state.frontend))}</div>` : ""}</div>`;
    const feSeg = overlay.querySelector("#segFrontend");
    if (feSeg) {
      feSeg.querySelectorAll("button").forEach((b) => {
        b.onclick = () => {
          const v = b.dataset.v;
          if (isGame && GAME_ENGINE_PENDING.includes(v)) {
            const hint = overlay.querySelector("#gameEngineHint");
            if (hint) hint.textContent = `${FE_LABEL[v]} 引擎待开发，暂不可选；当前仍使用 ${FE_LABEL[state.frontend]}。`;
            toast(`${FE_LABEL[v]} 引擎待开发，敬请期待`, "info");
            return;
          }
          feSeg.querySelectorAll("button").forEach((x) => x.classList.remove("active"));
          b.classList.add("active");
          state.frontend = v;
          // 当前 UI 属于另一个生态 → 落到新框架的默认 UI，避免出现「React + Element Plus」
          const bound = UI_FE[state.ui];
          if (bound && bound !== state.frontend) state.ui = defaultUiFor(state.kind, state.frontend);
          renderDynamic();
        };
      });
    }

    // 小游戏必须选择横屏 / 竖屏，并在界面上标注比例
    const orientationHost = $("dynOrientation");
    if (isGame) {
      orientationHost.innerHTML = `<div class="field" id="orientationField"><label>游戏方向</label><div class="seg" id="segOrientation">
        ${[["landscape", "横屏（16:9）"], ["portrait", "竖屏（9:16）"]]
          .map(([v, label]) => `<button type="button" data-v="${v}" class="${v === state.orientation ? "active" : ""}">${esc(label)}</button>`)
          .join("")}
      </div><div class="field-hint" id="orientationHint">${esc(ORIENTATION_HINT[state.orientation] || "")}</div></div>`;
      const oSeg = overlay.querySelector("#segOrientation");
      oSeg.querySelectorAll("button").forEach((b) => {
        b.onclick = () => {
          oSeg.querySelectorAll("button").forEach((x) => x.classList.remove("active"));
          b.classList.add("active");
          state.orientation = b.dataset.v;
          const hint = overlay.querySelector("#orientationHint");
          if (hint) hint.textContent = ORIENTATION_HINT[state.orientation] || "";
        };
      });
    } else {
      orientationHost.innerHTML = "";
    }

    const uis = uiOptionsFor(state.kind);
    if (isGame) {
      // 小游戏界面直接画在游戏画布里，不需要也不应该选 Web UI 组件库
      $("dynUi").innerHTML = "";
    } else {
      $("dynUi").innerHTML =
        uis.length <= 1
          ? `<div class="field"><label>UI</label><div class="static-val">${esc(UI_LABEL[uis[0]])}</div></div>`
          : `<div class="field"><label>UI 方案</label><div class="seg" id="segUi">
               ${uis
                 .map((v) => `<button data-v="${v}" class="${v === state.ui ? "active" : ""}">${esc(UI_LABEL[v])}</button>`)
                 .join("")}
             </div><div class="field-hint" id="uiHint"></div></div>`;
      const uiSeg = overlay.querySelector("#segUi");
      // 选 Element Plus / Vant 会自动切到 Vue，这里把这件事说清楚，别让人以为点错了
      if (uiSeg) bindSeg(uiSeg, "ui", renderDynamic);

      const uiHint = overlay.querySelector("#uiHint");
      if (uiHint) {
        const bound = UI_FE[state.ui];
        uiHint.textContent = bound
          ? `${UI_LABEL[state.ui]} 只支持 ${FE_LABEL[bound]}，已自动选定`
          : state.ui === "none"
            ? "不引组件库，只生成基础结构与样式"
            : "Tailwind 只处理样式，不改框架";
      }
    }

    $("kindHint").textContent = KIND_HINT[state.kind];
    renderDevtoolsField();
    renderDb();
  };

  const renderDb = () => {
    const line = $("dbLine");
    if (state.backend === "none") {
      line.innerHTML = `<span class="db-off">后端选了「无」，不生成数据库</span>`;
      return;
    }
    line.innerHTML = `<span class="db-chip">MySQL</span><span class="db-note">后端不为「无」时默认使用，连接串已写进后端配置</span>`;
  };

  // 选填的 TAPD 绑定行
  const renderTapdRow = () => {
    const row = $("tapdPickRow");
    if (state.tapd) {
      row.innerHTML = `<div class="tapd-bound">
        <span class="ws-name">${esc(state.tapd.name)}</span><span class="ws-id">${esc(state.tapd.id)}</span>
        <button class="btn-sm" id="clearTapd">${icon("x", 12)} 解除</button>
      </div>`;
      $("clearTapd").onclick = () => {
        state.tapd = null;
        renderTapdRow();
      };
    } else {
      row.innerHTML = `<button class="btn-sm" id="pickTapd">选择 TAPD 项目…</button>`;
      $("pickTapd").onclick = () => pickTapdInModal((r) => {
        state.tapd = r;
        renderTapdRow();
      });
    }
  };

  bindSeg($("segKind"), "kind", () => {
    // 小游戏默认纯前端即可运行；用户仍可手动选后端（如排行榜 / 联机服务）
    if (state.kind === "minigame") {
      state.backend = "none";
      overlay.querySelectorAll("#segBackend button").forEach((b) => {
        b.classList.toggle("active", b.dataset.v === "none");
      });
    }
    renderDynamic();
  });
  bindSeg($("segBackend"), "backend", renderDb);
  renderDynamic();
  renderTapdRow();
  updateDirHint();

  $("gName").addEventListener("input", updateDirHint);
  $("gDir").addEventListener("input", updateDirHint);

  $("pickDir").onclick = async () => {
    try {
      const selected = await open({ directory: true, multiple: false, title: "选择项目存放位置" });
      if (!selected) return;
      const path = Array.isArray(selected) ? selected[0] : selected;
      $("gDir").value = path;
      state.dir = path;
      updateDirHint();
    } catch (e) {
      toast(`选择目录失败: ${e}`, "error");
    }
  };

  const close = () => overlay.remove();
  $("closeModal").onclick = close;
  $("cancelGen").onclick = close;
  overlay.addEventListener("click", (e) => {
    if (e.target === overlay) close();
  });

  $("doGen").onclick = async () => {
    const name = $("gName").value.trim();
    const dir = $("gDir").value.trim();
    const brief = $("gBrief").value.trim();
    if (!name) {
      toast("请输入项目名称", "error");
      return;
    }
    if (!dir) {
      toast("请选择项目存放位置", "error");
      return;
    }
    const btn = $("doGen");
    btn.disabled = true;
    S.generating = true;
    syncTabBusy();
    try {
      if (state.kind === "miniprogram") {
        await saveDevtoolsPathInGenerator("miniprogram", state.wechatDevtoolsPath);
      } else if (state.kind === "uniapp") {
        await saveDevtoolsPathInGenerator("uniapp", state.hbuilderxPath);
      }
      // 1) 填了原型骨架才让 Claude 把这句话拆成「页面 + 每页区块」。留空直接生成无原型项目。
      let plan = null;
      if (brief) {
        btn.innerHTML = '<span class="spinner"></span> Claude 拆解架构…';
        try {
          plan = await invoke("plan_architecture", {
            name,
            kind: state.kind,
            ui: state.ui,
            brief,
            orientation: state.kind === "minigame" ? state.orientation : "",
          });
        } catch (e) {
          console.warn("架构规划失败，交给生成端兜底", e);
        }
      }

      // 2) 用规划结果生成骨架与原型（arch 原样传回，避免再调一次模型）
      btn.innerHTML = '<span class="spinner"></span> 生成中…';
      const meta = await invoke("generate_project", {
        opts: {
          name,
          dir,
          kind: state.kind,
          frontend: state.frontend,
          backend: state.backend,
          ui: state.ui,
          orientation: state.kind === "minigame" ? state.orientation : "",
          description: brief,
          brief,
          pages: [],
          arch: plan,
          tapdWorkspaceId: state.tapd?.id || "",
          tapdWorkspaceName: state.tapd?.name || "",
        },
      });
      S.projects = await invoke("list_projects");
      S.boot = { ...S.boot, lastProjectDir: dir };
      S.toolsOpen = false;
      S.toolPage = "";
      S.active = meta;
      resetChatState(meta.path, false);
      S.pastedImages = [];
      // 新项目属于新的上下文，缺陷列表要清
      resetBugState();
      $("gName").value = "";
      $("gBrief").value = "";
      close();
      // 新项目直接落到原型页：首版骨架在后台生成，用户能立刻看到进度和结果，
      // 不用先停在对话页再手动切 tab 才发现原型已经好了。
      // 小游戏且没写描述时先落到「玩法」页，先补玩法设计卡再出原型。
      S.tab = state.kind === "minigame" && !brief ? "design" : "proto";
      renderApp();
      // 目录里可能已有旧对话（重建同名项目时），按新项目会话读一次
      void loadChatHistory(meta.path);
      setTimeout(() => void openHookRecipes(meta.path, ["new"]), 600);
      const pages = plan?.pages?.length || 0;
      const byClaude = plan?.source === "claude";
      if (brief) {
        toast(
          `项目「${name}」已生成 · ${pages} 页${byClaude ? "（Claude 规划）" : "（按描述拆分）"}，正在生成首版骨架…${state.kind === "minigame" ? "玩法设计卡已生成，可在「玩法」页调整" : ""}`,
          "success"
        );
        notifyDone("项目已生成", `「${name}」已创建（${pages} 页），正在生成首版骨架`);
        // 首版骨架按规划拆成页面小任务，后台逐项生成；失败会保留已完成页面和初始模板。
        void generateSkeletonForProject(meta.path, brief, plan);
      } else if (state.kind === "minigame") {
        toast(`项目「${name}」已生成 · 先到「玩法」页补全设计卡，再去「玩法原型」`, "success");
        notifyDone("项目已生成", `「${name}」已创建`);
      } else {
        toast(`项目「${name}」已生成 · 未填写原型骨架，可在原型页补充`, "success");
        notifyDone("项目已生成", `「${name}」已创建`);
      }
    } catch (e) {
      toast(`生成失败: ${e}`, "error");
      notifyDone("项目生成失败", String(e).split("\n")[0]);
    } finally {
      S.generating = false;
      syncTabBusy();
      btn.disabled = false;
      btn.textContent = "生成项目";
    }
  };
}

// ---------- 导入已有项目 ----------
async function openImport() {
  let picked;
  try {
    picked = await open({ directory: true, multiple: false, title: "选择已有项目目录" });
  } catch (e) {
    toast(`打开目录选择器失败: ${e}`, "error");
    return;
  }
  if (!picked) return;
  const path = Array.isArray(picked) ? picked[0] : picked;

  let det;
  try {
    det = await invoke("detect_project", { path });
  } catch (e) {
    toast(`识别失败: ${e}`, "error");
    return;
  }

  const state = { kind: det.kind || "pc", ai: null, tapd: null, orientation: det.orientation || "landscape" };
  const uiLabel = (u) => (u === "native" ? "原生样式" : UI_LABEL[u] || u || "无");
  const rowsOf = (d) => [
    ["前端", FE_LABEL[d.frontend] || d.frontend || "未识别"],
    ["UI", uiLabel(d.ui)],
    ["后端", BE_LABEL[d.backend] || d.backend || "无"],
    ["数据库", d.database ? d.database.toUpperCase() : "无"],
  ];

  // 项目规范：导入时就告诉用户「对话会按这些规范来」
  let specs = null;
  try {
    specs = await invoke("project_specs", { path });
  } catch {
    /* 规范扫描失败不影响导入 */
  }

  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `
    <div class="modal" style="width:560px">
      <div class="modal-head">
        <h2>导入项目</h2>
        <button class="icon-btn" id="closeImport">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="field">
          <label>项目目录</label>
          <div class="imp-path" title="${esc(path)}">${esc(path)}</div>
        </div>
        <div class="field">
          <label>识别结果 <button class="btn-sm" id="deepScan" style="margin-left:8px">Claude 深度识别</button></label>
          <div class="det-grid" id="detGrid"></div>
        </div>
        <div class="field">
          <label>识别依据</label>
          <ul class="ev-list" id="evList"></ul>
          <div class="field-hint" id="evHint">识别不准就手动选一个类型，架构信息会一起写进项目的 .forge/project.json。</div>
        </div>
        ${specs && (specs.files?.length || specs.skills) ? `
        <div class="field">
          <label>项目规范（${esc(specs.summary || `${specs.files.length} 份`)}）</label>
          <ul class="ev-list">
            ${(specs.files || []).map((f) => `<li>${esc(f.name)}${f.inlined ? " · 全文随对话注入" : ` · ${f.chars} 字，对话时要求先读`}</li>`).join("")}
            ${specs.skills ? `<li>.claude/skills：${specs.skills} 个项目技能，相关任务自动按技能执行</li>` : ""}
          </ul>
          <div class="field-hint">对话与一键修复会自动加载这些规范，并要求 Claude 严格遵守。</div>
        </div>` : ""}
        <div class="field">
          <label>项目类型</label>
          <div class="seg" id="impKind">
            ${KIND_OPTS.map(
              (k) => `<button data-v="${k.v}" class="${k.v === state.kind ? "active" : ""}">${k.label}</button>`
            ).join("")}
          </div>
        </div>
        <div class="field" id="impOrientationField" ${state.kind === "minigame" ? "" : "hidden"}>
          <label>游戏方向</label>
          <div class="seg" id="impOrientation">
            <button type="button" data-v="landscape" class="${state.orientation === "landscape" ? "active" : ""}">横屏（16:9）</button>
            <button type="button" data-v="portrait" class="${state.orientation === "portrait" ? "active" : ""}">竖屏（9:16）</button>
          </div>
          <div class="field-hint">小游戏方向会写进项目元数据并作为后续开发的硬约束</div>
        </div>
        <div class="field">
          <label>绑定 TAPD 项目 <span class="opt-tag">选填</span></label>
          <div id="tapdPickRow"></div>
          <div class="field-hint">绑定后缺陷页直接显示这个项目的缺陷；不绑定之后也能在缺陷页绑</div>
        </div>
      </div>
      <div class="modal-foot">
        <button class="btn btn-ghost" id="cancelImport">取消</button>
        <button class="btn btn-primary" id="doImport">导入</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const $ = (id) => overlay.querySelector(`#${id}`);

  const renderDet = (d) => {
    $("detGrid").innerHTML = rowsOf(d)
      .map(([k, v]) => `<div class="det-k">${esc(k)}</div><div class="det-v">${esc(v)}</div>`)
      .join("");
    $("evList").innerHTML = (d.evidence || [])
      .map((e) => `<li>${esc(e)}</li>`)
      .join("") || "<li>没有可用的识别依据</li>";
  };
  renderDet(det);

  $("deepScan").onclick = async () => {
    const btn = $("deepScan");
    btn.disabled = true;
    btn.innerHTML = '<span class="spinner"></span> 识别中…';
    try {
      const res = await invoke("analyze_project", { path });
      det.kind = res.detection.kind;
      det.frontend = res.detection.frontend;
      det.ui = res.detection.ui;
      det.backend = res.detection.backend;
      det.database = res.detection.database;
      det.evidence = res.detection.evidence || [];
      state.ai = res.source === "claude" ? res.ai : null;
      // 深度识别可能改判类型：同步类型选择器的选中项
      if (KIND_OPTS.some((k) => k.v === det.kind)) {
        state.kind = det.kind;
        state.orientation = res.detection.orientation || state.orientation || "landscape";
        $("impKind").querySelectorAll("button").forEach((x) => {
          x.classList.toggle("active", x.dataset.v === det.kind);
        });
        $("impOrientationField").hidden = state.kind !== "minigame";
        $("impOrientation").querySelectorAll("button").forEach((x) => {
          x.classList.toggle("active", x.dataset.v === state.orientation);
        });
      }
      renderDet(det);
      if (res.source === "claude") {
        toast("Claude 深度识别完成，结论已合并进识别依据", "success");
      } else {
        toast(res.note || "深度识别没有产出可用结论，保留快速识别结果", "error");
      }
    } catch (e) {
      toast(`深度识别失败: ${e}`, "error");
    } finally {
      btn.disabled = false;
      btn.textContent = "Claude 深度识别";
    }
  };

  $("impKind").querySelectorAll("button").forEach((b) => {
    b.onclick = () => {
      $("impKind").querySelectorAll("button").forEach((x) => x.classList.remove("active"));
      b.classList.add("active");
      state.kind = b.dataset.v;
      $("impOrientationField").hidden = state.kind !== "minigame";
    };
  });
  $("impOrientation").querySelectorAll("button").forEach((b) => {
    b.onclick = () => {
      $("impOrientation").querySelectorAll("button").forEach((x) => x.classList.remove("active"));
      b.classList.add("active");
      state.orientation = b.dataset.v;
    };
  });

  // 选填的 TAPD 绑定行
  const renderTapdRow = () => {
    const row = $("tapdPickRow");
    if (state.tapd) {
      row.innerHTML = `<div class="tapd-bound">
        <span class="ws-name">${esc(state.tapd.name)}</span><span class="ws-id">${esc(state.tapd.id)}</span>
        <button class="btn-sm" id="clearTapd">${icon("x", 12)} 解除</button>
      </div>`;
      $("clearTapd").onclick = () => {
        state.tapd = null;
        renderTapdRow();
      };
    } else {
      row.innerHTML = `<button class="btn-sm" id="pickTapd">选择 TAPD 项目…</button>`;
      $("pickTapd").onclick = () => pickTapdInModal((r) => {
        state.tapd = r;
        renderTapdRow();
      });
    }
  };
  renderTapdRow();

  const close = () => overlay.remove();
  $("closeImport").onclick = close;
  $("cancelImport").onclick = close;
  overlay.addEventListener("click", (e) => {
    if (e.target === overlay) close();
  });

  $("doImport").onclick = async () => {
    const btn = $("doImport");
    btn.disabled = true;
    btn.innerHTML = '<span class="spinner"></span> 导入中…';
    try {
      const meta = await invoke("import_project", {
        path,
        kind: state.kind,
        orientation: state.kind === "minigame" ? state.orientation : "",
        // Claude 深度识别的结论随导入落盘（用户手选的类型仍优先）
        ai: state.ai,
        // 选填的 TAPD 绑定：选了就写进项目元数据
        workspaceId: state.tapd?.id || "",
        workspaceName: state.tapd?.name || "",
      });
      S.projects = await invoke("list_projects");
      S.toolsOpen = false;
      S.toolPage = "";
      S.active = meta;
      S.pastedImages = [];
      resetBugState();
      close();
      renderApp();
      // 导入的是已有目录：如果它以前有对话记录，切过去照常显示
      await loadChatHistory(meta.path);
      resumeChatTypewriter(meta.path);
      setTimeout(() => void openHookRecipes(meta.path, ["import"]), 600);
      toast(`已导入「${meta.name}」`, "success");
      notifyDone("项目导入完成", `已导入「${meta.name}」`);
    } catch (e) {
      toast(`导入失败: ${e}`, "error");
      notifyDone("项目导入失败", String(e).split("\n")[0]);
      btn.disabled = false;
      btn.textContent = "导入";
    }
  };
}

// ---------- 项目级 Claude Code Hooks 配方建议（只写当前项目，可预览差异 / 备份 / 回滚） ----------
const hookRecipeState = { recipes: [], selected: new Set(), path: "" };
async function openHookRecipes(path, tags = []) {
  hookRecipeState.path = path;
  hookRecipeState.selected = new Set();
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  overlay.innerHTML = `<div class="modal hr-modal" style="width:min(900px,94vw)">
    <div class="modal-head"><h2>${icon("webhook", 17)} 项目级 Hooks 配方建议</h2><button class="icon-btn" id="hrClose" title="关闭">${icon("x", 16)}</button></div>
    <div class="modal-body" id="hrBody"><div class="dr-loading"><span class="spinner"></span> 正在根据项目结构生成本地配方…</div></div>
    <div class="modal-foot" id="hrFoot" hidden></div>
  </div>`;
  document.body.appendChild(overlay);
  const body = overlay.querySelector("#hrBody");
  const foot = overlay.querySelector("#hrFoot");
  const close = () => overlay.remove();
  overlay.querySelector("#hrClose").onclick = close;
  overlay.addEventListener("click", (e) => { if (e.target === overlay) close(); });
  try {
    const recipes = await invokeCommand("hookRecipesRecommend", { project: path, tags });
    hookRecipeState.recipes = Array.isArray(recipes) ? recipes : [];
    body.innerHTML = `<div class="hr-local-note">${icon("lock", 12)} 配方只操作当前项目的 .claude/settings.json；写入前自动备份，不安装技能、不上传任何内容。</div>
      ${hookRecipeState.recipes.length ? `<div class="hr-list">${hookRecipeState.recipes.map((r, i) => `<label class="hr-card">
        <input type="checkbox" data-hr="${i}" />
        <span class="hr-main"><span class="hr-card-head"><b>${esc(r.title)}</b><span class="hr-tag">${esc(r.stage)}</span><span class="hr-tag subtle">${esc(r.event)}</span></span>
        <span class="hr-desc">${esc(r.description)}</span></span>
      </label>`).join("")}</div>` : `<div class="hr-empty">当前项目结构没有匹配到配方；可以稍后在任务中心里嗅探技能后再试。</div>`}
      <div class="hr-preview" id="hrPreview" hidden></div>`;
    foot.hidden = false;
    foot.innerHTML = `<button class="btn-sm" id="hrPreviewBtn" type="button">${icon("eye", 12)} 预览差异</button>
      <button class="btn btn-primary btn-sm" id="hrApplyBtn" type="button">${icon("check", 13)} 一键写入项目配置</button>
      <button class="btn-sm" id="hrRollbackBtn" type="button" hidden>从备份回滚</button>`;
    body.querySelectorAll("[data-hr]").forEach((box) => {
      box.onchange = () => {
        const i = Number(box.dataset.hr);
        if (box.checked) hookRecipeState.selected.add(i); else hookRecipeState.selected.delete(i);
      };
    });
    foot.querySelector("#hrPreviewBtn").onclick = async () => {
      const ids = [...hookRecipeState.selected].map((i) => hookRecipeState.recipes[i]?.id).filter(Boolean);
      const pane = body.querySelector("#hrPreview");
      if (!ids.length) { toast("请先勾选至少一条配方", "info"); return; }
      pane.hidden = false;
      pane.innerHTML = `<span class="spinner"></span> 正在生成差异预览…`;
      try {
        const preview = await invokeCommand("hookRecipesPreview", { project: path, recipeIds: ids });
        pane.innerHTML = `<div class="hr-preview-head">将要写入 .claude/settings.json（只预览，未写盘）</div><pre>${esc(preview.diff || preview.after || "")}</pre>`;
      } catch (e) { pane.innerHTML = `<div class="hr-preview-err">${esc(String(e))}</div>`; }
    };
    foot.querySelector("#hrApplyBtn").onclick = async () => {
      const ids = [...hookRecipeState.selected].map((i) => hookRecipeState.recipes[i]?.id).filter(Boolean);
      if (!ids.length) { toast("请先勾选至少一条配方", "info"); return; }
      const btn = foot.querySelector("#hrApplyBtn");
      btn.disabled = true; btn.innerHTML = '<span class="spinner"></span> 写入中…';
      try {
        const res = await invokeCommand("hookRecipesApply", { project: path, recipeIds: ids });
        body.querySelector(".hr-local-note").innerHTML = `${icon("circle-check", 12)} ${esc(res.message || "已写入项目配置")}`;
        if (res.backup) {
          const rb = foot.querySelector("#hrRollbackBtn");
          rb.hidden = false;
          const rel = String(res.backup).split(path.endsWith("/") ? path : `${path}/`)[1] || "";
          rb.onclick = async () => {
            const ok = await confirmDialog({ title: "确认回滚", message: "将用刚才的备份覆盖 .claude/settings.json（只改当前项目），确定继续？", okText: "确认回滚" });
            if (!ok) return;
            try { toast(await invokeCommand("hookRecipesRollback", { project: path, backup: rel }), "success"); close(); }
            catch (e) { toast(`回滚失败：${e}`, "error"); }
          };
        }
        toast("项目 Hooks 配方已写入（原配置已备份）", "success");
      } catch (e) { toast(`写入配方失败：${e}`, "error"); }
      finally { btn.disabled = false; btn.innerHTML = `${icon("check", 13)} 一键写入项目配置`; }
    };
  } catch (e) {
    body.innerHTML = `<div class="dr-error">${icon("triangle-alert", 16)} ${esc(String(e))}</div>`;
  }
}

// ---------- 设置 ----------
// ---------- 设置 / 体检 ----------
/** 把一次体检结论渲染进结果框（level: ok | warn | fail） */
function renderCheck(box, r) {
  const chkIco = r.level === "ok" ? icon("circle-check", 14) : r.level === "warn" ? icon("triangle-alert", 14) : icon("circle-x", 14);
  const word = r.level === "ok" ? "通过" : r.level === "warn" ? "需留意" : "未通过";
  box.hidden = false;
  box.className = `chk-box ${r.level}`;
  box.innerHTML = `
    <div class="chk-head"><span class="chk-badge">${chkIco}</span><b>${word}</b><span class="chk-sum">${esc(r.summary || "")}</span></div>
    ${r.detail ? `<div class="chk-detail">${esc(r.detail)}</div>` : ""}
    ${r.hint ? `<div class="chk-hint">→ ${esc(r.hint)}</div>` : ""}`;
}

/**
 * 通用「测试」执行器。
 * value 为空表示测已保存的那份（后端自己回落到配置），非空表示测输入框里刚打的、不落盘。
 */
async function runCredTest(kind, value, box, btn) {
  if (!box || !btn || btn.disabled) return;
  const label = btn.dataset.label || btn.textContent;
  btn.dataset.label = label;
  btn.disabled = true;
  btn.textContent = "测试中…";
  box.hidden = false;
  box.className = "chk-box busy";
  box.innerHTML = `<div class="chk-head"><span class="spinner"></span><span class="chk-sum">正在检测…</span></div>`;
  try {
    const r = await invoke("credential_test", { kind, value: value || null });
    renderCheck(box, r);
  } catch (e) {
    renderCheck(box, { level: "fail", summary: "测试没能跑起来", detail: String(e), hint: "" });
  } finally {
    btn.disabled = false;
    btn.textContent = label;
  }
}

/**
 * 首次启动引导：没装 Claude CLI 时在主界面顶部挂一条提示，
 * 直接给「一键安装」「去设置」入口——不用钻进设置页才发现内核没装。
 * 装好后自动消失；用户主动关掉则记 localStorage，不再打扰。
 */
const SETUP_BANNER_DISMISS_KEY = "forge.setupBannerDismissed";
async function renderSetupBanner() {
  const box = document.getElementById("setupBanner");
  if (!box) return;
  if (localStorage.getItem(SETUP_BANNER_DISMISS_KEY) === "1") {
    box.hidden = true;
    return;
  }
  let st;
  try {
    st = await invoke("claude_status");
  } catch (_) {
    box.hidden = true;
    return;
  }
  if (st.installed) {
    box.hidden = true;
    return;
  }
  box.hidden = false;
  box.className = "setup-banner";
  box.innerHTML = `
    <div class="setup-banner-icon">${icon("settings", 18)}</div>
    <div class="setup-banner-text">
      <b>先装 Claude CLI，Forge 才能干活</b>
      <span>对话、原型解析、UI 复刻、缺陷修复都靠它。一键安装会自动配置好路径。</span>
    </div>
    <div class="setup-banner-actions">
      <button class="btn-sm primary" id="bannerInstall">一键安装</button>
      <button class="btn-sm" id="bannerSettings">去设置</button>
      <button class="setup-banner-close" id="bannerDismiss" title="不再提示">×</button>
    </div>`;
  const runInstall = (btn) => {
    // 复用设置页那套安装命令与日志回显：打开设置页，等状态拉完、
    // 「一键安装」按钮显形后再替用户点下去（按钮初始是 hidden 的）。
    openSettings();
    let tries = 0;
    const timer = setInterval(() => {
      const envBtn = document.getElementById("envInstall");
      if (envBtn && !envBtn.hidden) {
        clearInterval(timer);
        envBtn.click();
        box.hidden = true;
      } else if (++tries > 40) {
        clearInterval(timer);
        toast("没找到安装按钮，请在设置页里点「一键安装」", "error");
        btn.disabled = false;
        btn.textContent = "一键安装";
      }
    }, 150);
  };
  document.getElementById("bannerInstall").onclick = (e) => runInstall(e.currentTarget);
  document.getElementById("bannerSettings").onclick = () => openSettings();
  document.getElementById("bannerDismiss").onclick = () => {
    localStorage.setItem(SETUP_BANNER_DISMISS_KEY, "1");
    box.hidden = true;
  };
}

/** 拉一次 Claude CLI 状态，填进环境卡片 */
async function refreshClaudeStatus() {
  const dot = document.getElementById("envDot");
  const title = document.getElementById("envTitle");
  const sub = document.getElementById("envSub");
  if (!dot || !title || !sub) return null;
  let st;
  try {
    st = await invoke("claude_status");
  } catch (e) {
    title.textContent = "状态读取失败";
    sub.textContent = String(e);
    return null;
  }
  dot.className = `env-dot ${st.installed ? "ok" : "fail"}`;
  title.textContent = st.installed
    ? `Claude CLI 就绪${st.version ? ` v${st.version}` : ""}`
    : "未安装 Claude CLI";
  const nodeBits = [`Node ${st.node || "未装"}`, `npm ${st.npm ? "✓" : "✕"}`, `npx ${st.npx ? "✓" : "✕"}`];
  sub.textContent = st.installed
    ? `${st.path || ""} · ${nodeBits.join(" · ")}`
    : `${nodeBits.join(" · ")} · 装好之后对话、分析、复刻才可用`;
  const inst = document.getElementById("envInstall");
  const cmd = document.getElementById("envCmd");
  if (inst) inst.hidden = st.installed;
  if (cmd) {
    // 后端按 camelCase 序列化（installCmd），不是 snake_case
    cmd.textContent = st.installed ? "" : `将执行：${st.installCmd || ""}`;
    cmd.hidden = st.installed;
  }
  return st;
}

function appendInstallLog(text) {
  const log = document.getElementById("installLog");
  if (!log) return;
  log.hidden = false;
  log.textContent += `${text}\n`;
  log.scrollTop = log.scrollHeight;
  // 安装动辄上百行，只留尾部
  const lines = log.textContent.split("\n");
  if (lines.length > 400) log.textContent = lines.slice(-300).join("\n");
}


// ---------- 工具库：提效小工具（第一个：短视频解析导出） ----------

function toolboxPageHtml(active) {
  const backLabel = active ? "返回项目" : "返回工作台";
  return `
    <div class="toolbox-page">
      <div class="toolbox-head">
        <div>
          <div class="toolbox-title">${icon("wrench", 21)}<span>工具库</span></div>
          <div class="toolbox-sub">提效小工具收纳区 · 不绑定项目，随开随用</div>
        </div>
        <button class="toolbox-back" id="toolboxBack" type="button" title="关闭工具箱，返回${active ? "项目" : "工作台"}">${icon("arrow-left", 14)}<span>${backLabel}</span></button>
      </div>
      <div class="toolbox-grid" id="toolboxGrid">
        <button class="toolbox-card" id="toolboxVideo" type="button" data-tool="video" title="打开短视频解析导出">
          <span class="toolbox-art" aria-hidden="true">
            <svg viewBox="0 0 120 84" fill="none" xmlns="http://www.w3.org/2000/svg">
              <defs>
                <linearGradient id="tboxVideoGrad" x1="10" y1="8" x2="110" y2="78" gradientUnits="userSpaceOnUse">
                  <stop stop-color="#7c9cff"/><stop offset="1" stop-color="#a06bff"/>
                </linearGradient>
              </defs>
              <rect x="6" y="7" width="108" height="70" rx="16" fill="url(#tboxVideoGrad)"/>
              <rect x="16" y="17" width="88" height="50" rx="10" fill="rgba(10,14,28,.30)"/>
              <circle cx="49" cy="42" r="13" fill="#fff" fill-opacity=".94"/>
              <path d="M45.2 35.2L57 42L45.2 48.8V35.2Z" fill="#5868ff"/>
              <circle cx="92" cy="61" r="12" fill="#fff"/>
              <path d="M92 55.2v8.6m0 0l-3.8-3.8M92 63.8l3.8-3.8M86.8 67h10.4" stroke="#5a6cff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/>
              <rect x="23" y="23" width="16" height="4" rx="2" fill="#fff" fill-opacity=".55"/>
              <rect x="23" y="31" width="10" height="4" rx="2" fill="#fff" fill-opacity=".35"/>
            </svg>
          </span>
          <span class="toolbox-name">短视频解析导出</span>
          <span class="toolbox-desc">抖音 / B站 / YouTube 等链接，解析导出到本地</span>
        </button>
        <button class="toolbox-card" id="toolboxBlender" type="button" data-tool="blender" title="打开 Blender 建模与 Cycles 渲染">
          <span class="toolbox-art" aria-hidden="true">
            <svg viewBox="0 0 120 84" fill="none" xmlns="http://www.w3.org/2000/svg">
              <defs>
                <linearGradient id="tboxBlenderGrad" x1="10" y1="8" x2="110" y2="78" gradientUnits="userSpaceOnUse">
                  <stop stop-color="#ff9d5c"/><stop offset="1" stop-color="#5b78ff"/>
                </linearGradient>
              </defs>
              <rect x="6" y="7" width="108" height="70" rx="16" fill="url(#tboxBlenderGrad)"/>
              <circle cx="89" cy="25" r="11" fill="#fff" fill-opacity=".9"/>
              <path d="M12 66L40 43L61 59L79 47L108 67V77H12V66Z" fill="rgba(10,14,28,.34)"/>
              <path d="M37 25L57 35V56L37 66L17 56V35L37 25Z" fill="rgba(10,14,28,.35)" stroke="#fff" stroke-width="2.2" stroke-linejoin="round"/>
              <path d="M17 35L37 45L57 35M37 45V66" stroke="#fff" stroke-width="2.2" stroke-linejoin="round"/>
              <path d="M76 46L86 41L96 46V57L86 62L76 57V46Z" fill="#fff" fill-opacity=".92"/>
              <path d="M76 46L86 51L96 46M86 51V62" stroke="#6478ff" stroke-width="1.8" stroke-linejoin="round"/>
            </svg>
          </span>
          <span class="toolbox-name">Blender 3D 渲染</span>
          <span class="toolbox-desc">一句话描述场景，AI 写脚本建模并用 Cycles 渲染</span>
        </button>
        <button class="toolbox-card" id="toolboxSculta" type="button" data-tool="sculta" title="打开 Sculta 3D 工坊：Sculta 建模 + BoneDry 绑定动画 + Jolteon 灯光渲染">
          <span class="toolbox-art" aria-hidden="true">
            <svg viewBox="0 0 120 84" fill="none" xmlns="http://www.w3.org/2000/svg">
              <defs>
                <linearGradient id="tboxScultaGrad" x1="10" y1="8" x2="110" y2="78" gradientUnits="userSpaceOnUse">
                  <stop stop-color="#3ddc97"/><stop offset="1" stop-color="#3b82f6"/>
                </linearGradient>
              </defs>
              <rect x="6" y="7" width="108" height="70" rx="16" fill="url(#tboxScultaGrad)"/>
              <path d="M36 26L58 36V58L36 68L14 58V36L36 26Z" fill="rgba(10,14,28,.30)" stroke="#fff" stroke-width="2.2" stroke-linejoin="round"/>
              <path d="M14 36L36 46L58 36M36 46V68" stroke="#fff" stroke-width="2.2" stroke-linejoin="round"/>
              <circle cx="86" cy="38" r="14" fill="none" stroke="#fff" stroke-width="3"/>
              <path d="M86 20v6M86 50v6M68 38h6M98 38h6M73 25l4 4M95 47l4 4M99 25l-4 4M77 47l-4 4" stroke="#fff" stroke-width="2.4" stroke-linecap="round"/>
              <circle cx="86" cy="38" r="4" fill="#fff" fill-opacity=".92"/>
            </svg>
          </span>
          <span class="toolbox-name">Sculta 3D 工坊</span>
          <span class="toolbox-desc">Sculta 建模 · BoneDry 绑骨动画 · Jolteon 灯光渲染</span>
        </button>
        <button class="toolbox-card" id="toolboxCreator" type="button" data-tool="creator" title="打开 UP 主作品解析（风格 / 技能 / 值得学习的点）">
          <span class="toolbox-art" aria-hidden="true">
            <svg viewBox="0 0 120 84" fill="none" xmlns="http://www.w3.org/2000/svg">
              <defs>
                <linearGradient id="tboxCreatorGrad" x1="10" y1="8" x2="110" y2="78" gradientUnits="userSpaceOnUse">
                  <stop stop-color="#34d399"/><stop offset="1" stop-color="#3b82f6"/>
                </linearGradient>
              </defs>
              <rect x="6" y="7" width="108" height="70" rx="16" fill="url(#tboxCreatorGrad)"/>
              <circle cx="43" cy="34" r="13" fill="#fff" fill-opacity=".92"/>
              <path d="M19 69c2-14 10-21 24-21s22 7 24 21" fill="#fff" fill-opacity=".82"/>
              <rect x="74" y="24" width="30" height="24" rx="6" fill="rgba(10,14,28,.32)" stroke="#fff" stroke-width="2"/>
              <path d="M81 39l5-8 5 5 5-9" stroke="#fff" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>
              <rect x="77" y="56" width="24" height="4" rx="2" fill="#fff" fill-opacity=".55"/>
              <rect x="77" y="64" width="15" height="4" rx="2" fill="#fff" fill-opacity=".35"/>
            </svg>
          </span>
          <span class="toolbox-name">UP 主作品解析</span>
          <span class="toolbox-desc">多条作品拆解归纳：风格、技能栈与值得学习的点</span>
        </button>
        <button class="toolbox-card" id="toolboxRadar" type="button" data-tool="radar" title="打开技能 / 工具嗅探：用 find-skills 搜索社区技能与工具，补充 Forge 工具卡或技术帖选题">
          <span class="toolbox-art" aria-hidden="true">
            <svg viewBox="0 0 120 84" fill="none" xmlns="http://www.w3.org/2000/svg">
              <defs>
                <linearGradient id="tboxRadarGrad" x1="10" y1="8" x2="110" y2="78" gradientUnits="userSpaceOnUse">
                  <stop stop-color="#22d3ee"/><stop offset="1" stop-color="#6366f1"/>
                </linearGradient>
              </defs>
              <rect x="6" y="7" width="108" height="70" rx="16" fill="url(#tboxRadarGrad)"/>
              <circle cx="60" cy="42" r="23" fill="none" stroke="#fff" stroke-width="2.4" stroke-opacity=".75"/>
              <circle cx="60" cy="42" r="14" fill="none" stroke="#fff" stroke-width="2.2" stroke-opacity=".55"/>
              <circle cx="60" cy="42" r="4.5" fill="#fff"/>
              <path d="M60 42L78 27" stroke="#fff" stroke-width="2.6" stroke-linecap="round"/>
              <circle cx="80" cy="25" r="4" fill="#fff" fill-opacity=".95"/>
              <path d="M42 60l-9 9" stroke="#fff" stroke-width="3" stroke-linecap="round"/>
              <circle cx="52" cy="29" r="2.4" fill="#fff" fill-opacity=".75"/>
              <circle cx="39" cy="43" r="2" fill="#fff" fill-opacity=".55"/>
            </svg>
          </span>
          <span class="toolbox-name">技能 / 工具嗅探</span>
          <span class="toolbox-desc">find-skills 搜社区技能与工具，补充 Forge 工具卡 / 技术帖选题</span>
        </button>
        <div class="toolbox-card toolbox-card-more" aria-hidden="true">
          <span class="toolbox-art toolbox-art-more">${icon("sparkles", 28)}</span>
          <span class="toolbox-name">更多工具</span>
          <span class="toolbox-desc">敬请期待</span>
        </div>
      </div>
      <div class="toolbox-foot">${icon("info", 13)}<span>点工具卡片即可打开；再次点击左侧「工具库」或右上角返回按钮回到项目面板。</span></div>
    </div>`;
}

function bindToolboxPage() {
  const backToProject = () => {
    S.toolsOpen = false;
    S.toolPage = "";
    renderApp();
  };
  document.getElementById("toolboxBack")?.addEventListener("click", backToProject);
  document.getElementById("toolboxVideo")?.addEventListener("click", () => {
    S.toolPage = "video";
    renderApp();
  });
  document.getElementById("toolboxBlender")?.addEventListener("click", () => {
    S.toolPage = "blender";
    renderApp();
  });
  document.getElementById("toolboxSculta")?.addEventListener("click", () => {
    S.toolPage = "sculta";
    renderApp();
  });
  document.getElementById("toolboxCreator")?.addEventListener("click", () => {
    S.toolPage = "creator";
    renderApp();
  });
  document.getElementById("toolboxRadar")?.addEventListener("click", () => {
    S.toolPage = "radar";
    renderApp();
  });
}

/** 工具应用内「返回工具库」：只回到上一层工具箱，不退出工具库 */
let VT = null;
let BT = null;
let CT = null;
let SC = null;
let RD = null;

function backToToolbox() {
  // 正在跑的工具不会被打断：切回工具库后自动收起到右下角后台浮窗，随时点开继续看。
  S.toolPage = "";
  renderApp();
}

function videoUiState() {
  if (!VT) {
    VT = {
      state: null,
      loading: true,
      loadError: "",
      input: "",
      parsing: false,
      parseError: "",
      exporting: false,
      progress: null,
      exportError: "",
      showAdv: false,
      saving: false,
      history: null,
      historyLoading: false,
      historyError: "",
      historyDetail: null,
      historyDetailPath: "",
      historyDetailLoading: false,
      historyDetailError: "",
      historyDetailMode: "",
      detailSeq: 0,
      parseJobs: new Map(),
      highlightPaths: [],
      activeRender: null,
      subtitlePath: "",
      subtitleTimeline: null,
      subtitleBusy: false,
      subtitleError: "",
      silenceReport: null,
      silenceBusy: false,
      silenceError: "",
      noiseDb: -35,
      minSilenceMs: 500,
      cuts: [],
      cutPreview: null,
      cutBusy: false,
      cutError: "",
      cutResult: null,
      burnSubtitles: true,
    };
  }
  return VT;
}

let vtMountSeq = 0;

/** 短视频解析导出：直接作为右侧主面板的应用页面展示（不弹窗），点「返回工具库」回到上一层。 */
function mountVideoToolPage(host) {
  const st = videoUiState();
  const session = ++vtMountSeq;
  host.dataset.vtSession = String(session);
  host.setAttribute("data-vt-session", String(session));
  const alive = () => host.isConnected && S.toolPage === "video" && host.dataset.vtSession === String(session);
  // 后台解析任务完成后可能已经重新挂载了页面，统一走当前挂载的 render
  const repaint = () => {
    const fn = st.activeRender;
    if (typeof fn === "function") fn();
  };

  const dirNow = () => String(st.state?.exportDir || st.state?.defaultExportDir || "~/Downloads/ForgeVideos");
  host.innerHTML = `
    <div class="vt-page" id="vtPage">
      <div class="vt-page-head">
        <button class="toolbox-back" id="vtBack" type="button" title="返回工具库">${icon("arrow-left", 14)}<span>返回工具库</span></button>
        <div class="vt-page-titles">
          <div class="vt-page-title">
            ${icon("download", 19)}<span>短视频解析导出</span>
            <span class="vt-tip" tabindex="0" role="note" aria-label="使用方式">
              ${icon("info", 13)}<span class="vt-tip-label">使用方式</span>
              <span class="vt-tip-pop">
                <b>使用方式</b>
                <ol>
                  <li>从抖音 / 小红书 / 快手 / 视频号 / B站 / YouTube 等 App 复制分享链接或整段分享文案，粘贴到最下方解析窗口。</li>
                  <li>点「解析链接」后自动解析并导出到默认导出目录（无需再点导出），窗口只显示进度；同名文件自动加 -2、-3 后缀，绝不覆盖。</li>
                  <li>导出完成后上方列表高亮对应记录，点「打开」播放或查看。</li>
                  <li>未生成报告的点「解析」——会提取关键帧、本地转写语音并交给 Claude 生成视频拆解报告（视频讲了什么 / 技术点与手法）；解析时按钮显示 loading、可点进查看进度，返回历史后仍在后台继续，完成后弹出通知；生成后按钮变为「解析报告」，可随时重看。</li>
                </ol>
                <span class="vt-tip-note">默认导出目录：${esc(dirNow())}。抖音 / B站内置解析免 Key；YouTube / TikTok 等优先本机 yt-dlp；小红书 / 快手 / 视频号可在「解析服务设置」填 Redfox API Key。</span>
              </span>
            </span>
          </div>
        </div>
      </div>
      <div class="vt-page-body vt-stack" id="vtBody"></div>
    </div>`;
  const bodyEl = host.querySelector("#vtBody");
  host.querySelector("#vtBack").onclick = backToToolbox;

  const exportDir = () => String(st.state?.exportDir || st.state?.defaultExportDir || "").trim();
  const apiConfigured = () => !!st.state?.apiConfigured;

  const fmtDur = (sec) => {
    const s = Math.max(0, Number(sec) || 0);
    if (!s) return "";
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const r = Math.floor(s % 60);
    return h ? `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}` : `${m}:${String(r).padStart(2, "0")}`;
  };

  const fmtTime = (ms) => {
    const d = new Date(Number(ms) || 0);
    if (!Number.isFinite(d.getTime()) || !d.getTime()) return "";
    const pad = (n) => String(n).padStart(2, "0");
    return `${d.getMonth() + 1}/${d.getDate()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  };

  const kindText = (k) => (k === "image" ? "图片" : k === "audio" ? "音频" : "视频");

  const engineHtml = () => {
    if (st.loading) return `<span class="vt-chip"><span class="spinner"></span> 检查解析引擎…</span>`;
    const y = st.state?.ytdlp || {};
    return `
      <span class="vt-chip ok">${icon("circle-check", 12)} 内置解析 抖音 / B站</span>
      <span class="vt-chip ${apiConfigured() ? "ok" : ""}">${icon(apiConfigured() ? "circle-check" : "key-round", 12)} 在线解析 ${apiConfigured() ? "已配置" : "未配置"}</span>
      <span class="vt-chip ${y.available ? "ok" : ""}">${icon(y.available ? "circle-check" : "terminal", 12)} yt-dlp ${y.available ? esc(y.version ? `v${y.version}` : "可用") : "未安装"}</span>`;
  };

  const advHtml = () => {
    const y = st.state?.ytdlp || {};
    return `
      <div class="vt-adv" id="vtAdv" ${st.showAdv ? "" : "hidden"}>
        <div class="vt-adv-title">解析服务设置</div>
        <div class="vt-adv-row">
          <input class="vt-input-line" id="vtKeyInput" type="password" autocomplete="off" spellcheck="false" placeholder="${apiConfigured() ? "已保存（输入新 Key 可更新）" : "Redfox API Key（ak_...）"}" />
          <button class="btn-sm" type="button" data-act="saveKey" ${st.saving ? "disabled" : ""}>${apiConfigured() ? "更新 Key" : "保存 Key"}</button>
          ${apiConfigured() ? `<button class="btn-sm danger" type="button" data-act="clearKey" ${st.saving ? "disabled" : ""}>清除</button>` : ""}
        </div>
        <div class="vt-hint">抖音 / B站走内置解析（免 Key，抖音通过移动端分享页解析无水印直链）；小红书 / 快手 / 视频号需要在线解析服务（Redfox 在线解析，本地方案）。API Key 只保存在本机 forge-config.json（0600），界面与日志都不回显。获取地址：<button class="vt-link" type="button" data-act="openRedfox">redfox.hk/settings/api-keys</button></div>
        <div class="vt-hint">本机 yt-dlp：${y.available ? `可用（${esc(y.path || "")}${y.version ? ` · v${esc(y.version)}` : ""}）` : "未安装。可选安装：pip install -U yt-dlp 或 brew install yt-dlp，用于 YouTube / TikTok 等平台。"} 内置解析：抖音、B站（免 Key）。导出目录固定为默认目录，不需要手动选择。</div>
      </div>`;
  };

  // ---- 导出历史缩略图（视频首帧 / 图片画面）：懒加载 + 并发受限 + 内存缓存 ----
  const thumbCache = new Map();
  const thumbFailed = new Set();
  const thumbQueue = [];
  let thumbActive = 0;
  let thumbObserver = null;

  const applyThumb = (img, url) => {
    if (!img || !url) return;
    img.onload = () => img.classList.add("ready");
    img.onerror = () => img.removeAttribute("src");
    img.src = url;
    if (img.complete && img.naturalWidth > 0) img.classList.add("ready");
  };

  const runThumbQueue = () => {
    while (thumbActive < 2 && thumbQueue.length) {
      const job = thumbQueue.shift();
      if (!job) continue;
      const { img, path } = job;
      if (!img.isConnected) continue;
      if (thumbCache.has(path)) { applyThumb(img, thumbCache.get(path)); continue; }
      if (thumbFailed.has(path)) continue;
      thumbActive++;
      invoke("video_thumbnail", { path })
        .then((url) => {
          if (typeof url === "string" && url.startsWith("data:image/")) thumbCache.set(path, url);
          else thumbFailed.add(path);
        })
        .catch(() => { thumbFailed.add(path); })
        .finally(() => {
          thumbActive--;
          if (alive() && img.isConnected) {
            const cached = thumbCache.get(path);
            if (cached) applyThumb(img, cached);
          }
          runThumbQueue();
        });
    }
  };

  const observeThumbs = () => {
    if (thumbObserver) {
      thumbObserver.disconnect();
      thumbObserver = null;
    }
    const imgs = Array.from(bodyEl.querySelectorAll(".vt-thumb-img[data-thumb-path]"));
    if (!imgs.length) return;
    const enqueue = (img) => {
      if (!img || img.dataset.thumbQueued) return;
      const path = img.dataset.thumbPath || "";
      if (!path) return;
      img.dataset.thumbQueued = "1";
      if (thumbCache.has(path)) { applyThumb(img, thumbCache.get(path)); return; }
      if (thumbFailed.has(path)) return;
      thumbQueue.push({ img, path });
      runThumbQueue();
    };
    if (typeof IntersectionObserver === "function") {
      const listEl = bodyEl.querySelector(".vt-history-list");
      thumbObserver = new IntersectionObserver((entries) => {
        for (const en of entries) {
          if (!en.isIntersecting) continue;
          if (thumbObserver) thumbObserver.unobserve(en.target);
          enqueue(en.target);
        }
      }, { root: listEl || null, rootMargin: "80px" });
      for (const img of imgs) {
        const path = img.dataset.thumbPath || "";
        if (thumbCache.has(path)) { applyThumb(img, thumbCache.get(path)); continue; }
        if (thumbFailed.has(path)) continue;
        thumbObserver.observe(img);
      }
    } else {
      imgs.forEach(enqueue);
    }
  };

  const reportHtml = (d) => {
    const backBtn = `<button class="btn-sm" type="button" data-act="closeHistoryDetail">${icon("arrow-left", 12)} 返回历史</button>`;
    const item = d?.item || {};
    const p = item.parse || {};
    const md = String(d?.markdown || "");
    const reportPath = String(d?.reportPath || "");
    const safeUrl = (u) => (/^https?:\/\//i.test(String(u || "").trim()) ? String(u).trim() : "");
    const cover = safeUrl(p.cover);
    const source = safeUrl(p.sourceUrl);
    return `
      <section class="vt-history vt-history-detail-view" id="vtHistoryDetail">
        <div class="vt-history-head">
          <div class="vt-history-title">${icon("scroll-text", 15)}<span>视频拆解</span></div>
          <div class="vt-history-actions">${backBtn}</div>
        </div>
        ${
          cover
            ? `<div class="vt-hd-cover"><img src="${esc(cover)}" alt="" loading="lazy" referrerpolicy="no-referrer" /></div>`
            : ""
        }
        <div class="vt-md">${renderClueMarkdown(md)}</div>
        <div class="vt-hd-actions">
          <button class="btn-sm" type="button" data-act="openHistoryFile" data-path="${esc(item.path || "")}">${icon("play", 12)} 打开文件</button>
          ${
            reportPath
              ? `<button class="btn-sm" type="button" data-act="copyReportPath" data-path="${esc(reportPath)}" title="复制报告路径：${esc(reportPath)}">${icon("copy", 12)} 复制路径</button>`
              : ""
          }
          ${source ? `<button class="btn-sm" type="button" data-act="openSourceUrl" data-url="${esc(source)}">${icon("globe", 12)} 打开原链接</button>` : ""}
        </div>
        <div class="vt-hint">拆解报告会先提取关键帧、本地转写语音，再由 Claude 分析「视频讲了什么 / 技术点与手法」，结果缓存本机可重复查看。</div>
      </section>`;
  };

  const parseProcessHtml = (path) => {
    const backBtn = `<button class="btn-sm" type="button" data-act="closeHistoryDetail">${icon("arrow-left", 12)} 返回历史</button>`;
    const job = st.parseJobs.get(path);
    const file = (st.history?.files || []).find((f) => f.path === path);
    const name = file?.name || path.split(/[\\/]/).pop() || "视频";
    if (job && job.status === "error") {
      return `
        <section class="vt-history vt-history-detail-view" id="vtHistoryDetail">
          <div class="vt-history-head">
            <div class="vt-history-title">${icon("scroll-text", 15)}<span>视频拆解</span></div>
            <div class="vt-history-actions">${backBtn}</div>
          </div>
          <div class="vt-parse-job">
            <div class="vt-parse-job-name" title="${esc(path)}">${icon("play", 13)}<span>${esc(name)}</span></div>
            <div class="vt-banner error">${icon("triangle-alert", 14)}<span>生成视频拆解报告失败：${esc(job.error || "未知错误")}</span><button class="btn-sm" type="button" data-act="retryHistoryDetail">重试</button></div>
            <div class="vt-hint">可以点「返回历史」继续其他操作；这条记录仍显示「解析」，稍后可以重新发起。</div>
          </div>
        </section>`;
    }
    const msgs = job && Array.isArray(job.messages) && job.messages.length
      ? job.messages
      : ["正在准备分析素材…"];
    return `
      <section class="vt-history vt-history-detail-view" id="vtHistoryDetail">
        <div class="vt-history-head">
          <div class="vt-history-title">${icon("scroll-text", 15)}<span>视频拆解</span></div>
          <div class="vt-history-actions">${backBtn}</div>
        </div>
        <div class="vt-parse-job">
          <div class="vt-parse-job-name" title="${esc(path)}">${icon("play", 13)}<span>${esc(name)}</span></div>
          <div class="vt-parse-steps">
            ${msgs
              .map((m, i) => {
                const cur = i === msgs.length - 1;
                return `<div class="vt-parse-step ${cur ? "active" : "done"}">${
                  cur ? '<span class="spinner"></span>' : icon("circle-check", 13)
                }<span>${esc(String(m))}</span></div>`;
              })
              .join("")}
          </div>
          <div class="vt-hint">解析在后台进行，可以点「返回历史」继续浏览或发起其他解析；完成后会弹出通知，列表按钮变为「解析报告」。</div>
        </div>
      </section>`;
  };

  const historyDetailHtml = () => {
    const backBtn = `<button class="btn-sm" type="button" data-act="closeHistoryDetail">${icon("arrow-left", 12)} 返回历史</button>`;
    if (st.historyDetailMode === "parse") {
      if (st.historyDetail) return reportHtml(st.historyDetail);
      return parseProcessHtml(st.historyDetailPath);
    }
    if (st.historyDetailLoading) {
      return `
        <section class="vt-history vt-history-detail-view" id="vtHistoryDetail">
          <div class="vt-history-head">
            <div class="vt-history-title">${icon("scroll-text", 15)}<span>视频拆解</span></div>
            <div class="vt-history-actions">${backBtn}</div>
          </div>
          <div class="vt-history-empty"><span class="spinner"></span> 正在读取视频拆解报告…</div>
        </section>`;
    }
    if (st.historyDetailError) {
      return `
        <section class="vt-history vt-history-detail-view" id="vtHistoryDetail">
          <div class="vt-history-head">
            <div class="vt-history-title">${icon("scroll-text", 15)}<span>视频拆解</span></div>
            <div class="vt-history-actions">${backBtn}</div>
          </div>
          <div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取视频拆解失败：${esc(st.historyDetailError)}</span><button class="btn-sm" type="button" data-act="retryHistoryDetail">重试</button></div>
        </section>`;
    }
    return reportHtml(st.historyDetail || {});
  };

  const historyHtml = () => {
    if (st.historyDetailPath) return historyDetailHtml();
    const h = st.history;
    const files = h?.files || [];
    const total = files.reduce((s, f) => s + (Number(f.bytes) || 0), 0);
    const hlNorm = (p) => String(p || "").replace(/\\/g, "/");
    const hlSet = new Set((st.highlightPaths || []).map(hlNorm));
    let body = "";
    if (st.historyLoading && !h) {
      body = `<div class="vt-history-empty"><span class="spinner"></span> 正在扫描导出目录…</div>`;
    } else if (st.historyError) {
      body = `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取导出历史失败：${esc(st.historyError)}</span><button class="btn-sm" type="button" data-act="refreshHistory">重试</button></div>`;
    } else if (files.length) {
      body = `<div class="vt-history-list">${files
        .map((f) => {
          const hasReport = !!f.analysisReady;
          const job = st.parseJobs.get(f.path);
          const parsing = !hasReport && job && job.status === "running";
          const hasParse = !!f.parse;
          const highlighted = hlSet.has(hlNorm(f.path));
          const ico = f.kind === "image" ? "image" : f.kind === "audio" ? "disc" : "play";
          const parseTitle = hasParse && f.parse.title ? ` title="${esc(f.parse.title)}"` : "";
          const actionBtn = parsing
            ? `<button class="btn-sm accent parsing" type="button" data-act="parseHistoryFile" data-path="${esc(f.path || "")}" title="查看解析过程"><span class="spinner"></span> 解析中…</button>`
            : hasReport
              ? `<button class="btn-sm" type="button" data-act="viewHistoryParse" data-path="${esc(f.path || "")}" title="查看视频拆解报告（视频讲了什么 / 技术点与手法）">${icon("scroll-text", 12)} 解析报告</button>`
              : `<button class="btn-sm accent" type="button" data-act="parseHistoryFile" data-path="${esc(f.path || "")}" title="解析视频内容：转写语音 + 读取关键帧 + AI 生成视频拆解报告">${icon("wand-sparkles", 12)} 解析</button>`;
          const stateHtml = parsing
            ? `<span class="vt-history-state parsing"><span class="spinner"></span> 解析中</span>`
            : hasReport
              ? `<span class="vt-history-state parsed">${icon("circle-check", 10)} 已解析</span>`
              : `<span class="vt-history-state">未解析</span>`;
          return `<div class="vt-history-item${highlighted ? " highlight" : ""}" data-path="${esc(f.path || "")}">
            <span class="vt-history-thumb ${esc(f.kind || "video")}">
              <span class="vt-history-ico ${esc(f.kind || "video")}">${icon(ico, 16)}</span>
              ${f.kind !== "audio" ? `<img class="vt-thumb-img" data-thumb-path="${esc(f.path || "")}" alt="" draggable="false" />` : ""}
            </span>
            <span class="vt-history-main">
              <span class="vt-history-name" title="${esc(f.path || "")}">${esc(f.name || "")}</span>
              <span class="vt-history-meta">${esc(kindText(f.kind))} · ${esc(fmtBytes(f.bytes || 0))}${f.modifiedAt ? ` · ${esc(fmtTime(f.modifiedAt))}` : ""}</span>
              <span class="vt-history-sub">
                ${stateHtml}
                ${parseTitle ? `<span class="vt-history-mini-title"${parseTitle}>${esc(f.parse.title)}</span>` : ""}
              </span>
            </span>
            <span class="vt-history-item-actions">
              <button class="btn-sm" type="button" data-act="openHistoryFile" data-path="${esc(f.path || "")}" title="用系统默认程序打开">${icon("play", 12)} 打开</button>
              ${actionBtn}
            </span>
          </div>`;
        })
        .join("")}</div>`;
    } else {
      body = `<div class="vt-history-empty">${h && h.exists === false ? "默认导出目录还没有创建，导出第一个文件后会自动出现。" : "这个目录里还没有解析导出的视频或图片，导出后会显示在这里。"}</div>`;
    }
    return `
      <section class="vt-history" id="vtHistory">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("history", 15)}<span>导出历史</span>${files.length ? `<span class="vt-history-count">${files.length}${files.length >= 300 ? "+" : ""} 个文件 · ${esc(fmtBytes(total))}</span>` : ""}</div>
            <button class="btn-sm" type="button" data-act="openExportDir" title="打开导出目录：${esc(h?.dir || exportDir() || "")}">${icon("folder-open", 12)} 打开目录</button>
          </div>
          <div class="vt-history-actions">
            <button class="btn-sm" type="button" data-act="refreshHistory" ${st.historyLoading || st.exporting ? "disabled" : ""} title="重新扫描默认导出目录">${st.historyLoading ? '<span class="spinner"></span> 扫描中' : `${icon("refresh-cw", 13)} 刷新`}</button>
          </div>
        </div>
        ${body}
        <div class="vt-hint">列表通过扫描默认导出目录得到，不删文件；缩略图取视频首帧 / 图片画面；同名文件导出时会自动另存为 -2、-3。</div>
      </section>`;
  };

  const updateProgressDom = () => {
    const bar = document.querySelector("#vtProgressBar");
    const text = document.querySelector("#vtProgressText");
    if (!bar || !text) return;
    const p = st.progress;
    if (!p) {
      text.textContent = "准备下载…";
      return;
    }
    if (p.notice) {
      bar.style.width = "35%";
      text.textContent = p.file || "正在处理…";
      return;
    }
    const index = Math.max(1, Number(p.index) || 1);
    const count = Math.max(1, Number(p.count) || 1);
    const pct = Math.max(0, Math.min(100, Number(p.percent) || 0));
    const total = Number(p.total) || 0;
    const got = Number(p.got) || 0;
    const overall = total > 0 || pct > 0
      ? ((index - 1) + pct / 100) / count * 100
      : ((index - 1) + 0.05) / count * 100;
    bar.style.width = `${Math.max(0, Math.min(100, overall))}%`;
    const size = total > 0 ? `${fmtBytes(got)} / ${fmtBytes(total)}` : fmtBytes(got);
    text.textContent = `${count > 1 ? `[${index}/${count}] ` : ""}${p.file || "下载中"} · ${pct}% · ${size}`;
  };

  const editPanel = () => {
    const path = st.subtitlePath || st.historyDetailPath || "";
    if (!path) return "";
    const subs = Array.isArray(st.subtitleTimeline?.subtitles) ? st.subtitleTimeline.subtitles : [];
    const report = st.silenceReport;
    const silences = Array.isArray(report?.silences) ? report.silences : [];
    const cutSet = new Set(st.cuts.map((c) => `${c.startMs}-${c.endMs}`));
    const preview = st.cutPreview;
    return `<section class="vt-edit" id="vtEdit">
      <div class="vt-edit-head">
        <b>${icon("captions", 15)} 本地字幕与粗剪</b>
        <span class="vt-hint-mini">只调用本机 whisper / ffmpeg，不上传任何内容</span>
      </div>
      <div class="vt-edit-file" title="${esc(path)}">${esc(path.split("/").pop() || path)}</div>
      <div class="vt-edit-controls">
        <button class="btn-sm" type="button" data-act="subtitleGen" ${st.subtitleBusy ? "disabled" : ""}>${st.subtitleBusy ? '<span class="spinner"></span> 转写中' : `${icon("wand-sparkles", 12)} 本地转写字幕`}</button>
        <label class="vt-field">静音阈值 <input id="vtNoiseDb" type="number" step="1" value="${esc(String(st.noiseDb))}" /></label>
        <label class="vt-field">最短静音(ms) <input id="vtMinSilence" type="number" step="100" min="100" value="${esc(String(st.minSilenceMs))}" /></label>
        <button class="btn-sm" type="button" data-act="silenceDetect" ${st.silenceBusy ? "disabled" : ""}>${st.silenceBusy ? '<span class="spinner"></span> 检测中' : `${icon("audio-lines", 12)} 静音检测`}</button>
        <label class="vt-field check"><input id="vtBurn" type="checkbox" ${st.burnSubtitles ? "checked" : ""} /> 烧录字幕</label>
      </div>
      ${st.subtitleError ? `<div class="vt-banner error">${icon("triangle-alert", 13)} ${esc(st.subtitleError)}</div>` : ""}
      ${st.silenceError ? `<div class="vt-banner error">${icon("triangle-alert", 13)} ${esc(st.silenceError)}</div>` : ""}
      ${st.cutError ? `<div class="vt-banner error">${icon("triangle-alert", 13)} ${esc(st.cutError)}</div>` : ""}
      ${st.subtitleTimeline ? `<div class="vt-edit-block"><div class="vt-edit-block-head">字幕时间轴 <span>${subs.length} 条 · ${esc(st.subtitleTimeline.srtPath || "")}</span></div>
        ${subs.length ? `<div class="vt-cue-list">${subs.map((c, i) => `<div class="vt-cue" data-cue="${i}">
          <span class="vt-cue-time">${esc(fmtSrtTimeGlobal(c.startMs))} → ${esc(fmtSrtTimeGlobal(c.endMs))}</span>
          <input class="vt-cue-text" data-cue="${i}" value="${esc(c.text || "")}" aria-label="字幕 ${i + 1}" />
        </div>`).join("")}</div>` : `<div class="vt-hint-mini">本机转写没有识别到语音，可手动添加字幕。</div>`}
        <div class="vt-edit-actions"><button class="btn-sm" type="button" data-act="addCue">+ 添加字幕</button><button class="btn-sm" type="button" data-act="saveSubtitles" ${st.subtitleBusy ? "disabled" : ""}>保存 SRT / VTT</button></div>
      </div>` : ""}
      ${report ? `<div class="vt-edit-block"><div class="vt-edit-block-head">静音段 <span>${silences.length} 段 · 阈值 ${esc(String(report.noiseDb))}dB · 最短 ${esc(String(report.minSilenceMs))}ms</span></div>
        ${silences.length ? `<div class="vt-silence-list">${silences.map((s, i) => {
          const key = `${s.startMs}-${s.endMs}`;
          const cut = cutSet.has(key);
          return `<label class="vt-silence ${cut ? "cut" : "keep"}"><input type="checkbox" data-cut="${i}" ${cut ? "checked" : ""} /><span>${esc(fmtSrtTimeGlobal(s.startMs))} → ${esc(fmtSrtTimeGlobal(s.endMs))}</span><b>${cut ? "剪除" : "保留"}</b></label>`;
        }).join("")}</div>` : `<div class="vt-hint-mini">没有检测到符合阈值的静音段。</div>`}
        <div class="vt-edit-actions"><button class="btn-sm" type="button" data-act="undoCuts">撤销选择</button><button class="btn-sm" type="button" data-act="previewCuts">预览时间轴</button><button class="btn btn-primary btn-sm" type="button" data-act="exportCuts" ${st.cutBusy ? "disabled" : ""}>${st.cutBusy ? '<span class="spinner"></span> 导出中' : `${icon("scissors", 12)} 导出粗剪`}</button></div>
      </div>` : ""}
      ${preview ? `<div class="vt-cut-preview">保留 ${esc(fmtSrtTimeGlobal(preview.keptMs))} · 剪除 ${esc(fmtSrtTimeGlobal(preview.removedMs))} · 字幕 ${(preview.subtitles || []).length} 条 · 片段 ${(preview.keptSegments || []).length} 段</div>` : ""}
      ${st.cutResult ? `<div class="vt-cut-result">${icon("circle-check", 14)} 已导出：<code>${esc(st.cutResult.outputPath || "")}</code>${st.cutResult.srtPath ? ` · 字幕 <code>${esc(st.cutResult.srtPath)}</code>` : ""}<button class="btn-sm" type="button" data-act="openCutDir">打开目录</button></div>` : ""}
    </section>`;
  };

  const render = () => {
    if (!alive()) return;
    const showProgress = st.parsing || st.exporting;
    bodyEl.innerHTML = `
      <div class="vt-top">${historyHtml()}</div>
      ${editPanel()}
      <section class="vt-dock" id="vtDock">
        <div class="vt-dock-head">
          <div class="vt-dock-title">${icon("link", 14)}<span>解析窗口</span></div>
          <div class="vt-engines">${engineHtml()}</div>
          <span class="vt-actions-spacer"></span>
          <span class="vt-method-tag" title="本机内置解析方案，不依赖外部技能">${icon("sparkles", 12)} 本地方案</span>
        </div>
        <div class="vt-dock-body">
          ${
            st.loadError
              ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取解析引擎状态失败：${esc(st.loadError)}</span><button class="btn-sm" type="button" data-act="reloadState">重试</button></div>`
              : ""
          }
          <div class="vt-dock-input">
            <textarea id="vtInput" class="vt-textarea" rows="3" placeholder="粘贴分享链接或整段分享文案，例如：7.43 复制打开抖音，看看【…】 https://v.douyin.com/xxxx/">${esc(st.input)}</textarea>
            <div class="vt-actions vt-dock-actions">
              <button class="btn btn-primary" type="button" data-act="parse" id="vtParseBtn" ${showProgress || st.loading || !st.input.trim() ? "disabled" : ""}>${
                showProgress
                  ? `<span class="spinner"></span> ${st.exporting ? "导出中…" : "解析中…"}`
                  : `${icon("link", 14)} 解析链接`
              }</button>
              <button class="btn-sm" type="button" data-act="clear" ${showProgress ? "disabled" : ""}>清空</button>
              <button class="btn-sm" type="button" data-act="toggleAdv" title="在线解析 Key 与 yt-dlp 状态">${icon("settings", 13)} 解析服务设置</button>
            </div>
          </div>
          ${advHtml()}
          ${st.parseError ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${esc(st.parseError)}</span></div>` : ""}
          ${st.exportError ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${esc(st.exportError)}</span></div>` : ""}
          ${
            showProgress
              ? `<div class="vt-progress"><div class="vt-progress-bar"><span id="vtProgressBar" style="width:0%"></span></div><div class="vt-progress-text" id="vtProgressText">${esc(st.progress?.file || "准备处理…")}</div></div>`
              : ""
          }
        </div>
      </section>`;
    bodyEl.querySelectorAll(".vt-hd-cover img").forEach((img) => {
      img.onerror = () => {
        const wrap = img.closest(".vt-hd-cover");
        if (wrap) wrap.remove();
      };
    });
    observeThumbs();
    updateProgressDom();
  };
  st.activeRender = render;

  const syncParseButton = () => {
    const btn = bodyEl.querySelector("#vtParseBtn");
    if (btn) btn.disabled = st.parsing || st.exporting || st.loading || !st.input.trim();
  };

  const loadState = async () => {
    st.loading = true;
    st.loadError = "";
    repaint();
    try {
      st.state = await invoke("video_tool_state");
    } catch (e) {
      st.loadError = String(e);
    } finally {
      st.loading = false;
      repaint();
    }
  };

  const scrollHighlight = () => {
    if (!alive()) return;
    const first = bodyEl.querySelector(".vt-history-item.highlight");
    if (first) first.scrollIntoView({ block: "nearest" });
  };

  const loadHistory = async () => {
    st.historyLoading = true;
    st.historyError = "";
    repaint();
    try {
      const h = await invoke("video_history");
      st.history = h;
      const files = h?.files || [];
      for (const [p, job] of Array.from(st.parseJobs.entries())) {
        if (job.status === "done") {
          const f = files.find((x) => x.path === p);
          if (!f || !f.analysisReady) st.parseJobs.delete(p);
        }
      }
    } catch (e) {
      st.historyError = String(e);
    } finally {
      st.historyLoading = false;
      repaint();
      if (st.highlightPaths?.length) requestAnimationFrame(scrollHighlight);
    }
  };

  /** 打开已缓存的视频拆解报告（只读详情）；加载用序号防止多次切换时旧结果串到新页面。 */
  const openHistoryDetail = async (path, mode = "view") => {
    if (!path) return;
    if (mode === "parse") {
      startParseJob(path);
      return;
    }
    const seq = (st.detailSeq || 0) + 1;
    st.detailSeq = seq;
    st.historyDetail = null;
    st.historyDetailPath = path;
    st.subtitlePath = path;
    st.historyDetailMode = "view";
    st.historyDetailError = "";
    st.historyDetailLoading = true;
    render();
    try {
      const d = await invoke("video_history_detail", { path });
      if (seq !== st.detailSeq || st.historyDetailPath !== path || st.historyDetailMode !== "view") return;
      st.historyDetail = d;
    } catch (e) {
      if (seq !== st.detailSeq || st.historyDetailPath !== path || st.historyDetailMode !== "view") return;
      st.historyDetailError = String(e);
    } finally {
      if (seq !== st.detailSeq || st.historyDetailPath !== path || st.historyDetailMode !== "view") return;
      st.historyDetailLoading = false;
      repaint();
    }
  };

  /**
   * 发起（或打开）视频拆解任务：每个文件独立 job，后台运行；
   * 返回历史不取消，完成后更新该条记录并弹通知。
   */
  const startParseJob = (path) => {
    if (!path) return;
    const existing = st.parseJobs.get(path);
    const openView = () => {
      st.detailSeq = (st.detailSeq || 0) + 1;
      st.historyDetailPath = path;
      st.historyDetailMode = "parse";
      st.historyDetailError = "";
      st.historyDetailLoading = false;
      render();
    };
    if (existing && existing.status === "running") {
      st.historyDetail = null;
      openView();
      return;
    }
    if (existing && existing.status === "done" && existing.result) {
      st.historyDetail = existing.result;
      openView();
      return;
    }
    const job = { status: "running", messages: ["正在准备分析素材…"], error: "", result: null };
    st.parseJobs.set(path, job);
    st.historyDetail = null;
    openView();
    const channel = new Channel();
    channel.onmessage = (e) => {
      if (e && e.type === "notice" && e.message) {
        job.messages.push(String(e.message));
        if (job.messages.length > 12) job.messages.shift();
        if (st.historyDetailPath === path && st.historyDetailMode === "parse" && !st.historyDetail) repaint();
      }
    };
    invoke("video_history_parse", { path, channel })
      .then((d) => {
        job.status = "done";
        job.result = d;
        job.messages.push("拆解完成");
        const files = st.history?.files;
        if (Array.isArray(files)) {
          const idx = files.findIndex((f) => f.path === path);
          if (idx >= 0) files[idx] = { ...files[idx], ...(d?.item || {}), analysisReady: true };
        }
        if (st.historyDetailPath === path && st.historyDetailMode === "parse" && !st.historyDetail) {
          st.historyDetail = d;
        }
        const name = d?.item?.name || path.split(/[\\/]/).pop() || "视频";
        toast(`「${name}」视频拆解报告已生成`, "success");
        notifyDone("视频拆解报告已生成", `「${name}」的视频拆解报告已生成`);
        repaint();
      })
      .catch((e) => {
        job.status = "error";
        job.error = String(e);
        const name = path.split(/[\\/]/).pop() || "视频";
        toast(`「${name}」视频拆解失败：${e}`, "error");
        notifyDone("视频拆解失败", `「${name}」：${String(e).split("\n")[0]}`);
        repaint();
      });
  };

  const closeHistoryDetail = () => {
    st.detailSeq = (st.detailSeq || 0) + 1;
    st.historyDetail = null;
    st.historyDetailPath = "";
    st.historyDetailError = "";
    st.historyDetailLoading = false;
    st.historyDetailMode = "";
    render();
  };

  const doParse = async () => {
    const text = st.input.trim();
    if (!text || st.parsing || st.exporting) return;
    st.parsing = true;
    st.parseError = "";
    st.exportError = "";
    st.progress = { notice: true, file: "正在解析分享链接…" };
    st.highlightPaths = [];
    render();
    let info = null;
    reportTaskProgress("video", "正在解析分享链接…", 10);
    try {
      info = await invoke("video_parse", { input: text });
    } catch (e) {
      st.parsing = false;
      st.progress = null;
      st.parseError = String(e);
      toast(`解析失败：${e}`, "error");
      notifyDone("短视频解析失败", String(e).split("\n")[0]);
      repaint();
      return;
    }
    if (!info) {
      st.parsing = false;
      st.progress = null;
      st.parseError = "解析没有返回结果，请稍后重试";
      repaint();
      return;
    }
    if (!exportDir()) {
      st.parsing = false;
      st.progress = null;
      st.parseError = "默认导出目录尚未就绪，请稍后重试";
      repaint();
      return;
    }
    st.exporting = true;
    st.progress = { notice: true, file: "开始自动导出到默认目录…" };
    repaint();
    reportTaskProgress("video", "开始自动导出到默认目录…", 40);
    const channel = new Channel();
    channel.onmessage = (e) => {
      if (e.type === "progress") {
        st.progress = e;
        const pct = Number(e.percent) || 0;
        reportTaskProgress("video", `正在导出 ${e.file || ""} ${pct ? pct.toFixed(0) + "%" : ""}`.trim(), Math.min(95, 40 + pct * 0.55));
        updateProgressDom();
      } else if (e.type === "notice") {
        st.progress = { notice: true, file: String(e.message || "正在处理…") };
        reportTaskProgress("video", String(e.message || "正在处理…"), null);
        updateProgressDom();
      } else if (e.type === "done") {
        st.progress = {
          index: e.index || 1,
          count: e.count || 1,
          file: e.path ? String(e.path).split(/[\\/]/).pop() : "",
          percent: 100,
          got: e.bytes || 0,
          total: e.bytes || 0,
        };
        updateProgressDom();
      }
    };
    let ok = false;
    try {
      const res = await invoke("video_export", { info, channel });
      ok = true;
      const files = res?.files || [];
      st.input = "";
      st.highlightPaths = files.map((f) => String(f?.path || "")).filter(Boolean);
      toast(`已自动导出 ${files.length} 个文件到本地`, "success");
      notifyDone("短视频导出完成", `已自动导出 ${files.length} 个文件到本地`);
    } catch (e) {
      st.exportError = String(e);
      toast(`自动导出失败：${e}`, "error");
      notifyDone("短视频导出失败", String(e).split("\n")[0]);
    } finally {
      st.parsing = false;
      st.exporting = false;
      st.progress = null;
      repaint();
    }
    if (ok) await loadHistory();
  };
  st.retryFn = () => {
    if (!st.parsing && !st.exporting && String(st.input || "").trim()) doParse();
  };

  const saveKey = async () => {
    const key = String(bodyEl.querySelector("#vtKeyInput")?.value || "").trim();
    if (!key) {
      toast(apiConfigured() ? "输入新的 API Key 后再保存；要移除请点「清除」" : "请先填写 Redfox API Key", "info");
      return;
    }
    st.saving = true;
    render();
    try {
      st.state = await invoke("video_tool_save_config", { apiKey: key });
      st.showAdv = true;
      toast("解析服务 Key 已保存（仅存本机配置）", "success");
    } catch (e) {
      toast(`保存 Key 失败：${e}`, "error");
    } finally {
      st.saving = false;
      if (alive()) render();
    }
  };

  const clearKey = async () => {
    if (st.saving) return;
    st.saving = true;
    render();
    try {
      st.state = await invoke("video_tool_save_config", { apiKey: "" });
      st.showAdv = true;
      toast("已清除在线解析 Key", "success");
    } catch (e) {
      toast(`清除 Key 失败：${e}`, "error");
    } finally {
      st.saving = false;
      if (alive()) render();
    }
  };

  const fmtSrtTimeGlobal = (ms) => {
    const n = Math.max(0, Number(ms) || 0);
    const p2 = (x) => String(x).padStart(2, "0");
    return `${p2(Math.floor(n / 3600000))}:${p2(Math.floor(n / 60000) % 60)}:${p2(Math.floor(n / 1000) % 60)}.${p2(Math.floor(n % 1000 / 10))}`;
  };
  const editPath = () => st.subtitlePath || st.historyDetailPath || "";
  const selectedCuts = () => (st.silenceReport?.silences || []).filter((_, i) => {
    const el = bodyEl.querySelector(`[data-cut="${i}"]`);
    return !!(el && el.checked);
  }).map((s) => ({ startMs: s.startMs, endMs: s.endMs }));
  const syncCutBoxes = () => {
    const set = new Set(st.cuts.map((c) => `${c.startMs}-${c.endMs}`));
    bodyEl.querySelectorAll("[data-cut]").forEach((box) => {
      const s = (st.silenceReport?.silences || [])[Number(box.dataset.cut)];
      if (s) box.checked = set.has(`${s.startMs}-${s.endMs}`);
    });
  };
  const doSubtitleGenerate = async () => {
    const path = editPath();
    if (!path) { toast("请先从导出历史里选中一个视频，再本地转写", "info"); return; }
    st.subtitleBusy = true; st.subtitleError = ""; render();
    try {
      const tl = await invokeCommand("videoSubtitleGenerate", { path, durationMs: null, title: null });
      st.subtitleTimeline = tl; st.subtitlePath = path;
      toast(tl?.note || "本地转写完成，可逐条校对", "success");
    } catch (e) { st.subtitleError = String(e); toast(`本地转写失败：${e}`, "error"); }
    finally { st.subtitleBusy = false; render(); }
  };
  const doSilenceDetect = async () => {
    const path = editPath();
    if (!path) { toast("请先从导出历史里选中一个视频，再检测静音", "info"); return; }
    st.silenceBusy = true; st.silenceError = ""; render();
    try {
      const report = await invokeCommand("videoDetectSilence", {
        path,
        noiseDb: Number(st.noiseDb),
        minSilenceMs: Number(st.minSilenceMs),
      });
      st.silenceReport = report; st.cuts = []; st.cutPreview = null; st.cutResult = null;
      toast(report?.note || `检测到 ${(report.silences || []).length} 段静音`, "success");
    } catch (e) { st.silenceError = String(e); toast(`静音检测失败：${e}`, "error"); }
    finally { st.silenceBusy = false; render(); }
  };
  const doPreviewCuts = async () => {
    st.cutError = "";
    try {
      st.cutPreview = await invokeCommand("videoTimelinePreview", {
        durationMs: Number(st.silenceReport?.durationMs) || 0,
        cuts: st.cuts,
        subtitles: st.subtitleTimeline?.subtitles || [],
      });
    } catch (e) { st.cutError = String(e); toast(`预览时间轴失败：${e}`, "error"); }
    render();
  };
  const doExportCuts = async () => {
    const path = editPath();
    if (!path) return;
    st.cutBusy = true; st.cutError = ""; render();
    try {
      st.cutResult = await invokeCommand("videoCutExport", {
        path,
        cuts: st.cuts,
        subtitles: st.subtitleTimeline?.subtitles || [],
        burnSubtitles: st.burnSubtitles,
      });
      toast("本地粗剪已导出（未上传）", "success");
      void loadHistory();
    } catch (e) { st.cutError = String(e); toast(`导出粗剪失败：${e}`, "error"); }
    finally { st.cutBusy = false; render(); }
  };

  bodyEl.addEventListener("input", (e) => {
    if (e.target.id === "vtInput") {
      st.input = e.target.value;
      syncParseButton();
    }
    if (e.target.classList.contains("vt-cue-text")) {
      const i = Number(e.target.dataset.cue);
      if (st.subtitleTimeline?.subtitles?.[i]) st.subtitleTimeline.subtitles[i].text = e.target.value;
    }
    if (e.target.id === "vtNoiseDb") st.noiseDb = Number(e.target.value);
    if (e.target.id === "vtMinSilence") st.minSilenceMs = Number(e.target.value);
    if (e.target.id === "vtBurn") st.burnSubtitles = !!e.target.checked;
    if (e.target.dataset.cut !== undefined) {
      const i = Number(e.target.dataset.cut);
      const s = st.silenceReport?.silences?.[i];
      if (!s) return;
      const key = `${s.startMs}-${s.endMs}`;
      const idx = st.cuts.findIndex((c) => `${c.startMs}-${c.endMs}` === key);
      if (e.target.checked && idx < 0) st.cuts.push({ startMs: s.startMs, endMs: s.endMs });
      else if (!e.target.checked && idx >= 0) st.cuts.splice(idx, 1);
      const label = e.target.closest(".vt-silence")?.querySelector("b");
      if (label) label.textContent = e.target.checked ? "剪除" : "保留";
      e.target.closest(".vt-silence")?.classList.toggle("cut", !!e.target.checked);
      e.target.closest(".vt-silence")?.classList.toggle("keep", !e.target.checked);
    }
  });

  bodyEl.addEventListener("click", (e) => {
    const mdLink = e.target.closest(".vt-md a[href]");
    if (mdLink) {
      e.preventDefault();
      const url = mdLink.getAttribute("href") || "";
      if (/^https?:\/\//i.test(url)) invoke("open_external", { url }).catch((err) => toast(`打开链接失败：${err}`, "error"));
      return;
    }
    const btn = e.target.closest("[data-act]");
    if (!btn || btn.disabled) return;
    const act = btn.dataset.act;
    if (act === "parse") doParse();
    else if (act === "clear") {
      st.input = "";
      st.parseError = "";
      st.exportError = "";
      st.progress = null;
      st.highlightPaths = [];
      render();
    } else if (act === "toggleAdv") {
      st.showAdv = !st.showAdv;
      render();
    } else if (act === "saveKey") saveKey();
    else if (act === "clearKey") clearKey();
    else if (act === "reloadState") loadState();
    else if (act === "refreshHistory") loadHistory();
    else if (act === "openExportDir") {
      const dir = exportDir() || st.history?.dir;
      if (!dir) return;
      if (st.history && st.history.exists === false) {
        toast("默认导出目录还没有文件，导出第一个文件后会自动创建", "info");
        return;
      }
      invoke("open_path", { path: dir }).catch((err) => toast(`打开目录失败：${err}`, "error"));
    } else if (act === "openHistoryFile") {
      const file = btn.dataset.path || "";
      if (file) invoke("open_path", { path: file }).catch((err) => toast(`打开文件失败：${err}`, "error"));
    } else if (act === "viewHistoryParse") {
      openHistoryDetail(btn.dataset.path || "", "view");
    } else if (act === "parseHistoryFile") {
      openHistoryDetail(btn.dataset.path || "", "parse");
    } else if (act === "closeHistoryDetail") {
      closeHistoryDetail();
    } else if (act === "retryHistoryDetail") {
      openHistoryDetail(st.historyDetailPath, st.historyDetailMode === "parse" ? "parse" : "view");
    } else if (act === "copyReportPath") {
      const reportPath = btn.dataset.path || "";
      if (reportPath) copyCodeText(reportPath, "报告路径");
    } else if (act === "openSourceUrl") {
      const url = btn.dataset.url || "";
      if (/^https?:\/\//i.test(url)) invoke("open_external", { url }).catch((err) => toast(`打开链接失败：${err}`, "error"));
    } else if (act === "openRedfox") {
      invoke("open_external", { url: "https://redfox.hk/settings/api-keys" }).catch((err) => toast(`打开失败：${err}`, "error"));
    }
  });

  if (!st.state) loadState();
  else render();
  loadHistory();
}

// ---------- 工具库：第二个工具 · Blender 建模 + Cycles 渲染 ----------

function blenderUiState() {
  if (!BT) {
    BT = {
      state: null,
      loading: true,
      loadError: "",
      input: "",
      aspect: "9:16",
      quality: "standard",
      mode: "still",
      seconds: 2,
      fps: 12,
      device: "auto",
      rig: false,
      style: "standard",
      direct: false,
      generating: false,
      progressNotice: "",
      frame: null,
      liveDir: "",
      liveArtifacts: [],
      liveImages: {},
      liveSeq: 0,
      messages: [],
      processState: "idle",
      processMeta: "",
      processCollapsed: false,
      error: "",
      history: null,
      historyLoading: false,
      historyError: "",
      previewWork: null,
      previewImage: "",
      previewLoading: false,
      previewError: "",
      previewSeq: 0,
      highlightId: "",
      activeRender: null,
      sampleIdx: 0,
    };
  }
  return BT;
}

let btMountSeq = 0;

/** Blender 3D 渲染：Claude 生成 bpy 脚本 → 本机 Blender 建模 → Cycles 渲染 → 固定目录存作品。 */
function mountBlenderToolPage(host) {
  const st = blenderUiState();
  const session = ++btMountSeq;
  host.dataset.btSession = String(session);
  const alive = () => host.isConnected && S.toolPage === "blender" && host.dataset.btSession === String(session);
  const repaint = () => {
    const fn = st.activeRender;
    if (typeof fn === "function") fn();
  };

  const outputDirNow = () => String(st.state?.outputDir || "~/Downloads/Forge3D");
  const samples = [
    "隔窗拍下鸟群飞过雪谷的瞬间：前景是窗台上的咖啡杯和玻璃罐，窗外是雪谷里 80 栋小木屋、蜿蜒公路和一座桥，冷蓝晨雾与暖黄窗灯对比",
    "雨夜的霓虹街道，一辆复古电车缓缓驶过湿润的路面，路灯和招牌在水洼里倒映，电影感低机位",
    "低多边形风格的雪山湖泊，日出金色云海，湖边有一座亮着灯的小木屋和几只飞鸟",
    "日系夏日草坡：前景虚化绿叶，短发少女在草坡上抛起一只青苹果，背景是池塘和日式庭院；全画面统一绿色主色，只留青苹果一个高饱和跳色，暗前景亮主体逆光框景，9:16 竖屏",
  ];
  const aspects = [
    { id: "9:16", label: "竖屏 9:16" },
    { id: "16:9", label: "横屏 16:9" },
    { id: "1:1", label: "方形 1:1" },
  ];
  const qualities = [
    { id: "draft", label: "草稿" },
    { id: "standard", label: "标准" },
    { id: "high", label: "精细" },
  ];
  const modes = [
    { id: "still", label: "静帧" },
    { id: "video", label: "动画" },
  ];
  const fpsList = [12, 24, 30, 60, 120];
  const devices = [
    { id: "auto", label: "自动" },
    { id: "cpu", label: "CPU" },
    { id: "gpu", label: "GPU" },
  ];

  host.innerHTML = `
    <div class="vt-page" id="btPage">
      <div class="vt-page-head">
        <button class="toolbox-back" id="btBack" type="button" title="返回工具库">${icon("arrow-left", 14)}<span>返回工具库</span></button>
        <div class="vt-page-titles">
          <div class="vt-page-title">
            ${icon("box", 19)}<span>Blender 3D 渲染</span>
            <span class="vt-tip" tabindex="0" role="note" aria-label="使用方式">
              ${icon("info", 13)}<span class="vt-tip-label">使用方式</span>
              <span class="vt-tip-pop">
                <b>使用方式</b>
                <ol>
                  <li>在下方输入一句场景描述（主体、环境、光线、镜头），选择画幅、画质和模式；动画可设 2~60 秒、帧率 12/24/30/60/120（总帧数上限 3600），CPU/GPU 自动探测，GPU 不可用时回退 CPU。勾选「自动绑骨」会先做资产体检（碎块/面数），通过后建 15 骨人形骨架、自动权重和 8 帧循环动作；体检不过会在运行过程里说明原因。</li>
                  <li>点「生成 3D 画面」：Claude 会先设计结构化 3D 场景方案，本地再生成确定性的 Blender Python（bpy）建模脚本，由本机 Blender 在后台搭建场景并用 Cycles 渲染。生成期间右侧「运行过程」会实时显示每一步，并自动滚动到最新一条。</li>
                  <li>渲染完成后左侧直接显示作品预览，同时保存到默认目录下每次新建的子目录：render.png / render.mp4、scene.py、scene.blend、meta.json，绝不覆盖已有文件。</li>
                  <li>「作品记录」与「运行过程」左右等分展示；右侧过程面板可点「收起」向右折叠，再点竖条即可展开。</li>
                  <li>勾选「白模 vs 渲染」可生成 NINE STEAK_ 风格对比短片：前约 2.5 秒自动用灰模渲染，之后硬切成最终材质渲染；自动切到 9:16 竖屏 8 秒 24fps，提示词会按「单一主色 + 一个跳色物件、暗前景亮主体框景、只设计一个清晰事件」优化构图。</li>
                  <li>勾选「直接写 bpy（精细）」后不再走受限的 16 种基础形状 JSON 模板，而是让 Claude 直接写完整 Blender Python：可用倒角、细分、阵列、曲线、修改器、节点材质、复杂灯光；本机 Blender 执行失败会把报错回给 Claude 自动修正，最多重试 3 轮（脚本只允许 bpy/bmesh/mathutils 等安全模块）。可与「白模 vs 渲染」同时开启。</li>
                </ol>
                <span class="vt-tip-note">需要本机安装 Blender 与 Claude CLI；短动画还需要 ffmpeg。默认输出目录：${esc(outputDirNow())}。渲染使用 Cycles，设备可选自动 / CPU / GPU（GPU 不可用自动回退 CPU）。</span>
              </span>
            </span>
          </div>
        </div>
      </div>
      <div class="vt-page-body vt-stack" id="btBody"></div>
    </div>`;
  const bodyEl = host.querySelector("#btBody");
  host.querySelector("#btBack").onclick = backToToolbox;

  const fmtTime = (ms) => {
    const d = new Date(Number(ms) || 0);
    if (!Number.isFinite(d.getTime()) || !d.getTime()) return "";
    const pad = (n) => String(n).padStart(2, "0");
    return `${d.getMonth() + 1}/${d.getDate()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  };
  const kindText = (k) => (k === "video" ? "短动画" : "静帧");
  const fmtClock = (ms) => {
    const d = new Date(Number(ms) || 0);
    if (!Number.isFinite(d.getTime()) || !d.getTime()) return "";
    const pad = (n) => String(n).padStart(2, "0");
    return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  };
  const dirNow = () => String(st.history?.dir || st.state?.outputDir || "~/Downloads/Forge3D");

  const engineHtml = () => {
    if (st.loading) return `<span class="vt-chip"><span class="spinner"></span> 检查运行环境…</span>`;
    const blender = st.state?.blender || {};
    const claude = st.state?.claude || {};
    const ffmpeg = st.state?.ffmpeg || {};
    const bLabel = blender.available ? (blender.version ? esc(blender.version) : "Blender 可用") : "未检测到 Blender";
    const cLabel = claude.available ? "Claude CLI 可用" : "未检测到 Claude CLI";
    return `
      <span class="vt-chip ${blender.available ? "ok" : ""}">${icon(blender.available ? "circle-check" : "triangle-alert", 12)} ${bLabel}</span>
      <span class="vt-chip ok">${icon("sparkles", 12)} Cycles CPU</span>
      <span class="vt-chip ${claude.available ? "ok" : ""}">${icon(claude.available ? "circle-check" : "terminal", 12)} ${cLabel}</span>
      ${st.mode === "video" ? `<span class="vt-chip ${ffmpeg.available ? "ok" : ""}">${icon(ffmpeg.available ? "circle-check" : "triangle-alert", 12)} ffmpeg ${ffmpeg.available ? "可用" : "未安装"}</span>` : ""}
    </div>`;
  };

  const previewHtml = () => {
    const w = st.previewWork || {};
    const backBtn = `<button class="btn-sm" type="button" data-act="closePreview">${icon("arrow-left", 12)} 返回记录</button>`;
    let inner = "";
    if (st.previewLoading) {
      inner = `<div class="vt-history-empty"><span class="spinner"></span> 正在加载作品预览…</div>`;
    } else if (st.previewError) {
      inner = `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取作品预览失败：${esc(st.previewError)}</span><button class="btn-sm" type="button" data-act="retryPreview">重试</button></div>`;
    } else if (st.previewImage) {
      inner = `<div class="bt-preview-stage"><img class="bt-preview-img" src="${esc(st.previewImage)}" alt="${esc(w.title || "渲染作品")}" draggable="false" /></div>`;
    }
    const metaBits = [
      kindText(w.kind),
      w.style === "clay_compare" ? "白模 vs 渲染" : "",
      w.direct ? "Claude 直接 bpy" : "",
      w.aspect,
      w.width && w.height ? `${w.width}×${w.height}` : "",
      w.samples ? `${w.samples} 采样` : "",
      "Cycles CPU",
      w.kind === "video" && w.frames ? `${w.frames} 帧 @ ${w.fps}fps` : "",
      w.bytes ? fmtBytes(w.bytes) : "",
      w.elapsedMs ? `耗时 ${(w.elapsedMs / 1000).toFixed(1)}s` : "",
      w.createdAt ? fmtTime(w.createdAt) : "",
    ].filter(Boolean);
    return `
      <section class="vt-history bt-preview" id="btPreview">
        <div class="vt-history-head">
          <div class="vt-history-title">${icon("box", 15)}<span>渲染预览</span>${w.id ? `<span class="vt-history-count">${esc(w.id)}</span>` : ""}</div>
          <div class="vt-history-actions">${backBtn}</div>
        </div>
        ${inner}
        <div class="bt-preview-info">
          <div class="bt-preview-title">${esc(w.title || "未命名场景")}</div>
          ${w.prompt ? `<div class="bt-preview-prompt">${esc(w.prompt)}</div>` : ""}
          ${w.rig_note ? `<div class="bt-preview-prompt">${esc(w.rig_note)}</div>` : ""}
          <div class="vt-hint">${esc(metaBits.join(" · "))}</div>
          <div class="bt-preview-actions">
            ${w.path ? `<button class="btn btn-primary" type="button" data-act="openWork" data-path="${esc(w.path)}">${icon(w.kind === "video" ? "play" : "image", 14)} 打开${w.kind === "video" ? "视频" : "图片"}</button>` : ""}
            ${w.dir ? `<button class="btn-sm" type="button" data-act="openWorkDir" data-dir="${esc(w.dir)}">${icon("folder-open", 12)} 打开所在目录</button>` : ""}
            ${w.scriptPath ? `<button class="btn-sm" type="button" data-act="copyScriptPath" data-path="${esc(w.scriptPath)}">${icon("copy", 12)} 复制脚本路径</button>` : ""}
          </div>
        </div>
      </section>`;
  };

  const liveArtifactHtml = () => {
    const items = Array.isArray(st.liveArtifacts) ? st.liveArtifacts : [];
    const f = st.frame;
    const pct = f ? f.pct.toFixed(1) : "0.0";
    let body = "";
    if (!st.liveDir) {
      body = `<div class="vt-history-empty"><span class="spinner"></span> 正在准备生成目录…</div>`;
    } else if (!items.length) {
      body = `<div class="vt-history-empty">${icon("wand-sparkles", 22)}<span>等待 Claude 与 Blender 产出第一批文件…</span></div>`;
    } else {
      body = `<div class="bt-live-list">${items.map((a) => {
        const image = a.kind === "image" || a.kind === "frame";
        const src = image ? st.liveImages[String(a.path || "")] : "";
        return `<div class="vt-history-item bt-live-item">
          <span class="vt-history-thumb bt-history-thumb">${src ? `<img class="vt-thumb-img bt-thumb-img" src="${esc(src)}" alt="" />` : icon(a.kind === "script" ? "code" : a.kind === "blend" ? "box" : a.kind === "video" ? "play" : "file-text", 16)}</span>
          <span class="vt-history-main">
            <span class="vt-history-name" title="${esc(a.path || "")}">${esc(a.label || a.name || "产物")}</span>
            <span class="vt-history-meta">${esc(fmtBytes(Number(a.bytes) || 0))}${a.modifiedAt ? ` · ${esc(fmtClock(a.modifiedAt))}` : ""}</span>
          </span>
          ${image ? `<button class="btn-sm" type="button" data-act="btOpenLiveImage" data-path="${esc(a.path || "")}" title="查看大图">${icon("eye", 12)}</button>` : ""}
        </div>`;
      }).join("")}</div>`;
    }
    return `
      <section class="vt-history bt-live" id="btLiveArtifacts">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("folder-open", 15)}<span>实时产物库</span>${f ? `<span class="vt-history-count">帧 ${f.frame}/${f.total} · ${pct}%</span>` : ""}</div>
          </div>
          <div class="vt-history-actions"><span class="vt-chip"><span class="spinner"></span> 生成中</span></div>
        </div>
        <div class="bt-live-progress"><div class="vt-progress-bar"><span style="width:${esc(pct)}%"></span></div><div class="vt-progress-text">${f ? `已用 ${f.elapsed.toFixed(0)}s · 预计剩余 ${f.remain.toFixed(0)}s` : "等待渲染开始…"}</div></div>
        ${body}
        <div class="vt-hint">这里展示本次生成的临时产物：Claude 写出的场景脚本、Blender 工程与逐步落盘的渲染帧。结束后会回到作品记录，成品另存到 ${esc(dirNow())}。</div>
      </section>`;
  };

  const historyHtml = () => {
    if (st.generating) return liveArtifactHtml();
    if (st.previewWork || st.previewLoading) return previewHtml();
    const h = st.history;
    const works = h?.works || [];
    const total = works.reduce((s, w) => s + (Number(w.bytes) || 0), 0);
    let body = "";
    if (st.historyLoading && !h) {
      body = `<div class="vt-history-empty"><span class="spinner"></span> 正在扫描 3D 作品目录…</div>`;
    } else if (st.historyError) {
      body = `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取作品记录失败：${esc(st.historyError)}</span><button class="btn-sm" type="button" data-act="refreshHistory">重试</button></div>`;
    } else if (works.length) {
      body = `<div class="bt-history-list">${works
        .map((w) => {
          const highlighted = st.highlightId && (w.id === st.highlightId || w.path === st.highlightId);
          const thumb = String(w.thumbPath || w.path || "");
          return `<div class="vt-history-item${highlighted ? " highlight" : ""}" data-work-id="${esc(w.id || "")}">
            <span class="vt-history-thumb bt-history-thumb">
              <span class="vt-history-ico">${icon(w.kind === "video" ? "play" : "image", 16)}</span>
              ${thumb ? `<img class="vt-thumb-img bt-thumb-img" data-bt-thumb-path="${esc(thumb)}" alt="" draggable="false" />` : ""}
            </span>
            <span class="vt-history-main">
              <span class="vt-history-name" title="${esc(w.prompt || w.title || "")}">${esc(w.title || "未命名场景")}</span>
              <span class="vt-history-meta">${esc(kindText(w.kind))}${w.style === "clay_compare" ? " · 白模 vs 渲染" : ""}${w.direct ? " · 直接 bpy" : ""} · ${esc(w.aspect || "")} · ${w.width || 0}×${w.height || 0} · ${w.samples || 0} 采样 · ${esc(fmtBytes(w.bytes || 0))}${w.createdAt ? ` · ${esc(fmtTime(w.createdAt))}` : ""}</span>
              <span class="vt-history-sub">
                <span class="vt-history-state parsed">${icon("circle-check", 10)} Cycles</span>
                <span class="vt-history-mini-title">${esc(
                  [w.elapsedMs ? `耗时 ${(w.elapsedMs / 1000).toFixed(1)}s` : "", w.kind === "video" ? `${w.frames} 帧 @ ${w.fps}fps` : ""]
                    .filter(Boolean)
                    .join(" · ")
                )}</span>
              </span>
            </span>
            <span class="vt-history-item-actions">
              <button class="btn-sm" type="button" data-act="openWork" data-path="${esc(w.path || "")}" title="用系统默认程序打开">${icon(w.kind === "video" ? "play" : "image", 12)} 打开</button>
              <button class="btn-sm accent" type="button" data-act="previewWork" data-id="${esc(w.id || "")}" title="查看渲染作品">${icon("eye", 12)} 查看</button>
            </span>
          </div>`;
        })
        .join("")}</div>`;
    } else {
      body = `<div class="vt-history-empty bt-empty">
        <span>${h && h.exists === false ? "默认输出目录还没有创建。在下方描述一个场景，生成第一件 3D 作品。" : "还没有 3D 作品。在下方描述一个场景，Claude 会设计场景方案并用 Cycles 渲染出来。"}</span>
        <span class="bt-samples">${samples
          .map((s, i) => `<button class="btn-sm" type="button" data-act="useSample" data-sample="${i}" title="${esc(s)}">${icon("sparkles", 11)} 示例 ${i + 1}</button>`)
          .join("")}</span>
      </div>`;
    }
    return `
      <section class="vt-history" id="btHistory">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("history", 15)}<span>作品记录</span>${works.length ? `<span class="vt-history-count">${works.length}${works.length >= 300 ? "+" : ""} 件 · ${esc(fmtBytes(total))}</span>` : ""}</div>
            <button class="btn-sm" type="button" data-act="openOutputDir" title="打开输出目录：${esc(dirNow())}">${icon("folder-open", 12)} 打开目录</button>
          </div>
          <div class="vt-history-actions">
            <button class="btn-sm" type="button" data-act="refreshHistory" ${st.historyLoading || st.generating ? "disabled" : ""} title="重新扫描 3D 输出目录">${st.historyLoading ? '<span class="spinner"></span> 扫描中' : `${icon("refresh-cw", 13)} 刷新`}</button>
          </div>
        </div>
        ${body}
        <div class="vt-hint">作品通过扫描默认输出目录得到，不删除文件；每件作品包含渲染图 / 视频、场景脚本 scene.py、工程文件 scene.blend 和 meta.json，同名时自动另建子目录。</div>
      </section>`;
  };

  const processHtml = () => {
    const msgs = Array.isArray(st.messages) ? st.messages : [];
    const running = st.processState === "running";
    if (st.processCollapsed) {
      return `
        <aside class="vt-history bt-process-panel collapsed" id="btProcessPanel" aria-label="运行过程（已收起）">
          <button class="bt-process-expand" type="button" data-act="toggleProcess" title="展开运行过程" aria-label="展开运行过程">
            ${running ? '<span class="spinner"></span>' : icon("panel-right-open", 15)}
            <span class="bt-process-rail-label">运行过程</span>
          </button>
        </aside>`;
    }
    const badge = running
      ? `<span class="vt-chip"><span class="spinner"></span> 运行中</span>`
      : st.processState === "done"
        ? `<span class="vt-chip ok">${icon("circle-check", 12)} 已完成</span>`
        : st.processState === "error"
          ? `<span class="vt-chip">${icon("triangle-alert", 12)} 已结束</span>`
          : "";
    const rows = msgs.length
      ? msgs
          .map((m, i) => {
            const cur = running && i === msgs.length - 1;
            const failed = st.processState === "error" && i === msgs.length - 1;
            const ico = cur ? '<span class="spinner"></span>' : failed ? icon("triangle-alert", 13) : icon("circle-check", 13);
            const cls = cur ? "active" : failed ? "error" : "done";
            return `<div class="bt-process-line ${cls}">
              <span class="bt-process-ico">${ico}</span>
              <span class="bt-process-time">${esc(fmtClock(m.at))}</span>
              <span class="bt-process-msg">${esc(String(m.text || ""))}</span>
            </div>`;
          })
          .join("")
      : `<div class="bt-process-empty">${
          st.processState === "idle"
            ? "还没有运行记录。点击下方「生成 3D 画面」后，这里会实时显示 Claude 设计场景、Blender 建模、Cycles 渲染、编码和保存的具体过程，并自动滚动到最新一条。"
            : "正在等待运行过程…"
        }</div>`;
    return `
      <aside class="vt-history bt-process-panel" id="btProcessPanel">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("scroll-text", 15)}<span>运行过程</span>${st.processMeta ? `<span class="vt-history-count">${esc(st.processMeta)}</span>` : ""}</div>
          </div>
          <div class="vt-history-actions">
            ${badge}
            <button class="btn-sm" type="button" data-act="toggleProcess" title="向右收起运行过程">收起 ${icon("panel-right-close", 12)}</button>
          </div>
        </div>
        <div class="bt-process-log" id="btProcessLog" role="log" aria-live="polite">${rows}</div>
        <div class="vt-hint">生成过程中会实时显示每一步的进度并自动滚动到最新一条；点右上角「收起」可把本面板向右折叠。</div>
      </aside>`;
  };

  const progressHtml = () => {
    const msgs = Array.isArray(st.messages) && st.messages.length ? st.messages : [];
    const pct = st.frame ? Math.max(2, Math.min(100, st.frame.pct)) : Math.min(92, 10 + msgs.length * 14);
    const latest = st.progressNotice || (msgs.length ? String(msgs[msgs.length - 1].text || "") : "正在准备…");
    return `
      <div class="bt-progress">
        <div class="vt-progress-bar"><span style="width:${pct}%"></span></div>
        <div class="vt-progress-text" title="${esc(latest)}">${esc(latest)}</div>
      </div>`;
  };

  const segHtml = (act, current, list, disabled) =>
    list
      .map(
        (it) =>
          `<button class="bt-seg-btn ${it.id === current ? "on" : ""}" type="button" data-act="${act}" data-val="${esc(it.id)}" ${disabled ? "disabled" : ""} aria-pressed="${it.id === current ? "true" : "false"}">${esc(it.label)}</button>`
      )
      .join("");

  const scrollProcessEnd = () => {
    const logEl = document.querySelector("#btProcessLog");
    if (logEl) logEl.scrollTop = logEl.scrollHeight;
  };

  const render = () => {
    if (!alive()) return;
    const locked = st.generating;
    const showProcess = st.generating || st.processState === "error";
    const blenderOk = !!st.state?.blender?.available;
    const claudeOk = !!st.state?.claude?.available;
    const ffmpegOk = !!st.state?.ffmpeg?.available;
    const canGenerate = !st.loading && !st.generating && blenderOk && claudeOk && (st.mode !== "video" || ffmpegOk) && !!st.input.trim();
    bodyEl.innerHTML = `
      <div class="vt-top ${showProcess ? "bt-split" : ""} ${showProcess && st.processCollapsed ? "process-collapsed" : ""}" id="btSplit">
        <div class="bt-split-main">${historyHtml()}</div>
        ${showProcess ? processHtml() : ""}
      </div>
      <section class="vt-dock bt-dock" id="btDock">
        <div class="vt-dock-head">
          <div class="vt-dock-title">${icon("box", 14)}<span>3D 场景描述</span></div>
          <div class="vt-engines">${engineHtml()}</div>
          <span class="vt-actions-spacer"></span>
          <span class="vt-method-tag" title="Claude 设计 3D 场景方案，本地生成 bpy 脚本并由 Blender + Cycles 渲染">${icon("sparkles", 12)} Blender + Cycles</span>
        </div>
        <div class="vt-dock-body">
          ${
            st.loadError
              ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取运行环境失败：${esc(st.loadError)}</span><button class="btn-sm" type="button" data-act="reloadState">重试</button></div>`
              : ""
          }
          ${
            !st.loading && (!blenderOk || !claudeOk)
              ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${
                  !blenderOk
                    ? "未检测到 Blender。请先安装 Blender 桌面版（macOS 装到「应用程序」/Applications），装好后点刷新或重新打开本页。"
                    : "未检测到 Claude CLI。3D 场景方案由 Claude 设计，请先安装并登录 Claude Code。"
                }</span><button class="btn-sm" type="button" data-act="reloadState">重新检测</button></div>`
              : ""
          }
          ${
            !st.loading && st.mode === "video" && !ffmpegOk
              ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>短动画需要 ffmpeg 编码 MP4，请先安装 ffmpeg 或切换为「静帧」。</span></div>`
              : ""
          }
          <div class="vt-dock-input">
            <textarea id="btInput" class="vt-textarea bt-textarea" rows="3" ${locked ? "disabled" : ""} placeholder="描述你想生成的 3D 场景：主体、环境、光线、镜头……例如：隔窗拍下鸟群飞过雪谷的瞬间，前景窗台有咖啡杯和玻璃罐，窗外是雪谷小镇的暖黄窗灯">${esc(st.input)}</textarea>
            <div class="bt-options">
              <div class="bt-option-group"><span class="bt-option-label">画幅</span><div class="bt-seg">${segHtml("setAspect", st.aspect, aspects, locked)}</div></div>
              <div class="bt-option-group"><span class="bt-option-label">画质</span><div class="bt-seg">${segHtml("setQuality", st.quality, qualities, locked)}</div></div>
              <div class="bt-option-group"><span class="bt-option-label">模式</span><div class="bt-seg">${segHtml("setMode", st.mode, modes, locked)}</div></div>
              ${st.mode === "video" ? `<div class="bt-option-group"><span class="bt-option-label">时长</span><div class="bt-seg">${segHtml("setSeconds", String(st.seconds), [2, 5, 8, 10, 30, 60].map((n) => ({ id: String(n), label: `${n}s` })), locked)}</div></div>
              <div class="bt-option-group"><span class="bt-option-label">帧率</span><div class="bt-seg">${segHtml("setFps", String(st.fps), fpsList.map((n) => ({ id: String(n), label: `${n}fps` })), locked)}</div></div>` : ""}
              <div class="bt-option-group"><span class="bt-option-label">设备</span><div class="bt-seg">${segHtml("setDevice", st.device, devices, locked)}</div></div>
              <label class="bt-option-group bt-rig-toggle" title="先做资产体检（碎块 / 面数），通过后自动建 15 骨人形骨架并生成 8 帧循环动作">
                <input type="checkbox" id="btRig" ${st.rig ? "checked" : ""} ${locked ? "disabled" : ""} /><span class="bt-option-label">自动绑骨</span>
              </label>
              <label class="bt-option-group bt-clay-toggle" title="NINE STEAK_ 风格「白模 vs 渲染」对比短片：前约 2.5 秒灰模、之后硬切成片；勾选后自动切到 9:16 竖屏 8 秒 24fps">
                <input type="checkbox" id="btClay" ${st.style === "clay_compare" ? "checked" : ""} ${locked ? "disabled" : ""} /><span class="bt-option-label">白模 vs 渲染</span>
              </label>
              <label class="bt-option-group bt-direct-toggle" title="精细建模：让 Claude 直接编写完整 Blender Python（bpy）脚本（倒角/修改器/曲线/节点材质/灯光等），再由本机 Blender 执行并自动重试修正；比结构化场景更精细但更慢">
                <input type="checkbox" id="btDirect" ${st.direct ? "checked" : ""} ${locked ? "disabled" : ""} /><span class="bt-option-label">直接写 bpy（精细）</span>
              </label>
            </div>
            <div class="vt-actions vt-dock-actions">
              <button class="btn btn-primary" type="button" data-act="generate" id="btGenerateBtn" ${canGenerate ? "" : "disabled"}>${
                st.generating ? `<span class="spinner"></span> 生成中…` : `${icon("wand-sparkles", 14)} 生成 3D 画面`
              }</button>
              <button class="btn-sm" type="button" data-act="useSampleNext" ${locked ? "disabled" : ""} title="填入一条示例场景描述">${icon("sparkles", 13)} 试试示例</button>
              <button class="btn-sm" type="button" data-act="clear" ${locked ? "disabled" : ""}>清空</button>
              <span class="vt-actions-spacer"></span>
              <span class="vt-hint bt-short-hint">${st.direct ? "直接 bpy · " : ""}${st.mode === "video" ? `${st.style === "clay_compare" ? "白模 2.5s → 渲染 · " : ""}${st.seconds}s · ${Math.min(Math.round(st.seconds * st.fps), 3600)} 帧 @ ${st.fps}fps` : "静态渲染"}</span>
            </div>
          </div>
          ${st.error ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${esc(st.error)}</span></div>` : ""}
          ${locked ? progressHtml() : ""}
        </div>
      </section>`;
    observeThumbs();
    if (st.processState === "running" && !st.processCollapsed) requestAnimationFrame(scrollProcessEnd);
  };
  st.activeRender = render;

  // ---- 作品缩略图：懒加载 + 并发受限 + 内存缓存 ----
  const thumbCache = new Map();
  const thumbFailed = new Set();
  const thumbQueue = [];
  let thumbActive = 0;
  let thumbObserver = null;

  const applyThumb = (img, url) => {
    if (!img || !url) return;
    img.onload = () => img.classList.add("ready");
    img.onerror = () => img.removeAttribute("src");
    img.src = url;
    if (img.complete && img.naturalWidth > 0) img.classList.add("ready");
  };

  const runThumbQueue = () => {
    while (thumbActive < 2 && thumbQueue.length) {
      const job = thumbQueue.shift();
      if (!job) continue;
      const { img, path } = job;
      if (!img.isConnected) continue;
      if (thumbCache.has(path)) { applyThumb(img, thumbCache.get(path)); continue; }
      if (thumbFailed.has(path)) continue;
      thumbActive++;
      invoke("blender_thumbnail", { path })
        .then((url) => {
          if (typeof url === "string" && url.startsWith("data:image/")) thumbCache.set(path, url);
          else thumbFailed.add(path);
        })
        .catch(() => { thumbFailed.add(path); })
        .finally(() => {
          thumbActive--;
          if (alive() && img.isConnected) {
            const cached = thumbCache.get(path);
            if (cached) applyThumb(img, cached);
          }
          runThumbQueue();
        });
    }
  };

  const observeThumbs = () => {
    if (thumbObserver) {
      thumbObserver.disconnect();
      thumbObserver = null;
    }
    const imgs = Array.from(bodyEl.querySelectorAll(".bt-thumb-img[data-bt-thumb-path]"));
    if (!imgs.length) return;
    const enqueue = (img) => {
      if (!img || img.dataset.thumbQueued) return;
      const path = img.dataset.btThumbPath || "";
      if (!path) return;
      img.dataset.thumbQueued = "1";
      if (thumbCache.has(path)) { applyThumb(img, thumbCache.get(path)); return; }
      if (thumbFailed.has(path)) return;
      thumbQueue.push({ img, path });
      runThumbQueue();
    };
    if (typeof IntersectionObserver === "function") {
      const listEl = bodyEl.querySelector(".bt-history-list");
      thumbObserver = new IntersectionObserver((entries) => {
        for (const en of entries) {
          if (!en.isIntersecting) continue;
          if (thumbObserver) thumbObserver.unobserve(en.target);
          enqueue(en.target);
        }
      }, { root: listEl || null, rootMargin: "80px" });
      for (const img of imgs) {
        const path = img.dataset.btThumbPath || "";
        if (thumbCache.has(path)) { applyThumb(img, thumbCache.get(path)); continue; }
        if (thumbFailed.has(path)) continue;
        thumbObserver.observe(img);
      }
    } else {
      imgs.forEach(enqueue);
    }
  };

  const loadState = async () => {
    st.loading = true;
    st.loadError = "";
    repaint();
    try {
      st.state = await invoke("blender_tool_state");
    } catch (e) {
      st.loadError = String(e);
    } finally {
      st.loading = false;
      repaint();
    }
  };

  const scrollHighlight = () => {
    if (!alive()) return;
    const first = bodyEl.querySelector(".vt-history-item.highlight");
    if (first) first.scrollIntoView({ block: "nearest" });
  };

  const loadHistory = async () => {
    st.historyLoading = true;
    st.historyError = "";
    repaint();
    try {
      st.history = await invoke("blender_history");
    } catch (e) {
      st.historyError = String(e);
    } finally {
      st.historyLoading = false;
      repaint();
      if (st.highlightId) requestAnimationFrame(scrollHighlight);
    }
  };

  const openPreview = async (work) => {
    if (!work) return;
    const seq = (st.previewSeq || 0) + 1;
    st.previewSeq = seq;
    st.previewWork = work;
    st.previewImage = "";
    st.previewError = "";
    st.previewLoading = true;
    render();
    try {
      const img = await invoke("blender_preview", { path: work.thumbPath || work.path });
      if (st.previewSeq !== seq || st.previewWork?.id !== work.id) return;
      st.previewImage = String(img || "");
      if (!st.previewImage) throw new Error("后端没有返回预览图片");
    } catch (e) {
      if (st.previewSeq !== seq || st.previewWork?.id !== work.id) return;
      st.previewError = String(e);
    } finally {
      if (st.previewSeq !== seq || st.previewWork?.id !== work.id) return;
      st.previewLoading = false;
      repaint();
    }
  };

  const closePreview = () => {
    st.previewSeq = (st.previewSeq || 0) + 1;
    st.previewWork = null;
    st.previewImage = "";
    st.previewError = "";
    st.previewLoading = false;
    render();
  };

  const useSample = (idx) => {
    const i = Number.isInteger(idx) ? ((idx % samples.length) + samples.length) % samples.length : (st.sampleIdx || 0) % samples.length;
    const next = Number.isInteger(idx) ? i : (st.sampleIdx || 0) % samples.length;
    st.input = samples[next];
    st.sampleIdx = (next + 1) % samples.length;
    st.error = "";
    render();
    const ta = bodyEl.querySelector("#btInput");
    if (ta) ta.focus();
  };

  const openImageModal = (src, title) => {
    document.querySelector(".bt-live-image-overlay")?.remove();
    const overlay = document.createElement("div");
    overlay.className = "overlay bt-live-image-overlay";
    overlay.innerHTML = `<div class="modal bt-live-image-modal">
      <div class="modal-head"><h3>${esc(title || "产物预览")}</h3><button type="button" class="btn-sm" data-close>${icon("x", 14)} 关闭</button></div>
      <div class="bt-live-image-stage"><img src="${esc(src)}" alt="" /></div>
    </div>`;
    document.body.appendChild(overlay);
    const close = () => overlay.remove();
    overlay.addEventListener("click", (ev) => { if (ev.target === overlay || ev.target.closest("[data-close]")) close(); });
    document.addEventListener("keydown", function onEsc(ev) {
      if (ev.key !== "Escape") return;
      close();
      document.removeEventListener("keydown", onEsc);
    });
  };

  const pollLiveArtifacts = async (seq) => {
    if (!st.generating || seq !== st.liveSeq || !st.liveDir) return;
    try {
      const data = await invoke("blender_live_artifacts", { dir: st.liveDir });
      if (seq !== st.liveSeq || !st.generating) return;
      st.liveArtifacts = Array.isArray(data?.items) ? data.items : [];
      const images = st.liveArtifacts.filter((a) => (a.kind === "frame" || a.kind === "image") && a.path);
      for (const a of images.slice(-8)) {
        const key = String(a.path);
        if (st.liveImages[key]) continue;
        try {
          const url = await invoke("blender_live_image", { path: a.path });
          if (seq === st.liveSeq && url) st.liveImages[key] = url;
        } catch (_) { /* 帧可能正在写入，下一轮再试 */ }
      }
      if (seq === st.liveSeq) repaint();
    } catch (_) { /* 目录可能被清理，下一轮再试 */ }
    if (seq === st.liveSeq && st.generating) {
      setTimeout(() => pollLiveArtifacts(seq), 1500);
    }
  };

  const doGenerate = async () => {
    const prompt = st.input.trim();
    if (!prompt || st.generating) return;
    if (!st.state?.blender?.available) {
      toast("未检测到 Blender，无法生成 3D 画面", "error");
      return;
    }
    if (!st.state?.claude?.available) {
      toast("未检测到 Claude CLI，无法生成场景脚本", "error");
      return;
    }
    st.generating = true;
    st.error = "";
    st.highlightId = "";
    st.previewSeq = (st.previewSeq || 0) + 1;
    st.previewWork = null;
    st.previewImage = "";
    st.previewError = "";
    st.previewLoading = false;
    const aspectLabel = aspects.find((a) => a.id === st.aspect)?.label || st.aspect;
    const qualityLabel = qualities.find((q) => q.id === st.quality)?.label || st.quality;
    st.processMeta = `${aspectLabel} · ${qualityLabel} · ${st.mode === "video" ? "短动画 2s" : "静帧"}`;
    st.processState = "running";
    st.processCollapsed = false;
    st.messages = [{ text: "正在准备生成任务…", at: Date.now() }];
    st.progressNotice = "正在准备生成任务…";
    st.frame = null;
    st.liveDir = "";
    st.liveArtifacts = [];
    st.liveImages = {};
    st.liveSeq++;
    render();
    const channel = new Channel();
    const pushProcess = (msg) => {
      st.progressNotice = msg;
      const last = st.messages[st.messages.length - 1];
      if (!last || last.text !== msg) st.messages.push({ text: msg, at: Date.now() });
      if (st.messages.length > 200) st.messages.shift();
      reportTaskProgress("blender", msg, st.frame?.pct ?? null);
      repaint();
      requestAnimationFrame(scrollProcessEnd);
    };
    channel.onmessage = (e) => {
      if (!e) return;
      if (e.type === "frame") {
        const frame = Math.max(0, Number(e.frame) || 0);
        const total = Math.max(1, Number(e.total) || 1);
        const elapsed = Math.max(0, Number(e.elapsedSecs) || 0);
        const pct = Math.max(0, Math.min(100, Number(e.percent) || 0));
        const remain = pct > 0 ? Math.max(0, elapsed * (100 - pct) / pct) : 0;
        st.frame = { frame, total, elapsed, pct, remain };
        pushProcess(`渲染帧 ${frame}/${total} · ${pct.toFixed(1)}% · 已用 ${elapsed.toFixed(0)}s · 预计剩余 ${remain.toFixed(0)}s`);
        return;
      }
      if (e.type === "started" && e.dir) {
        st.liveDir = String(e.dir);
        st.liveArtifacts = [];
        st.liveImages = {};
        st.liveSeq++;
        pollLiveArtifacts(st.liveSeq);
        pushProcess("生成目录已就绪，正在收集实时产物…");
        return;
      }
      if (e.type === "notice" && e.message) pushProcess(String(e.message));
    };
    let work = null;
    try {
      work = await invoke("blender_generate", {
        prompt,
        aspect: st.aspect,
        quality: st.quality,
        mode: st.mode,
        seconds: st.seconds,
        fps: st.fps,
        device: st.device,
        rig: st.rig,
        style: st.style,
        direct: st.direct,
        channel,
      });
      st.highlightId = work?.id || "";
    } catch (e) {
      st.error = String(e);
      const msg = `生成失败：${String(e).split("\n")[0]}`;
      const last = st.messages[st.messages.length - 1];
      if (!last || last.text !== msg) st.messages.push({ text: msg, at: Date.now() });
      toast(`生成失败：${String(e).split("\n")[0]}`, "error");
      notifyDone("Blender 3D 渲染失败", msg);
    } finally {
      st.generating = false;
      st.processState = st.error ? "error" : "done";
      st.progressNotice = "";
      st.liveDir = "";
      st.liveSeq++;
      repaint();
      requestAnimationFrame(scrollProcessEnd);
    }
    if (work) {
      st.input = "";
      toast("3D 作品已渲染完成", "success");
      notifyDone("Blender 3D 渲染完成", `${work.title || "3D 作品"} 已渲染完成，可以查看预览了`);
      await loadHistory();
      openPreview(work);
    }
  };
  st.retryFn = () => {
    if (String(st.input || "").trim() && !st.generating) doGenerate();
  };

  bodyEl.addEventListener("input", (e) => {
    if (e.target.id === "btInput") {
      st.input = e.target.value;
      const btn = bodyEl.querySelector("#btGenerateBtn");
      if (btn) {
        const blenderOk = !!st.state?.blender?.available;
        const claudeOk = !!st.state?.claude?.available;
        const ffmpegOk = !!st.state?.ffmpeg?.available;
        btn.disabled = !(blenderOk && claudeOk && (st.mode !== "video" || ffmpegOk) && !!st.input.trim());
      }
    }
  });

  bodyEl.addEventListener("change", (e) => {
    if (e.target.id === "btRig") st.rig = !!e.target.checked;
    else if (e.target.id === "btDirect") {
      st.direct = !!e.target.checked;
      st.error = "";
      render();
    } else if (e.target.id === "btClay") {
      st.style = e.target.checked ? "clay_compare" : "standard";
      if (st.style === "clay_compare") {
        st.mode = "video";
        st.seconds = 8;
        st.fps = 24;
        st.aspect = "9:16";
      }
      st.error = "";
      render();
    }
  });

  bodyEl.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-act]");
    if (!btn || btn.disabled) return;
    const act = btn.dataset.act;
    if (act === "generate") doGenerate();
    else if (act === "clear") {
      st.input = "";
      st.error = "";
      render();
    } else if (act === "useSample" || act === "useSampleNext") {
      useSample(act === "useSample" ? Number(btn.dataset.sample) : undefined);
    } else if (act === "setAspect") {
      st.aspect = btn.dataset.val || "9:16";
      render();
    } else if (act === "setQuality") {
      st.quality = btn.dataset.val || "standard";
      render();
    } else if (act === "setMode") {
      st.mode = btn.dataset.val === "video" ? "video" : "still";
      if (st.mode !== "video") st.style = "standard";
      render();
    } else if (act === "setSeconds") {
      st.seconds = Math.max(2, Math.min(60, Number(btn.dataset.val) || 2));
      render();
    } else if (act === "setFps") {
      st.fps = Number(btn.dataset.val) || 12;
      render();
    } else if (act === "setDevice") {
      st.device = ["auto", "cpu", "gpu"].includes(btn.dataset.val) ? btn.dataset.val : "auto";
      render();
    } else if (act === "reloadState") {
      loadState();
      loadHistory();
    } else if (act === "refreshHistory") {
      loadHistory();
    } else if (act === "openOutputDir") {
      const dir = dirNow();
      if (!dir) return;
      if (st.history && st.history.exists === false) {
        toast("输出目录还没有作品，生成第一件作品后会自动创建", "info");
        return;
      }
      invoke("open_path", { path: dir }).catch((err) => toast(`打开目录失败：${err}`, "error"));
    } else if (act === "openWork") {
      const file = btn.dataset.path || "";
      if (file) invoke("open_path", { path: file }).catch((err) => toast(`打开文件失败：${err}`, "error"));
    } else if (act === "openWorkDir") {
      const dir = btn.dataset.dir || "";
      if (dir) invoke("open_path", { path: dir }).catch((err) => toast(`打开目录失败：${err}`, "error"));
    } else if (act === "copyScriptPath") {
      const file = btn.dataset.path || "";
      if (file) copyCodeText(file, "脚本路径");
    } else if (act === "previewWork") {
      const id = btn.dataset.id || "";
      const works = st.history?.works || [];
      const w = works.find((x) => x.id === id) || (st.previewWork?.id === id ? st.previewWork : null);
      if (w) openPreview(w);
    } else if (act === "closePreview") {
      closePreview();
    } else if (act === "retryPreview") {
      if (st.previewWork) openPreview(st.previewWork);
    } else if (act === "toggleProcess") {
      st.processCollapsed = !st.processCollapsed;
      render();
      if (!st.processCollapsed) requestAnimationFrame(scrollProcessEnd);
    } else if (act === "btOpenLiveImage") {
      const path = btn.dataset.path || "";
      const src = st.liveImages[path];
      if (src) openImageModal(src, "产物预览 · " + (path.split(/[\\/]/).pop() || "帧"));
    }
  });

  if (!st.state) loadState();
  else render();
  loadHistory();
}

// ---------- 工具库：第三个工具 · UP 主作品解析 ----------

function creatorUiState() {
  if (!CT) {
    CT = {
      state: null,
      loading: true,
      loadError: "",
      input: "",
      analyzing: false,
      notices: [],
      processMessages: [],
      processState: "idle",
      processMeta: "",
      processCollapsed: false,
      error: "",
      history: null,
      historyLoading: false,
      historyError: "",
      report: null,
      reportLoading: false,
      reportError: "",
      seq: 0,
      activeRender: null,
      subtitlePath: "",
      subtitleTimeline: null,
      subtitleBusy: false,
      subtitleError: "",
      silenceReport: null,
      silenceBusy: false,
      silenceError: "",
      noiseDb: -35,
      minSilenceMs: 500,
      cuts: [],
      cutPreview: null,
      cutBusy: false,
      cutError: "",
      cutResult: null,
      burnSubtitles: true,
    };
  }
  return CT;
}

let ctMountSeq = 0;

/** 抖音扫码登录：二维码由 douyin-ingest 打开的有头浏览器/抖音页面展示。
 *  没装 CLI 时可在弹窗内点「一键安装环境」，Forge 直接执行 pip 安装与 setup 并实时回显日志。 */
function openCreatorLoginModal({ onDone, onCliChange, cli: initialCli, profileUrl } = {}) {
  document.querySelector(".ct-login-overlay")?.remove();
  let cli = initialCli || null;
  let installing = false;
  let installError = "";
  const overlay = document.createElement("div");
  overlay.className = "overlay ct-login-overlay";
  overlay.innerHTML = `
    <div class="modal" style="width:500px">
      <div class="modal-head">
        <h2>抖音扫码登录</h2>
        <button class="icon-btn" type="button" data-close>${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="ct-login-steps">
          <div><b>1.</b> 点下面的「打开扫码窗口」，Forge 会调用本机 douyin-ingest 打开浏览器。</div>
          <div><b>2.</b> 在打开的抖音页面里用手机抖音扫码登录。二维码由抖音页面生成，Forge 不保存 Cookie 或令牌。</div>
          <div><b>3.</b> 登录成功后回到这里点「我已登录，继续」，Forge 会重新读取创作者主页。</div>
        </div>
        <div class="ct-login-status">
          <div id="ctLoginStatus">检查本机环境…</div>
          <div class="ct-login-install" id="ctLoginInstall" hidden>
            <button class="btn-sm primary" type="button" data-install>${icon("download", 12)} <span data-install-label>一键安装环境</span></button>
            <span class="ct-login-install-hint">由 Forge 自动执行 pip 安装 douyin-ingest v0.3.0 并初始化运行目录（需要 Python 3.12+ 和 git）</span>
          </div>
        </div>
        <pre class="install-log" id="ctLoginLog" hidden></pre>
      </div>
      <div class="modal-foot">
        <button class="btn" type="button" data-open>${icon("external-link", 13)} 打开扫码窗口</button>
        <button class="btn btn-primary" type="button" data-done>${icon("circle-check", 13)} 我已登录，继续</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);

  const statusEl = overlay.querySelector("#ctLoginStatus");
  const installRow = overlay.querySelector("#ctLoginInstall");
  const installBtn = overlay.querySelector("[data-install]");
  const installLabel = overlay.querySelector("[data-install-label]");
  const logEl = overlay.querySelector("#ctLoginLog");
  const openBtn = overlay.querySelector("[data-open]");
  const doneBtn = overlay.querySelector("[data-done]");
  const close = () => overlay.remove();
  const installed = () => !!(cli && (cli.cli || cli.available));
  const appendLog = (text) => {
    logEl.hidden = false;
    logEl.textContent += `${text}\n`;
    logEl.scrollTop = logEl.scrollHeight;
    const lines = logEl.textContent.split("\n");
    if (lines.length > 400) logEl.textContent = lines.slice(-300).join("\n");
  };
  const sync = () => {
    if (!cli) {
      statusEl.textContent = "检查本机环境…";
      openBtn.disabled = true;
      return;
    }
    if (!cli.available) {
      statusEl.textContent = installError || (cli.cli
        ? `${cli.message || "未找到 douyin-doctor"}，点「修复环境」重新安装或更新。`
        : "还没有安装 douyin-ingest CLI。点「一键安装环境」，Forge 会在本机自动执行安装与初始化命令。");
      installRow.hidden = false;
      installLabel.textContent = cli.cli ? "修复环境" : "一键安装环境";
    } else {
      statusEl.textContent = cli.loggedIn
        ? (cli.message || "已登录，主页作品列表可用")
        : (cli.message || "已安装 douyin-ingest。点「打开扫码窗口」开始登录。");
      installRow.hidden = true;
    }
    openBtn.disabled = installing || !installed();
    doneBtn.disabled = installing;
    importBtnBusy();
  };
  const importBtnBusy = () => {
    installBtn.disabled = installing;
    installLabel.textContent = installing
      ? "安装中…"
      : (cli && cli.cli && !cli.available ? "修复环境" : "一键安装环境");
  };

  if (!cli) {
    invoke("creator_tool_state")
      .then((s) => {
        cli = s?.douyinCli || { cli: false, available: false, loggedIn: false, message: "未安装 douyin-ingest CLI" };
        if (typeof onCliChange === "function") onCliChange(cli);
      })
      .catch(() => {
        cli = { cli: false, available: false, loggedIn: false, message: "读取环境状态失败" };
      })
      .finally(sync);
  } else {
    sync();
  }

  overlay.addEventListener("click", (ev) => {
    if (ev.target === overlay || ev.target.closest("[data-close]")) close();
  });

  installBtn.addEventListener("click", async () => {
    if (installing) return;
    installing = true;
    installError = "";
    statusEl.textContent = "正在安装 douyin-ingest 环境，首次会下载依赖和 Chromium，请稍候…";
    logEl.hidden = false;
    logEl.textContent = "";
    sync();
    const channel = new Channel();
    channel.onmessage = (e) => {
      if (e?.type === "notice") appendLog(e.message || "");
    };
    try {
      const next = await invoke("creator_douyin_install", { channel });
      cli = next && typeof next === "object"
        ? next
        : { cli: true, available: true, loggedIn: false, message: "环境已就绪，点「打开扫码窗口」开始登录。" };
      appendLog("✓ 安装完成，可以点「打开扫码窗口」登录了");
      toast("douyin-ingest 环境已安装", "success");
      if (typeof onCliChange === "function") onCliChange(cli);
    } catch (e) {
      appendLog(`✕ ${String(e)}`);
      installError = "安装失败，请查看下方日志后重试。";
      toast("安装失败，看下方日志", "error");
    } finally {
      installing = false;
      sync();
    }
  });

  openBtn.addEventListener("click", async () => {
    statusEl.textContent = "正在打开抖音登录窗口…";
    try {
      const msg = await invoke("creator_douyin_login", { profileUrl: profileUrl || "" });
      statusEl.textContent = String(msg || "登录窗口已打开，请在抖音页面扫码。");
      toast("已打开抖音扫码窗口，请在浏览器中完成登录", "success");
    } catch (e) {
      statusEl.textContent = String(e);
      toast(`打开登录窗口失败：${e}`, "error");
      if (!installed()) {
        installRow.hidden = false;
        openBtn.disabled = true;
      }
    }
  });

  doneBtn.addEventListener("click", async () => {
    if (installing) return;
    close();
    if (typeof onDone === "function") await onDone();
  });
}



/** 同一位 UP 主的多条作品 → 视频拆解 → Claude 归纳风格 / 技能 / 可学习点。 */
function mountCreatorToolPage(host) {
  const st = creatorUiState();
  const session = ++ctMountSeq;
  host.dataset.ctSession = String(session);
  const alive = () => host.isConnected && S.toolPage === "creator" && host.dataset.ctSession === String(session);
  const repaint = () => { if (typeof st.activeRender === "function") st.activeRender(); };
  const rootDir = () => String(st.history?.dir || st.state?.outputDir || "~/Downloads/ForgeCreators");
  const fmtClock = (ms) => {
    const d = new Date(Number(ms) || 0);
    if (!Number.isFinite(d.getTime()) || !d.getTime()) return "";
    const pad = (n) => String(n).padStart(2, "0");
    return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  };
  const processRowsHtml = (msgs, running) => {
    if (!msgs.length) {
      return `<div class="bt-process-empty">还没有运行记录。点击下方「解析并归纳」后，这里会实时显示读取主页、逐条拆解、Claude 归纳与保存的过程。</div>`;
    }
    const last = msgs.length - 1;
    return msgs
      .map((m, i) => {
        const cur = running && i === last;
        const failed = st.processState === "error" && i === last;
        const ico = cur ? '<span class="spinner"></span>' : failed ? icon("triangle-alert", 13) : icon("circle-check", 13);
        const cls = cur ? "active" : failed ? "error" : "done";
        return `<div class="bt-process-line ${cls}">
          <span class="bt-process-ico">${ico}</span>
          <span class="bt-process-time">${esc(fmtClock(m.at))}</span>
          <span class="bt-process-msg">${esc(String(m.text || ""))}</span>
        </div>`;
      })
      .join("");
  };
  const addMsg = (text) => {
    const t = String(text || "").trim();
    if (!t) return;
    st.processMessages.push({ at: Date.now(), text: t });
    if (st.processMessages.length > 200) st.processMessages = st.processMessages.slice(-160);
    const logEl = document.querySelector("#ctProcessLog");
    if (logEl) {
      logEl.innerHTML = processRowsHtml(st.processMessages, st.analyzing);
      logEl.scrollTop = logEl.scrollHeight;
    }
  };
  const backBtn = `<button class="btn-sm" type="button" data-act="ctBack">${icon("arrow-left", 12)} 返回历史</button>`;

  const sample = [
    "https://v.douyin.com/xxxxxxxxxxxx/",
    "https://v.douyin.com/yyyyyyyyyyyy/",
    "https://v.douyin.com/zzzzzzzzzzzz/",
  ].join("\n");

  const reportHtml = () => {
    if (st.reportLoading) {
      return `<section class="vt-history vt-history-detail-view" id="ctDetail">
        <div class="vt-history-head"><div class="vt-history-title">${icon("scroll-text", 15)}<span>创作者画像</span></div><div class="vt-history-actions">${backBtn}</div></div>
        <div class="vt-history-empty"><span class="spinner"></span> 正在读取报告…</div>
      </section>`;
    }
    if (st.reportError) {
      return `<section class="vt-history vt-history-detail-view" id="ctDetail">
        <div class="vt-history-head"><div class="vt-history-title">${icon("scroll-text", 15)}<span>创作者画像</span></div><div class="vt-history-actions">${backBtn}</div></div>
        <div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取报告失败：${esc(st.reportError)}</span><button class="btn-sm" type="button" data-act="ctRetryReport">重试</button></div>
      </section>`;
    }
    const r = st.report || {};
    return `
      <section class="vt-history vt-history-detail-view" id="ctDetail">
        <div class="vt-history-head">
          <div class="vt-history-title">${icon("scroll-text", 15)}<span>创作者画像</span>${r.label ? `<span class="vt-history-count">${esc(r.label)}</span>` : ""}</div>
          <div class="vt-history-actions">${backBtn}</div>
        </div>
        <div class="vt-md">${renderClueMarkdown(String(r.markdown || ""))}</div>
        <div class="vt-hd-actions">
          ${r.path ? `<button class="btn-sm" type="button" data-act="ctCopyPath" data-path="${esc(r.path)}">${icon("copy", 12)} 复制报告路径</button>` : ""}
          ${r.dir ? `<button class="btn-sm" type="button" data-act="ctOpenDir" data-dir="${esc(r.dir)}">${icon("folder-open", 12)} 打开所在目录</button>` : ""}
        </div>
        ${(r.works || []).length ? `<div class="vt-hint">分析依据：${r.works.length} 条作品${r.works.some((w) => w.source_url) ? ` · ${esc(r.works.map((w) => w.title || w.author).filter(Boolean).slice(0, 3).join(" / "))}` : ""}</div>` : ""}
      </section>`;
  };

  const historyHtml = () => {
    const reports = st.history?.reports || [];
    let body = "";
    if (st.historyLoading && !st.history) {
      body = `<div class="vt-history-empty"><span class="spinner"></span> 正在扫描创作者报告目录…</div>`;
    } else if (st.historyError) {
      body = `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取报告历史失败：${esc(st.historyError)}</span><button class="btn-sm" type="button" data-act="ctRefreshHistory">重试</button></div>`;
    } else if (reports.length) {
      body = `<div class="vt-history-list">${reports
        .map((r) => `<div class="vt-history-item${st.report?.id === r.id ? " highlight" : ""}">
          <span class="vt-history-thumb">${icon("user", 16)}</span>
          <span class="vt-history-main">
            <span class="vt-history-name">${esc(r.label || "未命名 UP 主")}</span>
            <span class="vt-history-meta">${(r.works || []).length} 条作品${r.createdAt ? ` · ${esc(fmtDate(r.createdAt))}` : ""}</span>
          </span>
          <span class="vt-history-item-actions">
            <button class="btn-sm accent" type="button" data-act="ctOpenReport" data-path="${esc(r.path || "")}">${icon("scroll-text", 12)} 查看画像</button>
          </span>
        </div>`)
        .join("")}</div>`;
    } else {
      body = `<div class="vt-history-empty">还没有创作者画像。粘贴同一位 UP 主的几条单作品链接，解析后会显示在这里。</div>`;
    }
    return `
      <section class="vt-history" id="ctHistory">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("history", 15)}<span>报告历史</span>${reports.length ? `<span class="vt-history-count">${reports.length} 份</span>` : ""}</div>
            <button class="btn-sm" type="button" data-act="ctOpenDir" data-dir="${esc(rootDir())}" title="打开报告目录：${esc(rootDir())}">${icon("folder-open", 12)} 打开目录</button>
          </div>
          <div class="vt-history-actions"><button class="btn-sm" type="button" data-act="ctRefreshHistory" ${st.historyLoading ? "disabled" : ""}>${st.historyLoading ? '<span class="spinner"></span> 扫描中' : `${icon("refresh-cw", 13)} 刷新`}</button></div>
        </div>
        ${body}
        <div class="vt-hint">报告保存在本机 ${esc(rootDir())}，不删文件；历史按生成时间倒序显示。</div>
      </section>`;
  };

  const processHtml = () => {
    const running = !!st.analyzing;
    if (st.processCollapsed) {
      return `
        <aside class="vt-history bt-process-panel collapsed" id="ctProcessPanel" aria-label="运行过程（已收起）">
          <button class="bt-process-expand" type="button" data-act="ctToggleProcess" title="展开运行过程" aria-label="展开运行过程">
            ${running ? '<span class="spinner"></span>' : icon("panel-right-open", 15)}
            <span class="bt-process-rail-label">运行过程</span>
          </button>
        </aside>`;
    }
    const badge = running
      ? `<span class="vt-chip"><span class="spinner"></span> 生成中</span>`
      : st.processState === "done"
        ? `<span class="vt-chip ok">${icon("circle-check", 12)} 已完成</span>`
        : st.processState === "error"
          ? `<span class="vt-chip">${icon("triangle-alert", 12)} 已结束</span>`
          : "";
    return `
      <aside class="vt-history bt-process-panel" id="ctProcessPanel">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("scroll-text", 15)}<span>运行过程</span>${st.processMeta ? `<span class="vt-history-count">${esc(st.processMeta)}</span>` : ""}</div>
          </div>
          <div class="vt-history-actions">${badge}<button class="btn-sm" type="button" data-act="ctToggleProcess" title="向右收起运行过程">收起 ${icon("panel-right-close", 12)}</button></div>
        </div>
        <div class="bt-process-log" id="ctProcessLog" role="log" aria-live="polite">${processRowsHtml(st.processMessages || [], running)}</div>
        <div class="vt-hint">读取主页、逐条拆解与 Claude 归纳的每一步会实时显示在这里；切到其他页面后任务仍会在后台继续，可从右下角浮窗点回来。</div>
      </aside>`;
  };

  const render = () => {
    if (!alive()) return;
    const showProcess = !!st.analyzing || st.processState === "error";
    const engines = st.state?.video || {};
    const claudeOk = !!st.state?.claude?.available;
    const douyinNeedsLogin = !!st.state?.douyinCli?.available && !st.state?.douyinCli?.loggedIn;
    const engine = (v, label) => `<span class="vt-chip ${v ? "ok" : ""}">${icon(v ? "circle-check" : "triangle-alert", 12)} ${label}</span>`;
    host.innerHTML = `
      <div class="vt-page" id="ctPage">
        <div class="vt-page-head">
          <button class="toolbox-back" id="ctBackBtn" type="button" title="返回工具库">${icon("arrow-left", 14)}<span>返回工具库</span></button>
          <div class="vt-page-titles">
            <div class="vt-page-title">${icon("user", 19)}<span>UP 主作品解析</span></div>
            <div class="vt-page-subtitle">多条作品拆解归纳：风格、技能栈与值得学习的点</div>
          </div>
        </div>
        <div class="vt-page-body vt-stack" id="ctBody">
          <div class="vt-top ${showProcess ? "bt-split" : ""} ${showProcess && st.processCollapsed ? "process-collapsed" : ""}" id="ctSplit">
            <div class="bt-split-main">${st.report || st.reportLoading || st.reportError ? reportHtml() : historyHtml()}</div>
            ${showProcess ? processHtml() : ""}
          </div>
          <section class="vt-dock" id="ctDock">
            <div class="vt-dock-head">
              <div class="vt-dock-title">${icon("link", 14)}<span>作品链接</span></div>
              <div class="vt-engines">
                ${st.loading ? '<span class="vt-chip"><span class="spinner"></span> 检查运行环境…</span>' : `${engine(claudeOk, "Claude CLI")}${engine(!!engines.ytdlp?.available, "yt-dlp")}${engine(!!engines.ffmpeg?.available, "ffmpeg")}${st.state?.douyinCli?.available ? `<span class="vt-chip ${st.state?.douyinCli?.loggedIn ? "ok" : ""}">${icon(st.state?.douyinCli?.loggedIn ? "circle-check" : "triangle-alert", 12)} ${st.state?.douyinCli?.loggedIn ? "主页解析可用" : "抖音待登录"}</span>` : ""}`}
              </div>
              <span class="vt-actions-spacer"></span>
              <span class="vt-method-tag">${icon("sparkles", 12)} 本地拆解 + AI 归纳</span>
            </div>
            <div class="vt-dock-body">
              ${st.loadError ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取工具状态失败：${esc(st.loadError)}</span><button class="btn-sm" type="button" data-act="ctReloadState">重试</button></div>` : ""}
              <div class="vt-dock-input">
                <textarea id="ctInput" class="vt-textarea" rows="4" ${st.analyzing ? "disabled" : ""} placeholder="粘贴同一位 UP 主的多条单作品链接（每行一条），或粘贴抖音创作者主页链接自动取 Top 6 作品（需本机 douyin-ingest CLI）">${esc(st.input)}</textarea>
                <div class="vt-actions vt-dock-actions">
                  <button class="btn btn-primary" type="button" data-act="ctAnalyze" id="ctAnalyzeBtn" ${st.analyzing || !st.input.trim() || douyinNeedsLogin ? "disabled" : ""} title="${douyinNeedsLogin ? "抖音待登录：请先点「扫码登录」完成登录" : ""}">${st.analyzing ? '<span class="spinner"></span> 解析中…' : `${icon("wand-sparkles", 14)} 解析并归纳`}</button>
                  <button class="btn-sm" type="button" data-act="ctSample" ${st.analyzing ? "disabled" : ""} title="填入示例链接格式">${icon("sparkles", 13)} 示例</button>
                  <button class="btn-sm" type="button" data-act="ctLogin" ${st.analyzing ? "disabled" : ""} title="打开 douyin-ingest 的有头浏览器，在抖音页面扫码登录">${icon("scan-line", 13)} 扫码登录</button>
                  <button class="btn-sm" type="button" data-act="ctClear" ${st.analyzing ? "disabled" : ""}>清空</button>
                </div>
              </div>
              ${st.error ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${esc(st.error)}</span></div>` : ""}
              <div class="vt-hint">单作品链接走本地解析；抖音主页链接需要本机 douyin-ingest CLI（首次扫码登录），自动取 Top 6 作品并逐条拆解。没装 CLI 可点「扫码登录」在弹窗里一键安装。不会使用创作者主页的 Cookie / 令牌，只调用本机 CLI。报告写入 ${esc(rootDir())}。</div>
            </div>
          </section>
        </div>
      </div>`;
    host.querySelector("#ctBackBtn").onclick = backToToolbox;
    if (st.analyzing) requestAnimationFrame(() => {
      const logEl = host.querySelector("#ctProcessLog");
      if (logEl) logEl.scrollTop = logEl.scrollHeight;
    });
  };
  st.activeRender = render;
  st.seq++;

  const loadState = async () => {
    st.loading = true;
    st.loadError = "";
    repaint();
    try {
      st.state = await invoke("creator_tool_state");
    } catch (e) {
      st.loadError = String(e);
    } finally {
      st.loading = false;
      repaint();
    }
  };

  const loadHistory = async () => {
    st.historyLoading = true;
    st.historyError = "";
    repaint();
    try {
      st.history = await invoke("creator_history");
    } catch (e) {
      st.historyError = String(e);
    } finally {
      st.historyLoading = false;
      repaint();
    }
  };

  const openReport = async (path) => {
    if (!path) return;
    const seq = st.seq + 1;
    st.seq = seq;
    st.report = null;
    st.reportError = "";
    st.reportLoading = true;
    st.reportPath = path;
    st.reportLabel = (st.history?.reports || []).find((r) => r.path === path)?.label || "";
    repaint();
    try {
      const md = await invoke("creator_report", { path });
      if (seq !== st.seq) return;
      st.report = { path, markdown: String(md || ""), label: st.reportLabel || "" };
    } catch (e) {
      if (seq !== st.seq) return;
      st.reportError = String(e);
    } finally {
      if (seq === st.seq) {
        st.reportLoading = false;
        repaint();
      }
    }
  };

  const doAnalyze = async () => {
    const input = String(st.input || "").trim();
    if (!input || st.analyzing) return;
    st.analyzing = true;
    st.error = "";
    st.processState = "running";
    st.processMeta = "生成中";
    st.processCollapsed = false;
    st.processMessages = [];
    st.notices = [];
    repaint();
    addMsg("正在准备解析作品链接…");
    reportTaskProgress("creator", "正在准备解析作品链接…", 10);
    const channel = new Channel();
    channel.onmessage = (e) => {
      if (e?.type !== "notice" || !e.message) return;
      addMsg(String(e.message));
      reportTaskProgress("creator", String(e.message), null);
    };
    try {
      const report = await invoke("creator_analyze", {
        inputs: input.split(/\r?\n/).map((s) => s.trim()).filter(Boolean),
        channel,
      });
      st.report = report;
      st.reportLabel = report?.label || "";
      st.input = "";
      st.notices = [];
      st.processState = "done";
      addMsg("✓ 创作者画像已生成");
      toast("创作者画像已生成", "success");
      notifyDone("UP 主作品解析完成", `${report?.label || "创作者画像"} 已生成，可以查看报告了`);
      await loadHistory();
    } catch (e) {
      st.error = String(e);
      st.processState = "error";
      addMsg(`✕ ${String(e)}`);
      toast(`解析失败：${String(e).split("\n")[0]}`, "error");
      notifyDone("UP 主作品解析失败", String(e).split("\n")[0]);
    } finally {
      st.analyzing = false;
      repaint();
    }
  };
  st.retryFn = () => {
    if (String(st.input || "").trim() && !st.analyzing) doAnalyze();
  };

  host.addEventListener("input", (e) => {
    if (e.target.id === "ctInput") {
      st.input = e.target.value;
      const btn = host.querySelector("#ctAnalyzeBtn");
      const needsLogin = !!st.state?.douyinCli?.available && !st.state?.douyinCli?.loggedIn;
      if (btn) btn.disabled = st.analyzing || !st.input.trim() || needsLogin;
    }
  });

  host.addEventListener("click", (e) => {
    const link = e.target.closest(".vt-md a[href]");
    if (link) {
      e.preventDefault();
      const url = link.getAttribute("href") || "";
      if (/^https?:\/\//i.test(url)) invoke("open_external", { url }).catch((err) => toast(`打开链接失败：${err}`, "error"));
      return;
    }
    const btn = e.target.closest("[data-act]");
    if (!btn || btn.disabled) return;
    const act = btn.dataset.act;
    if (act === "ctAnalyze") doAnalyze();
    else if (act === "ctLogin") {
      openCreatorLoginModal({
        cli: st.state?.douyinCli || null,
        profileUrl: st.input || "",
        onCliChange: (next) => {
          if (!st.state) st.state = {};
          st.state.douyinCli = next;
          render();
        },
        onDone: async () => {
          try {
            st.state = await invoke("creator_tool_state");
          } catch (_) { /* 状态刷新失败不阻断解析 */ }
          render();
          if (st.input.trim()) doAnalyze();
          else toast("登录完成，请粘贴创作者主页链接后再解析", "info");
        },
      });
    }
    else if (act === "ctSample") { st.input = sample; st.error = ""; render(); }
    else if (act === "ctClear") { st.input = ""; st.error = ""; st.notices = []; render(); }
    else if (act === "ctReloadState") loadState();
    else if (act === "ctToggleProcess") { st.processCollapsed = !st.processCollapsed; render(); }
    else if (act === "ctRefreshHistory") loadHistory();
    else if (act === "ctOpenReport") openReport(btn.dataset.path || "");
    else if (act === "ctBack") { st.report = null; st.reportError = ""; st.reportLoading = false; render(); }
    else if (act === "ctRetryReport") openReport(st.reportPath || "");
    else if (act === "ctCopyPath") copyCodeText(btn.dataset.path || "", "报告路径");
    else if (act === "ctOpenDir") {
      const dir = btn.dataset.dir || rootDir();
      if (dir) invoke("open_path", { path: dir }).catch((err) => toast(`打开目录失败：${err}`, "error"));
    }
  });

  if (!st.state) loadState();
  else render();
  loadHistory();
}

// ---------- 工具库：第四个工具 · Sculta 3D 工坊 ----------

function scultaUiState() {
  if (!SC) {
    SC = {
      state: null,
      loading: true,
      loadError: "",
      input: "",
      animate: true,
      render: true,
      renderMode: "fast",
      resolution: 1024,
      style: "standard",
      generating: false,
      installing: false,
      messages: [],
      processState: "idle",
      processMeta: "",
      processCollapsed: false,
      error: "",
      history: null,
      historyLoading: false,
      historyError: "",
      previewWork: null,
      previewKind: "",
      previewPath: "",
      previewData: "",
      previewLoading: false,
      previewError: "",
      previewSeq: 0,
      thumbs: {},
      sampleIdx: 0,
      activeRender: null,
      subtitlePath: "",
      subtitleTimeline: null,
      subtitleBusy: false,
      subtitleError: "",
      silenceReport: null,
      silenceBusy: false,
      silenceError: "",
      noiseDb: -35,
      minSilenceMs: 500,
      cuts: [],
      cutPreview: null,
      cutBusy: false,
      cutError: "",
      cutResult: null,
      burnSubtitles: true,
    };
  }
  return SC;
}

let scMountSeq = 0;

/** Sculta 3D 工坊：Sculta 建模 → BoneDry 绑骨 / 动画 → Jolteon 灯光渲染。 */
function mountScultaToolPage(host) {
  const st = scultaUiState();
  const session = ++scMountSeq;
  host.dataset.scSession = String(session);
  const alive = () => host.isConnected && S.toolPage === "sculta" && host.dataset.scSession === String(session);
  const repaint = () => { if (typeof st.activeRender === "function") st.activeRender(); };

  const outputDirNow = () => String(st.state?.outputDir || "~/Downloads/ForgeSculta");
  const samples = [
    "一个带 6 个安装孔的金属法兰盘：方形底板 60×60×12mm，四角 M8 通孔，中心大通孔，顶缘倒角，拉丝不锈钢材质，带轻微螺纹细节",
    "一个复古蒸汽朋克台灯：黄铜灯座、齿轮关节、可摆动的灯臂与玻璃灯罩，工业风作品",
    "一个带提手和锁扣的便携工具箱：圆角箱体、两条加强筋、前面板搭扣，底部四个减震脚垫",
  ];
  const renderModes = [
    { id: "fast", label: "快速" },
    { id: "pt", label: "路径追踪" },
    { id: "realtime", label: "实时" },
  ];
  const resList = [
    { id: "768", label: "768px" },
    { id: "1024", label: "1024px" },
    { id: "1536", label: "1536px" },
  ];

  const fmtTime = (ms) => {
    const d = new Date(Number(ms) || 0);
    if (!Number.isFinite(d.getTime()) || !d.getTime()) return "";
    const pad = (n) => String(n).padStart(2, "0");
    return `${d.getMonth() + 1}/${d.getDate()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  };
  const fmtClock = (ms) => {
    const d = new Date(Number(ms) || 0);
    if (!Number.isFinite(d.getTime()) || !d.getTime()) return "";
    const pad = (n) => String(n).padStart(2, "0");
    return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  };
  const dirNow = () => String(st.history?.dir || st.state?.outputDir || "~/Downloads/ForgeSculta");

  host.innerHTML = `
    <div class="vt-page" id="scPage">
      <div class="vt-page-head">
        <button class="toolbox-back" id="scBack" type="button" title="返回工具库">${icon("arrow-left", 14)}<span>返回工具库</span></button>
        <div class="vt-page-titles">
          <div class="vt-page-title">
            ${icon("box", 19)}<span>Sculta 3D 工坊</span>
            <span class="vt-tip" tabindex="0" role="note" aria-label="使用方式">
              ${icon("info", 13)}<span class="vt-tip-label">使用方式</span>
              <span class="vt-tip-pop">
                <b>使用方式</b>
                <ol>
                  <li>用一句话描述想生成的 3D 物体。Claude 写 Sculta-Pipe 声明式建模脚本，Sculta 严格校验水密性并导出 GLB、4 视图预览和 SVG 工程蓝图。</li>
                  <li>勾选「BoneDry 绑骨 / 动画」后，Claude 继续写 BoneDry-Pipe 脚本，为模型建立关节与动画，输出 8 帧分镜和 animated.glb；脚本不通过会自动用转台动画兜底。</li>
                  <li>勾选「Jolteon 灯光渲染」后，Jolteon 用零 GPU PBR 渲染器对最终模型做灯光渲染，输出 render.png。</li>
                  <li>有引擎缺失时，点右上角「一键安装环境」自动下载 Sculta / BoneDry 并构建 Jolteon（Jolteon 首次需要 Rust，缺 Rust 时自动装 rustup minimal）。</li>
                  <li>勾选「白模 vs 渲染」会按 NINE STEAK_ 文档优化建模提示词（单主色 + 跳色锚点、框景与前景层次），并额外渲染去掉材质的白模预览 <code>clay.png</code> 与 8 秒竖屏对比视频 <code>compare.mp4</code>（前 2.5 秒白模 → 硬切成渲染），在作品预览里可切换「白模预览 / 白模→渲染视频 / 模型四视图 / 灯光渲染 / 动画分镜 / 工程蓝图」。</li>
                </ol>
                <span class="vt-tip-note">与工具库的 Blender 工具互不影响：Sculta 3D 工坊专注 AI 原生建模、绑骨动画与 PBR 灯光渲染，不需要安装 1GB 的 Blender。输出目录：${esc(outputDirNow())}。</span>
              </span>
            </span>
          </div>
        </div>
      </div>
      <div class="vt-page-body vt-stack" id="scBody"></div>
    </div>`;
  const bodyEl = host.querySelector("#scBody");
  host.querySelector("#scBack").onclick = backToToolbox;

  const workTabs = (w) => {
    const tabs = [];
    if (w.renderPath) tabs.push({ id: "render", label: "灯光渲染", path: w.renderPath });
    if (w.motionPreviewPath) tabs.push({ id: "motion", label: "动画分镜", path: w.motionPreviewPath });
    if (w.clayPreviewPath) tabs.push({ id: "clay", label: "白模预览", path: w.clayPreviewPath });
    if (w.compareVideoPath) tabs.push({ id: "compare", label: "白模→渲染视频", path: w.compareVideoPath });
    if (w.modelPreviewPath) tabs.push({ id: "model", label: "模型四视图", path: w.modelPreviewPath });
    if (w.blueprintPath) tabs.push({ id: "blueprint", label: "工程蓝图", path: w.blueprintPath });
    return tabs;
  };

  const engineChip = (ok, label, version) =>
    `<span class="vt-chip ${ok ? "ok" : ""}" title="${esc(label)}${version ? ` · ${esc(version)}` : ""}">${icon(ok ? "circle-check" : "triangle-alert", 12)} ${esc(label)}${ok && version ? ` · ${esc(version)}` : ""}</span>`;

  const engineHtml = () => {
    if (st.loading) return `<span class="vt-chip"><span class="spinner"></span> 检查运行环境…</span>`;
    const eng = st.state?.engines || {};
    const claudeOk = !!st.state?.claude?.available;
    const cargoOk = !!st.state?.rust?.cargo;
    const s = eng.sculta || {};
    const b = eng.bonedry || {};
    const j = eng.jolteon || {};
    return [
      engineChip(claudeOk, "Claude CLI", candVersion(st.state?.claude)),
      engineChip(!!s.available, "Sculta", s.version),
      engineChip(!!b.available, "BoneDry", b.version),
      engineChip(!!j.available, "Jolteon", j.version),
      engineChip(cargoOk, "Rust/cargo", st.state?.rust?.version),
    ].join("");
  };
  const candVersion = (x) => x?.version || "";

  const envStatus = () => {
    const eng = st.state?.engines || {};
    return {
      claudeOk: !!st.state?.claude?.available,
      scultaOk: !!eng.sculta?.available,
      bonedryOk: !!eng.bonedry?.available,
      jolteonOk: !!eng.jolteon?.available,
      cargoOk: !!st.state?.rust?.cargo,
    };
  };

  const canGenerateNow = () => {
    if (!st.state || st.loading || st.generating || st.installing) return false;
    const env = envStatus();
    if (!env.claudeOk || !env.scultaOk) return false;
    if (st.animate && !env.bonedryOk) return false;
    if (st.render && !env.jolteonOk) return false;
    return !!String(st.input || "").trim();
  };

  const disabledReason = () => {
    if (st.loading) return "正在检查运行环境";
    if (st.installing) return "正在安装环境";
    if (st.generating) return "正在生成";
    const env = envStatus();
    if (!env.claudeOk) return "需要 Claude CLI";
    if (!env.scultaOk) return "需要 Sculta，请先点「一键安装环境」";
    if (st.animate && !env.bonedryOk) return "勾选了 BoneDry 绑骨/动画，需要先安装 BoneDry";
    if (st.render && !env.jolteonOk) return "勾选了 Jolteon 灯光渲染，需要先安装 Jolteon";
    if (!String(st.input || "").trim()) return "请先输入模型描述";
    return "";
  };

  const processRowsHtml = (msgs, running) => {
    if (!msgs.length) {
      return `<div class="bt-process-empty">还没有运行记录。点击下方「生成 3D 作品」后，这里会实时显示 Claude 写脚本、Sculta 建模、BoneDry 绑定动画、Jolteon 渲染与保存的每一步；点「一键安装环境」的下载 / 构建日志也会显示在这里。</div>`;
    }
    const last = msgs.length - 1;
    return msgs
      .map((m, i) => {
        const cur = running && i === last;
        const failed = st.processState === "error" && i === last;
        const ico = cur ? '<span class="spinner"></span>' : failed ? icon("triangle-alert", 13) : icon("circle-check", 13);
        const cls = cur ? "active" : failed ? "error" : "done";
        return `<div class="bt-process-line ${cls}">
          <span class="bt-process-ico">${ico}</span>
          <span class="bt-process-time">${esc(fmtClock(m.at))}</span>
          <span class="bt-process-msg">${esc(String(m.text || ""))}</span>
        </div>`;
      })
      .join("");
  };

  const paintProcessLog = () => {
    const logEl = document.querySelector("#scProcessLog");
    if (!logEl) return;
    logEl.innerHTML = processRowsHtml(st.messages || [], st.installing || st.generating);
    logEl.scrollTop = logEl.scrollHeight;
  };
  const addMsg = (text) => {
    const t = String(text || "").trim();
    if (!t) return;
    st.messages.push({ at: Date.now(), text: t });
    if (st.messages.length > 500) st.messages = st.messages.slice(-350);
    paintProcessLog();
  };

  const previewHtml = () => {
    const w = st.previewWork || {};
    const tabs = workTabs(w);
    const backBtn = `<button class="btn-sm" type="button" data-act="scBackHistory">${icon("arrow-left", 12)} 返回作品</button>`;
    let inner = "";
    if (st.previewLoading) {
      inner = `<div class="vt-history-empty"><span class="spinner"></span> 正在加载预览…</div>`;
    } else if (st.previewError) {
      inner = `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取预览失败：${esc(st.previewError)}</span><button class="btn-sm" type="button" data-act="scRetryPreview">重试</button></div>`;
    } else if (st.previewData) {
      const isVideo = st.previewKind === "compare" || /\.mp4(\?|$)/i.test(st.previewPath || "");
      inner = isVideo
        ? `<div class="bt-preview-stage"><video class="bt-preview-img" src="${esc(st.previewData)}" controls autoplay loop muted playsinline></video></div>`
        : `<div class="bt-preview-stage"><img class="bt-preview-img" src="${esc(st.previewData)}" alt="${esc(w.title || "3D 作品")}" draggable="false" /></div>`;
    } else {
      inner = `<div class="vt-history-empty">暂无预览图</div>`;
    }
    const metaBits = [
      w.render && w.renderPath ? `Jolteon ${w.renderMode || "fast"}` : "",
      w.animate && w.animatedModelPath ? "BoneDry 动画" : "",
      w.style === "clay_compare" ? "白模 vs 渲染" : "",
      w.compareVideoPath ? "对比视频 8s" : "",
      "Sculta 建模",
      (w.parts || []).length ? `${w.parts.length} 个部件：${(w.parts || []).slice(0, 4).join(" / ")}` : "",
      w.resolution ? `${w.resolution}px` : "",
      w.elapsedMs ? `耗时 ${(w.elapsedMs / 1000).toFixed(1)}s` : "",
      w.createdAt ? fmtTime(w.createdAt) : "",
    ].filter(Boolean);
    const tabHtml = tabs.length > 1
      ? `<div class="sc-tabs"><div class="bt-seg">${tabs.map((t) => `<button class="bt-seg-btn ${st.previewKind === t.id ? "on" : ""}" type="button" data-act="scTab" data-kind="${esc(t.id)}" data-path="${esc(t.path)}">${esc(t.label)}</button>`).join("")}</div></div>`
      : "";
    const curPath = st.previewPath || w.previewPath || "";
    return `
      <section class="vt-history bt-preview" id="scDetail">
        <div class="vt-history-head">
          <div class="vt-history-title">${icon("box", 15)}<span>作品预览</span>${w.id ? `<span class="vt-history-count">${esc(w.id)}</span>` : ""}</div>
          <div class="vt-history-actions">${backBtn}</div>
        </div>
        ${tabHtml}
        ${inner}
        <div class="bt-preview-info">
          <div class="bt-preview-title">${esc(w.title || "未命名 3D 作品")}</div>
          ${w.prompt ? `<div class="bt-preview-prompt">${esc(w.prompt)}</div>` : ""}
          <div class="vt-hint">${esc(metaBits.join(" · "))}</div>
          ${(w.warnings || []).length ? `<div class="vt-hint">${esc(w.warnings.join("；"))}</div>` : ""}
          <div class="bt-preview-actions">
            ${curPath ? `<button class="btn btn-primary" type="button" data-act="scOpenWork" data-path="${esc(curPath)}">${icon("image", 14)} 打开当前预览</button>` : ""}
            ${w.modelPath ? `<button class="btn-sm" type="button" data-act="scOpenWork" data-path="${esc(w.modelPath)}">${icon("box", 12)} 打开模型 GLB</button>` : ""}
            ${w.dir ? `<button class="btn-sm" type="button" data-act="scOpenWork" data-path="${esc(w.dir)}">${icon("folder-open", 12)} 打开所在目录</button>` : ""}
          </div>
        </div>
      </section>`;
  };

  const historyHtml = () => {
    const h = st.history;
    const works = h?.works || [];
    let body = "";
    if (st.historyLoading && !h) {
      body = `<div class="vt-history-empty"><span class="spinner"></span> 正在扫描 3D 作品目录…</div>`;
    } else if (st.historyError) {
      body = `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取作品记录失败：${esc(st.historyError)}</span><button class="btn-sm" type="button" data-act="scRefreshHistory">重试</button></div>`;
    } else if (works.length) {
      body = `<div class="bt-history-list">${works
        .map((w) => {
          const thumbPath = w.modelPreviewPath || w.previewPath || "";
          const thumbSrc = st.thumbs[thumbPath] || "";
          const bits = [
            w.style === "clay_compare" ? "白模 vs 渲染" : "",
            w.animate && w.animatedModelPath ? "BoneDry 动画" : "",
            w.render && w.renderPath ? `Jolteon ${w.renderMode || "fast"}` : "",
            (w.parts || []).length ? `${w.parts.length} 个部件` : "",
            w.elapsedMs ? `耗时 ${(w.elapsedMs / 1000).toFixed(1)}s` : "",
          ].filter(Boolean);
          return `<div class="vt-history-item" data-work-id="${esc(w.id || "")}">
            <span class="vt-history-thumb bt-history-thumb">
              <span class="vt-history-ico">${icon("box", 16)}</span>
              <img class="vt-thumb-img bt-thumb-img" data-sc-thumb="${esc(thumbPath)}" src="${esc(thumbSrc)}" ${thumbSrc ? "" : "hidden"} alt="" draggable="false" />
            </span>
            <span class="vt-history-main">
              <span class="vt-history-name" title="${esc(w.prompt || w.title || "")}">${esc(w.title || "未命名 3D 作品")}</span>
              <span class="vt-history-meta">${esc(bits.join(" · "))}${w.createdAt ? ` · ${esc(fmtTime(w.createdAt))}` : ""}</span>
              <span class="vt-history-sub"><span class="vt-history-state parsed">${icon("circle-check", 10)} Sculta 3D</span></span>
            </span>
            <span class="vt-history-item-actions">
              <button class="btn-sm accent" type="button" data-act="scPreviewWork" data-id="${esc(w.id || "")}">${icon("eye", 12)} 查看</button>
              ${w.dir ? `<button class="btn-sm" type="button" data-act="scOpenWork" data-path="${esc(w.dir)}">${icon("folder-open", 12)} 目录</button>` : ""}
            </span>
          </div>`;
        })
        .join("")}</div>`;
    } else {
      body = `<div class="vt-history-empty bt-empty">
        <span>${h && h.exists === false ? "默认输出目录还没有创建。在下方描述一个 3D 模型，生成第一件作品。" : "还没有 Sculta 3D 作品。在下方描述一个物体，Sculta 会建模，BoneDry 做绑骨动画，Jolteon 做灯光渲染。"}</span>
        <span class="bt-samples">${samples.map((sp, i) => `<button class="btn-sm" type="button" data-act="scSample" data-sample="${i}" title="${esc(sp)}">${icon("sparkles", 11)} 示例 ${i + 1}</button>`).join("")}</span>
      </div>`;
    }
    return `
      <section class="vt-history" id="scHistory">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("history", 15)}<span>作品记录</span>${works.length ? `<span class="vt-history-count">${works.length} 件</span>` : ""}</div>
            <button class="btn-sm" type="button" data-act="scOpenDir" title="打开输出目录：${esc(dirNow())}">${icon("folder-open", 12)} 打开目录</button>
          </div>
          <div class="vt-history-actions">
            <button class="btn-sm" type="button" data-act="scRefreshHistory" ${st.historyLoading || st.generating || st.installing ? "disabled" : ""} title="重新扫描 3D 输出目录">${st.historyLoading ? '<span class="spinner"></span> 扫描中' : `${icon("refresh-cw", 13)} 刷新`}</button>
          </div>
        </div>
        ${body}
        <div class="vt-hint">作品按默认输出目录扫描：每件作品保存 model.sculta / model.glb / preview.png / blueprint.svg，勾选后另存 rig.bd / animated.glb / motion.png 与 render.png、meta.json。不会覆盖已有目录。</div>
      </section>`;
  };

  const processHtml = () => {
    const running = st.installing || st.generating;
    if (st.processCollapsed) {
      return `
        <aside class="vt-history bt-process-panel collapsed" id="scProcessPanel" aria-label="运行过程（已收起）">
          <button class="bt-process-expand" type="button" data-act="scToggleProcess" title="展开运行过程" aria-label="展开运行过程">
            ${running ? '<span class="spinner"></span>' : icon("panel-right-open", 15)}
            <span class="bt-process-rail-label">运行过程</span>
          </button>
        </aside>`;
    }
    const badge = running
      ? `<span class="vt-chip"><span class="spinner"></span> 运行中</span>`
      : st.processState === "done"
        ? `<span class="vt-chip ok">${icon("circle-check", 12)} 已完成</span>`
        : st.processState === "error"
          ? `<span class="vt-chip">${icon("triangle-alert", 12)} 已结束</span>`
          : "";
    return `
      <aside class="vt-history bt-process-panel" id="scProcessPanel">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("scroll-text", 15)}<span>运行过程</span>${st.processMeta ? `<span class="vt-history-count">${esc(st.processMeta)}</span>` : ""}</div>
          </div>
          <div class="vt-history-actions">${badge}<button class="btn-sm" type="button" data-act="scToggleProcess" title="向右收起运行过程">收起 ${icon("panel-right-close", 12)}</button></div>
        </div>
        <div class="bt-process-log" id="scProcessLog" role="log" aria-live="polite">${processRowsHtml(st.messages || [], running)}</div>
        <div class="vt-hint">安装环境与生成步骤实时显示在这里；首次安装 Jolteon 需要从源码构建，会持续输出 cargo 日志。</div>
      </aside>`;
  };

  const segHtml = (act, current, list, disabled) =>
    list
      .map(
        (it) =>
          `<button class="bt-seg-btn ${it.id === current ? "on" : ""}" type="button" data-act="${act}" data-val="${esc(it.id)}" ${disabled ? "disabled" : ""} aria-pressed="${it.id === current ? "true" : "false"}">${esc(it.label)}</button>`
      )
      .join("");

  const render = () => {
    if (!alive()) return;
    const locked = st.generating || st.installing;
    const showProcess = st.generating || st.installing || st.processState === "error";
    const env = envStatus();
    const missing = [];
    if (!env.scultaOk) missing.push("Sculta");
    if (!env.bonedryOk) missing.push("BoneDry");
    if (!env.jolteonOk) missing.push("Jolteon");
    const installNeeded = missing.length > 0;
    const canGen = canGenerateNow();
    const reason = disabledReason();
    const pipelineBits = ["Sculta 建模"];
    if (st.animate) pipelineBits.push("BoneDry 绑骨动画");
    if (st.render) pipelineBits.push(`Jolteon ${renderModes.find((m) => m.id === st.renderMode)?.label || "快速"}渲染`);
    bodyEl.innerHTML = `
      <div class="vt-top ${showProcess ? "bt-split" : ""} ${showProcess && st.processCollapsed ? "process-collapsed" : ""}" id="scSplit">
        <div class="bt-split-main">${st.previewWork ? previewHtml() : historyHtml()}</div>
        ${showProcess ? processHtml() : ""}
      </div>
      <section class="vt-dock bt-dock" id="scDock">
        <div class="vt-dock-head">
          <div class="vt-dock-title">${icon("box", 14)}<span>3D 模型描述</span></div>
          <div class="vt-engines">${engineHtml()}</div>
          <span class="vt-actions-spacer"></span>
          ${
            installNeeded
              ? `<button class="btn-sm primary" type="button" data-act="scInstall" ${locked ? "disabled" : ""}>${st.installing ? '<span class="spinner"></span> 安装中…' : `${icon("download", 12)} 一键安装环境`}</button>`
              : `<span class="vt-method-tag" title="Sculta 建模 → BoneDry 绑骨动画 → Jolteon 灯光渲染">${icon("sparkles", 12)} Sculta · BoneDry · Jolteon</span>`
          }
        </div>
        <div class="vt-dock-body">
          ${st.loadError ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取运行环境失败：${esc(st.loadError)}</span><button class="btn-sm" type="button" data-act="scReloadState">重试</button></div>` : ""}
          ${
            !st.loading && (installNeeded || !env.claudeOk)
              ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${
                  !env.claudeOk
                    ? `未检测到 Claude CLI。生成 3D 模型需要 Claude 设计脚本，请先安装并登录 Claude Code。`
                    : `缺少引擎：${esc(missing.join(" / "))}。点右上角「一键安装环境」自动下载安装${!env.jolteonOk && !env.cargoOk ? "（Jolteon 从源码构建，缺 Rust 时会自动安装 rustup minimal）" : ""}。`
                }</span>${installNeeded ? `<button class="btn-sm" type="button" data-act="scInstall" ${locked ? "disabled" : ""}>${icon("download", 12)} 一键安装</button>` : `<button class="btn-sm" type="button" data-act="scReloadState">重新检测</button>`}</div>`
              : ""
          }
          <div class="vt-dock-input">
            <textarea id="scInput" class="vt-textarea bt-textarea" rows="3" ${locked ? "disabled" : ""} placeholder="描述你想生成的 3D 物体 / 机械零件 / 道具……例如：一个带 6 个安装孔的金属法兰盘，四角通孔，中心大通孔，顶缘倒角，拉丝不锈钢材质">${esc(st.input)}</textarea>
            <div class="bt-options">
              <label class="bt-option-group" title="BoneDry：为模型建立关节 / 骨骼并输出 8 帧动画分镜与 animated.glb">
                <input type="checkbox" id="scAnimate" ${st.animate ? "checked" : ""} ${locked ? "disabled" : ""} /><span class="bt-option-label">BoneDry 绑骨 / 动画</span>
              </label>
              <label class="bt-option-group" title="Jolteon：零 GPU PBR 灯光渲染，输出 render.png">
                <input type="checkbox" id="scRender" ${st.render ? "checked" : ""} ${locked ? "disabled" : ""} /><span class="bt-option-label">Jolteon 灯光渲染</span>
              </label>
              ${
                st.render
                  ? `<div class="bt-option-group"><span class="bt-option-label">渲染模式</span><div class="bt-seg">${segHtml("scRenderMode", st.renderMode, renderModes, locked)}</div></div>
                     <div class="bt-option-group"><span class="bt-option-label">分辨率</span><div class="bt-seg">${segHtml("scResolution", String(st.resolution), resList, locked)}</div></div>`
                  : ""
              }
              <label class="bt-option-group" title="NINE STEAK_ 风格「白模 vs 渲染」：提示词强化单主色 + 跳色 + 框景层次；额外渲染去掉材质的白模预览图 clay.png 供对比">
                <input type="checkbox" id="scStyle" ${st.style === "clay_compare" ? "checked" : ""} ${locked ? "disabled" : ""} /><span class="bt-option-label">白模 vs 渲染</span>
              </label>
            </div>
            <div class="vt-actions vt-dock-actions">
              <button class="btn btn-primary" type="button" data-act="scGenerate" id="scGenerateBtn" ${canGen ? "" : "disabled"} title="${esc(reason)}">${st.generating ? '<span class="spinner"></span> 生成中…' : `${icon("wand-sparkles", 14)} 生成 3D 作品`}</button>
              <button class="btn-sm" type="button" data-act="scSample" ${locked ? "disabled" : ""} title="填入一条示例描述">${icon("sparkles", 13)} 试试示例</button>
              <button class="btn-sm" type="button" data-act="scClear" ${locked ? "disabled" : ""}>清空</button>
              <span class="vt-actions-spacer"></span>
              <span class="vt-hint bt-short-hint">${esc(pipelineBits.join(" → "))}</span>
            </div>
          </div>
          ${st.error ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${esc(st.error)}</span></div>` : ""}
        </div>
      </section>`;
    if ((st.installing || st.generating) && st.messages.length) {
      const logEl = bodyEl.querySelector("#scProcessLog");
      if (logEl) requestAnimationFrame(() => { logEl.scrollTop = logEl.scrollHeight; });
    }
  };
  st.activeRender = render;

  // ---- 作品预览 / 缩略图 ----
  const thumbPending = new Set();
  const loadThumbs = () => {
    const works = (st.history?.works || []).slice(0, 12);
    for (const w of works) {
      const path = w.modelPreviewPath || w.previewPath;
      if (!path || st.thumbs[path] || thumbPending.has(path)) continue;
      thumbPending.add(path);
      invoke("sculta_preview", { path })
        .then((data) => {
          if (!data) return;
          st.thumbs[path] = String(data);
          document.querySelectorAll("img[data-sc-thumb]").forEach((img) => {
            if (img.dataset.scThumb === path) {
              img.src = st.thumbs[path];
              img.hidden = false;
            }
          });
        })
        .catch(() => {})
        .finally(() => thumbPending.delete(path));
    }
  };

  const loadPreview = async (path, kind) => {
    const seq = ++st.previewSeq;
    st.previewKind = kind || st.previewKind;
    st.previewPath = path || "";
    st.previewData = "";
    st.previewError = "";
    st.previewLoading = true;
    repaint();
    try {
      const data = await invoke("sculta_preview", { path });
      if (seq !== st.previewSeq) return;
      st.previewData = String(data || "");
    } catch (e) {
      if (seq !== st.previewSeq) return;
      st.previewError = String(e);
    } finally {
      if (seq === st.previewSeq) {
        st.previewLoading = false;
        repaint();
      }
    }
  };

  const openWork = (workOrId) => {
    let w = workOrId && typeof workOrId === "object" ? workOrId : null;
    if (!w) w = (st.history?.works || []).find((x) => x.id === workOrId) || null;
    if (!w) return;
    st.previewWork = w;
    const tabs = workTabs(w);
    const first = tabs[0];
    if (!first) {
      st.previewKind = "";
      st.previewPath = "";
      st.previewData = "";
      st.previewLoading = false;
      repaint();
      return;
    }
    st.previewKind = first.id;
    loadPreview(first.path, first.id);
  };

  const loadState = async () => {
    st.loading = true;
    st.loadError = "";
    repaint();
    try {
      st.state = await invoke("sculta_tool_state");
    } catch (e) {
      st.loadError = String(e);
    } finally {
      st.loading = false;
      repaint();
    }
  };

  const loadHistory = async () => {
    st.historyLoading = true;
    st.historyError = "";
    repaint();
    try {
      st.history = await invoke("sculta_history");
    } catch (e) {
      st.historyError = String(e);
    } finally {
      st.historyLoading = false;
      repaint();
      loadThumbs();
    }
  };

  const doInstall = async () => {
    if (st.installing || st.generating) return;
    st.installing = true;
    st.error = "";
    st.messages = [];
    st.processState = "running";
    st.processMeta = "安装环境";
    st.processCollapsed = false;
    repaint();
    addMsg("开始检查并安装 Sculta 3D 工坊环境（已有的引擎会跳过）…");
    const channel = new Channel();
    channel.onmessage = (e) => {
      if (e?.type === "notice") addMsg(e.message || "");
    };
    try {
      const r = await invoke("sculta_install_engines", { channel });
      if (r?.state) st.state = r.state;
      const errors = Array.isArray(r?.errors) ? r.errors : [];
      if (errors.length) {
        st.error = `部分环境安装失败：${errors.join("；")}`;
        st.processState = "error";
        toast(`部分引擎安装失败（${errors.length} 项），详见运行过程`, "error");
      } else {
        st.processState = "done";
        st.error = "";
        toast("Sculta 3D 工坊环境已就绪", "success");
      }
    } catch (e) {
      addMsg(`✕ ${String(e)}`);
      st.error = String(e);
      st.processState = "error";
      toast("安装 3D 引擎环境失败，详见运行过程", "error");
    } finally {
      st.installing = false;
      repaint();
    }
  };

  const doGenerate = async () => {
    if (!canGenerateNow()) return;
    const prompt = String(st.input || "").trim();
    st.generating = true;
    st.error = "";
    st.messages = [];
    st.processState = "running";
    st.processMeta = "生成中";
    st.processCollapsed = false;
    st.previewWork = null;
    st.previewData = "";
    st.previewPath = "";
    st.previewError = "";
    repaint();
    const channel = new Channel();
    channel.onmessage = (e) => {
      if (e?.type === "notice") {
        addMsg(e.message || "");
        reportTaskProgress("sculta", String(e.message || ""), null);
      }
    };
    let created = null;
    try {
      const work = await invoke("sculta_generate", {
        prompt,
        animate: st.animate,
        render: st.render,
        renderMode: st.renderMode,
        resolution: st.resolution,
        style: st.style,
        channel,
      });
      created = work || null;
      if (created) st.input = "";
      addMsg("✓ 生成完成");
      st.processState = "done";
      toast("Sculta 3D 作品已生成", "success");
      notifyDone("Sculta 3D 工坊生成完成", `${work?.title || prompt} 已生成，可以查看预览了`);
      await loadHistory();
    } catch (e) {
      addMsg(`✕ ${String(e)}`);
      st.error = String(e);
      st.processState = "error";
      toast("生成失败，详见运行过程", "error");
      notifyDone("Sculta 3D 工坊生成失败", String(e).split("\n")[0]);
    } finally {
      st.generating = false;
      repaint();
      if (created && created.id) openWork(created);
    }
  };
  st.retryFn = () => {
    if (String(st.input || "").trim() && !st.generating && !st.installing) doGenerate();
  };

  host.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-act]");
    if (!btn || btn.disabled) return;
    const act = btn.dataset.act;
    if (act === "scInstall") doInstall();
    else if (act === "scToggleProcess") { st.processCollapsed = !st.processCollapsed; render(); }
    else if (act === "scGenerate") doGenerate();
    else if (act === "scSample") {
      const hasIdx = btn.dataset.sample !== undefined && btn.dataset.sample !== "";
      const idx = hasIdx ? Number(btn.dataset.sample) || 0 : (st.sampleIdx = (st.sampleIdx + 1) % samples.length);
      st.input = samples[idx];
      st.error = "";
      render();
    } else if (act === "scClear") {
      st.input = "";
      st.error = "";
      render();
    } else if (act === "scReloadState") {
      loadState();
    } else if (act === "scRefreshHistory") {
      loadHistory();
    } else if (act === "scOpenDir") {
      const dir = dirNow();
      if (dir) invoke("open_path", { path: dir }).catch((err) => toast(`打开目录失败：${err}`, "error"));
    } else if (act === "scOpenWork") {
      const p = btn.dataset.path || "";
      if (p) invoke("open_path", { path: p }).catch((err) => toast(`打开失败：${err}`, "error"));
    } else if (act === "scPreviewWork") {
      openWork(btn.dataset.id || "");
    } else if (act === "scBackHistory") {
      st.previewWork = null;
      st.previewData = "";
      st.previewPath = "";
      st.previewError = "";
      st.previewLoading = false;
      st.previewSeq++;
      render();
    } else if (act === "scTab") {
      const kind = btn.dataset.kind || "";
      const path = btn.dataset.path || "";
      if (path && path !== st.previewPath) loadPreview(path, kind);
    } else if (act === "scRetryPreview") {
      if (st.previewPath) loadPreview(st.previewPath, st.previewKind);
    } else if (act === "scRenderMode") {
      st.renderMode = btn.dataset.val === "pt" ? "pt" : btn.dataset.val === "realtime" ? "realtime" : "fast";
      render();
    } else if (act === "scResolution") {
      st.resolution = Number(btn.dataset.val) || 1024;
      render();
    }
  });

  host.addEventListener("change", (e) => {
    if (e.target.id === "scAnimate") {
      st.animate = !!e.target.checked;
      render();
    } else if (e.target.id === "scRender") {
      st.render = !!e.target.checked;
      render();
    } else if (e.target.id === "scStyle") {
      st.style = e.target.checked ? "clay_compare" : "standard";
      render();
    }
  });

  host.addEventListener("input", (e) => {
    if (e.target.id === "scInput") {
      st.input = e.target.value;
      const btn = host.querySelector("#scGenerateBtn");
      if (btn) {
        const ok = canGenerateNow();
        btn.disabled = !ok;
        btn.title = ok ? "" : disabledReason();
      }
    }
  });

  if (!st.state) loadState();
  else render();
  loadHistory();
}

// ---------- 工具库：第五个工具 · 技能 / 工具嗅探（技术雷达） ----------

function radarUiState() {
  if (!RD) {
    RD = {
      state: null,
      loading: true,
      loadError: "",
      input: "",
      running: false,
      processMessages: [],
      processState: "idle",
      processMeta: "",
      processCollapsed: false,
      error: "",
      history: null,
      historyLoading: false,
      historyError: "",
      report: null,
      reportLoading: false,
      reportError: "",
      reportPath: "",
      seq: 0,
      sampleIdx: 0,
      activeRender: null,
      subtitlePath: "",
      subtitleTimeline: null,
      subtitleBusy: false,
      subtitleError: "",
      silenceReport: null,
      silenceBusy: false,
      silenceError: "",
      noiseDb: -35,
      minSilenceMs: 500,
      cuts: [],
      cutPreview: null,
      cutBusy: false,
      cutError: "",
      cutResult: null,
      burnSubtitles: true,
    };
  }
  return RD;
}

let rdMountSeq = 0;

/** 技能 / 工具嗅探：Claude 借助 find-skills 搜索社区技能，生成可补充 Forge 的工具 / 技术帖选题报告。 */
function mountRadarToolPage(host) {
  const st = radarUiState();
  const session = ++rdMountSeq;
  host.dataset.rdSession = String(session);
  const alive = () => host.isConnected && S.toolPage === "radar" && host.dataset.rdSession === String(session);
  const repaint = () => { if (typeof st.activeRender === "function") st.activeRender(); };
  const rootDir = () => String(st.history?.dir || st.state?.outputDir || "~/Downloads/ForgeRadar");
  const samples = [
    "视频剪辑 / 字幕 / 转码自动化",
    "PDF 处理与文档解析（PDF、Word、Excel）",
    "3D 建模 / 打印与材质生成",
    "TAPD / 飞书 / 钉钉等研发协作自动化",
  ];
  const fmtClock = (ms) => {
    const d = new Date(Number(ms) || 0);
    if (!Number.isFinite(d.getTime()) || !d.getTime()) return "";
    const pad = (n) => String(n).padStart(2, "0");
    return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  };

  const processRowsHtml = (msgs, running) => {
    if (!msgs.length) {
      return `<div class="bt-process-empty">还没有运行记录。输入想嗅探的技术方向后点「开始嗅探」，这里会实时显示 Claude 调用 find-skills 搜索的过程。</div>`;
    }
    const last = msgs.length - 1;
    return msgs
      .map((m, i) => {
        const cur = running && i === last;
        const failed = st.processState === "error" && i === last;
        const ico = cur ? '<span class="spinner"></span>' : failed ? icon("triangle-alert", 13) : icon("circle-check", 13);
        const cls = cur ? "active" : failed ? "error" : "done";
        return `<div class="bt-process-line ${cls}">
          <span class="bt-process-ico">${ico}</span>
          <span class="bt-process-time">${esc(fmtClock(m.at))}</span>
          <span class="bt-process-msg">${esc(String(m.text || ""))}</span>
        </div>`;
      })
      .join("");
  };
  const addMsg = (text) => {
    const t = String(text || "").trim();
    if (!t) return;
    st.processMessages.push({ at: Date.now(), text: t });
    if (st.processMessages.length > 200) st.processMessages = st.processMessages.slice(-160);
    const logEl = document.querySelector("#rdProcessLog");
    if (logEl) {
      logEl.innerHTML = processRowsHtml(st.processMessages, st.running);
      logEl.scrollTop = logEl.scrollHeight;
    }
  };

  host.innerHTML = `
    <div class="vt-page" id="rdPage">
      <div class="vt-page-head">
        <button class="toolbox-back" id="rdBack" type="button" title="返回工具库">${icon("arrow-left", 14)}<span>返回工具库</span></button>
        <div class="vt-page-titles">
          <div class="vt-page-title">
            ${icon("search", 19)}<span>技能 / 工具嗅探</span>
            <span class="vt-tip" tabindex="0" role="note" aria-label="使用方式">
              ${icon("info", 13)}<span class="vt-tip-label">使用方式</span>
              <span class="vt-tip-pop">
                <b>使用方式</b>
                <ol>
                  <li>输入你想嗅探的技术方向或能力关键词，例如「PDF 处理」「视频剪辑自动化」。</li>
                  <li>点「开始嗅探」：Claude 会按内置 find-skills 技能说明运行 <code>npx skills find</code> 搜索社区技能，再整理成一份中文技术雷达报告。</li>
                  <li>报告包含：发现的技能 / 工具（来源、可信度、安装命令、能做什么）、可补充 Forge 的工具卡或技术帖子选题、建议与风险。</li>
                  <li>报告保存到默认目录，不写系统、不自动安装技能；需要安装时按报告里的命令手动执行即可。</li>
                </ol>
                <span class="vt-tip-note">需要本机 Claude CLI 与 Node.js / npx。输出目录：${esc(rootDir())}。</span>
              </span>
            </span>
          </div>
          <div class="vt-page-subtitle">用 find-skills 嗅探社区技能与工具，补充 Forge 工具卡或技术帖选题</div>
        </div>
      </div>
      <div class="vt-page-body vt-stack" id="rdBody"></div>
    </div>`;
  const bodyEl = host.querySelector("#rdBody");
  host.querySelector("#rdBack").onclick = backToToolbox;

  const backBtn = `<button class="btn-sm" type="button" data-act="rdBackHistory">${icon("arrow-left", 12)} 返回历史</button>`;

  const processHtml = () => {
    const running = !!st.running;
    if (st.processCollapsed) {
      return `
        <aside class="vt-history bt-process-panel collapsed" id="rdProcessPanel" aria-label="运行过程（已收起）">
          <button class="bt-process-expand" type="button" data-act="rdToggleProcess" title="展开运行过程" aria-label="展开运行过程">
            ${running ? '<span class="spinner"></span>' : icon("panel-right-open", 15)}
            <span class="bt-process-rail-label">运行过程</span>
          </button>
        </aside>`;
    }
    const badge = running
      ? `<span class="vt-chip"><span class="spinner"></span> 嗅探中</span>`
      : st.processState === "done"
        ? `<span class="vt-chip ok">${icon("circle-check", 12)} 已完成</span>`
        : st.processState === "error"
          ? `<span class="vt-chip">${icon("triangle-alert", 12)} 已结束</span>`
          : "";
    return `
      <aside class="vt-history bt-process-panel" id="rdProcessPanel">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("scroll-text", 15)}<span>运行过程</span>${st.processMeta ? `<span class="vt-history-count">${esc(st.processMeta)}</span>` : ""}</div>
          </div>
          <div class="vt-history-actions">${badge}<button class="btn-sm" type="button" data-act="rdToggleProcess" title="向右收起运行过程">收起 ${icon("panel-right-close", 12)}</button></div>
        </div>
        <div class="bt-process-log" id="rdProcessLog" role="log" aria-live="polite">${processRowsHtml(st.processMessages || [], running)}</div>
        <div class="vt-hint">Claude 调用 find-skills 搜索技能的过程会实时显示在这里；切到其他页面后任务仍会在后台继续，可从右下角浮窗点回来。</div>
      </aside>`;
  };

  const reportHtml = () => {
    if (st.reportLoading) {
      return `<section class="vt-history vt-history-detail-view" id="rdDetail">
        <div class="vt-history-head"><div class="vt-history-title">${icon("scroll-text", 15)}<span>嗅探报告</span></div><div class="vt-history-actions">${backBtn}</div></div>
        <div class="vt-history-empty"><span class="spinner"></span> 正在读取报告…</div>
      </section>`;
    }
    if (st.reportError) {
      return `<section class="vt-history vt-history-detail-view" id="rdDetail">
        <div class="vt-history-head"><div class="vt-history-title">${icon("scroll-text", 15)}<span>嗅探报告</span></div><div class="vt-history-actions">${backBtn}</div></div>
        <div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取报告失败：${esc(st.reportError)}</span><button class="btn-sm" type="button" data-act="rdRetryReport">重试</button></div>
      </section>`;
    }
    const r = st.report || {};
    return `
      <section class="vt-history vt-history-detail-view" id="rdDetail">
        <div class="vt-history-head">
          <div class="vt-history-title">${icon("scroll-text", 15)}<span>技术雷达</span>${r.label ? `<span class="vt-history-count">${esc(r.label)}</span>` : ""}</div>
          <div class="vt-history-actions">${backBtn}</div>
        </div>
        <div class="vt-md">${renderClueMarkdown(String(r.markdown || ""))}</div>
        <div class="vt-hd-actions">
          ${r.path ? `<button class="btn-sm" type="button" data-act="rdOpenReport" data-path="${esc(r.path)}">${icon("file-text", 12)} 打开报告文件</button>` : ""}
          ${r.dir ? `<button class="btn-sm" type="button" data-act="rdOpenDir" data-dir="${esc(r.dir)}">${icon("folder-open", 12)} 打开所在目录</button>` : ""}
          ${r.path ? `<button class="btn-sm" type="button" data-act="rdCopyPath" data-path="${esc(r.path)}">${icon("copy", 12)} 复制报告路径</button>` : ""}
        </div>
        <div class="vt-hint">报告由 Claude + find-skills 生成，仅保存到本机；安装任何技能前请按报告里的来源 / 安装量自行判断。</div>
      </section>`;
  };

  const historyHtml = () => {
    const reports = st.history?.reports || [];
    let body = "";
    if (st.historyLoading && !st.history) {
      body = `<div class="vt-history-empty"><span class="spinner"></span> 正在扫描雷达报告目录…</div>`;
    } else if (st.historyError) {
      body = `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取报告历史失败：${esc(st.historyError)}</span><button class="btn-sm" type="button" data-act="rdRefreshHistory">重试</button></div>`;
    } else if (reports.length) {
      body = `<div class="vt-history-list">${reports
        .map((r) => `<div class="vt-history-item${st.report?.id === r.id ? " highlight" : ""}">
          <span class="vt-history-thumb">${icon("search", 16)}</span>
          <span class="vt-history-main">
            <span class="vt-history-name">${esc(r.title || r.query || "未命名主题")}</span>
            <span class="vt-history-meta">${esc(r.query || "")}${r.createdAt ? ` · ${esc(fmtDate(r.createdAt))}` : ""}${r.elapsedMs ? ` · ${(r.elapsedMs / 1000).toFixed(1)}s` : ""}</span>
          </span>
          <span class="vt-history-item-actions">
            <button class="btn-sm accent" type="button" data-act="rdOpenReportItem" data-path="${esc(r.reportPath || "")}" data-title="${esc(r.title || r.query || "")}" data-dir="${esc(r.dir || "")}">${icon("scroll-text", 12)} 查看报告</button>
          </span>
        </div>`)
        .join("")}</div>`;
    } else {
      body = `<div class="vt-history-empty bt-empty">
        <span>${st.history && st.history.exists === false ? "默认输出目录还没有创建。输入一个技术方向，生成第一份雷达报告。" : "还没有嗅探报告。输入一个技术方向 / 关键词，Claude 会用 find-skills 搜索社区技能与工具。"}</span>
        <span class="bt-samples">${samples.map((sp, i) => `<button class="btn-sm" type="button" data-act="rdSample" data-sample="${i}" title="${esc(sp)}">${icon("sparkles", 11)} 示例 ${i + 1}</button>`).join("")}</span>
      </div>`;
    }
    return `
      <section class="vt-history" id="rdHistory">
        <div class="vt-history-head">
          <div class="vt-history-lead">
            <div class="vt-history-title">${icon("history", 15)}<span>嗅探历史</span>${reports.length ? `<span class="vt-history-count">${reports.length} 份</span>` : ""}</div>
            <button class="btn-sm" type="button" data-act="rdOpenDir" data-dir="${esc(rootDir())}" title="打开报告目录：${esc(rootDir())}">${icon("folder-open", 12)} 打开目录</button>
          </div>
          <div class="vt-history-actions"><button class="btn-sm" type="button" data-act="rdRefreshHistory" ${st.historyLoading || st.running ? "disabled" : ""}>${st.historyLoading ? '<span class="spinner"></span> 扫描中' : `${icon("refresh-cw", 13)} 刷新`}</button></div>
        </div>
        ${body}
        <div class="vt-hint">报告保存在本机 ${esc(rootDir())}，不删文件；历史按生成时间倒序显示。</div>
      </section>`;
  };

  const render = () => {
    if (!alive()) return;
    const showProcess = !!st.running || st.processState === "error";
    const claudeOk = !!st.state?.claude?.available;
    const npxOk = !!st.state?.npx?.available;
    const locked = !!st.running;
    const missing = !st.loading && (!claudeOk || !npxOk);
    const canRun = !st.loading && !st.running && claudeOk && npxOk && !!st.input.trim();
    bodyEl.innerHTML = `
      <div class="vt-top ${showProcess ? "bt-split" : ""} ${showProcess && st.processCollapsed ? "process-collapsed" : ""}" id="rdSplit">
        <div class="bt-split-main">${st.report || st.reportLoading || st.reportError ? reportHtml() : historyHtml()}</div>
        ${showProcess ? processHtml() : ""}
      </div>
      <section class="vt-dock bt-dock" id="rdDock">
        <div class="vt-dock-head">
          <div class="vt-dock-title">${icon("search", 14)}<span>嗅探主题</span></div>
          <div class="vt-engines">
            ${st.loading
              ? '<span class="vt-chip"><span class="spinner"></span> 检查运行环境…</span>'
              : `<span class="vt-chip ${claudeOk ? "ok" : ""}">${icon(claudeOk ? "circle-check" : "triangle-alert", 12)} Claude CLI</span>
                 <span class="vt-chip ${npxOk ? "ok" : ""}">${icon(npxOk ? "circle-check" : "triangle-alert", 12)} npx / Node</span>`}
          </div>
          <span class="vt-actions-spacer"></span>
          <span class="vt-method-tag">${icon("sparkles", 12)} find-skills 技能搜索</span>
        </div>
        <div class="vt-dock-body">
          ${st.loadError ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>读取运行环境失败：${esc(st.loadError)}</span><button class="btn-sm" type="button" data-act="rdReloadState">重试</button></div>` : ""}
          ${missing ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${!claudeOk ? "未检测到 Claude CLI，技能嗅探需要它来调用 find-skills 并整理报告。" : "未检测到 Node.js / npx，无法运行 `npx skills find`；请安装 Node.js 18+ 后重试。"}</span><button class="btn-sm" type="button" data-act="rdReloadState">重新检测</button></div>` : ""}
          <div class="vt-dock-input">
            <textarea id="rdInput" class="vt-textarea bt-textarea" rows="3" ${locked ? "disabled" : ""} placeholder="想嗅探什么方向？例如：PDF 处理与文档解析、视频剪辑自动化、3D 建模 / 3D 打印、测试自动化……">${esc(st.input)}</textarea>
            <div class="vt-actions vt-dock-actions">
              <button class="btn btn-primary" type="button" data-act="rdRun" id="rdRunBtn" ${canRun ? "" : "disabled"}>${st.running ? '<span class="spinner"></span> 嗅探中…' : `${icon("search", 14)} 开始嗅探`}</button>
              <button class="btn-sm" type="button" data-act="rdSample" ${locked ? "disabled" : ""} title="填入一条示例主题">${icon("sparkles", 13)} 试试示例</button>
              <button class="btn-sm" type="button" data-act="rdClear" ${locked ? "disabled" : ""}>清空</button>
              <span class="vt-actions-spacer"></span>
              <span class="vt-hint bt-short-hint">Claude 用 find-skills 搜索 → 输出技能 / 工具 + Forge 工具卡 / 技术帖选题</span>
            </div>
          </div>
          ${st.error ? `<div class="vt-banner error">${icon("triangle-alert", 14)}<span>${esc(st.error)}</span></div>` : ""}
        </div>
      </section>`;
    if (st.running && st.processMessages.length) {
      const logEl = bodyEl.querySelector("#rdProcessLog");
      if (logEl) requestAnimationFrame(() => { logEl.scrollTop = logEl.scrollHeight; });
    }
  };
  st.activeRender = render;

  const loadState = async () => {
    st.loading = true;
    st.loadError = "";
    repaint();
    try {
      st.state = await invoke("radar_tool_state");
    } catch (e) {
      st.loadError = String(e);
    } finally {
      st.loading = false;
      repaint();
    }
  };

  const loadHistory = async () => {
    st.historyLoading = true;
    st.historyError = "";
    repaint();
    try {
      st.history = await invoke("radar_history");
    } catch (e) {
      st.historyError = String(e);
    } finally {
      st.historyLoading = false;
      repaint();
    }
  };

  const openReport = async (path, title, dir) => {
    if (!path) return;
    const seq = ++st.seq;
    st.reportPath = path;
    st.report = { id: path, path, dir: dir || "", label: title || "" };
    st.reportError = "";
    st.reportLoading = true;
    repaint();
    try {
      const md = await invoke("radar_report", { path });
      if (seq !== st.seq) return;
      st.report = { ...(st.report || {}), path, markdown: String(md || "") };
    } catch (e) {
      if (seq !== st.seq) return;
      st.reportError = String(e);
    } finally {
      if (seq === st.seq) {
        st.reportLoading = false;
        repaint();
      }
    }
  };

  const doSearch = async () => {
    if (st.running) return;
    const query = String(st.input || "").trim();
    if (!query) return;
    st.running = true;
    st.error = "";
    st.processState = "running";
    st.processMeta = "嗅探中";
    st.processCollapsed = false;
    st.processMessages = [];
    st.report = null;
    st.reportLoading = false;
    st.reportError = "";
    repaint();
    reportTaskProgress("radar", "正在调用 Claude + find-skills 搜索…", 15);
    const channel = new Channel();
    channel.onmessage = (e) => {
      if (!e) return;
      if (e.type === "notice" && e.message) { addMsg(e.message); reportTaskProgress("radar", e.message, null); }
      else if (e.type === "tool") { addMsg(`调用工具：${e.name || "tool"}`); reportTaskProgress("radar", `调用工具：${e.name || "tool"}`, null); }
      else if (e.type === "error" && e.message) { addMsg(`⚠️ ${e.message}`); reportTaskProgress("radar", e.message, null); }
    };
    try {
      const work = await invoke("radar_search", { query, channel });
      st.running = false;
      st.input = "";
      st.processState = "done";
      addMsg("✓ 技术雷达报告已生成");
      if (work) {
        st.report = {
          id: work.id || work.reportPath,
          path: work.reportPath || "",
          dir: work.dir || "",
          label: work.title || query,
          markdown: work.markdown || "",
        };
        st.reportError = "";
        st.reportLoading = false;
      }
      toast("技能工具嗅探完成", "success");
      notifyDone("技能 / 工具嗅探完成", `「${query}」的雷达报告已生成，可以查看结果了`);
      await loadHistory();
    } catch (e) {
      st.running = false;
      st.error = String(e);
      st.processState = "error";
      addMsg(`✕ ${String(e)}`);
      toast(`嗅探失败：${String(e).split("\n")[0]}`, "error");
      notifyDone("技能 / 工具嗅探失败", String(e).split("\n")[0]);
    } finally {
      st.running = false;
      repaint();
    }
  };
  st.retryFn = () => {
    if (String(st.input || "").trim() && !st.running) doSearch();
  };

  host.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-act]");
    if (!btn || btn.disabled) return;
    const act = btn.dataset.act;
    if (act === "rdRun") doSearch();
    else if (act === "rdToggleProcess") { st.processCollapsed = !st.processCollapsed; render(); }
    else if (act === "rdSample") {
      const hasIdx = btn.dataset.sample !== undefined && btn.dataset.sample !== "";
      const idx = hasIdx ? Number(btn.dataset.sample) || 0 : (st.sampleIdx = (st.sampleIdx + 1) % samples.length);
      st.input = samples[idx];
      st.error = "";
      render();
    } else if (act === "rdClear") {
      st.input = "";
      st.error = "";
      render();
    } else if (act === "rdReloadState") loadState();
    else if (act === "rdRefreshHistory") loadHistory();
    else if (act === "rdOpenDir") {
      const dir = btn.dataset.dir || rootDir();
      if (dir) invoke("open_path", { path: dir }).catch((err) => toast(`打开目录失败：${err}`, "error"));
    } else if (act === "rdOpenReport") {
      const p = btn.dataset.path || "";
      if (p) invoke("open_path", { path: p }).catch((err) => toast(`打开报告失败：${err}`, "error"));
    } else if (act === "rdCopyPath") {
      copyCodeText(btn.dataset.path || "", "报告路径");
    } else if (act === "rdOpenReportItem") {
      openReport(btn.dataset.path || "", btn.dataset.title || "", btn.dataset.dir || "");
    } else if (act === "rdBackHistory") {
      st.report = null;
      st.reportError = "";
      st.reportLoading = false;
      st.seq++;
      render();
    } else if (act === "rdRetryReport") {
      if (st.reportPath) openReport(st.reportPath, st.report?.label || "", st.report?.dir || "");
    }
  });

  host.addEventListener("input", (e) => {
    if (e.target.id === "rdInput") {
      st.input = e.target.value;
      const btn = host.querySelector("#rdRunBtn");
      if (btn) {
        const claudeOk = !!st.state?.claude?.available;
        const npxOk = !!st.state?.npx?.available;
        btn.disabled = st.running || st.loading || !claudeOk || !npxOk || !st.input.trim();
      }
    }
  });

  if (!st.state) loadState();
  else render();
  loadHistory();
}

/** 把 Tauri accelerator 显示成 macOS / Windows 友好写法。 */
function fmtRecordShortcut(accel) {
  const isMac = /mac/i.test(navigator.platform || navigator.userAgent || "");
  const parts = String(accel || "").split("+").map((x) => x.trim()).filter(Boolean);
  const map = {
    CommandOrControl: isMac ? "⌘" : "Ctrl",
    CmdOrCtrl: isMac ? "⌘" : "Ctrl",
    Command: "⌘",
    Cmd: "⌘",
    Control: "Ctrl",
    Ctrl: "Ctrl",
    Alt: isMac ? "⌥" : "Alt",
    Option: "⌥",
    Shift: isMac ? "⇧" : "Shift",
    Super: "Win",
    Space: "空格",
    Up: "↑",
    Down: "↓",
    Left: "←",
    Right: "→",
  };
  return parts.map((p) => map[p] || (p.length === 1 ? p.toUpperCase() : p)).join(isMac ? "" : "+");
}

// ---------- 自升级（仅本机，不上传 GitHub） + 本地洞察（bug 收集 / 优秀轮子沉淀，默认开启） ----------
// 流程：开启开关 → 后台持续嗅探新技术 / 新功能 → 列出多项候选供用户多选（此时暂停嗅探）
// → 确认后本机 Claude 修改代码 + 升版本号 + 本地构建 → 弹窗介绍新功能 → 再次确认才替换本地版本并重启。
// 全程只在本机进行：不 push、不上传 GitHub / Gitee。
const SELF_UPGRADE_PHASES = {
  idle: { label: "已开启 · 待嗅探", tone: "ok" },
  sniffing: { label: "嗅探中…", tone: "busy" },
  pending_confirm: { label: "待确认候选（已暂停嗅探）", tone: "warn" },
  implementing: { label: "自我迭代中…", tone: "busy" },
  building: { label: "本地构建中…", tone: "busy" },
  pending_update: { label: "新版本待确认", tone: "warn" },
  updating: { label: "正在更新…", tone: "busy" },
  error: { label: "出错", tone: "err" },
};
const selfUpgradeUi = {
  started: false,
  state: null,
  insights: null,
  card: null,
  polling: false,
  timer: null,
  insightsTimer: null,
  lastPhase: "",
  lastPickNotified: "",
  lastPickOpened: "",
  lastUpdateNotified: "",
  lastUpdateOpened: "",
  lastErrorNotified: "",
  toggleBusy: false,
  insightsBusy: false,
  todos: null,
  todoPolling: false,
  todoModal: null,
};
const SU_DISMISSED_UPDATE_KEY = "forge.selfUpg.dismissedUpdate";

function suPhaseInfo(st) {
  if (!st) return { label: "检测中…", tone: "" };
  if (!st.available) return { label: "本机源码不可用", tone: "err" };
  if (!st.enabled) return { label: "未开启", tone: "" };
  return SELF_UPGRADE_PHASES[st.phase] || { label: st.phase || "未知状态", tone: "" };
}

function fmtSuFeatureList(item) {
  const feats = Array.isArray(item?.features) ? item.features : [];
  if (!feats.length) return "";
  return `<ul class="su-feats">${feats.map((f) => `<li>${esc(f)}</li>`).join("")}</ul>`;
}

function selfUpgradeProgressInfo(st) {
  if (!st || !st.enabled) return { visible: false };
  const started = Number(st.phaseStartedAt) || 0;
  const secs = started ? Math.max(0, Math.floor((Date.now() - started) / 1000)) : 0;
  const fmtElapsed = (s) => {
    if (s < 60) return `${s} 秒`;
    return `${Math.floor(s / 60)} 分 ${String(s % 60).padStart(2, "0")} 秒`;
  };
  switch (st.phase) {
    case "sniffing":
      return { visible: true, pct: 18, active: true, tone: "busy", label: "① 嗅探新技术 / 新功能", sub: `已用时 ${fmtElapsed(secs)}` };
    case "pending_confirm":
      return { visible: true, pct: 30, active: false, tone: "warn", label: "② 待你勾选更新待办（已暂停嗅探）", sub: "在待办清单里勾选功能后点「开始迭代所选」" };
    case "implementing":
      return { visible: true, pct: 55, active: true, tone: "busy", label: "③ 自我迭代中（本地修改代码）", sub: `已用时 ${fmtElapsed(secs)} · 单轮最多等待 60 分钟` };
    case "building":
      return { visible: true, pct: 80, active: true, tone: "busy", label: "④ 本地构建新版本", sub: `已用时 ${fmtElapsed(secs)}` };
    case "pending_update":
      return { visible: true, pct: 100, active: false, tone: "ok", label: "⑤ 新版本已构建，待你确认更新", sub: "对应待办已标记为已办" };
    case "updating":
      return { visible: true, pct: 100, active: true, tone: "busy", label: "正在本机替换应用并重启", sub: "" };
    default:
      return { visible: false };
  }
}

function applyProgressDom(root, prefix, st) {
  if (!root) return;
  const box = root.querySelector(`#${prefix}Progress`);
  const labelEl = root.querySelector(`#${prefix}ProgressLabel`);
  const pctEl = root.querySelector(`#${prefix}ProgressPct`);
  const barEl = root.querySelector(`#${prefix}ProgressBar`);
  const info = selfUpgradeProgressInfo(st);
  if (!box || !barEl) return;
  box.hidden = !info.visible;
  if (!info.visible) return;
  if (labelEl) {
    labelEl.textContent = info.sub ? `${info.label} · ${info.sub}` : info.label;
  }
  if (pctEl) pctEl.textContent = `${info.pct}%`;
  barEl.style.width = `${info.pct}%`;
  barEl.className = `su-progress-bar ${info.active ? "active" : ""} ${info.tone || ""}`;
}

function todoCountsFromList(todos) {
  const c = { all: 0, todo: 0, running: 0, done: 0, failed: 0, selected: 0 };
  for (const t of Array.isArray(todos) ? todos : []) {
    c.all += 1;
    const s = t.status || "todo";
    if (s === "running" || s === "done" || s === "failed") c[s] += 1;
    else c.todo += 1;
    if (t.selected && (s === "todo" || s === "failed")) c.selected += 1;
  }
  return c;
}

function renderSelfUpgradeCard() {
  const overlay = selfUpgradeUi.card;
  if (!overlay || !overlay.isConnected) return;
  const st = selfUpgradeUi.state;
  const box = overlay.querySelector("#setSelfUpgrade");
  const phase = overlay.querySelector("#suPhase");
  const msg = overlay.querySelector("#suMsg");
  const detail = overlay.querySelector("#suDetail");
  const source = overlay.querySelector("#suSource");
  const viewBtn = overlay.querySelector("#suViewBtn");
  const sniffBtn = overlay.querySelector("#suSniffNow");
  const todoBtn = overlay.querySelector("#suTodoBtn");
  if (!box) return;
  if (!st) {
    if (phase) phase.textContent = "检测中…";
    return;
  }
  if (!selfUpgradeUi.toggleBusy) {
    box.checked = !!st.enabled;
    box.disabled = !st.available;
  }
  const info = suPhaseInfo(st);
  if (phase) {
    phase.textContent = info.label;
    phase.className = `su-badge ${info.tone || ""}`;
  }
  if (msg) {
    msg.textContent = st.message || (st.available
      ? "开启后会在本机持续嗅探新技术 / 新功能，发现候选会暂停嗅探并提示你确认。"
      : "未检测到本地 Forge 源码目录：自升级只支持在本机源码构建的 Forge 中使用。");
  }
  if (detail) {
    const d = String(st.detail || "").trim();
    detail.hidden = !d;
    detail.textContent = d;
  }
  if (source) {
    source.textContent = st.available && st.sourceDir ? `本机源码：${st.sourceDir}` : "";
  }
  applyProgressDom(overlay, "su", st);
  if (todoBtn) {
    const todos = selfUpgradeUi.todos?.todos || [];
    const c = todoCountsFromList(todos);
    const parts = [`待办 ${c.todo}`];
    if (c.failed) parts.push(`失败 ${c.failed}`);
    if (c.running) parts.push(`进行中 ${c.running}`);
    parts.push(`已办 ${c.done}`);
    todoBtn.textContent = `更新待办（${parts.join(" · ")}）`;
    todoBtn.classList.toggle("has-failed", c.failed > 0);
  }
  if (viewBtn) {
    if (st.phase === "pending_update") {
      viewBtn.hidden = false;
      viewBtn.textContent = `查看新版本${st.newVersion ? ` v${st.newVersion}` : ""}`;
    } else {
      viewBtn.hidden = true;
    }
  }
  if (sniffBtn) {
    const show = !!st.enabled && !!st.available && ["idle", "error"].includes(st.phase);
    sniffBtn.hidden = !show;
    sniffBtn.disabled = !show;
  }
  const errEl = overlay.querySelector("#suError");
  if (errEl) {
    const err = String(st.error || "").trim();
    errEl.hidden = !err;
    errEl.textContent = err;
  }
  if (S.toolsOpen && S.toolPage === "tasks") {
    scheduleTaskCenterRender();
    renderTaskCenterSelfExtras();
  }
}

function renderLocalInsightsCard() {
  const overlay = selfUpgradeUi.card;
  if (!overlay || !overlay.isConnected) return;
  const ins = selfUpgradeUi.insights;
  const bug = overlay.querySelector("#setBugCollect");
  const wheel = overlay.querySelector("#setWheelCollect");
  const count = overlay.querySelector("#suInsightsCount");
  if (!ins) return;
  if (!selfUpgradeUi.insightsBusy) {
    if (bug) bug.checked = ins.bugCollect !== false;
    if (wheel) wheel.checked = ins.wheelCollect !== false;
  }
  if (count) {
    count.textContent = `本机已记录 ${ins.bugsCount || 0} 条 bug · 已沉淀 ${ins.wheelsCount || 0} 个优秀轮子（仅本机，不上传）`;
  }
}

async function refreshLocalInsights() {
  try {
    const r = await invoke("local_insights_state");
    if (r && typeof r === "object") {
      selfUpgradeUi.insights = r;
      renderLocalInsightsCard();
    }
  } catch (_) {}
}

/** 阶段变化时发通知 / 自动弹窗；确认前（pending_*）绝不继续嗅探，由后端状态机保证。 */
function handleSelfUpgradeState(st) {
  if (!st || typeof st !== "object") return;
  selfUpgradeUi.state = st;
  renderSelfUpgradeCard();
  const prevPhase = selfUpgradeUi.lastPhase;
  selfUpgradeUi.lastPhase = st.phase || "";
  // 嗅探 / 迭代 / 构建 / 更新各阶段切换都发系统通知，方便在后台时也知道进度；
  // 按用户要求不再自动弹出更新弹窗，结果都汇总到「更新待办」清单里。
  if (st.phase !== prevPhase) {
    if (st.phase === "sniffing") {
      notifyDone("自升级开始嗅探", "正在本机嗅探新技术 / 新功能，发现后会加入更新待办（不会上传 GitHub）");
    } else if (st.phase === "implementing") {
      const n = Array.isArray(st.selectedIds) ? st.selectedIds.length : 0;
      notifyDone("自升级开始自我迭代", `正在本机实现待办中的 ${n || "新"} 项功能并构建（不会上传 GitHub）`);
    } else if (st.phase === "building") {
      notifyDone("自升级开始本地构建", `正在本机构建新版本${st.newVersion ? ` v${st.newVersion}` : ""}…`);
    } else if (st.phase === "updating") {
      notifyDone("自升级正在更新版本", "正在本机替换应用并重启…");
    }
    refreshSelfUpgradeTodos();
  }
  if (st.phase === "pending_confirm" && st.proposalId) {
    const n = Array.isArray(st.items) ? st.items.length : 0;
    if (selfUpgradeUi.lastPickNotified !== st.proposalId) {
      selfUpgradeUi.lastPickNotified = st.proposalId;
      notifyDone(`自升级发现 ${n} 项新候选`, "已加入「更新待办」并暂停嗅探，请到左侧「任务中心 → 待办」勾选要更新的功能");
    }
  } else if (st.phase === "pending_update") {
    const v = st.newVersion || "新版本";
    if (selfUpgradeUi.lastUpdateNotified !== v) {
      selfUpgradeUi.lastUpdateNotified = v;
      notifyDone(`自升级新版本 v${v} 已就绪`, "相关待办已标记为已办；请到左侧「任务中心 → 待办」查看并确认更新");
    }
  } else if (st.phase === "error" && st.error) {
    const key = `${st.proposalId || ""}|${st.error}`;
    if (selfUpgradeUi.lastErrorNotified !== key) {
      selfUpgradeUi.lastErrorNotified = key;
      notifyDone("自升级失败", String(st.error).split("\n")[0]);
    }
  } else if (st.phase === "idle" && prevPhase && prevPhase !== "idle") {
    // 接着继续嗅探（如果已开启且到时间）
    if (st.enabled) refreshLocalInsights();
  }
}

async function refreshSelfUpgradeState() {
  if (selfUpgradeUi.polling) return;
  selfUpgradeUi.polling = true;
  try {
    const st = await invoke("self_upgrade_state");
    if (st && typeof st === "object") handleSelfUpgradeState(st);
  } catch (_) {
    /* 浏览器预览 / 桩缺失：静默跳过，不影响其它功能 */
  } finally {
    selfUpgradeUi.polling = false;
  }
}

async function refreshSelfUpgradeTodos() {
  if (selfUpgradeUi.todoPolling) return;
  selfUpgradeUi.todoPolling = true;
  try {
    const r = await invoke("self_upgrade_todos");
    if (r && typeof r === "object") {
      selfUpgradeUi.todos = r;
      renderSelfUpgradeCard();
      updateTaskCenterUi();
      if (!(S.toolsOpen && S.toolPage === "tasks")) {
        // 任务中心未打开时也刷新侧栏徽标，但不重绘页面
      }
      scheduleTaskCenterRender();
      renderTaskCenterSelfExtras();
      if (selfUpgradeUi.todoModal?.overlay?.isConnected) selfUpgradeUi.todoModal.refresh();
    }
  } catch (_) {
    /* 浏览器预览 / 桩缺失：静默跳过 */
  } finally {
    selfUpgradeUi.todoPolling = false;
  }
}

function showSelfUpgradePickModal(st) {
  if (!st || st.phase !== "pending_confirm" || !Array.isArray(st.items) || !st.items.length) return;
  document.querySelector(".su-pick-overlay")?.remove();
  const items = st.items;
  const overlay = document.createElement("div");
  overlay.className = "overlay su-pick-overlay";
  overlay.innerHTML = `
    <div class="modal su-modal">
      <div class="modal-head">
        <h2>自升级 · 选择要迭代的新功能</h2>
        <button class="icon-btn" id="suPickClose">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="su-lead">
          嗅探到以下新技术 / 新功能候选，<b>已暂停嗅探</b>。请勾选要交给本地 Claude 实现的项目（可多选）；
          确认后只会在本机修改代码并构建，构建完成后会弹窗介绍新功能，再次经你确认后才更新版本。
          <b>全程不上传 GitHub。</b>
        </div>
        <div class="su-pick-tools">
          <button class="btn-sm" type="button" id="suPickAll">全选</button>
          <button class="btn-sm" type="button" id="suPickNone">清空</button>
          <span class="su-pick-hint">共 ${items.length} 项候选</span>
        </div>
        <div class="su-item-list">
          ${items.map((it) => `
            <label class="su-item">
              <input type="checkbox" class="su-pick" value="${esc(it.id)}" />
              <div class="su-item-main">
                <div class="su-item-head">
                  <b>${esc(it.title)}</b>
                  ${it.effort ? `<span class="su-tag">${esc(it.effort)}</span>` : ""}
                  ${it.source ? `<span class="su-tag subtle">${esc(it.source)}</span>` : ""}
                </div>
                ${it.summary ? `<div class="su-item-summary">${esc(it.summary)}</div>` : ""}
                ${fmtSuFeatureList(it)}
                ${Array.isArray(it.changes) && it.changes.length ? `<div class="su-item-changes">预计改动：${it.changes.map((c) => esc(c)).join("；")}</div>` : ""}
              </div>
            </label>
          `).join("")}
        </div>
      </div>
      <div class="modal-foot su-foot">
        <span class="su-foot-info" id="suPickCount">已选 0 / ${items.length} 项</span>
        <div class="su-foot-right">
          <button class="btn" id="suPickDismiss" type="button">暂不迭代</button>
          <button class="btn btn-primary" id="suPickConfirm" type="button" disabled>确认迭代</button>
        </div>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const boxes = Array.from(overlay.querySelectorAll(".su-pick"));
  const confirmBtn = overlay.querySelector("#suPickConfirm");
  const countEl = overlay.querySelector("#suPickCount");
  const selectedIds = () => boxes.filter((b) => b.checked).map((b) => b.value);
  const sync = () => {
    const n = selectedIds().length;
    if (countEl) countEl.textContent = `已选 ${n} / ${items.length} 项`;
    if (confirmBtn) {
      confirmBtn.disabled = n === 0;
      confirmBtn.textContent = n ? `确认迭代（${n} 项）` : "确认迭代";
    }
  };
  boxes.forEach((b) => b.addEventListener("change", sync));
  overlay.querySelector("#suPickAll")?.addEventListener("click", () => {
    boxes.forEach((b) => { b.checked = true; });
    sync();
  });
  overlay.querySelector("#suPickNone")?.addEventListener("click", () => {
    boxes.forEach((b) => { b.checked = false; });
    sync();
  });
  const close = () => overlay.remove();
  overlay.querySelector("#suPickClose").onclick = close;
  overlay.onclick = (e) => { if (e.target === overlay) close(); };
  overlay.querySelector("#suPickDismiss").onclick = async () => {
    const btn = overlay.querySelector("#suPickDismiss");
    btn.disabled = true;
    try {
      const next = await invoke("self_upgrade_dismiss");
      close();
      handleSelfUpgradeState(next);
      toast("已跳过本次候选，稍后会继续嗅探新技术 / 新功能", "success");
    } catch (e) {
      btn.disabled = false;
      toast(`跳过失败：${e}`, "error");
    }
  };
  confirmBtn.onclick = async () => {
    const ids = selectedIds();
    if (!ids.length) return;
    confirmBtn.disabled = true;
    confirmBtn.textContent = "正在确认…";
    try {
      const next = await invoke("self_upgrade_confirm", { selectedIds: ids });
      close();
      handleSelfUpgradeState(next);
      toast(`已确认 ${ids.length} 项，开始本机自我迭代（完成后会弹窗介绍新功能）`, "success");
    } catch (e) {
      confirmBtn.disabled = false;
      confirmBtn.textContent = `确认迭代（${ids.length} 项）`;
      toast(`确认失败：${e}`, "error");
    }
  };
  sync();
}

// ---------- 更新待办清单：持久化、可勾选、按 功能 / 工具 / Bug 修复 / 优化 分 tab ----------
const SU_TODO_TABS = [
  { id: "all", label: "全部" },
  { id: "feature", label: "新功能" },
  { id: "tool", label: "工具" },
  { id: "bugfix", label: "Bug 修复" },
  { id: "optimize", label: "优化" },
];
const SU_TODO_STATUS_LABEL = { todo: "待办", running: "进行中", done: "已办", failed: "失败" };
const SU_TODO_CAT_LABEL = { feature: "新功能", tool: "工具", bugfix: "Bug 修复", optimize: "优化" };
function suTodoCategory(t) {
  const c = String(t?.category || "").toLowerCase();
  return ["feature", "tool", "bugfix", "optimize"].includes(c) ? c : "feature";
}

function showSelfUpgradeTodoModal() {
  document.querySelector(".su-todo-overlay, .su-pick-overlay")?.remove();
  const overlay = document.createElement("div");
  overlay.className = "overlay su-todo-overlay";
  overlay.innerHTML = `
    <div class="modal su-todo-modal">
      <div class="modal-head">
        <h2>自升级 · 更新待办</h2>
        <button class="icon-btn" id="suTodoClose">${icon("x", 16)}</button>
      </div>
      <div class="modal-body su-todo-body">
        <div class="su-todo-top">
          <div class="su-progress" id="suTodoProgress" hidden>
            <div class="su-progress-head">
              <span class="su-progress-label" id="suTodoProgressLabel"></span>
              <span class="su-progress-pct" id="suTodoProgressPct"></span>
            </div>
            <div class="su-progress-track"><div class="su-progress-bar" id="suTodoProgressBar"></div></div>
          </div>
          <div id="suTodoBanner"></div>
        </div>
        <div class="su-todo-tabs" id="suTodoTabs"></div>
        <div class="su-todo-tools">
          <button class="btn-sm" id="suTodoSelectAll" type="button">全选当前标签待办</button>
          <button class="btn-sm" id="suTodoClearSel" type="button">清空勾选</button>
          <span class="su-todo-stats" id="suTodoStats"></span>
        </div>
        <div class="su-todo-list" id="suTodoList"><div class="su-log-empty">加载中…</div></div>
      </div>
      <div class="modal-foot su-foot">
        <span class="su-foot-info">待办与结果持久保存在本机，不进版本包、不上传 GitHub</span>
        <div class="su-foot-right">
          <button class="btn" id="suTodoLater" type="button" hidden>稍后 / 继续嗅探</button>
          <button class="btn btn-primary" id="suTodoStart" type="button" disabled>开始迭代所选</button>
        </div>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const tabsEl = overlay.querySelector("#suTodoTabs");
  const listEl = overlay.querySelector("#suTodoList");
  const bannerEl = overlay.querySelector("#suTodoBanner");
  const statsEl = overlay.querySelector("#suTodoStats");
  const startBtn = overlay.querySelector("#suTodoStart");
  const laterBtn = overlay.querySelector("#suTodoLater");
  let activeTab = "all";
  let busy = false;
  let timer = 0;

  const close = () => {
    clearInterval(timer);
    document.removeEventListener("keydown", onKey, true);
    if (selfUpgradeUi.todoModal?.overlay === overlay) selfUpgradeUi.todoModal = null;
    overlay.remove();
  };
  const onKey = (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  };
  document.addEventListener("keydown", onKey, true);
  overlay.querySelector("#suTodoClose").onclick = close;
  overlay.onclick = (e) => { if (e.target === overlay) close(); };

  const todoList = () => (Array.isArray(selfUpgradeUi.todos?.todos) ? selfUpgradeUi.todos.todos : []);
  const canSelectStatus = (s) => s === "todo" || s === "failed";
  const selectedIds = () => todoList().filter((t) => t.selected && canSelectStatus(t.status || "todo")).map((t) => t.id);
  const filteredTodos = () => {
    const all = todoList();
    return activeTab === "all" ? all : all.filter((t) => suTodoCategory(t) === activeTab);
  };

  const applyTodos = (r) => {
    if (r && typeof r === "object" && Array.isArray(r.todos)) selfUpgradeUi.todos = r;
  };

  const toggleOne = async (id, selected) => {
    const r = await invoke("self_upgrade_todo_toggle", { id, selected });
    applyTodos(r);
    renderSelfUpgradeCard();
  };

  const render = () => {
    if (!overlay.isConnected) return;
    const st = selfUpgradeUi.state || {};
    const todos = todoList();
    const counts = todoCountsFromList(todos);
    const tabCounts = { all: todos.length, feature: 0, tool: 0, bugfix: 0, optimize: 0 };
    for (const t of todos) tabCounts[suTodoCategory(t)] += 1;
    tabsEl.innerHTML = SU_TODO_TABS.map((tab) => `
      <button class="su-todo-tab ${activeTab === tab.id ? "active" : ""}" type="button" data-tab="${tab.id}">
        ${esc(tab.label)}<span class="su-todo-tab-count">${tabCounts[tab.id] || 0}</span>
      </button>`).join("");
    tabsEl.querySelectorAll(".su-todo-tab").forEach((b) => {
      b.onclick = () => { activeTab = b.dataset.tab || "all"; render(); };
    });

    applyProgressDom(overlay, "suTodo", st);
    let banner = "";
    if (st.phase === "pending_update") {
      banner = `<div class="su-todo-banner ok">${icon("sparkles", 14)}<span>新版本${st.newVersion ? ` v${esc(st.newVersion)}` : ""} 已在本机构建完成，对应待办已标记为已办。</span><button class="btn-sm primary" id="suTodoIntroBtn" type="button">查看新功能并确认更新</button></div>`;
    } else if (st.phase === "pending_confirm") {
      banner = `<div class="su-todo-banner warn">${icon("info", 14)}<span>新候选已加入待办并<b>暂停嗅探</b>：勾选要更新的功能后点「开始迭代所选」；也可以点「稍后 / 继续嗅探」保留待办继续定时嗅探。</span></div>`;
    } else if (["sniffing", "implementing", "building", "updating"].includes(st.phase)) {
      banner = `<div class="su-todo-banner busy"><span class="spinner"></span><span>${esc(st.message || "自升级任务进行中…")}${st.detail ? ` · ${esc(st.detail)}` : ""}</span></div>`;
    } else if (st.phase === "error") {
      banner = `<div class="su-todo-banner err">${icon("triangle-alert", 14)}<span>${esc(st.error || "自升级任务失败，可在失败项上点「重新推进」")}</span></div>`;
    } else if (!st.enabled) {
      banner = `<div class="su-todo-banner warn">${icon("info", 14)}<span>自升级开关未开启：请先在设置里开启自升级，才能开始自我迭代。</span></div>`;
    }
    bannerEl.innerHTML = banner;
    overlay.querySelector("#suTodoIntroBtn")?.addEventListener("click", () => {
      const cur = selfUpgradeUi.state;
      close();
      showSelfUpgradeIntroModal(cur);
    });

    statsEl.textContent = `待办 ${counts.todo} · 进行中 ${counts.running} · 已办 ${counts.done} · 失败 ${counts.failed}`;
    const list = filteredTodos();
    if (!list.length) {
      listEl.innerHTML = `<div class="su-log-empty">${todos.length ? "这个分类下还没有待办。" : "还没有嗅探项。开启自升级并开始嗅探后，候选会自动加入这里。"}</div>`;
    } else {
      listEl.innerHTML = list.map((t) => {
        const cat = suTodoCategory(t);
        const status = t.status || "todo";
        const can = canSelectStatus(status);
        const feats = Array.isArray(t.features) ? t.features : [];
        return `<div class="su-todo-row status-${esc(status)}" data-id="${esc(t.id)}">
          <input type="checkbox" class="su-todo-check" data-id="${esc(t.id)}" ${t.selected ? "checked" : ""} ${can ? "" : "disabled"} />
          <div class="su-todo-main">
            <div class="su-todo-head">
              <b>${esc(t.title)}</b>
              <span class="su-todo-status ${esc(status)}">${esc(SU_TODO_STATUS_LABEL[status] || status)}</span>
              <span class="su-tag">${esc(SU_TODO_CAT_LABEL[cat] || cat)}</span>
              ${t.effort ? `<span class="su-tag subtle">${esc(t.effort)}</span>` : ""}
              ${Number(t.attempts) > 0 ? `<span class="su-todo-attempts">已尝试 ${Number(t.attempts)} 次</span>` : ""}
            </div>
            ${t.summary ? `<div class="su-item-summary">${esc(t.summary)}</div>` : ""}
            ${feats.length ? fmtSuFeatureList({ features: feats }) : ""}
            ${status === "failed" && t.lastError ? `<div class="su-todo-error">失败原因：${esc(t.lastError)}</div>` : ""}
            ${status === "running" ? `<div class="su-todo-running"><span class="spinner"></span> 正在本机实现 / 构建…</div>` : ""}
            ${status === "done" ? `<div class="su-todo-done">已办${t.newVersion ? ` · v${esc(t.newVersion)}` : ""}${t.completedAt ? ` · ${esc(fmtSuLogDate(t.completedAt))}` : ""}${t.result ? ` · ${esc(String(t.result).split("\n")[0].slice(0, 120))}` : ""}</div>` : ""}
          </div>
          ${status === "failed" ? `<button class="btn-sm su-todo-retry" type="button" data-retry="${esc(t.id)}">重新推进</button>` : ""}
        </div>`;
      }).join("");
      listEl.querySelectorAll(".su-todo-check").forEach((cb) => {
        cb.addEventListener("change", async () => {
          const id = cb.dataset.id;
          const want = !!cb.checked;
          cb.disabled = true;
          try {
            await toggleOne(id, want);
            render();
          } catch (e) {
            cb.checked = !want;
            cb.disabled = false;
            toast(`保存勾选失败：${e}`, "error");
          }
        });
      });
      listEl.querySelectorAll(".su-todo-retry").forEach((btn) => {
        btn.addEventListener("click", async () => {
          if (busy) return;
          busy = true;
          btn.disabled = true;
          btn.textContent = "正在重新推进…";
          try {
            const next = await invoke("self_upgrade_todo_retry", { id: btn.dataset.retry });
            if (next && typeof next === "object") handleSelfUpgradeState(next);
            await refreshSelfUpgradeTodos();
            render();
            toast("已重新推进该失败项，开始在本机迭代", "success");
          } catch (e) {
            btn.disabled = false;
            btn.textContent = "重新推进";
            toast(`重新推进失败：${e}`, "error");
          } finally {
            busy = false;
          }
        });
      });
    }

    const active = ["sniffing", "implementing", "building", "updating"].includes(st.phase);
    const sel = selectedIds().length;
    startBtn.disabled = busy || sel === 0 || !st.enabled || active;
    startBtn.textContent = sel ? `开始迭代所选（${sel} 项）` : "开始迭代所选";
    laterBtn.hidden = st.phase !== "pending_confirm";
    laterBtn.disabled = busy || !st.enabled;
  };

  overlay.querySelector("#suTodoSelectAll").onclick = async () => {
    if (busy) return;
    busy = true;
    try {
      for (const t of filteredTodos()) {
        if (!t.selected && canSelectStatus(t.status || "todo")) await toggleOne(t.id, true);
      }
    } catch (e) {
      toast(`勾选失败：${e}`, "error");
    } finally {
      busy = false;
      await refreshSelfUpgradeTodos();
      render();
    }
  };
  overlay.querySelector("#suTodoClearSel").onclick = async () => {
    if (busy) return;
    busy = true;
    try {
      for (const t of todoList()) {
        if (t.selected && canSelectStatus(t.status || "todo")) await toggleOne(t.id, false);
      }
    } catch (e) {
      toast(`取消勾选失败：${e}`, "error");
    } finally {
      busy = false;
      await refreshSelfUpgradeTodos();
      render();
    }
  };
  startBtn.onclick = async () => {
    const ids = selectedIds();
    if (!ids.length || busy) return;
    busy = true;
    startBtn.disabled = true;
    startBtn.textContent = "正在开始…";
    try {
      const next = await invoke("self_upgrade_todo_start", { ids });
      if (next && typeof next === "object") handleSelfUpgradeState(next);
      await refreshSelfUpgradeTodos();
      render();
      toast(`已开始迭代所选 ${ids.length} 项待办，进度见进度条`, "success");
    } catch (e) {
      toast(`无法开始迭代：${e}`, "error");
    } finally {
      busy = false;
      render();
    }
  };
  laterBtn.onclick = async () => {
    if (busy) return;
    busy = true;
    try {
      const next = await invoke("self_upgrade_dismiss");
      if (next && typeof next === "object") handleSelfUpgradeState(next);
      await refreshSelfUpgradeTodos();
      render();
      toast("已保留待办，稍后将继续嗅探");
    } catch (e) {
      toast(`操作失败：${e}`, "error");
    } finally {
      busy = false;
      render();
    }
  };

  selfUpgradeUi.todoModal = { overlay, refresh: render };
  refreshSelfUpgradeTodos();
  refreshSelfUpgradeState();
  render();
  timer = setInterval(() => {
    if (!overlay.isConnected) return;
    refreshSelfUpgradeState();
    refreshSelfUpgradeTodos();
    render();
  }, 1200);
}

function showSelfUpgradeIntroModal(st) {
  if (!st || st.phase !== "pending_update") return;
  document.querySelector(".su-intro-overlay")?.remove();
  const sel = Array.isArray(st.selectedIds) ? st.selectedIds : [];
  const items = (Array.isArray(st.items) ? st.items : []).filter((it) => sel.includes(it.id));
  const shown = items.length ? items : (Array.isArray(st.intro) ? st.intro.map((t) => ({ title: t, summary: "", features: [] })) : []);
  const overlay = document.createElement("div");
  overlay.className = "overlay su-intro-overlay";
  overlay.innerHTML = `
    <div class="modal su-modal">
      <div class="modal-head">
        <h2>自升级 · 新功能已就绪</h2>
        <button class="icon-btn" id="suIntroClose">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="su-intro-head">
          <span class="su-ver-badge">v${esc(st.oldVersion || "?")} → v${esc(st.newVersion || "?")}</span>
          <span class="su-intro-sub">本机实现并构建完成 · 尚未替换当前版本</span>
        </div>
        <div class="su-lead">
          以下新功能已在本机实现并构建完成。确认后才会替换本地 Forge.app 并重启；
          <b>不会上传 GitHub</b>。点「稍后」可暂时保留当前版本，之后在设置里仍可查看并确认更新。
        </div>
        <div class="su-intro-list">
          ${shown.map((it) => `
            <div class="su-feature-card">
              <div class="su-feature-title">${icon("sparkles", 14)}<span>${esc(it.title)}</span></div>
              ${it.summary ? `<div class="su-feature-sum">${esc(it.summary)}</div>` : ""}
              ${fmtSuFeatureList(it)}
            </div>
          `).join("")}
        </div>
        ${st.result ? `<details class="su-result"><summary>查看实现摘要</summary><pre>${esc(st.result)}</pre></details>` : ""}
        ${st.error ? `<div class="su-error">${esc(st.error)}</div>` : ""}
      </div>
      <div class="modal-foot su-foot">
        <span class="su-foot-info">只在本机替换应用并重启，不上传任何内容</span>
        <div class="su-foot-right">
          <button class="btn" id="suIntroLater" type="button">稍后</button>
          <button class="btn btn-primary" id="suIntroConfirm" type="button">确认并更新版本</button>
        </div>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const close = () => overlay.remove();
  overlay.querySelector("#suIntroClose").onclick = close;
  overlay.onclick = (e) => { if (e.target === overlay) close(); };
  overlay.querySelector("#suIntroLater").onclick = () => {
    try {
      if (st.newVersion) localStorage.setItem(SU_DISMISSED_UPDATE_KEY, st.newVersion);
    } catch (_) {}
    close();
    toast("已暂缓更新，可在设置 → 自升级里再次查看新版本");
  };
  overlay.querySelector("#suIntroConfirm").onclick = async () => {
    const btn = overlay.querySelector("#suIntroConfirm");
    btn.disabled = true;
    btn.textContent = "正在准备更新…";
    try {
      const next = await invoke("self_upgrade_install_update");
      close();
      handleSelfUpgradeState(next);
      toast("正在本机替换新版本并重启…", "success");
      setTimeout(() => {
        invoke("quit_app").catch(() => {});
      }, 650);
    } catch (e) {
      btn.disabled = false;
      btn.textContent = "确认并更新版本";
      toast(`更新失败：${e}`, "error");
    }
  };
}

// ---------- 本地嗅探日志查看器（只读本机应用数据目录，不进版本包、不上传 GitHub） ----------
const SU_LOG_STATUS_LABEL = {
  running: "进行中", waiting_confirm: "待确认候选", implementing: "自我迭代中",
  building: "构建中", pending_update: "新版本待确认", updating: "更新中",
  dismissed: "已跳过", error: "出错", done: "已完成", retried: "已重新推进", no_new: "无新增候选",
};
const SU_LOG_KIND_LABEL = {
  reason: "触发原因", prompt: "提示词", context: "本地上下文", thinking: "思考过程",
  text: "模型输出", tool: "工具调用", notice: "过程提示", result: "阶段结果",
  candidates: "发现候选", selection: "用户选择", decision: "用户决定", error: "错误",
  build: "构建过程", summary: "改进总结", update: "版本更新", version: "版本 / 变更记录",
  system: "系统",
};
const SU_LOG_PHASE_LABEL = {
  sniff: "嗅探", select: "确认", implement: "自我迭代", build: "构建", update: "更新", system: "系统",
};

function fmtSuLogDate(ms) {
  if (!ms) return "";
  const d = new Date(Number(ms));
  if (isNaN(d)) return "";
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

function showSelfUpgradeLogsModal() {
  document.querySelector(".su-logs-overlay")?.remove();
  const overlay = document.createElement("div");
  overlay.className = "overlay su-logs-overlay";
  overlay.innerHTML = `
    <div class="modal su-logs-modal">
      <div class="modal-head">
        <h2>自升级嗅探日志</h2>
        <button class="icon-btn" id="suLogsClose">${icon("x", 16)}</button>
      </div>
      <div class="modal-body su-logs-body">
        <div class="su-logs-toolbar">
          <span class="su-logs-note">${icon("lock", 12)} 仅保存在本机应用数据目录：不进版本包、不上传 GitHub</span>
          <button class="btn-sm" id="suLogsRefresh" type="button">刷新</button>
          <button class="btn-sm" id="suLogsOpenDir" type="button">打开日志目录</button>
        </div>
        <div class="su-logs-layout">
          <div class="su-logs-list" id="suLogsList">
            <div class="su-log-empty">加载中…</div>
          </div>
          <div class="su-log-detail" id="suLogDetail">
            <div class="su-log-empty">加载中…</div>
          </div>
        </div>
      </div>
      <div class="modal-foot su-foot">
        <span class="su-foot-info">详细记录：为什么嗅探、思考了什么、用了哪些工具、发现了什么、你选了什么、改进了什么、如何构建与更新</span>
        <div class="su-foot-right"><button class="btn btn-primary" id="suLogsOk" type="button">关闭</button></div>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  const listEl = overlay.querySelector("#suLogsList");
  const detailEl = overlay.querySelector("#suLogDetail");
  const refreshBtn = overlay.querySelector("#suLogsRefresh");
  let logs = [];
  let logsDir = "";
  let selectedId = "";
  let lastLoadedId = "";
  let lastLoadedUpdatedAt = 0;
  let timer = 0;

  const close = () => {
    clearInterval(timer);
    document.removeEventListener("keydown", onKey, true);
    overlay.remove();
  };
  const onKey = (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  };
  document.addEventListener("keydown", onKey, true);
  overlay.querySelector("#suLogsClose").onclick = close;
  overlay.querySelector("#suLogsOk").onclick = close;
  overlay.onclick = (e) => { if (e.target === overlay) close(); };

  const retryFailedLog = async (id, btn) => {
    if (!id) return;
    const oldText = btn?.textContent || "重新推进";
    if (btn) {
      btn.disabled = true;
      btn.textContent = "正在重新推进…";
    }
    try {
      const next = await invoke("self_upgrade_retry_log", { id });
      if (next && typeof next === "object") handleSelfUpgradeState(next);
      await refreshSelfUpgradeTodos();
      toast("已重新推进失败项，开始新的本地尝试", "success");
      await loadLogs(true);
    } catch (e) {
      if (btn) {
        btn.disabled = false;
        btn.textContent = oldText;
      }
      toast(`重新推进失败：${e}`, "error");
    }
  };

  const renderList = () => {
    if (!logs.length) {
      listEl.innerHTML = `<div class="su-log-empty">还没有嗅探日志。开启自升级并开始嗅探 / 自我迭代后，这里会记录完整过程。</div>`;
      return;
    }
    listEl.innerHTML = logs.map((l) => `
      <div class="su-log-row ${l.id === selectedId ? "active" : ""}" role="button" tabindex="0" data-log-id="${esc(l.id)}">
        <div class="su-log-row-top">
          <span class="su-log-title">${esc(l.title || "自升级记录")}</span>
          <span class="su-log-status ${esc(l.status || "")}">${esc(SU_LOG_STATUS_LABEL[l.status] || l.status || "")}</span>
        </div>
        <div class="su-log-row-meta">${esc(fmtSuLogDate(l.createdAt))}${l.newVersion ? ` · v${esc(l.newVersion)}` : ""} · ${Number(l.eventCount) || 0} 条记录</div>
        ${l.summary ? `<div class="su-log-row-sum">${esc(l.summary)}</div>` : ""}
        ${l.status === "error" ? `<button class="btn-sm su-log-row-retry" type="button" data-retry-log="${esc(l.id)}">重新推进</button>` : ""}
      </div>`).join("");
    listEl.querySelectorAll(".su-log-row").forEach((row) => {
      row.onclick = (e) => {
        if (e.target.closest("[data-retry-log]")) return;
        selectedId = row.dataset.logId || "";
        renderList();
        loadDetail(selectedId, true);
      };
      row.onkeydown = (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          row.click();
        }
      };
    });
    listEl.querySelectorAll("[data-retry-log]").forEach((btn) => {
      btn.onclick = (e) => {
        e.stopPropagation();
        retryFailedLog(btn.dataset.retryLog || "", btn);
      };
    });
  };

  const renderDetail = (data, resetScroll) => {
    const meta = data?.meta || {};
    const events = Array.isArray(data?.events) ? data.events : [];
    const prevScroll = detailEl.scrollTop;
    const head = `
      <div class="su-log-detail-head">
        <div class="su-log-detail-title">
          <b>${esc(meta.title || "自升级记录")}</b>
          <span class="su-log-status ${esc(meta.status || "")}">${esc(SU_LOG_STATUS_LABEL[meta.status] || meta.status || "")}</span>
        </div>
        <div class="su-log-detail-meta">
          ${esc(fmtSuLogDate(meta.createdAt))}
          ${meta.oldVersion ? ` · v${esc(meta.oldVersion)}${meta.newVersion ? ` → v${esc(meta.newVersion)}` : ""}` : ""}
          · ${events.length} 条过程记录
        </div>
        ${meta.summary ? `<div class="su-log-detail-sum">${esc(meta.summary)}</div>` : ""}
        ${meta.status === "error" ? `<div class="su-log-detail-actions"><button class="btn-sm primary su-log-retry" id="suLogRetry" type="button">重新推进失败项</button></div>` : ""}
      </div>`;
    if (!events.length) {
      detailEl.innerHTML = head + `<div class="su-log-empty">这条日志还没有过程记录。</div>`;
    } else {
      detailEl.innerHTML = head + `<div class="su-log-events">${events.map((ev) => `
        <div class="su-log-ev ${esc(ev.kind || "")}">
          <div class="su-log-ev-head">
            <span class="su-log-ev-time">${esc(fmtSuLogDate(ev.at))}</span>
            <span class="su-log-ev-phase">${esc(SU_LOG_PHASE_LABEL[ev.phase] || ev.phase || "")}</span>
            <span class="su-log-ev-kind k-${esc(ev.kind || "")}">${esc(SU_LOG_KIND_LABEL[ev.kind] || ev.kind || "")}</span>
          </div>
          <pre class="su-log-ev-text">${esc(ev.text || "")}</pre>
        </div>`).join("")}</div>`;
    }
    detailEl.querySelector("#suLogRetry")?.addEventListener("click", (e) => {
      retryFailedLog(meta.id, e.currentTarget);
    });
    detailEl.scrollTop = resetScroll ? 0 : prevScroll;
  };

  const loadDetail = async (id, resetScroll = false, force = false) => {
    if (!id) {
      detailEl.innerHTML = `<div class="su-log-empty">选择左侧一条日志查看详细过程。</div>`;
      return;
    }
    const meta = logs.find((l) => l.id === id);
    if (!force && id === lastLoadedId && meta && meta.updatedAt === lastLoadedUpdatedAt) return;
    try {
      const data = await invoke("self_upgrade_log_read", { id });
      if (!overlay.isConnected) return;
      lastLoadedId = id;
      lastLoadedUpdatedAt = data?.meta?.updatedAt || meta?.updatedAt || 0;
      if (data?.dir) logsDir = data.dir;
      renderDetail(data, resetScroll);
    } catch (e) {
      detailEl.innerHTML = `<div class="su-log-empty">读取日志失败：${esc(String(e))}</div>`;
    }
  };

  const loadLogs = async (force = false) => {
    try {
      const r = await invoke("self_upgrade_logs");
      if (!overlay.isConnected) return;
      logs = Array.isArray(r?.logs) ? r.logs : [];
      if (r?.dir) logsDir = r.dir;
      if (!selectedId || !logs.some((l) => l.id === selectedId)) selectedId = logs[0]?.id || "";
      renderList();
      if (selectedId) await loadDetail(selectedId, force || selectedId !== lastLoadedId, force);
    } catch (e) {
      listEl.innerHTML = `<div class="su-log-empty">读取日志列表失败：${esc(String(e))}</div>`;
    }
  };

  refreshBtn.onclick = () => { loadLogs(true); };
  overlay.querySelector("#suLogsOpenDir").onclick = () => {
    if (!logsDir) return toast("还没有日志目录可打开", "error");
    invoke("open_path", { path: logsDir }).catch((e) => toast(`打开日志目录失败：${e}`, "error"));
  };
  loadLogs(true);
  timer = setInterval(() => { if (overlay.isConnected) loadLogs(false); }, 2500);
}

function setupSelfUpgradeSettings(overlay) {
  selfUpgradeUi.card = overlay;
  const box = overlay.querySelector("#setSelfUpgrade");
  const viewBtn = overlay.querySelector("#suViewBtn");
  const sniffBtn = overlay.querySelector("#suSniffNow");
  const bugBox = overlay.querySelector("#setBugCollect");
  const wheelBox = overlay.querySelector("#setWheelCollect");
  const logsBtn = overlay.querySelector("#suLogsBtn");
  logsBtn?.addEventListener("click", () => showSelfUpgradeLogsModal());
  const todoBtn = overlay.querySelector("#suTodoBtn");
  todoBtn?.addEventListener("click", () => showSelfUpgradeTodoModal());
  renderSelfUpgradeCard();
  renderLocalInsightsCard();
  refreshSelfUpgradeState();
  refreshSelfUpgradeTodos();
  refreshLocalInsights();
  box?.addEventListener("change", async () => {
    const want = !!box.checked;
    selfUpgradeUi.toggleBusy = true;
    box.disabled = true;
    try {
      const next = await invoke("self_upgrade_set_enabled", { enabled: want });
      selfUpgradeUi.toggleBusy = false;
      box.disabled = false;
      handleSelfUpgradeState(next);
      toast(want ? "已开启自升级：将在本机嗅探新技术 / 新功能（不上传 GitHub）" : "已关闭自升级", "success");
      if (want) refreshLocalInsights();
    } catch (e) {
      selfUpgradeUi.toggleBusy = false;
      box.checked = !want;
      box.disabled = false;
      toast(`切换自升级失败：${e}`, "error");
    }
  });
  viewBtn?.addEventListener("click", () => {
    const st = selfUpgradeUi.state;
    if (!st) return;
    if (st.phase === "pending_update") {
      showSelfUpgradeIntroModal(st);
    }
  });
  sniffBtn?.addEventListener("click", async () => {
    sniffBtn.disabled = true;
    try {
      const next = await invoke("self_upgrade_sniff_now");
      handleSelfUpgradeState(next);
      toast("已开始嗅探新技术 / 新功能…");
    } catch (e) {
      toast(`无法开始嗅探：${e}`, "error");
      renderSelfUpgradeCard();
    }
  });
  const saveInsights = async () => {
    const wantBug = !!bugBox?.checked;
    const wantWheel = !!wheelBox?.checked;
    selfUpgradeUi.insightsBusy = true;
    try {
      const r = await invoke("local_insights_set", { bugCollect: wantBug, wheelCollect: wantWheel });
      selfUpgradeUi.insightsBusy = false;
      if (r && typeof r === "object") selfUpgradeUi.insights = r;
      renderLocalInsightsCard();
      toast("本地洞察设置已保存（仅本机，不上传）", "success");
    } catch (e) {
      selfUpgradeUi.insightsBusy = false;
      if (bugBox) bugBox.checked = !wantBug;
      if (wheelBox) wheelBox.checked = !wantWheel;
      toast(`保存失败：${e}`, "error");
    }
  };
  bugBox?.addEventListener("change", saveInsights);
  wheelBox?.addEventListener("change", saveInsights);
}

/** 从设置里的「查看候选 / 查看新版本」跳到弹窗时把设置窗关掉（不必保存未改的输入）。 */
function closeSettingsOverlay(overlay) {
  if (selfUpgradeUi.card === overlay) selfUpgradeUi.card = null;
  overlay?.remove();
}

function initSelfUpgrade() {
  if (selfUpgradeUi.started) return;
  selfUpgradeUi.started = true;
  window.addEventListener("error", (e) => {
    reportLocalBug("js-error", e.message || "脚本错误", `${e.filename || ""}:${e.lineno || 0}:${e.colno || 0}`);
  });
  window.addEventListener("unhandledrejection", (e) => {
    const r = e.reason;
    reportLocalBug(
      "unhandled-rejection",
      (r && (r.message || String(r))) || "未处理的 Promise 异常",
      ""
    );
  });
  refreshSelfUpgradeState();
  refreshSelfUpgradeTodos();
  refreshLocalInsights();
  selfUpgradeUi.timer = setInterval(refreshSelfUpgradeState, 1200);
  selfUpgradeUi.todoTimer = setInterval(refreshSelfUpgradeTodos, 1500);
  selfUpgradeUi.insightsTimer = setInterval(refreshLocalInsights, 5000);
}

function openSettings() {
  const overlay = document.createElement("div");
  overlay.className = "overlay";
  const cfg = (ok) => (ok ? "var(--green)" : "var(--muted-2)");
  overlay.innerHTML = `
    <div class="modal" style="width:540px">
      <div class="modal-head">
        <h2>设置</h2>
        <button class="icon-btn" id="closeSettings">${icon("x", 16)}</button>
      </div>
      <div class="modal-body">
        <div class="field">
          <label>界面主题</label>
          <div class="theme-seg">
            ${THEME_MODES.map(
              (m) => `<button class="seg-btn ${themeMode === m ? "on" : ""}" data-theme-mode="${m}">
                <span class="seg-ico">${m === "system" ? icon("sun-moon", 14) : m === "light" ? icon("sun", 14) : icon("moon", 14)}</span>${THEME_LABEL[m]}
              </button>`
            ).join("")}
          </div>
          <div class="field-hint">「跟随系统」会随 macOS / Windows 的外观变化自动切换</div>
        </div>

        <div class="field">
          <label>模型（留空使用默认）</label>
          <input type="text" id="setModel" placeholder="例如：sonnet / opus" value="${esc(S.boot.model || "")}" />
          <div class="field-hint">对应 claude --model 参数</div>
        </div>
        <div class="field">
          <label>Claude CLI 路径（留空自动检测）</label>
          <input type="text" id="setClaude" placeholder="自动检测" value="${esc(S.boot.claudeBin || "")}" />
        </div>
        <div class="field">
          <label>录制全局快捷键</label>
          <div class="dir-row">
            <input type="text" id="setRecordShortcut" readonly data-accel="${esc(S.boot.recordingShortcut || "CommandOrControl+Alt+R")}" value="${esc(fmtRecordShortcut(S.boot.recordingShortcut || "CommandOrControl+Alt+R"))}" placeholder="点击右侧「修改」后按下组合键" />
            <button class="btn-sm" id="captureRecordShortcut" type="button">修改</button>
          </div>
          <div class="field-hint" id="recordShortcutHint">全局生效（Forge 不在前台也能触发）；组合键需包含修饰键，修改后点「保存」生效</div>
        </div>

        <div class="field">
          <label>对话验收（本地离线检查）</label>
          <label class="su-check"><input type="checkbox" id="setVerifyAuto" ${S.boot && S.boot.verifyAuto === false ? "" : "checked"} /> 每轮对话 / 原型生成后自动运行构建、测试与 lint</label>
          <div class="dir-row" style="margin-top:8px">
            <input type="number" id="setVerifyTimeout" min="10" max="1800" value="${esc(String((S.boot && S.boot.verifyTimeoutSecs) || 180))}" />
            <span class="field-unit">秒 / 单条检查超时</span>
          </div>
          <div class="field-hint">验收只执行项目本地命令（npm scripts / cargo check·test / pytest 等），不联网；失败项可在对话里一键发给 Claude 修复并对比前后结果。</div>
        </div>

        <div class="field">
          <label>对话上下文预算</label>
          <div class="dir-row">
            <input type="number" id="setContextBudget" min="10000" max="1000000" step="10000" value="${esc(String((S.boot && S.boot.contextBudget) || 200000))}" />
            <span class="field-unit">tokens</span>
          </div>
          <div class="field-hint">对话顶部按估算用量显示进度条，超过 70% 时提醒生成摘要并压缩历史</div>
        </div>

        <div class="field">
          <label>开发者工具</label>
          <div class="dir-row">
            <input type="text" id="setWechatDevtools" placeholder="微信开发者工具路径（留空自动检测）" value="${esc(S.boot.wechatDevtoolsPath || "")}" />
            <button class="btn-sm" id="detectWechatDevtools">自动检测</button>
          </div>
          <div class="dir-row" style="margin-top:8px">
            <input type="text" id="setHbuilderx" placeholder="HBuilderX 路径（留空自动检测）" value="${esc(S.boot.hbuilderxPath || "")}" />
            <button class="btn-sm" id="detectHbuilderx">自动检测</button>
          </div>
          <div class="field-hint">小程序用微信开发者工具、uni-app 用 HBuilderX；路径只保存在本机配置，留空时自动探测常见安装位置</div>
        </div>

        <div class="field">
          <label>本地日志与诊断包</label>
          <div class="field-hint" style="margin-top:0">按级别 / 日期查看应用日志；一键把日志、任务事件与验收失败快照汇总到你指定的本机目录，全程不上传。</div>
          <button class="btn-sm" id="openLogCenter" type="button" style="margin-top:8px">${icon("scroll-text", 13)} 打开日志中心</button>
        </div>

        <div class="field">
          <label>环境状态</label>
          <div class="env-card">
            <div class="env-top">
              <span class="env-dot" id="envDot"></span>
              <div class="env-text">
                <b id="envTitle">检测中…</b>
                <div class="env-sub" id="envSub"></div>
              </div>
              <button class="btn-sm" id="envTest">测试</button>
            </div>
            <div class="chk-box" id="envBox" hidden></div>
            <div class="env-foot">
              <button class="btn-sm primary" id="envInstall" hidden>一键安装</button>
              <code class="env-cmd" id="envCmd" hidden></code>
            </div>
            <pre class="install-log" id="installLog" hidden></pre>
          </div>
          <div class="field-hint">Claude CLI 是对话、原型/设计稿分析、一键复刻的运行内核，没装就没法开工</div>
        </div>

        <div class="field">
          <label>凭证</label>
          <div class="ui-cred-list">
            <div class="ui-cred-row">
              <span>TAPD 令牌</span>
              <span style="color:${cfg(S.boot.tapdConfigured)}">${S.boot.tapdConfigured ? (S.boot.tapdNick ? `已配置 · ${esc(S.boot.tapdNick)}` : "已配置") : "未配置"}</span>
              <button class="btn-sm" id="tstTapd">测试</button>
              <button class="btn-sm" id="setTapd">修改</button>
            </div>
            <div class="chk-box" id="chkTapd" hidden></div>
            <div class="ui-cred-row">
              <span>蓝湖 Cookie</span>
              <span style="color:${cfg(S.boot.uiLanhuConfigured)}">${S.boot.uiLanhuConfigured ? "已配置" : "未配置"}</span>
              <button class="btn-sm" id="tstLanhu">测试</button>
              <button class="btn-sm" id="setLanhuCred">设置</button>
            </div>
            <div class="chk-box" id="chkLanhu" hidden></div>
            <div class="ui-cred-row">
              <span>CoDesign Cookie</span>
              <span style="color:${cfg(S.boot.uiCodesignConfigured)}">${S.boot.uiCodesignConfigured ? "已配置" : "扫码登录"}</span>
              <button class="btn-sm" id="tstCodesign">测试</button>
              <button class="btn-sm" id="setCodesignCred">设置</button>
            </div>
            <div class="chk-box" id="chkCodesign" hidden></div>
            <div class="ui-cred-row">
              <span>Figma MCP</span>
              <span style="color:var(--muted)">${S.boot.uiFigmaMode === "desktop" ? "桌面端" : "远程"}</span>
              <button class="btn-sm" id="tstFigma">测试</button>
            </div>
            <div class="chk-box" id="chkFigma" hidden></div>
          </div>
          <div class="field-hint">「测试」不保存任何东西：只验证这份凭证现在还能不能用。留空测试 = 测已保存的那份</div>
        </div>
      </div>
      <div class="modal-foot">
        <div class="foot-left">
          <button class="btn btn-ghost" id="setCheckUpd">检查更新</button>
          <span class="foot-ver" id="setVer"></span>
        </div>
        <button class="btn btn-ghost" id="cancelSettings">取消</button>
        <button class="btn btn-primary" id="saveSettings">保存</button>
      </div>
    </div>`;
  document.body.appendChild(overlay);
  // 录制全局快捷键：点击「修改」后按下组合键捕获
  let capturingShortcut = false;
  const shortcutInput = overlay.querySelector("#setRecordShortcut");
  const shortcutHint = overlay.querySelector("#recordShortcutHint");
  const captureBtn = overlay.querySelector("#captureRecordShortcut");
  const stopShortcutCapture = (msg) => {
    capturingShortcut = false;
    if (captureBtn) captureBtn.textContent = "修改";
    if (shortcutHint && msg) shortcutHint.textContent = msg;
  };
  const onShortcutKey = (e) => {
    if (!capturingShortcut) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      stopShortcutCapture("全局生效（Forge 不在前台也能触发）；组合键需包含修饰键，修改后点「保存」生效");
      return;
    }
    if (["Meta", "Control", "Alt", "Shift"].includes(e.key)) return;
    const mods = [];
    if (e.metaKey || e.ctrlKey) mods.push("CommandOrControl");
    if (e.altKey) mods.push("Alt");
    if (e.shiftKey) mods.push("Shift");
    if (!mods.length) {
      stopShortcutCapture("快捷键至少需要包含一个修饰键（⌘ / Ctrl / Alt / Shift）");
      capturingShortcut = true;
      if (captureBtn) captureBtn.textContent = "按下组合键…";
      return;
    }
    let key = e.key;
    if (key === " ") key = "Space";
    else if (["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(key)) key = key.slice(5);
    else if (key.length === 1) key = key.toUpperCase();
    const accel = [...mods, key].join("+");
    if (shortcutInput) {
      shortcutInput.dataset.accel = accel;
      shortcutInput.value = fmtRecordShortcut(accel);
    }
    stopShortcutCapture("全局生效（Forge 不在前台也能触发）；修改后点「保存」生效");
  };
  document.addEventListener("keydown", onShortcutKey, true);
  captureBtn?.addEventListener("click", () => {
    capturingShortcut = true;
    captureBtn.textContent = "按下组合键…";
    if (shortcutHint) shortcutHint.textContent = "请按下新的组合键（需包含 ⌘ / Ctrl / Alt / Shift，Esc 取消）";
  });
  const close = () => {
    document.removeEventListener("keydown", onShortcutKey, true);
    if (selfUpgradeUi.card === overlay) selfUpgradeUi.card = null;
    overlay.remove();
  };
  overlay.__suClose = close;
  document.getElementById("closeSettings").onclick = close;
  document.getElementById("cancelSettings").onclick = close;
  // 版本号与检查更新：不关设置页，更新弹窗浮在上面，关掉后未保存的输入还在
  invoke("app_version")
    .then((v) => {
      const el = overlay.querySelector("#setVer");
      if (el && v?.version) el.textContent = `v${v.version}`;
    })
    .catch(() => {});
  document.getElementById("setCheckUpd").onclick = () => checkUpdateManually();

  // 主题：点了立刻生效（不用等保存），同时写回配置
  overlay.querySelectorAll(".theme-seg .seg-btn").forEach((b) => {
    b.onclick = () => {
      const mode = b.dataset.themeMode;
      applyTheme(mode, { persist: true });
      overlay.querySelectorAll(".theme-seg .seg-btn").forEach((x) => x.classList.toggle("on", x === b));
      // 顶栏的主题图标也跟着换
      const btn = document.getElementById("themeBtn");
      if (btn) {
        btn.innerHTML = themeBtnIcon();
        btn.title = `主题：${THEME_LABEL[themeMode]}（点击切换）`;
      }
      toast(`主题：${THEME_LABEL[mode]}`, "success");
    };
  });

  // 打开就刷一次状态：Claude CLI 是否就绪不该等用户点测试才知道
  refreshClaudeStatus();

  document.getElementById("envTest").onclick = () =>
    runCredTest("claude", document.getElementById("setClaude").value.trim(),
      document.getElementById("envBox"), document.getElementById("envTest"));

  document.getElementById("envInstall").onclick = async () => {
    const btn = document.getElementById("envInstall");
    const log = document.getElementById("installLog");
    btn.disabled = true;
    btn.textContent = "安装中…";
    log.hidden = false;
    log.textContent = "";
    const channel = new Channel();
    channel.onmessage = (e) => {
      if (e.type === "notice") appendInstallLog(e.message || "");
    };
    try {
      const r = await invoke("install_claude", { channel });
      appendInstallLog(`✓ 安装完成：${r.path || ""}${r.version ? ` v${r.version}` : ""}`);
      toast("Claude CLI 已安装", "success");
      S.boot = await invoke("bootstrap");
      document.getElementById("setClaude").value = r.path || "";
      await refreshClaudeStatus();
    } catch (e) {
      appendInstallLog(`✕ ${String(e)}`);
      toast("安装失败，看下面的日志", "error");
    } finally {
      btn.disabled = false;
      btn.textContent = "一键安装";
    }
  };

  document.getElementById("tstTapd").onclick = () =>
    runCredTest("tapd", "", document.getElementById("chkTapd"), document.getElementById("tstTapd"));
  document.getElementById("tstLanhu").onclick = () =>
    runCredTest("lanhu", "", document.getElementById("chkLanhu"), document.getElementById("tstLanhu"));
  document.getElementById("tstCodesign").onclick = () =>
    runCredTest("codesign", "", document.getElementById("chkCodesign"), document.getElementById("tstCodesign"));
  document.getElementById("tstFigma").onclick = () =>
    runCredTest("figma", "", document.getElementById("chkFigma"), document.getElementById("tstFigma"));

  document.getElementById("setTapd").onclick = () => {
    if (!S.active) return toast("先选一个项目，缺陷设置跟着项目走");
    close();
    S.tab = "bugs";
    T.settings = true;
    renderView();
  };
  document.getElementById("setLanhuCred").onclick = () => { close(); openUICredSettings("lanhu"); };
  document.getElementById("setCodesignCred").onclick = () => { close(); openUICredSettings("codesign"); };

  document.getElementById("detectWechatDevtools").onclick = async () => {
    try {
      const d = await invoke("detect_developer_tools");
      if (d?.wechatDevtoolsPath) {
        document.getElementById("setWechatDevtools").value = d.wechatDevtoolsPath;
        toast("已检测到微信开发者工具", "success");
      } else toast("没有在常见位置找到微信开发者工具，请手动填写路径", "info");
    } catch (e) {
      toast(`检测失败: ${e}`, "error");
    }
  };
  document.getElementById("detectHbuilderx").onclick = async () => {
    try {
      const d = await invoke("detect_developer_tools");
      if (d?.hbuilderxPath) {
        document.getElementById("setHbuilderx").value = d.hbuilderxPath;
        toast("已检测到 HBuilderX", "success");
      } else toast("没有在常见位置找到 HBuilderX，请手动填写路径", "info");
    } catch (e) {
      toast(`检测失败: ${e}`, "error");
    }
  };

  // 设置页 → 日志中心：关掉设置（不保存未改输入），直接切到日志页
  overlay.querySelector("#openLogCenter").onclick = () => {
    overlay.remove();
    switchTab("logs");
  };

  document.getElementById("saveSettings").onclick = async () => {
    try {
      await invoke("update_settings", {
        model: document.getElementById("setModel").value.trim(),
        claudeBin: document.getElementById("setClaude").value.trim(),
        theme: themeMode,
        wechatDevtoolsPath: document.getElementById("setWechatDevtools").value.trim(),
        hbuilderxPath: document.getElementById("setHbuilderx").value.trim(),
        recordingShortcut: document.getElementById("setRecordShortcut")?.dataset.accel || "",
        verifyAuto: !!document.getElementById("setVerifyAuto")?.checked,
        verifyTimeoutSecs: Math.max(10, Math.min(1800, Number(document.getElementById("setVerifyTimeout")?.value) || 180)),
        contextBudget: Math.max(10000, Math.min(1000000, Number(document.getElementById("setContextBudget")?.value) || 200000)),
        designPreset: defaultDesignPresetId(),
      });
      S.boot = await invoke("bootstrap");
      close();
      toast("设置已保存", "success");
    } catch (e) {
      toast(String(e), "error");
    }
  };
}

// ---------- 后台运行浮窗：正在跑的项目 / 工具自动收起到右下角 ----------
// 记录「见到这个任务的第一秒」，工具任务本身没有 startedAt 字段。
// 浮窗只展示当前页面看不到的运行中任务：切走就自动出现，点开对应项目/工具后自动消失。
const BG_DOCK_POS_KEY = "forge.bgDock.pos";
const bgDock = {
  el: null,
  tasks: [],
  busy: [],
  polling: false,
  timer: null,
  firstSeen: new Map(),
  /// 运行中任务快照：key → { task, unseen }；unseen=true 表示已在后台浮窗里露过面、还没被用户打开看
  session: new Map(),
  /// 在后台跑完但用户还没点开看的任务：key → { ...task, status: "done", finishedAt }
  done: new Map(),
  pos: null,
  drag: null,
  sig: "",
};

function loadBgDockPos() {
  try {
    const v = JSON.parse(localStorage.getItem(BG_DOCK_POS_KEY) || "null");
    if (v && Number.isFinite(v.left) && Number.isFinite(v.top)) return { left: v.left, top: v.top };
  } catch (_) {}
  return null;
}
function saveBgDockPos(pos) {
  try {
    if (pos) localStorage.setItem(BG_DOCK_POS_KEY, JSON.stringify(pos));
    else localStorage.removeItem(BG_DOCK_POS_KEY);
  } catch (_) {}
}
function bgElapsed(startAt) {
  const secs = Math.max(0, Math.floor((Date.now() - Number(startAt || Date.now())) / 1000));
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  return `${mins}m${String(secs % 60).padStart(2, "0")}s`;
}
function bgTaskVisible(t) {
  if (t.source === "tool") return S.toolsOpen && S.toolPage === t.tool;
  if (t.source === "project") {
    if (S.toolsOpen) return false;
    if (!S.active || S.active.path !== t.project) return false;
    const tabs = tabForBusyKind(t.kind);
    return !tabs.length || tabs.includes(S.tab);
  }
  return false;
}
function tabForBusyKind(kind) {
  switch (kind) {
    case "chat": return ["chat"];
    case "prototype": return ["proto"];
    case "ui": return ["ui"];
    case "code": return ["code", "bugs"];
    default: return [];
  }
}
const BUSY_KIND_LABEL = { chat: "对话", prototype: "原型", ui: "UI 设计", code: "代码", generate: "新建项目", import: "导入项目" };

function bgToolTasks() {
  const tasks = [];
  const now = Date.now();
  if (VT) {
    if (VT.exporting) {
      const detail = VT.progress?.file ? String(VT.progress.file) : "正在导出视频…";
      tasks.push({ key: "tool:video:export", source: "tool", tool: "video", title: "短视频解析导出", detail: `正在导出：${detail}` });
    } else if (VT.parsing) {
      const detail = VT.progress?.file ? String(VT.progress.file) : "正在解析分享链接…";
      tasks.push({ key: "tool:video:parse", source: "tool", tool: "video", title: "短视频解析导出", detail });
    }
    for (const [path, job] of VT.parseJobs || []) {
      if (job?.status === "running") {
        const name = String(path).split(/[\\/]/).pop() || "视频";
        const msgs = Array.isArray(job.messages) ? job.messages : [];
        tasks.push({
          key: `tool:video:analyze:${path}`,
          source: "tool",
          tool: "video",
          title: `视频拆解：${name}`,
          detail: msgs.length ? String(msgs[msgs.length - 1]) : "正在生成拆解报告…",
        });
      }
    }
  }
  if (BT?.generating) {
    const msgs = Array.isArray(BT.messages) ? BT.messages : [];
    const detail = BT.progressNotice || (msgs.length ? msgs[msgs.length - 1].text : "") || "正在生成 3D 画面…";
    tasks.push({ key: "tool:blender", source: "tool", tool: "blender", title: "Blender 3D 渲染", detail: String(detail) });
  }
  if (CT?.analyzing) {
    const msgs = Array.isArray(CT.notices) ? CT.notices : [];
    tasks.push({
      key: "tool:creator",
      source: "tool",
      tool: "creator",
      title: "UP 主作品解析",
      detail: msgs.length ? String(msgs[msgs.length - 1]) : "正在解析并归纳…",
    });
  }
  if (SC?.installing) {
    tasks.push({ key: "tool:sculta:install", source: "tool", tool: "sculta", title: "Sculta 3D 工坊", detail: "正在安装引擎环境…" });
  } else if (SC?.generating) {
    const msgs = Array.isArray(SC.messages) ? SC.messages : [];
    tasks.push({
      key: "tool:sculta:generate",
      source: "tool",
      tool: "sculta",
      title: "Sculta 3D 工坊",
      detail: msgs.length ? String(msgs[msgs.length - 1].text || "") : "正在生成 3D 作品…",
    });
  }
  if (RD?.running) {
    const msgs = Array.isArray(RD.processMessages) ? RD.processMessages : [];
    tasks.push({
      key: "tool:radar",
      source: "tool",
      tool: "radar",
      title: "技能 / 工具嗅探",
      detail: msgs.length ? String(msgs[msgs.length - 1].text || "") : "正在嗅探社区技能与工具…",
    });
  }
  for (const t of tasks) {
    if (!bgDock.firstSeen.has(t.key)) bgDock.firstSeen.set(t.key, now);
    t.startedAt = bgDock.firstSeen.get(t.key);
  }
  return tasks;
}

function bgProjectTasks() {
  const list = Array.isArray(bgDock.busy) ? bgDock.busy : [];
  return list
    .filter((b) => b && String(b.project || "").trim())
    .map((b) => {
      const projectName =
        S.projects.find((p) => p.path === b.project)?.name ||
        String(b.project).split(/[\\/]/).filter(Boolean).pop() ||
        "项目";
      return {
        key: `project:${b.id}`,
        source: "project",
        project: b.project,
        kind: b.kind,
        busyId: b.id,
        title: String(b.label || "运行中任务"),
        detail: `${BUSY_KIND_LABEL[b.kind] || b.kind || "任务"} · ${projectName}`,
        startedAt: Date.now() - Math.max(0, Number(b.secs) || 0) * 1000,
      };
    });
}

async function pollBackgroundBusy() {
  if (bgDock.polling) return;
  bgDock.polling = true;
  try {
    const list = await invoke("busy_state");
    bgDock.busy = Array.isArray(list) ? list : [];
  } catch (_) {
    /* 拉取失败沿用上一次结果，不打断界面 */
  } finally {
    bgDock.polling = false;
  }
}

function positionBgDockList(el) {
  const listEl = el.querySelector("#bgDockList");
  if (!listEl) return;
  const w = Math.min(340, window.innerWidth - 28);
  const rect = el.getBoundingClientRect();
  const leftViewport = Math.min(
    Math.max(8, rect.left + rect.width - w),
    Math.max(8, window.innerWidth - w - 8)
  );
  // 列表绝对定位在浮窗上方；靠近屏幕左边时自动右移，避免被裁到屏幕外
  listEl.style.left = `${leftViewport - rect.left}px`;
  listEl.style.right = "auto";
}

function applyBgDockPos(el) {
  if (!bgDock.pos) {
    el.style.left = "";
    el.style.top = "";
    el.style.right = "";
    el.style.bottom = "";
  } else {
    const rect = el.getBoundingClientRect();
    const maxLeft = Math.max(8, window.innerWidth - rect.width - 8);
    const maxTop = Math.max(8, window.innerHeight - rect.height - 8);
    const left = Math.min(Math.max(8, bgDock.pos.left), maxLeft);
    const top = Math.min(Math.max(8, bgDock.pos.top), maxTop);
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
    el.style.right = "auto";
    el.style.bottom = "auto";
    bgDock.pos = { left, top };
  }
  positionBgDockList(el);
}

function openBackgroundTask(task) {
  if (!task) return;
  bgDock.el?.classList.remove("show-list");
  // 点开即视为已查看：从「已完成」列表里摘掉
  bgDock.done.delete(task.key);
  const sess = bgDock.session.get(task.key);
  if (sess) sess.unseen = false;
  if (task.source === "tool") {
    S.toolsOpen = true;
    S.toolPage = task.tool;
    renderApp();
    updateBackgroundDock();
    return;
  }
  if (task.source === "project" && task.project) {
    const open = async () => {
      if (S.active?.path !== task.project) {
        await selectProject(task.project);
      } else {
        S.toolsOpen = false;
        S.toolPage = "";
      }
      const tabs = tabForBusyKind(task.kind);
      if (tabs.length && !tabs.includes(S.tab)) S.tab = tabs[0];
      renderApp();
      updateBackgroundDock();
    };
    void open();
  }
}

function updateBackgroundDock() {
  const el = bgDock.el;
  if (!el) return;
  const all = [...bgToolTasks(), ...bgProjectTasks()];
  const allByKey = new Map(all.map((t) => [t.key, t]));
  // 1) 上一轮还在跑、这一轮消失的任务：如果它在后台露过面（用户没点开看），保留为「已完成」
  for (const [key, sess] of [...bgDock.session.entries()]) {
    if (!allByKey.has(key)) {
      if (sess.unseen && !bgDock.done.has(key)) {
        bgDock.done.set(key, { ...sess.task, status: "done", finishedAt: Date.now() });
      }
      bgDock.session.delete(key);
    }
  }
  // 2) 更新运行中任务，并判断它是否正在当前页面可见（看到就算已读）
  for (const t of all) {
    const visibleNow = bgTaskVisible(t);
    let sess = bgDock.session.get(t.key);
    if (!sess) sess = { task: t, unseen: false };
    sess.task = t;
    if (visibleNow) {
      sess.unseen = false;
      bgDock.done.delete(t.key);
    } else {
      sess.unseen = true;
      // 同一 key 又开始了一轮新任务：旧的已完成条目让位
      bgDock.done.delete(t.key);
    }
    bgDock.session.set(t.key, sess);
  }
  // 3) 用户已经自己切到对应项目 / 工具看过了：已完成的条目自动消失
  for (const [key, done] of [...bgDock.done.entries()]) {
    if (bgTaskVisible(done)) bgDock.done.delete(key);
  }
  const runningDisplay = [];
  for (const sess of bgDock.session.values()) {
    if (sess.unseen && !bgTaskVisible(sess.task)) {
      runningDisplay.push({ ...sess.task, status: "running" });
    }
  }
  const doneDisplay = [...bgDock.done.values()];
  const display = [...runningDisplay, ...doneDisplay];
  bgDock.tasks = display;
  if (!display.length) {
    el.classList.remove("show");
    el.classList.remove("show-list");
    bgDock.sig = "";
    return;
  }
  el.classList.add("show");
  const hasRunning = display.some((t) => t.status === "running");
  const runningCount = display.filter((t) => t.status === "running").length;
  const doneCount = display.length - runningCount;
  const sig = display.map((t) => [t.key, t.status, t.title, t.status === "done" ? "" : t.detail].join("|")).join("\n");
  if (sig !== bgDock.sig) {
    bgDock.sig = sig;
    const listEl = el.querySelector("#bgDockList");
    if (listEl) {
      const countText = hasRunning
        ? `运行中 ${runningCount}${doneCount ? ` · 已完成 ${doneCount}` : ""}`
        : `已完成 ${doneCount}`;
      listEl.innerHTML = `
        <div class="bg-dock-list-head">${icon("list-tree", 13)}<span>后台任务</span><span class="bg-dock-list-count">${esc(countText)}</span></div>
        ${display
          .map((t) => {
            const done = t.status === "done";
            const sub = done ? `已完成${t.detail ? ` · ${t.detail}` : ""}` : t.detail;
            return `<button class="bg-dock-item ${done ? "done" : ""}" type="button" data-bg-key="${esc(t.key)}" title="${done ? "点击查看已完成的任务" : "点击打开"}">
              <span class="bg-dock-item-spin">${done ? icon("circle-check", 13) : '<span class="spinner"></span>'}</span>
              <span class="bg-dock-item-main">
                <b>${esc(t.title)}</b>
                <span>${esc(sub)}</span>
              </span>
              <span class="bg-dock-item-time" data-bg-time="${esc(t.key)}">${done ? "已完成" : esc(bgElapsed(t.startedAt))}</span>
              <span class="bg-dock-item-open">${icon("arrow-right", 12)}</span>
            </button>`;
          })
          .join("")}
        <div class="bg-dock-list-foot">点击条目打开对应项目 / 工具；按住浮窗可拖拽移动</div>`;
    }
    const spin = el.querySelector(".bg-dock-spin");
    const doneIco = el.querySelector(".bg-dock-done-ico");
    if (spin) spin.hidden = !hasRunning;
    if (doneIco) doneIco.hidden = hasRunning;
    const labelEl = el.querySelector(".bg-dock-pill-text");
    if (labelEl) labelEl.textContent = hasRunning ? "后台运行" : "已完成";
    const countEl = el.querySelector(".bg-dock-count");
    if (countEl) countEl.textContent = String(display.length);
    const pill = el.querySelector("#bgDockPill");
    if (pill) {
      pill.classList.toggle("has-done", !hasRunning);
      pill.title = hasRunning
        ? `后台有 ${runningCount} 个任务在运行${doneCount ? `，${doneCount} 个已完成` : ""}：悬停查看列表，拖拽移动位置`
        : `有 ${doneCount} 个已完成的后台任务：悬停查看列表，点击打开`;
      pill.setAttribute("aria-label", pill.title);
    }
  } else {
    el.querySelectorAll("[data-bg-time]").forEach((timeEl) => {
      const t = display.find((x) => x.key === timeEl.dataset.bgTime);
      if (t && t.status === "running") timeEl.textContent = bgElapsed(t.startedAt);
    });
  }
  applyBgDockPos(el);
}

function initBackgroundDock() {
  if (bgDock.el) return;
  bgDock.pos = loadBgDockPos();
  const el = document.createElement("div");
  el.id = "bgDock";
  el.className = "bg-dock";
  el.innerHTML = `
    <div class="bg-dock-list" id="bgDockList" role="menu" aria-label="后台任务列表"></div>
    <button class="bg-dock-pill" id="bgDockPill" type="button" title="后台任务">
      <span class="bg-dock-spin"><span class="spinner"></span></span>
      <span class="bg-dock-done-ico" hidden>${icon("circle-check", 15)}</span>
      <span class="bg-dock-pill-text">后台运行</span>
      <span class="bg-dock-count">0</span>
      <span class="bg-dock-grip">${icon("more-horizontal", 14)}</span>
    </button>`;
  document.body.appendChild(el);
  bgDock.el = el;
  const pill = el.querySelector("#bgDockPill");
  el.querySelector("#bgDockList")?.addEventListener("click", (e) => {
    const item = e.target.closest("[data-bg-key]");
    if (!item) return;
    const task = bgDock.tasks.find((t) => t.key === item.dataset.bgKey);
    if (task) openBackgroundTask(task);
  });
  el.addEventListener("mouseenter", () => {
    if (bgDock.drag) return;
    if (bgDock.hideTimer) { clearTimeout(bgDock.hideTimer); bgDock.hideTimer = null; }
    applyBgDockPos(el);
    el.classList.add("show-list");
  });
  el.addEventListener("mouseleave", () => {
    if (bgDock.drag) return;
    if (bgDock.hideTimer) clearTimeout(bgDock.hideTimer);
    bgDock.hideTimer = setTimeout(() => {
      bgDock.hideTimer = null;
      if (!bgDock.drag) el.classList.remove("show-list");
    }, 180);
  });
  document.addEventListener("pointerdown", (e) => {
    if (!el.classList.contains("show-list") || el.contains(e.target)) return;
    el.classList.remove("show-list");
  });
  pill.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    // 拖动时先收起列表：位置只按浮窗本体计算，避免把列表高度/宽度记进坐标
    if (bgDock.hideTimer) { clearTimeout(bgDock.hideTimer); bgDock.hideTimer = null; }
    el.classList.remove("show-list");
    el.classList.add("dragging");
    const rect = el.getBoundingClientRect();
    bgDock.drag = { id: e.pointerId, startX: e.clientX, startY: e.clientY, left: rect.left, top: rect.top, moved: false };
    try { pill.setPointerCapture(e.pointerId); } catch (_) {}
  });
  pill.addEventListener("pointermove", (e) => {
    const d = bgDock.drag;
    if (!d || d.id !== e.pointerId) return;
    const dx = e.clientX - d.startX;
    const dy = e.clientY - d.startY;
    if (!d.moved && Math.hypot(dx, dy) < 4) return;
    d.moved = true;
    el.classList.add("dragging");
    const rect = el.getBoundingClientRect();
    const maxLeft = Math.max(8, window.innerWidth - rect.width - 8);
    const maxTop = Math.max(8, window.innerHeight - rect.height - 8);
    const left = Math.min(Math.max(8, d.left + dx), maxLeft);
    const top = Math.min(Math.max(8, d.top + dy), maxTop);
    el.style.left = `${left}px`;
    el.style.top = `${top}px`;
    el.style.right = "auto";
    el.style.bottom = "auto";
    bgDock.pos = { left, top };
  });
  const endDrag = (e) => {
    const d = bgDock.drag;
    if (!d || (e && d.id !== undefined && e.pointerId !== d.id)) return;
    bgDock.drag = null;
    el.classList.remove("dragging");
    try { pill.releasePointerCapture(d.id); } catch (_) {}
    if (d.moved) {
      saveBgDockPos(bgDock.pos);
      applyBgDockPos(el);
    } else if (e && e.type === "pointerup") {
      el.classList.toggle("show-list");
    }
  };
  pill.addEventListener("pointerup", endDrag);
  pill.addEventListener("pointercancel", endDrag);
  pill.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      el.classList.toggle("show-list");
    }
  });
  window.addEventListener("resize", () => {
    if (el.classList.contains("show")) applyBgDockPos(el);
  });
  bgDock.timer = setInterval(async () => {
    await pollBackgroundBusy();
    updateBackgroundDock();
  }, 1000);
  void pollBackgroundBusy().then(updateBackgroundDock);
  updateBackgroundDock();
}

// 缺陷详情里按 Esc 返回列表（其它面板各自处理自己的 Esc）
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  // 选项目列表：Esc 等同「取消」，还原到进来之前的项目级绑定
  if (T.picking && document.querySelector(".ws-picker")) {
    e.preventDefault();
    cancelWorkspacePick();
    return;
  }
  if (!T.detail) return;
  e.preventDefault();
  closeBugDetail();
});

// 预览 iframe（sandbox 无 allow-same-origin）通过 postMessage 回传 UI 审查结果
window.addEventListener("message", (ev) => {
  try {
    handleUiAuditMessage(ev.data);
  } catch (e) {
    /* 非审查消息忽略 */
  }
});

// 启动
boot();
