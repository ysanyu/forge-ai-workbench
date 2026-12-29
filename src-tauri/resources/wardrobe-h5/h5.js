// 懒人电子衣柜 · 手机 H5（同一 Wi-Fi 下由电脑上的 Forge 提供页面与 AI 能力）
// 手机只负责界面：照片拆解 / 专属模特生图 / AI 试穿都在电脑上的 Forge 里完成（本机网关混元 / 豆包），Key 不出本机；
// 衣柜数据与电脑端共用同一份 ~/Documents/ForgeWardrobe/。纯逻辑（分类 / 槽位 / 自动搭配 / 试穿选品）直接复用 ./wardrobe.js。
import {
  WD_CATEGORIES, WD_SLOTS, EMPTY_SELECTION,
  normalizeWardrobeState,
  filterItems, slotForItem, toggleSelection, resolveSelected, autoMatchOutfit, nextSeed,
  profileFromForm, profileSummary, feedbackStats, outfitRecordFromSelection, outfitTitleFromSelection,
  tryonSelectionIds, tryonLocalKey, categoryLabel, colorHex, slotLabel,
} from "./wardrobe.js";

const S = {
  data: null, loading: true, loadError: "",
  tab: "try",
  cat: "all", query: "",
  selected: Object.assign({}, EMPTY_SELECTION),
  outfit: null, seed: 7,
  modelUrl: "", modelRev: 0, modelLoading: false, modelError: "",
  tryonStatus: "idle", tryonKey: "", tryonFor: "", tryonUrl: "", tryonError: "",
  tryonCached: false, tryonTookMs: 0, tryonImgReady: false, tryonCache: new Map(), tryonTimer: 0, tryonBusyKey: "",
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
  } else {
    S.modelUrl = "";
    S.modelRev = 0;
  }
}

async function generateModel(variant) {
  if (S.modelLoading) return;
  const v = variant || (S.data && S.data.model && S.data.model.variant) || "female";
  S.modelLoading = true;
  S.modelError = "";
  renderAll();
  try {
    const res = await api("model/generate", { method: "POST", body: JSON.stringify({ variant: v }) });
    if (res && res.model) {
      if (S.data) S.data.model = normalizeWardrobeState({ model: res.model }).model;
      S.modelRev = Number(res.model.revision) || 0;
      S.modelUrl = `api/model?rev=${S.modelRev}&v=${Date.now()}`;
      S.tryonCache.clear();
      S.tryonStatus = "idle"; S.tryonKey = ""; S.tryonFor = ""; S.tryonUrl = ""; S.tryonError = ""; S.tryonImgReady = false;
      toast(`专属模特已生成（${res.model.variant === "male" ? "男模特" : "女模特"}）：点选单品即可 AI 试穿`);
    }
  } catch (e) {
    S.modelError = e.message || String(e);
    toast("生成专属模特失败：" + S.modelError);
  }
  S.modelLoading = false;
  renderAll();
  if (modelOk() && selectionIds().length) scheduleTryon(120);
}

// ---------- AI 试穿 ----------

function scheduleTryon(delay = 650) {
  if (S.tryonTimer) { clearTimeout(S.tryonTimer); S.tryonTimer = 0; }
  const ids = selectionIds();
  if (!ids.length) {
    S.tryonStatus = "idle"; S.tryonKey = ""; S.tryonFor = ""; S.tryonUrl = ""; S.tryonError = ""; S.tryonImgReady = false;
    renderAll();
    return;
  }
  const key = tryonLocalKey(modelRevision(), ids);
  const label = selectionLabel(ids);
  S.tryonKey = key;
  S.tryonFor = label;
  S.tryonError = "";
  if (S.tryonCache.has(key)) {
    applyTryon(key, S.tryonCache.get(key), { cached: true });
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
    S.tryonCache.set(key, url);
    const nowKey = tryonLocalKey(modelRevision(), selectionIds());
    if (nowKey === key) applyTryon(key, url, { cached: !!res.cached, tookMs: res.tookMs });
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

// ---------- 衣柜操作 ----------

function toggleItem(id) {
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
  if (Object.prototype.hasOwnProperty.call(S.selected, slot)) S.selected[slot] = "";
  S.outfit = null;
  scheduleTryon(650);
}

function clearSelection() {
  S.selected = Object.assign({}, EMPTY_SELECTION);
  S.outfit = null;
  scheduleTryon(0);
}

function autoMatch() {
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

// ---------- 渲染 ----------

function renderHeader() {
  const chip = $("#countChip");
  if (chip) chip.textContent = `衣柜 ${items().length} 件`;
}

function renderTabs() {
  document.querySelectorAll("#bottomNav [data-tab]").forEach((b) => b.classList.toggle("on", b.dataset.tab === S.tab));
  $("#paneTry").hidden = S.tab !== "try";
  $("#paneCloset").hidden = S.tab !== "closet";
  $("#paneMe").hidden = S.tab !== "me";
}

function switchTab(tab, opts = {}) {
  S.tab = tab;
  renderTabs();
  if (tab === "try") renderTryPane();
  else if (tab === "closet") { renderClosetTabs(); renderClosetGrid(); renderImportBox(); }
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
  if (S.tab === "me") renderMePane();
}

function renderTryPane() {
  const pane = $("#paneTry");
  if (!pane || S.tab !== "try") return;
  const ig = imageGen();
  const sel = selectedItems();
  const hasAny = WD_SLOTS.some((s) => !!sel[s.id]);
  const dressOn = !!(sel.upper && sel.upper.category === "dress");
  const loading = S.modelLoading || S.tryonStatus === "loading";
  const ok = S.tryonStatus === "ok";
  const showTryon = ok && S.tryonUrl && S.tryonImgReady;
  const imgSrc = showTryon ? S.tryonUrl : (S.modelUrl || "");
  const stageLoadingText = S.modelLoading ? "正在生成专属模特…" : "AI 试穿中…";
  let stage;
  if (imgSrc) {
    stage = `<div class="stage ${loading ? "dim" : ""}">
      <img class="stage-img" src="${esc(imgSrc)}" alt="${showTryon ? "AI 试穿成片" : "专属模特"}" />
      ${loading ? `<div class="stage-overlay">${spinner}<span>${esc(stageLoadingText)}</span></div>` : ""}
      <div class="stage-tag">${showTryon ? "AI 试穿成片 · 按单品真实上身" : "专属模特 · AI 生成全身照"}</div>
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
  else if (!modelOk()) note = `<div class="note error">还没有专属模特：去「偏好」页点「生成 / 重新生成模特」稍等片刻。</div>`;
  else if (loading) note = `<div class="note">${spinner} AI 正在试穿${S.tryonFor ? `：<b>${esc(S.tryonFor)}</b>` : ""}（约 15~25 秒，好后自动显示）…</div>`;
  else if (S.tryonStatus === "error") note = `<div class="note error">${esc(S.tryonError || "AI 试穿失败")} <button class="mini-btn" type="button" data-act="tryon" data-force="1" title="重试" aria-label="重试">${ico("refresh", 15)}</button></div>`;
  else if (ok && S.tryonImgReady) note = `<div class="note ok">AI 试穿完成${S.tryonCached ? "（同一组合已缓存，秒出）" : ""}${S.tryonTookMs ? ` · 用时 ${Math.max(1, Math.round(S.tryonTookMs / 1000))} 秒` : ""}：真实上身效果见上方；不满意可点「重新试穿」。</div>`;
  else if (hasAny) note = `<div class="note">选好单品后会自动 AI 试穿（约 15~25 秒）；同一组合已缓存就秒出。</div>`;
  else note = `<div class="note">在「我的衣柜」点选单品 → 自动 AI 试穿到专属模特身上（真实上身、贴合身体、方向正确）。</div>`;

  const slotChips = WD_SLOTS.map((s) => {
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

  const title = S.outfit ? S.outfit.title : hasAny ? outfitTitleFromSelection(S.selected, items()) : "";
  const reason = S.outfit
    ? S.outfit.reason
    : hasAny
      ? "已选好的单品会自动 AI 试穿；点单品可随时更换，点「自动搭配」让衣柜帮你挑一套。"
      : "点「我的衣柜」挑单品；也可以点「自动搭配」让衣柜帮你挑一套。";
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
        <button class="btn small" type="button" data-act="like" ${hasAny ? "" : "disabled"}>喜欢</button>
        <button class="btn small" type="button" data-act="dislike" ${hasAny ? "" : "disabled"}>不太喜欢</button>
        <button class="btn small" type="button" data-act="worn" ${hasAny ? "" : "disabled"}>今天穿了</button>
      </div>
    </div>
    ${items().length ? "" : `<div class="card-box"><b>衣柜还是空的</b><div class="hint">去「我的衣柜」点「+ 添加照片」，选手机相册里的购物截图 / 模特穿搭照 / 对镜自拍 / 平铺拼图，电脑会自动拆出单品、分类并归档（模特穿搭照会逐件 AI 提取成白底单品图）。</div><button class="btn primary" type="button" data-act="goCloset">去添加照片</button></div>`}`;
}

function renderClosetTabs() {
  const box = $("#catChips");
  if (!box) return;
  const list = items();
  const searched = filterItems(list, { cat: "all", query: S.query });
  const counts = {};
  for (const it of searched) counts[it.category] = (counts[it.category] || 0) + 1;
  const chips = [{ id: "all", label: "全部", n: searched.length }];
  for (const c of WD_CATEGORIES) {
    if (counts[c.id] || S.cat === c.id) chips.push({ id: c.id, label: c.label, n: counts[c.id] || 0 });
  }
  box.innerHTML = chips.map((c) => `<button type="button" class="chip ${S.cat === c.id ? "active" : ""}" data-act="cat" data-cat="${esc(c.id)}">${esc(c.label)} <b>${c.n}</b></button>`).join("");
}

function renderClosetGrid() {
  const grid = $("#closetGrid");
  const empty = $("#closetEmpty");
  if (!grid || !empty) return;
  const list = items();
  const shown = filterItems(list, { cat: S.cat, query: S.query });
  if (!list.length) {
    grid.innerHTML = "";
    empty.innerHTML = `<div class="card-box"><b>衣柜还是空的</b><div class="hint">点上方「+ 添加照片」，从手机相册选购物截图 / 模特穿搭照 / 对镜自拍 / 平铺拼图——不用逐件平铺拍，电脑上的视觉模型会自动拆出多件单品（上衣 / 裤子 / 半身裙 / 长裙 / 鞋子…）、分类并抠图归档；模特穿搭照会逐件 AI 提取成白底单品图。</div></div>`;
    return;
  }
  if (!shown.length) {
    grid.innerHTML = "";
    empty.innerHTML = `<div class="hint">没有匹配的单品：换个关键词或分类试试。</div>`;
    return;
  }
  empty.innerHTML = "";
  grid.innerHTML = shown.map((it) => {
    const slotKey = Object.keys(S.selected).find((k) => S.selected[k] === it.id) || "";
    const busy = S.busyItem === it.id;
    return `<article class="card ${slotKey ? "selected" : ""}" data-act="toggleItem" data-id="${esc(it.id)}" role="button" tabindex="0" title="${esc(it.name)}">
      <div class="card-img">
        ${it.preview ? `<img src="${esc(it.preview)}" alt="${esc(it.name)}" loading="lazy" decoding="async">` : `<span class="card-noimg">暂无图片</span>`}
        ${slotKey ? `<span class="card-slot">${esc(slotLabel(slotKey))}</span>` : ""}
        ${it.favorite ? `<span class="card-fav" title="已收藏：自动搭配优先">${ico("star", 14)}</span>` : ""}
        ${it.cutout === false ? `<span class="card-photo" title="复杂背景保留矩形（AI 试穿时作为单品参考图）">原图</span>` : ""}
      </div>
      <div class="card-name">${esc(it.name)}</div>
      <div class="card-meta"><i class="color-dot" style="background:${esc(it.colorHex || colorHex(it.color))}"></i><span>${esc(it.color || "未知")}${it.style && it.style.length ? " · " + esc(it.style.slice(0, 2).join(" / ")) : ""}</span></div>
      <div class="card-foot">
        <select data-cat-id="${esc(it.id)}" aria-label="修改分类" ${busy ? "disabled" : ""}>${WD_CATEGORIES.map((c) => `<option value="${c.id}" ${c.id === it.category ? "selected" : ""}>${esc(c.label)}</option>`).join("")}</select>
        <button class="mini-btn ${it.favorite ? "on" : ""}" type="button" data-act="fav" data-id="${esc(it.id)}" title="收藏：自动搭配优先选它" aria-label="收藏" ${busy ? "disabled" : ""}>${ico("star", 15)}</button>
        <button class="mini-btn" type="button" data-act="removeItem" data-id="${esc(it.id)}" title="移出衣柜（保留原图副本）" ${busy ? "disabled" : ""}>×</button>
      </div>
    </article>`;
  }).join("");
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
  const prof = (S.data && S.data.profile) || {};
  const modelStatus = S.modelLoading
    ? `${spinner} 正在生成专属模特全身照…`
    : model.exists
      ? `当前模特：${model.variant === "male" ? "男模特" : "女模特"} · 第 ${model.revision || 1} 版${model.createdAt ? ` · ${esc(model.createdAt)} 生成` : ""}`
      : (S.modelError ? `生成失败：${esc(S.modelError)}` : "还没有专属模特：点「生成 / 重新生成模特」即可");
  pane.innerHTML = `
    <div class="card-box">
      <div class="box-head"><b>专属模特（AI 生图全身照）</b><span class="badge ${ig.available ? "ok" : "warn"}">${ig.available ? esc(ig.providerLabel || "生图就绪") : "未配置生图通道"}</span></div>
      <div class="hint">${modelStatus}</div>
      <div class="field-row">
        <label class="field"><span>模特类型</span>
          <select id="modelVariant">
            <option value="female" ${(model.variant || "female") === "female" ? "selected" : ""}>女模特（默认）</option>
            <option value="male" ${model.variant === "male" ? "selected" : ""}>男模特</option>
          </select>
        </label>
        <button class="btn primary" type="button" data-act="genModel" ${S.modelLoading || !ig.available ? "disabled" : ""}>${S.modelLoading ? `${spinner} 生成中…` : "生成 / 重新生成模特"}</button>
      </div>
      <div class="hint">${esc(ig.note || "")}；换模特后旧 AI 试穿缓存自动失效。</div>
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
      <div class="hint">· 需要手机和电脑连<b>同一个 Wi-Fi</b>，电脑上的 Forge 保持开着；出门在外时回到电脑端继续用。</div>
      <button class="btn" type="button" data-act="reload">刷新衣柜数据</button>
    </div>`;
}

// ---------- 事件 ----------

function bindEvents() {
  document.addEventListener("click", (ev) => {
    const tabBtn = ev.target.closest("#bottomNav [data-tab]");
    if (tabBtn) { switchTab(tabBtn.dataset.tab || "try"); return; }
    if (ev.target.closest("select")) return; // 下拉交给 change 事件，别触发卡片选中
    const btn = ev.target.closest("[data-act]");
    if (!btn) return;
    const act = btn.dataset.act || "";
    if (act === "toggleItem") { toggleItem(btn.dataset.id || ""); return; }
    if (act === "cat") { S.cat = btn.dataset.cat || "all"; renderClosetTabs(); renderClosetGrid(); return; }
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
      const variant = (selEl && selEl.value) || (S.data && S.data.model && S.data.model.variant) || "female";
      if (modelOk()) {
        if (window.confirm("重新生成会替换当前专属模特（旧照片移到衣柜 trash/model/ 保留），已缓存的 AI 试穿结果会失效。大约需要 10~20 秒，继续吗？")) {
          void generateModel(variant);
        }
      } else {
        void generateModel(variant);
      }
      return;
    }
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
    if (t.matches && t.matches("select[data-cat-id]")) {
      void updateItem(t.dataset.catId || "", { category: t.value || "other" });
    }
  });

  document.addEventListener("input", (ev) => {
    const t = ev.target;
    if (t && t.id === "searchInput") {
      S.query = t.value || "";
      renderClosetTabs();
      renderClosetGrid();
    }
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
  await loadState();
}

void init();
