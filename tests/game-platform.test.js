// 小游戏发布平台多选 + 多端同时编译策略 + 原型骨架文档上传 / 文档提炼 回归守卫。
// 运行：node tests/game-platform.test.js
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const platformRs = readFileSync(new URL("src-tauri/src/game_platform.rs", root), "utf8");
const briefDocsRs = readFileSync(new URL("src-tauri/src/brief_docs.rs", root), "utf8");
const generatorRs = readFileSync(new URL("src-tauri/src/generator.rs", root), "utf8");
const architectRs = readFileSync(new URL("src-tauri/src/architect.rs", root), "utf8");
const commandsRs = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const importRs = readFileSync(new URL("src-tauri/src/import.rs", root), "utf8");
const libRs = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 发布平台（前端）：选项 / 多选收集 / 新建与导入弹窗 / 项目展示
for (const token of [
  'id: "web", label: "Web（浏览器 H5）"',
  'id: "wechat", label: "微信小游戏"',
  'id: "douyin", label: "抖音小游戏"',
  'id: "alipay", label: "支付宝小游戏"',
  'id: "kuaishou", label: "快手小游戏"',
  'id: "other", label: "其他平台"',
]) {
  assert.ok(main.includes(token), `main.js 缺少发布平台选项: ${token}`);
}
for (const token of [
  "function collectPlatformValues(",
  "function splitPlatformState(",
  "function gamePlatformPickerHtml(",
  "function gamePlatformsOf(",
  "function gamePlatformsLine(",
  "function gamePlatformsShort(",
  "collectPlatforms",
  "collectImportPlatforms",
  'id="platformField"',
  'id="segPlatforms"',
  'id="gPlatformOther"',
  'id="impPlatformField"',
  'id="impPlatforms"',
  'id="impPlatformOther"',
  'id="gdPlatformsChip"',
  'id="gdStrategy"',
  'id="gbPlatformsChip"',
  "同时编译这些平台的方案",
  "共享核心玩法 + 平台适配层",
]) {
  assert.ok(main.includes(token), `main.js 缺少平台相关实现: ${token}`);
}
// 新建 / 导入提交时把 platforms 传给规划、生成、导入命令
assert.ok(
  main.includes("frontend: state.frontend,\n            ui: state.ui,\n            brief,\n            orientation: state.kind === \"minigame\" ? state.orientation : \"\",\n            platforms: state.kind === \"minigame\" ? collectPlatforms() : [],"),
  "plan_architecture 应传 frontend 与 platforms"
);
assert.ok(main.includes("platforms: state.kind === \"minigame\" ? collectPlatforms() : [],"), "generate_project 应传 platforms");
assert.ok(main.includes("platforms: state.kind === \"minigame\" ? collectImportPlatforms() : [],"), "import_project 应传 platforms");
// 项目列表 / 顶栏 / 设计卡 / 数值卡展示
assert.ok(main.includes("parts.push(gamePlatformsShort(p));"), "顶栏技术栈摘要应带发布平台");
assert.ok(main.includes("${p.platforms?.length ? ` · ${gamePlatformsShort(p)}` : \"\"}"), "项目行应展示发布平台");
assert.ok(main.includes("${active.platformStrategy ?"), "玩法设计卡应展示多端编译策略");

// 2) 发布平台（后端）：归一 / 默认 Web / 多端编译提示 / 引擎路线 / 平台 API
for (const token of [
  "pub fn normalize_platforms",
  "pub fn resolve_platforms",
  "pub fn platform_label",
  "pub fn is_multi",
  "pub fn engine_multi_note",
  "pub fn platform_requirement",
  "pub fn default_strategy",
  "pub fn plan_prompt_block",
  "pub fn platform_block_for",
  "pub fn platform_prompt_block",
  "pub fn markdown_section",
  "PLATFORM_WEB",
  "PLATFORM_WECHAT",
  "PLATFORM_DOUYIN",
]) {
  assert.ok(platformRs.includes(token), `game_platform.rs 缺少: ${token}`);
}
for (const token of [
  "共享核心层 + 平台适配层 + 多目标构建",
  "禁止按平台各写一份重复玩法",
  "wx.*",
  "tt.*",
  "my.*",
  "ks.*",
  "game.json",
  "project.config.json",
  "mini.project.json",
  "platformStrategy",
  "LayaAir 3 官方发布",
  "Godot 4 用同一份 GDScript",
  "TARGET_PLATFORM",
  "多端发布与编译策略",
]) {
  assert.ok(platformRs.includes(token), `game_platform.rs 缺少多端编译要求: ${token}`);
}

// 3) 元数据 / 创建流程 / 提示词注入
assert.ok(generatorRs.includes("pub platforms: Vec<String>"), "GenerateOptions 应有 platforms");
assert.ok(generatorRs.includes("pub platform_strategy: String"), "ProjectMeta 应有 platform_strategy");
assert.ok(generatorRs.includes("resolve_platforms(&opts.platforms)"), "generate 应归一 platforms 并默认 Web");
assert.ok(generatorRs.includes("default_strategy(&frontend, &platforms)"), "generate 应用默认多端策略兜底");
assert.ok(generatorRs.includes("platform_prompt_block(project_dir)"), "game_design_prompt_block 应注入平台约束");
assert.ok(generatorRs.includes("platform_line(&meta.platforms)"), "README / 设计卡应写发布平台");
assert.ok(generatorRs.includes("markdown_section("), "README / 设计卡应写多端编译策略");
assert.ok(generatorRs.includes("generate_minigame_godot(dir, opts, orientation, platforms, platform_strategy)"), "Godot 脚手架应带平台策略");
assert.ok(architectRs.includes("pub platform_strategy: String"), "ArchPlan 应记录 platformStrategy");
assert.ok(architectRs.includes('.get("platformStrategy")'), "parse_plan 应解析 platformStrategy");
assert.ok(architectRs.includes("game_platform::plan_prompt_block"), "规划提示词应要求多端编译策略");
assert.ok(architectRs.includes("game_platform::default_strategy"), "规划兜底应填默认策略");
assert.ok(commandsRs.includes("architect::plan_oriented_full("), "plan_architecture 应调用带平台/文档的规划");
assert.ok(commandsRs.includes("project_meta_hint") && commandsRs.includes("platform_line(&meta.platforms)"), "project_meta_hint 应带发布平台");
assert.ok(importRs.includes("pub platforms: Vec<String>"), "Detection 应带回已有平台");
assert.ok(importRs.includes("resolve_platforms(&base)"), "import 应保留 / 归一发布平台");
assert.ok(libRs.includes("mod game_platform;"), "lib.rs 应注册 game_platform");
assert.ok(platformRs.includes("其他（"), "自定义平台应可展示");
assert.ok(importRs.includes("platform_strategy = crate::game_platform::default_strategy"), "import 应补默认策略");

// 4) 原型骨架文档上传 + 提炼（所有项目类型）
for (const token of [
  'id="gBriefDocPick"',
  'id="gBriefDocList"',
  'id="gBriefDocSummary"',
  "pickBriefDocs",
  "renderBriefDocs",
  "collectBriefDocs",
  'invoke("read_brief_document"',
  'invoke("distill_project_docs"',
  "先思考并确定一套能同时编译这些平台的方案",
]) {
  assert.ok(main.includes(token), `main.js 缺少原型骨架文档实现: ${token}`);
}
assert.ok(main.includes("briefDocs: docsInput"), "创建流程应把 briefDocs 传给规划与生成");
assert.ok(main.includes('const skeletonBrief ='), "只用文档也要生成首版骨架");
assert.ok(main.includes("shouldDistillDocs"), "上传文档后应触发 distill_project_docs");
assert.ok(main.includes("hasBriefInput"), "文档 + 一句话都属于原型骨架输入");
assert.ok(main.includes('extensions: ["md", "markdown", "mdx", "txt", "text", "docx", "doc", "rtf", "odt"'), "文件过滤器应支持 md / txt / Word");
for (const token of [
  "read_document",
  "extract_text",
  "zip_entry_text",
  "word/document.xml",
  "legacy_doc_text",
  "rtf_text",
  "xml_to_text",
  "pub fn archive",
  "pub fn archived_names",
  "pub fn combined_text",
  "pub fn prompt_block",
  "pub fn plan_prompt_block",
  "pub fn first_summary",
  "MAX_DOC_BYTES",
  "MAX_DOC_CHARS",
  "MAX_DOCS",
  "必须先提炼",
  "不能只当一句话描述",
  "具体玩法设定",
  "数值卡",
  "需求 / 验收卡",
]) {
  assert.ok(briefDocsRs.includes(token), `brief_docs.rs 缺少: ${token}`);
}
assert.ok(generatorRs.includes("pub brief_docs: Vec<crate::brief_docs::BriefDocInput>"), "GenerateOptions 应有 brief_docs");
assert.ok(generatorRs.includes("pub brief_docs: Vec<String>"), "ProjectMeta 应记录归档文档");
assert.ok(generatorRs.includes("crate::brief_docs::archive(&project_dir, &opts.brief_docs)"), "generate 应归档上传文档");
assert.ok(generatorRs.includes("crate::brief_docs::prompt_block(project_dir)"), "小游戏 / 非小游戏提示词都应注入文档提炼要求");
assert.ok(generatorRs.includes("!opts.brief_docs.is_empty()"), "只有文档也要算有原型输入");
assert.ok(generatorRs.includes("brief_docs_doc"), "README 应列出 .forge/brief-docs/");
assert.ok(architectRs.includes("brief_docs::plan_prompt_block"), "规划提示词应提炼上传文档");
assert.ok(architectRs.includes("brief.is_empty() && brief_docs.is_empty()"), "只有文档时也要调用规划");
assert.ok(architectRs.includes("brief_docs::combined_brief"), "无 Claude 时按文档关键词兜底");
assert.ok(commandsRs.includes("pub async fn read_brief_document"), "应注册 read_brief_document 命令");
assert.ok(commandsRs.includes("pub async fn distill_project_docs"), "应注册 distill_project_docs 命令");
assert.ok(commandsRs.includes("distill_game_prompt") && commandsRs.includes("distill_product_prompt"), "应分别有玩法数值与需求验收卡的提炼提示词");
assert.ok(commandsRs.includes("distill_game_issues") && commandsRs.includes("distill_product_issues"), "提炼结果应有模板 / 占位校验");
assert.ok(commandsRs.includes("crate::brief_docs::prompt_block(dir)"), "一条龙第 1 步应读取上传文档要求");
assert.ok(commandsRs.includes("crate::brief_docs::has_archived_docs(&dir)"), "一条龙应支持仅上传文档没有一句话描述");
assert.ok(libRs.includes("mod brief_docs;"), "lib.rs 应注册 brief_docs");
assert.ok(libRs.includes("commands::read_brief_document,"), "read_brief_document 应注册到 invoke_handler");
assert.ok(libRs.includes("commands::distill_project_docs,"), "distill_project_docs 应注册到 invoke_handler");

// 5) 样式（多选平台 + 文档列表可滚动 / 预览不裁切）
for (const token of [".plat-grid", ".plat-item", ".plat-item.on", ".plat-other", ".gd-strategy", ".brief-doc-row", ".brief-doc-list", ".bd-item", ".bd-preview-text"]) {
  assert.ok(css.includes(token), `styles.css 缺少样式: ${token}`);
}
assert.ok(/\.bd-preview-text\s*\{[^}]*overflow-y:\s*auto/s.test(css), "文档预览区应可滚动");

// 6) UI 冒烟脚本覆盖
for (const token of [
  "case \"read_brief_document\":",
  "case \"distill_project_docs\":",
  "segPlatforms",
  "gBriefDocPick",
  "gBriefDocList",
  "impPlatforms",
  "platforms: [\"web\", \"wechat\"]",
  "plan_args[\"platforms\"] == [\"web\", \"wechat\", \"douyin\", \"other:QQ 小游戏\"]",
]) {
  assert.ok(smoke.includes(token), `ui_smoke.py 缺少冒烟覆盖: ${token}`);
}

console.log("game-platform.test.js: all assertions passed");
