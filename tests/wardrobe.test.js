// 懒人电子衣柜 · 纯逻辑测试（node tests/wardrobe.test.js）
// 覆盖：分类 / 槽位 / 状态归一 / 搜索过滤 / 单人台选衣与换装互斥 / 自动搭配（颜色 + 偏好 + 反馈 + 身材）/
// 超现实拼贴立体模特落位计算 / 源码守卫（工具页、命令注册、冒烟、零生图即时上身）。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  WD_CATEGORIES, WD_SLOTS, EMPTY_SELECTION,
  categoryLabel, slotLabel, colorHex, colorFamily,
  normalizeItem, normalizeProfile, normalizeWardrobeState,
  filterItems, slotForItem, toggleSelection, resolveSelected,
  outfitTitleFromSelection, outfitRecordFromSelection,
  autoMatchOutfit, nextSeed, profileFromForm, profileSummary,
  feedbackStats, itemSubtitle,
} from "../src/wardrobe.js";
import { WARDROBE_ART, SLOT_BOXES, placementFor, drawWardrobeArt, WARDROBE_ART_META } from "../src/wardrobe-art.js";

const root = new URL("../", import.meta.url);
const read = (p) => readFileSync(new URL(p, root), "utf8");

// ---------- 1) 分类 / 槽位 / 颜色 ----------
assert.equal(WD_CATEGORIES.length, 9);
assert.ok(WD_CATEGORIES.some((c) => c.id === "top" && c.label === "上衣"));
assert.equal(categoryLabel("top"), "上衣");
assert.equal(categoryLabel("outerwear"), "外套");
assert.equal(categoryLabel("pants"), "裤子");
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
});
assert.equal(state.items.length, 2);
assert.deepEqual(state.stats.byCategory, { top: 1, pants: 1 });
assert.equal(state.vision.available, true);
assert.equal(state.outfits.length, 1);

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

// ---------- 7) 超现实拼贴立体模特：画布尺寸 / 槽位落位 / 非空白绘制入口 ----------
assert.deepEqual(WARDROBE_ART, { w: 720, h: 920 });
assert.equal(WARDROBE_ART_META.name, "surreal-collage-mannequin");
for (const key of ["upper", "dress", "outer", "pants", "skirt", "shoes", "bag", "accNeck", "accWrist", "accEar", "accDefault"]) {
  assert.ok(SLOT_BOXES[key], `缺少衣物落位盒 ${key}`);
}
assert.equal(typeof drawWardrobeArt, "function");
const put = placementFor({ category: "top", name: "上衣" }, "upper", 400, 300);
assert.ok(Math.abs(put.w - 384) < 0.001 && Math.abs(put.h - 288) < 0.001, "上衣按 contain 落位");
assert.ok(Math.abs(put.w / put.h - 400 / 300) < 0.01, "落位应保持原图比例");
assert.ok(put.x >= 0 && put.x + put.w <= WARDROBE_ART.w && put.y >= 0 && put.y + put.h <= WARDROBE_ART.h);
const putShoes = placementFor({ category: "shoes", name: "短靴" }, "shoes", 220, 220);
assert.ok(putShoes.y + putShoes.h <= 920 && putShoes.y > 600, "鞋子落位在脚部");
const putNeck = placementFor({ category: "accessory", name: "银色细链项链" }, "accessory", 160, 80);
const putWrist = placementFor({ category: "accessory", name: "银色串珠手链" }, "accessory", 160, 80);
assert.ok(putNeck.y < putWrist.y, "项链落在颈部、手链落在腕部");
const putDress = placementFor({ category: "dress", name: "网纱连衣裙" }, "upper", 300, 500);
assert.ok(putDress.y + putDress.h <= 920 && putDress.h > 400, "连衣裙落位覆盖上身到腿部");

// ---------- 8) 源码守卫：工具页 / 路由 / 命令 / 后台浮窗 / 冒烟 / 零生图即时上身 ----------
const main = read("src/main.js");
const css = read("src/styles.css");
const smoke = read("scripts/ui_smoke.py");
const commands = read("src-tauri/src/commands.rs");
const lib = read("src-tauri/src/lib.rs");
const rs = read("src-tauri/src/wardrobe.rs");

assert.ok(main.includes('id="toolboxWardrobe"') && main.includes("懒人电子衣柜"), "工具箱缺少懒人电子衣柜卡片");
assert.ok(main.includes("12 个工具"), "侧栏应显示 12 个工具");
assert.ok(main.includes('S.toolPage === "wardrobe"') && main.includes("mountWardrobePage"), "缺少懒人电子衣柜路由 / 页面");
assert.ok(main.includes('id="wdPage"') && main.includes('id="wdCanvas"') && main.includes('id="wdWork"'), "缺少电子衣柜页面结构");
const wdMount = main.slice(main.indexOf("function mountWardrobePage"), main.indexOf("function toolboxPageHtml"));
assert.ok(wdMount.includes("vt-tip-label") && wdMount.includes("使用方式"), "电子衣柜页头应有「使用方式」提示");
assert.ok(wdMount.includes("超现实") && wdMount.includes("即时上身 · 不生图"), "页面应写明超现实拼贴 + 即时上身不生图");
for (const cmd of ["wardrobe_state", "wardrobe_import_photo", "wardrobe_item_png", "wardrobe_update_item", "wardrobe_remove_item", "wardrobe_save_profile", "wardrobe_record_outfit"]) {
  assert.ok(main.includes(`invoke("${cmd}"`), `前端应调用 ${cmd}`);
  assert.ok(commands.includes(`pub async fn ${cmd}(`), `commands.rs 缺少 ${cmd}`);
  assert.ok(lib.includes(`commands::${cmd},`), `lib.rs 未注册 ${cmd}`);
}
// 即时上身：点选即本地 Canvas 拼贴重绘；试衣路径里不得调用任何生图 / 融合命令
const wdBlock = main.slice(main.indexOf("function wardrobeUiState()"), main.indexOf("function toolboxPageHtml"));
assert.ok(!/doubao|hunyuan|generate_image|asset_library_|image_gen|localImage/i.test(wdBlock), "试衣间必须本地拼贴即时上身，不得调用生图 / 融合模型");
assert.ok(wdBlock.includes("drawWardrobeArt(") && wdBlock.includes("wdPrefetchImages"), "应走本地 Canvas 绘制与单品图预取");
assert.ok(main.includes("tool:wd:import") && main.includes("正在拆解衣物照片"), "后台浮窗缺少电子衣柜拆解任务");
assert.ok(css.includes(".wd-grid") && css.includes(".wd-card") && css.includes(".wd-stage") && css.includes("#wdComposePane"), "styles.css 缺少电子衣柜样式 / 可滚动搭配面板");
assert.ok(/\.ic-settings-body\[hidden\]\s*\{[^}]*display:\s*none/.test(css), "工具设置默认收起应有隐藏样式");
// 后端：本机视觉拆解 + 抠图 + 分类 + 归档 + 不删原图
assert.ok(rs.includes("VISION_PROMPT") && rs.includes("bbox") && rs.includes("category"), "Rust 应包含视觉拆解提示词与 bbox / 分类");
assert.ok(rs.includes("fn is_local_gateway") && rs.includes("pub fn vision_available"), "视觉拆解只应走本机网关");
assert.ok(rs.includes("pub fn wardrobe_cutout") && rs.includes("keep_main_components") && rs.includes("content_band"), "Rust 应包含抠图 / 去掉截图黑边 / 保留主体连通域");
assert.ok(rs.includes("pub fn import_photo_in") && rs.includes("sources") && rs.includes("trash"), "原图副本归档 sources/，移出到 trash/ 不删原图");
assert.ok(rs.includes("pub fn auto") || rs.includes("heuristic_bbox"), "视觉模型不可用时应回退本地裁切");
// 冒烟：桩 + 全流程断言
for (const c of ["wardrobe_state", "wardrobe_import_photo", "wardrobe_item_png", "wardrobe_update_item", "wardrobe_remove_item", "wardrobe_save_profile", "wardrobe_record_outfit"]) {
  assert.ok(smoke.includes(`case "${c}":`), `冒烟缺少 ${c} 桩`);
}
assert.ok(smoke.includes("#toolboxWardrobe") && smoke.includes('"12 个工具"'), "冒烟应覆盖懒人电子衣柜入口与 12 个工具");
assert.ok(smoke.includes("超现实拼贴立体模特") && smoke.includes("正在拆解衣物照片"), "冒烟应校验拼贴立体模特与后台浮窗拆解任务");

console.log("wardrobe tests passed");
