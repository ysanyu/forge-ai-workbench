// 小游戏交互体验补充规范 + 兴趣卡规范补充 · 回归（node tests/game-ux.test.js）
// 覆盖：
// 1) game_ux.rs 四条规范（事件分级反馈 / 键盘手柄导航 + HUD 状态更新 / Three.js HUD / 试玩验证）；
// 2) 提示词注入点（generator::game_design_prompt_block / game_asset_library::build_ui_prompt）+ Three 引擎才带 3D HUD；
// 3) game_special 第 4 类产物证据「试玩记录与复现步骤」（自动扫描 playtest / 试玩 / 复现 文件）；
// 4) 兴趣卡规范补充 interest_card_rules.rs（官方 0.1.27 + 社区实战）注入 chat 提示词 + 验收清单补 2 项。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const rs = readFileSync(new URL("src-tauri/src/game_ux.rs", root), "utf8");
const gen = readFileSync(new URL("src-tauri/src/generator.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const gal = readFileSync(new URL("src-tauri/src/game_asset_library.rs", root), "utf8");
const special = readFileSync(new URL("src-tauri/src/game_special.rs", root), "utf8");
const rules = readFileSync(new URL("src-tauri/src/interest_card_rules.rs", root), "utf8");
const ic = readFileSync(new URL("src-tauri/src/interest_card.rs", root), "utf8");
const studio = readFileSync(new URL("src-tauri/src/interest_card_studio.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");
const main = readFileSync(new URL("src/main.js", root), "utf8");

// 1) game_ux 模块：四条规范正文
assert.ok(lib.includes("mod game_ux;"), "lib.rs 应注册 game_ux 模块");
for (const want of [
  "【事件分级反馈（非战斗事件也要有手感）】",
  "【键盘 / 手柄导航与 HUD 状态更新】",
  "【Three.js HUD / 浮层规范（3D 游戏必须遵守）】",
  "【试玩验证",
  "重事件", "中事件", "轻事件",
  "getGamepads", "44×44", "env(safe-area-inset-*)",
  "text-overflow: ellipsis", "pointer-events",
  "playtest.md", "复现步骤",
  "pub fn prompt_block", "pub fn ui_prompt_block",
]) {
  assert.ok(rs.includes(want), `game_ux.rs 缺少 ${want}`);
}
assert.ok(rs.includes('if engine == "three"'), "Three.js HUD 规范应只对 three 引擎注入");
assert.ok(rs.includes("KIND_MINIGAME"), "game_ux 只对小游戏项目生效");

// 2) 提示词注入点
assert.ok(gen.includes("crate::game_ux::prompt_block(project_dir)"), "game_design_prompt_block 应注入 game_ux 规范");
assert.ok(gal.includes("crate::game_ux::ui_prompt_block(project_dir)"), "小游戏 UI 设计稿提示词应注入 game_ux（键盘手柄导航 + Three HUD）");

// 3) game_special 第 4 类证据：试玩记录与复现步骤
assert.ok(special.includes("pub const EVIDENCE_DEFS: [(&str, &str, &str); 4]"), "EVIDENCE_DEFS 应扩为 4 类");
assert.ok(special.includes('"playtest"') && special.includes("试玩记录与复现步骤"), "缺少试玩记录与复现步骤证据");
assert.ok(special.includes("fn pick_playtest") && special.includes("scan.pick_playtest()"), "应自动扫描试玩记录文件");
assert.ok(special.includes("4 类产物证据"), "文档注释应写明 4 类产物证据");
assert.ok(smoke.includes('id: "playtest"'), "冒烟桩 game_special 应包含试玩记录证据");
assert.ok(smoke.includes('am_special["count"] == 4'), "冒烟应断言 4 类小游戏专项证据");
assert.ok(main.includes("试玩记录与复现步骤") && main.includes("4 类产物证据"), "界面文案应同步 4 类证据");

// 4) 兴趣卡规范补充
assert.ok(lib.includes("mod interest_card_rules;"), "lib.rs 应注册 interest_card_rules 模块");
for (const want of [
  "【兴趣卡硬性规范补充",
  "个人页作品", "DESIGN.md", "去 AI 味", "返回大厅", "flex: 1 1 0;", "web-view",
  "auto_play: true", "bgm_ducking_volume: 0.2", "transfer-file", "1.25 秒", "scripts/",
  "极限词", "y=240~1680", "canvasToTempFilePath", "clientX/clientY",
  "douyin-interest-card-game-perf", "douyin-interest-card-optimize", "不暴露 opencard / Taro / NestJS / 小程序",
  "八、游戏感", "情绪钩子", "一句话规则 + 单手操作", "连击倍率", "现实刻度台阶", "每级换背景",
  "三层反馈", "tt.vibrateShort", "金句文案", "结算即分享图", "视觉质感",
  "九、卡面即玩法（全屏沉浸式，打开就玩）", "不做「海报 + CTA」结构", "不要「点击打开兴趣卡」", "整屏沉浸式",
]) {
  assert.ok(rules.includes(want), `interest_card_rules.rs 缺少 ${want}`);
}
assert.ok(ic.includes("ic_rules = crate::interest_card_rules::block()"), "兴趣卡 chat 提示词应注入 interest_card_rules");
assert.ok(studio.includes('it("copy"') && studio.includes('it("perf"'), "兴趣卡验收清单应补文案 / 封面合规与 optimize / game-perf 两项");

// 5) 画风硬约束（选了画风 = 硬门禁，不是参考）：禁止贴片假人 / 默认 UI / 程序化绘制整包，色板锁定
const guard = readFileSync(new URL("src-tauri/src/style_guard.rs", root), "utf8");
assert.ok(lib.includes("mod style_guard;"), "lib.rs 应注册 style_guard 模块");
for (const want of [
  "【画风硬约束（选了画风 = 硬门禁，不是参考）】", "贴片假人", "默认 UI", "程序化绘制",
  "色板锁定", "emoji", "画风自检", "DESIGN.md",
]) {
  assert.ok(guard.includes(want), `style_guard.rs 缺少 ${want}`);
}
assert.ok(ic.includes("guard = crate::style_guard::block()"), "兴趣卡资产风格段应注入画风硬约束（选了风格才有）");
assert.ok(gal.includes("crate::style_guard::block()"), "小游戏 style_prompt_block（资产 + UI 提示词）应注入画风硬约束");
assert.ok(studio.includes('it("style"'), "兴趣卡验收清单应补 style 项（画风一致）");
assert.ok(rules.includes("画风硬约束"), "兴趣卡规范补充应提到画风硬约束");

// 6) 卡面即玩法（全屏沉浸式，打开就玩）：不做「海报 + CTA」引导打开
assert.ok(studio.includes('it("cardplay"'), "兴趣卡验收清单应补 cardplay 项（卡面即玩法）");
assert.ok(studio.includes("全屏沉浸式可玩区域"), "兴趣卡玩法设计卡模板应写明「卡面 = 全屏沉浸式可玩区域」");
assert.ok(studio.includes("卡面即玩法：全屏沉浸式，打开第一屏即可操作"), "玩法设计卡验收要点应含卡面即玩法");
assert.ok(ic.includes("【资产风格") && rules.includes("九、卡面即玩法"), "卡面即玩法规则应随 interest_card_rules 注入 chat 提示词");

console.log("game-ux tests passed");
