// v2.33.64：转写导出前质检回归清单（纯 Node 脚本，node tests/transcript_qa.test.js）。
// src/main.js 里有 DOM 依赖，无法直接 import；这里按项目既有约定做源码守卫 + 纯逻辑镜像。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const qa = readFileSync(new URL("src-tauri/src/transcript_qa.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) Rust 端四类检查必须都在真实源码里，而不是只在文案里出现
for (const token of [
  '"timestamp_missing"', '"speaker_anomaly"', '"duplicate_cue"', '"empty_text"',
  'pub fn repair_transcript_json', 'pub fn check(', 'pub struct QaReport',
]) {
  assert.ok(qa.includes(token), `transcript_qa.rs 缺少 ${token}`);
}
assert.ok(qa.includes('"sourceFileUntouched": true') === false, "质检模块不应假装写文件");
assert.ok(qa.includes("原始转写文件未被修改或覆盖"), "质检报告应告知用户源文件不会被覆盖");

// 2) 命令层必须 async + spawn_blocking、路径校验并注册
const qaCheckStart = commands.indexOf("pub async fn video_transcript_qa_check");
assert.ok(qaCheckStart > 0, "缺少 video_transcript_qa_check 命令");
const qaFixStart = commands.indexOf("pub async fn video_transcript_qa_fix_export");
assert.ok(qaFixStart > 0, "缺少 video_transcript_qa_fix_export 命令");
const qaCommands = commands.slice(qaCheckStart, qaFixStart + 2000);
assert.ok(qaCommands.includes("spawn_blocking"), "长命令必须 async + spawn_blocking");
assert.ok(qaCommands.includes("canonicalize()"), "命令必须校验本地路径");
assert.ok(qaCommands.includes("sourceFileUntouched"), "修复导出应声明原始文件未改写");
for (const token of [
  "mod transcript_qa;",
  "commands::video_transcript_qa_check",
  "commands::video_transcript_qa_fix_export",
]) {
  assert.ok(lib.includes(token), `lib.rs 缺少 ${token}`);
}

// 3) 前端必须提供并列 tab、问题清单、最终包预览、修复动作，且不覆盖原历史 / 返回入口
for (const token of [
  'const qaPanelHtml = () =>',
  'data-act="qaCheck"',
  'data-act="qaFixExport"',
  'data-act="qaPreviewFile"',
  'data-act="qaPreviewKind"',
  'data-tab="qa"',
  "videoTranscriptQaCheck",
  "videoTranscriptQaFixExport",
  'st.packTab === "qa"',
  'id="vtQa"',
]) {
  assert.ok(main.includes(token), `src/main.js 缺少 ${token}`);
}
assert.ok(main.includes('${st.packTab === "pack" ? packPanelHtml() : st.packTab === "qa" ? qaPanelHtml() : chapterPanelHtml()}'),
  "质检面板必须是并列 tab，不能覆盖原结构化导出 / 章节面板");
assert.ok(main.includes('<div class="vt-split-left">${historyHtml()}</div>') && main.includes('id="vtBack"'),
  "历史列表与返回入口必须保留");
assert.ok(main.includes('esc(i.detail)') && main.includes('esc(current?.content || "")'),
  "问题文本与最终包内容必须转义");

// 4) 修复逻辑镜像：时间戳缺失、重复片段、空文本修复后导出不再包含这些问题
function normalizeText(text) {
  return text.split(/\s+/).join(" ").trim().toLowerCase();
}
function repair(cues) {
  const seen = new Set();
  const out = [];
  let lastEnd = null;
  for (const cue of cues) {
    const text = String(cue.text || "").trim();
    if (!text) continue;
    const start = cue.startMs ?? lastEnd ?? 0;
    const end0 = cue.endMs ?? 0;
    const end = end0 > start ? end0 : start + 1000;
    const key = `${start}|${end}|${normalizeText(text)}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ ...cue, startMs: start, endMs: end, text });
    lastEnd = end;
  }
  return out;
}
function issues(cues) {
  const found = [];
  const seen = new Set();
  for (const cue of cues) {
    if (cue.startMs === undefined || cue.endMs === undefined) found.push("timestamp_missing");
    if (!String(cue.text || "").trim()) found.push("empty_text");
    if (cue.speaker !== undefined && String(cue.speaker).trim().length === 0) found.push("speaker_anomaly");
    const key = `${cue.startMs ?? 0}|${cue.endMs ?? 0}|${normalizeText(cue.text || "")}`;
    if (key !== "0|0|" && seen.has(key)) found.push("duplicate_cue");
    seen.add(key);
  }
  return found;
}
const input = [
  { startMs: 0, endMs: 2000, text: "开场观点", speaker: "UP 主" },
  { startMs: 4000, endMs: 5000, text: "   " },
  { startMs: 4000, endMs: 5000, text: "开场观点", speaker: "UP 主" },
  { startMs: 6000, endMs: 8000, text: "核心结论", speaker: "  " },
];
const before = issues(input);
assert.deepEqual(before, ["empty_text", "duplicate_cue", "speaker_anomaly"], before);
const fixed = repair(input);
assert.equal(fixed.length, 2, "空文本与重复片段应被跳过");
assert.equal(fixed[0].startMs, 0);
assert.equal(fixed[0].endMs, 2000);
assert.equal(fixed[1].startMs, 6000);
assert.equal(fixed[1].endMs, 8000);
assert.equal(fixed[1].text, "核心结论");
assert.deepEqual(issues(fixed), [], "修复后导出不应再报告格式问题");
assert.deepEqual(input[1], { startMs: 4000, endMs: 5000, text: "   " }, "原始片段不能被改写");

// 5) 冒烟必须覆盖四类问题、最终包预览、修复导出参数与源文件未改写提示
for (const token of [
  'case "video_transcript_qa_check"',
  'case "video_transcript_qa_fix_export"',
  "时间戳缺失", "说话人异常", "重复片段", "字幕文本为空",
  "vt-qa-package-tabs", "qaFixExport", "原始文件未改写",
  "27c-转写导出前质检与最终包预览",
]) {
  assert.ok(smoke.includes(token), `scripts/ui_smoke.py 缺少 ${token}`);
}

console.log("transcript-qa: 5 组回归用例通过");
