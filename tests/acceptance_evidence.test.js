// v2.33.65：本地验收失败证据包回归清单（纯 Node 脚本，node tests/acceptance_evidence.test.js）。
// src/main.js 有 DOM 依赖，无法直接 import；这里按项目既有约定做源码守卫 + 纯逻辑镜像。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const rust = readFileSync(new URL("src-tauri/src/acceptance_evidence.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) Rust 证据模块必须生成期望 / 实际 / 产物路径 / 时间戳，并且只写本机应用产物
for (const token of [
  'pub struct EvidenceItem', 'pub expected', 'pub actual', 'pub artifacts', 'pub timestamp',
  'pub clipboard_text', 'pub fn clipboard_text', 'pub fn build_pack', 'pub fn record_history',
  'pub fn list_history', 'pub fn compare_history', 'HISTORY_LIMIT: usize = 30',
  'history_dir(dir)', '".forge"', '"verify"', '"history"',
]) {
  assert.ok(rust.includes(token), `acceptance_evidence.rs 缺少 ${token}`);
}
assert.ok(rust.includes("不联网"), "证据模块必须声明不联网");
assert.ok(rust.includes("local_only: true"), "证据包必须标记仅本机");
assert.ok(rust.includes("remove_file(history_file"), "历史裁剪只允许删应用产物文件");

// 2) 命令层：三个 async + spawn_blocking 命令、路径校验、注册
for (const name of ["acceptance_failure_evidence", "acceptance_failure_history", "acceptance_failure_compare"]) {
  const start = commands.indexOf(`pub async fn ${name}`);
  assert.ok(start > 0, `commands.rs 缺少 ${name}`);
  const chunk = commands.slice(start, start + 1600);
  assert.ok(chunk.includes("spawn_blocking"), `${name} 必须 async + spawn_blocking`);
  assert.ok(chunk.includes("project_dir"), `${name} 必须校验项目路径`);
  assert.ok(lib.includes(`commands::${name}`), `lib.rs 未注册 ${name}`);
}

// 3) 前端：验收卡片证据条目 + 复制按钮 + 历史入口 + 并列工具页 + 转义
for (const token of [
  'data-acc="copy-evidence"', 'data-acc="open-history"', 'acc-evidence-pack',
  'copyAcceptanceEvidence', 'openAcceptanceEvidencePage', 'mountAcceptanceEvidencePage',
  'acceptanceFailureEvidence', 'acceptance_failure_compare', 'acceptance_failure_history',
  'S.toolPage = "acceptance-evidence"', 'id="aeBody"', 'class="ae-split"', 'id="aeBack"',
  'vt-split-left', 'vt-split-right',
]) {
  assert.ok(main.includes(token), `src/main.js 缺少 ${token}`);
}
assert.ok(main.includes('${esc(it.expected') && main.includes('${esc(it.actual') && main.includes('${esc(a)}'),
  "证据字段与产物路径必须转义");
assert.ok(!main.includes("navigator.clipboard.writeText(text)"), "复制应走统一剪贴板封装，不应在证据页重复实现");
assert.ok(main.includes('${st.evidence?.items || []}'), "验收卡片应读取本机证据包");
assert.ok(main.includes('S.toolPage === "acceptance-evidence"') && main.includes('mountAcceptanceEvidencePage(host)'),
  "工具页应接入 renderApp 分支");
assert.ok(main.includes('btn.addEventListener("click", () => void selectAeHistory(btn.dataset.id))'),
  "历史列表应有切换条目的事件绑定");

// 4) 冒烟必须覆盖证据明细、复制内容、历史对比与布局入口
for (const token of [
  'case "acceptance_failure_evidence"', 'case "acceptance_failure_history"', 'case "acceptance_failure_compare"',
  "acc-evidence-pack", "复制本地修复上下文", "window.__copiedText", "已修复", "仍失败", "新增失败",
  "#aeBody .ae-split", "#aeBack", "30b2-验收失败证据明细",
]) {
  assert.ok(smoke.includes(token), `scripts/ui_smoke.py 缺少 ${token}`);
}

// 5) 逻辑镜像：期望 / 实际 / 产物路径提取与历史对比
function extractEvidence(output) {
  const lines = output.split("\n");
  const find = (key) => lines.find((l) => l.toLowerCase().includes(key))?.split(":").slice(1).join(":").trim() || "";
  const location = lines.find((l) => /src\/.*:\d+/.test(l))?.match(/src\/[^\s:]+:\d+/)?.[0] || "";
  return {
    expected: find("expected"), actual: find("received"), artifact: location,
    timestamp: "2026-12-20 10:00:00",
  };
}
const evidence = extractEvidence("Expected: 3\nReceived: 2\n  at src/cart.tsx:12:5");
assert.equal(evidence.expected, "3");
assert.equal(evidence.actual, "2");
assert.equal(evidence.artifact, "src/cart.tsx:12");
assert.ok(evidence.timestamp.includes("2026-12-20"));

const clipboard = `【本地验收失败证据】\n期望：${evidence.expected}\n实际：${evidence.actual}\n相关产物：${evidence.artifact}`;
assert.ok(clipboard.includes("期望：3") && clipboard.includes("实际：2") && clipboard.includes("src/cart.tsx:12"));

function compare(before, after) {
  const prev = new Set(before.map((x) => x.id));
  const now = new Set(after.map((x) => x.id));
  return {
    fixed: before.filter((x) => !now.has(x.id)).map((x) => x.label),
    stillFailed: before.filter((x) => now.has(x.id)).map((x) => x.label),
    newlyFailed: after.filter((x) => !prev.has(x.id)).map((x) => x.label),
  };
}
const result = compare(
  [{ id: "build", label: "构建" }, { id: "test", label: "单元测试" }],
  [{ id: "test", label: "单元测试" }, { id: "lint", label: "Lint" }],
);
assert.deepEqual(result.fixed, ["构建"]);
assert.deepEqual(result.stillFailed, ["单元测试"]);
assert.deepEqual(result.newlyFailed, ["Lint"]);

console.log("acceptance-evidence: 5 组回归用例通过");
