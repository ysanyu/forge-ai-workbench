// 小游戏数值卡 + 小游戏流程条纯逻辑模块（无顶层 import，供 main.js / 单测共用）。
// 与 src-tauri/src/game_balance.rs 的校验口径保持一致：
// 空 key、空格 key、重复 key、空名称、非数字、上下限倒置 / 非数字、越界 → 错误；
// key 非小写风格、同分组同名 → 提醒；错误必须修正后才能保存。

export const MAX_BALANCE_PARAMS = 80;
export const MAX_BALANCE_NOTES = 4000;
export const MAX_BALANCE_TEXT = 200;

export const BALANCE_CATEGORIES = [
  { id: "player", label: "玩家" },
  { id: "enemy", label: "敌人" },
  { id: "level", label: "关卡" },
  { id: "economy", label: "得分与经济" },
  { id: "other", label: "其他" },
];

export function normalizeBalanceCategory(raw) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (["player", "玩家", "角色"].includes(s)) return "player";
  if (["enemy", "敌人", "怪物"].includes(s)) return "enemy";
  if (["level", "关卡", "难度"].includes(s)) return "level";
  if (["economy", "score", "经济", "得分", "奖励"].includes(s)) return "economy";
  return "other";
}

export function balanceCategoryLabel(cat) {
  const id = normalizeBalanceCategory(cat);
  return (BALANCE_CATEGORIES.find((c) => c.id === id) || BALANCE_CATEGORIES[4]).label;
}

export function parseBalanceNumber(raw) {
  const text = String(raw ?? "").trim();
  if (!text) return NaN;
  const n = Number(text);
  return Number.isFinite(n) ? n : NaN;
}

function toBound(raw) {
  if (raw === null || raw === undefined || raw === "") return null;
  const n = Number(raw);
  return Number.isFinite(n) ? n : NaN;
}

export function normalizeBalanceParam(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const value = r.value === null || r.value === undefined || r.value === "" ? NaN : Number(r.value);
  return {
    category: normalizeBalanceCategory(r.category),
    key: String(r.key ?? ""),
    label: String(r.label ?? ""),
    value: Number.isFinite(value) || Number.isNaN(value) ? value : NaN,
    unit: String(r.unit ?? ""),
    min: toBound(r.min),
    max: toBound(r.max),
    note: String(r.note ?? ""),
  };
}

export function makeEmptyBalanceParam(category) {
  return {
    category: normalizeBalanceCategory(category || "other"),
    key: "",
    label: "",
    value: 0,
    unit: "",
    min: null,
    max: null,
    note: "",
  };
}

export function balanceParamPayload(p) {
  const r = p && typeof p === "object" ? p : {};
  const bound = (v) => (v === null || v === undefined || Number.isNaN(v) ? null : Number(v));
  return {
    category: normalizeBalanceCategory(r.category),
    key: String(r.key ?? "").trim(),
    label: String(r.label ?? "").trim(),
    value: Number(r.value),
    unit: String(r.unit ?? "").trim(),
    min: bound(r.min),
    max: bound(r.max),
    note: String(r.note ?? "").trim(),
  };
}

export function formatBalanceNumber(v) {
  if (typeof v === "string" && v.trim() === "") return "—";
  const n = Number(v);
  if (!Number.isFinite(n)) return "—";
  if (Number.isInteger(n)) return String(n);
  return String(Number(n.toFixed(6)));
}

function charCount(text) {
  return Array.from(String(text ?? "")).length;
}

function clipText(text, max) {
  const v = String(text ?? "").trim();
  const chars = Array.from(v);
  if (chars.length <= max) return v;
  return chars.slice(0, Math.max(0, max - 1)).join("") + "…";
}

function issueOf(index, p, level, message, fix) {
  return {
    index,
    key: String(p?.key ?? "").trim(),
    label: String(p?.label ?? "").trim(),
    level,
    message,
    fix: fix || "",
  };
}

/** 与 Rust validate_balance 对齐的本地实时校验。 */
export function validateBalanceParams(params, notes = "") {
  const list = Array.isArray(params) ? params : [];
  const issues = [];
  if (!list.length) {
    issues.push({
      index: -1,
      key: "",
      label: "",
      level: "error",
      message: "数值卡至少需要一个参数",
      fix: "先在默认模板上修改，或点击分组里的「添加参数」",
    });
  }
  if (list.length > MAX_BALANCE_PARAMS) {
    issues.push({
      index: -1,
      key: "",
      label: "",
      level: "error",
      message: `参数太多（${list.length} 个，最多 ${MAX_BALANCE_PARAMS} 个）`,
      fix: "合并或删除部分参数后再保存",
    });
  }
  if (charCount(notes) > MAX_BALANCE_NOTES) {
    issues.push({
      index: -1,
      key: "",
      label: "",
      level: "error",
      message: `数值说明太长（${charCount(notes)} 字，最多 ${MAX_BALANCE_NOTES} 字）`,
      fix: "精简成长公式 / 说明后再保存",
    });
  }
  const seenKeys = new Set();
  const seenLabels = new Set();
  list.forEach((raw, i) => {
    const p = normalizeBalanceParam(raw);
    const key = p.key.trim();
    const label = p.label.trim();
    if (!key) {
      issues.push(issueOf(i, p, "error", "参数 key 不能为空", "填一个英文 key（如 player.maxHp），方便代码引用"));
    } else {
      if (charCount(key) > 120) {
        issues.push(issueOf(i, p, "error", "参数 key 太长（最多 120 个字符）", "缩短为简短的英文 key，如 player.maxHp"));
      }
      if (/\s/.test(key)) {
        issues.push(issueOf(i, p, "error", "参数 key 不能包含空格", "改用英文 / 数字 / 点号，如 player.maxHp"));
      }
      const lower = key.toLowerCase();
      if (seenKeys.has(lower)) {
        issues.push(issueOf(i, p, "error", `参数 key「${key}」重复`, "同一个 key 只能出现一次；请改名或删除重复行"));
      } else {
        seenKeys.add(lower);
      }
      if (!/^[a-z0-9._-]+$/.test(key)) {
        issues.push(
          issueOf(i, p, "warn", "参数 key 建议只用小写英文 / 数字 / 点号 / 下划线", "如 player.maxHp，便于和代码里的常量一一对应")
        );
      }
    }
    if (!label) {
      issues.push(issueOf(i, p, "error", "参数名称不能为空", "填一个中文显示名，如「初始生命」"));
    } else if (charCount(label) > 120) {
      issues.push(issueOf(i, p, "error", "参数名称太长（最多 120 个字符）", "缩短为简洁的中文名称，如「初始生命」"));
    }
    if (charCount(p.unit) > MAX_BALANCE_TEXT || charCount(p.note) > MAX_BALANCE_TEXT) {
      issues.push(issueOf(i, p, "error", `单位或备注太长（最多 ${MAX_BALANCE_TEXT} 个字符）`, "精简单位 / 备注后再保存"));
    }
    if (!Number.isFinite(p.value)) {
      issues.push(issueOf(i, p, "error", "数值必须是有效数字", "填数字（可以是小数），不要留空或写文字"));
    }
    const minNum = p.min;
    const maxNum = p.max;
    const minSet = minNum !== null && minNum !== undefined;
    const maxSet = maxNum !== null && maxNum !== undefined;
    if (minSet && !Number.isFinite(minNum)) {
      issues.push(issueOf(i, p, "error", "下限必须是有效数字", "下限留空表示不限制，或填有效数字"));
    }
    if (maxSet && !Number.isFinite(maxNum)) {
      issues.push(issueOf(i, p, "error", "上限必须是有效数字", "上限留空表示不限制，或填有效数字"));
    }
    if (minSet && maxSet && Number.isFinite(minNum) && Number.isFinite(maxNum) && minNum > maxNum) {
      issues.push(
        issueOf(i, p, "error", `下限 ${formatBalanceNumber(minNum)} 大于上限 ${formatBalanceNumber(maxNum)}，范围不成立`, "把下限改小或上限改大")
      );
    }
    if (Number.isFinite(p.value)) {
      if (minSet && Number.isFinite(minNum) && p.value < minNum) {
        issues.push(
          issueOf(i, p, "error", `当前值 ${formatBalanceNumber(p.value)} 小于下限 ${formatBalanceNumber(minNum)}`, "把数值调到下限以上，或调整下限")
        );
      }
      if (maxSet && Number.isFinite(maxNum) && p.value > maxNum) {
        issues.push(
          issueOf(i, p, "error", `当前值 ${formatBalanceNumber(p.value)} 大于上限 ${formatBalanceNumber(maxNum)}`, "把数值调到上限以下，或调整上限")
        );
      }
    }
    if (label) {
      const cat = normalizeBalanceCategory(p.category);
      const k = `${cat}\u0000${label}`;
      if (seenLabels.has(k)) {
        issues.push(
          issueOf(i, p, "warn", `「${balanceCategoryLabel(cat)}」分组里还有同名参数「${label}」`, "建议改名区分用途，避免代码引用时混淆")
        );
      } else {
        seenLabels.add(k);
      }
    }
  });
  // 跨参数提醒：经济系统（产出 / 消耗 / 掉落 / 升级成本）与关卡难度曲线，与 Rust validate_balance 对齐。
  const findParam = (key) => list.find((raw) => String(raw?.key ?? "").trim() === key);
  const valueOf = (key) => {
    const hit = findParam(key);
    const n = hit ? Number(hit.value) : NaN;
    return Number.isFinite(n) && hit && String(hit.value) !== "" ? n : null;
  };
  const crossWarn = (key, message, fix) => {
    const hit = findParam(key);
    const idx = list.findIndex((raw) => String(raw?.key ?? "").trim() === key);
    issues.push({
      index: idx >= 0 ? idx : -1,
      key,
      label: String(hit?.label ?? "").trim(),
      level: "warn",
      message,
      fix,
    });
  };
  const diffStep = valueOf("level.difficultyStep");
  if (diffStep !== null && diffStep <= 1) {
    crossWarn(
      "level.difficultyStep",
      `难度成长系数 ${formatBalanceNumber(diffStep)} 不大于 1，关卡 / 波次不会变难`,
      "把难度成长系数调到大于 1（如 1.15），让敌人逐波变强"
    );
  }
  for (const key of ["level.hpScale", "level.speedScale", "level.rewardScale", "economy.outputGrowth", "cost.upgradeGrowth"]) {
    const v = valueOf(key);
    if (v !== null && v < 1) {
      crossWarn(key, `成长系数 ${formatBalanceNumber(v)} 小于 1，数值会随关卡倒退`, "把成长系数调到 1 以上（如 1.1 ~ 1.5）");
    }
  }
  const outGrowth = valueOf("economy.outputGrowth");
  const costGrowth = valueOf("cost.upgradeGrowth");
  if (outGrowth !== null && costGrowth !== null && outGrowth > costGrowth) {
    crossWarn(
      "cost.upgradeGrowth",
      `产出成长 ${formatBalanceNumber(outGrowth)} 快于升级成本成长 ${formatBalanceNumber(costGrowth)}，后期资源会溢出、失去消耗压力`,
      "把升级成本成长调高到不低于产出成长，或调低产出成长"
    );
  }
  const dropChance = valueOf("drop.chance");
  if (dropChance !== null && dropChance <= 0) {
    crossWarn("drop.chance", "道具掉落概率不大于 0，游戏里不会掉落任何道具", "调到 0.05 ~ 0.5 之间，或在设计卡里明确本作无掉落");
  }
  const totalWaves = valueOf("level.totalWaves");
  if (totalWaves !== null && totalWaves >= 1 && Math.abs(totalWaves - Math.round(totalWaves)) > 1e-9) {
    crossWarn(
      "level.totalWaves",
      `关卡 / 波次总数 ${formatBalanceNumber(totalWaves)} 不是整数`,
      "填整数（如 10 波），避免最后一波只取整导致少一波"
    );
  }
  const errorCount = issues.filter((it) => it.level === "error").length;
  const warnCount = issues.filter((it) => it.level === "warn").length;
  return { issues, errorCount, warnCount, ok: errorCount === 0 };
}

export function normalizeBalanceIssue(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  return {
    index: Number.isInteger(r.index) ? r.index : -1,
    key: String(r.key ?? ""),
    label: String(r.label ?? ""),
    level: r.level === "warn" ? "warn" : "error",
    message: String(r.message ?? ""),
    fix: String(r.fix ?? ""),
  };
}

export function normalizeBalanceState(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const notes = String(r.notes ?? "");
  const params = Array.isArray(r.params) ? r.params.map(normalizeBalanceParam) : [];
  let issues;
  if (Array.isArray(r.issues)) {
    issues = r.issues.map(normalizeBalanceIssue);
  } else {
    issues = validateBalanceParams(params, notes).issues;
  }
  const errorCount = typeof r.errorCount === "number" ? r.errorCount : issues.filter((it) => it.level === "error").length;
  const warnCount = typeof r.warnCount === "number" ? r.warnCount : issues.filter((it) => it.level === "warn").length;
  return {
    project: String(r.project ?? ""),
    engine: String(r.engine ?? ""),
    engineLabel: String(r.engineLabel ?? r.engine ?? ""),
    orientation: String(r.orientation ?? ""),
    orientationLabel: String(r.orientationLabel ?? r.orientation ?? ""),
    notes,
    params,
    issues,
    errorCount,
    warnCount,
    fromTemplate: !!r.fromTemplate,
    updatedAt: String(r.updatedAt ?? ""),
    path: String(r.path ?? ".forge/game-balance.json"),
  };
}

/** 按固定分组顺序归并参数，保留原始索引用于行高亮 / 定位。 */
export function groupBalanceParams(params) {
  const list = Array.isArray(params) ? params : [];
  const order = BALANCE_CATEGORIES.map((c) => ({ id: c.id, label: c.label, items: [] }));
  const byId = new Map(order.map((g) => [g.id, g]));
  list.forEach((p, index) => {
    const cat = normalizeBalanceCategory(p?.category ?? "other");
    (byId.get(cat) || byId.get("other")).items.push({ param: p, index });
  });
  return order;
}

/** 前端提示词预览：与 Rust game_balance_prompt_block 保持同一口径。 */
export function buildBalancePromptPreview(state) {
  const s = state || {};
  const params = Array.isArray(s.params) ? s.params : [];
  const notes = String(s.notes ?? "").trim();
  const lines = ["【小游戏数值卡（.forge/game-balance.json，玩法 / 原型 / 代码里的数值必须与它一致）】"];
  if (s.fromTemplate) {
    lines.push("（当前还是默认模板：对话里如果用户明确了数值，请同步把数值卡补全写回 `.forge/game-balance.json`）");
  }
  if (notes) {
    lines.push("成长公式 / 说明：", clipText(notes, 1200));
  }
  lines.push(`当前数值（共 ${params.length} 项）：`);
  params.slice(0, 60).forEach((raw) => {
    const p = normalizeBalanceParam(raw);
    let line = `- [${balanceCategoryLabel(p.category)}] ${p.label || "未命名"} (${p.key || "?"}) = ${formatBalanceNumber(p.value)}`;
    if (p.unit) line += ` ${p.unit}`;
    if (p.min !== null || p.max !== null) {
      const lo = p.min !== null ? formatBalanceNumber(p.min) : "不限";
      const hi = p.max !== null ? formatBalanceNumber(p.max) : "不限";
      line += `（范围 ${lo} ~ ${hi}）`;
    }
    if (p.note) line += `：${clipText(p.note, 80)}`;
    lines.push(line);
  });
  if (params.length > 60) lines.push("- …（其余参数见 `.forge/game-balance.json`）");
  lines.push(
    "硬性要求：实现与修改玩法时，初始值 / 速度 / 伤害 / 得分 / 掉落 / 刷新间隔 / 难度成长等数值必须按这张数值卡执行（或从配置读取），不要另写一套硬编码；经济系统（产出 economy.* / 消耗 cost.* / 掉落 drop.*）与关卡难度曲线（level.totalWaves / level.*Scale / level.difficultyStep）必须按数值卡逐波或逐关计算；用户要求改数值时同步更新 `.forge/game-balance.json` 与玩法设计卡第 5 节，并在验收清单里核对数值是否一致。"
  );
  return lines.join("\n");
}

/** 归一 Rust game_flow_state 返回：步骤 / 进度 / 下一步。 */
export function normalizeGameFlow(raw) {
  const r = raw && typeof raw === "object" ? raw : null;
  if (!r) return null;
  const steps = (Array.isArray(r.steps) ? r.steps : [])
    .map((s) => ({
      id: String(s?.id ?? ""),
      label: String(s?.label ?? ""),
      hint: String(s?.hint ?? ""),
      done: !!s?.done,
      optional: !!s?.optional,
      tab: String(s?.tab ?? "chat"),
      action: String(s?.action ?? ""),
    }))
    .filter((s) => s.id);
  const total = steps.length;
  const doneCount = steps.filter((s) => s.done).length;
  const checks = (Array.isArray(r.checks) ? r.checks : [])
    .map((c) => ({
      id: String(c?.id ?? ""),
      label: String(c?.label ?? ""),
      hint: String(c?.hint ?? ""),
      status: ["pass", "fail"].includes(c?.status) ? c.status : c?.done ? "pass" : "pending",
      done: c?.done === true || c?.status === "pass",
    }))
    .filter((c) => c.id);
  const checksDone = checks.filter((c) => c.done).length;
  const checksTotal = checks.length;
  let nextStep = steps.find((s) => !s.done && !s.optional) || steps.find((s) => !s.done) || null;
  if (r.nextStep) {
    const byId = steps.find((s) => s.id === r.nextStep);
    if (byId && !byId.done) nextStep = byId;
  }
  const requiredDone = steps.filter((s) => !s.optional).every((s) => s.done);
  const allDone = total > 0 && steps.every((s) => s.done);
  const percent =
    typeof r.percent === "number" && Number.isFinite(r.percent)
      ? Math.max(0, Math.min(100, Math.round(r.percent)))
      : total
        ? Math.round((doneCount / total) * 100)
        : 0;
  const fallbackConclusion = allDone
    ? "小游戏流程已全部完成；可以继续对话迭代玩法并复跑验收清单。"
    : nextStep
      ? `已完成 ${doneCount}/${total} 步，下一步：${nextStep.label}。`
      : `已完成 ${doneCount}/${total} 步。`;
  return {
    project: String(r.project ?? ""),
    steps,
    checks,
    checksDone,
    checksTotal,
    doneCount,
    total,
    percent,
    nextStep,
    nextStepId: nextStep ? nextStep.id : "",
    nextLabel: nextStep ? nextStep.label : "",
    nextTab: nextStep && (r.nextTab || nextStep.tab),
    nextAction: nextStep ? r.nextAction || nextStep.action : "",
    allDone,
    requiredDone: typeof r.requiredDone === "boolean" ? r.requiredDone : requiredDone,
    conclusion: String(r.conclusion ?? "") || fallbackConclusion,
  };
}

export function gameFlowSummary(flow) {
  return flow?.conclusion || "";
}

export function nextFlowStep(flow) {
  return flow?.nextStep || null;
}
