// 工具库 · 抖音造世界（造世界编辑器 / douyin-world CLI）回归（node tests/world-creator.test.js）。
// 覆盖：doctor 三态汇总、Claude Skill 状态、项目归一、页面状态 / 指南结果归一、源码守卫（命令注册 / 工具箱入口 / 工具页 / 冒烟桩）。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  WORLD_INSTALL_GUIDE_URL,
  WORLD_SKILL_NAME,
  normalizeDoctor,
  normalizeGuideResult,
  normalizeSkill,
  normalizeWorldProjects,
  normalizeWorldState,
  skillReady,
  skillStateLabel,
  summarizeDoctor,
} from "../src/world-creator.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const commandsRs = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const libRs = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const worldRs = readFileSync(new URL("src-tauri/src/world_creator.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");
const entryImport = readFileSync(new URL("tests/entry-import.test.js", root), "utf8");

// 1) doctor 三态（true / "warn" / false）
const doc = normalizeDoctor({
  ok: true,
  checks: [
    { label: "来源", ok: true, detail: "编辑器 1.0.105" },
    { label: "Creator", ok: "warn", detail: "未找到实例", code: "INSTANCE_NOT_FOUND" },
    { label: "Skill", ok: false, detail: "未装 skill" },
  ],
});
const sum = summarizeDoctor(doc);
assert.equal(sum.total, 3);
assert.equal(sum.ok, 1);
assert.equal(sum.warn, 1);
assert.equal(sum.fail, 1);
assert.equal(sum.ready, false);
assert.equal(sum.checks[1].state, "warn");
assert.equal(sum.checks[2].state, "fail");
assert.equal(sum.checks[1].code, "INSTANCE_NOT_FOUND");
assert.equal(summarizeDoctor({ ok: true, checks: [{ label: "a", ok: true }] }).ready, true);
assert.equal(summarizeDoctor(null).total, 0);
assert.equal(summarizeDoctor(null).ready, false);

// 2) Claude Skill 状态
assert.equal(skillReady({ state: "linked", current: true }), true);
assert.equal(skillReady({ state: "linked", current: false }), false);
assert.equal(skillReady({ state: "missing" }), false);
assert.equal(skillStateLabel({ state: "linked", current: true }), "已接入");
assert.equal(skillStateLabel({ state: "linked", current: false }), "已安装（版本旧）");
assert.equal(skillStateLabel({ state: "missing" }), "未安装");
assert.equal(skillStateLabel({ state: "unknown" }), "未检查");
const sk = normalizeSkill({ state: "linked", path: "/Users/demo/.claude/skills/douyin-game-creator/SKILL.md", version: "1.0.105", current: true, connected: true });
assert.equal(sk.path, "/Users/demo/.claude/skills/douyin-game-creator/SKILL.md");
assert.equal(sk.connected, true);

// 3) 项目归一（project list 的 projectPath / projectName 兼容）
const ps = normalizeWorldProjects([
  { name: "小森林", projectPath: "/Users/demo/Documents/造世界/小森林" },
  { projectName: "沙漠世界", projectRoot: "/Users/demo/Documents/造世界/沙漠世界" },
  { name: "只有名字" },
  null,
]);
assert.equal(ps.length, 3);
assert.equal(ps[0].name, "小森林");
assert.equal(ps[0].dir, "/Users/demo/Documents/造世界/小森林");
assert.equal(ps[1].name, "沙漠世界");
assert.equal(ps[1].dir, "/Users/demo/Documents/造世界/沙漠世界");
assert.equal(ps[2].name, "只有名字");
assert.equal(ps[2].dir, "");
assert.deepEqual(normalizeWorldProjects(null), []);

// 4) 页面状态 / 指南归一（未安装时也有完整默认值）
const un = normalizeWorldState(null);
assert.equal(un.installed, false);
assert.deepEqual(un.doctor.checks, []);
assert.equal(un.skill.state, "missing");
assert.deepEqual(un.projects, []);
assert.equal(un.guideUrl, WORLD_INSTALL_GUIDE_URL);
assert.equal(un.skillName, WORLD_SKILL_NAME);
assert.equal(WORLD_INSTALL_GUIDE_URL, "https://lf3-creative.dailygn.com/obj/dino/ai-world-creator/agent-install/install.md");
const st = normalizeWorldState({
  installed: true, cliPath: "/x/douyin-world", version: "1.0.105", appPath: "/Applications/造世界编辑器.app", appExists: true,
  doctor: { ok: true, checks: [{ label: "来源", ok: true }] },
  skill: { state: "linked", current: true, path: "/x/SKILL.md", version: "1.0.105" },
  instances: [{ id: "i1" }],
  projects: [{ name: "小森林", projectPath: "/p/1" }],
});
assert.equal(st.installed, true);
assert.equal(st.projects[0].dir, "/p/1");
assert.equal(st.instances.length, 1);
assert.equal(skillReady(st.skill), true);
const g = normalizeGuideResult({ topic: "workflow", text: "# 创作、验证与交付" });
assert.equal(g.topic, "workflow");
assert.ok(g.text.includes("创作、验证与交付"));
assert.equal(normalizeGuideResult(null).topic, "workflow");

// 5) 源码守卫：后端命令 / 注册 / 前端调用
for (const cmd of ["world_creator_state", "world_creator_skill_install", "world_creator_guide", "world_creator_help", "world_creator_chat"]) {
  assert.ok(commandsRs.includes(`pub async fn ${cmd}(`), `commands.rs 缺少 ${cmd}`);
  assert.ok(libRs.includes(`commands::${cmd},`), `lib.rs 未注册 ${cmd}`);
  assert.ok(main.includes(`invoke("${cmd}"`), `main.js 未调用 ${cmd}`);
}
assert.ok(libRs.includes("mod world_creator;"), "lib.rs 未声明 world_creator 模块");
assert.ok(worldRs.includes("fn build_chat_prompt(") && worldRs.includes("没有 question 工具"), "chat 提示词应交代非交互确认规则");
assert.ok(worldRs.includes("Bash(douyin-world:*)"), "chat 应预授权 douyin-world 命令");
assert.ok(worldRs.includes("setup\", \"skill\", \"install\", \"--for\", \"claude\""), "skill 安装只装给 claude");
// 工具箱 + 页面路由
assert.ok(main.includes('id="toolboxWorldCreator"'), "工具箱缺少抖音造世界卡片");
assert.ok(main.includes("抖音造世界"), "工具箱卡片名应为抖音造世界");
assert.ok(main.includes('S.toolPage === "world-creator"'), "renderApp 缺少 world-creator 路由");
assert.ok(main.includes("function mountWorldCreatorPage(host)"), "缺少 mountWorldCreatorPage");
assert.ok(main.includes('from "./world-creator.js"'), "main.js 未导入 world-creator.js 纯模块");
assert.ok(main.includes("13 个工具"), "工具库角标应显示 13 个工具");
// 布局：工具设置默认收起 + 2:3 分栏 + 默认新建
const wcStateFn = main.slice(main.indexOf("function worldCreatorUiState()"), main.indexOf("function mountWorldCreatorPage(host)"));
assert.ok(wcStateFn.includes("settingsOpen: false"), "工具设置默认应收起");
assert.ok(wcStateFn.includes('mode: "new"'), "默认应为新建");
assert.ok(main.includes('id="wcSettingsBody"') && main.includes('id="wcWork"') && main.includes('id="wcProjectsPane"') && main.includes('id="wcEffectPane"') && main.includes('id="wcComposePane"'), "造世界页应复用工具设置折叠 + 2:3 左右分栏");
assert.ok(main.includes('id="wcNewBtn"') && main.includes('data-think-open="wc"'), "缺少左栏新建按钮 / 查看思考过程入口");
assert.ok(!main.includes('id="wcThinkingPre"'), "页面内不再展示造世界思考过程（改为弹窗）");
assert.ok(main.includes('st.chatInput = "";'), "发送后应立即清空造世界 Claude 输入框");
// 冒烟桩
for (const cmd of ["world_creator_state", "world_creator_skill_install", "world_creator_guide", "world_creator_help", "world_creator_chat"]) {
  assert.ok(smoke.includes(`case "${cmd}":`), `冒烟桩缺少 ${cmd}`);
}
assert.ok(smoke.includes("#toolboxWorldCreator"), "冒烟缺少抖音造世界工具卡断言");
assert.ok(smoke.includes('"13 个工具"'), "冒烟断言需同步 13 个工具");
assert.ok(entryImport.includes('["world-creator", "src/world-creator.js"]'), "tests/entry-import.test.js 需同步 world-creator 模块");
