// 懒人电子衣柜 · 纯逻辑测试（node tests/wardrobe.test.js）
// 覆盖：分类 / 槽位 / 状态归一 / 搜索过滤 / 单人台选衣与换装互斥 / 自动搭配（颜色 + 偏好 + 反馈 + 身材）/
// AI 试穿选品顺序与本地缓存键 / 试衣画布相框落位 / 源码守卫（工具页、命令注册、冒烟、AI 生图模特 + AI 试穿）。
import { readFileSync, writeFileSync, mkdtempSync, rmSync, existsSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join as joinPath } from "node:path";
import assert from "node:assert/strict";
import {
  WD_CATEGORIES, WD_SLOTS, EMPTY_SELECTION,
  categoryLabel, slotLabel, colorHex, colorFamily, currentSeasonBucket, seasonFit,
  modelLabel, modelSubtitle, normalizeItem, normalizeProfile, normalizeWardrobeState,
  filterItems, slotForItem, toggleSelection, resolveSelected,
  outfitTitleFromSelection, outfitRecordFromSelection,
  autoMatchOutfit, nextSeed, profileFromForm, profileSummary,
  feedbackStats, itemSubtitle,
  tryonSelectionIds, tryonLocalKey, hanfuTryonKey,
} from "../src/wardrobe.js";
import { WARDROBE_ART, PHOTO_FRAME, PHOTO_INNER, fitPhotoRect, drawWardrobeArt, WARDROBE_ART_META } from "../src/wardrobe-art.js";
import { makeupSvg, MAKEUP_SHAPES, MAKEUP_ART_VERSION } from "../src/makeup-art.js";
import {
  UPPER_CROP, PREVIEW_ASPECT, ERASER_IDS, brushPresetFor, canBrushItem, isEraserItem, newStroke,
  upperCropForSize, mapPointerToImage, clampStrokePoint, normalizeHex, countStrokes, hexToRgb,
} from "../src/makeup-brush.js";

const root = new URL("../", import.meta.url);
const read = (p) => readFileSync(new URL(p, root), "utf8");

// ---------- 1) 分类 / 槽位 / 颜色 ----------
assert.equal(WD_CATEGORIES.length, 10);
assert.ok(WD_CATEGORIES.some((c) => c.id === "top" && c.label === "上衣"));
assert.ok(WD_CATEGORIES.some((c) => c.id === "maxi" && c.label === "长裙"), "应支持「长裙」分类（半身长裙，区别于连衣裙）");
assert.equal(categoryLabel("top"), "上衣");
assert.equal(categoryLabel("outerwear"), "外套");
assert.equal(categoryLabel("pants"), "裤子");
assert.equal(categoryLabel("maxi"), "长裙");
assert.equal(categoryLabel("skirt"), "半身裙");
assert.equal(categoryLabel("shoes"), "鞋子");
assert.equal(categoryLabel("not-a-cat"), "其他");
assert.equal(slotLabel("upper"), "上衣");
assert.equal(slotLabel("lower"), "下装");
assert.equal(slotLabel("shoes"), "鞋子");
assert.equal(WD_SLOTS.length, 6);
assert.deepEqual(Object.keys(EMPTY_SELECTION).sort(), ["accessory", "bag", "lower", "outer", "shoes", "upper"]);
assert.equal(colorHex("藏蓝"), "#26355c");
assert.equal(colorHex("白色"), "#f4f0e6");
assert.equal(colorHex("不存在的色", "#123456"), "#123456");
assert.equal(colorFamily("白色"), "neutral");
assert.equal(colorFamily("红色"), "warm");
assert.equal(colorFamily("军绿色"), "cool");
assert.equal(colorFamily("花色"), "wild");
assert.equal(colorFamily("待识别"), "wild");

assert.equal(slotForItem({ category: "top" }), "upper");
assert.equal(slotForItem({ category: "dress" }), "upper");
assert.equal(slotForItem({ category: "outerwear" }), "outer");
assert.equal(slotForItem({ category: "pants" }), "lower");
assert.equal(slotForItem({ category: "skirt" }), "lower");
assert.equal(slotForItem({ category: "maxi" }), "lower", "长裙应进入下装槽位");
assert.equal(slotForItem({ category: "shoes" }), "shoes");
assert.equal(slotForItem({ category: "bag" }), "bag");
assert.equal(slotForItem({ category: "accessory" }), "accessory");
assert.equal(slotForItem({ category: "other" }), "");

// ---------- 2) 状态归一 / 偏好 / 搜索 ----------
const top1 = normalizeItem({ id: "t1", name: "白色印花长袖上衣", category: "top", color: "白色", style: ["甜酷", "印花"], cutout: true });
assert.equal(top1.categoryLabel, "上衣");
assert.equal(top1.colorHex, "#f4f0e6");
assert.equal(top1.cutout, true);
const weird = normalizeItem({ id: "x", name: "怪东西", category: "unknown", cutout: false });
assert.equal(weird.category, "other");
assert.equal(weird.color, "待识别");
assert.equal(weird.cutout, false);
assert.equal(normalizeItem({ id: "y", name: "滑板", category: "other" }).cutout, true);

assert.deepEqual(normalizeProfile({ city: " 广州 ", body: "肩膀宽", avoidColors: "橙色、荧光绿", styles: "复古, 通勤" }), {
  city: "广州", body: "肩膀宽", avoidColors: ["橙色", "荧光绿"], styles: ["复古", "通勤"],
});
assert.deepEqual(normalizeProfile(null), { city: "", body: "", avoidColors: [], styles: [] });

const state = normalizeWardrobeState({
  workRoot: "/x/ForgeWardrobe",
  items: [top1, { id: "p1", name: "藏蓝工装阔腿裤", category: "pants", color: "藏蓝" }],
  profile: { city: "广州" },
  outfits: [{ kind: "like", itemIds: ["t1"] }],
  vision: { available: true, model: "cn:glm-5.3-flash", note: "ok" },
  model: { exists: true, id: "male-r2", kind: "generated", description: "戴眼镜", revision: 2, variant: "male", createdAt: "2026-12-29 10:00:00", width: 1024, height: 1536 },
  models: [
    { exists: true, id: "m-r3", kind: "uploaded", description: "me.png", revision: 3, variant: "uploaded", createdAt: "2026-12-29 10:05:00", width: 300, height: 450, active: false },
    { exists: true, id: "male-r2", kind: "generated", description: "戴眼镜", revision: 2, variant: "male", createdAt: "2026-12-29 10:00:00", width: 1024, height: 1536, active: true },
  ],
  favorites: [{ key: "r2-w-t1", title: "白色印花长袖上衣", itemIds: ["t1"], pinned: true, revision: 2, createdAt: "2026-12-29 10:02:00", exists: true }],
  tryons: [{ key: "r2-w-t1", itemIds: ["t1"], title: "白色印花长袖上衣", createdAt: "2026-12-29 10:01:00" }, { nope: true }],
  imageGen: { available: true, provider: "local", providerLabel: "本机网关 · 混元生图", model: "cn:hunyuan-image-alpha / cn:hunyuan-image-alpha-edit", note: "本机网关" },
});
assert.equal(state.items.length, 2);
assert.deepEqual(state.stats.byCategory, { top: 1, pants: 1 });
assert.equal(state.vision.available, true);
assert.equal(state.outfits.length, 1);
assert.equal(state.model.exists, true);
assert.equal(state.model.revision, 2);
assert.equal(state.model.variant, "male");
assert.equal(state.model.kind, "generated");
assert.equal(state.model.description, "戴眼镜");
assert.equal(state.models.length, 2);
assert.equal(state.models[0].kind, "uploaded");
assert.equal(state.models[0].active, false);
assert.equal(state.models[1].active, true);
assert.equal(state.favorites.length, 1);
assert.equal(state.favorites[0].pinned, true);
assert.equal(modelLabel({ variant: "male" }), "男模特");
assert.equal(modelLabel({ kind: "uploaded", variant: "uploaded" }), "我的照片");
assert.equal(modelSubtitle({ kind: "generated", description: "戴眼镜" }), "戴眼镜");
assert.equal(modelSubtitle({ kind: "uploaded", description: "me.png" }), "上传：me.png");
assert.equal(state.tryons.length, 1);
assert.equal(state.tryons[0].key, "r2-w-t1");
assert.equal(state.imageGen.available, true);
assert.equal(state.imageGen.provider, "local");
const emptyState = normalizeWardrobeState({});
assert.equal(emptyState.model.exists, false);
assert.equal(emptyState.model.variant, "female");
assert.equal(emptyState.imageGen.available, false);
assert.deepEqual(emptyState.tryons, []);
assert.deepEqual(emptyState.models, []);
assert.deepEqual(emptyState.favorites, []);
assert.equal(normalizeItem({ id: "d-1", name: "默认", category: "top", origin: "default", season: "春夏" }).origin, "default");
assert.equal(normalizeItem({ id: "d-1", name: "默认", category: "top", origin: "default", season: "春夏" }).season, "春夏");
assert.equal(normalizeItem({ id: "w-1", name: "导入", category: "top" }).origin, "user");

const items = [
  top1,
  normalizeItem({ id: "t2", name: "碎花抹胸上衣", category: "top", color: "花色", style: ["甜美", "法式"] }),
  normalizeItem({ id: "o1", name: "红色短款开衫", category: "outerwear", color: "红色", style: ["复古", "短款"] }),
  normalizeItem({ id: "p1", name: "藏蓝工装阔腿裤", category: "pants", color: "藏蓝", style: ["工装", "休闲"] }),
  normalizeItem({ id: "s1", name: "黑色厚底短靴", category: "shoes", color: "黑色", style: ["酷", "百搭"] }),
  normalizeItem({ id: "d1", name: "白色一字肩网纱连衣裙", category: "dress", color: "白色", style: ["甜美"] }),
  normalizeItem({ id: "b1", name: "银色串珠腋下包", category: "bag", color: "银色" }),
  normalizeItem({ id: "a1", name: "银色细链项链", category: "accessory", color: "银色" }),
  normalizeItem({ id: "z1", name: "帆布画板", category: "other", color: "米色" }),
];
assert.equal(filterItems(items, { cat: "top" }).length, 2);
assert.equal(filterItems(items, { cat: "all", query: "碎花" }).length, 1);
assert.equal(filterItems(items, { cat: "all", query: "工装" })[0].id, "p1");
assert.equal(filterItems(items, { cat: "all", query: "银色" }).length, 2);
assert.equal(filterItems(items, { cat: "shoes", query: "白色" }).length, 0);

// ---------- 3) 点选上身：上衣 / 外套 / 下装 / 鞋子 / 包 / 配饰 & 互斥 ----------
const byId = (id) => items.find((it) => it.id === id);
let sel = Object.assign({}, EMPTY_SELECTION);
sel = toggleSelection(byId("t1"), sel, items);
assert.equal(sel.upper, "t1");
sel = toggleSelection(byId("p1"), sel, items);
sel = toggleSelection(byId("s1"), sel, items);
assert.equal(sel.upper, "t1");
assert.equal(sel.lower, "p1");
assert.equal(sel.shoes, "s1");
assert.equal(outfitTitleFromSelection(sel, items), "白色印花长袖上衣 + 藏蓝工装阔腿裤 + 黑色厚底短靴");
// 同槽位换一件
sel = toggleSelection(byId("t2"), sel, items);
assert.equal(sel.upper, "t2");
assert.equal(sel.lower, "p1");
// 再点一次取下
sel = toggleSelection(byId("t2"), sel, items);
assert.equal(sel.upper, "");
// 连衣裙上身会清掉已有下装；随后选下装会脱下连衣裙
let dsel = toggleSelection(byId("d1"), Object.assign({}, EMPTY_SELECTION), items);
assert.equal(dsel.upper, "d1");
dsel = toggleSelection(byId("p1"), dsel, items);
assert.equal(dsel.upper, "");
assert.equal(dsel.lower, "p1");
dsel = toggleSelection(byId("d1"), dsel, items);
assert.equal(dsel.upper, "d1");
assert.equal(dsel.lower, "");
// 包 / 配饰 / 外套各自独立
let full = Object.assign({}, EMPTY_SELECTION);
for (const id of ["t1", "o1", "p1", "b1", "a1"]) full = toggleSelection(byId(id), full, items);
assert.equal(full.upper, "t1");
assert.equal(full.outer, "o1");
assert.equal(full.lower, "p1");
assert.equal(full.bag, "b1");
assert.equal(full.accessory, "a1");
assert.equal(resolveSelected(full, items).shoes, null);
// other 不参与试衣
assert.deepEqual(toggleSelection(byId("z1"), full, items), full);

full = toggleSelection(byId("s1"), full, items);
const rec = outfitRecordFromSelection(full, items);
assert.deepEqual(rec.itemIds, ["t1", "o1", "p1", "s1", "b1", "a1"]);
assert.ok(rec.title.includes("白色印花长袖上衣"));
assert.equal(outfitRecordFromSelection(full, items, { title: "自定义", reason: "理由" }).title, "自定义");
assert.equal(outfitRecordFromSelection(full, items, { title: "自定义", reason: "理由" }).reason, "理由");

// ---------- 4) 自动搭配：上衣 + 下装 + 鞋子齐全、标题理由可读 ----------
const baseProfile = { city: "广州", body: "肩膀宽", avoidColors: [], styles: [] };
const auto = autoMatchOutfit(items, baseProfile, [], { seed: 7 });
assert.ok(["t1", "t2"].includes(auto.selected.upper), "自动搭配应选一件上衣");
assert.equal(auto.selected.lower, "p1");
assert.equal(auto.selected.shoes, "s1");
assert.equal(auto.selected.bag, "b1");
assert.equal(auto.selected.accessory, "a1");
assert.deepEqual(auto.missing, []);
assert.ok(auto.itemIds.length >= 5);
assert.ok(auto.title.length > 4 && auto.title.length <= 46);
assert.ok(auto.title.includes("白色印花长袖上衣") || auto.title.includes("碎花抹胸上衣"));
assert.ok(auto.title.includes("藏蓝工装阔腿裤"));
assert.ok(auto.reason.includes("藏蓝工装阔腿裤"));
assert.ok(auto.reason.includes("鞋选"));
assert.ok(auto.reason.endsWith("。"));
// 同一 seed 结果稳定；换 seed 生效
const autoSame = autoMatchOutfit(items, baseProfile, [], { seed: 7 });
assert.deepEqual(autoSame.selected, auto.selected);
assert.ok(nextSeed(7) !== 7 && nextSeed(nextSeed(7)) !== nextSeed(7));

// 缺鞋子：不阻塞，明确提示缺什么
const noShoes = items.filter((it) => it.category !== "shoes");
const autoMiss = autoMatchOutfit(noShoes, baseProfile, [], { seed: 3 });
assert.equal(autoMiss.selected.shoes, "");
assert.ok(autoMiss.missing.includes("鞋子"));
assert.ok(autoMiss.reason.includes("还缺"));
assert.ok(autoMiss.itemIds.length >= 2);

// 空衣柜
const autoEmpty = autoMatchOutfit([], baseProfile, [], { seed: 1 });
assert.equal(autoEmpty.title, "还没有可搭配的单品");
assert.ok(autoEmpty.itemIds.length === 0 && autoEmpty.missing.length > 0);

// 只有连衣裙 + 鞋：选连衣裙、不选下装
const dressOnly = items.filter((it) => ["dress", "shoes"].includes(it.category));
const autoDress = autoMatchOutfit(dressOnly, baseProfile, [], { seed: 2 });
assert.equal(autoDress.selected.upper, "d1");
assert.equal(autoDress.selected.lower, "");
assert.ok(autoDress.title.includes("白色一字肩网纱连衣裙"));
assert.ok(autoDress.reason.includes("一件成套"));

// 长裙（maxi）也作为下装参与自动搭配（上衣 + 长裙 + 鞋子）
const maxiSet = [
  normalizeItem({ id: "mt", name: "蓝灰色系带长袖上衣", category: "top", color: "蓝" }),
  normalizeItem({ id: "mm", name: "米白色高腰长裙", category: "maxi", color: "米" }),
  normalizeItem({ id: "ms", name: "白色毛毛乐福鞋", category: "shoes", color: "白色" }),
];
const autoMaxi = autoMatchOutfit(maxiSet, {}, [], { seed: 5 });
assert.equal(autoMaxi.selected.upper, "mt");
assert.equal(autoMaxi.selected.lower, "mm", "长裙应被自动搭配选为下装");
assert.equal(autoMaxi.selected.shoes, "ms");
assert.deepEqual(autoMaxi.missing, []);

// ---------- 5) 自动搭配：偏好 / 身材 / 避开色 / 喜欢不喜欢 / 最近穿过 ----------
const twoTops = [
  normalizeItem({ id: "n1", name: "荧光绿短袖", category: "top", color: "荧光绿" }),
  normalizeItem({ id: "n2", name: "纯白短袖", category: "top", color: "白色" }),
  normalizeItem({ id: "pp", name: "黑色直筒裤", category: "pants", color: "黑色" }),
  normalizeItem({ id: "ss", name: "白色帆布鞋", category: "shoes", color: "白色" }),
];
for (let s = 1; s <= 12; s += 1) {
  const r = autoMatchOutfit(twoTops, { avoidColors: ["荧光绿"] }, [], { seed: s });
  assert.equal(r.selected.upper, "n2", `避开色必须生效（seed=${s}）`);
}
assert.ok(autoMatchOutfit(twoTops, { avoidColors: ["荧光绿"] }, [], { seed: 1 }).reason.includes("已避开不穿的颜色"));

const styleTops = [
  normalizeItem({ id: "st1", name: "复古衬衫", category: "top", color: "白色", style: ["复古"] }),
  normalizeItem({ id: "st2", name: "运动T恤", category: "top", color: "白色", style: ["运动"] }),
  normalizeItem({ id: "pp", name: "黑色直筒裤", category: "pants", color: "黑色" }),
  normalizeItem({ id: "ss", name: "白色帆布鞋", category: "shoes", color: "白色" }),
];
for (let s = 1; s <= 12; s += 1) {
  const r = autoMatchOutfit(styleTops, { styles: ["复古"] }, [], { seed: s });
  assert.equal(r.selected.upper, "st1", `喜欢风格应优先（seed=${s}）`);
  assert.ok(r.reason.includes("复古") || r.reason.includes("整体风格"));
}

const bodyTops = [
  normalizeItem({ id: "bt1", name: "长款风衣上衣", category: "top", color: "白色" }),
  normalizeItem({ id: "bt2", name: "短款针织上衣", category: "top", color: "白色" }),
  normalizeItem({ id: "pp", name: "黑色直筒裤", category: "pants", color: "黑色" }),
  normalizeItem({ id: "ss", name: "白色帆布鞋", category: "shoes", color: "白色" }),
];
for (let s = 1; s <= 12; s += 1) {
  const r = autoMatchOutfit(bodyTops, { body: "小个子" }, [], { seed: s });
  assert.equal(r.selected.upper, "bt2", `身材特点应优先短款（seed=${s}）`);
  assert.ok(r.reason.includes("小个子"));
}

const fbBase = [
  normalizeItem({ id: "fp1", name: "黑色直筒裤", category: "pants", color: "黑色" }),
  normalizeItem({ id: "fp2", name: "黑色阔腿裤", category: "pants", color: "黑色" }),
  normalizeItem({ id: "ft", name: "白色短袖", category: "top", color: "白色" }),
  normalizeItem({ id: "fs", name: "白色帆布鞋", category: "shoes", color: "白色" }),
];
const dislikeOutfits = [
  { kind: "dislike", itemIds: ["fp1"] },
  { kind: "dislike", itemIds: ["fp1"] },
];
for (let s = 1; s <= 8; s += 1) {
  const r = autoMatchOutfit(fbBase, {}, dislikeOutfits, { seed: s });
  assert.equal(r.selected.lower, "fp2", `不喜欢反馈应避开（seed=${s}）`);
}
const likeOutfits = [
  { kind: "like", itemIds: ["fp1"] },
  { kind: "like", itemIds: ["fp1"] },
  { kind: "like", itemIds: ["fp1"] },
  { kind: "like", itemIds: ["ft"] },
];
for (let s = 1; s <= 8; s += 1) {
  const r = autoMatchOutfit(fbBase, {}, likeOutfits, { seed: s });
  assert.equal(r.selected.lower, "fp1", `喜欢反馈应优先（seed=${s}）`);
}
const recentOutfits = [{ kind: "worn", itemIds: ["ft", "fp1", "fs"] }];
for (let s = 1; s <= 8; s += 1) {
  const r = autoMatchOutfit(fbBase, {}, recentOutfits, { seed: s });
  assert.equal(r.selected.lower, "fp2", `最近穿过的整套应让下一套换搭配（seed=${s}）`);
}

// ---------- 6) 偏好表单 / 摘要 / 反馈统计 / 副标题 ----------
assert.deepEqual(profileFromForm({ city: " 广州", body: " 肩膀宽 ", avoidColors: "橙色、荧光绿", styles: "复古 / 通勤" }), {
  city: "广州", body: "肩膀宽", avoidColors: ["橙色", "荧光绿"], styles: ["复古", "通勤"],
});
assert.ok(profileSummary({ city: "广州", body: "肩膀宽", avoidColors: ["橙色"], styles: ["复古"] }).includes("城市 广州"));
assert.ok(profileSummary({}).includes("还没告诉衣柜你的偏好"));
assert.deepEqual(feedbackStats([{ kind: "like" }, { kind: "worn" }, { kind: "like" }, { kind: "dislike" }]), { like: 2, dislike: 1, worn: 1 });
assert.equal(itemSubtitle(byId("t1")), "上衣 · 白色");

// ---------- 7) AI 试穿：选品顺序 / 本地缓存键 / 试衣画布相框落位 ----------
const orderedIds = tryonSelectionIds(
  { upper: "t1", outer: "o1", lower: "p1", shoes: "s1", bag: "b1", accessory: "a1" },
  items
);
assert.deepEqual(orderedIds, ["t1", "o1", "p1", "s1", "b1", "a1"], "试穿单品应固定按 上衣→外套→下装→鞋→包→配饰 排列");
assert.deepEqual(tryonSelectionIds({ upper: "d1", lower: "p1" }, items), ["d1"], "连衣裙上身时不再带下装");
assert.deepEqual(tryonSelectionIds({ upper: "ghost", lower: "p1" }, items), ["p1"], "找不到的单品自动跳过");
assert.deepEqual(tryonSelectionIds(Object.assign({}, EMPTY_SELECTION), items), []);
assert.equal(tryonLocalKey(2, ["t1", "p1"]), "r2:t1,p1");
assert.notEqual(tryonLocalKey(2, ["t1"]), tryonLocalKey(3, ["t1"]), "换模特版本后缓存键必须变化");

assert.deepEqual(WARDROBE_ART, { w: 720, h: 1080 });
assert.equal(WARDROBE_ART_META.name, "ai-tryon-full-bleed");
// 去掉默认相框：内框 = 整张画布（2:3 全幅），模特图高度占满展示区
assert.equal(PHOTO_FRAME.border, 0);
assert.deepEqual(PHOTO_INNER, { x: 0, y: 0, w: WARDROBE_ART.w, h: WARDROBE_ART.h });
assert.ok(PHOTO_INNER.h === WARDROBE_ART.h && WARDROBE_ART.h > WARDROBE_ART.w, "画布为 2:3 竖幅全幅展示");
assert.equal(typeof drawWardrobeArt, "function");
// 1024×1536 全身照按 cover 铺满内框（比例接近 2:3，几乎不裁切）
const fit = fitPhotoRect(1024, 1536);
assert.ok(Math.abs(fit.w / fit.h - 1024 / 1536) < 0.001, "照片落位应保持原图比例");
assert.ok(fit.w >= PHOTO_INNER.w - 0.001 && fit.h >= PHOTO_INNER.h - 0.001, "照片应铺满内框（cover）");
assert.ok(Math.abs((fit.x + fit.w / 2) - (PHOTO_INNER.x + PHOTO_INNER.w / 2)) < 0.001, "照片应水平居中");
// 横图进竖框：按高度铺满，左右超出被内框裁切
const wide = fitPhotoRect(1600, 900);
assert.ok(wide.w > wide.h && Math.abs(wide.h - PHOTO_INNER.h) < 0.001, "横图应按高度铺满内框");
// 画布不再手绘骨架 / 拼贴模特
const artSrc = read("src/wardrobe-art.js");
assert.ok(!artSrc.includes("drawMannequin") && !artSrc.includes("jointPin") && !artSrc.includes("SLOT_BOXES"), "画布不应再手绘骨架 / 拼贴落位盒");

// 自动搭配参考当前季节（春夏 / 秋冬 + 四季百搭；某类全反季时退回不硬拦）
assert.deepEqual(currentSeasonBucket(new Date(2026, 6, 15)), { month: 7, season: "夏", bucket: "warm", label: "春夏" });
assert.equal(currentSeasonBucket(new Date(2026, 11, 29)).label, "秋冬");
assert.equal(currentSeasonBucket(new Date(2026, 2, 1)).season, "春");
assert.equal(seasonFit("春夏", "warm"), 3);
assert.equal(seasonFit("秋冬", "warm"), 0);
assert.equal(seasonFit("春秋", "cool"), 1);
assert.equal(seasonFit("四季", "cool"), 2);
assert.equal(seasonFit("", "warm"), 2);
const seasonPool = [
  normalizeItem({ id: "t-s", name: "短袖T恤", category: "top", color: "白色", season: "春夏" }),
  normalizeItem({ id: "t-w", name: "针织毛衣", category: "top", color: "白色", season: "秋冬" }),
  normalizeItem({ id: "p-s", name: "休闲短裤", category: "pants", color: "蓝色", season: "春夏" }),
  normalizeItem({ id: "p-w", name: "黑色西裤", category: "pants", color: "黑色", season: "秋冬" }),
  normalizeItem({ id: "s-4", name: "小白鞋", category: "shoes", color: "白色", season: "四季" }),
];
const summerPick = autoMatchOutfit(seasonPool, {}, [], { seed: 3, date: new Date(2026, 6, 15) });
assert.equal(summerPick.selected.upper, "t-s", "夏季应优先春夏上衣");
assert.equal(summerPick.selected.lower, "p-s", "夏季应优先春夏下装");
assert.ok(summerPick.reason.includes("当前季节") && summerPick.reason.includes("春夏"), summerPick.reason);
assert.equal(summerPick.seasonLabel, "春夏");
const winterPick = autoMatchOutfit(seasonPool, {}, [], { seed: 3, date: new Date(2026, 11, 29) });
assert.equal(winterPick.selected.upper, "t-w", "冬季应优先秋冬上衣");
assert.equal(winterPick.selected.lower, "p-w", "冬季应优先秋冬下装");
assert.ok(winterPick.reason.includes("当前季节") && winterPick.reason.includes("秋冬"), winterPick.reason);
const onlySummer = seasonPool.filter((x) => x.category === "top" || x.category === "pants");
const winterFallback = autoMatchOutfit(onlySummer, {}, [], { seed: 3, date: new Date(2026, 11, 29) });
assert.ok(winterFallback.selected.upper && winterFallback.selected.lower, "全是反季单品时应退回可用单品，不硬拦");

// ---------- 8) 源码守卫：工具页 / 路由 / 命令 / 后台浮窗 / 冒烟 / AI 生图模特 + AI 试穿 ----------
const main = read("src/main.js");
const css = read("src/styles.css");
const CSS_TEST = css;
const smoke = read("scripts/ui_smoke.py");
const commands = read("src-tauri/src/commands.rs");
const lib = read("src-tauri/src/lib.rs");
const rs = read("src-tauri/src/wardrobe.rs");

assert.ok(main.includes('id="toolboxWardrobe"') && main.includes("懒人电子衣柜"), "工具箱缺少懒人电子衣柜卡片");
assert.ok(main.includes("13 个工具"), "侧栏应显示 13 个工具");
assert.ok(main.includes('S.toolPage === "wardrobe"') && main.includes("mountWardrobePage"), "缺少懒人电子衣柜路由 / 页面");
assert.ok(main.includes('id="wdPage"') && main.includes('id="wdCanvas"') && main.includes('id="wdWork"'), "缺少电子衣柜页面结构");
const wdMount = main.slice(main.indexOf("function mountWardrobePage"), main.indexOf("function toolboxPageHtml"));
assert.ok(wdMount.includes("vt-tip-label") && wdMount.includes("使用方式"), "电子衣柜页头应有「使用方式」提示");
assert.ok(wdMount.includes("专属模特") && wdMount.includes("AI 试穿") && wdMount.includes("AI 真实试穿"), "页面应写明 AI 生图专属模特 + AI 真实试穿");
assert.ok(!wdMount.includes("超现实") && !wdMount.includes("不生图"), "不应再宣传超现实拼贴 / 不生图");
for (const cmd of [
  "wardrobe_state", "wardrobe_import_photo", "wardrobe_item_png", "wardrobe_update_item",
  "wardrobe_remove_item", "wardrobe_save_profile", "wardrobe_record_outfit",
  "wardrobe_model_generate", "wardrobe_model_upload", "wardrobe_model_select", "wardrobe_model_remove", "wardrobe_model_png",
  "wardrobe_tryon", "wardrobe_item_thumb", "wardrobe_set_item_color",
  "wardrobe_favorite_add", "wardrobe_favorite_pin", "wardrobe_favorite_remove",
  "wardrobe_h5_start", "wardrobe_h5_status", "wardrobe_h5_stop",
  "wardrobe_tunnel_status", "wardrobe_tunnel_set_config", "wardrobe_tunnel_start", "wardrobe_tunnel_stop",
]) {
  assert.ok(commands.includes(`pub async fn ${cmd}(`), `commands.rs 缺少 ${cmd}`);
  assert.ok(lib.includes(`commands::${cmd},`), `lib.rs 未注册 ${cmd}`);
}
for (const cmd of ["wardrobe_state", "wardrobe_model_generate", "wardrobe_model_upload", "wardrobe_model_select", "wardrobe_model_remove", "wardrobe_model_png", "wardrobe_tryon", "wardrobe_import_photo", "wardrobe_update_item", "wardrobe_item_thumb", "wardrobe_set_item_color", "wardrobe_remove_item", "wardrobe_save_profile", "wardrobe_record_outfit", "wardrobe_h5_start", "wardrobe_h5_status", "wardrobe_h5_stop", "wardrobe_tunnel_status", "wardrobe_tunnel_set_config", "wardrobe_tunnel_start", "wardrobe_tunnel_stop"]) {
  assert.ok(main.includes(`invoke("${cmd}"`), `前端应调用 ${cmd}`);
}
// 试衣路径：必须走 AI 试穿（后端图生图），而不是本地拼贴 / 骨架
const wdBlock = main.slice(main.indexOf("function wardrobeUiState()"), main.indexOf("function toolboxPageHtml"));
assert.ok(wdBlock.includes("wardrobe_tryon") && wdBlock.includes("wardrobe_model_generate") && wdBlock.includes("wardrobe_model_png"), "试衣必须调用 AI 试穿 / 模特生图命令");
assert.ok(wdBlock.includes("tryonSelectionIds") && wdBlock.includes("tryonLocalKey"), "试衣应走试穿选品与缓存键");
assert.ok(!wdBlock.includes("drawMannequin") && !wdBlock.includes("placementFor"), "试衣不应再本地拼贴落位");
assert.ok(main.includes("tool:wd:import") && main.includes("正在拆解衣物照片"), "后台浮窗缺少电子衣柜拆解任务");
assert.ok(main.includes("tool:wd:model") && main.includes("正在生成专属模特"), "后台浮窗缺电子衣柜专属模特生成任务");
assert.ok(main.includes("tool:wd:tryon") && main.includes("AI 试穿中"), "后台浮窗缺电子衣柜 AI 试穿任务");
assert.ok(css.includes(".wd-grid") && css.includes(".wd-card") && css.includes(".wd-stage") && css.includes("#wdComposePane"), "styles.css 缺少电子衣柜样式 / 可滚动搭配面板");
assert.ok(css.includes(".wd-tryon-note") && css.includes(".wd-model-row"), "styles.css 缺少 AI 试穿状态 / 模特设置样式");
assert.ok(/\.ic-settings-body\[hidden\]\s*\{[^}]*display:\s*none/.test(css), "工具设置默认收起应有隐藏样式");
// 后端：本机视觉拆解 + 抠图 + 分类 + 归档 + 不删原图
assert.ok(rs.includes("VISION_PROMPT") && rs.includes("bbox") && rs.includes("category"), "Rust 应包含视觉拆解提示词与 bbox / 分类");
assert.ok(rs.includes("fn is_local_gateway") && rs.includes("pub fn vision_available"), "视觉拆解只应走本机网关");
// 模特穿搭照：分类补「长裙」(maxi) + 逐件 AI 提取衣服成白底单品图 + 白底抠图
assert.ok(rs.includes('("maxi", "长裙")') && rs.includes("半身长裙"), "Rust 应有「长裙」分类并区分连衣裙");
assert.ok(rs.includes("garment_extract_prompt") && rs.includes("fn extract_garment_ai") && rs.includes("extract_garments_parallel"), "模特穿搭照应逐件 AI 提取衣服");
assert.ok(rs.includes("scene_is_model_like") && rs.includes("photo_is_scene_like") && rs.includes("fn flatlay_cutout"), "应识别模特 / 实景照片并走白底抠图");
assert.ok(rs.includes("不是连衣裙") && rs.includes("不要把长裙当连衣裙"), "长裙穿法与提取提示词要明确不是连衣裙");
assert.ok(main.includes("模特穿搭照") && main.includes("长裙") && main.includes("AI 提取"), "工具页应说明模特穿搭照逐件 AI 提取与长裙分类");
const h5SrcForCats = read("src-tauri/resources/wardrobe-h5/h5.js");
assert.ok(h5SrcForCats.includes("长裙") && h5SrcForCats.includes("AI 提取"), "手机 H5 同步说明模特穿搭照 AI 提取与长裙分类");
assert.ok(rs.includes("pub fn wardrobe_cutout") && rs.includes("keep_main_components") && rs.includes("content_band"), "Rust 应包含抠图 / 去掉截图黑边 / 保留主体连通域");
assert.ok(rs.includes("pub fn import_photo_in") && rs.includes("sources") && rs.includes("trash"), "原图副本归档 sources/，移出到 trash/ 不删原图");
// 后端：AI 生图专属模特 + AI 试穿（多图参考图生图 + 抹胸方向 / 叠穿穿法提示词 + 缓存 + 去水印）
assert.ok(rs.includes("pub fn model_prompt") && rs.includes("pub fn model_generate_in") && rs.includes("pub fn model_png_in"), "Rust 应包含专属模特生成 / 读取");
assert.ok(rs.includes("pub fn image_gen_status") && rs.includes("hunyuan-image-alpha-edit"), "应走配置的豆包 / 本机网关混元生图通道（-edit 模型试穿）");
assert.ok(rs.includes("pub fn tryon_prompt") && rs.includes("pub fn tryon_in") && rs.includes("pub fn tryon_key"), "Rust 应包含 AI 试穿提示词 / 缓存 / 执行");
assert.ok(rs.includes("pub fn wearing_instruction") && rs.includes("上缘在腋下水平线附近") && rs.includes("不要上下颠倒"), "抹胸等单品必须写清贴合位置与方向");
assert.ok(rs.includes("前襟自然敞开") && rs.includes("裤腰在自然腰线") && rs.includes("锁骨位置") && rs.includes("腋下腰侧"), "外套叠穿 / 裤子 / 项链 / 包都要写清穿法");
assert.ok(rs.includes("\"image\"] = if images.len() == 1"), "试穿必须把模特 + 每件单品作为多张参考图（image 数组）发给图生图");
assert.ok(rs.includes("pub fn clean_watermark") && rs.includes("pub fn image_looks_blank"), "生图结果要抹水印 + 拒绝空白图");
assert.ok(rs.includes("model/") || rs.includes("MODEL_REL") || rs.includes("MODEL_REL"), "模特应存 model/ 目录");
assert.ok(rs.includes("TRYON_REL") && rs.includes("MAX_TRYONS"), "AI 试穿结果应按组合缓存到 tryon/");
// 试衣入口不再调用任何“本地拼贴”作为主路径
assert.ok(!rs.includes("前端本地拼贴合成"), "Rust 文档不应再写本地拼贴试衣");
// 手机 H5 访问：Forge 内置轻量 HTTP 服务 + 手机页面（手机只做界面，AI 仍在电脑上跑）
const h5rs = read("src-tauri/src/wardrobe_h5.rs");
const h5html = read("src-tauri/resources/wardrobe-h5/index.html");
const h5css = read("src-tauri/resources/wardrobe-h5/h5.css");
const h5js = read("src-tauri/resources/wardrobe-h5/h5.js");
// 手机 H5 脚本必须语法合法：v2.33.187 曾因 h5.js 模板字符串少一个反引号导致手机打开整页空白（node --check 防回归）
{
  const dir = mkdtempSync(joinPath(tmpdir(), "forge-wd-syntax-"));
  try {
    for (const [name, src] of [["h5.mjs", h5js], ["wardrobe.mjs", read("src/wardrobe.js")]]) {
      const f = joinPath(dir, name);
      writeFileSync(f, src, "utf8");
      try {
        execFileSync(process.execPath, ["--check", f], { stdio: "pipe" });
      } catch (e) {
        assert.fail(`${name} 语法检查失败：${String((e && e.stderr) || (e && e.message) || e).slice(0, 600)}`);
      }
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
// 手机 H5 不使用 emoji / 符号字形当图标（统一线条 SVG，避免 iOS 把符号渲染成表情包）
const hasEmojiGlyph = (str) => /[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{263A}\u{25A6}\u{25CE}]/u.test(str);
assert.ok(!hasEmojiGlyph(h5html) && !hasEmojiGlyph(h5js), "手机 H5 不应包含 emoji / 符号字形图标");
assert.ok(h5html.includes("<svg") && h5html.includes("nav-ico") && !h5html.includes("☺"), "H5 底部导航应使用 SVG 图标");
assert.ok(h5js.includes("ICON_PATHS") && h5js.includes("const ico ="), "H5 图标应走统一 SVG 图标函数");
assert.ok(!h5js.includes("↻") && !h5js.includes("✗") && !h5js.includes("★") && !h5js.includes("✨") && !h5js.includes("👗"), "H5 不应残留 emoji / 符号字形按钮");
assert.ok(h5rs.includes("pub fn start_for_app") && h5rs.includes("pub fn spawn_server") && h5rs.includes("DEFAULT_PORT"), "Rust 应内置手机 H5 HTTP 服务");
assert.ok(h5rs.includes("let prefix = format!(\"{}/\", prefix_no_slash)") || h5rs.includes("prefix_no_slash"), "手机访问应带随机口令路径");
assert.ok(h5rs.includes("\"api/state\"") && h5rs.includes("\"api/tryon\"") && h5rs.includes("\"api/import\"") && h5rs.includes("\"api/model/generate\""), "H5 接口应覆盖状态 / 上传 / 模特 / 试穿");
assert.ok(h5rs.includes("include_str!(\"../resources/wardrobe-h5/index.html\")") && h5rs.includes("include_str!(\"../../src/wardrobe.js\")"), "H5 资源内嵌 + 复用桌面纯逻辑 wardrobe.js");
assert.ok(h5html.includes("viewport") && h5css.includes("@media") && h5js.includes("./wardrobe.js") && h5js.includes("fetch(\"api/\" + path") && h5js.includes("import?name="), "手机页面应移动端适配 + 复用 wardrobe.js + 相册上传");
assert.ok(h5js.includes("autoMatchOutfit") && h5js.includes("tryonSelectionIds") && h5js.includes("api/model?rev="), "手机页面应支持自动搭配 / 试穿选品 / 模特图");
assert.ok(main.includes("wardrobe_h5_start") && main.includes("wardrobe_h5_stop") && main.includes("wardrobe_h5_status"), "前端应接入手机 H5 命令");
assert.ok(main.includes("手机 H5 访问") && main.includes("wdH5Toggle") && main.includes('data-wd-act="h5Copy"'), "工具设置应有手机 H5 访问卡片（开启 / 复制链接）");
assert.ok(css.includes(".wd-h5-url"), "缺少手机 H5 地址样式");
// 手机访问地址不能只在 toast 里一闪而过：开启后弹常驻地址窗 + 页面上方常驻地址条，顶部按钮已开启时只打开地址窗不关服务
assert.ok(main.includes("function showWdH5Modal") && main.includes('id="wdH5Modal"') && main.includes('id="wdH5ModalCopy"') && main.includes('id="wdH5ModalStop"'), "应提供常驻的手机访问地址弹窗（复制链接 / 停止服务 / 关闭不停止）");
assert.ok(main.includes('id="wdH5Strip"') && main.includes("renderH5Strip") && main.includes('id="wdH5StripUrl"'), "页面上方应常驻手机访问地址条（可随时复制）");
assert.ok(main.includes("function wdH5Open") && main.includes('data-wd-act="h5Open"') && main.includes("data-wd-act=\"h5Stop\""), "顶部「手机访问」按钮未开启时开启并弹地址窗、已开启时只打开地址窗（不误关服务）");
assert.ok(main.includes("if (st.h5.running) { showWdH5Modal(); return; }"), "已开启时点手机访问应打开地址窗而不是停止服务");
assert.ok(main.includes("关掉这个窗口") && main.includes("不会") && main.includes("停止手机访问"), "地址弹窗应说明关闭窗口不会停止手机访问");
assert.ok(css.includes(".wd-h5-strip") && css.includes(".wd-h5-modal") && css.includes(".wd-h5-modal-url"), "缺少常驻地址条 / 地址弹窗样式");
assert.ok(!main.includes("toast(`手机 H5 已开启：手机连同一个 Wi-Fi，打开 ${res.primary}`"), "开启手机访问不能只在 toast 里给地址");
for (const c of ["wardrobe_h5_start", "wardrobe_h5_status", "wardrobe_h5_stop", "wardrobe_tunnel_status", "wardrobe_tunnel_set_config", "wardrobe_tunnel_start", "wardrobe_tunnel_stop"]) {
  assert.ok(smoke.includes(`case "${c}":`), `冒烟缺少 ${c} 桩`);
}
assert.ok(smoke.includes("手机 H5 访问") && smoke.includes("abc123def"), "冒烟应校验手机 H5 开启 / 复制 / 关闭");
// 外网访问（内网穿透）：Forge 内开启 / 关闭穿透进程 + 公网地址显示
const trs = read("src-tauri/src/wardrobe_tunnel.rs");
const cfgRs = read("src-tauri/src/config.rs");
assert.ok(trs.includes("pub fn start_now") && trs.includes("pub fn stop_now") && trs.includes("pub fn save_settings"), "Rust 应提供外网穿透启停 / 保存配置");
assert.ok(trs.includes("extract_public_url") && trs.includes("build_public_url") && trs.includes("render_command") && trs.includes("redact"), "应识别公网地址、拼 /t/<token>/ 路径并做令牌脱敏");
assert.ok(trs.includes("cloudflared") && trs.includes("natapp") && trs.includes("cpolar") && trs.includes("custom"), "应支持 cloudflared / natapp / cpolar / 自定义命令");
assert.ok(cfgRs.includes("wardrobe_tunnel_provider") && cfgRs.includes("wardrobe_tunnel_token") && cfgRs.includes("wardrobe_tunnel_command") && cfgRs.includes("wardrobe_tunnel_public_url"), "穿透配置应存在本机 forge-config.json（令牌不回显）");
assert.ok(lib.includes("commands::wardrobe_tunnel_start,") && lib.includes("commands::wardrobe_tunnel_stop,"), "lib.rs 应注册外网穿透命令");
assert.ok(h5rs.includes("crate::wardrobe_tunnel::stop_now") || h5rs.includes("wardrobe_tunnel::stop_now"), "关闭手机访问应联动停止外网穿透");
assert.ok(!main.includes('id="wdTunnelCard"') && !main.includes('id="wdTunnelProvider"') && !main.includes('data-wd-act="tunnelStart"'), "工具设置里不再放内网穿透卡片（挪进手机访问弹窗）");
assert.ok(main.includes("function showWdH5Modal") && main.includes('id="wdH5ModalTunnelBox"') && main.includes('id="wdH5ModalTunnelToken"') && main.includes('id="wdH5ModalTunnelStart"') && main.includes('id="wdH5ModalTunnelStop"'), "手机访问弹窗内应有 cpolar 内网穿透：authtoken 输入 / 获取外网地址 / 关闭外网访问");
assert.ok(main.includes('provider: "cpolar"') && main.includes("cpolar 内网穿透") && main.includes("不进 git"), "弹窗内固定走 cpolar，令牌只存本机配置且不进 git");
assert.ok(main.includes('id="wdH5ModalTunnelToken" type="password"') && !main.includes('id="wdH5ModalTunnelToken" type="text"'), "令牌输入必须是密码框（不回显）");
assert.ok(main.includes('id="wdTunnelStripUrl"') && main.includes('id="wdH5ModalTunnelUrl"'), "外网地址应显示在页面地址条与手机访问弹窗里");
assert.ok(css.includes(".wd-h5-modal-tunnel") && css.includes(".wd-tunnel-log") && css.includes(".wd-h5-strip-sep"), "缺少外网访问弹窗样式");

// 模特库（生成可描述形象特征 / 上传自传照片当模特 / 切换模特；桌面 + 手机 H5）+ 模特图点击放大
assert.ok(rs.includes("pub fn model_prompt_with") && rs.includes("pub fn model_upload_in") && rs.includes("pub fn model_select_in"), "Rust 应有带形象特征提示词 / 上传照片当模特 / 切换模特");
assert.ok(rs.includes("pub fn set_item_color_in") && rs.includes("pub fn item_thumb_bytes") && rs.includes("pub fn item_image_bytes"), "Rust 应有调主色 / 缩略图 / 大图");
assert.ok(rs.includes("pub fn favorite_add_in") && rs.includes("pub fn favorite_pin_in") && rs.includes("pub fn favorite_remove_in"), "Rust 应有「我的喜欢」增删置顶");
assert.ok(rs.includes("pub fn default_items") && rs.includes("DEFAULT_ASSET_BYTES") && rs.includes("wardrobe-default/manifest.json"), "Rust 应内置系统默认衣物资源");
assert.ok(rs.includes("origin") && rs.includes("season") && rs.includes("default_colors"), "单品应带来源 / 季节 / 默认衣物主色覆盖");
const defManifest = JSON.parse(read("src-tauri/resources/wardrobe-default/manifest.json"));
assert.equal(defManifest.items.length, 117, "系统默认衣物资源清单应为 117 件");
assert.ok(defManifest.items.every((x) => x.id && x.name && x.category && x.season && x.color && x.file && x.thumb), "默认衣物清单字段应齐全");
for (const path of ["src-tauri/resources/wardrobe-default/" + defManifest.items[0].file, "src-tauri/resources/wardrobe-default/" + defManifest.items[0].thumb, "src-tauri/src/wardrobe_default_assets.rs"]) {
  assert.ok(existsSync(new URL(path, root)), `缺少默认衣物资源文件：${path}`);
}
assert.ok(main.includes("wdClosetTabs") && main.includes('data-wd-act="closetTab"') && main.includes("wd-season-block") && main.includes("wd-color-pick"), "桌面我的衣柜应有系统默认 / 用户生成 tab + 季节分组 + 主色调节");
assert.ok(main.includes("wdModelDesc") && main.includes("uploadModel") && main.includes("switchModel") && main.includes("wd-model-list"), "桌面应有形象特征输入 / 上传照片当模特 / 我的模特列表切换");
assert.ok(main.includes("wdOpenLightbox") && main.includes("wd-lightbox") && main.includes('data-wd-act="zoomItem"'), "桌面应有模特 / 单品图点击放大");
assert.ok(h5js.includes("closetTab") && h5js.includes("SEASON_ORDER") && h5js.includes("color-pick") && h5js.includes("api/thumb/"), "手机 H5 我的衣柜应有系统默认 / 用户生成 + 季节分组 + 主色调节 + 懒加载缩略图");
assert.ok(h5js.includes("modelDesc") && h5js.includes("uploadModel") && h5js.includes("switchModel") && h5js.includes("modelPhotoInput"), "手机 H5 应支持描述形象特征生成 / 上传照片当模特 / 切换模特");
assert.ok(h5js.includes("paneLikes") && h5js.includes("toggleLike") && h5js.includes("pinFavorite") && h5js.includes("removeFavorite") && h5js.includes("likes-grid"), "手机 H5 应有成片爱心 + 我的喜欢 tab（一行两个 / 置顶 / 取消收藏）");
assert.ok(h5js.includes("openLightbox") && h5js.includes("lightbox-img") && h5html.includes('id="paneLikes"') && h5html.includes('data-tab="likes"'), "手机 H5 应有我的喜欢 tab 与点击放大 lightbox");
assert.ok(h5js.includes('S.tryonStatus === "ok" && !!S.tryonUrl && !S.tryonImgReady'), "手机 H5 试穿 loading 必须持续到 tryonImgReady");
assert.ok(h5js.includes("S.currentLiked = false"), "新生成 / 重新试穿后爱心应恢复默认空心");
assert.ok(h5rs.includes("api/thumb/") && h5rs.includes("api/item-image/") && h5rs.includes("api/item/color"), "H5 接口应有单品缩略图 / 大图 / 调主色");
assert.ok(h5rs.includes("api/model/select") && h5rs.includes("api/model/upload") && h5rs.includes("api/model/remove") && h5rs.includes("api/favorite/add") && h5rs.includes("api/favorite/pin") && h5rs.includes("api/favorite/remove"), "H5 接口应有模特切换 / 上传 / 删除 / 我的喜欢");
// 选色立即改色图片 + 试穿用新颜色 + 模特删除 + 手机点喜欢用后端 key + 自动搭配参考季节
assert.ok(rs.includes("pub fn recolor_garment") && rs.includes("pub fn set_item_color_in") && rs.includes("RECOLORED_REL") && rs.includes("recolored_image_bytes"), "Rust 应实现衣服选色立即改色图片（recolored/ 覆盖图）");
assert.ok(rs.includes("fn garment_mask") && rs.includes("fn flood_foreground_mask") && rs.includes("is_light_neutral_pixel"), "改色应只染衣物前景、保留背景与浅色细节");
assert.ok(rs.includes("pub fn model_remove_in") && main.includes('invoke("wardrobe_model_remove"') && main.includes('data-wd-act="deleteModel"'), "桌面应支持删除模特");
assert.ok(h5js.includes("removeModel") && h5js.includes("model/remove") && h5js.includes('data-act="removeModel"'), "手机 H5 应支持删除模特");
assert.ok(h5js.includes("tryonServerKey") && h5js.includes("res.key") && h5js.includes("tryonServerKeys"), "手机 H5 点喜欢应使用后端 tryon key（res.key）而不是本地缓存键");
assert.ok(h5js.includes("setItemColor") && h5js.includes("res.recolored") && main.includes("res.recolored"), "两端改色后应提示已改色并刷新图片 / 试穿");
assert.ok(rs.includes("童颜巨乳") && rs.includes("丸子头") && rs.includes("白幼瘦"), "女模特默认形象描述应为 童颜巨乳 / 丸子头 / 白幼瘦");
assert.ok(read("src/wardrobe.js").includes("export function currentSeasonBucket") && read("src/wardrobe.js").includes("seasonFit"), "自动搭配应参考当前季节（currentSeasonBucket / seasonFit）");
for (const c of ["wardrobe_model_upload", "wardrobe_model_select", "wardrobe_model_remove", "wardrobe_item_thumb", "wardrobe_set_item_color", "wardrobe_favorite_add", "wardrobe_favorite_pin", "wardrobe_favorite_remove"]) {
  assert.ok(smoke.includes(`case "${c}":`), `冒烟缺少 ${c} 桩`);
}
assert.ok(css.includes(".wd-season-block") && css.includes(".wd-color-pick") && css.includes(".wd-lightbox") && css.includes(".wd-model-list"), "桌面样式缺少季节分组 / 调主色 / 放大 / 模特库");
assert.ok(h5css.includes(".closet-layout") && h5css.includes(".stage-fav") && h5css.includes(".likes-grid") && h5css.includes(".lightbox") && h5css.includes(".model-list"), "H5 样式缺少分类侧栏 / 爱心 / 我的喜欢 / 放大 / 模特库");

// 冒烟：桩 + 全流程断言
for (const c of [
  "wardrobe_state", "wardrobe_import_photo", "wardrobe_item_png", "wardrobe_update_item", "wardrobe_remove_item",
  "wardrobe_save_profile", "wardrobe_record_outfit", "wardrobe_model_generate", "wardrobe_model_png", "wardrobe_tryon",
]) {
  assert.ok(smoke.includes(`case "${c}":`), `冒烟缺少 ${c} 桩`);
}
assert.ok(smoke.includes("#toolboxWardrobe") && smoke.includes('"13 个工具"'), "冒烟应覆盖懒人电子衣柜入口与 13 个工具");
assert.ok(smoke.includes("专属模特已就绪") && smoke.includes("AI 试穿中") && smoke.includes("正在拆解衣物照片"), "冒烟应校验专属模特 / AI 试穿 / 拆解后台浮窗任务");

// ---------- 懒人化妆（系统默认化妆品 / 一键换色 / 妆造 / 归档为衣柜模特）+ 手机选择页 ----------
assert.ok(MAKEUP_SHAPES.length >= 15, "化妆品插画应覆盖常见品类形状");
assert.equal(MAKEUP_ART_VERSION, 2, "化妆品立绘应为写实包装第 2 版（渐变 / 高光 / 标签）");
const lipSvg = makeupSvg("lipstick", "#d24a5d", 48);
assert.ok(lipSvg.startsWith("<svg") && lipSvg.includes("#d24a5d") && lipSvg.includes('width="48"'), "口红插画应按所选颜色填色");
assert.ok(lipSvg.includes("mk-art-v2") && lipSvg.includes("<linearGradient") && lipSvg.includes("<radialGradient") && lipSvg.includes("viewBox=\"0 0 120 140\""), "化妆品立绘应是写实包装（渐变 / 高光 / 标签），不再是 emoji 线条风");
assert.ok(!/stroke="#241f2c" stroke-width="4"/.test(lipSvg), "写实立绘不应再使用粗黑卡通描边");
for (const sh of MAKEUP_SHAPES) {
  const svg = makeupSvg(sh, "#d24a5d", 60);
  assert.ok(svg.includes("mk-art-v2") && svg.includes("<defs>") && svg.includes("</svg>"), `形状 ${sh} 应有写实渐变立绘`);
  assert.ok(!svg.includes("undefined") && !svg.includes("NaN"), `形状 ${sh} 的 SVG 应完整合法`);
}
const two = makeupSvg("lipstick", "#d24a5d", 48) + makeupSvg("lipstick", "#d24a5d", 48);
const ids = [...two.matchAll(/id="(m\d+t[a-z0-9]*)"/g)].map((m) => m[1]);
assert.equal(new Set(ids).size, ids.length, "同页多个 SVG 的渐变 id 必须唯一（避免 defs 冲突）");
assert.ok(makeupSvg("bottle", "not-a-color").includes("#c23b2c"), "非法颜色回退默认色");
assert.ok(makeupSvg("unknown-shape", "#123456").includes("#123456"), "未知形状也要有兜底插画");
// ---- 画笔上妆纯逻辑（桌面 + H5 共用）：上半身裁切 / 笔刷预设 / 指针映射 ----
assert.equal(PREVIEW_ASPECT, 1.5);
const crop23 = upperCropForSize(1024, 1536);
assert.ok(Math.abs(crop23.h - 0.4444) < 0.001 && crop23.x === 0 && crop23.y === 0 && crop23.w === 1, "2:3 全身照上半身预览取顶部约 4/9（头顶到腰腹）");
const crop34 = upperCropForSize(768, 1024);
assert.ok(Math.abs(crop34.h - 0.5) < 0.001, "3:4 照片按 3:2 画幅自动取顶部一半，不拉伸");
assert.deepEqual(upperCropForSize(0, 0), UPPER_CROP, "非法尺寸回退默认裁切");
const mp = mapPointerToImage(0.5 * 300, 0.5 * 200, { left: 0, top: 0, width: 300, height: 200 }, crop23);
assert.ok(Math.abs(mp[0] - 0.5) < 1e-9 && Math.abs(mp[1] - 0.5 * crop23.h) < 1e-9, "指针映射到原图归一化坐标（y 落在顶部裁切区）");
assert.deepEqual(clampStrokePoint(2, -1), [1, 0], "笔画坐标夹到 0~1");
assert.equal(normalizeHex("#ABC"), "#aabbcc");
assert.equal(normalizeHex("nope"), null);
assert.deepEqual(hexToRgb("#d24a5d"), [210, 74, 93]);
const lip = { id: "mk-lipstick", name: "口红", category: "lips", shape: "lipstick", colorHex: "#c23b2c" };
const blush = { id: "mk-blush", name: "腮红", category: "blush", shape: "compact", colorHex: "#e8908c" };
const liner = { id: "mk-eyeliner-liquid", name: "眼线液", category: "eyes", shape: "liner", colorHex: "#1f1c24" };
const hi = { id: "mk-highlighter", name: "高光", category: "contour", shape: "compact", colorHex: "#f1d9a8" };
const micellar = { id: "mk-micellar", name: "卸妆水", category: "tools", shape: "bottle", colorHex: "#e6f1f5" };
const brushTool = { id: "mk-brush", name: "化妆刷", category: "tools", shape: "brush", colorHex: "#8a5a3c" };
const pLip = brushPresetFor(lip);
assert.equal(pLip.blend, "multiply");
assert.ok(pLip.size > 0.02 && pLip.size < 0.04 && pLip.opacity > 0.5 && pLip.soft < 0.5, "口红：小号柔边 multiply");
assert.ok(brushPresetFor(blush).soft === 1 && brushPresetFor(blush).size > pLip.size * 2, "腮红：超大柔边");
assert.ok(brushPresetFor(liner).size < 0.01 && brushPresetFor(liner).soft < 0.1 && brushPresetFor(liner).opacity > 0.8, "眼线液：细硬边高显色");
assert.equal(brushPresetFor(hi).blend, "screen", "高光用提亮混合（screen）");
assert.equal(brushPresetFor(micellar).erase, true, "卸妆水当橡皮擦");
assert.equal(isEraserItem(micellar), true);
assert.equal(canBrushItem(micellar), true, "卸妆用品可当橡皮擦");
assert.equal(canBrushItem(brushTool), false, "化妆刷是工具不能上色");
assert.equal(canBrushItem(lip), true);
const big = brushPresetFor(lip, 2, 0.5);
assert.ok(Math.abs(big.size - pLip.size * 2) < 1e-9 && Math.abs(big.opacity - pLip.opacity * 0.5) < 1e-9, "大小 / 浓淡倍率生效");
assert.ok(brushPresetFor(lip, 99, 999).size <= 0.25 && brushPresetFor(lip, 99, 999).opacity <= 1, "倍率夹到合法范围");
const stLip = newStroke(lip, "#D24A5D", 1, 1);
assert.equal(stLip.itemId, "mk-lipstick");
assert.equal(stLip.color, "#d24a5d");
assert.deepEqual(stLip.points, []);
assert.equal(stLip.erase, undefined);
assert.equal(newStroke(micellar, "#e6f1f5").erase, true);
assert.deepEqual(countStrokes([stLip, newStroke(micellar, "#e6f1f5")]), { total: 2, erase: 1 });
assert.ok(ERASER_IDS.includes("mk-cotton-pad") && ERASER_IDS.includes("mk-cleansing-oil"));
const mkRs = read("src-tauri/src/makeup.rs");
assert.ok(mkRs.includes("pub const CATALOG") && mkRs.includes("粉底液") && mkRs.includes("口红") && mkRs.includes("眼影盘") && mkRs.includes("卸妆水") && mkRs.includes("CATALOG.len()"), "Rust 应有系统默认化妆品目录（口红 / 粉底液 / 眼影等）");
assert.ok(mkRs.includes("pub fn set_color_in") && mkRs.includes("pub fn set_selected_in") && mkRs.includes("pub fn generate_in") && mkRs.includes("pub fn archive_in") && mkRs.includes("pub fn look_png_in"), "Rust 应有懒人化妆换色 / 选品 / 生成 / 归档 / 读图");
assert.ok(mkRs.includes("pub struct MakeupPainting") && mkRs.includes("pub fn sanitize_strokes") && mkRs.includes("pub fn set_painting_in") && mkRs.includes("pub fn save_painting_in"), "Rust 应支持画笔笔画持久化 + 手绘妆造保存 / 归档");
assert.ok(mkRs.includes("\"erase\"") && mkRs.includes("手绘妆造") && mkRs.includes("png_dims"), "Rust 手绘保存应保留橡皮擦标记并校验 PNG 头");
assert.ok(mkRs.includes("只给模特化妆") && mkRs.includes("不要改衣服") && mkRs.includes("妆造"), "妆容提示词应只改妆容、保留人物 / 服装 / 背景");
assert.ok(rs.includes("pub fn makeup_generate_image") && rs.includes("pub fn ensure_model_for_makeup") && rs.includes("pub fn model_import_png_in"), "衣柜应提供化妆图生图 / 确保模特 / 归档为衣柜模特的入口");
for (const cmd of ["makeup_state", "makeup_set_color", "makeup_set_selected", "makeup_generate", "makeup_look_png", "makeup_archive", "makeup_set_painting", "makeup_save_painting"]) {
  assert.ok(commands.includes(`pub async fn ${cmd}(`), `commands.rs 缺少 ${cmd}`);
  assert.ok(lib.includes(`commands::${cmd},`), `lib.rs 未注册 ${cmd}`);
  assert.ok(smoke.includes(`case "${cmd}":`), `冒烟缺少 ${cmd} 桩`);
  assert.ok(main.includes(`invoke("${cmd}"`), `桌面应调用 ${cmd}`);
}
assert.ok(main.includes('id="toolboxMakeup"') && main.includes('S.toolPage === "makeup"') && main.includes("mountMakeupPage"), "工具箱应有懒人化妆入口与页面路由");
assert.ok(main.includes("makeupSvg") && main.includes("13 个工具"), "桌面化妆页复用 SVG 插画，工具库 13 个入口");
assert.ok(main.includes("mu-canvas") && main.includes("makeup-brush.js") && main.includes("renderMakeupCanvas") && main.includes("pointerdown") && main.includes("放大看全身"), "懒人化妆默认只显示上半身画布（3:2）+ 画笔实时上妆、放大看全身");
assert.ok(/aspect-ratio:\s*3\s*\/\s*2/.test(CSS_TEST) && CSS_TEST.includes(".mu-canvas") && CSS_TEST.includes("touch-action: none"), "上半身预览画幅 3:2 + 画布可拖动上妆（touch-action:none）");
assert.ok(main.includes("makeup_archive") && main.includes("makeup_save_painting") && main.includes("归档为衣柜模特") && main.includes("保存手绘妆造"), "桌面应支持手绘妆造保存 + 带妆造归档为衣柜模特");
assert.ok(h5rs.includes("api/makeup/state") && h5rs.includes("api/makeup/color") && h5rs.includes("api/makeup/select") && h5rs.includes("api/makeup/generate") && h5rs.includes("api/makeup/archive") && h5rs.includes("api/makeup/look/"), "H5 应有懒人化妆接口");
assert.ok(h5rs.includes("api/makeup/painting") && h5rs.includes("api/makeup/save_painting") && h5rs.includes("makeup-brush.js"), "H5 应有画笔笔画 / 手绘妆造保存接口并内嵌画笔模块");
assert.ok(h5rs.includes("makeup-art.js") && h5js.includes('from "./makeup-art.js"') && h5js.includes("makeupSvg"), "H5 复用化妆品 SVG 插画模块");
assert.ok(h5js.includes('from "./makeup-brush.js"') && h5js.includes("mu-canvas") && h5js.includes("saveMakeupPainting") && h5js.includes("compositeMakeupImage"), "H5 复用桌面画笔上妆逻辑（上半身画布 + 手指涂抹 + 保存手绘妆造）");
assert.ok(h5html.includes('id="homeScreen"') && h5html.includes('data-home="makeup"') && h5html.includes('data-home="wardrobe"') && h5js.includes("chooseMode(\"home\")"), "手机 H5 默认进入选择页（妆造 / 换装）");
assert.ok(h5html.includes('id="makeupApp"') && h5js.includes("renderMakeupPane") && h5js.includes("generateMakeup") && h5js.includes("archiveMakeup"), "手机 H5 应有懒人化妆页面（生成妆造 / 归档）");
assert.ok(h5js.includes("mu-stage") && h5css.includes(".mu-canvas") && h5css.includes("aspect-ratio: 3 / 2") && h5css.includes("touch-action: none"), "手机 H5 妆造默认只显示上半身画布（3:2）+ 手指画笔上妆");
assert.ok(css.includes(".mu-grid") && css.includes(".mu-stage") && css.includes(".mu-card"), "桌面缺少懒人化妆样式");

// ---------- 古风套装（汉服朝代套装库）：整套选择，不单独搭配 ----------
{
  const hfState = normalizeWardrobeState({
    hanfu: {
      note: "古风套装",
      dynasties: [{ slug: "01-汉制", title: "汉制（秦汉深衣）", reps: "曲裾深衣" }],
      sets: [{
        id: "han1", dynasty: "01-汉制", dynastyTitle: "汉制（秦汉深衣）", title: "粉灰马王堆曲裾", source: "ftxia", cover: "covers/han1.jpg",
        parts: [{ slot: "发型", name: "秦汉双环髻发包", file: "parts/han-hair.jpg" }, { slot: "鞋", name: "白粉绣花翘头履", file: "parts/han-shoes.jpg" }],
      }],
    },
  });
  assert.equal(hfState.hanfu.sets.length, 1, "状态归一应保留古风套装");
  assert.equal(hfState.hanfu.dynasties[0].slug, "01-汉制");
  assert.equal(hfState.hanfu.sets[0].parts[0].slot, "发型");
  assert.equal(normalizeWardrobeState({}).hanfu.sets.length, 0, "没有古风套装时为空数组");
  assert.equal(hanfuTryonKey(3, "han1"), "h3:han1", "古风套装试穿缓存键：模特版本 + 套装 id");
}
const hanfuRs = read("src-tauri/src/wardrobe_hanfu.rs");
const hfAssets = read("src-tauri/src/wardrobe_hanfu_assets.rs");
const hfManifest = JSON.parse(read("src-tauri/resources/wardrobe-hanfu/manifest.json"));
assert.equal(hfManifest.sets.length, 17, "古风套装应有 17 套");
assert.equal(hfManifest.dynasties.length, 6, "古风套装应有 6 个朝代分组");
assert.ok(hfManifest.sets.some((s) => s.id === "han1" && /曲裾/.test(s.title)) && hfManifest.sets.some((s) => s.id === "qing2"), "套装清单应含汉制 / 清制");
assert.ok(hfManifest.sets.every((s) => s.cover && s.parts.length >= 2 && s.parts.every((p) => p.file)), "每套应有封面 + 配套件");
assert.ok(hfAssets.includes('"covers/han1.jpg"') && hfAssets.includes('include_bytes!("../resources/wardrobe-hanfu/covers/han1.jpg")'), "古风套装封面应内嵌进 Rust 字节表");
assert.ok(hfAssets.includes('"parts/qing-hair.jpg"') && !hfAssets.includes("qing-headdress.jpg"), "清制旗头同一张图应去重（不重复打包）");
assert.ok(hanfuRs.includes("pub fn tryon_prompt") && hanfuRs.includes("整套换装") && hanfuRs.includes("不要只穿其中一件"), "古风套装试穿提示词应强调整套换装");
assert.ok(hanfuRs.includes("unique_parts") && hanfuRs.includes("is_known_asset"), "古风套装配套件去重 + 素材白名单");
assert.ok(rs.includes("pub fn hanfu_tryon_in") && rs.includes('"hanfu": crate::wardrobe_hanfu::manifest_json()'), "wardrobe 状态应带古风套装 + 整套试穿");
assert.ok(lib.includes("mod wardrobe_hanfu;") && lib.includes("commands::wardrobe_hanfu_tryon,") && lib.includes("commands::wardrobe_hanfu_asset,"), "lib.rs 应注册古风套装模块与命令");
for (const cmd of ["wardrobe_hanfu_asset", "wardrobe_hanfu_tryon"]) {
  assert.ok(commands.includes(`pub async fn ${cmd}(`), `commands.rs 缺少 ${cmd}`);
  assert.ok(main.includes(`invoke("${cmd}"`), `桌面应调用 ${cmd}`);
}
assert.ok(main.includes('data-tab="hanfu"') && main.includes("古风套装"), "桌面我的衣柜应有「古风套装」tab");
assert.ok(main.includes("wardrobeSelectHanfu") && main.includes("wdRunHanfuTryon") && main.includes("整套试穿"), "桌面应支持整套选择试穿（不单独搭配）");
assert.ok(main.includes("st.hanfuSetId = \"\"") && main.includes("st.selected = Object.assign({}, EMPTY_SELECTION);"), "选古风套装应清空单品选择（不单独搭配）");
assert.ok(css.includes(".wd-hanfu-card") && css.includes(".wd-hanfu-parts"), "桌面缺少古风套装样式");
assert.ok(h5rs.includes("api/hanfu/tryon") && h5rs.includes("api/hanfu/") && h5rs.includes("wardrobe_hanfu::asset_bytes"), "H5 应有古风套装素材 / 整套试穿接口");
assert.ok(h5js.includes("hanfuSelect") && h5js.includes("runHanfuTryon") && h5js.includes("古风套装") && h5js.includes('data-tab="hanfu"'), "H5 应有古风套装 tab / 整套试穿");
assert.ok(h5js.includes("S.hanfuSetId = \"\"") && h5js.includes("hanfuSetCard"), "H5 选套装 / 单品互斥 + 套装卡片");
assert.ok(h5css.includes(".hanfu-card") && h5css.includes(".hanfu-parts"), "H5 缺少古风套装样式");

console.log("wardrobe tests passed");
