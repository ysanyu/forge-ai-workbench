// 小游戏美术资产库 + 「风格 → 资产 → 确认 → UI」流程纯逻辑模块（无顶层 import，供 main.js / 单测共用）。
// 与 src-tauri/src/game_asset_library.rs 的字段口径保持一致。

export const ASSET_CATEGORIES = [
  { id: "character", label: "角色", icon: "user" },
  { id: "scene", label: "场景", icon: "image" },
  { id: "prop", label: "道具", icon: "tag" },
  { id: "ui", label: "界面", icon: "layout-template" },
  { id: "animation", label: "动画", icon: "play" },
  { id: "audio", label: "音效", icon: "play" },
];

export const ANIM_TYPES = [
  { id: "spritesheet", label: "精灵图（逐帧）" },
  { id: "skeleton", label: "骨骼（骨架动画）" },
  { id: "effect", label: "特效序列" },
  { id: "video", label: "视频（全过程）" },
];

export function normalizeAnimType(raw) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (["spritesheet", "sprite", "sheet", "frames", "精灵图", "逐帧", "帧动画"].includes(s)) return "spritesheet";
  if (["skeleton", "bone", "bones", "spine", "骨骼", "骨架", "骨骼动画"].includes(s)) return "skeleton";
  if (["effect", "vfx", "fx", "特效"].includes(s)) return "effect";
  if (["video", "mp4", "webm", "movie", "clip", "视频", "视频演示", "全过程"].includes(s)) return "video";
  return "";
}

/** 视频类资产扩展名。 */
export const VIDEO_EXTS = ["mp4", "webm", "mov", "m4v"];
export function isVideoPath(raw) {
  const s = String(raw ?? "").trim().toLowerCase().split(/[?#]/)[0];
  const ext = s.includes(".") ? s.slice(s.lastIndexOf(".") + 1) : "";
  return VIDEO_EXTS.includes(ext);
}

export function animTypeLabel(raw) {
  const id = normalizeAnimType(raw);
  return (ANIM_TYPES.find((t) => t.id === id) || { label: "未标注" }).label;
}

export const ASSET_SOURCES = [
  { id: "generated", label: "AI 生成" },
  { id: "imported", label: "本机导入" },
  { id: "manual", label: "手动登记" },
];

export function normalizeAssetCategory(raw) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (["character", "char", "actor", "hero", "角色", "人物", "主角", "敌人"].includes(s)) return "character";
  if (["scene", "background", "bg", "map", "level", "场景", "背景", "关卡"].includes(s)) return "scene";
  if (["ui", "hud", "interface", "icon", "界面", "图标", "hud界面"].includes(s)) return "ui";
  if (["animation", "anim", "motion", "action", "sprite", "spritesheet", "skeleton", "vfx", "动画", "动作", "动作帧", "骨骼", "精灵图", "特效"].includes(s)) return "animation";
  if (["audio", "sfx", "sound", "music", "bgm", "音效", "音乐", "声音"].includes(s)) return "audio";
  if (["prop", "item", "object", "道具", "物件", "收集物"].includes(s)) return "prop";
  return "prop";
}

export function assetCategoryLabel(raw) {
  const id = normalizeAssetCategory(raw);
  return (ASSET_CATEGORIES.find((c) => c.id === id) || ASSET_CATEGORIES[2]).label;
}

export function normalizeAssetSource(raw) {
  const s = String(raw ?? "").trim().toLowerCase();
  if (["generated", "ai", "生成", "ai生成"].includes(s)) return "generated";
  if (["imported", "import", "导入", "本机导入"].includes(s)) return "imported";
  return "manual";
}

export function assetSourceLabel(raw) {
  const id = normalizeAssetSource(raw);
  return (ASSET_SOURCES.find((s) => s.id === id) || ASSET_SOURCES[2]).label;
}

export function normalizeAssetTokens(raw) {
  const t = raw && typeof raw === "object" ? raw : {};
  const nums = (v) => (Array.isArray(v) ? v.map(Number).filter((n) => Number.isFinite(n)) : []);
  return {
    primary: String(t.primary ?? ""),
    background: String(t.background ?? ""),
    surface: String(t.surface ?? ""),
    text: String(t.text ?? ""),
    muted: String(t.muted ?? ""),
    border: String(t.border ?? ""),
    success: String(t.success ?? ""),
    warning: String(t.warning ?? ""),
    danger: String(t.danger ?? ""),
    fontFamily: String(t.fontFamily ?? ""),
    sizesPx: nums(t.sizesPx),
    spacingPx: nums(t.spacingPx),
    radiusPx: nums(t.radiusPx),
  };
}

export function normalizeAssetStyle(raw) {
  const r = raw && typeof raw === "object" ? raw : null;
  if (!r || !String(r.presetId ?? "").trim()) return null;
  return {
    presetId: String(r.presetId ?? "").trim(),
    presetName: String(r.presetName ?? r.presetId ?? "").trim(),
    prompt: String(r.prompt ?? ""),
    tokens: normalizeAssetTokens(r.tokens),
    updatedAt: String(r.updatedAt ?? ""),
  };
}

export function normalizeLibraryAsset(raw, index = 0) {
  const r = raw && typeof raw === "object" ? raw : {};
  const category = normalizeAssetCategory(r.category);
  const source = normalizeAssetSource(r.source);
  return {
    key: String(r.id || `asset-${index}`),
    id: String(r.id ?? ""),
    category,
    categoryLabel: String(r.categoryLabel || assetCategoryLabel(category)),
    name: String(r.name ?? ""),
    source,
    sourceLabel: String(r.sourceLabel || assetSourceLabel(source)),
    usage: String(r.usage ?? ""),
    linkedTo: String(r.linkedTo ?? ""),
    file: String(r.file ?? ""),
    preview: String(r.preview ?? ""),
    presetId: String(r.presetId ?? ""),
    note: String(r.note ?? ""),
    animType: normalizeAnimType(r.animType),
    animTypeLabel: animTypeLabel(r.animType),
    actions: String(r.actions ?? ""),
    motionRef: String(r.motionRef ?? ""),
    cutout: String(r.cutout ?? ""),
    identityRef: String(r.identityRef ?? ""),
    identityScore: Math.max(0, Math.min(1, Number(r.identityScore) || 0)),
    identityHeadScore: Math.max(0, Math.min(1, Number(r.identityHeadScore) || 0)),
    identityJudge: String(r.identityJudge ?? ""),
    actionJudge: String(r.actionJudge ?? ""),
    video: String(r.video ?? ""),
    videoExists: !!r.videoExists,
    videoTooLarge: !!r.videoTooLarge,
    videoDataUrl: String(r.videoDataUrl ?? ""),
    videoUrl: String(r.videoUrl ?? ""),
    demo: String(r.demo ?? ""),
    demoExists: !!r.demoExists,
    demoDataUrl: String(r.demoDataUrl ?? ""),
    demoFrames: Math.max(0, Number(r.demoFrames) || 0),
    demoFps: Math.max(0, Number(r.demoFps) || 0),
    demoRows: Math.max(0, Number(r.demoRows) || 0),
    demoCols: Math.max(0, Number(r.demoCols) || 0),
    visualIssues: (Array.isArray(r.visualIssues) ? r.visualIssues : []).map((s) => String(s)),
    visualBlocking: r.visualBlocking === true,
    confirmed: !!r.confirmed,
    stale: !!r.stale,
    createdAt: String(r.createdAt ?? ""),
    updatedAt: String(r.updatedAt ?? ""),
    absPath: String(r.absPath ?? ""),
    exists: r.exists !== false,
    sizeBytes: Math.max(0, Number(r.sizeBytes) || 0),
    previewDataUrl: String(r.previewDataUrl ?? ""),
    isVideo: r.isVideo === true || isVideoPath(r.file),
    tooLarge: !!r.tooLarge,
  };
}

export function normalizeAssetFlowStep(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  return {
    id: String(r.id ?? ""),
    label: String(r.label ?? ""),
    hint: String(r.hint ?? ""),
    done: !!r.done,
  };
}

export function normalizeAssetFlow(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const steps = (Array.isArray(r.steps) ? r.steps : []).map(normalizeAssetFlowStep).filter((s) => s.id);
  const styleDone = r.styleDone === true;
  const assetsDone = r.assetsDone === true;
  const confirmedDone = r.confirmedDone === true;
  const uiDone = r.uiDone === true;
  const uiAvailable = typeof r.uiAvailable === "boolean" ? r.uiAvailable : styleDone && confirmedDone;
  return {
    steps,
    styleDone,
    assetsDone,
    confirmedDone,
    uiDone,
    uiAvailable,
    staleCount: Math.max(0, Number(r.staleCount) || 0),
    unconfirmedCount: Math.max(0, Number(r.unconfirmedCount) || 0),
    nextStep: String(r.nextStep ?? ""),
    nextLabel: String(r.nextLabel ?? ""),
    percent: Math.max(0, Math.min(100, Math.round(Number(r.percent) || 0))),
    conclusion: String(r.conclusion ?? ""),
    gateMessage: String(r.gateMessage ?? ""),
  };
}

function computeFlowFallback(state) {
  const styleDone = !!state.style;
  const assets = state.assets || [];
  const staleCount = assets.filter((a) => a.stale).length;
  const unconfirmed = assets.filter((a) => !a.confirmed).length;
  const assetsGenerated = assets.length > 0;
  const assetsDone = assetsGenerated && staleCount === 0;
  const confirmedDone = assetsDone && unconfirmed === 0;
  const uiAvailable = styleDone && confirmedDone;
  return { styleDone, assetsGenerated, assetsDone, confirmedDone, uiDone: false, uiAvailable, staleCount, unconfirmed };
}

export function normalizeAssetLibraryState(raw) {
  const r = raw && typeof raw === "object" ? raw : {};
  const style = normalizeAssetStyle(r.style);
  const assets = (Array.isArray(r.assets) ? r.assets : []).map(normalizeLibraryAsset);
  const hasFlow = r.flow && typeof r.flow === "object" && Array.isArray(r.flow.steps) && r.flow.steps.length;
  let flow = hasFlow ? normalizeAssetFlow(r.flow) : null;
  if (!flow) {
    const f = computeFlowFallback({ style, assets });
    const steps = [
      { id: "style", label: "风格预设", hint: "", done: f.styleDone },
      { id: "assets", label: "生成资产", hint: "", done: f.assetsDone },
      { id: "confirm", label: "确认资产", hint: "", done: f.confirmedDone },
      { id: "ui", label: "生成 UI", hint: "", done: f.uiDone },
    ];
    const next = steps.find((s) => !s.done) || null;
    flow = normalizeAssetFlow({
      steps,
      styleDone: f.styleDone,
      assetsDone: f.assetsDone,
      confirmedDone: f.confirmedDone,
      uiDone: f.uiDone,
      uiAvailable: f.uiAvailable,
      staleCount: f.staleCount,
      unconfirmedCount: f.unconfirmed,
      nextStep: next ? next.id : "",
      nextLabel: next ? next.label : "",
      percent: Math.round((steps.filter((s) => s.done).length / steps.length) * 100),
      conclusion: "",
      gateMessage: f.uiAvailable ? "资产已全部确认，可以生成 UI 设计稿。" : "请先选择风格 → 生成资产 → 确认资产，再生成 UI 设计稿。",
    });
  }
  const total = typeof r.total === "number" ? r.total : assets.length;
  const confirmed =
    typeof r.confirmed === "number" ? r.confirmed : assets.filter((a) => a.confirmed && !a.stale).length;
  const stale = typeof r.stale === "number" ? r.stale : assets.filter((a) => a.stale).length;
  const unconfirmed =
    typeof r.unconfirmed === "number" ? r.unconfirmed : assets.filter((a) => !a.confirmed).length;
  return {
    project: String(r.project ?? ""),
    path: String(r.path ?? ".forge/game-asset-library.json"),
    previewDir: String(r.previewDir ?? ".forge/game-asset-previews"),
    style,
    styleName: String(r.styleName || style?.presetName || ""),
    assets,
    total,
    confirmed,
    stale,
    unconfirmed,
    flow,
    plan: normalizeAssetPlan(r.plan),
    assetPrompt: String(r.assetPrompt ?? ""),
    uiPrompt: String(r.uiPrompt ?? ""),
    uiIssues: (Array.isArray(r.uiIssues) ? r.uiIssues : []).map((s) => String(s)),
    actionIssues: (Array.isArray(r.actionIssues) ? r.actionIssues : []).map((s) => String(s)),
    visualIssues: (Array.isArray(r.visualIssues) ? r.visualIssues : []).map((s) => String(s)),
    updatedAt: String(r.updatedAt ?? ""),
    localOnly: r.localOnly !== false,
  };
}

/** 资产规划（归类的生成前清单）：AI / 模板兜底 / 未规划时返回 null。 */
export function normalizeAssetPlan(raw) {
  const r = raw && typeof raw === "object" ? raw : null;
  if (!r) return null;
  const items = (Array.isArray(r.items) ? r.items : []).map((it) => ({
    id: String(it?.id ?? ""),
    category: String(it?.category ?? ""),
    name: String(it?.name ?? ""),
    usage: String(it?.usage ?? ""),
    animType: String(it?.animType ?? ""),
    actions: String(it?.actions ?? ""),
    refCharacter: String(it?.refCharacter ?? ""),
  }));
  if (!items.length) return null;
  return {
    source: String(r.source ?? ""),
    genre: String(r.genre ?? ""),
    summary: String(r.summary ?? ""),
    artDirection: String(r.artDirection ?? ""),
    items,
    updatedAt: String(r.updatedAt ?? ""),
    note: String(r.note ?? ""),
  };
}

/** 资产规划摘要（如「24 项（角色 8 / 场景 2 / 道具 3 / 界面 2 / 动画 8 / 音效 1）」）；未规划返回空串。 */
export function assetPlanSummaryText(plan) {
  const items = Array.isArray(plan?.items) ? plan.items : [];
  if (!items.length) return "";
  const cats = ASSET_CATEGORIES.map((c) => ({
    label: c.label,
    n: items.filter((i) => i.category === c.id).length,
  })).filter((x) => x.n > 0);
  return `${items.length} 项（${cats.map((x) => `${x.label} ${x.n}`).join(" / ")}）`;
}

/** 按角色 / 场景 / 道具 / 界面 / 动画 / 音效分组，保留分类顺序与数量为 0 的分类。 */
export function groupLibraryAssets(assets, filter = "all") {
  const list = Array.isArray(assets) ? assets : [];
  const want = String(filter || "all");
  return ASSET_CATEGORIES.map((cat) => {
    const items = list.filter((a) => a.category === cat.id);
    return {
      ...cat,
      count: items.length,
      items: want === "all" || want === cat.id ? items : [],
    };
  }).filter((g) => want !== "all" ? g.id === want : true);
}

export function summarizeAssetLibrary(state) {
  const s = state || {};
  const assets = Array.isArray(s.assets) ? s.assets : [];
  const byCategory = {};
  ASSET_CATEGORIES.forEach((c) => {
    byCategory[c.id] = assets.filter((a) => a.category === c.id).length;
  });
  const total = Number.isFinite(s.total) ? s.total : assets.length;
  const confirmed = assets.filter((a) => a.confirmed && !a.stale).length;
  const stale = assets.filter((a) => a.stale).length;
  const unconfirmed = assets.filter((a) => !a.confirmed).length;
  return {
    total,
    confirmed,
    stale,
    unconfirmed,
    byCategory,
    styleDone: !!s.style,
    allConfirmed: total > 0 && stale === 0 && unconfirmed === 0,
    canUi: !!(s.flow && s.flow.uiAvailable),
  };
}

export function tokenLine(tokens) {
  const t = tokens || {};
  const nums = (arr) => (Array.isArray(arr) && arr.length ? arr.join("/") : "—");
  return [
    `主色 ${t.primary || "—"} · 背景 ${t.background || "—"} · 面板 ${t.surface || "—"} · 正文 ${t.text || "—"}`,
    `描边 ${t.border || "—"} · 字体 ${t.fontFamily || "—"}`,
    `字号 ${nums(t.sizesPx)} · 间距 ${nums(t.spacingPx)} · 圆角 ${nums(t.radiusPx)}`,
  ].join("\n");
}

/** 资产提示词预览兜底（后端未返回 assetPrompt 时按同一口径拼出）。 */
export function buildAssetPromptPreview(state) {
  const s = state || {};
  if (s.assetPrompt && String(s.assetPrompt).trim()) return String(s.assetPrompt);
  const style = s.style;
  const assets = Array.isArray(s.assets) ? s.assets : [];
  const lines = ["【小游戏美术资产库（.forge/game-asset-library.json，资产与 UI 共用同一套风格令牌）】"];
  if (style) {
    lines.push(`风格预设：${style.presetName}（${style.presetId}）`);
    if (String(style.prompt || "").trim()) lines.push(String(style.prompt).trim());
    lines.push(tokenLine(style.tokens));
  } else {
    lines.push("（尚未选择风格预设：请先在「资产」页选择风格，再生成资产与 UI）");
  }
  lines.push(`资产数量：${assets.length}（已确认 ${assets.filter((a) => a.confirmed && !a.stale).length}）`);
  assets.slice(0, 40).forEach((a) => {
    const stateText = a.stale ? "待重生成" : a.confirmed ? "已确认" : "待确认";
    const vid = a.video ? `；全过程视频 \`${a.video}\`` : "";
    const demo = a.demo ? `；演示动图 \`${a.demo}\`（${Math.max(1, a.demoFrames)} 帧）` : "";
    const grid = a.category === "animation" && a.demoRows > 0 && a.demoCols > 0 ? `；实测网格 ${a.demoRows} 行 × ${a.demoCols} 列（切帧以此为准，禁止硬猜 5×5）` : "";
    const anim = a.category === "animation" ? `；形态 ${animTypeLabel(a.animType)}；动作 ${a.actions || "未标注"}${grid}${demo}${vid}` : vid;
    lines.push(
      `- [${assetCategoryLabel(a.category)}] ${a.name}（${stateText}）：用途 ${a.usage || "—"}；关联 ${a.linkedTo || "—"}${anim}；文件 \`${a.file || "—"}\``
    );
  });
  lines.push("画面清晰度（硬性）：素材按原图原分辨率加载（1024 源图显示 ≤ 60%），不要先缩进 ≤256px canvas 再放大；2D 立绘画面不套 HDRI / PBR / ACESFilmic / Bloom / 景深；背景单张 16:9 等比 cover 不拉伸不重复；角色 / 怪物 / 道具 / 特效用透明底 PNG（自动抠图）按正常 alpha 叠加，不用 multiply / screen 盖白底；每个角色 / 怪物脚底半透明椭圆接触阴影 + 柔和投影融入环境；状态帧动画覆盖待机 / 走路 / 奔跑 / 跳跃 / 攻击 / 技能 / 受击 / 死亡，同一角色 / 武器手 / 脚底基线不变；HUD 头像用头肩特写裁切或独立图标。");
  lines.push("硬性要求：角色 / 场景 / 道具 / 界面 / 动画 / 音效的风格必须与上述令牌一致（主色、字体、字号、间距、圆角）；技能需要有精灵图或骨骼动画，劈砍要有对应的动作资产；技能 / 劈砍 = 英雄动作关键帧（前摇 → 命中 → 收招）+ 独立特效层 + 命中反馈（hitstop / 闪烁 / 震动 / 飘字），精灵图按固定网格单帧裁切，严禁整张精灵图铺满当技能底图；所有产物仅保存在本机项目内，不上传。");
  return lines.join("\n");
}

/** UI 提示词预览兜底：只读取已确认资产并继承同一风格令牌。 */
export function buildUiPromptPreview(state) {
  const s = state || {};
  if (s.uiPrompt && String(s.uiPrompt).trim()) return String(s.uiPrompt);
  const style = s.style;
  const assets = Array.isArray(s.assets) ? s.assets : [];
  const confirmed = assets.filter((a) => a.confirmed && !a.stale);
  const lines = ["【小游戏 UI 生成令牌（风格 → 资产 → UI，与资产库共用同一套设计令牌）】"];
  if (style) {
    lines.push(`风格预设：${style.presetName}（${style.presetId}）`);
    if (String(style.prompt || "").trim()) lines.push(String(style.prompt).trim());
    lines.push(tokenLine(style.tokens));
  } else {
    lines.push("（尚未选择风格预设）");
  }
  if (!confirmed.length) {
    lines.push("（还没有已确认资产：请先在「资产」页完成资产生成与确认，再生成 UI 设计稿）");
  } else {
    lines.push(`已确认资产（${confirmed.length} 个，UI 设计稿必须复用这些资产与同一套风格令牌）：`);
    confirmed.slice(0, 40).forEach((a) => {
      lines.push(`- [${assetCategoryLabel(a.category)}] ${a.name}：用途 ${a.usage || "—"}；文件 \`${a.file || "—"}\``);
    });
    const animAssets = confirmed.filter((a) => a.category === "animation");
    if (animAssets.length) {
      lines.push("【动画 / 动作资产（技能与劈砍表现必须引用）】");
      animAssets.forEach((a) => {
        const demo = a.demo ? `；演示动图 \`${a.demo}\`（${Math.max(1, a.demoFrames)} 帧）` : "";
        const vid = a.video ? `；全过程视频 \`${a.video}\`` : "";
        const grid = a.demoRows > 0 && a.demoCols > 0 ? `；实测网格 ${a.demoRows} 行 × ${a.demoCols} 列` : "";
        lines.push(`- ${a.name}（${animTypeLabel(a.animType)}；动作 ${a.actions || "未标注"}${grid}）：文件 \`${a.file || "—"}\`${demo}${vid}`);
      });
      lines.push("动画资产的「全过程演示」默认由精灵图自动切帧生成循环动图（APNG，`.forge/game-asset-previews/<id>-demo.png`）：按固定网格切成单帧、去掉水印与空白后循环播放，用来核对起手 → 命中 → 收招的节奏与命中帧；实现时仍要按网格单帧 / 骨骼 clip 播放并在命中帧触发独立特效层。另有全过程视频时同步参考（可选）。");
      lines.push("动画资产用法（硬性）：精灵图 / 骨骼图只能按固定网格单帧裁切给角色动作使用（background-position + background-size: 300% 之类的帧网格，或 img 单格裁切，动作名对应到帧区间），并把技能 / 劈砍拆成 前摇 → 命中 → 收招 三个状态；使命中帧在命中点生成独立特效层（刀光弧线 / 冲击波 / 粒子，可用 CSS 渐变 / 伪元素 / 代码绘制或单独的特效序列帧），配合屏幕震动、伤害飘字与 hitstop 示意。严禁把整张精灵图 / 骨骼图 background-size: 100% / cover / ≥90% 铺满当技能底图或全屏特效；整张动画图只允许作为单帧裁切的来源出现。");
    }
    const uiAssets = confirmed.filter((a) => a.category === "ui");
    if (uiAssets.length) {
      lines.push("【界面 / HUD 类资产（必须用进 UI 设计稿）】");
      uiAssets.forEach((a) => lines.push(`- ${a.name}：文件 \`${a.file || "—"}\``));
      lines.push("界面 / HUD 类资产不能只列在清单里不用：战斗 / 核心玩法页的顶部状态栏（生命 / 得分 / 关卡 / 计时等）必须引用 HUD 资产的 file 路径，开始 / 结算页必须引用「开始 / 结算界面」资产（按钮、面板、图标位）；其余角色 / 场景 / 道具资产按用途引用。");
    }
  }
  lines.push("硬性要求：UI 设计稿只能引用已确认资产，不得引用未确认 / 待重生成的资产；已确认资产的 file 路径必须原样写进 HTML（预览时由 Forge 自动解析为可显示地址）；界面 / HUD 类资产必须体现到 HUD 与开始 / 结算界面中；技能与劈砍表现要在设计稿对应状态里体现（攻击 → 劈砍 / 攻击动作帧、技能 → 技能动作帧，前摇 → 命中 → 收招，命中帧触发独立特效层），不能只有静态站姿，也不能把整张精灵图铺满当技能特效；禁止空白页、无正文空壳与占位符。");
  return lines.join("\n");
}

/** UI 生成门槛：风格已选 + 资产生成 + 全部确认 + 无待重生成。 */
export function canGenerateUi(state) {
  const s = state || {};
  const flow = s.flow || {};
  const ok = typeof flow.uiAvailable === "boolean"
    ? flow.uiAvailable
    : !!(s.style && Array.isArray(s.assets) && s.assets.length && s.assets.every((a) => a.confirmed && !a.stale));
  const message = ok
    ? (flow.gateMessage || "资产已全部确认且与当前风格一致，可以生成 UI 设计稿。")
    : (flow.gateMessage || "还不能生成 UI 设计稿：请先完成「风格 → 生成资产 → 确认资产」。");
  return { ok, message };
}

export function assetFileLabel(asset) {
  const raw = String(asset?.absPath || asset?.file || "");
  const parts = raw.split(/[\\/]/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : "—";
}
