// WorkBuddy 管理面板 · 纯逻辑（无顶层 import；可被 tests/workbuddy-panel.test.js 直接加载）
// 只负责把 Rust 侧 workbuddy_panel_* 命令返回的状态整理成前端展示用的文案 / 结构；
// 不接触任何凭证（api_key 只在 Rust 侧使用，前端永远拿不到）。

export const WB_AUTO_ITEMS = [
  { key: "travelEnabled", hoursKey: "travelHours", hoursField: "travelHours", title: "成长计划旅行（猫猫旅行）", desc: "每日按排程自动派出 / 领取旅行奖励并走领养链路" },
  { key: "activityEnabled", hoursKey: "activityHours", hoursField: "activityHours", title: "每日活跃上报（点亮连登 / 解锁领养）", desc: "每日活跃上报，点亮连登并解锁领养前置" },
  { key: "checkinEnabled", hoursKey: "checkinHours", hoursField: "checkinHours", title: "自动签到 · 活跃地图兑换奖励", desc: "每日签到领积分；连登 7 / 14 / 28 天档位自动兑换奖励，抽奖次数自动抽完" },
  { key: "growthEnabled", hoursKey: "growthHours", hoursField: "growthHours", title: "自动完成成长计划任务", desc: "扫描全部账号成长待办 → 接受 → 执行 → 达标自动领奖" },
];

export function formatWbDuration(sec) {
  const n = Math.max(0, Math.floor(Number(sec) || 0));
  if (!n) return "—";
  const d = Math.floor(n / 86400);
  const h = Math.floor((n % 86400) / 3600);
  const m = Math.floor((n % 3600) / 60);
  const s = n % 60;
  if (d) return `${d} 天 ${h} 小时`;
  if (h) return `${h} 小时 ${m} 分`;
  if (m) return `${m} 分 ${s} 秒`;
  return `${s} 秒`;
}

export function formatWbBytes(n) {
  const v = Number(n) || 0;
  if (v < 1024) return `${v} B`;
  if (v < 1024 * 1024) return `${(v / 1024).toFixed(1)} KB`;
  if (v < 1024 * 1024 * 1024) return `${(v / 1024 / 1024).toFixed(1)} MB`;
  return `${(v / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

export function formatWbClock(ts) {
  const s = String(ts || "").trim();
  if (!s || s.startsWith("0001-")) return "—";
  const t = Date.parse(s);
  if (!Number.isFinite(t)) return s.slice(0, 19);
  const d = new Date(t);
  const p = (x) => String(x).padStart(2, "0");
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

export function formatWbDateTime(ts) {
  const s = String(ts || "").trim();
  if (!s || s.startsWith("0001-")) return "—";
  const t = Date.parse(s);
  if (!Number.isFinite(t)) return s.slice(0, 19);
  const d = new Date(t);
  const p = (x) => String(x).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

export function shortWbUid(uid) {
  const s = String(uid || "");
  return s.length > 8 ? `${s.slice(0, 8)}…` : s;
}

function futureMs(ts, now) {
  const t = Date.parse(String(ts || ""));
  return Number.isFinite(t) && t > now ? t - now : 0;
}

/** 账号状态徽标（可用 / 暂停 / 冷却 / 禁用 / 保留积分 / 疑似登录失效）。 */
export function wbAccountStatus(acc, now = Date.now()) {
  const a = acc || {};
  if (a.disabled) return { tone: "bad", label: "已禁用" };
  if (a.paused) return { tone: "warn", label: "已暂停选号" };
  const coolMs = Math.max(futureMs(a.until, now), futureMs(a.breakerUntil, now), futureMs(a.degradeUntil, now));
  if (a.cooling || coolMs > 0) {
    const left = coolMs > 0 ? ` · 剩 ${formatWbDuration(Math.ceil(coolMs / 1000))}` : "";
    return { tone: "warn", label: `冷却中${left}` };
  }
  if (a.reserveBlocked) return { tone: "warn", label: "保留积分" };
  if (Number(a.sessionDeadFails) > 0) return { tone: "warn", label: "疑似登录失效" };
  return { tone: "ok", label: "可用" };
}

export function wbAccountRealmLabel(realm) {
  return realm === "global" ? "国际版" : "国内版";
}

export function wbAccountCreditsText(acc) {
  const a = acc || {};
  if (a.creditsTotal === -1) return "不限";
  if (a.credits == null) return "—";
  return a.creditsTotal > 0 ? `${a.credits} / ${a.creditsTotal}` : String(a.credits);
}

export function wbAccountCreditPct(acc) {
  const a = acc || {};
  if (a.creditsTotal === -1) return 100;
  const cur = Math.max(0, Number(a.credits) || 0);
  if (a.creditsTotal > 0) return Math.min(100, Math.round((cur / a.creditsTotal) * 100));
  return null;
}

/** 删除账号的二次确认文案：第一步确认对象，第二步说明不可恢复与凭证文件会被删除。 */
export function wbDeleteSteps(acc) {
  const a = acc || {};
  const name = String(a.nickname || "").trim() || shortWbUid(a.uid) || "该账号";
  const uid = String(a.uid || "");
  return {
    step1: {
      title: `移除账号「${name}」？`,
      desc: "移除后该账号会从 wb2api 账号池中摘除，并删除 auths/ 下的凭证文件。这一步需要再次确认才会真正执行。",
      confirmLabel: "继续",
    },
    step2: {
      title: `再次确认：永久移除「${name}」`,
      desc: `此操作不可恢复：账号 ${uid} 的池状态与 auths/ 凭证文件都会被删除（用户原始文件不受影响）。确认要移除吗？`,
      confirmLabel: "确认删除",
    },
  };
}

export function parseWbHours(text) {
  const raw = String(text == null ? "" : text).trim();
  if (!raw) return null;
  const parts = raw.split(/[,，\s]+/).filter(Boolean);
  if (!parts.length) return null;
  const out = [];
  for (const p of parts) {
    if (!/^\d{1,2}$/.test(p)) return null;
    const n = Number(p);
    if (!Number.isInteger(n) || n < 0 || n > 23) return null;
    if (!out.includes(n)) out.push(n);
  }
  out.sort((x, y) => x - y);
  return out.length ? out : null;
}

export function formatWbHours(hours) {
  return (Array.isArray(hours) ? hours : []).join(", ");
}

/** 自动成长计划摘要：4 项（旅行 / 活跃 / 签到+兑换 / 成长任务）开了几项。 */
export function wbScheduleSummary(schedule) {
  const s = schedule || {};
  const total = WB_AUTO_ITEMS.length;
  const enabled = WB_AUTO_ITEMS.filter((it) => !!s[it.key]).length;
  return { total, enabled, allOn: enabled === total, label: `已开启 ${enabled} / ${total} 项` };
}

/** 「一键开启自动成长计划」补丁：4 项全开（含国际版网页活跃；国内版零调用）。 */
export function wbEnableAllPatch() {
  return {
    checkinEnabled: true,
    travelEnabled: true,
    activityEnabled: true,
    webActivityEnabled: true,
    growthEnabled: true,
  };
}

export function wbJobTriggerLabel(t) {
  return (
    { new_account: "新增账号", daily: "每日定时", manual: "手动启动", resume: "重启续跑" }[t] || String(t || "")
  );
}

export function wbJobStatusLabel(s) {
  return (
    { pending: "排队中", running: "执行中", finished: "已结束", interrupted: "已中断", error: "执行失败" }[s] ||
    String(s || "")
  );
}

export function wbTaskStatusLabel(s) {
  return (
    {
      done: "完成",
      running: "执行中",
      error: "失败",
      skipped: "跳过",
      pending: "排队",
      scan: "待执行",
      awaiting_progress: "等待计分",
      claim_pending: "领奖待重试",
      accepted: "已接受",
    }[s] || String(s || "")
  );
}

export function wbLoginPollText(res) {
  const r = res || {};
  if (r.fatal) return String(r.message || "登录被上游拒绝：请关闭后重新获取授权链接，或换成 API Key 方式添加。");
  if (r.waiting) return "等待浏览器完成授权…（约 3 秒自动查询一次）";
  if (r.done) {
    const who = r.nickname || shortWbUid(r.uid) || "新账号";
    const cr = typeof r.credits === "number" ? ` · 积分 ${r.credits}${r.creditsTotal > 0 ? "/" + r.creditsTotal : ""}` : "";
    const warn = r.balanceError ? `（余额校验失败：${r.balanceError}）` : "";
    return `已添加 ${who}${cr}，账号已载入池中${warn}`;
  }
  return String(r.message || "等待中…");
}

/** 面板状态摘要（供侧栏徽标 / 页面头部显示）。 */
export function wbStatusHeadline(data) {
  const d = data || {};
  if (!d.found) return { tone: "bad", text: "未找到面板目录" };
  if (!d.running) return { tone: "bad", text: "未运行" };
  const total = d.overview?.total ?? d.accounts?.length ?? d.health?.total ?? 0;
  const healthy = d.overview?.healthy ?? d.health?.healthy ?? 0;
  return { tone: "ok", text: `运行中 · ${healthy}/${total} 健康` };
}

/** 千分位数字（积分 / 数量）。 */
export function formatWbCount(n) {
  const v = Number(n);
  if (!Number.isFinite(v)) return "—";
  return Math.round(v).toLocaleString("en-US");
}

/**
 * 积分总览（总积分 / 今日领取积分 / 今日消耗积分）→ 展示文案。
 * credits 来自 Rust `workbuddy_panel_status` 的 `credits`（只有汇总数字，不含账号信息）：
 * { day, total, totalEver, todayGained, todayConsumed, accounts, source, error }
 */
export function wbCreditsView(credits, running = true) {
  const c = credits && typeof credits === "object" ? credits : {};
  const num = (v) => (typeof v === "number" && Number.isFinite(v) ? v : null);
  const total = num(c.total);
  const ever = num(c.totalEver);
  const gained = num(c.todayGained);
  const consumed = num(c.todayConsumed);
  const accounts = Number(c.accounts) || 0;
  const sourceLabel =
    c.source === "balance_history" ? "余额每日采样" : c.source === "credit_history" ? "积分变动明细" : "";
  let hint = String(c.error || "");
  if (!running && !hint) hint = "wb2api 网关未运行，启动后这里会显示总积分与今日领取 / 消耗。";
  return {
    day: String(c.day || ""),
    total: total == null ? "—" : formatWbCount(total),
    gained: gained == null ? "—" : gained > 0 ? `+${formatWbCount(gained)}` : "0",
    consumed: consumed == null ? "—" : formatWbCount(consumed),
    gainedActive: gained != null && gained > 0,
    consumedActive: consumed != null && consumed > 0,
    totalSub:
      total == null
        ? running
          ? "暂时读不到账号余额"
          : "网关未运行"
        : `${accounts} 个账号当前剩余${ever != null && ever > 0 ? ` · 累计获得 ${formatWbCount(ever)}` : ""}`,
    gainedSub:
      gained == null
        ? "今日暂无数据"
        : `今日签到 / 旅行 / 成长奖励等到账${sourceLabel ? ` · ${sourceLabel}` : ""}`,
    consumedSub: consumed == null ? "今日暂无数据" : "今日模型调用等扣除",
    sourceLabel,
    hint,
  };
}

/** 今日排程执行记录（data/task-runs.json）→ 文本列表。 */
export function wbDailyRunItems(dailyRuns) {
  const map = [
    ["checkin", "签到"],
    ["activity", "活跃"],
    ["growth", "成长任务"],
    ["travel", "旅行"],
  ];
  const r = dailyRuns && typeof dailyRuns === "object" ? dailyRuns : {};
  return map.map(([k, label]) => ({ key: k, label, date: String(r[k] || "") }));
}
