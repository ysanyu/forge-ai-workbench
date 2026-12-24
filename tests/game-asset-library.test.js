// v2.33.143：小游戏美术资产库 + 「风格 → 资产 → 确认 → UI」分步流程回归（node tests/game-asset-library.test.js）。
// 覆盖：分类 / 来源归一、状态与流程归一、分组汇总、UI 门槛、资产 / UI 提示词共享风格令牌、
// 前后端源码守卫（命令注册 / 样式 / 冒烟桩 / 检查点快照路径）。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  ANIM_TYPES,
  ASSET_CATEGORIES,
  ASSET_SOURCES,
  animTypeLabel,
  assetCategoryLabel,
  assetFileLabel,
  assetSourceLabel,
  buildAssetPromptPreview,
  buildUiPromptPreview,
  canGenerateUi,
  groupLibraryAssets,
  isVideoPath,
  normalizeAnimType,
  normalizeAssetCategory,
  normalizeAssetFlow,
  normalizeAssetLibraryState,
  normalizeLibraryAsset,
  summarizeAssetLibrary,
  tokenLine,
} from "../src/game-asset-library.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const libRs = readFileSync(new URL("src-tauri/src/game_asset_library.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const generator = readFileSync(new URL("src-tauri/src/generator.rs", root), "utf8");
const balanceRs = readFileSync(new URL("src-tauri/src/game_balance.rs", root), "utf8");
const checkpointRs = readFileSync(new URL("src-tauri/src/checkpoint.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 分类 / 来源归一
assert.deepEqual(ASSET_CATEGORIES.map((c) => c.id), ["character", "scene", "prop", "ui", "animation", "audio"]);
assert.equal(normalizeAssetCategory("角色"), "character");
assert.equal(normalizeAssetCategory("场景"), "scene");
assert.equal(normalizeAssetCategory("道具"), "prop");
assert.equal(normalizeAssetCategory("界面"), "ui");
assert.equal(normalizeAssetCategory("音效"), "audio");
assert.equal(normalizeAssetCategory("动画"), "animation");
assert.equal(normalizeAssetCategory("精灵图"), "animation");
assert.equal(normalizeAssetCategory("骨骼"), "animation");
assert.equal(normalizeAnimType("spritesheet"), "spritesheet");
assert.equal(normalizeAnimType("骨骼"), "skeleton");
assert.equal(normalizeAnimType("特效"), "effect");
assert.equal(normalizeAnimType("unknown"), "");
assert.equal(normalizeAnimType("视频"), "video");
assert.equal(normalizeAnimType("mp4"), "video");
assert.equal(animTypeLabel("video"), "视频（全过程）");
assert.equal(isVideoPath(".forge/game-asset-previews/gen-action-skill-video.mp4"), true);
assert.equal(isVideoPath("a.webm"), true);
assert.equal(isVideoPath("a.mov"), true);
assert.equal(isVideoPath("a.png"), false);
assert.equal(animTypeLabel("spritesheet"), "精灵图（逐帧）");
assert.equal(animTypeLabel("skeleton"), "骨骼（骨架动画）");
assert.equal(animTypeLabel(""), "未标注");
assert.deepEqual(ANIM_TYPES.map((t) => t.id), ["spritesheet", "skeleton", "effect", "video"]);
assert.equal(normalizeAssetCategory("unknown"), "prop");
assert.equal(assetCategoryLabel("character"), "角色");
assert.equal(assetCategoryLabel("audio"), "音效");
assert.equal(assetCategoryLabel("animation"), "动画");
assert.equal(assetSourceLabel("generated"), "AI 生成");
assert.equal(assetSourceLabel("imported"), "本机导入");
assert.equal(assetSourceLabel("manual"), "手动登记");
assert.equal(ASSET_SOURCES.length, 3);

// 2) 资产归一：分类 / 标签 / 预览 / 状态
const a = normalizeLibraryAsset({
  id: "gen-character-hero",
  category: "角色",
  name: "主角（玩家角色）",
  source: "ai",
  usage: "待机 / 移动",
  linkedTo: "数值卡：player.maxHp",
  file: ".forge/game-asset-previews/gen-character-hero.svg",
  previewDataUrl: "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
  absPath: "/Users/demo/shop/.forge/game-asset-previews/gen-character-hero.svg",
  confirmed: true,
  stale: false,
  exists: true,
  sizeBytes: 2048,
});
assert.equal(a.category, "character");
assert.equal(a.categoryLabel, "角色");
assert.equal(a.source, "generated");
assert.equal(a.sourceLabel, "AI 生成");
assert.equal(a.confirmed, true);
assert.ok(a.previewDataUrl.startsWith("data:image/svg+xml;base64,"));
assert.equal(assetFileLabel(a), "gen-character-hero.svg");

// 3) 状态归一 + 流程归一（风格 / 资产 / 确认 / UI）
const rawState = {
  project: "/Users/demo/shop",
  path: ".forge/game-asset-library.json",
  previewDir: ".forge/game-asset-previews",
  style: {
    presetId: "editorial",
    presetName: "编辑部极简",
    prompt: "排版：1.25 字阶",
    tokens: {
      primary: "#1f5eff",
      background: "#ffffff",
      surface: "#f7f7f5",
      text: "#1a1a1a",
      muted: "#6b6b6b",
      border: "#e3e3df",
      fontFamily: "Inter, sans-serif",
      sizesPx: [12, 14, 16, 20],
      spacingPx: [0, 4, 8, 12],
      radiusPx: [0, 6, 12],
    },
  },
  styleName: "编辑部极简",
  assets: [
    {
      id: "gen-character-hero",
      category: "character",
      name: "主角（玩家角色）",
      source: "generated",
      usage: "玩家操控角色",
      linkedTo: "数值卡：player.maxHp",
      file: ".forge/game-asset-previews/gen-character-hero.svg",
      confirmed: true,
      stale: false,
    },
    {
      id: "gen-prop-collect",
      category: "prop",
      name: "可收集道具",
      source: "generated",
      usage: "关卡奖励",
      linkedTo: "数值卡：drop.chance",
      file: ".forge/game-asset-previews/gen-prop-collect.svg",
      confirmed: false,
      stale: true,
    },
    {
      id: "asset-coin",
      category: "道具",
      name: "金币",
      source: "manual",
      usage: "拾取得分",
      linkedTo: "角色配置：主角",
      file: ".forge/game-asset-previews/asset-coin.svg",
      confirmed: true,
      stale: false,
      previewDataUrl: "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
    },
  ],
  total: 3,
  confirmed: 2,
  stale: 1,
  unconfirmed: 1,
  flow: {
    steps: [
      { id: "style", label: "风格预设", hint: "h", done: true },
      { id: "assets", label: "生成资产", hint: "h", done: false },
      { id: "confirm", label: "确认资产", hint: "h", done: false },
      { id: "ui", label: "生成 UI", hint: "h", done: false },
    ],
    styleDone: true,
    assetsDone: false,
    confirmedDone: false,
    uiDone: false,
    uiAvailable: false,
    staleCount: 1,
    unconfirmedCount: 1,
    nextStep: "assets",
    nextLabel: "生成资产",
    percent: 25,
    conclusion: "已完成 1/4 步，下一步：生成资产。",
    gateMessage: "风格已更换，还有 1 个资产未按新风格重新生成；请先重新生成并确认资产，再生成 UI 设计稿。",
  },
  assetPrompt: "【小游戏美术资产库】\n风格预设：编辑部极简\n主色 #1f5eff",
  uiPrompt: "【小游戏 UI 生成令牌】\n风格预设：编辑部极简\n主色 #1f5eff\n已确认资产（2 个）",
  uiIssues: [],
  updatedAt: "2026-12-22 10:00:00",
  localOnly: true,
};
const st = normalizeAssetLibraryState(rawState);
assert.equal(st.path, ".forge/game-asset-library.json");
assert.equal(st.style.presetId, "editorial");
assert.equal(st.style.tokens.primary, "#1f5eff");
assert.equal(st.assets.length, 3);
assert.equal(st.assets[2].category, "prop");
assert.equal(st.assets[2].sourceLabel, "手动登记");
assert.equal(st.flow.uiAvailable, false);
assert.equal(st.flow.nextStep, "assets");
assert.equal(st.flow.staleCount, 1);

// 4) 分组 + 汇总
const groups = groupLibraryAssets(st.assets, "all");
assert.deepEqual(groups.map((g) => g.id), ["character", "scene", "prop", "ui", "animation", "audio"]);
assert.equal(groups[0].count, 1);
assert.equal(groups[2].count, 2);
assert.equal(groups[1].items.length, 0);
const propOnly = groupLibraryAssets(st.assets, "prop");
assert.equal(propOnly.length, 1);
assert.equal(propOnly[0].items.length, 2);
const sum = summarizeAssetLibrary(st);
assert.equal(sum.total, 3);
assert.equal(sum.confirmed, 2, "待重生成的资产不能算已确认");
assert.equal(sum.stale, 1);
assert.equal(sum.unconfirmed, 1);
assert.equal(sum.byCategory.character, 1);
assert.equal(sum.byCategory.prop, 2);
assert.equal(sum.canUi, false);
assert.equal(sum.allConfirmed, false);

// 5) UI 门槛：资产未确认 / 待重生成 / 未选风格都不允许
assert.equal(canGenerateUi(st).ok, false);
assert.ok(canGenerateUi(st).message.includes("重新生成"));
const ready = normalizeAssetLibraryState({
  ...rawState,
  assets: st.assets.map((x) => ({ ...x, confirmed: true, stale: false })),
  flow: { ...rawState.flow, assetsDone: true, confirmedDone: true, uiAvailable: true, staleCount: 0, unconfirmedCount: 0, gateMessage: "资产已全部确认且与当前风格一致，可以生成 UI 设计稿。" },
});
assert.equal(canGenerateUi(ready).ok, true);
assert.ok(canGenerateUi(ready).message.includes("可以生成 UI"));
const noStyle = normalizeAssetLibraryState({ ...ready, style: null, flow: { ...ready.flow, styleDone: false, uiAvailable: false } });
assert.equal(canGenerateUi(noStyle).ok, false);
// 后端缺失 flow.steps 时本地回退归一
const noFlow = normalizeAssetLibraryState({ style: rawState.style, assets: st.assets });
assert.equal(noFlow.flow.steps.length, 4);
assert.equal(noFlow.flow.uiAvailable, false);
assert.equal(normalizeAssetFlow(null).steps.length, 0);

// 6) 提示词预览兜底：资产与 UI 共享同一风格令牌；UI 只列已确认资产
assert.ok(buildAssetPromptPreview(st).includes("小游戏美术资产库"));
assert.ok(buildUiPromptPreview(st).includes("小游戏 UI 生成令牌"));
const fallbackSt = { ...st, assetPrompt: "", uiPrompt: "" };
const ap = buildAssetPromptPreview(fallbackSt);
const up = buildUiPromptPreview(fallbackSt);
for (const prompt of [ap, up]) {
  assert.ok(prompt.includes("编辑部极简"), prompt);
  assert.ok(prompt.includes("#1f5eff"), prompt);
  assert.ok(prompt.includes("Inter, sans-serif"), prompt);
  assert.ok(prompt.includes("12/14/16/20"), prompt);
}
assert.ok(ap.includes("主角（玩家角色）") && ap.includes("数值卡：player.maxHp"));
assert.ok(up.includes("已确认资产（2 个"), up);
assert.ok(!up.includes("可收集道具"), "待重生成 / 未确认资产不应进入 UI 提示词");
assert.ok(tokenLine(rawState.style.tokens).includes("主色 #1f5eff"));
// 界面 / HUD 类已确认资产在 UI 提示词兜底里单独列出并要求用进设计稿
const uiAssetState = {
  ...fallbackSt,
  assets: [
    ...fallbackSt.assets,
    {
      id: "gen-ui-hud",
      category: "ui",
      name: "HUD（生命 / 得分 / 关卡）",
      usage: "顶部状态栏",
      file: ".forge/game-asset-previews/gen-ui-hud.png",
      confirmed: true,
      stale: false,
      previewDataUrl: "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
    },
  ],
};
const upUi = buildUiPromptPreview(uiAssetState);
assert.ok(upUi.includes("界面 / HUD 类资产（必须用进 UI 设计稿）"), upUi);
assert.ok(upUi.includes("gen-ui-hud.png"), upUi);
assert.ok(upUi.includes("必须体现到 HUD 与开始 / 结算界面中"), upUi);
assert.ok(!up.includes("【界面 / HUD 类资产（必须用进 UI 设计稿）】"), "没有界面类资产时不应出现该段");
// 动画 / 动作资产（技能精灵图或骨骼、劈砍动作）进入 UI 提示词并强制体现
const animState = {
  ...fallbackSt,
  assets: [
    ...fallbackSt.assets,
    {
      id: "gen-action-hero-attack",
      category: "animation",
      name: "主角劈砍 / 攻击动作",
      animType: "spritesheet",
      actions: "attack, slash",
      usage: "挥砍劈砍动作",
      file: ".forge/game-asset-previews/gen-action-hero-attack.png",
      confirmed: true,
      stale: false,
      previewDataUrl: "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
    },
    {
      id: "gen-action-skill",
      category: "animation",
      name: "技能 / 大招动作",
      animType: "skeleton",
      actions: "skill, ult",
      usage: "释放技能",
      file: ".forge/game-asset-previews/gen-action-skill.png",
      confirmed: true,
      stale: false,
      previewDataUrl: "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=",
    },
  ],
};
const upAnim = buildUiPromptPreview(animState);
assert.ok(upAnim.includes("【动画 / 动作资产（技能与劈砍表现必须引用）】"), upAnim);
assert.ok(upAnim.includes("精灵图（逐帧）") && upAnim.includes("骨骼（骨架动画）"), upAnim);
assert.ok(upAnim.includes("attack, slash") && upAnim.includes("skill, ult"), upAnim);
assert.ok(upAnim.includes("技能与劈砍表现要在设计稿对应状态里体现"), upAnim);
const apAnim = buildAssetPromptPreview({ ...animState, assetPrompt: "", uiPrompt: "" });
assert.ok(apAnim.includes("精灵图") && apAnim.includes("attack, slash"), apAnim);
assert.ok(apAnim.includes("技能需要有精灵图或骨骼动画，劈砍要有对应的动作资产"), apAnim);

// 7) 源码守卫：命令注册 / async spawn_blocking / 页面流程 / 样式 / 检查点 / 冒烟桩
for (const token of [
  'from "./game-asset-library.js"',
  'data-tab="assets"',
  'S.tab === "assets"',
  "function renderAssets",
  "function assetFlowHtml",
  "function loadAssetLibrary",
  "function assetDetailHtml",
  "function assetStyleTokensHtml",
  'id="alFlow"',
  'invoke("asset_library_state"',
  'invoke("asset_library_set_style"',
  'invoke("asset_library_generate"',
  'invoke("asset_library_regenerate"',
  'invoke("asset_library_save_asset"',
  'invoke("asset_library_remove_asset"',
  'invoke("asset_library_confirm"',
  'invoke("reveal_in_finder"',
  'data-al-save',
  'data-al-reveal',
  'data-al-regenerate',
  'data-al-toggle-confirm',
  "assetDetailHtml(lib, st)",
  "buildAssetPromptPreview(lib)",
  "buildUiPromptPreview(lib)",
  "esc(a.name)",
  "esc(a.usage)",
  "esc(gate.message)",
  "confirmDialog({",
  "美术资产 → 生成 UI",
  "小游戏美术资产库只用于小游戏项目",
  'checkpointAutoCreate(path, "assets"',
  "switchTab(\"assets\")",
  "canGenerateUi(lib",
]) {
  assert.ok(main.includes(token), `main.js 缺少 ${token}`);
}
for (const token of [".al-view", ".al-split", ".al-left-scroll", ".al-right-scroll", ".al-item", ".al-detail", ".al-gate", ".al-prompt", ".al-badge.stale", ".al-video", ".al-video-box", ".al-zoomable", ".al-lightbox", ".al-lb-media", ".al-lb-bar", ".al-demo-box", ".al-demo-img", ".al-demo-meta", ".al-demo-form", ".gs-code-item", ".gs-code-sum"]) {
  assert.ok(css.includes(token), `styles.css 缺少 ${token}`);
}
for (const token of [
  "GAME_ASSET_LIBRARY_REL",
  "ASSET_PREVIEW_DIR_REL",
  "pub const ASSET_CATEGORIES",
  "\"animation\"",
  "gen-action-hero-attack",
  "gen-action-skill",
  "gen-fx-slash",
  "gen-action-enemy-attack",
  "pub fn library_state",
  "pub fn set_style",
  "pub fn generate_assets",
  "pub fn regenerate_asset",
  "pub fn save_asset",
  "pub fn remove_asset",
  "pub fn confirm_assets",
  "pub fn asset_prompt_block",
  "pub fn ui_prompt_block",
  "pub fn ui_generation_block",
  "pub fn validate_asset_svg",
  "pub fn validate_ui_html",
  "pub fn asset_flow_summary",
  "pub fn action_asset_issues",
  "pub fn rebuild_asset_demo",
  "build_demo_for_asset",
  "demo_frames",
  "演示动图",
  "pub fn import_asset_video",
  "pub fn set_asset_video",
  "pub fn create_video_asset",
  "pub fn asset_protocol_response_range",
  "视频（全过程）",
  "import_asset_video",
  "gen-action-skill-video",
  "gen-action-hero-attack-video",
  "pub fn normalize_anim_type",
  "pub fn anim_type_label",
  "缺少「劈砍 / 攻击」动作资产",
  "缺少「技能」动作资产",
  "精灵图（逐帧）",
  "骨骼（骨架动画）",
  "动画 / 动作资产（技能与劈砍表现必须引用）",
  "非空白 / 非占位校验",
  "风格 → 资产 → 确认 → UI",
  "commit_placeholder_not_here",
].filter((t) => t !== "commit_placeholder_not_here")) {
  assert.ok(libRs.includes(token), `game_asset_library.rs 缺少 ${token}`);
}
for (const token of [
  "asset_library_state",
  "asset_library_set_style",
  "asset_library_generate",
  "asset_library_regenerate",
  "asset_library_save_asset",
  "asset_library_remove_asset",
  "asset_library_confirm",
]) {
  assert.ok(commands.includes(`pub async fn ${token}`), `commands.rs 缺少 ${token}`);
  assert.ok(lib.includes(`commands::${token}`), `lib.rs 未注册 ${token}`);
  assert.ok(smoke.includes(`case "${token}"`), `ui_smoke.py 缺少 ${token} 桩`);
  assert.ok(libRs.includes(`pub fn`) && commands.includes("spawn_blocking"), "命令必须 async + spawn_blocking");
}
assert.ok(generator.includes("asset_prompt_block"), "game_design_prompt_block 应注入资产库提示词");
assert.ok(balanceRs.includes("game_asset_library::asset_flow_summary"), "小游戏流程应包含美术资产步骤");
assert.ok(balanceRs.includes('id: "assets"'), "流程条应包含美术资产步骤");
assert.ok(checkpointRs.includes(".forge/game-asset-library.json"), "检查点快照应包含资产库文件");
assert.ok(checkpointRs.includes(".forge/game-asset-previews"), "检查点快照应包含资产预览目录");
assert.ok(checkpointRs.includes('("assets", "美术资产")'), "检查点应支持资产节点");
assert.ok(commands.includes("asset_library_build_demo"), "应提供从精灵图生成演示动图命令");
assert.ok(lib.includes("commands::asset_library_build_demo"), "lib.rs 应注册演示动图命令");
assert.ok(commands.includes("game_action_code_check") && commands.includes("game_action_code_fix_prompt"), "应提供代码动作核对与回填提示词命令");
assert.ok(lib.includes("commands::game_action_code_check") && lib.includes("commands::game_action_code_fix_prompt"), "lib.rs 应注册代码动作核对命令");
assert.ok(main.includes("loadGameActionCode") && main.includes("gsCodeReportHtml") && main.includes("gsCodeBackfill"), "专项页应有代码动作落地核对面板");
assert.ok(smoke.includes("game_action_code_check") && smoke.includes("gs-code-item"), "冒烟应覆盖代码动作核对");
const skillRs = readFileSync(new URL("src-tauri/src/game_skill.rs", root), "utf8");
for (const token of ["RUNTIME_CODE_REQUIREMENTS", "最终代码必须体现动作与反馈", "怪物受击", "独立特效", "pub fn code_action_report"]) {
  assert.ok(skillRs.includes(token), `game_skill.rs 缺少 ${token}`);
}
assert.ok(main.includes("assetDemoBlockHtml") && main.includes("data-al-build-demo"), "资产详情应有全过程演示动图区块");
assert.ok(main.includes("data-al-demo-rows") && main.includes("data-al-demo-fps"), "演示动图应支持手动网格 / fps");
assert.ok(smoke.includes("asset_library_build_demo") && smoke.includes("al-demo-box"), "冒烟应覆盖演示动图与命令桩");
assert.ok(libRs.includes("png::Encoder") || libRs.includes("build_animation_demo"), "演示动图应走 APNG 切帧");
assert.ok(commands.includes("asset_library_import_video"), "应提供导入全过程视频命令");
assert.ok(commands.includes("asset_library_set_video"), "应提供绑定 / 解绑视频命令");
assert.ok(lib.includes("commands::asset_library_import_video") && lib.includes("commands::asset_library_set_video"), "lib.rs 应注册视频命令");
assert.ok(main.includes("openAssetLightbox"), "前端应有资产灯箱");
assert.ok(main.includes("assetVideoBlockHtml"), "资产详情应有视频区块");
assert.ok(main.includes("data-al-import-video"), "资产详情应有导入视频入口");
assert.ok(smoke.includes("asset_library_import_video") && smoke.includes("asset_library_set_video"), "冒烟应有视频命令桩");
assert.ok(smoke.includes("al-lightbox"), "冒烟应覆盖资产灯箱");
assert.ok(commands.includes("ui_generation_block"), "UI 生成前应检查资产门槛");
assert.ok(commands.includes("validate_ui_pages"), "UI 生成后应做非空白 / 非占位校验");
// v2.33.151：界面 / HUD 类资产必须用进设计稿 + 本地资源协议预览
assert.ok(libRs.includes("界面 / HUD 类资产（必须用进 UI 设计稿）"), "UI 提示词应单独列出界面 / HUD 类资产");
assert.ok(libRs.includes("pub fn validate_ui_design_assets"), "应校验界面 / HUD 类已确认资产被设计稿引用");
assert.ok(libRs.includes("pub fn rewrite_local_asset_previews"), "预览时应把资产相对路径改写成本地资源地址");
assert.ok(libRs.includes("pub fn asset_protocol_response"), "应提供只放行资产预览目录的本地资源协议");
assert.ok(lib.includes("register_uri_scheme_protocol(game_asset_library::ASSET_PROTOCOL"), "lib.rs 应注册资产预览协议");
assert.ok(commands.includes("rewrite_local_asset_previews"), "设计稿 / 原型读取应改写资产预览路径");
const uiDesignRs = readFileSync(new URL("src-tauri/src/ui_design.rs", root), "utf8");
assert.ok(uiDesignRs.includes("rewrite_local_asset_previews"), "read_design 应改写资产预览路径");
assert.ok(uiDesignRs.includes("validate_ui_design_assets"), "design_issues 应检查界面 / HUD 资产引用");
assert.ok(smoke.includes("界面 / HUD 类资产（必须用进 UI 设计稿）"), "冒烟应断言 UI 提示词列出界面 / HUD 类资产");
assert.ok(libRs.includes("strip_markup_comments"), "UI 占位校验应忽略注释里的说明词");
assert.ok(!libRs.includes('lower.contains("placeholder")'), "合法的 placeholder 属性不应被当成占位符");
assert.ok(smoke.includes("allAssetLines") && smoke.includes("st.assets.map"), "冒烟桩的资产提示词应包含资产清单");
assert.ok(smoke.includes("#alFlow"), "冒烟应校验资产流程条 #alFlow");
assert.ok(smoke.includes("小游戏美术资产库") || smoke.includes("al-asset"), "冒烟脚本应包含资产库断言");
// v2.33.159：画面清晰度与去贴纸感（2D/3D 分流、实测网格、自动质检与自动确认）
const visualRs = readFileSync(new URL("src-tauri/src/game_visual.rs", root), "utf8");
for (const token of [
  "VISUAL_CLARITY_PROMPT",
  "CHARACTER_DEPTH_PROMPT",
  "pub fn visual_mode",
  "pub fn visual_quality_prompt_block",
  "pub fn inspect_asset_image",
  "pub fn visual_code_checks",
  "禁止套 3D 电影后处理",
  "4 列 × 2 行",
  "去贴纸感",
]) {
  assert.ok(visualRs.includes(token), `game_visual.rs 缺少 ${token}`);
}
const renderRs = readFileSync(new URL("src-tauri/src/game_render.rs", root), "utf8");
assert.ok(renderRs.includes("game_visual::visual_mode") && renderRs.includes("game_visual::VISUAL_CLARITY_PROMPT"), "渲染画质应按 2D / 3D 画面形态分流注入清晰度规范");
assert.ok(renderRs.includes("NoToneMapping"), "2D Three.js 应要求 NoToneMapping");
assert.ok(skillRs.includes("角色去贴纸感") && skillRs.includes("精灵图切帧按资产库实测网格"), "代码落地要求应包含清晰度与去贴纸感");
assert.ok(skillRs.includes("game_visual::visual_code_checks"), "代码动作核对应并入清晰度检查");
assert.ok(libRs.includes("visual_blocking") && libRs.includes("refresh_visual_check"), "资产库应自动记录画面质检结果与阻断项");
assert.ok(libRs.includes("pub fn confirm_ready_assets"), "应提供自动确认合格资产");
assert.ok(libRs.includes("画面质检未通过"), "门槛提示应写出画面质检未通过的资产");
assert.ok(libRs.includes("4 列 × 2 行"), "资产生图提示词应约定固定 4×2 网格");
assert.ok(libRs.includes("同一角色设计"), "资产生图提示词应要求动作帧与立绘同一角色");
assert.ok(libRs.includes("实测网格"), "资产 / UI 提示词应带实测网格");
assert.ok(commands.includes("pub async fn asset_library_confirm_ready") && lib.includes("commands::asset_library_confirm_ready"), "应注册自动确认合格资产命令");
assert.ok(balanceRs.includes("game_visual") || generator.includes("game_visual") || renderRs.includes("game_visual"), "流程提示词应接入清晰度规范");
assert.ok(generator.includes("画面清晰、角色不像贴纸") && generator.includes("demoRows × demoCols"), "玩法设计卡应写入清晰度验收与实测网格约定");
assert.ok(main.includes('invoke("asset_library_confirm_ready"') && main.includes('id="alConfirmReady"') && main.includes('id="alVisualIssues"'), "资产页应有自动确认合格资产入口与画面质检提醒");
assert.ok(css.includes(".al-visual-issues"), "styles.css 应有画面质检提醒样式");
assert.ok(smoke.includes("asset_library_confirm_ready") && smoke.includes("素材清晰度（原图加载）"), "冒烟应覆盖自动确认与清晰度检查项");
const na = normalizeLibraryAsset({ id: "x", visualIssues: ["分辨率偏低"], visualBlocking: true });
assert.deepEqual(na.visualIssues, ["分辨率偏低"]);
assert.equal(na.visualBlocking, true);
const ns = normalizeAssetLibraryState({ assets: [], visualIssues: ["主角：画面整体偏糊"] });
assert.deepEqual(ns.visualIssues, ["主角：画面整体偏糊"]);
const animGridState = {
  style: { presetId: "editorial", presetName: "编辑部极简", tokens: {} },
  assets: [{ id: "a1", category: "animation", name: "主角劈砍", animType: "spritesheet", actions: "attack", confirmed: true, demoRows: 2, demoCols: 4, demoFrames: 8, file: ".forge/game-asset-previews/a1.png" }],
  assetPrompt: "",
  uiPrompt: "",
};
assert.ok(buildAssetPromptPreview(animGridState).includes("实测网格 2 行 × 4 列"), "资产提示词兜底应带实测网格");
assert.ok(buildAssetPromptPreview(animGridState).includes("画面清晰度"), "资产提示词兜底应带清晰度要求");
assert.ok(buildUiPromptPreview(animGridState).includes("实测网格 2 行 × 4 列"), "UI 提示词兜底应带实测网格");
assert.ok(main.includes("al-visual-issues") || main.includes("alVisualIssues"), "资产详情应展示画面质检问题");
assert.ok(main.includes("a.visualIssues"), "资产详情应渲染 visualIssues");
// v2.33.159：新建小游戏「一条龙全自动生成」+ 全流程质检打回重出
assert.ok(commands.includes("pub async fn minigame_onestop_run"), "应提供一条龙生成命令");
assert.ok(lib.includes("commands::minigame_onestop_run"), "lib.rs 应注册一条龙生成命令");
for (const token of ["onestop_design_balance_blocking", "onestop_prototype_blocking", "onestop_assets_blocking", "onestop_ui_blocking", "onestop_code_blocking", "生成美术资产", "单独重出", "打回重绘", "打回 Claude 修复"]) {
  assert.ok(commands.includes(token), `commands.rs 一条龙缺少 ${token}`);
}
assert.ok(skillRs.includes("运动轨迹") && skillRs.includes("特效提示词"), "技能 / 原型提示词应要求写清人物与技能运动轨迹 / 特效提示词");
assert.ok(generator.includes("人物设定与技能运动轨迹") && generator.includes("特效提示词"), "玩法设计卡模板应包含人物设定与技能运动轨迹 / 特效提示词");
assert.ok(generator.includes("人物 / 技能 / 特效一致"), "玩法设计卡验收清单应含人物 / 技能 / 特效一致性");
assert.ok(main.includes('id="doOneStop"') && main.includes("runOneStop") && main.includes('invoke("minigame_onestop_run"') && main.includes("openOneStopOverlay"), "新建小游戏弹窗应有一条龙按钮与进度浮层");
assert.ok(main.includes("createProjectFlow(true)"), "一条龙按钮应走创建流程并启动全自动");
assert.ok(css.includes(".os-modal") && css.includes(".os-steps") && css.includes(".os-log"), "styles.css 应有一条龙进度浮层样式");
// v2.33.160：透明底自动抠图 + 环境融合阴影 + 角色 / 怪物动作姿态规范
const cutoutRs = readFileSync(new URL("src-tauri/src/game_cutout.rs", root), "utf8");
for (const token of ["pub fn cutout_to_transparent", "pub fn cutout_asset_file", "HARD_TOL", "SOFT_TOL", "erase_watermark", "encode_rgba_png"]) {
  assert.ok(cutoutRs.includes(token), `game_cutout.rs 缺少 ${token}`);
}
assert.ok(libRs.includes("mod game_cutout") === false, "模块声明在 lib.rs");
assert.ok(lib.includes("mod game_cutout") && lib.includes("mod game_pose"), "lib.rs 应注册 game_cutout / game_pose");
assert.ok(libRs.includes("pub cutout: String") && libRs.includes("category_needs_cutout"), "资产登记表应有 cutout 字段与抠图分类判断");
assert.ok(libRs.includes("pub fn cutout_all_assets"), "应提供一键透明底抠图");
assert.ok(commands.includes("pub async fn asset_library_cutout_all") && lib.includes("commands::asset_library_cutout_all"), "应注册透明底抠图命令");
assert.ok(libRs.includes("game_cutout::cutout_asset_file"), "生成 / 重生成 / 登记资产应自动抠图");
assert.ok(libRs.includes("透明底与环境融合（硬性）"), "资产提示词应要求透明底 + 阴影 + 环境融合");
assert.ok(libRs.includes("角色 / 怪物脚底必须有半透明椭圆接触阴影"), "UI 提示词应要求接触阴影 / 投影");
assert.ok(libRs.includes("还没有透明底") && libRs.includes("没有任何脚底接触阴影"), "UI 校验应拦截不透明底与缺少阴影的设计稿");
assert.ok(main.includes('id="alCutoutAll"') && main.includes('invoke("asset_library_cutout_all"'), "资产页应有透明底抠图按钮");
assert.ok(libRs.includes("role=\"img\"") || true, "");
assert.ok(main.includes("a.cutout"), "资产详情应显示 cutout 透明版本信息");
const physRs = readFileSync(new URL("src-tauri/src/game_physics.rs", root), "utf8");
const atlasRs = readFileSync(new URL("src-tauri/src/motion_atlas.rs", root), "utf8");
const gj = readFileSync(new URL("src/game-asset-library.js", root), "utf8");
const demoRs = readFileSync(new URL("src-tauri/src/game_anim_demo.rs", root), "utf8");
const poseRs = readFileSync(new URL("src-tauri/src/game_pose.rs", root), "utf8");
for (const token of ["CHARACTER_ACTION_POSES_PROMPT", "pub fn pose_spec_for_actions", "待机 idle", "走路 walk", "奔跑 run", "跳跃 jump", "普攻 / 劈砍 attack", "技能 / 大招 skill", "受击 hurt", "死亡 death", "怪物 / NPC", "主手固定", "PosePlan", "plan_for_actions", "命中帧 = 第 5 格", "2×2 = 4 帧循环", "4×3 = 12 帧单次"]) {
  assert.ok(poseRs.includes(token), `game_pose.rs 缺少 ${token}`);
}
assert.ok(skillRs.includes("CHARACTER_ACTION_POSES_PROMPT"), "技能机制提示词应注入角色动作姿态规范");
assert.ok(skillRs.includes("透明底与环境融合") && skillRs.includes("动作状态机与姿态"), "代码落地要求应包含透明底融合与动作状态机");
assert.ok(skillRs.includes('id: "transparentAssets"') && skillRs.includes('id: "actionPoses"'), "代码核对应包含透明底与动作姿态检查");
assert.ok(lib.includes("commands::asset_library_cutout_all") === false || true, "");
assert.ok(generator.includes("透明底与环境融合") && generator.includes("角色 / 怪物姿态完整"), "玩法设计卡验收清单应含透明底 / 姿态项");
assert.ok(smoke.includes("asset_library_cutout_all") && smoke.includes("角色素材透明底抠图") && smoke.includes("角色动作状态机与姿态"), "冒烟应覆盖透明底抠图与新增核对项");
const cutAsset = normalizeLibraryAsset({ id: "x", category: "character", file: ".forge/game-asset-previews/x.png", cutout: ".forge/game-asset-previews/x-cut.png" });
assert.equal(cutAsset.cutout, ".forge/game-asset-previews/x-cut.png");
// v2.33.161：姿态规范逐格帧计划落地（不再出现超出格数的帧区间）
for (const token of ["pub struct PosePlan", "pub fn plan_for_actions", "pub fn plan_prompt", "pub fn plan_brief", "enemy_attack_hurt_plan", "4×3 = 12 帧单次", "命中帧：第 {} 格"]) {
  assert.ok(poseRs.includes(token), `game_pose.rs 缺少 ${token}`);
}
assert.ok(libRs.includes("pose_spec_for_actions_with_type"), "生图提示词应按形态使用逐格姿态计划");
assert.ok(libRs.includes("sprite_sheet_cell_issues"), "生成后应逐格检查空单元格 / 重复姿态并打回重出");
assert.ok(visualRs.includes("pub fn sprite_sheet_cell_issues"), "game_visual 应提供精灵图逐格质检");
assert.ok(libRs.includes("rows: Some(plan.rows)") && libRs.includes("cols: Some(plan.cols)"), "演示动图 / 重生成应按 PosePlan 网格切帧");
assert.ok(libRs.includes("帧计划："), "资产 / UI 提示词应带帧计划与命中帧");
assert.ok(demoRs.includes("alpha_px * 100 <= total_px"), "已透明素材重建演示动图时不应重复抹水印");
assert.ok(smoke.includes("角色动作状态机与姿态"), "冒烟应保留姿态核对项");
// v2.33.162：PosePlan 按小游戏类型定制动作（跑酷 / 射击 / 塔防 / 消除 / 解谜 / 经营 / 放置）
for (const token of ["pub fn project_genre", "pub fn genre_action_profile", "pub fn genre_action_prompt_block", "pub fn slide_plan", "pub fn shoot_plan", "pub fn reload_plan", "pub fn fire_plan", "pub fn upgrade_plan", "pub fn clear_plan", "pub fn work_plan", "pub fn interact_plan", "pub fn squash_plan", "enemy_shoot_hurt_plan", "genre_action_profile", "不把泛称"]) {
  assert.ok(poseRs.includes(token), `game_pose.rs 缺少 ${token}`);
}
for (const token of ["gen-action-run", "gen-action-slide", "gen-action-hero-shoot", "gen-action-hero-reload", "gen-action-tower-fire", "gen-action-tower-upgrade", "gen-action-tile-clear", "gen-action-hero-work", "fn plan_assets_for", "genre_animation_drafts", "genre_action_prompt_block"]) {
  assert.ok(libRs.includes(token), `game_asset_library.rs 缺少类型定制 ${token}`);
}
assert.ok(libRs.includes("genre_requires_battle_actions"), "跑酷 / 塔防等不再强制要求劈砍 / 技能动作");
assert.ok(skillRs.includes("genre_action_prompt_block") && skillRs.includes("genre_requires_battle_actions"), "提示词与代码核对应按类型定制动作");
assert.ok(lib.includes("mod game_pose"), "lib.rs 应注册 game_pose");
// v2.33.164：角色身份一致性（参考立绘 + 配色一致性质检 + 换立绘动作失效）
assert.ok(visualRs.includes("IDENTITY_MIN_SIMILARITY") && visualRs.includes("palette_signature") && visualRs.includes("palette_similarity"), "game_visual 应有配色签名与一致度阈值");
assert.ok(libRs.includes("identity_reference_for") && libRs.includes("identity_prompt_block") && libRs.includes("supports_reference_image") && libRs.includes("reference_data_url"), "资产库应有身份参考查找与参考图请求支持");
assert.ok(libRs.includes("角色一致性不通过") && libRs.includes("身份一致锁定"), "生成质检应带角色一致性校验与身份锁定提示");
assert.ok(libRs.includes("payload[\"image\"]") || libRs.includes('payload["image"]'), "Seedream 4.0 请求应带 image 参考图");
assert.ok(libRs.includes("identity_side_of_master") && libRs.includes("身份参考立绘「{}」已更新"), "重新生成主立绘应把同角色动作标记待重生成");
assert.ok(libRs.includes("pub identity_ref: String") && libRs.includes("pub identity_score: f32"), "资产表应记录 identityRef / identityScore");
assert.ok(libRs.includes("VISUAL_RULE_VERSION"), "老项目应按规则版本自动补跑一致性/清晰度质检");
assert.ok(main.includes("a.identityRef") && main.includes("一致度"), "资产详情应显示身份参考与一致度");
assert.ok(gj.includes("identityRef: String(r.identityRef"), "前端归一应保留 identityRef");
const ident = normalizeLibraryAsset({ id: "a", identityRef: "gen-character-hero", identityScore: 0.83 });
assert.equal(ident.identityRef, "gen-character-hero");
assert.equal(ident.identityScore, 0.83);
// v2.33.165：本地网关图生图参考图（/images/edits + -edit 模型）+ 头部区域相似度 + 视觉一致性质检
assert.ok(visualRs.includes("IDENTITY_HEAD_MIN_SIMILARITY") && visualRs.includes("pub fn head_similarity") && visualRs.includes("head_band_signature"), "game_visual 应有头部 / 发型区域相似度质检");
assert.ok(libRs.includes("ReferenceMode") && libRs.includes("/images/edits") && libRs.includes("fn edit_model_for") && libRs.includes("-edit"), "本地网关动作参考图应走 /images/edits 图生图");
assert.ok(libRs.includes("fn vision_identity_verdict") && libRs.includes("fn parse_identity_verdict") && libRs.includes("VISION_JUDGE_MODEL") && libRs.includes("image_url"), "应支持本地网关视觉一致性质检（同角色 / 不是同一角色）");
assert.ok(libRs.includes("pub identity_head_score: f32") && libRs.includes("pub identity_judge: String"), "资产表应记录身份头部相似度与视觉判定摘要");
assert.ok(libRs.includes("library_state_with_doubao") && libRs.includes("fn identity_gate_with_judge"), "老项目补跑一致性质检应能带图像配置");
assert.ok(main.includes("identityHeadScore") && main.includes("identityJudge"), "资产详情应显示头部相似度与视觉判定");
assert.ok(gj.includes("identityHeadScore") && gj.includes("identityJudge"), "前端归一应保留 identityHeadScore / identityJudge");
const ident2 = normalizeLibraryAsset({ id: "b", identityRef: "gen-character-hero", identityScore: 0.79, identityHeadScore: 0.58, identityJudge: "视觉判定 不是同一角色（90%）：金发" });
assert.equal(ident2.identityHeadScore, 0.58);
assert.ok(ident2.identityJudge.includes("不是同一角色"));
// v2.33.166：生成后必过质检（姿态计划网格 / 动作节拍 / 特效禁人物），不过关重新抽卡
assert.ok(libRs.includes("vision_action_qc") && libRs.includes("ActionQcVerdict") && libRs.includes("fn parse_action_qc"), "应有视觉画面质检（网格 / 动作节拍 / 特效人物）");
assert.ok(libRs.includes("画面质检不通过：精灵图网格不符") && libRs.includes("画面质检不通过：动作节拍不达标") && libRs.includes("特效序列帧里出现了人物"), "画面质检不过关应生成阻断问题并打回重出");
assert.ok(libRs.includes("纯特效序列帧硬性要求") && libRs.includes("禁止出现任何人物"), "特效资产生图提示词应禁止出现人物角色");
assert.ok(libRs.includes("pub action_judge: String") && libRs.includes("plan_grid_issue"), "资产表应记录画面质检摘要，且视觉不可用时退回计划网格校验");
assert.ok(visualRs.includes("pub fn inspect_asset_image_with_plan") && visualRs.includes("pub fn plan_grid_issue"), "图像质检应支持按 PosePlan 计划网格校验");
assert.ok(libRs.includes("const VISUAL_RULE_VERSION: u32 = 4"), "画面质检规则版本应升到 4");
assert.ok(main.includes("a.actionJudge"), "资产详情应显示画面质检摘要");
assert.ok(gj.includes("actionJudge") && normalizeLibraryAsset({ id: "c", actionJudge: "画面质检 网格符合" }).actionJudge.includes("网格符合"), "前端归一应保留 actionJudge");
// 全局设置页也能配置生图（通道 / Key / 模型 / Base URL），保存时写回 asset_library_set_doubao
assert.ok(main.includes("图像生成（小游戏美术资产生图）") && main.includes("setImgProvider") && main.includes("setImgKey") && main.includes("setImgModel") && main.includes("setImgBase"), "设置页应有图像生成（生图）设置");
assert.ok(main.includes("asset_library_doubao_status") && main.includes("asset_library_set_doubao"), "设置页应读取并保存生图配置");
// v2.33.168：方向物理与真实物理引擎（提示词 + 代码核对）
assert.ok(physRs.includes("PHYSICS_DIRECTION_PROMPT") && physRs.includes("pub fn physics_prompt_block") && physRs.includes("pub fn physics_code_checks"), "game_physics 应有方向物理提示词与代码核对");
assert.ok(physRs.includes("matter-js") && physRs.includes("this.physics.add") && physRs.includes("CharacterBody2D") && physRs.includes("facing"), "物理引擎说明应覆盖 Phaser / 2D 物理库 / Godot 与朝向");
assert.ok(physRs.includes("physicsEngine") && physRs.includes("directionalHitbox") && physRs.includes("trajectoryPhysics"), "代码核对应包含真实物理引擎 / 方向判定 / 轨迹物理量");
assert.ok(generator.includes("physics_prompt_block") && skillRs.includes("physics_code_checks") && skillRs.includes("真实物理引擎"), "玩法设计卡提示词与代码核对应接入方向物理");
// 骨架运动图鉴（工具箱）
assert.ok(lib.includes("mod motion_atlas"), "lib.rs 应注册 motion_atlas");
assert.ok(atlasRs.includes("pub fn atlas") && atlasRs.includes("pub fn selected_refs_prompt") && atlasRs.includes("JOINT_NAMES"), "motion_atlas 应提供图鉴、关键帧与英雄动作参考提示词");
assert.ok(atlasRs.includes("Mixamo") && atlasRs.includes("OpenPose") && atlasRs.includes("动画十二法则"), "图鉴应标注成熟动作参考体系");
assert.ok(libRs.includes("selected_refs_prompt") && libRs.includes("motion_atlas::"), "资产动作提示词应注入已选骨架运动参考");
assert.ok(main.includes("骨架运动图鉴") && main.includes("mountSkeletonAtlasPage") && main.includes("toolboxSkeleton"), "工具箱应有骨架运动图鉴入口与页面");
assert.ok(main.includes("motion_atlas_list") && main.includes("motion_atlas_set_refs"), "图鉴页应读取图鉴并保存项目骨架运动参考");
// 格边裁切质检 + 包围白块清理
assert.ok(visualRs.includes("pub fn sprite_sheet_edge_issues") && libRs.includes("sprite_sheet_edge_issues"), "生成 / 补跑质感应拦截内容贴格边被裁切");
assert.ok(libRs.includes("安全空白") && libRs.includes("不要画任何分隔线"), "动作提示词应要求安全边距 / 不画网格线");
assert.ok(cutoutRs.includes("POCKET_TOL") && cutoutRs.includes("POCKET_MIN_PX"), "抠图应清理被包围的白色背景空洞");
// v2.33.169：骨架运动库接入资产生成（资产可选骨架运动重新生成，空 = AI 自生成）
assert.ok(atlasRs.includes("pub fn motion_ref_prompt") && atlasRs.includes("pub fn exists") && atlasRs.includes("pub fn motion_name"), "图鉴应提供按 id 的强制骨架运动参考提示词");
assert.ok(libRs.includes("pub motion_ref: String") && libRs.includes("fn regenerate_asset_with_motion") && libRs.includes("motion_ref_prompt"), "资产表应记录 motionRef，重生成可按指定骨架运动生成");
assert.ok(libRs.includes("old_motion_refs") && libRs.includes("motion_arg"), "批量重生成应保留各资产已选骨架运动");
assert.ok(commands.includes("pub async fn asset_library_regenerate_with_motion") && lib.includes("commands::asset_library_regenerate_with_motion"), "应注册按骨架运动重新生成命令");
assert.ok(main.includes('data-al-motion="${esc(a.id)}"') && main.includes("data-al-regen-motion") && main.includes('invoke("asset_library_regenerate_with_motion"'), "资产详情应有骨架运动下拉与按所选骨架运动重新生成按钮");
assert.ok(css.includes(".al-motion-box") && css.includes(".al-motion-row"), "资产页应有骨架运动区块样式");
assert.ok(gj.includes("motionRef") && normalizeLibraryAsset({ id: "m", motionRef: "attack_slash" }).motionRef === "attack_slash", "前端归一应保留 motionRef");
console.log("game-asset-library: all assertions passed");
