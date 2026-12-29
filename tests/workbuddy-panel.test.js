// WorkBuddy 管理面板回归（node tests/workbuddy-panel.test.js）：
// 1) 纯逻辑模块：时长 / 字节 / 账号状态 / 排程摘要 / 删除二次确认文案 / 时段解析 / 登录轮询文案；
// 2) 前端：侧栏入口在「任务中心」上方、页面结构（紧凑页头 + 使用方式 tip + 可滚动主区）、
//    进程可视化 / 账号增删（二次确认 + 默认焦点在取消）/ 自动成长计划开关与立即执行；
// 3) 隐私边界：api_key 只在 Rust 侧本机读取，前端命令参数不带 api_key，状态输出不含 token_usage / 凭证；
// 4) 命令注册：Rust 9 个 async 命令 + lib.rs 注册 + forge-config 面板目录字段 + 冒烟覆盖。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  WB_AUTO_ITEMS,
  formatWbBytes,
  formatWbClock,
  formatWbCount,
  formatWbDateTime,
  formatWbDuration,
  formatWbHours,
  parseWbHours,
  shortWbUid,
  wbAccountCreditPct,
  wbAccountCreditsText,
  wbAccountRealmLabel,
  wbAccountStatus,
  wbCreditsView,
  wbDailyRunItems,
  wbDeleteSteps,
  wbEnableAllPatch,
  wbJobStatusLabel,
  wbJobTriggerLabel,
  wbLoginPollText,
  wbScheduleSummary,
  wbStatusHeadline,
  wbTaskStatusLabel,
} from "../src/workbuddy-panel.js";

// ---------- 1. 纯逻辑 ----------
assert.equal(formatWbDuration(0), "—");
assert.equal(formatWbDuration(45), "45 秒");
assert.equal(formatWbDuration(125), "2 分 5 秒");
assert.equal(formatWbDuration(3660), "1 小时 1 分");
assert.equal(formatWbDuration(90000), "1 天 1 小时");
assert.equal(formatWbBytes(0), "0 B");
assert.equal(formatWbBytes(2048), "2.0 KB");
assert.equal(formatWbBytes(5 * 1024 * 1024), "5.0 MB");
assert.equal(formatWbClock("0001-01-01T00:00:00Z"), "—");
assert.equal(formatWbClock(""), "—");
assert.equal(formatWbClock("not-a-date").length > 0, true);
assert.equal(formatWbDateTime("0001-01-01T00:00:00Z"), "—");
assert.equal(shortWbUid("12345678-aaaa-bbbb"), "12345678…");
assert.equal(shortWbUid("abc"), "abc");

assert.deepEqual(wbAccountStatus({ disabled: true }), { tone: "bad", label: "已禁用" });
assert.deepEqual(wbAccountStatus({ paused: true }), { tone: "warn", label: "已暂停选号" });
assert.deepEqual(wbAccountStatus({ cooling: true }), { tone: "warn", label: "冷却中" });
const future = new Date(Date.now() + 120000).toISOString();
assert.ok(wbAccountStatus({ until: future }).label.startsWith("冷却中 · 剩"));
assert.equal(wbAccountStatus({ reserveBlocked: true }).label, "保留积分");
assert.equal(wbAccountStatus({ sessionDeadFails: 1 }).label, "疑似登录失效");
assert.equal(wbAccountStatus({ credits: 10 }).tone, "ok");
assert.equal(wbAccountRealmLabel("global"), "国际版");
assert.equal(wbAccountRealmLabel("cn"), "国内版");
assert.equal(wbAccountCreditsText({ credits: 120, creditsTotal: 500 }), "120 / 500");
assert.equal(wbAccountCreditsText({ credits: 120, creditsTotal: 0 }), "120");
assert.equal(wbAccountCreditsText({ credits: 0, creditsTotal: -1 }), "不限");
assert.equal(wbAccountCreditsText({ credits: null }), "—");
assert.equal(wbAccountCreditPct({ credits: 250, creditsTotal: 500 }), 50);
assert.equal(wbAccountCreditPct({ credits: 999, creditsTotal: 500 }), 100);
assert.equal(wbAccountCreditPct({ credits: 10, creditsTotal: -1 }), 100);
assert.equal(wbAccountCreditPct({ credits: 10, creditsTotal: 0 }), null);

// 删除账号：两步确认文案（第一步确认对象，第二步不可恢复 + 凭证文件会被删除）
const steps = wbDeleteSteps({ uid: "uid-123456789", nickname: "测试账号" });
assert.ok(steps.step1.title.includes("测试账号") && steps.step1.confirmLabel === "继续");
assert.ok(steps.step2.title.includes("再次确认") && steps.step2.desc.includes("不可恢复") && steps.step2.desc.includes("uid-123456789"));
assert.ok(steps.step2.desc.includes("auths/") && steps.step2.confirmLabel === "确认删除");
const noName = wbDeleteSteps({ uid: "abcdefghijklmn" });
assert.ok(noName.step1.title.includes("abcdefgh…"), "没有昵称时用短 UID");

// 时段解析 / 格式化
assert.deepEqual(parseWbHours("21, 9, 9"), [9, 21]);
assert.deepEqual(parseWbHours("0，10 24".replace("24", "23")), [0, 10, 23]);
assert.equal(parseWbHours(""), null);
assert.equal(parseWbHours("24"), null);
assert.equal(parseWbHours("abc"), null);
assert.equal(parseWbHours("-1"), null);
assert.equal(formatWbHours([9, 21]), "9, 21");
assert.equal(formatWbHours(undefined), "");

// 自动成长计划：四项（旅行 / 活跃 / 签到+兑换 / 成长任务）
assert.deepEqual(
  WB_AUTO_ITEMS.map((x) => x.key),
  ["travelEnabled", "activityEnabled", "checkinEnabled", "growthEnabled"]
);
assert.equal(WB_AUTO_ITEMS[2].title.includes("活跃地图兑换奖励"), true);
assert.equal(wbScheduleSummary({}).label, "已开启 0 / 4 项");
assert.equal(wbScheduleSummary({ checkinEnabled: true }).enabled, 1);
assert.equal(wbScheduleSummary({ checkinEnabled: true, travelEnabled: true, activityEnabled: true, growthEnabled: true }).allOn, true);
assert.deepEqual(wbEnableAllPatch(), { checkinEnabled: true, travelEnabled: true, activityEnabled: true, webActivityEnabled: true, growthEnabled: true });

assert.equal(wbJobTriggerLabel("daily"), "每日定时");
assert.equal(wbJobTriggerLabel("custom-x"), "custom-x");
assert.equal(wbJobStatusLabel("finished"), "已结束");
assert.equal(wbTaskStatusLabel("claim_pending"), "领奖待重试");
assert.equal(wbTaskStatusLabel("weird"), "weird");

assert.ok(wbLoginPollText({ waiting: true }).includes("等待浏览器"));
assert.ok(wbLoginPollText({ done: true, nickname: "测试号", uid: "u1", credits: 5, creditsTotal: 10 }).includes("已添加 测试号"));
assert.ok(wbLoginPollText({ fatal: true, message: "许可证过期" }).includes("许可证过期"));
assert.equal(wbStatusHeadline({ found: false }).tone, "bad");
assert.equal(wbStatusHeadline({ found: true, running: false }).text, "未运行");
assert.equal(wbStatusHeadline({ found: true, running: true, overview: { total: 3, healthy: 2 } }).text, "运行中 · 2/3 健康");
assert.deepEqual(wbDailyRunItems({ checkin: "2026-12-29" }).find((x) => x.key === "checkin").date, "2026-12-29");
assert.equal(wbDailyRunItems(null).length, 4);

// 积分总览：总积分 / 今日领取积分 / 今日消耗积分
assert.equal(formatWbCount(1523), "1,523");
assert.equal(formatWbCount(0), "0");
assert.equal(formatWbCount("abc"), "—");
const cv = wbCreditsView({
  day: "2026-12-29",
  total: 1523,
  totalEver: 13492,
  todayGained: 335,
  todayConsumed: 405,
  accounts: 4,
  source: "balance_history",
  error: "",
});
assert.equal(cv.day, "2026-12-29");
assert.equal(cv.total, "1,523");
assert.equal(cv.gained, "+335");
assert.equal(cv.consumed, "405");
assert.ok(cv.gainedActive && cv.consumedActive);
assert.ok(cv.totalSub.includes("4 个账号当前剩余") && cv.totalSub.includes("累计获得 13,492"));
assert.ok(cv.gainedSub.includes("余额每日采样"));
assert.equal(cv.hint, "");
// 今日 0 领取 / 0 消耗：显示 0（不是「—」），且不高亮
const cvZero = wbCreditsView({ day: "2026-12-29", total: 0, totalEver: 0, todayGained: 0, todayConsumed: 0, accounts: 1, source: "credit_history" });
assert.equal(cvZero.gained, "0");
assert.equal(cvZero.consumed, "0");
assert.equal(cvZero.gainedActive, false);
assert.equal(cvZero.consumedActive, false);
assert.ok(cvZero.gainedSub.includes("积分变动明细"));
// 网关未运行 / 没有数值：显示「—」+ 提示
const cvOff = wbCreditsView({ day: "2026-12-29", total: null, todayGained: null, todayConsumed: null, accounts: 0, source: "", error: "" }, false);
assert.equal(cvOff.total, "—");
assert.equal(cvOff.gained, "—");
assert.equal(cvOff.consumed, "—");
assert.ok(cvOff.hint.includes("网关未运行"));
const cvErr = wbCreditsView({ day: "2026-12-29", total: 10, todayGained: null, todayConsumed: null, source: "", error: "读不到今日积分记录" });
assert.equal(cvErr.total, "10");
assert.equal(cvErr.hint, "读不到今日积分记录");

// ---------- 2. 前端静态守卫 ----------
const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const wbRs = readFileSync(new URL("src-tauri/src/workbuddy_panel.rs", root), "utf8");
const commandsRs = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const libRs = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const configRs = readFileSync(new URL("src-tauri/src/config.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

const sbStart = main.indexOf('<div class="sidebar-foot">');
const sbEnd = main.indexOf('</aside>', sbStart);
const sidebar = main.slice(sbStart, sbEnd);
const wbIdx = sidebar.indexOf('id="workbuddyPanelBtn"');
const tcIdx = sidebar.indexOf('id="taskCenterBtn"');
const toolIdx = sidebar.indexOf('id="toolLibBtn"');
assert.ok(wbIdx > 0, "侧栏缺少 WorkBuddy 面板入口 #workbuddyPanelBtn");
assert.ok(wbIdx < tcIdx && tcIdx < toolIdx, "WorkBuddy 面板入口必须在「任务中心」上方、「工具库」上方");
assert.ok(sidebar.includes('icon("gauge", 16)') && sidebar.includes("WorkBuddy 面板"), "侧栏入口应带 gauge 线条图标与 WorkBuddy 面板文字");
assert.ok(sidebar.includes('id="workbuddyPanelTag"'), "侧栏入口应带状态徽标");
assert.ok(main.includes('document.getElementById("workbuddyPanelBtn")?.addEventListener("click"'), "缺少侧栏按钮点击绑定");
assert.ok(main.includes('S.toolPage === "workbuddy"') && main.includes("mountWorkbuddyPanelPage(host)"), "缺少 workbuddy 工具页路由");
assert.ok(main.includes("refreshWorkbuddyBadge"), "缺少侧栏徽标刷新（workbuddy_panel_badge）");
assert.ok(main.includes('invoke("workbuddy_panel_badge")'), "徽标应调用 workbuddy_panel_badge");
assert.ok(main.includes('tasks.push({ key: "tool:wb:run", source: "tool", tool: "workbuddy"'), "WorkBuddy 面板任务应进入后台浮窗");
assert.ok(main.includes('tasks.push({ key: "tool:wb:login", source: "tool", tool: "workbuddy"'), "WorkBuddy 登录等待应进入后台浮窗");

// 页面结构：vt-page-head + 使用方式 tip + vt-page-body.vt-stack + 可滚动主区（铁律 12/14/15）
const pageAt = main.indexOf('id="wbPage"');
const pageHeadEnd = main.indexOf("vt-page-body", pageAt);
const pageHead = main.slice(pageAt - 200, pageHeadEnd > pageAt ? pageHeadEnd : pageAt + 4000);
assert.ok(pageHead.includes("vt-page-head") && pageHead.includes("vt-tip-label\">使用方式"), "WorkBuddy 面板页头应为紧凑标题栏 + 使用方式提示");
assert.ok(pageHead.includes('class="wb-head-actions"') && pageHead.includes('id="wbRefresh"') && pageHead.includes('id="wbOpenPanel"') && pageHead.includes('id="wbOpenDir"'), "页头应保留刷新 / 网页面板 / 面板目录按钮");
assert.ok(main.includes('<div class="vt-page-body vt-stack wb-body">') && main.includes('<div class="wb-scroll" id="wbScroll">'), "主区域应使用 vt-page-body.vt-stack + 独立滚动容器 #wbScroll");
assert.ok(!main.slice(pageAt - 200, main.indexOf("mountWorkbuddyPanelPage", pageAt) > 0 ? main.indexOf("mountWorkbuddyPanelPage", pageAt) : pageAt + 2000).includes("vt-page-subtitle"), "WorkBuddy 面板不得使用多行 vt-page-subtitle");
assert.ok(/\.wb-scroll\s*\{[^}]*overflow-y:\s*auto/.test(css), "主滚动区应 overflow-y:auto");
assert.ok(css.includes(".wb-log-list") && /\.wb-log-list\s*\{[^}]*overflow-y:\s*auto/.test(css), "任务日志应有独立滚动区");
assert.ok(/\.wb-page \.btn-sm\s*\{[^}]*height:\s*30px/.test(css), "面板按钮统一 30px 高度");
assert.ok(/\.wb-hours-input,\s*\.wb-sel\s*\{[^}]*height:\s*30px/.test(css), "时段输入 / 并发下拉应与按钮同高 30px");

// 进程可视化：拓扑节点 + 指标 + 进程 / 目录 / 端口详情
for (const want of ["进程可视化", "本机 wb2api 进程", "本机网关端口", "127.0.0.1:", "launchd", "面板目录", "配置文件", "近期请求", "wbStatusHeadline"]) {
  assert.ok(main.includes(want), `缺少进程可视化内容：${want}`);
}

// 积分总览：总积分 / 今日领取积分 / 今日消耗积分（汇总卡片 + 纯逻辑 wbCreditsView）
for (const want of ["积分总览", "总积分", "今日领取积分", "今日消耗积分", "wbCreditsCard", "wbCreditsView", "wbCreditTotal", "wbCreditGained", "wbCreditConsumed"]) {
  assert.ok(main.includes(want), `缺少积分总览内容：${want}`);
}
assert.ok(wbRs.includes("balance_history?days=1") && wbRs.includes("credit_history?limit=1000"), "今日领取 / 消耗应读余额每日采样并回退积分变动明细");
assert.ok(wbRs.includes("pub fn sum_account_credits") && wbRs.includes("pub fn summarize_balance_history") && wbRs.includes("pub fn summarize_credit_history"), "Rust 缺少积分汇总函数");
assert.ok(wbRs.includes('"credits": credits') && wbRs.includes('"credits": empty_credits(&today)'), "状态 JSON 应始终带 credits 汇总");
// 积分总览只给汇总数字，不带账号 UID / 昵称
const creditsFns = wbRs.slice(wbRs.indexOf("pub fn empty_credits"), wbRs.indexOf("fn summarize_job"));
assert.ok(!creditsFns.includes("nickname") && !creditsFns.includes("uid"), "积分汇总不得输出账号昵称 / UID");

// API 命令接入
for (const cmd of [
  "workbuddy_panel_status",
  "workbuddy_panel_badge",
  "workbuddy_panel_login_start",
  "workbuddy_panel_login_poll",
  "workbuddy_panel_add_apikey",
  "workbuddy_panel_account_action",
  "workbuddy_panel_account_remove",
  "workbuddy_panel_set_schedule",
  "workbuddy_panel_run_task",
]) {
  assert.ok(main.includes(`invoke("${cmd}"`), `前端缺少命令调用 ${cmd}`);
  assert.ok(commandsRs.includes(`pub async fn ${cmd}(`), `commands.rs 缺少命令 ${cmd}`);
  assert.ok(libRs.includes(`commands::${cmd},`), `lib.rs 缺少命令注册 ${cmd}`);
}

// 删除账号：二次确认（两步弹窗 + 默认焦点在取消 + 后端必须 confirmed=true）
assert.ok(main.includes('id="wbModalOk"') && main.includes('id="wbModalCancel"') && main.includes("wbDeleteSteps"), "缺少删除确认弹窗结构");
assert.ok(main.includes('data-wb-act="delete-next"'), "删除确认弹窗缺少下一步 / 确认删除按钮");
assert.ok(main.includes('invoke("workbuddy_panel_account_remove", { uid: acc.uid, confirmed: true })'), "只有二次确认后才提交 confirmed=true");
assert.ok(main.includes("第 ${WB_STATE.delStep} / 2 步确认"), "删除弹窗应显示第 N / 2 步确认");
assert.ok(main.includes('box.querySelector("#wbModalCancel")?.focus?.()'), "删除确认默认焦点必须放在取消 / 返回");
assert.ok(wbRs.includes("if !confirmed {") && wbRs.includes("移除账号需要二次确认"), "Rust 侧也必须校验 confirmed=true");
assert.ok(wbRs.includes('format!("accounts/{}/remove", pct_encode(&uid))'), "移除走面板的 accounts/{uid}/remove");

// 自动成长计划：四项开关 + 时段 + 并发 + 立即执行
for (const k of ["travelEnabled", "activityEnabled", "checkinEnabled", "growthEnabled", "keepaliveEnabled", "webActivityEnabled"]) {
  assert.ok(main.includes(`data-wb-sch="\${esc(item.key)}"`) || main.includes(`data-wb-sch="${k}"`), `缺少排程开关 ${k}`);
}
assert.ok(main.includes('data-wb-act="schedule-all-on"') && main.includes("wbEnableAllPatch()"), "缺少一键开启自动成长计划");
assert.ok(main.includes('data-wb-run="growth_scan"') && main.includes('data-wb-run="growth_run"'), "缺少成长任务扫描 / 执行按钮");
assert.ok(main.includes('data-wb-act="run-all"') && main.includes("wbRunAllTasks"), "缺少立即全部执行");
assert.ok(main.includes('invoke("workbuddy_panel_set_schedule", { patch })'), "排程开关应调用 workbuddy_panel_set_schedule");
assert.ok(main.includes('invoke("workbuddy_panel_run_task", args)'), "立即执行应调用 workbuddy_panel_run_task");

// 添加账号：OAuth 授权链接 + 轮询 + 复制 / 浏览器打开 + API Key
assert.ok(main.includes('id="wbAuthUrl"') && main.includes('data-wb-act="login-copy"') && main.includes('data-wb-act="login-open"'), "添加账号弹窗缺少授权链接 / 复制 / 浏览器打开");
assert.ok(main.includes("wbStartAddPoll") && main.includes("wbPollLoginOnce") && main.includes("}, 3000)"), "缺少登录轮询（3 秒）");
assert.ok(main.includes("data-wb-tab=\"apikey\"") && main.includes('id="wbApiToken"'), "缺少 API Key 添加方式");
assert.ok(main.includes("不上传任何账号信息") && main.includes("不回显 api_key"), "界面应说明本机隐私边界");

// ---------- 3. 隐私边界（不能上传本机账号信息） ----------
assert.ok(wbRs.includes(".no_proxy()"), "本机 HTTP 客户端必须 no_proxy（不走系统代理）");
assert.ok(wbRs.includes("reqwest::redirect::Policy::none()"), "本机 HTTP 客户端不得跟随重定向");
assert.ok(wbRs.includes("pub fn local_base(port: u16) -> String") && wbRs.includes('format!("http://127.0.0.1:{}", port)'), "只允许访问 127.0.0.1");
// sanitize_account 白名单里没有 token_usage / model_costs / access_token
const sanitizeFn = wbRs.slice(wbRs.indexOf("pub fn sanitize_account"), wbRs.indexOf("pub fn sanitize_overview"));
assert.ok(!sanitizeFn.includes("token_usage") && !sanitizeFn.includes("model_costs") && !sanitizeFn.includes("access_token"), "状态白名单不得带 token_usage / model_costs / access_token");
// 状态输出不得出现 api_key 字段
const statusFn = wbRs.slice(wbRs.indexOf("pub fn status_for_dir"), wbRs.indexOf("pub fn badge_for_dir"));
assert.ok(!statusFn.includes('"api_key"') && !statusFn.includes("api_key\":"), "status_for_dir 输出不得含 api_key");
// 前端 invoke 参数不出现 api_key / apiKey（API Key 账号添加只传 accessToken）
assert.ok(main.includes('invoke("workbuddy_panel_add_apikey", {\n      accessToken: token,'), "添加 API Key 账号只传 accessToken，不传 api_key");
assert.ok(!/invoke\("workbuddy_panel_[a-z_]+",[^)]*apiKey/.test(main), "前端调用 workbuddy_panel_* 不得传 apiKey");
// 前端不直接读取面板 config.json（api_key 只在 Rust 侧）
assert.ok(!main.includes("workbuddy2api-panel/config.json") && !main.includes("config.json 里的 api_key"), "前端不直接读取面板 config.json");
// Rust 不打印 / 日志 api_key（任何打印行都不得引用 api_key；Debug 已脱敏）
for (const line of wbRs.split("\n")) {
  if (/\b(e?println!)!?\(/.test(line)) assert.ok(!/api_key|cfg\.api|panel_cfg/.test(line), `Rust 打印行不得带 api_key：${line.trim()}`);
}
assert.ok(wbRs.includes("impl std::fmt::Debug for PanelConfig") && wbRs.includes("<redacted>"), "PanelConfig 的 Debug 必须脱敏 api_key");
// 公开仓库测试 / 冒烟只用假账号数据
assert.ok(wbRs.includes("11111111"), "单测使用假 UID");
assert.ok(smoke.includes("演示账号甲") && smoke.includes("fake0000"), "冒烟使用假 UID");
assert.ok(!smoke.includes("{{" + "ACCOUNT_"), "冒烟桩不得留真实账号占位符");

// ---------- 4. 配置字段 / 冒烟 / 文档守卫 ----------
assert.ok(configRs.includes("pub workbuddy_panel_dir: Option<String>") && configRs.includes("workbuddyPanelDir"), "forge-config 应支持 workbuddyPanelDir 覆盖（可选）");
assert.ok(smoke.includes("def run_workbuddy_panel_smoke") && smoke.includes("run_workbuddy_panel_smoke(browser, url, shot)"), "scripts/ui_smoke.py 应运行 WorkBuddy 管理面板冒烟");
assert.ok(smoke.includes('case "workbuddy_panel_status"') && smoke.includes('case "workbuddy_panel_set_schedule"') && smoke.includes('case "workbuddy_panel_account_remove"'), "冒烟缺少 workbuddy_panel_* 桩");
assert.ok(smoke.includes("WorkBuddy 管理面板入口应在侧栏底部任务中心上方"), "冒烟应校验入口在任务中心上方");
assert.ok(smoke.includes("删除确认框默认焦点必须在「取消」"), "冒烟应校验删除确认默认焦点");
assert.ok(smoke.includes("已添加 新加的演示号") && smoke.includes("ck_demo_secret_token"), "冒烟应覆盖 OAuth 添加 + API Key 添加不回显");
assert.ok(smoke.includes("credits:") && smoke.includes("wbCreditTotal") && smoke.includes("今日领取积分") && smoke.includes("今日消耗积分"), "冒烟桩 / 断言应覆盖积分总览");

console.log("workbuddy-panel tests passed");
