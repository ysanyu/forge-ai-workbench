// UI 统一纪律回归（node tests/ui-discipline.test.js）：
// 1) 工具页详细描述统一收进「使用方式」提示（紧凑标题栏，不再有长副标题）；
// 2) 工具箱卡片等高；
// 3) 所有工具工作时退出工作区都进右下角后台浮窗；
// 4) 所有 Claude 对话框发送后立即清空输入框；思考过程只在「查看思考过程」弹窗展示，页面内不再展示；
// 5) 兴趣卡严格按资产风格生成资产 + 输入上方固定高度资产区 + 默认开启音效；
// 11) 项目铁律 · UI 要求（界面信息克制）写进原型 / UI 设计 / 兴趣卡 / 造世界 / 小游戏 UI 提示词。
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
assert.ok(toolboxCardCss.includes("min-height: 232px") && toolboxCardCss.includes("overflow: hidden"), "工具箱卡片应等高（加高列表）且裁掉溢出");
const toolboxDescCss = css.slice(css.indexOf(".toolbox-desc {"), css.indexOf(".toolbox-card-more {"));
assert.ok(toolboxDescCss.includes("height: 66px") && toolboxDescCss.includes("-webkit-line-clamp: 4"), "工具箱描述应固定四行高度，避免描述被截断");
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
  assert.ok(main.includes("wdModelDesc") && main.includes("wdModelList") && main.includes("uploadModel") && main.includes("switchModel"), "电子衣柜：生成模特可描述形象特征 + 上传自传照片当模特 + 切换模特（桌面）");
  assert.ok(main.includes("wdClosetTabs") && main.includes("wd-season-block") && main.includes("wd-color-pick") && main.includes("wdOpenLightbox"), "我的衣柜：系统默认 / 用户生成 tab + 左侧分类 + 右侧季节分组 + 调主色 + 点图放大（桌面）");
  const h5ui = readFileSync(new URL("src-tauri/resources/wardrobe-h5/h5.js", root), "utf8");
  assert.ok(h5ui.includes("modelDesc") && h5ui.includes("uploadModel") && h5ui.includes("switchModel") && h5ui.includes("paneLikes") && h5ui.includes("toggleLike"), "手机 H5：支持形象特征生成 / 上传照片当模特 / 切换模特 / 我的喜欢");
  assert.ok(h5ui.includes("closetTab") && h5ui.includes("SEASON_ORDER") && h5ui.includes("color-pick") && h5ui.includes("openLightbox"), "手机 H5：系统默认 / 用户生成 + 季节分组 + 调主色 + 点击放大");
  assert.ok(h5ui.includes('S.tryonStatus === "ok" && !!S.tryonUrl && !S.tryonImgReady'), "手机 H5：AI 试穿 loading 必须持续到换装（新图加载）完成");
  assert.ok(wdRs.includes("recolor_garment") && main.includes("recolored"), "电子衣柜：选色应立即给衣服图片改色，试穿用新颜色");
  assert.ok(main.includes("deleteModel") && h5ui.includes("removeModel") && wdRs.includes("model_remove_in"), "电子衣柜：模特允许删除（桌面 + 手机 H5）");
  assert.ok(h5ui.includes("tryonServerKey") && h5ui.includes("res.key"), "手机 H5 点喜欢必须用后端 tryon key");
  assert.ok(readFileSync(new URL("src/wardrobe.js", root), "utf8").includes("currentSeasonBucket"), "自动搭配参考当前季节");
  // 懒人化妆：工具页（紧凑页头 + 使用方式 tip）、一键换色、脸部特写默认 + 放大看全身、归档为衣柜模特、手机默认选择页
  assert.ok(main.includes('id="toolboxMakeup"') && main.includes('id="muPage"') && main.includes("function mountMakeupPage"), "缺少懒人化妆工具页");
  assert.ok(main.includes("使用方式") && main.includes("makeupSvg") && main.includes("makeup_set_color") && main.includes("makeup_archive"), "懒人化妆应支持一键换色与归档为衣柜模特");
  assert.ok(main.includes("makeup-brush.js") && main.includes("mu-canvas") && main.includes("makeup_save_painting") && main.includes("保存手绘妆造"), "懒人化妆应支持画布画笔实时上妆 + 保存手绘妆造");
  assert.ok(/\.mu-stage\s*\{[^}]*aspect-ratio:\s*3\s*\/\s*2/.test(css) && /\.mu-canvas\s*\{[^}]*touch-action:\s*none/.test(css), "妆造预览默认只显示上半身（3:2 画布），放大才看全身照");
  const h5index = readFileSync(new URL("src-tauri/resources/wardrobe-h5/index.html", root), "utf8");
  assert.ok(h5index.includes('id="homeScreen"') && h5index.includes('data-home="makeup"') && h5index.includes('data-home="wardrobe"') && h5ui.includes('chooseMode("home")'), "手机 H5 默认进入选择页（妆造 / 换装）");
  assert.ok(h5ui.includes("renderMakeupPane") && h5ui.includes("makeup/state") && h5ui.includes("mu-canvas") && h5ui.includes("makeup-brush.js"), "手机 H5 支持懒人化妆（上半身画布 + 手指画笔实时上妆）");
  // 懒人衣柜画布去掉默认相框、高度占满
  const wdArtOut = readFileSync(new URL("src/wardrobe-art.js", root), "utf8");
  assert.ok(wdArtOut.includes("ai-tryon-full-bleed") && wdArtOut.includes("PHOTO_INNER = { x: 0, y: 0, w: WARDROBE_ART.w, h: WARDROBE_ART.h }"), "衣柜画布应去掉默认边框、全幅展示");
  assert.ok(main.includes("wdH5ModalTunnelToken") && main.includes("wdH5ModalTunnelStart") && main.includes("wdH5ModalTunnelStop") && main.includes("wdH5ModalTunnelUrl"), "cpolar 内网穿透必须在手机访问弹窗内可填令牌 / 获取外网地址 / 关闭并显示公网地址");
  assert.ok(!main.includes('id="wdTunnelCard"') && !main.includes('id="wdTunnelProvider"'), "工具设置里不再放内网穿透卡片（已挪进手机访问弹窗）");
  assert.ok(smoke.includes("#toolboxWardrobe") && smoke.includes("case \"wardrobe_state\":"), "冒烟应覆盖电子衣柜工具页与桩");
}

// 9) 侧栏 WorkBuddy 管理面板：任务中心上方入口 + 紧凑页头 / 使用方式 tip + 独立滚动区 + 删除二次确认 + 自动成长计划 + 本机隐私
{
  const wbRs = readFileSync(new URL("src-tauri/src/workbuddy_panel.rs", root), "utf8");
  const sbStart = main.indexOf('<div class="sidebar-foot">');
  const sbEnd = main.indexOf("</aside>", sbStart);
  const sidebar = main.slice(sbStart, sbEnd);
  const wbAt = sidebar.indexOf('id="workbuddyPanelBtn"');
  const tcAt = sidebar.indexOf('id="taskCenterBtn"');
  assert.ok(wbAt > 0 && wbAt < tcAt, "WorkBuddy 面板入口必须在侧栏「任务中心」上方");
  assert.ok(main.includes('id="wbPage"') && main.includes('S.toolPage === "workbuddy"') && main.includes("mountWorkbuddyPanelPage(host)"), "缺少 WorkBuddy 管理面板路由 / 页面");
  const wbMount = main.slice(main.indexOf("function mountWorkbuddyPanelPage"), main.indexOf("function toolboxPageHtml"));
  assert.ok(wbMount.includes('vt-page-head wb-head') && wbMount.includes('vt-tip-label">使用方式'), "WorkBuddy 面板页头必须是紧凑标题栏 + 「使用方式」提示");
  assert.ok(!main.slice(main.indexOf('id="wbPage"'), main.indexOf("function mountWorkbuddyPanelPage")).includes("vt-page-subtitle"), "WorkBuddy 面板不得使用多行副标题");
  assert.ok(main.includes('<div class="vt-page-body vt-stack wb-body">') && main.includes('<div class="wb-scroll" id="wbScroll">'), "主区域必须 vt-page-body.vt-stack + 独立滚动容器");
  assert.ok(/\.wb-scroll\s*\{[^}]*overflow-y:\s*auto/.test(css) && /\.wb-page \.btn-sm\s*\{[^}]*height:\s*30px/.test(css), "滚动区可滚动、按钮 / 输入框统一 30px 高度");
  assert.ok(main.includes("wbDeleteSteps") && main.includes("第 ${WB_STATE.delStep} / 2 步确认") && main.includes('box.querySelector("#wbModalCancel")?.focus?.()'), "删除账号必须二次确认且默认焦点在取消");
  assert.ok(main.includes('invoke("workbuddy_panel_account_remove", { uid: acc.uid, confirmed: true })') && wbRs.includes("if !confirmed {"), "删除账号前端二次确认 + 后端 confirmed 校验");
  assert.ok(main.includes('data-wb-act="schedule-all-on"') && main.includes('data-wb-sch="${esc(item.key)}"') && main.includes('data-wb-run="growth_run"'), "缺少自动成长计划开关 / 一键开启 / 立即执行");
  assert.ok(main.includes('data-wb-act="login-start"') && main.includes("data-wb-tab=\"apikey\"") && main.includes("wbPollLoginOnce"), "缺少添加账号（OAuth 授权轮询 / API Key）");
  assert.ok(main.includes('tool:wb:run') && main.includes('tool:wb:login'), "后台浮窗缺少 WorkBuddy 面板任务来源");
  assert.ok(main.includes('id="wbCreditsCard"') && ["积分总览", "总积分", "今日领取积分", "今日消耗积分"].every((x) => main.includes(x)), "WorkBuddy 面板必须展示总积分 / 今日领取积分 / 今日消耗积分");
  assert.ok(wbRs.includes("sum_account_credits") && wbRs.includes("summarize_balance_history") && wbRs.includes("balance_history?days=1") && wbRs.includes("credit_history?limit=1000"), "积分今日汇总走余额每日采样并回退积分变动明细");
  assert.ok(wbRs.includes(".no_proxy()") && wbRs.includes("http://127.0.0.1:{}") && wbRs.includes("impl std::fmt::Debug for PanelConfig"), "Rust 侧只访问 127.0.0.1、不走代理、Debug 脱敏 api_key");
  const sanitizeFn = wbRs.slice(wbRs.indexOf("pub fn sanitize_account"), wbRs.indexOf("pub fn sanitize_overview"));
  assert.ok(!sanitizeFn.includes("token_usage") && !sanitizeFn.includes("access_token"), "状态白名单不得带 token_usage / 凭证");
  assert.ok(smoke.includes("def run_workbuddy_panel_smoke") && smoke.includes("WorkBuddy 管理面板入口应在侧栏底部任务中心上方") && smoke.includes("删除确认框默认焦点必须在「取消」"), "冒烟应覆盖 WorkBuddy 面板入口 / 进程可视化 / 添加账号 / 删除二次确认 / 自动成长计划");
}

// 10) 线上发布构建隐藏任务中心（本机 local_update / 开发 / 测试保留）
{
  const viteCfg = readFileSync(new URL("vite.config.js", root), "utf8");
  const wf = readFileSync(new URL(".github/workflows/release.yml", root), "utf8");
  assert.ok(viteCfg.includes("__FORGE_PUBLIC_BUILD__") && viteCfg.includes('FORGE_PUBLIC_BUILD === "1"'), "vite.config.js 应注入线上发布构建标志 __FORGE_PUBLIC_BUILD__");
  assert.ok(wf.includes('FORGE_PUBLIC_BUILD: "1"'), "GitHub Actions 线上发布 workflow 应设置 FORGE_PUBLIC_BUILD=1");
  assert.ok(main.includes("const FORGE_PUBLIC_BUILD = typeof __FORGE_PUBLIC_BUILD__ !== \"undefined\" && !!__FORGE_PUBLIC_BUILD__;"), "main.js 应读取构建标志（未定义时默认本机可见）");
  assert.ok(main.includes("${FORGE_PUBLIC_BUILD ? \"\" : `<button class=\"tool-lib-head"), "公开构建侧栏不应渲染任务中心按钮");
  assert.ok(main.includes("if (FORGE_PUBLIC_BUILD && (S.toolPage === \"tasks\" || S.toolPage === \"tool-jobs\")) S.toolPage = \"\";"), "公开构建应拦截任务中心 / 工具任务路由");
  const openTc = main.slice(main.indexOf("function openTaskCenter(open) {"), main.indexOf("function openTaskCenter(open) {") + 220);
  assert.ok(openTc.includes("if (FORGE_PUBLIC_BUILD)") && openTc.includes('S.toolPage = ""'), "公开构建 openTaskCenter 应回到工具库");
}

// 11) 项目铁律 · UI 要求（界面信息克制）：写进原型 / UI 设计 / 兴趣卡 / 造世界 / 小游戏 UI 提示词
{
  const uiRuleRs = readFileSync(new URL("src-tauri/src/ui_rule.rs", root), "utf8");
  const protoRs = readFileSync(new URL("src-tauri/src/prototype.rs", root), "utf8");
  const uiDesignRs = readFileSync(new URL("src-tauri/src/ui_design.rs", root), "utf8");
  const wcRs = readFileSync(new URL("src-tauri/src/world_creator.rs", root), "utf8");
  const gameAssetRs = readFileSync(new URL("src-tauri/src/game_asset_library.rs", root), "utf8");
  for (const phrase of ["减少多余的辅助文字", "减少重复说明", "让布局承担信息传达", "把界面空间留给核心功能"]) {
    assert.ok(uiRuleRs.includes(phrase), `ui_rule.rs 应包含用户原文要点：${phrase}`);
  }
  assert.ok(uiRuleRs.includes("【界面信息克制（项目硬性 UI 规范）】"), "规范块需有统一标题标记（【界面信息克制（项目硬性 UI 规范）】）");
  assert.ok(libRs.includes("mod ui_rule;"), "lib.rs 应注册 ui_rule 模块");
  assert.ok(protoRs.includes("crate::ui_rule::block()"), "原型提示词（prototype.rs need_first_lead）应注入界面信息克制规范");
  assert.ok(uiDesignRs.includes("crate::ui_rule::block()"), "UI 设计 / 复刻提示词（ui_design.rs design_quality_guide）应注入界面信息克制规范");
  assert.ok(interestRs.includes("ui_rule = crate::ui_rule::block()"), "兴趣卡协作提示词应注入界面信息克制规范");
  assert.ok(wcRs.includes("ui_rule = crate::ui_rule::block()"), "造世界协作提示词应注入界面信息克制规范");
  assert.ok(gameAssetRs.includes("crate::ui_rule::block()"), "小游戏 UI 设计稿提示词应注入界面信息克制规范");
}

console.log("ui-discipline tests passed");
