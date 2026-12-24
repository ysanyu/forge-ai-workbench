// v2.33.113：本地验收清单中心回归清单（纯 Node 脚本，node tests/acceptance-report.test.js）。
// src/main.js 有 DOM 依赖，无法直接 import；按项目既有约定做源码守卫 + 纯逻辑镜像。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const rust = readFileSync(new URL("src-tauri/src/quality_report.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");

// 1) Rust schema：四栏 + 来源 + 严重级别 + 勾选 / 已处理状态，本机 0600 原子写
for (const token of [
  'pub struct QualityRow', 'pub expected', 'pub actual', 'pub evidence', 'pub severity',
  'pub source', 'pub checked', 'pub handled', 'pub struct QualityReport',
  'pub struct QualityReportState', 'pub fn collect', 'pub fn update_item', 'pub fn rerun_prompt',
  '0o600', 'fs::rename', 'MAX_ROWS', 'let mut hash: u64',
]) {
  assert.ok(rust.includes(token), `quality_report.rs 缺少 ${token}`);
}
assert.ok(rust.includes("不上传任何文件"), "重跑提示词必须声明不联网");

// 2) 命令层：三个 async + spawn_blocking 命令、项目目录校验、注册
for (const name of ["quality_report_load", "quality_report_mark", "quality_report_rerun_prompt"]) {
  const start = commands.indexOf(`pub async fn ${name}`);
  assert.ok(start > 0, `commands.rs 缺少 ${name}`);
  const chunk = commands.slice(start, start + 1400);
  assert.ok(chunk.includes("spawn_blocking"), `${name} 必须 async + spawn_blocking`);
  if (name !== "quality_report_rerun_prompt") assert.ok(chunk.includes("project_dir"), `${name} 必须校验项目目录`);
  assert.ok(lib.includes(`commands::${name}`), `lib.rs 未注册 ${name}`);
}

// 3) 前端：验收面板、四栏、勾选、定位、标记、重跑、并列布局、转义
for (const token of [
  'id="qrPage"', 'id="qrBody"', 'class="vt-page-body vt-stack"', 'qr-split',
  'data-qr-act="filter"', 'data-qr-act="check"', 'data-qr-act="locate"',
  'data-qr-act="toggleHandled"', 'data-qr-act="rerun"',
  'quality_report_load', 'quality_report_mark', 'quality_report_rerun_prompt',
  'mountQualityReportPage', 'qrOpen', 'queueQualityChecklist',
  'S.toolPage === "quality-report"', 'data-tc-qa="quality-report"',
  'bindQualityReportButton', 'id="qualityBanner"',
]) {
  assert.ok(main.includes(token), `src/main.js 缺少 ${token}`);
}
assert.ok(main.includes('${esc(item.expected') && main.includes('${esc(item.actual') && main.includes('${esc(item.evidence'),
  "四栏报告文本必须转义");
assert.ok(main.includes('${esc(r.actual') && main.includes('${esc(r.location'), "清单文本必须转义");
assert.ok(!main.includes('navigator.clipboard.writeText(prompt)'), "重跑应走统一剪贴板封装");

// 4) 工具箱首页不得新增质检卡片，入口只在任务中心 / 工具页
const toolbox = main.slice(main.indexOf("function toolboxPageHtml"), main.indexOf("function bindToolboxPage"));
assert.ok(!toolbox.includes("quality-report"), "工具箱首页不得新增验收清单卡片");
assert.ok((toolbox.match(/data-tool=/g) || []).length === 7, "工具箱首页保持功能入口：短视频 / Blender / Sculta / UP 主 / 技能嗅探 / 磁盘空间 / 骨架运动图鉴");

// 5) CSS：报告卡片 / 阻断标签 / 证据摘要 / 通过状态样式，变量已存在
for (const token of ['.qr-grid', '.qr-sev.error', '.qr-evidence', '.qr-sev.pass', '.qr-split', '.qr-banner']) {
  assert.ok(css.includes(token), `styles.css 缺少 ${token}`);
}

// 6) 冒烟：四栏、勾选、定位、标记、重跑、布局入口与不覆盖旧报告
for (const token of [
  'case "quality_report_load"', 'case "quality_report_mark"', 'case "quality_report_rerun_prompt"',
  '#qrPage', '#qrBody .qr-split', '#qrBack', '严重级别',
  'window.__qrMarkArgs', 'window.__qrRerunArgs', 'window.__copiedText',
]) {
  assert.ok(smoke.includes(token), `scripts/ui_smoke.py 缺少 ${token}`);
}

// 7) 纯逻辑镜像：稳定 id 与结论计算
function stableId(parts) {
  let hash = 0xcbf29ce484222325n;
  for (const part of parts) {
    for (const b of Buffer.from(part, "utf8")) {
      hash ^= BigInt(b);
      hash = BigInt.asUintN(64, hash * 0x100000001b3n);
    }
    hash ^= 0xffn;
    hash = BigInt.asUintN(64, hash * 0x100000001b3n);
  }
  return `qr-${hash.toString(16).padStart(16, "0")}`;
}
const a = stableId(["prototype", "nav", "缺少导航"]);
const b = stableId(["ui", "nav", "缺少导航"]);
assert.equal(a, stableId(["prototype", "nav", "缺少导航"]));
assert.notEqual(a, b);

function conclusion(rows) {
  const blocking = rows.filter(r => r.severity === "error" && !r.handled).length;
  const warn = rows.filter(r => r.severity === "warn" && !r.handled).length;
  return {
    blocking, warn,
    canAccept: rows.every(r => r.handled || r.severity === "info"),
  };
}
const c = conclusion([
  { severity: "error", handled: true },
  { severity: "warn", handled: false },
]);
assert.equal(c.blocking, 0);
assert.equal(c.warn, 1);
assert.equal(c.canAccept, false);

console.log("acceptance-report: 7 组回归用例通过");
