// 零生图动画工具 · 纯逻辑模块（无顶层 import，可被 tests/zero-anim.test.js 直接执行）
// 覆盖：风格 / 材质 / 画幅 / 时长枚举、状态归一、时间格式化、自检判定（非空白 / 有运动 / 规格一致）、修复请求、导出摘要。

export const ZA_STYLES = [
  { id: "papercraft", label: "立体纸雕", desc: "3D 纸雕小世界 · 可互动探索", engine: "ForgePaper" },
  { id: "craft", label: "手作定格", desc: "8 种手工材质 · 定格动画", engine: "ForgeCraft" },
];

export const ZA_MATERIALS = [
  { id: "clay", label: "黏土" },
  { id: "paper", label: "纸艺" },
  { id: "tin", label: "铁皮玩具" },
  { id: "felt", label: "羊毛毡" },
  { id: "cardboard", label: "硬纸壳" },
  { id: "puppet", label: "木偶" },
  { id: "crochet", label: "钩织" },
  { id: "patchwork", label: "拼布" },
];

export const ZA_ASPECTS = [
  { id: "16:9", label: "横屏 16:9", width: 1280, height: 720 },
  { id: "9:16", label: "竖屏 9:16", width: 720, height: 1280 },
  { id: "1:1", label: "方屏 1:1", width: 960, height: 960 },
];

export const ZA_DURATIONS = [6, 8, 10, 12, 15];
export const ZA_FPS = [24, 30];

export const ZA_EXAMPLES = {
  papercraft: [
    "秋天的森林里，小狐狸沿着小路回家，路过木桥和亮灯的小屋，天色从白天变成夜晚",
    "雪夜的小村庄：小兔提着灯笼走过木桥，松树和小屋一块块从纸面翻起，天空飘着雪",
    "海边的小灯塔：小男孩沿着小路走向灯塔，帆船在河上漂浮，黄昏时小屋的灯一盏盏亮起",
  ],
  craft: [
    "黏土小企鹅在厨房煎太阳蛋，它开心地挥手、跳起来，最后蛋煎好了和小鸡一起庆祝",
    "羊毛毡小兔子在森林里种花，花朵一朵朵长出来，小熊跑来一起开心地蹦跳",
    "钩织小青蛙在舞台上报幕，星星和爱心亮起，它转了个圈、向观众挥手谢幕",
  ],
};

export function zaStyle(id) {
  return ZA_STYLES.find((s) => s.id === id) || ZA_STYLES[0];
}

export function zaMaterial(id) {
  return ZA_MATERIALS.find((m) => m.id === id) || ZA_MATERIALS[0];
}

export function zaAspect(id) {
  return ZA_ASPECTS.find((a) => a.id === id) || ZA_ASPECTS[0];
}

function num(v, fallback) {
  const n = Number(v);
  return Number.isFinite(n) ? n : fallback;
}

function str(v, fallback = "") {
  return typeof v === "string" ? v : v == null ? fallback : String(v);
}

export function normalizeWork(raw) {
  const w = raw && typeof raw === "object" ? raw : {};
  const style = ZA_STYLES.some((s) => s.id === w.style) ? w.style : "papercraft";
  const material = style !== "craft" ? "" : ZA_MATERIALS.some((m) => m.id === w.material) ? w.material : "clay";
  const aspect = ZA_ASPECTS.some((a) => a.id === w.aspect) ? w.aspect : "16:9";
  const dims = zaAspect(aspect);
  const exportsArr = Array.isArray(w.exports) ? w.exports.filter((e) => e && typeof e === "object") : [];
  const check = w.check && typeof w.check === "object"
    ? {
        ok: !!w.check.ok,
        issues: Array.isArray(w.check.issues) ? w.check.issues.map((s) => str(s)).filter(Boolean) : [],
        summary: str(w.check.summary),
        metrics: w.check.metrics && typeof w.check.metrics === "object" ? w.check.metrics : null,
        at: str(w.check.at),
      }
    : null;
  return {
    dir: str(w.dir),
    id: str(w.id),
    name: str(w.name, "未命名动画"),
    style,
    styleLabel: str(w.styleLabel) || zaStyle(style).label,
    material,
    materialLabel: material ? str(w.materialLabel) || zaMaterial(material).label : "",
    aspect,
    width: Math.round(num(w.width, dims.width)),
    height: Math.round(num(w.height, dims.height)),
    duration: num(w.duration, 10),
    fps: Math.round(num(w.fps, 24)),
    prompt: str(w.prompt),
    status: str(w.status, "empty"),
    createdAt: str(w.createdAt),
    updatedAt: str(w.updatedAt),
    lastReply: str(w.lastReply),
    check,
    exports: exportsArr,
    exportCount: Math.max(num(w.exportCount, exportsArr.length), exportsArr.length),
    lastExport: w.lastExport && typeof w.lastExport === "object" ? w.lastExport : exportsArr[exportsArr.length - 1] || null,
  };
}

export function normalizeZeroAnimState(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const ff = r.ffmpeg && typeof r.ffmpeg === "object" ? r.ffmpeg : {};
  const fp = r.ffprobe && typeof r.ffprobe === "object" ? r.ffprobe : {};
  const cl = r.claude && typeof r.claude === "object" ? r.claude : {};
  const works = Array.isArray(r.works) ? r.works.filter((w) => w && w.dir).map(normalizeWork) : [];
  return {
    workRoot: str(r.workRoot),
    engineVersion: str(r.engineVersion),
    ffmpeg: { available: !!ff.available, path: str(ff.path) },
    ffprobe: { available: !!fp.available },
    claude: { available: !!cl.available, path: str(cl.path) },
    works,
  };
}

/** 秒 → m:ss 或 m:ss.d */
export function formatZaTime(sec, precise = false) {
  const s = Math.max(0, num(sec, 0));
  const m = Math.floor(s / 60);
  const rest = s - m * 60;
  if (precise) {
    const whole = Math.floor(rest);
    const tenth = Math.floor((rest - whole) * 10);
    return `${m}:${String(whole).padStart(2, "0")}.${tenth}`;
  }
  return `${m}:${String(Math.round(rest)).padStart(2, "0")}`;
}

/** 自检阈值：空白判定与运动判定（与 SPEC 文档一致） */
export const ZA_PROBE = {
  minStd: 5,
  minColors: 6,
  minDiff: 0.8,
  minMovingPairs: 1,
  minSamples: 4,
};

/**
 * 分析运行时 probe 结果 → 自检判定。
 * probe: { ok, error, samples:[{t,std,colors,mean,diff}], width, height, duration, fps, errors }
 * expected: { width, height, duration, fps }
 * 返回 { ok, issues, summary, metrics }
 */
export function probeVerdict(probe, expected) {
  const exp = expected && typeof expected === "object" ? expected : {};
  const issues = [];
  if (!probe || typeof probe !== "object") {
    return {
      ok: false,
      issues: ["自检没有返回结果：预览可能还没有加载完成，请点「重新自检」。"],
      summary: "自检失败",
      metrics: null,
    };
  }
  if (!probe.ok) {
    const err = str(probe.error) || "场景脚本运行出错";
    return {
      ok: false,
      issues: [`场景脚本运行出错：${err}`],
      summary: "自检失败：脚本报错",
      metrics: { error: err },
    };
  }
  const samples = Array.isArray(probe.samples) ? probe.samples.filter((s) => s && typeof s === "object") : [];
  const n = samples.length;
  const metrics = {
    samples: n,
    width: Math.round(num(probe.width, 0)),
    height: Math.round(num(probe.height, 0)),
    duration: num(probe.duration, 0),
    fps: Math.round(num(probe.fps, 0)),
    minStd: 0,
    minColors: 0,
    maxDiff: 0,
    movingPairs: 0,
    blankFrames: 0,
  };
  if (probe.errors && Array.isArray(probe.errors) && probe.errors.length) {
    issues.push(`运行时报错：${str(probe.errors[0]).slice(0, 200)}`);
  }
  if (n < ZA_PROBE.minSamples) {
    issues.push(`自检采样不足（只拿到 ${n} 帧，至少需要 ${ZA_PROBE.minSamples} 帧）：请重新自检或让 Claude 修复。`);
  }
  // 空白检查
  let blank = 0, minStd = Infinity, minColors = Infinity;
  for (const s of samples) {
    const std = num(s.std, 0);
    const colors = Math.round(num(s.colors, 0));
    if (std < minStd) minStd = std;
    if (colors < minColors) minColors = colors;
    if (std < ZA_PROBE.minStd || colors < ZA_PROBE.minColors) blank += 1;
  }
  metrics.minStd = Number.isFinite(minStd) ? Math.round(minStd * 100) / 100 : 0;
  metrics.minColors = Number.isFinite(minColors) ? Math.round(minColors) : 0;
  metrics.blankFrames = blank;
  if (n && blank > 0) {
    issues.push(`画面接近空白（${blank}/${n} 帧自检采样几乎是纯色）：必须画出完整场景，不能把空白当成功。`);
  }
  // 运动检查
  const diffs = [];
  for (let i = 1; i < samples.length; i += 1) diffs.push(num(samples[i].diff, 0));
  const maxDiff = diffs.length ? Math.max(...diffs) : 0;
  const movingPairs = diffs.filter((d) => d >= ZA_PROBE.minDiff).length;
  metrics.maxDiff = Math.round(maxDiff * 100) / 100;
  metrics.movingPairs = movingPairs;
  if (n >= 2 && (maxDiff < ZA_PROBE.minDiff || movingPairs < ZA_PROBE.minMovingPairs)) {
    issues.push(
      `画面几乎静止（${n} 次采样的最大帧差只有 ${maxDiff.toFixed(2)}，需要 ≥ ${ZA_PROBE.minDiff}）：动画必须有可见的运动变化（角色动作 / 镜头跟随 / 昼夜变化）。`
    );
  }
  // 规格检查
  const ew = Math.round(num(exp.width, metrics.width));
  const eh = Math.round(num(exp.height, metrics.height));
  const ed = num(exp.duration, metrics.duration);
  const ef = Math.round(num(exp.fps, metrics.fps));
  if (metrics.width && metrics.height && (metrics.width !== ew || metrics.height !== eh)) {
    issues.push(`画面尺寸与设置不一致：设置 ${ew}×${eh}，scene.js 实际 ${metrics.width}×${metrics.height}（width / height 必须与作品规格一致）。`);
  }
  if (metrics.duration && Math.abs(metrics.duration - ed) > 0.05) {
    issues.push(`时长与设置不一致：设置 ${ed}s，scene.js 实际 ${metrics.duration}s（duration 必须与作品规格一致）。`);
  }
  if (metrics.fps && ef && metrics.fps !== ef) {
    issues.push(`帧率与设置不一致：设置 ${ef}fps，scene.js 实际 ${metrics.fps}fps（fps 必须与作品规格一致）。`);
  }
  const ok = issues.length === 0;
  const summary = ok
    ? `画面非空白 · 有运动变化（最大帧差 ${maxDiff.toFixed(1)}）· ${metrics.width}×${metrics.height} · ${metrics.duration}s · ${metrics.fps}fps`
    : `自检未通过（${issues.length} 项）`;
  return { ok, issues, summary, metrics };
}

/** 把自检失败项整理成自动修复请求（发给 Claude 的 mode=repair） */
export function buildRepairRequest(verdict, round = 1, maxRounds = 2) {
  const issues = Array.isArray(verdict?.issues) ? verdict.issues : [];
  const lines = issues.map((s) => `- ${s}`);
  return [
    `自检未通过（自动修复第 ${round}/${maxRounds} 轮），请修复 scene.js，让画面重新可渲染、非空白、有运动且规格一致：`,
    ...(lines.length ? lines : ["- 自检未返回具体原因，请检查 scene.js 是否能正常渲染并产生运动"]),
    "修复后请运行 node --check scene.js 确认语法正确。",
  ].join("\n");
}

export function formatBytes(n) {
  const b = Math.max(0, num(n, 0));
  if (b >= 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(2)} MB`;
  if (b >= 1024) return `${(b / 1024).toFixed(1)} KB`;
  return `${Math.round(b)} B`;
}

export function exportSummaryText(result) {
  if (!result || typeof result !== "object") return "";
  if (result.ok === false && !result.path) {
    return str(result.message) || "导出失败";
  }
  const name = str(result.file) || str(result.path).split(/[\\/]/).pop() || "动画.mp4";
  const parts = [name, formatBytes(result.sizeBytes)];
  if (num(result.durationSec, 0) > 0) parts.push(`${Number(result.durationSec).toFixed(1)}s`);
  if (result.width && result.height) parts.push(`${result.width}×${result.height}`);
  return parts.join(" · ");
}

export function workStatusLabel(work) {
  const w = work || {};
  if (w.check) {
    if (w.check.ok) return "自检通过";
    return "自检未通过";
  }
  if (w.status === "exported") return "已导出";
  if (w.status === "generated" || w.status === "checked") return "待自检";
  return "未生成";
}

export function workStatusKind(work) {
  const label = workStatusLabel(work);
  if (label === "自检通过") return "ok";
  if (label === "自检未通过") return "error";
  if (label === "已导出") return "ok";
  if (label === "待自检") return "warn";
  return "";
}

export function workSpecLine(work) {
  const w = normalizeWork(work);
  const bits = [w.styleLabel];
  if (w.style === "craft" && w.materialLabel) bits.push(w.materialLabel);
  bits.push(w.aspect, `${w.width}×${w.height}`, `${w.duration}s`, `${w.fps}fps`);
  return bits.join(" · ");
}

export function exportJobId(nowMs = Date.now(), rand = Math.random) {
  const r = Math.floor(Math.abs(Number(rand()) || 0) * 0xffffff).toString(36).padStart(4, "0");
  return `za-${Math.floor(Number(nowMs) || 0).toString(36)}-${r}`;
}
