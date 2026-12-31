// 工具库 · 抖音兴趣卡（interest-card-cli）回归（node tests/interest-card.test.js）。
// 覆盖：环境 / 状态归一、列表格式（最多 10 张）、登录结果引导（userMessage 原样、previousAttempt、二维码、错误引导）、
// 安装结果（ok:false 带 installCommand 原样保留）、源码守卫（命令注册 / 工具箱入口 / 工具页 / 冒烟桩 / 样式）。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  CARD_PAGE_LIMIT,
  GUIDE_URL,
  IC_STEPS,
  formatCardLine,
  loginGuide,
  loginStatusLabel,
  normalizeCardList,
  normalizeEnv,
  normalizeInstallResult,
  normalizeInterestState,
  normalizeLoginResult,
  recentCards,
  summarizeEnv,
} from "../src/interest-card.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const libRs = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const commandsRs = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const interestRs = readFileSync(new URL("src-tauri/src/interest_card.rs", root), "utf8");
const studioRs = readFileSync(new URL("src-tauri/src/interest_card_studio.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");
const entryImport = readFileSync(new URL("tests/entry-import.test.js", root), "utf8");

// 1) 流程步骤与常量
assert.equal(IC_STEPS.length, 6);
assert.deepEqual(IC_STEPS.map((s) => s.id), ["env", "install", "login", "skill", "cards", "chat"]);
assert.ok(GUIDE_URL.includes("?c=zhendi"), "指南链接必须带渠道码 ?c=zhendi");
assert.equal(CARD_PAGE_LIMIT, 10);

// 2) 环境检查归一 + 汇总
const env = normalizeEnv({
  ok: false,
  items: [
    { id: "node", label: "Node.js", ok: true, detail: "v22.22.2", next: "" },
    { id: "cli", label: "interest-card-cli", ok: false, detail: "尚未安装", next: "点击一键安装" },
  ],
  installed: false,
  minNodeMajor: 22,
});
assert.equal(env.items.length, 2);
assert.equal(env.minNodeMajor, 22);
assert.equal(env.items[1].next, "点击一键安装");
const sum = summarizeEnv(env);
assert.equal(sum.total, 2);
assert.equal(sum.ok, 1);
assert.equal(sum.failed, 1);
assert.equal(sum.ready, false);
assert.deepEqual(sum.failedLabels, ["interest-card-cli"]);
assert.equal(summarizeEnv({ ok: true, items: [{ id: "a", label: "A", ok: true }] }).ready, true);

// 3) 状态归一（env / saved / localProjects / 默认值）
const st = normalizeInterestState({
  env,
  installed: false,
  saved: {
    entrySkill: "~/.agents/skills/douyin-interest-card-cli/SKILL.md",
    cliVersion: "1.2.3",
    skillAgents: ["claude", "", "codex"],
    channel: "zhendi",
    installedAt: 123,
    pulledProjects: [{ id: "p1", name: "咖啡因知识卡", url: "u", updatedAtText: "2 小时前", dir: "/tmp/p1", pulledAt: 9 }],
  },
  localProjects: [{ id: "", name: "coffee", dir: "/tmp/coffee", source: "scanned", exists: true }],
  guideUrl: GUIDE_URL,
  channel: "zhendi",
  workDir: "/tmp/ForgeInterestCards",
});
assert.equal(st.installed, false);
assert.equal(st.saved.entrySkill, "~/.agents/skills/douyin-interest-card-cli/SKILL.md");
assert.deepEqual(st.saved.skillAgents, ["claude", "codex"]);
assert.equal(st.saved.pulledProjects.length, 1);
assert.equal(st.localProjects[0].name, "coffee");
assert.equal(st.localProjects[0].source, "scanned");
assert.equal(st.workDir, "/tmp/ForgeInterestCards");
// 空输入不崩 + 默认指南 / 渠道码
const empty = normalizeInterestState(null);
assert.equal(empty.guideUrl, GUIDE_URL);
assert.equal(empty.channel, "zhendi");
assert.equal(empty.env.items.length, 0);
assert.equal(empty.saved.pulledProjects.length, 0);

// 4) 列表展示：`1. [<name>](<url>)（<updatedAtText>）`，最多 10 张
assert.equal(
  formatCardLine({ name: "咖啡因知识卡", url: "https://creator.douyin.com/card/p1", updatedAtText: "2 小时前" }, 0),
  "1. [咖啡因知识卡](https://creator.douyin.com/card/p1)（2 小时前）"
);
assert.equal(formatCardLine({ name: "无链接卡" }, 1), "2. 无链接卡");
const many = Array.from({ length: 14 }, (_, i) => ({ id: `p${i}`, name: `卡${i}`, url: `https://x/${i}`, updatedAtText: "刚刚" }));
assert.equal(recentCards(many).length, 10);
assert.equal(recentCards(many).at(-1).id, "p9");

const list = normalizeCardList({
  ok: true,
  projects: [{ id: "p1", name: "咖啡因知识卡", url: "https://creator.douyin.com/card/p1", updatedAtText: "2 小时前" }],
  count: 1,
  total: null,
  page: 2,
  keyword: "咖啡",
  hasMore: true,
});
assert.equal(list.page, 2);
assert.equal(list.keyword, "咖啡");
assert.equal(list.hasMore, true);
assert.equal(list.projects[0].name, "咖啡因知识卡");
assert.equal(normalizeCardList(null).projects.length, 0);

// 5) 登录结果：userMessage 原样保留；授权链接 / 过期时间 / previousAttempt / 二维码 / 取消 / 错误
const authMsg =
  "请先在已登录抖音创作者中心的浏览器里打开 https://creator.douyin.com/creator-micro/ai-application/auth?ticket=abc&from=cli ，在「授权兴趣卡 CLI 登录」弹窗里点击「确认授权」。";
const awaiting = normalizeLoginResult({
  ok: true,
  status: "awaiting_authorization",
  userMessage: authMsg,
  authUrl: "https://creator.douyin.com/creator-micro/ai-application/auth?ticket=abc&from=cli",
  expiresAtText: "10 分钟内有效",
  previousAttempt: { status: "expired", message: "上一次链接已过期" },
});
assert.equal(awaiting.status, "awaiting_authorization");
assert.equal(awaiting.userMessage, authMsg, "userMessage 必须原样保留");
assert.ok(awaiting.authUrl.startsWith("https://creator.douyin.com/"));
assert.equal(awaiting.expiresAtText, "10 分钟内有效");
assert.equal(awaiting.previousAttempt.status, "expired");
const g1 = loginGuide(awaiting);
assert.equal(g1.tone, "wait");
assert.equal(g1.text, authMsg, "引导文案必须原样展示 userMessage，不改写");
assert.equal(loginStatusLabel(awaiting.status), "等待浏览器确认授权");

const qr = normalizeLoginResult({
  ok: true,
  status: "awaiting_scan",
  qrImagePath: "/tmp/qr.png",
  qrDataUrl: "data:image/png;base64,AAAA",
  expiresAtText: "5 分钟",
});
assert.equal(qr.status, "awaiting_scan");
assert.ok(qr.qrDataUrl.startsWith("data:image/png;base64,"));
assert.equal(loginGuide(qr).tone, "wait");
assert.equal(loginStatusLabel(qr.status), "等待抖音 App 扫码确认");

const logged = normalizeLoginResult({ ok: true, status: "logged_in" });
assert.equal(loginStatusLabel(logged.status), "已登录");
assert.equal(loginGuide(logged).tone, "ok");

const cancelled = normalizeLoginResult({ ok: true, status: "cancelled" });
assert.equal(cancelled.status, "cancelled");
assert.equal(loginGuide(cancelled).tone, "muted");

const bad = normalizeLoginResult({
  ok: false,
  status: "error",
  error: "无法启动浏览器",
  errorCode: "BROWSER_LAUNCH_FAILED",
  hint: "请改用授权链接登录",
});
const gb = loginGuide(bad);
assert.equal(gb.tone, "error");
assert.ok(gb.text.includes("无法启动浏览器") && gb.text.includes("请改用授权链接登录"), gb.text);
assert.equal(loginStatusLabel("unknown"), "未登录");

// 6) 安装结果：ok:false 时 installCommand 原样保留（给用户终端执行）
const fail = normalizeInstallResult({
  ok: false,
  stage: "install",
  error: "没有全局安装权限",
  errorCode: "EACCES",
  installCommand: "npm install -g @open-dy/interest-card-cli@beta",
  hint: "请在自己的终端执行上面的命令",
  log: "tail",
});
assert.equal(fail.ok, false);
assert.equal(fail.errorCode, "EACCES");
assert.equal(fail.installCommand, "npm install -g @open-dy/interest-card-cli@beta");
assert.ok(fail.hint.includes("终端"));
const done = normalizeInstallResult({
  ok: true,
  stage: "done",
  cliVersion: "1.2.3",
  agents: ["claude"],
  entrySkill: "/Users/demo/.agents/skills/douyin-interest-card-cli/SKILL.md",
  entryExists: true,
  verified: true,
  message: "已安装 interest-card-cli 1.2.3",
});
assert.equal(done.ok, true);
assert.equal(done.verified, true);
assert.deepEqual(done.agents, ["claude"]);

// 7) 源码守卫：命令注册 / 工具卡 / 工具页 / 冒烟桩 / 样式 / 入口导入顺序
for (const cmd of [
  "interest_card_state",
  "interest_card_install",
  "interest_card_login_start",
  "interest_card_login_wait",
  "interest_card_skill",
  "interest_card_list",
  "interest_card_pull",
  "interest_card_help",
  "interest_card_chat",
]) {
  assert.ok(commandsRs.includes(`pub async fn ${cmd}(`), `commands.rs 缺少 ${cmd}`);
  assert.ok(libRs.includes(`commands::${cmd},`), `lib.rs 未注册 ${cmd}`);
  assert.ok(main.includes(`invoke("${cmd}"`), `main.js 未调用 ${cmd}`);
}
assert.ok(libRs.includes("mod interest_card;"), "lib.rs 未声明 interest_card 模块");
assert.ok(interestRs.includes("pub const CHANNEL_CODE: &str = \"zhendi\""), "渠道码必须是 zhendi");
// 工具箱卡片 + 路由
assert.ok(main.includes('id="toolboxInterestCard"'), "工具箱缺少抖音兴趣卡卡片");
assert.ok(main.includes("抖音兴趣卡"), "工具箱卡片名应为抖音兴趣卡");
assert.ok(main.includes('S.toolPage === "interest-card"'), "renderApp 缺少 interest-card 路由");
assert.ok(main.includes("function mountInterestCardPage(host)"), "缺少 mountInterestCardPage");
assert.ok(main.includes('from "./interest-card.js"'), "main.js 未导入 interest-card.js 纯模块");
assert.ok(main.includes("13 个工具"), "工具库角标应显示 13 个工具");
// 工具页硬性规范：统一页头 + 可滚动主体 + 返回入口 + 原主视图
assert.ok(main.includes("vt-page-body vt-stack") && main.includes('id="icPage"'), "兴趣卡页应使用 vt-page-head + vt-page-body.vt-stack");
// 环境检查 / 第 1-3 步收进「工具设置」默认收起
assert.ok(main.includes('id="icSettingsBody"') && main.includes('id="icSettingsSummary"'), "缺少工具设置折叠区");
assert.ok(main.includes('data-ic-act="toggleSettings"'), "缺少工具设置展开 / 收起动作");
const icStateFn = main.slice(main.indexOf("function interestCardUiState()"), main.indexOf("function mountInterestCardPage(host)"));
assert.ok(icStateFn.includes('settingsOpen: false'), "工具设置默认应收起");
assert.ok(icStateFn.includes('mode: "new"'), "默认应为新建模式");
// 第 4+5 步：2:3 左右分栏（左：作品记录 / 新建；右上：展示效果；右下：Claude 输入）
assert.ok(main.includes('id="icWork"') && main.includes('id="icHistoryPane"'), "缺少左右分栏 / 作品记录");
assert.ok(main.includes('id="icEffectPane"') && main.includes('id="icComposePane"'), "右侧应有展示效果与 Claude 输入");
assert.ok(main.includes('data-ic-act="selectCard"') && main.includes('data-ic-act="newCard"') && main.includes('id="icNewCardBtn"'), "左栏应支持选历史修改 / 下方新建");
assert.ok(css.includes("grid-template-columns: minmax(0, 2fr) minmax(0, 3fr)"), "左右分栏应按 2:3 比例");
assert.ok(css.includes(".ic-settings-body[hidden] { display: none !important; }"), "工具设置收起必须真正隐藏");
// 统一规范：思考过程只在「查看思考过程」弹窗展示（页面内不再展示）；发送后 Claude 输入框立即清空
assert.ok(main.includes('data-think-open="ic"') && main.includes('id="thinkModalBody"'), "兴趣卡 Claude 输入上方应有「查看思考过程」入口（弹窗展示）");
assert.ok(!main.includes('id="icThinkingPre"') && !main.includes('class="ic-thinking"'), "页面内不再展示兴趣卡思考过程");
assert.ok(main.includes('st.chatInput = "";'), "发送后应立即清空兴趣卡 Claude 输入框");
// 输入上方资产区：固定高度、超出滚动；design_assets 只读扫描命令
assert.ok(main.includes('id="icEffectAssets"') && main.includes("const loadEffectAssets = async"), "展示效果区应加载当前工程资产");
assert.ok(main.includes('invoke("interest_card_design_assets"'), "前端应扫描工程 design-src 素材");
assert.ok(commandsRs.includes("pub async fn interest_card_design_assets(") && libRs.includes("commands::interest_card_design_assets,"), "缺少 interest_card_design_assets 命令 / 注册");
assert.ok(studioRs.includes("pub fn design_assets("), "interest_card_studio.rs 缺少 design_assets");
assert.ok(css.includes(".ic-effect-assets {") && css.includes("height: 112px") && css.includes("overflow-y: auto"), "资产区应固定高度并超出滚动");
// 严格按资产风格生成资产 + 所有兴趣卡默认开启音效
assert.ok(studioRs.includes("必须严格遵循的资产风格预设"), "素材生图提示词必须强制严格按资产风格");
assert.ok(interestRs.includes("必须严格按这份资产风格预设生成"), "chat 提示词应强制严格按资产风格生成卡面与资产");
assert.ok(interestRs.includes("默认开启音效"), "chat 提示词应默认开启音效");
// 兴趣卡规范补充（官方 skill 0.1.27 + 社区实战）：注入 chat 提示词 + 验收清单补 2 项
const rulesRs = readFileSync(new URL("src-tauri/src/interest_card_rules.rs", root), "utf8");
assert.ok(libRs.includes("mod interest_card_rules;"), "lib.rs 应注册 interest_card_rules 模块");
assert.ok(rulesRs.includes("【兴趣卡硬性规范补充") && rulesRs.includes("BgmConfig") && rulesRs.includes("transfer-file") && rulesRs.includes("canvasToTempFilePath"), "兴趣卡规范补充应覆盖官方 0.1.27 与社区实战要点");
assert.ok(interestRs.includes("ic_rules = crate::interest_card_rules::block()"), "兴趣卡 chat 提示词应注入规范补充");
assert.ok(studioRs.includes('it("copy"') && studioRs.includes('it("perf"'), "兴趣卡验收清单应补文案/封面合规与 optimize/game-perf 性能复核两项");
// Claude 输入可配置资产风格：风格预设注入后端 chat 提示词
assert.ok(main.includes('id="icStyle"') && main.includes("artStyleOptionsHtml(st.styleId"), "Claude 输入框应支持资产风格选择（预制 + 画风志 Frame Atlas）");
assert.ok(main.includes("assetStylePromptFor") && main.includes("atlasStylePromptText"), "兴趣卡协作 / 素材生图应支持画风志画风风格配方");
assert.ok(main.includes("stylePrompt: stylePrompt || null"), "素材生图应把解析好的风格配方（含画风志）传给后端");
assert.ok(commandsRs.includes("style_prompt: Option<String>"), "interest_card_assets_generate 命令应接收 style_prompt");
assert.ok(studioRs.includes("fn style_text_for") && studioRs.includes("style_prompt"), "后端内置预设解析不到时应回退 style_prompt（画风志画风）");
assert.ok(main.includes("style: stylePrompt || null"), "协作请求应携带资产风格预设提示词");
assert.ok(commandsRs.includes("style: Option<String>"), "interest_card_chat 命令应接收 style");
assert.ok(interestRs.includes("【资产风格（用户在 Claude 输入框选择的风格预设）】"), "chat 提示词应注入资产风格段");
assert.ok(smoke.includes('style: (args && args.style) || ""'), "冒烟桩应记录 style 参数");
assert.ok(smoke.includes("stylePrompt: (args && args.stylePrompt) || \"\""), "冒烟桩应记录素材生图 stylePrompt 参数");
assert.ok(smoke.includes("preset-picker-overlay"), "冒烟应覆盖预设图鉴弹窗");
// 浏览器 / 冒烟桩
assert.ok(smoke.includes('case "interest_card_state":'), "冒烟桩缺少 interest_card_state");
assert.ok(smoke.includes('case "interest_card_install":'), "冒烟桩缺少 interest_card_install");
assert.ok(smoke.includes('case "interest_card_login_start":'), "冒烟桩缺少 interest_card_login_start");
assert.ok(smoke.includes('case "interest_card_login_wait":'), "冒烟桩缺少 interest_card_login_wait");
assert.ok(smoke.includes('case "interest_card_skill":'), "冒烟桩缺少 interest_card_skill");
assert.ok(smoke.includes('case "interest_card_list":'), "冒烟桩缺少 interest_card_list");
assert.ok(smoke.includes('case "interest_card_pull":'), "冒烟桩缺少 interest_card_pull");
assert.ok(smoke.includes('case "interest_card_chat":'), "冒烟桩缺少 interest_card_chat");
assert.ok(smoke.includes('"13 个工具"'), "冒烟断言需同步 13 个工具");
assert.ok(smoke.includes("#toolboxInterestCard"), "冒烟缺少抖音兴趣卡工具卡断言");
// 样式
assert.ok(css.includes(".ic-"), "styles.css 缺少 .ic-* 样式");
// 入口导入顺序同步
assert.ok(entryImport.includes('["interest-card", "src/interest-card.js"]'), "tests/entry-import.test.js 需同步 interest-card 模块");

// 工作台扩展（对齐小游戏那一套）：玩法设计卡 / 数值卡 / 美术资产库 / 质检验收
for (const cmd of [
  "interest_card_design_read", "interest_card_design_save", "interest_card_design_from_design_md",
  "interest_card_balance_read", "interest_card_balance_save",
  "interest_card_assets_state", "interest_card_assets_plan", "interest_card_assets_generate",
  "interest_card_assets_add", "interest_card_assets_remove", "interest_card_assets_confirm",
  "interest_card_qc_state", "interest_card_qc_verify", "interest_card_qc_shot", "interest_card_qc_checklist_save",
]) {
  assert.ok(commandsRs.includes(`pub async fn ${cmd}(`), `commands.rs 缺少 ${cmd}`);
  assert.ok(libRs.includes(`commands::${cmd},`), `lib.rs 未注册 ${cmd}`);
  assert.ok(main.includes(`invoke("${cmd}"`), `main.js 未调用 ${cmd}`);
}
assert.ok(libRs.includes("mod interest_card_studio;"), "lib.rs 未声明 interest_card_studio 模块");
assert.ok(studioRs.includes("parse_design_asset_table") && studioRs.includes("cutout_to_transparent") && studioRs.includes("doubao_generate_image"), "素材库应复用素材计划解析 / 抠图 / 生图");
assert.ok(studioRs.includes('"verify", "--json"') && studioRs.includes('"browser", "open", "--shot", "card", "--json"'), "质检应调用 interest-card-cli verify / browser shot");
assert.ok(studioRs.includes("【玩法设计卡") && studioRs.includes("【数值卡") && studioRs.includes("【卡片美术素材库"), "提示词块应包含设计卡 / 数值卡 / 素材库");
assert.ok(interestRs.includes("crate::interest_card_studio::prompt_block(&work_dir)"), "chat 应把设定块注入提示词（仅已有工程）");
// 工作台页签 + 三块面板
assert.ok(main.includes('id="icTabs"') && main.includes('id="icPanelAssets"') && main.includes('id="icPanelQc"') && main.includes('id="icPanelDesign"'), "兴趣卡页缺少工作台页签面板");
assert.ok(main.includes("const ensureStudio = async () =>") && main.includes("applyTabDom"), "缺少页签切换 / 懒加载逻辑");
assert.ok(css.includes(".ic-tabpanel[hidden] { display: none !important; }") && css.includes(".ic-work[hidden] { display: none !important; }"), "页签面板需正确隐藏");
for (const needle of ["ic-asset-grid", "ic-qc-grid", "ic-design-grid", "ic-bal-table"]) assert.ok(css.includes(needle), `styles.css 缺少 ${needle}`);
for (const cmd of ["interest_card_design_read", "interest_card_balance_read", "interest_card_assets_state", "interest_card_assets_plan", "interest_card_assets_generate", "interest_card_qc_state", "interest_card_qc_verify", "interest_card_qc_shot", "interest_card_qc_checklist_save"]) {
  assert.ok(smoke.includes(`case "${cmd}":`), `冒烟桩缺少 ${cmd}`);
}
assert.ok(smoke.includes('#icTabs [data-ic-tab="assets"]') && smoke.includes('#icTabs [data-ic-tab="qc"]') && smoke.includes('#icTabs [data-ic-tab="design"]'), "冒烟应覆盖三个工作台页签");
