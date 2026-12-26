// 工具库 · 抖音兴趣卡（interest-card-cli）纯逻辑模块（无顶层 import，供 main.js / 单测共用）。
// 字段口径与 src-tauri/src/interest_card.rs 保持一致。

export const GUIDE_URL =
  "https://lf3-static.bytednsdoc.com/obj/eden-cn/nuptubqnuhbo/interest-card-cli-installation-guide.md?c=zhendi";
export const CREATOR_CENTER_NEW_URL =
  "https://creator.douyin.com/creator-micro/ai-application/creator?_withType=true&space=%22ai_ext_personal%22";
export const CARD_PAGE_LIMIT = 10;

/** 工具页流程（顶部步骤条 / 说明用）。 */
export const IC_STEPS = [
  { id: "env", label: "环境检查" },
  { id: "install", label: "安装 CLI 与技能" },
  { id: "login", label: "登录授权" },
  { id: "skill", label: "读取技能" },
  { id: "cards", label: "列出 / 拉取兴趣卡" },
  { id: "chat", label: "AI 协作生成 · 修改 · 发布" },
];

const str = (v) => String(v ?? "").trim();

export function normalizeEnvItem(raw) {
  return {
    id: str(raw?.id),
    label: str(raw?.label) || str(raw?.id) || "检查项",
    ok: !!raw?.ok,
    detail: str(raw?.detail),
    next: str(raw?.next),
  };
}

export function normalizeEnv(raw) {
  const items = Array.isArray(raw?.items) ? raw.items.map(normalizeEnvItem) : [];
  return {
    ok: !!raw?.ok,
    items,
    installed: !!raw?.installed,
    cliPath: str(raw?.cliPath),
    cliVersion: str(raw?.cliVersion),
    entrySkill: str(raw?.entrySkill),
    entrySkillExists: !!raw?.entrySkillExists,
    workDir: str(raw?.workDir),
    guideUrl: str(raw?.guideUrl),
    channel: str(raw?.channel),
    creatorCenterNewUrl: str(raw?.creatorCenterNewUrl),
    minNodeMajor: Number(raw?.minNodeMajor) || 22,
  };
}

export function normalizeLocalProject(raw) {
  return {
    id: str(raw?.id),
    name: str(raw?.name) || "未命名兴趣卡",
    url: str(raw?.url),
    updatedAtText: str(raw?.updatedAtText),
    dir: str(raw?.dir),
    pulledAt: Number(raw?.pulledAt) || 0,
    exists: raw?.exists !== false,
    source: str(raw?.source) || "pulled",
  };
}

/** 页面状态归一（`interest_card_state` 返回）。 */
export function normalizeInterestState(raw) {
  const env = normalizeEnv(raw?.env);
  const saved = raw?.saved && typeof raw.saved === "object" ? raw.saved : {};
  const agents = Array.isArray(saved.skillAgents) ? saved.skillAgents.map(str).filter(Boolean) : [];
  const pulled = Array.isArray(saved.pulledProjects) ? saved.pulledProjects.map(normalizeLocalProject) : [];
  const local = Array.isArray(raw?.localProjects) ? raw.localProjects.map(normalizeLocalProject) : [];
  return {
    env,
    installed: !!raw?.installed || env.installed,
    saved: {
      entrySkill: str(saved.entrySkill),
      cliVersion: str(saved.cliVersion),
      skillAgents: agents,
      channel: str(saved.channel),
      installedAt: Number(saved.installedAt) || 0,
      pulledProjects: pulled,
    },
    localProjects: local,
    guideUrl: str(raw?.guideUrl) || env.guideUrl || GUIDE_URL,
    channel: str(raw?.channel) || env.channel || "zhendi",
    workDir: str(raw?.workDir) || env.workDir,
    creatorCenterNewUrl: str(raw?.creatorCenterNewUrl) || env.creatorCenterNewUrl || CREATOR_CENTER_NEW_URL,
  };
}

/** 环境检查汇总：通过项 / 未通过项 / 是否全部就绪。 */
export function summarizeEnv(env) {
  const items = Array.isArray(env?.items) ? env.items.map(normalizeEnvItem) : [];
  const failed = items.filter((i) => !i.ok);
  return {
    total: items.length,
    ok: items.length - failed.length,
    failed: failed.length,
    ready: !!env?.ok && items.length > 0 && failed.length === 0,
    failedLabels: failed.map((i) => i.label),
  };
}

/** 指南格式：`1. [<name>](<url>)（<updatedAtText>）`（每张卡一行，最多 10 张）。 */
export function formatCardLine(project, index = 0) {
  const name = str(project?.name) || "未命名兴趣卡";
  const url = str(project?.url);
  const updated = str(project?.updatedAtText);
  const title = url ? `[${name}](${url})` : name;
  return `${Number(index) + 1}. ${title}${updated ? `（${updated}）` : ""}`;
}

/** 列表最多展示最近 10 张（与官方指南一致），其余用关键词 / 翻页。 */
export function recentCards(projects, limit = CARD_PAGE_LIMIT) {
  const list = Array.isArray(projects)
    ? projects.filter((p) => p && (str(p.id) || str(p.name)))
    : [];
  return list.slice(0, Math.max(1, Number(limit) || CARD_PAGE_LIMIT));
}

export function loginStatusLabel(status) {
  switch (str(status)) {
    case "logged_in":
      return "已登录";
    case "awaiting_authorization":
      return "等待浏览器确认授权";
    case "awaiting_scan":
      return "等待抖音 App 扫码确认";
    case "cancelled":
      return "已取消等待";
    case "error":
      return "登录失败";
    default:
      return "未登录";
  }
}

/** `interest_card_login_start` / `interest_card_login_wait` 返回归一。 */
export function normalizeLoginResult(raw) {
  const prev = raw?.previousAttempt && typeof raw.previousAttempt === "object"
    ? {
        status: str(raw.previousAttempt.status),
        statusText: str(raw.previousAttempt.statusText || raw.previousAttempt.message),
        hint: str(raw.previousAttempt.hint),
      }
    : null;
  return {
    ok: raw?.ok !== false,
    status: str(raw?.status) || "error",
    userMessage: String(raw?.userMessage ?? ""),
    authUrl: str(raw?.authUrl),
    expiresAtText: str(raw?.expiresAtText),
    qrImagePath: str(raw?.qrImagePath),
    qrDataUrl: str(raw?.qrDataUrl),
    previousAttempt: prev,
    error: str(raw?.error),
    errorCode: str(raw?.errorCode),
    hint: str(raw?.hint),
  };
}

/** `interest_card_install` 返回归一：ok / 失败原因 / 需用户手动执行的原始安装命令 / 日志。 */
export function normalizeInstallResult(raw) {
  const agents = Array.isArray(raw?.agents) ? raw.agents.map(str).filter(Boolean) : [];
  const ok = !!raw?.ok;
  return {
    ok,
    stage: str(raw?.stage),
    cliVersion: str(raw?.cliVersion),
    agents,
    entrySkill: str(raw?.entrySkill),
    entryExists: !!raw?.entryExists,
    cliPath: str(raw?.cliPath),
    cliLocated: !!raw?.cliLocated,
    verified: !!raw?.verified,
    message: str(raw?.message),
    error: str(raw?.error),
    errorCode: str(raw?.errorCode),
    installCommand: str(raw?.installCommand),
    hint: str(raw?.hint),
    log: String(raw?.log ?? ""),
  };
}

/** 登录结果里给用户看的下一步引导（优先用后端 hint / userMessage，其次按状态兜底）。 */
export function loginGuide(res) {
  const r = normalizeLoginResult(res);
  if (r.status === "logged_in") {
    return { tone: "ok", title: "已登录抖音创作者中心", text: "登录态就绪，可以继续第 3 步「读取兴趣卡技能」。" };
  }
  if (r.status === "awaiting_authorization") {
    return {
      tone: "wait",
      title: "请在浏览器里确认授权",
      text: r.userMessage || "请在已登录抖音创作者中心的浏览器里打开授权链接，在「授权兴趣卡 CLI 登录」弹窗里点击「确认授权」。",
    };
  }
  if (r.status === "awaiting_scan") {
    return {
      tone: "wait",
      title: "请用抖音 App 扫码并确认",
      text: r.userMessage || "请用抖音 App 扫描下方二维码，并在手机上确认授权。",
    };
  }
  if (r.status === "cancelled") {
    return { tone: "muted", title: "已取消等待授权", text: "需要登录时重新点「登录 / 获取授权链接」即可。" };
  }
  return {
    tone: "error",
    title: "登录没有成功",
    text: [r.error || "未知错误", r.hint || "请重新点「登录 / 获取授权链接」；仍失败时在终端执行 `interest-card-cli login --json` 查看输出。"]
      .filter(Boolean)
      .join("；"),
  };
}

/** 列表返回归一（`interest_card_list`）。 */
export function normalizeCardList(raw) {
  const projects = Array.isArray(raw?.projects) ? raw.projects.map((p) => ({
    id: str(p?.id),
    name: str(p?.name) || "未命名兴趣卡",
    url: str(p?.url),
    updatedAtText: str(p?.updatedAtText),
  })) : [];
  return {
    ok: raw?.ok !== false,
    projects,
    count: Number(raw?.count) || projects.length,
    total: raw?.total === null || raw?.total === undefined ? null : Number(raw.total) || 0,
    page: Number(raw?.page) || 1,
    keyword: str(raw?.keyword),
    hasMore: !!raw?.hasMore,
  };
}
