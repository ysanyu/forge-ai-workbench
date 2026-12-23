// 小游戏专项检查 / 产物证据 / 类型玩法指南纯逻辑模块（无顶层 import，供 main.js 与单测共用）。
// 与 src-tauri/src/game_special.rs 的字段与口径保持一致：本模块只做归一与本地兜底，
// 状态持久化、证据扫描与回填提示词优先后端命令。

export const SPECIAL_CHECK_IDS = ["coreLoop", "difficultyCurve", "failRestart", "firstRunGuide", "saveRestore", "renderQuality", "skillMechanism"];
export const SPECIAL_EVIDENCE_IDS = ["playthrough", "performance", "restart"];

export function normalizeSpecialStatus(raw) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (["pass", "passed", "ok", "done", "通过", "已通过"].includes(s)) return "pass";
  if (["fail", "failed", "error", "未通过", "不通过", "失败"].includes(s)) return "fail";
  return "pending";
}

export function specialCheckStatusLabel(status) {
  const key = normalizeSpecialStatus(status);
  return key === "pass" ? "通过" : key === "fail" ? "未通过" : "待验收";
}

export function specialEvidenceStatusLabel(status) {
  return String(status ?? "").toLowerCase() === "pass" ? "已提供" : "缺失";
}

export function normalizeSpecialCheck(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const status = normalizeSpecialStatus(r.status);
  return {
    id: String(r.id ?? ""),
    label: String(r.label ?? ""),
    expected: String(r.expected ?? ""),
    hint: String(r.hint ?? ""),
    status,
    done: r.done === true || status === "pass",
    note: String(r.note ?? ""),
  };
}

export function normalizeSpecialEvidence(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const status = String(r.status ?? "").toLowerCase() === "pass" ? "pass" : "fail";
  return {
    id: String(r.id ?? ""),
    label: String(r.label ?? ""),
    hint: String(r.hint ?? ""),
    status,
    path: String(r.path ?? ""),
    absPath: String(r.absPath ?? ""),
    exists: !!r.exists,
    detail: String(r.detail ?? ""),
    manual: !!r.manual,
  };
}

function normalizeGuide(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const list = (v) => (Array.isArray(v) ? v.map((x) => String(x ?? "").trim()).filter(Boolean) : []);
  return {
    id: String(r.id ?? "generic"),
    label: String(r.label ?? "通用小游戏"),
    checklist: list(r.checklist),
    pitfalls: list(r.pitfalls),
    promptTemplate: String(r.promptTemplate ?? ""),
  };
}

export function normalizeGameSpecialState(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const checks = (Array.isArray(r.checks) ? r.checks : []).map(normalizeSpecialCheck).filter((c) => c.id);
  const evidence = (Array.isArray(r.evidence) ? r.evidence : []).map(normalizeSpecialEvidence).filter((e) => e.id);
  const genres = (Array.isArray(r.genres) ? r.genres : [])
    .map((g) => ({ id: String(g?.id ?? ""), label: String(g?.label ?? "") }))
    .filter((g) => g.id);
  const passCount = checks.filter((c) => c.status === "pass").length;
  const failCount = checks.filter((c) => c.status === "fail").length;
  const pendingCount = Math.max(0, checks.length - passCount - failCount);
  const evidencePass = evidence.filter((e) => e.status === "pass").length;
  const evidenceTotal = evidence.length;
  const allDone = checks.length > 0 && passCount === checks.length && evidencePass === evidenceTotal;
  return {
    project: String(r.project ?? ""),
    genre: String(r.genre ?? "generic"),
    genreLabel: String(r.genreLabel ?? r.genre ?? "通用小游戏"),
    genres,
    checks,
    evidence,
    doneCount: passCount,
    total: checks.length,
    passCount,
    failCount,
    pendingCount,
    evidencePass,
    evidenceTotal,
    allDone: typeof r.allDone === "boolean" ? r.allDone : allDone,
    conclusion: String(r.conclusion ?? ""),
    guide: normalizeGuide(r.guide),
    promptPreview: String(r.promptPreview ?? ""),
    updatedAt: String(r.updatedAt ?? ""),
    path: String(r.path ?? ".forge/game-special.json"),
  };
}

/** 汇总：未完成检查、缺失证据与可回填的失败 id 列表。 */
export function summarizeGameSpecial(state) {
  const st = normalizeGameSpecialState(state);
  const failedChecks = st.checks.filter((c) => c.status !== "pass");
  const missingEvidence = st.evidence.filter((e) => e.status !== "pass");
  const failedIds = [...failedChecks.map((c) => c.id), ...missingEvidence.map((e) => e.id)];
  return {
    total: st.total,
    passCount: st.passCount,
    failCount: st.failCount,
    pendingCount: st.pendingCount,
    remaining: failedIds.length,
    evidencePass: st.evidencePass,
    evidenceTotal: st.evidenceTotal,
    missingEvidence,
    failedChecks,
    failedIds,
    allDone: st.allDone && failedIds.length === 0,
  };
}

/** 前端提示词预览兜底：与 Rust build_prompt_preview 保持同一口径。 */
export function buildSpecialPromptPreview(state) {
  const st = normalizeGameSpecialState(state);
  if (st.promptPreview) return st.promptPreview;
  const lines = [
    "【小游戏专项检查（.forge/game-special.json，本机）】",
    `类型：${st.genreLabel}`,
    `专项检查：${st.passCount}/${st.total} 通过（未通过 ${st.failCount} / 待验收 ${st.pendingCount}）`,
  ];
  for (const c of st.checks) {
    let line = `- [${specialCheckStatusLabel(c.status)}] ${c.label}：${c.expected}`;
    if (c.note) line += `（备注：${c.note}）`;
    lines.push(line);
  }
  lines.push(`产物证据：${st.evidencePass}/${st.evidenceTotal} 已提供`);
  for (const e of st.evidence) {
    lines.push(`- [${specialEvidenceStatusLabel(e.status)}] ${e.label}${e.path ? `（${e.path}）` : ""}`);
  }
  if (st.guide.checklist.length) {
    lines.push(`【小游戏类型玩法指南（${st.guide.label}）】`, "玩法设计检查清单：");
    for (const item of st.guide.checklist) lines.push(`- ${item}`);
    lines.push("常见坑（实现与自检时逐项规避）：");
    for (const item of st.guide.pitfalls) lines.push(`- ${item}`);
    if (st.guide.promptTemplate) lines.push(`提示词模板：${st.guide.promptTemplate}`);
  }
  lines.push("硬性要求：实现与修改玩法时逐项满足上述专项检查，补齐通关截图 / 录屏、性能数据与失败重开验证；改动后同步更新 `.forge/game-special.json` 状态与验收清单。");
  return lines.join("\n");
}

/** 未完成项回填提示词本地兜底（优先后端 game_special_fail_prompt）。 */
export function buildSpecialBackfillPrompt(state, opts = {}) {
  const st = normalizeGameSpecialState(state);
  const summary = summarizeGameSpecial(st);
  const targets = [
    ...summary.failedChecks.map((c) => ({ kind: "check", item: c })),
    ...summary.missingEvidence.map((e) => ({ kind: "evidence", item: e })),
  ];
  const want = Array.isArray(opts.ids) ? new Set(opts.ids) : null;
  const picked = want ? targets.filter((t) => want.has(t.item.id)) : targets;
  if (!picked.length) {
    throw new Error("当前没有未通过或待完成的小游戏专项检查与证据，无需回填对话。");
  }
  const lines = [
    "【小游戏专项检查 · 未完成项回填】",
    `项目：${String(opts.projectName || "当前项目")}`,
    `类型：${st.genreLabel}`,
    `以下 ${picked.length} 项未通过 / 待验收或缺少证据，请下一轮只聚焦这些点修复并自检：`,
  ];
  picked.forEach((t, i) => {
    if (t.kind === "check") {
      lines.push(`${i + 1}. [专项检查 · ${specialCheckStatusLabel(t.item.status)}] ${t.item.label}`);
      lines.push(`   期望：${t.item.expected}`);
      if (t.item.note) lines.push(`   当前说明：${t.item.note}`);
      if (t.item.hint) lines.push(`   验证建议：${t.item.hint}`);
    } else {
      lines.push(`${i + 1}. [产物证据 · 未提供] ${t.item.label}`);
      lines.push(`   要求：${t.item.hint}`);
      if (t.item.detail) lines.push(`   当前情况：${t.item.detail}`);
    }
  });
  lines.push("", `类型「${st.genreLabel}」常见坑（修完逐项对照，不要重复踩坑）：`);
  for (const p of st.guide.pitfalls) lines.push(`- ${p}`);
  lines.push(
    "",
    "要求：逐项修复后说明改动文件、通关验证方式、性能数据与失败重开验证结果；把证据放到项目 .forge/evidence/ 或 evidence/ 下并在「专项」页更新状态；不要改动无关区域与用户文件；全程仅在本机处理，不上传任何内容。"
  );
  return lines.join("\n");
}
