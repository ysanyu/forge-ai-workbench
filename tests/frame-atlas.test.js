// 工具库 · 画风志 Frame Atlas + 预制 Forge 风格样图 + 预设图鉴弹窗回归（node tests/frame-atlas.test.js）。
// 覆盖：32 种画风数据完整性 / 参考图文件存在 / 归一与筛选 / 提示词分组 / 用法说明 / 预制样图 / 源码守卫。
import { existsSync, readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  ART_STYLE_SOURCE_TABS,
  FORGE_PRESET_SAMPLES,
  FRAME_ATLAS_CATEGORIES,
  FRAME_ATLAS_SOURCE,
  FRAME_ATLAS_STYLES,
  FRAME_ATLAS_VOLS,
  artStyleSummary,
  atlasPromptTabs,
  atlasUsageSteps,
  buildArtStyleCards,
  filterArtStyleCards,
  normalizeAtlasStyle,
  normalizePresetCard,
  presetPickerCard,
  presetSampleFor,
  presetsForPicker,
  ATLAS_STYLE_PREFIX,
  artStylePickerCards,
  atlasPickerCard,
  atlasStylePromptText,
  findAtlasCard,
} from "../src/frame-atlas.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");
const entryImport = readFileSync(new URL("tests/entry-import.test.js", root), "utf8");
const designPresets = JSON.parse(readFileSync(new URL("src/design-presets.json", root), "utf8")).presets;
const atlasModule = readFileSync(new URL("src/frame-atlas.js", root), "utf8");

// 1) Frame Atlas 数据完整性：两辑 32 种画风 / 33 张参考图 / 33 段画面复现 / 32 条视频动态 / 19 条负面词
assert.equal(FRAME_ATLAS_SOURCE.repo, "https://github.com/lhlGitHub/frame-atlas");
assert.equal(FRAME_ATLAS_SOURCE.author, "Hailey");
assert.equal(FRAME_ATLAS_STYLES.length, 32, "应内置 32 种画风");
assert.deepEqual(FRAME_ATLAS_CATEGORIES, ["绘画插画", "手工定格", "奇幻影像", "二维动画", "风格化 3D", "混合媒介"]);
assert.deepEqual(FRAME_ATLAS_VOLS.map((v) => v.key), ["1", "2"]);
assert.deepEqual(ART_STYLE_SOURCE_TABS.map((t) => t.key), ["all", "forge", "atlas"]);
const atlasCards = buildArtStyleCards({ presets: [] });
const sum = artStyleSummary(atlasCards);
assert.equal(sum.atlas, 32);
assert.equal(sum.vol1, 13, "第一辑 13 种画风");
assert.equal(sum.vol2, 19, "第二辑 19 种画风");
assert.equal(sum.images, 33, "33 张参考图");
assert.equal(sum.prompts, 116, "32 通用风格词 + 33 画面复现 + 32 动态 + 19 负面 = 116 组提示词");
assert.equal(atlasCards.reduce((n, c) => n + c.scenes.length, 0), 33);
assert.equal(atlasCards.filter((c) => c.video).length, 32);
assert.equal(atlasCards.filter((c) => c.negative).length, 19);
assert.equal(atlasCards.filter((c) => c.recent).length, 5, "第二辑新增 5 种");
!function checkCatAll() {
  for (const c of FRAME_ATLAS_CATEGORIES) assert.ok(atlasCards.some((x) => x.category === c), `缺少媒介分类 ${c}`);
}();
const style202 = atlasCards.find((c) => c.id === "202");
assert.equal(style202.images.length, 2, "202 应有两张参考图");
assert.equal(style202.scenes.length, 2, "202 两张图各对应一段画面复现");
const style219 = atlasCards.find((c) => c.id === "219");
assert.equal(style219.caption, "星月女巫 · 肩头的猫");
assert.equal(style219.recent, true);

// 参考图（缩略 + 大图）与预制样图文件必须都在 public/frame-atlas 里
for (const c of atlasCards) {
  for (const im of c.images) {
    for (const rel of [im.thumb, im.full]) {
      assert.ok(rel.startsWith("/frame-atlas/atlas/"), `画风图片路径应在 /frame-atlas/atlas/: ${rel}`);
      assert.ok(existsSync(new URL("public" + rel, root)), `缺少画风参考图文件 public${rel}`);
    }
  }
}
assert.equal(Object.keys(FORGE_PRESET_SAMPLES).length, 13, "13 个已有美术风格预设都应有参考样图");
for (const p of designPresets) {
  const s = presetSampleFor(p.id);
  assert.ok(s && s.thumb.includes(`/frame-atlas/presets/${p.id}-sm.webp`) && s.full.includes(`/frame-atlas/presets/${p.id}.webp`), `预制预设缺少样图映射: ${p.id}`);
  assert.ok(existsSync(new URL("public" + s.thumb, root)), `缺少预制样图 public${s.thumb}`);
  assert.ok(existsSync(new URL("public" + s.full, root)), `缺少预制样图 public${s.full}`);
}
assert.equal(presetSampleFor("__missing__"), null);

// 2) 归一化：画风与 Forge 预设同构，kind 区分
const norm = normalizeAtlasStyle(FRAME_ATLAS_STYLES[0]);
assert.equal(norm.kind, "atlas");
assert.equal(norm.vol, "1");
assert.equal(norm.key, "atlas:101");
const presetCard = normalizePresetCard(designPresets.find((p) => p.id === "cuphead-rubberhose"));
assert.equal(presetCard.kind, "preset");
assert.equal(presetCard.key, "preset:cuphead-rubberhose");
assert.equal(presetCard.source, "forge");
assert.equal(presetCard.category, "游戏美术风格");
assert.equal(presetCard.images.length, 1);
assert.ok(presetCard.colors.includes("#C82834"));
assert.equal(presetCard.keys[0], "茶杯红");
assert.ok(presetCard.style.includes("【风格配方"));
assert.ok(presetCard.note.includes("1930s"));
const designCard = normalizePresetCard(designPresets.find((p) => p.id === "editorial"));
assert.equal(designCard.category, "设计规范");
assert.ok(designCard.colors.includes("#1f5eff"));
assert.equal(designCard.images.length, 1, "设计规范预设也有参考样图");
const customCard = normalizePresetCard({ id: "custom-foo", name: "我的预设", description: "自定义说明", prompt: "主色 #000", custom: true });
assert.equal(customCard.images.length, 0, "自定义预设没有样图不报错");
assert.equal(customCard.category, "设计规范");

// 3) 卡片合并 / 筛选：全部 = Frame Atlas + 预制；预制与 Frame Atlas 分包严格区分
const all = buildArtStyleCards({ presets: designPresets });
const allSum = artStyleSummary(all);
assert.equal(allSum.total, 45);
assert.equal(allSum.atlas, 32);
assert.equal(allSum.presets, 13);
assert.equal(filterArtStyleCards(all, { source: "forge" }).length, 13);
assert.equal(filterArtStyleCards(all, { source: "atlas" }).length, 32);
assert.equal(filterArtStyleCards(all, { source: "atlas", vol: "1" }).length, 13);
assert.equal(filterArtStyleCards(all, { source: "atlas", vol: "2" }).length, 19);
assert.equal(filterArtStyleCards(all, { source: "forge", vol: "1" }).length, 0, "预制不按辑数筛选");
assert.equal(filterArtStyleCards(all, { source: "atlas", category: "手工定格" }).length, 4);
assert.equal(filterArtStyleCards(all, { source: "forge", category: "手工定格" }).length, 0, "预制不按媒介筛选");
assert.equal(filterArtStyleCards(all, { source: "all", category: "风格化 3D" }).length, 5);
const water = filterArtStyleCards(all, { source: "atlas", query: "水粉" });
assert.ok(water.some((c) => c.id === "101") && water.some((c) => c.id === "210") && water.some((c) => c.id === "217"));
assert.ok(filterArtStyleCards(all, { source: "forge", query: "茶杯头" }).some((c) => c.presetId === "cuphead-rubberhose"));
assert.equal(filterArtStyleCards(all, { source: "atlas", query: "剪纸" }).some((c) => c.id === "111"), true);
assert.equal(filterArtStyleCards(all, { source: "atlas", query: "不存在的关键词xyz" }).length, 0);

// 4) 提示词分组：通用风格词 / 画面复现 / 动态建议 / 负面提示词；双图按 frame 对应
const tabs101 = atlasPromptTabs(atlasCards.find((c) => c.id === "101"), 0);
assert.deepEqual(tabs101.map((t) => t.label), ["通用风格词", "画面复现", "动态建议"]);
assert.ok(tabs101[0].text.includes("现代欧洲独立艺术插画"));
assert.ok(tabs101[1].text.includes("风太大了"));
assert.ok(tabs101[2].text.includes("随风摆动"));
const tabs202a = atlasPromptTabs(style202, 0);
const tabs202b = atlasPromptTabs(style202, 1);
assert.deepEqual(tabs202a.map((t) => t.label), ["通用风格词", "画面复现 1", "画面复现 2", "视频动态", "负面提示词"]);
assert.ok(tabs202a[1].text.includes("手托脸看向左侧窗外"));
assert.ok(tabs202b[2].text.includes("黑发女巫"));
assert.ok(tabs202a[4].text.includes("塑料CG"));
const presetTabs = atlasPromptTabs(presetCard, 0);
assert.deepEqual(presetTabs.map((t) => t.label), ["风格配方提示词"]);
assert.ok(presetTabs[0].text.includes("【风格配方"));
assert.deepEqual(atlasPromptTabs(null), []);

// 5) 用法说明：Frame Atlas 三种玩法 + Forge；预制预设为 Forge 用法
const uAtlas = atlasUsageSteps(style202);
assert.deepEqual(uAtlas.slice(0, 3).map((s) => s.title), ["换题材", "研究原图", "做短片"]);
assert.ok(uAtlas[1].text.includes("两张参考图"));
const uPreset = atlasUsageSteps(presetCard);
assert.ok(uPreset.some((s) => s.title === "小游戏美术资产") && uPreset.some((s) => s.title === "直接复用提示词"));
assert.deepEqual(atlasUsageSteps(null), []);

// 6) 预设图鉴弹窗数据：按范围过滤 + 参考图 + 描述
const pickAsset = presetsForPicker(designPresets, "asset");
assert.equal(pickAsset.length, 13);
const pickDesign = presetsForPicker(designPresets, "design");
assert.equal(pickDesign.length, 3);
assert.ok(pickDesign.every((c) => c.category === "设计规范"));
const ppDesign = pickDesign.map(presetPickerCard);
assert.ok(ppDesign.every((c) => c.hasSample && c.thumb.includes("/frame-atlas/presets/") && c.description.length > 4 && !c.isGameArt));
const ppGame = presetsForPicker(designPresets, "asset").map(presetPickerCard).filter((c) => c.isGameArt);
assert.equal(ppGame.length, 10);
assert.ok(ppGame.every((c) => c.hasSample && c.description.length > 4));
const ppCustom = presetPickerCard(customCard);
assert.equal(ppCustom.hasSample, false);
assert.equal(ppCustom.description, "自定义说明");

// 7) 源码守卫：纯模块无顶层 import、入口导入顺序、工具箱卡片 / 路由 / 工具页 / 预设弹窗
assert.ok(!/^\s*import\s+/m.test(atlasModule), "frame-atlas.js 不应有顶层 import（纯逻辑模块）");
assert.ok(entryImport.includes('["frame-atlas", "src/frame-atlas.js"]'), "tests/entry-import.test.js 需同步 frame-atlas 模块");
assert.ok(main.includes('from "./frame-atlas.js"'), "main.js 未导入 frame-atlas.js");
assert.ok(main.includes('id="toolboxFrameAtlas"') && main.includes("画风志 Frame Atlas"), "工具箱缺少画风志卡片");
assert.ok(main.includes("13 个工具"), "工具库角标应显示 13 个工具");
assert.ok(main.includes('S.toolPage === "frame-atlas"'), "renderApp 缺少 frame-atlas 路由");
assert.ok(main.includes("function mountFrameAtlasPage(host)"), "缺少 mountFrameAtlasPage");
assert.ok(main.includes("function openFrameAtlasDetail(key)"), "缺少画风详情弹窗");
assert.ok(main.includes("function frameAtlasCardHtml(card)"), "缺少画风卡片");
assert.ok(main.includes('id="faSourceTabs"') && main.includes('id="faSearch"') && main.includes('id="faCat"') && main.includes('id="faVol"'), "画风志页缺少来源分类 / 搜索 / 筛选");
assert.ok(main.includes("fa-detail-img") && main.includes("fa-usage-list") && main.includes("fa-prompt-text") && main.includes("faCopyPrompt"), "详情应展示参考图 / 用法 / 提示词与复制");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
assert.ok(css.includes(".fa-grid") && css.includes("minmax(168px, 1fr)"), "画风卡片网格应与工具箱同密度（minmax(168px,1fr)）");
assert.ok(css.includes(".fa-card-desc") && css.includes("-webkit-line-clamp: 2"), "卡片应带描述且两行截断保证等高");
assert.ok(css.includes(".fa-detail-overlay") || css.includes(".fa-detail-modal"), "缺少画风详情弹窗样式");
assert.ok(css.includes(".fa-scroll") && css.includes("overflow-y: auto"), "画风志列表应有独立滚动区");
// 兴趣卡资产风格接入画风志 Frame Atlas（32 种画风）+ 预制 Forge 预设，不再只有预制预设图鉴
assert.equal(ATLAS_STYLE_PREFIX, "atlas:");
const a101 = findAtlasCard("atlas:101");
assert.ok(a101 && a101.name === "现代艺术水粉插画风" && a101.kind === "atlas", "atlas:101 应能解析到画风志画风");
assert.equal(findAtlasCard("101")?.id, a101.id, "裸 id 与 atlas: 前缀都支持");
assert.equal(findAtlasCard("101")?.name, "现代艺术水粉插画风");
assert.equal(findAtlasCard("cuphead-rubberhose"), null, "预制预设 id 不是画风志画风");
const p101 = atlasStylePromptText("atlas:101");
assert.ok(p101.includes("【画风志 Frame Atlas：现代艺术水粉插画风") && p101.includes("通用风格词：") && p101.includes("色彩倾向："), "画风志画风应拼出风格配方提示词: " + p101.slice(0, 120));
const negStyle = FRAME_ATLAS_STYLES.find((x) => x.negative);
assert.ok(negStyle && atlasStylePromptText(negStyle.id).includes("负面提示词（避免出现）"), "有负面词的画风提示词应带负面提示词");
assert.equal(atlasStylePromptText("cuphead-rubberhose"), "", "预制预设不走画风志提示词");
const apc = atlasPickerCard("101");
assert.equal(apc.id, "atlas:101");
assert.ok(apc.isAtlas && apc.source === "atlas" && apc.hasSample && apc.thumb.includes("/frame-atlas/atlas/101a-sm.webp"), "画风志弹窗卡片应带参考图");
assert.ok(apc.search.includes("水粉") && apc.description.length > 4, "画风志弹窗卡片应有描述与搜索文本");
const artPick = artStylePickerCards(designPresets);
assert.equal(artPick.filter((c) => c.isAtlas).length, 32, "兴趣卡风格图鉴应包含 32 种画风志画风");
assert.equal(artPick.filter((c) => !c.isAtlas).length, designPresets.length, "兴趣卡风格图鉴仍保留全部预制 Forge 预设");
assert.equal(artPick.find((c) => c.id === "atlas:101").isGameArt, false);
assert.ok(artPick.filter((c) => !c.isAtlas).every((c) => c.source === "preset" && c.search.length > 0), "预制卡片也应带来源与搜索文本");
// 所有 AI 美术风格预设选择器都带 data-preset-picker，点开图鉴弹窗（参考图 + 描述）
const reAl = new RegExp(`<select id="alPreset"[^>]*data-preset-picker="asset"`);
assert.ok(reAl.test(main), "alPreset 缺少 data-preset-picker=\"asset\"");
for (const id of ["icStyle", "icAssetStyle"]) {
  const re = new RegExp(`<select id="${id}"[^>]*data-preset-picker="art"`);
  assert.ok(re.test(main), `${id} 缺少 data-preset-picker="art"（预制 + 画风志图鉴）`);
}
assert.ok(main.includes("artStyleOptionsHtml") && main.includes("画风志 Frame Atlas（") && main.includes("ATLAS_STYLE_PREFIX"), "兴趣卡风格下拉应含画风志 optgroup");
assert.ok(main.includes("artStylePickerCards") && main.includes("pp-tabs") && main.includes("pp-search") && main.includes("ppNoMatch"), "图鉴弹窗应支持预制 + 画风志来源 tab 与搜索");
assert.ok(main.includes("assetStylePromptFor") && main.includes("atlasStylePromptText"), "选中画风志画风应解析出风格配方提示词");
for (const id of ["protoPresetSel", "uiPresetSel"]) {
  const re = new RegExp(`<select id="${id}"[^>]*data-preset-picker="design"`);
  assert.ok(re.test(main), `${id} 缺少 data-preset-picker="design"`);
}
assert.ok(main.includes("function presetPickerCardHtml(") && main.includes("async function openPresetPicker("), "缺少预设图鉴弹窗函数");
assert.ok(main.includes("pp-thumb") && main.includes("pp-desc") && main.includes("pp-card"), "预设图鉴卡片应显示参考图与描述");
assert.ok(main.includes('select[data-preset-picker]') && main.includes("openPresetPickerForSelect(sel)"), "预设下拉应拦截点击打开图鉴弹窗");
assert.ok(css.includes(".pp-grid") && css.includes(".pp-card") && css.includes(".pp-thumb img") && css.includes(".pp-desc"), "缺少预设图鉴弹窗样式");
// 冒烟脚本同步
assert.ok(smoke.includes("#toolboxFrameAtlas"), "冒烟缺少画风志工具卡断言");
assert.ok(smoke.includes('"13 个工具"'), "冒烟断言需同步 13 个工具");
assert.ok(smoke.includes("frameAtlasPage") && smoke.includes("faCopyPrompt"), "冒烟缺少画风志详情 / 复制提示词断言");
assert.ok(smoke.includes("preset-picker-overlay") && smoke.includes("pp-card"), "冒烟缺少预设图鉴弹窗断言");
assert.ok(smoke.includes("atlas:101") && smoke.includes("101a-sm.webp") && smoke.includes("ppTabs") && smoke.includes("ppSearch"), "冒烟应覆盖兴趣卡图鉴里的画风志画风卡片 / 来源 tab / 搜索");
console.log("frame-atlas tests passed");
