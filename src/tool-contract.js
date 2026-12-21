// 工具命令本地参数契约（v2.33.115）。
//
// Tauri 的 #[tauri::command] 在参数缺失时会直接抛出英文的 missing required key；
// 界面往往只剩一句难以理解的报错，而且可能已经发起了 invoke。
// 这里把「命令 → 必填参数 / 字段类型」收敛成一张表，invokeTool 在调用前先做
// 本地 schema 校验：缺 input、空 input、畸形 input 都直接阻止 invoke，
// 返回包含 command / 参数摘要 / 本地错误码的结构化错误，并支持一键复制诊断。
//
// 纯 JS、无 DOM 依赖，便于 tests/tool-contract.test.js 直接 import 回归。

export const TOOL_ERROR_CODES = Object.freeze({
  MISSING_INPUT: "missing_input",
  EMPTY_INPUT: "empty_input",
  MALFORMED_INPUT: "malformed_input",
  MISSING_PARAM: "missing_param",
  EMPTY_PARAM: "empty_param",
  MALFORMED_PARAM: "malformed_param",
  COMMAND_FAILED: "command_failed",
});

/// 短视频解析 / UP 主作品解析共用的结构化参数字段（与 Rust StructureInput 对齐）。
/// 两边只维护这一份字段列表，避免改表单时漏传字段。
export const STRUCTURE_INPUT_FIELDS = Object.freeze([
  "sourceKind", "title", "source", "transcript", "subtitles",
  "startMs", "endMs", "durationMs", "chapterMode", "chapterValue",
  "quoteLimit", "chapterEdits", "quoteEdits",
]);

const STRUCTURE_STRING_FIELDS = ["sourceKind", "title", "source", "transcript", "chapterMode"];
const STRUCTURE_NUMBER_FIELDS = ["startMs", "endMs", "durationMs", "chapterValue", "quoteLimit"];
const STRUCTURE_ARRAY_FIELDS = ["subtitles", "chapterEdits", "quoteEdits"];

const SENSITIVE_KEY_RE = /token|cookie|secret|apikey|api_key|authorization|passw/i;

function isPlainObject(value) {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function isMissing(value) {
  return value === undefined || value === null;
}

/** 前端 camelCase 命令名 → 后端 snake_case 命令名（与 Rust 注册名一致）。 */
export function normalizeToolCommandName(name) {
  return String(name || "")
    .trim()
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .toLowerCase();
}

function valueTypeName(value) {
  if (value === null) return "null";
  if (Array.isArray(value)) return "数组";
  if (typeof value === "string") return "字符串";
  if (typeof value === "number") return "数字";
  if (typeof value === "boolean") return "布尔值";
  if (typeof value === "object") return "对象";
  return typeof value;
}

function describeSummaryValue(key, value) {
  if (SENSITIVE_KEY_RE.test(String(key || ""))) return "[已隐藏]";
  if (isMissing(value)) return "null";
  if (typeof value === "string") {
    if (!value.trim()) return "空串";
    if (value.length <= 24 && !/[\r\n]/.test(value)) return JSON.stringify(value);
    return `文本(${value.length}字)`;
  }
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (Array.isArray(value)) return `数组(${value.length})`;
  if (typeof value === "object") {
    const allKeys = Object.keys(value);
    const keys = allKeys.slice(0, 4);
    return keys.length ? `对象{${keys.join(",")}${allKeys.length > 4 ? ",…" : ""}}` : "对象{}";
  }
  return typeof value;
}

/** 生成可安全复制 / 展示的参数摘要：只保留字段名与类型 / 长度，敏感字段一律隐藏。 */
export function summarizeToolPayload(payload, maxLen = 280) {
  if (isMissing(payload)) return "（空）";
  if (!isPlainObject(payload)) return `类型=${valueTypeName(payload)}`;
  const keys = Object.keys(payload);
  if (!keys.length) return "（空对象）";
  const parts = keys.slice(0, 16).map((key) => `${key}=${describeSummaryValue(key, payload[key])}`);
  if (keys.length > 16) parts.push(`…另有${keys.length - 16}个字段`);
  const text = parts.join("; ");
  return text.length > maxLen ? `${text.slice(0, Math.max(0, maxLen - 1))}…` : text;
}

function expectedForCode(code, field) {
  switch (code) {
    case TOOL_ERROR_CODES.MISSING_INPUT:
      return "传入 { input: {...} } 对象（含 subtitles 或 transcript）";
    case TOOL_ERROR_CODES.EMPTY_INPUT:
      return "input 至少包含 subtitles（字幕数组）或 transcript（带时间戳转写）";
    case TOOL_ERROR_CODES.MALFORMED_INPUT:
      return `参数 ${field || "input"} 的类型与结构符合命令契约`;
    case TOOL_ERROR_CODES.MISSING_PARAM:
      return `传入必填参数 ${field || ""}`.trim();
    case TOOL_ERROR_CODES.EMPTY_PARAM:
      return `参数 ${field || ""} 为非空值`.trim();
    case TOOL_ERROR_CODES.MALFORMED_PARAM:
      return `参数 ${field || ""} 格式正确`.trim();
    default:
      return "按工具命令参数契约传入完整参数";
  }
}

function evidenceFor(command, field, paramSummary) {
  const summary = String(paramSummary || "").trim() || "（无）";
  return `command=${command || "unknown"}；field=${field || "（无）"}；参数摘要：${summary}`;
}

function makeDetail(command, contract, payload, code, field, message, hint, stage = "local", extra = {}) {
  const paramSummary = summarizeToolPayload(payload);
  const expected = extra.expected || expectedForCode(code, field);
  const actual = extra.actual || message;
  const evidence = extra.evidence || evidenceFor(command, field, paramSummary);
  return {
    code,
    command,
    contractLabel: contract?.label || "",
    field: field || "",
    message,
    hint: hint || "",
    expected,
    actual,
    evidence,
    paramSummary,
    local: true,
    stage,
    at: new Date().toISOString(),
  };
}

/** 把结构化错误详情转成可读中文（含错误码 / 命令 / 期望 / 实际 / 证据 / 参数摘要 / 下一步）。 */
export function formatToolContractErrorMessage(detail) {
  const lines = [String(detail.message || "工具命令参数校验失败。")];
  lines.push(`错误码：${detail.code || "unknown"} · 命令：${detail.command || "unknown"}`);
  if (detail.field) lines.push(`字段：${detail.field}`);
  if (detail.expected) lines.push(`期望：${detail.expected}`);
  if (detail.actual) lines.push(`实际：${detail.actual}`);
  if (detail.evidence) lines.push(`证据：${detail.evidence}`);
  lines.push(`参数摘要：${detail.paramSummary || "（无）"}`);
  if (detail.hint) lines.push(`下一步：${detail.hint}`);
  return lines.join("\n");
}

/** 构造带结构化属性的 Error；现有 catch 里的 String(e) 仍能得到完整人话提示。 */
export function createToolContractError(detail) {
  const err = new Error(formatToolContractErrorMessage(detail));
  err.name = "ToolContractError";
  err.code = detail.code;
  err.command = detail.command;
  err.field = detail.field || "";
  err.hint = detail.hint || "";
  err.expected = detail.expected || "";
  err.actual = detail.actual || "";
  err.evidence = detail.evidence || "";
  err.paramSummary = detail.paramSummary || "";
  err.local = detail.local !== false;
  err.stage = detail.stage || "local";
  err.at = detail.at || new Date().toISOString();
  err.detail = { ...detail };
  err.isToolContractError = true;
  return err;
}

function requireInputObject(command, contract, payload) {
  const raw = isPlainObject(payload) ? payload.input : undefined;
  if (isMissing(raw)) {
    return makeDetail(
      command, contract, payload,
      TOOL_ERROR_CODES.MISSING_INPUT, "input",
      `缺少必填参数 input：${contract.label}需要传入 input 对象（不能把字段直接平铺在顶层）。`,
      "请改成 { input: { sourceKind, title, subtitles, transcript, ... } } 再调用；错误已在本机拦截，不会发起 invoke。",
    );
  }
  if (!isPlainObject(raw)) {
    return makeDetail(
      command, contract, payload,
      TOOL_ERROR_CODES.MALFORMED_INPUT, "input",
      `参数 input 必须是对象，当前是${valueTypeName(raw)}。`,
      "请把标题、字幕、转写文本等字段放进 input 对象后再调用；已在本机拦截，不会发起 invoke。",
    );
  }
  if (!Object.keys(raw).length) {
    return makeDetail(
      command, contract, payload,
      TOOL_ERROR_CODES.EMPTY_INPUT, "input",
      "参数 input 是空对象：至少需要 subtitles（字幕数组）或 transcript（带时间戳转写）之一。",
      "请先在工具里解析内容或生成本地字幕，再把非空参数放进 input 对象。",
    );
  }
  return null;
}

function validateStructureInput(command, contract, payload) {
  const missing = requireInputObject(command, contract, payload);
  if (missing) return missing;
  const raw = payload.input;
  for (const key of STRUCTURE_STRING_FIELDS) {
    if (raw[key] === undefined || raw[key] === null) continue;
    if (typeof raw[key] !== "string") {
      return makeDetail(
        command, contract, payload,
        TOOL_ERROR_CODES.MALFORMED_INPUT, `input.${key}`,
        `参数 input.${key} 类型不正确：应为字符串，当前是${valueTypeName(raw[key])}。`,
        "请检查表单字段传给 input 的类型；只接受字符串，字段缺失时可省略或传空字符串。",
      );
    }
  }
  for (const key of STRUCTURE_NUMBER_FIELDS) {
    if (raw[key] === undefined || raw[key] === null) continue;
    if (typeof raw[key] !== "number" || !Number.isFinite(raw[key]) || raw[key] < 0) {
      return makeDetail(
        command, contract, payload,
        TOOL_ERROR_CODES.MALFORMED_INPUT, `input.${key}`,
        `参数 input.${key} 类型不正确：应为非负数字，当前是${valueTypeName(raw[key])}。`,
        "请检查每章秒数 / 金句数量等数字输入框后再调用。",
      );
    }
  }
  for (const key of STRUCTURE_ARRAY_FIELDS) {
    if (raw[key] === undefined || raw[key] === null) continue;
    if (!Array.isArray(raw[key])) {
      return makeDetail(
        command, contract, payload,
        TOOL_ERROR_CODES.MALFORMED_INPUT, `input.${key}`,
        `参数 input.${key} 类型不正确：应为数组，当前是${valueTypeName(raw[key])}。`,
        "请检查字幕 / 章节编辑 / 金句编辑列表的传参格式，确保是数组。",
      );
    }
    const badIndex = raw[key].findIndex((item) => !isPlainObject(item));
    if (badIndex >= 0) {
      return makeDetail(
        command, contract, payload,
        TOOL_ERROR_CODES.MALFORMED_INPUT, `input.${key}[${badIndex}]`,
        `参数 input.${key}[${badIndex}] 必须是对象，当前是${valueTypeName(raw[key][badIndex])}。`,
        "请按 { startMs, endMs, text } / { title, startSec, endSec } / { id, selected, text } 的对象数组传参。",
      );
    }
  }
  const hasSubtitles = Array.isArray(raw.subtitles) && raw.subtitles.length > 0;
  const hasTranscript = typeof raw.transcript === "string" && !!raw.transcript.trim();
  if (!hasSubtitles && !hasTranscript) {
    return makeDetail(
      command, contract, payload,
      TOOL_ERROR_CODES.EMPTY_INPUT, "input.transcript",
      "参数 input 缺少可用转写内容：subtitles（字幕数组）和 transcript（带时间戳转写）至少需要一项。",
      "请先解析短视频 / UP 主报告，或生成带时间戳的本地字幕后重新提交。",
    );
  }
  return null;
}

function validatePackInput(command, contract, payload) {
  const missing = requireInputObject(command, contract, payload);
  if (missing) return missing;
  const raw = payload.input;
  if (raw.transcriptPath === undefined || raw.transcriptPath === null) {
    return makeDetail(
      command, contract, payload,
      TOOL_ERROR_CODES.EMPTY_INPUT, "input.transcriptPath",
      "参数 input.transcriptPath 不能为空：请填写项目内的 transcript.json 路径。",
      "在转写导出面板里填写 transcript.json（相对项目目录或绝对路径）后再试。",
    );
  }
  if (typeof raw.transcriptPath !== "string") {
    return makeDetail(
      command, contract, payload,
      TOOL_ERROR_CODES.MALFORMED_INPUT, "input.transcriptPath",
      `参数 input.transcriptPath 类型不正确：应为字符串，当前是${valueTypeName(raw.transcriptPath)}。`,
      "请把 transcript.json 的项目内路径作为字符串传入。",
    );
  }
  if (!raw.transcriptPath.trim()) {
    return makeDetail(
      command, contract, payload,
      TOOL_ERROR_CODES.EMPTY_INPUT, "input.transcriptPath",
      "参数 input.transcriptPath 不能为空：请填写项目内的 transcript.json 路径。",
      "在转写导出面板里填写 transcript.json（相对项目目录或绝对路径）后再试。",
    );
  }
  if (raw.options !== undefined && raw.options !== null) {
    if (!isPlainObject(raw.options)) {
      return makeDetail(
        command, contract, payload,
        TOOL_ERROR_CODES.MALFORMED_INPUT, "input.options",
        `参数 input.options 类型不正确：应为对象，当前是${valueTypeName(raw.options)}。`,
        "请按 { mode, value, quoteMinChars, quoteLimit } 对象传入章节粒度配置。",
      );
    }
    if (raw.options.mode !== undefined && typeof raw.options.mode !== "string") {
      return makeDetail(
        command, contract, payload,
        TOOL_ERROR_CODES.MALFORMED_INPUT, "input.options.mode",
        `参数 input.options.mode 类型不正确：应为字符串，当前是${valueTypeName(raw.options.mode)}。`,
        "mode 只接受 theme / density / count 等字符串模式。",
      );
    }
    for (const key of ["value", "quoteMinChars", "quoteLimit"]) {
      if (raw.options[key] === undefined || raw.options[key] === null) continue;
      if (typeof raw.options[key] !== "number" || !Number.isFinite(raw.options[key]) || raw.options[key] < 0) {
        return makeDetail(
          command, contract, payload,
          TOOL_ERROR_CODES.MALFORMED_INPUT, `input.options.${key}`,
          `参数 input.options.${key} 类型不正确：应为非负数字，当前是${valueTypeName(raw.options[key])}。`,
          "请检查章节粒度 / 金句数量输入框后再提交。",
        );
      }
    }
  }
  return null;
}

function requireNonEmptyStringField(command, contract, payload, field, label, hint, codeMissing = TOOL_ERROR_CODES.MISSING_PARAM) {
  const value = isPlainObject(payload) ? payload[field] : undefined;
  if (isMissing(value)) {
    return makeDetail(
      command, contract, payload, codeMissing, field,
      `缺少必填参数 ${field}：${label}。`,
      hint || `请传入非空的 ${field} 后再调用。`,
    );
  }
  if (typeof value !== "string") {
    return makeDetail(
      command, contract, payload,
      field === "input" ? TOOL_ERROR_CODES.MALFORMED_INPUT : TOOL_ERROR_CODES.MALFORMED_PARAM, field,
      `参数 ${field} 类型不正确：应为字符串，当前是${valueTypeName(value)}。`,
      hint || `请把 ${field} 作为字符串传入。`,
    );
  }
  if (!value.trim()) {
    return makeDetail(
      command, contract, payload,
      field === "input" ? TOOL_ERROR_CODES.EMPTY_INPUT : TOOL_ERROR_CODES.EMPTY_PARAM, field,
      `参数 ${field} 不能为空：${label}。`,
      hint || `请填写 ${field} 后再试。`,
    );
  }
  return null;
}

function requireNonEmptyArrayField(command, contract, payload, field, label, hint) {
  const value = isPlainObject(payload) ? payload[field] : undefined;
  if (isMissing(value)) {
    return makeDetail(
      command, contract, payload, TOOL_ERROR_CODES.MISSING_PARAM, field,
      `缺少必填参数 ${field}：${label}。`,
      hint || `请传入非空的 ${field} 数组后再调用。`,
    );
  }
  if (!Array.isArray(value)) {
    return makeDetail(
      command, contract, payload, TOOL_ERROR_CODES.MALFORMED_PARAM, field,
      `参数 ${field} 类型不正确：应为数组，当前是${valueTypeName(value)}。`,
      hint || `请把 ${field} 作为数组传入。`,
    );
  }
  if (!value.length) {
    return makeDetail(
      command, contract, payload, TOOL_ERROR_CODES.EMPTY_PARAM, field,
      `参数 ${field} 不能为空：${label}。`,
      hint || `请至少提供一项 ${field} 后再调用。`,
    );
  }
  return null;
}

function validateStructureWithRequiredOutputs(command, contract, payload) {
  const inner = validateStructureInput(command, contract, payload);
  if (inner) return inner;
  const dir = requireNonEmptyStringField(
    command, contract, payload, "dir", "还没有选择导出目录",
    "请先点「选择目录」或填写本机导出目录后再导出。",
  );
  if (dir) return dir;
  const formats = requireNonEmptyArrayField(
    command, contract, payload, "formats", "还没有勾选导出格式",
    "请至少勾选 Markdown / SRT / CSV 中的一项后再导出。",
  );
  if (formats) return formats;
  if (payload.formats.some((f) => typeof f !== "string" || !f.trim())) {
    return makeDetail(
      command, contract, payload, TOOL_ERROR_CODES.MALFORMED_PARAM, "formats",
      "参数 formats 中存在无效项：每一项都应为非空字符串。",
      "请只传 markdown / srt / csv 等格式名。",
    );
  }
  return null;
}

function validatePackWithOutputs(command, contract, payload) {
  const inner = validatePackInput(command, contract, payload);
  if (inner) return inner;
  const dir = requireNonEmptyStringField(
    command, contract, payload, "dir", "还没有选择导出目录",
    "请填写项目内的导出目录后再导出。",
  );
  if (dir) return dir;
  const formats = requireNonEmptyArrayField(
    command, contract, payload, "formats", "还没有勾选导出格式",
    "请至少勾选 SRT / VTT / Markdown / 金句中的一项。",
  );
  if (formats) return formats;
  return null;
}

function validatePackOnly(command, contract, payload) {
  return validatePackInput(command, contract, payload);
}

/**
 * 命令参数映射表：显式列出必填参数与字段级校验器。
 * 短视频 / UP 主结构化命令指向同一个 validateStructureInput，共用统一契约。
 */
export const TOOL_COMMAND_CONTRACTS = {
  video_transcript_structure: {
    label: "短视频 / UP 主章节结构化",
    required: ["input"],
    validate: validateStructureInput,
  },
  video_transcript_export_categories: {
    label: "短视频 / UP 主章节结构化导出",
    required: ["input", "dir", "formats"],
    validate: validateStructureWithRequiredOutputs,
  },
  video_transcript_chapters: {
    label: "转写章节目录",
    required: ["path"],
    validate(command, contract, payload) {
      const path = requireNonEmptyStringField(
        command, contract, payload, "path", "请先选中一个已导出的视频",
        "请先从导出历史里选中一个视频后再生成章节目录。",
      );
      if (path) return path;
      const hasSubtitles = Array.isArray(payload.subtitles) && payload.subtitles.length > 0;
      const hasTranscript = typeof payload.transcript === "string" && !!payload.transcript.trim();
      if (!hasSubtitles && !hasTranscript) {
        return makeDetail(
          command, contract, payload,
          TOOL_ERROR_CODES.EMPTY_INPUT, "subtitles",
          "参数 subtitles 与 transcript 都为空：还没有可用的转写结果。",
          "请先在工具里生成本地字幕，或传入带时间戳的转写文本。",
        );
      }
      return null;
    },
  },
  video_transcript_export: {
    label: "转写章节化导出",
    required: ["dir", "formats", "title"],
    validate(command, contract, payload) {
      const dir = requireNonEmptyStringField(
        command, contract, payload, "dir", "还没有选择导出目录",
        "请先选择导出目录后再导出。",
      );
      if (dir) return dir;
      const formats = requireNonEmptyArrayField(
        command, contract, payload, "formats", "还没有勾选导出格式",
        "请至少勾选 SRT / Markdown 纪要 / 金句卡片中的一项。",
      );
      if (formats) return formats;
      if (typeof payload.title !== "string") {
        return makeDetail(
          command, contract, payload, TOOL_ERROR_CODES.MALFORMED_PARAM, "title",
          `参数 title 类型不正确：应为字符串，当前是${valueTypeName(payload.title)}。`,
          "请把视频标题作为字符串传入。",
        );
      }
      const hasSubtitles = Array.isArray(payload.subtitles) && payload.subtitles.length > 0;
      const hasTranscript = typeof payload.transcript === "string" && !!payload.transcript.trim();
      if (!hasSubtitles && !hasTranscript) {
        return makeDetail(
          command, contract, payload,
          TOOL_ERROR_CODES.EMPTY_INPUT, "subtitles",
          "参数 subtitles 与 transcript 都为空：还没有可导出的字幕。",
          "请先生成本地字幕，或传入带时间戳的转写文本后再导出。",
        );
      }
      return null;
    },
  },
  video_transcript_pack_build: {
    label: "转写结构化导出包",
    required: ["input"],
    validate: validatePackOnly,
  },
  video_transcript_pack_export: {
    label: "转写结构化导出包导出",
    required: ["input", "dir", "formats"],
    validate: validatePackWithOutputs,
  },
  video_transcript_qa_check: {
    label: "转写导出质检",
    required: ["input"],
    validate: validatePackOnly,
  },
  video_transcript_qa_fix_export: {
    label: "转写质检修复导出",
    required: ["input", "dir", "formats"],
    validate: validatePackWithOutputs,
  },
  video_parse: {
    label: "短视频解析",
    required: ["input"],
    validate(command, contract, payload) {
      return requireNonEmptyStringField(
        command, contract, payload, "input", "请粘贴分享链接或整段分享文案",
        "请先粘贴有效的分享链接 / 分享文案再点解析。",
        TOOL_ERROR_CODES.MISSING_INPUT,
      );
    },
  },
  video_export: {
    label: "短视频导出",
    required: ["info"],
    validate(command, contract, payload) {
      const info = payload?.info;
      if (isMissing(info)) {
        return makeDetail(
          command, contract, payload, TOOL_ERROR_CODES.MISSING_PARAM, "info",
          "缺少必填参数 info：还没有解析结果，无法导出。",
          "请先解析分享链接，拿到解析信息后再导出。",
        );
      }
      if (!isPlainObject(info) || !Object.keys(info).length) {
        return makeDetail(
          command, contract, payload, TOOL_ERROR_CODES.MALFORMED_PARAM, "info",
          `参数 info 必须是非空对象，当前是${isPlainObject(info) ? "空对象" : valueTypeName(info)}。`,
          "请重新解析链接后再导出。",
        );
      }
      return null;
    },
  },
  video_history_parse: {
    label: "视频拆解报告",
    required: ["path"],
    validate(command, contract, payload) {
      return requireNonEmptyStringField(
        command, contract, payload, "path", "缺少已导出视频的本地路径",
        "请先从导出历史里选中一个视频。",
      );
    },
  },
  video_history_detail: {
    label: "视频历史详情",
    required: ["path"],
    validate(command, contract, payload) {
      return requireNonEmptyStringField(
        command, contract, payload, "path", "缺少视频的本地路径",
        "请先从导出历史里选中一个视频。",
      );
    },
  },
  creator_analyze: {
    label: "UP 主作品解析",
    required: ["inputs"],
    validate(command, contract, payload) {
      const missing = requireNonEmptyArrayField(
        command, contract, payload, "inputs", "至少要有一条作品链接",
        "请粘贴同一位 UP 主的多条单作品链接（每行一条）后再解析。",
      );
      if (missing) return missing;
      const bad = payload.inputs.findIndex((item) => typeof item !== "string" || !item.trim());
      if (bad >= 0) {
        return makeDetail(
          command, contract, payload, TOOL_ERROR_CODES.MALFORMED_PARAM, `inputs[${bad}]`,
          `参数 inputs[${bad}] 必须是非空字符串。`,
          "请逐行粘贴作品链接，去掉空白行后重试。",
        );
      }
      return null;
    },
  },
  creator_report: {
    label: "UP 主报告读取",
    required: ["path"],
    validate(command, contract, payload) {
      return requireNonEmptyStringField(
        command, contract, payload, "path", "缺少创作者画像报告路径",
        "请先从报告历史里选择一份创作者画像。",
      );
    },
  },
  blender_generate: {
    label: "Blender 3D 渲染",
    required: ["prompt"],
    validate(command, contract, payload) {
      return requireNonEmptyStringField(
        command, contract, payload, "prompt", "请先描述要生成的 3D 场景或动画",
        "请在输入框里填写场景描述后再点生成。",
      );
    },
  },
  sculta_generate: {
    label: "Sculta 3D 工坊",
    required: ["prompt"],
    validate(command, contract, payload) {
      return requireNonEmptyStringField(
        command, contract, payload, "prompt", "请先描述要生成的 3D 作品",
        "请在输入框里填写作品描述后再点生成。",
      );
    },
  },
  radar_search: {
    label: "技能 / 工具嗅探",
    required: ["query"],
    validate(command, contract, payload) {
      return requireNonEmptyStringField(
        command, contract, payload, "query", "请先填写要查找的技术 / 技能关键词",
        "请在输入框里填写关键词后再开始嗅探。",
      );
    },
  },
};

/** 校验工具命令与参数；通过返回 { ok: true }，失败返回带结构化 detail 的结果。 */
export function validateToolContract(command, payload = {}) {
  const normalized = normalizeToolCommandName(command);
  const contract = TOOL_COMMAND_CONTRACTS[normalized];
  if (!contract) return { ok: true, command: normalized, contract: null };
  if (!isPlainObject(payload)) {
    const detail = makeDetail(
      normalized, contract, payload,
      TOOL_ERROR_CODES.MALFORMED_PARAM, "payload",
      `命令 ${normalized} 的参数必须是对象，当前是${valueTypeName(payload)}。`,
      "请以 { 字段名: 值 } 的形式传入参数对象。",
    );
    return { ok: false, command: normalized, contract, detail };
  }
  const detail = contract.validate(normalized, contract, payload);
  if (detail) return { ok: false, command: normalized, contract, detail };
  return { ok: true, command: normalized, contract };
}

export function parseToolContractError(raw) {
  const text = raw instanceof Error
    ? String(raw.message || "")
    : typeof raw === "string"
      ? raw
      : String(raw?.message || raw || "");
  const trimmed = text.trim();
  if (!trimmed.startsWith("{")) return null;
  try {
    const obj = JSON.parse(trimmed);
    if (!isPlainObject(obj)) return null;
    if (typeof obj.code !== "string" || !obj.code.trim()) return null;
    if (typeof obj.command !== "string" || !obj.command.trim()) return null;
    if (typeof obj.message !== "string" || !obj.message.trim()) return null;
    const field = typeof obj.field === "string" ? obj.field : "";
    const paramSummary = typeof obj.paramSummary === "string" ? obj.paramSummary : "";
    const message = obj.message.trim();
    return {
      code: obj.code.trim(),
      command: obj.command.trim(),
      field,
      message,
      hint: typeof obj.hint === "string" ? obj.hint : "",
      expected: typeof obj.expected === "string" && obj.expected.trim() ? obj.expected.trim() : expectedForCode(obj.code.trim(), field),
      actual: typeof obj.actual === "string" && obj.actual.trim() ? obj.actual.trim() : message,
      evidence: typeof obj.evidence === "string" && obj.evidence.trim() ? obj.evidence.trim() : evidenceFor(obj.command.trim(), field, paramSummary),
      paramSummary,
      local: obj.local !== false,
      stage: obj.stage === "local" ? "local" : "backend",
      at: new Date().toISOString(),
    };
  } catch {
    return null;
  }
}

function classifyBackendFailure(text) {
  const low = String(text || "").toLowerCase();
  if (low.includes("missing required key") || low.includes("missing required argument") || /missing[\s\S]{0,40}\binput\b/.test(low)) {
    return TOOL_ERROR_CODES.MISSING_INPUT;
  }
  if (low.includes("invalid args") || low.includes("invalid type") || low.includes("failed to deserialize")) {
    return TOOL_ERROR_CODES.MALFORMED_INPUT;
  }
  return TOOL_ERROR_CODES.COMMAND_FAILED;
}

function normalizeBackendError(command, payload, raw, contract) {
  const parsed = parseToolContractError(raw);
  if (parsed) {
    return createToolContractError({ ...parsed, stage: "backend", local: true });
  }
  const rawText = raw instanceof Error ? String(raw.message || "") : String(raw ?? "");
  const text = rawText.trim() || `${command} 执行失败`;
  const code = classifyBackendFailure(text);
  const paramSummary = summarizeToolPayload(payload);
  const field = code === TOOL_ERROR_CODES.MISSING_INPUT ? "input" : "";
  const detail = {
    code,
    command,
    contractLabel: contract?.label || "",
    field,
    message: text,
    hint: "请根据上面的说明修正输入后重试；如仍失败可复制诊断信息排查（仅本机，不上传）。",
    expected: expectedForCode(code, field),
    actual: text,
    evidence: evidenceFor(command, field, paramSummary),
    paramSummary,
    local: true,
    stage: "backend",
    at: new Date().toISOString(),
  };
  return createToolContractError(detail);
}

/** 把 catch 到的错误转成可展示 / 复制的诊断对象；非契约错误返回 null。 */
export function toolErrorInfo(error) {
  if (!error) return null;
  if (typeof error === "object" && error.code && error.command) {
    return {
      code: String(error.code),
      command: String(error.command),
      field: String(error.field || ""),
      message: String(error.message || "").split("\n")[0] || "工具命令执行失败",
      hint: String(error.hint || ""),
      expected: String(error.expected || ""),
      actual: String(error.actual || ""),
      evidence: String(error.evidence || ""),
      paramSummary: String(error.paramSummary || ""),
      local: error.local !== false,
      stage: error.stage || "local",
      at: error.at || new Date().toISOString(),
    };
  }
  return parseToolContractError(error);
}

/** 诊断文本：命令 + 本地错误码 + 字段 + 参数摘要 + 下一步，仅本机复制、不上传。 */
export function toolContractDiagnosticText(info) {
  const d = info || {};
  const lines = [
    "Forge 工具命令契约诊断（仅本机，不上传）",
    "----------------------------------------",
    `命令：${d.command || "—"}`,
    `错误码：${d.code || "—"}`,
    `字段：${d.field || "—"}`,
    `校验阶段：${d.stage === "backend" ? "后端返回" : "本机前置校验（已阻止 invoke）"}`,
    `说明：${String(d.message || "—").replace(/\s+/g, " ").trim()}`,
    `期望：${d.expected || "—"}`,
    `实际：${d.actual || "—"}`,
    `证据：${d.evidence || "—"}`,
    `参数摘要：${d.paramSummary || "（无）"}`,
    `下一步：${d.hint || "请修正输入后重试。"}`,
    `发生时间：${d.at || new Date().toISOString()}`,
    "",
    "提示：诊断信息只在本机生成与复制，不含令牌 / Cookie，也不会上传。",
  ];
  return lines.join("\n");
}

/**
 * 创建 invokeTool 包装器：调用前先做本地契约校验，失败直接 reject 且不发起 invoke；
 * 后端返回错误时统一补上 command / 参数摘要 / 本地错误码，保证 UI 总能一键复制诊断。
 */
export function createToolInvoker(invokeFn) {
  if (typeof invokeFn !== "function") throw new TypeError("createToolInvoker 需要 invoke 函数");
  return async function invokeTool(command, payload = {}) {
    const check = validateToolContract(command, payload);
    if (!check.ok) {
      throw createToolContractError(check.detail);
    }
    try {
      return await invokeFn(check.command, payload);
    } catch (e) {
      throw normalizeBackendError(check.command, payload, e, check.contract);
    }
  };
}
