// 懒人电子衣柜 · 纯逻辑模块（无顶层 import，tests/wardrobe.test.js 直接执行）
// 分类 / 槽位 / 状态归一 / 自动搭配（规则 + 颜色协调 + 偏好 / 喜好反馈 + 身材特点）/ 标题与理由 / 过滤搜索。

export const WD_CATEGORIES = [
  { id: "top", label: "上衣" },
  { id: "outerwear", label: "外套" },
  { id: "dress", label: "连衣裙" },
  { id: "pants", label: "裤子" },
  { id: "skirt", label: "半身裙" },
  { id: "maxi", label: "长裙" },
  { id: "shoes", label: "鞋子" },
  { id: "bag", label: "包" },
  { id: "accessory", label: "配饰" },
  { id: "other", label: "其他" },
];

export const WD_SLOTS = [
  { id: "upper", label: "上衣", hint: "上衣 / 连衣裙" },
  { id: "outer", label: "外套", hint: "外套 / 开衫" },
  { id: "lower", label: "下装", hint: "裤子 / 半身裙 / 长裙" },
  { id: "shoes", label: "鞋子", hint: "鞋子" },
  { id: "bag", label: "包", hint: "包" },
  { id: "accessory", label: "配饰", hint: "项链 / 手链 / 帽子" },
];

export const EMPTY_SELECTION = { upper: "", outer: "", lower: "", shoes: "", bag: "", accessory: "" };

const COLOR_HEX = [
  [/藏青|藏蓝/, "#26355c"], [/黑/, "#2b2b33"], [/米白|白/, "#f4f0e6"], [/米|杏|卡其|驼/, "#e6d3b3"],
  [/灰/, "#9a9aa5"], [/银/, "#c8ccd6"], [/金/, "#d9b45a"], [/牛仔/, "#6f93b8"], [/蓝|青/, "#3d6fb8"],
  [/粉/, "#f2a7b8"], [/红/, "#d8394a"], [/橙|橘/, "#e88a3a"], [/黄/, "#eab93c"], [/绿|军绿|橄榄/, "#5d8a5a"],
  [/棕|咖啡|焦糖/, "#8a5a3c"], [/紫|丁香/, "#9a7fc8"], [/花/, "#e9c8b8"],
];

const NEUTRAL_WORDS = ["黑", "白", "灰", "米", "杏", "棕", "驼", "卡其", "银", "金", "牛仔", "藏青", "藏蓝", "咖"];
const WARM_WORDS = ["红", "橙", "橘", "黄", "粉", "棕", "驼", "米", "杏"];
const COOL_WORDS = ["蓝", "青", "绿", "紫", "灰", "黑", "白", "银", "牛仔", "藏青", "藏蓝"];

export function categoryLabel(id) {
  return (WD_CATEGORIES.find((c) => c.id === id) || WD_CATEGORIES[WD_CATEGORIES.length - 1]).label;
}

export function slotLabel(id) {
  return (WD_SLOTS.find((s) => s.id === id) || { label: id }).label;
}

export function colorHex(name, fallback) {
  const s = String(name || "");
  for (const [re, hex] of COLOR_HEX) if (re.test(s)) return hex;
  return fallback || "#b9a89a";
}

export function colorFamily(colorName) {
  const s = String(colorName || "");
  if (!s || s === "待识别" || s === "未知") return "wild";
  if (s.includes("花")) return "wild";
  const neutral = NEUTRAL_WORDS.some((w) => s.includes(w));
  if (neutral) return "neutral";
  if (WARM_WORDS.some((w) => s.includes(w))) return "warm";
  if (COOL_WORDS.some((w) => s.includes(w))) return "cool";
  return "wild";
}

function str(v, fb = "") {
  return typeof v === "string" ? v : v == null ? fb : String(v);
}

export function normalizeItem(raw) {
  const it = raw && typeof raw === "object" ? raw : {};
  const category = WD_CATEGORIES.some((c) => c.id === it.category) ? it.category : "other";
  const color = str(it.color, "待识别");
  return {
    id: str(it.id),
    name: str(it.name, "未命名单品"),
    category,
    categoryLabel: str(it.categoryLabel) || categoryLabel(category),
    color,
    colorHex: str(it.colorHex) || colorHex(color),
    style: Array.isArray(it.style) ? it.style.map((s) => str(s)).filter(Boolean).slice(0, 4) : [],
    note: str(it.note),
    source: str(it.source),
    sourceName: str(it.sourceName),
    file: str(it.file),
    thumb: str(it.thumb),
    preview: str(it.preview),
    palette: Array.isArray(it.palette) ? it.palette.map((s) => str(s)).filter(Boolean).slice(0, 4) : [],
    favorite: !!it.favorite,
    auto: !!it.auto,
    cutout: it.cutout !== false,
    extracted: !!it.extracted,
    origin: it.origin === "default" ? "default" : "user",
    season: str(it.season),
    createdAt: str(it.createdAt),
    bbox: Array.isArray(it.bbox) ? it.bbox : [],
  };
}

export function normalizeProfile(raw) {
  const p = raw && typeof raw === "object" ? raw : {};
  const tags = (v) => {
    if (Array.isArray(v)) return v.map((s) => str(s).trim()).filter(Boolean).slice(0, 12);
    if (typeof v === "string") return v.split(/[,，、;；/|]+/).map((s) => s.trim()).filter(Boolean).slice(0, 12);
    return [];
  };
  return {
    city: str(p.city).trim().slice(0, 16),
    body: str(p.body).trim().slice(0, 60),
    avoidColors: tags(p.avoidColors),
    styles: tags(p.styles),
  };
}

export function normalizeWardrobeState(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const items = Array.isArray(r.items) ? r.items.filter((x) => x && x.id).map(normalizeItem) : [];
  const byCategory = {};
  for (const it of items) byCategory[it.category] = (byCategory[it.category] || 0) + 1;
  const v = r.vision && typeof r.vision === "object" ? r.vision : {};
  const m = r.model && typeof r.model === "object" ? r.model : {};
  const ig = r.imageGen && typeof r.imageGen === "object" ? r.imageGen : {};
  const normModel = (x) => {
    const mm = x && typeof x === "object" ? x : {};
    const kind = str(mm.kind) === "uploaded" ? "uploaded" : "generated";
    return {
      exists: !!mm.exists,
      id: str(mm.id),
      kind,
      description: str(mm.description),
      revision: Number(mm.revision) || 0,
      variant: str(mm.variant) || (kind === "uploaded" ? "uploaded" : "female"),
      createdAt: str(mm.createdAt),
      width: Number(mm.width) || 0,
      height: Number(mm.height) || 0,
    };
  };
  const model = normModel(m);
  let models = Array.isArray(r.models)
    ? r.models.filter((x) => x && typeof x === "object" && str(x.id)).map((x) => Object.assign(normModel(x), { active: !!x.active }))
    : [];
  if (!models.length && model.exists) models = [Object.assign({}, model, { active: true })];
  const hf = r.hanfu && typeof r.hanfu === "object" ? r.hanfu : {};
  const hanfuDynasties = Array.isArray(hf.dynasties)
    ? hf.dynasties
        .filter((d) => d && str(d.slug))
        .map((d) => ({ slug: str(d.slug), title: str(d.title), reps: str(d.reps) }))
    : [];
  const hanfuSets = Array.isArray(hf.sets)
    ? hf.sets
        .filter((x) => x && str(x.id) && str(x.title))
        .map((x) => ({
          id: str(x.id),
          dynasty: str(x.dynasty),
          dynastyTitle: str(x.dynastyTitle),
          title: str(x.title),
          source: str(x.source),
          cover: str(x.cover),
          parts: Array.isArray(x.parts)
            ? x.parts.filter((p) => p && str(p.name)).map((p) => ({ slot: str(p.slot), name: str(p.name), file: str(p.file) }))
            : [],
        }))
    : [];
  const favorites = Array.isArray(r.favorites)
    ? r.favorites
        .filter((f) => f && typeof f === "object" && str(f.key))
        .map((f) => ({
          key: str(f.key),
          title: str(f.title),
          itemIds: Array.isArray(f.itemIds) ? f.itemIds.map((x) => str(x)).filter(Boolean) : [],
          pinned: !!f.pinned,
          revision: Number(f.revision) || 0,
          createdAt: str(f.createdAt),
          exists: !!f.exists,
        }))
    : [];
  return {
    workRoot: str(r.workRoot),
    items,
    profile: normalizeProfile(r.profile),
    outfits: Array.isArray(r.outfits) ? r.outfits.filter((o) => o && typeof o === "object").slice(-60) : [],
    stats: { total: items.length, byCategory },
    vision: { available: !!v.available, model: str(v.model), note: str(v.note) },
    model,
    models,
    favorites,
    hanfu: { note: str(hf.note), dynasties: hanfuDynasties, sets: hanfuSets },
    tryons: Array.isArray(r.tryons)
      ? r.tryons
          .filter((t) => t && typeof t === "object" && t.key)
          .slice(-24)
          .map((t) => ({
            key: str(t.key),
            itemIds: Array.isArray(t.itemIds) ? t.itemIds.map((x) => str(x)).filter(Boolean) : [],
            title: str(t.title),
            createdAt: str(t.createdAt),
          }))
      : [],
    imageGen: {
      available: !!ig.available,
      provider: str(ig.provider),
      providerLabel: str(ig.providerLabel),
      model: str(ig.model),
      note: str(ig.note),
    },
    updatedAt: str(r.updatedAt),
  };
}

/** 模特显示名：女模特 / 男模特 / 我的照片（上传的）。 */
export function modelLabel(model) {
  const m = model || {};
  if (m.kind === "uploaded" || m.variant === "uploaded") return "我的照片";
  return m.variant === "male" ? "男模特" : "女模特";
}

/** 模特副标题：AI 生成的形象特征描述，或上传的原文件名。 */
export function modelSubtitle(model) {
  const m = model || {};
  const desc = String(m.description || "").trim();
  if (m.kind === "uploaded" || m.variant === "uploaded") return desc ? `上传：${desc}` : "上传的全身照";
  return desc || "默认影棚全身照";
}

export function filterItems(items, { cat = "all", query = "" } = {}) {
  const q = String(query || "").trim().toLowerCase();
  return (items || []).filter((it) => {
    if (cat && cat !== "all" && it.category !== cat) return false;
    if (!q) return true;
    const hay = [it.name, it.color, categoryLabel(it.category), it.note, ...(it.style || [])].join(" ").toLowerCase();
    return hay.includes(q) || it.colorHex.toLowerCase().includes(q);
  });
}

/** 单品可以放到哪个上身槽位（other 不参与试衣）。 */
export function slotForItem(item) {
  switch (item && item.category) {
    case "top":
    case "dress":
      return "upper";
    case "outerwear":
      return "outer";
    case "pants":
    case "skirt":
    case "maxi":
      return "lower";
    case "shoes":
      return "shoes";
    case "bag":
      return "bag";
    case "accessory":
      return "accessory";
    default:
      return "";
  }
}

/** 点击单品：切换它所在槽位（上衣 / 外套 / 下装 / 鞋子 / 包 / 配饰 各自单选；连衣裙与下装互斥）。 */
export function toggleSelection(item, selected, items) {
  const out = Object.assign({}, EMPTY_SELECTION, selected || {});
  const slot = slotForItem(item);
  if (!slot) return out;
  if (out[slot] === item.id) {
    out[slot] = "";
    return out;
  }
  if (slot === "upper") {
    out.upper = item.id;
    if (item.category === "dress") out.lower = "";
  } else if (slot === "lower") {
    out.lower = item.id;
    const up = out.upper ? selectedItemById(out.upper, items || []) : null;
    if (up && up.category === "dress") out.upper = "";
  } else {
    out[slot] = item.id;
  }
  return out;
}

function selectedItemById(id, items) {
  return (items || []).find((it) => it.id === id) || null;
}

export function resolveSelected(selected, items) {
  const sel = Object.assign({}, EMPTY_SELECTION, selected || {});
  const out = {};
  for (const s of WD_SLOTS) out[s.id] = sel[s.id] ? selectedItemById(sel[s.id], items) : null;
  return out;
}

/**
 * AI 试穿要发给后端的单品 id（固定顺序：上衣 / 连衣裙 → 外套 → 下装 → 鞋 → 包 → 配饰；
 * 连衣裙上身时不带下装）。空柜 / 找不到的单品自动跳过。
 */
export function tryonSelectionIds(selected, items) {
  const sel = Object.assign({}, EMPTY_SELECTION, selected || {});
  const list = Array.isArray(items) ? items : [];
  const find = (id) => list.find((it) => it.id === id) || null;
  const upper = sel.upper ? find(sel.upper) : null;
  const dressOn = !!(upper && upper.category === "dress");
  const out = [];
  for (const slot of WD_SLOTS.map((s) => s.id)) {
    if (slot === "lower" && dressOn) continue;
    const id = sel[slot];
    if (id && find(id)) out.push(id);
  }
  return out;
}

/** AI 试穿本地缓存键：模特版本 + 按顺序的单品 id（换模特即失效）。 */
export function tryonLocalKey(revision, ids) {
  return `r${Number(revision) || 0}:${(ids || []).join(",")}`;
}

/** 古风套装整套试穿的本地缓存键：模特版本 + 套装 id（整套选择，不按单品拆分）。 */
export function hanfuTryonKey(revision, setId) {
  return `h${Number(revision) || 0}:${String(setId || "")}`;
}

export function outfitTitleFromSelection(selected, items) {
  const res = resolveSelected(selected, items);
  const names = WD_SLOTS.map((s) => res[s.id]).filter(Boolean).map((it) => it.name);
  return names.join(" + ");
}

export function outfitRecordFromSelection(selected, items, meta = {}) {
  const res = resolveSelected(selected, items);
  const itemIds = WD_SLOTS.map((s) => res[s.id]).filter(Boolean).map((it) => it.id);
  return {
    title: meta.title || outfitTitleFromSelection(selected, items) || "当前搭配",
    reason: meta.reason || "",
    itemIds,
  };
}

// ---------- 自动搭配（本地规则，即时出结果，不调用生图 / 网络） ----------

function rng32(seed) {
  let a = (Number(seed) || 1) >>> 0;
  return function () {
    a |= 0; a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function textOf(it) {
  return [it.name, it.color, it.note, ...(it.style || [])].join(" ");
}

function styleMatches(it, wanted) {
  if (!wanted || !wanted.length) return 0;
  const hay = textOf(it).toLowerCase();
  let n = 0;
  for (const w of wanted) {
    const t = String(w || "").trim().toLowerCase();
    if (t && hay.includes(t)) n += 1;
  }
  return n;
}

function avoidHit(it, avoid) {
  if (!avoid || !avoid.length) return false;
  const hay = [it.color, it.name].join(" ").toLowerCase();
  return avoid.some((c) => {
    const t = String(c || "").trim().toLowerCase();
    return t && (hay.includes(t) || (t.length >= 2 && it.color && t.includes(it.color.toLowerCase())));
  });
}

function bodyAffinity(it, body) {
  const b = String(body || "").trim();
  if (!b) return 0;
  const hay = textOf(it);
  let score = 0;
  const has = (words) => words.some((w) => b.includes(w));
  const pref = (words) => words.some((w) => hay.includes(w));
  if (has(["肩宽", "肩膀宽", "宽肩", "上宽", "倒三角"])) {
    if (pref(["开衫", "外套", "宽松", "落肩", "直筒", "V领", "v领", "深色", "黑", "藏"])) score += 1.2;
    if (pref(["泡泡袖", "垫肩", "露肩", "一字肩", "吊带", "抹胸"])) score -= 0.8;
  }
  if (has(["梨形", "胯宽", "臀宽", "下身胖", "腿粗"])) {
    if (pref(["阔腿", "直筒", "工装", "长裤", "半身裙", "A字", "a字", "长裙", "深色"])) score += 1.2;
    if (pref(["紧身", "超短", "短裙", "包臀"])) score -= 0.6;
  }
  if (has(["小个子", "矮", "娇小"])) {
    if (pref(["短款", "高腰", "收腰", "短开衫", "提高腰线"])) score += 1.1;
    if (pref(["长款", "过膝", "拖地"])) score -= 0.5;
  }
  if (has(["高", "腿长"])) {
    if (pref(["长款", "阔腿", "直筒", "长裙", "连衣裙"])) score += 0.6;
  }
  if (has(["瘦", "偏瘦", "苗条"])) {
    if (pref(["修身", "收腰", "针织", "叠穿", "开衫"])) score += 0.7;
  }
  return score;
}

function historySignals(items, outfits) {
  const liked = new Map();
  const disliked = new Map();
  const recentWorn = new Map();
  const list = Array.isArray(outfits) ? outfits : [];
  const recent = list.slice(-8);
  for (const o of recent) {
    const ids = Array.isArray(o.itemIds) ? o.itemIds : [];
    if (o.kind === "like") for (const id of ids) liked.set(id, (liked.get(id) || 0) + 1);
    if (o.kind === "dislike") for (const id of ids) disliked.set(id, (disliked.get(id) || 0) + 1);
    if (o.kind === "worn") for (const id of ids) recentWorn.set(id, (recentWorn.get(id) || 0) + 1);
  }
  const lastSet = list.length ? (Array.isArray(list[list.length - 1].itemIds) ? list[list.length - 1].itemIds : []) : [];
  return { liked, disliked, recentWorn, lastSet };
}

function pairColorScore(a, b) {
  if (!a || !b) return 0;
  const fa = colorFamily(a.color), fb = colorFamily(b.color);
  if (fa === "wild" || fb === "wild") return 0.7;
  if (fa === "neutral" || fb === "neutral") return 1.2;
  if (fa === fb) return 0.55;
  return 0.95; // 冷暖撞色
}

function colorPairWord(a, b) {
  if (!a || !b) return "";
  const fa = colorFamily(a.color), fb = colorFamily(b.color);
  if (fa === "neutral" || fb === "neutral") return "基础色打底，怎么配都干净";
  if (fa === fb) return "同色系叠搭，层次柔和统一";
  return "冷暖撞色，有重点又不乱";
}

function baseScore(it, ctx) {
  let s = 1 + (ctx.rnd() - 0.5) * 0.9;
  if (it.favorite) s += 0.8;
  s += styleMatches(it, ctx.profile.styles) * 1.25;
  s += bodyAffinity(it, ctx.profile.body);
  if (avoidHit(it, ctx.profile.avoidColors)) s -= 4;
  s -= (ctx.sig.disliked.get(it.id) || 0) * 1.0;
  s += (ctx.sig.liked.get(it.id) || 0) * 0.5;
  s -= (ctx.sig.recentWorn.get(it.id) || 0) * 0.5;
  if (ctx.sig.lastSet.includes(it.id)) s -= 1.4;
  // 有点纹理 / 风格标签的优先，避免每次都挑同一件
  if (it.style && it.style.length) s += 0.15;
  return s;
}

function pickBest(list, ctx) {
  if (!list || !list.length) return null;
  let best = null, bestScore = -Infinity;
  for (const it of list) {
    const sc = baseScore(it, ctx);
    if (sc > bestScore) { best = it; bestScore = sc; }
  }
  return best;
}

/**
 * 本地即时自动搭配：上衣 / 连衣裙 + 可选外套 + 下装 + 鞋子 + 可选包 / 配饰。
 * 综合颜色协调、偏好档案（不穿颜色 / 风格 / 身材）、喜欢 / 不喜欢 / 最近穿过反馈；缺某类时不阻塞并返回 missing。
 */
/** 当前季节（按月份）：春 3-5 / 夏 6-8 → 春夏；秋 9-11 / 冬 12-2 → 秋冬。 */
export function currentSeasonBucket(date = new Date()) {
  const d = date instanceof Date ? date : new Date(date);
  const m = d.getMonth() + 1;
  if (m >= 3 && m <= 5) return { month: m, season: "春", bucket: "warm", label: "春夏" };
  if (m >= 6 && m <= 8) return { month: m, season: "夏", bucket: "warm", label: "春夏" };
  if (m >= 9 && m <= 11) return { month: m, season: "秋", bucket: "cool", label: "秋冬" };
  return { month: m, season: "冬", bucket: "cool", label: "秋冬" };
}

/** 单品的季节适配度：3 = 应季，2 = 四季 / 未标注（百搭），1 = 春秋过渡，0 = 反季。 */
export function seasonFit(season, bucket) {
  const s = String(season || "").trim();
  if (!s || s === "四季" || s === "全部") return 2;
  if (bucket === "warm") return s === "春夏" ? 3 : s === "春秋" ? 1 : s === "秋冬" ? 0 : 2;
  return s === "秋冬" ? 3 : s === "春秋" ? 1 : s === "春夏" ? 0 : 2;
}

export function autoMatchOutfit(items, profile, outfits, opts = {}) {
  const list = (items || []).filter((it) => slotForItem(it));
  const prof = normalizeProfile(profile);
  const seed = Number(opts.seed) || 1;
  const seasonInfo = currentSeasonBucket(opts.date || new Date());
  const ctx = { profile: prof, sig: historySignals(items, outfits), rnd: rng32(seed * 2654435761) };
  const byCat = (c) => list.filter((it) => it.category === c);
  // 当前季节参考：应季 / 四季 / 春秋过渡优先；某类全反季时退回全部（不硬拦）
  const seasonal = (arr) => {
    const ok = arr.filter((it) => seasonFit(it.season, seasonInfo.bucket) >= 1);
    return ok.length ? ok : arr;
  };
  const tops = seasonal(byCat("top"));
  const outers = seasonal(byCat("outerwear"));
  const dresses = seasonal(byCat("dress"));
  const pants = seasonal(byCat("pants"));
  const skirts = seasonal(byCat("skirt"));
  const maxis = seasonal(byCat("maxi"));
  const shoes = seasonal(byCat("shoes"));
  const bags = seasonal(byCat("bag"));
  const accs = seasonal(byCat("accessory"));
  const lowers = pants.concat(skirts, maxis);

  const selected = Object.assign({}, EMPTY_SELECTION);
  const missing = [];
  const wantDress = dresses.length > 0 && (tops.length === 0 || lowers.length === 0 || ctx.rnd() < 0.32);

  let upper = null;
  let lower = null;
  if (wantDress) {
    upper = pickBest(dresses, ctx);
    selected.upper = upper.id;
  } else if (tops.length) {
    upper = pickBest(tops, ctx);
    selected.upper = upper.id;
    if (lowers.length) {
      // 下装：结合与上衣的颜色协调 + 自身得分
      let best = null, bestScore = -Infinity;
      for (const lo of lowers) {
        const sc = baseScore(lo, ctx) + pairColorScore(upper, lo);
        if (sc > bestScore) { best = lo; bestScore = sc; }
      }
      lower = best;
      selected.lower = lower.id;
    } else {
      missing.push("裤子 / 半身裙 / 长裙");
    }
  } else if (outers.length) {
    // 没有内搭上衣时用外套充当上衣
    upper = pickBest(outers, ctx);
    selected.upper = upper.id;
    if (lowers.length) {
      let best = null, bestScore = -Infinity;
      for (const lo of lowers) {
        const sc = baseScore(lo, ctx) + pairColorScore(upper, lo);
        if (sc > bestScore) { best = lo; bestScore = sc; }
      }
      lower = best;
      selected.lower = lower.id;
    }
  } else if (lowers.length) {
    lower = pickBest(lowers, ctx);
    selected.lower = lower.id;
    missing.push("上衣 / 连衣裙");
  } else {
    missing.push("上衣 / 连衣裙");
  }

  // 外套叠穿：有上衣（非连衣裙）且有外套时按几率叠穿，偏好开衫 / 偏好风格时更积极
  let outer = null;
  if (selected.upper && upper && upper.category === "top" && outers.length) {
    const preferOuter = styleMatches({ name: "开衫 外套", color: "", style: [] }, prof.styles) > 0 || /肩宽|肩膀宽|宽肩|叠穿/.test(prof.body || "");
    const chance = preferOuter ? 0.85 : 0.45;
    if (ctx.rnd() < chance) {
      const cands = outers.filter((o) => o.id !== upper.id);
      if (cands.length) {
        let best = null, bestScore = -Infinity;
        for (const o of cands) {
          const sc = baseScore(o, ctx) + pairColorScore(o, upper) * 0.7 + pairColorScore(o, lower) * 0.5;
          if (sc > bestScore) { best = o; bestScore = sc; }
        }
        outer = best;
        selected.outer = outer.id;
      }
    }
  }

  // 鞋子 / 包 / 配饰：按颜色协调挑（配饰只做可选点缀）
  let shoesPick = null, bagPick = null, accPick = null;
  if (shoes.length) {
    let best = null, bestScore = -Infinity;
    for (const sh of shoes) {
      const sc = baseScore(sh, ctx) + pairColorScore(sh, lower || upper) * 0.6;
      if (sc > bestScore) { best = sh; bestScore = sc; }
    }
    shoesPick = best;
    selected.shoes = shoesPick.id;
  } else {
    missing.push("鞋子");
  }
  if (bags.length) {
    const cands = bags.slice().sort((a, b) => baseScore(b, ctx) - baseScore(a, ctx));
    bagPick = cands[0];
    selected.bag = bagPick.id;
  }
  if (accs.length) {
    const cands = accs.slice().sort((a, b) => baseScore(b, ctx) - baseScore(a, ctx));
    accPick = cands[0];
    selected.accessory = accPick.id;
  }

  const picked = [upper, outer, lower, shoesPick, bagPick, accPick].filter(Boolean);
  const titleParts = [upper, lower, shoesPick].filter(Boolean).map((it) => it.name);
  if (titleParts.length < 2 && outer) titleParts.splice(1, 0, outer.name);
  const title = (titleParts.length ? titleParts : picked.map((it) => it.name)).join(" + ").slice(0, 46) || "还没有可搭配的单品";

  // 搭配理由（中文、具体、可读）
  const reasons = [];
  if (upper && lower) {
    reasons.push(`${upper.name} 配 ${lower.name}：${colorPairWord(upper, lower)}`);
  } else if (upper && upper.category === "dress") {
    reasons.push(`${upper.name} 一件成套，${colorPairWord({ color: "白" }, { color: upper.color })}`);
  } else if (upper || lower) {
    reasons.push(`先把 ${(upper || lower).name} 穿好，再补其他单品`);
  }
  if (outer) reasons.push(`外面叠一件 ${outer.name}，层次更完整`);
  if (shoesPick) reasons.push(`鞋选 ${shoesPick.name}，和整体色调衔接`);
  if (bagPick) reasons.push(`加 ${bagPick.name} 做点缀`);
  if (accPick) reasons.push(`配饰用 ${accPick.name} 提亮细节`);
  const styles = [];
  for (const it of picked) for (const st of it.style || []) if (st && !styles.includes(st) && styles.length < 4) styles.push(st);
  if (styles.length) reasons.push(`整体风格：${styles.join(" · ")}`);
  const styleHits = prof.styles.filter((w) => picked.some((it) => styleMatches(it, [w]) > 0));
  if (styleHits.length) reasons.push(`贴合你喜欢的「${styleHits.join(" / ")}」`);
  if (prof.avoidColors.length && picked.every((it) => !avoidHit(it, prof.avoidColors))) reasons.push(`已避开不穿的颜色（${prof.avoidColors.join(" / ")}）`);
  if (prof.body) reasons.push(`按你的身材特点「${prof.body}」做了版型优先`);
  const seasonalPicked = picked.filter((it) => seasonFit(it.season, seasonInfo.bucket) === 3);
  if (seasonalPicked.length) reasons.push(`按当前季节（${seasonInfo.season}季 · ${seasonInfo.label}）优先挑应季单品`);
  if (missing.length) reasons.push(`还缺 ${missing.join("、")} 单品：添加后自动搭配会更完整`);

  return {
    selected,
    title,
    reason: reasons.join("；") + "。",
    missing,
    itemIds: picked.map((it) => it.id),
    seed,
    score: picked.length,
    season: seasonInfo.season,
    seasonLabel: seasonInfo.label,
  };
}

export function nextSeed(prev) {
  const n = Number(prev) || 0;
  return (n * 1103515245 + 12345) % 2147483647 || 1;
}

/** 把偏好表单（逗号 / 顿号分隔文本）整理成 profile 对象。 */
export function profileFromForm(form) {
  const f = form || {};
  return normalizeProfile({
    city: f.city,
    body: f.body,
    avoidColors: f.avoidColors,
    styles: f.styles,
  });
}

export function profileSummary(profile) {
  const p = normalizeProfile(profile);
  const bits = [];
  if (p.city) bits.push(`城市 ${p.city}`);
  if (p.body) bits.push(`身材 ${p.body}`);
  if (p.avoidColors.length) bits.push(`不穿 ${p.avoidColors.join(" / ")}`);
  if (p.styles.length) bits.push(`喜欢 ${p.styles.join(" / ")}`);
  return bits.length ? bits.join(" · ") : "还没告诉衣柜你的偏好：可以在「工具设置 → 它认识你了」里填写";
}

export function feedbackStats(outfits) {
  const list = Array.isArray(outfits) ? outfits : [];
  return {
    like: list.filter((o) => o.kind === "like").length,
    dislike: list.filter((o) => o.kind === "dislike").length,
    worn: list.filter((o) => o.kind === "worn").length,
  };
}

export function itemSubtitle(item) {
  const bits = [item.categoryLabel || categoryLabel(item.category), item.color || ""];
  if (item.note) bits.push(item.note);
  return bits.filter(Boolean).join(" · ");
}
