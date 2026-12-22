// 项目流程检查点（纯逻辑，无副作用、无顶层 import）：
// 归一检查点时间线 / 详情 / 对比结果，生成恢复确认文案与对话里程碑摘要。
// 真正落盘与恢复在 Rust `checkpoint.rs`；这里只负责展示前端的结构与文案。

export const CHECKPOINT_KINDS = {
  create: { label: "新建项目", tone: "create" },
  import: { label: "导入完成", tone: "import" },
  chat: { label: "对话里程碑", tone: "chat" },
  prototype: { label: "原型版本", tone: "prototype" },
  assets: { label: "美术资产", tone: "assets" },
  ui: { label: "UI 版本", tone: "ui" },
  acceptance: { label: "验收完成", tone: "acceptance" },
  "pre-restore": { label: "恢复前保护", tone: "protect" },
  manual: { label: "手动检查点", tone: "manual" },
};

export const CHECKPOINT_ARTIFACT_KINDS = {
  prototype: "原型",
  assets: "美术资产",
  ui: "UI 设计稿",
  screenshot: "截图",
  report: "报告",
  tool: "工具产物",
  file: "文件",
};

function text(value) {
  return String(value == null ? "" : value);
}

function clip(value, max) {
  const s = text(value).trim();
  if (s.length <= max) return s;
  return s.slice(0, Math.max(1, max - 1)) + "…";
}

export function normalizeCheckpointKind(kind) {
  const key = text(kind).trim().toLowerCase();
  if (Object.prototype.hasOwnProperty.call(CHECKPOINT_KINDS, key)) return key;
  if (["new", "project_create", "project-create"].includes(key)) return "create";
  if (["imported", "import_done", "import-done"].includes(key)) return "import";
  if (["chat_milestone", "chat-milestone", "milestone"].includes(key)) return "chat";
  if (["proto", "prototype_version"].includes(key)) return "prototype";
  if (["asset", "asset-library", "asset_library"].includes(key)) return "assets";
  if (["ui_design", "ui-design", "ui_version"].includes(key)) return "ui";
  if (["accept", "verify", "verification"].includes(key)) return "acceptance";
  if (["pre_restore", "restore-protect", "restore_protect"].includes(key)) return "pre-restore";
  return "manual";
}

export function checkpointKindLabel(kind) {
  return CHECKPOINT_KINDS[normalizeCheckpointKind(kind)].label;
}

export function checkpointKindTone(kind) {
  return CHECKPOINT_KINDS[normalizeCheckpointKind(kind)].tone;
}

export function checkpointArtifactKindLabel(kind) {
  const key = text(kind).trim().toLowerCase();
  return CHECKPOINT_ARTIFACT_KINDS[key] || "文件";
}

function normalizeArtifactKind(kind, path) {
  const key = text(kind).trim().toLowerCase();
  if (Object.prototype.hasOwnProperty.call(CHECKPOINT_ARTIFACT_KINDS, key)) return key;
  if (["proto"].includes(key)) return "prototype";
  if (["asset", "asset_library", "asset-library"].includes(key)) return "assets";
  if (["design"].includes(key)) return "ui";
  if (["image", "shot"].includes(key)) return "screenshot";
  if (["acceptance", "verify"].includes(key)) return "report";
  if (["artifact", "tool-artifact"].includes(key)) return "tool";
  const p = text(path).toLowerCase();
  if (p.startsWith("prototype/")) return "prototype";
  if (p.startsWith(".forge/game-asset")) return "assets";
  if (p.startsWith(".forge/ui/designs/")) return "ui";
  if (p.startsWith(".forge/verify/") || p.startsWith(".forge/design-review/")) return "report";
  if (/\.(png|jpe?g|webp|gif)$/.test(p)) return "screenshot";
  return "file";
}

export function normalizeCheckpointArtifact(raw, index = 0) {
  const src = raw && typeof raw === "object" ? raw : {};
  const path = text(src.path).trim();
  return {
    key: `cp-art-${index}`,
    path,
    absPath: text(src.absPath).trim(),
    kind: normalizeArtifactKind(src.kind, path),
    label: clip(src.label || path.split(/[\\/]/).filter(Boolean).pop() || "产物", 120),
    exists: src.exists !== false,
  };
}

export function normalizeCheckpointAcceptance(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const passed = Math.max(0, Number(src.passed) || 0);
  const failed = Math.max(0, Number(src.failed) || 0);
  const pending = Math.max(0, Number(src.pending) || 0);
  const total = Math.max(0, Number(src.total) || passed + failed + pending);
  const available = !!src.available && (!!text(src.conclusion).trim() || total > 0);
  return {
    available,
    conclusion: text(src.conclusion).trim(),
    source: text(src.source).trim(),
    passed,
    failed,
    pending,
    total,
    updatedAt: text(src.updatedAt).trim(),
  };
}

export function normalizeCheckpointEntry(raw, index = 0) {
  const src = raw && typeof raw === "object" ? raw : {};
  const kind = normalizeCheckpointKind(src.kind);
  const files = (Array.isArray(src.files) ? src.files : [])
    .map((f, i) => {
      const item = f && typeof f === "object" ? f : {};
      const path = text(item.path).trim();
      if (!path) return null;
      return {
        path,
        sizeBytes: Math.max(0, Number(item.sizeBytes) || 0),
        hash: text(item.hash),
        key: `cp-file-${i}`,
      };
    })
    .filter(Boolean);
  const artifacts = (Array.isArray(src.artifacts) ? src.artifacts : [])
    .map((a, i) => normalizeCheckpointArtifact(a, i))
    .filter((a) => a.path);
  const id = text(src.id).trim() || `cp-${index}`;
  return {
    id,
    name: clip(src.name || checkpointKindLabel(kind), 80),
    kind,
    kindLabel: clip(src.kindLabel || checkpointKindLabel(kind), 40),
    createdAt: text(src.createdAt).trim(),
    note: clip(src.note, 400),
    summary: clip(src.summary, 400),
    files,
    fileCount: Math.max(files.length, Number(src.fileCount) || 0),
    sizeBytes: Math.max(0, Number(src.sizeBytes) || 0),
    artifacts,
    acceptance: normalizeCheckpointAcceptance(src.acceptance),
    source: text(src.source).trim() || "auto",
  };
}

export function normalizeCheckpointState(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const list = (Array.isArray(src.checkpoints) ? src.checkpoints : [])
    .map((item, i) => normalizeCheckpointEntry(item, i))
    .filter((item) => item.id);
  return {
    project: text(src.project),
    checkpoints: list,
    total: list.length,
    latestId: text(src.latestId).trim() || list[0]?.id || "",
    latestSummary: clip(src.latestSummary || list[0]?.summary || "", 400),
    localOnly: src.localOnly !== false,
  };
}

export function normalizeCheckpointCompare(raw) {
  const src = raw && typeof raw === "object" ? raw : {};
  const arr = (value) => (Array.isArray(value) ? value.map((x) => text(x)).filter(Boolean) : []);
  return {
    fromId: text(src.fromId),
    toId: text(src.toId),
    fromName: text(src.fromName) || "基准",
    toName: text(src.toName) || "当前",
    addedFiles: arr(src.addedFiles),
    removedFiles: arr(src.removedFiles),
    changedFiles: arr(src.changedFiles),
    unchangedCount: Math.max(0, Number(src.unchangedCount) || 0),
    addedArtifacts: arr(src.addedArtifacts),
    removedArtifacts: arr(src.removedArtifacts),
    fromAcceptance: normalizeCheckpointAcceptance(src.fromAcceptance),
    toAcceptance: normalizeCheckpointAcceptance(src.toAcceptance),
    acceptanceChanged: !!src.acceptanceChanged,
    summary: clip(src.summary, 600),
    localOnly: src.localOnly !== false,
  };
}

/** 对比摘要兜底：后端 summary 缺失时也能展示人话结论。 */
export function summarizeCheckpointCompare(cmp) {
  const c = normalizeCheckpointCompare(cmp);
  if (c.summary) return c.summary;
  const acc = c.fromAcceptance.available || c.toAcceptance.available
    ? `${c.fromAcceptance.conclusion || "无验收结论"} → ${c.toAcceptance.conclusion || "无验收结论"}`
    : "无验收结论";
  return `「${c.fromName}」→「${c.toName}」：新增 ${c.addedFiles.length} 个、修改 ${c.changedFiles.length} 个、移除 ${c.removedFiles.length} 个；验收：${acc}`;
}

/** 恢复确认框文案：明确「先保存恢复前检查点」「不删除用户文件」「仅本机」。 */
export function buildRestoreConfirmText(entry) {
  const e = entry && typeof entry === "object" ? entry : {};
  const name = clip(e.name || "检查点", 80);
  const count = Math.max(0, Number(e.fileCount) || 0);
  return [
    `将从检查点「${name}」恢复 ${count} 个本机文件（原型 / UI / 验收清单与项目配置）。`,
    "恢复前会自动把当前状态保存为「恢复前检查点」，之后仍可切回来。",
    "只写回该检查点里有的文件，不会删除你新建的或手动添加的其它用户文件；全程仅在本机处理，不上传。",
  ].join("\n");
}

/** 对话结束后的里程碑备注：跳过报错回复，只取首行摘要。 */
export function buildChatMilestoneNote(textValue) {
  const raw = text(textValue).trim();
  if (!raw) return "";
  if (raw.startsWith("⚠️") || raw.startsWith("⚠")) return "";
  const first = raw.split(/\r?\n/).map((s) => s.trim()).find(Boolean) || "";
  if (!first) return "";
  return clip(first, 140);
}

/** 生成对比下拉选项与当前检查点自身的信息（纯文本，渲染时仍需 esc）。 */
export function buildCheckpointStats(entries) {
  const list = Array.isArray(entries) ? entries : [];
  let withAcceptance = 0;
  let protectedCount = 0;
  for (const it of list) {
    const e = normalizeCheckpointEntry(it);
    if (e.acceptance.available) withAcceptance += 1;
    if (e.kind === "pre-restore") protectedCount += 1;
  }
  return { total: list.length, withAcceptance, protectedCount };
}
