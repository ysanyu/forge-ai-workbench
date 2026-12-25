// 抖音图文作品 10 种游戏美术风格 → 内置固定 AI 美术风格预设 回归守卫。
// 运行：node tests/game-art-presets.test.js
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const presets = JSON.parse(readFileSync(new URL("src/design-presets.json", root), "utf8"));
const main = readFileSync(new URL("src/main.js", root), "utf8");
const assetRs = readFileSync(new URL("src-tauri/src/game_asset_library.rs", root), "utf8");
const designRs = readFileSync(new URL("src-tauri/src/design_presets.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

const WANT = [
  ["cuphead-rubberhose", "橡皮管老动画（茶杯头）", "#C82834", "#2E5B9A", "#F4DFB0", "#1D1B1A", "1930s rubber-hose"],
  ["hollow-knight-gothic", "手绘暗黑哥特（空洞骑士）", "#E4EAF0", "#5B7F9E", "#1F344D", "#DF7E2E", "Hand-drawn 2D gothic ink"],
  ["zelda-botw-cel", "卡通渲染（塞尔达传说：旷野之息）", "#7DA65D", "#377BB5", "#C69D48", "#DDE8D0", "Cel-shaded open-world"],
  ["minecraft-voxel", "方块体素（我的世界）", "#5D9B3A", "#8B5A2B", "#7444C4", "#E57A28", "3D voxel block"],
  ["stardew-cozy-pixel", "田园像素（星露谷物语）", "#E8AD32", "#4D8E34", "#9E3E22", "#2A4E85", "Cozy 16-bit top-down pixel art"],
  ["okami-sumi-e", "水墨写意（大神）", "#2E9BE6", "#C43628", "#E5DCC7", "#1C1915", "Japanese sumi-e ink wash"],
  ["ori-luminous", "发光手绘（奥日与黑暗森林）", "#CBF5EE", "#2FA9B3", "#1B5D55", "#F0B85A", "Luminous hand-painted 2D"],
  ["journey-minimal-light", "极简光影（风之旅人）", "#D8A267", "#BF6736", "#9E2B25", "#F3E4CE", "Minimalist sunlit desert"],
  ["limbo-monochrome", "黑白剪影（地狱边境）", "#E4E4E4", "#969696", "#4A4A4A", "#090909", "Stark monochrome noir silhouette"],
  ["persona5-pop-comic", "波普漫画（女神异闻录 5）", "#E21836", "#EE96A4", "#FAF7F2", "#0C0708", "Stylized Japanese pop-art comic collage"],
];

for (const [id, name, h1, h2, h3, h4, enNeedle] of WANT) {
  const p = presets.presets.find((x) => x.id === id);
  assert.ok(p, `缺少内置风格预设 ${id}`);
  assert.equal(p.name, name);
  assert.equal(p.category, "game-art");
  assert.ok(p.description && p.description.length > 20, `${id} 缺描述`);
  const hexes = (p.palette || []).map((c) => c.hex);
  assert.deepEqual(hexes, [h1, h2, h3, h4], `${id} 色板不一致: ${hexes}`);
  assert.equal(p.palette.length, 4);
  assert.equal(p.colors.semantic.primary.length, 7);
  assert.ok(Array.isArray(p.typography.sizesPx) && p.typography.sizesPx.length >= 5);
  assert.ok(Array.isArray(p.spacing.scalePx) && p.spacing.scalePx.length >= 5);
  assert.ok(p.prompt.includes("【风格配方"), `${id} 缺风格配方`);
  assert.ok(p.prompt.includes("中文配方：") && p.prompt.includes("English prompt:"), `${id} 缺中英文配方`);
  assert.ok(p.prompt.includes(enNeedle), `${id} 英文配方不完整`);
  assert.ok(p.prompt.includes(h1) && p.prompt.includes(h4), `${id} 配方缺色板`);
  assert.ok(p.prompt.includes(p.bestFor), `${id} 缺适用品类`);
}

// 原 3 个设计规范预设保留
for (const id of ["editorial", "soft-product", "data-dense"]) {
  assert.ok(presets.presets.some((p) => p.id === id), `原有设计预设 ${id} 丢失`);
}

// 资产生图提示词要带完整风格配方；资产页分组展示，原型 / UI 设计预设不混入 game-art
assert.ok(assetRs.includes("style_recipe_excerpt") && assetRs.includes("【风格配方") && assetRs.includes("style_recipe_excerpt(&style.prompt, 1100)"), "资产提示词应完整带出风格配方");
assert.ok(main.includes('p.category !== "game-art"') && main.includes('optgroup label="游戏美术风格（AI 生图预设）"'), "资产页应分组展示 game-art 预设");
assert.ok(main.includes('presetOptionsHtml(styleId, "asset")') && main.includes('presetOptionsHtml(P.presetId, "design")') && main.includes('presetOptionsHtml(cur.presetId, "design")'), "资产页与设计预设下拉作用域应分开");
assert.ok(designRs.includes("builtin_game_art_presets_are_fixed_styles"), "Rust 应守卫内置游戏美术风格");
assert.ok(smoke.includes("cuphead-rubberhose") && smoke.includes('optgroup[label="游戏美术风格（AI 生图预设）"]'), "UI 冒烟应覆盖 AI 美术风格预设分组");

console.log("game-art-presets.test.js: all assertions passed");
