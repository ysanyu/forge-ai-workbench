// v2.33.115：工具命令参数契约回归（纯 Node 脚本：node tests/tool-contract.test.js）。
// src/main.js 有 DOM 依赖，无法直接 import；契约校验逻辑在 src/tool-contract.js 中，
// 这里直接 import 真实模块断言「缺 input / 空 input / 畸形 input 不发起 invoke」，
// 再用源码守卫确认 main.js / Rust / 界面 / 冒烟桩串在同一条契约上。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  TOOL_COMMAND_CONTRACTS,
  STRUCTURE_INPUT_FIELDS,
  TOOL_ERROR_CODES,
  normalizeToolCommandName,
  summarizeToolPayload,
  validateToolContract,
  parseToolContractError,
  toolErrorInfo,
  toolContractDiagnosticText,
  createToolInvoker,
} from "../src/tool-contract.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const contractModule = readFileSync(new URL("src/tool-contract.js", root), "utf8");
const rustModule = readFileSync(new URL("src-tauri/src/tool_contract.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 前端包装器与命令参数映射表：统一走 invokeTool + 共享 { input } 载荷
for (const token of [
  "createToolInvoker",
  "const invokeTool = createToolInvoker",
  "STRUCTURE_INPUT_FIELDS",
  "function structureContractPayload",
  'invokeTool("video_transcript_structure", structureContractPayload(input))',
  'invokeTool("video_transcript_export_categories"',
  'data-act="copyStructureDiag"',
  "toolContractDiagnosticText",
  "toolContractFailureInfo",
  "function toolErrorBannerHtml",
  "toolErrorBannerHtml(st)",
  "copyContractDiagnostic",
  'data-act="copyToolDiag"',
]) {
  assert.ok(main.includes(token), `src/main.js 缺少 ${token}`);
}
for (const label of ["Blender 渲染", "Sculta 3D 工坊", "技能 / 工具嗅探", "UP 主作品解析"]) {
  assert.ok(main.includes(`copyContractDiagnostic(st.errorInfo, "${label}")`), `main.js 缺少 ${label} 的复制诊断入口`);
}
assert.ok(main.includes('st.parseErrorInfo = toolContractFailureInfo(e)'), "视频解析失败必须保存可复制诊断");
assert.ok(!main.includes('invokeCommand("videoTranscriptStructure"'), "旧的直接传 input 字段（缺 input 包装）必须移除");
assert.ok(main.includes("...structureContractPayload(input)"), "章节导出必须复用同一份结构化参数契约");
assert.ok(main.includes("st.structureErrorInfo = toolContractFailureInfo(e)"), "结构化错误必须保存可复制诊断");
assert.ok(main.includes('st.structureExportErrorInfo = toolContractFailureInfo(e)'), "导出错误必须保存可复制诊断");
assert.ok(!main.includes('invoke("video_transcript_structure"'), "结构化命令必须走 invokeTool 前置校验");

// 2) 纯模块契约表：短视频与 UP 主结构化共用同一契约，字段清单完整
assert.deepEqual(STRUCTURE_INPUT_FIELDS, [
  "sourceKind", "title", "source", "transcript", "subtitles",
  "startMs", "endMs", "durationMs", "chapterMode", "chapterValue",
  "quoteLimit", "chapterEdits", "quoteEdits",
]);
assert.deepEqual(TOOL_COMMAND_CONTRACTS.video_transcript_structure.required, ["input"]);
assert.ok(TOOL_COMMAND_CONTRACTS.video_transcript_export_categories.required.includes("input"));
assert.ok(TOOL_COMMAND_CONTRACTS.video_transcript_export_categories.required.includes("dir"));
assert.ok(TOOL_COMMAND_CONTRACTS.video_transcript_export_categories.required.includes("formats"));
assert.equal(normalizeToolCommandName("videoTranscriptStructure"), "video_transcript_structure");
assert.equal(TOOL_ERROR_CODES.MISSING_INPUT, "missing_input");

// 3) Rust：serde 入参结构体 + missing_input 等领域错误码 + 命令层使用
assert.ok(lib.includes("mod tool_contract;"), "lib.rs 未注册 tool_contract 模块");
for (const token of [
  "pub struct StructureCommandArgs",
  "pub struct PackCommandArgs",
  "pub struct ToolContractError",
  "pub enum ContractErrorCode",
  "MissingInput", "EmptyInput", "MalformedInput",
  "pub fn parse_structure_input",
  "pub fn parse_pack_input",
  "pub fn summarize_fields",
  "pub fn summarize_text_arg",
  "pub fn summarize_list_arg",
  "pub fn parse_command_args",
  "pub fn require_object_arg",
  "pub fn require_string_list",
  "pub fn require_bool",
  "pub fn require_positive_u32",
  "pub fn require_non_empty_string",
  "pub fn require_formats",
  "pub fn to_json",
  "pub fn parse(raw: &str)",
  "pub expected: String",
  "pub actual: String",
  "pub evidence: String",
  "with_triple",
]) {
  assert.ok(rustModule.includes(token), `tool_contract.rs 缺少 ${token}`);
}
// 五类工具命令的 Rust 侧统一参数守卫：缺失参数改为 Option 并由 tool_contract 返回结构化错误
for (const [name, field] of [
  ["video_parse", "input: Option<String>"],
  ["video_export", "info: Option<serde_json::Value>"],
  ["video_history_detail", "path: Option<String>"],
  ["video_history_parse", "path: Option<String>"],
  ["video_transcript_chapters", "path: Option<String>"],
  ["video_transcript_export", "dir: Option<String>"],
  ["creator_analyze", "inputs: Option<Vec<String>>"],
  ["creator_report", "path: Option<String>"],
  ["blender_generate", "prompt: Option<String>"],
  ["sculta_generate", "prompt: Option<String>"],
  ["radar_search", "query: Option<String>"],
]) {
  const start = commands.indexOf(`pub async fn ${name}`);
  assert.ok(start > 0, `commands.rs 缺少 ${name}`);
  const chunk = commands.slice(start, start + 5200);
  assert.ok(chunk.includes(field), `${name} 缺少守卫入参 ${field}`);
  assert.ok(chunk.includes("spawn_blocking"), `${name} 必须保持 async + spawn_blocking`);
  assert.ok(chunk.includes("tool_contract::"), `${name} 未走本地契约校验`);
}
assert.ok(commands.includes("require_object_arg::<crate::video_tool::VideoInfo>"), "video_export 必须走统一对象参数守卫");
assert.ok(commands.includes("parse_command_args::<"), "Rust 必须使用统一 serde 参数解析包装");
for (const name of [
  "video_transcript_structure",
  "video_transcript_export_categories",
  "video_transcript_pack_build",
  "video_transcript_pack_export",
  "video_transcript_qa_check",
  "video_transcript_qa_fix_export",
]) {
  const start = commands.indexOf(`pub async fn ${name}`);
  assert.ok(start > 0, `commands.rs 缺少 ${name}`);
  const chunk = commands.slice(start, start + 3000);
  assert.ok(chunk.includes("input: Option<serde_json::Value>"), `${name} 应接住缺失的 input（Option<Value>）`);
  assert.ok(chunk.includes("spawn_blocking"), `${name} 必须保持 async + spawn_blocking`);
  assert.ok(chunk.includes("tool_contract::") || chunk.includes("tool_contract;"), `${name} 未走本地契约校验`);
}
assert.ok(commands.includes("StructureCommandArgs::from_raw(input)"), "章节结构化命令必须走 StructureCommandArgs");
assert.ok(commands.includes("PackCommandArgs::from_raw(input)"), "转写导出包命令必须走 PackCommandArgs");

// 4) 界面与样式：错误横幅带一键复制诊断 + 多行说明，不遮挡原主视图
assert.ok(css.includes(".vt-contract-error"), "styles.css 缺少 .vt-contract-error");
assert.ok(css.includes("white-space: pre-line"), "契约错误横幅需要保留多行说明");
assert.ok(smoke.includes("copyStructureDiag"), "ui_smoke 缺少复制诊断断言");
assert.ok(smoke.includes("Forge 工具命令契约诊断"), "ui_smoke 缺少诊断文本断言");
assert.ok(smoke.includes("__structureRawArgKeys"), "ui_smoke 缺少 { input } 参数形状断言");
assert.ok(smoke.includes("args.input"), "ui_smoke 结构化作响应读取 args.input");
assert.ok(contractModule.includes("upload") === false && contractModule.includes("不上传"), "诊断文本必须声明仅本机不上传");

// 5) 缺 input / 空 input / 畸形 input：全部拒绝且不发起 invoke
const calls = [];
const invokeTool = createToolInvoker(async (command, payload) => {
  calls.push({ command, payload });
  return { ok: true, command };
});

async function expectFailure(promise, expected) {
  let caught = null;
  try {
    await promise;
  } catch (e) {
    caught = e;
  }
  assert.ok(caught, `应拒绝：${expected.code}`);
  assert.equal(caught.code, expected.code, `错误码不符：${caught.message}`);
  assert.equal(caught.command, expected.command || "video_transcript_structure");
  if (expected.field !== undefined) assert.equal(caught.field, expected.field, `字段级提示不符：${caught.message}`);
  if (expected.messagePart) assert.ok(caught.message.includes(expected.messagePart), `提示缺少「${expected.messagePart}」：${caught.message}`);
  assert.ok(caught.local, true, "必须是本地错误码 / 本机校验");
  assert.ok(caught.paramSummary, "错误必须带参数摘要");
  assert.ok(caught.expected, "错误必须带期望段");
  assert.ok(caught.actual, "错误必须带实际段");
  assert.ok(caught.evidence, "错误必须带证据段");
  assert.ok(String(caught.message).includes(`错误码：${caught.code}`), "错误文案必须包含本地错误码");
  assert.ok(String(caught.message).includes(`命令：${caught.command}`), "错误文案必须包含命令名");
  assert.ok(String(caught.message).includes("期望："), "错误文案必须包含期望段");
  assert.ok(String(caught.message).includes("实际："), "错误文案必须包含实际段");
  assert.ok(String(caught.message).includes("证据："), "错误文案必须包含证据段");
  return caught;
}

const validSubtitles = [{ startMs: 0, endMs: 1000, text: "开场" }];

await expectFailure(
  invokeTool("video_transcript_structure", { title: "测试视频", subtitles: validSubtitles }),
  { code: "missing_input", field: "input", messagePart: "缺少必填参数 input" },
);
await expectFailure(
  invokeTool("video_transcript_structure", { input: null }),
  { code: "missing_input", field: "input" },
);
await expectFailure(
  invokeTool("video_transcript_structure", { input: {} }),
  { code: "empty_input", field: "input", messagePart: "空对象" },
);
await expectFailure(
  invokeTool("video_transcript_structure", { input: { title: "只有标题", subtitles: [], transcript: "" } }),
  { code: "empty_input", field: "input.transcript", messagePart: "至少需要一项" },
);
await expectFailure(
  invokeTool("video_transcript_structure", { input: "不是对象" }),
  { code: "malformed_input", field: "input", messagePart: "必须是对象" },
);
await expectFailure(
  invokeTool("video_transcript_structure", { input: { subtitles: "不是数组" } }),
  { code: "malformed_input", field: "input.subtitles", messagePart: "应为数组" },
);
await expectFailure(
  invokeTool("video_transcript_structure", { input: { subtitles: ["坏项"] } }),
  { code: "malformed_input", field: "input.subtitles[0]" },
);
await expectFailure(
  invokeTool("video_transcript_structure", { input: { subtitles: validSubtitles, chapterValue: "30" } }),
  { code: "malformed_input", field: "input.chapterValue", messagePart: "非负数字" },
);
assert.equal(calls.length, 0, "缺 input / 空 input / 畸形 input 都不能发起 invoke");

// 6) 正常路径：camelCase 别名归一化，短视频 / UP 主共用同一契约与 { input } 结构
const okVideo = await invokeTool("videoTranscriptStructure", {
  input: { sourceKind: "video", title: "短视频", subtitles: validSubtitles, chapterValue: 30, quoteLimit: 3 },
});
assert.equal(okVideo.ok, true);
const okCreator = await invokeTool("video_transcript_structure", {
  input: { sourceKind: "creator", title: "UP 主", transcript: "[00:00:01] 带时间戳转写", chapterValue: 30 },
});
assert.equal(okCreator.ok, true);
assert.equal(calls.length, 2);
assert.equal(calls[0].command, "video_transcript_structure");
assert.equal(calls[1].command, "video_transcript_structure");
assert.ok(calls.every((c) => c.payload && c.payload.input && typeof c.payload.input === "object"), "必须统一传 { input }");

// 导出命令：共享结构化契约 + dir / formats 必填
await expectFailure(
  invokeTool("video_transcript_export_categories", { dir: "/tmp/out", formats: ["srt"] }),
  { code: "missing_input", command: "video_transcript_export_categories", field: "input" },
);
await expectFailure(
  invokeTool("video_transcript_export_categories", { input: { subtitles: validSubtitles }, formats: ["srt"] }),
  { code: "missing_param", command: "video_transcript_export_categories", field: "dir" },
);
await expectFailure(
  invokeTool("video_transcript_export_categories", { input: { subtitles: validSubtitles }, dir: "/tmp/out", formats: [] }),
  { code: "empty_param", command: "video_transcript_export_categories", field: "formats" },
);
const beforeExportCalls = calls.length;
await invokeTool("video_transcript_export_categories", {
  input: { subtitles: validSubtitles }, dir: "/tmp/out", formats: ["srt", "markdown"],
});
assert.equal(calls.length, beforeExportCalls + 1);
assert.deepEqual(calls.at(-1).payload.formats, ["srt", "markdown"]);

// 7) 转写导出包 / 其它工具命令契约
await expectFailure(
  invokeTool("video_transcript_pack_build", { project: "/tmp/p" }),
  { code: "missing_input", command: "video_transcript_pack_build", field: "input" },
);
await expectFailure(
  invokeTool("video_transcript_pack_build", { project: "/tmp/p", input: {} }),
  { code: "empty_input", command: "video_transcript_pack_build", field: "input" },
);
await expectFailure(
  invokeTool("video_transcript_pack_build", { project: "/tmp/p", input: { transcriptPath: "  " } }),
  { code: "empty_input", command: "video_transcript_pack_build", field: "input.transcriptPath" },
);
await expectFailure(
  invokeTool("video_transcript_qa_check", { project: "/tmp/p", input: { transcriptPath: "t.json", options: { value: "30" } } }),
  { code: "malformed_input", command: "video_transcript_qa_check", field: "input.options.value" },
);
await expectFailure(
  invokeTool("creator_analyze", { inputs: [] }),
  { code: "empty_param", command: "creator_analyze", field: "inputs" },
);
await expectFailure(
  invokeTool("creator_analyze", {}),
  { code: "missing_param", command: "creator_analyze", field: "inputs" },
);
await expectFailure(
  invokeTool("creator_analyze", { inputs: ["https://example.com/1", "  "] }),
  { code: "malformed_param", command: "creator_analyze", field: "inputs[1]" },
);
await expectFailure(
  invokeTool("creator_report", {}),
  { code: "missing_param", command: "creator_report", field: "path" },
);
await expectFailure(
  invokeTool("video_parse", { input: "   " }),
  { code: "empty_input", command: "video_parse", field: "input" },
);
await expectFailure(
  invokeTool("video_parse", {}),
  { code: "missing_input", command: "video_parse", field: "input" },
);
await expectFailure(
  invokeTool("video_export", {}),
  { code: "missing_param", command: "video_export", field: "info" },
);
await expectFailure(
  invokeTool("video_export", { info: {} }),
  { code: "malformed_param", command: "video_export", field: "info" },
);
await expectFailure(
  invokeTool("video_transcript_chapters", {}),
  { code: "missing_param", command: "video_transcript_chapters", field: "path" },
);
await expectFailure(
  invokeTool("video_transcript_export", { dir: "/tmp/out", formats: ["srt"], title: "标题" }),
  { code: "empty_input", command: "video_transcript_export", field: "subtitles" },
);
await expectFailure(
  invokeTool("blender_generate", { prompt: "" }),
  { code: "empty_param", command: "blender_generate", field: "prompt" },
);
await expectFailure(
  invokeTool("blender_generate", {}),
  { code: "missing_param", command: "blender_generate", field: "prompt" },
);
await expectFailure(
  invokeTool("sculta_generate", { prompt: "  " }),
  { code: "empty_param", command: "sculta_generate", field: "prompt" },
);
await expectFailure(
  invokeTool("sculta_generate", {}),
  { code: "missing_param", command: "sculta_generate", field: "prompt" },
);
await expectFailure(
  invokeTool("radar_search", { query: "   " }),
  { code: "empty_param", command: "radar_search", field: "query" },
);
await expectFailure(
  invokeTool("radar_search", {}),
  { code: "missing_param", command: "radar_search", field: "query" },
);
assert.equal(calls.length, beforeExportCalls + 1, "上述校验失败的调用都不应触发 invoke");

// 7b) 五类工具调用都能正常通过本地守卫并发起 invoke（覆盖短视频 / UP 主 / Blender / Sculta / 嗅探）
const beforeFive = calls.length;
await invokeTool("creator_analyze", { inputs: ["https://example.com/1"], channel: 1 });
await invokeTool("creator_report", { path: "/tmp/report.md" });
await invokeTool("video_parse", { input: "https://v.douyin.com/abc/" });
await invokeTool("video_export", { info: { platform: "douyin", title: "t" }, channel: 1 });
await invokeTool("video_transcript_chapters", { path: "/tmp/a.mp4", subtitles: validSubtitles });
await invokeTool("video_transcript_export", { dir: "/tmp/out", formats: ["srt"], title: "标题", subtitles: validSubtitles });
await invokeTool("blender_generate", { prompt: "雪山", aspect: "9:16", quality: "standard", mode: "still" });
await invokeTool("sculta_generate", { prompt: "法兰盘", animate: true, render: true, renderMode: "fast", resolution: 1024 });
await invokeTool("radar_search", { query: "pdf", channel: 1 });
assert.equal(calls.length, beforeFive + 9, "五类工具合法调用都应发起 invoke");

// 8) 参数摘要脱敏 + 诊断文本只在本机、不上传
const secretCookie = ["session", "should", "not", "leak"].join("_");
const secretKeyName = ["cook", "ie"].join("");
const payloadForSummary = {
  apiKey: "ak_live_should_not_leak",
  title: "测试视频",
  subtitles: validSubtitles,
  transcript: "很长的转写".repeat(20),
};
payloadForSummary[secretKeyName] = secretCookie;
const summary = summarizeToolPayload(payloadForSummary);
assert.ok(!summary.includes("ak_live_should_not_leak"), `apiKey 原文泄露：${summary}`);
assert.ok(!summary.includes(secretCookie), `敏感 cookie 原文泄露：${summary}`);
assert.ok(summary.includes("apiKey=[已隐藏]") && summary.includes("subtitles=数组(1项)"));
assert.ok(summary.includes("文本("), "长文本只显示长度");
assert.ok(summary.length <= 280);

const localErr = await expectFailure(
  invokeTool("video_transcript_structure", { title: "测试视频" }),
  { code: "missing_input", field: "input" },
);
const localInfo = toolErrorInfo(localErr);
assert.equal(localInfo.stage, "local");
const localDiag = toolContractDiagnosticText(localInfo);
for (const part of [
  "Forge 工具命令契约诊断（仅本机，不上传）",
  "命令：video_transcript_structure",
  "错误码：missing_input",
  "字段：input",
  "期望：",
  "实际：",
  "证据：",
  "参数摘要：",
  "下一步：",
  "本机前置校验（已阻止 invoke）",
  "不上传",
]) {
  assert.ok(localDiag.includes(part), `诊断文本缺少 ${part}：\n${localDiag}`);
}

// 9) 后端返回的结构化错误 / 普通错误也能归一化成 command + 参数摘要 + 本地错误码
const backendInvoker = createToolInvoker(async () => {
  throw new Error(JSON.stringify({
    code: "malformed_input",
    command: "video_transcript_structure",
    field: "input",
    message: "参数 input 内容不符合命令参数契约：invalid type: string，expected u64。",
    expected: "input 为符合结构化契约的对象（sourceKind / title / subtitles / transcript）",
    actual: "字段 input 反序列化失败：invalid type: string, expected u64",
    evidence: "command=video_transcript_structure；field=input；参数摘要：subtitles=数组(2项)；serde 错误：invalid type: string",
    paramSummary: "title=\"测试\"; subtitles=数组(2项)",
    hint: "请检查字幕 / 章节编辑 / 金句编辑里的字段名与类型后再提交。",
    local: true,
  }));
});
let backendErr = null;
try {
  await backendInvoker("video_transcript_structure", { input: { subtitles: validSubtitles } });
} catch (e) {
  backendErr = e;
}
assert.ok(backendErr && backendErr.code === "malformed_input" && backendErr.command === "video_transcript_structure");
assert.ok(backendErr.paramSummary.includes("subtitles=数组(2项)"));
assert.ok(backendErr.message.includes("参数摘要：title="));
assert.ok(backendErr.message.includes("期望：") && backendErr.message.includes("实际：") && backendErr.message.includes("证据："));
assert.ok(backendErr.expected.includes("结构化契约") && backendErr.actual.includes("反序列化失败") && backendErr.evidence.includes("serde 错误"));
const backendDiag = toolContractDiagnosticText(toolErrorInfo(backendErr));
assert.ok(backendDiag.includes("校验阶段：后端返回") && backendDiag.includes("不上传"));
assert.ok(backendDiag.includes("期望：") && backendDiag.includes("实际：") && backendDiag.includes("证据："));
assert.ok(backendDiag.includes("serde 错误"), backendDiag);

// 9b) 旧版后端只回 message/hint：前端自动补齐三段式，不让界面缺字段
const legacyInvoker = createToolInvoker(async () => {
  throw new Error(JSON.stringify({
    code: "missing_input",
    command: "video_transcript_structure",
    field: "input",
    message: "缺少必填参数 input。",
    paramSummary: "title=\"旧版\"",
    hint: "请改成 { input: {...} }。",
    local: true,
  }));
});
let legacyErr = null;
try {
  await legacyInvoker("video_transcript_structure", { input: { subtitles: validSubtitles } });
} catch (e) {
  legacyErr = e;
}
assert.ok(legacyErr && legacyErr.expected && legacyErr.actual && legacyErr.evidence, "旧版后端错误也要补齐三段式");
assert.ok(legacyErr.evidence.includes("video_transcript_structure") && legacyErr.evidence.includes("旧版"));

const plainInvoker = createToolInvoker(async () => {
  throw "invalid args `input` for command `video_transcript_structure`: missing required key input";
});
let plainErr = null;
try {
  await plainInvoker("video_transcript_structure", { input: { subtitles: validSubtitles } });
} catch (e) {
  plainErr = e;
}
assert.ok(plainErr && plainErr.code === "missing_input", `普通后端 missing input 应归类为 missing_input：${plainErr?.code}`);
assert.ok(plainErr.command === "video_transcript_structure" && plainErr.paramSummary, "普通后端错误也要带 command 与参数摘要");
assert.equal(parseToolContractError("普通字符串错误"), null);

// 10) 直接调用纯校验器入口的返回形状
const direct = validateToolContract("video_transcript_structure", { title: "缺失 input" });
assert.equal(direct.ok, false);
assert.equal(direct.detail.code, "missing_input");
assert.equal(direct.command, "video_transcript_structure");
assert.equal(validateToolContract("video_transcript_structure", { input: { subtitles: validSubtitles } }).ok, true);

console.log("tool-contract: 11 组回归用例通过（含三段式与五类工具守卫）");
