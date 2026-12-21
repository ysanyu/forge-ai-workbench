/**
 * 质量门禁阻断项内联验收 —— 纯逻辑模块（不依赖 DOM / Tauri）。
 *
 * 把角色质量检查结果 / 报告 JSON 归一成「期望 / 实际 / 证据 / 建议修复」四段，
 * 并提供验收清单的剩余数量与高亮状态计算。供：
 *   1. src/main.js 角色质量页内联验收面板渲染；
 *   2. tests/quality-acceptance.test.js 直接 import 做报告解析与统计断言。
 *
 * 约定：只在本机内存处理文本，不联网、不上传、不修改用户文件；
 * 所有展示文本由界面统一走 esc() 转义，这里保留原文（包括原始 HTML 标签）。
 */

export const CHARACTER_CHECK_LABELS = Object.freeze({
  topology: "网格拓扑",
  symmetry: "左右对称",
  skeleton: "骨架命名",
  weights: "蒙皮权重",
  deform: "形变测试",
});

export const CHARACTER_CHECK_FULL_LABELS = Object.freeze({
  topology: "网格拓扑与部件结构",
  symmetry: "左右对称与关键点",
  skeleton: "骨架命名与层级",
  weights: "蒙皮权重与归一化",
  deform: "形变与姿势测试",
});

/** 角色质量 issue code → 五类检查项 key（与 Rust blocker_review::check_key_from_issue 保持一致）。 */
export const CHARACTER_ISSUE_CHECK = Object.freeze({
  "non-manifold": "topology",
  "loose-vertices": "topology",
  "mesh-lowpoly": "topology",
  "mesh-empty": "topology",
  "import-failed": "topology",
  "source-missing": "topology",
  "source-format": "topology",
  "qa-exception": "topology",
  "asymmetry": "symmetry",
  "armature-missing": "skeleton",
  "bone-naming": "skeleton",
  "unweighted": "weights",
  "weight-normalize": "weights",
  "deform-extreme": "deform",
});

/** 期望文案：把「一句话结论」升级成可核对的验收标准。 */
export const CHARACTER_ISSUE_EXPECTED = Object.freeze({
  "non-manifold": "网格没有非流形边（每条边最多连接 2 个面）",
  "loose-vertices": "网格中没有孤立顶点",
  "mesh-lowpoly": "网格面数足以支撑骨骼形变（建议不少于 500 顶点）",
  "mesh-empty": "场景中包含可检查的网格对象",
  "asymmetry": "左右对称匹配率达到设定阈值（默认 75%）",
  "armature-missing": "角色已绑定标准人形骨架",
  "bone-naming": "骨架包含约定的标准人形骨骼命名",
  "unweighted": "每个顶点至少属于一个骨骼组",
  "weight-normalize": "每个顶点权重归一化（总和为 1）",
  "deform-extreme": "抬手 / 下蹲 / 转头等极端姿势下形变正常",
  "source-missing": "角色模型文件存在且可读取",
  "source-format": "角色模型为 .blend / .fbx / .obj / .glb / .gltf",
  "import-failed": "模型可被 Blender 正常导入",
  "qa-exception": "质量检查脚本正常完成",
});

/** 建议修复兜底文案：与旧版角色质量页 solutionMap 一致。 */
export const CHARACTER_ISSUE_FIX = Object.freeze({
  "mesh-lowpoly": "先做重拓扑：保留轮廓与主要形体，把面数提升到能支撑形变；不要把低面数生成网格直接拿去自动绑骨。",
  "non-manifold": "在 Blender 进入编辑模式，选择非流形边，先执行 Merge by Distance，再补面 / 删除内部面；修复后重新检查。",
  "loose-vertices": "删除孤立点（Select All by Trait → Loose Geometry），再重新导出模型。",
  "asymmetry": "补充正 / 侧 / 背参考图，按左右对称关键点重新校准；只修一侧后用镜像检查另一侧。",
  "armature-missing": "先绑定标准人形骨架（Mixamo-like / 约定骨骼），再回到本页检查权重与形变。",
  "bone-naming": "统一骨骼命名与层级，至少包含 hips / spine / chest / neck / head / 左右手臂 / 左右腿；重命名后再跑检查。",
  "unweighted": "进入权重绘制模式，对未加权顶点执行自动权重或手动分配，确保每个顶点至少属于一个骨骼组。",
  "weight-normalize": "在 Blender 里执行 Normalize All，重点检查肩、胯、肘、膝；导出前再跑一次权重检查。",
  "deform-extreme": "对高风险关节降低单骨权重、增加过渡权重，并用抬手 / 下蹲 / 转头姿势反复测试，直到没有塌陷或拉丝。",
  "source-format": "换用 .blend / .fbx / .obj / .glb / .gltf，并确保文件可正常打开。",
  "source-missing": "重新选择本机模型文件，再运行检查。",
  "import-failed": "优先用 .blend 或 .fbx；若是 glTF/GLB，确认文件完整、材质与扩展不缺失。",
  "qa-exception": "查看报告中的异常详情，确认 Blender 版本与模型文件后再重试。",
});

export function normalizeSeverity(value) {
  const s = String(value || "").toLowerCase();
  if (s === "error" || s === "fail" || s === "blocking" || s === "critical") return "error";
  if (s === "warn" || s === "warning") return "warn";
  return "info";
}

/**
 * 与 Rust blocker_review::make_id 相同的 FNV-1a 稳定 id（u64 截断），
 * 保证前端本地归一与后端持久化使用同一 id。
 */
export function makeBlockerId(prefix, issue, index) {
  const code = String(issue?.code || "");
  const key = String(issue?.key || "");
  const raw = `${prefix}|${code}|${key}|${Number(index) || 0}`;
  let hash = 1469598103934665603n;
  const bytes = new TextEncoder().encode(raw);
  for (const b of bytes) {
    hash ^= BigInt(b);
    hash = (hash * 1099511628211n) & 0xffffffffffffffffn;
  }
  return `${prefix}-${hash.toString(16)}`;
}

/** 解析角色质量结果 JSON 文本（forge-角色质量-result.json）；失败时给出人话错误。 */
export function parseQualityReportJson(text) {
  const raw = String(text ?? "").trim();
  if (!raw) {
    throw new Error("质量报告 JSON 为空；请重新运行角色质量检查生成报告。");
  }
  let parsed;
  try {
    parsed = JSON.parse(raw);
  } catch (e) {
    throw new Error(`质量报告 JSON 无法解析（${e?.message || "格式错误"}）；请重新运行角色质量检查生成报告。`);
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new Error("质量报告不是 JSON 对象，无法生成验收清单；请重新运行角色质量检查。");
  }
  return parsed;
}

export function characterCheckKey(issue, checks = {}) {
  const key = String(issue?.key || "");
  if (key && checks && Object.prototype.hasOwnProperty.call(checks, key)) return key;
  const mapped = CHARACTER_ISSUE_CHECK[String(issue?.code || "")] || "";
  if (mapped) return mapped;
  return key || "topology";
}

/**
 * 把角色质量结果对象归一成内联验收条目（期望 / 实际 / 证据 / 建议修复）。
 * 保留原文文本（不在这里做 HTML 转义），由界面统一 esc()。
 */
export function normalizeCharacterIssues(result) {
  const issues = Array.isArray(result?.issues) ? result.issues : [];
  const checks = result?.checks && typeof result.checks === "object" ? result.checks : {};
  const reportPath = String(result?.reportPath || "");
  const sourcePath = String(result?.meta?.source || "");
  return issues.map((issue, index) => {
    const code = String(issue?.code || "");
    const checkKey = characterCheckKey(issue, checks);
    const check = checks[checkKey] && typeof checks[checkKey] === "object" ? checks[checkKey] : {};
    const checkSummary = String(check.summary || "");
    const title = String(issue?.title || code || "阻断项");
    const severity = normalizeSeverity(issue?.severity);
    const baseExpected = CHARACTER_ISSUE_EXPECTED[code] || `「${title}」检查应通过`;
    const expected = checkSummary ? `${baseExpected}；检查摘要：${checkSummary}` : baseExpected;
    const actual = String(issue?.detail || issue?.actual || "检查未通过");
    const fix = String(issue?.fix || "").trim()
      || CHARACTER_ISSUE_FIX[code]
      || "先按报告定位问题，再在本机修复后重新检查；不要直接把未通过的模型交付或绑定。";
    const evidence = [];
    if (reportPath) {
      const bits = [];
      if (checkSummary) bits.push(`检查摘要：${checkSummary}`);
      if (actual) bits.push(`实际：${actual}`);
      if (sourcePath) bits.push(`源文件：${sourcePath}`);
      evidence.push({
        path: reportPath,
        label: `检查项：${CHARACTER_CHECK_FULL_LABELS[checkKey] || checkKey}`,
        bone: "",
        frame: 0,
        channel: "",
        detail: bits.join(" · "),
        openable: true,
      });
    }
    return {
      id: makeBlockerId("character", issue, index),
      kind: "character",
      code,
      severity,
      title,
      checkKey,
      checkLabel: CHARACTER_CHECK_LABELS[checkKey] || checkKey || "检查项",
      expected,
      actual,
      fix,
      evidence,
      handled: false,
    };
  });
}

/**
 * 生成内联验收视图：
 * - 优先使用后端 blocker_result_summary（稳定 id / 本机已勾选状态）；
 * - 后端未返回时用当前结果本地归一，保证面板立即可见；
 * - overrides 为本次点击的乐观勾选状态，优先后端 handled。
 */
export function buildCharacterAcceptance(result, summary = null, overrides = {}) {
  const localItems = normalizeCharacterIssues(result);
  const backend = Array.isArray(summary?.blockers) ? summary.blockers : [];
  let items;
  if (backend.length) {
    items = backend.map((b, index) => {
      const id = String(b?.id || localItems[index]?.id || makeBlockerId("character", b || {}, index));
      const fallback = localItems.find((x) => x.id === id) || localItems[index] || {};
      const code = String(b?.code || fallback.code || "");
      const checkKey = String(b?.checkKey || fallback.checkKey || CHARACTER_ISSUE_CHECK[code] || "topology");
      const hasOverride = Object.prototype.hasOwnProperty.call(overrides, id);
      const evidence = Array.isArray(b?.evidence) && b.evidence.length ? b.evidence : (fallback.evidence || []);
      return {
        id,
        kind: String(b?.kind || fallback.kind || "character"),
        code,
        severity: normalizeSeverity(b?.severity || fallback.severity),
        title: String(b?.title || fallback.title || code || "阻断项"),
        checkKey,
        checkLabel: CHARACTER_CHECK_LABELS[checkKey] || checkKey || "检查项",
        expected: String(b?.expected || fallback.expected || ""),
        actual: String(b?.actual || fallback.actual || ""),
        fix: String(b?.fix || fallback.fix || ""),
        evidence,
        handled: hasOverride ? !!overrides[id] : !!b?.handled,
      };
    });
  } else {
    items = localItems.map((it) => {
      const hasOverride = Object.prototype.hasOwnProperty.call(overrides, it.id);
      return { ...it, handled: hasOverride ? !!overrides[it.id] : !!it.handled };
    });
  }
  const total = items.length;
  const checkedCount = items.filter((it) => it.handled).length;
  const remaining = total - checkedCount;
  const mustFixRemaining = items.filter((it) => !it.handled && it.severity === "error").length;
  const reportPath = String(summary?.reportPath || result?.reportPath || "");
  const sourcePath = String(summary?.sourcePath || result?.meta?.source || "");
  const conclusion = total === 0
    ? "没有阻断项，可以继续执行后续步骤。"
    : remaining === 0
      ? `全部 ${total} 项已勾选验收；建议重新运行质量检查确认。`
      : `剩余 ${remaining} 项未通过${mustFixRemaining ? `（其中 ${mustFixRemaining} 项必须修复）` : ""}；逐项定位并修复后勾选验收。`;
  return {
    kind: "character",
    title: String(summary?.title || "角色质量报告 · 阻断项验收摘要"),
    reportPath,
    sourcePath,
    items,
    total,
    checkedCount,
    remaining,
    mustFixRemaining,
    allDone: total > 0 && remaining === 0,
    conclusion,
    localOnly: true,
  };
}

/** 「应用建议修复」提示词兜底（后端 blocker_fix_prompt 不可用时使用），只复制到剪贴板。 */
export function buildFixPromptText(view, id) {
  const item = (Array.isArray(view?.items) ? view.items : []).find((x) => x.id === id);
  if (!item) {
    throw new Error("找不到这条阻断项，请刷新报告后重试。");
  }
  const lines = [
    `【应用建议修复 · ${view?.title || "角色质量报告"} · ${String(item.severity || "info").toUpperCase()}】${item.title || item.code || "阻断项"}`,
    `期望：${item.expected || "—"}`,
    `实际：${item.actual || "—"}`,
    `建议修复：${item.fix || "—"}`,
  ];
  for (const ev of Array.isArray(item.evidence) ? item.evidence : []) {
    const parts = [];
    if (ev.label) parts.push(ev.label);
    if (ev.bone) parts.push(`骨骼 ${ev.bone}`);
    if (ev.frame) parts.push(`第 ${ev.frame} 帧`);
    if (ev.channel) parts.push(`通道 ${ev.channel}`);
    if (ev.detail) parts.push(ev.detail);
    if (ev.path) parts.push(`产物 ${ev.path}`);
    lines.push(`证据：${parts.join(" · ") || "报告未附单独证据"}`);
  }
  lines.push("请按上述建议在本机修复，修复后回到 Forge 勾选验收清单并重新运行质量检查。全程只在本机处理，不要上传或删除用户文件。");
  return lines.join("\n");
}
