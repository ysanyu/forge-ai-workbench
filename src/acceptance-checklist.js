/**
 * 原型 / UI 验收清单 —— 纯逻辑模块（不依赖 DOM / Tauri）。
 *
 * 负责：
 *   1. 从对话回复里解析结构化验收清单 JSON（```json 代码块 / 裸 JSON 对象 / 数组）；
 *   2. 解析失败或没有结构化 JSON 时回退到按产物生成的默认检查项
 *      （布局 / 交互 / 可访问性 / 资产引用）；
 *   3. 归一验收项字段、关联原型 / UI 文件与截图、合并勾选状态；
 *   4. 生成「未通过项回填对话」的定向提示词与清单汇总。
 *
 * 只在本机内存处理文本，不联网、不上传；展示文本由界面统一 esc() 转义，
 * 这里保留原文（包括原始 HTML 标签）。供 src/main.js 与 tests/acceptance-checklist.test.js 使用。
 */

export const CHECKLIST_CATEGORIES = Object.freeze({
  layout: {
    key: "layout",
    label: "布局",
    expected: "关键页面的区块顺序、间距、对齐与信息层级符合原型或 UI 设计稿，没有遮挡、溢出或错位。",
  },
  interaction: {
    key: "interaction",
    label: "交互",
    expected: "导航、按钮、弹窗、表单等主要交互路径可完成主流程，返回 / 空态 / 错误态表现正确。",
  },
  accessibility: {
    key: "accessibility",
    label: "可访问性",
    expected: "标题层级与语义标签正确，关键控件有可读名称与足够对比度，焦点可见且键盘可完成主要操作。",
  },
  asset: {
    key: "asset",
    label: "资产引用",
    expected: "原型 / UI 设计稿引用的图片、图标、字体等本地资产存在且路径正确，没有坏图或缺失资源。",
  },
  gameplay: {
    key: "gameplay",
    label: "可玩性",
    expected: "小游戏核心循环可从开始界面走通到结算并重开，有明确目标、胜负条件与即时反馈，可玩性达到可交付水平。",
  },
  controls: {
    key: "controls",
    label: "触控与键鼠操作",
    expected: "触控（点按 / 拖拽 / 虚拟按键）与键鼠（方向键 / WASD / 空格 / 鼠标）都能完成核心操作，按钮热区足够大、无误触。",
  },
  adapt: {
    key: "adapt",
    label: "分辨率适配",
    expected: "按项目锁定的横屏或竖屏方向适配常见分辨率（含窄屏 / 宽屏），HUD 与游戏画面不裁切、不重叠、不出现大面积留白。",
  },
  performance: {
    key: "performance",
    label: "帧率与加载时长",
    expected: "目标设备上稳定在可接受帧率（建议 ≥ 50~60 fps），首屏加载时长可控（建议 ≤ 3 秒），无长时间卡顿与内存持续增长。",
  },
  render: {
    key: "render",
    label: "渲染与画质",
    expected: "按锁定引擎落地 AAA 渲染管线：环境光照（HDRI / 等效半球光）、PBR 材质（颜色 + 粗糙度 + 金属度，尽量带法线贴图）、明确投影与接触阴影、电影级色调映射、克制的辉光 / 后处理与抗锯齿；效果统一应用到每个物体并保留玩法与实时帧率。",
  },
  animation: {
    key: "animation",
    label: "动作与技能",
    expected: "技能需要有精灵图（逐帧）或骨骼（骨架动画）资产，主角与敌人的劈砍 / 攻击要有对应动作资产（攻击 / 劈砍 / 受击帧或骨骼 clip），播放时动作与命中 / 技能特效同步，不能只有静态站姿。",
  },
  skill: {
    key: "skill",
    label: "技能机制",
    expected: "技能由英雄动作关键帧（精灵图固定网格单帧或骨骼 clip）按 前摇 → 命中 → 收招 分段驱动，命中帧触发独立特效层与伤害判定；技能期间锁定输入、收招可衔接连招，命中帧有 hitstop / 闪烁 / 震动 / 飘字；不能把整张精灵图铺满当技能底图。",
  },
  save: {
    key: "save",
    label: "重开与存档",
    expected: "失败或结算后可一键重开且分数 / 血量 / 位置 / 计时全部重置；刷新或退出后能恢复进度，或明确提示本作无存档。",
  },
  other: {
    key: "other",
    label: "检查项",
    expected: "该项符合需求 / 验收卡与原型、UI 设计稿的约定。",
  },
});

export const CHECKLIST_CATEGORY_LABELS = Object.freeze(
  Object.fromEntries(Object.entries(CHECKLIST_CATEGORIES).map(([k, v]) => [k, v.label]))
);

export const CHECKLIST_STATUS_LABELS = Object.freeze({
  pass: "通过",
  fail: "未通过",
  pending: "待验收",
});

const CATEGORY_ALIASES = Object.freeze({
  layout: "layout",
  "布局": "layout",
  "页面布局": "layout",
  "结构": "layout",
  structure: "layout",
  ui: "layout",
  visual: "layout",
  interaction: "interaction",
  "交互": "interaction",
  "交互体验": "interaction",
  interact: "interaction",
  flow: "interaction",
  accessibility: "accessibility",
  a11y: "accessibility",
  "可访问性": "accessibility",
  "无障碍": "accessibility",
  "无障碍访问": "accessibility",
  asset: "asset",
  assets: "asset",
  "资产": "asset",
  "资产引用": "asset",
  "资源": "asset",
  reference: "asset",
  references: "asset",
  image: "asset",
  gameplay: "gameplay",
  playability: "gameplay",
  "可玩性": "gameplay",
  "玩法": "gameplay",
  "玩法可玩性": "gameplay",
  controls: "controls",
  control: "controls",
  input: "controls",
  "操作": "controls",
  "触控": "controls",
  "触控与键鼠操作": "controls",
  "键鼠操作": "controls",
  adapt: "adapt",
  adaptation: "adapt",
  resolution: "adapt",
  "适配": "adapt",
  "分辨率适配": "adapt",
  "分辨率": "adapt",
  performance: "performance",
  perf: "performance",
  fps: "performance",
  "性能": "performance",
  "帧率": "performance",
  "帧率与加载时长": "performance",
  "加载时长": "performance",
  render: "render",
  rendering: "render",
  "渲染": "render",
  "渲染与画质": "render",
  "画质": "render",
  "光照": "render",
  "管线": "render",
  animation: "animation",
  anim: "animation",
  action: "animation",
  sprite: "animation",
  spritesheet: "animation",
  skeleton: "animation",
  "动作": "animation",
  "动作与技能": "animation",
  "精灵图": "animation",
  "骨骼": "animation",
  "骨架": "animation",
  "劈砍": "animation",
  skill: "skill",
  "技能": "skill",
  "技能机制": "skill",
  "前摇": "skill",
  "hitstop": "skill",
  "命中帧": "skill",
  save: "save",
  storage: "save",
  restart: "save",
  "存档": "save",
  "重开": "save",
  "重开与存档": "save",
  "存档与恢复": "save",
  content: "other",
  "内容": "other",
  other: "other",
});

/** 小游戏专项验收项（仅小游戏项目追加到默认检查项）。 */
export const MINIGAME_CHECKLIST_DEFS = Object.freeze([
  {
    category: "gameplay",
    title: "核心玩法可玩性达标",
    expected: CHECKLIST_CATEGORIES.gameplay.expected,
  },
  {
    category: "controls",
    title: "触控与键鼠操作均可完成核心操作",
    expected: CHECKLIST_CATEGORIES.controls.expected,
  },
  {
    category: "adapt",
    title: "锁定方向下分辨率适配正常",
    expected: CHECKLIST_CATEGORIES.adapt.expected,
  },
  {
    category: "performance",
    title: "帧率稳定且加载时长可控",
    expected: CHECKLIST_CATEGORIES.performance.expected,
  },
  {
    category: "render",
    title: "渲染管线与画质达到 AAA 标准",
    expected: CHECKLIST_CATEGORIES.render.expected,
  },
  {
    category: "animation",
    title: "技能与劈砍动作用精灵图或骨骼动画实现",
    expected: CHECKLIST_CATEGORIES.animation.expected,
  },
  {
    category: "skill",
    title: "技能按英雄动作分段驱动并在命中帧触发独立特效",
    expected: CHECKLIST_CATEGORIES.skill.expected,
  },
  {
    category: "save",
    title: "失败与重开流程可重开且存档正确",
    expected: CHECKLIST_CATEGORIES.save.expected,
  },
]);

function pickText(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
    if (typeof value === "number" && Number.isFinite(value)) return String(value);
  }
  return "";
}

function clipText(value, max = 600) {
  const s = String(value ?? "").trim();
  if (s.length <= max) return s;
  return `${s.slice(0, Math.max(0, max - 1))}…`;
}

export function categoryLabel(category) {
  const key = normalizeCategory(category);
  return CHECKLIST_CATEGORIES[key]?.label || CHECKLIST_CATEGORIES.other.label;
}

export function normalizeCategory(raw) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (!s) return "other";
  if (CATEGORY_ALIASES[s]) return CATEGORY_ALIASES[s];
  if (s.includes("布局") || s.includes("layout")) return "layout";
  if (s.includes("交互") || s.includes("互动") || s.includes("interact")) return "interaction";
  if (s.includes("可访问") || s.includes("无障碍") || s.includes("a11y") || s.includes("access")) return "accessibility";
  if (s.includes("资产") || s.includes("资源") || s.includes("asset") || s.includes("引用")) return "asset";
  if (s.includes("可玩性") || s.includes("玩法") || s.includes("playab")) return "gameplay";
  if (s.includes("操作") || s.includes("触控") || s.includes("键鼠") || s.includes("control")) return "controls";
  if (s.includes("适配") || s.includes("分辨率") || s.includes("resolution") || s.includes("adapt")) return "adapt";
  if (s.includes("性能") || s.includes("帧率") || s.includes("加载") || s.includes("perf") || s.includes("fps")) return "performance";
  if (s.includes("渲染") || s.includes("画质") || s.includes("光照") || s.includes("render")) return "render";
  if (s.includes("前摇") || s.includes("hitstop") || s.includes("命中帧") || s.includes("技能机制")) return "skill";
  if (s.includes("动作") || s.includes("精灵") || s.includes("骨骼") || s.includes("骨架") || s.includes("劈砍") || s.includes("技能") || s.includes("animation") || s.includes("sprite") || s.includes("skeleton")) return "animation";
  if (s.includes("存档") || s.includes("重开") || s.includes("save") || s.includes("restart")) return "save";
  return "other";
}

export function categoryExpected(category) {
  const key = normalizeCategory(category);
  return CHECKLIST_CATEGORIES[key]?.expected || CHECKLIST_CATEGORIES.other.expected;
}

export function normalizeChecklistStatus(raw, checked) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (["fail", "failed", "failure", "error", "blocked", "未通过", "不通过", "失败", "未达标"].includes(s)) return "fail";
  if (["pass", "passed", "ok", "done", "success", "通过", "已通过", "已完成"].includes(s)) return "pass";
  if (checked === true) return "pass";
  return "pending";
}

export function statusLabel(status) {
  const key = normalizeChecklistStatus(status);
  return CHECKLIST_STATUS_LABELS[key] || CHECKLIST_STATUS_LABELS.pending;
}

export function normalizeArtifactPath(raw) {
  let s = String(raw ?? "").trim().replace(/\\/g, "/");
  if (!s) return "";
  if (s.startsWith("file:")) return "";
  if (s.split("/").some((seg) => seg === "..")) return "";
  s = s.replace(/^\.\//, "");
  if (s.startsWith("/")) {
    const proto = s.lastIndexOf("/prototype/");
    if (proto >= 0) return s.slice(proto + 1);
    const forge = s.indexOf("/.forge/");
    if (forge >= 0) return s.slice(forge + 1);
    return "";
  }
  return s.replace(/^\/+/, "");
}

export function artifactKindFromPath(raw) {
  const rel = normalizeArtifactPath(raw);
  if (!rel) return "file";
  const lower = rel.toLowerCase();
  if (lower.startsWith("prototype/")) return "prototype";
  if (lower.startsWith(".forge/ui/designs/")) return "ui";
  if (/\.(png|jpe?g|webp|gif)$/i.test(lower)) return "screenshot";
  return "file";
}

export function artifactKindLabel(kind) {
  const k = String(kind || "").toLowerCase();
  if (k === "prototype") return "原型";
  if (k === "ui") return "UI 设计稿";
  if (k === "screenshot") return "截图";
  return "产物";
}

/** 稳定 id（FNV-1a u64 截断）：同内容重跑后勾选状态不丢失。 */
export function makeChecklistId(item, index = 0) {
  const raw = [
    normalizeCategory(item?.category),
    String(item?.title || ""),
    String(item?.expected || ""),
    String(Number(index) || 0),
  ].join("|");
  let hash = 1469598103934665603n;
  const bytes = new TextEncoder().encode(raw);
  for (const b of bytes) {
    hash ^= BigInt(b);
    hash = (hash * 1099511628211n) & 0xffffffffffffffffn;
  }
  return `cl-${hash.toString(16)}`;
}

function normalizedArtifacts(list) {
  const arr = Array.isArray(list) ? list : [];
  return arr
    .map((a) => {
      if (typeof a === "string") {
        const path = normalizeArtifactPath(a);
        return { path, kind: artifactKindFromPath(path), exists: true };
      }
      const path = normalizeArtifactPath(a?.path ?? a?.artifact ?? "");
      if (!path) return null;
      return {
        ...a,
        path,
        kind: String(a?.kind || artifactKindFromPath(path)),
        exists: a?.exists !== undefined ? !!a.exists : true,
      };
    })
    .filter(Boolean);
}

function defaultArtifactFor(category, artifacts) {
  const list = normalizedArtifacts(artifacts);
  const byKind = (kind) => list.find((a) => a.kind === kind);
  const byPath = (fn) => list.find((a) => fn(a.path));
  if (category === "layout") {
    return byKind("prototype") || byKind("ui") || byPath((p) => p.endsWith(".html")) || byKind("screenshot") || list[0] || null;
  }
  if (category === "interaction" || category === "gameplay" || category === "controls" || category === "performance" || category === "render" || category === "animation" || category === "skill" || category === "save") {
    return byKind("prototype") || byKind("ui") || byPath((p) => p.endsWith(".html")) || list[0] || null;
  }
  if (category === "accessibility" || category === "adapt") {
    return byKind("ui") || byKind("prototype") || byPath((p) => p.endsWith(".html")) || list[0] || null;
  }
  if (category === "asset") {
    return byKind("prototype") || byKind("ui") || byKind("screenshot") || list[0] || null;
  }
  return byKind("prototype") || byKind("ui") || list[0] || null;
}

function artifactExistsIn(list, path) {
  if (!path) return false;
  const entry = normalizedArtifacts(list).find((a) => a.path === path);
  if (!entry) return false;
  return entry.exists !== false;
}

/**
 * 归一单条验收项：保留原文；补齐分类文案 / 期望兜底 / 稳定 id / 关联产物与截图。
 * opts: { artifacts?: Array<{path,kind,exists}|string>, source?: string }
 */
export function normalizeChecklistItem(raw, index = 0, opts = {}) {
  const src = raw && typeof raw === "object" ? raw : {};
  const category = normalizeCategory(src.category ?? src.type ?? src.kind ?? opts.category);
  const title = clipText(
    pickText(src.title, src.name, src.label, src.item, src.summary) || `${categoryLabel(category)}检查`,
    240
  );
  const expected = clipText(
    pickText(src.expected, src.criteria, src.requirement, src.acceptance, src.expectation, src.standard) || categoryExpected(category),
    600
  );
  const note = clipText(pickText(src.actual, src.detail, src.note, src.description, src.message, src.finding), 600);
  const rawStatus = pickText(src.status, src.result, src.state, "");
  let status = normalizeChecklistStatus(rawStatus, typeof src.checked === "boolean" ? src.checked : undefined);
  if (src.passed === false) status = "fail";
  else if (src.passed === true) status = "pass";
  else if (rawStatus === "" && typeof src.checked === "boolean") status = src.checked ? "pass" : "pending";
  let checked = status === "pass";
  if (src.checked === false && status === "pass" && src.passed !== true) {
    status = "pending";
    checked = false;
  }
  if (status === "fail") checked = false;

  let artifact = normalizeArtifactPath(
    pickText(src.artifact, src.target, src.file, src.path, src.artifactPath)
  );
  let screenshot = normalizeArtifactPath(
    pickText(src.screenshot, src.screenshotPath, src.image, src.evidence, src.preview)
  );
  if (artifact && artifactKindFromPath(artifact) === "screenshot" && !screenshot) {
    screenshot = artifact;
    artifact = "";
  }
  const primaryEvidence = pickText(src.evidence, src.image, src.preview);
  if (!screenshot && primaryEvidence) {
    const p = normalizeArtifactPath(primaryEvidence);
    if (p && artifactKindFromPath(p) === "screenshot") screenshot = p;
  }
  const artifacts = Array.isArray(opts.artifacts) ? opts.artifacts : [];
  if (!artifact && !screenshot) {
    const def = defaultArtifactFor(category, artifacts);
    if (def) {
      if (category === "asset" && def.kind === "screenshot") screenshot = def.path;
      else artifact = def.path;
    }
  }
  if (!artifact && !screenshot) {
    const def = defaultArtifactFor(category, artifacts);
    if (def) artifact = def.path;
  }
  const artifactKind = String(
    src.artifactKind
      || (artifact ? artifactKindFromPath(artifact) : screenshot ? "screenshot" : "file")
  );
  const artifactExists =
    artifact && typeof src.artifactExists === "boolean"
      ? src.artifactExists
      : artifactExistsIn(artifacts, artifact);
  const screenshotExists =
    screenshot && typeof src.screenshotExists === "boolean"
      ? src.screenshotExists
      : artifactExistsIn(artifacts, screenshot);
  const id = pickText(src.id) || makeChecklistId({ category, title, expected }, index);
  return {
    id,
    title,
    category,
    categoryLabel: categoryLabel(category),
    expected,
    status,
    checked,
    artifact,
    artifactKind,
    artifactExists: !!artifactExists,
    screenshot,
    screenshotExists: !!screenshotExists,
    note,
    source: pickText(src.source, opts.source),
  };
}

export function normalizeChecklistItems(list, opts = {}) {
  const arr = Array.isArray(list) ? list : [];
  const seen = new Set();
  return arr.map((raw, index) => {
    const item = normalizeChecklistItem(raw, index, opts);
    let id = item.id;
    if (seen.has(id)) {
      id = `${id}-${index}`;
      item.id = id;
    }
    seen.add(id);
    return item;
  });
}

/** 合并重新生成的清单与旧清单：同 id 保留旧勾选 / 通过 / 未通过状态与备注。 */
export function mergeChecklistItems(incoming, existing) {
  const oldList = normalizeChecklistItems(existing);
  const oldById = new Map(oldList.map((it) => [it.id, it]));
  return normalizeChecklistItems(incoming).map((item) => {
    const old = oldById.get(item.id) || oldList.find((o) => o.title === item.title && o.category === item.category);
    if (!old) return item;
    const oldStatus = normalizeChecklistStatus(old.status, old.checked);
    const incomingExplicit = item.status === "pass" || item.status === "fail";
    const status = incomingExplicit ? item.status : oldStatus !== "pending" ? oldStatus : item.status;
    return {
      ...item,
      id: old.id || item.id,
      status,
      checked: status === "pass",
      note: item.note || old.note || "",
      artifact: item.artifact || old.artifact || "",
      artifactKind: item.artifact ? item.artifactKind : old.artifactKind || item.artifactKind,
      artifactExists: item.artifact ? item.artifactExists : !!old.artifactExists,
      screenshot: item.screenshot || old.screenshot || "",
      screenshotExists: item.screenshot ? item.screenshotExists : !!old.screenshotExists,
      source: item.source || old.source || "",
    };
  });
}

function candidateChecklistItems(value) {
  if (!value) return null;
  if (Array.isArray(value)) {
    if (!value.length) return null;
    if (value.every((v) => v && typeof v === "object" && !Array.isArray(v))) return value;
    return null;
  }
  if (typeof value !== "object") return null;
  for (const key of ["acceptanceChecklist", "acceptance_checklist", "checklist", "acceptance", "acceptanceItems", "items", "criteria", "todos"]) {
    const v = value[key];
    if (Array.isArray(v) && v.length && v.every((x) => x && typeof x === "object" && !Array.isArray(x))) {
      return v;
    }
    if (v && typeof v === "object" && Array.isArray(v.items) && v.items.length) {
      return v.items;
    }
  }
  return null;
}

function safeJsonParse(text) {
  try {
    return { ok: true, value: JSON.parse(text) };
  } catch (e) {
    return { ok: false, error: e?.message || "JSON 格式错误" };
  }
}

function findBalancedEnd(src, start) {
  const open = src[start];
  const close = open === "{" ? "}" : open === "[" ? "]" : "";
  if (!close) return -1;
  let depth = 0;
  let inStr = false;
  let esc = false;
  for (let i = start; i < src.length; i++) {
    const ch = src[i];
    if (inStr) {
      if (esc) { esc = false; continue; }
      if (ch === "\\") { esc = true; continue; }
      if (ch === '"') inStr = false;
      continue;
    }
    if (ch === '"') { inStr = true; continue; }
    if (ch === open) depth += 1;
    else if (ch === close) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function looksLikeChecklistText(text) {
  return /acceptanceChecklist|acceptance_checklist|checklist|acceptanceItems|验收清单|"items"|"criteria"|"category"/i.test(String(text || ""));
}

/**
 * 解析对话文本中的结构化验收清单 JSON。
 * 返回 { found, items, parseError }；parseError 非空表示发现了疑似验收清单 JSON 但解析失败，
 * 调用方应回退到默认检查项并把错误提示给用户。普通对话里的代码块 / 大括号不会触发回退。
 */
export function parseChecklistJsonFromText(text) {
  const raw = String(text ?? "").trim();
  if (!raw) return { found: false, items: [], parseError: "" };
  let parseError = "";
  const tryCandidate = (snippet, recordError = false) => {
    const s = String(snippet ?? "").trim();
    if (!s) return null;
    const res = safeJsonParse(s);
    if (!res.ok) {
      if (recordError && !parseError) parseError = res.error;
      return null;
    }
    return candidateChecklistItems(res.value);
  };

  if ((raw.startsWith("{") || raw.startsWith("[")) && looksLikeChecklistText(raw)) {
    const direct = tryCandidate(raw, true);
    if (direct) return { found: true, items: direct, parseError: "" };
  }

  const fenceRe = /```([a-zA-Z0-9_-]*)\s*\n?([\s\S]*?)```/g;
  let match;
  let sawChecklistFence = false;
  while ((match = fenceRe.exec(raw))) {
    const lang = String(match[1] || "").toLowerCase();
    const body = String(match[2] || "");
    const looksJson = lang === "json" || lang === "";
    if (!looksJson || !looksLikeChecklistText(body)) continue;
    sawChecklistFence = true;
    const items = tryCandidate(body, true);
    if (items) return { found: true, items, parseError: "" };
  }

  const maxCandidates = 60;
  let tried = 0;
  for (let i = 0; i < raw.length && tried < maxCandidates; i++) {
    const ch = raw[i];
    if (ch !== "{" && ch !== "[") continue;
    const end = findBalancedEnd(raw, i);
    if (end < 0) continue;
    const slice = raw.slice(i, end + 1);
    if (!looksLikeChecklistText(slice)) {
      i = end;
      continue;
    }
    tried += 1;
    const items = tryCandidate(slice, true);
    if (items) return { found: true, items, parseError: "" };
    i = end;
  }
  if (!parseError && sawChecklistFence) {
    parseError = "代码块里没有可识别的验收清单 JSON（需要包含 items 数组）";
  }
  return { found: false, items: [], parseError };
}

/** 按产物生成默认检查项：布局 / 交互 / 可访问性 / 资产引用；小游戏额外追加可玩性 / 操作 / 适配 / 性能 / 渲染与画质 / 动作与技能 / 技能机制 / 存档 8 项。 */
export function fallbackChecklistItems(opts = {}) {
  const artifacts = normalizedArtifacts(opts.artifacts);
  const find = (pred) => artifacts.find(pred) || null;
  const proto = find((a) => a.kind === "prototype") || find((a) => a.path.startsWith("prototype/")) || find((a) => a.path.endsWith(".html"));
  const ui = find((a) => a.kind === "ui") || find((a) => a.path.startsWith(".forge/ui/designs/"));
  const shot = find((a) => a.kind === "screenshot") || find((a) => /\.(png|jpe?g|webp|gif)$/i.test(a.path));
  const htmlArtifact = proto || ui;
  const isMinigame = opts.kind === "minigame" || opts.isMinigame === true || opts.game === true;
  const items = [
    {
      category: "layout",
      title: "布局与原型 / UI 设计稿一致",
      expected: CHECKLIST_CATEGORIES.layout.expected,
      artifact: htmlArtifact?.path || "",
      screenshot: shot?.path || "",
    },
    {
      category: "interaction",
      title: "主要交互路径可点击且状态正确",
      expected: CHECKLIST_CATEGORIES.interaction.expected,
      artifact: htmlArtifact?.path || "",
      screenshot: shot?.path || "",
    },
    {
      category: "accessibility",
      title: "语义标签、对比度与键盘可达性",
      expected: CHECKLIST_CATEGORIES.accessibility.expected,
      artifact: (ui || proto)?.path || "",
      screenshot: shot?.path || "",
    },
    {
      category: "asset",
      title: "图片 / 图标 / 字体等资产引用完整",
      expected: CHECKLIST_CATEGORIES.asset.expected,
      artifact: htmlArtifact?.path || "",
      screenshot: shot?.path || "",
    },
  ];
  if (isMinigame) {
    for (const def of MINIGAME_CHECKLIST_DEFS) {
      items.push({
        category: def.category,
        title: def.title,
        expected: def.expected,
        artifact: (def.category === "adapt" ? (ui || proto) : proto)?.path || htmlArtifact?.path || "",
        screenshot: shot?.path || "",
      });
    }
  }
  const textHint = pickText(opts.userText, opts.lastText);
  return normalizeChecklistItems(
    items.map((it, index) => ({
      ...it,
      id: makeChecklistId({ category: it.category, title: it.title, expected: it.expected }, index),
      status: "pending",
      checked: false,
      note: textHint ? clipText(`来自对话：${textHint.split("\n")[0]}`, 160) : "",
      source: "fallback",
    })),
    { artifacts, source: "fallback" }
  );
}

/**
 * 从对话文本提取验收清单：结构化 JSON 优先；解析失败 / 没有 JSON 时回退默认检查项。
 * 返回值 source 为 "claude-json" 或 "fallback"。
 */
export function extractChecklistFromText(text, opts = {}) {
  const parsed = parseChecklistJsonFromText(text);
  if (parsed.found && parsed.items.length) {
    const items = normalizeChecklistItems(parsed.items, {
      artifacts: opts.artifacts,
      source: "claude-json",
    });
    return { found: true, source: "claude-json", items, parseError: "" };
  }
  const fallback = fallbackChecklistItems({
    artifacts: opts.artifacts,
    userText: opts.userText,
    lastText: text,
    kind: opts.kind,
    isMinigame: opts.isMinigame,
    game: opts.game,
  });
  return {
    found: false,
    source: "fallback",
    items: fallback,
    parseError: parsed.parseError || "",
  };
}

export function buildChecklistSummary(items) {
  const list = Array.isArray(items) ? items : [];
  const total = list.length;
  let passed = 0;
  let failed = 0;
  for (const raw of list) {
    const status = normalizeChecklistStatus(raw?.status, raw?.checked);
    if (status === "pass") passed += 1;
    else if (status === "fail") failed += 1;
  }
  const pending = Math.max(0, total - passed - failed);
  const remaining = failed + pending;
  const allPassed = total > 0 && passed === total;
  const conclusion = total === 0
    ? "还没有验收项。对话结束后会自动生成；也可以点「从产物生成」按原型 / UI 文件生成默认检查项。"
    : failed > 0
      ? `还有 ${failed} 项未通过、${pending} 项待验收；请逐项修复，或把未通过项一键回填到对话继续修改。`
      : pending > 0
        ? `还有 ${pending} 项待验收；逐项勾选通过或标记未通过。`
        : `全部 ${total} 项已通过验收，可以继续交付。`;
  return { total, passed, failed, pending, remaining, allPassed, conclusion };
}

export function filterChecklistItems(items, filter) {
  const list = normalizeChecklistItems(items);
  const f = String(filter || "all");
  if (f === "all") return list;
  if (f === "pass" || f === "fail" || f === "pending") {
    return list.filter((it) => normalizeChecklistStatus(it.status, it.checked) === f);
  }
  return list.filter((it) => it.category === normalizeCategory(f));
}

/** 生成「未通过项回填对话」提示词：只包含未通过 / 待验收项，强调本机处理。 */
export function buildBackfillPrompt(items, opts = {}) {
  const list = normalizeChecklistItems(items);
  const targets = list.filter((it) => normalizeChecklistStatus(it.status, it.checked) !== "pass");
  if (!targets.length) {
    throw new Error("当前没有未通过或待验收项，无需回填对话。");
  }
  const lines = [
    "【原型 / UI 验收清单 · 未通过项回填】",
    `项目：${String(opts.projectName || "当前项目")}`,
    `以下 ${targets.length} 项未通过或尚未验收，请下一轮只聚焦这些点修改并自检：`,
  ];
  targets.forEach((it, index) => {
    const status = normalizeChecklistStatus(it.status, it.checked);
    lines.push(`${index + 1}. [${categoryLabel(it.category)} · ${statusLabel(status)}] ${it.title}`);
    lines.push(`   期望：${it.expected || categoryExpected(it.category)}`);
    if (it.note) lines.push(`   当前说明：${it.note}`);
    if (it.artifact) {
      lines.push(`   关联产物：${it.artifact}${it.artifactExists === false ? "（产物文件当前不存在）" : ""}`);
    }
    if (it.screenshot) lines.push(`   截图：${it.screenshot}`);
  });
  lines.push(
    "",
    "要求：逐项修复后说明改动文件与自检结果；不要改动无关区域与用户文件；全程仅在本机处理，不上传任何内容。"
  );
  return lines.join("\n");
}
