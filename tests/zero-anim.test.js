// 零生图动画工具 · 纯逻辑测试（node tests/zero-anim.test.js）
// 覆盖：风格 / 材质 / 画幅枚举、状态归一、时间格式、自检判定（空白 / 静止 / 规格不一致）、修复请求、导出摘要、源码守卫。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  ZA_ASPECTS,
  ZA_DURATIONS,
  ZA_EXAMPLES,
  ZA_FPS,
  ZA_MATERIALS,
  ZA_PROBE,
  ZA_STYLES,
  buildRepairRequest,
  exportJobId,
  exportSummaryText,
  formatBytes,
  formatZaTime,
  normalizeWork,
  normalizeZeroAnimState,
  probeVerdict,
  workSpecLine,
  workStatusKind,
  workStatusLabel,
  zaAspect,
  zaMaterial,
  zaStyle,
} from "../src/zero-anim.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");
const rs = readFileSync(new URL("src-tauri/src/zero_anim.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");

// 1) 枚举
assert.deepEqual(ZA_STYLES.map((s) => s.id), ["papercraft", "craft"]);
assert.equal(ZA_MATERIALS.length, 8, "8 种手工材质（黏土 / 纸艺 / 铁皮玩具 / 羊毛毡 / 硬纸壳 / 木偶 / 钩织 / 拼布）");
assert.deepEqual(ZA_MATERIALS.map((m) => m.label), ["黏土", "纸艺", "铁皮玩具", "羊毛毡", "硬纸壳", "木偶", "钩织", "拼布"]);
assert.deepEqual(ZA_ASPECTS.map((a) => [a.id, a.width, a.height]), [["16:9", 1280, 720], ["9:16", 720, 1280], ["1:1", 960, 960]]);
assert.deepEqual(ZA_DURATIONS, [6, 8, 10, 12, 15]);
assert.deepEqual(ZA_FPS, [24, 30]);
assert.equal(zaStyle("craft").label, "手作定格");
assert.equal(zaStyle("nope").id, "papercraft");
assert.equal(zaMaterial("felt").label, "羊毛毡");
assert.equal(zaAspect("9:16").height, 1280);
assert.ok(ZA_EXAMPLES.papercraft.length >= 2 && ZA_EXAMPLES.craft.length >= 2);
assert.ok(ZA_EXAMPLES.craft[0].includes("黏土"));

// 2) 状态归一
const state = normalizeZeroAnimState({
  workRoot: "/Users/demo/Documents/ForgeZeroAnim",
  engineVersion: "1.0.0",
  ffmpeg: { available: true, path: "/opt/homebrew/bin/ffmpeg" },
  ffprobe: { available: true },
  claude: { available: true, path: "/usr/local/bin/claude" },
  works: [
    {
      dir: "/Users/demo/Documents/ForgeZeroAnim/papercraft-1",
      name: "小狐狸的秋日归途", style: "papercraft", aspect: "16:9", width: 1280, height: 720, duration: 10, fps: 24,
      status: "generated", check: { ok: true, issues: [], summary: "画面非空白 · 有运动变化", metrics: { maxDiff: 18.4 }, at: "2026/12/28 10:00:00" },
      exports: [{ path: "/x/a.mp4", file: "a.mp4", sizeBytes: 1234567, durationSec: 10.01, width: 1280, height: 720, verified: true, issues: [] }],
    },
    { dir: "/Users/demo/Documents/ForgeZeroAnim/craft-2", name: "企鹅煎蛋", style: "craft", material: "clay", aspect: "9:16", width: 720, height: 1280, duration: 8, fps: 30, status: "empty" },
    { name: "没有目录的脏数据会被忽略" },
  ],
});
assert.equal(state.works.length, 2, "缺少 dir 的脏数据应被忽略");
assert.equal(state.ffmpeg.available, true);
assert.equal(state.claude.available, true);
const w0 = state.works[0];
assert.equal(w0.styleLabel, "立体纸雕");
assert.equal(w0.exportCount, 1);
assert.equal(w0.lastExport.file, "a.mp4");
assert.equal(w0.check.ok, true);
assert.equal(w0.prompt, "");
const w1 = normalizeWork(state.works[1]);
assert.equal(w1.materialLabel, "黏土");
assert.equal(w1.styleLabel, "手作定格");
assert.equal(w1.check, null);
assert.equal(normalizeZeroAnimState(null).works.length, 0);
assert.equal(normalizeWork({ style: "craft", check: { ok: true, issues: ["a"] } }).check.issues[0], "a");
assert.equal(normalizeWork({ style: "papercraft", material: "clay" }).material, "", "立体纸雕不带材质");
assert.equal(normalizeWork({ aspect: "bad" }).aspect, "16:9");

// 3) 时间 / 字节 / 规格行 / 状态
assert.equal(formatZaTime(0), "0:00");
assert.equal(formatZaTime(10), "0:10");
assert.equal(formatZaTime(65.4), "1:05");
assert.equal(formatZaTime(2.46, true), "0:02.4");
assert.equal(formatZaTime(75.03, true), "1:15.0");
assert.equal(formatBytes(512), "512 B");
assert.equal(formatBytes(2048), "2.0 KB");
assert.equal(formatBytes(2.5 * 1024 * 1024), "2.50 MB");
assert.equal(workSpecLine(w0), "立体纸雕 · 16:9 · 1280×720 · 10s · 24fps");
assert.equal(workSpecLine(w1), "手作定格 · 黏土 · 9:16 · 720×1280 · 8s · 30fps");
assert.equal(workStatusLabel(w0), "自检通过");
assert.equal(workStatusKind(w0), "ok");
assert.equal(workStatusLabel({ check: { ok: false, issues: ["x"] } }), "自检未通过");
assert.equal(workStatusKind({ check: { ok: false, issues: ["x"] } }), "error");
assert.equal(workStatusLabel({ status: "generated" }), "待自检");
assert.equal(workStatusLabel({ status: "exported" }), "已导出");
assert.equal(workStatusLabel({ status: "empty" }), "未生成");
assert.equal(workStatusLabel({ status: "empty", check: { ok: true } }), "自检通过");

// 4) 自检判定：通过
const goodSamples = [
  { t: 0, std: 38.2, colors: 260, mean: 150, diff: 0 },
  { t: 2, std: 40.1, colors: 262, mean: 148, diff: 18.4 },
  { t: 4, std: 41.5, colors: 240, mean: 140, diff: 16.2 },
  { t: 6, std: 39.0, colors: 235, mean: 130, diff: 12.5 },
  { t: 8, std: 28.2, colors: 205, mean: 70, diff: 42.1 },
  { t: 9.96, std: 27.4, colors: 201, mean: 66, diff: 9.4 },
];
const expected = { width: 1280, height: 720, duration: 10, fps: 24 };
const good = probeVerdict({ ok: true, samples: goodSamples, width: 1280, height: 720, duration: 10, fps: 24 }, expected);
assert.equal(good.ok, true, JSON.stringify(good.issues));
assert.deepEqual(good.issues, []);
assert.ok(good.summary.includes("画面非空白") && good.summary.includes("有运动变化"));
assert.equal(good.metrics.maxDiff, 42.1);
assert.equal(good.metrics.minStd, 27.4);
assert.equal(good.metrics.blankFrames, 0);
assert.equal(good.metrics.movingPairs, 5);

// 5) 自检判定：空白 / 静止 / 报错 / 规格不一致 / 运行时报错
const blank = probeVerdict({
  ok: true,
  samples: goodSamples.map((s, i) => ({ ...s, std: i < 2 ? 1.2 : 30, colors: i < 2 ? 3 : 200, diff: i ? 15 : 0 })),
  width: 1280, height: 720, duration: 10, fps: 24,
}, expected);
assert.equal(blank.ok, false);
assert.ok(blank.issues.some((s) => s.includes("画面接近空白") && s.includes("2/6")), blank.issues.join("|"));
assert.equal(blank.metrics.blankFrames, 2);

const still = probeVerdict({
  ok: true,
  samples: goodSamples.map((s, i) => ({ ...s, diff: i ? 0.05 : 0 })),
  width: 1280, height: 720, duration: 10, fps: 24,
}, expected);
assert.equal(still.ok, false);
assert.ok(still.issues.some((s) => s.includes("画面几乎静止")), still.issues.join("|"));
assert.equal(still.metrics.maxDiff, 0.05);

const specBad = probeVerdict({
  ok: true,
  samples: goodSamples,
  width: 720, height: 1280, duration: 8, fps: 30,
}, expected);
assert.equal(specBad.ok, false);
assert.ok(specBad.issues.some((s) => s.includes("尺寸与设置不一致")));
assert.ok(specBad.issues.some((s) => s.includes("时长与设置不一致")));
assert.ok(specBad.issues.some((s) => s.includes("帧率与设置不一致")));

const failed = probeVerdict({ ok: false, error: "ReferenceError: foo is not defined" }, expected);
assert.equal(failed.ok, false);
assert.ok(failed.issues[0].includes("场景脚本运行出错"));
assert.ok(failed.issues[0].includes("foo is not defined"));
assert.equal(probeVerdict(null, expected).ok, false);
assert.equal(probeVerdict({ ok: true, samples: goodSamples.slice(0, 2), width: 1280, height: 720, duration: 10, fps: 24 }, expected).ok, false);
const withErr = probeVerdict({ ok: true, samples: goodSamples, width: 1280, height: 720, duration: 10, fps: 24, errors: ["boom"] }, expected);
assert.equal(withErr.ok, false);
assert.ok(withErr.issues.some((s) => s.includes("运行时报错：boom")));

// 6) 修复请求 / 导出摘要 / jobId
const reqText = buildRepairRequest({ issues: ["画面接近空白（6/6 帧自检采样几乎是纯色）", "画面几乎静止"] }, 2, 2);
assert.ok(reqText.includes("自动修复第 2/2 轮"));
assert.ok(reqText.includes("- 画面接近空白"));
assert.ok(reqText.includes("- 画面几乎静止"));
assert.ok(reqText.includes("node --check scene.js"));
assert.ok(buildRepairRequest({}, 1, 2).includes("自检未返回具体原因"));
const sum = exportSummaryText({ file: "小狐狸-20261228-101010.mp4", sizeBytes: 2.4 * 1024 * 1024, durationSec: 10.02, width: 1280, height: 720 });
assert.equal(sum, "小狐狸-20261228-101010.mp4 · 2.40 MB · 10.0s · 1280×720");
assert.equal(exportSummaryText({ ok: false, message: "ffmpeg 缺失" }), "ffmpeg 缺失");
assert.match(exportJobId(1766900000000, () => 0.5), /^za-[0-9a-z]+-[0-9a-z]+$/);
assert.ok(exportJobId(1, () => 0.1) !== exportJobId(1, () => 0.9));
assert.equal(ZA_PROBE.minStd, 5);

// 7) 源码守卫：入口 / 工具页 / 命令注册 / 冒烟桩 / 引擎资源
assert.ok(main.includes('id="toolboxZeroAnim"') && main.includes("零生图动画"), "工具箱缺少零生图动画卡片");
assert.ok(main.includes("12 个工具"), "侧栏应显示 12 个工具");
assert.ok(main.includes('id="zaPage"') && main.includes("mountZeroAnimPage"), "缺少零生图动画页面");
assert.ok(main.includes('data-think-open="za"') && main.includes('case "za":'), "缺少思考过程入口 / 来源");
assert.ok(main.includes("tool:za:chat") && main.includes("tool:za:probe") && main.includes("tool:za:export"), "后台浮窗缺少零生图动画任务");
for (const cmd of ["zero_anim_state", "zero_anim_create", "zero_anim_read", "zero_anim_chat", "zero_anim_write_frames", "zero_anim_encode_video", "zero_anim_save_check"]) {
  assert.ok(main.includes(`invoke("${cmd}"`), `前端应调用 ${cmd}`);
}
for (const cmd of ["zero_anim_state", "zero_anim_create", "zero_anim_read", "zero_anim_chat", "zero_anim_save_check", "zero_anim_write_frames", "zero_anim_encode_video"]) {
  assert.ok(commands.includes(`pub async fn ${cmd}(`), `commands.rs 缺少 ${cmd}`);
  assert.ok(lib.includes(`commands::${cmd},`), `lib.rs 未注册 ${cmd}`);
}
for (const token of [".za-stage", ".za-controls", ".za-status", ".za-tabs", ".za-style-btn", ".za-samples"]) {
  assert.ok(css.includes(token), `styles.css 缺少 ${token}`);
}
assert.ok(rs.includes('include_str!("../resources/zero-anim/forge-papercraft.js")') && rs.includes('include_str!("../resources/zero-anim/forge-craft.js")') && rs.includes('include_str!("../resources/zero-anim/forge-anim-runtime.js")'), "Rust 应内嵌两套引擎与运行时");
assert.ok(rs.includes("零生图") && rs.includes("ForgePaper.define") && rs.includes("ForgeCraft.define"), "提示词应说明两套引擎与零生图约束");
assert.ok(smoke.includes('case "zero_anim_state"') && smoke.includes('case "zero_anim_chat"') && smoke.includes('case "zero_anim_encode_video"'), "冒烟缺少 zero_anim_* 桩");
assert.ok(smoke.includes("#toolboxZeroAnim") && smoke.includes('"12 个工具"'), "冒烟需同步 12 个工具与零生图动画入口");

console.log("zero-anim tests passed");
