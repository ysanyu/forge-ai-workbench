//! 侧栏「WorkBuddy 管理面板」：查看本机 WorkBuddy2API（wb2api）面板目录与 127.0.0.1:<port> 网关，
//! 提供进程可视化、账号池管理（添加 / 移除二次确认 / 暂停恢复 / 签到）与自动成长计划排程
//! （自动签到 + 连登兑换 / 抽奖、每日活跃上报、猫猫旅行、自动完成成长计划任务）。
//!
//! 隐私与边界（硬约束）：
//! - 只读本机面板目录（默认自动发现 `~/WorkBuddy/*/workbuddy2api-panel`，可用本机
//!   forge-config.json 的 `workbuddyPanelDir` 覆盖），HTTP 只访问 `127.0.0.1:<port>`
//!   （客户端 `.no_proxy()` + 不跟随重定向），绝不上传任何账号信息。
//! - 面板 `api_key` 只从本机 `config.json` 读取，只作为本机 Panel API 的 Bearer 头；
//!   不写日志、不进命令返回值，状态 JSON 只白名单挑选字段（不含 token_usage / 凭证）。
//! - 账号昵称 / UID / 凭证只在本机界面展示；单元测试与文档只用假数据。

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const DEFAULT_PORT: u16 = 7863;
pub const PANEL_DIR_NAME: &str = "workbuddy2api-panel";
pub const CONFIG_FILE: &str = "config.json";
pub const LAUNCHD_LABEL: &str = "com.workbuddy.wb2api";

/// 面板地址：只允许本机回环地址（api_key 绝不出本机）。
pub fn local_base(port: u16) -> String {
    format!("http://127.0.0.1:{}", port)
}

/// 面板配置（只在本模块内部使用；Debug 不打印 api_key）。
#[derive(Clone)]
pub struct PanelConfig {
    pub dir: PathBuf,
    pub api_key: String,
    pub port: u16,
}

impl std::fmt::Debug for PanelConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelConfig")
            .field("dir", &self.dir)
            .field("port", &self.port)
            .field("api_key", &if self.api_key.is_empty() { "<empty>" } else { "<redacted>" })
            .finish()
    }
}

impl PanelConfig {
    pub fn base(&self) -> String {
        local_base(self.port)
    }
}

// ---------------------------------------------------------------------------
// 目录发现 / 配置读取
// ---------------------------------------------------------------------------

/// 解析 `listen` 字段得到端口号（`127.0.0.1:7863` / `:7863` / `0.0.0.0:7863` / IPv6 `[::1]:7863`）。
pub fn parse_listen_port(listen: &str) -> Option<u16> {
    let s = listen.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((_, tail)) = s.rsplit_once(':') {
        let p = tail.trim().trim_end_matches(']');
        if let Ok(n) = p.parse::<u16>() {
            return if n > 0 { Some(n) } else { None };
        }
        return None;
    }
    if let Ok(n) = s.parse::<u16>() {
        return if n > 0 { Some(n) } else { None };
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn dir_looks_like_panel(p: &Path) -> bool {
    p.is_dir() && (p.join(CONFIG_FILE).is_file() || p.join("wb2api").is_file())
}

fn newest_key(p: &Path) -> SystemTime {
    std::fs::metadata(p.join(CONFIG_FILE))
        .and_then(|m| m.modified())
        .or_else(|_| std::fs::metadata(p).and_then(|m| m.modified()))
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// 在指定 home 下发现面板目录（便于单测）：
/// 1. 显式设置（forge-config.json 的 `workbuddyPanelDir`）优先；
/// 2. `~/WorkBuddy/*/workbuddy2api-panel`（多个时取 config.json 最新的）；
/// 3. `~/workbuddy2api-panel` / `~/Documents/workbuddy2api-panel`。
pub fn find_panel_dir_in(home: &Path, explicit: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_dir() {
            return Some(p);
        }
    }
    let mut found: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(home.join("WorkBuddy")) {
        for ent in rd.flatten() {
            let cand = ent.path().join(PANEL_DIR_NAME);
            if dir_looks_like_panel(&cand) {
                found.push(cand);
            }
        }
    }
    for extra in [home.join(PANEL_DIR_NAME), home.join("Documents").join(PANEL_DIR_NAME)] {
        if dir_looks_like_panel(&extra) {
            found.push(extra);
        }
    }
    found.sort_by(|a, b| newest_key(b).cmp(&newest_key(a)).then_with(|| a.cmp(b)));
    found.into_iter().next()
}

pub fn find_panel_dir(explicit: Option<&str>) -> Option<PathBuf> {
    let home = home_dir()?;
    find_panel_dir_in(&home, explicit)
}

/// 读取面板 `config.json`：取 api_key 与监听端口（端口只用于本机回环请求）。
pub fn read_panel_config(dir: &Path) -> Result<PanelConfig, String> {
    let path = dir.join(CONFIG_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "读取面板配置失败（{}）：{}。请确认这是 workbuddy2api-panel 目录，且 config.json 存在可读。",
            path.display(),
            e
        )
    })?;
    let data: Value = serde_json::from_str(&text)
        .map_err(|e| format!("面板 config.json 不是合法 JSON（{}）：{}", path.display(), e))?;
    let api_key = data
        .get("api_key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let listen = data
        .get("listen")
        .and_then(Value::as_str)
        .or_else(|| data.pointer("/config/listen").and_then(Value::as_str))
        .unwrap_or("");
    let port = parse_listen_port(listen).unwrap_or(DEFAULT_PORT);
    Ok(PanelConfig {
        dir: dir.to_path_buf(),
        api_key,
        port,
    })
}

// ---------------------------------------------------------------------------
// 本机 HTTP 客户端
// ---------------------------------------------------------------------------

/// 只连本机的 HTTP 客户端：不走代理、不跟随重定向、短连接超时。
fn local_client(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(timeout)
        .connect_timeout(Duration::from_millis(600))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("无法创建本机网络客户端：{}", e))
}

fn clip(s: &str, max: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    let t = clean.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let cut: String = t.chars().take(max).collect();
    format!("{}…", cut)
}

fn pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[derive(Debug)]
pub enum ApiError {
    Unreachable(String),
    Status(u16, String),
    BadResponse(String),
}

impl ApiError {
    pub fn user_message(&self, cfg: &PanelConfig) -> String {
        match self {
            ApiError::Unreachable(e) => format!(
                "连接不上本机 wb2api 面板（127.0.0.1:{}）：{}。请确认网关正在运行（例如双击面板目录里的「启动常驻服务.command」），再点「刷新」。",
                cfg.port,
                clip(e, 140)
            ),
            ApiError::Status(401, _) => format!(
                "面板 API 密钥无效：请确认 {} 里的 api_key 与正在运行的 wb2api 一致。",
                cfg.dir.join(CONFIG_FILE).display()
            ),
            ApiError::Status(404, _) => "面板不支持这个操作（HTTP 404）：当前 wb2api 版本可能较旧，请更新面板后重试。".to_string(),
            ApiError::Status(_, m) => format!("wb2api 面板返回错误：{}", clip(m, 220)),
            ApiError::BadResponse(m) => format!("wb2api 面板返回了无法解析的内容：{}", clip(m, 160)),
        }
    }
}

fn api_call(
    cfg: &PanelConfig,
    method: reqwest::Method,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<Value, ApiError> {
    let url = format!("{}/panel/api/{}", cfg.base(), path.trim_start_matches('/'));
    let client = local_client(timeout).map_err(ApiError::Unreachable)?;
    let mut req = client.request(method, &url);
    if !cfg.api_key.is_empty() {
        req = req.bearer_auth(&cfg.api_key);
    }
    if let Some(b) = body {
        req = req.json(b);
    }
    let resp = req.send().map_err(|e| ApiError::Unreachable(e.to_string()))?;
    let status = resp.status().as_u16();
    let text = resp.text().unwrap_or_default();
    if status == 401 {
        return Err(ApiError::Status(401, "未授权".to_string()));
    }
    let data: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let msg = data
            .get("error")
            .and_then(Value::as_str)
            .or_else(|| data.get("message").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| format!("HTTP {}：{}", status, clip(&text, 120)));
        return Err(ApiError::Status(status, msg));
    }
    if data.is_null() && !text.trim().is_empty() {
        return Err(ApiError::BadResponse(format!("HTTP {}：{}", status, clip(&text, 120))));
    }
    Ok(data)
}

/// 轻量健康检查：GET /healthz（不需要 api_key）。
pub fn check_health(port: u16) -> Value {
    let client = match local_client(Duration::from_millis(1500)) {
        Ok(c) => c,
        Err(e) => {
            return json!({ "running": false, "portOpen": false, "error": e });
        }
    };
    let url = format!("{}/healthz", local_base(port));
    match client.get(&url).send() {
        Ok(resp) if resp.status().is_success() => {
            let data: Value = resp.json().unwrap_or(Value::Null);
            json!({
                "running": true,
                "portOpen": true,
                "healthy": data.get("healthy").and_then(Value::as_i64),
                "total": data.get("total").and_then(Value::as_i64),
                "realmServable": data.get("realm_servable").cloned().unwrap_or(Value::Null),
                "service": data.get("service").and_then(Value::as_str).unwrap_or(""),
            })
        }
        Ok(resp) => json!({
            "running": false,
            "portOpen": true,
            "httpStatus": resp.status().as_u16(),
            "error": format!(
                "本机 127.0.0.1:{} 有响应，但不是 wb2api 的 /healthz（HTTP {}）：端口可能被其它程序占用。",
                port,
                resp.status().as_u16()
            )
        }),
        Err(e) => json!({
            "running": false,
            "portOpen": false,
            "error": format!(
                "127.0.0.1:{} 连接不上（wb2api 网关未运行）：{}",
                port,
                clip(&e.to_string(), 120)
            )
        }),
    }
}

// ---------------------------------------------------------------------------
// 本机进程信息（进程可视化）
// ---------------------------------------------------------------------------

#[cfg(unix)]
fn run_cmd(program: &str, args: &[&str]) -> Option<String> {
    let candidates = [
        program.to_string(),
        format!("/usr/sbin/{}", program),
        format!("/usr/bin/{}", program),
        format!("/bin/{}", program),
        format!("/sbin/{}", program),
    ];
    for c in candidates {
        if let Ok(out) = std::process::Command::new(&c).args(args).output() {
            if out.status.success() {
                return Some(String::from_utf8_lossy(&out.stdout).to_string());
            }
        }
    }
    None
}

#[cfg(unix)]
fn launchd_info() -> Value {
    let plist = home_dir()
        .map(|h| h.join("Library/LaunchAgents").join(format!("{}.plist", LAUNCHD_LABEL)))
        .map(|p| p.is_file())
        .unwrap_or(false);
    let uid = run_cmd("id", &["-u"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let mut loaded = false;
    let mut state = String::new();
    let mut pid: Option<i64> = None;
    if !uid.is_empty() {
        let domain = format!("gui/{}/{}", uid, LAUNCHD_LABEL);
        if let Some(out) = run_cmd("launchctl", &["print", &domain]) {
            loaded = true;
            for line in out.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("state = ") {
                    state = rest.trim().to_string();
                } else if let Some(rest) = t.strip_prefix("pid = ") {
                    pid = rest.trim().parse::<i64>().ok();
                }
            }
        }
    }
    json!({
        "label": LAUNCHD_LABEL,
        "plist": plist,
        "loaded": loaded,
        "state": state,
        "pid": pid,
    })
}

/// 通过 `lsof` + `ps` 找到监听该端口的本机进程（只读信息，不修改进程）。
#[cfg(unix)]
pub fn process_info(port: u16) -> Value {
    let port_arg = format!("-iTCP:{}", port);
    let pids = run_cmd("lsof", &["-nP", &port_arg, "-sTCP:LISTEN", "-t"])
        .map(|s| {
            s.lines()
                .filter_map(|l| l.trim().parse::<u32>().ok())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let launchd = launchd_info();
    let Some(pid) = pids.first().copied() else {
        return json!({
            "available": true,
            "pid": null,
            "launchd": launchd,
        });
    };
    let pid_s = pid.to_string();
    let mut ppid: Option<u32> = None;
    let mut cpu: f64 = 0.0;
    let mut mem: f64 = 0.0;
    let mut rss_kb: u64 = 0;
    let mut elapsed = String::new();
    let mut command = String::new();
    if let Some(out) = run_cmd(
        "ps",
        &["-o", "pid=,ppid=,pcpu=,pmem=,rss=,etime=,command=", "-p", &pid_s],
    ) {
        if let Some(line) = out.lines().find(|l| !l.trim().is_empty()) {
            let mut it = line.split_whitespace();
            let _p = it.next();
            ppid = it.next().and_then(|v| v.parse().ok());
            cpu = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            mem = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            rss_kb = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            elapsed = it.next().unwrap_or("").to_string();
            command = it.collect::<Vec<_>>().join(" ");
        }
    }
    let started_at = run_cmd("ps", &["-o", "lstart=", "-p", &pid_s])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let parent = ppid
        .and_then(|pp| run_cmd("ps", &["-o", "comm=", "-p", &pp.to_string()]))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    json!({
        "available": true,
        "pid": pid,
        "ppid": ppid,
        "parent": parent,
        "cpuPercent": (cpu * 10.0).round() / 10.0,
        "memPercent": (mem * 10.0).round() / 10.0,
        "rssKb": rss_kb,
        "memMb": ((rss_kb as f64) / 1024.0 * 10.0).round() / 10.0,
        "elapsed": elapsed,
        "startedAt": started_at,
        "command": clip(&command, 300),
        "launchd": launchd,
    })
}

#[cfg(not(unix))]
pub fn process_info(_port: u16) -> Value {
    json!({ "available": false })
}

// ---------------------------------------------------------------------------
// 本地文件信息
// ---------------------------------------------------------------------------

fn fmt_time(t: SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Local> = t.into();
    dt.format("%Y-%m-%d %H:%M:%S").to_string()
}

fn file_meta(path: &Path) -> Value {
    match std::fs::metadata(path) {
        Ok(m) => json!({
            "exists": true,
            "size": m.len(),
            "modified": m.modified().map(fmt_time).unwrap_or_default(),
        }),
        Err(_) => json!({ "exists": false, "size": 0, "modified": "" }),
    }
}

pub fn local_files(dir: &Path) -> Value {
    let auths_dir = dir.join("auths");
    let auth_count = std::fs::read_dir(&auths_dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    name.ends_with(".json") && !name.ends_with(".bak")
                })
                .count()
        })
        .unwrap_or(0);
    let task_runs: Value = std::fs::read_to_string(dir.join("data/task-runs.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    json!({
        "config": file_meta(&dir.join(CONFIG_FILE)),
        "state": file_meta(&dir.join("data/state.json")),
        "authCount": auth_count,
        "taskRuns": task_runs,
        "outLog": file_meta(&dir.join("launchd.out.log")),
        "errLog": file_meta(&dir.join("launchd.err.log")),
        "gatewayLog": file_meta(&dir.join("gateway.log")),
        "hasBinary": dir.join("wb2api").is_file(),
    })
}

// ---------------------------------------------------------------------------
// 面板数据归一化（白名单挑选字段，杜绝凭证 / token 外泄到状态 JSON）
// ---------------------------------------------------------------------------

fn str_or(v: &Value, default: &str) -> String {
    v.as_str().unwrap_or(default).to_string()
}

fn u64_hours(v: &Value, default: &[u32]) -> Vec<u32> {
    let arr = v.as_array().cloned().unwrap_or_default();
    let mut out: Vec<u32> = arr
        .iter()
        .filter_map(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.trim().parse::<u64>().ok())))
        .filter(|n| *n < 24)
        .map(|n| n as u32)
        .collect();
    if out.is_empty() {
        out = default.to_vec();
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// 从 panel config（GET /panel/api/config 的 `config` 对象）提取排程设置。
pub fn normalize_schedule(cfg: &Value) -> Value {
    let s = cfg
        .get("schedule")
        .or_else(|| cfg.pointer("/config/schedule"))
        .cloned()
        .unwrap_or(Value::Null);
    let b = |k: &str, d: bool| s.get(k).and_then(Value::as_bool).unwrap_or(d);
    json!({
        "checkinEnabled": b("checkin_enabled", true),
        "checkinHours": u64_hours(&s["checkin_hours"], &[9, 21]),
        "travelEnabled": b("travel_enabled", false),
        "travelHours": u64_hours(&s["travel_hours"], &[9, 21]),
        "activityEnabled": b("activity_enabled", false),
        "activityHours": u64_hours(&s["activity_hours"], &[10]),
        "webActivityEnabled": b("web_activity_enabled", false),
        "growthEnabled": b("growth_enabled", false),
        "growthHours": u64_hours(&s["growth_hours"], &[11]),
        "growthConcurrency": s.get("growth_concurrency").and_then(Value::as_u64).unwrap_or(1).clamp(1, 3),
        "keepaliveEnabled": b("keepalive_enabled", false),
        "keepaliveHours": u64_hours(&s["keepalive_hours"], &[22]),
        "includeDisabledInTasks": b("include_disabled_in_tasks", false),
        "taskSweepEnabled": b("task_sweep_enabled", true),
        "balanceRefreshEnabled": b("balance_refresh_enabled", true),
    })
}

/// 白名单映射账号条目（去掉 token_usage / model_costs / 凭证等）。
pub fn sanitize_account(a: &Value) -> Value {
    let num = |k: &str| a.get(k).and_then(Value::as_i64).unwrap_or(0);
    let flag = |k: &str| a.get(k).and_then(Value::as_bool).unwrap_or(false);
    let until = str_or(&a["until"], "");
    let until = if until.starts_with("0001-") { String::new() } else { until };
    let breaker_until = str_or(&a["breaker_until"], "");
    let breaker_until = if breaker_until.starts_with("0001-") { String::new() } else { breaker_until };
    let degrade_until = str_or(&a["degrade_until"], "");
    let degrade_until = if degrade_until.starts_with("0001-") { String::new() } else { degrade_until };
    let last_err = str_or(&a["last_err"], "");
    let last_err = if last_err.starts_with("0001-") { String::new() } else { last_err };
    json!({
        "uid": str_or(&a["uid"], ""),
        "nickname": str_or(&a["nickname"], ""),
        "realm": str_or(&a["realm"], "cn"),
        "credits": a.get("credits").and_then(Value::as_i64),
        "creditsTotal": a.get("credits_total").and_then(Value::as_i64).unwrap_or(0),
        "creditsRaw": a.get("credits_raw").and_then(Value::as_i64).unwrap_or(0),
        "cooling": flag("cooling"),
        "until": until,
        "breakerUntil": breaker_until,
        "degradeUntil": degrade_until,
        "disabled": flag("disabled"),
        "paused": flag("paused"),
        "checkinDone": flag("checkin_done"),
        "successCount": num("success_count"),
        "lastSuccess": str_or(&a["last_success"], ""),
        "lastErr": last_err,
        "inFlight": num("in_flight"),
        "consecutiveFails": num("consecutive_fails"),
        "sessionDeadFails": num("session_dead_fails"),
        "earliestExpiry": str_or(&a["credits_earliest_expiry"], ""),
        "earliestRemaining": a.get("credits_earliest_remaining").and_then(Value::as_i64).unwrap_or(0),
        "enterprise": flag("enterprise"),
        "apiKey": flag("api_key"),
        "reserveBlocked": flag("reserve_blocked"),
    })
}

/// 从 overview 提取池统计（不含任何账号敏感字段）。
pub fn sanitize_overview(o: &Value) -> Value {
    let i = |k: &str| o.get(k).and_then(Value::as_i64).unwrap_or(0);
    let upd = o.get("update").cloned().unwrap_or(Value::Null);
    let upd_out = if upd.is_null() {
        Value::Null
    } else {
        json!({
            "currentVersion": str_or(&upd["current_version"], ""),
            "latestVersion": str_or(&upd["latest_version"], ""),
            "updateAvailable": upd.get("update_available").and_then(Value::as_bool).unwrap_or(false),
        })
    };
    json!({
        "total": i("total"),
        "healthy": i("healthy"),
        "cooling": i("cooling"),
        "disabled": i("disabled"),
        "paused": i("paused"),
        "inFlight": i("in_flight_full"),
        "stickySessions": i("sticky_sessions"),
        "authRequired": o.get("auth_required").and_then(Value::as_bool).unwrap_or(false),
        "version": str_or(&o["version"], ""),
        "uptimeSec": i("uptime_sec"),
        "balanceRefreshedAt": str_or(&o["balance_refreshed_at"], ""),
        "update": upd_out,
    })
}

/// 积分总览的初始空结构（只放汇总数字，不带任何账号 UID / 昵称）。
pub fn empty_credits(day: &str) -> Value {
    json!({
        "day": day,
        "total": Value::Null,
        "totalEver": Value::Null,
        "todayGained": Value::Null,
        "todayConsumed": Value::Null,
        "accounts": 0,
        "source": "",
        "error": "",
    })
}

/// 总积分 = 各账号当前可用积分（`credits`）合计；累计总积分 = 各账号 `credits_total` 合计（-1 表示不限，不计）。
/// 返回 `(当前合计, 累计合计, 有余额数字的账号数)`。
pub fn sum_account_credits(accounts: &[Value]) -> (i64, i64, u64) {
    let mut total = 0i64;
    let mut ever = 0i64;
    let mut n = 0u64;
    for a in accounts {
        if let Some(c) = a.get("credits").and_then(Value::as_i64) {
            total += c;
            n += 1;
        }
        if let Some(t) = a.get("credits_total").and_then(Value::as_i64) {
            if t > 0 {
                ever += t;
            }
        }
    }
    (total, ever, n)
}

/// 从 `GET /panel/api/balance_history?days=1` 汇总今日领取 / 今日消耗。
/// 结构：`{ now, series: [{ daily: [{ day, gained, consumed }] }] }`；只认 `day == 今日` 的行。
/// 没有 `series` 数组或 `ok: false` 时返回 `None`（交给 credit_history 兜底）。
pub fn summarize_balance_history(v: &Value, fallback_day: &str) -> Option<(String, i64, i64)> {
    if v.get("ok").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let series = v.get("series")?.as_array()?;
    let now = str_or(&v["now"], "");
    let day = match now.get(..10) {
        Some(d) if d.len() == 10 && d.as_bytes()[4] == b'-' => d.to_string(),
        _ => fallback_day.to_string(),
    };
    let mut gained = 0i64;
    let mut consumed = 0i64;
    for s in series {
        if let Some(daily) = s.get("daily").and_then(Value::as_array) {
            for d in daily {
                if str_or(&d["day"], "") == day {
                    gained += d.get("gained").and_then(Value::as_i64).unwrap_or(0).max(0);
                    consumed += d.get("consumed").and_then(Value::as_i64).unwrap_or(0).max(0);
                }
            }
        }
    }
    Some((day, gained, consumed))
}

/// 兜底：从 `GET /panel/api/credit_history?limit=1000` 按 `time` 日期汇总今日积分变动。
/// `delta > 0` 记领取，`delta < 0` 记消耗；没有 `entries` 数组返回 `None`。
pub fn summarize_credit_history(v: &Value, day: &str) -> Option<(i64, i64)> {
    let entries = v.get("entries")?.as_array()?;
    let mut gained = 0i64;
    let mut consumed = 0i64;
    for e in entries {
        let time = str_or(&e["time"], "");
        if time.get(..10) != Some(day) {
            continue;
        }
        let delta = e.get("delta").and_then(Value::as_i64).unwrap_or(0);
        if delta > 0 {
            gained += delta;
        } else if delta < 0 {
            consumed += -delta;
        }
    }
    Some((gained, consumed))
}

fn summarize_job(job: &Value) -> Value {
    let results = job.get("results").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut done = 0u64;
    let mut error = 0u64;
    let mut skipped = 0u64;
    let mut other = 0u64;
    let mut problems: Vec<Value> = Vec::new();
    for r in &results {
        let st = str_or(&r["status"], "");
        match st.as_str() {
            "done" => done += 1,
            "error" => error += 1,
            "skipped" => skipped += 1,
            _ => other += 1,
        }
        if (st == "error" || st == "claim_pending") && problems.len() < 6 {
            problems.push(json!({
                "taskCode": str_or(&r["task_code"], ""),
                "status": st,
                "message": clip(&str_or(&r["message"], ""), 160),
            }));
        }
    }
    json!({
        "id": str_or(&job["id"], ""),
        "uid": str_or(&job["uid"], ""),
        "nickname": str_or(&job["nickname"], ""),
        "realm": str_or(&job["realm"], "cn"),
        "trigger": str_or(&job["trigger"], ""),
        "status": str_or(&job["status"], ""),
        "startedAt": str_or(&job["started_at"], ""),
        "finishedAt": str_or(&job["finished_at"], ""),
        "completed": job.get("completed").and_then(Value::as_u64).unwrap_or(0),
        "total": job.get("total").and_then(Value::as_u64).unwrap_or(0),
        "currentTask": str_or(&job["current_task"], ""),
        "message": clip(&str_or(&job["message"], ""), 200),
        "summary": { "done": done, "error": error, "skipped": skipped, "other": other },
        "problems": problems,
    })
}

fn summarize_queue(q: &Value) -> Value {
    let items = q.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let total = items.len();
    let done = items
        .iter()
        .filter(|it| {
            matches!(
                str_or(&it["status"], "").as_str(),
                "done" | "error" | "skipped" | "awaiting_progress" | "claim_pending"
            )
        })
        .count();
    let mapped: Vec<Value> = items
        .iter()
        .take(60)
        .map(|it| {
            json!({
                "uid": str_or(&it["uid"], ""),
                "nickname": str_or(&it["nickname"], ""),
                "code": str_or(&it["code"], ""),
                "title": str_or(&it["title"], ""),
                "kind": str_or(&it["kind"], ""),
                "status": str_or(&it["status"], ""),
                "message": clip(&str_or(&it["message"], ""), 160),
            })
        })
        .collect();
    json!({
        "running": q.get("running").and_then(Value::as_bool).unwrap_or(false),
        "started": q.get("started").and_then(Value::as_bool).unwrap_or(false),
        "seq": q.get("seq").and_then(Value::as_i64).unwrap_or(0),
        "conc": q.get("conc").and_then(Value::as_i64).unwrap_or(0),
        "startedAt": str_or(&q["started_at"], ""),
        "total": q.get("total").and_then(Value::as_u64).unwrap_or(total as u64),
        "done": done,
        "items": mapped,
    })
}

fn summarize_logs(logs: &Value) -> (Vec<Value>, Vec<Value>) {
    let entries = logs.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut task: Vec<Value> = Vec::new();
    let mut warn: Vec<Value> = Vec::new();
    for e in &entries {
        let ch = str_or(&e["ch"], "");
        let text = str_or(&e["text"], "");
        let item = json!({
            "ts": str_or(&e["ts"], ""),
            "ch": ch,
            "text": clip(&text, 240),
        });
        if ch == "task" {
            task.push(item);
        } else if ch == "sys" && (text.contains("WARN") || text.contains("ERROR") || text.contains("失败")) {
            warn.push(item);
        }
    }
    if task.len() > 40 {
        task = task.split_off(task.len() - 40);
    }
    if warn.len() > 10 {
        warn = warn.split_off(warn.len() - 10);
    }
    (task, warn)
}

fn pick_fields(data: &Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    if let Some(obj) = data.as_object() {
        for k in keys {
            if let Some(v) = obj.get(*k) {
                if !v.is_null() {
                    out.insert((*k).to_string(), v.clone());
                }
            }
        }
    }
    Value::Object(out)
}

// ---------------------------------------------------------------------------
// 状态快照（进程可视化）
// ---------------------------------------------------------------------------

/// 组装某面板目录的完整状态快照。找不到目录 / 配置错误时也返回结构化错误（不 panic）。
pub fn status_for_dir(dir: Option<&Path>, explicit_error: Option<&str>) -> Value {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let Some(dir) = dir else {
        return json!({
            "ok": false,
            "found": false,
            "panelDir": "",
            "configPath": "",
            "port": DEFAULT_PORT,
            "baseUrl": local_base(DEFAULT_PORT),
            "panelUrl": format!("{}/panel/", local_base(DEFAULT_PORT)),
            "running": false,
            "error": explicit_error.unwrap_or("没有找到 workbuddy2api-panel 目录：默认自动查找 ~/WorkBuddy/*/workbuddy2api-panel；如需指定目录，可在本机 forge-config.json 里设置 workbuddyPanelDir。"),
            "files": null,
            "accounts": [],
            "schedule": normalize_schedule(&Value::Null),
            "jobs": [],
            "queue": summarize_queue(&Value::Null),
            "logs": [],
            "warnLogs": [],
            "errors": [],
            "credits": empty_credits(&today),
        });
    };
    let dir_s = dir.to_string_lossy().to_string();
    let cfg = match read_panel_config(dir) {
        Ok(c) => c,
        Err(e) => {
            return json!({
                "ok": false,
                "found": true,
                "panelDir": dir_s,
                "configPath": dir.join(CONFIG_FILE).display().to_string(),
                "port": DEFAULT_PORT,
                "baseUrl": local_base(DEFAULT_PORT),
                "panelUrl": format!("{}/panel/", local_base(DEFAULT_PORT)),
                "running": false,
                "error": e,
                "files": local_files(dir),
                "accounts": [],
                "schedule": normalize_schedule(&Value::Null),
                "jobs": [],
                "queue": summarize_queue(&Value::Null),
                "logs": [],
                "warnLogs": [],
                "errors": [],
                "credits": empty_credits(&today),
            });
        }
    };
    let health = check_health(cfg.port);
    let running = health.get("running").and_then(Value::as_bool).unwrap_or(false);
    let process = process_info(cfg.port);
    let files = local_files(dir);
    let mut errors: Vec<String> = Vec::new();
    let mut accounts: Vec<Value> = Vec::new();
    let mut overview = Value::Null;
    let mut schedule = normalize_schedule(&Value::Null);
    let mut jobs: Vec<Value> = Vec::new();
    let mut queue = summarize_queue(&Value::Null);
    let mut logs: Vec<Value> = Vec::new();
    let mut warn_logs: Vec<Value> = Vec::new();
    let mut metrics = Value::Null;
    let mut version = String::new();
    let mut uptime_sec: i64 = 0;
    let mut credits = empty_credits(&today);

    if running {
        match api_call(&cfg, reqwest::Method::GET, "overview", None, Duration::from_secs(4)) {
            Ok(ov) => {
                version = str_or(&ov["version"], "");
                uptime_sec = ov.get("uptime_sec").and_then(Value::as_i64).unwrap_or(0);
                overview = sanitize_overview(&ov);
                if let Some(arr) = ov.get("accounts").and_then(Value::as_array) {
                    let (total, total_ever, _) = sum_account_credits(arr);
                    credits["total"] = json!(total);
                    credits["totalEver"] = json!(total_ever);
                    credits["accounts"] = json!(arr.len());
                    accounts = arr.iter().map(sanitize_account).collect();
                }
            }
            Err(e) => errors.push(e.user_message(&cfg)),
        }
        // 今日领取 / 今日消耗：优先余额每日采样（balance_history?days=1，按今日 daily 的 gained/consumed 汇总），
        // 失败再回退积分变动明细（credit_history?limit=1000，delta 正负汇总）。只取汇总数字，不带账号信息。
        match api_call(&cfg, reqwest::Method::GET, "balance_history?days=1", None, Duration::from_secs(4)) {
            Ok(bh) => {
                if let Some((day, gained, consumed)) = summarize_balance_history(&bh, &today) {
                    credits["day"] = json!(day);
                    credits["todayGained"] = json!(gained);
                    credits["todayConsumed"] = json!(consumed);
                    credits["source"] = json!("balance_history");
                }
            }
            Err(_) => {}
        }
        if credits["source"].as_str().unwrap_or("").is_empty() {
            match api_call(&cfg, reqwest::Method::GET, "credit_history?limit=1000", None, Duration::from_secs(4)) {
                Ok(ch) => {
                    let day = credits["day"].as_str().unwrap_or(&today).to_string();
                    if let Some((gained, consumed)) = summarize_credit_history(&ch, &day) {
                        credits["todayGained"] = json!(gained);
                        credits["todayConsumed"] = json!(consumed);
                        credits["source"] = json!("credit_history");
                    } else {
                        credits["error"] = json!("读不到今日积分记录：面板返回的积分历史格式不符合预期。");
                    }
                }
                Err(e) => {
                    credits["error"] = json!(format!("读不到今日积分记录：{}", clip(&e.user_message(&cfg), 160)));
                }
            }
        }
        match api_call(&cfg, reqwest::Method::GET, "config", None, Duration::from_secs(4)) {
            Ok(d) => {
                let inner = d.get("config").cloned().unwrap_or(d);
                schedule = normalize_schedule(&inner);
            }
            Err(e) => errors.push(e.user_message(&cfg)),
        }
        match api_call(&cfg, reqwest::Method::GET, "request_metrics?recent=0", None, Duration::from_secs(4)) {
            Ok(m) => {
                metrics = json!({
                    "completed": m.get("completed").and_then(Value::as_i64).unwrap_or(0),
                    "inFlight": m.get("in_flight").and_then(Value::as_i64).unwrap_or(0),
                    "succeeded": m.get("succeeded").and_then(Value::as_i64).unwrap_or(0),
                    "failed": m.get("failed").and_then(Value::as_i64).unwrap_or(0),
                    "successRate": m.get("success_rate").and_then(Value::as_f64).unwrap_or(0.0),
                    "avgDurationMs": m.get("avg_duration_ms").and_then(Value::as_f64).unwrap_or(0.0),
                    "archiveFiles": m.pointer("/archive/files").and_then(Value::as_i64).unwrap_or(0),
                    "archiveBytes": m.pointer("/archive/bytes").and_then(Value::as_i64).unwrap_or(0),
                });
            }
            Err(_) => {}
        }
        match api_call(&cfg, reqwest::Method::GET, "tasks/jobs", None, Duration::from_secs(4)) {
            Ok(d) => {
                let all = d.get("jobs").and_then(Value::as_array).cloned().unwrap_or_default();
                let n = all.len();
                let start = n.saturating_sub(8);
                jobs = all[start..].iter().map(summarize_job).collect();
            }
            Err(_) => {}
        }
        match api_call(&cfg, reqwest::Method::GET, "tasks/queue", None, Duration::from_secs(4)) {
            Ok(q) => queue = summarize_queue(&q),
            Err(_) => {}
        }
        match api_call(&cfg, reqwest::Method::GET, "logs", None, Duration::from_secs(4)) {
            Ok(l) => {
                let (t, w) = summarize_logs(&l);
                logs = t;
                warn_logs = w;
            }
            Err(_) => {}
        }
    }

    json!({
        "ok": true,
        "found": true,
        "panelDir": dir_s,
        "configPath": dir.join(CONFIG_FILE).display().to_string(),
        "port": cfg.port,
        "baseUrl": local_base(cfg.port),
        "panelUrl": format!("{}/panel/", local_base(cfg.port)),
        "running": running,
        "health": health,
        "process": process,
        "files": files,
        "overview": overview,
        "accounts": accounts,
        "credits": credits,
        "schedule": schedule,
        "dailyRuns": files.get("taskRuns").cloned().unwrap_or(Value::Null),
        "jobs": jobs,
        "queue": queue,
        "logs": logs,
        "warnLogs": warn_logs,
        "metrics": metrics,
        "version": version,
        "uptimeSec": uptime_sec,
        "errors": errors,
        "checkedAt": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    })
}

/// 侧栏徽标用的轻量状态：只看 /healthz（不需要 api_key、不读账号信息）。
pub fn badge_for_dir(dir: Option<&Path>) -> Value {
    let Some(dir) = dir else {
        return json!({ "found": false, "running": false, "port": DEFAULT_PORT });
    };
    let port = read_panel_config(dir).map(|c| c.port).unwrap_or(DEFAULT_PORT);
    let health = check_health(port);
    json!({
        "found": true,
        "running": health.get("running").and_then(Value::as_bool).unwrap_or(false),
        "healthy": health.get("healthy").cloned().unwrap_or(Value::Null),
        "total": health.get("total").cloned().unwrap_or(Value::Null),
        "port": port,
    })
}

// ---------------------------------------------------------------------------
// 账号操作
// ---------------------------------------------------------------------------

fn valid_uid(uid: &str) -> Result<String, String> {
    let u = uid.trim();
    if u.is_empty() {
        return Err("缺少账号 UID：请刷新账号列表后重试。".to_string());
    }
    if u.len() > 128 || !u.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err("账号 UID 格式不正确：请刷新账号列表后重试。".to_string());
    }
    Ok(u.to_string())
}

/// 站点归一：面板登录弹窗提供「国内版（cn）」与「国际版（workbuddy）」。
pub fn normalize_site(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "cn" => Ok("cn"),
        "workbuddy" | "intl" | "global" => Ok("workbuddy"),
        other => Err(format!("不支持的登录站点「{}」：请选择国内版（CN）或国际版（Global）。", other)),
    }
}

pub fn login_start(cfg: &PanelConfig, site: &str) -> Result<Value, String> {
    let site = normalize_site(site)?;
    let data = api_call(
        cfg,
        reqwest::Method::POST,
        "login/start",
        Some(&json!({ "site": site })),
        Duration::from_secs(30),
    )
    .map_err(|e| e.user_message(cfg))?;
    let state = str_or(&data["state"], "");
    let url = str_or(&data["url"], "");
    if state.is_empty() || url.is_empty() {
        return Err("面板没有返回授权链接：请确认 wb2api 已正常启动并重试。".to_string());
    }
    Ok(json!({
        "ok": true,
        "site": site,
        "state": state,
        "url": url,
        "proxy": str_or(&data["proxy"], ""),
    }))
}

pub fn login_poll(cfg: &PanelConfig, state: &str) -> Result<Value, String> {
    let st = state.trim();
    if st.is_empty() || st.len() > 256 {
        return Err("缺少登录会话 state：请重新获取授权链接。".to_string());
    }
    let path = format!("login/poll?state={}", pct_encode(st));
    let data = match api_call(cfg, reqwest::Method::GET, &path, None, Duration::from_secs(20)) {
        Ok(d) => d,
        Err(ApiError::Status(404, _)) | Err(ApiError::Status(410, _)) => {
            return Err("登录会话已过期或不存在：请关闭后重新获取授权链接（链接 15 分钟内有效）。".to_string());
        }
        Err(e) => return Err(e.user_message(cfg)),
    };
    let done = data.get("done").and_then(Value::as_bool).unwrap_or(false);
    let fatal = data.get("fatal").and_then(Value::as_bool).unwrap_or(false);
    let mut out = pick_fields(
        &data,
        &["uid", "nickname", "realm", "credits", "credits_total", "balance_error", "message", "proxy"],
    );
    if let Some(obj) = out.as_object_mut() {
        obj.insert("ok".into(), Value::Bool(true));
        obj.insert("done".into(), Value::Bool(done));
        obj.insert("fatal".into(), Value::Bool(fatal));
        if !done && !fatal {
            obj.insert("waiting".into(), Value::Bool(true));
        }
    }
    Ok(out)
}

pub fn add_apikey(
    cfg: &PanelConfig,
    access_token: &str,
    nickname: Option<&str>,
    uid: Option<&str>,
) -> Result<Value, String> {
    let token = access_token.trim();
    if token.is_empty() {
        return Err("请填写 API Key（通常以 ck_ 开头）。".to_string());
    }
    if token.len() > 512 {
        return Err("API Key 过长，请确认复制完整且没有多余内容。".to_string());
    }
    let body = json!({
        "access_token": token,
        "nickname": nickname.unwrap_or("").trim(),
        "uid": uid.unwrap_or("").trim(),
    });
    let data = api_call(
        cfg,
        reqwest::Method::POST,
        "accounts/add_apikey",
        Some(&body),
        Duration::from_secs(30),
    )
    .map_err(|e| e.user_message(cfg))?;
    let mut out = pick_fields(&data, &["uid", "nickname", "realm"]);
    if let Some(obj) = out.as_object_mut() {
        obj.insert("ok".into(), Value::Bool(true));
    }
    Ok(out)
}

/// 单账号动作：checkin（签到）/ pause（暂停选号）/ resume（恢复选号）/ balance（刷新余额）/ disable / revive。
pub fn account_action(cfg: &PanelConfig, uid: &str, action: &str) -> Result<Value, String> {
    let uid = valid_uid(uid)?;
    let action = action.trim().to_ascii_lowercase();
    if !matches!(action.as_str(), "checkin" | "pause" | "resume" | "balance" | "disable" | "revive") {
        return Err(format!("不支持的账号操作「{}」。", action));
    }
    let path = format!("accounts/{}/{}", pct_encode(&uid), action);
    let data = api_call(
        cfg,
        reqwest::Method::POST,
        &path,
        None,
        Duration::from_secs(60),
    )
    .map_err(|e| e.user_message(cfg))?;
    let mut out = pick_fields(
        &data,
        &[
            "checkin_state",
            "checkin_done",
            "checkin_message",
            "skip_reason",
            "credits",
            "credits_total",
            "message",
        ],
    );
    if let Some(obj) = out.as_object_mut() {
        obj.insert("ok".into(), Value::Bool(true));
        obj.insert("uid".into(), Value::String(uid));
        obj.insert("action".into(), Value::String(action));
    }
    Ok(out)
}

/// 移除账号：必须带 `confirmed == true`（界面二次确认后才传），并且会删除 auths/ 凭证文件。
pub fn account_remove(cfg: &PanelConfig, uid: &str, confirmed: bool) -> Result<Value, String> {
    if !confirmed {
        return Err("移除账号需要二次确认：请先在确认弹窗里完成两次确认。".to_string());
    }
    let uid = valid_uid(uid)?;
    let path = format!("accounts/{}/remove", pct_encode(&uid));
    let data = api_call(
        cfg,
        reqwest::Method::POST,
        &path,
        None,
        Duration::from_secs(30),
    )
    .map_err(|e| e.user_message(cfg))?;
    Ok(json!({
        "ok": true,
        "uid": uid,
        "fileError": str_or(&data["file_error"], ""),
    }))
}

// ---------------------------------------------------------------------------
// 排程（自动成长计划）
// ---------------------------------------------------------------------------

/// 与面板前端 `CFG_MAP` 对齐的可保存字段：flat 名 → 配置路径。
/// 保存时按这些字段从当前配置取值重建请求体（与网页面板「保存配置」同一路径）。
pub const CONFIG_FIELDS: &[(&str, &[&str])] = &[
    ("listen", &["listen"]),
    ("package_detail_limit", &["panel", "package_detail_limit"]),
    ("update_auto_enabled", &["update", "auto_enabled"]),
    ("update_auto_time", &["update", "auto_time"]),
    ("update_proxy", &["update", "proxy"]),
    ("update_mirror", &["update", "mirror"]),
    ("update_proxy_from_env", &["update", "proxy_from_env"]),
    ("poll_interval_sec", &["panel", "poll_interval_sec"]),
    ("checkin_hours", &["schedule", "checkin_hours"]),
    ("checkin_enabled", &["schedule", "checkin_enabled"]),
    ("travel_hours", &["schedule", "travel_hours"]),
    ("travel_enabled", &["schedule", "travel_enabled"]),
    ("activity_hours", &["schedule", "activity_hours"]),
    ("activity_enabled", &["schedule", "activity_enabled"]),
    ("web_activity_enabled", &["schedule", "web_activity_enabled"]),
    ("growth_hours", &["schedule", "growth_hours"]),
    ("growth_enabled", &["schedule", "growth_enabled"]),
    ("growth_concurrency", &["schedule", "growth_concurrency"]),
    ("include_disabled_in_tasks", &["schedule", "include_disabled_in_tasks"]),
    ("keepalive_hours", &["schedule", "keepalive_hours"]),
    ("keepalive_enabled", &["schedule", "keepalive_enabled"]),
    ("keepalive_refresh_window", &["schedule", "keepalive_refresh_window"]),
    ("balance_refresh_enabled", &["schedule", "balance_refresh_enabled"]),
    ("balance_refresh_minutes", &["schedule", "balance_refresh_minutes"]),
    ("task_sweep_enabled", &["schedule", "task_sweep_enabled"]),
    ("task_sweep_minutes", &["schedule", "task_sweep_minutes"]),
    ("account_spread_minutes", &["schedule", "account_spread_minutes"]),
    ("account_spread_min_gap_seconds", &["schedule", "account_spread_min_gap_seconds"]),
    ("balance_refresh_jitter_permill", &["schedule", "balance_refresh_jitter_permill"]),
    ("task_sweep_jitter_permill", &["schedule", "task_sweep_jitter_permill"]),
    ("makeup_cards_per_round", &["schedule", "makeup_cards_per_round"]),
    ("max_in_flight", &["pool", "max_in_flight"]),
    ("max_in_flight_global", &["pool", "max_in_flight_global"]),
    ("breaker_threshold", &["pool", "breaker_threshold"]),
    ("degrade_threshold", &["pool", "degrade_threshold"]),
    ("degrade_cooldown", &["pool", "degrade_cooldown"]),
    ("degrade_cooldown_max", &["pool", "degrade_cooldown_max"]),
    ("cost_explore_interval", &["pool", "cost_explore_interval"]),
    ("balance_window", &["pool", "balance_window"]),
    ("credit_floor", &["pool", "credit_floor"]),
    ("credit_floor_max_rate", &["pool", "credit_floor_max_rate"]),
    ("prefer_expiring", &["pool", "prefer_expiring"]),
    ("expiring_soon", &["pool", "expiring_soon"]),
    ("soft_rate", &["cooldown", "soft_rate"]),
    ("soft_rate_max", &["cooldown", "soft_rate_max"]),
    ("breaker_cooldown", &["pool", "breaker_cooldown"]),
    ("breaker_cooldown_max", &["pool", "breaker_cooldown_max"]),
    ("idle_weight_per_hour", &["pool", "idle_weight_per_hour"]),
    ("idle_weight_max", &["pool", "idle_weight_max"]),
    ("reserve_credits", &["pool", "reserve_credits"]),
    ("ttl", &["session_sticky", "ttl"]),
    ("timeout_seconds", &["upstream", "timeout_seconds"]),
    ("header_timeout_seconds", &["upstream", "header_timeout_seconds"]),
    ("idle_timeout_seconds", &["upstream", "idle_timeout_seconds"]),
    ("user_agent", &["upstream", "user_agent"]),
    ("prompt_mode", &["prompt", "mode"]),
    ("prompt_file", &["prompt", "file"]),
    ("keep_recent_rounds", &["prompt", "keep_recent_rounds"]),
    ("sanitize_blacklist_fingerprints", &["features", "sanitize_blacklist_fingerprints"]),
    ("sanitize_brand_scope", &["features", "sanitize_brand_scope"]),
    ("embeddings_enabled", &["features", "embeddings_enabled"]),
    ("three_d_enabled", &["features", "three_d_enabled"]),
    ("session_sticky_enabled", &["session_sticky", "enabled"]),
    ("request_client_info", &["logging", "request_client_info"]),
    ("request_archive_context", &["logging", "request_archive_context"]),
    ("models_hidden", &["models", "hidden"]),
    ("models_allowed", &["models", "allowed"]),
    ("models_aliases", &["models", "aliases"]),
    ("thinking_enabled", &["thinking", "enabled"]),
    ("thinking_default_effort", &["thinking", "default_effort"]),
    ("cn_chat_base", &["cn", "chat_base"]),
    ("cn_billing_base", &["cn", "billing_base"]),
    ("global_chat_base", &["global", "chat_base"]),
    ("global_billing_base", &["global", "billing_base"]),
];

fn dig<'a>(obj: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = obj;
    for k in path {
        cur = cur.get(*k)?;
    }
    Some(cur)
}

fn put_nested(obj: &mut Value, path: &[&str], val: Value) {
    if path.is_empty() {
        return;
    }
    if !obj.is_object() {
        *obj = Value::Object(Map::new());
    }
    let map = obj.as_object_mut().unwrap();
    if path.len() == 1 {
        map.insert(path[0].to_string(), val);
        return;
    }
    let next = map.entry(path[0].to_string()).or_insert_with(|| Value::Object(Map::new()));
    put_nested(next, &path[1..], val);
}

/// 界面补丁的 camelCase 字段（白名单）→ (配置路径, 类型)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PatchKind {
    Bool,
    Hours,
    Concurrency,
}

pub fn schedule_patch_field(key: &str) -> Option<(&'static str, PatchKind)> {
    Some(match key {
        "checkinEnabled" => ("checkin_enabled", PatchKind::Bool),
        "checkinHours" => ("checkin_hours", PatchKind::Hours),
        "travelEnabled" => ("travel_enabled", PatchKind::Bool),
        "travelHours" => ("travel_hours", PatchKind::Hours),
        "activityEnabled" => ("activity_enabled", PatchKind::Bool),
        "activityHours" => ("activity_hours", PatchKind::Hours),
        "webActivityEnabled" => ("web_activity_enabled", PatchKind::Bool),
        "growthEnabled" => ("growth_enabled", PatchKind::Bool),
        "growthHours" => ("growth_hours", PatchKind::Hours),
        "growthConcurrency" => ("growth_concurrency", PatchKind::Concurrency),
        "keepaliveEnabled" => ("keepalive_enabled", PatchKind::Bool),
        "keepaliveHours" => ("keepalive_hours", PatchKind::Hours),
        "includeDisabledInTasks" => ("include_disabled_in_tasks", PatchKind::Bool),
        "taskSweepEnabled" => ("task_sweep_enabled", PatchKind::Bool),
        "balanceRefreshEnabled" => ("balance_refresh_enabled", PatchKind::Bool),
        _ => return None,
    })
}

fn parse_hours_value(v: &Value) -> Result<Vec<u32>, String> {
    let mut out: Vec<u32> = Vec::new();
    let items: Vec<Value> = match v {
        Value::Array(a) => a.clone(),
        Value::String(s) => s
            .split([',', '，', ' ', '\t'])
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(|x| Value::String(x.to_string()))
            .collect(),
        Value::Number(n) => vec![Value::Number(n.clone())],
        _ => return Err("执行时段格式不正确：请填写 0~23 的整点，用逗号分隔（例如 9, 21）。".to_string()),
    };
    for item in items {
        let n = item
            .as_u64()
            .or_else(|| item.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            .ok_or_else(|| "执行时段格式不正确：请填写 0~23 的整点，用逗号分隔（例如 9, 21）。".to_string())?;
        if n >= 24 {
            return Err("执行时段的小时必须在 0~23 之间（例如 9, 21）。".to_string());
        }
        out.push(n as u32);
    }
    out.sort_unstable();
    out.dedup();
    if out.is_empty() {
        return Err("执行时段不能为空：请至少填写一个 0~23 的整点。".to_string());
    }
    if out.len() > 24 {
        return Err("执行时段太多了：最多 24 个整点。".to_string());
    }
    Ok(out)
}

/// 把界面补丁（camelCase）校验并转换成 panel 配置键值（snake_case）。
pub fn validate_schedule_patch(patch: &Value) -> Result<Vec<(&'static str, Value)>, String> {
    let obj = patch
        .as_object()
        .ok_or_else(|| "排程改动格式不正确：应为对象。".to_string())?;
    if obj.is_empty() {
        return Err("没有要保存的排程改动。".to_string());
    }
    let mut out: Vec<(&'static str, Value)> = Vec::new();
    for (k, v) in obj {
        let Some((field, kind)) = schedule_patch_field(k) else {
            return Err(format!("不支持的排程字段「{}」。", k));
        };
        let val = match kind {
            PatchKind::Bool => Value::Bool(
                v.as_bool()
                    .ok_or_else(|| format!("排程字段「{}」应为开关（true / false）。", k))?,
            ),
            PatchKind::Hours => json!(parse_hours_value(v)?),
            PatchKind::Concurrency => {
                let n = v
                    .as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
                    .ok_or_else(|| "并发数应为 1~3 的整数。".to_string())?;
                if !(1..=3).contains(&n) {
                    return Err("成长任务并发数应为 1~3。".to_string());
                }
                json!(n)
            }
        };
        out.push((field, val));
    }
    Ok(out)
}

/// 根据当前配置对象（GET config 的 `config`）与排程补丁构建 POST /panel/api/config 的请求体：
/// 先按 `CONFIG_FIELDS`（与面板前端一致）复制现有可编辑字段，再覆盖排程字段；不含 api_key。
pub fn build_config_post(current: &Value, schedule_patch: &[(&str, Value)]) -> Value {
    let mut out = json!({});
    for (_, path) in CONFIG_FIELDS {
        if let Some(v) = dig(current, path) {
            if !v.is_null() {
                put_nested(&mut out, path, v.clone());
            }
        }
    }
    for k in ["client_priority", "override_scope"] {
        if let Some(v) = dig(current, &["thinking", k]) {
            put_nested(&mut out, &["thinking", k], v.clone());
        }
    }
    for (k, v) in schedule_patch {
        put_nested(&mut out, &["schedule", k], v.clone());
    }
    out
}

pub fn set_schedule(cfg: &PanelConfig, patch: &Value) -> Result<Value, String> {
    let fields = validate_schedule_patch(patch)?;
    let d = api_call(cfg, reqwest::Method::GET, "config", None, Duration::from_secs(10))
        .map_err(|e| e.user_message(cfg))?;
    let managed: Vec<String> = d
        .get("environment_managed_fields")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    for (k, _) in &fields {
        let full = format!("schedule.{}", k);
        if managed.iter().any(|m| m == &full) {
            return Err(format!(
                "{} 由启动环境变量管理，不能在 Forge 里修改；请改启动配置后再试。",
                full
            ));
        }
    }
    let current = d.get("config").cloned().unwrap_or(Value::Null);
    let body = build_config_post(&current, &fields);
    let r = api_call(
        cfg,
        reqwest::Method::POST,
        "config",
        Some(&body),
        Duration::from_secs(20),
    )
    .map_err(|e| e.user_message(cfg))?;
    let restart_required: Vec<String> = r
        .get("restart_required")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let fresh = api_call(cfg, reqwest::Method::GET, "config", None, Duration::from_secs(10))
        .map_err(|e| e.user_message(cfg))?;
    let fresh_cfg = fresh.get("config").cloned().unwrap_or(fresh);
    let schedule = normalize_schedule(&fresh_cfg);
    Ok(json!({
        "ok": true,
        "schedule": schedule,
        "restartRequired": restart_required,
        "saved": fields.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
    }))
}

// ---------------------------------------------------------------------------
// 立即执行（手动触发一次排程任务）
// ---------------------------------------------------------------------------

pub fn run_task(cfg: &PanelConfig, kind: &str, concurrency: Option<u64>) -> Result<Value, String> {
    let kind = kind.trim().to_ascii_lowercase();
    match kind.as_str() {
        "checkin" | "travel" | "activity" | "keepalive" => {
            let path = format!("{}_all", kind);
            let d = api_call(cfg, reqwest::Method::POST, &path, None, Duration::from_secs(45))
                .map_err(|e| e.user_message(cfg))?;
            Ok(json!({
                "ok": true,
                "kind": kind,
                "message": clip(&str_or(&d["message"], "已触发，结果见下方运行日志"), 200),
            }))
        }
        "growth_scan" => {
            let d = api_call(cfg, reqwest::Method::POST, "tasks/scan_all", None, Duration::from_secs(120))
                .map_err(|e| e.user_message(cfg))?;
            let accounts = d.get("accounts").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut total_tasks = 0usize;
            let mut rows: Vec<Value> = Vec::new();
            for a in &accounts {
                let growth = a.get("growth").and_then(Value::as_array).cloned().unwrap_or_default();
                total_tasks += growth.len();
                if rows.len() < 20 {
                    rows.push(json!({
                        "uid": str_or(&a["uid"], ""),
                        "nickname": str_or(&a["nickname"], ""),
                        "pending": growth.len(),
                        "error": clip(&str_or(&a["growth_error"], ""), 120),
                        "skipped": a.get("skipped").and_then(Value::as_bool).unwrap_or(false),
                    }));
                }
            }
            Ok(json!({
                "ok": true,
                "kind": "growth_scan",
                "accountCount": accounts.len(),
                "taskCount": total_tasks,
                "accounts": rows,
                "message": format!("扫描完成：{} 个账号共 {} 项可自动执行的成长待办", accounts.len(), total_tasks),
            }))
        }
        "growth_run" => {
            let conc = concurrency.unwrap_or(1).clamp(1, 3);
            let d = api_call(
                cfg,
                reqwest::Method::POST,
                "tasks/run_queue",
                Some(&json!({ "concurrency": conc })),
                Duration::from_secs(120),
            )
            .map_err(|e| e.user_message(cfg))?;
            let started = d.get("started").and_then(Value::as_bool).unwrap_or(false);
            Ok(json!({
                "ok": true,
                "kind": "growth_run",
                "started": started,
                "seq": d.get("seq").and_then(Value::as_i64).unwrap_or(0),
                "total": d.get("total").and_then(Value::as_u64).unwrap_or(0),
                "concurrency": conc,
                "message": clip(&str_or(&d["message"], if started { "成长任务队列已启动" } else { "没有可自动执行的成长待办" }), 200),
            }))
        }
        other => Err(format!(
            "不支持的任务「{}」：可选 签到 / 活跃 / 旅行 / 保活 / 扫描待办 / 执行待办。",
            other
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    struct Mock {
        port: u16,
        hits: Arc<Mutex<Vec<String>>>,
    }

    fn spawn_mock(require_key: &'static str) -> Mock {
        spawn_mock_opts(require_key, false)
    }

    /// `fail_balance_history=true` 时 `balance_history` 返回 500，用于验证 credit_history 兜底。
    fn spawn_mock_opts(require_key: &'static str, fail_balance_history: bool) -> Mock {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let yesterday = (chrono::Local::now() - chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
        let today_ts = format!("{}T21:02:07+08:00", today);
        let today_spend_ts = format!("{}T18:30:55+08:00", today);
        let today_late_ts = format!("{}T19:00:00+08:00", today);
        let yesterday_ts = format!("{}T10:00:00+08:00", yesterday);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let hits2 = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf: Vec<u8> = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                loop {
                    match stream.read(&mut tmp) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if let Some(p) = find_sub(&buf, b"\r\n\r\n") {
                                header_end = Some(p);
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let Some(hdr_end) = header_end else { continue };
                let head = String::from_utf8_lossy(&buf[..hdr_end]).to_string();
                let mut lines = head.split("\r\n");
                let req_line = lines.next().unwrap_or("").to_string();
                let mut content_len = 0usize;
                let mut auth_ok = true;
                for l in lines {
                    if let Some((k, v)) = l.split_once(':') {
                        if k.eq_ignore_ascii_case("content-length") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                        if k.eq_ignore_ascii_case("authorization") && !require_key.is_empty() {
                            auth_ok = v.trim() == format!("Bearer {}", require_key);
                        }
                    }
                }
                let body_start = hdr_end + 4;
                while buf.len() < body_start + content_len {
                    match stream.read(&mut tmp) {
                        Ok(0) => break,
                        Ok(n) => buf.extend_from_slice(&tmp[..n]),
                        Err(_) => break,
                    }
                }
                let body = String::from_utf8_lossy(&buf[body_start..buf.len().min(body_start + content_len)]).to_string();
                let parts: Vec<&str> = req_line.split_whitespace().collect();
                let method = parts.first().copied().unwrap_or("");
                let path = parts.get(1).copied().unwrap_or("/");
                hits2.lock().unwrap().push(format!("{} {} {}", method, path, body));

                let needs_auth = path.starts_with("/panel/api/");
                let (status, resp): (&str, String) = if needs_auth && !auth_ok {
                    ("401 Unauthorized", r#"{"error":"unauthorized"}"#.to_string())
                } else {
                    match (method, path) {
                        ("GET", "/healthz") => (
                            "200 OK",
                            r#"{"healthy":2,"total":2,"realm_servable":{"cn":true},"service":"workbuddy2api"}"#.to_string(),
                        ),
                        ("GET", "/panel/api/overview") => (
                            "200 OK",
                            json!({
                                "accounts": [
                                    {
                                        "uid": "11111111-2222-3333-4444-555555555555",
                                        "nickname": "测试账号甲",
                                        "realm": "cn",
                                        "credits": 120,
                                        "credits_total": 500,
                                        "credits_raw": 120,
                                        "cooling": false,
                                        "until": "0001-01-01T00:00:00Z",
                                        "disabled": false,
                                        "success_count": 7,
                                        "last_success": "2026-12-29T10:00:00+08:00",
                                        "token_usage": {"total_tokens": 999, "secret": "leak-me-not"},
                                        "checkin_done": true,
                                        "in_flight": 0,
                                        "credits_earliest_expiry": "2027-01-21T10:00:00+08:00",
                                        "credits_earliest_remaining": 20
                                    },
                                    {
                                        "uid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
                                        "nickname": "测试账号乙",
                                        "realm": "cn",
                                        "credits": 30,
                                        "credits_total": 200,
                                        "paused": true,
                                        "disabled": false,
                                        "success_count": 3
                                    }
                                ],
                                "total": 2, "healthy": 1, "cooling": 0, "disabled": 0, "paused": 1,
                                "in_flight_full": 1, "sticky_sessions": 2, "auth_required": true,
                                "version": "2026.11.21.939", "uptime_sec": 3600,
                                "update": {"current_version": "2026.11.21.939", "latest_version": "2026.12.28.2309", "update_available": true}
                            })
                            .to_string(),
                        ),
                        ("GET", "/panel/api/balance_history?days=1") if fail_balance_history => (
                            "500 Internal Server Error",
                            r#"{"error":"balance history unavailable"}"#.to_string(),
                        ),
                        ("GET", "/panel/api/balance_history?days=1") => (
                            "200 OK",
                            json!({
                                "ok": true, "days": 1, "now": "2026-12-29T21:09:50+08:00",
                                "series": [
                                    {
                                        "uid": "11111111-2222-3333-4444-555555555555",
                                        "name": "测试账号甲",
                                        "daily": [
                                            {"day": "2026-12-28", "gained": 100, "consumed": 900},
                                            {"day": "2026-12-29", "gained": 9, "consumed": 4}
                                        ]
                                    },
                                    {
                                        "uid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
                                        "name": "测试账号乙",
                                        "daily": [
                                            {"day": "2026-12-29", "gained": 11, "consumed": 1}
                                        ]
                                    }
                                ]
                            })
                            .to_string(),
                        ),
                        ("GET", "/panel/api/credit_history?limit=1000") => (
                            "200 OK",
                            json!({
                                "limit": 1000,
                                "entries": [
                                    {"time": today_ts, "uid": "11111111-2222-3333-4444-555555555555", "account": "测试账号甲", "delta": 9, "before": 111, "after": 120},
                                    {"time": yesterday_ts, "uid": "11111111-2222-3333-4444-555555555555", "account": "测试账号甲", "delta": 999, "before": 0, "after": 999},
                                    {"time": today_spend_ts, "uid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "account": "测试账号乙", "delta": -13, "before": 143, "after": 130},
                                    {"time": today_late_ts, "uid": "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee", "account": "测试账号乙", "delta": 11, "before": 130, "after": 141}
                                ]
                            })
                            .to_string(),
                        ),
                        ("GET", "/panel/api/config") => (
                            "200 OK",
                            json!({
                                "ok": true,
                                "environment_managed_fields": [],
                                "config": {
                                    "listen": "127.0.0.1:7863",
                                    "api_key": "test-secret-key",
                                    "schedule": {
                                        "checkin_enabled": true, "checkin_hours": [9, 21],
                                        "travel_enabled": false, "travel_hours": [9, 21],
                                        "activity_enabled": false, "activity_hours": [10],
                                        "web_activity_enabled": false,
                                        "growth_enabled": false, "growth_hours": [11],
                                        "growth_concurrency": 1,
                                        "keepalive_enabled": false, "keepalive_hours": [22]
                                    },
                                    "pool": {"max_in_flight": 3, "max_in_flight_global": 2},
                                    "thinking": {"enabled": true, "default_effort": "high", "client_priority": true, "override_scope": "level"},
                                    "models": {"hidden": [], "allowed": []}
                                }
                            })
                            .to_string(),
                        ),
                        ("POST", "/panel/api/config") => ("200 OK", r#"{"ok":true,"restart_required":[]}"#.to_string()),
                        ("GET", "/panel/api/request_metrics?recent=0") => (
                            "200 OK",
                            r#"{"completed":12,"in_flight":1,"succeeded":11,"failed":1,"success_rate":0.92,"avg_duration_ms":800,"recent":null,"archive":{"enabled":true,"files":3,"bytes":2048}}"#.to_string(),
                        ),
                        ("GET", "/panel/api/tasks/jobs") => (
                            "200 OK",
                            json!({
                                "auto_enabled": true,
                                "jobs": [{
                                    "id": "job1", "uid": "11111111-2222-3333-4444-555555555555", "nickname": "测试账号甲",
                                    "realm": "cn", "trigger": "daily", "status": "finished",
                                    "started_at": "2026-12-29T10:30:00Z", "finished_at": "2026-12-29T10:31:00Z",
                                    "completed": 2, "total": 2,
                                    "results": [
                                        {"task_code": "chat_5", "status": "done", "message": "ok", "token": "leak-me-not"},
                                        {"task_code": "skill_1", "status": "error", "message": "失败原因"}
                                    ]
                                }]
                            })
                            .to_string(),
                        ),
                        ("GET", "/panel/api/tasks/queue") => (
                            "200 OK",
                            r#"{"conc":1,"items":[{"uid":"11111111-2222-3333-4444-555555555555","nickname":"测试账号甲","code":"chat_5","title":"对话","status":"done","message":"ok"}],"running":false,"seq":3,"started":true,"total":1}"#.to_string(),
                        ),
                        ("GET", "/panel/api/logs") => (
                            "200 OK",
                            json!({
                                "entries": [
                                    {"ts": "2026-12-29T10:00:00+08:00", "ch": "task", "text": "travel 测试账号甲(11111111): claim ok reward=10"},
                                    {"ts": "2026-12-29T10:00:01+08:00", "ch": "sys", "text": "WARN: 示例警告"},
                                    {"ts": "2026-12-29T10:00:02+08:00", "ch": "chat", "text": "chat secret"}
                                ]
                            })
                            .to_string(),
                        ),
                        ("POST", "/panel/api/login/start") => (
                            "200 OK",
                            r#"{"state":"st-abc","url":"https://example.invalid/oauth?state=st-abc","proxy":"直连"}"#.to_string(),
                        ),
                        ("GET", p) if p.starts_with("/panel/api/login/poll") => (
                            "200 OK",
                            r#"{"done":true,"uid":"11111111-2222-3333-4444-555555555555","nickname":"测试账号甲","realm":"cn","credits":120,"credits_total":500}"#.to_string(),
                        ),
                        ("POST", "/panel/api/accounts/add_apikey") => (
                            "200 OK",
                            r#"{"uid":"static-key-uid","nickname":"API Key 账号","access_token":"leak-me-not"}"#.to_string(),
                        ),
                        ("POST", p) if p.ends_with("/remove") => ("200 OK", r#"{"ok":true,"file_error":""}"#.to_string()),
                        ("POST", p) if p.ends_with("/checkin") => (
                            "200 OK",
                            r#"{"checkin_state":"checked","checkin_done":true,"checkin_message":"签到成功","credits":130,"credits_total":500}"#.to_string(),
                        ),
                        ("POST", p) if p.ends_with("/pause") || p.ends_with("/resume") => ("200 OK", r#"{"ok":true}"#.to_string()),
                        ("POST", "/panel/api/travel_all") => ("200 OK", r#"{"message":"旅行巡检已开始"}"#.to_string()),
                        ("POST", "/panel/api/checkin_all") => ("200 OK", r#"{"message":"签到已开始"}"#.to_string()),
                        ("POST", "/panel/api/activity_all") => ("200 OK", r#"{"message":"活跃上报已开始"}"#.to_string()),
                        ("POST", "/panel/api/tasks/scan_all") => (
                            "200 OK",
                            r#"{"accounts":[{"uid":"11111111-2222-3333-4444-555555555555","nickname":"测试账号甲","growth":[{"task_code":"chat_5"}]}]}"#.to_string(),
                        ),
                        ("POST", "/panel/api/tasks/run_queue") => (
                            "200 OK",
                            r#"{"started":true,"seq":9,"total":4,"message":""}"#.to_string(),
                        ),
                        _ => ("404 Not Found", r#"{"error":"not found"}"#.to_string()),
                    }
                };
                let resp = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    resp.len(),
                    resp
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        Mock { port, hits }
    }

    fn temp_panel(port: u16, key: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-wb-panel-test-{}-{}",
            std::process::id(),
            port
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("auths")).unwrap();
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(
            dir.join("config.json"),
            json!({ "listen": format!("127.0.0.1:{}", port), "api_key": key, "auth_dir": "./auths" }).to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("auths/a.json"), "{}").unwrap();
        std::fs::write(dir.join("auths/b.json.bak"), "{}").unwrap();
        std::fs::write(dir.join("data/task-runs.json"), r#"{"checkin":"2026-12-29","activity":"2026-12-29","growth":"2026-12-29"}"#).unwrap();
        dir
    }

    #[test]
    fn parse_listen_and_site_and_uid_validation() {
        assert_eq!(parse_listen_port("127.0.0.1:7863"), Some(7863));
        assert_eq!(parse_listen_port(":8080"), Some(8080));
        assert_eq!(parse_listen_port("0.0.0.0:7863"), Some(7863));
        assert_eq!(parse_listen_port("[::1]:7863"), Some(7863));
        assert_eq!(parse_listen_port("7863"), Some(7863));
        assert_eq!(parse_listen_port(""), None);
        assert_eq!(parse_listen_port("127.0.0.1:0"), None);
        assert_eq!(normalize_site("cn").unwrap(), "cn");
        assert_eq!(normalize_site("").unwrap(), "cn");
        assert_eq!(normalize_site("workbuddy").unwrap(), "workbuddy");
        assert_eq!(normalize_site("global").unwrap(), "workbuddy");
        assert!(normalize_site("evil").is_err());
        assert!(valid_uid("11111111-2222-3333-4444-555555555555").is_ok());
        assert!(valid_uid("../etc/passwd").is_err());
        assert!(valid_uid("").is_err());
    }

    #[test]
    fn find_panel_dir_discovers_newest_under_workbuddy() {
        let home = std::env::temp_dir().join(format!("forge-wb-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let a = home.join("WorkBuddy/2026-01-01/workbuddy2api-panel");
        let b = home.join("WorkBuddy/2026-12-29/workbuddy2api-panel");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("config.json"), "{}").unwrap();
        std::fs::write(b.join("config.json"), "{}").unwrap();
        let found = find_panel_dir_in(&home, None).unwrap();
        assert!(found == a || found == b);
        let explicit = find_panel_dir_in(&home, Some(&a.to_string_lossy())).unwrap();
        assert_eq!(explicit, a);
        assert!(find_panel_dir_in(&home, Some("/not/exist/xyz")).is_some());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn build_config_post_keeps_fields_and_overrides_schedule_without_api_key() {
        let current = json!({
            "listen": "127.0.0.1:7863",
            "api_key": "test-secret-key",
            "schedule": {"checkin_enabled": true, "checkin_hours": [9, 21], "travel_enabled": false, "travel_hours": [9, 21], "growth_enabled": false},
            "pool": {"max_in_flight": 3, "max_in_flight_global": 2, "reserve_credits": 10},
            "thinking": {"enabled": true, "default_effort": "high", "client_priority": true, "override_scope": "level"},
            "models": {"hidden": ["cn:x"], "allowed": []}
        });
        let fields = vec![
            ("travel_enabled", Value::Bool(true)),
            ("activity_enabled", Value::Bool(true)),
            ("growth_enabled", Value::Bool(true)),
        ];
        let body = build_config_post(&current, &fields);
        assert_eq!(body.pointer("/schedule/travel_enabled"), Some(&Value::Bool(true)));
        assert_eq!(body.pointer("/schedule/growth_enabled"), Some(&Value::Bool(true)));
        assert_eq!(body.pointer("/schedule/checkin_hours"), Some(&json!([9, 21])));
        assert_eq!(body.pointer("/pool/max_in_flight"), Some(&json!(3)));
        assert_eq!(body.pointer("/thinking/client_priority"), Some(&json!(true)));
        assert_eq!(body.pointer("/models/hidden"), Some(&json!(["cn:x"])));
        let s = body.to_string();
        assert!(!s.contains("api_key"), "请求体绝不能带 api_key");
        assert!(!s.contains("test-secret-key"), "请求体绝不能带密钥值");
    }

    #[test]
    fn validate_schedule_patch_rejects_bad_input() {
        assert!(validate_schedule_patch(&json!({})).is_err());
        assert!(validate_schedule_patch(&json!({"nope": true})).is_err());
        assert!(validate_schedule_patch(&json!({"travelEnabled": "yes"})).is_err());
        assert!(validate_schedule_patch(&json!({"travelHours": [25]})).is_err());
        assert!(validate_schedule_patch(&json!({"travelHours": []})).is_err());
        assert!(validate_schedule_patch(&json!({"growthConcurrency": 9})).is_err());
        let ok = validate_schedule_patch(&json!({"travelEnabled": true, "travelHours": "21, 9, 9", "growthConcurrency": 2})).unwrap();
        let get = |k: &str| ok.iter().find(|(f, _)| *f == k).map(|(_, v)| v.clone());
        assert_eq!(get("travel_enabled"), Some(json!(true)));
        assert_eq!(get("travel_hours"), Some(json!([9, 21])));
        assert_eq!(get("growth_concurrency"), Some(json!(2)));
    }

    #[test]
    fn status_against_mock_panel_is_sanitized_and_complete() {
        let mock = spawn_mock("test-secret-key");
        let dir = temp_panel(mock.port, "test-secret-key");
        let status = status_for_dir(Some(&dir), None);
        assert_eq!(status["running"], true);
        assert_eq!(status["ok"], true);
        assert_eq!(status["version"], "2026.11.21.939");
        assert_eq!(status["uptimeSec"], 3600);
        assert_eq!(status["accounts"].as_array().unwrap().len(), 2);
        assert_eq!(status["accounts"][0]["nickname"], "测试账号甲");
        assert_eq!(status["accounts"][0]["checkinDone"], true);
        assert_eq!(status["accounts"][1]["paused"], true);
        assert_eq!(status["schedule"]["travelEnabled"], false);
        assert_eq!(status["schedule"]["checkinHours"], json!([9, 21]));
        assert_eq!(status["jobs"].as_array().unwrap().len(), 1);
        assert_eq!(status["jobs"][0]["summary"]["done"], 1);
        assert_eq!(status["jobs"][0]["summary"]["error"], 1);
        assert_eq!(status["jobs"][0]["problems"][0]["taskCode"], "skill_1");
        assert_eq!(status["queue"]["total"], 1);
        assert_eq!(status["logs"].as_array().unwrap().len(), 1);
        assert!(status["logs"][0]["text"].as_str().unwrap().contains("travel"));
        assert_eq!(status["warnLogs"].as_array().unwrap().len(), 1);
        assert_eq!(status["files"]["authCount"], 1, "只数 .json，不算 .bak");
        assert_eq!(status["dailyRuns"]["growth"], "2026-12-29");
        assert_eq!(status["metrics"]["completed"], 12);
        assert_eq!(status["credits"]["total"], 150, "总积分 = 各账号当前积分合计");
        assert_eq!(status["credits"]["totalEver"], 700, "累计总积分 = credits_total 合计");
        assert_eq!(status["credits"]["accounts"], 2);
        assert_eq!(status["credits"]["day"], "2026-12-29");
        assert_eq!(status["credits"]["todayGained"], 20, "今日领取 = 今日 daily.gained 合计");
        assert_eq!(status["credits"]["todayConsumed"], 5, "今日消耗 = 今日 daily.consumed 合计");
        assert_eq!(status["credits"]["source"], "balance_history");
        assert_eq!(status["credits"]["error"], "");
        assert!(!status["credits"].to_string().contains("测试账号"), "积分总览只给汇总数字，不带账号昵称");
        let text = status.to_string();
        assert!(!text.contains("test-secret-key"), "状态里不能有 api_key");
        assert!(!text.contains("leak-me-not"), "状态里不能有 token_usage / 凭证");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_reports_stopped_service_and_missing_dir() {
        // 用一个几乎不可能有服务的端口
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let dir = temp_panel(port, "k");
        let status = status_for_dir(Some(&dir), None);
        assert_eq!(status["ok"], true);
        assert_eq!(status["running"], false);
        assert!(status["health"]["error"].as_str().unwrap().contains("127.0.0.1"));
        let _ = std::fs::remove_dir_all(&dir);

        let none = status_for_dir(None, None);
        assert_eq!(none["found"], false);
        assert_eq!(none["running"], false);
        assert!(none["error"].as_str().unwrap().contains("workbuddy2api-panel"));
    }

    #[test]
    fn login_flow_add_apikey_and_account_actions_against_mock() {
        let mock = spawn_mock("key-2");
        let dir = temp_panel(mock.port, "key-2");
        let cfg = read_panel_config(&dir).unwrap();

        let start = login_start(&cfg, "cn").unwrap();
        assert_eq!(start["state"], "st-abc");
        assert!(start["url"].as_str().unwrap().contains("state=st-abc"));
        let poll = login_poll(&cfg, "st-abc").unwrap();
        assert_eq!(poll["done"], true);
        assert_eq!(poll["nickname"], "测试账号甲");
        assert!(poll.get("waiting").is_none());

        let add = add_apikey(&cfg, "ck_test_token", Some("API Key 账号"), None).unwrap();
        assert_eq!(add["ok"], true);
        assert_eq!(add["uid"], "static-key-uid");
        assert!(!add.to_string().contains("ck_test_token"), "不能把 API Key 回显到结果");
        assert!(!add.to_string().contains("leak-me-not"));

        let chk = account_action(&cfg, "11111111-2222-3333-4444-555555555555", "checkin").unwrap();
        assert_eq!(chk["checkin_state"], "checked");
        let paused = account_action(&cfg, "11111111-2222-3333-4444-555555555555", "pause").unwrap();
        assert_eq!(paused["action"], "pause");
        assert!(account_action(&cfg, "bad/uid", "pause").is_err());
        assert!(account_action(&cfg, "11111111-2222-3333-4444-555555555555", "explode").is_err());

        // 移除必须二次确认：未确认时不发请求
        let before = mock.hits.lock().unwrap().len();
        assert!(account_remove(&cfg, "11111111-2222-3333-4444-555555555555", false).is_err());
        assert_eq!(mock.hits.lock().unwrap().len(), before, "未确认时不能请求面板");
        let removed = account_remove(&cfg, "11111111-2222-3333-4444-555555555555", true).unwrap();
        assert_eq!(removed["ok"], true);
        let hits = mock.hits.lock().unwrap();
        assert!(hits.last().unwrap().starts_with("POST /panel/api/accounts/11111111-2222-3333-4444-555555555555/remove"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_schedule_and_run_task_against_mock() {
        let mock = spawn_mock("key-3");
        let dir = temp_panel(mock.port, "key-3");
        let cfg = read_panel_config(&dir).unwrap();
        let r = set_schedule(
            &cfg,
            &json!({"travelEnabled": true, "activityEnabled": true, "growthEnabled": true, "growthConcurrency": 2}),
        )
        .unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["schedule"]["checkinEnabled"], true);
        {
            let hits = mock.hits.lock().unwrap();
            let post = hits
                .iter()
                .find(|h| h.starts_with("POST /panel/api/config "))
                .expect("应 POST /panel/api/config");
            assert!(post.contains("\"travel_enabled\":true"));
            assert!(post.contains("\"growth_concurrency\":2"));
            assert!(!post.contains("test-secret-key") && !post.contains("api_key"));
        }
        assert!(set_schedule(&cfg, &json!({"bogus": true})).is_err());

        let tr = run_task(&cfg, "travel", None).unwrap();
        assert_eq!(tr["kind"], "travel");
        let scan = run_task(&cfg, "growth_scan", None).unwrap();
        assert_eq!(scan["taskCount"], 1);
        let run = run_task(&cfg, "growth_run", Some(5)).unwrap();
        assert_eq!(run["started"], true);
        assert_eq!(run["concurrency"], 3, "并发上限 3");
        assert!(run_task(&cfg, "unknown", None).is_err());
        {
            let hits = mock.hits.lock().unwrap();
            assert!(hits.iter().any(|h| h.starts_with("POST /panel/api/travel_all")));
            assert!(hits.iter().any(|h| h.starts_with("POST /panel/api/tasks/scan_all")));
            let q = hits.iter().find(|h| h.starts_with("POST /panel/api/tasks/run_queue")).unwrap();
            assert!(q.contains("\"concurrency\":3"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn credits_summary_only_counts_today_and_whitelists_numbers() {
        let bh = json!({
            "ok": true, "now": "2026-12-29T21:09:50+08:00",
            "series": [
                {"uid": "u1", "name": "甲", "daily": [
                    {"day": "2026-12-28", "gained": 100, "consumed": 900},
                    {"day": "2026-12-29", "gained": 9, "consumed": 4}
                ]},
                {"uid": "u2", "name": "乙", "daily": [{"day": "2026-12-29", "gained": 11, "consumed": 1}]}
            ]
        });
        assert_eq!(summarize_balance_history(&bh, "2026-01-01"), Some(("2026-12-29".to_string(), 20, 5)));
        let bh_no_now = json!({"ok": true, "series": [{"daily": [{"day": "2026-12-29", "gained": 3, "consumed": 2}]}]});
        assert_eq!(summarize_balance_history(&bh_no_now, "2026-12-29"), Some(("2026-12-29".to_string(), 3, 2)));
        assert_eq!(summarize_balance_history(&json!({"ok": false, "series": []}), "2026-12-29"), None);
        assert_eq!(summarize_balance_history(&json!({"now": "2026-12-29T00:00:00+08:00"}), "2026-12-29"), None);

        let ch = json!({"entries": [
            {"time": "2026-12-29T21:02:07+08:00", "delta": 9},
            {"time": "2026-12-29T18:30:55+08:00", "delta": -13},
            {"time": "2026-12-28T18:30:55+08:00", "delta": -500},
            {"time": "bad", "delta": 777},
            {"time": "2026-12-29T19:00:00+08:00", "delta": 11}
        ]});
        assert_eq!(summarize_credit_history(&ch, "2026-12-29"), Some((20, 13)));
        assert_eq!(summarize_credit_history(&json!({}), "2026-12-29"), None);

        let accounts = vec![
            json!({"credits": 120, "credits_total": 500}),
            json!({"credits": 30, "credits_total": 200}),
            json!({"credits": null, "credits_total": -1}),
        ];
        assert_eq!(sum_account_credits(&accounts), (150, 700, 2));
    }

    #[test]
    fn credits_fall_back_to_credit_history_when_balance_history_fails() {
        let mock = spawn_mock_opts("k-bh", true);
        let dir = temp_panel(mock.port, "k-bh");
        let s = status_for_dir(Some(&dir), None);
        assert_eq!(s["credits"]["total"], 150);
        assert_eq!(s["credits"]["source"], "credit_history");
        assert_eq!(s["credits"]["day"], chrono::Local::now().format("%Y-%m-%d").to_string());
        assert_eq!(s["credits"]["todayGained"], 20);
        assert_eq!(s["credits"]["todayConsumed"], 13);
        assert_eq!(s["credits"]["error"], "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn live_status_reads_real_panel() {
        let Some(dir) = find_panel_dir(None) else {
            panic!("未找到本机 workbuddy2api-panel 目录");
        };
        let s = status_for_dir(Some(&dir), None);
        assert_eq!(s["found"], true);
        assert_eq!(s["running"], true, "本机 wb2api 应在运行：{}", s["health"]);
        let n = s["accounts"].as_array().map(|a| a.len()).unwrap_or(0);
        assert!(n > 0, "应读到账号");
        eprintln!(
            "live panel: accounts={} port={} version={} schedule.growth={} logs={} pid={} cpu={} memMb={} elapsed={} launchd={} credits={}",
            n,
            s["port"],
            s["version"],
            s["schedule"]["growthEnabled"],
            s["logs"].as_array().map(|a| a.len()).unwrap_or(0),
            s["process"]["pid"],
            s["process"]["cpuPercent"],
            s["process"]["memMb"],
            s["process"]["elapsed"],
            s["process"]["launchd"]["state"],
            s["credits"]
        );
        let text = s.to_string();
        assert!(!text.contains("\"api_key\""), "状态输出不能含 api_key 字段");
        assert!(!text.contains("token_usage"), "状态输出不能含 token_usage");
    }

    #[test]
    fn badge_uses_health_only() {
        let mock = spawn_mock("key-4");
        let dir = temp_panel(mock.port, "key-4");
        let b = badge_for_dir(Some(&dir));
        assert_eq!(b["running"], true);
        assert_eq!(b["total"], 2);
        assert_eq!(b["healthy"], 2);
        let hits = mock.hits.lock().unwrap();
        assert!(hits.iter().all(|h| h.starts_with("GET /healthz")), "徽标只应调用 /healthz");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
