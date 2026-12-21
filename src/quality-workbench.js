/**
 * 阻断项验收工作台 —— 纯逻辑模块（不依赖 DOM / Tauri）。
 *
 * 把角色 / 3D 质量报告摘要归一成分组视图：
 *   - 阻断（error）/ 警告（warn · info）/ 通过（checks 里 status=pass）；
 *   - 每个阻断项带 findingId、输入资产、检查规则、证据路径与证据类型（截图 / 日志 / 报告）；
 *   - 单项复跑结果（成功 / 仍未通过 / 请求失败）在纯函数层更新摘要与选中项；
 *   - 后端不可用时给出「期望 / 实际 / 证据 / 修复动作」本地修复摘要兜底。
 *
 * 只在本机内存处理文本，不联网、不上传；所有展示文本由界面统一 esc() 转义。
 */

export const GROUP_META = Object.freeze({
  blocking: { key: "blocking", label: "阻断", hint: "必须修复，未通过前不可交付" },
  warning: { key: "warning", label: "警告", hint: "建议修复，可评估后放行" },
  passed: { key: "passed", label: "通过", hint: "已通过的检查项" },
});

const CHECK_LABELS = Object.freeze({
  topology: "网格拓扑与部件结构",
  symmetry: "左右对称与关键点",
  skeleton: "骨架命名与层级",
  weights: "蒙皮权重与归一化",
  deform: "形变与姿势测试",
  frameRange: "帧范围与时长",
  footSlip: "足部滑移",
  jointAngle: "关节角度",
  curveNoise: "曲线噪声",
  boneNaming: "骨骼命名规范",
  rootDrift: "根位移漂移",
  boneMapping: "骨骼映射完整性",
  jump: "异常跳变",
  scale: "尺度突变",
  emptyMotion: "空动作",
});

export function workflowCheckLabel(key) {
  const k = String(key || "");
  return CHECK_LABELS[k] || k || "检查项";
}

export function normalizeWorkflowSeverity(value) {
  const s = String(value || "").toLowerCase();
  if (s === "error" || s === "fail" || s === "failed" || s === "blocking" || s === "critical") return "error";
  if (s === "warn" || s === "warning") return "warn";
  if (s === "pass" || s === "passed" || s === "ok") return "pass";
  return "info";
}

export function evidenceKindFromPath(path) {
  const p = String(path || "").trim().toLowerCase();
  if (!p) return "report";
  if (/\.(png|jpe?g|webp|gif)$/.test(p)) return "screenshot";
  if (/\.(log|txt|json)$/.test(p)) return "log";
  return "report";
}

export function evidenceKindLabel(kind) {
  const k = String(kind || "").toLowerCase();
  if (k === "screenshot") return "截图";
  if (k === "log") return "日志";
  if (k === "report") return "报告 / 日志";
  return "证据";
}

function normalizeEvidenceList(list) {
  const evs = Array.isArray(list) ? list : [];
  return evs.map((ev) => {
    const path = String(ev?.path || "");
    return {
      path,
      label: String(ev?.label || ""),
      bone: String(ev?.bone || ""),
      frame: Number(ev?.frame) || 0,
      channel: String(ev?.channel || ""),
      detail: String(ev?.detail || ""),
      kind: String(ev?.kind || evidenceKindFromPath(path)),
      openable: ev?.openable !== undefined ? !!ev.openable : !!path,
    };
  });
}

function baseRule(expected) {
  const text = String(expected || "").trim();
  if (!text) return "";
  const idx = text.indexOf("；检查摘要：");
  return (idx >= 0 ? text.slice(0, idx) : text).trim();
}

function normalizePassedChecks(list) {
  const items = Array.isArray(list) ? list : [];
  return items
    .filter((c) => c && normalizeWorkflowSeverity(c.status) === "pass")
    .map((c) => ({
      key: String(c.key || ""),
      label: String(c.label || workflowCheckLabel(c.key)),
      summary: String(c.summary || ""),
      status: "pass",
    }));
}

/**
 * 归一报告摘要（兼容旧版后端缺字段）：
 * 补齐 findingId / inputAsset / checkRule / evidencePath / evidenceKind / passedChecks / groupCounts。
 */
export function normalizeWorkbenchSummary(summary) {
  if (!summary || typeof summary !== "object") {
    return {
      kind: "",
      title: "质量报告 · 阻断项验收工作台",
      reportPath: "",
      sourcePath: "",
      inputAsset: "",
      passed: false,
      canContinue: true,
      blockingCount: 0,
      errorCount: 0,
      warnCount: 0,
      handledCount: 0,
      conclusion: "还没有读取本机质量报告。",
      blockers: [],
      passedChecks: [],
      groupCounts: { blocking: 0, warning: 0, passed: 0 },
      localOnly: true,
      empty: true,
    };
  }
  const inputAsset = String(summary.inputAsset || summary.sourcePath || "").trim();
  const reportPath = String(summary.reportPath || "").trim();
  const rawBlockers = Array.isArray(summary.blockers) ? summary.blockers : [];
  const blockers = rawBlockers.map((b) => {
    const id = String(b?.id || b?.findingId || "");
    const findingId = String(b?.findingId || id);
    const severity = normalizeWorkflowSeverity(b?.severity);
    const evidence = normalizeEvidenceList(b?.evidence);
    const evidencePath = String(b?.evidencePath || evidence[0]?.path || reportPath || "").trim();
    const evidenceKind = String(b?.evidenceKind || evidence[0]?.kind || evidenceKindFromPath(evidencePath));
    const expected = String(b?.expected || "");
    return {
      id: id || findingId,
      findingId: findingId || id,
      kind: String(b?.kind || summary.kind || ""),
      code: String(b?.code || ""),
      severity,
      title: String(b?.title || b?.code || "阻断项"),
      checkKey: String(b?.checkKey || ""),
      checkLabel: workflowCheckLabel(b?.checkKey),
      inputAsset: String(b?.inputAsset || inputAsset || "").trim(),
      checkRule: String(b?.checkRule || baseRule(expected) || "该质量检查项应通过").trim(),
      evidencePath,
      evidenceKind,
      expected,
      actual: String(b?.actual || ""),
      fix: String(b?.fix || ""),
      evidence,
      handled: !!b?.handled,
    };
  });
  const passedChecks = normalizePassedChecks(summary.passedChecks);
  const blocking = blockers.filter((b) => b.severity === "error").length;
  const warning = blockers.filter((b) => b.severity !== "error").length;
  const handled = blockers.filter((b) => b.handled).length;
  return {
    kind: String(summary.kind || ""),
    title: String(summary.title || "质量报告 · 阻断项验收工作台"),
    reportPath,
    sourcePath: String(summary.sourcePath || ""),
    inputAsset,
    createdAt: String(summary.createdAt || ""),
    passed: !!summary.passed,
    canContinue: summary.canContinue !== undefined ? !!summary.canContinue : blocking === 0,
    blockingCount: Number.isFinite(Number(summary.blockingCount)) ? Number(summary.blockingCount) : blocking,
    errorCount: Number.isFinite(Number(summary.errorCount)) ? Number(summary.errorCount) : blocking,
    warnCount: Number.isFinite(Number(summary.warnCount)) ? Number(summary.warnCount) : warning,
    handledCount: Number.isFinite(Number(summary.handledCount)) ? Number(summary.handledCount) : handled,
    conclusion: String(summary.conclusion || ""),
    blockers,
    passedChecks,
    groupCounts: { blocking, warning, passed: passedChecks.length },
    localOnly: summary.localOnly !== undefined ? !!summary.localOnly : true,
    empty: false,
  };
}

/** 报告首页分组：阻断 / 警告 / 通过（用规范字段名 passed，避免与 passed 布尔歧义）。 */
export function groupFindings(summary) {
  const normalized = normalizeWorkbenchSummary(summary);
  const blocking = normalized.blockers.filter((b) => b.severity === "error");
  const warning = normalized.blockers.filter((b) => b.severity !== "error");
  return {
    summary: normalized,
    blocking,
    warning,
    passed: normalized.passedChecks,
    counts: {
      blocking: blocking.length,
      warning: warning.length,
      passed: normalized.passedChecks.length,
    },
    total: blocking.length + warning.length + normalized.passedChecks.length,
  };
}

export function findFinding(summary, id) {
  const normalized = normalizeWorkbenchSummary(summary);
  const key = String(id || "").trim();
  if (!key) return null;
  return normalized.blockers.find((b) => b.id === key || b.findingId === key) || null;
}

export function groupSummaryText(counts) {
  const c = counts || {};
  return `阻断 ${Number(c.blocking) || 0} · 警告 ${Number(c.warning) || 0} · 通过 ${Number(c.passed) || 0}`;
}

/** 组装复跑单项检查的命令参数；后端只需 id / summary / 可选最新 result 或 path。 */
export function buildRerunArgs(summary, id, options = {}) {
  const item = findFinding(summary, id);
  if (!item) throw new Error("找不到这条阻断项，请先刷新报告摘要后再复跑单项检查。");
  const normalized = normalizeWorkbenchSummary(summary);
  const result = options.result && typeof options.result === "object" ? options.result : null;
  const path = String(options.path || normalized.reportPath || "").trim();
  return {
    summary: normalized,
    id: item.findingId || item.id,
    result,
    path,
  };
}

/**
 * 应用单项复跑结果（成功 / 仍未通过都自动更新摘要）：
 * - 通过：摘要里该项消失，选中下一条剩余项；
 * - 仍未通过：保留更新后的证据与摘要，选中最新的对应项；
 * - 摘要更新后分组计数自动重算；
 * - 带回后端复跑使用的完整最新结果 JSON（freshResult），下一次复跑继续基于它，
 *   不回放旧结果（旧结果会把已通过的项重新带回来）。
 */
export function applyRerunOutcome(state, outcome) {
  if (!outcome || typeof outcome !== "object" || !outcome.summary || typeof outcome.summary !== "object") {
    throw new Error("复跑结果缺少更新后的摘要，无法更新工作台。请重试或重新运行质量检查。");
  }
  const summary = normalizeWorkbenchSummary(outcome.summary);
  const target = String(outcome.findingId || "").trim();
  const matched = target
    ? summary.blockers.find((b) => b.findingId === target || b.id === target)
    : null;
  const selected = matched ? matched.id : String(summary.blockers[0]?.id || "");
  const status = String(outcome.status || "") === "passed" ? "passed" : "failed";
  const fresh = outcome.freshResult && typeof outcome.freshResult === "object" && !Array.isArray(outcome.freshResult)
    ? outcome.freshResult
    : null;
  return {
    summary,
    selected,
    freshResult: fresh,
    rerun: {
      status,
      resolved: status === "passed" || !!outcome.resolved,
      message: String(
        outcome.message
          || (status === "passed" ? "单项复跑通过，摘要已自动更新。" : "单项复跑未通过，摘要已更新。")
      ),
      findingId: target,
      checkLabel: String(outcome.checkLabel || ""),
      ranAt: String(outcome.ranAt || ""),
    },
  };
}

/** 复跑请求失败时保留当前摘要并给出可操作提示，不丢用户正在看的报告。 */
export function failedRerunState(state, error) {
  const raw = String(error?.message || error || "").trim();
  return {
    summary: state?.summary || null,
    selected: String(state?.selected || ""),
    rerun: {
      status: "error",
      resolved: false,
      message: `复跑单项检查失败：${raw || "未知错误"}。已保留当前摘要，请检查报告路径或重新运行质量检查后再试。`,
      findingId: String(state?.selected || ""),
      checkLabel: "",
      ranAt: "",
    },
  };
}

/** 「生成本地修复摘要」前端兜底：期望 / 实际 / 证据 / 修复动作，便于下一轮自升级迭代。 */
export function buildLocalFixSummary(summary, id = "") {
  const normalized = normalizeWorkbenchSummary(summary);
  const lines = [
    "【阻断项验收工作台 · 本地修复摘要】",
    `报告：${normalized.title}`,
    `输入资产：${normalized.inputAsset || "未记录"}`,
    `报告路径：${normalized.reportPath || "未记录"}`,
    `分组：${groupSummaryText(normalized.groupCounts)}`,
    `结论：${normalized.conclusion || "见报告"}`,
    "",
  ];
  const selected = id ? findFinding(normalized, id) : null;
  const items = id ? (selected ? [selected] : []) : normalized.blockers;
  if (id && !selected) throw new Error("找不到这条阻断项，请刷新报告后再生成修复摘要。");
  if (!items.length) {
    lines.push("没有需要修复的阻断项；通过检查已列入报告首页「通过」分组。");
  } else {
    items.forEach((item, idx) => {
      const sev = item.severity === "error" ? "必须修复" : item.severity === "warn" ? "建议修复" : "提醒";
      lines.push(`${idx + 1}. [${sev}] ${item.title}`);
      lines.push(`   findingId：${item.findingId || item.id} · 检查规则：${item.checkRule || "—"}`);
      lines.push(`   输入资产：${item.inputAsset || "未记录"}`);
      lines.push(`   期望：${item.expected || "—"}`);
      lines.push(`   实际：${item.actual || "—"}`);
      lines.push("   证据：");
      const evs = item.evidence.length ? item.evidence : [{ path: item.evidencePath, label: "", detail: "" }];
      evs.forEach((ev) => {
        const bits = [];
        if (ev.label) bits.push(ev.label);
        if (ev.bone) bits.push(`骨骼 ${ev.bone}`);
        if (ev.frame) bits.push(`第 ${ev.frame} 帧`);
        if (ev.channel) bits.push(`通道 ${ev.channel}`);
        if (ev.detail) bits.push(ev.detail);
        if (ev.path) bits.push(`产物 ${ev.path}`);
        lines.push(`     - ${bits.join(" · ") || "报告未附单独证据"}`);
      });
      lines.push(`   修复动作：${item.fix || "—"}`);
      lines.push(`   验收状态：${item.handled ? "已标记处理（待复跑确认）" : "未处理"}`);
      lines.push("");
    });
  }
  lines.push("请按上述修复动作在本机处理后，回到阻断项验收工作台复跑单项检查并更新摘要；下一轮自升级迭代可直接引用本摘要。全程只在本机处理，不要上传或删除用户文件。");
  return lines.join("\n");
}
