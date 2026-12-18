use crate::architect::{self, ArchPlan};
use crate::claude_runner::{self, StreamEvent};
use crate::config::{self, Config};
use crate::generator::{self, GenerateOptions, ProjectMeta};
use crate::logger::LogEntry;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{Manager, State};

fn cfg(app: &tauri::AppHandle) -> Config {
    config::load(app)
}

/// 受限工作目录（原型 / UI 设计稿）里的任务看不到项目 `.forge/paste/` 下的截图附件：
/// 复制到工作目录内的临时子目录，并把指令里的绝对路径改写成相对路径，任务结束后自动清理。
struct ScopedAttachGuard(Option<std::path::PathBuf>);

impl Drop for ScopedAttachGuard {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

fn stage_paste_attachments(
    project_dir: &std::path::Path,
    work_dir: &std::path::Path,
    text: &str,
) -> (String, ScopedAttachGuard) {
    let paste = project_dir.join(".forge/paste");
    if !paste.is_dir() {
        return (text.to_string(), ScopedAttachGuard(None));
    }
    let Ok(entries) = std::fs::read_dir(&paste) else {
        return (text.to_string(), ScopedAttachGuard(None));
    };
    let dest_dir = work_dir.join(".forge-attachments");
    let mut out = text.to_string();
    let mut staged = false;
    for ent in entries.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        let abs = p.to_string_lossy().to_string();
        if !out.contains(&abs) {
            continue;
        }
        if std::fs::create_dir_all(&dest_dir).is_err() {
            continue;
        }
        if std::fs::copy(&p, dest_dir.join(&name)).is_err() {
            continue;
        }
        out = out.replace(&abs, &format!(".forge-attachments/{}", name));
        staged = true;
    }
    if staged {
        (out, ScopedAttachGuard(Some(dest_dir)))
    } else {
        (out, ScopedAttachGuard(None))
    }
}

/// 把用户输入写进项目日志（单行、截断过长内容），日志页就能看见用户到底问了什么。
fn log_user_input(logger: &crate::logger::Logger, dir: &std::path::Path, label: &str, text: &str) {
    let clean: String = text
        .chars()
        .map(|c| if c == '\r' || c == '\n' || c == '\t' { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string();
    if clean.is_empty() {
        return;
    }
    logger.log_for(
        dir,
        "INFO",
        "user",
        &format!("用户输入（{}）：{}", label, truncate(&clean, 800)),
    );
}

/// 应用启动后返回当前配置与环境检测
#[tauri::command]
pub fn bootstrap(
    app: tauri::AppHandle,
    logger: State<'_, crate::logger::Logger>,
) -> Result<serde_json::Value, String> {
    let c = load_migrated(&app);
    let claude_path = claude_runner::find_claude(c.claude_bin.as_deref()).ok();
    // 恢复上次的项目：日志从启动第一行起就归到该项目，和之后 select_project 保持一致
    match c.active_project.as_deref() {
        Some(p) if std::path::Path::new(p).is_dir() => {
            // 启动即恢复的项目也补齐内置技能与忽略规则
            let _ = crate::builtin_skills::ensure(std::path::Path::new(p));
            crate::generator::ensure_forge_ignored(std::path::Path::new(p));
            logger.set_project(Some(std::path::PathBuf::from(p)));
        }
        _ => logger.set_project(None),
    }
    Ok(serde_json::json!({
        // 项目不再集中存放，没有「总目录」这一层了
        "activeProject": c.active_project,
        "lastProjectDir": c.last_project_dir,
        // 新建项目时预填的默认位置（首次用）
        "defaultProjectDir": default_project_dir(),
        "claudeBin": claude_path,
        "model": c.model,
        "claudeOk": claude_path.is_some(),
        // TAPD 只回传是否已配 + 项目，令牌本身绝不回前端
        "tapdConfigured": c.tapd_token.as_deref().map(|t| !t.trim().is_empty()).unwrap_or(false),
        "tapdNick": c.tapd_nick,
        "tapdWorkspaceId": c.tapd_workspace_id,
        "tapdWorkspaceName": c.tapd_workspace_name,
        // 上次用的筛选条件，前端据此还原（没存过就交给前端默认值）
        "tapdFilter": c.tapd_filter,
        // UI 设计平台凭证只回传"是否已配置"，绝不回传 Cookie 本身
        "uiLanhuConfigured": c.ui_lanhu_cookie.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false),
        "uiCodesignConfigured": c.ui_codesign_cookie.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false),
        "uiFigmaMode": c.ui_figma_mode.clone().unwrap_or_else(|| "remote".into()),
        // 主题：system | light | dark（脏值一律回落 system）
        "theme": config::normalize_theme(c.theme.as_deref()),
        "recordingShortcut": c
            .recording_shortcut
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| crate::status_bar::DEFAULT_RECORDING_SHORTCUT.to_string()),
        // 开发者工具路径：优先用已保存的，留空时自动探测常见安装位置
        "wechatDevtoolsPath": c
            .wechat_devtools_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(config::detect_wechat_devtools)
            .unwrap_or_default(),
        "hbuilderxPath": c
            .hbuilderx_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(config::detect_hbuilderx)
            .unwrap_or_default(),
        // 对话验收闭环：默认开启，超时默认 180 秒
        "verifyAuto": c.verify_auto.unwrap_or(true),
        "verifyTimeoutSecs": c.verify_timeout_secs.unwrap_or(180).clamp(10, 1800),
        // 对话上下文预算（tokens）与上次选的设计预设
        "contextBudget": c.context_budget.unwrap_or(crate::context::DEFAULT_BUDGET_TOKENS).clamp(10_000, 1_000_000),
        "designPreset": c.design_preset.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "editorial".to_string()),
    }))
}

/// 新建项目时预填的默认父目录：~/ForgeProjects（只是建议位置，不强制）
fn default_project_dir() -> String {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    std::path::Path::new(&home)
        .join("ForgeProjects")
        .to_string_lossy()
        .to_string()
}

/// 读配置并在需要时做一次性迁移：
///
/// 老版本用「产物总目录 + 项目名」定位项目。现在项目可以放在任意位置，
/// 靠 `Config.projects` 这张注册表聚合，`active_project` 也从名字变成了绝对路径。
/// 迁移只做三件事：把老目录里的项目登记进来、把 active 的名字换成路径、剔掉已经消失的路径。
fn load_migrated(app: &tauri::AppHandle) -> Config {
    let mut c = cfg(app);
    if migrate_config(&mut c) {
        let _ = config::save(app, &c);
    }
    c
}

/// 迁移逻辑本身（纯函数，便于单测）：返回是否发生了改动
fn migrate_config(c: &mut Config) -> bool {
    let mut changed = false;

    if c.projects.is_empty() {
        if let Some(root) = c.output_root.clone() {
            if let Ok(list) = generator::list_projects(std::path::Path::new(&root)) {
                for m in list {
                    if config::register(c, std::path::Path::new(&m.path)) {
                        changed = true;
                    }
                }
            }
        }
    }

    if let Some(active) = c.active_project.clone() {
        let is_existing_path =
            std::path::Path::new(&active).is_absolute() && std::path::Path::new(&active).exists();
        if !is_existing_path {
            let hit = c
                .projects
                .iter()
                .find(|p| {
                    std::path::Path::new(p)
                        .file_name()
                        .map(|n| n.to_string_lossy() == active)
                        .unwrap_or(false)
                })
                .cloned();
            c.active_project = hit;
            changed = true;
        }
    }

    let before = c.projects.len();
    c.projects.retain(|p| std::path::Path::new(p).exists());
    if c.projects.len() != before {
        changed = true;
    }
    changed
}

/// 规划超时：规划是「生成项目」的前置步骤，卡住比失败糟——失败还能降级
const PLAN_TIMEOUT_SECS: u64 = 150;

/// 把「一句话描述」交给 Claude，拆成原型页面 + 每页的主要区块。
///
/// 单独成一个命令，是为了让前端在生成项目**之前**先拿到架构：
/// 用户能看到 Claude 拆出了哪些页面，生成时再把 arch 原样传回，不重复调模型。
/// 本命令永远返回一套可用架构（调不到模型就按描述关键词拆），不抛错。
#[tauri::command]
pub async fn plan_architecture(
    app: tauri::AppHandle,
    name: String,
    kind: String,
    ui: String,
    brief: String,
    orientation: Option<String>,
) -> Result<ArchPlan, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let logger = app2.state::<crate::logger::Logger>();
        let c = cfg(&app2);
        let bin = claude_runner::find_claude(c.claude_bin.as_deref()).ok();
        logger.log(
            "INFO",
            "plan",
            &format!("规划原型架构: {} | {}", name, truncate(&brief, 60)),
        );
        let plan = architect::plan_oriented(
            bin.as_deref(),
            &name,
            &kind,
            &ui,
            &brief,
            orientation.as_deref().unwrap_or(""),
            Duration::from_secs(PLAN_TIMEOUT_SECS),
        );
        logger.log(
            "INFO",
            "plan",
            &format!(
                "规划完成（{}）：{} 页{}",
                plan.source,
                plan.pages.len(),
                if plan.note.is_empty() {
                    String::new()
                } else {
                    format!(" | {}", plan.note)
                }
            ),
        );
        plan
    })
    .await
    .map_err(|e| format!("规划执行异常: {}", e))
}

/// 一键生成项目（异步，避免写文件阻塞 UI 主线程）
#[tauri::command]
pub async fn generate_project(
    app: tauri::AppHandle,
    opts: GenerateOptions,
) -> Result<ProjectMeta, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || generate_project_blocking(&app2, opts))
        .await
        .map_err(|e| format!("生成执行异常: {}", e))?
}

fn generate_project_blocking(app: &tauri::AppHandle, opts: GenerateOptions) -> Result<ProjectMeta, String> {
    let _busy = crate::busy::BusyGuard::new(
        "generate",
        &format!("生成项目：{}", opts.name),
        opts.dir.as_str(),
    );
    let logger = app.state::<crate::logger::Logger>();
    let mut opts = opts;
    // 兜底：直接调本命令（老客户端 / 没先规划）时，在这里补一次架构规划。
    // 前端正常路径会先把 arch 规划好传进来，不会重复调用模型。
    if opts.arch.is_none() && opts.pages.is_empty() && !opts.brief.trim().is_empty() {
        let c = cfg(app);
        let bin = claude_runner::find_claude(c.claude_bin.as_deref()).ok();
        let plan = architect::plan_oriented(
            bin.as_deref(),
            &opts.name,
            &opts.kind,
            &opts.ui,
            &opts.brief,
            &opts.orientation,
            Duration::from_secs(PLAN_TIMEOUT_SECS),
        );
        logger.log(
            "INFO",
            "generate",
            &format!("生成前补规划（{}）：{} 页", plan.source, plan.pages.len()),
        );
        opts.arch = Some(plan);
    }
    // 会话 ID 在首次对话时由 Claude 生成并回写，生成项目时留空，
    // 避免预置一个 Claude 侧不存在的 ID 导致 --resume 失败。
    let session_id = "";
    logger.log(
        "INFO",
        "generate",
        &format!(
            "开始生成项目: {} (类型 {} / {} / {} / 数据库 {})",
            opts.name,
            opts.kind,
            opts.frontend,
            opts.backend,
            if opts.backend == "none" { "无".to_string() } else { "mysql 默认".to_string() }
        ),
    );

    let parent = opts.dir.clone();
    let meta = generator::generate(&opts, session_id)?;

    let mut c = load_migrated(app);
    config::register(&mut c, std::path::Path::new(&meta.path));
    c.active_project = Some(meta.path.clone());
    c.last_project_dir = if parent.trim().is_empty() { None } else { Some(parent) };
    config::save(app, &c)?;

    logger.log_for(std::path::Path::new(&meta.path), "INFO", "generate", &format!("项目生成完成: {}", meta.path));
    log_user_input(&logger, std::path::Path::new(&meta.path), "创建项目", &opts.brief);
    // 新建项目后自动生成一份本地项目速览卡（只读扫描，不调模型）
    let _ = crate::context::generate_project_brief(std::path::Path::new(&meta.path));
    Ok(meta)
}

/// 列出所有项目（来自注册表，项目可以在任意位置）
#[tauri::command]
pub fn list_projects(
    app: tauri::AppHandle,
    logger: State<'_, crate::logger::Logger>,
) -> Result<Vec<ProjectMeta>, String> {
    let c = load_migrated(&app);
    let mut projects = Vec::new();
    for p in &c.projects {
        let dir = std::path::Path::new(p);
        match generator::read_meta(dir) {
            Some(mut meta) => {
                // 目录被移动/改名后以注册表里的路径为准
                meta.path = dir.to_string_lossy().to_string();
                // 原型 / UI 的解析耗时：现读现填，左侧列表用它显示「原型 38s」
                let (proto_ms, ui_ms) = durations_of(dir);
                meta.proto_duration_ms = proto_ms;
                meta.ui_duration_ms = ui_ms;
                projects.push(meta);
            }
            None => {
                // 有目录但没有 .forge/project.json（手工放进去的），按目录名补一条占位
                if dir.is_dir() {
                    let (proto_ms, ui_ms) = durations_of(dir);
                    projects.push(ProjectMeta {
                        name: dir
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        path: dir.to_string_lossy().to_string(),
                        created_at: String::new(),
                        proto_duration_ms: proto_ms,
                        ui_duration_ms: ui_ms,
                        ..Default::default()
                    });
                }
            }
        }
    }
    // 置顶的排最前，同为置顶时后置顶的在前，其余按创建时间倒序
    projects.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.pinned_at.cmp(&a.pinned_at))
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    logger.log("DEBUG", "project", &format!("列出项目，共 {} 个", projects.len()));
    Ok(projects)
}

/// 当前在跑的长任务。前端用它让对应 tab 转圈、给退出确认框列清单。
#[tauri::command]
pub fn busy_state() -> Vec<crate::busy::Busy> {
    crate::busy::global().snapshot()
}

/// 用户点「检查更新」/ 启动自动检查：拿 GitHub Releases 的 latest 跟当前版本比。
///
/// 本命令只做「发现新版本」并返回更新说明与安装包直链；下载 / 验签 / 替换 / 重启
/// 由前端 `tauri-plugin-updater` 完成（v1.0.5 起）。
/// 断网 / 没发过版 / 被限流都会返回人话错误，前端直接显示，不弹系统级报错。
#[tauri::command]
pub async fn check_update(app: tauri::AppHandle) -> Result<crate::update::UpdateInfo, String> {
    let current = app.package_info().version.to_string();
    let res = tauri::async_runtime::spawn_blocking({
        let current = current.clone();
        move || crate::update::fetch_latest(&current)
    })
    .await
    .map_err(|e| format!("检查更新任务异常: {}", e))?;
    let logger = app.state::<crate::logger::Logger>();
    match &res {
        Ok(info) => logger.log(
            "INFO",
            "update",
            &format!(
                "检查更新：当前 {} / 最新 {}（{}）",
                info.current,
                info.latest,
                if info.has_update { "有新版" } else { "已是最新" }
            ),
        ),
        Err(e) => logger.log("WARN", "update", &format!("检查更新失败: {}", e)),
    }
    res
}

/// 取应用内更新清单（`latest.json`）。
///
/// 不走 `github.com/.../releases/latest/download/latest.json` —— 部分网络（国内常见）
/// 连不上 github.com，会一直卡在「检查安装包」。这里改走 `api.github.com` 的资产接口，
/// 拿到的清单里下载地址本来也是 api.github.com，整条链路不依赖 github.com。
///
/// 前端用 20 秒超时兜底，弱网时能明确报错，而不是无限转圈。
#[tauri::command]
pub async fn prepare_update(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let current = app.package_info().version.to_string();
    let res = tauri::async_runtime::spawn_blocking({
        let current = current.clone();
        move || crate::update::fetch_manifest(&current)
    })
    .await
    .map_err(|e| format!("获取更新清单任务异常: {}", e))?;
    let logger = app.state::<crate::logger::Logger>();
    match &res {
        Ok(v) => logger.log(
            "INFO",
            "update",
            &format!(
                "取到更新清单：v{}",
                v.get("version").and_then(|x| x.as_str()).unwrap_or("?")
            ),
        ),
        Err(e) => logger.log("WARN", "update", &format!("取更新清单失败: {}", e)),
    }
    res
}

/// 下载并安装应用内更新。进度通过 `forge://update-progress` 事件推给前端。
///
/// 下载自己做（而不是 `download_and_install`），为了能设置连接 / 首包超时并在
/// 「官方地址十几 KB/s」时自动换反代通道；下完仍交给 `Update::install` 验签安装。
/// 前端拿到 `Ok` 后调用 `relaunch()`；Windows 上安装器拉起后进程会自行退出。
#[tauri::command]
pub async fn install_update(
    app: tauri::AppHandle,
    mut manifest: serde_json::Value,
    channel: Option<String>,
) -> Result<(), String> {
    use tauri::Emitter;
    use tauri_plugin_updater::UpdaterExt;

    // 选 Gitee 线路时把清单平台地址换成镜像地址；没同步镜像就明确报错
    crate::update::apply_channel_to_manifest(&mut manifest, channel.as_deref())?;
    let logger = app.state::<crate::logger::Logger>();
    let updater = app
        .updater_builder()
        .build()
        .map_err(|e| format!("初始化更新器失败：{}", e))?;
    let update = updater
        .restore_update(manifest)
        .map_err(|e| format!("更新清单不可用：{}", e))?
        .ok_or_else(|| "当前已是最新版本，不需要更新".to_string())?;
    let version = update.version.clone();
    let urls = crate::update::download_candidates(update.download_url.as_str(), channel.as_deref());
    let channel_label = crate::update::UPDATE_CHANNELS
        .iter()
        .find(|(id, _)| *id == crate::update::normalize_channel(channel.as_deref()))
        .map(|(_, label)| *label)
        .unwrap_or("GitHub 官方");
    logger.log(
        "INFO",
        "update",
        &format!("开始应用内更新到 v{}（线路：{}）", version, channel_label),
    );
    let _ = app.emit(
        "forge://update-progress",
        serde_json::json!({ "event": "Started", "version": version }),
    );

    let bytes = tauri::async_runtime::spawn_blocking({
        let app = app.clone();
        let version = version.clone();
        move || download_update_package(&app, &urls, &version)
    })
    .await
    .map_err(|e| format!("下载更新任务异常: {}", e))??;

    // 验签 + 替换；签名不对会在这里失败，不会装半个包
    update
        .install(&bytes)
        .map_err(|e| format!("安装更新失败：{}", e))?;

    logger.log("INFO", "update", &format!("v{} 安装完成，等待重启", version));
    Ok(())
}

/// 按用户选中的单条线路下载；失败就明确报错，不再自动换线路。
///
/// 判定「卡住」：连接 10 秒超时、单次请求最长 120 秒；前 12 秒还下不到 512 KB
/// 就报错，让用户自己换线路重试。下载结果不做校验，交给 `Update::install` 验签。
fn download_update_package(
    app: &tauri::AppHandle,
    urls: &[String],
    version: &str,
) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use std::time::{Duration, Instant};
    use tauri::Emitter;

    let logger = app.state::<crate::logger::Logger>();
    let mut errors: Vec<String> = Vec::new();
    // 单条线路：只在请求失败或不完整时记下原因，交给上层明确报错，不自动换线路
    for url in urls.iter() {
        let host = reqwest::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()))
            .unwrap_or_else(|| url.clone());
        logger.log(
            "INFO",
            "update",
            &format!("更新包下载线路: {}", host),
        );
        let client = match reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                errors.push(format!("创建下载客户端失败: {}", e));
                continue;
            }
        };
        let mut resp = match client
            .get(url)
            .header("User-Agent", format!("Forge/{}", version))
            .send()
        {
            Ok(r) => r,
            Err(e) => {
                errors.push(format!("{}: {}", host, e));
                continue;
            }
        };
        if !resp.status().is_success() {
            errors.push(format!("{}: HTTP {}", host, resp.status()));
            continue;
        }
        let total = resp.content_length().unwrap_or(0);
        let _ = app.emit(
            "forge://update-progress",
            serde_json::json!({
                "event": "Progress", "got": 0, "total": total, "channel": host
            }),
        );
        let mut buf: Vec<u8> = Vec::with_capacity(total as usize);
        let mut chunk = [0u8; 64 * 1024];
        let start = Instant::now();
        let mut last_emit = Instant::now();
        let mut failure: Option<String> = None;
        loop {
            match resp.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if last_emit.elapsed() >= Duration::from_millis(150) {
                        last_emit = Instant::now();
                        let _ = app.emit(
                            "forge://update-progress",
                            serde_json::json!({
                                "event": "Progress",
                                "got": buf.len(),
                                "total": total,
                                "channel": host
                            }),
                        );
                    }
                    // 前 12 秒还不到 512 KB：不再偷偷换线路，报错让用户自己选
                    if start.elapsed() >= Duration::from_secs(12)
                        && buf.len() < 512 * 1024
                    {
                        failure = Some(format!(
                            "{} 前 12 秒只下了 {} KB，可到更新弹窗换一条线路重试",
                            host,
                            buf.len() / 1024
                        ));
                        break;
                    }
                }
                Err(e) => {
                    failure = Some(format!("{}: {}", host, e));
                    break;
                }
            }
        }
        if let Some(msg) = failure {
            return Err(msg);
        }
        if total > 0 && buf.len() as u64 != total {
            errors.push(format!(
                "{}: 下载不完整（{}/{} 字节）",
                host,
                buf.len(),
                total
            ));
            continue;
        }
        logger.log(
            "INFO",
            "update",
            &format!("更新包下载完成：{} 字节（{}）", buf.len(), host),
        );
        let _ = app.emit(
            "forge://update-progress",
            serde_json::json!({ "event": "Finished" }),
        );
        return Ok(buf);
    }
    Err(format!("所有下载通道都失败了：{}", errors.join("；")))
}

/// 应用自身信息：设置页「关于」用它显示版本，顺带告诉前端发布仓库地址。
#[tauri::command]
pub fn app_version(app: tauri::AppHandle) -> serde_json::Value {
    let p = app.package_info();
    serde_json::json!({
        "name": p.name,
        "version": p.version.to_string(),
        "identifier": app.config().identifier,
        "repo": crate::update::UPDATE_REPO,
        "tauriVersion": tauri::VERSION,
        "platform": crate::update::platform_tag(),
    })
}

/// 用户在「退出会中止任务」的确认框里点了确认：先把子进程结束，再退出。
#[tauri::command]
pub fn quit_app(app: tauri::AppHandle) {
    let killed = crate::busy::global().kill_children();
    app.state::<crate::logger::Logger>().log(
        "INFO",
        "app",
        &format!("用户确认退出，已结束 {} 个后台 claude 进程", killed),
    );
    app.exit(0);
}

/// 读一个项目的解析耗时（原型 / UI 各一次分析）。
///
/// 不写进 `.forge/project.json`：那是项目自己的元数据，跟着仓库走；
/// 而「解析花了多久」是本机的一次运行记录，读的时候现取更不容易变脏。
pub fn durations_of(dir: &std::path::Path) -> (u64, u64) {
    (
        crate::prototype::state(dir).duration_ms,
        crate::ui_design::state(dir).duration_ms,
    )
}

/// 选择当前项目（参数是项目根目录的绝对路径）
#[tauri::command]
pub fn select_project(
    app: tauri::AppHandle,
    project: String,
    logger: State<'_, crate::logger::Logger>,
) -> Result<(), String> {
    let mut c = load_migrated(&app);
    let dir = resolve_project_dir(&c, &project)?;
    config::register(&mut c, &dir);
    c.active_project = Some(dir.to_string_lossy().to_string());
    config::save(&app, &c)?;
    // 老项目（升级前创建/导入）也补装内置技能：切到它就拥有 grilling / find-skills
    let _ = crate::builtin_skills::ensure(&dir);
    crate::generator::ensure_forge_ignored(&dir);
    // 之后所有日志（对话 / 原型 / UI / 缺陷）都落到这个项目的 .forge/logs/
    logger.set_project(Some(dir.clone()));
    logger.log("INFO", "project", &format!("切换当前项目: {}", dir.display()));
    Ok(())
}

/// 获取项目元数据
#[tauri::command]
pub fn get_project_meta(app: tauri::AppHandle, project: String) -> Result<ProjectMeta, String> {
    let dir = project_dir(&app, &project)?;
    generator::read_meta(&dir).ok_or_else(|| format!("不是 Forge 项目（缺 .forge/project.json）: {}", dir.display()))
}

/// 只识别不写入：导入前给用户看识别结果
#[tauri::command]
pub async fn detect_project(path: String) -> Result<crate::import::Detection, String> {
    tauri::async_runtime::spawn_blocking(move || crate::import::detect(std::path::Path::new(&path)))
        .await
        .map_err(|e| format!("识别项目异常: {}", e))?
}

/// 导入已有项目：识别架构（可带 Claude 深度识别结论）→ 写 .forge/project.json → 登记
#[tauri::command]
pub async fn import_project(
    app: tauri::AppHandle,
    path: String,
    kind: Option<String>,
    orientation: Option<String>,
    ai: Option<crate::import::AiAnalysis>,
    workspace_id: Option<String>,
    workspace_name: Option<String>,
) -> Result<ProjectMeta, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = std::path::Path::new(&path);
        let mut meta = crate::import::import(dir, kind.as_deref(), orientation.as_deref(), ai.as_ref())?;
        // 新建/导入弹窗里的选填绑定：选了就写进项目元数据，跟着项目走
        let ws_id = workspace_id.as_deref().map(str::trim).unwrap_or("").to_string();
        if !ws_id.is_empty() {
            meta.tapd_workspace_id = ws_id;
            meta.tapd_workspace_name = workspace_name
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            generator::write_meta(std::path::Path::new(&meta.path), &meta)?;
        }
        ensure_forge_ignored(std::path::Path::new(&meta.path));
        // 项目记忆体系技能已在 import() 里补装；这里只出日志说明
        let pms_msg = if crate::memory_skill::installed(std::path::Path::new(&meta.path)) {
            "project-memory-system 技能已就绪"
        } else {
            "project-memory-system 技能未装上（写入失败）"
        };
        let skills_msg = if crate::builtin_skills::all_installed(std::path::Path::new(&meta.path)) {
            "grilling / find-skills 已就绪"
        } else {
            "grilling / find-skills 未装上（写入失败）"
        };
        let mut c = load_migrated(&app2);
        config::register(&mut c, std::path::Path::new(&meta.path));
        c.active_project = Some(meta.path.clone());
        config::save(&app2, &c)?;
        let l = app2.state::<crate::logger::Logger>();
        l.log_for(std::path::Path::new(&meta.path), "INFO", "project", &format!("导入项目: {} ({}) | {}；{}", meta.name, meta.path, pms_msg, skills_msg));
        // 导入后自动生成项目速览卡（技术栈 / 入口 / 命令 / 目录地图，只读扫描）
        let _ = crate::context::generate_project_brief(std::path::Path::new(&meta.path));
        Ok(meta)
    })
    .await
    .map_err(|e| format!("导入项目异常: {}", e))?
}

/// 列出项目的规范文件（导入弹窗 / 聊天页展示用，纯本地扫描，不调模型）
#[tauri::command]
pub fn project_specs(path: String) -> Result<serde_json::Value, String> {
    let pack = crate::spec::discover(std::path::Path::new(&path));
    serde_json::to_value(&pack).map_err(|e| e.to_string())
}

/// Claude 深度识别：让模型真的去翻目录，核实/推翻启发式识别的结论。
/// 解析不出可用结果时返回启发式结果 + note，不报错——导入流程不能卡在识别上。
#[tauri::command]
pub async fn analyze_project(app: tauri::AppHandle, path: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let logger = app2.state::<crate::logger::Logger>();
        let dir = std::path::Path::new(&path).to_path_buf();
        let det = crate::import::detect(&dir)?;
        let c = cfg(&app2);
        let bin = match claude_runner::find_claude(c.claude_bin.as_deref()) {
            Ok(b) => b,
            Err(e) => {
                logger.log_for(&dir, "WARN", "analyze", &format!("深度识别不可用: {}", e));
                return Ok(serde_json::json!({
                    "detection": det,
                    "summary": "",
                    "source": "heuristic",
                    "note": e,
                }));
            }
        };
        logger.log_for(&dir, "INFO", "analyze", &format!("Claude 深度识别项目: {}", path));
        let prompt = crate::import::analysis_prompt(&path, &det);
        let raw = match crate::architect::run_claude(
            &bin,
            &prompt,
            &dir,
            Duration::from_secs(PLAN_TIMEOUT_SECS),
        ) {
            Ok(r) => r,
            Err(e) => {
                logger.log_for(&dir, "WARN", "analyze", &format!("深度识别失败: {}", e));
                return Ok(serde_json::json!({
                    "detection": det,
                    "summary": "",
                    "source": "heuristic",
                    "note": e,
                }));
            }
        };
        match crate::import::parse_analysis(&raw) {
            Some(ai) => {
                let mut merged = det;
                crate::import::merge_ai(&mut merged, &ai);
                let summary = ai.summary.clone();
                logger.log_for(
                    &dir,
                    "INFO",
                    "analyze",
                    &format!("深度识别完成: {} / {} / {}", merged.kind, merged.frontend, merged.backend),
                );
                Ok(serde_json::json!({
                    "detection": merged,
                    "ai": ai,
                    "summary": summary,
                    "source": "claude",
                    "note": "",
                }))
            }
            None => Ok(serde_json::json!({
                "detection": det,
                "summary": "",
                "source": "heuristic",
                "note": "Claude 返回的内容不是可用的 JSON，保留快速识别结果",
            })),
        }
    })
    .await
    .map_err(|e| format!("深度识别异常: {}", e))?
}

/// 给 UI / 原型 / 复刻等提示词用的项目选型说明：
/// 技术栈 + 小游戏方向 + 不可更改的项目类型硬门禁。
fn project_meta_hint(meta: &ProjectMeta) -> String {
    let mut s = format!(
        "类型: {} / 前端: {} / UI: {} / 后端: {} / 数据库: {}",
        meta.kind, meta.frontend, meta.ui, meta.backend, meta.database
    );
    if meta.kind == crate::generator::KIND_MINIGAME {
        let (w, h) = crate::generator::orientation_size(&meta.orientation);
        s.push_str(&format!(
            " / 方向: {}（{:.0}×{:.0}）",
            crate::generator::orientation_label(&meta.orientation),
            w,
            h
        ));
    }
    s.push_str(&crate::generator::kind_gate_rule_full(
        &meta.kind,
        &meta.frontend,
        &meta.orientation,
    ));
    s
}

/// 注册表里按路径（或老版本的「项目名」）找到项目目录
fn resolve_project_dir(c: &Config, project: &str) -> Result<std::path::PathBuf, String> {
    let p = std::path::PathBuf::from(project);
    if p.is_absolute() {
        if p.is_dir() {
            return Ok(p);
        }
        return Err(format!("项目目录不存在: {}", p.display()));
    }
    // 兼容：早期调用方传的是项目名
    for reg in &c.projects {
        let dir = std::path::Path::new(reg);
        if dir.file_name().map(|n| n.to_string_lossy() == project).unwrap_or(false) {
            return Ok(dir.to_path_buf());
        }
    }
    Err(format!("找不到项目: {}（它可能已被移动或删除）", project))
}

/// 解析项目目录（参数可以是绝对路径，也可以是项目名）
fn project_dir(app: &tauri::AppHandle, project: &str) -> Result<std::path::PathBuf, String> {
    let c = load_migrated(app);
    resolve_project_dir(&c, project)
}

/// 画布源文件位置：prototype/canvas.json（与 frontend/、backend/ 同级目录内）
fn canvas_path(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("prototype/canvas.json")
}

fn write_canvas(dir: &std::path::Path, canvas: &crate::canvas::Canvas) -> Result<(), String> {
    let p = canvas_path(dir);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建原型目录失败: {}", e))?;
    }
    let text = serde_json::to_string_pretty(canvas).map_err(|e| e.to_string())?;
    std::fs::write(&p, text).map_err(|e| format!("写入画布失败: {}", e))
}

/// 读取原型画布。文件缺失或是旧版描述式结构时，自动重建为可编辑线框并立即固化落盘。
#[tauri::command]
pub async fn load_canvas(
    app: tauri::AppHandle,
    project: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let main_file = canvas_path(&dir);
        let legacy_file = dir.join(".forge/canvas.json");

        let raw = std::fs::read_to_string(&main_file)
            .ok()
            .or_else(|| std::fs::read_to_string(&legacy_file).ok());

        let meta: Option<ProjectMeta> = std::fs::read_to_string(dir.join(".forge/project.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        let ui = meta.as_ref().map(|m| m.ui.clone()).unwrap_or_default();
        let name = meta
            .as_ref()
            .map(|m| m.name.clone())
            .unwrap_or_else(|| project.clone());

        let existed = main_file.exists();
        let canvas = crate::canvas::normalize(
            raw.as_deref(),
            &name,
            &ui,
            &["首页".to_string(), "列表页".to_string()],
        );

        // 固化：无论新建还是迁移，都立刻写回 prototype/canvas.json
        write_canvas(&dir, &canvas)?;
        if !existed {
            let l = app2.state::<crate::logger::Logger>();
            l.log(
                "INFO",
                "prototype",
                &format!("初始化原型画布: {} ({} 页)", canvas_path(&dir).display(), canvas.pages.len()),
            );
        }
        serde_json::to_value(&canvas).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("读取画布异常: {}", e))?
}

/// 保存画布（编辑器默认自动保存，无需手动触发）
#[tauri::command]
pub async fn save_canvas(
    app: tauri::AppHandle,
    project: String,
    canvas: crate::canvas::Canvas,
) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let pages = canvas.pages.len();
        let nodes: usize = canvas.pages.iter().map(|p| p.nodes.len()).sum();
        write_canvas(&dir, &canvas)?;
        let l = app2.state::<crate::logger::Logger>();
        l.log("DEBUG", "prototype", &format!("画布已自动保存: {} 页 / {} 个元素", pages, nodes));
        Ok(())
    })
    .await
    .map_err(|e| format!("保存画布异常: {}", e))?
}

/// 导出成品原型：把画布渲染成 prototype/index.html（可直接用浏览器打开），
/// 同时把当前画布写回 canvas.json，保证源文件与成品一致。
#[tauri::command]
pub async fn export_prototype(
    app: tauri::AppHandle,
    project: String,
    canvas: crate::canvas::Canvas,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        write_canvas(&dir, &canvas)?;
        let out = dir.join("prototype/index.html");
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建原型目录失败: {}", e))?;
        }
        std::fs::write(&out, crate::canvas::export_html(&canvas))
            .map_err(|e| format!("写入原型失败: {}", e))?;
        // 导出也是一次内容变更，存档后才能和后续修改对照
        let _ = crate::prototype::snapshot_version(&dir, "画布导出");
        let l = app2.state::<crate::logger::Logger>();
        l.log("INFO", "prototype", &format!("导出成品原型: {}", out.display()));
        Ok(out.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("导出原型异常: {}", e))?
}


/// 读取原型导入状态（是否导入过、来源、成品路径；正文走 read_prototype_html）
#[tauri::command]
pub async fn prototype_state(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::prototype::state(&dir))
    })
    .await
    .map_err(|e| format!("读取原型状态异常: {}", e))?
}

/// 读取原型线索清单（每次修改原型时由 Claude 提炼，供左侧浮窗展示）
#[tauri::command]
pub async fn prototype_clues(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::prototype::ClueList, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::prototype::read_clues(&dir))
    })
    .await
    .map_err(|e| format!("读取原型线索异常: {}", e))?
}

/// 读取原型功能标签（用户标注，等同项目需求；清空/重导入原型不会丢）
#[tauri::command]
pub async fn prototype_tags(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<crate::prototype::ProtoTag>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::prototype::read_tags(&dir)
    })
    .await
    .map_err(|e| format!("读取功能标签异常: {}", e))?
}

/// 保存原型功能标签（全量覆盖写；后端做校验/补 id/坐标归一）
#[tauri::command]
pub async fn prototype_tags_save(
    app: tauri::AppHandle,
    project: String,
    tags: Vec<crate::prototype::ProtoTag>,
) -> Result<Vec<crate::prototype::ProtoTag>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::prototype::save_tags(&dir, &tags)
    })
    .await
    .map_err(|e| format!("保存功能标签异常: {}", e))?
}

/// 读取首版骨架进度：优先 `.forge/prototype/skeleton.json`；
/// 老项目没有进度文件时从项目日志还原，避免重启后把所有页面误判成已完成。
#[tauri::command]
pub async fn prototype_skeleton_state(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::prototype::SkeletonState>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::prototype::read_skeleton(&dir).or_else(|| crate::prototype::skeleton_from_logs(&dir)))
    })
    .await
    .map_err(|e| format!("读取首版骨架进度异常: {}", e))?
}

/// 保存首版骨架进度（每页开始 / 完成 / 失败时调用），供重启后如实展示与重试。
#[tauri::command]
pub async fn prototype_skeleton_save(
    app: tauri::AppHandle,
    project: String,
    skeleton: crate::prototype::SkeletonState,
) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::prototype::write_skeleton(&dir, &skeleton)
    })
    .await
    .map_err(|e| format!("保存首版骨架进度异常: {}", e))?
}

/// 读取成品原型 HTML（供前端转成 data: URL 填进 iframe）
#[tauri::command]
pub async fn read_prototype_html(app: tauri::AppHandle, project: String) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::prototype::read_html(&dir)
    })
    .await
    .map_err(|e| format!("读取原型预览异常: {}", e))?
}

/// 原型历史版本列表（新版本在前）
#[tauri::command]
pub async fn prototype_versions(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<crate::prototype::VersionEntry>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::prototype::list_versions(&dir))
    })
    .await
    .map_err(|e| format!("读取原型版本列表异常: {}", e))?
}

/// 读取某个历史版本的 HTML，用于在预览里切过去看
#[tauri::command]
pub async fn read_prototype_version(
    app: tauri::AppHandle,
    project: String,
    id: String,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::prototype::read_version(&dir, &id)
    })
    .await
    .map_err(|e| format!("读取原型历史版本异常: {}", e))?
}

/// 恢复到某个历史版本（恢复前会自动备份当前内容）
#[tauri::command]
pub async fn restore_prototype_version(
    app: tauri::AppHandle,
    project: String,
    id: String,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let st = crate::prototype::restore_version(&dir, &id)?;
        let l = app2.state::<crate::logger::Logger>();
        l.log("INFO", "prototype", &format!("恢复原型历史版本: {}", id));
        Ok(st)
    })
    .await
    .map_err(|e| format!("恢复原型历史版本异常: {}", e))?
}

/// 清空已导入的原型（重新上传前调用）
#[tauri::command]
pub async fn clear_prototype(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::prototype::clear(&dir)?;
        Ok(crate::prototype::state(&dir))
    })
    .await
    .map_err(|e| format!("清空原型异常: {}", e))?
}

/// 单张粘贴截图的大小上限（base64 解码后）
const MAX_PASTE_BYTES: usize = 20 * 1024 * 1024;

fn paste_ext(ext: &str) -> &'static str {
    match ext.trim().trim_start_matches('.').to_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "gif" => "gif",
        "webp" => "webp",
        _ => "png",
    }
}

fn looks_like_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || (bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

/// 保存对话区粘贴的截图。
///
/// 只落到项目 `.forge/paste/`（已在 `.gitignore` 里），返回绝对路径交给 Claude Read；
/// 不写任何日志内容、不碰项目源码。图片格式按文件头校验，避免把任意文件塞进来。
#[tauri::command]
pub async fn save_paste_image(
    app: tauri::AppHandle,
    project: String,
    data: String,
    ext: Option<String>,
) -> Result<serde_json::Value, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        // 兼容前端误传 data:image/png;base64,... 的整串
        let raw = data.rsplit(',').next().unwrap_or(&data).trim();
        if raw.is_empty() {
            return Err("粘贴的图片是空的".to_string());
        }
        let bytes = STANDARD
            .decode(raw)
            .map_err(|e| format!("图片数据解析失败: {}", e))?;
        if bytes.is_empty() {
            return Err("粘贴的图片是空的".to_string());
        }
        if bytes.len() > MAX_PASTE_BYTES {
            return Err("截图太大（上限 20MB），请压缩后再试".to_string());
        }
        if !looks_like_image(&bytes) {
            return Err("粘贴的内容不是可识别的图片（支持 PNG / JPG / GIF / WebP）".to_string());
        }

        let ext = paste_ext(ext.as_deref().unwrap_or("png"));
        let out_dir = dir.join(".forge/paste");
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("创建截图目录失败: {}", e))?;
        ensure_forge_ignored(&dir);

        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
        let short = uuid::Uuid::new_v4().simple().to_string();
        let name = format!("paste-{}-{}.{}", stamp, &short[..8], ext);
        let path = out_dir.join(&name);
        std::fs::write(&path, &bytes).map_err(|e| format!("保存截图失败: {}", e))?;

        Ok(serde_json::json!({
            "path": path.to_string_lossy().to_string(),
            "name": name,
            "bytes": bytes.len(),
        }))
    })
    .await
    .map_err(|e| format!("保存截图异常: {}", e))?
}

/// 导入原型（本地文件 / 在线地址），交给 Claude 解析成项目内预览文件。
/// 流式事件推给前端展示解析过程，结束后返回最新原型状态。
#[tauri::command]
pub async fn import_prototype(
    app: tauri::AppHandle,
    project: String,
    source: crate::prototype::ProtoSource,
    channel: Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        import_prototype_blocking(&app2, &project, source, &channel)
    })
    .await
    .map_err(|e| format!("解析原型异常: {}", e))?
}

/// 自动补写的最大轮数。每一轮都是一次独立的 `claude -p`，
/// 两轮还不成说明来源本身不适合一次成稿，宁可明确报错也不要给空白页。
const PROTO_REPAIR_ROUNDS: usize = 2;

fn import_prototype_blocking(
    app: &tauri::AppHandle,
    project: &str,
    source: crate::prototype::ProtoSource,
    channel: &Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let _busy = crate::busy::BusyGuard::new(
        "prototype",
        &format!("解析原型：{}", source.label()),
        project,
    );
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;

    logger.log_for(
        &dir,
        "INFO",
        "prototype",
        &format!("导入原型（{}）: {} → {}", source.kind(), source.label(), dir.display()),
    );
    let started = std::time::Instant::now();
    let _ = channel.send(StreamEvent::Notice {
        message: "正在读取原型来源…".to_string(),
    });

    // 先把上一版清干净，避免半成品混在一起
    crate::prototype::clear(&dir)?;

    let prepared = crate::prototype::prepare_source(&dir, &source)?;
    let prompt = crate::prototype::build_prompt(&source, &prepared);
    // 原型页的一切生成都限定在 `prototype/`，Claude 的读写权限范围也只覆盖这里，
    // 不会误改项目源码、配置或 `.forge/`。
    let proto_dir = dir.join("prototype");
    std::fs::create_dir_all(&proto_dir).map_err(|e| format!("创建原型目录失败: {}", e))?;
    let page_count = prepared.pages.len() as u32;
    if page_count > 1 {
        let _ = channel.send(StreamEvent::Notice {
            message: format!("来源包含 {} 个页面，会分页生成后逐轮补齐", page_count),
        });
    }

    let _ = channel.send(StreamEvent::Notice {
        message: "Claude 正在解析并生成预览，这一步可能需要十几秒…".to_string(),
    });

    let (_session, collected) = claude_runner::run_chat_collect(
        &bin,
        &proto_dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("prototype", &dir.to_string_lossy())),
        channel,
    )?;

    // Claude 没写文件就尝试从回复里抠 HTML 兜底
    match crate::prototype::ensure_preview(&dir, &collected) {
        Ok(true) => {
            let _ = channel.send(StreamEvent::Notice {
                message: "已从 Claude 的回复中提取原型并写入预览文件".to_string(),
            });
        }
        Ok(false) => {}
        Err(e) => {
            let _ = channel.send(StreamEvent::Notice {
                message: format!("{}，将尝试自动补写", e),
            });
        }
    }

    // 验收：占位符、空壳、截断都算没写完，自动补写而不是把空白预览丢给用户
    let mut check = crate::prototype::verify_preview(&dir);
    let mut round = 0usize;
    while !check.ok && round < PROTO_REPAIR_ROUNDS {
        round += 1;
        let _ = channel.send(StreamEvent::Notice {
            message: format!(
                "成品还不完整（{}），正在自动补写第 {} 轮…",
                check.issues.join("；"),
                round
            ),
        });
        logger.log_for(
            &dir,
            "WARN",
            "prototype",
            &format!("原型成品验收未通过（第 {} 轮补写前）: {}", round, check.issues.join("；")),
        );
        let repair = crate::prototype::build_repair_prompt(&source, &prepared, &check.issues);
        match claude_runner::run_chat_collect(&bin, &proto_dir.to_string_lossy(), &repair, c.model.as_deref(), Some(("prototype", &dir.to_string_lossy())), channel) {
            Ok((_, text)) => {
                // 补写轮里 Claude 也可能只在回复里贴代码，兜底一次
                let _ = crate::prototype::ensure_preview(&dir, &text);
            }
            Err(e) => {
                let _ = channel.send(StreamEvent::Notice {
                    message: format!("第 {} 轮补写失败：{}", round, e),
                });
                break;
            }
        }
        check = crate::prototype::verify_preview(&dir);
    }

    if !check.ok {
        logger.log_for(&dir, "ERROR", "prototype", &format!("原型解析失败: {}", check.issues.join("；")));
        return Err(format!(
            "原型解析结果不可用：{}（已自动补写 {} 轮）\n可以在对话里让 Claude 继续补，或换一份更聚焦的原型来源",
            check.issues.join("；"),
            round
        ));
    }

    let duration_ms = started.elapsed().as_millis() as u64;
    let state = crate::prototype::finish(&dir, &source, duration_ms, page_count)?;
    if !state.exists {
        return Err("原型解析结束，但没有生成可预览的文件".to_string());
    }
    logger.log_for(
        &dir,
        "INFO",
        "prototype",
        &format!(
            "原型导入完成: {} | 来源 {} | {} 页 | 用时 {} 秒 | {} 字节 / 正文 {} 字",
            crate::prototype::PREVIEW_REL,
            source.label(),
            page_count,
            duration_ms / 1000,
            check.bytes,
            check.text_len
        ),
    );
    let _ = channel.send(StreamEvent::Notice {
        message: format!("原型已生成（{} 页，用时 {} 秒）", page_count, duration_ms / 1000),
    });
    Ok(state)
}

// ---------- UI 设计稿：蓝湖 / CoDesign / Figma ----------

/// 读取 UI 面板状态（是否已分析 / 复刻、来源、更新时间）
#[tauri::command]
pub async fn ui_state(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::ui_design::UiState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::ui_design::state(&dir))
    })
    .await
    .map_err(|e| format!("读取 UI 状态异常: {}", e))?
}

/// 启动（或复用）项目前端 dev server，供 UI 页「查看页面」内嵌预览。
#[tauri::command]
pub async fn ui_preview_start(
    app: tauri::AppHandle,
    project: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let (url, port, frontend) = crate::preview::start(&dir)?;
        app2.state::<crate::logger::Logger>().log(
            "INFO",
            "preview",
            &format!("启动前端预览: {} -> {}", frontend.display(), url),
        );
        Ok(serde_json::json!({
            "url": url,
            "port": port,
            "dir": frontend.to_string_lossy().to_string(),
        }))
    })
    .await
    .map_err(|e| format!("启动前端预览异常: {}", e))?
}

/// 停止项目的前端 dev server（关闭预览窗口时调用）。
#[tauri::command]
pub async fn ui_preview_stop(app: tauri::AppHandle, project: String) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::preview::stop(&dir);
        Ok(())
    })
    .await
    .map_err(|e| format!("停止前端预览异常: {}", e))?
}

/// 读取设计稿分析文档
#[tauri::command]
pub async fn ui_read_analysis(app: tauri::AppHandle, project: String) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::ui_design::read_analysis(&dir)
    })
    .await
    .map_err(|e| format!("读取分析结果异常: {}", e))?
}

/// 读分析阶段产出的页面清单（含预览图状态），前端据此画页面画廊。
/// 老项目没有 pages.json 时返回空数组（界面回落到「整份复刻」）。
#[tauri::command]
pub async fn ui_pages(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<crate::ui_design::UiPageInfo>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::ui_design::pages_with_status(&dir))
    })
    .await
    .map_err(|e| format!("读取页面清单异常: {}", e))?
}

/// 读某一页的预览图，返回 data URL 给前端展示。
#[tauri::command]
pub async fn ui_page_image(
    app: tauri::AppHandle,
    project: String,
    index: usize,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::ui_design::page_image_data_url(&dir, index)
    })
    .await
    .map_err(|e| format!("读取页面预览图异常: {}", e))?
}

/// 读取某一页按 UI 规范重绘的设计稿 HTML，前端用 iframe 渲染。
#[tauri::command]
pub async fn ui_page_design(
    app: tauri::AppHandle,
    project: String,
    index: usize,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::ui_design::read_design(&dir, index)
    })
    .await
    .map_err(|e| format!("读取 UI 设计稿异常: {}", e))?
}

/// 上传 / 粘贴某一页的设计截图。`data_url` 与 `source_path` 二选一。
#[tauri::command]
pub async fn ui_save_page_image(
    app: tauri::AppHandle,
    project: String,
    index: usize,
    data_url: Option<String>,
    source_path: Option<String>,
) -> Result<Vec<crate::ui_design::UiPageInfo>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let pages = crate::ui_design::save_page_image(
            &dir,
            index,
            data_url.as_deref(),
            source_path.as_deref(),
        )?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "ui",
            &format!(
                "更新设计稿页面截图：第 {} 页（{}）",
                index + 1,
                pages.get(index).map(|p| p.name.as_str()).unwrap_or("未知")
            ),
        );
        Ok(pages)
    })
    .await
    .map_err(|e| format!("保存页面截图异常: {}", e))?
}

/// 单页复刻 / 修改：只处理这一页，带图 + 分析文档 + 项目规范，支持停止。
#[tauri::command]
pub async fn ui_page_task(
    app: tauri::AppHandle,
    project: String,
    index: usize,
    mode: String,
    instruction: String,
    channel: Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        ui_page_task_blocking(&app2, &project, index, &mode, &instruction, &channel)
    })
    .await
    .map_err(|e| format!("单页任务异常: {}", e))?
}

/// 清空 UI 面板产物（换设计稿 / 重新分析前调用）
#[tauri::command]
pub async fn ui_clear(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::ui_design::UiState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::ui_design::clear(&dir)
    })
    .await
    .map_err(|e| format!("清空 UI 状态异常: {}", e))?
}

/// 保存 UI 设计平台的凭证（只写本机配置，不进项目）
#[tauri::command]
pub fn ui_save_credentials(
    app: tauri::AppHandle,
    lanhu_cookie: Option<String>,
    codesign_cookie: Option<String>,
    figma_mode: Option<String>,
) -> Result<serde_json::Value, String> {
    let mut c = cfg(&app);
    if let Some(v) = lanhu_cookie {
        c.ui_lanhu_cookie = Some(v);
    }
    if let Some(v) = codesign_cookie {
        c.ui_codesign_cookie = Some(v);
    }
    if let Some(v) = figma_mode {
        c.ui_figma_mode = Some(v);
    }
    config::save(&app, &c)?;
    Ok(serde_json::json!({
        "lanhuConfigured": c.ui_lanhu_cookie.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false),
        "codesignConfigured": c.ui_codesign_cookie.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false),
        "figmaMode": c.ui_figma_mode.clone().unwrap_or_else(|| "remote".into()),
    }))
}

/// 分析设计稿：注入对应平台的 MCP，让 Claude 读取并把结构化分析写入项目。
#[tauri::command]
pub async fn ui_analyze(
    app: tauri::AppHandle,
    project: String,
    kind: String,
    link: String,
    channel: Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        ui_analyze_blocking(&app2, &project, &kind, &link, &channel)
    })
    .await
    .map_err(|e| format!("分析设计稿异常: {}", e))?
}

fn ui_page_task_blocking(
    app: &tauri::AppHandle,
    project: &str,
    index: usize,
    mode: &str,
    instruction: &str,
    channel: &Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    use crate::ui_design::UiKind;

    let mode = match mode.trim() {
        "replicate" => "replicate",
        "modify" => "modify",
        other => return Err(format!("不支持的单页任务模式: {}（只支持 replicate / modify）", other)),
    };
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;

    // 没分析过就不能做单页任务
    let _ = crate::ui_design::read_analysis(&dir)?;
    let pages = crate::ui_design::pages_with_status(&dir);
    let page = pages
        .get(index)
        .ok_or_else(|| format!("页面序号 {} 不存在，请重新分析设计稿", index))?
        .clone();
    if mode == "modify" && instruction.trim().is_empty() {
        return Err("要修改这一页，请先写清楚想改什么".to_string());
    }
    let st = crate::ui_design::state(&dir);
    let kind = UiKind::parse(&st.kind).map_err(|_| {
        "还没有设计稿来源信息，请先在 UI 页重新分析一次设计稿".to_string()
    })?;

    let label = if mode == "modify" { "修改" } else { "复刻" };
    let _busy = crate::busy::BusyGuard::new("ui", &format!("{}「{}」", label, page.name), project);
    logger.log_for(
        &dir,
        "INFO",
        "ui",
        &format!(
            "单页{label}：{}（第 {} 页，预览图：{}）",
            page.name,
            index + 1,
            if page.image.is_empty() { "无" } else { &page.image }
        ),
    );
    if mode == "modify" {
        log_user_input(&logger, &dir, &format!("UI 单页修改（{}）", page.name), instruction);
    }
    let _ = channel.send(StreamEvent::Notice {
        message: if mode == "modify" {
            format!("正在修改「{}」的 UI 设计稿（只改 UI，不动项目源码）…", page.name)
        } else {
            format!("正在复刻「{}」这一页…", page.name)
        },
    });

    // 设计稿来源需要 MCP 取切图 / 视觉对照；原型转 UI 则直接读本地原型，不写 MCP 配置。
    let (mcp, wrote_mcp) = if kind == UiKind::Prototype {
        (None, false)
    } else {
        let (mcp_path, allowed) = crate::ui_design::write_mcp_config(
            &dir,
            kind,
            c.ui_lanhu_cookie.as_deref().unwrap_or(""),
            c.ui_codesign_cookie.as_deref().unwrap_or(""),
            c.ui_figma_mode.as_deref().unwrap_or("remote"),
        )?;
        (
            Some(claude_runner::McpOptions {
                config_path: mcp_path.to_string_lossy().to_string(),
                allowed_tools: allowed,
            }),
            true,
        )
    };

    let meta_file = dir.join(".forge/project.json");
    let meta: ProjectMeta = if meta_file.exists() {
        serde_json::from_str(&std::fs::read_to_string(&meta_file).unwrap_or_default())
            .unwrap_or_default()
    } else {
        ProjectMeta::default()
    };
    let meta_hint = project_meta_hint(&meta);

    // UI 页对话（modify）只能改 UI 设计稿：把工作目录限定在 `.forge/ui/`，
    // Claude CLI 的权限范围会拒绝这里的写入到达项目源码 / 原型 / 配置。
    // 复刻（replicate）才允许落源码，仍以项目根目录为工作目录。
    let ui_dir = dir.join(".forge/ui");
    let (staged_instruction, _attach_guard) = if mode == "modify" {
        std::fs::create_dir_all(&ui_dir)
            .map_err(|e| format!("创建 UI 设计稿目录失败: {}", e))?;
        stage_paste_attachments(&dir, &ui_dir, instruction)
    } else {
        (instruction.to_string(), ScopedAttachGuard(None))
    };
    let base = {
        let tags = crate::prototype::read_tags(&dir).unwrap_or_default();
        let clues = crate::prototype::read_clues(&dir).clues;
        let logic = crate::prototype::logic_prompt_block(&tags, &clues);
        let mut base = crate::ui_design::build_page_prompt(
            &page,
            &page.image,
            mode,
            &staged_instruction,
            &logic,
        );
        base.push_str(&crate::generator::product_spec_prompt_block(&dir));
        base
    };
    let (work_dir, prompt) = if mode == "modify" {
        (
            ui_dir,
            crate::ui_design::with_project_meta(base, &meta_hint),
        )
    } else {
        let spec = crate::spec::discover(&dir);
        (
            dir.clone(),
            crate::ui_design::with_project_meta(
                crate::spec::wrap(&spec, &base, true),
                &meta_hint,
            ),
        )
    };
    let work = work_dir.to_string_lossy().to_string();
    let result = if let Some(ref mcp) = mcp {
        claude_runner::run_chat_collect_mcp(
            &bin,
            &work,
            &prompt,
            c.model.as_deref(),
            Some(mcp),
            Some(("ui", &dir.to_string_lossy())),
            channel,
        )
    } else {
        claude_runner::run_chat_collect(
            &bin,
            &work,
            &prompt,
            c.model.as_deref(),
            Some(("ui", &dir.to_string_lossy())),
            channel,
        )
        .map(|(_, text)| (String::new(), text))
    };
    // 无论成败都删掉含令牌的临时 MCP 配置
    if wrote_mcp {
        crate::ui_design::remove_mcp_config(&dir, kind);
    }
    result?;

    let _ = crate::ui_design::finish_page_task(&dir, &page.name, mode)?;
    let state = crate::ui_design::state(&dir);
    logger.log_for(
        &dir,
        "INFO",
        "ui",
        &format!("单页{label}完成：{}", page.name),
    );
    Ok(state)
}

fn ui_analyze_blocking(
    app: &tauri::AppHandle,
    project: &str,
    kind: &str,
    link: &str,
    channel: &Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    use crate::ui_design::UiKind;

    let _busy = crate::busy::BusyGuard::new("ui", &format!("分析 {} 设计稿", kind), project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    let k = UiKind::parse(kind)?;
    crate::ui_design::validate_link(link)?;

    logger.log_for(
        &dir,
        "INFO",
        "ui",
        &format!("分析设计稿（{}）: {} → {}", k.label(), link, dir.display()),
    );
    log_user_input(&logger, &dir, "UI 设计稿地址", link);
    let started = std::time::Instant::now();
    let _ = channel.send(StreamEvent::Notice {
        message: format!("正在连接 {} MCP 并读取设计稿…", k.label()),
    });

    // 写临时 MCP 配置（含令牌），结束即删
    let (mcp_path, allowed) = crate::ui_design::write_mcp_config(
        &dir,
        k,
        c.ui_lanhu_cookie.as_deref().unwrap_or(""),
        c.ui_codesign_cookie.as_deref().unwrap_or(""),
        c.ui_figma_mode.as_deref().unwrap_or("remote"),
    )?;

    let spec = crate::spec::discover(&dir);
    let base_prompt = crate::ui_design::build_analyze_prompt(k, link);
    let full_prompt = crate::spec::wrap(&spec, &base_prompt, true);
    let mcp = claude_runner::McpOptions {
        config_path: mcp_path.to_string_lossy().to_string(),
        allowed_tools: allowed,
    };

    let result = claude_runner::run_chat_collect_mcp(
        &bin,
        &dir.to_string_lossy(),
        &full_prompt,
        c.model.as_deref(),
        Some(&mcp),
        Some(("ui", &dir.to_string_lossy())),
        channel,
    );

    // 无论成败都删除含令牌的临时配置
    crate::ui_design::remove_mcp_config(&dir, k);
    result?;

    let duration_ms = started.elapsed().as_millis() as u64;
    let state = crate::ui_design::finish_analysis(&dir, k, link, duration_ms)?;
    // 把各平台已经落盘的预览图 / pages.json 里的 imageUrl 补进页面状态
    crate::ui_design::harvest_images(
        &dir,
        k,
        c.ui_lanhu_cookie.as_deref().unwrap_or(""),
        c.ui_codesign_cookie.as_deref().unwrap_or(""),
    );
    logger.log_for(
        &dir,
        "INFO",
        "ui",
        &format!("设计稿分析完成: {} | {}", k.label(), link),
    );
    Ok(state)
}

/// 原型转 UI 设计页：把项目内原型整理成 `.forge/ui/` 的页面清单，
/// 之后就能在 UI 页画廊里逐页预览、复刻、修改。不需要 MCP。
#[tauri::command]
pub async fn prototype_to_ui(
    app: tauri::AppHandle,
    project: String,
    channel: Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        prototype_to_ui_blocking(&app2, &project, &channel)
    })
    .await
    .map_err(|e| format!("原型转 UI 异常: {}", e))?
}

fn prototype_to_ui_blocking(
    app: &tauri::AppHandle,
    project: &str,
    channel: &Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    use crate::ui_design::UiKind;

    let _busy = crate::busy::BusyGuard::new("ui", "原型转 UI 设计页", project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;

    // 没有原型就没有可整理的内容
    crate::prototype::read_html(&dir)
        .map_err(|e| format!("{}；请先在原型页导入原型，或用一句话生成一个原型", e))?;

    // 转换可能失败：先备份现有 UI 产物，失败时原样恢复，不破坏已经做过的分析。
    // 同时清掉旧的 analysis / pages.json，确保这一轮拿到的是按新原型重新整理的结果。
    let snapshot = snapshot_ui_files(&dir);
    let _ = std::fs::remove_file(dir.join(".forge/ui/analysis.md"));
    let _ = std::fs::remove_file(dir.join(".forge/ui/pages.json"));
    logger.log_for(&dir, "INFO", "ui", "原型 → UI 设计页：开始整理页面清单");
    let _ = channel.send(StreamEvent::Notice {
        message: "正在把原型整理成 UI 设计页（识别页面、路由与组件）…".to_string(),
    });

    let meta_file = dir.join(".forge/project.json");
    let meta: ProjectMeta = if meta_file.exists() {
        serde_json::from_str(&std::fs::read_to_string(&meta_file).unwrap_or_default())
            .unwrap_or_default()
    } else {
        ProjectMeta::default()
    };
    let meta_hint = project_meta_hint(&meta);

    let started = std::time::Instant::now();
    let spec = crate::spec::discover(&dir);
    // 原型逻辑、人工标签与自动标签都进 UI 分析：UI 要据此生成多状态设计稿
    let tags = crate::prototype::read_tags(&dir).unwrap_or_default();
    let clues = crate::prototype::read_clues(&dir).clues;
    let logic = crate::prototype::logic_prompt_block(&tags, &clues);
    let base = crate::ui_design::build_prototype_ui_prompt(&logic);
    let prompt = crate::ui_design::with_project_meta(
        crate::spec::wrap(&spec, &base, true),
        &meta_hint,
    );

    let run = claude_runner::run_chat_collect(
        &bin,
        &dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("ui", &dir.to_string_lossy())),
        channel,
    );

    let outcome = (|| -> Result<crate::ui_design::UiState, String> {
        run?;
        let duration_ms = started.elapsed().as_millis() as u64;
        crate::ui_design::finish_analysis(
            &dir,
            UiKind::Prototype,
            "prototype/index.html",
            duration_ms,
        )?;
        if crate::ui_design::pages(&dir).is_empty() {
            return Err(
                "原型分析完成，但 Claude 没有写出可用的页面清单（.forge/ui/pages.json），请重试"
                    .to_string(),
            );
        }
        // 新清单生效：清掉旧页面状态、预览图、设计稿与旧复刻说明，避免状态串页
        crate::ui_design::reset_page_assets(&dir);
        let page_list = crate::ui_design::pages_with_status(&dir);
        // 第二阶段：按项目 UI 规范把原型重绘成静态设计稿。
        // 失败不回滚分析结果：页面清单已经可用，用户可以单独重试生成设计稿。
        match generate_designs_blocking(app, &dir, &page_list, channel) {
            Ok(n) => {
                logger.log_for(&dir, "INFO", "ui", &format!("UI 设计稿生成完成：{} 页", n));
                Ok(crate::ui_design::state(&dir))
            }
            Err(e) => {
                logger.log_for(&dir, "ERROR", "ui", &format!("UI 设计稿生成失败：{}", e));
                let _ = channel.send(StreamEvent::Notice {
                    message: format!(
                        "页面清单已生成，但 UI 设计稿生成失败：{}。可以点「✨ 生成 UI 设计稿」重试",
                        e
                    ),
                });
                Ok(crate::ui_design::state(&dir))
            }
        }
    })();

    match outcome {
        Ok(state) => {
            logger.log_for(
                &dir,
                "INFO",
                "ui",
                &format!(
                    "原型 → UI 完成：{} 个页面",
                    crate::ui_design::pages(&dir).len()
                ),
            );
            Ok(state)
        }
        Err(e) => {
            restore_ui_files(&dir, snapshot);
            logger.log_for(&dir, "ERROR", "ui", &format!("原型转 UI 失败：{}", e));
            Err(e)
        }
    }
}

/// 备份 UI 面板的关键文件（返回相对路径与内容；不存在则为 None）。
fn snapshot_ui_files(dir: &std::path::Path) -> Vec<(&'static str, Option<Vec<u8>>)> {
    [
        ".forge/ui/analysis.md",
        ".forge/ui/pages.json",
        ".forge/ui/meta.json",
        ".forge/ui/page-status.json",
    ]
    .into_iter()
    .map(|rel| (rel, std::fs::read(dir.join(rel)).ok()))
    .collect()
}

fn restore_ui_files(dir: &std::path::Path, snapshot: Vec<(&'static str, Option<Vec<u8>>)>) {
    for (rel, bytes) in snapshot {
        let p = dir.join(rel);
        match bytes {
            Some(b) => {
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(p, b);
            }
            None => {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// 按项目 UI 规范把指定页面重绘成静态设计稿（.forge/ui/designs/*.html）。
/// 返回成功生成的页数；缺文件会明确报错。
fn generate_designs_blocking(
    app: &tauri::AppHandle,
    dir: &std::path::Path,
    pages: &[crate::ui_design::UiPageInfo],
    channel: &Channel<StreamEvent>,
) -> Result<usize, String> {
    if pages.is_empty() {
        return Err("没有可生成的页面，请先分析设计稿 / 原型".to_string());
    }
    let logger = app.state::<crate::logger::Logger>();
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;

    let meta_file = dir.join(".forge/project.json");
    let meta: ProjectMeta = if meta_file.exists() {
        serde_json::from_str(&std::fs::read_to_string(&meta_file).unwrap_or_default())
            .unwrap_or_default()
    } else {
        ProjectMeta::default()
    };
    let meta_hint = project_meta_hint(&meta);

    let spec = crate::spec::discover(dir);
    let tags = crate::prototype::read_tags(dir).unwrap_or_default();
    let clues = crate::prototype::read_clues(dir).clues;
    let logic = crate::prototype::logic_prompt_block(&tags, &clues);
    let mut base = crate::ui_design::build_design_prompt(pages, &logic);
    base.push_str(&crate::generator::product_spec_prompt_block(dir));
    let prompt = crate::ui_design::with_project_meta(
        crate::spec::wrap(&spec, &base, true),
        &meta_hint,
    );

    let _ = channel.send(StreamEvent::Notice {
        message: format!(
            "正在按 UI 规范重绘 {} 个页面，生成静态设计稿（图标用 Lucide/Heroicons 等免费图标集）…",
            pages.len()
        ),
    });
    logger.log_for(
        dir,
        "INFO",
        "ui",
        &format!(
            "生成 UI 设计稿：{}（{} 页）",
            pages
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join("、"),
            pages.len()
        ),
    );

    claude_runner::run_chat_collect(
        &bin,
        &dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("ui", &dir.to_string_lossy())),
        channel,
    )?;

    let issues = crate::ui_design::design_issues(dir, pages);
    if !issues.is_empty() {
        let detail = issues
            .iter()
            .map(|(name, why)| format!("{}（{}）", name, why))
            .collect::<Vec<_>>()
            .join("；");
        return Err(format!(
            "设计稿没有按规范生成：{}。可以再点一次「✨ 生成 UI 设计稿」，或补上项目 UI 库后再试。",
            detail
        ));
    }

    // 切图：把 Iconify 图标下载成本地 SVG 并内联，预览离线也能显示，
    // 复刻时也有 assets/icons/ 可用。网络失败只降级，不影响设计稿本身。
    let (replaced, failed) = crate::ui_design::inline_design_icons(dir, pages);
    if replaced > 0 || failed > 0 {
        let msg = if failed == 0 {
            format!("已切出 {} 个本地 SVG 图标（.forge/ui/designs/assets/icons/）", replaced)
        } else {
            format!(
                "已切出 {} 个本地 SVG 图标，{} 个暂时保留在线图标（网络不可用时可再生成一次）",
                replaced, failed
            )
        };
        let _ = channel.send(StreamEvent::Notice { message: msg.clone() });
        logger.log_for(dir, "INFO", "ui", &msg);
    }
    Ok(pages.len())
}

/// 生成 / 重新生成 UI 设计稿。`index` 为空 = 全部页面。
#[tauri::command]
pub async fn ui_redesign(
    app: tauri::AppHandle,
    project: String,
    index: Option<usize>,
    channel: Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        ui_redesign_blocking(&app2, &project, index, &channel)
    })
    .await
    .map_err(|e| format!("生成 UI 设计稿异常: {}", e))?
}

fn ui_redesign_blocking(
    app: &tauri::AppHandle,
    project: &str,
    index: Option<usize>,
    channel: &Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    let _busy = crate::busy::BusyGuard::new("ui", "生成 UI 设计稿", project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let _ = crate::ui_design::read_analysis(&dir)?;

    let all = crate::ui_design::pages_with_status(&dir);
    if all.is_empty() {
        return Err("还没有页面清单，请先分析设计稿或点「原型转 UI」".to_string());
    }
    let pages = match index {
        Some(i) => vec![
            all.get(i)
                .cloned()
                .ok_or_else(|| format!("页面序号 {} 不存在", i))?,
        ],
        None => all.clone(),
    };
    let names = pages.iter().map(|p| p.name.clone()).collect::<Vec<_>>();

    generate_designs_blocking(app, &dir, &pages, channel)?;
    // 设计稿变了，这些页面对应的旧代码不再算「已复刻」
    crate::ui_design::mark_designs_updated(&dir, &names);
    logger.log_for(
        &dir,
        "INFO",
        "ui",
        &format!("UI 设计稿已更新：{} 页", pages.len()),
    );
    Ok(crate::ui_design::state(&dir))
}

/// 一键复刻：带上项目规范，让 Claude 按分析文档把设计落到代码里。
#[tauri::command]
pub async fn ui_replicate(
    app: tauri::AppHandle,
    project: String,
    pages: Option<Vec<String>>,
    channel: Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    let app2 = app.clone();
    let selected = pages.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        ui_replicate_blocking(&app2, &project, &selected, &channel)
    })
    .await
    .map_err(|e| format!("一键复刻异常: {}", e))?
}

fn ui_replicate_blocking(
    app: &tauri::AppHandle,
    project: &str,
    selected: &[String],
    channel: &Channel<StreamEvent>,
) -> Result<crate::ui_design::UiState, String> {
    let _busy = crate::busy::BusyGuard::new("ui", "一键复刻设计稿", project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;

    // 没分析过就不能复刻
    let analysis = crate::ui_design::read_analysis(&dir)?;
    let _ = analysis; // 存在性已校验，正文交给 Claude 自己 Read

    let meta_file = dir.join(".forge/project.json");
    let meta: ProjectMeta = if meta_file.exists() {
        serde_json::from_str(&std::fs::read_to_string(&meta_file).unwrap_or_default())
            .unwrap_or_default()
    } else {
        ProjectMeta::default()
    };
    let meta_hint = project_meta_hint(&meta);

    logger.log_for(
        &dir,
        "INFO",
        "ui",
        &format!(
            "一键复刻 → {}（范围：{}）",
            dir.display(),
            if selected.is_empty() {
                "全部页面".to_string()
            } else {
                format!("{} 个页面 · {}", selected.len(), selected.join("、"))
            }
        ),
    );
    let _ = channel.send(StreamEvent::Notice {
        message: if selected.is_empty() {
            "正在按项目技术栈复刻设计（全部页面），这一步会修改源码，可能需要一两分钟…".to_string()
        } else {
            format!("正在复刻 {} 个页面：{}", selected.len(), selected.join("、"))
        },
    });

    let spec = crate::spec::discover(&dir);
    // 原型逻辑、人工标签与自动标签都进一键复刻：跳转 / 参数 / 多状态必须落实
    let tags = crate::prototype::read_tags(&dir).unwrap_or_default();
    let clues = crate::prototype::read_clues(&dir).clues;
    let logic = crate::prototype::logic_prompt_block(&tags, &clues);
    let mut base = crate::ui_design::build_replicate_prompt(selected, &logic);
    base.push_str(&crate::generator::product_spec_prompt_block(&dir));
    let prompt = crate::ui_design::with_project_meta(
        crate::spec::wrap(&spec, &base, true),
        &meta_hint,
    );

    // 复刻阶段通常不需要再调 MCP（分析文档已含全部信息），但保留配置以防
    // Claude 需要补下载切图：按 meta 里记录的类型重建一个临时配置。
    let state0 = crate::ui_design::state(&dir);
    let k = crate::ui_design::UiKind::parse(&state0.kind)
        .unwrap_or(crate::ui_design::UiKind::Figma);
    let mcp_result = if k == crate::ui_design::UiKind::Prototype {
        Err("原型转 UI 不需要 MCP".to_string())
    } else {
        crate::ui_design::write_mcp_config(
            &dir,
            k,
            c.ui_lanhu_cookie.as_deref().unwrap_or(""),
            c.ui_codesign_cookie.as_deref().unwrap_or(""),
            c.ui_figma_mode.as_deref().unwrap_or("remote"),
        )
    };

    let result = if let Ok((mcp_path, allowed)) = mcp_result {
        let mcp = claude_runner::McpOptions {
            config_path: mcp_path.to_string_lossy().to_string(),
            allowed_tools: allowed,
        };
        let r = claude_runner::run_chat_collect_mcp(
            &bin,
            &dir.to_string_lossy(),
            &prompt,
            c.model.as_deref(),
            Some(&mcp),
            Some(("ui", &dir.to_string_lossy())),
            channel,
        );
        crate::ui_design::remove_mcp_config(&dir, k);
        r
    } else {
        // 凭证失效也不阻断复刻：分析文档已足够，退回无 MCP 调用
        let _ = channel.send(StreamEvent::Notice {
            message: if k == crate::ui_design::UiKind::Prototype {
                "将直接依据原型与分析文档复刻".to_string()
            } else {
                "未能重建设计平台连接，将仅依据分析文档复刻".to_string()
            },
        });
        claude_runner::run_chat_collect(
            &bin,
            &dir.to_string_lossy(),
            &prompt,
            c.model.as_deref(),
            Some(("ui", &dir.to_string_lossy())),
            channel,
        )
        .map(|(_, text)| (String::new(), text))
    };
    result?;

    let state = crate::ui_design::finish_replica(&dir)?;
    // 本次范围里的页面标成「已复刻」，页面画廊能直接看到进度
    crate::ui_design::mark_pages_done(&dir, selected);
    logger.log_for(&dir, "INFO", "ui", &format!("复刻完成: {}", dir.display()));
    Ok(state)
}

/// 原型「按项目 UI 规范生成代码」：不 1:1 还原原型视觉，而是按项目 UI 规范/组件库落成源码。
#[tauri::command]
pub async fn prototype_replicate(
    app: tauri::AppHandle,
    project: String,
    channel: Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        prototype_replicate_blocking(&app2, &project, &channel)
    })
    .await
    .map_err(|e| format!("原型生成代码异常: {}", e))?
}

fn prototype_replicate_blocking(
    app: &tauri::AppHandle,
    project: &str,
    channel: &Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let _busy = crate::busy::BusyGuard::new("prototype", "按 UI 规范生成代码", project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;

    // 没导入过原型就不能复刻
    crate::prototype::read_html(&dir)?;

    let meta_file = dir.join(".forge/project.json");
    let meta: ProjectMeta = if meta_file.exists() {
        serde_json::from_str(&std::fs::read_to_string(&meta_file).unwrap_or_default())
            .unwrap_or_default()
    } else {
        ProjectMeta::default()
    };
    let meta_hint = project_meta_hint(&meta);

    logger.log_for(&dir, "INFO", "prototype", &format!("按 UI 规范生成代码 → {}", dir.display()));
    let _ = channel.send(StreamEvent::Notice {
        message: "正在按项目 UI 规范把原型落成源码（不照搬原型视觉），这一步会修改源码，可能需要一两分钟…"
            .to_string(),
    });

    let spec = crate::spec::discover(&dir);
    let tags = crate::prototype::read_tags(&dir).unwrap_or_default();
    let clues = crate::prototype::read_clues(&dir).clues;
    let base = crate::prototype::build_replicate_prompt(&tags, &clues, &meta.kind, &meta.orientation);
    let base = format!(
        "{}{}{}",
        base,
        crate::generator::game_design_prompt_block(&dir),
        crate::generator::product_spec_prompt_block(&dir)
    );
    let prompt = crate::ui_design::with_project_meta(
        crate::spec::wrap(&spec, &base, true),
        &meta_hint,
    );

    let (_session, _text) = claude_runner::run_chat_collect(
        &bin,
        &dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("prototype", &dir.to_string_lossy())),
        channel,
    )?;

    let state = crate::prototype::finish_replica(&dir)?;
    logger.log_for(&dir, "INFO", "prototype", &format!("原型生成代码完成: {}", dir.display()));
    Ok(state)
}

/// 在现有原型上做一次可视化修改：Claude 的工作目录被限定为 `<project>/prototype`，
/// 且提示词硬性约束只能改 `prototype/index.html`。改完返回最新状态供前端刷新预览。
#[tauri::command]
pub async fn prototype_edit(
    app: tauri::AppHandle,
    project: String,
    instruction: String,
    channel: Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        prototype_edit_blocking(&app2, &project, &instruction, &channel)
    })
    .await
    .map_err(|e| format!("原型修改异常: {}", e))?
}

fn prototype_edit_blocking(
    app: &tauri::AppHandle,
    project: &str,
    instruction: &str,
    channel: &Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let trimmed = instruction.trim();
    if trimmed.is_empty() {
        return Err("请输入修改要求".to_string());
    }
    let _busy = crate::busy::BusyGuard::new("prototype", "修改原型", project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    // 确认原型已导入（有 index.html）
    crate::prototype::read_html(&dir)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;

    // 关键：把工作目录限定在 prototype/ 内，Claude 的相对路径写入只能落在这里。
    let proto_dir = dir.join("prototype");
    let clues = crate::prototype::read_clues(&dir);
    let tags = crate::prototype::read_tags(&dir).unwrap_or_default();
    let meta = crate::generator::read_meta(&dir).unwrap_or_default();
    let (staged_instruction, _attach_guard) = stage_paste_attachments(&dir, &proto_dir, trimmed);
    let prompt = format!(
        "{}{}{}",
        crate::prototype::build_edit_prompt(
            &staged_instruction,
            &clues.clues,
            &tags,
            &meta.kind,
            &meta.orientation,
        ),
        crate::generator::game_design_prompt_block(&dir),
        crate::generator::product_spec_prompt_block(&dir),
    );
    logger.log_for(
        &dir,
        "INFO",
        "prototype",
        &format!("可视化修改原型（工作目录限定 prototype/）: {} → {}", project, proto_dir.display()),
    );
    log_user_input(&logger, &dir, "原型修改", trimmed);
    let _ = channel.send(StreamEvent::Notice {
        message: "Claude 正在修改原型（仅允许改 prototype/index.html）…".to_string(),
    });
    let (_session, collected) = claude_runner::run_chat_collect(
        &bin,
        &proto_dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("prototype", &dir.to_string_lossy())),
        channel,
    )?;

    // 模型如果输出了更新后的完整逻辑标签列表，就整体替换自动标签（人工标签保留）
    let logic_tags = crate::prototype::parse_proto_logic(&collected);
    if !logic_tags.is_empty() {
        let _ = crate::prototype::merge_auto_tags(&dir, None, logic_tags);
    }

    // 从本轮回复里提炼线索，追加落盘；模型没给线索时用用户要求兜底一条，
    // 保证成功的修改归档后仍有一条线索可追溯。
    let mut fresh = crate::prototype::parse_clues(&collected);
    if fresh.is_empty() {
        fresh.push(crate::prototype::instruction_clue(trimmed));
    }
    {
        let mut all = crate::prototype::read_clues(&dir);
        // 同一条 text 不重复记录
        for c in fresh {
            if !all.clues.iter().any(|old| old.text == c.text) {
                all.clues.push(c);
            }
        }
        all.clues.truncate(50); // 防止线索无限增长把提示词撑爆
        let _ = crate::prototype::write_clues(&dir, &all);
    }

    // 验收：改完不能变成空壳 / 留占位符
    let check = crate::prototype::verify_preview(&dir);
    if !check.ok {
        return Err(format!("原型修改后验收未通过：{}", check.issues.join("；")));
    }
    crate::prototype::touch_updated(&dir)?;
    logger.log_for(&dir, "INFO", "prototype", &format!("原型修改完成: {}", project));
    Ok(crate::prototype::state(&dir))
}

/// 首版骨架的单个页面任务：在现有画布模板上只重做 `data-page` 对应的一页，
/// 完成后前端立刻刷新预览，再继续下一个页面任务。
#[tauri::command]
pub async fn prototype_page_task(
    app: tauri::AppHandle,
    project: String,
    brief: String,
    page: String,
    blocks: Vec<String>,
    index: usize,
    total: usize,
    channel: Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        prototype_page_task_blocking(
            &app2, &project, &brief, &page, &blocks, index, total, &channel,
        )
    })
    .await
    .map_err(|e| format!("首版骨架任务异常: {}", e))?
}

/// 从 `.forge/arch.json` 里取当前页面在架构规划中的角色 / 交互 / 说明。
/// 文件缺失或页面不在规划里时返回 None，提示词退回按页面名推断。
fn plan_page_from_arch(dir: &std::path::Path, page: &str) -> Option<crate::architect::PlanPage> {
    let raw = std::fs::read_to_string(dir.join(".forge/arch.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let pages = v.get("pages")?.as_array()?;
    pages
        .iter()
        .filter_map(|x| serde_json::from_value::<crate::architect::PlanPage>(x.clone()).ok())
        .find(|p| p.name.trim() == page.trim())
}

fn prototype_page_task_blocking(
    app: &tauri::AppHandle,
    project: &str,
    brief: &str,
    page: &str,
    blocks: &[String],
    index: usize,
    total: usize,
    channel: &Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let page = page.trim();
    if page.is_empty() {
        return Err("首版骨架任务缺少页面名".to_string());
    }
    let _busy = crate::busy::BusyGuard::new("prototype", "生成首版骨架", project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    // 逐页任务的起点是新建项目时的画布模板，必须有 index.html
    crate::prototype::read_html(&dir)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    let proto_dir = dir.join("prototype");
    let before = std::fs::read_to_string(crate::prototype::preview_path(&dir)).ok();
    let meta = crate::generator::read_meta(&dir).unwrap_or_default();
    let plan_page = plan_page_from_arch(&dir, page);
    let prompt = format!(
        "{}{}{}",
        crate::prototype::build_page_task_prompt(
            brief.trim(),
            page,
            blocks,
            index,
            total,
            &meta.kind,
            &meta.orientation,
            plan_page.as_ref(),
        ),
        crate::generator::game_design_prompt_block(&dir),
        crate::generator::product_spec_prompt_block(&dir),
    );
    logger.log_for(
        &dir,
        "INFO",
        "prototype",
        &format!(
            "首版骨架第 {}/{} 页: {} → {}",
            index + 1,
            total,
            page,
            proto_dir.display()
        ),
    );
    let _ = channel.send(StreamEvent::Notice {
        message: format!("Claude 正在完善第 {}/{} 页：{}…", index + 1, total, page),
    });
    let (_session, collected) = claude_runner::run_chat_collect(
        &bin,
        &proto_dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("prototype", &dir.to_string_lossy())),
        channel,
    )?;

    // 本轮刚产出的交互 / 状态说明先落成该页的自动标签，下一轮改原型和生成 UI 都能读到
    let mut logic_tags = crate::prototype::parse_proto_logic(&collected);
    for tag in logic_tags.iter_mut() {
        if tag.page.trim().is_empty() {
            tag.page = page.to_string();
        }
    }
    if !logic_tags.is_empty() {
        let _ = crate::prototype::merge_auto_tags(&dir, Some(page), logic_tags);
    }

    let after = std::fs::read_to_string(crate::prototype::preview_path(&dir))
        .map_err(|e| format!("读取原型文件失败: {}", e))?;
    if before.as_deref() == Some(after.as_str()) {
        return Err(format!("Claude 没有对「{}」页做出修改", page));
    }
    if !after.contains(&format!("data-page=\"{}\"", page)) {
        return Err(format!("「{}」页的容器在修改后丢失了，页面结构可能被整体重写", page));
    }
    let check = crate::prototype::verify_preview(&dir);
    if !check.ok {
        return Err(format!(
            "「{}」页生成后验收未通过：{}",
            page,
            check.issues.join("；")
        ));
    }
    crate::prototype::touch_updated(&dir)?;
    logger.log_for(
        &dir,
        "INFO",
        "prototype",
        &format!("首版骨架第 {}/{} 页完成: {}", index + 1, total, page),
    );
    Ok(crate::prototype::state(&dir))
}

/// 用一句话描述创建原型骨架：不导入文件/链接，直接让 Claude 按描述生成首版原型。
#[tauri::command]
pub async fn prototype_create_brief(
    app: tauri::AppHandle,
    project: String,
    brief: String,
    channel: Channel<StreamEvent>,
    skeleton: Option<bool>,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    let skeleton = skeleton.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        prototype_create_brief_blocking(&app2, &project, &brief, &channel, skeleton)
    })
    .await
    .map_err(|e| format!("一句话创建原型异常: {}", e))?
}

fn prototype_create_brief_blocking(
    app: &tauri::AppHandle,
    project: &str,
    brief: &str,
    channel: &Channel<StreamEvent>,
    skeleton: bool,
) -> Result<crate::prototype::PrototypeState, String> {
    let trimmed = brief.trim();
    if trimmed.is_empty() {
        return Err("请先用一句话描述你想要的原型".to_string());
    }
    let _busy = crate::busy::BusyGuard::new(
        "prototype",
        if skeleton { "快速生成原型骨架" } else { "一句话创建原型" },
        project,
    );
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;

    if skeleton {
        // 快速骨架是「覆盖首版模板」：不先清空原型目录，
        // 万一 Claude 失败，用户至少还留着项目生成时的可预览模板。
        let _ = std::fs::remove_file(dir.join("prototype/canvas.json"));
        crate::prototype::clear_auto_tags(&dir);
    } else {
        crate::prototype::clear(&dir)?;
    }
    let source = crate::prototype::ProtoSource::Url {
        url: "一句话描述".to_string(),
    };
    let meta = crate::generator::read_meta(&dir).unwrap_or_default();
    let prompt = if skeleton {
        crate::prototype::build_skeleton_prompt(trimmed, &meta.kind, &meta.orientation)
    } else {
        crate::prototype::build_brief_prompt(trimmed, &meta.kind, &meta.orientation)
    };
    let prompt = format!(
        "{}{}{}",
        prompt,
        crate::generator::game_design_prompt_block(&dir),
        crate::generator::product_spec_prompt_block(&dir)
    );
    logger.log_for(
        &dir,
        "INFO",
        "prototype",
        &format!(
            "{}: {} → {}",
            if skeleton { "快速生成原型骨架" } else { "一句话创建原型" },
            project,
            dir.display()
        ),
    );
    log_user_input(&logger, &dir, "原型描述", trimmed);
    let started = std::time::Instant::now();
    let _ = channel.send(StreamEvent::Notice {
        message: if skeleton {
            "Claude 正在理解这句话，快速生成首版骨架（只改 prototype/）…".to_string()
        } else {
            "Claude 正在按你的描述生成原型骨架（只改 prototype/）…".to_string()
        },
    });
    // 原型页任务一律限定工作目录为 `prototype/`，避免误改项目源码或配置。
    let proto_dir = dir.join("prototype");
    std::fs::create_dir_all(&proto_dir).map_err(|e| format!("创建原型目录失败: {}", e))?;
    let (_session, collected) = claude_runner::run_chat_collect(
        &bin,
        &proto_dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("prototype", &dir.to_string_lossy())),
        channel,
    )?;
    let _ = crate::prototype::ensure_preview(&dir, &collected);

    let mut check = crate::prototype::verify_preview(&dir);
    // 一句话原型还要核对页面：描述里没提的通用 tab（分类/消息等）不能混进来
    if let Ok(html) = std::fs::read_to_string(crate::prototype::preview_path(&dir)) {
        check.issues.extend(crate::prototype::verify_brief_pages(&html, trimmed));
        check.ok = check.issues.is_empty();
    }
    // 快速骨架只补一轮就收口：它的目标是「先看到结构」，不在创建项目时反复重写
    let max_repair = if skeleton { 1 } else { PROTO_REPAIR_ROUNDS };
    let mut round = 0usize;
    while !check.ok && round < max_repair {
        round += 1;
        let _ = channel.send(StreamEvent::Notice {
            message: format!("骨架还不完整（{}），正在补写第 {} 轮…", check.issues.join("；"), round),
        });
        let repair = format!(
            "继续补全 `index.html`（当前工作目录是 prototype/），修掉这些问题：{}。用 Edit 逐处补齐，不要留占位符，每次改动保持文件可运行；只改这个文件，不要碰项目源码或其它文件。",
            check.issues.join("；")
        );
        if let Ok((_, text)) = claude_runner::run_chat_collect(&bin, &proto_dir.to_string_lossy(), &repair, c.model.as_deref(), Some(("prototype", &dir.to_string_lossy())), channel) {
            let _ = crate::prototype::ensure_preview(&dir, &text);
        }
        check = crate::prototype::verify_preview(&dir);
        if let Ok(html) = std::fs::read_to_string(crate::prototype::preview_path(&dir)) {
            check.issues.extend(crate::prototype::verify_brief_pages(&html, trimmed));
            check.ok = check.issues.is_empty();
        }
    }
    if !check.ok {
        return Err(format!("原型骨架生成不完整：{}", check.issues.join("；")));
    }
    let duration_ms = started.elapsed().as_millis() as u64;
    let state = crate::prototype::finish(&dir, &source, duration_ms, 0)?;
    // 把本轮 Claude 提炼的交互 / 状态逻辑落成自动标签；没有输出时用规划兜底
    let parsed_logic = crate::prototype::parse_proto_logic(&collected);
    let has_logic = !parsed_logic.is_empty();
    if has_logic {
        let _ = crate::prototype::merge_auto_tags(&dir, None, parsed_logic);
    }
    // 把这句话归档成线索，后续修改原型时继续延续（clear 已先清空旧线索）。
    // 快速骨架由新建项目流程按 Claude 的架构规划预先写好页面线索，这里只补全局描述；
    // 手动「一句话创建」没有外部规划，用启发式规划把每页区块也拆成线索。
    if skeleton {
        let _ = crate::prototype::seed_clue_from_brief(&dir, trimmed);
    } else {
        let mut plan = crate::architect::heuristic_plan(trimmed, "");
        crate::architect::apply_brief_constraints(trimmed, &mut plan);
        let _ = crate::prototype::seed_clues_from_plan(&dir, trimmed, &plan.pages);
        if !has_logic {
            let _ = crate::prototype::seed_tags_from_plan(&dir, &plan.pages);
        }
    }
    logger.log_for(&dir, "INFO", "prototype", &format!("一句话原型创建完成: {}", project));
    Ok(state)
}

/// 重命名项目：只改显示名（.forge/project.json 的 name），不动项目目录。
#[tauri::command]
pub async fn rename_project(
    app: tauri::AppHandle,
    path: String,
    name: String,
) -> Result<ProjectMeta, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let logger = app2.state::<crate::logger::Logger>();
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("项目名称不能为空".to_string());
        }
        let dir = project_dir(&app2, &path)?;
        let mut meta = generator::read_meta(&dir)
            .ok_or("读取项目元数据失败（.forge/project.json 缺失或损坏）")?;
        let old = meta.name.clone();
        meta.name = trimmed.to_string();
        // 路径是项目唯一标识，重命名只动显示名
        meta.path = dir.to_string_lossy().to_string();
        generator::write_meta(&dir, &meta)?;
        logger.log_for(
            &dir,
            "INFO",
            "project",
            &format!("项目重命名: {} → {}（目录未变: {}）", old, trimmed, dir.display()),
        );
        Ok(meta)
    })
    .await
    .map_err(|e| format!("重命名执行异常: {}", e))?
}

/// 置顶 / 取消置顶。只改 `.forge/project.json` 里的 pinned 字段，不动目录、不动注册表。
#[tauri::command]
pub async fn pin_project(
    app: tauri::AppHandle,
    path: String,
    pinned: bool,
) -> Result<ProjectMeta, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let logger = app2.state::<crate::logger::Logger>();
        let dir = project_dir(&app2, &path)?;
        let mut meta = generator::read_meta(&dir)
            .ok_or("读取项目元数据失败（.forge/project.json 缺失或损坏）")?;
        meta.pinned = pinned;
        // 取消置顶时清掉时间，避免下次重新置顶还沿用旧时间排在别人前面
        meta.pinned_at = if pinned {
            chrono::Local::now().to_rfc3339()
        } else {
            String::new()
        };
        meta.path = dir.to_string_lossy().to_string();
        generator::write_meta(&dir, &meta)?;
        logger.log_for(
            &dir,
            "INFO",
            "project",
            &format!(
                "{}项目: {}（{}）",
                if pinned { "置顶" } else { "取消置顶" },
                meta.name,
                dir.display()
            ),
        );
        Ok(meta)
    })
    .await
    .map_err(|e| format!("置顶执行异常: {}", e))?
}

/// 从项目列表移除。
///
/// 只把项目从注册表里摘掉，**不删除磁盘上任何文件**——项目目录里是用户自己的代码，
/// 一个手势或一次误点就 `rm -rf` 是不可接受的。真要删代码请用「在访达中打开目录」自己删。
#[tauri::command]
pub async fn remove_project(app: tauri::AppHandle, path: String) -> Result<bool, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let logger = app2.state::<crate::logger::Logger>();
        // 用户可能已经在访达里删掉了目录。移除注册表条目不需要目录存在，
        // 这里不能走 project_dir()/resolve_project_dir() 的「目录必须存在」校验。
        let dir = std::path::PathBuf::from(&path);
        let key = dir.to_string_lossy().to_string();
        let mut c = cfg(&app2);
        let before = c.projects.len();
        c.projects.retain(|p| p != &key && p != &path);
        if c.projects.len() == before {
            return Err("项目不在列表里（可能已被移除）".to_string());
        }
        // 移的正好是当前项目：把 active 一并清掉，免得下次启动指向一个不在列表里的路径
        if c.active_project.as_deref() == Some(key.as_str()) {
            c.active_project = None;
            logger.set_project(None);
        }
        config::save(&app2, &c)?;
        logger.log_for(&dir, "INFO", "project", &format!("从列表移除项目（磁盘文件保留）: {}", dir.display()));
        Ok(true)
    })
    .await
    .map_err(|e| format!("移除执行异常: {}", e))?
}

/// 对话：调用 claude CLI，流式输出。
///
/// 必须是 async：Tauri 的同步命令运行在 UI 主线程，而这里要阻塞等待 claude 进程
/// （数秒到数十秒），同步执行会冻结整个 WebView（输入不上屏、鼠标转圈），
/// 结束时才一次性刷新。改为 async 并用 spawn_blocking 把阻塞工作丢到阻塞线程池。
#[tauri::command]
pub async fn chat(
    app: tauri::AppHandle,
    prompt: String,
    project: String,
    channel: Channel<StreamEvent>,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || chat_blocking(&app2, &prompt, &project, &channel))
        .await
        .map_err(|e| format!("对话执行异常: {}", e))?
}

/// 阻塞版对话实现（在阻塞线程池中执行）。
fn chat_blocking(
    app: &tauri::AppHandle,
    prompt: &str,
    project: &str,
    channel: &Channel<StreamEvent>,
) -> Result<String, String> {
    let logger = app.state::<crate::logger::Logger>();
    let c = cfg(app);
    let project_path = project_dir(app, project)?;
    // 登记「正在对话」：退出时据此拦一次并说明会中止什么
    let _busy = crate::busy::BusyGuard::new("chat", &format!("对话：{}", truncate(prompt, 24)), project);
    let meta_file = project_path.join(".forge/project.json");
    let meta: ProjectMeta = if meta_file.exists() {
        serde_json::from_str(&std::fs::read_to_string(&meta_file).unwrap_or_default())
            .unwrap_or_else(|_| ProjectMeta {
                name: project.to_string(),
                path: project_path.to_string_lossy().to_string(),
                ..Default::default()
            })
    } else {
        ProjectMeta {
            name: project.to_string(),
            path: project_path.to_string_lossy().to_string(),
            ..Default::default()
        }
    };

    let claude_bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    logger.log_for(&project_path, "INFO", "chat", &format!("对话 -> 项目 {} | prompt: {}", project, truncate(prompt, 60)));
    log_user_input(&logger, &project_path, "对话", prompt);

    let sid = meta.session_id.clone();

    // 项目规范：有规范的仓库，对话必须按规范来。
    // 新会话注入完整前导（含小规范全文）；续接会话历史里已有，只发简短提醒。
    let spec = crate::spec::discover(&project_path);
    if !spec.files.is_empty() || spec.skills > 0 {
        logger.log_for(&project_path, "INFO", "chat", &format!("已加载项目规范: {}", spec.summary));
    }
    let unit_rule = match meta.kind.as_str() {
        "miniprogram" | "uniapp" => {
            "\n\n---\n项目约定：这是小程序 / uni-app 项目，样式尺寸默认统一使用 rpx，按 750rpx 标准视图（设计稿宽度 750rpx）编写，不要混用 px / rem。".to_string()
        }
        "minigame" => {
            let (w, h) = crate::generator::orientation_size(&meta.orientation);
            let engine_rule = match meta.frontend.as_str() {
                "godot" => "工程是 Godot 4（frontend/project.godot，GDScript + 纯文本场景），改动后保持无头导入/启动无脚本错误，可直接用 Godot 运行。",
                "laya" => "工程是 LayaAir 3（frontend/project.laya，TypeScript），改动后保持 LayaAir CLI 可运行 / 构建，玩法入口在 frontend/src/。",
                "talos" => "工程是 Talos Engine（frontend/argus.project.json + frontend/scenes/main.scene.json，玩法是 TypeScript behaviours，入口 frontend/scenes/behaviors/）；改动后保持场景 JSON 与 behaviours 可被 `argus run frontend` 运行、`argus validate` 无报错；Talos 目前仅支持 Windows 10/11。",
                _ => "工程是纯代码 Web 游戏引擎（frontend/，Vite + TypeScript），每次改动保持 `npm run dev` 可直接在浏览器运行。",
            };
            format!(
                "\n\n---\n项目约定：这是小游戏项目，引擎锁定为 {}，方向锁定为 {}（{:.0}×{:.0}）；禁止改用其它引擎或切换横竖屏。{} 全部玩法、界面、关卡与资源代码都直接写在前端源码中，不依赖可视化编辑器或外部素材。先读 `.forge/game-design.md` 玩法设计卡（核心循环 / 操作 / 胜负 / 验收清单），每次改玩法都要保持「开始 → 核心玩法 → 胜负结算 → 重新开始」完整可玩，并同步更新设计卡；素材先用代码图形 / 内置几何体占位，不引用联网资源。",
                crate::generator::game_engine_label(&meta.frontend),
                crate::generator::orientation_label(&meta.orientation),
                w,
                h,
                engine_rule
            )
        }
        _ => String::new(),
    };
    let gate = crate::generator::kind_gate_rule_full(&meta.kind, &meta.frontend, &meta.orientation);
    let game_design = crate::generator::game_design_prompt_block(&project_path);
    let quality = crate::generator::quality_checklist(&meta.kind, &meta.frontend, &meta.backend);
    let product_spec = crate::generator::product_spec_prompt_block(&project_path);
    let prompt_with_unit = format!(
        "{}{}{}{}{}{}",
        prompt, gate, unit_rule, game_design, quality, product_spec
    );
    let full_prompt = crate::spec::wrap(&spec, &prompt_with_unit, sid.is_empty());

    let model = c.model.clone();
    let path_str = project_path.to_string_lossy().to_string();
    let final_session = claude_runner::run_chat(
        &claude_bin,
        &path_str,
        &full_prompt,
        if sid.is_empty() { None } else { Some(&sid) },
        model.as_deref(),
        None,
        channel,
    )?;

    // 回写 session_id，保持多轮上下文
    let mut updated = meta;
    updated.session_id = final_session.clone();
    if let Ok(json) = serde_json::to_string_pretty(&updated) {
        let _ = std::fs::write(meta_file, json);
    }
    logger.log_for(&project_path, "INFO", "chat", &format!("对话完成，session: {}", final_session));
    Ok(final_session)
}

/// 停止当前项目正在跑的某一类任务（chat / prototype / ui）。
/// 只结束这一类任务自己的 claude 子进程，不会误杀同项目同时进行的其他任务。
#[tauri::command]
pub fn stop_task(
    app: tauri::AppHandle,
    project: String,
    kind: String,
    logger: State<'_, crate::logger::Logger>,
) -> Result<bool, String> {
    let kind = kind.trim();
    let (scope, label) = match kind {
        "chat" => ("chat", "用户停止了本轮对话（claude 子进程已结束）"),
        "prototype" => ("prototype", "用户停止了原型任务（claude 子进程已结束）"),
        "ui" => ("ui", "用户停止了 UI 任务（claude 子进程已结束）"),
        "code" => ("code", "用户停止了代码任务（claude 子进程已结束）"),
        other => return Err(format!("不支持停止的任务类型: {}", other)),
    };
    let dir = project_dir(&app, &project)?;
    let key = dir.to_string_lossy().to_string();
    let stopped = crate::busy::global().stop_task(kind, &key);
    if stopped {
        logger.log_for(&dir, "WARN", scope, label);
    }
    Ok(stopped)
}

/// 读取日志（最新在前）。
///
/// `project` 有值时只返回该项目 `.forge/logs/` 里的日志——日志跟着项目走，
/// 切项目不会看到别的项目的记录；同时把 Logger 的归属切到这个项目，
/// 后续对话 / 原型 / UI / 缺陷产生的日志都会写进该项目。
#[tauri::command]
pub fn get_logs(
    app: tauri::AppHandle,
    state: State<'_, crate::logger::Logger>,
    project: Option<String>,
    limit: Option<usize>,
    level: Option<String>,
    since: Option<String>,
    until: Option<String>,
) -> Result<Vec<LogEntry>, String> {
    let limit = limit.unwrap_or(300).clamp(1, 2000);
    let dir = match project.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => {
            let d = project_dir(&app, p)?;
            state.set_project(Some(d.clone()));
            Some(d)
        }
        None => {
            state.set_project(None);
            None
        }
    };
    // 落盘是同步的，磁盘版本永远不比内存旧；先多读一些再按级别 / 时间过滤，避免过滤后漏掉更早日志。
    let mut entries = state.read_disk(&app, 2000, dir.as_deref());
    if entries.is_empty() {
        entries = state.list(2000, dir.as_deref());
    }
    let filtered = crate::logger::Logger::filter_entries(
        entries,
        level.as_deref(),
        since.as_deref(),
        until.as_deref(),
    );
    Ok(filtered.into_iter().take(limit).collect())
}

/// 导出本机诊断包到指定目录（日志 + 最近工具任务事件 + 验收失败快照）。
/// 全程只写本机文件，不包含任何上传 / 外传步骤。
#[tauri::command]
pub async fn export_diagnostics(
    app: tauri::AppHandle,
    project: Option<String>,
    dest: String,
) -> Result<crate::diagnostics::DiagnosticBundle, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = app2.state::<crate::logger::Logger>();
        let dest_trim = dest.trim();
        if dest_trim.is_empty() {
            return Err("请先选择本机诊断包导出目录".to_string());
        }
        let dir = match project.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => Some(project_dir(&app2, p)?),
            None => None,
        };
        let mut logs = state.read_disk(&app2, 2000, dir.as_deref());
        if logs.is_empty() {
            logs = state.list(2000, dir.as_deref());
        }
        let tasks = crate::tasks::list(Some(120));
        let events = crate::tasks::events(Some(300));
        let failure = match dir.as_deref() {
            Some(d) => crate::verification::read_failure_snapshot(d)
                .and_then(|s| serde_json::to_value(s).ok())
                .or_else(|| {
                    std::fs::read_to_string(d.join(".forge/verify/latest.json"))
                        .ok()
                        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                }),
            None => None,
        };
        let version = app2.package_info().version.to_string();
        let bundle = crate::diagnostics::build_bundle(
            std::path::Path::new(dest_trim),
            dir.as_deref(),
            &logs,
            &tasks,
            &events,
            failure.as_ref(),
            &version,
        )?;
        state.log(
            "INFO",
            "diagnostics",
            &format!(
                "已导出本地诊断包：{}（日志 {} 条 / 任务 {} 条 / 失败项 {} 条，仅本机）",
                bundle.dir, bundle.log_count, bundle.task_count, bundle.failure_count
            ),
        );
        Ok(bundle)
    })
    .await
    .map_err(|e| format!("导出诊断包异常: {}", e))?
}

/// 清空日志。有项目时只删该项目 `.forge/logs/forge-*.log`，不动项目其他文件。
#[tauri::command]
pub fn clear_logs(
    app: tauri::AppHandle,
    state: State<'_, crate::logger::Logger>,
    project: Option<String>,
) -> Result<(), String> {
    let dir = match project.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => Some(project_dir(&app, p)?),
        None => None,
    };
    state.clear(dir.as_deref());
    Ok(())
}

/// 读取某个项目的对话历史（旧的在前，前端自己决定展示顺序）。
#[tauri::command]
pub async fn chat_history_load(
    app: tauri::AppHandle,
    project: String,
    limit: Option<usize>,
) -> Result<Vec<serde_json::Value>, String> {
    let dir = project_dir(&app, &project)?;
    let limit = limit.unwrap_or(crate::chat_history::MAX_LOAD);
    tauri::async_runtime::spawn_blocking(move || crate::chat_history::load(&dir, limit))
        .await
        .map_err(|e| format!("读取对话历史异常: {}", e))
}

/// 追加一条对话历史。写失败只记日志，不能让对话本身失败。
#[tauri::command]
pub async fn chat_history_append(
    app: tauri::AppHandle,
    project: String,
    message: serde_json::Value,
    logger: State<'_, crate::logger::Logger>,
) -> Result<(), String> {
    let dir = project_dir(&app, &project)?;
    let log_dir = dir.clone();
    let result = tauri::async_runtime::spawn_blocking(move || crate::chat_history::append(&dir, &message))
        .await
        .map_err(|e| format!("保存对话历史异常: {}", e))?;
    if let Err(e) = &result {
        logger.log_for(&log_dir, "WARN", "chat", &format!("对话历史保存失败: {}", e));
    }
    result
}

/// 清空某个项目的对话历史，并重置 Claude 会话。
///
/// 只删 `.forge/chat/history.jsonl`，项目代码与原型 / UI 产物都不动。
#[tauri::command]
pub async fn chat_history_clear(
    app: tauri::AppHandle,
    project: String,
    logger: State<'_, crate::logger::Logger>,
) -> Result<(), String> {
    let dir = project_dir(&app, &project)?;
    let work = dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::chat_history::clear(&work)?;
        if let Some(mut meta) = generator::read_meta(&work) {
            meta.session_id.clear();
            generator::write_meta(&work, &meta)?;
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| format!("清空对话历史异常: {}", e))??;
    logger.log_for(&dir, "INFO", "chat", "已清空当前项目的对话历史，并重置 Claude 会话");
    Ok(())
}

/// 打开项目目录 / 原型页面
#[tauri::command]
pub fn open_path(app: tauri::AppHandle, path: String, logger: State<'_, crate::logger::Logger>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_path(path.clone(), None::<&str>)
        .map_err(|e| format!("打开失败: {}", e))?;
    logger.log("INFO", "open", &format!("打开: {}", path));
    Ok(())
}

/// 打开一个 http/https 链接（下载页、发布说明）。
///
/// 只在 Rust 侧做，不放开前端的 `open_url` 能力：链接来自 GitHub API 响应，
/// 走这里能顺手卡一道协议白名单，避免拿到 `file:` / `javascript:` 这类URL 也照开。
#[tauri::command]
pub fn open_external(url: String, logger: State<'_, crate::logger::Logger>) -> Result<(), String> {
    let u = url.trim().to_string();
    if !(u.starts_with("https://") || u.starts_with("http://")) {
        return Err("只允许打开 http / https 链接".into());
    }
    tauri_plugin_opener::open_url(u.clone(), None::<&str>)
        .map_err(|e| format!("打开链接失败: {}", e))?;
    logger.log("INFO", "open", &format!("打开链接: {}", u));
    Ok(())
}

/// 重新探测微信开发者工具 / HBuilderX 的常见安装位置（不写配置，只返回给前端填入）。
#[tauri::command]
pub fn detect_developer_tools() -> serde_json::Value {
    serde_json::json!({
        "wechatDevtoolsPath": config::detect_wechat_devtools().unwrap_or_default(),
        "hbuilderxPath": config::detect_hbuilderx().unwrap_or_default(),
    })
}

/// 代码页一键启动 / 运行时唤醒开发者工具：
/// 小程序打开微信开发者工具，uni-app 打开 HBuilderX（`platform` 为 uni-app 目标平台）。
#[tauri::command]
pub async fn launch_developer_tools(
    app: tauri::AppHandle,
    project: String,
    platform: Option<String>,
) -> Result<crate::devtools::LaunchResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let meta = crate::generator::read_meta(&dir)
            .ok_or_else(|| "项目缺少 .forge/project.json，无法识别项目类型".to_string())?;
        let kind = crate::generator::normalize_kind(&meta.kind);
        let c = cfg(&app2);
        let configured = match kind {
            "miniprogram" => c.wechat_devtools_path.as_deref(),
            "uniapp" => c.hbuilderx_path.as_deref(),
            _ => None,
        };
        let result = crate::devtools::launch(&dir, kind, platform.as_deref(), configured)?;
        let logger = app2.state::<crate::logger::Logger>();
        logger.log_for(
            &dir,
            "INFO",
            "devtools",
            &format!(
                "打开开发者工具 {}（{}）→ {}",
                result.tool, result.target, result.path
            ),
        );
        Ok(result)
    })
    .await
    .map_err(|e| format!("打开开发者工具异常: {}", e))?
}

/// 更新设置（模型、claude 路径、开发者工具路径）
#[tauri::command]
pub fn update_settings(
    app: tauri::AppHandle,
    model: Option<String>,
    claude_bin: Option<String>,
    theme: Option<String>,
    wechat_devtools_path: Option<String>,
    hbuilderx_path: Option<String>,
    recording_shortcut: Option<String>,
    verify_auto: Option<bool>,
    verify_timeout_secs: Option<u64>,
    context_budget: Option<u32>,
    design_preset: Option<String>,
) -> Result<serde_json::Value, String> {
    let mut c = cfg(&app);
    if let Some(m) = model { c.model = Some(m); }
    if let Some(b) = claude_bin { c.claude_bin = Some(b); }
    if let Some(t) = theme {
        c.theme = Some(config::normalize_theme(Some(&t)).to_string());
    }
    if let Some(p) = wechat_devtools_path {
        let t = p.trim();
        c.wechat_devtools_path = if t.is_empty() { None } else { Some(t.to_string()) };
    }
    if let Some(p) = hbuilderx_path {
        let t = p.trim();
        c.hbuilderx_path = if t.is_empty() { None } else { Some(t.to_string()) };
    }
    if let Some(sc) = recording_shortcut {
        let applied = crate::status_bar::set_shortcut(&app, &sc)?;
        c.recording_shortcut = Some(applied);
    }
    if let Some(v) = verify_auto {
        c.verify_auto = Some(v);
    }
    if let Some(secs) = verify_timeout_secs {
        c.verify_timeout_secs = Some(secs.clamp(10, 1800));
    }
    if let Some(b) = context_budget {
        c.context_budget = Some(b.clamp(10_000, 1_000_000));
    }
    if let Some(p) = design_preset {
        c.design_preset = Some(p.trim().to_string());
    }
    config::save(&app, &c)?;
    Ok(serde_json::json!({
        "model": c.model,
        "claudeBin": c.claude_bin,
        "theme": config::normalize_theme(c.theme.as_deref()),
        "recordingShortcut": c.recording_shortcut.unwrap_or_else(|| crate::status_bar::DEFAULT_RECORDING_SHORTCUT.to_string()),
        "verifyAuto": c.verify_auto.unwrap_or(true),
        "verifyTimeoutSecs": c.verify_timeout_secs.unwrap_or(180),
        "contextBudget": c.context_budget.unwrap_or(crate::context::DEFAULT_BUDGET_TOKENS),
        "designPreset": c.design_preset.unwrap_or_default(),
    }))
}

fn truncate(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        s.to_string()
    } else {
        format!("{}…", chars[..n].iter().collect::<String>())
    }
}

// ---------- 设置页体检（测试按钮 / 一键安装） ----------

/// 测试凭证是否还能用。
///
/// `kind`：tapd | lanhu | codesign | figma | claude。
/// `value`：用户在输入框里刚打、还没保存的值；传空则测已保存的那份——
/// 这样"先测再存"和"测现有的"走同一个入口。
#[tauri::command]
pub async fn credential_test(
    app: tauri::AppHandle,
    kind: String,
    value: Option<String>,
) -> Result<crate::doctor::CheckResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let c = config::load(&app2);
        let typed = value.unwrap_or_default().trim().to_string();
        // 空 = 用已保存的；非空 = 先测用户刚填的，不落盘
        let pick = |saved: Option<&str>| -> String {
            if typed.is_empty() {
                saved.unwrap_or("").to_string()
            } else {
                typed.clone()
            }
        };
        match kind.trim().to_lowercase().as_str() {
            "tapd" => Ok(crate::doctor::check_tapd(&pick(c.tapd_token.as_deref()))),
            "lanhu" => Ok(crate::doctor::check_lanhu(&pick(c.ui_lanhu_cookie.as_deref()))),
            "codesign" => Ok(crate::doctor::check_codesign(&pick(c.ui_codesign_cookie.as_deref()))),
            "figma" => {
                let mode = if typed.is_empty() {
                    c.ui_figma_mode.clone().unwrap_or_else(|| "remote".to_string())
                } else {
                    typed.clone()
                };
                Ok(crate::doctor::check_figma(&mode))
            }
            "claude" => {
                let bin = if typed.is_empty() { c.claude_bin.clone() } else { Some(typed.clone()) };
                Ok(crate::doctor::check_claude(bin.as_deref()))
            }
            other => Err(format!("不认识的测试目标: {}", other)),
        }
    })
    .await
    .map_err(|e| format!("测试异常: {}", e))?
}

/// Claude CLI 当前状态（是否已装 / 版本 / Node 生态 / 安装命令）
#[tauri::command]
pub fn claude_status(app: tauri::AppHandle) -> crate::installer::ClaudeStatus {
    let c = cfg(&app);
    crate::installer::status(c.claude_bin.as_deref())
}

/// 一键安装 Claude CLI。安装过程的每一行都通过 channel 推给前端。
#[tauri::command]
pub async fn install_claude(
    app: tauri::AppHandle,
    channel: Channel<StreamEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let c = config::load(&app2);
        let emit = |msg: String| {
            let _ = channel.send(StreamEvent::Notice { message: msg });
        };
        let st = crate::installer::install(c.claude_bin.as_deref(), &emit)?;

        // 装好就把真实路径写进配置：安装脚本落到 ~/.local/bin，当前进程的 PATH 还看不到它
        if let Some(p) = st.path.clone() {
            let mut c2 = config::load(&app2);
            if c2.claude_bin.as_deref() != Some(p.as_str()) {
                c2.claude_bin = Some(p);
                config::save(&app2, &c2)?;
            }
        }
        Ok(serde_json::json!({
            "installed": st.installed,
            "path": st.path,
            "version": st.version,
        }))
    })
    .await
    .map_err(|e| format!("安装异常: {}", e))?
}

// ---------- TAPD 集成 ----------

fn tapd_token(c: &Config) -> Result<String, String> {
    c.tapd_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| {
            "还没配置 TAPD 令牌。到 TAPD → 我的设置 → 个人访问令牌 创建一个，粘到下方输入框。".to_string()
        })
}

/// 当前生效的 TAPD 工作区：只认项目级绑定（.forge/project.json）。
///
/// 绑定必须跟着项目走：没绑定的项目就是没绑定，绝不能回落到全局残留配置。
/// 否则新建/导入一个没选绑定的项目，会莫名指向上一次绑过的项目（见 v1.0.2 修复）。
/// 全局 tapd_workspace_* 字段仅作为老配置反序列化兼容保留，不再参与任何绑定判定。
/// 返回 (workspace_id, workspace_name)。
fn effective_workspace(c: &Config) -> Option<(String, String)> {
    let path = c.active_project.as_deref().filter(|s| !s.trim().is_empty())?;
    let meta = generator::read_meta(std::path::Path::new(path))?;
    let id = meta.tapd_workspace_id.trim();
    if id.is_empty() {
        return None;
    }
    let name = if meta.tapd_workspace_name.trim().is_empty() {
        id.to_string()
    } else {
        meta.tapd_workspace_name.trim().to_string()
    };
    Some((id.to_string(), name))
}

fn tapd_workspace(c: &Config) -> Result<String, String> {
    effective_workspace(c)
        .map(|(id, _)| id)
        .ok_or_else(|| "还没绑定 TAPD 项目。到缺陷页点「绑定 TAPD 项目」选一个。".to_string())
}

/// 把当前项目绑定到某个 TAPD 工作区（写在项目的 .forge/project.json 里，跟着项目走）。
/// 传空值即解除绑定。返回更新后的项目元数据。
#[tauri::command]
pub async fn bind_project_tapd(
    app: tauri::AppHandle,
    workspace_id: Option<String>,
    workspace_name: Option<String>,
) -> Result<ProjectMeta, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let c = load_migrated(&app2);
        let path = c
            .active_project
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("先在左侧选择一个项目，再绑定 TAPD")?;
        let mut meta = generator::read_meta(std::path::Path::new(path))
            .ok_or("读取项目元数据失败（.forge/project.json 缺失或损坏）")?;
        let id = workspace_id.as_deref().map(str::trim).unwrap_or("").to_string();
        let name = workspace_name.as_deref().map(str::trim).unwrap_or("").to_string();
        let logger = app2.state::<crate::logger::Logger>();
        if id.is_empty() {
            logger.log_for(std::path::Path::new(path), "INFO", "tapd", &format!("项目 {} 解除 TAPD 绑定", meta.name));
        } else {
            logger.log_for(
                std::path::Path::new(path),
                "INFO",
                "tapd",
                &format!("项目 {} 绑定 TAPD 工作区 {} ({})", meta.name, name, id),
            );
        }
        meta.tapd_workspace_id = id;
        meta.tapd_workspace_name = name;
        generator::write_meta(std::path::Path::new(path), &meta)?;
        Ok(meta)
    })
    .await
    .map_err(|e| format!("绑定执行异常: {}", e))?
}

/// 保存 TAPD 配置。传令牌时会先打一次接口验证，避免存了无效令牌后面才发现。
///
/// 验证分两级：先取用户昵称，再退一步拉项目列表。
/// 昵称只是 MCP 里「我的缺陷」的归属过滤，**不该当保存闸门**——
/// `/users/info` 的返回形态一变，就会把一个完全可用的令牌挡在门外。
/// 真正的可用性判据是「能不能拉到项目」，那一步失败才是真的不能用。
#[tauri::command]
pub async fn tapd_save_config(
    app: tauri::AppHandle,
    token: Option<String>,
    workspace_id: Option<String>,
    workspace_name: Option<String>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut c = cfg(&app2);
        let mut nick: Option<String> = None;
        let mut warning: Option<String> = None;

        if let Some(t) = token {
            let t = crate::tapd::normalize_token(&t);
            if t.is_empty() {
                c.tapd_token = None;
                c.tapd_nick = None;
            } else {
                match crate::tapd::fetch_current_user(&t) {
                    Ok(n) => {
                        c.tapd_nick = Some(n.clone());
                        nick = Some(n);
                    }
                    Err(identity_err) => {
                        // 取不到身份时用「能不能拉项目」复核令牌本身是否可用。
                        // 这里失败才是真失败，而且要把 TAPD 的原话透出去（比猜测有用）。
                        crate::tapd::fetch_projects(&t)?;
                        c.tapd_nick = None;
                        warning = Some(format!(
                            "令牌可用，但读不到用户身份（{}）。缺陷列表的「我的」筛选会不可用，其余功能正常。",
                            identity_err
                        ));
                    }
                }
                c.tapd_token = Some(t);
            }
        }
        if let Some(w) = workspace_id {
            c.tapd_workspace_id = if w.trim().is_empty() { None } else { Some(w) };
        }
        if let Some(n) = workspace_name {
            c.tapd_workspace_name = if n.trim().is_empty() { None } else { Some(n) };
        }
        config::save(&app2, &c)?;
        Ok(serde_json::json!({
            "configured": c.tapd_token.is_some(),
            "nick": nick.or(c.tapd_nick.clone()),
            "warning": warning,
            "workspaceId": c.tapd_workspace_id,
            "workspaceName": c.tapd_workspace_name,
        }))
    })
    .await
    .map_err(|e| format!("保存 TAPD 配置异常: {}", e))?
}

/// 拉取我参与的 TAPD 项目列表（已滤掉公司节点）
#[tauri::command]
pub async fn tapd_projects(app: tauri::AppHandle) -> Result<Vec<crate::tapd::TapdProject>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let c = cfg(&app2);
        let token = tapd_token(&c)?;
        crate::tapd::fetch_projects(&token)
    })
    .await
    .map_err(|e| format!("获取 TAPD 项目异常: {}", e))?
}

/// 拉取缺陷列表。status 传空表示不限状态（默认只看未关闭的）
#[tauri::command]
pub async fn tapd_bugs(
    app: tauri::AppHandle,
    status: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<crate::tapd::Bug>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let c = cfg(&app2);
        let token = tapd_token(&c)?;
        let ws = tapd_workspace(&c)?;
        // 默认排除已关闭/已拒绝，这两个状态修了也没意义
        let st = status.unwrap_or_else(|| "~closed|rejected".to_string());
        crate::tapd::fetch_bugs(&token, &ws, &st, limit.unwrap_or(50))
    })
    .await
    .map_err(|e| format!("获取 TAPD 缺陷异常: {}", e))?
}

/// 单条缺陷详情。列表接口不带 `description`，详情页要展示复现步骤必须单独拉。
#[tauri::command]
pub async fn tapd_bug_detail(
    app: tauri::AppHandle,
    bug_id: String,
) -> Result<crate::tapd::Bug, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let c = cfg(&app2);
        let token = tapd_token(&c)?;
        let ws = tapd_workspace(&c)?;
        crate::tapd::fetch_bug_detail(&token, &ws, &bug_id)
    })
    .await
    .map_err(|e| format!("获取缺陷详情异常: {}", e))?
}

/// 记住缺陷筛选条件（重启后沿用）
#[tauri::command]
pub async fn tapd_save_filter(
    app: tauri::AppHandle,
    filter: crate::config::TapdFilter,
) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut c = cfg(&app2);
        c.tapd_filter = Some(filter);
        config::save(&app2, &c)
    })
    .await
    .map_err(|e| format!("保存筛选条件异常: {}", e))?
}

/// 一键修复：拉缺陷详情 → 写临时 MCP 配置 → 让 Claude 带 MCP 修并回填 → 删临时配置
#[tauri::command]
pub async fn tapd_fix_bug(
    app: tauri::AppHandle,
    bug_id: String,
    project: String,
    extra: Option<String>,
    channel: Channel<StreamEvent>,
) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        fix_bug_blocking(&app2, &bug_id, &project, extra.as_deref().unwrap_or(""), &channel)
    })
    .await
    .map_err(|e| format!("一键修复执行异常: {}", e))?
}

/// 确保项目 .gitignore 里有 `.forge/` 并忽略前后端 / README 以外的根目录内容。
fn ensure_forge_ignored(project_path: &std::path::Path) {
    crate::generator::ensure_forge_ignored(project_path);
}

fn fix_bug_blocking(
    app: &tauri::AppHandle,
    bug_id: &str,
    project: &str,
    extra: &str,
    channel: &Channel<StreamEvent>,
) -> Result<(), String> {
    let logger = app.state::<crate::logger::Logger>();
    let c = cfg(app);
    let token = tapd_token(&c)?;
    let ws = tapd_workspace(&c)?;
    let project_path = project_dir(app, project)?;
    let _busy = crate::busy::BusyGuard::new(
        "code",
        &format!("修复缺陷：{}", bug_id),
        &project_path.to_string_lossy(),
    );

    logger.log_for(&project_path, "INFO", "tapd", &format!("一键修复缺陷 {} -> 项目 {}", bug_id, project));
    if !extra.trim().is_empty() {
        log_user_input(&logger, &project_path, &format!("缺陷 {} 补充说明", bug_id), extra);
    }

    // 1) 拉详情：列表接口不含 description，修复必须带上复现步骤
    let bug = crate::tapd::fetch_bug_detail(&token, &ws, bug_id)?;
    let _ = channel.send(StreamEvent::Notice {
        message: format!("已拉取缺陷「{}」，开始定位代码…", bug.title),
    });

    // 2) 写 MCP 配置到项目内 .forge/（已被 git 忽略），令牌只在这一个文件里出现
    ensure_forge_ignored(&project_path);
    let forge_dir = project_path.join(".forge");
    std::fs::create_dir_all(&forge_dir).map_err(|e| format!("创建 .forge 失败: {}", e))?;
    let mcp_path = forge_dir.join("mcp-tapd.json");
    let pkg = crate::tapd::DEFAULT_MCP_PACKAGE;
    std::fs::write(
        &mcp_path,
        crate::tapd::mcp_config_json(&token, &ws, c.tapd_nick.as_deref().unwrap_or(""), pkg),
    )
    .map_err(|e| format!("写入 MCP 配置失败: {}", e))?;

    // 3) 跑 Claude（无论成败都要删掉含令牌的配置）
    let result = run_fix(app, &c, &project_path, &bug, &ws, extra, &mcp_path, channel);
    let _ = std::fs::remove_file(&mcp_path);

    match &result {
        Ok(_) => logger.log_for(&project_path, "INFO", "tapd", &format!("缺陷 {} 修复流程结束", bug_id)),
        Err(e) => logger.log_for(&project_path, "ERROR", "tapd", &format!("缺陷 {} 修复失败: {}", bug_id, e)),
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn run_fix(
    app: &tauri::AppHandle,
    c: &Config,
    project_path: &std::path::Path,
    bug: &crate::tapd::Bug,
    ws: &str,
    extra: &str,
    mcp_path: &std::path::Path,
    channel: &Channel<StreamEvent>,
) -> Result<(), String> {
    let _ = app;
    let claude_bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    // 修复也是新会话，同样要带项目规范（修出来的代码必须合规）
    let spec = crate::spec::discover(project_path);
    let base_prompt = crate::tapd::fix_prompt(bug, ws, extra);
    let prompt = crate::spec::wrap(&spec, &base_prompt, true);
    let mcp = claude_runner::McpOptions {
        config_path: mcp_path.to_string_lossy().to_string(),
        allowed_tools: crate::tapd::ALLOWED_MCP_TOOLS.to_string(),
    };
    // 修复用独立会话：混进项目对话会污染上下文，也让 --resume 携带无关历史
    claude_runner::run_chat(
        &claude_bin,
        &project_path.to_string_lossy(),
        &prompt,
        None,
        c.model.as_deref(),
        Some(&mcp),
        channel,
    )?;
    Ok(())
}

// ---------- 小游戏：玩法设计卡 ----------

/// 读取玩法设计卡（小游戏专属）；文件不存在时返回默认模板，前端可直接编辑保存。
#[tauri::command]
pub async fn game_design_read(
    app: tauri::AppHandle,
    project: String,
) -> Result<generator::GameDesignState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::generator::game_design_state(&dir)
    })
    .await
    .map_err(|e| format!("读取玩法设计卡异常: {}", e))?
}

/// 保存玩法设计卡到 `.forge/game-design.md`（仅小游戏项目）。
#[tauri::command]
pub async fn game_design_save(
    app: tauri::AppHandle,
    project: String,
    content: String,
) -> Result<generator::GameDesignState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::generator::save_game_design(&dir, &content)?;
        app2.state::<crate::logger::Logger>()
            .log_for(&dir, "INFO", "game", "保存玩法设计卡");
        Ok(state)
    })
    .await
    .map_err(|e| format!("保存玩法设计卡异常: {}", e))?
}

/// 读取小游戏素材 / 动画资产状态：扫描项目素材目录 + 清单 + 校验问题。
#[tauri::command]
pub async fn game_assets_state(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::game_assets::GameAssetsState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_assets::game_assets_state(&dir)
    })
    .await
    .map_err(|e| format!("读取素材状态异常: {}", e))?
}

/// 导入本机素材文件到项目素材目录（只复制，不覆盖同名不同内容文件，不删除原文件）。
#[tauri::command]
pub async fn game_assets_import(
    app: tauri::AppHandle,
    project: String,
    paths: Vec<String>,
) -> Result<crate::game_assets::GameAssetsImportResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let result = crate::game_assets::game_assets_import(&dir, &paths)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "game",
            &format!(
                "导入小游戏素材 {} 个：{}",
                result.imported.len(),
                result.imported.join(", ")
            ),
        );
        Ok(result)
    })
    .await
    .map_err(|e| format!("导入素材异常: {}", e))?
}

/// 保存单个素材的角色 / 动作 / 帧规格等元数据到 `.forge/game-assets.json`。
#[tauri::command]
pub async fn game_assets_save_meta(
    app: tauri::AppHandle,
    project: String,
    file: String,
    meta: crate::game_assets::AssetMetaEntry,
) -> Result<crate::game_assets::GameAssetsState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::game_assets::save_asset_meta(&dir, &file, meta)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "game",
            &format!("保存素材元数据: {}", file),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("保存素材信息异常: {}", e))?
}

// ---------- 通用需求 / 验收卡（非小游戏） ----------

/// 读取需求 / 验收卡（不存在时返回默认模板，不落盘）。
#[tauri::command]
pub async fn product_spec_read(
    app: tauri::AppHandle,
    project: String,
) -> Result<generator::ProductSpecState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        generator::product_spec_state(&dir)
    })
    .await
    .map_err(|e| format!("读取需求 / 验收卡异常: {}", e))?
}

/// 保存需求 / 验收卡到 `.forge/product-spec.md`（仅非小游戏项目），并提示 Claude 对齐。
#[tauri::command]
pub async fn product_spec_save(
    app: tauri::AppHandle,
    project: String,
    content: String,
) -> Result<generator::ProductSpecState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = generator::save_product_spec(&dir, &content)?;
        app2.state::<crate::logger::Logger>()
            .log_for(&dir, "INFO", "verify", "保存需求 / 验收卡");
        Ok(state)
    })
    .await
    .map_err(|e| format!("保存需求 / 验收卡异常: {}", e))?
}

// ---------- 非小游戏项目验收：静态检查 + 构建 + 自动修复 ----------

/// 项目结构验收结果同步到失败快照：失败时保存 UI / 检查项上下文，通过后清除旧错误。
fn sync_verify_project_snapshot(dir: &std::path::Path, report: &crate::verify::VerifyReport) {
    if report.ok {
        let _ = crate::verification::clear_failure_snapshot(dir);
        return;
    }
    let failed: Vec<&crate::verify::VerifyCheck> = report.checks.iter().filter(|c| !c.ok).collect();
    let items: Vec<crate::verification::FailureItem> = if failed.is_empty() {
        report
            .issues
            .iter()
            .enumerate()
            .map(|(i, msg)| crate::verification::FailureItem {
                id: format!("verify-issue-{}", i + 1),
                label: "项目验收问题".into(),
                category: "verify".into(),
                command: String::new(),
                message: msg.clone(),
                output: msg.clone(),
                hint: msg.clone(),
                dom_snippet: format!("<div class=\"verify-issue\">{}</div>", msg),
                screenshot_path: String::new(),
                context: report.verified_at.clone(),
            })
            .collect()
    } else {
        failed
            .iter()
            .map(|c| crate::verification::FailureItem {
                id: c.id.clone(),
                label: c.label.clone(),
                category: "verify".into(),
                command: report.build_command.clone(),
                message: c.detail.clone(),
                output: c.detail.clone(),
                hint: c.detail.clone(),
                dom_snippet: format!("<div class=\"verify-check-fail\" data-check=\"{}\">{}</div>", c.id, c.detail),
                screenshot_path: String::new(),
                context: format!("kind={} build={}", report.kind, report.build_command),
            })
            .collect()
    };
    if items.is_empty() {
        return;
    }
    let first_dom = items.first().map(|i| i.dom_snippet.clone()).unwrap_or_default();
    let snap = crate::verification::FailureSnapshot {
        project: dir.to_string_lossy().to_string(),
        ran_at: report.verified_at.clone(),
        summary: format!("{} 项问题待修复", report.issues.len()),
        channel: "verify_project".into(),
        error: report.issues.first().cloned().unwrap_or_default(),
        dom_snippet: first_dom,
        screenshot_path: String::new(),
        items,
        updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };
    let _ = crate::verification::save_failure_snapshot(dir, snap);
}

/// 确定性验收：静态检查 + 构建 / 语法检查（小游戏不走这里）。
#[tauri::command]
pub async fn verify_project(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::verify::VerifyReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let report = crate::verify::run(&dir)?;
        let _ = crate::verify::save_last_report(&dir, &report);
        sync_verify_project_snapshot(&dir, &report);
        let logger = app2.state::<crate::logger::Logger>();
        if report.ok {
            logger.log_for(
                &dir,
                "INFO",
                "verify",
                &format!("项目验收通过（{} 项检查）", report.checks.len()),
            );
        } else {
            logger.log_for(
                &dir,
                "WARN",
                "verify",
                &format!(
                    "项目验收未通过：{} 项问题 / {} 项提示",
                    report.issues.len(),
                    report.warnings.len()
                ),
            );
        }
        Ok(report)
    })
    .await
    .map_err(|e| format!("项目验收异常: {}", e))?
}

/// 验收未通过时让 Claude 按问题自动修复并重跑验收，最多 2 轮。
#[tauri::command]
pub async fn verify_project_fix(
    app: tauri::AppHandle,
    project: String,
    channel: Channel<StreamEvent>,
) -> Result<crate::verify::VerifyFixResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        verify_project_fix_blocking(&app2, &project, &channel)
    })
    .await
    .map_err(|e| format!("项目验收自动修复异常: {}", e))?
}

fn verify_project_fix_blocking(
    app: &tauri::AppHandle,
    project: &str,
    channel: &Channel<StreamEvent>,
) -> Result<crate::verify::VerifyFixResult, String> {
    let dir = project_dir(app, project)?;
    let meta = crate::generator::read_meta(&dir)
        .ok_or_else(|| "不是 Forge 项目（缺 .forge/project.json），无法验收与修复".to_string())?;
    if crate::generator::normalize_kind(&meta.kind) == crate::generator::KIND_MINIGAME {
        return Err("小游戏项目请在「玩法」页按玩法设计卡验收；项目构建验收只用于 PC / 移动端 / 小程序 / uni-app 项目。".to_string());
    }
    let initial = crate::verify::run(&dir)?;
    if initial.ok {
        let _ = crate::verify::save_last_report(&dir, &initial);
        let _ = crate::verification::clear_failure_snapshot(&dir);
        return Ok(crate::verify::VerifyFixResult {
            report: initial,
            summary: "验收已通过，无需修复".to_string(),
            rounds: 0,
        });
    }
    let _busy = crate::busy::BusyGuard::new("code", "项目验收自动修复", project);
    let logger = app.state::<crate::logger::Logger>();
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    let path_str = dir.to_string_lossy().to_string();
    let spec = crate::spec::discover(&dir);
    let mut report = initial;
    let mut summary = String::new();
    let mut rounds = 0u32;
    for round in 1..=2u32 {
        if report.ok {
            break;
        }
        rounds = round;
        logger.log_for(
            &dir,
            "INFO",
            "verify",
            &format!("第 {}/2 轮自动修复：{} 项验收问题", round, report.issues.len()),
        );
        let _ = channel.send(StreamEvent::Notice {
            message: format!(
                "第 {}/2 轮：Claude 正在按验收问题修复项目（{} 项问题）…",
                round,
                report.issues.len()
            ),
        });
        let mut base = crate::verify::fix_prompt(&meta, &report, round, 2);
        base.push_str(&crate::generator::kind_gate_rule_full(
            &meta.kind,
            &meta.frontend,
            &meta.orientation,
        ));
        base.push_str(&crate::generator::quality_checklist(
            &meta.kind,
            &meta.frontend,
            &meta.backend,
        ));
        base.push_str(&crate::generator::product_spec_prompt_block(&dir));
        let prompt = crate::spec::wrap(&spec, &base, round == 1);
        let (_session, collected) = claude_runner::run_chat_collect(
            &bin,
            &path_str,
            &prompt,
            c.model.as_deref(),
            Some(("code", &path_str)),
            channel,
        )?;
        summary = collected.trim().to_string();
        report = crate::verify::run(&dir)?;
        let _ = crate::verify::save_last_report(&dir, &report);
        if report.ok {
            break;
        }
        logger.log_for(
            &dir,
            "WARN",
            "verify",
            &format!("第 {} 轮修复后仍未通过：{} 项问题", round, report.issues.len()),
        );
    }
    if report.ok {
        let _ = crate::verification::clear_failure_snapshot(&dir);
        logger.log_for(
            &dir,
            "INFO",
            "verify",
            &format!("项目验收自动修复完成（{} 轮）：通过", rounds),
        );
    } else {
        sync_verify_project_snapshot(&dir, &report);
        logger.log_for(
            &dir,
            "WARN",
            "verify",
            &format!(
                "项目验收自动修复结束（{} 轮）：仍有 {} 项问题",
                rounds,
                report.issues.len()
            ),
        );
    }
    if summary.is_empty() {
        summary = if report.ok {
            "验收通过".to_string()
        } else {
            "自动修复完成，但仍未通过验收".to_string()
        };
    }
    Ok(crate::verify::VerifyFixResult {
        report,
        summary,
        rounds,
    })
}

// ---------- 代码 tab：资源管理器 / 编辑 / 审查 / Git 推送 ----------

/// 列出项目内可浏览的代码文件（相对路径，已排除依赖 / 构建 / 内部产物目录）。
#[tauri::command]
pub async fn code_tree(app: tauri::AppHandle, project: String) -> Result<Vec<String>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::code::list_files(&dir)
    })
    .await
    .map_err(|e| format!("读取代码目录异常: {}", e))?
}

/// 读取单个文件内容（拒绝二进制 / 超大文件 / 项目外路径）。
#[tauri::command]
pub async fn code_read(app: tauri::AppHandle, project: String, rel: String) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::code::read_text(&dir, &rel)
    })
    .await
    .map_err(|e| format!("读取代码文件异常: {}", e))?
}

/// 保存文件内容（可写入已有文件）。
#[tauri::command]
pub async fn code_write(
    app: tauri::AppHandle,
    project: String,
    rel: String,
    content: String,
) -> Result<usize, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let bytes = crate::code::write_text(&dir, &rel, &content)?;
        app2.state::<crate::logger::Logger>()
            .log_for(&dir, "INFO", "code", &format!("保存代码文件: {}", rel));
        Ok(bytes)
    })
    .await
    .map_err(|e| format!("保存代码文件异常: {}", e))?
}

/// 在项目里插入一个新文件（已存在则拒绝覆盖）。
#[tauri::command]
pub async fn code_create(app: tauri::AppHandle, project: String, rel: String) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let created = crate::code::create_empty(&dir, &rel)?;
        app2.state::<crate::logger::Logger>()
            .log_for(&dir, "INFO", "code", &format!("新建代码文件: {}", created));
        Ok(created)
    })
    .await
    .map_err(|e| format!("新建代码文件异常: {}", e))?
}

/// 代码页重命名文件 / 目录。
#[tauri::command]
pub async fn code_rename(
    app: tauri::AppHandle,
    project: String,
    rel: String,
    new_name: String,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let renamed = crate::code::rename_path(&dir, &rel, &new_name)?;
        app2.state::<crate::logger::Logger>()
            .log_for(&dir, "INFO", "code", &format!("重命名代码路径: {} -> {}", rel, renamed));
        Ok(renamed)
    })
    .await
    .map_err(|e| format!("重命名异常: {}", e))?
}

/// 代码页删除文件 / 目录。
#[tauri::command]
pub async fn code_delete(app: tauri::AppHandle, project: String, rel: String) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::code::delete_path(&dir, &rel)?;
        app2.state::<crate::logger::Logger>()
            .log_for(&dir, "INFO", "code", &format!("删除代码路径: {}", rel));
        Ok(())
    })
    .await
    .map_err(|e| format!("删除异常: {}", e))?
}

/// 在系统文件管理器中显示项目内文件 / 目录。
#[tauri::command]
pub async fn code_reveal(app: tauri::AppHandle, project: String, rel: String) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_opener::OpenerExt;
        let dir = project_dir(&app2, &project)?;
        let target = crate::code::resolve_existing(&dir, &rel)?;
        if target.is_dir() {
            app2.opener()
                .open_path(target.to_string_lossy().to_string(), None::<&str>)
                .map_err(|e| format!("打开目录失败: {}", e))?;
        } else {
            app2.opener()
                .reveal_item_in_dir(target)
                .map_err(|e| format!("无法在文件管理器中显示: {}", e))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("打开路径异常: {}", e))?
}

/// 打开（或复用）代码页内置终端。
#[tauri::command]
pub async fn terminal_open(
    app: tauri::AppHandle,
    project: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    let key = project.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let info = crate::terminal::open(&app2, &key, &dir)?;
        let logger = app2.state::<crate::logger::Logger>();
        if !info.get("reused").and_then(|v| v.as_bool()).unwrap_or(false) {
            logger.log_for(&dir, "INFO", "terminal", "打开代码页终端");
        }
        Ok(info)
    })
    .await
    .map_err(|e| format!("打开终端异常: {}", e))?
}

/// 向代码页终端写入输入。
#[tauri::command]
pub async fn terminal_input(project: String, data: String) -> Result<(), String> {
    let key = project;
    tauri::async_runtime::spawn_blocking(move || crate::terminal::input(&key, &data))
        .await
        .map_err(|e| format!("终端输入异常: {}", e))?
}

/// 一键启动用：直接把命令写入终端并回车执行（不依赖用户再按回车）。
#[tauri::command]
pub async fn terminal_exec(project: String, command: String) -> Result<(), String> {
    let key = project;
    let cmd = command.trim().to_string();
    if cmd.is_empty() {
        return Err("没有可执行的启动命令".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        crate::terminal::input(&key, &format!("{}\n", cmd))
    })
    .await
    .map_err(|e| format!("执行终端命令异常: {}", e))?
}

/// 结束代码页终端。
#[tauri::command]
pub async fn terminal_stop(app: tauri::AppHandle, project: String) -> Result<(), String> {
    let key = project.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::terminal::stop(&key)?;
        if let Ok(dir) = project_dir(&app, &project) {
            app.state::<crate::logger::Logger>()
                .log_for(&dir, "INFO", "terminal", "结束代码页终端");
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("结束终端异常: {}", e))?
}

/// 一键启动计划：检测依赖是否已安装，返回安装 / 启动命令。
#[tauri::command]
pub async fn terminal_run_plan(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::terminal::RunPlan, String> {
    let app2 = app.clone();
    let key = project.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::terminal::run_plan(&dir, &key)
    })
    .await
    .map_err(|e| format!("生成启动计划异常: {}", e))?
}

/// 检查 / 请求系统屏幕录制权限（macOS 首次点击录制时触发系统授权提示）
#[tauri::command]
pub fn recording_permission(request: Option<bool>) -> crate::recording::PermissionState {
    crate::recording::permission_state(request.unwrap_or(false))
}

/// 打开系统设置里的屏幕录制授权页
#[tauri::command]
pub fn open_screen_recording_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("打开系统设置失败: {}", e))?;
        Ok(())
    }
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:privacy"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("打开系统设置失败: {}", e))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("当前平台请在系统隐私设置中授权屏幕录制".to_string())
    }
}

static COUNTDOWN_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static COUNTDOWN_CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 倒计时窗口按 Esc 取消：标记取消并立刻关闭窗口。
#[tauri::command]
pub fn recording_countdown_cancel(app: tauri::AppHandle) {
    use std::sync::atomic::Ordering;
    COUNTDOWN_CANCELLED.store(true, Ordering::SeqCst);
    COUNTDOWN_GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("recording-countdown") {
        let _ = w.close();
    }
}

/// 查询倒计时是否被 Esc 取消（前端轮询，取消时立刻中止录制）。
#[tauri::command]
pub fn recording_countdown_status() -> String {
    use std::sync::atomic::Ordering;
    if COUNTDOWN_CANCELLED.load(Ordering::SeqCst) {
        "cancelled".to_string()
    } else {
        "running".to_string()
    }
}

/// 显示系统级录制倒计时窗口（置顶、无边框、不抢焦点，任何应用前台时都可见）。
#[tauri::command]
pub fn recording_countdown(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    use std::sync::atomic::Ordering;
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    if let Some(w) = app.get_webview_window("recording-countdown") {
        let _ = w.close();
    }
    COUNTDOWN_CANCELLED.store(false, Ordering::SeqCst);
    let gen = COUNTDOWN_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let win = WebviewWindowBuilder::new(
        &app,
        "recording-countdown",
        WebviewUrl::App("countdown.html".into()),
    )
    .title("Forge 录制倒计时")
    .inner_size(210.0, 210.0)
    .decorations(false)
    .always_on_top(true)
    .focused(true)
    .skip_taskbar(true)
    .resizable(false)
    .shadow(false)
    .center()
    .build()
    .map_err(|e| format!("显示录制倒计时窗口失败：{}", e))?;
    drop(win);
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(3450));
        if COUNTDOWN_GEN.load(Ordering::SeqCst) != gen {
            return;
        }
        let app3 = app2.clone();
        let _ = app2.run_on_main_thread(move || {
            if let Some(w) = app3.get_webview_window("recording-countdown") {
                let _ = w.close();
            }
        });
    });
    // 等倒计时窗口关掉后再真正开始录制，避免把「开始」画面录进去
    Ok(serde_json::json!({ "waitMs": 3650 }))
}

/// 前端同步录制状态到状态栏工具（图标 / 计时标题 / 菜单文案）。
#[tauri::command]
pub fn tray_set_recording(
    app: tauri::AppHandle,
    active: bool,
    elapsed: String,
    busy: bool,
) {
    crate::status_bar::set_recording(&app, active, &elapsed, busy);
}

/// 显示并聚焦主窗口（全局快捷键触发权限引导 / 保存录制时用）。
#[tauri::command]
pub fn show_main_window(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// 全局录制默认保存目录（用户取消选择时临时文件留在应用录制目录）。
#[tauri::command]
pub fn recording_default_dir() -> String {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
        .map(|h| h.join("Downloads").to_string_lossy().to_string())
        .unwrap_or_else(|| std::env::temp_dir().to_string_lossy().to_string())
}

/// 开始高清录制屏幕（全局，不绑定项目；停止后再选保存位置）
#[tauri::command]
pub async fn recording_start(app: tauri::AppHandle) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = crate::recording::global_recordings_dir(&app2);
        let path = crate::recording::start_global(&dir)?;
        let logger = app2.state::<crate::logger::Logger>();
        logger.log("INFO", "recording", "开始录制屏幕（全局）");
        Ok(path)
    })
    .await
    .map_err(|e| format!("开始录制异常: {}", e))?
}

/// 停止全局录制并收尾文件，返回临时文件信息
#[tauri::command]
pub async fn recording_stop(app: tauri::AppHandle) -> Result<crate::recording::RecordingStopped, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = crate::recording::global_recordings_dir(&app2);
        let stopped = crate::recording::stop_global(&dir)?;
        let logger = app2.state::<crate::logger::Logger>();
        logger.log(
            "INFO",
            "recording",
            &format!("停止录制（{} 字节，{} ms）", stopped.size, stopped.duration_ms),
        );
        Ok(stopped)
    })
    .await
    .map_err(|e| format!("停止录制异常: {}", e))?
}

/// 把录制临时文件保存到用户选择的位置
#[tauri::command]
pub async fn recording_save(
    app: tauri::AppHandle,
    src: String,
    target: String,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = crate::recording::global_recordings_dir(&app2);
        let saved = crate::recording::save_file_global(&dir, &src, &target)?;
        let logger = app2.state::<crate::logger::Logger>();
        logger.log("INFO", "recording", &format!("录制保存到: {}", target));
        Ok(saved)
    })
    .await
    .map_err(|e| format!("保存录制异常: {}", e))?
}

/// 读取项目 Git 状态（是否仓库 / origin 地址 / 当前分支 / 改动数量与文件）。
#[tauri::command]
pub async fn code_git_info(app: tauri::AppHandle, project: String) -> Result<crate::code::GitInfo, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::code::git_info(&dir)
    })
    .await
    .map_err(|e| format!("读取 Git 状态异常: {}", e))?
}

/// 推送前确定性检查：项目是否存在 .gitignore、待提交内容是否含敏感信息。
#[tauri::command]
pub async fn code_preflight(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::code::Preflight, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::code::preflight_check(&dir)
    })
    .await
    .map_err(|e| format!("推送前检查异常: {}", e))?
}

/// Git 推送：必须携带合格的审查报告 → 推送前检查 → 归纳改动 → 切/建 forge-dev 分支 → 提交 → 推送到 origin。
/// `url` 非空时先保存为 origin 地址；为空则使用已有 remote。
/// `review_report` 不含通过结论时后端直接拒绝，不创建分支也不提交。
#[tauri::command]
pub async fn code_git_push(
    app: tauri::AppHandle,
    project: String,
    url: Option<String>,
    review_report: String,
) -> Result<crate::code::GitPushResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let logger = app2.state::<crate::logger::Logger>();
        let dir = project_dir(&app2, &project)?;
        let given = url.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if let Some(u) = given {
            crate::code::validate_remote_url(u)?;
        }
        let res = crate::code::git_push(&dir, given, &review_report)?;
        if let Some(u) = given {
            logger.log_for(
                &dir,
                "INFO",
                "git",
                &format!("设置 Git 仓库地址: {}", crate::code::redact_remote(u)),
            );
        }
        logger.log_for(
            &dir,
            "INFO",
            "git",
            &format!(
                "已推送到 forge-dev（{}）| {} | {}",
                crate::code::redact_remote(&res.remote),
                res.summary,
                res.commit
            ),
        );
        Ok(res)
    })
    .await
    .map_err(|e| format!("Git 推送异常: {}", e))?
}

/// 强制审查代码：合规性 / 漏洞与 Bug / 敏感信息泄露风险，流式返回进度与最终报告。
/// 每次审查都会把报告存到 .forge/code-reviews/（默认被 .forge/ 忽略），
/// `recheck = true` 时文件名后缀为「复查报告」，否则为「审查报告」。
#[tauri::command]
pub async fn code_review(
    app: tauri::AppHandle,
    project: String,
    channel: Channel<StreamEvent>,
    recheck: Option<bool>,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        code_review_blocking(&app2, &project, &channel, recheck.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("代码审查异常: {}", e))?
}

fn code_review_blocking(
    app: &tauri::AppHandle,
    project: &str,
    channel: &Channel<StreamEvent>,
    recheck: bool,
) -> Result<String, String> {
    let label = if recheck { "复查代码" } else { "审查代码" };
    let _busy = crate::busy::BusyGuard::new("code", label, project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    logger.log_for(
        &dir,
        "INFO",
        "code",
        if recheck {
            "开始代码复查（强制检查：合规性 / 漏洞与 Bug / 敏感信息泄露风险 / .gitignore）"
        } else {
            "开始代码审查（强制检查：合规性 / 漏洞与 Bug / 敏感信息泄露风险 / .gitignore）"
        },
    );
    let _ = channel.send(StreamEvent::Notice {
        message: if recheck {
            "Claude 正在复查修复后的项目代码：合规性、漏洞与 Bug、敏感信息泄露风险与 .gitignore 检查…".to_string()
        } else {
            "Claude 正在只读审查项目代码：合规性、漏洞与 Bug、敏感信息泄露风险与 .gitignore 检查…".to_string()
        },
    });
    let spec = crate::spec::discover(&dir);
    let base_prompt = crate::code::review_prompt();
    let prompt = crate::spec::wrap(&spec, base_prompt, true);
    let (_session, collected) = claude_runner::run_chat_collect(
        &bin,
        &dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("code", &dir.to_string_lossy())),
        channel,
    )?;
    let report = collected.trim().to_string();
    if report.is_empty() {
        logger.log_for(&dir, "WARN", "code", "代码审查没有返回报告");
        return Err("Claude 没有返回审查报告，请重试或检查 Claude CLI 是否正常。".to_string());
    }
    match crate::code::save_review_report(&dir, &report, recheck) {
        Ok(meta) => {
            logger.log_for(
                &dir,
                "INFO",
                "code",
                &format!(
                    "{}完成（{} 字），报告已保存: .forge/code-reviews/{}",
                    if recheck { "代码复查" } else { "代码审查" },
                    report.chars().count(),
                    meta.name
                ),
            );
        }
        Err(e) => {
            logger.log_for(
                &dir,
                "WARN",
                "code",
                &format!("代码审查报告保存失败: {}", e),
            );
        }
    }
    Ok(report)
}

/// 一键修复：按当前审查报告修改项目代码（修复结束后前端会自动触发复查）。
#[tauri::command]
pub async fn code_fix(
    app: tauri::AppHandle,
    project: String,
    report: String,
    channel: Channel<StreamEvent>,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || code_fix_blocking(&app2, &project, &report, &channel))
        .await
        .map_err(|e| format!("一键修复异常: {}", e))?
}

fn code_fix_blocking(
    app: &tauri::AppHandle,
    project: &str,
    report: &str,
    channel: &Channel<StreamEvent>,
) -> Result<String, String> {
    if report.trim().is_empty() {
        return Err("还没有审查报告，无法一键修复。请先完成代码审查。".to_string());
    }
    let _busy = crate::busy::BusyGuard::new("code", "一键修复审查问题", project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    logger.log_for(
        &dir,
        "INFO",
        "code",
        "开始一键修复审查报告中的问题",
    );
    let _ = channel.send(StreamEvent::Notice {
        message: "Claude 正在按审查报告修复问题（优先处理阻断项与高危问题）…".to_string(),
    });
    let spec = crate::spec::discover(&dir);
    let base_prompt = crate::code::fix_prompt(report);
    let prompt = crate::spec::wrap(&spec, &base_prompt, true);
    let (_session, collected) = claude_runner::run_chat_collect(
        &bin,
        &dir.to_string_lossy(),
        &prompt,
        c.model.as_deref(),
        Some(("code", &dir.to_string_lossy())),
        channel,
    )?;
    let summary = collected.trim().to_string();
    logger.log_for(
        &dir,
        "INFO",
        "code",
        &format!("一键修复完成（{} 字）", summary.chars().count()),
    );
    Ok(summary)
}

/// 历史审查 / 复查报告列表（最新在前）。
#[tauri::command]
pub async fn code_review_reports(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<crate::code::ReviewReportMeta>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::code::list_review_reports(&dir)
    })
    .await
    .map_err(|e| format!("读取历史审查报告异常: {}", e))?
}

/// 读取某一份历史审查 / 复查报告内容。
#[tauri::command]
pub async fn code_review_report_read(
    app: tauri::AppHandle,
    project: String,
    name: String,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::code::read_review_report(&dir, &name)
    })
    .await
    .map_err(|e| format!("读取审查报告异常: {}", e))?
}


// ---------- 工具库 · 短视频地址解析导出 ----------

/// 工具库状态：在线解析 Key 是否已配置（绝不回传 Key 本身）、yt-dlp 是否可用、导出目录。
#[tauri::command]
pub async fn video_tool_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::state(&app2))
        .await
        .map_err(|e| format!("读取工具库状态异常: {}", e))
}

/// 保存工具库设置（API Key / 导出目录）；Key 只写入本机 forge-config.json（0600）。
#[tauri::command]
pub async fn video_tool_save_config(
    app: tauri::AppHandle,
    api_key: Option<String>,
    export_dir: Option<String>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::video_tool::save_config(&app2, api_key, export_dir)
    })
    .await
    .map_err(|e| format!("保存工具库设置异常: {}", e))?
}

/// 解析短视频分享链接 / 分享文案，返回平台、标题、可下载直链或 yt-dlp 任务。
#[tauri::command]
pub async fn video_parse(
    app: tauri::AppHandle,
    input: String,
) -> Result<crate::video_tool::VideoInfo, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let input_for_retry = input.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "短视频解析",
            "",
            Some(serde_json::json!({ "command": "video_parse", "input": input_for_retry })),
        );
        let res = crate::tasks::with_current_task(&task.id, || crate::video_tool::parse(&app2, &input));
        match &res {
            Ok(_) => {
                crate::tasks::finish(&app2, &task.id, "解析完成");
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
            }
        }
        res
    })
    .await
    .map_err(|e| format!("解析短视频异常: {}", e))?
}

/// 导出解析结果到默认导出目录；进度通过 channel 推送。
#[tauri::command]
pub async fn video_export(
    app: tauri::AppHandle,
    info: crate::video_tool::VideoInfo,
    channel: Channel<crate::video_tool::VideoEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let info_for_retry = serde_json::to_value(&info).unwrap_or_default();
        let head = crate::tasks::begin(
            &app2,
            "video",
            "短视频导出",
            "",
            Some(serde_json::json!({ "command": "video_export", "info": info_for_retry })),
        );
        let res = crate::tasks::with_current_task(&head.id, || crate::video_tool::export(&app2, &info, Some(&channel)));
        match &res {
            Ok(_) => {
                crate::tasks::finish(&app2, &head.id, "导出完成");
            }
            Err(e) => {
                crate::tasks::fail(&app2, &head.id, e);
            }
        }
        res
    })
    .await
    .map_err(|e| format!("导出短视频异常: {}", e))?
}

/// 扫描默认导出目录，返回已导出的视频 / 图片 / 音频文件（导出历史）。
#[tauri::command]
pub async fn video_history(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::history(&app2))
        .await
        .map_err(|e| format!("读取导出历史异常: {}", e))
}

/// 查看某条导出历史的视频解析（生成 Markdown 视频拆解）。
#[tauri::command]
pub async fn video_history_detail(path: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::history_detail(&path))
        .await
        .map_err(|e| format!("生成视频解析异常: {}", e))?
}

/// 旧导出 / 未拆解视频的点击「解析」：提取关键帧 + 本地语音转写 + Claude 分析，
/// 生成「视频讲了什么 / 技术点与手法」的 Markdown 视频拆解报告并缓存。
#[tauri::command]
pub async fn video_history_parse(
    app: tauri::AppHandle,
    path: String,
    channel: Channel<crate::video_tool::VideoEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "视频拆解报告",
            "",
            Some(serde_json::json!({ "command": "video_history_parse", "path": path_for_retry })),
        );
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::parse_local_history(&app2, &path, Some(&channel))
        });
        match &res {
            Ok(_) => {
                crate::tasks::finish(&app2, &task.id, "视频拆解报告已生成");
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
            }
        }
        res
    })
    .await
    .map_err(|e| format!("生成视频拆解报告异常: {}", e))?
}

/// 导出历史缩略图：视频首帧 / 图片画面，返回 data:image/jpeg;base64。
#[tauri::command]
pub async fn video_thumbnail(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::history_thumbnail(&path))
        .await
        .map_err(|e| format!("截取视频首帧异常: {}", e))?
}

/// 工具库 · Blender：检测本机 Blender / Claude / 输出目录。
#[tauri::command]
pub async fn blender_tool_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::blender_tool::state(&app2))
        .await
        .map_err(|e| format!("读取 Blender 工具状态异常: {}", e))
}

/// 工具库 · Blender：扫描默认输出目录下的渲染作品。
#[tauri::command]
pub async fn blender_history() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::blender_tool::history)
        .await
        .map_err(|e| format!("读取 3D 作品历史异常: {}", e))
}

/// 工具库 · Blender：Claude 写 bpy 脚本 → Blender 建模 → Cycles 渲染 → 保存作品。
#[tauri::command]
pub async fn blender_generate(
    app: tauri::AppHandle,
    prompt: String,
    aspect: String,
    quality: String,
    mode: String,
    seconds: Option<f32>,
    fps: Option<u32>,
    device: Option<String>,
    rig: Option<bool>,
    style: Option<String>,
    direct: Option<bool>,
    channel: Channel<crate::blender_tool::BlenderEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    let seconds = seconds.unwrap_or(2.0);
    let fps = fps.unwrap_or(12);
    let device = device.unwrap_or_else(|| "auto".to_string());
    let rig = rig.unwrap_or(false);
    let style = style.unwrap_or_else(|| "standard".to_string());
    let direct = direct.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let retry_args = serde_json::json!({
            "command": "blender_generate",
            "args": {
                "prompt": prompt.clone(),
                "aspect": aspect.clone(),
                "quality": quality.clone(),
                "mode": mode.clone(),
                "seconds": seconds,
                "fps": fps,
                "device": device.clone(),
                "rig": rig,
                "style": style.clone(),
                "direct": direct,
            }
        });
        let task = crate::tasks::begin(&app2, "blender", "Blender 3D 渲染", "", Some(retry_args));
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::blender_tool::generate(
                &app2, &prompt, &aspect, &quality, &mode, seconds, fps, &device, rig, &style, direct, &channel,
            )
        });
        match &res {
            Ok(w) => {
                crate::tasks::finish(&app2, &task.id, &format!("3D 作品已生成：{}", w.title));
                Ok(serde_json::to_value(w).unwrap_or_default())
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
                Err(e.clone())
            }
        }
    })
    .await
    .map_err(|e| format!("Blender 生成任务异常: {}", e))?
}

/// 工具库 · Blender：作品缩略图（data:image/jpeg;base64）。
#[tauri::command]
pub async fn blender_thumbnail(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blender_tool::history_thumbnail(&path))
        .await
        .map_err(|e| format!("读取 3D 作品缩略图异常: {}", e))?
}

/// 工具库 · Blender：查看作品大图（data:image/jpeg;base64）。
#[tauri::command]
pub async fn blender_preview(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blender_tool::preview(&path))
        .await
        .map_err(|e| format!("读取 3D 作品预览异常: {}", e))?
}

/// 工具库 · Blender：本次生成过程中的临时产物列表。
#[tauri::command]
pub async fn blender_live_artifacts(dir: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blender_tool::live_artifacts(&dir))
        .await
        .map_err(|e| format!("读取 Blender 生成产物异常: {}", e))?
}

/// 工具库 · Blender：读取本次生成临时目录里的图片（帧预览）。
#[tauri::command]
pub async fn blender_live_image(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blender_tool::live_image(&path))
        .await
        .map_err(|e| format!("读取 Blender 产物图片异常: {}", e))?
}

/// 工具库 · Sculta 3D 工坊：检测 Claude / Sculta / BoneDry / Jolteon / Rust 与输出目录。
#[tauri::command]
pub async fn sculta_tool_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::sculta_tool::state(&app2))
        .await
        .map_err(|e| format!("读取 Sculta 工具状态异常: {}", e))
}

/// 工具库 · Sculta 3D 工坊：一键安装缺失的 Sculta / BoneDry / Jolteon，过程逐行推给前端。
#[tauri::command]
pub async fn sculta_install_engines(
    app: tauri::AppHandle,
    channel: Channel<StreamEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let emit = |msg: String| {
            let _ = channel.send(StreamEvent::Notice { message: msg });
        };
        crate::sculta_tool::install_all(&app2, &emit)
    })
    .await
    .map_err(|e| format!("安装 3D 引擎环境异常: {}", e))
}

/// 工具库 · Sculta 3D 工坊：扫描默认输出目录下的作品。
#[tauri::command]
pub async fn sculta_history() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::sculta_tool::history)
        .await
        .map_err(|e| format!("读取 Sculta 作品历史异常: {}", e))
}

/// 工具库 · Sculta 3D 工坊：Claude 写 Sculta-Pipe 脚本 → 建模 → 可选 BoneDry 绑骨动画与 Jolteon 渲染。
#[tauri::command]
pub async fn sculta_generate(
    app: tauri::AppHandle,
    prompt: String,
    animate: bool,
    render: bool,
    render_mode: String,
    resolution: u32,
    style: Option<String>,
    channel: Channel<StreamEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    let style = style.unwrap_or_else(|| "standard".to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let retry_args = serde_json::json!({
            "command": "sculta_generate",
            "args": {
                "prompt": prompt.clone(),
                "animate": animate,
                "render": render,
                "renderMode": render_mode.clone(),
                "resolution": resolution,
                "style": style.clone(),
            }
        });
        let task = crate::tasks::begin(&app2, "sculta", "Sculta 3D 工坊", "", Some(retry_args));
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::sculta_tool::generate(&app2, &prompt, animate, render, &render_mode, resolution, &style, &channel)
        });
        match &res {
            Ok(w) => {
                crate::tasks::finish(&app2, &task.id, &format!("3D 作品已生成：{}", w.title));
                Ok(serde_json::to_value(w).unwrap_or_default())
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
                Err(e.clone())
            }
        }
    })
    .await
    .map_err(|e| format!("Sculta 生成任务异常: {}", e))?
}

/// 工具库 · Sculta 3D 工坊：读取作品图片 / SVG 预览（data URL）。
#[tauri::command]
pub async fn sculta_preview(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::sculta_tool::preview(&path))
        .await
        .map_err(|e| format!("读取 Sculta 预览异常: {}", e))?
}

/// 工具库 · 技能 / 工具嗅探：检测 Claude CLI / Node npx / 输出目录。
#[tauri::command]
pub async fn radar_tool_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::radar_tool::state(&app2))
        .await
        .map_err(|e| format!("读取技能雷达状态异常: {}", e))
}

/// 工具库 · 技能 / 工具嗅探：Claude + find-skills 搜索技能并生成技术雷达报告。
#[tauri::command]
pub async fn radar_search(
    app: tauri::AppHandle,
    query: String,
    channel: Channel<StreamEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let task = crate::tasks::begin(
            &app2,
            "radar",
            "技能 / 工具嗅探",
            "",
            Some(serde_json::json!({ "command": "radar_search", "query": query.clone() })),
        );
        let res = crate::tasks::with_current_task(&task.id, || crate::radar_tool::search(&app2, &query, &channel));
        match &res {
            Ok(w) => {
                crate::tasks::finish(&app2, &task.id, &format!("雷达报告已生成：{}", w.title));
                Ok(serde_json::to_value(w).unwrap_or_default())
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
                Err(e.clone())
            }
        }
    })
    .await
    .map_err(|e| format!("技能嗅探任务异常: {}", e))?
}

/// 工具库 · 技能 / 工具嗅探：扫描历史雷达报告。
#[tauri::command]
pub async fn radar_history() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::radar_tool::history)
        .await
        .map_err(|e| format!("读取雷达历史异常: {}", e))
}

/// 工具库 · 技能 / 工具嗅探：读取某份报告 Markdown。
#[tauri::command]
pub async fn radar_report(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::radar_tool::report(&path))
        .await
        .map_err(|e| format!("读取雷达报告异常: {}", e))?
}

// ---------- 项目级 Claude Code Hooks 配方（只读写当前项目，不安装技能、不上传） ----------

#[tauri::command]
pub fn hook_recipes_recommend(
    app: tauri::AppHandle,
    project: String,
    tags: Option<Vec<String>>,
) -> Result<Vec<crate::hook_recipes::HookRecipe>, String> {
    let dir = project_dir(&app, &project)?;
    Ok(crate::hook_recipes::recommend(&dir, tags.as_deref().unwrap_or(&[])))
}

#[tauri::command]
pub fn hook_recipes_preview(
    app: tauri::AppHandle,
    project: String,
    recipe_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    let dir = project_dir(&app, &project)?;
    let all = crate::hook_recipes::builtin_recipes();
    let picked: Vec<_> = all.into_iter().filter(|r| recipe_ids.contains(&r.id)).collect();
    if picked.is_empty() {
        return Err("请先选中至少一条配方，再预览将要写入的内容".into());
    }
    let (after, diff) = crate::hook_recipes::preview(&dir, &picked)?;
    Ok(serde_json::json!({ "after": after, "diff": diff, "path": ".claude/settings.json" }))
}

#[tauri::command]
pub fn hook_recipes_apply(
    app: tauri::AppHandle,
    project: String,
    recipe_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    let dir = project_dir(&app, &project)?;
    let all = crate::hook_recipes::builtin_recipes();
    let picked: Vec<_> = all.into_iter().filter(|r| recipe_ids.contains(&r.id)).collect();
    if picked.is_empty() {
        return Err("请先选中至少一条配方，再写入项目配置".into());
    }
    let backup = crate::hook_recipes::apply(&dir, &picked)?;
    Ok(serde_json::json!({
        "ok": true,
        "backup": backup,
        "message": if backup.is_empty() {
            "配方已写入项目 .claude/settings.json（已是最新，未重复写入）".to_string()
        } else {
            format!("配方已写入项目 .claude/settings.json，原配置已备份到 {}", backup)
        }
    }))
}

#[tauri::command]
pub fn hook_recipes_rollback(
    app: tauri::AppHandle,
    project: String,
    backup: String,
) -> Result<String, String> {
    let dir = project_dir(&app, &project)?;
    crate::hook_recipes::rollback(&dir, &backup)?;
    Ok("已从本机备份恢复 .claude/settings.json".into())
}

// ---------- 自升级重启状态机（原子锁 + 心跳 + TTL，仅本机） ----------

#[tauri::command]
pub fn upgrade_status(app: tauri::AppHandle) -> crate::upgrade_lock::UpgradeStatus {
    crate::upgrade_lock::status(&app)
}

#[tauri::command]
pub fn upgrade_cancel(app: tauri::AppHandle) -> Result<crate::upgrade_lock::UpgradeStatus, String> {
    crate::upgrade_lock::cancel(&app)
}

#[tauri::command]
pub fn upgrade_queue_restart(app: tauri::AppHandle) -> Result<crate::upgrade_lock::UpgradeStatus, String> {
    crate::upgrade_lock::queue_restart(&app)
}

#[tauri::command]
pub fn upgrade_force_restart(app: tauri::AppHandle) -> Result<crate::upgrade_lock::UpgradeStatus, String> {
    crate::upgrade_lock::force_restart(&app)
}

// ---------- 自升级（仅本机）与本地洞察（bug 收集 / 优秀轮子沉淀，默认开启，不上传 GitHub） ----------

#[tauri::command]
pub fn self_upgrade_state(app: tauri::AppHandle) -> crate::self_upgrade::SelfUpgradeState {
    crate::self_upgrade::snapshot(&app)
}

#[tauri::command]
pub async fn self_upgrade_set_enabled(
    app: tauri::AppHandle,
    enabled: bool,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::set_enabled(&app2, enabled))
        .await
        .map_err(|e| format!("切换自升级开关异常: {}", e))?
}

#[tauri::command]
pub async fn self_upgrade_sniff_now(
    app: tauri::AppHandle,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::sniff_now(&app2))
        .await
        .map_err(|e| format!("立即嗅探异常: {}", e))?
}

#[tauri::command]
pub async fn self_upgrade_confirm(
    app: tauri::AppHandle,
    selected_ids: Vec<String>,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::confirm(&app2, &selected_ids))
        .await
        .map_err(|e| format!("确认自我迭代异常: {}", e))?
}

#[tauri::command]
pub async fn self_upgrade_dismiss(
    app: tauri::AppHandle,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::dismiss(&app2))
        .await
        .map_err(|e| format!("跳过自升级候选异常: {}", e))?
}

#[tauri::command]
pub async fn self_upgrade_install_update(
    app: tauri::AppHandle,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::install_update(&app2))
        .await
        .map_err(|e| format!("启动本地版本更新异常: {}", e))?
}

/// 自升级：列出本机所有嗅探 / 迭代详细日志（只在本机应用数据目录，不进版本包）。
#[tauri::command]
pub async fn self_upgrade_logs(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::list_logs(&app2))
        .await
        .map_err(|e| format!("读取嗅探日志列表异常: {}", e))
}

/// 自升级：读取某条日志的完整过程（思考、工具调用、发现、选择、改进、构建等）。
#[tauri::command]
pub async fn self_upgrade_log_read(
    app: tauri::AppHandle,
    id: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::read_log(&app2, &id))
        .await
        .map_err(|e| format!("读取嗅探日志详情异常: {}", e))?
}

/// 自升级：读取持久化更新待办清单（功能 / 工具 / bug 修复 / 优化分类，含待办 / 进行中 / 已办 / 失败）。
#[tauri::command]
pub fn self_upgrade_todos(app: tauri::AppHandle) -> serde_json::Value {
    crate::self_upgrade::todos_state(&app)
}

#[tauri::command]
pub fn self_upgrade_todo_toggle(
    app: tauri::AppHandle,
    id: String,
    selected: bool,
) -> Result<serde_json::Value, String> {
    crate::self_upgrade::todo_toggle(&app, &id, selected)
}

#[tauri::command]
pub async fn self_upgrade_todo_start(
    app: tauri::AppHandle,
    ids: Vec<String>,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::todo_start(&app2, &ids))
        .await
        .map_err(|e| format!("开始待办迭代异常: {}", e))?
}

#[tauri::command]
pub async fn self_upgrade_todo_retry(
    app: tauri::AppHandle,
    id: String,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::todo_retry(&app2, &id))
        .await
        .map_err(|e| format!("重新推进待办异常: {}", e))?
}

#[tauri::command]
pub async fn self_upgrade_retry_log(
    app: tauri::AppHandle,
    id: String,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::retry_log(&app2, &id))
        .await
        .map_err(|e| format!("重新推进日志异常: {}", e))?
}

#[tauri::command]
pub fn local_insights_state(app: tauri::AppHandle) -> serde_json::Value {
    crate::self_upgrade::local_insights_state(&app)
}

#[tauri::command]
pub fn local_insights_set(
    app: tauri::AppHandle,
    bug_collect: Option<bool>,
    wheel_collect: Option<bool>,
) -> Result<serde_json::Value, String> {
    crate::self_upgrade::set_local_insights(&app, bug_collect, wheel_collect)
}

/// 前端 / 后端把本地遇到的 bug 记进本机文件（默认开启，仅本机，绝不上传 GitHub）。
#[tauri::command]
pub fn local_record_bug(
    app: tauri::AppHandle,
    kind: String,
    message: String,
    context: Option<String>,
) -> Result<(), String> {
    crate::self_upgrade::record_bug(&app, &kind, &message, context.as_deref().unwrap_or(""))
}

/// 工具库 · UP 主作品解析：打开 douyin-ingest 的扫码登录窗口（二维码由抖音页面展示）。
#[tauri::command]
pub async fn creator_douyin_login(profile_url: Option<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::creator_tool::open_login_window(profile_url.as_deref())
    })
    .await
    .map_err(|e| format!("打开抖音扫码登录异常: {}", e))?
}

/// 工具库 · UP 主作品解析：一键安装 douyin-ingest 环境（pip 安装 + setup 初始化）。
/// 安装过程逐行通过 channel 推给前端，返回安装后的登录状态。
#[tauri::command]
pub async fn creator_douyin_install(
    channel: Channel<StreamEvent>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let emit = |msg: String| {
            let _ = channel.send(StreamEvent::Notice { message: msg });
        };
        crate::creator_tool::install_cli(&emit)
    })
    .await
    .map_err(|e| format!("安装 douyin-ingest 异常: {}", e))?
}

/// 工具库 · UP 主作品解析：检测 Claude / 视频解析引擎 / 输出目录。
#[tauri::command]
pub async fn creator_tool_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::creator_tool::state(&app2))
        .await
        .map_err(|e| format!("读取 UP 主解析工具状态异常: {}", e))
}

#[tauri::command]
pub async fn creator_history() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::creator_tool::history)
        .await
        .map_err(|e| format!("读取创作者报告历史异常: {}", e))
}

#[tauri::command]
pub async fn creator_analyze(
    app: tauri::AppHandle,
    inputs: Vec<String>,
    channel: Channel<crate::creator_tool::CreatorEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let inputs_for_retry = inputs.clone();
        let task = crate::tasks::begin(
            &app2,
            "creator",
            "UP 主作品解析",
            "",
            Some(serde_json::json!({ "command": "creator_analyze", "inputs": inputs_for_retry })),
        );
        let res = crate::tasks::with_current_task(&task.id, || crate::creator_tool::analyze(&app2, inputs, &channel));
        match &res {
            Ok(r) => {
                crate::tasks::finish(&app2, &task.id, &format!("创作者画像已生成：{}", r.label));
                Ok(serde_json::to_value(r).unwrap_or_default())
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
                Err(e.clone())
            }
        }
    })
    .await
    .map_err(|e| format!("UP 主作品解析异常: {}", e))?
}

#[tauri::command]
pub async fn creator_report(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::creator_tool::report(&path))
        .await
        .map_err(|e| format!("读取创作者报告异常: {}", e))?
}

// ---------- 对话验收闭环：本地构建 / 测试 / lint 检查 ----------

/// 运行本地验收（全程离线）：识别项目类型并执行可用的 lint / typecheck / build / test。
/// `acceptance_progress` 用于 UI 显示逐项进度；结果落盘后可在本机面板逐项查看 / 重跑。
#[tauri::command]
pub async fn run_verification(
    app: tauri::AppHandle,
    project: String,
    timeout_secs: Option<u64>,
    only_ids: Option<Vec<String>>,
    channel: Option<String>,
) -> Result<crate::verification::VerificationReport, String> {
    let app2 = app.clone();
    let only_for_progress = only_ids.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let timeout = timeout_secs.or_else(|| {
            let c = config::load(&app2);
            c.verify_timeout_secs
        });
        let report = crate::verification::run_selected(&dir, timeout, only_ids.as_deref());
        use tauri::Emitter;
        let _ = app2.emit("acceptance:result", &report);
        let _ = app2.emit("acceptance:progress", serde_json::json!({
            "project": project,
            "onlyIds": only_for_progress,
            "done": true,
            "passed": report.passed,
            "failed": report.failed,
        }));
        let _ = crate::verification::save_report(&dir, &report);
        // 失败自动保存快照；通过自动清除旧错误
        let chan = channel.as_deref().unwrap_or("chat");
        let _ = crate::verification::record_verification_outcome(&dir, &report, chan);
        let logger = app2.state::<crate::logger::Logger>();
        if report.ok {
            logger.log_for(
                &dir,
                "INFO",
                "verify",
                &format!("对话验收通过：{}（{} ms）", report.summary, report.duration_ms),
            );
        } else {
            logger.log_for(
                &dir,
                "WARN",
                "verify",
                &format!("对话验收未通过：{}", report.summary),
            );
        }
        Ok(report)
    })
    .await
    .map_err(|e| format!("本地验收异常: {}", e))?
}

/// 单项详情：命令、退出码、stderr 尾部、相关文件与修复建议；给验收面板点击展开。
#[tauri::command]
pub fn acceptance_check_detail(
    check: crate::verification::VerifyCheck,
) -> crate::verification::AcceptanceDetail {
    crate::verification::acceptance_detail(&check)
}

/// 最近一次验收报告（只从项目 `.forge/verify/verification.json` 读取，不存在返回 null）。
#[tauri::command]
pub async fn acceptance_last_report(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::verification::VerificationReport>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let text = match std::fs::read_to_string(dir.join(".forge/verify/verification.json")) {
            Ok(t) => t,
            Err(_) => return Ok(None),
        };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("读取本地验收报告失败：{}（可重新运行验收覆盖该文件）", e))
    })
    .await
    .map_err(|e| format!("读取验收报告异常: {}", e))?
}

/// 本地验收门禁：返回阻止收尾的中文说明（没有失败项返回 null）。
#[tauri::command]
pub fn acceptance_gate(
    report: crate::verification::VerificationReport,
) -> Option<String> {
    crate::verification::gate_message(&report)
}

/// 最近一次验收失败快照（没有则返回 null）。
#[tauri::command]
pub async fn verify_failure_snapshot(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::verification::FailureSnapshot>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::verification::read_failure_snapshot(&dir))
    })
    .await
    .map_err(|e| format!("读取验收失败快照异常: {}", e))?
}

/// 显式保存一份验收失败快照（例如前端捕获的 ui-error 项）。
#[tauri::command]
pub async fn verify_save_failure_snapshot(
    app: tauri::AppHandle,
    project: String,
    snapshot: crate::verification::FailureSnapshot,
) -> Result<crate::verification::FailureSnapshot, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::verification::save_failure_snapshot(&dir, snapshot)
    })
    .await
    .map_err(|e| format!("保存验收失败快照异常: {}", e))?
}

/// 给最近一次失败快照补写 DOM 关键片段、截图与 ui-error 提示。
#[tauri::command]
pub async fn verify_attach_failure_context(
    app: tauri::AppHandle,
    project: String,
    dom_snippet: Option<String>,
    screenshot_data_url: Option<String>,
    ui_error: Option<String>,
) -> Result<Option<crate::verification::FailureSnapshot>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::verification::attach_failure_context(
            &dir,
            dom_snippet.as_deref(),
            screenshot_data_url.as_deref(),
            ui_error.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("保存验收失败上下文异常: {}", e))?
}

/// 清除验收失败快照（只删 `.forge/verify/failures/` 下的应用产物）。
#[tauri::command]
pub async fn verify_clear_failure_snapshot(
    app: tauri::AppHandle,
    project: String,
) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::verification::clear_failure_snapshot(&dir)
    })
    .await
    .map_err(|e| format!("清除验收失败快照异常: {}", e))?
}

// ---------- UI 审查辅助 ----------

/// 把 UI 审查问题整理成回填给对话 / 原型修改的提示词。
#[tauri::command]
pub fn ui_audit_fix_prompt(
    issues: Vec<crate::ui_audit::AuditIssue>,
    page_label: Option<String>,
) -> Result<String, String> {
    if issues.is_empty() {
        return Err("当前没有需要修复的 UI 审查问题".to_string());
    }
    Ok(crate::ui_audit::fix_prompt(
        &issues,
        page_label.as_deref().unwrap_or(""),
    ))
}

// ---------- 对话上下文预算与项目速览卡 ----------

#[tauri::command]
pub async fn estimate_context(
    messages: Vec<crate::context::ContextMessage>,
    budget: Option<u32>,
    summary: Option<String>,
) -> Result<crate::context::ContextEstimate, String> {
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::context::estimate_context(
            &messages,
            budget,
            summary.as_deref(),
        ))
    })
    .await
    .map_err(|e| format!("估算上下文异常: {}", e))?
}

#[tauri::command]
pub async fn generate_context_summary(
    app: tauri::AppHandle,
    project: String,
    messages: Vec<crate::context::ContextMessage>,
    keep_recent: Option<usize>,
) -> Result<crate::context::SummaryResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let keep = keep_recent.unwrap_or(crate::context::DEFAULT_KEEP_RECENT).min(40);
        let res = crate::context::summarize_conversation(&messages, keep, Some(&dir));
        let logger = app2.state::<crate::logger::Logger>();
        logger.log_for(
            &dir,
            "INFO",
            "context",
            &format!(
                "压缩对话上下文：压缩 {} 条，保留 {} 条，估算 {} → {} tokens",
                res.dropped_count, res.kept_count, res.tokens_before, res.tokens_after
            ),
        );
        Ok(res)
    })
    .await
    .map_err(|e| format!("生成上下文摘要异常: {}", e))?
}

#[tauri::command]
pub async fn context_summary_read(
    app: tauri::AppHandle,
    project: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let md = crate::context::read_summary(&dir);
        let path = crate::context::summary_path(&dir)?
            .to_string_lossy()
            .to_string();
        Ok(serde_json::json!({
            "exists": md.is_some(),
            "markdown": md.unwrap_or_default(),
            "path": path,
        }))
    })
    .await
    .map_err(|e| format!("读取上下文摘要异常: {}", e))?
}

#[tauri::command]
pub async fn context_summary_save(
    app: tauri::AppHandle,
    project: String,
    markdown: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let text = markdown.trim();
        let path = if text.is_empty() {
            crate::context::clear_summary(&dir)?;
            crate::context::summary_path(&dir)?
                .to_string_lossy()
                .to_string()
        } else {
            crate::context::save_summary(&dir, &markdown)?
        };
        Ok(serde_json::json!({
            "exists": !text.is_empty(),
            "markdown": markdown,
            "path": path,
        }))
    })
    .await
    .map_err(|e| format!("保存上下文摘要异常: {}", e))?
}

#[tauri::command]
pub async fn context_summary_clear(
    app: tauri::AppHandle,
    project: String,
) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::context::clear_summary(&dir)
    })
    .await
    .map_err(|e| format!("清除上下文摘要异常: {}", e))?
}

/// 只读扫描项目文件，生成 / 刷新项目速览卡（技术栈、入口、命令、目录地图）。
#[tauri::command]
pub async fn generate_project_brief(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::context::ProjectBrief, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::context::generate_project_brief(&dir)
    })
    .await
    .map_err(|e| format!("生成项目速览卡异常: {}", e))?
}

#[tauri::command]
pub async fn project_brief_read(
    app: tauri::AppHandle,
    project: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::context::read_brief(&dir)
    })
    .await
    .map_err(|e| format!("读取项目速览卡异常: {}", e))?
}

#[tauri::command]
pub async fn project_brief_save(
    app: tauri::AppHandle,
    project: String,
    markdown: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::context::save_brief(&dir, &markdown)
    })
    .await
    .map_err(|e| format!("保存项目速览卡异常: {}", e))?
}

#[tauri::command]
pub async fn project_brief_clear(
    app: tauri::AppHandle,
    project: String,
) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::context::clear_brief(&dir)
    })
    .await
    .map_err(|e| format!("清除项目速览卡异常: {}", e))?
}

// ---------- 工具任务中心 ----------

#[tauri::command]
pub fn task_list(limit: Option<usize>) -> Vec<crate::tasks::TaskRecord> {
    crate::tasks::list(limit)
}

#[tauri::command]
pub fn task_cancel(
    app: tauri::AppHandle,
    id: String,
) -> Result<crate::tasks::TaskRecord, String> {
    crate::tasks::cancel(&app, &id)
}

#[tauri::command]
pub fn task_progress(
    app: tauri::AppHandle,
    id: String,
    stage: Option<String>,
    percent: Option<u32>,
) -> Option<crate::tasks::TaskRecord> {
    crate::tasks::progress(&app, &id, stage, percent)
}

#[tauri::command]
pub fn task_diagnostic(id: String) -> Result<String, String> {
    crate::tasks::get(&id)
        .map(|t| t.diagnostics_text())
        .ok_or_else(|| format!("找不到任务：{}（可能已从历史中清理）", id))
}

#[tauri::command]
pub fn task_clear_history() -> usize {
    crate::tasks::clear_history()
}

/// 重新启动已结束的任务后，把旧的失败 / 取消记录从任务历史移出（已移入待办执行）。
#[tauri::command]
pub fn task_remove(id: String) -> bool {
    crate::tasks::remove_finished(&id)
}

// ---------- 设计规范预设与反模板化检查 ----------

fn presets_config_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_config_dir()
        .map_err(|e| format!("无法获取应用配置目录: {}", e))
}

#[tauri::command]
pub fn design_presets_list(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let dir = presets_config_dir(&app)?;
    Ok(crate::design_presets::list_all(&dir))
}

#[tauri::command]
pub fn design_presets_save_custom(
    app: tauri::AppHandle,
    preset: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let dir = presets_config_dir(&app)?;
    crate::design_presets::save_custom(&dir, preset)?;
    Ok(crate::design_presets::list_all(&dir))
}

#[tauri::command]
pub fn design_presets_delete_custom(
    app: tauri::AppHandle,
    id: String,
) -> Result<serde_json::Value, String> {
    let dir = presets_config_dir(&app)?;
    crate::design_presets::delete_custom(&dir, &id)?;
    Ok(crate::design_presets::list_all(&dir))
}

#[tauri::command]
pub fn design_preset_prompt(
    preset_id: String,
    custom_note: Option<String>,
) -> Result<String, String> {
    crate::design_presets::preset_prompt(&preset_id, custom_note.as_deref())
}

#[tauri::command]
pub fn check_design_presets(
    html: String,
    css: Option<String>,
    preset_id: Option<String>,
) -> Result<crate::design_presets::DesignCheckReport, String> {
    Ok(crate::design_presets::check_design(
        &html,
        css.as_deref(),
        preset_id.as_deref(),
    ))
}

// ---------- 设计稿复刻自检评分与反模板化门禁 ----------

#[tauri::command]
pub fn run_design_review(
    html: String,
    css: Option<String>,
    preset_id: Option<String>,
) -> Result<crate::design_review::ReviewReport, String> {
    if html.trim().is_empty() {
        return Err("当前页面还没有可自检的 HTML 内容，请先生成或打开预览后再试。".to_string());
    }
    Ok(crate::design_review::run_review(
        &html,
        css.as_deref(),
        preset_id.as_deref(),
    ))
}

/// 双轨评分与改进清单：结构还原（排版/间距/响应式/Token）+ 视觉规范（对比度/可访问性/反模板化）。
#[tauri::command]
pub fn design_review_tracks(
    report: crate::design_review::ReviewReport,
) -> serde_json::Value {
    let tracks = crate::design_review::dual_track(&report);
    serde_json::json!({
        "structureScore": tracks.structure_score,
        "visualScore": tracks.visual_score,
        "structure": tracks.structure,
        "visual": tracks.visual,
        "improvements": crate::design_review::improvement_list(&report),
    })
}

/// 在产物文件上跑验收审查：原型读 prototype/index.html，UI 读选中页设计稿。
/// 只读取项目内应用产物，全程离线；文件 I/O 与静态扫描都在 spawn_blocking 里。
#[tauri::command]
pub async fn inspect_design_review(
    app: tauri::AppHandle,
    project: String,
    scope: String,
    page_index: Option<usize>,
) -> Result<crate::design_review::ReviewReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let (html, rel) = if scope == "ui" {
            let idx = page_index.ok_or_else(|| "请先在设计稿画廊里选中一页再做验收审查。".to_string())?;
            let pages = crate::ui_design::pages(&dir);
            let page = pages.get(idx).ok_or_else(|| "这一页的设计稿清单不存在，请重新分析后再审查。".to_string())?;
            let html = crate::ui_design::read_design(&dir, idx)?;
            (html, crate::ui_design::design_rel(&page.name))
        } else {
            (crate::prototype::read_html(&dir)?, "prototype/index.html".to_string())
        };
        let preset = config::load(&app2).design_preset.clone();
        let report = crate::design_review::run_review(&html, None, preset.as_deref());
        Ok(crate::design_review::with_source(report, &rel))
    })
    .await
    .map_err(|e| format!("验收审查异常: {}", e))?
}

/// 保存审查报告到项目 .forge/design-review/，并同时返回与上次报告的对比。
#[tauri::command]
pub async fn save_design_review(
    app: tauri::AppHandle,
    project: String,
    report: crate::design_review::ReviewReport,
) -> Result<crate::design_review::ReviewComparison, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        // 必须先对比再覆盖 latest.json，否则「与上次对比」永远比的是自己
        let comparison = crate::design_review::compare_with_last(&dir, &report);
        crate::design_review::save_report(&dir, &report)?;
        Ok(comparison)
    })
    .await
    .map_err(|e| format!("保存审查报告异常: {}", e))?
}

/// 读取最近一次保存的审查报告（切回页面时可直接看上次结果）。
#[tauri::command]
pub async fn load_design_review(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::design_review::ReviewReport>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::design_review::load_last_report(&dir))
    })
    .await
    .map_err(|e| format!("读取审查报告异常: {}", e))?
}

/// 把审查问题整理成回填给 Claude 的修复提示词。
#[tauri::command]
pub fn design_review_fix_prompt(
    report: crate::design_review::ReviewReport,
    page_label: Option<String>,
    scope: Option<String>,
) -> Result<String, String> {
    crate::design_review::fix_prompt(
        &report,
        page_label.as_deref().unwrap_or(""),
        scope.as_deref().unwrap_or("proto"),
    )
}

/// 单项重检：只重跑指定分类，便于前端展示「修复前 → 修复后」分数。
#[tauri::command]
pub fn recheck_design_review_category(
    html: String,
    css: Option<String>,
    category: String,
    preset_id: Option<String>,
) -> Result<crate::design_review::ScoreItem, String> {
    if html.trim().is_empty() {
        return Err("当前页面还没有可自检的 HTML 内容，请先生成或打开预览后再试。".to_string());
    }
    crate::design_review::recheck_category(
        &html,
        css.as_deref(),
        &category,
        preset_id.as_deref(),
    )
}

// ---------- 统一任务事件通道 ----------

#[tauri::command]
pub fn task_events(limit: Option<usize>) -> Vec<crate::tasks::TaskEvent> {
    crate::tasks::events(limit)
}

// ---------- 短视频字幕时间轴与静音粗剪 ----------

#[tauri::command]
pub async fn video_subtitle_generate(
    app: tauri::AppHandle,
    path: String,
    duration_ms: Option<u64>,
    title: Option<String>,
) -> Result<crate::video_tool::SubtitleTimeline, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "生成字幕时间轴",
            "",
            Some(serde_json::json!({ "command": "video_subtitle_generate", "path": path_for_retry, "durationMs": duration_ms, "title": title })),
        );
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::generate_timeline(&path, duration_ms, title.as_deref())
        });
        match &res {
            Ok(t) => {
                crate::tasks::finish(&app2, &task.id, &format!("字幕时间轴已生成（{} 条）", t.subtitles.len()));
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
            }
        }
        res
    })
    .await
    .map_err(|e| format!("生成字幕时间轴异常: {}", e))?
}

#[tauri::command]
pub async fn video_subtitle_save(
    path: String,
    subtitles: Vec<crate::video_tool::SubtitleCue>,
) -> Result<crate::video_tool::SubtitleTimeline, String> {
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::save_timeline(&path, subtitles))
        .await
        .map_err(|e| format!("保存字幕时间轴异常: {}", e))?
}

#[tauri::command]
pub async fn video_detect_silence(
    app: tauri::AppHandle,
    path: String,
    noise_db: Option<f64>,
    min_silence_ms: Option<u64>,
) -> Result<crate::video_tool::SilenceReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "静音检测",
            "",
            Some(serde_json::json!({ "command": "video_detect_silence", "path": path_for_retry, "noiseDb": noise_db, "minSilenceMs": min_silence_ms })),
        );
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::detect_silence(&path, noise_db, min_silence_ms)
        });
        match &res {
            Ok(r) => {
                crate::tasks::finish(&app2, &task.id, &format!("发现 {} 段可裁剪静音", r.cut_segments.len()));
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
            }
        }
        res
    })
    .await
    .map_err(|e| format!("静音检测异常: {}", e))?
}

/// 计算保留 / 裁剪后的时间轴与字幕偏移（纯本地计算，不读写文件）。
#[tauri::command]
pub fn video_timeline_preview(
    duration_ms: u64,
    cuts: Vec<crate::video_tool::TimeRange>,
    subtitles: Vec<crate::video_tool::SubtitleCue>,
) -> crate::video_tool::CutPreview {
    crate::video_tool::timeline_preview(duration_ms, &cuts, &subtitles)
}

/// 按所选裁剪片段与字幕执行本地粗剪导出（ffmpeg + 本地 SRT / JSON，不调用云端）。
#[tauri::command]
pub async fn video_cut_export(
    app: tauri::AppHandle,
    path: String,
    cuts: Vec<crate::video_tool::TimeRange>,
    subtitles: Vec<crate::video_tool::SubtitleCue>,
    burn_subtitles: Option<bool>,
) -> Result<crate::video_tool::CutExportResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let cuts_for_retry = cuts.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "短视频粗剪导出",
            "",
            Some(serde_json::json!({
                "command": "video_cut_export",
                "path": path_for_retry,
                "cuts": cuts_for_retry,
                "subtitles": subtitles,
                "burnSubtitles": burn_subtitles,
            })),
        );
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::cut_export(&app2, &path, cuts, subtitles, burn_subtitles.unwrap_or(false))
        });
        match &res {
            Ok(r) => {
                crate::tasks::finish(
                    &app2,
                    &task.id,
                    &format!("粗剪导出完成：保留 {:.1}s", r.kept_ms as f64 / 1000.0),
                );
            }
            Err(e) => {
                crate::tasks::fail(&app2, &task.id, e);
            }
        }
        res
    })
    .await
    .map_err(|e| format!("短视频粗剪导出异常: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::{GenerateOptions, ProjectMeta};
    use crate::config::Config;

    fn tmp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("forge-cmd-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_project(root: &std::path::Path, name: &str) -> std::path::PathBuf {
        let opts = GenerateOptions {
            name: name.into(),
            dir: root.to_string_lossy().to_string(),
            kind: "pc".into(),
            frontend: "react".into(),
            backend: "none".into(),
            ui: "tailwind".into(),
            database: String::new(),
            description: String::new(),
            brief: String::new(),
            arch: None,
            pages: vec![],
            orientation: String::new(),
            tapd_workspace_id: String::new(),
            tapd_workspace_name: String::new(),
        };
        let meta: ProjectMeta = generator::generate(&opts, "").unwrap();
        std::path::PathBuf::from(meta.path)
    }

    #[test]
    fn old_output_root_projects_are_migrated_into_registry() {
        let root = tmp();
        let dir = make_project(&root, "老项目");
        // 注册表存的是 canonicalize 后的路径（macOS 上 /var 是 /private/var 的软链）
        let canon = std::fs::canonicalize(&dir).unwrap();
        let mut c = Config {
            output_root: Some(root.to_string_lossy().to_string()),
            // 老配置里 activeProject 存的是项目名而不是路径
            active_project: Some("老项目".into()),
            ..Default::default()
        };
        assert!(migrate_config(&mut c), "有老项目就要报告改动");
        assert_eq!(c.projects.len(), 1);
        assert_eq!(c.projects[0], canon.to_string_lossy());
        assert_eq!(c.active_project.as_deref(), Some(canon.to_string_lossy().as_ref()), "名字要换成绝对路径");
        // 幂等：再跑一次不该再改
        assert!(!migrate_config(&mut c));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missing_project_dirs_are_pruned() {
        let root = tmp();
        let dir = make_project(&root, "在的");
        let mut c = Config {
            projects: vec![dir.to_string_lossy().to_string(), "/tmp/不存在的项目-xyz".into()],
            ..Default::default()
        };
        assert!(migrate_config(&mut c));
        assert_eq!(c.projects.len(), 1);
        assert_eq!(c.projects[0], dir.to_string_lossy());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unbound_project_never_falls_back_to_global_workspace() {
        // 回归：v1.0.1 及以前，项目没绑定时会回落到全局残留的 workspace，
        // 导致新建/导入一个没选绑定的项目，缺陷却指向上一次绑过的项目。
        let root = tmp();
        let dir = make_project(&root, "未绑定项目");
        let mut c = Config {
            active_project: Some(dir.to_string_lossy().to_string()),
            tapd_workspace_id: Some("111".into()),
            tapd_workspace_name: Some("上一个项目".into()),
            ..Default::default()
        };
        // 关键断言：全局有值、项目没绑定，也必须视为未绑定
        assert_eq!(
            effective_workspace(&c),
            None,
            "项目没绑定时绝不能回落全局残留配置"
        );
        let err = tapd_workspace(&c).unwrap_err();
        assert!(err.contains("绑定 TAPD 项目"), "{}", err);

        // 写入项目级绑定后生效，全局始终不参与
        let mut meta = generator::read_meta(&dir).unwrap();
        meta.tapd_workspace_id = "222".into();
        meta.tapd_workspace_name = "项目专属".into();
        generator::write_meta(&dir, &meta).unwrap();
        assert_eq!(
            effective_workspace(&c).unwrap(),
            ("222".into(), "项目专属".into()),
            "项目绑定生效"
        );

        // 项目绑定了但没存名字：显示名退回用 id
        meta.tapd_workspace_name = String::new();
        generator::write_meta(&dir, &meta).unwrap();
        assert_eq!(effective_workspace(&c).unwrap().1, "222");

        // 解除绑定（写空）后，即使全局有值也仍是未绑定
        meta.tapd_workspace_id = String::new();
        generator::write_meta(&dir, &meta).unwrap();
        assert_eq!(effective_workspace(&c), None, "解绑后不能重新回落到全局");

        // 没有活跃项目时同样是未绑定
        c.active_project = None;
        assert_eq!(effective_workspace(&c), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn generated_meta_carries_optional_tapd_binding() {
        let root = tmp();
        let opts = GenerateOptions {
            name: "带绑定".into(),
            dir: root.to_string_lossy().to_string(),
            kind: "pc".into(),
            frontend: "react".into(),
            backend: "none".into(),
            ui: "tailwind".into(),
            tapd_workspace_id: "999".into(),
            tapd_workspace_name: "台账项目".into(),
            ..Default::default()
        };
        let meta = generator::generate(&opts, "").unwrap();
        assert_eq!(meta.tapd_workspace_id, "999");
        assert_eq!(meta.tapd_workspace_name, "台账项目");
        // 落盘往返（camelCase）也保真
        let back = generator::read_meta(std::path::Path::new(&meta.path)).unwrap();
        assert_eq!(back.tapd_workspace_id, "999");
        assert_eq!(back.tapd_workspace_name, "台账项目");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn active_project_name_without_match_is_cleared() {
        let mut c = Config {
            active_project: Some("早就删掉的项目".into()),
            ..Default::default()
        };
        assert!(migrate_config(&mut c));
        assert!(c.active_project.is_none(), "找不到对应项目时清空，而不是留个无效路径");
    }

    #[test]
    fn resolve_project_dir_accepts_path_and_legacy_name() {
        let root = tmp();
        let dir = make_project(&root, "电商后台");
        let mut c = Config::default();
        config::register(&mut c, &dir);
        let canon = std::fs::canonicalize(&dir).unwrap();

        // 新调用方传绝对路径
        assert_eq!(resolve_project_dir(&c, &canon.to_string_lossy()).unwrap(), canon);
        // 老调用方传项目名
        assert_eq!(resolve_project_dir(&c, "电商后台").unwrap(), canon);
        // 都不匹配时报错，且提示可能是被移动了
        let err = resolve_project_dir(&c, "没这个").unwrap_err();
        assert!(err.contains("找不到项目"), "{}", err);
        std::fs::remove_dir_all(root).unwrap();
    }
}
