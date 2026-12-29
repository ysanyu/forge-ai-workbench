// UI 统一纪律回归（node tests/ui-discipline.test.js）：
// 1) 工具页详细描述统一收进「使用方式」提示（紧凑标题栏，不再有长副标题）；
// 2) 工具箱卡片等高；
// 3) 所有工具工作时退出工作区都进右下角后台浮窗；
// 4) 所有 Claude 对话框发送后立即清空输入框；思考过程只在「查看思考过程」弹窗展示，页面内不再展示；
// 5) 兴趣卡严格按资产风格生成资产 + 输入上方固定高度资产区 + 默认开启音效。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");
const commandsRs = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const libRs = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const interestRs = readFileSync(new URL("src-tauri/src/interest_card.rs", root), "utf8");
const studioRs = readFileSync(new URL("src-tauri/src/interest_card_studio.rs", root), "utf8");

// 1) 工具页标题栏：详细描述收进「使用方式」提示，页面里不再有 vt-page-subtitle
assert.ok(!main.includes("vt-page-subtitle"), "工具页不应再有长篇副标题（统一收进「使用方式」提示）");
assert.ok((main.match(/vt-tip-label">使用方式/g) || []).length >= 12, "各工具页（含 disk/IC/WC/画风志/骨架/UP 主/嗅探等）都应有「使用方式」提示");
assert.ok(css.includes(".vt-tip-pop") && /\.vt-tip-pop\s*\{[^}]*max-height/.test(css), "使用方式提示过长时应可滚动");
for (const marker of ['id="icPage"', 'id="wcPage"', 'id="frameAtlasPage"', 'id="diskPage"', 'id="skeletonPage"', 'id="ctPage"', 'id="rdPage"', 'id="wdPage"']) {
  assert.ok(main.includes(marker), `缺少工具页 ${marker}`);
}
// 每个工具页标题栏都带使用方式 tip（按页头片段粗略检查：页面 id 之前最近的 vt-page-head 段内出现 vt-tip-label）
for (const [id, pageId] of [["diskPage", "id=\"diskPage\""], ["icPage", "id=\"icPage\""], ["wcPage", "id=\"wcPage\""], ["frameAtlasPage", "id=\"frameAtlasPage\""], ["skeletonPage", "id=\"skeletonPage\""], ["ctPage", "id=\"ctPage\""], ["rdPage", "id=\"rdPage\""], ["wdPage", "id=\"wdPage\""]]) {
  const at = main.indexOf(pageId);
  assert.ok(at > 0, `缺少 ${id}`);
  const headEnd = main.indexOf("vt-page-body", at);
  const head = main.slice(at, headEnd > at ? headEnd : at + 6000);
  assert.ok(head.includes("vt-tip-label") && head.includes("使用方式"), `${id} 页头缺少「使用方式」提示`);
}

// 2) 工具箱卡片等高
const toolboxGridCss = css.slice(css.indexOf(".toolbox-grid {"), css.indexOf(".toolbox-card {"));
assert.ok(toolboxGridCss.includes("grid-auto-rows: 1fr"), "工具箱网格行高应一致");
const toolboxCardCss = css.slice(css.indexOf(".toolbox-card {"), css.indexOf(".toolbox-card:hover"));
assert.ok(toolboxCardCss.includes("aspect-ratio: 1 / 1") && toolboxCardCss.includes("overflow: hidden"), "工具箱卡片应为等高方形且裁掉溢出");
const toolboxDescCss = css.slice(css.indexOf(".toolbox-desc {"), css.indexOf(".toolbox-card-more {"));
assert.ok(toolboxDescCss.includes("height: 49.5px") && toolboxDescCss.includes("-webkit-line-clamp: 3"), "工具箱描述应固定三行高度保证卡片等高");
assert.ok(smoke.includes("工具箱卡片应等高"), "冒烟应校验工具箱卡片等高");

// 3) 右下角后台浮窗：所有工具工作时退出工作区都进浮窗
const bgStart = main.indexOf("function bgToolTasks()");
const bgEnd = main.indexOf("function bgProjectTasks()");
const bg = main.slice(bgStart, bgEnd);
for (const key of ["tool:video", "tool:blender", "tool:creator", "tool:sculta", "tool:radar", "tool:ic:", "tool:wc:", "tool:za:chat", "tool:za:probe", "tool:za:export", "tool:wd:import", "tool:wd:model", "tool:wd:tryon", "tool:disk:scan", "tool:disk:clean", "tool:character-qa", "tool:animation", "tool:mocap-health", "tool:motion-gate", "tool:motion-import-gate"]) {
  assert.ok(bg.includes(key), `后台浮窗缺少 ${key} 任务来源`);
}
assert.ok(main.includes("DISK_STATE = state"), "磁盘工具状态需暴露给后台浮窗");
assert.ok(smoke.includes("后台浮窗") && smoke.includes("27i2-后台浮窗-兴趣卡协作中"), "冒烟应验证工具工作时退出进入浮窗");

// 4) Claude 输入框发送后立即清空
assert.ok(main.includes('input.value = "";'), "项目对话发送后应清空输入框");
const protoFn = main.slice(main.indexOf("function doProtoEdit("), main.indexOf("function updateProtoEditButton("));
assert.ok(protoFn.includes('p.editText = "";') && protoFn.includes('input.value = "";'), "原型修改发送后应清空输入框");
const uiFn = main.slice(main.indexOf("async function doUIPageTask("), main.indexOf("async function doUIReplicate("));
assert.ok(uiFn.includes('u.pageInstruction = "";'), "UI 单页修改发送后应清空输入框");
const icChatFn = main.slice(main.indexOf("const runChat = async () => {"), main.indexOf("const runChat = async () => {") + 4000);
assert.ok(icChatFn.includes('st.chatInput = "";'), "兴趣卡 Claude 输入发送后应立即清空");
const wcStart = main.indexOf("const runChat = async () => {", main.indexOf("function mountWorldCreatorPage"));
assert.ok(wcStart > 0, "找不到造世界 runChat");
const wcChatFn = main.slice(wcStart, wcStart + 6000);
assert.ok(wcChatFn.includes('st.chatInput = "";'), "造世界 Claude 输入发送后应立即清空");
// 各工具输入（视频 / Blender / Sculta / UP 主 / 嗅探）发送后立即清空
for (const [fn, marker] of [
  ["const doParse = async () => {", "video"],
  ["const doGenerate = async () => {", "blender/sculta"],
  ["const doAnalyze = async () => {", "creator"],
  ["const doSearch = async () => {", "radar"],
]) {
  const idx = main.indexOf(fn);
  assert.ok(idx > 0, `缺少工具发送函数 ${marker}`);
  const seg = main.slice(idx, idx + 900);
  assert.ok(seg.includes('st.input = "";'), `${marker} 发送后应立即清空输入框`);
}

// 5) 思考过程：统一「查看思考过程」按钮 + 弹窗；页面内不再展示
assert.ok(main.includes("function openThinkingModal(") && main.includes("function updateThinkModal("), "缺少统一思考过程弹窗");
assert.ok(main.includes("id=\"thinkModalBody\"") && main.includes("THINK_MODAL"), "弹窗应实时刷新思考内容");
for (const src of ["chat", "proto", "ui", "ic", "wc", "za", "tapdfix", "codereview"]) {
  assert.ok(main.includes(`data-think-open="${src}"`), `缺少 ${src} 的「查看思考过程」入口`);
  assert.ok(main.includes(`case "${src}":`), `thinkModalSource 缺少 ${src}`);
}
assert.ok(css.includes(".think-modal") && css.includes(".think-modal-body"), "缺少思考过程弹窗样式");
// 页面内不得再渲染思考过程块
assert.ok(!main.includes("${thinkHtml(m)}"), "对话消息内不应再渲染思考过程块");
assert.ok(!main.includes('id="protoProgThink"') && !main.includes('id="uiProgThink"'), "原型 / UI 进度面板内不应再展示思考过程");
assert.ok(!main.includes('class="ic-thinking"') && !main.includes('id="wcThinkingPre"'), "兴趣卡 / 造世界展示区不应再内联思考过程");
assert.ok(!main.includes('id="fThinkBody"') && !main.includes("crp-think"), "缺陷修复 / 代码审查面板不应再内联思考过程");
assert.ok(!main.includes('<details class="think-block"'), "进度浮层不应再有 think-block");
assert.ok(smoke.includes("查看思考过程弹窗") && smoke.includes("页面内不再展示思考过程"), "冒烟应覆盖思考过程弹窗与页面内隐藏");

// 6) 兴趣卡：严格按资产风格生成资产 + 输入上方固定高度资产区 + 默认开启音效
assert.ok(interestRs.includes("必须严格按这份资产风格预设生成"), "chat 提示词必须强制严格按资产风格生成");
assert.ok(interestRs.includes("默认开启音效"), "chat 提示词必须默认开启音效");
assert.ok(interestRs.includes("BgmConfig.auto_play=true"), "默认开启音效应覆盖 BGM 自动播放");
assert.ok(studioRs.includes("必须严格遵循的资产风格预设"), "素材生图提示词必须强制按资产风格");
assert.ok(studioRs.includes("pub fn design_assets(") && commandsRs.includes("pub async fn interest_card_design_assets(") && libRs.includes("commands::interest_card_design_assets,"), "缺少 design-src 素材只读扫描命令");
assert.ok(main.includes('invoke("interest_card_design_assets"'), "兴趣卡协作页应读取工程 design-src 素材");
assert.ok(main.includes('id="icEffectAssets"') && main.includes("const loadEffectAssets = async") && main.includes("const renderEffectAssets = () =>"), "缺少展示效果上方资产区加载 / 渲染");
const effectAssetsCss = css.slice(css.indexOf(".ic-effect-assets {"), css.indexOf(".ic-effect-assets-head {"));
assert.ok(effectAssetsCss.includes("height: 112px") && effectAssetsCss.includes("overflow: hidden"), "资产区应固定高度");
assert.ok(css.includes(".ic-effect-assets-scroll {") && css.includes("overflow-y: auto"), "资产区超出应滚动");
assert.ok(smoke.includes("case \"interest_card_design_assets\":") && smoke.includes("资产区应固定高度"), "冒烟应覆盖资产区");

// 7) 零生图动画：工具页 / 零生图 / 自检 / 输入清空 / 导出不绕过自检
{
  const zeroRs = readFileSync(new URL("src-tauri/src/zero_anim.rs", root), "utf8");
  const zaMod = readFileSync(new URL("src/zero-anim.js", root), "utf8");
  assert.ok(main.includes('id="zaPage"') && main.includes('vt-tip-label">使用方式') && main.includes('id="zaBody"'), "零生图动画页应使用 vt-page-head + vt-tip + vt-page-body.vt-stack");
  assert.ok(main.includes('id="toolboxZeroAnim"') && main.includes("零生图动画"), "工具箱缺少零生图动画卡片");
  assert.ok(main.includes('S.toolPage === "zero-anim"') && main.includes("mountZeroAnimPage"), "缺少零生图动画路由 / 页面");
  assert.ok(main.includes('data-think-open="za"'), "零生图动画缺少查看思考过程入口");
  const startChat = main.slice(main.indexOf("async function zeroAnimStartChat"), main.indexOf("function zeroAnimSelectWork"));
  assert.ok(startChat.includes('st.chatInput = "";'), "零生图动画 Claude 输入发送后应立即清空");
  const sendFn = main.slice(main.indexOf("function zeroAnimSend"), main.indexOf("function zeroAnimStartExport"));
  assert.ok(sendFn.includes("zeroAnimStartChat"), "发送应走 zeroAnimStartChat");
  const exportFn = main.slice(main.indexOf("function zeroAnimStartExport"), main.indexOf("async function zeroAnimFinishExport"));
  assert.ok(exportFn.includes("if (!st.probe || !st.probe.ok)"), "导出前必须要求自检通过（不能把空白当成功）");
  const zaMount = main.slice(main.indexOf("function mountZeroAnimPage"), main.indexOf("function toolboxPageHtml"));
  assert.ok(zaMount.includes('sandbox", "allow-scripts"') && !zaMount.includes("allow-same-origin"), "预览 iframe 只能 sandbox allow-scripts，不能加 allow-same-origin");
  assert.ok(main.includes("data:text/html;charset=utf-8;base64,"), "预览 iframe 应用 data:text/html URL，不用 srcdoc");
  assert.ok(zeroRs.includes("default-src 'none'") && zeroRs.includes("connect-src 'none'"), "预览 HTML 必须注入严格 CSP（禁网络）");
  assert.ok(zeroRs.includes("Math.random(") && zaMod.includes("minDiff"), "静态检查应拦截 Math.random 等不确定源");
  assert.ok(zeroRs.includes("零生图") && zeroRs.includes("不调用任何图像生成"), "Claude 提示词必须写清零生图约束");
  assert.ok(smoke.includes("#toolboxZeroAnim") && smoke.includes("#zaPage"), "冒烟应覆盖零生图动画工具页");
}

// 8) 懒人电子衣柜：AI 生图专属模特 + AI 真实试穿（贴合身体、方向正确）+ 照片自动拆解归档
{
  const wdMod = readFileSync(new URL("src/wardrobe.js", root), "utf8");
  const wdArt = readFileSync(new URL("src/wardrobe-art.js", root), "utf8");
  const wdRs = readFileSync(new URL("src-tauri/src/wardrobe.rs", root), "utf8");
  assert.ok(main.includes('id="wdPage"') && main.includes("mountWardrobePage"), "缺少电子衣柜页面");
  assert.ok(main.includes('id="toolboxWardrobe"') && main.includes("懒人电子衣柜"), "工具箱缺少懒人电子衣柜卡片");
  assert.ok(main.includes('S.toolPage === "wardrobe"'), "缺少电子衣柜路由");
  assert.ok(main.includes("tool:wd:import") && main.includes("tool:wd:model") && main.includes("tool:wd:tryon"), "后台浮窗缺少电子衣柜拆解 / 生成模特 / AI 试穿任务");
  const wdMount = main.slice(main.indexOf("function mountWardrobePage"), main.indexOf("function toolboxPageHtml"));
  assert.ok(wdMount.includes("vt-tip-label") && wdMount.includes("使用方式"), "电子衣柜页头缺少「使用方式」提示");
  const wdLogic = main.slice(main.indexOf("function wardrobeUiState()"), main.indexOf("function toolboxPageHtml"));
  assert.ok(wdLogic.includes('invoke("wardrobe_tryon"') && wdLogic.includes('invoke("wardrobe_model_generate"'), "试衣必须走 AI 试穿 / 模特生图命令");
  assert.ok(!wdArt.includes("drawMannequin") && wdArt.includes("drawWardrobeArt") && wdArt.includes("fitPhotoRect"), "画布应展示 AI 模特 / 试穿成片而不是手绘骨架");
  assert.ok(wdMod.includes("autoMatchOutfit") && wdMod.includes("toggleSelection") && wdMod.includes("profileFromForm") && wdMod.includes("tryonSelectionIds"), "缺少本地自动搭配 / 槽位选择 / 试穿选品逻辑");
  assert.ok(wdRs.includes("pub fn import_photo_in") && wdRs.includes("pub fn wardrobe_cutout") && wdRs.includes("pub fn vision_available"), "缺少照片拆解 / 抠图 / 本机视觉能力");
  assert.ok(wdRs.includes("pub fn model_generate_in") && wdRs.includes("pub fn tryon_in") && wdRs.includes("pub fn tryon_prompt") && wdRs.includes("pub fn wearing_instruction"), "缺少 AI 生图模特 / AI 试穿（含穿法方向提示词）");
  assert.ok(/[^:\n]sources[^\n]*trash|trash[^\n]*sources/.test("") || (wdRs.includes("sources") && wdRs.includes("trash") && wdRs.includes("rename")), "移出衣柜只能移动应用生成产物、保留原图副本（不删用户文件）");
  assert.ok(css.includes(".wd-stage") && css.includes("#wdComposePane") && css.includes(".wd-grid") && css.includes(".wd-tryon-note"), "缺少电子衣柜样式");
  assert.ok(main.includes("showWdH5Modal") && main.includes("wdH5Strip") && main.includes("wdH5ModalCopy") && main.includes("wdH5Open"), "手机访问地址必须常驻可复制（弹窗 + 页面地址条），不能只在 toast 里一闪而过");
  assert.ok(main.includes("wdTunnelStart") && main.includes("wdTunnelStop") && main.includes("wdTunnelProvider") && main.includes("wdH5ModalTunnelUrl"), "外网访问（内网穿透）必须在 Forge 工具内可开启 / 关闭并显示公网地址");
  assert.ok(smoke.includes("#toolboxWardrobe") && smoke.includes("case \"wardrobe_state\":"), "冒烟应覆盖电子衣柜工具页与桩");
}

console.log("ui-discipline tests passed");
