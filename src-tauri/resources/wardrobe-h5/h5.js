// 懒人电子衣柜 · 手机 H5（同一 Wi-Fi 下由电脑上的 Forge 提供页面与 AI 能力）
// 手机只负责界面：照片拆解 / 专属模特生图 / AI 试穿都在电脑上的 Forge 里完成（本机网关混元 / 豆包），Key 不出本机；
// 衣柜数据与电脑端共用同一份 ~/Documents/ForgeWardrobe/。纯逻辑（分类 / 槽位 / 自动搭配 / 试穿选品）直接复用 ./wardrobe.js。
import {
  WD_CATEGORIES, WD_SLOTS, EMPTY_SELECTION,
  normalizeWardrobeState,
  filterItems, slotForItem, toggleSelection, resolveSelected, autoMatchOutfit, nextSeed,
  profileFromForm, profileSummary, feedbackStats, outfitRecordFromSelection, outfitTitleFromSelection,
  tryonSelectionIds, tryonLocalKey, categoryLabel, colorHex, slotLabel, modelLabel, modelSubtitle,
} from "./wardrobe.js";
import { makeupSvg } from "./makeup-art.js";
import {
  UPPER_CROP,
  PREVIEW_ASPECT,
  brushPresetFor,
  canBrushItem,
  isEraserItem,
  newStroke,
  upperCropForSize,
  mapPointerToImage,
  clampStrokePoint,
  renderMakeupCanvas,
  drawMakeupStroke,
  compositeMakeupImage,
  normalizeHex,
} from "./makeup-brush.js";

const S = {
  mode: "home",
  mu: null, muLoading: false, muBusy: false, muBusyText: "", muCat: "all", muMsg: "", muError: "",
  muBaseUrl: "", muBaseKey: "", muBaseKind: "model", muBaseImg: null,
  muStrokes: [], muActive: "", muSizeMul: 1, muOpMul: 1, muPainting: false, muActiveStroke: null,
  muStrokeVer: 0, muZoomUrl: "", muZoomFor: "", muSaveSeq: 0,
  data: null, loading: true, loadError: "",
  tab: "try",
  cat: "all", query: "",
  selected: Object.assign({}, EMPTY_SELECTION),
  outfit: null, seed: 7,
  modelUrl: "", modelRev: 0, modelLoading: false, modelError: "", modelDesc: "", modelBusy: "",
  tryonStatus: "idle", tryonKey: "", tryonFor: "", tryonUrl: "", tryonError: "",
  tryonCached: false, tryonTookMs: 0, tryonImgReady: false, tryonCache: new Map(), tryonTimer: 0, tryonBusyKey: "",
  tryonServerKey: "", tryonServerKeys: new Map(),
  currentLiked: false, favBusy: false, closetTab: "default", hanfuSetId: "",
  importing: false, importTotal: 0, importDone: 0, importAdded: 0, importCurrent: "", importLog: [], importErrors: [],
  busyItem: "", savingProfile: false, settingsMsg: "",
};

const $ = (sel, el = document) => el.querySelector(sel);
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const spinner = `<span class="spinner"></span>`;
// 统一用线条 SVG 图标（不用 emoji / 特殊符号字形，避免 iOS 把符号渲染成表情包）
const ICON_PATHS = {
  hanger: '<path d="M12 4a2 2 0 0 1 2 2c0 1.3-1.1 1.8-2 2.4"/><path d="M12 8.4 4.4 13.5a1.1 1.1 0 0 0 .6 2h14a1.1 1.1 0 0 0 .6-2L12 8.4z"/>',
  sparkles: '<path d="M12 3.5l1.7 4.4 4.4 1.7-4.4 1.7L12 15.7l-1.7-4.4-4.4-1.7 4.4-1.7L12 3.5z"/><path d="M18.5 14.5l.8 2.1 2.1.8-2.1.8-.8 2.1-.8-2.1-2.1-.8 2.1-.8.8-2.1z"/>',
  refresh: '<path d="M20 11.5a8 8 0 0 0-14.2-4.4L4.5 8.5"/><path d="M4.5 4.5v4h4"/><path d="M4 12.5a8 8 0 0 0 14.2 4.4l1.3-1.4"/><path d="M19.5 19.5v-4h-4"/>',
  star: '<path d="M12 3.6l2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 17l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9L12 3.6z"/>',
  heart: '<path d="M12 20.5s-7.5-4.5-7.5-10.2A4.3 4.3 0 0 1 12 7.6a4.3 4.3 0 0 1 7.5 2.7c0 5.7-7.5 10.2-7.5 10.2z"/>',
  upload: '<path d="M12 16V5m-4.5 4.5L12 5l4.5 4.5"/><path d="M5 19h14"/>',
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  check: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
};
const ico = (name, size = 16) =>
  `<span class="ico" style="width:${size}px;height:${size}px" aria-hidden="true"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${ICON_PATHS[name] || ""}</svg></span>`;
let toastTimer = 0;
function toast(msg) {
  const el = $("#toast");
  if (!el) return;
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.hidden = true; }, 2800);
}
function setNetErr(msg) {
  const el = $("#netErr");
  if (!el) return;
  if (msg) { el.textContent = msg; el.hidden = false; } else { el.hidden = true; }
}

async function api(path, opts = {}) {
  const init = Object.assign({ method: "GET" }, opts);
  const headers = Object.assign({}, opts.headers || {});
  if (init.body && typeof init.body === "string" && !headers["Content-Type"]) headers["Content-Type"] = "application/json";
  init.headers = headers;
  let res;
  try {
    res = await fetch("api/" + path, init);
  } catch (_) {
    throw new Error("连不上电脑上的 Forge：请确认手机和电脑在同一个 Wi-Fi，且电脑上的 Forge 还开着。");
  }
  let data = null;
  const ct = res.headers.get("content-type") || "";
  if (ct.includes("json")) {
    try { data = await res.json(); } catch (_) { data = null; }
  } else {
    try { data = { raw: await res.text() }; } catch (_) { data = null; }
  }
  if (!res.ok || data == null) {
    const msg = (data && (data.error || data.message)) || `请求失败（HTTP ${res.status}）`;
    throw new Error(msg);
  }
  if (data.ok === false) throw new Error(data.error || data.message || "请求被拒绝");
  return data;
}

const items = () => (S.data && S.data.items) || [];
const imageGen = () => (S.data && S.data.imageGen) || { available: false, providerLabel: "", model: "", note: "" };
const modelOk = () => !!(S.data && S.data.model && S.data.model.exists);
const modelRevision = () => (S.data && S.data.model && Number(S.data.model.revision)) || 0;
const selectionIds = () => tryonSelectionIds(S.selected, items());
const selectedItems = () => resolveSelected(S.selected, items());
const hanfu = () => (S.data && S.data.hanfu) || { note: "", dynasties: [], sets: [] };
const hanfuSets = () => hanfu().sets || [];
const hanfuSet = () => (S.hanfuSetId ? hanfuSets().find((s) => s.id === S.hanfuSetId) || null : null);
const hanfuKey = (rev, id) => `h${Number(rev) || 0}:${id}`;
function selectionLabel(ids) {
  return ids.map((id) => {
    const it = items().find((x) => x.id === id);
    return it ? it.name : id;
  }).join(" + ");
}

// ---------- 状态 / 专属模特 ----------

async function loadState() {
  if (!S.data) {
    S.loading = true;
    renderAll();
  }
  try {
    const raw = await api("state");
    S.data = normalizeWardrobeState(raw);
    S.loading = false;
    S.loadError = "";
    setNetErr("");
    const ids = new Set(items().map((i) => i.id));
    for (const k of Object.keys(S.selected)) {
      if (S.selected[k] && !ids.has(S.selected[k])) S.selected[k] = "";
    }
    if (S.hanfuSetId && !hanfuSets().some((s) => s.id === S.hanfuSetId)) S.hanfuSetId = "";
    syncModel();
  } catch (e) {
    S.loading = false;
    S.loadError = e.message || String(e);
    setNetErr(S.loadError);
  }
  renderAll();
  if (S.data && !modelOk() && imageGen().available && !S.modelLoading) void generateModel();
}

function syncModel() {
  const m = S.data && S.data.model;
  if (m && m.exists) {
    if (S.modelRev !== m.revision || !S.modelUrl) {
      S.modelRev = m.revision;
      S.modelUrl = `api/model?rev=${m.revision}&v=${Date.now()}`;
    }
    if (selectionIds().length && S.tryonStatus !== "ok" && S.tryonStatus !== "loading") scheduleTryon(0);
    else if (S.hanfuSetId && hanfuSet() && S.tryonStatus !== "loading") {
      const hk = hanfuKey(modelRevision(), S.hanfuSetId);
      if (!(S.tryonStatus === "ok" && S.tryonKey === hk)) scheduleTryon(0);
    }
  } else {
    S.modelUrl = "";
    S.modelRev = 0;
  }
}

function resetTryonLocal() {
  S.tryonCache.clear();
  S.tryonStatus = "idle"; S.tryonKey = ""; S.tryonFor = ""; S.tryonUrl = ""; S.tryonError = "";
  S.tryonImgReady = false; S.tryonCached = false; S.tryonTookMs = 0; S.currentLiked = false; S.tryonBusyKey = "";
  S.tryonServerKey = "";
}

function applyModelResult(res) {
  if (!S.data || !res || !res.model) return;
  const norm = normalizeWardrobeState({ model: res.model, models: Array.isArray(res.models) ? res.models : [] });
  S.data.model = norm.model;
  if (Array.isArray(res.models)) S.data.models = norm.models;
  else {
    const rest = (S.data.models || []).filter((x) => x.id !== norm.model.id);
    S.data.models = [Object.assign({}, norm.model, { active: true }), ...rest.map((x) => Object.assign({}, x, { active: false }))];
  }
  resetTryonLocal();
  S.modelRev = Number(res.model.revision) || 0;
  S.modelUrl = `api/model?rev=${S.modelRev}&v=${Date.now()}`;
}

async function generateModel(variant, description) {
  if (S.modelLoading) return;
  const curVariant = S.data && S.data.model && S.data.model.variant === "male" ? "male" : "female";
  const v = variant || curVariant;
  const desc = String(description != null ? description : S.modelDesc || "").trim().slice(0, 200);
  S.modelLoading = true;
  S.modelBusy = "正在生成专属模特…";
  S.modelError = "";
  renderAll();
  try {
    const res = await api("model/generate", { method: "POST", body: JSON.stringify({ variant: v, description: desc }) });
    if (res && res.model) {
      applyModelResult(res);
      S.modelDesc = "";
      toast(`专属模特已生成（${modelLabel(res.model)}）：点选单品即可 AI 试穿`);
    }
  } catch (e) {
    S.modelError = e.message || String(e);
    toast("生成专属模特失败：" + S.modelError);
  }
  S.modelLoading = false;
  S.modelBusy = "";
  renderAll();
  if (modelOk() && selectionIds().length) scheduleTryon(120);
}

async function switchModel(id) {
  if (S.modelLoading) return;
  const want = String(id || "").trim();
  if (!want) return;
  S.modelLoading = true;
  S.modelBusy = "正在切换模特…";
  S.modelError = "";
  renderAll();
  try {
    const res = await api("model/select", { method: "POST", body: JSON.stringify({ id: want }) });
    if (res && res.model) {
      applyModelResult(res);
      toast(`已切换到「${modelLabel(res.model)}」${res.model.kind === "uploaded" ? "" : (res.model.description ? "：" + res.model.description : "")}`);
    }
  } catch (e) {
    S.modelError = e.message || String(e);
    toast("切换模特失败：" + S.modelError);
  }
  S.modelLoading = false;
  S.modelBusy = "";
  renderAll();
  if (modelOk() && selectionIds().length) scheduleTryon(120);
}

async function uploadModel(file) {
  if (!file || S.modelLoading) return;
  S.modelLoading = true;
  S.modelBusy = "正在保存模特照片…";
  S.modelError = "";
  renderAll();
  try {
    const res = await api("model/upload?name=" + encodeURIComponent(file.name || "model.jpg"), { method: "POST", body: file });
    if (res && res.model) {
      applyModelResult(res);
      S.modelDesc = "";
      toast("已把这张照片设为专属模特（原图没有改动）");
    }
  } catch (e) {
    S.modelError = e.message || String(e);
    toast("上传模特照片失败：" + S.modelError);
  }
  S.modelLoading = false;
  S.modelBusy = "";
  renderAll();
  if (modelOk() && selectionIds().length) scheduleTryon(120);
}

async function removeModel(id) {
  if (S.modelLoading) return;
  const want = String(id || "").trim();
  if (!want) return;
  const m = ((S.data && S.data.models) || []).find((x) => x.id === want);
  const label = m ? `${modelLabel(m)}${m.kind !== "uploaded" && m.description ? "（" + m.description + "）" : ""}` : want;
  if (!window.confirm(`把「${label}」从模特库删除？\n\n只会把衣柜 model/ 里的模特图移到 trash/model/ 保留；你上传的原始照片不受影响；这个模特的 AI 试穿缓存会失效。${m && m.active ? "\n\n这是当前模特，删除后会自动切到剩余最新的模特。" : ""}`)) return;
  S.modelLoading = true;
  S.modelBusy = "正在删除模特…";
  renderAll();
  try {
    const res = await api("model/remove", { method: "POST", body: JSON.stringify({ id: want }) });
    const norm = normalizeWardrobeState({ model: (res && res.model) || {}, models: Array.isArray(res && res.models) ? res.models : [] });
    if (S.data) {
      S.data.model = norm.model;
      S.data.models = norm.models;
    }
    resetTryonLocal();
    S.modelRev = Number(norm.model.revision) || 0;
    S.modelUrl = norm.model.exists ? `api/model?rev=${S.modelRev}&v=${Date.now()}` : "";
    S.modelError = "";
    toast("已删除模特（照片移到衣柜 trash/model/ 保留）");
  } catch (e) {
    S.modelError = e.message || String(e);
    toast("删除模特失败：" + S.modelError);
  }
  S.modelLoading = false;
  S.modelBusy = "";
  renderAll();
  if (modelOk() && selectionIds().length) scheduleTryon(120);
}

// ---------- AI 试穿 ----------

function scheduleTryon(delay = 650) {
  if (S.tryonTimer) { clearTimeout(S.tryonTimer); S.tryonTimer = 0; }
  // 古风套装：整套试穿（不单独搭配）走单独分支
  if (S.hanfuSetId) {
    const set = hanfuSet();
    if (!set) S.hanfuSetId = "";
    else {
      const key = hanfuKey(modelRevision(), set.id);
      S.tryonKey = key;
      S.tryonFor = `古风套装 · ${set.title}`;
      S.tryonError = "";
      if (S.tryonCache.has(key)) {
        applyTryon(key, S.tryonCache.get(key), { cached: true, serverKey: S.tryonServerKeys.get(key) || "" });
        renderAll();
        return;
      }
      if (!(S.tryonStatus === "ok" && S.tryonKey === key && S.tryonUrl)) {
        S.tryonStatus = "loading"; S.tryonUrl = ""; S.tryonImgReady = false; S.tryonCached = false; S.tryonTookMs = 0;
      }
      renderAll();
      S.tryonTimer = setTimeout(() => { S.tryonTimer = 0; void runHanfuTryon(); }, Math.max(0, Number(delay) || 0));
      return;
    }
  }
  const ids = selectionIds();
  if (!ids.length) {
    S.tryonStatus = "idle"; S.tryonKey = ""; S.tryonFor = ""; S.tryonUrl = ""; S.tryonError = ""; S.tryonImgReady = false; S.currentLiked = false; S.tryonServerKey = "";
    renderAll();
    return;
  }
  const key = tryonLocalKey(modelRevision(), ids);
  const label = selectionLabel(ids);
  S.tryonKey = key;
  S.tryonFor = label;
  S.tryonError = "";
  if (S.tryonCache.has(key)) {
    applyTryon(key, S.tryonCache.get(key), { cached: true, serverKey: S.tryonServerKeys.get(key) || "" });
    renderAll();
    return;
  }
  if (!(S.tryonStatus === "ok" && S.tryonKey === key && S.tryonUrl)) {
    S.tryonStatus = "loading";
    S.tryonUrl = "";
    S.tryonImgReady = false;
    S.tryonCached = false;
    S.tryonTookMs = 0;
  }
  renderAll();
  S.tryonTimer = setTimeout(() => { S.tryonTimer = 0; void runTryon(); }, Math.max(0, Number(delay) || 0));
}

function applyTryon(key, url, info = {}) {
  S.tryonCache.set(key, url);
  S.tryonKey = key;
  S.tryonUrl = String(url || "");
  S.tryonStatus = "ok";
  S.tryonError = "";
  S.tryonCached = !!info.cached;
  S.tryonTookMs = Number(info.tookMs) || 0;
  S.tryonImgReady = false;
  S.currentLiked = false; // 每次新生成 / 重新试穿：爱心恢复默认空心
  S.tryonServerKey = String(info.serverKey || S.tryonServerKeys.get(key) || "");
  const img = new Image();
  img.onload = () => {
    if (S.tryonUrl === url) { S.tryonImgReady = true; renderAll(); }
  };
  img.onerror = () => {
    if (S.tryonUrl === url) {
      S.tryonStatus = "error";
      S.tryonError = "试穿成片加载失败：请点「重新试穿」再生成一次。";
      renderAll();
    }
  };
  img.src = url;
}

async function runTryon(opts = {}) {
  if (S.hanfuSetId && hanfuSet()) { await runHanfuTryon(opts); return; }
  const force = !!opts.force;
  const ids = selectionIds();
  if (!ids.length) return;
  const ig = imageGen();
  if (!ig.available) {
    S.tryonStatus = "error";
    S.tryonError = ig.note || "还没有配置生图通道：请在电脑上「设置 → 图像生成」配置豆包或本机网关（混元）后再试穿。";
    renderAll();
    return;
  }
  if (!modelOk()) {
    S.tryonStatus = "error";
    S.tryonError = S.modelError || "还没有专属模特：等电脑生成好专属模特后再试穿。";
    renderAll();
    return;
  }
  const key = tryonLocalKey(modelRevision(), ids);
  const label = selectionLabel(ids);
  if (!force && S.tryonCache.has(key)) {
    applyTryon(key, S.tryonCache.get(key), { cached: true });
    renderAll();
    return;
  }
  if (S.tryonBusyKey === key && !force) return;
  S.tryonBusyKey = key;
  S.tryonKey = key;
  S.tryonFor = label;
  S.tryonStatus = "loading";
  S.tryonError = "";
  S.tryonUrl = "";
  S.tryonImgReady = false;
  S.tryonCached = false;
  S.tryonTookMs = 0;
  renderAll();
  try {
    const res = await api("tryon", { method: "POST", body: JSON.stringify({ itemIds: ids, force }) });
    if (S.tryonBusyKey === key) S.tryonBusyKey = "";
    const url = String(res.imageUrl || "") + `?v=${Date.now()}`;
    const serverKey = String(res.key || ""); // 后端 tryon key（我的喜欢接口要求的格式：r<rev>-<id>-<id>）
    if (serverKey) S.tryonServerKeys.set(key, serverKey);
    S.tryonCache.set(key, url);
    const nowKey = tryonLocalKey(modelRevision(), selectionIds());
    if (nowKey === key) applyTryon(key, url, { cached: !!res.cached, tookMs: res.tookMs, serverKey });
    renderAll();
  } catch (e) {
    if (S.tryonBusyKey === key) S.tryonBusyKey = "";
    const msg = e.message || String(e);
    if (tryonLocalKey(modelRevision(), selectionIds()) === key) {
      S.tryonStatus = "error";
      S.tryonError = msg;
      S.tryonUrl = "";
      S.tryonImgReady = false;
      toast("AI 试穿失败：" + msg);
    }
    renderAll();
  }
}

/** 古风套装整套 AI 试穿（POST api/hanfu/tryon → imageUrl）；同套装后端命中缓存秒出。 */
async function runHanfuTryon(opts = {}) {
  const force = !!opts.force;
  const set = hanfuSet();
  if (!set) return;
  const ig = imageGen();
  if (!ig.available) {
    S.tryonStatus = "error";
    S.tryonError = ig.note || "还没有配置生图通道：请在电脑上「设置 → 图像生成」配置豆包或本机网关（混元）后再试穿。";
    renderAll();
    return;
  }
  if (!modelOk()) {
    S.tryonStatus = "error";
    S.tryonError = S.modelError || "还没有专属模特：等电脑生成好专属模特后再试穿。";
    renderAll();
    return;
  }
  const rev = modelRevision();
  const key = hanfuKey(rev, set.id);
  const label = `古风套装 · ${set.title}`;
  if (!force && S.tryonCache.has(key)) {
    applyTryon(key, S.tryonCache.get(key), { cached: true, serverKey: S.tryonServerKeys.get(key) || "" });
    renderAll();
    return;
  }
  if (S.tryonBusyKey === key && !force) return;
  S.tryonBusyKey = key;
  S.tryonKey = key;
  S.tryonFor = label;
  S.tryonStatus = "loading";
  S.tryonError = "";
  S.tryonUrl = "";
  S.tryonImgReady = false;
  S.tryonCached = false;
  S.tryonTookMs = 0;
  renderAll();
  try {
    const res = await api("hanfu/tryon", { method: "POST", body: JSON.stringify({ id: set.id, force }) });
    if (S.tryonBusyKey === key) S.tryonBusyKey = "";
    const url = String(res.imageUrl || "") + `?v=${Date.now()}`;
    const serverKey = String(res.key || ""); // 后端 tryon key（我的喜欢接口要求）
    if (serverKey) S.tryonServerKeys.set(key, serverKey);
    S.tryonCache.set(key, url);
    if (S.hanfuSetId === set.id && modelRevision() === rev) applyTryon(key, url, { cached: !!res.cached, tookMs: res.tookMs, serverKey });
    renderAll();
  } catch (e) {
    if (S.tryonBusyKey === key) S.tryonBusyKey = "";
    const msg = e.message || String(e);
    if (S.hanfuSetId === set.id && modelRevision() === rev) {
      S.tryonStatus = "error";
      S.tryonError = msg;
      S.tryonUrl = "";
      S.tryonImgReady = false;
      toast("AI 试穿失败：" + msg);
    }
    renderAll();
  }
}

/** 选一套古风套装 → 整套 AI 试穿（清空单品选择，不单独搭配）。 */
function selectHanfu(id) {
  const set = hanfuSets().find((s) => s.id === id);
  if (!set) return;
  if (S.hanfuSetId === id && S.tryonStatus === "ok") return;
  S.hanfuSetId = id;
  S.selected = Object.assign({}, EMPTY_SELECTION);
  S.outfit = null;
  switchTab("try");
  renderAll();
  scheduleTryon(0);
}

// ---------- 衣柜操作 ----------

function toggleItem(id) {
  S.hanfuSetId = "";
  const it = items().find((x) => x.id === id);
  if (!it) return;
  const slot = slotForItem(it);
  if (!slot) {
    toast("这件还是「其他」分类：先把卡片下方分类改成 上衣 / 裤子 / 鞋子 等，就能 AI 试穿。");
    return;
  }
  S.selected = toggleSelection(it, S.selected, items());
  S.outfit = null;
  scheduleTryon(650);
}

function clearSlot(slot) {
  S.hanfuSetId = "";
  if (Object.prototype.hasOwnProperty.call(S.selected, slot)) S.selected[slot] = "";
  S.outfit = null;
  scheduleTryon(650);
}

function clearSelection() {
  S.hanfuSetId = "";
  S.selected = Object.assign({}, EMPTY_SELECTION);
  S.outfit = null;
  scheduleTryon(0);
}

function autoMatch() {
  S.hanfuSetId = "";
  const usable = items().filter((it) => slotForItem(it));
  if (!usable.length) {
    toast("衣柜里还没有可搭配的单品：先去「我的衣柜」添加照片。");
    return;
  }
  const res = autoMatchOutfit(items(), (S.data && S.data.profile) || {}, (S.data && S.data.outfits) || [], { seed: S.seed });
  S.seed = nextSeed(S.seed);
  S.selected = Object.assign({}, EMPTY_SELECTION, res.selected);
  S.outfit = { title: res.title, reason: res.reason, missing: res.missing || [], itemIds: res.itemIds || [], seed: res.seed };
  renderAll();
  if (res.missing && res.missing.length) toast(`还缺 ${res.missing.join("、")} 单品：已先用现有单品搭配`);
  scheduleTryon(450);
}

async function feedback(kind) {
  const rec = outfitRecordFromSelection(S.selected, items(), {
    title: S.outfit ? S.outfit.title : "",
    reason: S.outfit ? S.outfit.reason : "",
  });
  if (!rec.itemIds.length) {
    toast("先选几件衣服（或点「自动搭配」）再反馈。");
    return;
  }
  try {
    await api("outfit", { method: "POST", body: JSON.stringify({ outfit: rec, kind }) });
    const entry = { at: new Date().toLocaleString("zh-CN", { hour12: false }), kind, title: rec.title, reason: rec.reason, itemIds: rec.itemIds };
    if (S.data) S.data.outfits = (S.data.outfits || []).concat([entry]).slice(-60);
    if (S.outfit) S.outfit = Object.assign({}, S.outfit, { title: rec.title });
    toast(kind === "like" ? "已记下喜欢这套：自动搭配会多参考" : kind === "dislike" ? "已记下不太喜欢：下次自动搭配会尽量避开" : "已记录今天穿了这套");
    renderAll();
  } catch (e) {
    toast("记录失败：" + (e.message || e));
  }
}

async function updateItem(id, patch) {
  if (S.busyItem) return;
  S.busyItem = id;
  try {
    await api("item/update", { method: "POST", body: JSON.stringify({ id, patch }) });
    await loadState();
    toast(patch && patch.category ? `已改成「${categoryLabel(patch.category)}」：点选即可 AI 试穿` : "已更新");
    if (patch && patch.category) scheduleTryon(200);
  } catch (e) {
    toast("更新失败：" + (e.message || e));
  }
  S.busyItem = "";
  renderAll();
}

async function removeItem(id) {
  const it = items().find((x) => x.id === id);
  if (!it) return;
  if (!window.confirm(`把「${it.name}」移出衣柜？\n\n只会把本工具生成的抠图移到衣柜 trash/；你的原始照片与 sources/ 原图副本都会保留，不会删除。`)) return;
  try {
    await api("item/remove", { method: "POST", body: JSON.stringify({ id }) });
    let changed = false;
    for (const k of Object.keys(S.selected)) {
      if (S.selected[k] === id) { S.selected[k] = ""; changed = true; }
    }
    for (const k of [...S.tryonCache.keys()]) {
      const idsPart = k.split(":")[1] || "";
      if (idsPart.split(",").includes(id)) S.tryonCache.delete(k);
    }
    S.outfit = null;
    await loadState();
    toast("已移出衣柜（原图副本保留在 sources/）");
    if (changed) scheduleTryon(0);
  } catch (e) {
    toast("移出失败：" + (e.message || e));
  }
  renderAll();
}

async function saveProfile() {
  if (S.savingProfile) return;
  const profile = profileFromForm({
    city: $("#meCity") ? $("#meCity").value : "",
    body: $("#meBody") ? $("#meBody").value : "",
    avoidColors: $("#meAvoid") ? $("#meAvoid").value : "",
    styles: $("#meStyles") ? $("#meStyles").value : "",
  });
  S.savingProfile = true;
  S.settingsMsg = "";
  try {
    const res = await api("profile", { method: "POST", body: JSON.stringify({ profile }) });
    if (S.data) {
      S.data.profile = normalizeWardrobeState({ profile: (res && res.profile) || profile }).profile;
    }
    S.settingsMsg = "已保存：自动搭配会按你的偏好来挑";
    toast(S.settingsMsg);
  } catch (e) {
    S.settingsMsg = "保存失败：" + (e.message || e);
    toast(S.settingsMsg);
  }
  S.savingProfile = false;
  renderAll();
}

// ---------- 上传照片（相册 / 拍照）→ 电脑端视觉拆解归档 ----------

async function uploadFiles(files) {
  const list = Array.from(files || []).filter((f) => f && (!f.type || f.type.startsWith("image/")));
  if (!list.length) return;
  if (S.importing) return;
  S.importing = true;
  S.importTotal = list.length;
  S.importDone = 0;
  S.importAdded = 0;
  S.importLog = [];
  S.importErrors = [];
  S.importCurrent = list[0].name || "照片";
  renderImportBox();
  for (let i = 0; i < list.length; i += 1) {
    const f = list[i];
    S.importCurrent = f.name || "照片";
    S.importDone = i;
    renderImportBox();
    try {
      const res = await api(`import?name=${encodeURIComponent(f.name || "photo.jpg")}`, { method: "POST", body: f, headers: {} });
      S.importAdded += Number(res.addedCount) || 0;
      S.importLog.push(String(res.message || `已拆解 ${res.addedCount || 0} 件`));
      if (Array.isArray(res.warnings)) S.importLog.push(...res.warnings.map(String));
    } catch (e) {
      S.importErrors.push(`${f.name || "照片"}：${e.message || e}`);
    }
    S.importDone = i + 1;
    renderImportBox();
    await loadState();
  }
  S.importing = false;
  S.importCurrent = "";
  renderImportBox();
  if (S.importErrors.length) toast(`拆解完成：新增 ${S.importAdded} 件，${S.importErrors.length} 张失败`);
  else toast(`拆解归档完成：新增 ${S.importAdded} 件单品`);
}

// ---------- 我的喜欢 / 点击放大 / 调主色 ----------

function normalizeFavs(list) {
  const out = [];
  for (const f of Array.isArray(list) ? list : []) {
    if (!f || !f.key) continue;
    out.push({
      key: String(f.key), title: String(f.title || ""),
      itemIds: Array.isArray(f.itemIds) ? f.itemIds.map(String) : [],
      pinned: !!f.pinned, revision: Number(f.revision) || 0, createdAt: String(f.createdAt || ""), exists: !!f.exists,
    });
  }
  return out;
}

function openLightbox(src, caption) {
  const url = String(src || "");
  if (!url) return;
  let ov = $("#h5Lightbox");
  if (!ov) {
    ov = document.createElement("div");
    ov.id = "h5Lightbox";
    ov.className = "lightbox";
    ov.hidden = true;
    ov.innerHTML = `<button class="lightbox-close" id="h5LightboxClose" type="button" aria-label="关闭大图">${ico("close", 20)}</button><img class="lightbox-img" id="h5LightboxImg" alt="" /><div class="lightbox-cap" id="h5LightboxCap"></div>`;
    document.body.appendChild(ov);
    ov.addEventListener("click", (ev) => {
      if (ev.target.closest("#h5LightboxClose") || ev.target === ov || ev.target.id === "h5LightboxImg") closeLightbox();
    });
  }
  const img = $("#h5LightboxImg");
  if (img) img.src = url;
  const cap = $("#h5LightboxCap");
  if (cap) cap.textContent = caption || "";
  ov.hidden = false;
}
function closeLightbox() {
  const ov = $("#h5Lightbox");
  if (ov) ov.hidden = true;
}

async function toggleLike() {
  if (S.favBusy) return;
  if (!(S.tryonStatus === "ok" && S.tryonUrl && S.tryonImgReady && S.tryonKey)) {
    toast("等 AI 试穿成片加载好后再点喜欢");
    return;
  }
  const localKey = S.tryonKey;
  const likeKey = S.tryonServerKey || S.tryonServerKeys.get(localKey) || "";
  if (!likeKey) {
    toast("试穿成片标识缺失：请点「重新试穿」后再点喜欢");
    return;
  }
  const was = S.currentLiked;
  S.favBusy = true;
  try {
    const res = await api(was ? "favorite/remove" : "favorite/add", { method: "POST", body: JSON.stringify({ key: likeKey }) });
    if (S.data) S.data.favorites = normalizeFavs(res.favorites);
    if (S.tryonKey === localKey) S.currentLiked = !was;
    toast(was ? "已取消喜欢" : (res && res.already ? "已经在「我的喜欢」里了" : "已喜欢：到「我的喜欢」里查看"));
  } catch (e) {
    toast((was ? "取消喜欢失败：" : "喜欢失败：") + (e.message || e));
  }
  S.favBusy = false;
  renderAll();
}

async function pinFavorite(key, pinned) {
  try {
    const res = await api("favorite/pin", { method: "POST", body: JSON.stringify({ key, pinned }) });
    if (S.data) S.data.favorites = normalizeFavs(res.favorites);
    toast(pinned ? "已置顶" : "已取消置顶");
  } catch (e) {
    toast("置顶失败：" + (e.message || e));
  }
  renderAll();
}

async function removeFavorite(key) {
  try {
    const res = await api("favorite/remove", { method: "POST", body: JSON.stringify({ key }) });
    if (S.data) S.data.favorites = normalizeFavs(res.favorites);
    if (S.tryonServerKey === key || S.tryonKey === key) S.currentLiked = false;
    toast("已取消收藏");
  } catch (e) {
    toast("取消收藏失败：" + (e.message || e));
  }
  renderAll();
}

async function setItemColor(id, hex) {
  const involves = selectionIds().includes(id);
  try {
    const res = await api("item/color", { method: "POST", body: JSON.stringify({ id, colorHex: hex }) });
    const it = items().find((x) => x.id === id);
    if (it && res && res.item) {
      it.color = res.item.color || it.color;
      it.colorHex = res.item.colorHex || hex;
      if (res.item.preview != null) it.preview = res.item.preview;
    }
    if (involves) resetTryonLocal();
    toast(res && res.recolored ? "已改色：衣服图片已换成新主色，试穿也会按新颜色生成" : "已更新主色");
  } catch (e) {
    toast("调整主色失败：" + (e.message || e));
  }
  renderAll();
  if (involves && modelOk()) scheduleTryon(220);
}

// ---------- 默认选择页（妆造 / 换装）+ 懒人化妆（手机版） ----------

function chooseMode(mode) {
  S.mode = mode === "makeup" ? "makeup" : mode === "wardrobe" ? "wardrobe" : "home";
  const home = $("#homeScreen"), app = $("#app"), mu = $("#makeupApp");
  if (home) home.hidden = S.mode !== "home";
  if (app) app.hidden = S.mode !== "wardrobe";
  if (mu) mu.hidden = S.mode !== "makeup";
  if (S.mode === "wardrobe") {
    if (!S.data) void loadState();
    else { renderAll(); syncModel(); }
  } else if (S.mode === "makeup") {
    void loadMakeupState(true);
  }
  if (!mode || mode === "home") window.scrollTo(0, 0);
}

function normalizeMakeupState(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const paint = r.painting && typeof r.painting === "object" ? r.painting : {};
  return {
    items: Array.isArray(r.items) ? r.items.filter((x) => x && x.id).map((x) => ({
      id: String(x.id), name: String(x.name || ""), category: String(x.category || ""), categoryLabel: String(x.categoryLabel || ""),
      shape: String(x.shape || "jar"), colorHex: String(x.colorHex || "#c23b2c"), defaultColorHex: String(x.defaultColorHex || ""),
      hint: String(x.hint || ""), selected: !!x.selected,
    })) : [],
    categories: Array.isArray(r.categories) ? r.categories.map((c) => ({ id: String(c.id || ""), label: String(c.label || "") })) : [],
    selectedIds: Array.isArray(r.selectedIds) ? r.selectedIds.map(String) : [],
    current: r.current && typeof r.current === "object" ? r.current : null,
    model: r.model && typeof r.model === "object" ? r.model : { exists: false },
    imageGen: r.imageGen && typeof r.imageGen === "object" ? r.imageGen : { available: false },
    painting: { baseKey: String(paint.baseKey || ""), strokes: Array.isArray(paint.strokes) ? paint.strokes : [] },
  };
}

function muActiveItem() {
  const items = (S.mu && S.mu.items) || [];
  return items.find((x) => x.id === S.muActive) || null;
}

function muLoadImage(url) {
  return new Promise((resolve, reject) => {
    if (!url) { reject(new Error("没有图片地址")); return; }
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("模特底图加载失败：请刷新重试"));
    img.src = url;
  });
}

function muCrop() {
  const img = S.muBaseImg;
  if (img) return upperCropForSize(img.naturalWidth || img.width, img.naturalHeight || img.height);
  return UPPER_CROP;
}

function muInvalidateZoom() {
  S.muZoomUrl = "";
  S.muZoomFor = "";
  S.muStrokeVer = (S.muStrokeVer || 0) + 1;
}

function muComposedUrl() {
  if (!S.muBaseImg) return "";
  const key = String(S.muStrokeVer || 0);
  if (S.muZoomUrl && S.muZoomFor === key) return S.muZoomUrl;
  let cv = null;
  try { cv = compositeMakeupImage(S.muBaseImg, S.muStrokes); } catch (e) { cv = null; }
  S.muZoomUrl = cv ? cv.toDataURL("image/png") : "";
  S.muZoomFor = key;
  return S.muZoomUrl;
}

async function loadMakeupState(showLoading = true) {
  if (showLoading) { S.muLoading = true; renderMakeupPane(); }
  try {
    const raw = await api("makeup/state");
    S.mu = normalizeMakeupState(raw);
    S.muError = "";
    const cur = S.mu.current, model = S.mu.model;
    let url = "", kind = "model", key = "";
    if (cur && cur.exists) {
      url = `api/makeup/look/${encodeURIComponent(cur.id)}.png?v=${encodeURIComponent(cur.createdAt || "")}`;
      kind = "look"; key = `look:${cur.id}`;
    } else if (model && model.exists) {
      url = `api/model?v=${encodeURIComponent(String(model.id || "current") + ":" + String(model.revision || ""))}`;
      kind = "model"; key = `model:${model.id || "current"}`;
    }
    if (url) {
      if (S.muBaseUrl !== url || S.muBaseKey !== key) {
        S.muBaseUrl = url; S.muBaseKey = key; S.muBaseKind = kind; S.muBaseImg = null;
        const paint = S.mu.painting || {};
        S.muStrokes = paint.baseKey === key && Array.isArray(paint.strokes)
          ? paint.strokes.filter((x) => x && Array.isArray(x.points) && x.points.length)
          : [];
        muInvalidateZoom();
        try { S.muBaseImg = await muLoadImage(url); } catch (e) { S.muBaseImg = null; S.muError = e.message || String(e); }
      }
    } else {
      S.muBaseUrl = ""; S.muBaseKey = ""; S.muBaseKind = "model"; S.muBaseImg = null; S.muStrokes = [];
    }
    const items = S.mu.items;
    if (!items.some((x) => x.id === S.muActive && canBrushItem(x))) {
      const pref = items.find((x) => x.selected && canBrushItem(x)) || items.find((x) => canBrushItem(x));
      S.muActive = pref ? pref.id : "";
    }
  } catch (e) {
    S.muError = e.message || String(e);
  }
  S.muLoading = false;
  if (S.mode === "makeup") renderMakeupPane();
}

function muDrawPreview() {
  const cv = $("#muCanvas");
  if (!cv || !S.muBaseImg) return;
  const rect = cv.getBoundingClientRect();
  const cssW = Math.round(rect.width || 0);
  if (!cssW) { requestAnimationFrame(() => { if ($("#muCanvas") === cv && S.mode === "makeup") muDrawPreview(); }); return; }
  const cssH = Math.round(rect.height || cssW / PREVIEW_ASPECT);
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const W = Math.max(2, Math.round(cssW * dpr));
  const H = Math.max(2, Math.round(cssH * dpr));
  if (cv.width !== W) cv.width = W;
  if (cv.height !== H) cv.height = H;
  renderMakeupCanvas(cv, S.muBaseImg, muCrop(), S.muStrokes);
}

function muDrawSegment(stroke, fromPoint) {
  const cv = $("#muCanvas");
  if (!cv || !S.muBaseImg) return;
  const ctx = cv.getContext("2d");
  if (!ctx) return;
  drawMakeupStroke(ctx, S.muBaseImg, muCrop(), cv.width, cv.height, stroke, fromPoint);
}

function muMoveCursor(ev, cv) {
  const cur = $("#muCursor");
  if (!cur || !cv) return;
  const item = muActiveItem();
  if (!item || !canBrushItem(item)) { cur.style.display = "none"; return; }
  const rect = cv.getBoundingClientRect();
  const stage = cv.parentElement;
  const srect = stage ? stage.getBoundingClientRect() : rect;
  const preset = brushPresetFor(item, S.muSizeMul, S.muOpMul);
  const d = Math.max(10, Math.min(140, preset.size * rect.width));
  cur.style.display = "block";
  cur.style.width = `${d}px`;
  cur.style.height = `${d}px`;
  cur.style.left = `${ev.clientX - srect.left - d / 2}px`;
  cur.style.top = `${ev.clientY - srect.top - d / 2}px`;
  cur.style.borderColor = preset.erase ? "#ffffff" : (normalizeHex(item.colorHex) || "#ffffff");
}

function muHideCursor() {
  const cur = $("#muCursor");
  if (cur) cur.style.display = "none";
}

let muPaintTimer = 0;
function muPersistPainting() {
  clearTimeout(muPaintTimer);
  const seq = ++S.muSaveSeq;
  muPaintTimer = setTimeout(async () => {
    if (!S.muBaseKey || seq !== S.muSaveSeq) return;
    const baseKey = S.muBaseKey;
    try {
      const raw = await api("makeup/painting", { method: "POST", body: JSON.stringify({ baseKey, strokes: S.muStrokes }) });
      if (S.muBaseKey !== baseKey) return;
      if (S.mu && raw && raw.painting) S.mu.painting = { baseKey: String(raw.painting.baseKey || baseKey), strokes: Array.isArray(raw.painting.strokes) ? raw.painting.strokes : S.muStrokes };
    } catch (e) { /* 笔画自动保存失败不打扰：保存 / 归档时会一并提交 */ }
  }, 420);
}

function muUpdateBrushUi() {
  const n = S.muStrokes.length;
  const badge = $("#muBadge");
  if (badge) badge.textContent = `上半身预览 · ${n ? n + " 笔" : "画笔上妆"}`;
  const undo = $("#muUndoBtn");
  if (undo) undo.disabled = !!S.muBusy || !n;
  const clr = $("#muClearBtn");
  if (clr) clr.disabled = !!S.muBusy || !n;
  const save = $("#muSaveBtn");
  if (save) save.disabled = !!S.muBusy || !S.muBaseImg || !n;
  const cur = S.mu && S.mu.current;
  const arch = $("#muArchiveBtn");
  if (arch) arch.disabled = !!S.muBusy || !S.muBaseImg || (!n && !cur);
  const now = $("#muBrushNow");
  if (now) {
    const it = muActiveItem();
    if (it && canBrushItem(it)) {
      const p = brushPresetFor(it, S.muSizeMul, S.muOpMul);
      now.innerHTML = `<i class="color-dot" style="background:${esc(it.colorHex)}"></i><b>${esc(it.name)}</b><span class="hint">${p.erase ? "橡皮擦 · 擦回原图" : `画笔 · ${esc(it.categoryLabel || "")}`}</span>`;
    } else if (it) {
      now.innerHTML = `<span class="hint">${esc(it.name)} 是化妆工具，不能上色：请选彩妆当画笔，卸妆水 / 卸妆棉可当橡皮擦</span>`;
    } else {
      now.innerHTML = `<span class="hint">先在下面点一件化妆品当画笔</span>`;
    }
  }
  const sizeEl = $("#muBrushSize");
  if (sizeEl && document.activeElement !== sizeEl) sizeEl.value = String(S.muSizeMul);
  const opEl = $("#muBrushOp");
  if (opEl && document.activeElement !== opEl) opEl.value = String(S.muOpMul);
}

function bindMakeupCanvas() {
  const cv = $("#muCanvas");
  if (!cv || cv.dataset.bound === "1") return;
  cv.dataset.bound = "1";
  const down = (ev) => {
    if (!S.muBaseImg || S.muBusy) return;
    if (ev.pointerType === "mouse" && ev.button !== 0) return;
    const item = muActiveItem();
    if (!item || !canBrushItem(item)) {
      ev.preventDefault();
      toast(item ? `${item.name} 是化妆工具，不能上色：请选口红 / 腮红 / 眼影等彩妆当画笔，卸妆水 / 卸妆棉可当橡皮擦` : "先在下面点一件化妆品当画笔（如口红、腮红）");
      return;
    }
    ev.preventDefault();
    try { cv.setPointerCapture(ev.pointerId); } catch (e) { /* ignore */ }
    const rect = cv.getBoundingClientRect();
    const [nx, ny] = mapPointerToImage(ev.clientX, ev.clientY, rect, muCrop());
    const stroke = newStroke(item, item.colorHex, S.muSizeMul, S.muOpMul);
    stroke.points.push(clampStrokePoint(nx, ny));
    S.muActiveStroke = stroke;
    S.muStrokes.push(stroke);
    S.muPainting = true;
    S.muMsg = "";
    muInvalidateZoom();
    muDrawSegment(stroke, 0);
    muMoveCursor(ev, cv);
    muUpdateBrushUi();
  };
  const move = (ev) => {
    muMoveCursor(ev, cv);
    if (!S.muPainting || !S.muActiveStroke) return;
    ev.preventDefault();
    const rect = cv.getBoundingClientRect();
    const [nx, ny] = mapPointerToImage(ev.clientX, ev.clientY, rect, muCrop());
    const pts = S.muActiveStroke.points;
    const last = pts[pts.length - 1];
    if (last && rect.width > 0) {
      const d = Math.hypot((nx - last[0]) * rect.width, (ny - last[1]) * rect.height);
      if (d < 1.1) return;
    }
    pts.push(clampStrokePoint(nx, ny));
    muDrawSegment(S.muActiveStroke, pts.length - 1);
  };
  const up = (ev) => {
    if (!S.muPainting) return;
    S.muPainting = false;
    S.muActiveStroke = null;
    try { cv.releasePointerCapture(ev.pointerId); } catch (e) { /* ignore */ }
    muInvalidateZoom();
    muUpdateBrushUi();
    muPersistPainting();
  };
  cv.addEventListener("pointerdown", down);
  cv.addEventListener("pointermove", move);
  cv.addEventListener("pointerup", up);
  cv.addEventListener("pointercancel", up);
  cv.addEventListener("pointerenter", (ev) => muMoveCursor(ev, cv));
  cv.addEventListener("pointerleave", muHideCursor);
}

function renderMakeupPane() {
  const pane = $("#makeupPane");
  if (!pane || S.mode !== "makeup") return;
  const st = S.mu || { items: [], categories: [], selectedIds: [], current: null, model: { exists: false } };
  const items = st.items;
  const cats = st.categories;
  const selected = items.filter((x) => x.selected);
  const chip = $("#muChip");
  if (chip) chip.textContent = `已选 ${selected.length} / 8`;
  const counts = {};
  for (const it of items) counts[it.category] = (counts[it.category] || 0) + 1;
  const catChips = [{ id: "all", label: "全部" }, ...cats]
    .map((c) => `<button type="button" class="chip ${S.muCat === c.id ? "active" : ""}" data-mu-act="cat" data-cat="${esc(c.id)}">${esc(c.label)} ${c.id === "all" ? items.length : (counts[c.id] || 0)}</button>`).join("");
  const list = items.filter((it) => S.muCat === "all" || it.category === S.muCat);
  const tag = `${S.muBaseKind === "look" ? "当前妆造" : "基础模特"} · 上半身预览 · 点「放大看全身」看全身照`;
  let stage = "";
  if (S.muBaseImg) {
    stage = `<div class="mu-stage" id="muStage">
        <canvas id="muCanvas" class="mu-canvas" aria-label="模特上半身预览：选一件化妆品当画笔，直接在脸上涂抹上妆"></canvas>
        <div class="mu-brush-cursor" id="muCursor"></div>
        ${S.muBusy ? `<div class="stage-overlay">${spinner}<span>${esc(S.muBusyText || "处理中…")}</span></div>` : ""}
        <span class="stage-tag">${esc(tag)}</span>
      </div>`;
  } else {
    const hint = S.muBusy
      ? `${spinner} ${esc(S.muBusyText || "处理中…")}`
      : S.muLoading
        ? "正在读取化妆箱…"
        : (S.muError ? esc(S.muError) : "还没有模特底图：点下面「生成基础模特」生成一位默认女模特（约 15~30 秒），之后就能直接用画笔在脸上上妆");
    stage = `<div class="mu-stage empty"><div class="stage-hint">${hint}</div>${(!S.muBusy && !S.muLoading && !S.muBaseImg) ? `<div class="mu-stage-empty-acts"><button class="btn small" type="button" data-mu-act="makeModel">生成基础模特</button></div>` : ""}</div>`;
  }
  const cur = st.current;
  const act = muActiveItem();
  const actLine = act && canBrushItem(act)
    ? `<b>当前画笔：</b>${esc(act.name)} <i class="color-dot" style="background:${esc(act.colorHex)}"></i> · 在模特上半身按住手指拖动即可实时上妆`
    : "在下面化妆箱点一件化妆品当画笔（如口红、腮红），再在模特脸上按住拖动即可实时上妆；卸妆水 / 卸妆棉当橡皮擦。";
  const n = S.muStrokes.length;
  pane.innerHTML = `
    ${S.muError ? `<div class="note error">${esc(S.muError)}</div>` : ""}
    <div class="mu-preview-head"><span class="mu-badge" id="muBadge">上半身预览 · ${n ? n + " 笔" : "画笔上妆"}</span></div>
    ${stage}
    <div class="mu-brushbar" id="muBrushBar">
      <span class="mu-brush-now" id="muBrushNow"></span>
      <label class="mu-range"><span>大小</span><input type="range" id="muBrushSize" min="0.4" max="2.2" step="0.1" value="${esc(S.muSizeMul)}" aria-label="画笔大小"></label>
      <label class="mu-range"><span>浓淡</span><input type="range" id="muBrushOp" min="0.3" max="1.6" step="0.1" value="${esc(S.muOpMul)}" aria-label="画笔浓淡"></label>
      <div class="mu-brush-acts">
        <button class="btn small" id="muUndoBtn" type="button" data-mu-act="undo" ${S.muBusy || !n ? "disabled" : ""}>撤销</button>
        <button class="btn small" id="muClearBtn" type="button" data-mu-act="clearPaint" ${S.muBusy || !n ? "disabled" : ""}>卸妆</button>
      </div>
    </div>
    <div class="actions">
      <button class="btn primary" id="muSaveBtn" type="button" data-mu-act="savePaint" ${S.muBusy || !S.muBaseImg || !n ? "disabled" : ""}>保存手绘妆造</button>
      <button class="btn" id="muArchiveBtn" type="button" data-mu-act="archive" ${S.muBusy || !S.muBaseImg || (!n && !cur) ? "disabled" : ""}>归档为衣柜模特</button>
      <button class="btn" type="button" data-mu-act="zoom" ${!S.muBaseImg ? "disabled" : ""}>放大看全身</button>
      <button class="btn" type="button" data-mu-act="generate" ${S.muBusy || !selected.length ? "disabled" : ""}>${S.muBusy && String(S.muBusyText || "").includes("AI") ? `${spinner} ${esc(S.muBusyText || "生成中…")}` : (cur ? "AI 重新生成" : "AI 生成妆造")}</button>
      <button class="btn" type="button" data-mu-act="refresh">刷新</button>
    </div>
    <div class="note" id="muNote">${actLine}${cur ? `<br><b>最近保存：</b>${esc(cur.title)}${cur.archivedModelId ? " · 已归档为衣柜模特" : ""}` : ""}${selected.length ? `<br>已选（AI 生成用）：${esc(selected.map((x) => `${x.name}（${x.colorHex}）`).join("、"))}` : ""}${S.muMsg ? `<br>${esc(S.muMsg)}` : ""}</div>
    <div class="chips mu-cats">${catChips}</div>
    <div class="grid mu-grid" id="muGrid">${list.map((it) => {
      const active = it.id === S.muActive;
      const brushable = canBrushItem(it);
      return `<article class="card mu-card ${it.selected ? "selected" : ""} ${active ? "brush-active" : ""} ${brushable ? "" : "no-brush"}" data-mu-brush="${esc(it.id)}">
      <div class="mu-art">${makeupSvg(it.shape, it.colorHex, 62)}${active ? `<span class="mu-brush-tag">${isEraserItem(it) ? "橡皮擦" : "画笔"}</span>` : ""}</div>
      <div class="card-name">${esc(it.name)}</div>
      <div class="card-meta">${esc(it.categoryLabel || "")}</div>
      <div class="color-row">
        <span class="color-dot" style="background:${esc(it.colorHex)}"></span>
        <input type="color" class="color-pick" data-mu-color="${esc(it.id)}" value="${esc(/^#[0-9a-fA-F]{6}$/.test(it.colorHex || "") ? it.colorHex : "#c23b2c")}" aria-label="调整${esc(it.name)}的颜色" title="一键换色" />
        <button type="button" class="btn small pick-btn ${it.selected ? "on" : ""}" data-mu-act="toggle" data-id="${esc(it.id)}">${it.selected ? "已选" : "选用"}</button>
      </div>
    </article>`;
    }).join("")}</div>`;
  if (S.muBaseImg) {
    bindMakeupCanvas();
    muDrawPreview();
    const cv = $("#muCanvas");
    if (cv) requestAnimationFrame(() => { if ($("#muCanvas") === cv && S.mode === "makeup") muDrawPreview(); });
  }
}

function setMakeupBrush(id) {
  const items = (S.mu && S.mu.items) || [];
  const it = items.find((x) => x.id === id);
  if (!it) return;
  if (!canBrushItem(it)) { toast(`${it.name} 是化妆工具，不能上色：请选口红 / 腮红 / 眼影等彩妆当画笔，卸妆水 / 卸妆棉可当橡皮擦`); return; }
  if (S.muActive === id) return;
  S.muActive = id;
  renderMakeupPane();
}

async function toggleMakeup(id) {
  if (!S.mu) return;
  let ids = S.mu.items.filter((x) => x.selected).map((x) => x.id);
  const wasOn = ids.includes(id);
  ids = wasOn ? ids.filter((x) => x !== id) : ids.concat([id]);
  if (ids.length > 8) { toast("一次最多选 8 件化妆品"); return; }
  const it = S.mu.items.find((x) => x.id === id);
  if (!wasOn && it && canBrushItem(it)) S.muActive = id;
  try {
    const raw = await api("makeup/select", { method: "POST", body: JSON.stringify({ ids }) });
    S.mu = normalizeMakeupState(Object.assign({}, S.mu, raw || {}, { painting: (S.mu && S.mu.painting) || (raw && raw.painting) }));
    S.muMsg = "";
  } catch (e) { toast("选择失败：" + (e.message || e)); }
  renderMakeupPane();
}

async function setMakeupColor(id, hex) {
  try {
    const raw = await api("makeup/color", { method: "POST", body: JSON.stringify({ id, colorHex: hex }) });
    const keepPaint = S.mu ? S.mu.painting : null;
    S.mu = normalizeMakeupState(Object.assign({}, raw || {}, keepPaint ? { painting: keepPaint } : {}));
    S.muMsg = "";
  } catch (e) { toast("换色失败：" + (e.message || e)); }
  renderMakeupPane();
}

async function makeBaseModel() {
  if (S.muBusy) return;
  S.muBusy = true; S.muBusyText = "AI 正在生成基础模特…"; S.muMsg = ""; S.muError = "";
  renderMakeupPane();
  try {
    await api("model/generate", { method: "POST", body: JSON.stringify({ variant: "female", description: "" }) });
    S.muBusy = false; S.muBusyText = "";
    S.muMsg = "基础模特已生成：现在可以直接用画笔在脸上上妆，或点「AI 生成妆造」。";
    await loadMakeupState(false);
  } catch (e) {
    S.muBusy = false; S.muBusyText = "";
    S.muError = e.message || String(e);
    renderMakeupPane();
  }
}

async function generateMakeup() {
  if (S.muBusy) return;
  if (!(S.mu && S.mu.items || []).some((x) => x.selected)) { toast("先在下面选几样化妆品（如粉底液、口红）"); return; }
  S.muBusy = true; S.muBusyText = "AI 正在化妆…"; S.muMsg = ""; S.muError = "";
  renderMakeupPane();
  try {
    const res = await api("makeup/generate", { method: "POST", body: "{}" });
    S.muBusy = false; S.muBusyText = "";
    if (res && res.look) S.muMsg = "AI 妆造已生成：默认显示上半身预览，点「放大看全身」可查看全身照。";
    await loadMakeupState(false);
  } catch (e) {
    S.muBusy = false; S.muBusyText = "";
    S.muError = e.message || String(e);
    toast("生成妆造失败：" + S.muError);
    renderMakeupPane();
  }
}

async function saveMakeupPainting(archive) {
  if (S.muBusy) return;
  if (!S.muBaseImg) { toast("还没有模特底图：先点「生成基础模特」"); return; }
  if (!S.muStrokes.length) { toast("还没有涂抹任何妆容：先用画笔在脸上上妆"); return; }
  S.muBusy = true; S.muBusyText = archive ? "正在合成并归档…" : "正在合成手绘妆造…"; S.muMsg = ""; S.muError = "";
  renderMakeupPane();
  try {
    const dataUrl = muComposedUrl();
    if (!dataUrl) throw new Error("合成手绘妆造失败：请刷新后重试。");
    const items = (S.mu && S.mu.items) || [];
    const usedIds = [];
    for (const s of S.muStrokes) if (s.itemId && !usedIds.includes(s.itemId)) usedIds.push(s.itemId);
    const names = usedIds.map((id) => (items.find((x) => x.id === id) || {}).name).filter(Boolean);
    const title = names.length ? `手绘妆造 · ${names.slice(0, 4).join(" / ")}` : "手绘妆造";
    const res = await api("makeup/save_painting", { method: "POST", body: JSON.stringify({ dataUrl, title, itemIds: usedIds, archive: !!archive }) });
    S.muBusy = false; S.muBusyText = "";
    S.muMsg = archive
      ? `已保存手绘妆造并归档为衣柜模特${res && res.model ? "（" + (res.model.id || "") + "）" : ""}：切到「换装」→ 偏好 → 我的模特里即可选用`
      : "手绘妆造已保存：点「放大看全身」查看全身照，或继续涂抹后再次保存 / 归档为衣柜模特。";
    toast(archive ? "已归档为衣柜模特" : "手绘妆造已保存");
    await loadMakeupState(false);
  } catch (e) {
    S.muBusy = false; S.muBusyText = "";
    S.muError = e.message || String(e);
    toast((archive ? "归档失败：" : "保存失败：") + S.muError);
    renderMakeupPane();
  }
}

async function archiveMakeup() {
  if (S.muBusy) return;
  if (S.muStrokes.length && S.muBaseImg) { await saveMakeupPainting(true); return; }
  if (!(S.mu && S.mu.current)) { toast("先用画笔在模特脸上上妆后归档，或先生成一次 AI 妆造再归档"); return; }
  S.muBusy = true; S.muBusyText = "正在归档…"; S.muMsg = ""; S.muError = "";
  renderMakeupPane();
  try {
    const res = await api("makeup/archive", { method: "POST", body: JSON.stringify({ lookId: S.mu.current.id }) });
    S.muBusy = false; S.muBusyText = "";
    S.muMsg = `已归档为衣柜模特${res && res.model ? "（" + (res.model.id || "") + "）" : ""}：切到「换装」→ 偏好 → 我的模特里即可选用`;
    toast("已归档为衣柜模特");
    await loadMakeupState(false);
  } catch (e) {
    S.muBusy = false; S.muBusyText = "";
    S.muError = e.message || String(e);
    toast("归档失败：" + S.muError);
    renderMakeupPane();
  }
}

// ---------- 渲染 ----------

function renderHeader() {
  const chip = $("#countChip");
  if (chip) chip.textContent = `衣柜 ${items().length} 件`;
}

function renderTabs() {
  document.querySelectorAll("#bottomNav [data-tab]").forEach((b) => b.classList.toggle("on", b.dataset.tab === S.tab));
  $("#paneTry").hidden = S.tab !== "try";
  $("#paneCloset").hidden = S.tab !== "closet";
  $("#paneLikes").hidden = S.tab !== "likes";
  $("#paneMe").hidden = S.tab !== "me";
}

function switchTab(tab, opts = {}) {
  S.tab = tab;
  renderTabs();
  if (tab === "try") renderTryPane();
  else if (tab === "closet") { renderClosetTabs(); renderClosetGrid(); renderImportBox(); }
  else if (tab === "likes") renderLikesPane();
  else renderMePane();
  if (!opts.keepScroll) window.scrollTo(0, 0);
}

function renderAll() {
  renderHeader();
  renderTabs();
  if (S.loading && !S.data) {
    if (S.tab === "try") $("#paneTry").innerHTML = `<div class="empty">${spinner} 正在读取衣柜…</div>`;
    return;
  }
  if (S.loadError && !S.data) {
    if (S.tab === "try") {
      $("#paneTry").innerHTML = `<div class="card-box err"><div>${esc(S.loadError)}</div><button class="btn" type="button" data-act="reload">重试</button></div>`;
    }
    return;
  }
  if (S.tab === "try") renderTryPane();
  if (S.tab === "closet") { renderClosetTabs(); renderClosetGrid(); renderImportBox(); }
  if (S.tab === "likes") renderLikesPane();
  if (S.tab === "me") renderMePane();
}

function renderTryPane() {
  const pane = $("#paneTry");
  if (!pane || S.tab !== "try") return;
  const ig = imageGen();
  const sel = selectedItems();
  const hset = hanfuSet();
  const hasAny = WD_SLOTS.some((s) => !!sel[s.id]) || !!hset;
  const dressOn = !!(sel.upper && sel.upper.category === "dress");
  // loading 必须持续到换装完成：AI 返回后还要等新图真正加载（tryonImgReady）才撤掉 loading
  const loading = S.modelLoading || S.tryonStatus === "loading" || (S.tryonStatus === "ok" && !!S.tryonUrl && !S.tryonImgReady);
  const ok = S.tryonStatus === "ok";
  const showTryon = ok && !!S.tryonUrl && S.tryonImgReady;
  const imgSrc = showTryon ? S.tryonUrl : (S.modelUrl || "");
  const stageLoadingText = S.modelLoading ? (S.modelBusy || "正在生成专属模特…") : "AI 试穿中…";
  let stage;
  if (imgSrc) {
    stage = `<div class="stage ${loading ? "dim" : ""}">
      <button type="button" class="stage-img-btn" data-act="zoomStage" data-src="${esc(imgSrc)}" data-name="${showTryon ? "AI 试穿成片" : "专属模特"}" title="点开放大" ${loading ? "disabled" : ""}>
        <img class="stage-img" src="${esc(imgSrc)}" alt="${showTryon ? "AI 试穿成片" : "专属模特"}" />
      </button>
      ${!loading && showTryon ? `<button type="button" class="stage-fav ${S.currentLiked ? "on" : ""}" data-act="toggleLike" title="${S.currentLiked ? "取消喜欢" : "喜欢这张成片（收藏到我的喜欢）"}" aria-label="${S.currentLiked ? "取消喜欢" : "喜欢"}">${ico("heart", 20)}</button>` : ""}
      ${loading ? `<div class="stage-overlay">${spinner}<span>${esc(stageLoadingText)}</span></div>` : ""}
      <div class="stage-tag">${showTryon ? (hset ? "AI 试穿成片 · 古风套装整套上身" : "AI 试穿成片 · 按单品真实上身") : "专属模特 · AI 生成全身照"}</div>
    </div>`;
  } else {
    const hint = S.modelLoading
      ? "正在生成专属模特全身照（约 10~20 秒）…"
      : !ig.available
        ? "电脑上还没有配置生图通道：请在 Forge 的「设置 → 图像生成」配置豆包或本机网关（混元）"
        : (S.modelError || "还没有专属模特");
    stage = `<div class="stage placeholder">
      <div class="stage-ghost">${ico("hanger", 54)}</div>
      <div class="stage-hint">${esc(hint)}</div>
      ${loading ? `<div class="stage-overlay">${spinner}<span>${esc(stageLoadingText)}</span></div>` : ""}
    </div>`;
  }
  let note = "";
  if (!ig.available) note = `<div class="note error">${esc(ig.note || "还没有配置生图通道：请在电脑上「设置 → 图像生成」配置豆包或本机网关（混元）后再试穿。")}</div>`;
  else if (S.modelLoading) note = `<div class="note">${spinner} 正在生成专属模特全身照（${esc(ig.providerLabel || "豆包 / 混元生图")}，约 10~20 秒）…</div>`;
  else if (S.modelError) note = `<div class="note error">${esc(S.modelError)} <button class="mini-btn" type="button" data-act="genModel" title="重新生成模特" aria-label="重新生成模特">${ico("refresh", 15)}</button></div>`;
  else if (!modelOk()) note = `<div class="note error">还没有专属模特：去「偏好」页生成一个（可写形象特征）或上传一张正面全身照。</div>`;
  else if (loading) note = `<div class="note">${spinner} AI 正在试穿${S.tryonFor ? `：<b>${esc(S.tryonFor)}</b>` : ""}（约 15~25 秒，好后自动显示）…</div>`;
  else if (S.tryonStatus === "error") note = `<div class="note error">${esc(S.tryonError || "AI 试穿失败")} <button class="mini-btn" type="button" data-act="tryon" data-force="1" title="重试" aria-label="重试">${ico("refresh", 15)}</button></div>`;
  else if (ok && S.tryonImgReady) note = `<div class="note ok">AI 试穿完成${S.tryonCached ? "（同一组合已缓存，秒出）" : ""}${S.tryonTookMs ? ` · 用时 ${Math.max(1, Math.round(S.tryonTookMs / 1000))} 秒` : ""}：真实上身效果见上方；不满意可点「重新试穿」。</div>`;
  else if (hasAny) note = `<div class="note">选好单品后会自动 AI 试穿（约 15~25 秒）；同一组合已缓存就秒出。</div>`;
  else note = `<div class="note">在「我的衣柜」点选单品 → 自动 AI 试穿到专属模特身上（真实上身、贴合身体、方向正确）。</div>`;

  const slotChips = hset
    ? `<span class="slot-chip on"><b>整套</b><span class="slot-name">${esc(hset.title)}</span><button type="button" class="slot-x" data-act="clear" aria-label="取消这套古风套装">×</button></span>` +
      (hset.parts || []).map((pt) => `<span class="slot-chip on slot-part" title="${esc(pt.name)}"><b>${esc(pt.slot)}</b><span class="slot-name">${esc(pt.name)}</span></span>`).join("")
    : WD_SLOTS.map((s) => {
    const it = sel[s.id];
    const skipped = s.id === "lower" && dressOn;
    return `<span class="slot-chip ${it ? "on" : ""} ${skipped ? "skip" : ""}">
      <b>${esc(s.label)}</b><span class="slot-name">${it ? esc(it.name) : skipped ? "连衣裙已覆盖" : "未选"}</span>
      ${it ? `<button type="button" class="slot-x" data-act="clearSlot" data-slot="${esc(s.id)}" aria-label="取下">×</button>` : ""}
    </span>`;
  }).join("");

  let tryBtn = "";
  if (loading) tryBtn = `<button class="btn primary" type="button" disabled>${spinner} AI 试穿中…</button>`;
  else if (ok && S.tryonUrl) tryBtn = `<button class="btn" type="button" data-act="tryon" data-force="1">重新试穿</button>`;
  else tryBtn = `<button class="btn primary" type="button" data-act="tryon" ${hasAny && ig.available && modelOk() ? "" : "disabled"}>${ico("sparkles", 15)} AI 试穿</button>`;

  const title = hset ? `古风套装 · ${hset.title}` : S.outfit ? S.outfit.title : hasAny ? outfitTitleFromSelection(S.selected, items()) : "";
  const reason = hset
    ? `古风套装以整套形式试穿（不单独搭配）：${hset.dynastyTitle} · 服装 + 配套发型 / 头饰 / 鞋 一起换上身；点「重新试穿」可重新生成。`
    : S.outfit
    ? S.outfit.reason
    : hasAny
      ? "已选好的单品会自动 AI 试穿；点单品可随时更换，点「自动搭配」让衣柜帮你挑一套。"
      : "点「我的衣柜」挑单品；也可以点「自动搭配」让衣柜帮你挑一套，或在「古风套装」tab 整套试穿。";
  const prof = (S.data && S.data.profile) || {};
  const fb = feedbackStats((S.data && S.data.outfits) || []);
  pane.innerHTML = `
    ${stage}
    ${note}
    <div class="actions">
      ${tryBtn}
      <button class="btn" type="button" data-act="auto">自动搭配</button>
      <button class="btn" type="button" data-act="respin">换一套</button>
      <button class="btn ghost" type="button" data-act="clear" ${hasAny || S.outfit ? "" : "disabled"}>清空</button>
    </div>
    <div class="slots">${slotChips}</div>
    <div class="outfit">${title ? `<div class="outfit-title">${esc(title)}</div>` : ""}<div class="outfit-reason">${esc(reason)}</div></div>
    <div class="feedback-row">
      <span class="hint">${esc(profileSummary(prof))}${fb.like || fb.dislike || fb.worn ? ` · 反馈：喜欢 ${fb.like} / 不喜欢 ${fb.dislike} / 穿过 ${fb.worn}` : ""}</span>
      <div class="feedback">
        <button class="btn small" type="button" data-act="dislike" ${hasAny ? "" : "disabled"}>不太喜欢</button>
        <button class="btn small" type="button" data-act="worn" ${hasAny ? "" : "disabled"}>今天穿了</button>
      </div>
    </div>
    ${items().length ? "" : `<div class="card-box"><b>衣柜还是空的</b><div class="hint">去「我的衣柜」点「+ 添加照片」，选手机相册里的购物截图 / 模特穿搭照 / 对镜自拍 / 平铺拼图，电脑会自动拆出单品、分类并归档（模特穿搭照会逐件 AI 提取成白底单品图）。</div><button class="btn primary" type="button" data-act="goCloset">去添加照片</button></div>`}`;
}

const SEASON_ORDER = ["春夏", "春秋", "秋冬", "四季"];
const itemOrigin = (it) => ((it && it.origin) === "default" ? "default" : "user");
const seasonOf = (it) => String((it && it.season) || "").trim() || "四季";
function itemColorHex(it) {
  return String((it && it.colorHex) || colorHex((it && it.color) || ""));
}
function closetTabItems() {
  if (S.closetTab === "hanfu") return [];
  const tab = S.closetTab === "user" ? "user" : "default";
  return items().filter((it) => (tab === "default" ? itemOrigin(it) === "default" : itemOrigin(it) !== "default"));
}

function renderClosetTabs() {
  const hf = hanfu();
  const hsets = hf.sets || [];
  const box = $("#closetTabs");
  if (box) {
    const all = items();
    const nDef = all.filter((it) => itemOrigin(it) === "default").length;
    const nUser = all.length - nDef;
    box.innerHTML = `<button type="button" class="ctab ${S.closetTab === "default" ? "on" : ""}" data-act="closetTab" data-tab="default">系统默认 <b>${nDef}</b></button><button type="button" class="ctab ${S.closetTab === "user" ? "on" : ""}" data-act="closetTab" data-tab="user">用户生成 <b>${nUser}</b></button><button type="button" class="ctab ${S.closetTab === "hanfu" ? "on" : ""}" data-act="closetTab" data-tab="hanfu" title="古风套装（整套选择，不单独搭配）">古风套装 <b>${hsets.length}</b></button>`;
  }
  const side = $("#catChips");
  if (!side) return;
  if (S.closetTab === "hanfu") {
    const counts = {};
    for (const x of hsets) counts[x.dynasty] = (counts[x.dynasty] || 0) + 1;
    const chips = [{ id: "all", label: "全部", n: hsets.length }];
    for (const d of hf.dynasties || []) {
      if (counts[d.slug] || S.cat === d.slug) chips.push({ id: d.slug, label: d.title, n: counts[d.slug] || 0 });
    }
    side.innerHTML = chips.map((c) => `<button type="button" class="chip ${S.cat === c.id ? "active" : ""}" data-act="cat" data-cat="${esc(c.id)}">${esc(c.label)} <b>${c.n}</b></button>`).join("");
    return;
  }
  const list = closetTabItems();
  const searched = filterItems(list, { cat: "all", query: S.query });
  const counts = {};
  for (const it of searched) counts[it.category] = (counts[it.category] || 0) + 1;
  const chips = [{ id: "all", label: "全部", n: searched.length }];
  for (const c of WD_CATEGORIES) {
    if (counts[c.id] || S.cat === c.id) chips.push({ id: c.id, label: c.label, n: counts[c.id] || 0 });
  }
  side.innerHTML = chips.map((c) => `<button type="button" class="chip ${S.cat === c.id ? "active" : ""}" data-act="cat" data-cat="${esc(c.id)}">${esc(c.label)} <b>${c.n}</b></button>`).join("");
}

function hanfuSetCard(x) {
  const active = S.hanfuSetId === x.id;
  return `<article class="card hanfu-card ${active ? "selected" : ""}" data-hanfu-id="${esc(x.id)}">
    <button type="button" class="card-img card-img-btn hanfu-cover-btn" data-act="zoomHanfu" data-id="${esc(x.id)}" aria-label="放大查看 ${esc(x.title)}">
      <img src="api/hanfu/${esc(x.cover)}" alt="${esc(x.title)}" loading="lazy" decoding="async">
      ${active ? `<span class="card-slot">已选 · 整套</span>` : ""}
    </button>
    <div class="card-name">${esc(x.title)}</div>
    <div class="card-meta"><span>${esc(x.dynastyTitle)}</span></div>
    <div class="hanfu-parts">${(x.parts || []).map((pt) => `<span title="${esc(pt.name)}">${esc(pt.slot)} · ${esc(pt.name)}</span>`).join("")}</div>
    <button type="button" class="btn small pick-btn ${active ? "on" : ""}" data-act="hanfuSelect" data-id="${esc(x.id)}">${active ? "已选 · 整套试穿" : "整套试穿"}</button>
  </article>`;
}

function closetItemCard(it) {
  const slotKey = Object.keys(S.selected).find((k) => S.selected[k] === it.id) || "";
  const isDef = itemOrigin(it) === "default";
  const busy = S.busyItem === it.id;
  const hex = itemColorHex(it);
  const imgSrc = it.preview ? it.preview : `api/thumb/${encodeURIComponent(it.id)}?v=${encodeURIComponent(hex)}`;
  const pickVal = /^#[0-9a-fA-F]{6}$/.test(hex) ? hex : "#b9a89a";
  return `<article class="card ${slotKey ? "selected" : ""}" data-id="${esc(it.id)}">
    <button type="button" class="card-img card-img-btn" data-act="zoomItem" data-id="${esc(it.id)}" data-name="${esc(it.name)}" title="点开放大查看" aria-label="放大查看 ${esc(it.name)}">
      <img src="${esc(imgSrc)}" alt="${esc(it.name)}" loading="lazy" decoding="async">
      ${slotKey ? `<span class="card-slot">${esc(slotLabel(slotKey))}</span>` : ""}
      ${it.favorite ? `<span class="card-fav" title="已收藏：自动搭配优先">${ico("star", 14)}</span>` : ""}
      ${!isDef && it.cutout === false ? `<span class="card-photo" title="复杂背景保留矩形（AI 试穿时作为单品参考图）">原图</span>` : ""}
    </button>
    <div class="card-name">${esc(it.name)}</div>
    <div class="card-meta"><i class="color-dot" style="background:${esc(hex)}"></i><span>${esc(it.color || "未知")}${isDef && it.season ? " · " + esc(it.season) : (it.style && it.style.length ? " · " + esc(it.style.slice(0, 2).join(" / ")) : "")}</span></div>
    <div class="color-row">
      <span class="color-row-k">主色</span>
      <span class="color-dot color-dot-lg" style="background:${esc(hex)}"></span>
      <input type="color" class="color-pick" data-color-id="${esc(it.id)}" value="${esc(pickVal)}" aria-label="调整${esc(it.name)}的主色" title="调主色（只改主色，不改图片）">
      <button type="button" class="btn small pick-btn ${slotKey ? "on" : ""}" data-act="toggleItem" data-id="${esc(it.id)}">${slotKey ? `已选 · ${esc(slotLabel(slotKey))}` : "选去试穿"}</button>
    </div>
    ${isDef ? "" : `<div class="card-foot">
        <select data-cat-id="${esc(it.id)}" aria-label="修改分类" ${busy ? "disabled" : ""}>${WD_CATEGORIES.map((c) => `<option value="${c.id}" ${c.id === it.category ? "selected" : ""}>${esc(c.label)}</option>`).join("")}</select>
        <button type="button" class="mini-btn ${it.favorite ? "on" : ""}" data-act="fav" data-id="${esc(it.id)}" title="收藏：自动搭配优先选它" aria-label="收藏" ${busy ? "disabled" : ""}>${ico("star", 15)}</button>
        <button type="button" class="mini-btn" data-act="removeItem" data-id="${esc(it.id)}" title="移出衣柜（保留原图副本）" ${busy ? "disabled" : ""}>${ico("close", 13)}</button>
      </div>`}
  </article>`;
}

function renderClosetGrid() {
  const grid = $("#closetGrid");
  const empty = $("#closetEmpty");
  if (!grid || !empty) return;
  if (S.closetTab === "hanfu") {
    const hf = hanfu();
    const list = (hf.sets || []).filter((x) => S.cat === "all" || x.dynasty === S.cat);
    if (!list.length) {
      grid.innerHTML = "";
      empty.innerHTML = `<div class="hint">没有匹配的古风套装：换个朝代试试。</div>`;
      return;
    }
    empty.innerHTML = "";
    const groups = new Map();
    for (const x of list) { if (!groups.has(x.dynasty)) groups.set(x.dynasty, []); groups.get(x.dynasty).push(x); }
    const order = (hf.dynasties || []).map((d) => d.slug);
    const keys = [...order.filter((k) => groups.has(k)), ...[...groups.keys()].filter((k) => !order.includes(k))];
    grid.innerHTML = keys.map((k) => {
      const d = (hf.dynasties || []).find((z) => z.slug === k);
      return `<section class="season-block">
        <div class="season-head"><span>${esc(d ? d.title : k)}</span><b>${groups.get(k).length} 套</b></div>
        <div class="grid">${groups.get(k).map(hanfuSetCard).join("")}</div>
      </section>`;
    }).join("");
    return;
  }
  const tabList = closetTabItems();
  const shown = filterItems(tabList, { cat: S.cat, query: S.query });
  if (!tabList.length) {
    grid.innerHTML = "";
    empty.innerHTML = S.closetTab === "user"
      ? `<div class="card-box"><b>还没有 AI 解析的衣服</b><div class="hint">点上方「+ 添加照片」，从手机相册选购物截图 / 模特穿搭照 / 对镜自拍 / 平铺拼图——电脑上的视觉模型会自动拆出多件单品（上衣 / 裤子 / 半身裙 / 长裙 / 鞋子…）、分类并抠图归档，拆出来的衣物会出现在这里。</div></div>`
      : `<div class="card-box"><b>系统默认衣物为空</b><div class="hint">当前版本没有内置默认衣物资源。</div></div>`;
    return;
  }
  if (!shown.length) {
    grid.innerHTML = "";
    empty.innerHTML = `<div class="hint">没有匹配的单品：换个关键词或分类试试。</div>`;
    return;
  }
  empty.innerHTML = "";
  const groups = new Map();
  for (const it of shown) {
    const sea = seasonOf(it);
    if (!groups.has(sea)) groups.set(sea, []);
    groups.get(sea).push(it);
  }
  const order = [...SEASON_ORDER.filter((x) => groups.has(x)), ...[...groups.keys()].filter((x) => !SEASON_ORDER.includes(x))];
  grid.innerHTML = order.map((sea) => `<section class="season-block">
      <div class="season-head"><span>${esc(sea)}</span><b>${groups.get(sea).length} 件</b></div>
      <div class="grid">${groups.get(sea).map(closetItemCard).join("")}</div>
    </section>`).join("");
}

function renderLikesPane() {
  const pane = $("#paneLikes");
  if (!pane || S.tab !== "likes") return;
  const favs = Array.isArray(S.data && S.data.favorites) ? S.data.favorites : [];
  if (!favs.length) {
    pane.innerHTML = `<div class="empty">${ico("heart", 40)}<div><b>还没有喜欢的成片</b></div><div class="hint">在「试衣间」AI 试穿出满意的成片后，点成片右上角的爱心收藏到这里；可以置顶或取消收藏，点图片放大查看。</div></div>`;
    return;
  }
  pane.innerHTML = `<div class="likes-head"><b>我的喜欢</b><span class="hint">${favs.length} 张 · 置顶在前 · 点图片放大</span></div>
    <div class="likes-grid">${favs.map((f) => {
      const src = `api/favorite/${encodeURIComponent(f.key)}.png?v=${encodeURIComponent(f.createdAt || "")}`;
      return `<article class="fav-card ${f.pinned ? "pinned" : ""}" data-fav-key="${esc(f.key)}">
        <button type="button" class="fav-img-btn" data-act="zoomFav" data-src="${esc(src)}" data-name="${esc(f.title || "喜欢的成片")}" title="点开放大">
          <img src="${esc(src)}" alt="${esc(f.title || "喜欢的成片")}" loading="lazy" decoding="async">
          ${f.pinned ? `<span class="fav-pin-tag">已置顶</span>` : ""}
        </button>
        <div class="fav-title">${esc(f.title || "喜欢的成片")}</div>
        <div class="fav-acts">
          <button type="button" class="btn small" data-act="pinFav" data-key="${esc(f.key)}" data-pinned="${f.pinned ? "1" : "0"}">${f.pinned ? "取消置顶" : "置顶"}</button>
          <button type="button" class="btn small" data-act="unfav" data-key="${esc(f.key)}">取消收藏</button>
        </div>
      </article>`;
    }).join("")}</div>`;
}

function renderImportBox() {
  const box = $("#importBox");
  if (!box) return;
  const hasLog = S.importLog.length || S.importErrors.length;
  if (!S.importing && !hasLog) {
    box.hidden = true;
    box.innerHTML = "";
    return;
  }
  box.hidden = false;
  if (S.importing) {
    const cur = Math.min(S.importDone + 1, S.importTotal || 1);
    const pct = S.importTotal ? Math.round((S.importDone / S.importTotal) * 100) : 0;
    box.innerHTML = `<div class="import-row">${spinner}<span>正在拆解第 ${cur}/${S.importTotal || 1} 张：<b>${esc(S.importCurrent)}</b>（电脑上自动拆解 → 分类 → 抠图归档；模特穿搭照会逐件 AI 提取衣服，约 10~25 秒）</span></div>
      <div class="import-bar"><i style="width:${pct}%"></i></div>`;
    return;
  }
  const errs = S.importErrors.length ? `<div class="import-err">${S.importErrors.map((e) => `<div>${esc(e)}</div>`).join("")}</div>` : "";
  const logs = S.importLog.slice(-3).map((l) => `<div>${esc(l)}</div>`).join("");
  box.innerHTML = `<div class="import-row"><b>上次导入：</b><span>新增 ${S.importAdded} 件单品</span></div>${errs}${logs}`;
}

function renderMePane() {
  const pane = $("#paneMe");
  if (!pane || S.tab !== "me") return;
  const ig = imageGen();
  const model = (S.data && S.data.model) || {};
  const models = Array.isArray(S.data && S.data.models) ? S.data.models : [];
  const prof = (S.data && S.data.profile) || {};
  const modelStatus = S.modelLoading
    ? `${spinner} ${esc(S.modelBusy || "正在处理模特照片…")}`
    : model.exists
      ? `当前模特：${esc(modelLabel(model))} · 第 ${Number(model.revision) || 1} 版${model.kind === "uploaded" ? "" : ` · ${esc(modelSubtitle(model))}`}`
      : (S.modelError ? `生成失败：${esc(S.modelError)}` : "还没有专属模特：生成一个（可写形象特征）或上传一张正面全身照即可");
  const modelList = models.length
    ? models.map((m) => {
        const src = `api/model?id=${encodeURIComponent(m.id)}&v=${Number(m.revision) || 0}`;
        return `<div class="model-item ${m.active ? "active" : ""}" data-model-id="${esc(m.id)}">
          <button type="button" class="model-thumb-btn" data-act="zoomImg" data-src="${esc(src)}" data-name="${esc(modelLabel(m))}" title="点开放大">
            <img class="model-thumb" src="${esc(src)}" alt="${esc(modelLabel(m))}" loading="lazy" decoding="async">
          </button>
          <div class="model-info"><b>${esc(modelLabel(m))} · 第 ${Number(m.revision) || 1} 版 ${m.active ? '<span class="badge ok">当前使用</span>' : ""}</b><span>${esc(modelSubtitle(m))}</span></div>
          <div class="model-acts">
            ${m.active ? "" : `<button type="button" class="btn small" data-act="switchModel" data-id="${esc(m.id)}">用这个</button>`}
            <button type="button" class="btn small" data-act="removeModel" data-id="${esc(m.id)}" title="删除这个模特（移到衣柜 trash/model/ 保留）">删除</button>
          </div>
        </div>`;
      }).join("")
    : `<div class="hint">模特库还是空的：生成一个或上传一张正面全身照。</div>`;
  pane.innerHTML = `
    <div class="card-box" id="modelCard">
      <div class="box-head"><b>我的模特（AI 生成 / 上传照片）</b><span class="badge ${ig.available ? "ok" : "warn"}">${ig.available ? esc(ig.providerLabel || "生图就绪") : "未配置生图通道"}</span></div>
      <div class="hint">${modelStatus}</div>
      <label class="field"><span>形象特征（可选，生成时按描述画）</span><input id="modelDesc" type="text" maxlength="120" placeholder="如 身高 172cm、黑色长直发、戴眼镜、偏瘦、25 岁左右" value="${esc(S.modelDesc || "")}"></label>
      <div class="field-row">
        <label class="field"><span>模特类型</span>
          <select id="modelVariant">
            <option value="female" ${(model.variant || "female") !== "male" ? "selected" : ""}>女模特（默认）</option>
            <option value="male" ${model.variant === "male" ? "selected" : ""}>男模特</option>
          </select>
        </label>
        <button class="btn primary" type="button" data-act="genModel" ${S.modelLoading || !ig.available ? "disabled" : ""}>${S.modelLoading ? `${spinner} ${esc(S.modelBusy || "处理中…")}` : "生成新模特"}</button>
        <button class="btn" type="button" data-act="pickModelPhoto" ${S.modelLoading ? "disabled" : ""}>${ico("upload", 15)} 上传照片当模特</button>
        <input id="modelPhotoInput" type="file" accept="image/*" hidden>
      </div>
      <div class="hint">${esc(ig.note || "")}；上传的照片只把处理后的副本存进衣柜 <code>model/</code>，原图不改动；生成 / 上传的模特都保留在下方，点「用这个」切换。</div>
      <div class="box-head"><b>我的模特库</b><span class="hint">${models.length} 位 · 点图放大</span></div>
      <div class="model-list">${modelList}</div>
    </div>
    <div class="card-box">
      <div class="box-head"><b>它认识你了 · 偏好</b><span class="hint">自动搭配会参考</span></div>
      <label class="field"><span>城市</span><input id="meCity" type="text" maxlength="16" placeholder="如 广州" value="${esc(prof.city || "")}"></label>
      <label class="field"><span>身材特点</span><input id="meBody" type="text" maxlength="60" placeholder="如 肩膀宽 / 小个子 / 梨形身材 / 偏瘦" value="${esc(prof.body || "")}"></label>
      <label class="field"><span>不穿的颜色</span><input id="meAvoid" type="text" maxlength="60" placeholder="如 荧光绿、橙色（顿号 / 逗号分隔）" value="${esc((prof.avoidColors || []).join("、"))}"></label>
      <label class="field"><span>喜欢的风格</span><input id="meStyles" type="text" maxlength="60" placeholder="如 复古、通勤、甜美、工装" value="${esc((prof.styles || []).join("、"))}"></label>
      <button class="btn primary" type="button" data-act="saveProfile" ${S.savingProfile ? "disabled" : ""}>${S.savingProfile ? `${spinner} 保存中…` : "保存偏好"}</button>
      <div class="hint">${esc(S.settingsMsg || "告诉它「我肩膀宽，不穿荧光色，喜欢复古」——保存后自动搭配优先按此挑选。")}</div>
    </div>
    <div class="card-box">
      <div class="box-head"><b>关于手机版</b></div>
      <div class="hint">· 手机只是界面：照片拆解、专属模特生图、AI 试穿都在<b>电脑上的 Forge</b> 里完成（本机网关混元 / 豆包），Key 不出本机。</div>
      <div class="hint">· 衣柜数据与电脑端共用 <code>~/Documents/ForgeWardrobe/</code>；在手机或电脑任一端改了，另一端点「刷新」就能看到。</div>
      <div class="hint">· 需要手机和电脑连<b>同一个 Wi-Fi</b>，电脑上的 Forge 保持开着；出门在外时可用「手机访问」弹窗里的 cpolar 内网穿透。</div>
      <button class="btn" type="button" data-act="reload">刷新衣柜数据</button>
    </div>`;
}

// ---------- 事件 ----------

function bindEvents() {
  document.addEventListener("click", (ev) => {
    const homeBtn = ev.target.closest("[data-home]");
    if (homeBtn) { chooseMode(homeBtn.dataset.home || "home"); return; }
    if (ev.target.closest("#muHomeBtn")) { chooseMode("home"); return; }
    const muBtn = ev.target.closest("[data-mu-act]");
    if (muBtn) {
      const act = muBtn.dataset.muAct || "";
      if (act === "cat") { S.muCat = muBtn.dataset.cat || "all"; renderMakeupPane(); return; }
      if (act === "toggle") { void toggleMakeup(muBtn.dataset.id || ""); return; }
      if (act === "generate") { void generateMakeup(); return; }
      if (act === "archive") { void archiveMakeup(); return; }
      if (act === "savePaint") { void saveMakeupPainting(false); return; }
      if (act === "makeModel") { void makeBaseModel(); return; }
      if (act === "undo") {
        if (S.muBusy || !S.muStrokes.length) return;
        S.muStrokes.pop();
        muInvalidateZoom();
        muPersistPainting();
        renderMakeupPane();
        return;
      }
      if (act === "clearPaint") {
        if (S.muBusy || !S.muStrokes.length) return;
        S.muStrokes = [];
        muInvalidateZoom();
        muPersistPainting();
        renderMakeupPane();
        return;
      }
      if (act === "refresh") { S.muMsg = ""; void loadMakeupState(true); return; }
      if (act === "zoom") {
        if (!S.muBaseImg) { toast("还没有可查看的模特 / 妆造图"); return; }
        const url = muComposedUrl();
        if (!url) { toast("放大看全身失败：请刷新后重试"); return; }
        openLightbox(url, S.muBaseKind === "look" ? "妆造 · 全身照（含手绘妆容）" : "基础模特 · 全身照（含手绘妆容）");
        return;
      }
    }
    const muBrush = ev.target.closest("[data-mu-brush]");
    if (muBrush && !ev.target.closest(".color-row")) {
      setMakeupBrush(muBrush.dataset.muBrush || "");
      return;
    }
    const tabBtn = ev.target.closest("#bottomNav [data-tab]");
    if (tabBtn) { switchTab(tabBtn.dataset.tab || "try"); return; }
    if (ev.target.closest("select")) return; // 下拉交给 change 事件，别触发卡片选中
    const btn = ev.target.closest("[data-act]");
    if (!btn) return;
    const act = btn.dataset.act || "";
    if (act === "toggleItem") { toggleItem(btn.dataset.id || ""); return; }
    if (act === "closetTab") { S.closetTab = btn.dataset.tab === "hanfu" ? "hanfu" : btn.dataset.tab === "user" ? "user" : "default"; S.cat = "all"; renderClosetTabs(); renderClosetGrid(); return; }
    if (act === "hanfuSelect") { selectHanfu(btn.dataset.id || ""); return; }
    if (act === "zoomHanfu") {
      const zs = hanfuSets().find((x) => x.id === btn.dataset.id);
      if (zs) openLightbox(`api/hanfu/${zs.cover}`, `古风套装 · ${zs.title}`);
      return;
    }
    if (act === "cat") { S.cat = btn.dataset.cat || "all"; renderClosetTabs(); renderClosetGrid(); return; }
    if (act === "zoomItem") { const zid = btn.dataset.id || ""; const zit = items().find((x) => x.id === zid); openLightbox(`api/item-image/${encodeURIComponent(zid)}?v=${encodeURIComponent((zit && zit.colorHex) || "")}${Date.now()}`, btn.dataset.name || "单品大图"); return; }
    if (act === "zoomStage") { openLightbox(btn.dataset.src || "", btn.dataset.name || "试穿成片"); return; }
    if (act === "zoomFav" || act === "zoomImg") { openLightbox(btn.dataset.src || "", btn.dataset.name || ""); return; }
    if (act === "toggleLike") { void toggleLike(); return; }
    if (act === "pinFav") { void pinFavorite(btn.dataset.key || "", btn.dataset.pinned !== "1"); return; }
    if (act === "unfav") { void removeFavorite(btn.dataset.key || ""); return; }
    if (act === "fav") {
      ev.stopPropagation();
      const it = items().find((x) => x.id === btn.dataset.id);
      if (it) void updateItem(it.id, { favorite: !it.favorite });
      return;
    }
    if (act === "removeItem") { ev.stopPropagation(); void removeItem(btn.dataset.id || ""); return; }
    if (act === "clearSlot") { clearSlot(btn.dataset.slot || ""); return; }
    if (act === "auto" || act === "respin") { autoMatch(); return; }
    if (act === "clear") { clearSelection(); return; }
    if (act === "like") { void feedback("like"); return; }
    if (act === "dislike") { void feedback("dislike"); return; }
    if (act === "worn") { void feedback("worn"); return; }
    if (act === "goCloset") { switchTab("closet"); return; }
    if (act === "reload" || btn.id === "refreshBtn") { void loadState(); return; }
    if (act === "tryon") {
      if (S.tryonTimer) { clearTimeout(S.tryonTimer); S.tryonTimer = 0; }
      const force = btn.dataset.force === "1" || S.tryonStatus === "ok";
      void runTryon({ force });
      return;
    }
    if (act === "genModel") {
      if (S.modelLoading) return;
      const selEl = $("#modelVariant");
      const descEl = $("#modelDesc");
      const curVariant = S.data && S.data.model && S.data.model.variant === "male" ? "male" : "female";
      const variant = (selEl && selEl.value) || curVariant;
      const desc = (descEl && descEl.value) || S.modelDesc || "";
      void generateModel(variant, desc);
      return;
    }
    if (act === "pickModelPhoto") {
      const inp = $("#modelPhotoInput");
      if (inp) inp.click();
      return;
    }
    if (act === "switchModel") { void switchModel(btn.dataset.id || ""); return; }
    if (act === "removeModel") { void removeModel(btn.dataset.id || ""); return; }
    if (act === "saveProfile") { void saveProfile(); return; }
  });

  document.addEventListener("change", (ev) => {
    const t = ev.target;
    if (!t) return;
    if (t.id === "fileInput") {
      const files = Array.from(t.files || []);
      t.value = "";
      void uploadFiles(files);
      return;
    }
    if (t.id === "modelPhotoInput") {
      const f = (t.files || [])[0];
      t.value = "";
      if (f) void uploadModel(f);
      return;
    }
    if (t.matches && t.matches("input[data-mu-color]")) {
      void setMakeupColor(t.dataset.muColor || "", t.value || "");
      return;
    }
    if (t.matches && t.matches("input.color-pick")) {
      void setItemColor(t.dataset.colorId || "", t.value || "");
      return;
    }
    if (t.matches && t.matches("select[data-cat-id]")) {
      void updateItem(t.dataset.catId || "", { category: t.value || "other" });
    }
  });

  document.addEventListener("input", (ev) => {
    const t = ev.target;
    if (!t || !t.id) return;
    if (t.id === "searchInput") {
      S.query = t.value || "";
      renderClosetTabs();
      renderClosetGrid();
      return;
    }
    if (t.id === "modelDesc") { S.modelDesc = t.value || ""; return; }
    if (t.id === "muBrushSize") { S.muSizeMul = Math.max(0.2, Math.min(2.4, Number(t.value) || 1)); muUpdateBrushUi(); return; }
    if (t.id === "muBrushOp") { S.muOpMul = Math.max(0.2, Math.min(1.8, Number(t.value) || 1)); muUpdateBrushUi(); return; }
  });

  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "Enter" && ev.key !== " ") return;
    const card = ev.target.closest && ev.target.closest(".card");
    if (card && ev.target === card) {
      ev.preventDefault();
      toggleItem(card.dataset.id || "");
    }
  });

  const refreshBtn = $("#refreshBtn");
  if (refreshBtn) refreshBtn.addEventListener("click", () => { void loadState(); });
}

async function init() {
  bindEvents();
  renderTabs();
  // 默认进入选择页（妆造 / 换装）；选「换装」后才加载衣柜数据
  chooseMode("home");
}

void init();
