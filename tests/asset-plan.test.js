// 资产规划（生成前先归类）回归守卫：规划标准化 / 摘要 / 计划驱动生成 / 类型加权识别 / 一条龙先归类再生成。
// 运行：node tests/asset-plan.test.js
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  assetPlanSummaryText,
  normalizeAssetLibraryState,
  normalizeAssetPlan,
} from "../src/game-asset-library.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const assetJs = readFileSync(new URL("src/game-asset-library.js", root), "utf8");
const planRs = readFileSync(new URL("src-tauri/src/game_asset_plan.rs", root), "utf8");
const uiDesignRs = readFileSync(new URL("src-tauri/src/ui_design.rs", root), "utf8");
const libRs = readFileSync(new URL("src-tauri/src/game_asset_library.rs", root), "utf8");
const commandsRs = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const specialRs = readFileSync(new URL("src-tauri/src/game_special.rs", root), "utf8");
const prototypeRs = readFileSync(new URL("src-tauri/src/prototype.rs", root), "utf8");
const poseRs = readFileSync(new URL("src-tauri/src/game_pose.rs", root), "utf8");
const libRoot = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 前端：资产规划标准化 / 摘要
const plan = normalizeAssetPlan({
  source: "claude",
  genre: "match",
  summary: "国风三消资产规划",
  artDirection: "国风剪纸皮影",
  items: [
    { id: "plan-char-1", category: "character", name: "少东家·阿栈", usage: "立绘", animType: "", actions: "", refCharacter: "" },
    { id: "plan-char-2", category: "character", name: "名伶", usage: "立绘", animType: "", actions: "", refCharacter: "" },
    { id: "plan-anim-1", category: "animation", name: "名伶技能动作", usage: "技能", animType: "spritesheet", actions: "skill", refCharacter: "plan-char-2" },
    { id: "plan-prop-1", category: "prop", name: "六色方块图集", usage: "方块", animType: "", actions: "", refCharacter: "" },
  ],
});
assert.equal(plan.source, "claude");
assert.equal(plan.items.length, 4);
assert.equal(plan.items[2].refCharacter, "plan-char-2");
assert.equal(assetPlanSummaryText(plan), "4 项（角色 2 / 道具 1 / 动画 1）");
assert.equal(assetPlanSummaryText(null), "");
assert.equal(normalizeAssetPlan({ items: [] }), null);
const state = normalizeAssetLibraryState({ plan, assets: [], total: 0 });
assert.equal(state.plan.artDirection, "国风剪纸皮影");
assert.equal(state.plan.items.length, 4);
assert.ok(assetJs.includes("export function normalizeAssetPlan") && assetJs.includes("export function assetPlanSummaryText"));

// 2) 前端：资产页展示归类结果；没有规划时生成前先调用 asset_library_plan；支持手动重新归类
for (const token of [
  "assetPlanSummaryText",
  'id="alPlanChip"',
  'id="alPlan"',
  '重新归类资产',
  'invoke("asset_library_plan"',
  "生图前先归类",
  'pick("#alPlan")?.addEventListener("click", planAssets)',
  'st.busy === "plan"',
  "资产归类中",
]) {
  assert.ok(main.includes(token), `main.js 缺少资产规划入口: ${token}`);
}
assert.ok(main.includes("if (!lib.plan || !Array.isArray(lib.plan.items) || !lib.plan.items.length)"), "无规划时生成前应先归类");
assert.ok(main.includes("asset_library_plan") && main.includes("asset_library_generate"), "归类后再生成");

// 3) Rust：资产规划模块（归类提示词 / 解析 / 归一 / 上限 / 绑定参考角色 / 持久化）
for (const token of [
  "pub struct AssetPlan",
  "pub struct AssetPlanItem",
  "pub fn read_plan",
  "pub fn write_plan",
  "pub fn parse_plan",
  "pub fn normalize_plan",
  "pub fn counts_summary",
  "pub fn build_plan_prompt",
  "pub fn extract_ref_id",
  "pub fn strip_ref_token",
  "ASSET_PLAN_REL",
  "不要套固定模板",
  "不要写「主角（玩家角色）」",
  "refCharacter",
  "artDirection",
  "MAX_PLAN_ITEMS",
  "pub fn prototype_manifest_rule",
  "pub fn prototype_manifest_json",
  "pub fn prototype_manifest",
  "forge-asset-manifest",
  "不同颜色或类型的方块",
  "角色必须搭配动作",
  "不同方块 / 棋盘元素",
  "fn normalize_action",
  "fn split_actions",
]) {
  assert.ok(planRs.includes(token), `game_asset_plan.rs 缺少: ${token}`);
}

// 4) Rust：生成按规划清单优先；动画带角色引用；无规划回退模板；状态返回规划
for (const token of [
  "fn plan_drafts_for",
  "fn drafts_from_plan",
  "pub fn template_asset_plan",
  "crate::game_asset_plan::read_plan(project_dir)",
  "plan_drafts_for(project_dir, &keys)",
  "画面美术风格：",
  "参考角色：[ref:",
  "pub plan: Option<crate::game_asset_plan::AssetPlan>",
  "plan: crate::game_asset_plan::read_plan(project_dir)",
  "crate::game_asset_plan::extract_ref_id",
  "read_identity_candidate",
  "由资产规划（AI 归类）生成",
]) {
  assert.ok(libRs.includes(token), `game_asset_library.rs 缺少: ${token}`);
}
assert.ok(libRs.includes("crate::game_asset_plan::strip_ref_token(usage)"), "内部 [ref:...] 标记不应进生图提示词");
assert.ok(libRs.includes("source: \"template\".to_string()"), "模板兜底应标明 source=template");

// 5) Rust：一条龙 3/5 先归类再生成；命令与注册；类型加权修复
for (const token of [
  "fn asset_plan_blocking",
  "pub async fn asset_library_plan",
  "资产归类完成",
  "按归类计划生成美术资产",
  "回退到类型默认资产模板",
  "template_asset_plan(dir)",
  "资产归类",
]) {
  assert.ok(commandsRs.includes(token), `commands.rs 缺少资产归类接入: ${token}`);
}
const planPos = commandsRs.indexOf("let plan = match asset_plan_blocking");
const genPos = commandsRs.indexOf("generate_assets_with_doubao(", planPos);
assert.ok(planPos > 0 && genPos > planPos, "一条龙必须先生成资产规划，再调用 generate_assets_with_doubao");
assert.ok(libRoot.includes("mod game_asset_plan;"), "lib.rs 应注册 game_asset_plan");
assert.ok(libRoot.includes("commands::asset_library_plan,"), "asset_library_plan 应注册到 invoke_handler");
assert.ok(specialRs.includes("pub fn detect_genre_weighted"), "应提供加权类型识别");
assert.ok(poseRs.includes("detect_genre_weighted(&text)"), "project_genre 应使用加权识别，避免被顺带一句「挂机」误判");
assert.ok(poseRs.includes("pub fn project_genre"), "project_genre 保留");

// 5b) 原型必须出具资产需求清单 + 资产归类必须分析原型 / 动作搭配
assert.ok(planRs.includes("角色必须搭配动作"), "归类提示词应要求角色搭配动作");
assert.ok(planRs.includes("原型必须一起分析") && planRs.includes("动作计划（PosePlan"), "归类提示词应分析原型并给动作计划参考");
assert.ok(planRs.includes("把原型 + 设计卡里真实出现的英雄") && planRs.includes("不同方块 / 棋盘元素"), "归类提示词应覆盖英雄 / Boss / 方块");
assert.ok(planRs.includes("自动展开成 4×2 8 帧动作精灵图"), "角色 actions 应自动展开成动作资产");
for (const token of [
  "crate::game_asset_plan::prototype_manifest_rule(kind)",
  "{asset_manifest}",
]) {
  assert.ok(prototypeRs.includes(token), `prototype.rs 应在原型提示词注入资产需求清单: ${token}`);
}
assert.ok(commandsRs.includes("prototype_manifest_rule(&meta.kind)"), "修改原型提示词也应注入资产需求清单");
assert.ok(commandsRs.includes("forge-asset-manifest") && commandsRs.includes("prototype_manifest(dir)"), "一条龙原型质检应要求出具资产需求清单");

// 6) UI 冒烟覆盖：归类命令桩 / 生成前先调归类 / 规划 chip
for (const token of [
  'case "asset_library_plan":',
  'asset_library_plan',
  "window.__alPlanArgs",
  "alPlanChip",
]) {
  assert.ok(smoke.includes(token), `ui_smoke.py 缺少资产规划覆盖: ${token}`);
}
assert.ok(smoke.includes("生成资产前应先调用资产归类规划"), "冒烟应校验生成前先归类");

// 7) 单图 vs 图集防错切：单图资产不能按 3×2 图集裁切；资产用途去掉图集规格；UI 只列真实界面
for (const token of [
  "fn sanitize_single_asset_usage",
  "SINGLE_ASSET_USAGE_RULES",
  "fn single_image_crop_issues_for_html",
  "fn suspicious_bg_crop_pct",
  "把单张非动画资产",
  "禁止多个副本并排 / 多格图集",
  "sanitize_single_asset_usage(&usage, cat_static)",
]) {
  assert.ok(libRs.includes(token), `game_asset_library.rs 缺少单图/图集防错切: ${token}`);
}
assert.ok(planRs.includes("方案 A（推荐）：每种颜色 / 类型 1 条独立方块") && planRs.includes("不要在单色条目的 usage 里抄设计卡的「3 列 × 2 行图集"), "资产规划应要求单色方块单图 / 图集二选一且自洽");
assert.ok(uiDesignRs.includes("只列玩家 / 用户真正会看到的界面与业务状态"), "UI 分析只应列真实界面，不把设定资料页当 UI 页");
assert.ok(commandsRs.includes("不要把人设、技能弧线、特效提示词、颜色、时长等设定资料单独做成原型页面"), "一条龙原型 brief 不应把设定资料做成页面");

console.log("asset-plan.test.js: all assertions passed");
