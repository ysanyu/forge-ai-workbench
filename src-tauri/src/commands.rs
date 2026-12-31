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
        "godotPath": c
            .godot_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(crate::terminal::detect_godot_4)
            .unwrap_or_default(),
        // 对话验收闭环：默认开启，超时默认 180 秒
        "verifyAuto": c.verify_auto.unwrap_or(true),
        "verifyTimeoutSecs": c.verify_timeout_secs.unwrap_or(180).clamp(10, 1800),
        // 对话上下文预算（tokens）与上次选的设计预设
        "contextBudget": c.context_budget.unwrap_or(crate::context::DEFAULT_BUDGET_TOKENS).clamp(10_000, 1_000_000),
        "contextWarnPercent": c.context_warn_percent.unwrap_or(crate::context::WARN_THRESHOLD_PERCENT).clamp(40, 95),
        "contextAutoCompress": c.context_auto_compress.unwrap_or(false),
        "designPreset": c.design_preset.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "editorial".to_string()),
        // 代码页一键部署（WorkBuddy 云服务）：Key 只回是否已配置，绝不回传原文
        "workbuddyDeployConfigured": crate::cloud_deploy::is_configured(&c),
        "workbuddyDeployEnv": crate::cloud_deploy::normalize_env(c.workbuddy_deploy_env.as_deref()),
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
    frontend: Option<String>,
    platforms: Option<Vec<String>>,
    brief_docs: Option<Vec<crate::brief_docs::BriefDocInput>>,
) -> Result<ArchPlan, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let logger = app2.state::<crate::logger::Logger>();
        let c = cfg(&app2);
        let bin = claude_runner::find_claude(c.claude_bin.as_deref()).ok();
        let docs = brief_docs.unwrap_or_default();
        logger.log(
            "INFO",
            "plan",
            &format!(
                "规划原型架构: {} | {}{}",
                name,
                truncate(&brief, 60),
                if docs.is_empty() {
                    String::new()
                } else {
                    format!(" | 上传文档 {} 份", docs.len())
                }
            ),
        );
        let plan = architect::plan_oriented_full(
            bin.as_deref(),
            &name,
            &kind,
            frontend.as_deref().unwrap_or(""),
            &ui,
            &brief,
            orientation.as_deref().unwrap_or(""),
            &platforms.unwrap_or_default(),
            &docs,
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
    if opts.arch.is_none()
        && opts.pages.is_empty()
        && (!opts.brief.trim().is_empty() || !opts.brief_docs.is_empty())
    {
        let c = cfg(app);
        let bin = claude_runner::find_claude(c.claude_bin.as_deref()).ok();
        let plan = architect::plan_oriented_full(
            bin.as_deref(),
            &opts.name,
            &opts.kind,
            &opts.frontend,
            &opts.ui,
            &opts.brief,
            &opts.orientation,
            &opts.platforms,
            &opts.brief_docs,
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

// ---------- 原型骨架文档：读取本机文档 + 从上传文档提炼玩法 / 数值 / 需求 ----------

/// 读取新建项目「原型骨架」上传的文档文本（md / txt / Word 等；只读本机文件，不联网）。
#[tauri::command]
pub async fn read_brief_document(path: String) -> Result<crate::brief_docs::BriefDoc, String> {
    tauri::async_runtime::spawn_blocking(move || crate::brief_docs::read_document(&path))
        .await
        .map_err(|e| format!("读取文档异常：{}；请重试或换一份文档。", e))?
}

#[derive(Debug, Clone, serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BriefDocDistillResult {
    pub ok: bool,
    pub kind: String,
    pub files: Vec<String>,
    pub summary: String,
}

fn distill_game_issues(dir: &std::path::Path) -> Vec<String> {
    let mut issues = Vec::new();
    let meta = crate::generator::read_meta(dir).unwrap_or_default();
    let pages = crate::generator::design_page_names(dir);
    let template = crate::generator::game_design_template(
        &meta.name,
        &meta.description,
        &meta.frontend,
        &meta.orientation,
        &pages,
        &meta.platforms,
        &meta.platform_strategy,
    );
    match crate::generator::game_design_state(dir) {
        Ok(s) => {
            let text = s.content.trim();
            if s.from_template
                || text == template.trim()
                || text.contains("（必填）")
                || text.contains("（待补充")
                || text.contains("（玩家反复做什么动作")
            {
                issues.push("玩法设计卡还是默认模板 / 留有占位说明（没有按文档写进真实玩法）".to_string());
            }
            for key in ["核心循环", "操作", "胜负", "验收"] {
                if !s.content.contains(key) {
                    issues.push(format!("玩法设计卡缺少「{}」相关内容", key));
                }
            }
        }
        Err(e) => issues.push(format!("读取玩法设计卡失败：{}", e)),
    }
    match crate::game_balance::game_balance_state(dir) {
        Ok(b) => {
            if b.from_template {
                issues.push("数值卡还是默认模板（未按文档提炼并保存真实数值）".to_string());
            }
            if b.params.is_empty() {
                issues.push("数值卡没有任何参数".to_string());
            }
            if b.error_count > 0 {
                let msgs: Vec<String> = b
                    .issues
                    .iter()
                    .filter(|i| i.level == "error")
                    .take(3)
                    .map(|i| i.message.clone())
                    .collect();
                issues.push(format!("数值卡有 {} 项校验错误：{}", b.error_count, msgs.join("；")));
            }
        }
        Err(e) => issues.push(format!("读取数值卡失败：{}", e)),
    }
    issues
}

fn distill_product_issues(dir: &std::path::Path) -> Vec<String> {
    let mut issues = Vec::new();
    match crate::generator::product_spec_state(dir) {
        Ok(s) => {
            let text = s.content.trim();
            if s.from_template || text.contains("（待补充") {
                issues.push("需求 / 验收卡还是默认模板 / 留有占位说明（没有按文档写进真实需求）".to_string());
            }
            for key in ["产品目标", "核心流程", "验收清单"] {
                if !s.content.contains(key) {
                    issues.push(format!("需求 / 验收卡缺少「{}」相关内容", key));
                }
            }
        }
        Err(e) => issues.push(format!("读取需求 / 验收卡失败：{}", e)),
    }
    issues
}

fn distill_game_prompt(
    meta: &ProjectMeta,
    doc_list: &str,
    docs_text: &str,
    round: u32,
    feedback: &str,
) -> String {
    let (w, h) = crate::generator::orientation_size(&meta.orientation);
    let platform_line = crate::game_platform::platform_line(&meta.platforms);
    let strategy = if meta.platform_strategy.trim().is_empty() {
        crate::game_platform::default_strategy(&meta.frontend, &meta.platforms)
    } else {
        meta.platform_strategy.trim().to_string()
    };
    let mut out = format!(
        "【从上传文档提炼玩法与数值（第 {round} 轮）】\n项目：{}（引擎 {}，方向 {} {:.0}×{:.0}，发布平台 {}，多端策略：{}）\n已上传文档（.forge/brief-docs/）：{}\n\n请先 Read `.forge/brief-docs/` 下文档原文，把文档里具体的玩法设定、规则、角色、技能、关卡与数值逐项提炼出来，直接改写当前项目目录里的两个文件（只改这两个文件，不要改其它文件）：\n1) `.forge/game-design.md`：补全玩法设计卡全部章节，不得保留「（必填）」「待补充」「示例」等占位字样；必须写清：\n   - 核心循环、操作方式、界面清单、关卡与难度节奏（波次 / 时间 / 分数 / 血量 / 失败与胜利条件）、胜负条件、重新开始、资源与占位规则、验收清单；\n   - 文档里已有的玩法设定（核心玩法、规则、模式、关卡、敌人、道具、经济、数值等）必须忠实提炼并写具体（名称、数值、条件、节奏、成长公式）；文档没写到的才按通用玩法补齐并标注「（文档未写，按通用补齐）」；\n   - 人物设定与动作、英雄技能（名称 / 按键 / 冷却 / 消耗 / 伤害 / 前摇·命中·收招时长；每个技能写明运动轨迹与特效提示词）、角色 / 动作 / 精灵图规格；\n   - 多端发布与编译策略：{}。\n2) `.forge/game-balance.json`：保持 JSON 结构（version / template / updatedAt / notes / params[]，参数含 category / key / label / value / unit / min / max / note；template 改为 false）；把文档里的数值逐项落成参数（生命 / 移动速度 / 伤害 / 冷却 / 敌人血量与伤害 / 关卡节奏 / 得分 / 掉落 / 升级成本等），并补齐缺失的关键数值；保证 min ≤ value ≤ max、key 唯一非空、label 非空；notes 写清成长公式与关键规则。\n\n文档摘要（完整原文请 Read .forge/brief-docs/ 下对应文件）：\n{}",
        meta.name,
        crate::generator::game_engine_label(&meta.frontend),
        crate::generator::orientation_label(&meta.orientation),
        w,
        h,
        platform_line,
        strategy,
        doc_list,
        strategy,
        docs_text,
    );
    let combat_text = format!("{} {}", meta.description, docs_text);
    out.push_str(&crate::combat_feel::prompt_block_if_combat(&combat_text, &meta.frontend));
    if !feedback.is_empty() {
        out.push_str(&format!("\n\n【上一轮提炼未通过，请逐项修正】\n{}", feedback));
    }
    out
}

fn distill_product_prompt(
    meta: &ProjectMeta,
    dir: &std::path::Path,
    doc_list: &str,
    docs_text: &str,
    round: u32,
    feedback: &str,
) -> String {
    let pages = crate::generator::design_page_names(dir);
    let page_list = if pages.is_empty() {
        "（尚无规划页面，可按文档补充）".to_string()
    } else {
        pages.join("、")
    };
    let mut out = format!(
        "【从上传文档提炼需求与验收卡（第 {round} 轮）】\n项目：{}（类型 {}）\n已上传文档（.forge/brief-docs/）：{}\n\n请先 Read `.forge/brief-docs/` 下文档原文，把文档里具体的产品需求、功能模块、页面、字段、业务流程、业务规则与验收要求逐项提炼出来，直接改写 `.forge/product-spec.md`（只改这个文件，不要改其它文件），不得保留「（待补充）」「示例」等占位字样；必须写清：\n- 产品目标、用户角色与核心场景；\n- 核心流程与页面（与已规划页面「{}」对齐，可补充文档里提到但规划未覆盖的页面 / 模块）；\n- 业务规则与关键字段（文档里的字段名、枚举值、计算公式、限制条件逐项保留）；\n- 接口 / 数据 / 状态（加载中 / 空 / 错误）；\n- 验收清单（把文档里的每条功能 / 规则落成可验收的复选项）。\n文档里的需求不得遗漏；文档未写的才按通用方案补齐并标注「（文档未写，按通用补齐）」。\n\n文档摘要（完整原文请 Read .forge/brief-docs/ 下对应文件）：\n{}",
        meta.name,
        crate::generator::kind_label(&meta.kind),
        doc_list,
        page_list,
        docs_text,
    );
    if !feedback.is_empty() {
        out.push_str(&format!("\n\n【上一轮提炼未通过，请逐项修正】\n{}", feedback));
    }
    out
}

fn distill_project_docs_blocking(
    app: &tauri::AppHandle,
    project: &str,
    channel: &Channel<StreamEvent>,
) -> Result<BriefDocDistillResult, String> {
    let dir = project_dir(app, project)?;
    let meta = crate::generator::read_meta(&dir)
        .ok_or_else(|| "不是 Forge 项目（缺 .forge/project.json），无法从文档提炼".to_string())?;
    let names = crate::brief_docs::archived_names(&dir);
    if names.is_empty() {
        return Err(
            "项目里没有上传的原型骨架文档（.forge/brief-docs/），无需提炼；请直接在对应页面手动填写。"
                .to_string(),
        );
    }
    let _busy = crate::busy::BusyGuard::new("game", "从上传文档提炼玩法 / 数值 / 需求", project);
    let logger = app.state::<crate::logger::Logger>();
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref()).map_err(|_| {
        "未找到 Claude Code CLI，无法自动从文档提炼；项目已创建，请在「玩法」「数值」或「需求 / 验收卡」页手动完善。"
            .to_string()
    })?;
    let doc_list = names.join("、");
    let docs_text = crate::brief_docs::combined_text(&dir, 14_000);
    let is_game = crate::generator::normalize_kind(&meta.kind) == crate::generator::KIND_MINIGAME;
    let mut feedback = String::new();
    let mut last_issues: Vec<String> = Vec::new();
    for round in 1..=2u32 {
        let _ = channel.send(StreamEvent::Notice {
            message: format!(
                "正在从上传文档提炼{}（第 {} 轮，{}）…",
                if is_game { "玩法设计卡与数值卡" } else { "需求 / 验收卡" },
                round,
                doc_list
            ),
        });
        let prompt = if is_game {
            distill_game_prompt(&meta, &doc_list, &docs_text, round, &feedback)
        } else {
            distill_product_prompt(&meta, &dir, &doc_list, &docs_text, round, &feedback)
        };
        let _ = claude_runner::run_chat_collect(
            &bin,
            &dir.to_string_lossy(),
            &prompt,
            c.model.as_deref(),
            Some(("game", &dir.to_string_lossy())),
            channel,
        )?;
        if is_game {
            if let Ok(st) = crate::game_balance::game_balance_state(&dir) {
                if st.error_count == 0 && !st.params.is_empty() {
                    let _ = crate::game_balance::save_game_balance(&dir, &st.notes, st.params);
                }
            }
            last_issues = distill_game_issues(&dir);
        } else {
            last_issues = distill_product_issues(&dir);
        }
        if last_issues.is_empty() {
            logger.log_for(
                &dir,
                "INFO",
                "brief-docs",
                &format!("上传文档提炼完成（第 {} 轮）：{}", round, doc_list),
            );
            let files = if is_game {
                vec![
                    ".forge/game-design.md".to_string(),
                    ".forge/game-balance.json".to_string(),
                ]
            } else {
                vec![".forge/product-spec.md".to_string()]
            };
            return Ok(BriefDocDistillResult {
                ok: true,
                kind: if is_game { "minigame".into() } else { "product".into() },
                files,
                summary: format!(
                    "已从 {} 份上传文档提炼{}（第 {} 轮）",
                    names.len(),
                    if is_game { "玩法设计卡与数值卡" } else { "需求 / 验收卡" },
                    round
                ),
            });
        }
        feedback = last_issues
            .iter()
            .map(|s| format!("- {}", s))
            .collect::<Vec<_>>()
            .join("\n");
        let _ = channel.send(StreamEvent::Notice {
            message: format!("文档提炼结果还有缺口，打回重写：{}", last_issues.join("；")),
        });
    }
    Err(format!(
        "从文档提炼未通过（{} 轮）：{}。项目已创建，可在对应页面手动补充后重试。",
        last_issues.len(),
        last_issues.join("；")
    ))
}

/// 从项目已归档的上传文档提炼玩法设计卡 + 数值卡（小游戏）或需求 / 验收卡（其它类型）。
#[tauri::command]
pub async fn distill_project_docs(
    app: tauri::AppHandle,
    project: String,
    channel: Channel<StreamEvent>,
) -> Result<BriefDocDistillResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        distill_project_docs_blocking(&app2, &project, &channel)
    })
    .await
    .map_err(|e| format!("文档提炼异常：{}；请重试。", e))?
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

/// 导入预检（只读）：列出冲突文件、大文件、缺失入口依赖与结构摘要。
/// 纯本地扫描，跑在 spawn_blocking 里，不冻结界面；不写任何文件。
#[tauri::command]
pub async fn preflight_project_import(
    path: String,
    expected_kind: Option<String>,
) -> Result<crate::import_preflight::PreflightReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::preflight(
            std::path::Path::new(&path),
            expected_kind.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("导入预检异常: {}", e))?
}

/// 导入前只读预检的语义化入口：扫描目标目录，给出分级清单与本地修复建议。
/// 纯本地扫描，跑在 spawn_blocking 里，不冻结界面；不写任何文件。
#[tauri::command]
pub async fn scan_import_target(
    path: String,
    expected_kind: Option<String>,
) -> Result<crate::import_preflight::PreflightReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::scan_import_target(
            std::path::Path::new(&path),
            expected_kind.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("导入预检异常: {}", e))?
}

/// 把预检报告格式化成可复制的本地诊断文本（纯内存，不写盘、不联网）。
#[tauri::command]
pub async fn preflight_diagnostic_text(
    report: crate::import_preflight::PreflightReport,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::import_preflight::diagnostic_text(&report))
    })
    .await
    .map_err(|e| format!("生成诊断文本异常: {}", e))?
}

/// 把预检报告保存到本地项目笔记 `.forge/import-preflight.md`，供对话能力直接引用。
/// 只写项目自己的应用产物目录；长命令走 spawn_blocking，不冻结界面。
#[tauri::command]
pub async fn save_preflight_note(
    path: String,
    report: crate::import_preflight::PreflightReport,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::save_preflight_note(std::path::Path::new(&path), &report)
    })
    .await
    .map_err(|e| format!("保存预检笔记异常: {}", e))?
}

/// 把预检报告保存为结构化 JSON（含冲突决策），供后续对话开发引用。
#[tauri::command]
pub async fn save_preflight_json(
    path: String,
    report: crate::import_preflight::PreflightReport,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::save_preflight_json(std::path::Path::new(&path), &report)
    })
    .await
    .map_err(|e| format!("保存预检 JSON 报告异常: {}", e))?
}

/// 读取本地结构化预检 JSON 报告。
#[tauri::command]
pub async fn get_preflight_json(path: String) -> Result<crate::import_preflight::PreflightReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::read_json_report(std::path::Path::new(&path))
    })
    .await
    .map_err(|e| format!("读取预检 JSON 报告异常: {}", e))?
}

/// 读取本地项目笔记（导入前边界预检报告），供 UI 展示与对话引用。
#[tauri::command]
pub async fn get_preflight_note(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = std::path::Path::new(&path).join(crate::import_preflight::PREFLIGHT_NOTE_REL);
        std::fs::read_to_string(&p)
            .map_err(|e| format!("读取预检笔记失败：{}。请先运行一次导入预检。", e))
    })
    .await
    .map_err(|e| format!("读取预检笔记异常: {}", e))?
}

/// 导入前创建本地快照：只备份 Forge 会改的受管文件到 `.forge/snapshots/<时间戳>/`。
///
/// 返回快照清单，前端展示「已创建快照，导入异常可一键恢复」。
#[tauri::command]
pub async fn create_local_snapshot(
    path: String,
    reason: Option<String>,
) -> Result<crate::import_preflight::Snapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::create_snapshot(
            std::path::Path::new(&path),
            reason.as_deref().unwrap_or("导入前"),
        )
    })
    .await
    .map_err(|e| format!("创建本地快照异常: {}", e))?
}

/// 列出项目已有的本地快照（只读，按时间倒序）
#[tauri::command]
pub async fn list_local_snapshots(
    path: String,
) -> Result<Vec<crate::import_preflight::Snapshot>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::list_snapshots(std::path::Path::new(&path))
    })
    .await
    .map_err(|e| format!("读取本地快照异常: {}", e))?
}

/// 一键回滚：只恢复快照清单里的受管文件，绝不删除用户文件。
#[tauri::command]
pub async fn rollback_snapshot(path: String, id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::rollback(std::path::Path::new(&path), &id)
    })
    .await
    .map_err(|e| format!("回滚快照异常: {}", e))?
}

/// 导入后结构核对：与预期类型对照，异常给人话提示而非静默继续。
#[tauri::command]
pub async fn verify_import_result(
    path: String,
    expected_kind: Option<String>,
) -> Result<crate::import_preflight::VerifyReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::import_preflight::verify_after(
            std::path::Path::new(&path),
            expected_kind.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("导入后结构核对异常: {}", e))?
}

/// 导入已有项目：识别架构（可带 Claude 深度识别结论）→ 写 .forge/project.json → 登记
#[tauri::command]
pub async fn import_project(
    app: tauri::AppHandle,
    path: String,
    kind: Option<String>,
    orientation: Option<String>,
    platforms: Option<Vec<String>>,
    ai: Option<crate::import::AiAnalysis>,
    workspace_id: Option<String>,
    workspace_name: Option<String>,
    preflight_confirmed: Option<bool>,
    // 仅导入安全项（旧客户端兼容）：全部冲突按 skip 处理
    safe_only: Option<bool>,
    // 逐冲突决策：skip | overwrite | rename，由前端预检报告回传
    conflict_decisions: Option<Vec<crate::import_preflight::ConflictDecision>>,
) -> Result<ProjectMeta, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = std::path::Path::new(&path);
        // 服务端门禁：阻断项（异常路径 / 权限）必须处理，谁都不能绕过；
        // 覆盖冲突等警告项仍按客户端确认状态决定（None 兼容老调用方）。
        let preflight = crate::import_preflight::preflight(dir, kind.as_deref())?;
        if preflight.level == "block" {
            return Err(format!(
                "导入已暂停：预检发现 {} 项阻断问题（{}）。请按预检报告里的本地修复建议处理后再导入。",
                preflight.severity_counts.block,
                preflight.blockers.first()
                    .or_else(|| preflight.abnormal_paths.first().map(|p| &p.path))
                    .map(String::as_str).unwrap_or("异常路径")
            ));
        }
        // 逐项决策校验：非法决策在写盘前就拒绝，避免半途失败。
        let decisions = conflict_decisions.unwrap_or_default();
        crate::import_preflight::validate_decisions(&preflight, &decisions)?;
        // 未传决策且调用方明确未确认时，有冲突就暂停，绝不静默覆盖。
        if preflight_confirmed == Some(false) && decisions.is_empty() && !preflight.conflicts.is_empty() {
            return Err(format!(
                "导入已暂停：目录里有 {} 个 Forge 受管文件会被覆盖（{}…）。请先在预检卡片里逐项选择跳过 / 覆盖 / 重命名后再导入。",
                preflight.conflicts.len(),
                preflight.conflicts.first().map(String::as_str).unwrap_or("")
            ));
        }
        // 导入前自动快照：只备份 Forge 受管文件，出问题时可一键回滚，绝不删用户文件。
        let snapshot_id = match crate::import_preflight::create_snapshot(dir, "导入前自动快照") {
            Ok(s) => s.id,
            Err(e) => {
                return Err(format!(
                    "创建导入前快照失败：{}。为避免覆盖后无法恢复，导入已暂停；请检查目录权限后重试。",
                    e
                ));
            }
        };
        let mut meta = crate::import::import(dir, kind.as_deref(), orientation.as_deref(), ai.as_ref())?;
        // 小游戏发布平台：导入弹窗选了就按所选覆盖（支持多选）；没选保留项目原值，老项目默认 Web
        if crate::generator::normalize_kind(&meta.kind) == crate::generator::KIND_MINIGAME {
            if let Some(list) = platforms.as_ref().filter(|v| !v.is_empty()) {
                meta.platforms = crate::game_platform::normalize_platforms(list);
            }
            meta.platforms = crate::game_platform::resolve_platforms(&meta.platforms);
            if meta.platform_strategy.trim().is_empty() {
                meta.platform_strategy =
                    crate::game_platform::default_strategy(&meta.frontend, &meta.platforms);
            }
            generator::write_meta(std::path::Path::new(&meta.path), &meta)?;
        }
        // 执行冲突决策：默认全部跳过；旧客户端的 safeOnly=true 等价于全部跳过。
        // 这一步只在 import() 之后运行，绝不删除用户文件；rename 只写 .forge/import-rename/ 新备份。
        let mut decisions = decisions;
        if safe_only == Some(true) {
            for rel in &preflight.conflicts {
                if !decisions.iter().any(|d| d.path == *rel) {
                    decisions.push(crate::import_preflight::ConflictDecision {
                        path: rel.clone(),
                        action: "skip".into(),
                        rename_to: String::new(),
                    });
                }
            }
        }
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
        // 结构摘要与预期类型对照：异常给人话提示，不静默继续；不阻断已完成的导入。
        let verify = crate::import_preflight::verify_after(std::path::Path::new(&meta.path), kind.as_deref());
        match verify {
            Ok(v) => {
                meta.import_warnings = v.warnings;
                meta.import_snapshot_id = snapshot_id.clone();
                if !v.message.contains("核对通过") {
                    meta.import_warnings.push(v.message);
                }
                let log = app2.state::<crate::logger::Logger>();
                log.log_for(
                    std::path::Path::new(&meta.path),
                    if meta.import_warnings.is_empty() { "INFO" } else { "WARN" },
                    "project",
                    &format!("导入快照 {} 已创建；结构核对: {}；提醒 {} 项",
                        snapshot_id,
                        if meta.import_warnings.is_empty() { "通过" } else { "有提醒" },
                        meta.import_warnings.len()),
                );
            }
            Err(e) => {
                meta.import_snapshot_id = snapshot_id.clone();
                meta.import_warnings.push(format!("导入后结构核对没跑完：{}；项目已导入，可手动打开目录检查。", e));
            }
        }
        // 冲突决策在最后落地：确保 TAPD 绑定、速览卡等后续写入不会悄悄改写用户选择「跳过」的旧文件。
        // 绝不删除用户文件；rename 只写 .forge/import-rename/ 的新备份。
        let outcome = crate::import_preflight::apply_decisions(
            dir, &preflight, &decisions, Some(&snapshot_id),
        ).map_err(|e| format!("应用导入冲突决策失败：{}。项目已导入，可从快照回滚后重试。", e))?;
        let safe_note = outcome.messages.join("；");
        if !safe_note.is_empty() {
            meta.import_warnings.push(safe_note);
        }
        Ok(meta)
    })
    .await
    .map_err(|e| format!("导入项目异常: {}", e))?
}

/// 新建 / 导入完成后的本机就绪检查：结果全部来自本地磁盘与进程，不联网、不上传。
/// 长命令统一 async + spawn_blocking，避免 projects 目录扫描卡住 WebView 主线程。
#[tauri::command]
pub async fn check_project_readiness(
    app: tauri::AppHandle,
    input: crate::project_readiness::ReadinessInput,
) -> Result<crate::project_readiness::ReadinessReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::project_readiness::check(&app2, &input.project, &input.source)
    })
    .await
    .map_err(|e| format!("就绪检查异常: {}", e))?
}

/// 供就绪检查读取本机 CLI 指定路径（不回传令牌，只读 claudeBin）。
pub(crate) fn readiness_claude_bin(app: &tauri::AppHandle) -> Option<String> {
    cfg(app).claude_bin
}

/// 供就绪检查读取本机开发者工具配置；只回路径，不写盘。
pub(crate) fn readiness_config(app: &tauri::AppHandle) -> Config {
    cfg(app)
}

/// 只记动作与结论，不记令牌、不上传。
pub(crate) fn readiness_log(app: &tauri::AppHandle, project: &str, message: &str) {
    app.state::<crate::logger::Logger>()
        .log_for(std::path::Path::new(project), "INFO", "readiness", message);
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
            " / 方向: {}（{:.0}×{:.0}） / 发布平台: {}",
            crate::generator::orientation_label(&meta.orientation),
            w,
            h,
            crate::game_platform::platform_line(&meta.platforms)
        ));
        if crate::game_platform::is_multi(&meta.platforms) {
            let strategy = if meta.platform_strategy.trim().is_empty() {
                crate::game_platform::default_strategy(&meta.frontend, &meta.platforms)
            } else {
                meta.platform_strategy.trim().to_string()
            };
            s.push_str(&format!(" / 多端编译策略: {}", strategy));
        }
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

/// 把 diagnostics 的错误片段（JSON 对象）压成一行可落盘 / 可入提示词的文本（已脱敏）。
fn js_error_excerpt_lines(excerpt: &[serde_json::Value]) -> Vec<String> {
    excerpt
        .iter()
        .map(|e| {
            let time = e.get("time").and_then(|v| v.as_str()).unwrap_or("");
            let msg = e.get("message").and_then(|v| v.as_str()).unwrap_or("");
            let stack = e.get("stack").and_then(|v| v.as_str()).unwrap_or("");
            let tool = e.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            let first_frame = stack.lines().next().unwrap_or("");
            crate::diagnostics::redact(&format!(
                "[{}] [{}] {}{}",
                time,
                if tool.is_empty() { "js-error" } else { tool },
                msg,
                if first_frame.is_empty() { String::new() } else { format!(" · {}", first_frame) }
            ))
        })
        .collect()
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
        let html = crate::prototype::read_html(&dir)?;
        // 原型预览同样走 data:text/html iframe：把小游戏美术资产的相对路径改写成本地资源地址，避免裂图
        Ok(crate::game_asset_library::rewrite_local_asset_previews(&dir, &html))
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
        let obs = crate::agent_gate::Observation::fail(
            "prototype",
            check.issues.iter().map(|why| crate::agent_gate::prototype_issue(why)).collect(),
        );
        let summary = obs.summary();
        let _ = channel.send(StreamEvent::Notice {
            message: format!("成品还不完整（{}），正在自动补写第 {} 轮…", summary, round),
        });
        logger.log_for(
            &dir,
            "WARN",
            "prototype",
            &format!("原型成品验收未通过（第 {} 轮补写前）: {}", round, summary),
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
        base.push_str(&crate::generator::game_design_prompt_block(&dir));
        base.push_str(&crate::generator::product_spec_prompt_block(&dir));
        let asset_ui_block = crate::game_asset_library::ui_prompt_block(&dir);
        if !asset_ui_block.is_empty() && mode == "modify" {
            // 单页修改设计稿时同样注入已确认资产与界面 / HUD 引用要求
            base.push_str("\n\n---\n");
            base.push_str(&asset_ui_block);
        }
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
    // 小游戏：必须先完成「风格 → 资产 → 确认」，UI 提示词同时继承风格令牌与已确认资产。
    let asset_block = crate::game_asset_library::ui_generation_block(&dir)?;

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
    let mut base = crate::need_first::lead(
        "UI 设计稿（原型转 UI）",
        "先列出本步需要整理的页面 / 业务状态 / 弹窗 / HUD / 要引用的已确认资产与缺失项，再开始分析原型并生成页面清单与设计稿",
    );
    base.push_str(&crate::ui_design::build_prototype_ui_prompt(&logic));
    base.push_str(&asset_block);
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
            crate::game_asset_library::sync_progress(&dir);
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
    base.push_str(&crate::generator::game_design_prompt_block(dir));
    base.push_str(&crate::generator::product_spec_prompt_block(dir));
    let asset_ui_block = crate::game_asset_library::ui_prompt_block(dir);
    if !asset_ui_block.is_empty() {
        base.push_str("\n\n---\n");
        base.push_str(&asset_ui_block);
    }
    let mut prompt = crate::ui_design::with_project_meta(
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

    let page_names: Vec<String> = pages.iter().map(|p| p.name.clone()).collect();
    let mut observation = crate::agent_gate::Observation::pass("ui-design");
    for round in 0..=crate::agent_gate::MAX_REPAIR_ROUNDS {
        if round > 0 {
            let _ = channel.send(StreamEvent::Notice {
                message: format!(
                    "设计稿自检未通过，正在按失败码自动修正（{}/{}）…",
                    round,
                    crate::agent_gate::MAX_REPAIR_ROUNDS
                ),
            });
        }
        claude_runner::run_chat_collect(
            &bin,
            &dir.to_string_lossy(),
            &prompt,
            c.model.as_deref(),
            Some(("ui", &dir.to_string_lossy())),
            channel,
        )?;

        let issues = crate::ui_design::design_issues(dir, pages);
        // 设计稿结构 / 空白检查通过后，再走「非空白 / 非占位 / 已确认资产引用 / 清晰度」页面校验；
        // 不过关同样进入下一轮自动修正，直到通过或耗尽自动修正次数。
        let ui_problems = if issues.is_empty() {
            crate::game_asset_library::validate_ui_pages(dir, &page_names)
        } else {
            Vec::new()
        };
        if issues.is_empty() && ui_problems.is_empty() {
            observation = crate::agent_gate::Observation::pass("ui-design");
            break;
        }
        let mut gates: Vec<crate::agent_gate::GateIssue> = issues
            .iter()
            .map(|(name, why)| crate::agent_gate::design_issue(name, why))
            .collect();
        for problem in &ui_problems {
            gates.push(crate::agent_gate::GateIssue {
                code: "UI_PAGE_QA".to_string(),
                target: "ui-design".to_string(),
                fix: problem.clone(),
            });
        }
        observation = crate::agent_gate::Observation::fail("ui-design", gates);
        let summary = observation.summary();
        let _ = channel.send(StreamEvent::Notice { message: summary.clone() });
        logger.log_for(dir, "WARN", "ui", &summary);
        if round < crate::agent_gate::MAX_REPAIR_ROUNDS {
            prompt.push_str("\n\n");
            prompt.push_str(&observation.repair_prompt());
        }
    }

    if !observation.ok {
        let detail = observation
            .issues
            .iter()
            .map(|i| format!("{}（{}）", i.target, i.fix))
            .collect::<Vec<_>>()
            .join("；");
        return Err(format!(
            "设计稿自检失败：{}。请按上面的修复建议调整后，再点一次「生成 UI 设计稿」。",
            detail
        ));
    }
    // 非空白 / 非占位校验：空白页、空壳、残留占位符都不能当作成功交付。
    let ui_problems = crate::game_asset_library::validate_ui_pages(dir, &page_names);
    if !ui_problems.is_empty() {
        return Err(format!(
            "UI 设计稿未通过校验（非空白 / 非占位 / 已确认资产引用）：{}。请重试生成，或检查页面是否留了占位符 / 空白页、是否漏用界面 / HUD 类已确认资产。",
            ui_problems.join("；")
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
    // 小游戏必须先确认美术资产，再生成 / 重新生成 UI 设计稿。
    crate::game_asset_library::ui_generation_block(&dir)?;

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
    crate::game_asset_library::sync_progress(&dir);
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
    base.push_str(&crate::generator::game_design_prompt_block(&dir));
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
        "{}{}{}{}",
        crate::prototype::build_edit_prompt(
            &staged_instruction,
            &clues.clues,
            &tags,
            &meta.kind,
            &meta.orientation,
        ),
        crate::generator::game_design_prompt_block(&dir),
        crate::generator::product_spec_prompt_block(&dir),
        crate::game_asset_plan::prototype_manifest_rule(&meta.kind),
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
    allow_unchanged: Option<bool>,
    channel: Channel<StreamEvent>,
) -> Result<crate::prototype::PrototypeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        prototype_page_task_blocking(
            &app2, &project, &brief, &page, &blocks, index, total, allow_unchanged.unwrap_or(false), &channel,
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
    allow_unchanged: bool,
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
    // 重试时页面可能已经包含上次写好的完整内容；只要结构和验收通过，允许沿用，
    // 不因「没有再次改动文件」把已完成的页重新判失败。
    if before.as_deref() == Some(after.as_str()) && !allow_unchanged {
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
                "\n\n---\n项目约定：这是小游戏项目，引擎锁定为 {}，方向锁定为 {}（{:.0}×{:.0}），发布平台为 {}；禁止改用其它引擎或切换横竖屏。{} 全部玩法、界面、关卡与资源代码都直接写在前端源码中，不依赖可视化编辑器或外部素材。先读 `.forge/game-design.md` 玩法设计卡（核心循环 / 操作 / 胜负 / 验收清单）与 `.forge/game-balance.json` 数值卡（玩家 / 敌人 / 关卡 / 得分与经济数值），每次改玩法都要保持「开始 → 核心玩法 → 胜负结算 → 重新开始」完整可玩，数值按数值卡执行并同步更新两张卡；美术素材优先使用「资产」页已确认的美术资产（角色 / 场景 / 道具 / 界面 / 动画 / 音效，含 HUD、开始 / 结算界面与动作帧）；角色与技能不能静态站桩：技能需要有精灵图（逐帧）或骨骼动画，劈砍 / 攻击要有对应动作资产并与刀光 / 命中特效同步；缺失时再用代码图形 / 内置几何体占位，不引用联网资源。{}",
                crate::generator::game_engine_label(&meta.frontend),
                crate::generator::orientation_label(&meta.orientation),
                w,
                h,
                crate::game_platform::platform_line(&meta.platforms),
                engine_rule,
                if crate::game_platform::is_multi(&meta.platforms) {
                    "多平台项目：同一份源码必须能同时编译到全部已选平台（共享核心玩法 + 平台适配层 + 每个平台独立构建目标与产物），不得按平台复制多套玩法或只做其中一个平台；具体策略见项目约定里的多端编译要求与 `.forge/game-design.md`。"
                } else {
                    ""
                }
            )
        }
        _ => String::new(),
    };
    let gate = crate::generator::kind_gate_rule_full(&meta.kind, &meta.frontend, &meta.orientation);
    let mut game_design = crate::generator::game_design_prompt_block(&project_path);
    // 战斗打击感 6 层规范：本次对话提到战斗（攻击 / 怪物 / 受击…）也立即注入（不等设计卡更新）
    if crate::generator::normalize_kind(&meta.kind) == crate::generator::KIND_MINIGAME {
        game_design.push_str(&crate::combat_feel::prompt_block_if_combat(&prompt, &meta.frontend));
    }
    let quality = crate::generator::quality_checklist(&meta.kind, &meta.frontend, &meta.backend);
    let product_spec = crate::generator::product_spec_prompt_block(&project_path);
    // 对话里问「BVH 怎么烘焙 / 怎么清理曲线 / 动捕重定向」时，自动注入 Forge 内置
    // 离线配方，让 Claude 按本地可复用步骤回答，而不是临场编一套跑不通的流程。
    let animation_recipe = if crate::animation_gate::should_inject_recipe(prompt) {
        format!("\n\n---\n{}", crate::animation_gate::recipe_prompt())
    } else {
        String::new()
    };
    let prompt_with_unit = format!(
        "{}{}{}{}{}{}{}{}{}",
        prompt, gate, unit_rule, game_design, quality, product_spec, animation_recipe,
        crate::import_preflight::note_prompt_block(&project_path, &prompt),
        crate::recipes::adopted_prompt_block(&project_path, sid.is_empty()),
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

// ---------- 本地诊断：JS 错误上下文采集 / 聚类 / 验收附加 ----------

/// 应用版本 + 脱敏后的系统信息：诊断包 manifest 与诊断视图共用。
#[tauri::command]
pub fn diagnostics_system_info(app: tauri::AppHandle) -> serde_json::Value {
    let mut os = std::env::consts::OS.to_string();
    if os == "osx" { os = "macos".into(); }
    serde_json::json!({
        "appVersion": app.package_info().version.to_string(),
        "platform": os,
        "arch": std::env::consts::ARCH,
        "localOnly": true,
    })
}

/// 前端把 window.onerror / unhandledrejection / 事件日志统一上报，落盘到项目 diagnostics/。
#[tauri::command]
pub async fn diagnostics_record_error(
    app: tauri::AppHandle,
    project: String,
    kind: Option<String>,
    message: String,
    stack: Option<String>,
    context: Option<String>,
    task_id: Option<String>,
    tool: Option<String>,
    app_version: Option<String>,
    system: Option<serde_json::Value>,
    at: Option<String>,
    category: Option<String>,
    view: Option<String>,
    timestamp: Option<u64>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let record = crate::diagnostics::JsErrorRecord {
            id: uuid::Uuid::new_v4().simple().to_string(),
            time: at.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string()),
            kind: kind.unwrap_or_else(|| "js-error".into()),
            message,
            stack: stack.unwrap_or_default(),
            context: context.unwrap_or_default(),
            task_id: task_id.unwrap_or_default(),
            tool: tool.unwrap_or_default(),
            app_version: app_version.unwrap_or_else(|| app2.package_info().version.to_string()),
            category: category.unwrap_or_default(),
            view: view.unwrap_or_default(),
            timestamp,
            system: system.unwrap_or_else(|| serde_json::json!({})),
        };
        let saved = crate::diagnostics::append_js_error(&dir, record)
            .map_err(|e| format!("记录诊断错误失败：{}", e))?;
        Ok(serde_json::to_value(saved).unwrap_or(serde_json::Value::Null))
    })
    .await
    .map_err(|e| format!("记录诊断错误异常: {}", e))?
}

/// 诊断视图：按任务 / 工具过滤，返回错误聚类（次数、首末次时间）与时间线。
#[tauri::command]
pub async fn diagnostics_view(
    app: tauri::AppHandle,
    project: String,
    tool: Option<String>,
    task_id: Option<String>,
) -> Result<crate::diagnostics::DiagnosticsView, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let errors = crate::diagnostics::read_js_errors(&dir);
        Ok(crate::diagnostics::diagnostics_view(
            &errors,
            tool.as_deref().filter(|s| !s.is_empty()),
            task_id.as_deref().filter(|s| !s.is_empty()),
        ))
    })
    .await
    .map_err(|e| format!("读取诊断视图异常: {}", e))?
}

/// 自动验收失败时把最近错误片段附加到失败报告（只写 `.forge/verify/failures/` 应用产物）。
#[tauri::command]
pub async fn diagnostics_attach_to_failure(
    app: tauri::AppHandle,
    project: String,
) -> Result<usize, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let errors = crate::diagnostics::read_js_errors(&dir);
        let excerpt = crate::diagnostics::recent_error_excerpt(&errors, 8);
        if excerpt.is_empty() {
            return Ok(0);
        }
        let lines = crate::verification::attach_recent_errors(&dir, js_error_excerpt_lines(&excerpt))?
            .map(|_| excerpt.len())
            .unwrap_or(0);
        if lines > 0 {
            app2.state::<crate::logger::Logger>().log_for(
                &dir,
                "INFO",
                "diagnostics",
                &format!("验收失败报告已附加最近 {} 条 JS 错误片段（已脱敏）", lines),
            );
        }
        Ok(lines)
    })
    .await
    .map_err(|e| format!("附加诊断错误片段异常: {}", e))?
}

/// 导出本机诊断包到指定目录（日志 + 最近工具任务事件 + 验收失败快照 + JS 错误上下文 + 系统信息）。
/// 只写一个 zip 文件，不包含任何上传 / 外传步骤。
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
        // 没有选中项目时也收集最近一个本机项目的错误，保证诊断包有上下文
        let error_dir = dir.clone().or_else(|| {
            let all = config::load(&app2);
            all.projects
                .iter()
                .rev()
                .map(std::path::PathBuf::from)
                .find(|p| p.join("diagnostics/errors.jsonl").is_file())
        });
        let errors = error_dir
            .as_deref()
            .map(crate::diagnostics::read_js_errors)
            .unwrap_or_default();
        let version = app2.package_info().version.to_string();
        let system_info = serde_json::json!({
            "appVersion": version,
            "platform": crate::diagnostics::redact(std::env::consts::OS),
            "arch": std::env::consts::ARCH,
            "localOnly": true,
        });
        let bundle = crate::diagnostics::build_bundle(
            std::path::Path::new(dest_trim),
            dir.as_deref(),
            &logs,
            &tasks,
            &events,
            failure.as_ref(),
            &errors,
            &version,
            &system_info,
        )?;
        state.log(
            "INFO",
            "diagnostics",
            &format!(
                "已导出本地诊断包：{}（日志 {} 条 / 任务 {} 条 / JS 错误 {} 条，仅本机）",
                bundle.zip_path, bundle.log_count, bundle.task_count, bundle.error_count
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
        .map_err(|e| crate::local_artifact::dedupe_error_prefix("打开失败", &e.to_string()))?;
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
        .map_err(|e| crate::local_artifact::dedupe_error_prefix("打开链接失败", &e.to_string()))?;
    logger.log("INFO", "open", &format!("打开链接: {}", u));
    Ok(())
}

/// 应用内短别名目录（只放 Forge 自己创建的符号链接与映射，不碰用户产物）。
fn artifact_alias_dir(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|p| p.join("artifact-aliases"))
}

/// 安全打开本机产物（报告 / 3D / 视频）：中文标点、冒号、超长路径都不走 shell。
///
/// 打开前校验存在 / 可读 / 长度；超长或系统打开失败自动改用应用内短别名。
/// 失败返回结构化中文错误 JSON（code + message + actions），前端统一展示恢复动作。
/// 只启动系统 `open` / `explorer`，不读写 / 删除产物内容。
#[tauri::command]
pub async fn open_local_artifact(
    app: tauri::AppHandle,
    path: String,
    logger: State<'_, crate::logger::Logger>,
) -> Result<crate::local_artifact::ArtifactOpenResult, String> {
    let alias_dir = artifact_alias_dir(&app);
    let result = tauri::async_runtime::spawn_blocking(move || {
        crate::local_artifact::open_artifact_with_alias_dir(&path, alias_dir.as_deref())
    })
    .await
    .map_err(|e| format!("打开产物失败：后台任务异常（{}），请重试。", e))?
    .map_err(|f| f.to_json())?;
    logger.log(
        "INFO",
        "open",
        &format!(
            "安全打开本地产物：{}（短别名={}）",
            result.path,
            if result.via_alias { &result.alias_path } else { "否" }
        ),
    );
    Ok(result)
}

/// 打开失败时的回退：在 Finder / 资源管理器里打开所在目录，文件不存在也能定位父目录。
#[tauri::command]
pub async fn reveal_artifact_parent(
    app: tauri::AppHandle,
    path: String,
    logger: State<'_, crate::logger::Logger>,
) -> Result<crate::local_artifact::ArtifactOpenResult, String> {
    let alias_dir = artifact_alias_dir(&app);
    let result = tauri::async_runtime::spawn_blocking(move || {
        crate::local_artifact::reveal_artifact_parent_in(&path, alias_dir.as_deref())
    })
    .await
    .map_err(|e| format!("打开所在目录失败：后台任务异常（{}），请重试。", e))?
    .map_err(|f| f.to_json())?;
    logger.log("INFO", "open", &format!("打开本地产物所在目录：{}", result.path));
    Ok(result)
}

/// 在 Finder / 资源管理器中显示本地产物：存在时选中条目，不存在时退回所在目录。
/// 失败同样返回结构化中文错误 JSON（code + message + actions），前端可直接展示兜底动作。
#[tauri::command]
pub async fn reveal_in_finder(
    app: tauri::AppHandle,
    path: String,
    logger: State<'_, crate::logger::Logger>,
) -> Result<crate::local_artifact::ArtifactOpenResult, String> {
    let alias_dir = artifact_alias_dir(&app);
    let result = tauri::async_runtime::spawn_blocking(move || {
        crate::local_artifact::reveal_in_finder_in(&path, alias_dir.as_deref())
    })
    .await
    .map_err(|e| format!("在 Finder 中显示失败：后台任务异常（{}），请重试。", e))?
    .map_err(|f| f.to_json())?;
    logger.log(
        "INFO",
        "open",
        &format!("在 Finder 中显示本地产物：{}（{}）", result.path, result.note),
    );
    Ok(result)
}

/// 打开失败后的「重新扫描产物」：查原路径是否还在，并在所在 / 最近存在的目录里找候选。
#[tauri::command]
pub async fn rescan_local_artifact(
    path: String,
    logger: State<'_, crate::logger::Logger>,
) -> Result<crate::local_artifact::ArtifactRescanResult, String> {
    let path2 = path.clone();
    let result = tauri::async_runtime::spawn_blocking(move || crate::local_artifact::rescan_artifact(&path2))
        .await
        .map_err(|e| format!("重新扫描产物失败：后台任务异常（{}），请重试。", e))?
        .map_err(|f| f.to_json())?;
    logger.log(
        "INFO",
        "open",
        &format!("重新扫描产物：{}（{} 个候选）", result.original, result.matches.len()),
    );
    Ok(result)
}

/// 重新探测微信开发者工具 / HBuilderX 的常见安装位置（不写配置，只返回给前端填入）。
#[tauri::command]
pub fn detect_developer_tools() -> serde_json::Value {
    serde_json::json!({
        "wechatDevtoolsPath": config::detect_wechat_devtools().unwrap_or_default(),
        "hbuilderxPath": config::detect_hbuilderx().unwrap_or_default(),
        "godotPath": crate::terminal::detect_godot_4().unwrap_or_default(),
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
    godot_path: Option<String>,
    recording_shortcut: Option<String>,
    verify_auto: Option<bool>,
    verify_timeout_secs: Option<u64>,
    context_budget: Option<u32>,
    context_warn_percent: Option<u32>,
    context_auto_compress: Option<bool>,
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
    if let Some(p) = godot_path {
        let t = p.trim();
        c.godot_path = if t.is_empty() { None } else { Some(t.to_string()) };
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
    if let Some(p) = context_warn_percent {
        c.context_warn_percent = Some(p.clamp(40, 95));
    }
    if let Some(v) = context_auto_compress {
        c.context_auto_compress = Some(v);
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
        "contextWarnPercent": c.context_warn_percent.unwrap_or(crate::context::WARN_THRESHOLD_PERCENT).clamp(40, 95),
        "contextAutoCompress": c.context_auto_compress.unwrap_or(false),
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

/// 读取小游戏数值卡（`.forge/game-balance.json`；不存在时返回默认模板，不落盘）。
#[tauri::command]
pub async fn game_balance_read(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::game_balance::GameBalanceState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_balance::game_balance_state(&dir)
    })
    .await
    .map_err(|e| format!("读取数值卡异常: {}", e))?
}

/// 保存小游戏数值卡（校验不通过时拒绝保存，返回人话错误，不改动磁盘文件）。
#[tauri::command]
pub async fn game_balance_save(
    app: tauri::AppHandle,
    project: String,
    notes: String,
    params: Vec<crate::game_balance::BalanceParam>,
) -> Result<crate::game_balance::GameBalanceState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::game_balance::save_game_balance(&dir, &notes, params)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "game",
            &format!("保存小游戏数值卡（{} 个参数）", state.params.len()),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("保存数值卡异常: {}", e))?
}

/// 读取小游戏流程进度（玩法设计卡 → 数值卡 → 玩法原型 → 界面/HUD → 验收清单）。
#[tauri::command]
pub async fn game_flow_state(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::game_balance::GameFlowState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_balance::game_flow_state(&dir)
    })
    .await
    .map_err(|e| format!("读取小游戏流程进度异常: {}", e))?
}

/// 读取小游戏专项检查（7 项专项检查含渲染与画质、技能机制 + 3 类产物证据 + 类型玩法指南，全程本机只读扫描）。
#[tauri::command]
pub async fn game_special_read(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::game_special::GameSpecialState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_special::game_special_state(&dir)
    })
    .await
    .map_err(|e| format!("读取小游戏专项检查异常：{}；请重试。", e))?
}

/// 标记小游戏专项检查（通过 / 未通过 / 待验收 + 备注），只写项目 `.forge/game-special.json`。
#[tauri::command]
pub async fn game_special_mark(
    app: tauri::AppHandle,
    project: String,
    id: String,
    status: String,
    note: Option<String>,
) -> Result<crate::game_special::GameSpecialState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::game_special::mark_check(&dir, &id, &status, note.as_deref())?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "game",
            &format!(
                "更新小游戏专项检查：{} → {}（{}/{} 通过）",
                id, status, state.pass_count, state.total
            ),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("保存小游戏专项检查异常：{}；请重试。", e))?
}

/// 登记或清空小游戏产物证据（只接受当前项目目录内存在的文件，拒绝项目外路径与 `..`）。
#[tauri::command]
pub async fn game_special_attach_evidence(
    app: tauri::AppHandle,
    project: String,
    id: String,
    path: String,
) -> Result<crate::game_special::GameSpecialState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_special::attach_evidence(&dir, &id, &path)
    })
    .await
    .map_err(|e| format!("登记小游戏产物证据异常：{}；请重试。", e))?
}

/// 切换小游戏类型（休闲 / 放置 / 塔防等），用于匹配对应的检查清单与常见坑。
#[tauri::command]
pub async fn game_special_set_genre(
    app: tauri::AppHandle,
    project: String,
    genre: String,
) -> Result<crate::game_special::GameSpecialState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_special::set_genre(&dir, &genre)
    })
    .await
    .map_err(|e| format!("切换小游戏类型异常：{}；请重试。", e))?
}

/// 读取豆包生图配置状态（只回是否已配置与模型名，绝不回传 API Key）。
#[tauri::command]
pub async fn asset_library_doubao_status(
    app: tauri::AppHandle,
) -> Result<serde_json::Value, String> {
    let cfg = crate::config::load(&app);
    Ok(crate::game_asset_library::doubao_status(&cfg))
}

/// 保存豆包生图 API Key / 模型（只写本机 0600 配置，日志与界面不回显 Key）。
#[tauri::command]
pub async fn asset_library_set_doubao(
    app: tauri::AppHandle,
    api_key: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    base_url: Option<String>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut cfg = crate::config::load(&app2);
        let provider = provider
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| s == "doubao" || s == "local")
            .unwrap_or_else(|| {
                cfg.image_provider
                    .as_deref()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| s == "doubao" || s == "local")
                    .unwrap_or_else(|| "doubao".to_string())
            });
        cfg.image_provider = Some(provider.clone());
        if let Some(k) = api_key {
            let k = k.trim().to_string();
            if provider == "local" {
                cfg.local_image_api_key = if k.is_empty() { None } else { Some(k) };
            } else {
                cfg.doubao_api_key = if k.is_empty() { None } else { Some(k) };
            }
        }
        if let Some(m) = model {
            let m = m.trim().to_string();
            if provider == "local" {
                cfg.local_image_model = if m.is_empty() { None } else { Some(m) };
            } else {
                cfg.doubao_model = if m.is_empty() { None } else { Some(m) };
            }
        }
        if let Some(b) = base_url {
            let b = b.trim().to_string();
            cfg.local_image_base_url = if b.is_empty() { None } else { Some(b) };
        }
        crate::config::save(&app2, &cfg)?;
        app2.state::<crate::logger::Logger>().log(
            "INFO",
            "assets",
            "已保存图像生成配置（API Key 不回显、不写日志）",
        );
        Ok(crate::game_asset_library::doubao_status(&cfg))
    })
    .await
    .map_err(|e| format!("保存图像生成配置异常：{}；请重试。", e))?
}

/// 代码页「一键部署」状态：是否已配置 WorkBuddy 云服务 Key、环境、上次部署记录（`.forge/deploy.json`）。
/// Key 只回是否已配置，绝不回传原文；没有项目时不报错（只回配置状态 + record=null）。
#[tauri::command]
pub fn workbuddy_deploy_state(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let c = config::load(&app);
    let record = project_dir(&app, &project)
        .ok()
        .and_then(|dir| crate::cloud_deploy::read_record(&dir));
    Ok(serde_json::json!({
        "configured": crate::cloud_deploy::is_configured(&c),
        "env": crate::cloud_deploy::normalize_env(c.workbuddy_deploy_env.as_deref()),
        "record": record,
    }))
}

/// 保存 WorkBuddy 云服务部署配置（API Key 只写本机 0600 配置，不回显、不写日志）。
/// `api_key` 传 None = 保持原 Key 不变；传空串 = 清除 Key。
#[tauri::command]
pub fn workbuddy_deploy_set_config(
    app: tauri::AppHandle,
    api_key: Option<String>,
    env: Option<String>,
) -> Result<serde_json::Value, String> {
    let mut c = cfg(&app);
    if let Some(k) = api_key {
        let k = k.trim().to_string();
        c.workbuddy_deploy_api_key = if k.is_empty() { None } else { Some(k) };
    }
    if let Some(e) = env {
        c.workbuddy_deploy_env = Some(crate::cloud_deploy::normalize_env(Some(&e)).to_string());
    }
    config::save(&app, &c)?;
    app.state::<crate::logger::Logger>()
        .log("INFO", "deploy", "已保存 WorkBuddy 云服务部署配置（API Key 不回显、不写日志）");
    Ok(serde_json::json!({
        "configured": crate::cloud_deploy::is_configured(&c),
        "env": crate::cloud_deploy::normalize_env(c.workbuddy_deploy_env.as_deref()),
    }))
}

/// 代码页「一键部署」：自动识别 / 构建静态站点 → 上传到 WorkBuddy 云服务（CloudStudio 沙箱）
/// → 生成分享链接并写 `.forge/deploy.json`。长耗时（构建 + 上传 + 等待沙箱），走 spawn_blocking。
#[tauri::command]
pub async fn workbuddy_deploy(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::cloud_deploy::DeployRecord, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::path_ext::extend_process_path();
        let dir = project_dir(&app2, &project)?;
        let app_cfg = crate::config::load(&app2);
        let cfg = crate::cloud_deploy::config_from(&app_cfg);
        let logger = app2.state::<crate::logger::Logger>();
        logger.log_for(&dir, "INFO", "deploy", "一键部署：开始构建并上传到 WorkBuddy 云服务");
        match crate::cloud_deploy::deploy(&dir, &cfg) {
            Ok(rec) => {
                logger.log_for(
                    &dir,
                    "INFO",
                    "deploy",
                    &format!(
                        "一键部署完成：{}（工作空间 {}，校验可访问={}）",
                        if rec.share_link.is_empty() { &rec.data_plane } else { &rec.share_link },
                        rec.space_key,
                        rec.verified
                    ),
                );
                Ok(rec)
            }
            Err(e) => {
                logger.log_for(&dir, "WARN", "deploy", &format!("一键部署失败：{}", e));
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| format!("一键部署异常：{}；请重试。", e))?
}

/// 读取小游戏美术资产库状态（风格令牌 / 分类资产 / 预览 / 流程进度 / 提示词预览）。
#[tauri::command]
pub async fn asset_library_state(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let app_cfg = crate::config::load(&app2);
        let doubao = crate::game_asset_library::doubao_config_from(&app_cfg);
        crate::game_asset_library::library_state_with_doubao(&dir, doubao.as_ref())
    })
    .await
    .map_err(|e| format!("读取小游戏美术资产库异常：{}；请重试。", e))?
}

/// 选择 / 切换美术风格预设（复用设计规范预设令牌；变更后已有资产标记为待重生成）。
#[tauri::command]
pub async fn asset_library_set_style(
    app: tauri::AppHandle,
    project: String,
    preset_id: String,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let cfg = presets_config_dir(&app2).ok();
        let state = crate::game_asset_library::set_style(&dir, &preset_id, cfg.as_deref())?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!("切换美术风格：{}（待重生成 {} 个）", preset_id, state.stale),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("保存美术风格异常：{}；请重试。", e))?
}

/// 资产生成前先归类：让 Claude 读玩法设计卡 / 上传文档，输出项目专属资产计划并落盘
/// `.forge/game-asset-plan.json`（之后 `generate_assets_with_doubao` 按该计划生成）。
fn asset_plan_blocking(
    app: &tauri::AppHandle,
    dir: &std::path::Path,
    channel: &Channel<StreamEvent>,
    quiet: bool,
) -> Result<crate::game_asset_plan::AssetPlan, String> {
    let logger = app.state::<crate::logger::Logger>();
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref()).map_err(|_| {
        "未找到 Claude Code CLI，无法自动归类资产；将回退到按类型的默认资产模板。".to_string()
    })?;
    if !quiet {
        let _ = channel.send(StreamEvent::Notice {
            message: "正在按玩法设计卡 / 上传文档归类需要生成的资产（角色 / 场景 / 道具 / 界面 / 动画 / 音效）…"
                .to_string(),
        });
    }
    let base = crate::game_asset_plan::build_plan_prompt(dir);
    let mut last_err = String::new();
    for attempt in 1..=2u32 {
        let prompt = if attempt == 1 {
            base.clone()
        } else {
            format!(
                "{}\n\n【上一轮没有返回可解析的资产规划 JSON；请只输出一个 JSON 对象，不要解释、不要 Markdown 代码块】",
                base
            )
        };
        let (_session, raw) = claude_runner::run_chat_collect(
            &bin,
            &dir.to_string_lossy(),
            &prompt,
            c.model.as_deref(),
            Some(("assets", &dir.to_string_lossy())),
            channel,
        )?;
        match crate::game_asset_plan::parse_plan(&raw) {
            Some(p) => {
                let genre = crate::game_pose::project_genre(dir);
                let plan = crate::game_asset_plan::normalize_plan(p, genre);
                if plan.items.is_empty() {
                    last_err = "规划里没有任何有效资产条目".to_string();
                    continue;
                }
                crate::game_asset_plan::write_plan(dir, &plan)?;
                let summary = crate::game_asset_plan::counts_summary(&plan);
                logger.log_for(
                    dir,
                    "INFO",
                    "assets",
                    &format!("资产归类完成（{}）：{}", plan.summary, summary),
                );
                let _ = channel.send(StreamEvent::Notice {
                    message: format!("资产归类完成：{}（{}）", summary, plan.summary),
                });
                return Ok(plan);
            }
            None => last_err = "Claude 返回的不是可解析的资产规划 JSON".to_string(),
        }
    }
    Err(format!("资产归类未通过（2 轮）：{}", last_err))
}

/// 资产生成前先归类：按玩法设计卡 / 上传文档生成项目专属资产计划（`.forge/game-asset-plan.json`）。
#[tauri::command]
pub async fn asset_library_plan(
    app: tauri::AppHandle,
    project: String,
    channel: Channel<StreamEvent>,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        asset_plan_blocking(&app2, &dir, &channel, false)?;
        let app_cfg = crate::config::load(&app2);
        let doubao = crate::game_asset_library::doubao_config_from(&app_cfg);
        let state = crate::game_asset_library::library_state_with_doubao(&dir, doubao.as_ref())?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!(
                "资产归类完成：{}",
                state
                    .plan
                    .as_ref()
                    .map(crate::game_asset_plan::counts_summary)
                    .unwrap_or_else(|| "0 项".to_string())
            ),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("资产规划异常：{}；请重试。", e))?
}

/// 按当前风格生成资产清单与预览 SVG（产物写入 `.forge/game-asset-previews/` 并过非空白 / 非占位校验）。
#[tauri::command]
pub async fn asset_library_generate(
    app: tauri::AppHandle,
    project: String,
    categories: Option<Vec<String>>,
    preset_id: Option<String>,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let cfg = presets_config_dir(&app2).ok();
        let app_cfg = crate::config::load(&app2);
        let doubao = crate::game_asset_library::doubao_config_from(&app_cfg);
        let state = crate::game_asset_library::generate_assets_with_doubao(
            &dir,
            categories,
            preset_id,
            cfg.as_deref(),
            doubao.as_ref(),
        )?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!("生成小游戏美术资产：{} 个", state.total),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("生成美术资产异常：{}；请重试。", e))?
}

/// 单独重新生成某个资产（只更新该资产预览，不影响其它资产与已有 UI 产物）。
#[tauri::command]
pub async fn asset_library_regenerate(
    app: tauri::AppHandle,
    project: String,
    id: String,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let app_cfg = crate::config::load(&app2);
        let doubao = crate::game_asset_library::doubao_config_from(&app_cfg);
        crate::game_asset_library::regenerate_asset_with_doubao(&dir, &id, doubao.as_ref())
    })
    .await
    .map_err(|e| format!("重新生成美术资产异常：{}；请重试。", e))?
}

/// 按指定的骨架运动（工具箱「骨架运动图鉴」动作 id）重新生成单个资产；
/// `motion_id` 留空 = 清空骨架运动参考（AI 自生成 / 跟随项目已选）。
#[tauri::command]
pub async fn asset_library_regenerate_with_motion(
    app: tauri::AppHandle,
    project: String,
    id: String,
    motion_id: Option<String>,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let app_cfg = crate::config::load(&app2);
        let doubao = crate::game_asset_library::doubao_config_from(&app_cfg);
        let state = crate::game_asset_library::regenerate_asset_with_motion(
            &dir,
            &id,
            doubao.as_ref(),
            motion_id.as_deref(),
        )?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!(
                "按骨架运动重新生成资产：{}（{}）",
                id,
                motion_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("AI 自生成")
            ),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("按骨架运动重新生成资产异常：{}；请重试。", e))?
}

/// 登记或更新手动资产（名称 / 分类 / 来源 / 用途 / 关联数值卡或角色配置 / 项目内文件）。
#[tauri::command]
pub async fn asset_library_save_asset(
    app: tauri::AppHandle,
    project: String,
    asset: crate::game_asset_library::AssetInput,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::game_asset_library::save_asset(&dir, asset)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!("登记小游戏资产：{} 个", state.total),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("保存美术资产登记异常：{}；请重试。", e))?
}

/// 从资产登记表移除一个资产（不删除任何文件）。
#[tauri::command]
pub async fn asset_library_remove_asset(
    app: tauri::AppHandle,
    project: String,
    id: String,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_asset_library::remove_asset(&dir, &id)
    })
    .await
    .map_err(|e| format!("移除美术资产登记异常：{}；请重试。", e))?
}

/// 确认 / 取消确认资产（`ids` 为空 = 全部）；确认后 UI 生成门槛才打开。
#[tauri::command]
pub async fn asset_library_confirm(
    app: tauri::AppHandle,
    project: String,
    ids: Option<Vec<String>>,
    confirmed: bool,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::game_asset_library::confirm_assets(&dir, ids, confirmed)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!(
                "{}美术资产：已确认 {}/{}",
                if confirmed { "确认" } else { "取消确认" },
                state.confirmed,
                state.total
            ),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("更新资产确认状态异常：{}；请重试。", e))?
}

/// 自动确认画面质检合格的资产（跳过待重生成与有阻断项：分辨率过低 / 过糊 / 没有可用动作帧）。
#[tauri::command]
pub async fn asset_library_confirm_ready(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::game_asset_library::confirm_ready_assets(&dir)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!(
                "自动确认合格美术资产：已确认 {}/{}（{} 个仍待确认）",
                state.confirmed, state.total, state.unconfirmed
            ),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("自动确认合格资产异常：{}；请重试。", e))?
}

/// 一键透明底抠图：把现有角色 / 怪物 / 道具 / 动作 / 特效资产抠成透明 PNG（生成资产原地透明化并备份 -raw，手动素材另存 -cut 不覆盖原图）。
#[tauri::command]
pub async fn asset_library_cutout_all(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::game_asset_library::cutout_all_assets(&dir)?;
        let transparent = state
            .assets
            .iter()
            .filter(|a| matches!(a.category.as_str(), "character" | "prop" | "animation") && !a.is_video)
            .count();
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!("透明底抠图完成（{} 个角色 / 道具 / 动作 / 特效资产已检查）", transparent),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("透明底抠图异常：{}；请重试。", e))?
}

/// 给资产导入本机动画全过程视频（mp4 / webm / mov / m4v）：复制到项目 `.forge/game-asset-previews/`，
/// 同名自动另存，不覆盖、不删除源文件；绑定到已有资产（不动图片与确认状态）或新建视频资产。
#[tauri::command]
pub async fn asset_library_import_video(
    app: tauri::AppHandle,
    project: String,
    id: Option<String>,
    source_path: Option<String>,
    name: Option<String>,
    actions: Option<String>,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let src = source_path.as_deref().map(str::trim).unwrap_or("");
        if src.is_empty() {
            return Err("没有选择视频文件：请在本机选择一个 mp4 / webm / mov 动画视频后再导入。".to_string());
        }
        let rel = crate::game_asset_library::import_asset_video(&dir, id.as_deref(), src)?;
        let state = match id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(target) => crate::game_asset_library::set_asset_video(&dir, target, &rel)?,
            None => crate::game_asset_library::create_video_asset(
                &dir,
                name.as_deref().unwrap_or(""),
                actions.as_deref().unwrap_or("skill, ult"),
                &rel,
            )?,
        };
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!("导入资产视频：{}", rel),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("导入资产视频异常：{}；请重试。", e))?
}

/// 从精灵图切帧生成 / 重新生成动画资产的全过程演示动图（APNG）；
/// `rows` / `cols` / `fps` 可选手动覆盖自动网格识别。
#[tauri::command]
pub async fn asset_library_build_demo(
    app: tauri::AppHandle,
    project: String,
    id: String,
    rows: Option<u32>,
    cols: Option<u32>,
    fps: Option<u32>,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let opts = crate::game_anim_demo::DemoOptions { rows, cols, fps };
        let state = crate::game_asset_library::rebuild_asset_demo(&dir, &id, &opts)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!("生成资产演示动图：{}", id),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("生成资产演示动图异常：{}；请重试。", e))?
}

/// 绑定 / 替换 / 解绑资产的全过程演示视频（只改登记表 `video` 字段，不动图片与文件）。
#[tauri::command]
pub async fn asset_library_set_video(
    app: tauri::AppHandle,
    project: String,
    id: String,
    video: Option<String>,
) -> Result<crate::game_asset_library::AssetLibraryState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_asset_library::set_asset_video(&dir, &id, video.as_deref().unwrap_or(""))
    })
    .await
    .map_err(|e| format!("更新资产视频异常：{}；请重试。", e))?
}

/// 核对最终代码是否体现动作与反馈：扫描前端源码，检查动画资产引用、英雄技能 / 攻击动作、
/// 独立特效层、怪物受击动作与特效、音效、命中反馈（只读本机项目源码，不联网、不改文件）。
#[tauri::command]
pub async fn game_action_code_check(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::game_skill::CodeActionReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::game_skill::code_action_report(&dir))
    })
    .await
    .map_err(|e| format!("核对代码动作落地异常：{}；请重试。", e))?
}

/// 读取工具箱「骨架运动图鉴」：火柴人骨架动作目录（关键帧关节坐标 + 动作提示词 + 参考体系）。
#[tauri::command]
pub fn motion_atlas_list() -> crate::motion_atlas::MotionAtlas {
    crate::motion_atlas::atlas()
}

/// 读取项目已选的骨架运动参考（`.forge/motion-refs.json`）。
#[tauri::command]
pub async fn motion_atlas_state(
    app: tauri::AppHandle,
    project: Option<String>,
) -> Result<Vec<String>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(project) = project.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Vec::new());
        };
        let dir = project_dir(&app2, project)?;
        Ok(crate::motion_atlas::selected_ids(&dir))
    })
    .await
    .map_err(|e| format!("读取骨架运动参考异常：{}；请重试。", e))?
}

/// 保存项目已选的骨架运动参考（用于生成英雄动作 / 技能帧时注入火柴人骨架运动提示词）。
#[tauri::command]
pub async fn motion_atlas_set_refs(
    app: tauri::AppHandle,
    project: String,
    motion_ids: Vec<String>,
) -> Result<Vec<String>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let saved = crate::motion_atlas::set_selected(&dir, &motion_ids)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "assets",
            &format!("保存骨架运动参考：{}", if saved.is_empty() { "清空".to_string() } else { saved.join(", ") }),
        );
        Ok(saved)
    })
    .await
    .map_err(|e| format!("保存骨架运动参考异常：{}；请重试。", e))?
}

/// 代码动作核对缺失项回填提示词（只生成本地文本，不自动发送）。
#[tauri::command]
pub fn game_action_code_fix_prompt(report: crate::game_skill::CodeActionReport) -> Result<String, String> {
    if report.missing.is_empty() {
        return Err("代码动作核对已全部通过，没有需要回填的缺失项。".to_string());
    }
    let mut lines = vec![
        crate::need_first::lead(
            "代码动作落地（小游戏）",
            "先列出本步需要的模块 / 动作状态机 / 物理引擎 / 特效 / 音效 / 已确认资产引用，对照缺失项逐项补齐",
        )
        .trim_end()
        .to_string(),
        "【小游戏代码动作落地 · 缺失项回填】".to_string(),
        format!("以下 {} 项未在最终代码中体现，请逐项补齐：", report.missing.len()),
    ];
    for (i, c) in report.checks.iter().filter(|c| !c.ok).enumerate() {
        lines.push(format!("{}. {}：{}", i + 1, c.label, c.detail));
        lines.push(format!("   修复建议：{}", c.hint));
    }
    lines.push(String::new());
    lines.push("硬性要求：技能释放 = 英雄技能动作（精灵图固定网格逐帧 / 骨骼 clip）+ 独立特效层 + 音效；普攻劈砍 = 攻击动作 + 刀光 + 命中音效；怪物受击 = 受击动作 + 闪白 / 火花 / 击退 + 受击音效；命中帧触发 hitstop / 震屏 / 飘字；动画 / 音效资产从资产库已确认文件复制到运行目录并真实加载（加载失败回退代码占位），不要整张精灵图铺满当特效，也不要只在注释里写资产名。".to_string());
    Ok(lines.join("\n"))
}

/// 生成小游戏专项未完成项回填提示词（只预填对话输入框，不自动发送、不联网）。
#[tauri::command]
pub async fn game_special_fail_prompt(
    app: tauri::AppHandle,
    project: String,
    ids: Option<Vec<String>>,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::game_special::fail_prompt(&dir, ids.as_deref())
    })
    .await
    .map_err(|e| format!("生成小游戏专项回填提示词异常：{}；请重试。", e))?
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
                task_context_id: format!("verify-issue-{}-{}", i + 1, chrono::Local::now().timestamp_millis()),
                locations: crate::verification::extract_locations(msg),
                recent_changes: Vec::new(),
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
                task_context_id: format!("{}-{}", c.id, chrono::Local::now().timestamp_millis()),
                locations: crate::verification::extract_locations(&c.detail),
                recent_changes: Vec::new(),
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
        recent_errors: Vec::new(),
        updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };
    // 项目验收失败同样附加最近 JS 错误片段（脱敏后），诊断包里可直接看到上下文
    let errors = crate::diagnostics::read_js_errors(dir);
    let excerpt = crate::diagnostics::recent_error_excerpt(&errors, 8);
    let _ = crate::verification::attach_recent_errors(dir, js_error_excerpt_lines(&excerpt));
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
        let c = cfg(&app2);
        crate::terminal::run_plan_with(&dir, &key, c.godot_path.as_deref())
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
    input: Option<String>,
) -> Result<crate::video_tool::VideoInfo, String> {
    let summary = crate::tool_contract::summarize_text_arg("input", input.as_deref());
    let input = crate::tool_contract::require_non_empty_string(
        "video_parse",
        "input",
        input,
        &summary,
        "请粘贴分享链接或整段分享文案",
        "请先粘贴有效的分享链接 / 分享文案再点解析。",
    )?;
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
        crate::jobs::bind_output_dir(&task.id, &crate::video_tool::default_export_dir());
        let res = crate::tasks::with_current_task(&task.id, || crate::video_tool::parse(&app2, &input));
        match &res {
            Ok(_) => {
                let _ = crate::tasks::finish(&app2, &task.id, "解析完成");
            }
            Err(e) => {
                let _ = crate::tasks::fail(&app2, &task.id, e);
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
    info: Option<serde_json::Value>,
    channel: Channel<crate::video_tool::VideoEvent>,
) -> Result<serde_json::Value, String> {
    let summary = crate::tool_contract::summarize_fields(&[(
        "info",
        info.clone().unwrap_or(serde_json::Value::Null),
    )]);
    let info = crate::tool_contract::require_object_arg::<crate::video_tool::VideoInfo>(
        "video_export",
        "info",
        info,
        &summary,
        "还没有解析结果，无法导出",
        "info 为短视频解析结果对象（platform / title / sourceUrl / resolvedUrl 等字段）",
        "请先解析分享链接，拿到解析信息后再导出。",
    )?;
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
        crate::jobs::bind_output_dir(&head.id, &crate::video_tool::default_export_dir());
        let res = crate::tasks::with_current_task(&head.id, || crate::video_tool::export(&app2, &info, Some(&channel)));
        match &res {
            Ok(v) => {
                if let Some(dir) = v.get("dir").and_then(|d| d.as_str()) {
                    crate::jobs::bind_output_dir(&head.id, dir);
                }
                let _ = crate::tasks::finish(&app2, &head.id, "导出完成");
            }
            Err(e) => {
                let _ = crate::tasks::fail(&app2, &head.id, e);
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
pub async fn video_history_detail(path: Option<String>) -> Result<serde_json::Value, String> {
    let summary = crate::tool_contract::summarize_text_arg("path", path.as_deref());
    let path = crate::tool_contract::require_non_empty_string(
        "video_history_detail",
        "path",
        path,
        &summary,
        "缺少视频的本地路径",
        "请先从导出历史里选中一个视频。",
    )?;
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::history_detail(&path))
        .await
        .map_err(|e| format!("生成视频解析异常: {}", e))?
}

/// 旧导出 / 未拆解视频的点击「解析」：提取关键帧 + 本地语音转写 + Claude 分析，
/// 生成「视频讲了什么 / 技术点与手法」的 Markdown 视频拆解报告并缓存。
#[tauri::command]
pub async fn video_history_parse(
    app: tauri::AppHandle,
    path: Option<String>,
    channel: Channel<crate::video_tool::VideoEvent>,
) -> Result<serde_json::Value, String> {
    let summary = crate::tool_contract::summarize_text_arg("path", path.as_deref());
    let path = crate::tool_contract::require_non_empty_string(
        "video_history_parse",
        "path",
        path,
        &summary,
        "缺少已导出视频的本地路径",
        "请先从导出历史里选中一个视频。",
    )?;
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
        crate::jobs::bind_output_dir(&task.id, &crate::video_tool::default_export_dir());
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::parse_local_history(&app2, &path, Some(&channel))
        });
        match &res {
            Ok(v) => {
                if let Some(dir) = v.get("dir").and_then(|d| d.as_str()) {
                    crate::jobs::bind_output_dir(&task.id, dir);
                }
                let _ = crate::tasks::finish(&app2, &task.id, "视频拆解报告已生成");
            }
            Err(e) => {
                let _ = crate::tasks::fail(&app2, &task.id, e);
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
    prompt: Option<String>,
    aspect: Option<String>,
    quality: Option<String>,
    mode: Option<String>,
    seconds: Option<f32>,
    fps: Option<u32>,
    device: Option<String>,
    rig: Option<bool>,
    style: Option<String>,
    direct: Option<bool>,
    channel: Channel<crate::blender_tool::BlenderEvent>,
) -> Result<serde_json::Value, String> {
    let summary = format!(
        "{}; aspect={}; quality={}; mode={}",
        crate::tool_contract::summarize_text_arg("prompt", prompt.as_deref()),
        aspect.as_deref().unwrap_or("null"),
        quality.as_deref().unwrap_or("null"),
        mode.as_deref().unwrap_or("null"),
    );
    let prompt = crate::tool_contract::require_non_empty_string(
        "blender_generate",
        "prompt",
        prompt,
        &summary,
        "请先描述要生成的 3D 场景或动画",
        "请在输入框里填写场景描述后再点生成。",
    )?;
    let aspect = crate::tool_contract::require_non_empty_string(
        "blender_generate",
        "aspect",
        aspect,
        &summary,
        "缺少画面比例",
        "请选择 9:16 / 16:9 等画面比例后再生成。",
    )?;
    let quality = crate::tool_contract::require_non_empty_string(
        "blender_generate",
        "quality",
        quality,
        &summary,
        "缺少渲染质量档位",
        "请选择 standard / high 等渲染质量后再生成。",
    )?;
    let mode = crate::tool_contract::require_non_empty_string(
        "blender_generate",
        "mode",
        mode,
        &summary,
        "缺少渲染模式",
        "请选择 still / video 等渲染模式后再生成。",
    )?;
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
        crate::jobs::bind_output_dir(&task.id, &crate::blender_tool::default_output_dir());
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::blender_tool::generate(
                &app2, &prompt, &aspect, &quality, &mode, seconds, fps, &device, rig, &style, direct, &channel,
            )
        });
        match &res {
            Ok(w) => {
                crate::jobs::bind_output_dir(&task.id, &w.dir);
                let _ = crate::tasks::finish(&app2, &task.id, &format!("3D 作品已生成：{}", w.title));
                Ok(serde_json::to_value(w).unwrap_or_default())
            }
            Err(e) => {
                let _ = crate::tasks::fail(&app2, &task.id, e);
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

/// 工具库 · Blender 动捕动作质量门禁：状态 / 七项检查项 / 默认阈值。
#[tauri::command]
pub async fn animation_gate_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::animation_gate::state(&app2))
        .await
        .map_err(|e| format!("读取动作质量门禁状态异常: {}", e))
}

/// 工具库 · Blender 动捕动作质量门禁：跑七项本地检查并写 HTML 报告。
#[tauri::command]
pub async fn animation_gate_check(
    app: tauri::AppHandle,
    config: crate::animation_gate::QualityGateConfig,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::animation_gate::check(&app2, config))
        .await
        .map_err(|e| format!("动画质量检查异常: {}", e))?
        .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理检查结果异常: {}", e)))
}

/// 工具库 · Blender 动捕动作质量门禁：检查通过后导入 BVH → 重定向 → 烘焙 → 导出。
#[tauri::command]
pub async fn animation_gate_export(
    app: tauri::AppHandle,
    config: crate::animation_gate::QualityGateConfig,
    allow_warn: Option<bool>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    let allow_warn = allow_warn.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || crate::animation_gate::export(&app2, config, allow_warn))
        .await
        .map_err(|e| format!("动画导出异常: {}", e))?
        .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理导出结果异常: {}", e)))
}

/// 工具库 · Blender 动捕动作质量门禁：一键入口，按配置跑完整本地配方。
/// `export=false` 只跑七项检查并写报告；`export=true` 在检查通过后重定向烘焙并导出。
/// 长命令必须 async + spawn_blocking，绝不在 UI 主线程等 Blender。
#[tauri::command]
pub async fn run_blender_quality_gate(
    app: tauri::AppHandle,
    config: crate::animation_gate::QualityGateConfig,
    export: Option<bool>,
    allow_warn: Option<bool>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    let do_export = export.unwrap_or(false);
    let allow_warn = allow_warn.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        if do_export {
            crate::animation_gate::export(&app2, config, allow_warn)
        } else {
            crate::animation_gate::check(&app2, config)
        }
    })
    .await
    .map_err(|e| format!("动画质量闸门执行异常: {}", e))?
    .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理闸门结果异常: {}", e)))
}

/// 工具库 · Blender 动捕动画质量闸门：只读载入本地 HTML 报告（供 sandbox iframe 预览）。
#[tauri::command]
pub async fn animation_gate_report_html(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::animation_gate::read_report_html(&path))
        .await
        .map_err(|e| format!("读取质量报告异常: {}", e))?
}

/// 工具库 · 质量报告阻断项摘要：读取本机结果 JSON，归一成期望 / 实际 / 证据 / 修复建议四栏。
/// 只读报告，不修改用户文件；返回是否可继续、严重级别与逐项处理状态。
#[tauri::command]
pub async fn blocker_report_summary(
    app: tauri::AppHandle,
    path: String,
) -> Result<crate::blocker_review::BlockerSummary, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::blocker_review::report_summary(&app2, &path))
        .await
        .map_err(|e| format!("读取质量报告阻断项失败：{}；请检查报告路径或重新生成报告。", e))?
}

/// 从工具页当前结果直接生成摘要（工具页点「阻断项摘要」时不需要先落盘）。
#[tauri::command]
pub async fn blocker_result_summary(
    app: tauri::AppHandle,
    result: serde_json::Value,
) -> Result<crate::blocker_review::BlockerSummary, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::blocker_review::inline_summary(&app2, result))
        .await
        .map_err(|e| format!("整理质量报告阻断项失败：{}；请重新运行质量检查。", e))?
}

/// 逐项标记已处理 / 未处理；只写应用配置目录，原报告保持只读。
#[tauri::command]
pub async fn blocker_mark_handled(
    app: tauri::AppHandle,
    id: String,
    handled: bool,
) -> Result<crate::blocker_review::BlockerSummary, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::blocker_review::mark_handled(&app2, &id, handled))
        .await
        .map_err(|e| format!("保存阻断项处理状态失败：{}；请重试。", e))?
}

/// 一键定位：只打开 Forge 自己生成的报告 / 结果文件，拒绝任意路径。
/// 与普通本地产物共用同一套安全打开 / 短别名 / 结构化失败恢复入口。
#[tauri::command]
pub async fn blocker_open_evidence(
    app: tauri::AppHandle,
    path: String,
) -> Result<crate::local_artifact::ArtifactOpenResult, String> {
    let app2 = app.clone();
    let raw_path = path.clone();
    let target = tauri::async_runtime::spawn_blocking(move || crate::blocker_review::resolve_artifact(&path))
        .await
        .map_err(|e| format!("校验证据路径失败：{}", e))?
        .map_err(|msg| {
            let code = if msg.contains("权限") {
                "permission_denied"
            } else if msg.contains("太长") || msg.contains("过长") {
                "path_too_long"
            } else if msg.contains("特殊字符") || msg.contains("控制字符") {
                "special_chars"
            } else if msg.contains("找不到产物") || msg.contains("不存在") {
                "not_found"
            } else if msg.contains("拒绝打开") || msg.contains("不是 Forge") {
                "not_allowed"
            } else {
                "invalid_path"
            };
            crate::local_artifact::failure_json(code, &msg, &raw_path)
        })?;
    let alias_dir = artifact_alias_dir(&app2);
    let shown = target.to_string_lossy().to_string();
    let result = tauri::async_runtime::spawn_blocking(move || {
        crate::local_artifact::open_artifact_with_alias_dir(&shown, alias_dir.as_deref())
    })
    .await
    .map_err(|e| format!("打开证据文件异常：{}", e))?
    .map_err(|f| f.to_json())?;
    let logger = app2.state::<crate::logger::Logger>();
    logger.log("INFO", "blocker-review", &format!("打开质量报告证据：{}", result.path));
    Ok(result)
}

/// 复制单条阻断项的证据摘要（期望 / 实际 / 证据 / 建议）。
#[tauri::command]
pub async fn blocker_evidence_text(
    summary: crate::blocker_review::BlockerSummary,
    id: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blocker_review::clipboard_text(&summary, &id))
        .await
        .map_err(|e| format!("整理证据摘要失败：{}", e))?
}

/// 生成定向重验提示词，只复制到剪贴板，不自动发送、不联网。
#[tauri::command]
pub async fn blocker_recheck_prompt(
    summary: crate::blocker_review::BlockerSummary,
    id: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blocker_review::recheck_prompt(&summary, &id))
        .await
        .map_err(|e| format!("生成重新验收提示词失败：{}", e))?
}

/// 生成「应用建议修复」提示词：期望 / 实际 / 证据 / 建议修复，只复制到剪贴板，不自动发送、不联网。
#[tauri::command]
pub async fn blocker_fix_prompt(
    summary: crate::blocker_review::BlockerSummary,
    id: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blocker_review::fix_prompt(&summary, &id))
        .await
        .map_err(|e| format!("生成建议修复提示词失败：{}；请重试。", e))?
}

/// 阻断项验收工作台：复跑单项检查（只读最新结果 JSON），自动返回更新后的摘要。
#[tauri::command]
pub async fn quality_rerun_check(
    app: tauri::AppHandle,
    summary: crate::blocker_review::BlockerSummary,
    id: String,
    result: Option<serde_json::Value>,
    path: Option<String>,
) -> Result<crate::quality::RerunCheckOutcome, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::quality::rerun_check(&app2, &summary, &id, result.as_ref(), path.as_deref())
    })
    .await
    .map_err(|e| format!("复跑单项检查失败：{}；请重试或重新运行质量检查。", e))?
}

/// 阻断项验收工作台：只读预览证据（截图 data URL 或报告 / 日志摘录）。
#[tauri::command]
pub async fn quality_evidence_preview(
    path: String,
) -> Result<crate::quality::EvidencePreview, String> {
    tauri::async_runtime::spawn_blocking(move || crate::quality::evidence_preview(&path))
        .await
        .map_err(|e| format!("读取证据预览失败：{}；请重试。", e))?
}

/// 阻断项验收工作台：生成可复制的本地修复摘要（期望 / 实际 / 证据 / 修复动作），不联网。
#[tauri::command]
pub async fn quality_fix_summary(
    summary: crate::blocker_review::BlockerSummary,
    id: Option<String>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::quality::fix_summary(&summary, id.as_deref()))
        .await
        .map_err(|e| format!("生成本地修复摘要失败：{}；请重试。", e))?
}

/// 原型 / UI 验收清单：读取项目 `.forge/checklist/state.json`，并附带可关联的原型 / UI 产物。
#[tauri::command]
pub async fn checklist_load(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::checklist::ChecklistState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checklist::load_checklist(&dir, &project)
    })
    .await
    .map_err(|e| format!("读取验收清单失败：{}；请重试，或重新选择项目。", e))?
}

/// 原型 / UI 验收清单：保存对话生成 / 手动生成的验收项（同 id 保留旧勾选状态，仅写本机项目）。
#[tauri::command]
pub async fn checklist_save(
    app: tauri::AppHandle,
    project: String,
    items: Vec<crate::checklist::ChecklistItem>,
    source: Option<String>,
    parse_error: Option<String>,
) -> Result<crate::checklist::ChecklistState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::checklist::save_checklist(&dir, &project, items, source, parse_error)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "checklist",
            &format!("保存验收清单：{} 项（来源 {}）", state.total, state.source),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("保存验收清单失败：{}；请重试。", e))?
}

/// 原型 / UI 验收清单：勾选通过 / 标记未通过 / 恢复待验收（只写本机项目状态文件）。
#[tauri::command]
pub async fn checklist_mark(
    app: tauri::AppHandle,
    project: String,
    id: String,
    checked: Option<bool>,
    status: Option<String>,
) -> Result<crate::checklist::ChecklistState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checklist::mark_item(&dir, &project, &id, checked, status)
    })
    .await
    .map_err(|e| format!("保存验收项状态失败：{}；请刷新清单后重试。", e))?
}

/// 原型 / UI 验收清单：列出项目内可关联的原型 / UI 设计稿 / 截图产物。
#[tauri::command]
pub async fn checklist_link_artifacts(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::checklist::ChecklistArtifacts, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checklist::link_artifacts(&dir, &project)
    })
    .await
    .map_err(|e| format!("扫描验收产物失败：{}；请重试。", e))?
}

/// 原型 / UI 验收清单：把一条验收项关联到项目内具体原型 / UI 文件或截图。
#[tauri::command]
pub async fn checklist_link_artifact(
    app: tauri::AppHandle,
    project: String,
    id: String,
    path: String,
) -> Result<crate::checklist::ChecklistState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checklist::link_artifact(&dir, &project, &id, &path)
    })
    .await
    .map_err(|e| format!("关联验收产物失败：{}；请重试。", e))?
}

/// 原型 / UI 验收清单：只读预览项目内产物（截图 data URL / HTML 与文本摘录）。
#[tauri::command]
pub async fn checklist_artifact_preview(
    app: tauri::AppHandle,
    project: String,
    path: String,
) -> Result<crate::checklist::ChecklistPreview, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checklist::artifact_preview(&dir, &path)
    })
    .await
    .map_err(|e| format!("预览验收产物失败：{}；请重试。", e))?
}

/// 原型 / UI 验收清单：生成「未通过项回填对话」提示词（只预填到输入框，不自动发送、不联网）。
#[tauri::command]
pub async fn checklist_fail_prompt(
    app: tauri::AppHandle,
    project: String,
    ids: Option<Vec<String>>,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checklist::fail_prompt(&dir, &project, ids.as_deref())
    })
    .await
    .map_err(|e| format!("生成未通过项回填提示词失败：{}；请重试。", e))?
}

/// 项目流程检查点：读取项目 `.forge/checkpoints/index.json` 时间线。
#[tauri::command]
pub async fn checkpoint_load(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::checkpoint::CheckpointState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checkpoint::load_state(&dir, &project)
    })
    .await
    .map_err(|e| format!("读取项目检查点失败：{}；请重试，或重新选择项目。", e))?
}

/// 项目流程检查点：在关键流程节点创建检查点（复制受管文件快照，记录工具产物与验收结论，仅写本机）。
#[tauri::command]
pub async fn checkpoint_create(
    app: tauri::AppHandle,
    project: String,
    kind: String,
    name: Option<String>,
    note: Option<String>,
    artifacts: Option<Vec<crate::checkpoint::CheckpointArtifact>>,
) -> Result<crate::checkpoint::CheckpointState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let state = crate::checkpoint::create_checkpoint(
            &dir,
            &project,
            &kind,
            name.as_deref(),
            note.as_deref(),
            artifacts,
        )?;
        let latest = state.checkpoints.first();
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "checkpoint",
            &format!(
                "创建检查点：{}（{}，{} 个文件）",
                latest.map(|e| e.name.as_str()).unwrap_or("检查点"),
                latest.map(|e| e.kind_label.as_str()).unwrap_or(""),
                latest.map(|e| e.file_count).unwrap_or(0)
            ),
        );
        Ok(state)
    })
    .await
    .map_err(|e| format!("创建项目检查点失败：{}；请重试。", e))?
}

/// 项目流程检查点：给检查点命名（只改显示名，不动快照内容）。
#[tauri::command]
pub async fn checkpoint_rename(
    app: tauri::AppHandle,
    project: String,
    id: String,
    name: String,
) -> Result<crate::checkpoint::CheckpointState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checkpoint::rename_checkpoint(&dir, &project, &id, &name)
    })
    .await
    .map_err(|e| format!("重命名项目检查点失败：{}；请刷新列表后重试。", e))?
}

/// 项目流程检查点：恢复到指定节点（先自动保存「恢复前检查点」，再写回快照文件，绝不删除用户文件）。
#[tauri::command]
pub async fn checkpoint_restore(
    app: tauri::AppHandle,
    project: String,
    id: String,
) -> Result<crate::checkpoint::CheckpointRestore, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let result = crate::checkpoint::restore_checkpoint(&dir, &project, &id)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "checkpoint",
            &format!(
                "恢复检查点「{}」：写回 {} 个文件，恢复前检查点 {}",
                result.restored_name, result.restored_files, result.pre_restore_id
            ),
        );
        Ok(result)
    })
    .await
    .map_err(|e| format!("恢复项目检查点失败：{}；请刷新列表后重试。", e))?
}

/// 项目流程检查点：对比两个检查点的文件差异、产物与验收结论变化（只读本机索引）。
#[tauri::command]
pub async fn checkpoint_compare(
    app: tauri::AppHandle,
    project: String,
    from_id: String,
    to_id: String,
) -> Result<crate::checkpoint::CheckpointCompare, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::checkpoint::compare_checkpoints(&dir, &project, &from_id, &to_id)
    })
    .await
    .map_err(|e| format!("对比项目检查点失败：{}；请刷新列表后重试。", e))?
}

/// 本地验收清单中心：汇总原型 / UI / 角色 / 短视频 / 本地验收的本机质量结果。
/// 只读取本机报告，勾选状态单独写应用配置目录（0600），不修改 / 删除用户文件。
#[tauri::command]
pub async fn quality_report_load(
    app: tauri::AppHandle,
    project: String,
    video_result: Option<serde_json::Value>,
) -> Result<crate::quality_report::QualityReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::quality_report::collect(&app2, &dir, &project, video_result.as_ref())
    })
    .await
    .map_err(|e| format!("汇总本地验收清单失败：{}；请重试。", e))?
}

/// 本地验收清单：切换一项的已勾选 / 已处理状态（只写本机状态，不动原报告）。
#[tauri::command]
pub async fn quality_report_mark(
    app: tauri::AppHandle,
    project: String,
    id: String,
    checked: Option<bool>,
    handled: Option<bool>,
    video_result: Option<serde_json::Value>,
) -> Result<crate::quality_report::QualityReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::quality_report::update_item(
            &app2, &dir, &project, &id, checked, handled, video_result.as_ref(),
        )
    })
    .await
    .map_err(|e| format!("保存验收项状态失败：{}；请重试。", e))?
}

/// 重跑对应检查：只生成定向提示词，前端复制到剪贴板，不自动发送、不联网。
#[tauri::command]
pub async fn quality_report_rerun_prompt(
    report: crate::quality_report::QualityReport,
    id: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::quality_report::rerun_prompt(&report, &id))
        .await
        .map_err(|e| format!("生成重跑提示词失败：{}；请重试。", e))?
}

/// 工具库 · Blender / Sculta 动捕体检：检查项 / 默认阈值 / 本机依赖状态。
#[tauri::command]
pub async fn mocap_health_state() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::blender_quality_gate::state)
        .await
        .map_err(|e| format!("读取动捕体检状态异常: {}", e))
}

/// 工具库 · 动捕体检：只读检查 BVH/FBX，先报告风险再决定是否清理曲线。
#[tauri::command]
pub async fn mocap_health_check(
    config: crate::blender_quality_gate::HealthConfig,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blender_quality_gate::health_check(config))
        .await
        .map_err(|e| format!("动捕体检异常: {}", e))?
        .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理体检结果异常: {}", e)))
}

/// 工具库 · 动捕体检：生成清理脚本预览（曲线滤波 / 关键帧抽稀 / 足部锁定），不执行。
#[tauri::command]
pub async fn mocap_cleanup_preview(
    config: crate::blender_quality_gate::HealthConfig,
    filter_window: Option<u32>,
    key_stride: Option<u32>,
    lock_foot: Option<bool>,
    source_hash: String,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::blender_quality_gate::cleanup_preview(
            config,
            filter_window.unwrap_or(3),
            key_stride.unwrap_or(1),
            lock_foot.unwrap_or(false),
            source_hash,
        )
    })
    .await
    .map_err(|e| format!("生成清理脚本预览异常: {}", e))?
    .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理预览结果异常: {}", e)))
}

/// 工具库 · 动捕体检：只有用户确认预览后才执行清理，结果写到本机新目录。
#[tauri::command]
pub async fn mocap_cleanup_apply(
    config: crate::blender_quality_gate::HealthConfig,
    plan: crate::blender_quality_gate::CleanupPlan,
    confirm_token: String,
    source_hash: String,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::blender_quality_gate::cleanup_apply(config, plan, confirm_token, source_hash)
    })
    .await
    .map_err(|e| format!("执行动捕清理异常: {}", e))?
    .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理清理结果异常: {}", e)))
}

/// 工具库 · 动捕体检：把失败项整理成对话追问提示词（只含本机摘要，不上传）。
#[tauri::command]
pub async fn mocap_follow_up_prompt(result: serde_json::Value) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let r: crate::blender_quality_gate::HealthResult = serde_json::from_value(result)
            .map_err(|e| format!("体检结果格式异常：{}。请重新体检后再追问。", e))?;
        Ok(crate::blender_quality_gate::follow_up_prompt(&r))
    })
    .await
    .map_err(|e| format!("整理追问提示词异常: {}", e))?
}

/// 工具库 · 动捕体检：只读载入本地体检报告（供 sandbox iframe 预览）。
#[tauri::command]
pub async fn mocap_report_html(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::blender_quality_gate::read_report_html(&path))
        .await
        .map_err(|e| format!("读取体检报告异常: {}", e))?
}

/// 工具库 · Blender / Sculta 动捕质量闸门：四项检查 / 默认阈值 / 本机依赖。
#[tauri::command]
pub async fn motion_gate_state() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::motion_gate::state)
        .await
        .map_err(|e| format!("读取动捕质量闸门状态异常: {}", e))
}

/// 工具库 · 导入 BVH/FBX 后的本地质量检查报告（只读，不改用户文件）。
#[tauri::command]
pub async fn motion_gate_inspect(
    config: crate::motion_gate::GateConfig,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::motion_gate::inspect(config))
        .await
        .map_err(|e| format!("动捕质量检查异常: {}", e))?
        .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理检查结果异常: {}", e)))
}

/// 工具库 · 导入后处理路径：推荐清理 / 仅查看 / 重新导入。
#[tauri::command]
pub async fn motion_gate_apply(
    config: crate::motion_gate::GateConfig,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::motion_gate::apply_path(config))
        .await
        .map_err(|e| format!("执行动捕处理路径异常: {}", e))?
        .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理处理结果异常: {}", e)))
}

/// 工具库 · 导出前 pass/fail 质量卡片：失败项定位到骨骼与帧范围。
#[tauri::command]
pub async fn motion_gate_export(
    config: crate::motion_gate::GateConfig,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::motion_gate::export_gate(config))
        .await
        .map_err(|e| format!("导出前动捕质量检查异常: {}", e))?
        .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理导出门禁结果异常: {}", e)))
}

/// 工具库 · 把质量报告整理成可本地保存的纯文本。
#[tauri::command]
pub async fn motion_gate_summary(result: serde_json::Value) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let r: crate::motion_gate::GateResult = serde_json::from_value(result)
            .map_err(|e| format!("报告格式异常：{}。请重新检查后再试。", e))?;
        Ok(crate::motion_gate::summary_text(&r))
    })
    .await
    .map_err(|e| format!("整理动捕报告摘要异常: {}", e))?
}

/// 工具库 · BVH / GLB 动作导入质量闸门：检查目录与本机支持格式。
#[tauri::command]
pub async fn motion_import_gate_state() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::motion_import_gate::catalog)
        .await
        .map_err(|e| format!("读取动作导入闸门状态异常: {}", e))
}

/// 工具库 · 导入前体检：骨骼命名 / 帧率 / 根位移 / 跳跃 / 空帧（只读）。
#[tauri::command]
pub async fn motion_import_gate_inspect(
    config: crate::motion_import_gate::ImportGateConfig,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::motion_import_gate::inspect(config))
        .await
        .map_err(|e| format!("动作导入体检异常: {}", e))?
        .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理导入体检结果异常: {}", e)))
}

/// 工具库 · 清理建议预览：只返回文本，不执行、不写文件。
#[tauri::command]
pub async fn motion_import_gate_preview(
    config: crate::motion_import_gate::ImportGateConfig,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || crate::motion_import_gate::cleanup_preview(config))
        .await
        .map_err(|e| format!("生成清理建议预览异常: {}", e))?
}

/// 工具库 · 导出前门禁：失败时 blocked=true，阻止覆盖原文件并列出修复项。
#[tauri::command]
pub async fn motion_import_gate_export(
    config: crate::motion_import_gate::ImportGateConfig,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::motion_import_gate::export_gate(config))
        .await
        .map_err(|e| format!("导出前动作导入门禁异常: {}", e))?
        .and_then(|r| serde_json::to_value(r).map_err(|e| format!("整理导出门禁结果异常: {}", e)))
}

/// 工具库 · Blender 动捕动画质量闸门：给 Claude 的本地配方提示词（对话中问 BVH 烘焙 / 曲线清理时用）。
#[tauri::command]
pub fn character_qa_catalog() -> serde_json::Value {
    crate::character_qa::catalog()
}

#[tauri::command]
pub async fn character_qa_run(
    app: tauri::AppHandle,
    config: crate::character_qa::CharacterQaConfig,
) -> Result<crate::character_qa::QaResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::character_qa::run(&app2, config))
        .await
        .map_err(|e| format!("角色质量检查异常: {}", e))?
}

#[tauri::command]
pub async fn animation_gate_recipe() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| crate::animation_gate::recipe_prompt().to_string())
        .await
        .map_err(|e| format!("读取动画配方异常: {}", e))
}

/// 工具库 · 本地配方试跑：新建 / 更新一条配方（只写项目 `.forge/recipes/`，不执行依赖命令）。
#[tauri::command]
pub async fn recipe_create(
    app: tauri::AppHandle,
    project: String,
    recipe: crate::recipes::Recipe,
) -> Result<crate::recipes::Recipe, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || crate::recipes::create(&dir, recipe))
        .await
        .map_err(|e| format!("保存本地配方失败：{}（请重试或检查项目目录是否可写）", e))?
}

/// 工具库 · 本地配方试跑：在项目 `trials/` 下新建隔离目录跑内置样例，记录摘要与耗时。
#[tauri::command]
pub async fn recipe_run(
    app: tauri::AppHandle,
    project: String,
    recipe_id: String,
    timeout_ms: Option<u64>,
) -> Result<crate::recipes::RecipeRun, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || crate::recipes::run(&dir, &recipe_id, timeout_ms))
        .await
        .map_err(|e| format!("配方试跑失败：{}（请检查配方是否还在本地列表里）", e))?
}

/// 工具库 · 本地配方试跑：保存五维评分卡与可复用决策（低分也留历史）。
#[tauri::command]
pub async fn recipe_score(
    app: tauri::AppHandle,
    project: String,
    score: crate::recipes::RecipeScore,
) -> Result<crate::recipes::RecipeScore, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || crate::recipes::score(&dir, score))
        .await
        .map_err(|e| format!("保存配方评分卡失败：{}（请确认试跑记录还在）", e))?
}

/// 工具库 · 本地配方试跑：列出配方、试跑与评分历史（按配方聚合，低分配方保留对比）。
#[tauri::command]
pub async fn list_local_recipes(
    app: tauri::AppHandle,
    project: String,
) -> Result<serde_json::Value, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || Ok(crate::recipes::list_local_recipes(&dir)))
        .await
        .map_err(|e| format!("读取本地配方列表失败：{}", e))?
}

/// 工具库 · 本地配方试跑：把高分配方沉淀到项目级提示词 / 工具库（不可覆盖用户文件）。
#[tauri::command]
pub async fn recipe_promote(
    app: tauri::AppHandle,
    project: String,
    score_id: String,
    target: String,
) -> Result<serde_json::Value, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || crate::recipes::promote(&dir, &score_id, &target))
        .await
        .map_err(|e| format!("沉淀高分配方失败：{}", e))?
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
    prompt: Option<String>,
    animate: Option<bool>,
    render: Option<bool>,
    render_mode: Option<String>,
    resolution: Option<u32>,
    style: Option<String>,
    channel: Channel<StreamEvent>,
) -> Result<serde_json::Value, String> {
    let summary = format!(
        "{}; animate={}; render={}; renderMode={}; resolution={}",
        crate::tool_contract::summarize_text_arg("prompt", prompt.as_deref()),
        animate.map(|v| v.to_string()).unwrap_or_else(|| "null".to_string()),
        render.map(|v| v.to_string()).unwrap_or_else(|| "null".to_string()),
        render_mode.as_deref().unwrap_or("null"),
        resolution.map(|v| v.to_string()).unwrap_or_else(|| "null".to_string()),
    );
    let prompt = crate::tool_contract::require_non_empty_string(
        "sculta_generate",
        "prompt",
        prompt,
        &summary,
        "请先描述要生成的 3D 作品",
        "请在输入框里填写作品描述后再点生成。",
    )?;
    let animate = crate::tool_contract::require_bool(
        "sculta_generate",
        "animate",
        animate,
        &summary,
        "缺少是否绑骨动画的开关",
        "请传入 animate（true / false）后再生成。",
    )?;
    let render = crate::tool_contract::require_bool(
        "sculta_generate",
        "render",
        render,
        &summary,
        "缺少是否渲染的开关",
        "请传入 render（true / false）后再生成。",
    )?;
    let render_mode = crate::tool_contract::require_non_empty_string(
        "sculta_generate",
        "renderMode",
        render_mode,
        &summary,
        "缺少渲染模式",
        "请选择 fast / pt / realtime 等渲染模式后再生成。",
    )?;
    let resolution = crate::tool_contract::require_positive_u32(
        "sculta_generate",
        "resolution",
        resolution,
        &summary,
        "缺少输出分辨率",
        "请选择 768 / 1024 / 1536 等分辨率后再生成。",
    )?;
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
        crate::jobs::bind_output_dir(&task.id, &crate::sculta_tool::default_output_dir());
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::sculta_tool::generate(&app2, &prompt, animate, render, &render_mode, resolution, &style, &channel)
        });
        match &res {
            Ok(w) => {
                crate::jobs::bind_output_dir(&task.id, &w.dir);
                let _ = crate::tasks::finish(&app2, &task.id, &format!("3D 作品已生成：{}", w.title));
                Ok(serde_json::to_value(w).unwrap_or_default())
            }
            Err(e) => {
                let _ = crate::tasks::fail(&app2, &task.id, e);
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
    query: Option<String>,
    channel: Channel<StreamEvent>,
) -> Result<serde_json::Value, String> {
    let summary = crate::tool_contract::summarize_text_arg("query", query.as_deref());
    let query = crate::tool_contract::require_non_empty_string(
        "radar_search",
        "query",
        query,
        &summary,
        "请先填写要查找的技术 / 技能关键词",
        "请在输入框里填写关键词后再开始嗅探。",
    )?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let task = crate::tasks::begin(
            &app2,
            "radar",
            "技能 / 工具嗅探",
            "",
            Some(serde_json::json!({ "command": "radar_search", "query": query.clone() })),
        );
        crate::jobs::bind_output_dir(&task.id, &crate::radar_tool::default_output_dir());
        let res = crate::tasks::with_current_task(&task.id, || crate::radar_tool::search(&app2, &query, &channel));
        match &res {
            Ok(w) => {
                crate::jobs::bind_output_dir(&task.id, &w.dir);
                let _ = crate::tasks::finish(&app2, &task.id, &format!("雷达报告已生成：{}", w.title));
                Ok(serde_json::to_value(w).unwrap_or_default())
            }
            Err(e) => {
                let _ = crate::tasks::fail(&app2, &task.id, e);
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

/// 根据项目结构与标签推荐配方。只读本地目录，放到阻塞线程池，避免卡住 WebView。
#[tauri::command]
pub async fn hook_recipes_recommend(
    app: tauri::AppHandle,
    project: String,
    tags: Option<Vec<String>>,
) -> Result<Vec<crate::hook_recipes::HookRecipe>, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || crate::hook_recipes::recommend(&dir, tags.as_deref().unwrap_or(&[])))
        .await
        .map_err(|e| format!("生成项目 Hooks 配方推荐失败：{}（请重试或检查项目目录）", e))
}

/// 嗅探结果 → 项目内技能配方：阶段标签、本地可落地标记与写入前差异（只计算不落盘）。
#[tauri::command]
pub async fn hook_recipes_from_sniff(
    app: tauri::AppHandle,
    project: String,
    items: Vec<crate::hook_recipes::SniffRecipeInput>,
) -> Result<serde_json::Value, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || {
        if items.is_empty() {
            return Err("请先选择至少一条嗅探结果，再生成项目配方".into());
        }
        let plans = crate::hook_recipes::plan_from_sniffs(&items);
        if plans.is_empty() {
            return Err("嗅探结果里没有可识别的技能 / 工具名称，请换一条结果重试".into());
        }
        let ready: Vec<_> = plans.iter().filter(|p| p.local_ready).collect();
        let recipes: Vec<_> = ready.iter().map(|p| p.recipe.clone()).collect();
        let (settings_after, settings_diff) = if recipes.is_empty() {
            (String::new(), String::new())
        } else {
            crate::hook_recipes::preview(&dir, &recipes)?
        };
        let (method_after, method_diff) = crate::hook_recipes::method_document(&dir, &ready)?;
        Ok(serde_json::json!({
            "plans": plans,
            "settingsPath": ".claude/settings.json",
            "methodPath": ".forge/CLAUDE.md",
            "settingsAfter": settings_after,
            "settingsDiff": settings_diff,
            "methodAfter": method_after,
            "methodDiff": method_diff,
            "localReadyCount": ready.len(),
        }))
    })
    .await
    .map_err(|e| format!("生成嗅探技能配方失败：{}（请重试）", e))?
}

/// 把嗅探配方写入当前项目：hooks + 方法说明，自动备份、失败回滚，绝不安装技能或上传。
#[tauri::command]
pub async fn hook_recipes_apply_sniff(
    app: tauri::AppHandle,
    project: String,
    plans: Vec<crate::hook_recipes::SniffRecipePlan>,
) -> Result<serde_json::Value, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || {
        if plans.is_empty() {
            return Err("请先预览至少一条嗅探配方，再写入项目".into());
        }
        for p in &plans {
            if p.recipe.id.contains('/') || p.recipe.id.contains('\\') || p.recipe.id.contains("..") {
                return Err("配方标识不合法，已拒绝写入；请重新生成嗅探配方".into());
            }
        }
        crate::hook_recipes::apply_sniff(&dir, &plans)
    })
    .await
    .map_err(|e| format!("写入嗅探技能配方失败：{}（请确认项目目录可写）", e))?
}

/// 生成写入后的配置与逐行差异；只计算不落盘。
#[tauri::command]
pub async fn hook_recipes_preview(
    app: tauri::AppHandle,
    project: String,
    recipe_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || {
        let all = crate::hook_recipes::builtin_recipes();
        let picked: Vec<_> = all.into_iter().filter(|r| recipe_ids.contains(&r.id)).collect();
        if picked.is_empty() {
            return Err("请先选中至少一条配方，再预览将要写入的内容".into());
        }
        let (after, diff) = crate::hook_recipes::preview(&dir, &picked)?;
        Ok(serde_json::json!({
            "after": after,
            "diff": diff,
            "path": ".claude/settings.json",
            "selected": picked.iter().map(|r| serde_json::json!({
                "id": r.id, "title": r.title, "event": r.event, "command": r.command_text(),
            })).collect::<Vec<_>>(),
        }))
    })
    .await
    .map_err(|e| format!("生成 Hooks 差异预览失败：{}（请重试）", e))?
}

/// 写入当前项目 .claude/settings.json：自动备份、幂等、只接受本地配方。
/// 用户在界面上必须先在结构化确认框里核对目标路径与命令列表，才会调用这里。
#[tauri::command]
pub async fn hook_recipes_apply(
    app: tauri::AppHandle,
    project: String,
    recipe_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || {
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
    })
    .await
    .map_err(|e| format!("写入项目 Hooks 配方失败：{}（请重试或检查项目目录是否可写）", e))?
}

/// 从本项目备份恢复嗅探配方写入的两个文件；备份路径必须在 .forge/hooks/backups/ 内。
#[tauri::command]
pub async fn hook_recipes_restore_sniff(
    app: tauri::AppHandle,
    project: String,
    settings_backup: String,
    method_backup: String,
) -> Result<String, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::hook_recipes::restore_file(&dir, ".claude/settings.json", &settings_backup)?;
        crate::hook_recipes::restore_file(&dir, ".forge/CLAUDE.md", &method_backup)?;
        Ok("已从项目内备份恢复，配置文件回到写入前状态".into())
    })
    .await
    .map_err(|e| format!("恢复嗅探配方失败：{}（请确认备份文件仍在本机项目目录）", e))?
}

/// 从本项目 .forge/hooks/backups/ 的备份恢复，不接受项目外路径。
#[tauri::command]
pub async fn hook_recipes_rollback(
    app: tauri::AppHandle,
    project: String,
    backup: String,
) -> Result<String, String> {
    let dir = project_dir(&app, &project)?;
    tauri::async_runtime::spawn_blocking(move || crate::hook_recipes::rollback(&dir, &backup))
        .await
        .map_err(|e| format!("恢复 Hooks 配置失败：{}（请重试）", e))??;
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

/// 设置页「手动释放锁」入口：只清理残留锁，不结束任何 Claude 子进程、不碰用户文件。
#[tauri::command]
pub fn upgrade_release_lock(app: tauri::AppHandle) -> Result<crate::upgrade_lock::UpgradeStatus, String> {
    crate::upgrade_lock::release(&app)
}

// ---------- 自升级任务闸门（串行化 + 验收证据 + 仅重试失败项，全部本机） ----------

/// 读取自升级权威任务槽位：统一状态 + 心跳锁 + 验收失败明细。
#[tauri::command]
pub fn upgrade_task_state(app: tauri::AppHandle, project: Option<String>) -> crate::upgrade_state::UpgradeState {
    crate::upgrade_state::task_state(&app, project.as_deref().unwrap_or(""))
}

/// 启动 / 排队自升级任务。并发触发时只有一个任务真正执行，其余得到 queued 回执，
/// 不再把「自升级任务正在运行，请稍候」直接抛给界面。
#[tauri::command]
pub fn acquire_upgrade_lock(
    app: tauri::AppHandle,
    task_id: Option<String>,
    stage: Option<String>,
    only_failed_ids: Option<Vec<String>>,
) -> Result<crate::upgrade_gate::TaskStatus, String> {
    crate::upgrade_gate::acquire(
        &app,
        task_id.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or("self-upgrade"),
        stage.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or("implementing"),
        only_failed_ids.unwrap_or_default(),
    )
}

/// 回收陈旧锁（进程退出 / 心跳超时）并清空任务槽位，允许安全重启或重试。
#[tauri::command]
pub async fn release_stale_lock(
    app: tauri::AppHandle,
    project: Option<String>,
) -> Result<crate::upgrade_state::UpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::upgrade_state::set_active_project(project.as_deref().unwrap_or(""));
        crate::upgrade_state::release_stale(&app2)
    })
    .await
    .map_err(|e| format!("回收陈旧自升级锁失败：{}；请重试或重启 Forge。", e))?
}

// ---------- 自升级统一状态机命令（try_start / get_state / request_cancel / mark_*，全本机） ----------

/// 读取唯一权威状态：idle / running / cancelling / done / failed + 上次任务结局。
#[tauri::command]
pub async fn upgrade_machine_state(app: tauri::AppHandle, project: Option<String>) -> crate::upgrade_state::UpgradeState {
    let app2 = app.clone();
    let p = project.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || crate::upgrade_state::get_state(&app2, &p))
        .await
        .unwrap_or_else(|e| crate::upgrade_state::UpgradeState {
            state: crate::upgrade_state::STATE_FAILED.into(),
            code: "unavailable".into(),
            reason: format!("读取自升级状态失败：{}；请点「刷新」重试。", e),
            can_start: true,
            ..Default::default()
        })
}

/// 尝试启动：重复点击给出排队 / 进度回执，不报「自升级任务正在运行，请稍候」。
#[tauri::command]
pub async fn upgrade_machine_try_start(
    app: tauri::AppHandle,
    project: Option<String>,
    task_id: Option<String>,
    stage: Option<String>,
    only_failed_ids: Option<Vec<String>>,
) -> Result<crate::upgrade_state::UpgradeState, String> {
    let app2 = app.clone();
    let p = project.unwrap_or_default();
    let id = task_id.unwrap_or_else(|| format!("su-{}", crate::upgrade_state::now_ms()));
    let st = stage.unwrap_or_else(|| "implementing".into());
    let ids = only_failed_ids.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        crate::upgrade_state::try_start(&app2, &p, &id, &st, ids)
    })
    .await
    .map_err(|e| format!("启动自升级任务失败：{}；请稍后重试。", e))?
}

/// 请求安全取消：状态切到 cancelling，等当前阶段收尾再释放锁，不强停。
#[tauri::command]
pub async fn upgrade_machine_request_cancel(
    app: tauri::AppHandle,
    project: Option<String>,
) -> Result<crate::upgrade_state::UpgradeState, String> {
    let app2 = app.clone();
    let p = project.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || crate::upgrade_state::request_cancel(&app2, &p))
        .await
        .map_err(|e| format!("请求取消自升级任务失败：{}；请稍后重试。", e))?
}

/// 标记任务成功收尾：释放本机锁并写入 done 结果。
#[tauri::command]
pub async fn upgrade_machine_mark_done(
    app: tauri::AppHandle,
    project: Option<String>,
) -> crate::upgrade_state::UpgradeState {
    let app2 = app.clone();
    let p = project.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || crate::upgrade_state::mark_done(&app2, &p))
        .await
        .unwrap_or_else(|e| crate::upgrade_state::UpgradeState {
            state: crate::upgrade_state::STATE_FAILED.into(),
            code: "unavailable".into(),
            reason: format!("标记自升级完成失败：{}；请点「刷新」重试。", e),
            ..Default::default()
        })
}

/// 标记任务失败收尾：保留失败摘要供重试；取消中的任务按 cancelled 结果收尾。
#[tauri::command]
pub async fn upgrade_machine_mark_failed(
    app: tauri::AppHandle,
    project: Option<String>,
    reason: Option<String>,
) -> crate::upgrade_state::UpgradeState {
    let app2 = app.clone();
    let p = project.unwrap_or_default();
    let r = reason.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || crate::upgrade_state::mark_failed(&app2, &p, &r))
        .await
        .unwrap_or_else(|e| crate::upgrade_state::UpgradeState {
            state: crate::upgrade_state::STATE_FAILED.into(),
            code: "unavailable".into(),
            reason: format!("标记自升级失败失败：{}；请点「刷新」重试。", e),
            ..Default::default()
        })
}

/// 读取统一自升级状态（闸门 + 重启锁 + 验收失败明细）。只读，不广播。
#[tauri::command]
pub async fn get_upgrade_status(app: tauri::AppHandle, project: Option<String>) -> crate::upgrade_state::UpgradeState {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::upgrade_state::set_active_project(project.as_deref().unwrap_or(""));
        crate::upgrade_state::status(&app2)
    })
    .await
    .unwrap_or_else(|e| crate::upgrade_state::UpgradeState {
        state: crate::upgrade_state::STATE_FAILED.into(),
        phase: "error".into(),
        code: "unavailable".into(),
        reason: format!("读取自升级状态异常：{}；请重试。", e),
        can_start: true,
        ..Default::default()
    })
}

/// 启动一次自升级任务；已有活任务时返回 queued 回执，不直接失败。
#[tauri::command]
pub fn start_upgrade(
    app: tauri::AppHandle,
    project: Option<String>,
    task_id: Option<String>,
    stage: Option<String>,
    only_failed_ids: Option<Vec<String>>,
) -> Result<crate::upgrade_state::UpgradeState, String> {
    crate::upgrade_state::set_active_project(project.as_deref().unwrap_or(""));
    crate::upgrade_state::start(
        &app,
        task_id.as_deref().filter(|s| !s.trim().is_empty()),
        stage.as_deref().filter(|s| !s.trim().is_empty()),
        only_failed_ids.unwrap_or_default(),
    )
}

/// 仅重试指定失败项：已通过步骤保留，活任务并发时给出明确回执。
#[tauri::command]
pub fn retry_upgrade(
    app: tauri::AppHandle,
    project: Option<String>,
    id: String,
    source: Option<String>,
) -> Result<crate::upgrade_state::UpgradeState, String> {
    crate::upgrade_state::set_active_project(project.as_deref().unwrap_or(""));
    let _ = source; // 仅用于前端区分入口；后端始终只重试用 id 指定的失败项。
    crate::upgrade_state::retry(&app, &id)
}

/// 取消当前自升级任务并释放锁；失败明细保留，可安全重试。
#[tauri::command]
pub fn cancel_upgrade(
    app: tauri::AppHandle,
    project: Option<String>,
) -> Result<crate::upgrade_state::UpgradeState, String> {
    crate::upgrade_state::set_active_project(project.as_deref().unwrap_or(""));
    crate::upgrade_state::cancel(&app)
}

/// 清理陈旧锁（PID 已退出或心跳超时）；活任务拒绝清理，避免误伤。
/// 只删除应用数据目录里自己的锁文件，绝不碰用户项目文件。
#[tauri::command]
pub async fn cleanup_upgrade_lock(
    app: tauri::AppHandle,
    project: Option<String>,
) -> Result<crate::upgrade_state::UpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::upgrade_state::set_active_project(project.as_deref().unwrap_or(""));
        crate::upgrade_state::cleanup(&app2)
    })
    .await
    .map_err(|e| format!("清理陈旧自升级锁失败：{}；请重试或重启 Forge。", e))?
}

/// 任务进入验收阶段：状态机切到 verifying，前端按钮锁定为「验收中」。
#[tauri::command]
pub fn begin_upgrade_verification(app: tauri::AppHandle) -> crate::upgrade_state::UpgradeState {
    crate::upgrade_state::begin_verifying(&app)
}

/// 任务结束：由执行编排写入 succeeded / failed，并保留失败摘要供下一次重试。
/// 收口门禁：success / done 必须先通过本地验收收口清单；有失败项拒绝收尾并给出人话原因。
#[tauri::command]
pub async fn finish_upgrade(
    app: tauri::AppHandle,
    outcome: String,
) -> Result<crate::upgrade_state::UpgradeState, String> {
    let app2 = app.clone();
    let project = crate::upgrade_state::active_project_snapshot();
    tauri::async_runtime::spawn_blocking(move || {
        let finishing = outcome == "done" || outcome == "succeeded";
        if finishing {
            if let Err(msg) = crate::acceptance_gate::finish_guard(&app2, &project, &outcome) {
                return Err(msg);
            }
            Ok(crate::upgrade_state::mark_done(&app2, &project))
        } else {
            Ok(crate::upgrade_state::mark_failed(&app2, &project, ""))
        }
    })
    .await
    .map_err(|e| format!("结束自升级任务失败：{}；请到任务中心处理验收失败项后重试。", e))?
}

/// 验收失败明细：期望 / 实际 / 产物路径 / 原因 + 可直接引用的对话修复上下文。
#[tauri::command]
pub async fn get_upgrade_failures(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<serde_json::Value>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::upgrade_state::failure_prompts(&app2, &project))
    })
    .await
    .map_err(|e| format!("读取验收失败明细失败：{}；请点「刷新」重试。", e))?
}

/// 打开本地运行摘要：只从本机状态文件与验收证据组装，不联网、不写用户文件。
#[tauri::command]
pub async fn upgrade_run_summary(
    app: tauri::AppHandle,
    project: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::upgrade_state::run_summary(&app2, &project))
    })
    .await
    .map_err(|e| format!("读取运行摘要失败：{}；请点「刷新」重试。", e))?
}

/// 读取任务闸门状态（idle / running / queued / verifying / failed / done）。
#[tauri::command]
pub fn upgrade_gate_status(app: tauri::AppHandle) -> crate::upgrade_gate::TaskStatus {
    crate::upgrade_gate::status(&app)
}

/// 手动释放残留任务锁；活任务拒绝释放，避免误伤正在执行的任务。
#[tauri::command]
pub fn release_upgrade_task_lock(app: tauri::AppHandle) -> Result<crate::upgrade_gate::TaskStatus, String> {
    crate::upgrade_gate::release(&app)
}

/// 停止当前自升级闸门任务：写明确的「已停止」回执并释放本机锁，可从失败项重试。
#[tauri::command]
pub fn cancel_upgrade_task(app: tauri::AppHandle) -> Result<crate::upgrade_gate::TaskStatus, String> {
    crate::upgrade_gate::cancel(&app)
}

/// 一键重试当前失败步骤：只重试指定 id，已通过步骤保留在证据卡里。
/// 活任务并发时明确拒绝，返回 human-readable 原因，不再重复启动。
#[tauri::command]
pub fn retry_upgrade_step(
    app: tauri::AppHandle,
    step: crate::upgrade_gate::RetryStep,
) -> Result<serde_json::Value, String> {
    let (status, evidence) = crate::upgrade_gate::retry_step(&app, &step)?;
    Ok(serde_json::json!({ "status": status, "evidence": evidence }))
}

/// 读取失败步骤的可执行恢复动作（id + 原因 + 下一步），由统一状态机决定按钮文案。
#[tauri::command]
pub async fn upgrade_recovery_actions(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<crate::upgrade_gate::RecoveryAction>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::upgrade_gate::recovery_actions(
            crate::upgrade_gate::load_evidence(&app2, &project).as_ref(),
        ))
    })
    .await
    .map_err(|e| format!("读取恢复动作失败：{}；请点「刷新」重试。", e))?
}

/// 保存结构化验收证据卡（退出码 / 关键文件 / 截图差异 / 通过失败分组）。
/// 只写应用数据目录，不碰项目用户文件；文件 IO 放 spawn_blocking。
#[tauri::command]
pub async fn save_verification_evidence(
    app: tauri::AppHandle,
    evidence: crate::upgrade_gate::VerificationEvidence,
) -> Result<crate::upgrade_gate::VerificationEvidence, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::upgrade_gate::save_evidence(&app, evidence)
    })
    .await
    .map_err(|e| format!("保存验收证据失败：{}；请检查应用数据目录权限后重试。", e))?
}

/// 读取最近一次验收证据卡（应用数据目录优先，回落项目 .forge/verify/）。
#[tauri::command]
pub async fn get_verification_evidence(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::upgrade_gate::VerificationEvidence>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::upgrade_gate::load_evidence(&app, &project))
    })
    .await
    .map_err(|e| format!("读取验收证据失败：{}；请点「刷新」重试。", e))?
}

// ---------- 本地任务单飞锁：可查询 / 可排队 / 可安全接管 / 从中断点继续 ----------

/// 查询当前任务占用：返回来源（自升级 / 验收 / 工具任务）、阶段、PID、排队与中断点。
#[tauri::command]
pub fn task_flight_status(app: tauri::AppHandle) -> crate::task_flight::FlightStatus {
    crate::task_flight::status(&app)
}

/// 申请启动。source 限 self-upgrade / verify / tool；mode=queue（默认，重复启动合并）
/// 或 reject（明确拒绝并说明占用来源与阶段）。
#[tauri::command]
pub fn task_flight_start(
    app: tauri::AppHandle,
    task_id: String,
    source: String,
    stage: String,
    checkpoint: Option<String>,
    mode: Option<String>,
) -> Result<crate::task_flight::StartDecision, String> {
    crate::task_flight::start(
        &app,
        &task_id,
        &source,
        &stage,
        checkpoint.as_deref().unwrap_or(""),
        mode.as_deref().unwrap_or("queue"),
    )
}

/// 任务心跳：更新阶段与中断点，只有持锁进程可以续期（防止误接管活任务）。
#[tauri::command]
pub fn task_flight_heartbeat(
    app: tauri::AppHandle,
    stage: Option<String>,
    checkpoint: Option<String>,
) -> crate::task_flight::FlightStatus {
    crate::task_flight::heartbeat(&app, stage.as_deref(), checkpoint.as_deref())
}

/// 结束任务：done | failed | cancelled。cancelled 保留中断点提示。
#[tauri::command]
pub fn task_flight_finish(app: tauri::AppHandle, outcome: String) -> crate::task_flight::FlightStatus {
    crate::task_flight::finish(&app, &outcome)
}

/// 停止当前任务：写明确的「已停止」回执，不再与重启流程互报冲突。
#[tauri::command]
pub fn task_flight_stop(app: tauri::AppHandle) -> Result<crate::task_flight::FlightStatus, String> {
    crate::task_flight::stop(&app)
}

/// 接管 / 清理陈旧锁；活锁拒绝接管，避免误伤正在运行的任务。
#[tauri::command]
pub fn task_flight_recover(app: tauri::AppHandle) -> Result<crate::task_flight::FlightStatus, String> {
    crate::task_flight::recover(&app)
}

// ---------- 自升级重启编排（idle/running/stopping/restarting，互斥 + 优雅停止 + 超时重试 + 回滚） ----------

/// 读取重启编排当前状态（idle | running | stopping | restarting | done | failed | cancelled）。
#[tauri::command]
pub fn get_restart_status(app: tauri::AppHandle) -> crate::restart_flow::RestartStatus {
    crate::restart_flow::status(&app)
}

/// 读取本机重启诊断记录（重启失败时保留，供界面「查看本地日志」展示，不上传）。
#[tauri::command]
pub fn get_restart_diagnostics(app: tauri::AppHandle) -> crate::restart_flow::RestartDiagnostics {
    crate::restart_flow::diagnostics(&app)
}

/// 释放重启编排的锁竞争：取消正在等待的重启，允许后续重试。
#[tauri::command]
pub fn release_self_upgrade_lock(app: tauri::AppHandle) -> crate::restart_flow::RestartStatus {
    crate::restart_flow::release_lock(&app)
}

/// 带状态机的重启：先停止旧任务与子进程，等待端口 / 进程释放，再拉起新实例（带超时 + 重试）。
/// 长命令放在 spawn_blocking 里，避免阻塞 WebView 主线程。
#[tauri::command]
pub async fn restart_self_upgrade(
    app: tauri::AppHandle,
    reason: Option<String>,
    timeout_ms: Option<u64>,
    retries: Option<u8>,
) -> Result<crate::restart_flow::RestartStatus, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let request_id = format!("{}-{}", std::process::id(), crate::restart_flow::now_ms());
        if !crate::restart_flow::try_begin(&app2, &request_id) {
            let st = crate::restart_flow::status(&app2);
            return Err(format!(
                "已有重启流程正在进行（{}），不要重复点击；请等待倒计时结束，或到任务中心点「取消重启」释放锁竞争后再试。",
                crate::restart_flow::state_label(&st.state)
            ));
        }
        Ok(crate::restart_flow::run_restart(
            &app2,
            reason.as_deref().unwrap_or("用户确认重启 Forge"),
            timeout_ms.unwrap_or(crate::restart_flow::DEFAULT_RESTART_TIMEOUT_MS),
            retries.unwrap_or(crate::restart_flow::DEFAULT_RESTART_RETRIES),
        ))
    })
    .await
    .map_err(|e| format!("启动自升级重启异常：{}（请重试）", e))?
}

/// 重启倒计时 tick：每秒递减，UI 显示「等待 N 秒后重试」。
#[tauri::command]
pub fn tick_restart_countdown(app: tauri::AppHandle) -> Option<crate::restart_flow::RestartStatus> {
    crate::restart_flow::tick_countdown(&app)
}

// ---------- 自升级（仅本机）与本地洞察（bug 收集 / 优秀轮子沉淀，默认开启，不上传 GitHub） ----------

#[tauri::command]
pub fn self_upgrade_state(app: tauri::AppHandle) -> crate::self_upgrade::SelfUpgradeState {
    crate::self_upgrade::snapshot(&app)
}

// ---------- 自升级任务单飞状态机（lock.json + PID 心跳 + 显式取消令牌，仅本机） ----------

/// 读取单飞状态：PID 已退出 / 心跳超时的残留锁在这里自动回收为 stale_recovered。
#[tauri::command]
pub async fn get_self_upgrade_status(
    app: tauri::AppHandle,
) -> crate::self_upgrade_state::SelfUpgradeFlight {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade_state::status(&app2))
        .await
        .unwrap_or_else(|e| crate::self_upgrade_state::SelfUpgradeFlight {
            code: crate::self_upgrade_state::SelfUpgradeCode::Unavailable.as_str().into(),
            reason: format!("读取自升级任务状态失败：{}；请点刷新重试。", e),
            can_start: true,
            ..Default::default()
        })
}

/// 原子启动 / 排队：重复启动返回当前任务状态（busy_queued / cancelling），不是「请稍候」错误。
#[tauri::command]
pub async fn start_self_upgrade(
    app: tauri::AppHandle,
    task_id: Option<String>,
    stage: Option<String>,
) -> Result<crate::self_upgrade_state::SelfUpgradeFlight, String> {
    let app2 = app.clone();
    let id = task_id.unwrap_or_default();
    let phase = stage.unwrap_or_else(|| "implementing".into());
    tauri::async_runtime::spawn_blocking(move || {
        crate::self_upgrade_state::start(&app2, &id, &phase)
    })
    .await
    .map_err(|e| format!("启动自升级任务失败：{}；请重试或重启 Forge。", e))?
}

/// 请求安全取消：只写取消令牌 + cancelling；当前阶段收尾后落成 cancelled 并释放槽位。
/// 疑似卡死 / 心跳超时直接落 cancelled 并清锁，不再要求用户手动释放。
#[tauri::command]
pub async fn cancel_self_upgrade(
    app: tauri::AppHandle,
) -> Result<crate::self_upgrade_state::SelfUpgradeFlight, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade_state::request_cancel(&app2))
        .await
        .map_err(|e| format!("请求取消自升级任务失败：{}；请稍后重试。", e))?
}

/// 设置页任务面板：读取自升级任务权威状态（任务 ID / PID / 启动时间 / 最近心跳 / 可执行动作）。
/// 只读本机 self-upgrade 锁，不联网、不上传；PID 退出或心跳超时在这里自动收口。
#[tauri::command]
pub async fn self_upgrade_task_status(
    app: tauri::AppHandle,
) -> crate::self_upgrade_state::SelfUpgradeFlight {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade_state::status(&app2))
        .await
        .unwrap_or_else(|e| crate::self_upgrade_state::SelfUpgradeFlight {
            code: crate::self_upgrade_state::SelfUpgradeCode::Unavailable.as_str().into(),
            reason: format!("读取自升级任务状态失败：{}；请点「刷新状态」重试。", e),
            can_start: true,
            ..Default::default()
        })
}

/// 设置页任务面板：请求取消任务（写取消令牌，当前阶段收尾后释放本机锁；疑似卡死直接释放）。
#[tauri::command]
pub async fn self_upgrade_task_cancel(
    app: tauri::AppHandle,
) -> Result<crate::self_upgrade_state::SelfUpgradeFlight, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade_state::request_cancel(&app2))
        .await
        .map_err(|e| format!("请求取消自升级任务失败：{}；请稍后重试或重启 Forge。", e))?
}

/// 设置页任务面板：强制清理陈旧锁（心跳超时 / PID 已退出 / 疑似卡死）；
/// 活锁拒绝清理并提示先取消任务；只清理应用自己的 self-upgrade 锁，不删除用户文件。
#[tauri::command]
pub async fn self_upgrade_task_cleanup_stale(
    app: tauri::AppHandle,
) -> Result<crate::self_upgrade_state::SelfUpgradeFlight, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::self_upgrade_state::cleanup_stale_lock(&app2)
    })
    .await
    .map_err(|e| format!("强制清理陈旧自升级锁失败：{}；请重试或重启 Forge。", e))?
}

/// 任务内部续心跳（刷新当前进程持有的锁并可选推进阶段 / 说明）；
/// 供长任务阶段主动保活，重复调用幂等，不创建第二个任务。
#[tauri::command]
pub async fn self_upgrade_task_heartbeat(
    app: tauri::AppHandle,
    stage: Option<String>,
    detail: Option<String>,
) -> crate::self_upgrade_state::SelfUpgradeFlight {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::self_upgrade_state::heartbeat(&app2, stage.as_deref(), detail.as_deref());
        crate::self_upgrade_state::status(&app2)
    })
    .await
    .unwrap_or_else(|e| crate::self_upgrade_state::SelfUpgradeFlight {
        code: crate::self_upgrade_state::SelfUpgradeCode::Unavailable.as_str().into(),
        reason: format!("刷新自升级心跳失败：{}；请点「刷新状态」重试。", e),
        can_start: true,
        ..Default::default()
    })
}

/// 重试 / 重新发起：疑似卡死、失败、取消、完成或空闲时原子接管并启动新任务；
/// 心跳正常的活任务返回当前状态回执（幂等，不创建第二个任务）。
#[tauri::command]
pub async fn retry_self_upgrade(
    app: tauri::AppHandle,
    task_id: Option<String>,
    stage: Option<String>,
) -> Result<crate::self_upgrade_state::SelfUpgradeFlight, String> {
    let app2 = app.clone();
    let id = task_id.unwrap_or_default();
    let phase = stage.unwrap_or_else(|| "implementing".into());
    tauri::async_runtime::spawn_blocking(move || {
        crate::self_upgrade_state::retry(&app2, &id, &phase)
    })
    .await
    .map_err(|e| format!("重试自升级任务失败：{}；请重试或重启 Forge。", e))?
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
    id: Option<String>,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::install_update(&app2, id.as_deref()))
        .await
        .map_err(|e| format!("启动本地版本更新异常: {}", e))?
}

/// 自升级：列出所有已构建完成、等待用户确认安装的本地版本。
#[tauri::command]
pub fn self_upgrade_updates(app: tauri::AppHandle) -> serde_json::Value {
    crate::self_upgrade::updates_state(&app)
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
pub async fn self_upgrade_release_start(
    app: tauri::AppHandle,
    ids: Vec<String>,
) -> Result<crate::self_upgrade::SelfUpgradeState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::self_upgrade::release_ready(&app2, &ids))
        .await
        .map_err(|e| format!("启动发布异常: {}", e))?
}

#[tauri::command]
pub async fn self_upgrade_todo_prepare(
    app: tauri::AppHandle,
    requirement: String,
    project: Option<String>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::self_upgrade::prepare_manual_todo(&app2, &requirement, project.as_deref())
    })
    .await
    .map_err(|e| format!("分析需求异常: {}", e))?
}

#[tauri::command]
pub async fn self_upgrade_todo_add(
    app: tauri::AppHandle,
    title: String,
    summary: String,
    category: Option<String>,
    project: Option<String>,
    features: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::self_upgrade::add_manual_todo(
            &app2,
            &title,
            &summary,
            category.as_deref(),
            project.as_deref(),
            features.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("新增手动待办异常: {}", e))?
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

/// WebView 渲染错误边界捕获的异常：除了消息 / 上下文，还保留堆栈与组件栈。
/// 写入同一个本机 bugs.jsonl（默认开启、只在本机、绝不上传），不删除任何已有记录。
#[tauri::command]
pub fn record_render_error(
    app: tauri::AppHandle,
    kind: Option<String>,
    message: String,
    stack: Option<String>,
    component_stack: Option<String>,
    context: Option<String>,
) -> Result<(), String> {
    crate::self_upgrade::record_render_error(
        &app,
        kind.as_deref().unwrap_or("render-error"),
        &message,
        stack.as_deref().unwrap_or(""),
        component_stack.as_deref().unwrap_or(""),
        context.as_deref().unwrap_or(""),
    )
}

/// 把错误上下文追加到项目内 diagnostics/errors.jsonl（纯本地、只增不删）。
/// 抽成同步函数便于单测：事件名 / 调用栈 / 最近操作都经过脱敏与长度限制。
fn write_local_error_context(
    project: Option<&std::path::Path>,
    event: &str,
    message: &str,
    stack: &str,
    context: &str,
    actions: &[String],
) -> Result<bool, String> {
    let Some(dir) = project.filter(|p| p.is_dir()) else {
        return Ok(false);
    };
    let redacted_event: String = crate::diagnostics::redact(event).chars().take(120).collect();
    let detail = format!(
        "event={}\nmessage={}\nstack={}\ncontext={}\nrecent_actions={}",
        redacted_event,
        crate::diagnostics::redact(message).chars().take(600).collect::<String>(),
        crate::diagnostics::redact(stack),
        crate::diagnostics::redact(context).chars().take(1000).collect::<String>(),
        actions
            .iter()
            .take(12)
            .map(|s| s.chars().take(160).collect::<String>())
            .collect::<Vec<_>>()
            .join(" | "),
    );
    crate::diagnostics::append_js_error(
        dir,
        crate::diagnostics::JsErrorRecord {
            id: uuid::Uuid::new_v4().to_string(),
            time: String::new(),
            kind: "recovery-context".to_string(),
            message: format!(
                "恢复上下文 · {}：{}",
                crate::diagnostics::redact(&redacted_event)
                    .chars()
                    .take(100)
                    .collect::<String>(),
                crate::diagnostics::redact(message).chars().take(300).collect::<String>()
            ),
            stack: String::new(),
            context: detail,
            task_id: String::new(),
            tool: "webview-recovery".to_string(),
            app_version: String::new(),
            category: "state-guard".to_string(),
            view: String::new(),
            timestamp: Some(chrono::Utc::now().timestamp_millis() as u64),
            system: serde_json::Value::Null,
        },
    )?;
    Ok(true)
}

/// 把 WebView 恢复卡片的错误上下文（事件名 / JS 调用栈 / 最近操作）写进项目内本地诊断日志。
/// 只追加到 `<项目>/diagnostics/errors.jsonl`，绝不删除用户文件，也不联网上传。
/// 这是纯本地写文件，但会给项目诊断目录建目录，沿用 spawn_blocking 写法避免阻塞 UI。
#[tauri::command]
pub async fn record_local_error_context(
    project: Option<String>,
    event: String,
    message: String,
    stack: Option<String>,
    context: Option<String>,
    recent_actions: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = project.as_deref().map(std::path::Path::new);
        let actions = recent_actions.unwrap_or_default();
        let written = write_local_error_context(
            path,
            &event,
            &message,
            stack.as_deref().unwrap_or(""),
            context.as_deref().unwrap_or(""),
            &actions,
        )?;
        Ok(serde_json::json!({
            "written": written,
            "localOnly": true,
            "note": if written {
                "已写入本项目 diagnostics/errors.jsonl（仅本机，不上传）"
            } else {
                "当前没有项目，上下文只写在本机应用 bug 记录里"
            },
        }))
    })
    .await
    .map_err(|e| format!("写入本地错误上下文异常: {}", e))?
}

/// 界面空值崩溃的结构化诊断落盘：触发页面 / 任务阶段 / 状态路径全部记录在本机。
/// 所有字段在 Rust 侧再脱敏 + 限长，长命令用 spawn_blocking 避免阻塞 WebView。
#[tauri::command]
pub async fn record_ui_state_diagnostic(
    project: Option<String>,
    view: Option<String>,
    task_stage: Option<String>,
    state_path: Option<String>,
    kind: Option<String>,
    message: Option<String>,
    stack: Option<String>,
    context: Option<String>,
    recent_actions: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    let payload = serde_json::json!({
        "view": view.unwrap_or_default(),
        "taskStage": task_stage.unwrap_or_default(),
        "statePath": state_path.unwrap_or_default(),
        "kind": kind.unwrap_or_default(),
        "message": message.unwrap_or_default(),
        "stack": stack.unwrap_or_default(),
        "context": context.unwrap_or_default(),
        "recentActions": recent_actions.unwrap_or_default(),
    });
    let path = project.as_deref().map(std::path::PathBuf::from);
    // 纯本地写文件，直接解析字段便于单测；spawn_blocking 防止项目目录 IO 卡住界面。
    tauri::async_runtime::spawn_blocking(move || {
        let d = crate::state_guard::StateGuardDiagnostic::from_value(Some(&payload));
        let written = d.append_to(path.as_deref())?;
        Ok(serde_json::json!({
            "written": written,
            "localOnly": true,
            "view": d.view,
            "taskStage": d.task_stage,
            "statePath": d.state_path,
            "note": if written {
                "已写入本项目 diagnostics/errors.jsonl（仅本机，不上传）"
            } else {
                "当前没有项目，诊断只留在本机应用日志"
            },
        }))
    })
    .await
    .map_err(|e| format!("写入界面状态诊断异常: {}", e))?
}

/// 恢复卡片的本地事件落盘：每个恢复入口都记一条「触发页面 / 状态路径 / 任务阶段 / 最近操作」。
/// 只追加到本机 diagnostics/errors.jsonl 或应用日志，不删除用户文件、不联网。
#[tauri::command]
pub async fn record_ui_error_event(
    app: tauri::AppHandle,
    project: Option<String>,
    event: Option<String>,
    view: Option<String>,
    state_path: Option<String>,
    task_stage: Option<String>,
    message: Option<String>,
    recent_actions: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    let payload = serde_json::json!({
        "id": format!("evt-{}-{}", chrono::Utc::now().timestamp_millis(), uuid::Uuid::new_v4().simple()),
        "at": chrono::Utc::now().timestamp_millis(),
        "event": event.unwrap_or_default(),
        "view": view.unwrap_or_default(),
        "statePath": state_path.unwrap_or_default(),
        "taskStage": task_stage.unwrap_or_default(),
        "message": message.unwrap_or_default(),
        "recentActions": recent_actions.unwrap_or_default(),
    });
    let path = project.as_deref().map(std::path::PathBuf::from);
    let app_for_log = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let e = crate::state_guard::UiErrorEvent::from_value(Some(&payload));
        let written = e.append_to(path.as_deref())?;
        app_for_log.state::<crate::logger::Logger>().log("INFO", "state-guard", &e.summary());
        Ok(serde_json::json!({
            "written": written,
            "localOnly": true,
            "view": e.view,
            "statePath": e.state_path,
            "note": if written {
                "已写入本项目 diagnostics/errors.jsonl（仅本机，不上传）"
            } else {
                "当前没有项目，事件只留在本机应用日志"
            },
        }))
    })
    .await
    .map_err(|e| format!("写入界面恢复事件异常: {}", e))?
}

/// 查询本机已记录的 UI 错误事件（最近 50 条）。只读，不改用户文件、不联网。
#[tauri::command]
pub async fn list_ui_error_events(
    project: Option<String>,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    let path = project.as_deref().map(std::path::PathBuf::from);
    let take = limit.unwrap_or(50).clamp(1, 200);
    tauri::async_runtime::spawn_blocking(move || {
        let events = crate::state_guard::read_ui_error_events(path.as_deref(), take);
        Ok(serde_json::json!({
            "events": events,
            "localOnly": true,
            "note": "只读本机 diagnostics 与应用日志，不上传",
        }))
    })
    .await
    .map_err(|e| format!("读取界面恢复事件异常: {}", e))?
}

/// 状态快照校验：恢复卡片点「回到项目 / 重载」前先问本机，拿到结构化错误码与可读原因。
/// 纯校验不访问磁盘内容、不删用户文件；spawn_blocking 保持一致，避免将来加检查时卡住 WebView。
#[tauri::command]
pub async fn validate_state_snapshot(
    projects: Option<Vec<serde_json::Value>>,
    active_project: Option<String>,
) -> Result<serde_json::Value, String> {
    let payload = serde_json::json!({
        "projects": projects.unwrap_or_default(),
        "activeProject": active_project.unwrap_or_default(),
    });
    tauri::async_runtime::spawn_blocking(move || {
        let report = crate::state_guard::validate_state_snapshot(Some(&payload));
        serde_json::to_value(report).map_err(|e| format!("状态快照校验结果序列化失败: {}", e))
    })
    .await
    .map_err(|e| format!("状态快照校验异常: {}", e))?
}

/// 切项目竞态守卫：异步回调世代与当前世代不一致时返回可读原因，前端显示骨架。
/// 纯逻辑，不访问磁盘；spawn_blocking 保持与其他状态守卫命令一致。
#[tauri::command]
pub async fn check_ui_state_epoch(
    epoch: Option<u64>,
    current_epoch: Option<u64>,
    path: Option<String>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let report = crate::state_guard::check_epoch(epoch, current_epoch, path.as_deref());
        serde_json::to_value(report).map_err(|e| format!("世代校验结果序列化失败: {}", e))
    })
    .await
    .map_err(|e| format!("世代校验异常: {}", e))?
}

/// 异步回包视图守卫：视图卸载 / 换代后晚到的回包必须跳过渲染。
/// 纯本机逻辑，不访问磁盘、不删用户文件；前端据此只写结构化本机日志，不再碰旧 DOM。
#[tauri::command]
pub async fn check_view_mount(
    view: Option<String>,
    token: Option<String>,
    current_token: Option<String>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let report = crate::state_guard::check_view_mount(
            view.as_deref(),
            token.as_deref(),
            current_token.as_deref(),
        );
        serde_json::to_value(report).map_err(|e| format!("视图挂载校验结果序列化失败: {}", e))
    })
    .await
    .map_err(|e| format!("视图挂载校验异常: {}", e))?
}

/// 全局错误恢复动作面板：按错误类型返回优先级明确的动作列表（重试 / 重载 / 回项目 / 看摘要）。
/// 纯本机逻辑，不访问磁盘、不删用户文件、不联网；沿用 spawn_blocking 避免 WebView 卡顿。
#[tauri::command]
pub async fn resolve_recovery_actions(
    kind: Option<String>,
    message: Option<String>,
    summary: Option<String>,
) -> Result<serde_json::Value, String> {
    let payload = serde_json::json!({
        "kind": kind.unwrap_or_default(),
        "message": message.unwrap_or_default(),
        "summary": summary.unwrap_or_default(),
    });
    tauri::async_runtime::spawn_blocking(move || {
        let plan = crate::recovery_actions::plan_from_value(Some(&payload));
        serde_json::to_value(plan).map_err(|e| format!("恢复动作面板序列化失败: {}", e))
    })
    .await
    .map_err(|e| format!("解析恢复动作异常: {}", e))?
}

/// 前端崩溃恢复：把未捕获异常 / TDZ 顶层初始化失败 / 渲染崩溃归一成稳定错误码，
/// 相同错误码自动合并（累计次数、保留首次与最近时间）后写入本机
/// `local-insights/frontend-crashes.json`（仅本机、不上传、不删用户文件）。
/// 纯本地写文件，沿用 spawn_blocking 避免阻塞 WebView。
#[tauri::command]
pub async fn record_frontend_crash(
    app: tauri::AppHandle,
    code: Option<String>,
    kind: Option<String>,
    message: String,
    stack: Option<String>,
    view: Option<String>,
    state_path: Option<String>,
    task_stage: Option<String>,
    recent_actions: Option<Vec<String>>,
    source: Option<String>,
    context: Option<String>,
    module_location: Option<String>,
) -> Result<serde_json::Value, String> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let pad = |s: &str, max: usize| s.chars().take(max).collect::<String>();
    let payload = serde_json::json!({
        "code": code.unwrap_or_default(),
        "kind": kind.unwrap_or_default(),
        "message": message,
        "stack": stack.unwrap_or_default(),
        "view": view.unwrap_or_default(),
        "statePath": state_path.unwrap_or_default(),
        "taskStage": task_stage.unwrap_or_default(),
        "recentActions": recent_actions.unwrap_or_default(),
        "source": source.unwrap_or_else(|| "window-error".to_string()),
        "moduleLocation": module_location.unwrap_or_default(),
    });
    let context = context.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let mut record = crate::error_recovery::CrashRecord::from_value(Some(&payload), now_ms);
        if record.stack.is_empty() && !context.trim().is_empty() {
            record.stack = pad(context.trim(), 1000);
        }
        let app_data = app
            .path()
            .app_data_dir()
            .map_err(|e| format!("无法获取应用数据目录：{}", e))?;
        let dir = crate::error_recovery::crash_log_path(&app_data)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| app_data.join("local-insights"));
        let (merged_record, merged) = crate::error_recovery::record_crash_in_dir(&dir, record)?;
        Ok(serde_json::json!({
            "record": merged_record,
            "code": merged_record.code,
            "count": merged_record.count,
            "merged": merged,
            "localOnly": true,
            "note": if merged {
                "相同错误已合并到同一错误码，并写入本机日志（不上传）"
            } else {
                "已记录到本机错误日志（不上传）"
            },
        }))
    })
    .await
    .map_err(|e| format!("记录前端崩溃异常: {}", e))?
}

/// 读取本机已合并的前端崩溃记录（最近 N 条，倒序）。只读本机文件，不上传、不删用户文件。
#[tauri::command]
pub async fn list_frontend_crashes(
    app: tauri::AppHandle,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    let take = limit.unwrap_or(20).clamp(1, 200);
    tauri::async_runtime::spawn_blocking(move || {
        let app_data = app
            .path()
            .app_data_dir()
            .map_err(|e| format!("无法获取应用数据目录：{}", e))?;
        let dir = crate::error_recovery::crash_log_path(&app_data)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| app_data.join("local-insights"));
        let entries = crate::error_recovery::list_crashes_in_dir(&dir, take);
        Ok(serde_json::json!({
            "entries": entries,
            "localOnly": true,
            "note": "只读本机 frontend-crashes.json，不上传",
        }))
    })
    .await
    .map_err(|e| format!("读取前端崩溃日志异常: {}", e))?
}

/// 开发态前端崩溃结构化日志：把原始堆栈与模块定位追加写入本机
/// `local-insights/dev-crash-log.jsonl`（JSON Lines，仅本机、不上传、不删用户文件）。
/// 发布态前端默认不会调用；由 `IS_DEV` 守卫，便于下一轮复现定位。
#[tauri::command]
pub async fn record_dev_crash_log(
    app: tauri::AppHandle,
    code: Option<String>,
    kind: Option<String>,
    source: Option<String>,
    message: Option<String>,
    stack: Option<String>,
    view: Option<String>,
    state_path: Option<String>,
    task_stage: Option<String>,
    module: Option<String>,
    line: Option<u32>,
    column: Option<u32>,
    function_name: Option<String>,
    module_location: Option<String>,
    recent_actions: Option<Vec<String>>,
    at: Option<String>,
) -> Result<serde_json::Value, String> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let payload = serde_json::json!({
        "code": code.unwrap_or_default(),
        "kind": kind.unwrap_or_default(),
        "source": source.unwrap_or_else(|| "window-error".to_string()),
        "message": message.unwrap_or_default(),
        "stack": stack.unwrap_or_default(),
        "view": view.unwrap_or_default(),
        "statePath": state_path.unwrap_or_default(),
        "taskStage": task_stage.unwrap_or_default(),
        "module": module.unwrap_or_default(),
        "line": line.unwrap_or(0),
        "column": column.unwrap_or(0),
        "functionName": function_name.unwrap_or_default(),
        "moduleLocation": module_location.unwrap_or_default(),
        "recentActions": recent_actions.unwrap_or_default(),
        "at": at.unwrap_or_default(),
    });
    tauri::async_runtime::spawn_blocking(move || {
        let entry = crate::error_recovery::dev_entry_from_value(Some(&payload), now_ms);
        let app_data = app
            .path()
            .app_data_dir()
            .map_err(|e| format!("无法获取应用数据目录：{}", e))?;
        let dir = app_data.join("local-insights");
        let saved = crate::error_recovery::append_dev_crash_log_in_dir(&dir, entry)?;
        Ok(serde_json::json!({
            "entry": saved,
            "code": saved.code,
            "localOnly": true,
            "note": "开发态堆栈与模块定位已写入本机结构化日志（不上传）",
        }))
    })
    .await
    .map_err(|e| format!("记录开发态崩溃日志异常: {}", e))?
}

/// 读取本机开发态崩溃结构化日志（最近 N 条，倒序）。只读本机文件，不上传、不删用户文件。
#[tauri::command]
pub async fn list_dev_crash_logs(
    app: tauri::AppHandle,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    let take = limit.unwrap_or(20).clamp(1, crate::error_recovery::MAX_DEV_LOG_LINES);
    tauri::async_runtime::spawn_blocking(move || {
        let app_data = app
            .path()
            .app_data_dir()
            .map_err(|e| format!("无法获取应用数据目录：{}", e))?;
        let dir = app_data.join("local-insights");
        let entries = crate::error_recovery::list_dev_crash_logs_in_dir(&dir, take);
        Ok(serde_json::json!({
            "entries": entries,
            "localOnly": true,
            "note": "只读本机 dev-crash-log.jsonl，不上传",
        }))
    })
    .await
    .map_err(|e| format!("读取开发态崩溃日志异常: {}", e))?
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
    inputs: Option<Vec<String>>,
    channel: Channel<crate::creator_tool::CreatorEvent>,
) -> Result<serde_json::Value, String> {
    let summary = crate::tool_contract::summarize_list_arg("inputs", inputs.as_ref());
    let inputs = crate::tool_contract::require_string_list(
        "creator_analyze",
        "inputs",
        inputs,
        &summary,
        "至少要有一条作品链接",
        "请粘贴同一位 UP 主的多条单作品链接（每行一条）后再解析。",
    )?;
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
        crate::jobs::bind_output_dir(&task.id, &crate::creator_tool::default_output_dir());
        let res = crate::tasks::with_current_task(&task.id, || crate::creator_tool::analyze(&app2, inputs, &channel));
        match &res {
            Ok(r) => {
                crate::jobs::bind_output_dir(&task.id, &r.dir);
                let _ = crate::tasks::finish(&app2, &task.id, &format!("创作者画像已生成：{}", r.label));
                Ok(serde_json::to_value(r).unwrap_or_default())
            }
            Err(e) => {
                let _ = crate::tasks::fail(&app2, &task.id, e);
                Err(e.clone())
            }
        }
    })
    .await
    .map_err(|e| format!("UP 主作品解析异常: {}", e))?
}

#[tauri::command]
pub async fn creator_report(path: Option<String>) -> Result<String, String> {
    let summary = crate::tool_contract::summarize_text_arg("path", path.as_deref());
    let path = crate::tool_contract::require_non_empty_string(
        "creator_report",
        "path",
        path,
        &summary,
        "缺少创作者画像报告路径",
        "请先从报告历史里选择一份创作者画像。",
    )?;
    tauri::async_runtime::spawn_blocking(move || crate::creator_tool::report(&path))
        .await
        .map_err(|e| format!("读取创作者报告异常: {}", e))?
}

// ---------- 工具库 · 抖音兴趣卡（interest-card-cli 安装 / 登录 / 技能 / 列表 / 拉取 / AI 协作） ----------

/// 抖音兴趣卡：环境检查（Node.js / npm / npm 官方源 / CLI / 技能入口 / Claude）+ 本机保存的安装与拉取记录。
#[tauri::command]
pub async fn interest_card_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::interest_card::state(&app2))
        .await
        .map_err(|e| format!("读取抖音兴趣卡工具状态异常：{}", e))
}

/// 抖音兴趣卡：按官方指南安装 interest-card-cli 与配套技能（`--skip-login`，渠道码 zhendi）。
#[tauri::command]
pub async fn interest_card_install(
    app: tauri::AppHandle,
    channel: Channel<crate::interest_card::InterestEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::interest_card::install(&app2, &channel))
        .await
        .map_err(|e| format!("安装抖音兴趣卡 CLI 异常：{}", e))?
}

/// 抖音兴趣卡：`interest-card-cli login --json`（用户明确要扫码时传 `qr: true` 走 `--qr --json`）。
#[tauri::command]
pub async fn interest_card_login_start(qr: Option<bool>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::interest_card::login_start(qr.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("获取兴趣卡登录授权异常：{}", e))?
}

/// 抖音兴趣卡：授权链接发出后在后台等待 `interest-card-cli login --wait --link-sent --json`，
/// 用户确认 / 拒绝 / 过期时命令退出并返回结果（前端不用轮询）。
#[tauri::command]
pub async fn interest_card_login_wait(
    channel: Channel<crate::interest_card::InterestEvent>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::interest_card::login_wait(&channel))
        .await
        .map_err(|e| format!("等待兴趣卡授权异常：{}", e))?
}

/// 抖音兴趣卡：读取安装返回的 `data.entrySkill`（兴趣卡技能入口 SKILL.md）。
#[tauri::command]
pub async fn interest_card_skill(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || crate::interest_card::read_skill(&app2))
        .await
        .map_err(|e| format!("读取兴趣卡技能异常：{}", e))?
}

/// 抖音兴趣卡：`interest-card-cli list --json`（支持 `--keyword` / `--page`）。
#[tauri::command]
pub async fn interest_card_list(
    keyword: Option<String>,
    page: Option<u32>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::interest_card::list_cards(keyword.as_deref(), page)
    })
    .await
    .map_err(|e| format!("读取兴趣卡列表异常：{}", e))?
}

/// 抖音兴趣卡：`interest-card-cli pull <id> ./<目录> --json` 拉取到本地工作目录（重名自动换名，不覆盖）。
#[tauri::command]
pub async fn interest_card_pull(
    app: tauri::AppHandle,
    id: Option<String>,
    name: Option<String>,
    url: Option<String>,
    updated_at_text: Option<String>,
    dir_name: Option<String>,
) -> Result<serde_json::Value, String> {
    let id = id.unwrap_or_default();
    if id.trim().is_empty() {
        return Err(
            "缺少要拉取的兴趣卡 id。请先点「读取我的兴趣卡」，在列表里选择要协作的卡片再拉取。"
                .to_string(),
        );
    }
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::interest_card::pull_card(
            &app2,
            &id,
            name.as_deref().unwrap_or(""),
            url.as_deref().unwrap_or(""),
            updated_at_text.as_deref().unwrap_or(""),
            dir_name.as_deref().unwrap_or(""),
        )
    })
    .await
    .map_err(|e| format!("拉取兴趣卡异常：{}", e))?
}

/// 抖音兴趣卡：读取 `interest-card-cli --help` 与版本（给用户看可用命令）。
#[tauri::command]
pub async fn interest_card_help() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::interest_card::cli_help)
        .await
        .map_err(|e| format!("读取 interest-card-cli 帮助异常：{}", e))?
}

/// 抖音兴趣卡：让 Claude 按兴趣卡技能协作（生成 / 修改 / 发布），`style` 为 Claude 输入框选的资产风格预设提示词（可空），流式事件通过 channel 推送。
#[tauri::command]
pub async fn interest_card_chat(
    app: tauri::AppHandle,
    request: Option<String>,
    project_dir: Option<String>,
    mode: Option<String>,
    style: Option<String>,
    channel: Channel<crate::claude_runner::StreamEvent>,
) -> Result<serde_json::Value, String> {
    let request = request.unwrap_or_default();
    let mode = mode.unwrap_or_else(|| "edit".to_string());
    let style = style.unwrap_or_default();
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::interest_card::chat(
            &app2,
            &request,
            project_dir.as_deref(),
            &mode,
            Some(style.as_str()),
            &channel,
        )
    })
    .await
    .map_err(|e| format!("兴趣卡 AI 协作异常：{}", e))?
}

// ---------- 工具库 · 抖音造世界（造世界编辑器 / douyin-world CLI：状态 / 安装 Claude 技能 / 指南 / AI 协作） ----------

/// 抖音造世界：本机安装状态 / doctor 检查项 / Claude Skill / 实例 / 项目列表（只读）。
#[tauri::command]
pub async fn world_creator_state() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::world_creator::state)
        .await
        .map_err(|e| format!("读取抖音造世界状态异常：{}；请重试。", e))
}

/// 抖音造世界：为 Claude 安装 / 修复造世界技能（`douyin-world setup skill install --for claude`）。
#[tauri::command]
pub async fn world_creator_skill_install() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::world_creator::install_skill)
        .await
        .map_err(|e| format!("安装造世界 Claude Skill 异常：{}；请重试。", e))?
}

/// 抖音造世界：读取 `douyin-world guide <topic> --json` 指南文本（默认 workflow）。
#[tauri::command]
pub async fn world_creator_guide(topic: Option<String>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::world_creator::guide(topic.as_deref()))
        .await
        .map_err(|e| format!("读取造世界指南异常：{}；请重试。", e))?
}

/// 抖音造世界：`douyin-world --help` 与版本。
#[tauri::command]
pub async fn world_creator_help() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::world_creator::help)
        .await
        .map_err(|e| format!("读取 douyin-world 帮助异常：{}；请重试。", e))?
}

/// 抖音造世界：让 Claude 按造世界技能协作（新建 / 修改项目），流式事件通过 channel 推送。
#[tauri::command]
pub async fn world_creator_chat(
    app: tauri::AppHandle,
    request: Option<String>,
    project_dir: Option<String>,
    mode: Option<String>,
    channel: Channel<crate::claude_runner::StreamEvent>,
) -> Result<serde_json::Value, String> {
    let request = request.unwrap_or_default();
    let mode = mode.unwrap_or_else(|| "new".to_string());
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::world_creator::chat(
            &app2,
            &request,
            project_dir.as_deref(),
            &mode,
            &channel,
        )
    })
    .await
    .map_err(|e| format!("造世界 AI 协作异常：{}；请重试。", e))?
}

// ---------- 工具库 · 抖音兴趣卡工作台扩展（玩法设计卡 / 数值卡 / 美术资产库 / 质检验收） ----------

/// 兴趣卡 · 玩法设计卡：读取（不存在时返回默认模板）。
#[tauri::command]
pub async fn interest_card_design_read(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::design_read(&dir)
    })
    .await
    .map_err(|e| format!("读取玩法设计卡异常：{}；请重试。", e))?
}

/// 兴趣卡 · 玩法设计卡：保存（非空、≤20000 字）。
#[tauri::command]
pub async fn interest_card_design_save(app: tauri::AppHandle, project: String, markdown: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::design_save(&dir, &markdown)
    })
    .await
    .map_err(|e| format!("保存玩法设计卡异常：{}；请重试。", e))?
}

/// 兴趣卡 · 玩法设计卡：从工程自带 DESIGN.md 摘一版初稿（不写盘，前端确认后再保存）。
#[tauri::command]
pub async fn interest_card_design_from_design_md(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::design_from_design_md(&dir)
    })
    .await
    .map_err(|e| format!("读取 DESIGN.md 异常：{}；请重试。", e))?
}

/// 兴趣卡 · 数值卡：读取（不存在时返回默认模板）。
#[tauri::command]
pub async fn interest_card_balance_read(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::balance_read(&dir)
    })
    .await
    .map_err(|e| format!("读取数值卡异常：{}；请重试。", e))?
}

/// 兴趣卡 · 数值卡：保存（先校验；有 error 不写盘，返回 saved=false + issues）。
#[tauri::command]
pub async fn interest_card_balance_save(
    app: tauri::AppHandle,
    project: String,
    notes: Option<String>,
    params: Vec<crate::interest_card_studio::CardBalanceParam>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::balance_save(&dir, notes.as_deref().unwrap_or(""), params)
    })
    .await
    .map_err(|e| format!("保存数值卡异常：{}；请重试。", e))?
}

/// 兴趣卡 · 美术资产库：状态（素材清单 + 缩略预览 data URL + 计数）。
#[tauri::command]
pub async fn interest_card_assets_state(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::assets_state(&dir)
    })
    .await
    .map_err(|e| format!("读取兴趣卡素材库异常：{}；请重试。", e))?
}

/// 兴趣卡 · 只读扫描工程 design-src/ 里的美术图片（返回缩略 data URL，供协作页输入上方资产区展示）。
#[tauri::command]
pub async fn interest_card_design_assets(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::design_assets(&dir)
    })
    .await
    .map_err(|e| format!("读取兴趣卡工程素材异常：{}；请重试。", e))?
}

/// 兴趣卡 · 美术资产库：从 DESIGN.md 的「素材计划」表解析素材清单（与已有记录合并）。
#[tauri::command]
pub async fn interest_card_assets_plan(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::assets_plan(&dir)
    })
    .await
    .map_err(|e| format!("规划兴趣卡素材清单异常：{}；请重试。", e))?
}

/// 兴趣卡 · 美术资产库：按素材清单生图（风格预设 + 豆包/本地网关）+ 透明底抠图 + 质检记录。
#[tauri::command]
pub async fn interest_card_assets_generate(
    app: tauri::AppHandle,
    project: String,
    ids: Option<Vec<String>>,
    preset_id: Option<String>,
    style_prompt: Option<String>,
    channel: Channel<crate::interest_card::InterestEvent>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::path_ext::extend_process_path();
        let dir = project_dir(&app2, &project)?;
        let preset_dir = presets_config_dir(&app2).ok();
        let app_cfg = crate::config::load(&app2);
        let doubao = crate::game_asset_library::doubao_config_from(&app_cfg);
        let res = crate::interest_card_studio::assets_generate(
            &dir,
            ids,
            preset_id,
            style_prompt.as_deref(),
            preset_dir.as_deref(),
            doubao.as_ref(),
            &channel,
        );
        match &res {
            Ok(v) => app2.state::<crate::logger::Logger>().log_for(
                &dir,
                "INFO",
                "assets",
                &format!(
                    "兴趣卡素材生成：{}",
                    v.get("message").and_then(|m| m.as_str()).unwrap_or("")
                ),
            ),
            Err(e) => app2.state::<crate::logger::Logger>().log_for(
                &dir,
                "WARN",
                "assets",
                &format!("兴趣卡素材生成失败：{}", e),
            ),
        }
        res
    })
    .await
    .map_err(|e| format!("生成兴趣卡素材异常：{}；请重试。", e))?
}

/// 兴趣卡 · 美术资产库：手动添加一条素材记录。
#[tauri::command]
pub async fn interest_card_assets_add(
    app: tauri::AppHandle,
    project: String,
    name: String,
    usage: Option<String>,
    ratio: Option<String>,
    transparent: Option<bool>,
    category: Option<String>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::assets_add(
            &dir,
            &name,
            usage.as_deref().unwrap_or(""),
            ratio.as_deref().unwrap_or(""),
            transparent.unwrap_or(false),
            category.as_deref().unwrap_or("other"),
        )
    })
    .await
    .map_err(|e| format!("添加兴趣卡素材异常：{}；请重试。", e))?
}

/// 兴趣卡 · 美术资产库：移除素材记录（不删除任何文件）。
#[tauri::command]
pub async fn interest_card_assets_remove(app: tauri::AppHandle, project: String, id: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::assets_remove(&dir, &id)
    })
    .await
    .map_err(|e| format!("移除兴趣卡素材异常：{}；请重试。", e))?
}

/// 兴趣卡 · 美术资产库：确认 / 取消确认素材（只有已生成文件才能确认）。
#[tauri::command]
pub async fn interest_card_assets_confirm(
    app: tauri::AppHandle,
    project: String,
    ids: Option<Vec<String>>,
    confirmed: Option<bool>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::assets_confirm(&dir, ids, confirmed.unwrap_or(true))
    })
    .await
    .map_err(|e| format!("确认兴趣卡素材异常：{}；请重试。", e))?
}

/// 兴趣卡 · 质检 / 验收：状态（最近 verify / 卡面截图 / 验收清单）。
#[tauri::command]
pub async fn interest_card_qc_state(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::qc_state(&dir)
    })
    .await
    .map_err(|e| format!("读取兴趣卡质检状态异常：{}；请重试。", e))?
}

/// 兴趣卡 · 质检：运行 `interest-card-cli verify --json`（在卡片工程目录）。
#[tauri::command]
pub async fn interest_card_qc_verify(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let res = crate::interest_card_studio::qc_verify(&dir);
        if let Ok(v) = &res {
            app2.state::<crate::logger::Logger>().log_for(
                &dir,
                "INFO",
                "qc",
                &format!("兴趣卡 verify：{}", v.get("summary").and_then(|s| s.as_str()).unwrap_or("")),
            );
        }
        res
    })
    .await
    .map_err(|e| format!("运行兴趣卡 verify 异常：{}；请重试。", e))?
}

/// 兴趣卡 · 质检：运行 `interest-card-cli browser open --shot card --json` 截取整张卡面截图。
#[tauri::command]
pub async fn interest_card_qc_shot(app: tauri::AppHandle, project: String) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::qc_shot(&dir)
    })
    .await
    .map_err(|e| format!("运行兴趣卡卡面截图异常：{}；请重试。", e))?
}

/// 兴趣卡 · 验收清单：保存勾选 / 条目（≤30 项）。
#[tauri::command]
pub async fn interest_card_qc_checklist_save(
    app: tauri::AppHandle,
    project: String,
    items: Vec<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::interest_card_studio::qc_save_checklist(&dir, items)
    })
    .await
    .map_err(|e| format!("保存兴趣卡验收清单异常：{}；请重试。", e))?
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
        // 保留上一份报告用于生成「新通过 / 本次修复」清单；只读旧文件，不删用户数据。
        let prev_path = dir.join(".forge/verify/verification.json");
        if let Ok(old) = std::fs::read_to_string(&prev_path) {
            if !old.trim().is_empty() {
                let _ = std::fs::write(dir.join(".forge/verify/previous.json"), &old);
            }
        }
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
        // 同一份结果写入结构化验收报告，供「本地验收面板」与自升级门禁复用。
        let shared = crate::acceptance_report::from_verification(&report);
        let _ = crate::acceptance_report::save(&dir, &shared);
        // 失败自动保存快照与证据历史；通过自动清除旧错误（历史只增不删，供下次对比）
        let chan = channel.as_deref().unwrap_or("chat");
        let outcome = crate::verification::record_verification_outcome(&dir, &report, chan);
        // 验收失败项快照与一键复现：失败时自动保存可复现快照，通过时清除旧快照。
        if report.ok {
            let _ = crate::failure_snapshot::clear_all(&dir);
        } else if let Ok(outcome) = &outcome {
            if outcome.is_some() {
                if let Some(snap) = crate::failure_snapshot::from_verification(&dir, chan, None, None) {
                    let _ = crate::failure_snapshot::save(&dir, snap);
                }
            }
        }
        // 自动验收失败时把最近脱敏的 JS 错误片段附到报告中，便于自升级与验收失败时定位
        if !report.ok {
            let errors = crate::diagnostics::read_js_errors(&dir);
            let excerpt = crate::diagnostics::recent_error_excerpt(&errors, 8);
            if !excerpt.is_empty() {
                let _ = crate::verification::attach_recent_errors(&dir, js_error_excerpt_lines(&excerpt));
            }
        }
        let logger = app2.state::<crate::logger::Logger>();
        if let Err(e) = crate::acceptance_evidence::record_history(&dir, &report) {
            logger.log_for(
                &dir,
                "WARN",
                "verify",
                &format!("保存本地验收失败证据失败: {}", e),
            );
        }
        // 新的报告历史包含通过轮次（用于迭代前后通过率对比），与失败证据历史并存、互不覆盖。
        if let Some(view) = crate::acceptance_report_ex::build_view(Some(&report), None) {
            if let Err(e) = crate::acceptance_report_ex::record_history(&dir, &view) {
                logger.log_for(
                    &dir, "WARN", "verify",
                    &format!("保存验收报告历史失败: {}", e),
                );
            }
        }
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

// ---------- 项目级验证命令：配置 / 单命令执行 / 趋势 / 跳过单次（v2.33.95） ----------

/// 读取项目的验证命令配置（只从 `.forge/verify/config.json` 读取，不存在返回默认）。
#[tauri::command]
pub fn verify_config_get(app: tauri::AppHandle, project: String) -> Result<crate::verification::ProjectVerifyConfig, String> {
    let dir = project_dir(&app, &project)?;
    Ok(crate::verification::load_config(&dir))
}

/// 保存项目的验证命令配置（只写 `.forge/verify/config.json`，不碰用户源文件）。
#[tauri::command]
pub fn verify_config_save(
    app: tauri::AppHandle,
    project: String,
    config: crate::verification::ProjectVerifyConfig,
) -> Result<crate::verification::ProjectVerifyConfig, String> {
    let dir = project_dir(&app, &project)?;
    let saved = crate::verification::save_config(&dir, &config)?;
    let logger = app.state::<crate::logger::Logger>();
    logger.log_for(
        &dir, "INFO", "verify",
        &format!("项目验证配置已保存：{} 条命令，超时 {} 秒", saved.commands.len(), saved.timeout_secs),
    );
    Ok(saved)
}

/// 执行一条项目验证命令：按项目目录运行、透传退出码与分段 stdout/stderr、支持超时终止。
/// 长命令走 `async + spawn_blocking`，不冻结 WebView。
#[tauri::command]
pub async fn run_verify_command(
    app: tauri::AppHandle,
    project: String,
    command: String,
    id: Option<String>,
    label: Option<String>,
    category: Option<String>,
    timeout_secs: Option<u64>,
) -> Result<crate::verification::VerifyCommandResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let cfg = crate::verification::load_config(&dir);
        let id = id.unwrap_or_else(|| crate::verification::stable_command_id(&command));
        let label = label.unwrap_or_else(|| command.clone());
        let category = category.unwrap_or_else(|| "custom".to_string());
        let result = crate::verification::run_command(
            &dir, &command, timeout_secs.or(Some(cfg.timeout_secs)),
            &id, &label, &category,
        );
        let logger = app2.state::<crate::logger::Logger>();
        logger.log_for(
            &dir,
            if result.status == "fail" { "WARN" } else { "INFO" },
            "verify",
            &format!("项目验证命令 {}：{}（{}）", label, result.status, result.command),
        );
        Ok(result)
    })
    .await
    .map_err(|e| format!("执行项目验证命令异常: {}", e))?
}

/// 运行项目配置的全部验证命令，生成标准验收报告并写入趋势（失败自动落失败快照）。
#[tauri::command]
pub async fn run_project_verification(
    app: tauri::AppHandle,
    project: String,
    channel: Option<String>,
    skip_once: Option<bool>,
) -> Result<crate::verification::VerificationReport, String> {
    let app2 = app.clone();
    let chan = channel.unwrap_or_else(|| "chat".to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let cfg = crate::verification::load_config(&dir);
        let skip = skip_once.unwrap_or(false) || crate::verification::take_skip_once(&dir);
        let report = if skip {
            // 用户主动跳过单次校验：保留上一次检查项，标记为跳过，不删除任何历史产物。
            let mut r = crate::verification::run(&dir, Some(cfg.timeout_secs));
            r.skipped = r.checks.len() as u32;
            r.failed = 0;
            r.ok = true;
            r.summary = "本轮已跳过验证（用户主动跳过，不影响后续轮次）".to_string();
            for c in &mut r.checks { c.status = "skip".into(); }
            r
        } else {
            crate::verification::run_configured(&dir, &cfg, &chan)
        };
        let _ = crate::verification::save_report(&dir, &report);
        let shared = crate::acceptance_report::from_verification(&report);
        let _ = crate::acceptance_report::save(&dir, &shared);
        let _ = crate::verification::record_verification_outcome(&dir, &report, &chan);
        if let Some(view) = crate::acceptance_report_ex::build_view(Some(&report), None) {
            if let Err(e) = crate::acceptance_report_ex::record_history(&dir, &view) {
                app2.state::<crate::logger::Logger>().log_for(
                    &dir, "WARN", "verify", &format!("保存验收报告历史失败: {}", e),
                );
            }
        }
        let trend = crate::verification::trend_from_report(&report, &chan, skip);
        let _ = crate::verification::append_trend(&dir, trend, cfg.trend_limit);
        use tauri::Emitter;
        let _ = app2.emit("acceptance:result", &report);
        let logger = app2.state::<crate::logger::Logger>();
        logger.log_for(
            &dir,
            if report.ok { "INFO" } else { "WARN" },
            "verify",
            &format!("项目验证{}：{}", if skip { "（跳过）" } else { "" }, report.summary),
        );
        Ok(report)
    })
    .await
    .map_err(|e| format!("项目验证异常: {}", e))?
}

/// 读取最近 N 次验证趋势（只从本机 `.forge/verify/trend.json` 读取）。
#[tauri::command]
pub fn verify_trend(app: tauri::AppHandle, project: String) -> Result<Vec<crate::verification::VerifyTrendEntry>, String> {
    let dir = project_dir(&app, &project)?;
    Ok(crate::verification::load_trend(&dir))
}

/// 标记「跳过下一轮验证」：只写本机 `.forge/verify/skip-once.json`，消费一次即失效。
#[tauri::command]
pub fn verify_skip_once(app: tauri::AppHandle, project: String, channel: Option<String>) -> Result<bool, String> {
    let dir = project_dir(&app, &project)?;
    crate::verification::mark_skip_once(&dir, channel.as_deref().unwrap_or("chat"))?;
    Ok(true)
}

/// 生成结构化失败摘要（给「修复失败项」一键回灌用），只从本机报告读取。
#[tauri::command]
pub fn verify_failure_summary(app: tauri::AppHandle, project: String) -> Result<String, String> {
    let dir = project_dir(&app, &project)?;
    let text = std::fs::read_to_string(dir.join(".forge/verify/verification.json")).unwrap_or_default();
    let report: crate::verification::VerificationReport = match serde_json::from_str(&text) {
        Ok(r) => r,
        Err(_) => return Ok("当前没有可读取的验证报告，请先运行一次项目验证。".to_string()),
    };
    Ok(crate::verification::fix_prompt(&report))
}

// ---------- 本地验收报告：逐项定位 / 单项重试 / 门禁复用 ----------

/// 运行结构化本地验收：逐项广播 `acceptance:progress`，完成后广播 `acceptance:result`。
#[tauri::command]
pub async fn run_local_acceptance(
    app: tauri::AppHandle,
    project: String,
    timeout_secs: Option<u64>,
    only_ids: Option<Vec<String>>,
) -> Result<crate::acceptance_report::AcceptanceReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let timeout = timeout_secs.or_else(|| config::load(&app2).verify_timeout_secs);
        let report = crate::acceptance_report::run(
            &app2, &dir, &project, timeout, only_ids.as_deref(),
        )?;
        let logger = app2.state::<crate::logger::Logger>();
        logger.log_for(
            &dir,
            if report.ok { "INFO" } else { "WARN" },
            "verify",
            &format!("本地验收报告：{}", report.summary),
        );
        Ok(report)
    })
    .await
    .map_err(|e| format!("运行本地验收异常: {}", e))?
}

/// 单项 / 多项重试：只重跑指定 id，其余结论沿用上一份报告。
#[tauri::command]
pub async fn retry_acceptance_item(
    app: tauri::AppHandle,
    project: String,
    ids: Vec<String>,
    timeout_secs: Option<u64>,
) -> Result<crate::acceptance_report::AcceptanceReport, String> {
    if ids.is_empty() {
        return Err("请至少选择一个要重试的检查项。".into());
    }
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let timeout = timeout_secs.or_else(|| config::load(&app2).verify_timeout_secs);
        crate::acceptance_report::retry(&app2, &dir, &project, &ids, timeout)
    })
    .await
    .map_err(|e| format!("重试验收项异常: {}", e))?
}

/// 读取最近一次验收报告（不存在返回 null）。
#[tauri::command]
pub async fn acceptance_report(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::acceptance_report::AcceptanceReport>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::acceptance_report::load(&dir))
    })
    .await
    .map_err(|e| format!("读取验收报告异常: {}", e))?
}

/// 自升级前门禁：复用同一份验收报告，失败项逐条列出。
#[tauri::command]
pub async fn acceptance_gate_from_report(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<String>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::acceptance_report::load(&dir).as_ref().and_then(crate::acceptance_report::gate_message))
    })
    .await
    .map_err(|e| format!("检查验收门禁异常: {}", e))?
}

// ---------- 验收报告明细 / 历史通过率 / 勾选修复摘要（v2.33.103） ----------

/// 读取当前验收报告的逐项明细：期望行为 / 实际行为 / 相关产物路径 / 本机日志入口。
#[tauri::command]
pub async fn acceptance_report_view(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::acceptance_report_ex::AcceptanceReportView>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let verification = std::fs::read_to_string(dir.join(".forge/verify/verification.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<crate::verification::VerificationReport>(&t).ok());
        let structured = crate::acceptance_report::load(&dir);
        Ok(crate::acceptance_report_ex::build_view(verification.as_ref(), structured.as_ref()))
    })
    .await
    .map_err(|e| format!("读取验收报告明细失败：{}；请点「刷新报告」重试。", e))?
}

/// 读取验收历史（含通过轮次与通过率），新到旧，最多 30 条。
#[tauri::command]
pub async fn acceptance_report_history(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<crate::acceptance_report_ex::ReportHistoryEntry>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::acceptance_report_ex::list_history(&dir)
    })
    .await
    .map_err(|e| format!("读取验收历史失败：{}；请点「刷新」重试。", e))?
}

/// 读取一条历史报告的完整明细（逐项期望 / 实际 / 产物）。
#[tauri::command]
pub async fn acceptance_report_history_detail(
    app: tauri::AppHandle,
    project: String,
    id: String,
) -> Result<crate::acceptance_report_ex::ReportHistoryEntry, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::acceptance_report_ex::read_history(&dir, &id)
    })
    .await
    .map_err(|e| format!("读取这条验收历史失败：{}；请从列表里重新选择。", e))?
}

/// 迭代前后通过率对比：当前验收与指定历史相比，已修复 / 仍失败 / 新增失败。
#[tauri::command]
pub async fn acceptance_report_compare(
    app: tauri::AppHandle,
    project: String,
    history_id: String,
) -> Result<crate::acceptance_report_ex::PassRateComparison, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let previous = crate::acceptance_report_ex::read_history(&dir, &history_id)?;
        let verification = std::fs::read_to_string(dir.join(".forge/verify/verification.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<crate::verification::VerificationReport>(&t).ok());
        let structured = crate::acceptance_report::load(&dir);
        let current = crate::acceptance_report_ex::build_view(verification.as_ref(), structured.as_ref())
            .ok_or_else(|| "当前没有可对比的验收报告；请先运行一次本机验收。".to_string())?;
        Ok(crate::acceptance_report_ex::compare(&previous, &current))
    })
    .await
    .map_err(|e| format!("对比验收通过率失败：{}；请重试。", e))?
}

/// 按勾选的失败项生成结构化修复请求文本；前端只预填到 Claude 输入框，不自动发送。
#[tauri::command]
pub async fn acceptance_fix_prompt(
    app: tauri::AppHandle,
    project: String,
    ids: Vec<String>,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let verification = std::fs::read_to_string(dir.join(".forge/verify/verification.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<crate::verification::VerificationReport>(&t).ok());
        let structured = crate::acceptance_report::load(&dir);
        let view = crate::acceptance_report_ex::build_view(verification.as_ref(), structured.as_ref())
            .ok_or_else(|| "本机还没有验收报告；请先运行一次验收，再生成修复请求。".to_string())?;
        crate::acceptance_report_ex::generate_fix_prompt(&view, &ids)
    })
    .await
    .map_err(|e| format!("生成修复请求失败：{}；请重试。", e))?
}

// ---------- 本地验收失败证据包 / 历史对比（只读本机，不联网） ----------

/// 读取最近一次验收失败的证据明细：期望 / 实际 / 产物路径 / 时间戳 + 可复制的本机修复上下文。
#[tauri::command]
pub async fn acceptance_failure_evidence(
    app: tauri::AppHandle,
    project: String,
    history_id: Option<String>,
) -> Result<Option<crate::acceptance_evidence::FailureEvidencePack>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        if let Some(id) = history_id.filter(|s| !s.trim().is_empty()) {
            return crate::acceptance_evidence::read_history_pack(&dir, &id).map(Some);
        }
        Ok(crate::acceptance_evidence::latest_pack(&dir))
    })
    .await
    .map_err(|e| format!("读取验收失败证据异常: {}", e))?
}

/// 最近一次验收的逐条失败明细：验收项 / 期望 / 实际 / 产物路径 / 日志入口。
/// 只读本机报告与失败快照，给前端渲染可定位的失败清单；不联网、不写用户文件。
#[tauri::command]
pub async fn acceptance_failure_details(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::acceptance_evidence::FailureDetailPack>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::acceptance_evidence::latest_failure_details(&dir))
    })
    .await
    .map_err(|e| format!("读取验收失败明细异常: {}", e))?
}

/// 同一项目内按时间倒序读取失败历史（最多 30 条，只存在 `.forge/verify/history/`）。
#[tauri::command]
pub async fn acceptance_failure_history(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<crate::acceptance_evidence::FailureHistoryEntry>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::acceptance_evidence::list_history(&dir)
    })
    .await
    .map_err(|e| format!("读取验收失败历史异常: {}", e))?
}

/// 将一条历史证据与当前验收结果对比：已修复 / 仍失败 / 新增失败。
#[tauri::command]
pub async fn acceptance_failure_compare(
    app: tauri::AppHandle,
    project: String,
    history_id: String,
) -> Result<crate::acceptance_evidence::FailureComparison, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let previous = crate::acceptance_evidence::read_history_pack(&dir, &history_id)?;
        let current = crate::acceptance_evidence::latest_pack(&dir).ok_or_else(|| {
            "当前没有新的验收失败结果，请先运行一次验收再对比。".to_string()
        })?;
        Ok(crate::acceptance_evidence::compare_history(&previous, &current))
    })
    .await
    .map_err(|e| format!("对比验收失败历史异常: {}", e))?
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

// ---------- 本地验收失败项收口清单：逐项确认 + 阻止带失败项收尾（仅本机） ----------

/// 读取 / 初始化收口清单；只写应用数据目录，不碰用户项目文件。
#[tauri::command]
pub async fn acceptance_checklist_load(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::acceptance_gate::AcceptanceGateState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::acceptance_gate::ensure(&app2, &project)
    })
    .await
    .map_err(|e| format!("读取本地验收收口清单失败：{}；请点「刷新清单」重试。", e))?
}

/// 保存整份收口清单；有失败项时 canFinish=false，界面据此阻止收尾。
#[tauri::command]
pub async fn acceptance_checklist_save(
    app: tauri::AppHandle,
    project: String,
    items: Vec<crate::acceptance_gate::ChecklistItem>,
) -> Result<crate::acceptance_gate::AcceptanceGateState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = crate::acceptance_gate::gate_root(&app2)?;
        let mut st = crate::acceptance_gate::load(&root);
        st.project = project;
        st.items = items;
        st.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        crate::acceptance_gate::save(&app2, st)
    })
    .await
    .map_err(|e| format!("保存本地验收收口清单失败：{}；请检查应用数据目录权限后重试。", e))?
}

/// 更新单项结论；失败必须写明原因与修复动作，否则返回人话提示。
#[tauri::command]
pub async fn acceptance_checklist_update(
    app: tauri::AppHandle,
    project: String,
    id: String,
    status: String,
    detail: String,
    repair_action: String,
) -> Result<crate::acceptance_gate::AcceptanceGateState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::acceptance_gate::update_item(&app2, &project, &id, &status, &detail, &repair_action)
    })
    .await
    .map_err(|e| format!("更新验收清单失败：{}；请重试。", e))?
}

/// 从最近一次本地验收报告生成收口清单；失败项的修复建议直接继承。
#[tauri::command]
pub async fn acceptance_checklist_from_report(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::acceptance_gate::AcceptanceGateState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let report = crate::acceptance_report::load(&dir).ok_or_else(|| {
            "本机还没有验收报告；请先在「本地验收面板」跑一次全部重跑，再生成收口清单。".to_string()
        })?;
        let rows = report.items.into_iter().map(|it| {
            (it.id, it.label, it.status, it.stderr_tail, it.repair_hint)
        }).collect();
        let root = crate::acceptance_gate::gate_root(&app2)?;
        let mut st = crate::acceptance_gate::load(&root);
        st.project = project;
        st.items = crate::acceptance_gate::from_report_items(rows);
        st.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        crate::acceptance_gate::save(&app2, st)
    })
    .await
    .map_err(|e| format!("从本机验收报告生成收口清单失败：{}", e))?
}

/// 迭代收尾门禁：有失败项直接拒绝并说明原因；只有全部通过 / 跳过才放行。
#[tauri::command]
pub async fn acceptance_checklist_finish(
    app: tauri::AppHandle,
    project: String,
    outcome: String,
) -> Result<crate::acceptance_gate::AcceptanceGateState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::acceptance_gate::finish_guard(&app2, &project, &outcome)
    })
    .await
    .map_err(|e| format!("检查本地验收门禁失败：{}；请重试。", e))?
}

/// 下一轮自升级可直接继承的提示词（最近一次失败项 + 修复动作 + 本机路径）。
#[tauri::command]
pub async fn acceptance_inheritance_prompt(
    app: tauri::AppHandle,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = crate::acceptance_gate::gate_root(&app2)?;
        Ok(crate::acceptance_gate::inheritance_prompt(&crate::acceptance_gate::load(&root)))
    })
    .await
    .map_err(|e| format!("读取上一轮验收继承信息失败：{}；请重试。", e))?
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

/// 读取最近一次验收失败的聚类诊断卡片（断言 / 运行时 / 视觉），只从本机快照与报告生成。
#[tauri::command]
pub async fn verify_failure_clusters(
    app: tauri::AppHandle,
    project: String,
) -> Result<Vec<crate::verification::FailureCluster>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let snapshot = crate::verification::read_failure_snapshot(&dir);
        let report = serde_json::from_str::<crate::verification::VerificationReport>(
            &std::fs::read_to_string(dir.join(".forge/verify/verification.json")).unwrap_or_default(),
        )
        .ok();
        let ignore = crate::verification::read_ignore_store(&dir);
        Ok(crate::verification::clusters_from_snapshot_with_ignore(
            snapshot.as_ref(), report.as_ref(), Some(&ignore),
        ))
    })
    .await
    .map_err(|e| format!("读取失败诊断聚类异常: {}", e))?
}

/// verify-gate：有失败时先确认诊断卡片，才允许生成一键修复上下文。
#[tauri::command]
pub async fn verify_gate_check(
    app: tauri::AppHandle,
    project: String,
    confirmed: bool,
) -> Result<crate::verification::VerifyGateDecision, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let snapshot = crate::verification::read_failure_snapshot(&dir);
        let report = serde_json::from_str::<crate::verification::VerificationReport>(
            &std::fs::read_to_string(dir.join(".forge/verify/verification.json")).unwrap_or_default(),
        )
        .ok();
        let ignore = crate::verification::read_ignore_store(&dir);
        Ok(crate::verification::gate_decision_with_ignore(
            snapshot.as_ref(), report.as_ref(), confirmed, Some(&ignore),
        ))
    })
    .await
    .map_err(|e| format!("本地验收门禁检查异常: {}", e))?
}

/// 生成精简修复上下文：聚类诊断 + 相关日志片段（脱敏）+ 失败截图路径 + 可直接发给 Claude 的提示词。
/// 全程只读本机项目目录，不联网、不上传、不修改用户文件。
#[tauri::command]
pub async fn verify_fix_context(
    app: tauri::AppHandle,
    project: String,
    confirmed: bool,
) -> Result<crate::verification::VerifyFixContext, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let snapshot = crate::verification::read_failure_snapshot(&dir);
        let report = serde_json::from_str::<crate::verification::VerificationReport>(
            &std::fs::read_to_string(dir.join(".forge/verify/verification.json")).unwrap_or_default(),
        )
        .ok();
        let ignore = crate::verification::read_ignore_store(&dir);
        let decision = crate::verification::gate_decision_with_ignore(
            snapshot.as_ref(), report.as_ref(), confirmed, Some(&ignore),
        );
        if !decision.can_generate_fix {
            return Err(format!("{}（请先查看验收面板的失败诊断卡片并确认）", decision.message));
        }
        // 日志片段：当前项目的落盘日志 + 已脱敏的 JS 错误，只读最后若干条。
        let log_lines: Vec<String> = crate::logger::Logger::read_project_dir(&dir, 200)
            .into_iter()
            .map(|e| format!("[{}] [{}] [{}] {}", e.time, e.level, e.scope, e.message))
            .collect();
        let errors = crate::diagnostics::read_js_errors(&dir);
        let js_errors: Vec<String> = crate::diagnostics::recent_error_excerpt(&errors, 8)
            .into_iter()
            .map(|e| {
                let msg = e.get("message").and_then(|v| v.as_str()).unwrap_or("");
                let stack = e.get("stack").and_then(|v| v.as_str()).unwrap_or("");
                let time = e.get("time").and_then(|v| v.as_str()).unwrap_or("");
                format!("[{}] {} {}", time, msg, stack.lines().next().unwrap_or(""))
            })
            .collect();
        Ok(crate::verification::collect_fix_context(
            &dir,
            snapshot.as_ref(),
            report.as_ref(),
            &log_lines,
            &js_errors,
        ))
    })
    .await
    .map_err(|e| format!("生成修复上下文异常: {}", e))?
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

/// 读取本地验收忽略规则 / 白名单（只读 `.forge/verify/ignored.json`）。
#[tauri::command]
pub async fn verify_ignore_list(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::verification::IgnoreStore, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::verification::read_ignore_store(&dir))
    })
    .await
    .map_err(|e| format!("读取验收忽略规则异常: {}", e))?
}

/// 按一次性上下文 ID 生成单项修复提示词：只发这一项的诊断、文件位置和相关的少量日志。
#[tauri::command]
pub async fn verify_item_fix_context(
    app: tauri::AppHandle,
    project: String,
    task_context_id: String,
) -> Result<crate::verification::VerifyFixContext, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let Some(snapshot) = crate::verification::read_failure_snapshot(&dir) else {
            return Err("没有找到最近的验收失败诊断，请先重新运行验收。".to_string());
        };
        let log_lines: Vec<String> = crate::logger::Logger::read_project_dir(&dir, 120)
            .into_iter()
            .map(|e| format!("[{}] [{}] [{}] {}", e.time, e.level, e.scope, e.message))
            .collect();
        let errors = crate::diagnostics::read_js_errors(&dir);
        let js_errors: Vec<String> = crate::diagnostics::recent_error_excerpt(&errors, 8)
            .into_iter()
            .map(|e| e.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string())
            .filter(|s| !s.is_empty())
            .collect();
        crate::verification::single_fix_context(&dir, &snapshot, &task_context_id, &log_lines, &js_errors)
    })
    .await
    .map_err(|e| format!("生成单项修复上下文异常: {}", e))?
}

/// 忽略一条失败规则（必须写明原因）；规则只写在本机项目目录。
#[tauri::command]
pub async fn verify_ignore_add(
    app: tauri::AppHandle,
    project: String,
    task_context_id: String,
    reason: String,
) -> Result<crate::verification::IgnoreStore, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let Some(snapshot) = crate::verification::read_failure_snapshot(&dir) else {
            return Err("没有找到最近的验收失败诊断，请先重新运行验收。".to_string());
        };
        let item = crate::verification::find_failure_by_context(&snapshot, &task_context_id)
            .ok_or_else(|| "这条失败项已过期，请重新验收后再忽略。".to_string())?;
        if crate::verification::is_ignored(&crate::verification::read_ignore_store(&dir), item) {
            return Err("这条失败规则已被忽略，无需重复添加。".to_string());
        }
        let store = crate::verification::add_ignore_rule(&dir, item, &reason)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "verify",
            &format!("忽略验收规则 {}：{}", item.label, reason.trim().chars().take(120).collect::<String>()),
        );
        Ok(store)
    })
    .await
    .map_err(|e| format!("添加验收忽略规则异常: {}", e))?
}

/// 删除一条本地忽略规则，恢复该项验收。
#[tauri::command]
pub async fn verify_ignore_remove(
    app: tauri::AppHandle,
    project: String,
    key: String,
) -> Result<crate::verification::IgnoreStore, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let store = crate::verification::remove_ignore_rule(&dir, &key)?;
        app2.state::<crate::logger::Logger>().log_for(&dir, "INFO", "verify", "恢复一条本地验收忽略规则");
        Ok(store)
    })
    .await
    .map_err(|e| format!("删除验收忽略规则异常: {}", e))?
}

/// 设置白名单：白名单内的检查项永远会报失败，不允许被本地规则忽略。
#[tauri::command]
pub async fn verify_whitelist_set(
    app: tauri::AppHandle,
    project: String,
    check_ids: Vec<String>,
) -> Result<crate::verification::IgnoreStore, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::verification::set_whitelist(&dir, check_ids)
    })
    .await
    .map_err(|e| format!("设置验收白名单异常: {}", e))?
}

/// 验收通过后的简短清单：新通过 / 本次修复 / 跳过 / 本地忽略的规则。
#[tauri::command]
pub async fn verify_pass_checklist(
    app: tauri::AppHandle,
    project: String,
) -> Result<crate::verification::PassChecklist, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let report: Option<crate::verification::VerificationReport> = serde_json::from_str(
            &std::fs::read_to_string(dir.join(".forge/verify/verification.json")).unwrap_or_default(),
        )
        .ok();
        let Some(report) = report else {
            return Err("还没有本地验收结果，请先运行一次验收。".to_string());
        };
        let previous: Option<crate::verification::VerificationReport> = serde_json::from_str(
            &std::fs::read_to_string(dir.join(".forge/verify/previous.json")).unwrap_or_default(),
        )
        .ok();
        let store = crate::verification::read_ignore_store(&dir);
        Ok(crate::verification::pass_checklist(&report, previous.as_ref(), &store))
    })
    .await
    .map_err(|e| format!("生成验收通过清单异常: {}", e))?
}

// ---------- 验收失败项快照与一键复现（本机，不联网、不上传） ----------

/// 读取最近一次失败项快照（含检查 id / 提示文案 / DOM / 截图路径），没有返回 null。
#[tauri::command]
pub async fn failure_repro_load(
    app: tauri::AppHandle,
    project: String,
) -> Result<Option<crate::failure_snapshot::ReproSnapshot>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        Ok(crate::failure_snapshot::load(&dir))
    })
    .await
    .map_err(|e| format!("读取失败项快照异常: {}", e))?
}

/// 保存最近一次失败项快照（可来自前端 ui-error 捕获；DOM / 截图先持久化再给 id）。
#[tauri::command]
pub async fn failure_repro_save(
    app: tauri::AppHandle,
    project: String,
    snapshot: crate::failure_snapshot::ReproSnapshot,
    screenshot_data_url: Option<String>,
) -> Result<crate::failure_snapshot::ReproSnapshot, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let mut snap = snapshot;
        if let Some(data) = screenshot_data_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let name = crate::failure_snapshot::save_screenshot(&dir, data)?;
            for item in snap.items.iter_mut() {
                if item.screenshot.trim().is_empty() {
                    item.screenshot = name.clone();
                }
            }
        }
        let saved = crate::failure_snapshot::save(&dir, snap)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "WARN",
            "verify",
            &format!("保存验收失败项快照：{} 项", saved.items.len()),
        );
        Ok(saved)
    })
    .await
    .map_err(|e| format!("保存失败项快照异常: {}", e))?
}

/// 从 verification 最近失败快照同步一份可复现快照，自动带 DOM 片段与截图路径。
#[tauri::command]
pub async fn failure_repro_from_verification(
    app: tauri::AppHandle,
    project: String,
    channel: String,
    dom_snippet: Option<String>,
    screenshot: Option<String>,
) -> Result<Option<crate::failure_snapshot::ReproSnapshot>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let snap = crate::failure_snapshot::from_verification(
            &dir,
            &channel,
            dom_snippet.as_deref(),
            screenshot.as_deref(),
        );
        match snap {
            Some(s) => crate::failure_snapshot::save(&dir, s).map(Some),
            None => Ok(None),
        }
    })
    .await
    .map_err(|e| format!("同步失败项快照异常: {}", e))?
}

/// 读取快照里的截图，返回 data URL（仅限快照目录内，≤8MB）。
#[tauri::command]
pub async fn failure_repro_screenshot(
    app: tauri::AppHandle,
    project: String,
    name: String,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::failure_snapshot::screenshot_data_url(&dir, &name)
    })
    .await
    .map_err(|e| format!("读取失败截图异常: {}", e))?
}

/// 生成「仅重跑失败项」命令 id 列表；ui-error 等无本地命令的项跳过并给说明。
#[tauri::command]
pub async fn failure_repro_rerun_ids(
    app: tauri::AppHandle,
    project: String,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let snap = crate::failure_snapshot::load(&dir)
            .ok_or_else(|| "还没有失败项快照；请先运行一次验收，或点「保存失败快照」。".to_string())?;
        let (ids, note) = crate::failure_snapshot::rerun_ids(&snap);
        Ok(serde_json::json!({ "ids": ids, "note": note }))
    })
    .await
    .map_err(|e| format!("生成重跑清单异常: {}", e))?
}

/// 把最近一次失败快照打包为独立本机诊断目录（JSON / DOM / 复现步骤 / 截图 / README）。
#[tauri::command]
pub async fn failure_repro_export(
    app: tauri::AppHandle,
    project: String,
    dest: String,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let snap = crate::failure_snapshot::load(&dir)
            .ok_or_else(|| "还没有失败项快照，无法导出；请先运行一次验收或保存失败快照。".to_string())?;
        let target = crate::failure_snapshot::validate_dest(&dir, &dest)?;
        let out = crate::failure_snapshot::export_diagnostic_dir(&dir, &target, &snap)?;
        app2.state::<crate::logger::Logger>().log_for(
            &dir,
            "INFO",
            "verify",
            &format!("本机导出验收失败诊断目录：{}", out.display()),
        );
        Ok(out.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("导出失败诊断目录异常: {}", e))?
}

/// 重跑通过后清除旧失败快照（与 verification 的失败快照一起清，只删应用产物）。
#[tauri::command]
pub async fn failure_repro_clear(
    app: tauri::AppHandle,
    project: String,
) -> Result<(), String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        crate::failure_snapshot::clear(&dir)
    })
    .await
    .map_err(|e| format!("清除失败项快照异常: {}", e))?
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
    warn_percent: Option<u32>,
    usage: Option<Vec<u32>>,
) -> Result<crate::context::ContextEstimate, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cli_usage = match usage.as_deref() {
            Some([a, b, c, d]) => Some((*a, *b, *c, *d)),
            _ => None,
        };
        Ok(crate::context::estimate_context_with(
            &messages,
            budget,
            summary.as_deref(),
            warn_percent,
            cli_usage,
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
pub async fn preview_context_compression(
    messages: Vec<crate::context::ContextMessage>,
    keep_recent: Option<usize>,
) -> Result<crate::context::CompressionPreview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let keep = keep_recent.unwrap_or(crate::context::DEFAULT_KEEP_RECENT).min(40);
        Ok(crate::context::preview_compression(&messages, keep))
    })
    .await
    .map_err(|e| format!("生成压缩预览异常: {}", e))?
}

#[tauri::command]
pub async fn compress_context(
    app: tauri::AppHandle,
    project: String,
    messages: Vec<crate::context::ContextMessage>,
    keep_recent: Option<usize>,
    reason: Option<String>,
) -> Result<crate::context::CompressionResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let keep = keep_recent.unwrap_or(crate::context::DEFAULT_KEEP_RECENT).min(40);
        let res = crate::context::summarize_conversation(&messages, keep, Some(&dir));
        // 开启新会话段：原对话归档 + 清掉 Claude 的 session_id（只改项目元数据中的会话引用）。
        let segment = crate::context::archive_segment(
            &dir,
            &messages,
            &res.summary,
            reason.as_deref().unwrap_or(""),
        );
        let meta_file = dir.join(".forge/project.json");
        let mut session_reset = false;
        if let Ok(text) = std::fs::read_to_string(&meta_file) {
            if let Ok(mut meta) = serde_json::from_str::<serde_json::Value>(&text) {
                if meta.get("sessionId").and_then(|v| v.as_str()).unwrap_or("").len() > 0 {
                    meta["sessionId"] = serde_json::Value::String(String::new());
                    if let Ok(json) = serde_json::to_string_pretty(&meta) {
                        session_reset = std::fs::write(&meta_file, json).is_ok();
                    }
                }
            }
        }
        let logger = app2.state::<crate::logger::Logger>();
        logger.log_for(
            &dir,
            "INFO",
            "context",
            &format!(
                "压缩对话上下文：压缩 {} 条，保留 {} 条，归档会话段 {}，新会话段 {}",
                res.dropped_count, res.kept_count, segment.id, session_reset
            ),
        );
        Ok(crate::context::CompressionResult {
            summary: res.summary,
            dropped_count: res.dropped_count,
            kept_count: res.kept_count,
            tokens_before: res.tokens_before,
            tokens_after: res.tokens_after,
            path: res.path,
            saved_at: res.saved_at,
            segment_id: segment.id,
            session_reset,
        })
    })
    .await
    .map_err(|e| format!("压缩上下文异常: {}", e))?
}

#[tauri::command]
pub fn context_segments_list(app: tauri::AppHandle, project: String) -> Result<Vec<crate::context::ContextSegment>, String> {
    let dir = project_dir(&app, &project)?;
    Ok(crate::context::list_segments(&dir))
}

#[tauri::command]
pub fn context_segment_detail(
    app: tauri::AppHandle,
    project: String,
    id: String,
) -> Result<crate::context::ContextSegment, String> {
    let dir = project_dir(&app, &project)?;
    crate::context::read_segment(&dir, &id)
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
    let removed = crate::tasks::remove_finished(&id);
    if removed {
        // 重试启动后旧记录移出历史：输出目录登记也一并回收，避免长期运行后注册表膨胀。
        // 只摘掉内存里的路径引用，绝不触碰目录里的任何文件。
        crate::jobs::unbind_output_dir(&id);
    }
    removed
}

/// 取任务的原始重试参数。前端即使刚启动、任务历史还没拉回来，
/// 也能直接凭 jobId 一键重试，不必依赖内存里的任务列表。
#[tauri::command]
pub fn tool_job_retry_payload(id: String) -> Option<serde_json::Value> {
    crate::tasks::get(&id).and_then(|rec| rec.retry)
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

/// 四维评分 + 双轨评分 + 可点击改进清单。
#[tauri::command]
pub fn design_review_tracks(
    report: crate::design_review::ReviewReport,
) -> Result<serde_json::Value, String> {
    let tracks = crate::design_review::dual_track(&report);
    Ok(serde_json::json!({
        "structureScore": tracks.structure_score,
        "visualScore": tracks.visual_score,
        "structure": tracks.structure,
        "visual": tracks.visual,
        "dimensions": tracks.dimensions,
        "improvements": crate::design_review::improvement_list(&report),
    }))
}

/// 读取同一面板历次自检的评分记录（本地项目应用产物，不上传）。
#[tauri::command]
pub async fn design_review_iterations(
    app: tauri::AppHandle,
    project: String,
    scope: String,
) -> Result<crate::design_review::ReviewIterationState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        if scope != "ui" && scope != "proto" {
            return Err("自检范围只支持原型（proto）或 UI 设计稿（ui）".to_string());
        }
        Ok(crate::design_review::load_iterations(&dir, &scope))
    })
    .await
    .map_err(|e| format!("读取迭代评分异常: {}", e))?
}

/// 记录一轮自检评分，供下一轮在同一面板对比前后分数。
#[tauri::command]
pub async fn design_review_iteration_save(
    app: tauri::AppHandle,
    project: String,
    scope: String,
    label: String,
    report: crate::design_review::ReviewReport,
) -> Result<crate::design_review::ReviewIterationState, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        if scope != "ui" && scope != "proto" {
            return Err("自检范围只支持原型（proto）或 UI 设计稿（ui）".to_string());
        }
        let tracks = crate::design_review::dual_track(&report);
        crate::design_review::append_iteration(&dir, &scope, &label, &report, &tracks)
    })
    .await
    .map_err(|e| format!("保存迭代评分异常: {}", e))?
}

/// 采集当前产物 HTML 的 DOM 快照到本机 `.forge/design-review/snapshots/`。
/// 不截图、不联网、不上传：快照只用于自检定位与下一轮对比，绝不修改用户源文件。
#[tauri::command]
pub async fn capture_design_snapshot(
    app: tauri::AppHandle,
    project: String,
    scope: String,
    page_index: Option<usize>,
    html: Option<String>,
) -> Result<String, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let (content, rel) = if let Some(text) = html {
            if text.trim().is_empty() {
                return Err("当前产物还没有可保存的 HTML 内容，请先生成预览后再采集。".to_string());
            }
            (text, if scope == "ui" { "ui-capture.html" } else { "prototype-capture.html" }.to_string())
        } else if scope == "ui" {
            let idx = page_index.ok_or_else(|| "请先在画廊里选择一页，再采集 DOM 快照。".to_string())?;
            let pages = crate::ui_design::pages(&dir);
            let page = pages.get(idx).ok_or_else(|| "这一页的设计稿清单不存在，请重新分析后再采集。".to_string())?;
            (crate::ui_design::read_design(&dir, idx)?, crate::ui_design::design_rel(&page.name))
        } else {
            (crate::prototype::read_html(&dir)?, "prototype/index.html".to_string())
        };
        let snapshot_dir = crate::design_review::reports_dir(&dir).join("snapshots");
        std::fs::create_dir_all(&snapshot_dir)
            .map_err(|e| format!("创建快照目录失败：{}（请确认项目 .forge 目录可写）", e))?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
        let path = snapshot_dir.join(format!("{}.html", stamp));
        std::fs::write(&path, content)
            .map_err(|e| format!("保存 DOM 快照失败：{}（请确认 .forge/design-review/snapshots 可写）", e))?;
        Ok(format!("{}（来源 {}）", path.display(), rel))
    })
    .await
    .map_err(|e| format!("采集 DOM 快照异常: {}", e))?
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

/// 单项重检（直接读项目产物）：只重跑指定分类，并给出相对当前报告的前后分数变化。
/// 长命令走 spawn_blocking；只读取应用产物，不修改用户文件。
#[tauri::command]
pub async fn design_review_recheck_item(
    app: tauri::AppHandle,
    project: String,
    scope: String,
    page_index: Option<usize>,
    category: String,
    report: crate::design_review::ReviewReport,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = project_dir(&app2, &project)?;
        let (html, rel) = if scope == "ui" {
            let idx = page_index.ok_or_else(|| "请先在画廊里选中一页再重检。".to_string())?;
            let pages = crate::ui_design::pages(&dir);
            let page = pages.get(idx).ok_or_else(|| "这一页的设计稿清单不存在，请重新分析后再重检。".to_string())?;
            (crate::ui_design::read_design(&dir, idx)?, crate::ui_design::design_rel(&page.name))
        } else if scope == "proto" {
            (crate::prototype::read_html(&dir)?, "prototype/index.html".to_string())
        } else {
            return Err("自检范围只支持原型（proto）或 UI 设计稿（ui）".to_string());
        };
        let before = report
            .categories
            .iter()
            .find(|c| c.id == category)
            .cloned()
            .ok_or_else(|| format!("当前报告里没有「{}」这一项，请重新做一次完整自检。", category))?;
        let preset = config::load(&app2).design_preset.clone();
        let mut after = crate::design_review::recheck_category(
            &html,
            None,
            &category,
            preset.as_deref(),
        )
        .map_err(|e| format!("重检失败：{}", e))?;
        for f in &mut after.findings {
            f.file = rel.clone();
        }
        let delta = crate::design_review::recheck_delta(&before, &after);
        Ok(serde_json::json!({
            "before": before,
            "after": after,
            "delta": delta,
        }))
    })
    .await
    .map_err(|e| format!("单项重检异常: {}", e))?
}

// ---------- 统一任务事件通道 ----------

#[tauri::command]
pub fn task_events(limit: Option<usize>) -> Vec<crate::tasks::TaskEvent> {
    crate::tasks::events(limit)
}

// ---------- 工具任务中心：统一事件 / 取消回执 / 本地日志 ----------

#[tauri::command]
pub fn tool_job_events(limit: Option<usize>) -> Vec<crate::jobs::JobEnvelope> {
    let limit = limit.unwrap_or(120).clamp(1, 600);
    crate::tasks::events(Some(limit))
        .into_iter()
        .map(|e| {
            let rec = crate::tasks::get(&e.task_id).unwrap_or(crate::tasks::TaskRecord {
                id: e.task_id.clone(),
                seq: 0,
                kind: e.kind.clone(),
                label: e.kind.clone(),
                project: String::new(),
                status: e.status.clone(),
                stage: e.stage.clone(),
                progress: e.progress,
                started_at: e.at,
                updated_at: e.at,
                finished_at: None,
                duration_ms: 0,
                error: e.error.clone(),
                retry: None,
                summary: e.summary.clone(),
            });
            let mut env = crate::jobs::JobEnvelope::from_record(&rec, &e.event, e.at);
            // 历史任务仍在注册表里时使用真实 label / retry，重试按钮才有输入参数。
            env.output_dir = crate::jobs::output_dir(&e.task_id);
            env
        })
        .collect()
}

#[tauri::command]
pub fn tool_job_cancel(app: tauri::AppHandle, id: String) -> Result<crate::jobs::CancelReceipt, String> {
    let before = crate::tasks::get(&id);
    // PID 在 cancel 内部会被清空，必须在取消前读出；回执以实际验证结束的进程数为准。
    let registered = before.as_ref().map(|r| crate::tasks::pid_count(&r.id)).unwrap_or(0);
    let newly = before.as_ref().map(|r| r.status.as_str()) == Some("running");
    let (rec, reaped) = match crate::tasks::cancel_with_reaped(&app, &id) {
        Ok(v) => v,
        // 重复取消已取消的任务返回成功快照，不再弹「任务已经结束」误导用户。
        Err(_) if before.as_ref().map(|r| r.status.as_str()) == Some("cancelled") => (before.unwrap(), 0),
        Err(e) => return Err(e),
    };
    // reaped 为 0 且有登记进程时，说明 TERM/KILL 都没能确认结束，回执不能谎报成功。
    let stopped = if newly && registered > 0 { reaped } else { 0 };
    let log_path = crate::jobs::log_path_display(&app, &id);
    let output = crate::jobs::output_dir(&id);
    let receipt = crate::jobs::cancel_receipt(&rec, stopped, newly && rec.status == "cancelled", log_path, output.clone());
    let logger = app.state::<crate::logger::Logger>();
    logger.log("INFO", "tool-job", &receipt.message);
    Ok(receipt)
}

#[tauri::command]
pub fn tool_job_diagnostic(app: tauri::AppHandle, id: String) -> Result<String, String> {
    let rec = crate::tasks::get(&id).ok_or_else(|| "找不到任务：请刷新任务列表后重试".to_string())?;
    Ok(crate::jobs::redacted_summary(&rec, &app))
}

/// 一键诊断报告：结构化错误码 + 事件时间线 + 最近日志，复制即可用于排查（v2.33.98）。
///
/// 前端把当前任务页的可见事件时间线传进来（保证「界面看到什么就复制什么」），
/// 后端再补上权威任务事件与本机脱敏日志；全程只在本机拼文本，不写文件、不联网、不上传。
#[tauri::command]
pub fn tool_diagnostic_report(
    app: tauri::AppHandle,
    task_id: String,
    kind: Option<String>,
    status: Option<String>,
    error_code: Option<String>,
    events: Option<Vec<serde_json::Value>>,
    log_limit: Option<usize>,
) -> Result<String, String> {
    use crate::tool_task_error::{DiagnosticEntry, ToolErrorCode};

    let task_id = task_id.trim();
    if task_id.is_empty() {
        return Err("请先选择一个任务，再点「诊断信息」复制报告。".to_string());
    }
    let rec = crate::tasks::get(task_id);

    // 1) 前端可见事件时间线：字段缺失时给空串，不把 undefined 原样塞进报告。
    let mut entries: Vec<DiagnosticEntry> = Vec::new();
    if let Some(list) = events {
        for v in list {
            let at = v.get("at").and_then(|x| x.as_u64()).unwrap_or(0);
            let event = v.get("event").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            if event.is_empty() { continue; }
            entries.push(DiagnosticEntry {
                at,
                event,
                status: v.get("status").and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
                stage: crate::diagnostics::redact(v.get("stage").and_then(|x| x.as_str()).unwrap_or("").trim()),
                error_code: v.get("errorCode").and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
                detail: crate::diagnostics::redact(v.get("detail").and_then(|x| x.as_str()).unwrap_or("").trim()),
            });
        }
    }
    // 2) 后端权威事件：同一 taskId 的事件全部纳入，按 tool_task_protocol 的终态黏性去重由前端完成。
    for e in crate::tasks::events(Some(600)).into_iter().filter(|e| e.task_id == task_id) {
        entries.push(DiagnosticEntry {
            at: e.at,
            event: e.event,
            status: e.status,
            stage: crate::diagnostics::redact(&e.stage),
            error_code: e.error.as_ref().map(|x| x.code.clone()).unwrap_or_default(),
            detail: crate::diagnostics::redact(&e.summary),
        });
    }
    // 3) 错误码：优先用前端传的，其次从任务错误里取，最后从事件里找；
    //    都没有时从任务原始错误文本推断，并附上人话修复建议。
    let mut code = error_code.unwrap_or_default().trim().to_string();
    if code.is_empty() {
        code = rec.as_ref().and_then(|r| r.error.as_ref()).map(|e| e.code.clone()).unwrap_or_default();
    }
    if code.is_empty() {
        code = entries.iter().rev().find_map(|e| {
            if e.error_code.trim().is_empty() { None } else { Some(e.error_code.clone()) }
        }).unwrap_or_default();
    }
    let inferred = code.is_empty();
    if inferred {
        let raw = rec.as_ref().and_then(|r| r.error.as_ref()).map(|e| e.detail.as_str()).unwrap_or("");
        code = crate::tool_task_error::classify(raw).as_str().to_string();
    }
    let (title, suggestion) = {
        let parsed = match code.as_str() {
            "E_FFMPEG_MISSING" => ToolErrorCode::FfmpegMissing,
            "E_DEPENDENCY_MISSING" => ToolErrorCode::DependencyMissing,
            "E_TIMEOUT" => ToolErrorCode::Timeout,
            "E_PROCESS_SPAWN" => ToolErrorCode::ProcessSpawn,
            "E_CANCELLED" => ToolErrorCode::Cancelled,
            "E_PERMISSION" => ToolErrorCode::Permission,
            "E_NETWORK" => ToolErrorCode::Network,
            "E_PARSE" => ToolErrorCode::Parse,
            "E_STALE_AFTER_RESTART" => ToolErrorCode::StaleAfterRestart,
            _ => ToolErrorCode::Unknown,
        };
        (parsed.title(), parsed.suggestion())
    };
    let mut detail = rec.as_ref().and_then(|r| r.error.as_ref())
        .map(|e| format!("{}；{}", e.message, e.suggestion))
        .unwrap_or_default();
    if inferred && !detail.is_empty() {
        detail.push_str(&format!("；推断错误码 {}", code));
    }
    if !suggestion.is_empty() && !detail.contains(suggestion) {
        if !detail.is_empty() { detail.push(' '); }
        detail.push_str(suggestion);
    }

    let timeline = crate::tool_task_error::timeline(&entries, 40);
    let logs = crate::jobs::read_log(&app, task_id, log_limit.unwrap_or(30).clamp(1, 50));
    Ok(crate::tool_task_error::report(
        task_id,
        kind.as_deref().unwrap_or_else(|| rec.as_ref().map(|r| r.kind.as_str()).unwrap_or("tool")),
        status.as_deref().unwrap_or_else(|| rec.as_ref().map(|r| r.status.as_str()).unwrap_or("unknown")),
        &code,
        &format!("{}{}", title, if detail.is_empty() { String::new() } else { format!("：{}", detail) }),
        &timeline,
        &logs,
    ))
}

#[tauri::command]
pub fn tool_job_log(app: tauri::AppHandle, id: String, limit: Option<usize>) -> Vec<String> {
    crate::jobs::read_log(&app, &id, limit.unwrap_or(30))
}

#[tauri::command]
pub fn tool_job_open_dir(app: tauri::AppHandle, id: String) -> Result<String, String> {
    use tauri_plugin_opener::OpenerExt;
    let path = crate::jobs::resolve_output_dir(&app, &id)?;
    let shown = path.to_string_lossy().to_string();
    app.opener()
        .open_path(shown.clone(), None::<&str>)
        .map_err(|e| format!("打开输出目录失败：{}；请检查目录是否仍存在。", e))?;
    Ok(shown)
}

#[tauri::command]
pub fn tool_job_open_log_dir(app: tauri::AppHandle, id: String) -> Result<String, String> {
    use tauri_plugin_opener::OpenerExt;
    let path = app
        .path()
        .app_data_dir()
        .map(|p| p.join("tool-jobs"))
        .map_err(|e| format!("无法获取本机日志目录：{}", e))?;
    let shown = path.to_string_lossy().to_string();
    let _ = crate::jobs::log_path_display(&app, &id);
    app.opener()
        .open_path(shown.clone(), None::<&str>)
        .map_err(|e| format!("打开日志目录失败：{}", e))?;
    Ok(shown)
}

/// 按 taskId 读取统一事件快照：前端刷新页面 / 应用重启后只恢复该任务的权威状态，
/// 不会被其它任务的进度覆盖；终态黏性由 `tool_task_protocol` 守卫。
#[tauri::command]
pub fn tool_task_state(limit: Option<usize>) -> serde_json::Value {
    use crate::tool_task_protocol::{apply_event, TaskSlot, ToolTaskEvent};
    let limit = limit.unwrap_or(120).clamp(1, 600);
    let mut store: std::collections::HashMap<String, TaskSlot> = std::collections::HashMap::new();
    for e in crate::tasks::events(Some(limit)) {
        let env = ToolTaskEvent {
            task_id: e.task_id.clone(),
            event: e.event.clone(),
            kind: e.kind.clone(),
            status: e.status.clone(),
            stage: e.stage.clone(),
            progress: e.progress,
            summary: e.summary.clone(),
            at: e.at,
            exit_code: e.error.as_ref().and_then(|x| x.exit_code),
        };
        apply_event(&mut store, &env);
    }
    let mut list: Vec<serde_json::Value> = store
        .into_iter()
        .map(|(task_id, slot)| {
            serde_json::json!({
                "taskId": task_id,
                "event": slot.event,
                "status": slot.status,
                "stage": slot.stage,
                "progress": slot.progress,
                "summary": slot.summary,
                "exitCode": slot.exit_code,
                "at": slot.updated_at,
            })
        })
        .collect();
    list.sort_by(|a, b| b["at"].as_u64().unwrap_or(0).cmp(&a["at"].as_u64().unwrap_or(0)));
    serde_json::json!({ "tasks": list })
}

// ---------- 短视频：纯本地 whisper 转写字幕 / SRT + VTT 导出 ----------

/// 读取本地转写引擎状态：只回「是否已配置 / 探测到的路径 / 模型」，绝不回退令牌类敏感内容。
#[tauri::command]
pub async fn video_whisper_status(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = crate::config::load(&app2);
        let configured = cfg.tool_whisper_path.filter(|s| !s.trim().is_empty());
        let exe = crate::whisper_transcribe::resolve_executable(configured.as_deref());
        Ok(serde_json::json!({
            "configured": configured.is_some(),
            "configuredPath": configured.unwrap_or_default(),
            "available": exe.is_some(),
            "executable": exe.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            "model": cfg.tool_whisper_model.unwrap_or_default(),
            "localOnly": true,
        }))
    })
    .await
    .map_err(|e| format!("读取本地转写引擎状态失败：{}；请点「重新检查」重试。", e))?
}

/// 保存本地 whisper 配置（可执行文件绝对路径 / 模型）。只写本机 forge-config.json（0600）。
#[tauri::command]
pub async fn video_whisper_config(
    app: tauri::AppHandle,
    executable: Option<String>,
    model: Option<String>,
) -> Result<serde_json::Value, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut cfg = crate::config::load(&app2);
        if let Some(v) = executable {
            let t = v.trim().to_string();
            cfg.tool_whisper_path = if t.is_empty() { None } else { Some(t) };
        }
        if let Some(v) = model {
            let t = v.trim().to_string();
            cfg.tool_whisper_model = if t.is_empty() { None } else { Some(t) };
        }
        crate::config::save(&app2, &cfg)?;
        Ok(serde_json::json!({ "saved": true, "localOnly": true }))
    })
    .await
    .map_err(|e| format!("保存本地转写设置失败：{}；请检查应用配置目录权限后重试。", e))?
}

/// 短视频解析后一键本地转写：ffmpeg 抽音 → 本机 whisper → SRT/VTT 时间轴（不联网）。
#[tauri::command]
pub async fn video_whisper_transcribe(
    app: tauri::AppHandle,
    path: String,
    executable: Option<String>,
    model: Option<String>,
    language: Option<String>,
) -> Result<crate::whisper_transcribe::Transcript, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let retry = serde_json::json!({
            "command": "video_whisper_transcribe", "path": path,
            "executable": executable, "model": model, "language": language,
        });
        let task = crate::tasks::begin(&app2, "video", "本地转写字幕", "", Some(retry));
        let opts = crate::whisper_transcribe::TranscribeOptions {
            executable, model, language,
        };
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::whisper_transcribe::transcribe(&app2, &path, &opts)
        });
        match &res {
            Ok(t) => { let _ = crate::tasks::finish(&app2, &task.id, &format!("本地转写完成（{} 条字幕）", t.cues.len())); },
            Err(e) => { let _ = crate::tasks::fail(&app2, &task.id, e); },
        }
        res
    })
    .await
    .map_err(|e| format!("本地转写线程异常：{}；请重试。", e))?
}

/// 把校对后的字幕时间轴导出为 SRT / VTT 文件，写到视频同目录，不覆盖已有文件。
#[tauri::command]
pub async fn video_subtitle_export(
    path: String,
    cues: Vec<crate::whisper_transcribe::Cue>,
    format: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_dir, canon) = crate::video_tool::resolve_history_media(&path)?;
        if cues.is_empty() {
            return Err("字幕时间轴为空：请先本地转写或手动添加字幕，再导出。".to_string());
        }
        let out = crate::whisper_transcribe::write_export(&canon, &cues, &format)?;
        Ok(out.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| format!("导字幕失败：{}；请重试。", e))?
}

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

/// 短视频转写结果章节化：复用已有 SRT / 本地转写文本，生成时间戳目录、摘要与关键点。
/// 全程本机纯文本计算，不调用模型、不重新解析视频。
#[tauri::command]
pub async fn video_transcript_chapters(
    path: Option<String>,
    transcript: Option<String>,
    subtitles: Option<serde_json::Value>,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
    duration_ms: Option<u64>,
    chapter_mode: Option<String>,
    chapter_value: Option<u64>,
) -> Result<crate::transcript_export::Chapterized, String> {
    let subtitles_summary = crate::tool_contract::summarize_fields(&[(
        "subtitles",
        subtitles.clone().unwrap_or(serde_json::Value::Null),
    )]);
    let summary = format!(
        "{}; {}; {}",
        crate::tool_contract::summarize_text_arg("path", path.as_deref()),
        subtitles_summary,
        crate::tool_contract::summarize_text_arg("transcript", transcript.as_deref()),
    );
    let path = crate::tool_contract::require_non_empty_string(
        "video_transcript_chapters",
        "path",
        path,
        &summary,
        "请先选中一个已导出的视频",
        "请先从导出历史里选中一个视频后再生成章节目录。",
    )?;
    let subtitles: Option<Vec<crate::video_tool::SubtitleCue>> = match subtitles {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(crate::tool_contract::parse_command_args::<
            Vec<crate::video_tool::SubtitleCue>,
        >(
            "video_transcript_chapters",
            "subtitles",
            value,
            &summary,
            "subtitles 为字幕数组（每项 { startMs, endMs, text }）",
            "请检查字幕数组的字段类型后再生成章节目录。",
        )?),
    };
    let empty_summary = summary.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cues: Vec<crate::video_tool::SubtitleCue> = match subtitles {
            Some(s) if !s.is_empty() => s,
            _ => {
                let text = transcript.unwrap_or_default();
                if text.trim().is_empty() {
                    return Err(crate::tool_contract::ToolContractError::new(
                        "video_transcript_chapters",
                        crate::tool_contract::ContractErrorCode::EmptyInput,
                        "transcript",
                        "还没有可用的转写结果：请先选中视频生成本地字幕，或粘贴带时间戳的转写文本。",
                        &empty_summary,
                        "请先在工具里生成本地字幕，或传入带时间戳的转写文本。",
                    )
                    .to_json());
                }
                let parsed = crate::transcript_export::parse_timestamped_lines(&text);
                if parsed.is_empty() {
                    return Err("转写文本没有时间戳：请用带 [00:00:03] 或 SRT 时间戳的文本，或先在工具里生成本地字幕。".to_string());
                }
                parsed
            }
        };
        let total = duration_ms.unwrap_or(0).max(
            cues.iter().map(|c| c.end_ms).max().unwrap_or(0)
        );
        let clip = crate::transcript_export::TimeClip {
            start_ms: start_ms.unwrap_or(0),
            end_ms: end_ms.unwrap_or(0),
        };
        let options = crate::transcript_export::ChapterOptions {
            mode: chapter_mode.unwrap_or_else(|| "duration".to_string()),
            value: chapter_value.unwrap_or(30),
        };
        let result = crate::transcript_export::chapterize(&cues, &clip, total, &options);
        if result.chapters.is_empty() {
            return Err("这个时间范围内没有可章节化的字幕：请把结束时间往后调，或先生成本地字幕。".to_string());
        }
        let _ = path; // 校验过的来源路径，仅用于前端还原上下文；不读取用户文件
        Ok(result)
    })
    .await
    .map_err(|e| format!("生成章节目录异常: {}", e))?
}

/// 把章节化导出写入用户选择的目录：SRT / Markdown 纪要 / 金句卡片。
/// 同名文件自动加 `-2` 后缀，绝不覆盖或删除用户文件。
#[tauri::command]
pub async fn video_transcript_export(
    app: tauri::AppHandle,
    dir: Option<String>,
    title: Option<String>,
    source: String,
    formats: Option<Vec<String>>,
    transcript: Option<String>,
    subtitles: Option<serde_json::Value>,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
    duration_ms: Option<u64>,
    chapter_mode: Option<String>,
    chapter_value: Option<u64>,
    subtitle_kind: Option<String>,
    second_lang: Option<String>,
) -> Result<serde_json::Value, String> {
    let summary = format!(
        "{}; {}; formats={}",
        crate::tool_contract::summarize_text_arg("dir", dir.as_deref()),
        crate::tool_contract::summarize_text_arg("title", title.as_deref()),
        crate::tool_contract::summarize_list_arg("formats", formats.as_ref()),
    );
    let dir = crate::tool_contract::require_non_empty_string(
        "video_transcript_export",
        "dir",
        dir,
        &summary,
        "还没有选择导出目录",
        "请先选择导出目录后再导出。",
    )?;
    let title = crate::tool_contract::require_non_empty_string(
        "video_transcript_export",
        "title",
        title,
        &summary,
        "缺少视频标题",
        "请把视频标题作为非空字符串传入后再导出。",
    )?;
    let formats = crate::tool_contract::require_formats(
        "video_transcript_export",
        formats,
        &summary,
        "SRT / Markdown 纪要 / 金句卡片",
    )?;
    let subtitles: Option<Vec<crate::video_tool::SubtitleCue>> = match subtitles {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(crate::tool_contract::parse_command_args::<
            Vec<crate::video_tool::SubtitleCue>,
        >(
            "video_transcript_export",
            "subtitles",
            value,
            &summary,
            "subtitles 为字幕数组（每项 { startMs, endMs, text }）",
            "请检查字幕数组的字段类型后再导出。",
        )?),
    };
    let dir_trim = dir.trim().to_string();
    let wanted: Vec<String> = formats.into_iter().map(|f| f.trim().to_ascii_lowercase()).collect();
    let app2 = app.clone();
    let empty_summary = summary.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cues: Vec<crate::video_tool::SubtitleCue> = match subtitles {
            Some(s) if !s.is_empty() => s,
            _ => {
                let text = transcript.unwrap_or_default();
                if text.trim().is_empty() {
                    return Err(crate::tool_contract::ToolContractError::new(
                        "video_transcript_export",
                        crate::tool_contract::ContractErrorCode::EmptyInput,
                        "transcript",
                        "还没有可用的转写结果：请先生成本地字幕，或粘贴带时间戳的转写文本。",
                        &empty_summary,
                        "请先生成本地字幕，或传入带时间戳的转写文本后再导出。",
                    )
                    .to_json());
                }
                let parsed = crate::transcript_export::parse_timestamped_lines(&text);
                if parsed.is_empty() {
                    return Err("转写文本没有时间戳：请用带 [00:00:03] 或 SRT 时间戳的文本。".to_string());
                }
                parsed
            }
        };
        let total = duration_ms.unwrap_or(0).max(cues.iter().map(|c| c.end_ms).max().unwrap_or(0));
        let clip = crate::transcript_export::TimeClip {
            start_ms: start_ms.unwrap_or(0),
            end_ms: end_ms.unwrap_or(0),
        };
        let options = crate::transcript_export::ChapterOptions {
            mode: chapter_mode.unwrap_or_else(|| "duration".to_string()),
            value: chapter_value.unwrap_or(30),
        };
        let result = crate::transcript_export::chapterize(&cues, &clip, total, &options);
        if result.chapters.is_empty() {
            return Err("这个时间范围内没有可导出的字幕：请放宽裁剪范围后重试。".to_string());
        }
        let style = crate::transcript_export::SubtitleStyle {
            kind: if subtitle_kind.as_deref().unwrap_or("simple") == "bilingual" { "bilingual" } else { "simple" }.to_string(),
            second_lang: second_lang.unwrap_or_default(),
        };
        let dir = std::path::PathBuf::from(&dir_trim);
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建导出目录失败（{}）：{}", dir_trim, e))?;
        // 只写文件，不覆盖：存在同名时顺延 -2、-3（与视频导出同一约定）。
        let unique = |name: &str| -> std::path::PathBuf {
            let candidate = dir.join(name);
            if !candidate.exists() { return candidate; }
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() && !e.is_empty() => (s.to_string(), format!(".{}", e)),
                _ => (name.to_string(), String::new()),
            };
            for n in 2..=9999 {
                let p = dir.join(format!("{}-{}{}", stem, n, ext));
                if !p.exists() { return p; }
            }
            dir.join(format!("{}-{}{}", stem, uuid::Uuid::new_v4().simple(), ext))
        };
        let base = crate::video_tool::sanitize_filename(title.trim());
        let mut files: Vec<serde_json::Value> = Vec::new();
        let mut write = |name: String, content: String| -> Result<(), String> {
            let path = unique(&name);
            let bytes = content.len();
            std::fs::write(&path, content)
                .map_err(|e| format!("写入导出文件「{}」失败：{}", path.display(), e))?;
            files.push(serde_json::json!({
                "path": path.to_string_lossy().to_string(),
                "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "bytes": bytes,
            }));
            Ok(())
        };
        if wanted.contains(&"srt".to_string()) {
            write(format!("{}-章节字幕.srt", base),
                crate::transcript_export::format_srt_document(&result.chapters.iter().flat_map(|c| c.cues.clone()).collect::<Vec<_>>(), &style))?;
        }
        if wanted.contains(&"markdown".to_string()) {
            write(format!("{}-转写纪要.md", base),
                crate::transcript_export::format_markdown(&title, &source, &result, &style))?;
        }
        if wanted.contains(&"quotes".to_string()) {
            write(format!("{}-金句卡片.md", base),
                crate::transcript_export::format_quote_cards(&title, &result))?;
        }
        app2.state::<crate::logger::Logger>().log(
            "INFO", "video_tool",
            &format!("转写章节化导出完成：格式={} 目录={} 文件={}", wanted.join("/"), dir_trim, files.len()),
        );
        Ok(serde_json::json!({
            "dir": dir_trim,
            "files": files,
            "chapterCount": result.chapters.len(),
            "cueCount": result.cue_count,
            "localOnly": true,
        }))
    })
    .await
    .map_err(|e| format!("导出转写章节异常: {}", e))?
}

/// 短视频与 UP 主共用的转写结构化：时间戳章节 / 字幕片段 / 金句候选。
/// 纯本机文本计算，不调用模型、不联网；编辑后的标题、时间点与金句勾选在返回前应用。
#[tauri::command]
pub async fn video_transcript_structure(
    input: Option<serde_json::Value>,
) -> Result<crate::transcript_chapters::StructuredTranscript, String> {
    // 缺 input / 空 input / 畸形 input 由本地契约返回 missing_input 等领域错误码，
    // 而不是让 Tauri 抛出英文的 missing required key input。
    let summary = crate::tool_contract::summarize_fields(&[
        ("input", input.clone().unwrap_or(serde_json::Value::Null)),
    ]);
    let input = crate::tool_contract::StructureCommandArgs::from_raw(input)
        .parse("video_transcript_structure", &summary)?;
    tauri::async_runtime::spawn_blocking(move || crate::transcript_chapters::structure(&input))
        .await
        .map_err(|e| format!("结构化转写内容异常: {}", e))?
}

/// 一键导出 Markdown / SRT / CSV：全部写用户选择的本机目录，同名自动加 `-2`，绝不覆盖用户文件。
#[tauri::command]
pub async fn video_transcript_export_categories(
    app: tauri::AppHandle,
    input: Option<serde_json::Value>,
    dir: Option<String>,
    formats: Option<Vec<String>>,
    subtitle_kind: Option<String>,
    second_lang: Option<String>,
) -> Result<serde_json::Value, String> {
    let summary = crate::tool_contract::summarize_fields(&[
        ("input", input.clone().unwrap_or(serde_json::Value::Null)),
        ("dir", dir.as_ref().map(|d| serde_json::Value::String(d.clone())).unwrap_or(serde_json::Value::Null)),
        ("formats", formats.as_ref().map(|f| serde_json::json!(f)).unwrap_or(serde_json::Value::Null)),
    ]);
    let input = crate::tool_contract::StructureCommandArgs::from_raw(input)
        .parse("video_transcript_export_categories", &summary)?;
    let dir = crate::tool_contract::require_non_empty_string(
        "video_transcript_export_categories",
        "dir",
        dir,
        &summary,
        "还没有选择导出目录",
        "请先点「选择目录」或填写导出目录后再导出。",
    )?;
    let formats = crate::tool_contract::require_formats(
        "video_transcript_export_categories",
        formats,
        &summary,
        "Markdown / SRT / CSV",
    )?;
    let dir_trim = dir.trim().to_string();
    let wanted: Vec<String> = formats.into_iter().map(|f| f.trim().to_ascii_lowercase()).collect();
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = crate::transcript_chapters::structure(&input)?;
        let style = crate::transcript_export::SubtitleStyle {
            kind: if subtitle_kind.as_deref().unwrap_or("simple") == "bilingual" { "bilingual" } else { "simple" }.to_string(),
            second_lang: second_lang.unwrap_or_default(),
        };
        let dir = std::path::PathBuf::from(&dir_trim);
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建导出目录失败（{}）：{}", dir_trim, e))?;
        let unique = |name: &str| -> std::path::PathBuf {
            let candidate = dir.join(name);
            if !candidate.exists() { return candidate; }
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() && !e.is_empty() => (s.to_string(), format!(".{}", e)),
                _ => (name.to_string(), String::new()),
            };
            for n in 2..=9999 {
                let p = dir.join(format!("{}-{}{}", stem, n, ext));
                if !p.exists() { return p; }
            }
            dir.join(format!("{}-{}{}", stem, uuid::Uuid::new_v4().simple(), ext))
        };
        let base = crate::video_tool::sanitize_filename(result.title.trim());
        let previews = crate::transcript_chapters::preview_exports(&result, &style);
        let mut files: Vec<serde_json::Value> = Vec::new();
        let mut write = |name: String, content: String| -> Result<(), String> {
            let path = unique(&name);
            let bytes = content.len();
            std::fs::write(&path, content)
                .map_err(|e| format!("写入导出文件「{}」失败：{}", path.display(), e))?;
            files.push(serde_json::json!({
                "path": path.to_string_lossy().to_string(),
                "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "bytes": bytes,
            }));
            Ok(())
        };
        if wanted.contains(&"markdown".to_string()) {
            write(format!("{}-章节纪要.md", base), previews["markdown"].as_str().unwrap_or_default().to_string())?;
        }
        if wanted.contains(&"srt".to_string()) {
            write(format!("{}-章节字幕.srt", base), previews["srt"].as_str().unwrap_or_default().to_string())?;
        }
        if wanted.contains(&"csv".to_string()) {
            write(format!("{}-金句.csv", base), previews["csv"].as_str().unwrap_or_default().to_string())?;
        }
        app2.state::<crate::logger::Logger>().log(
            "INFO", "video_tool",
            &format!("转写章节化导出完成：格式={} 目录={} 文件={}", wanted.join("/"), dir_trim, files.len()),
        );
        Ok(serde_json::json!({
            "dir": dir_trim,
            "files": files,
            "chapterCount": result.base.chapters.len(),
            "cueCount": result.base.cue_count,
            "quoteCount": result.quote_count,
            "selectedCount": result.selected_count,
            "localOnly": true,
        }))
    })
    .await
    .map_err(|e| format!("导出转写章节异常: {}", e))?
}

/// v2.33.59：从项目目录里的本地 transcript.json 生成结构化导出包（章节 / 时间轴 / SRT / VTT / 金句）。
/// 路径由 `project_dir` 校验，只读取用户指定的本地文件，不联网、不写任何文件。
#[tauri::command]
pub async fn video_transcript_pack_build(
    app: tauri::AppHandle,
    project: String,
    input: Option<serde_json::Value>,
) -> Result<crate::transcript_pack::TranscriptPack, String> {
    let summary = crate::tool_contract::summarize_fields(&[
        ("project", serde_json::Value::String(project.clone())),
        ("input", input.clone().unwrap_or(serde_json::Value::Null)),
    ]);
    let input = crate::tool_contract::PackCommandArgs::from_raw(input)
        .parse("video_transcript_pack_build", &summary)?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path = std::path::PathBuf::from(&input.transcript_path);
        if path.is_empty() {
            return Err("还没有填写转写文件：请输入项目内的 transcript.json 路径。".to_string());
        }
        let dir = if project.trim().is_empty() {
            None
        } else {
            Some(project_dir(&app2, &project)?)
        };
        let resolved = if path.is_absolute() {
            path
        } else {
            dir.as_ref().map(|d| d.join(&path)).unwrap_or(path)
        };
        // 只允许读项目目录内的文件：canonicalize 后校验前缀，防止路径穿越。
        let canonical = resolved.canonicalize().map_err(|_| {
            format!("找不到转写文件「{}」：请确认文件在项目目录内，或重新输入路径。", resolved.display())
        })?;
        if let Some(dir) = &dir {
            let dir_canonical = dir.canonicalize().unwrap_or(dir.clone());
            if !canonical.starts_with(&dir_canonical) {
                return Err("转写文件不在当前项目目录内：请把 transcript.json 放进项目目录后再试。".to_string());
            }
        }
        if !canonical.is_file() {
            return Err("转写路径不是文件：请选择 transcript.json 文件本身。".to_string());
        }
        let raw = std::fs::read_to_string(&canonical).map_err(|e| {
            format!("读取转写文件失败（{}）：{}", canonical.display(), e)
        })?;
        let result = crate::transcript_pack::build_pack(&input, &raw)?;
        app2.state::<crate::logger::Logger>().log(
            "INFO", "video_tool",
            &format!("转写导出包生成：项目={} 文件={} 章节={} 模式={}", project, canonical.display(), result.chapter_count, result.mode),
        );
        Ok(result)
    })
    .await
    .map_err(|e| format!("生成转写导出包异常: {}", e))?
}

/// v2.33.59：把结构化导出包写成本机文件（SRT / VTT / Markdown / 金句）。
/// 只写项目目录内用户选择的子目录，同名自动加 -2，绝不覆盖用户文件。
#[tauri::command]
pub async fn video_transcript_pack_export(
    app: tauri::AppHandle,
    project: String,
    input: Option<serde_json::Value>,
    dir: String,
    formats: Vec<String>,
) -> Result<serde_json::Value, String> {
    let summary = crate::tool_contract::summarize_fields(&[
        ("project", serde_json::Value::String(project.clone())),
        ("input", input.clone().unwrap_or(serde_json::Value::Null)),
        ("dir", serde_json::Value::String(dir.clone())),
        ("formats", serde_json::json!(formats)),
    ]);
    let input = crate::tool_contract::PackCommandArgs::from_raw(input)
        .parse("video_transcript_pack_export", &summary)?;
    let dir_trim = dir.trim().to_string();
    if dir_trim.is_empty() {
        return Err("还没有选择导出目录：请点「选择目录」后再导出。".to_string());
    }
    let wanted: Vec<String> = formats.into_iter().map(|f| f.trim().to_ascii_lowercase()).collect();
    if wanted.is_empty() {
        return Err("还没有勾选导出格式：请至少勾选 SRT / VTT / Markdown / 金句 中的一项。".to_string());
    }
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let project_dir = if project.trim().is_empty() { None } else { Some(project_dir(&app2, &project)?) };
        let canonical_project = project_dir.as_ref().map(|d| d.canonicalize().unwrap_or(d.clone()));
        let candidate = std::path::PathBuf::from(&dir_trim);
        let target = if candidate.is_absolute() {
            candidate
        } else {
            project_dir.as_ref().map(|d| d.join(&candidate)).unwrap_or(candidate)
        };
        // 绝不写到项目目录外：有项目时目标目录必须位于项目目录内。
        if let Some(root) = &canonical_project {
            let target_str = target.to_string_lossy().to_string();
            let root_str = root.to_string_lossy().to_string();
            if !target.starts_with(root) && !target_str.starts_with(&root_str) {
                return Err(format!("导出目录必须在当前项目目录内：{}", root.display()));
            }
        }
        let transcript_path = std::path::PathBuf::from(&input.transcript_path);
        let resolved = if transcript_path.is_absolute() {
            transcript_path
        } else {
            project_dir.as_ref().map(|d| d.join(&transcript_path)).unwrap_or(transcript_path)
        };
        let canonical = resolved.canonicalize().map_err(|_| {
            format!("找不到转写文件「{}」：请确认文件在项目目录内，或重新输入路径。", resolved.display())
        })?;
        if let Some(root) = &canonical_project {
            if !canonical.starts_with(root) {
                return Err("转写文件不在当前项目目录内：请把 transcript.json 放进项目目录后再试。".to_string());
            }
        }
        let raw = std::fs::read_to_string(&canonical).map_err(|e| {
            format!("读取转写文件失败（{}）：{}", canonical.display(), e)
        })?;
        let pack = crate::transcript_pack::build_pack(&input, &raw)?;
        std::fs::create_dir_all(&target).map_err(|e| {
            format!("创建导出目录失败（{}）：{}", target.display(), e)
        })?;
        let unique = |name: &str| -> std::path::PathBuf {
            let candidate = target.join(name);
            if !candidate.exists() { return candidate; }
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() && !e.is_empty() => (s.to_string(), format!(".{}", e)),
                _ => (name.to_string(), String::new()),
            };
            for n in 2..=9999 {
                let p = target.join(format!("{}-{}{}", stem, n, ext));
                if !p.exists() { return p; }
            }
            target.join(format!("{}-{}{}", stem, uuid::Uuid::new_v4().simple(), ext))
        };
        let mut files: Vec<serde_json::Value> = Vec::new();
        for (name, content) in crate::transcript_pack::export_files(&pack, &wanted) {
            let path = unique(&name);
            let bytes = content.len();
            std::fs::write(&path, content).map_err(|e| {
                format!("写入导出文件「{}」失败：{}", path.display(), e)
            })?;
            files.push(serde_json::json!({
                "path": path.to_string_lossy().to_string(),
                "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "bytes": bytes,
            }));
        }
        app2.state::<crate::logger::Logger>().log(
            "INFO", "video_tool",
            &format!("转写导出包落盘：项目={} 目录={} 格式={} 文件={}", project, target.display(), wanted.join("/"), files.len()),
        );
        Ok(serde_json::json!({
            "dir": target.to_string_lossy().to_string(),
            "files": files,
            "chapterCount": pack.chapter_count,
            "cueCount": pack.cue_count,
            "quoteCount": pack.quotes.len(),
            "mode": pack.mode,
            "localOnly": true,
        }))
    })
    .await
    .map_err(|e| format!("导出转写包异常: {}", e))?
}

/// v2.33.64：转写导出前质检——只读取项目内本地 transcript.json，输出问题清单与最终导出包预览。
#[tauri::command]
pub async fn video_transcript_qa_check(
    app: tauri::AppHandle,
    project: String,
    input: Option<serde_json::Value>,
) -> Result<crate::transcript_qa::QaReport, String> {
    let summary = crate::tool_contract::summarize_fields(&[
        ("project", serde_json::Value::String(project.clone())),
        ("input", input.clone().unwrap_or(serde_json::Value::Null)),
    ]);
    let input = crate::tool_contract::PackCommandArgs::from_raw(input)
        .parse("video_transcript_qa_check", &summary)?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (raw, canonical) = read_transcript_for_qa(&app2, &project, &input.transcript_path)?;
        let report = crate::transcript_qa::check(&raw, &input)?;
        app2.state::<crate::logger::Logger>().log(
            "INFO", "video_tool",
            &format!("转写导出质检：项目={} 文件={} 问题={} 错误={} 可修复={}",
                project, canonical.display(), report.issue_count, report.error_count, report.fixable_count),
        );
        Ok(report)
    })
    .await
    .map_err(|e| format!("转写导出质检异常: {}", e))?
}

/// v2.33.64：一键修复常见格式问题后重新本地导出。修复结果只在内存里，绝不覆盖原始转写文件。
#[tauri::command]
pub async fn video_transcript_qa_fix_export(
    app: tauri::AppHandle,
    project: String,
    input: Option<serde_json::Value>,
    dir: String,
    formats: Vec<String>,
) -> Result<serde_json::Value, String> {
    let summary = crate::tool_contract::summarize_fields(&[
        ("project", serde_json::Value::String(project.clone())),
        ("input", input.clone().unwrap_or(serde_json::Value::Null)),
        ("dir", serde_json::Value::String(dir.clone())),
        ("formats", serde_json::json!(formats)),
    ]);
    let input = crate::tool_contract::PackCommandArgs::from_raw(input)
        .parse("video_transcript_qa_fix_export", &summary)?;
    let dir_trim = dir.trim().to_string();
    if dir_trim.is_empty() {
        return Err("还没有选择导出目录：请点「选择目录」后再导出。".to_string());
    }
    let wanted: Vec<String> = formats.into_iter().map(|f| f.trim().to_ascii_lowercase()).collect();
    if wanted.is_empty() {
        return Err("还没有勾选导出格式：请至少勾选 SRT / VTT / Markdown / 金句中的一项。".to_string());
    }
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (raw, _canonical) = read_transcript_for_qa(&app2, &project, &input.transcript_path)?;
        let project_dir = if project.trim().is_empty() { None } else { Some(project_dir(&app2, &project)?) };
        let canonical_project = project_dir.as_ref().map(|d| d.canonicalize().unwrap_or(d.clone()));
        let candidate = std::path::PathBuf::from(&dir_trim);
        let target = if candidate.is_absolute() {
            candidate
        } else {
            project_dir.as_ref().map(|d| d.join(&candidate)).unwrap_or(candidate)
        };
        if let Some(root) = &canonical_project {
            let target_str = target.to_string_lossy().to_string();
            let root_str = root.to_string_lossy().to_string();
            if !target.starts_with(root) && !target_str.starts_with(&root_str) {
                return Err(format!("导出目录必须在当前项目目录内：{}", root.display()));
            }
        }
        let fixed = crate::transcript_qa::repair_transcript_json(&raw)?;
        let pack = crate::transcript_pack::build_pack(&input, &fixed)?;
        std::fs::create_dir_all(&target).map_err(|e| {
            format!("创建导出目录失败（{}）：{}", target.display(), e)
        })?;
        let unique = |name: &str| -> std::path::PathBuf {
            let candidate = target.join(name);
            if !candidate.exists() { return candidate; }
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() && !e.is_empty() => (s.to_string(), format!(".{}", e)),
                _ => (name.to_string(), String::new()),
            };
            for n in 2..=9999 {
                let p = target.join(format!("{}-{}{}", stem, n, ext));
                if !p.exists() { return p; }
            }
            target.join(format!("{}-{}{}", stem, uuid::Uuid::new_v4().simple(), ext))
        };
        let mut files: Vec<serde_json::Value> = Vec::new();
        for (name, content) in crate::transcript_pack::export_files(&pack, &wanted) {
            let path = unique(&name);
            let bytes = content.len();
            std::fs::write(&path, content).map_err(|e| {
                format!("写入导出文件「{}」失败：{}", path.display(), e)
            })?;
            files.push(serde_json::json!({
                "path": path.to_string_lossy().to_string(),
                "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                "bytes": bytes,
            }));
        }
        app2.state::<crate::logger::Logger>().log(
            "INFO", "video_tool",
            &format!("转写质检修复导出：项目={} 目录={} 格式={} 文件={} 原始文件未改写",
                project, target.display(), wanted.join("/"), files.len()),
        );
        Ok(serde_json::json!({
            "dir": target.to_string_lossy().to_string(),
            "files": files,
            "chapterCount": pack.chapter_count,
            "cueCount": pack.cue_count,
            "quoteCount": pack.quotes.len(),
            "mode": pack.mode,
            "sourceFileUntouched": true,
            "localOnly": true,
        }))
    })
    .await
    .map_err(|e| format!("修复并导出转写包异常: {}", e))?
}

/// 质检两个命令共用的本地文件读取与路径校验：只允许项目目录内的文件，绝不写回。
fn read_transcript_for_qa(
    app: &tauri::AppHandle,
    project: &str,
    transcript_path: &str,
) -> Result<(String, std::path::PathBuf), String> {
    let path = std::path::PathBuf::from(transcript_path);
    if path.as_os_str().is_empty() {
        return Err("还没有填写转写文件：请输入项目内的 transcript.json 路径。".to_string());
    }
    let dir = if project.trim().is_empty() {
        None
    } else {
        Some(project_dir(app, project)?)
    };
    let resolved = if path.is_absolute() {
        path
    } else {
        dir.as_ref().map(|d| d.join(&path)).unwrap_or(path)
    };
    let canonical = resolved.canonicalize().map_err(|_| {
        format!("找不到转写文件「{}」：请确认文件在项目目录内，或重新输入路径。", resolved.display())
    })?;
    if let Some(dir) = &dir {
        let dir_canonical = dir.canonicalize().unwrap_or(dir.clone());
        if !canonical.starts_with(&dir_canonical) {
            return Err("转写文件不在当前项目目录内：请把 transcript.json 放进项目目录后再试。".to_string());
        }
    }
    if !canonical.is_file() {
        return Err("转写路径不是文件：请选择 transcript.json 文件本身。".to_string());
    }
    let raw = std::fs::read_to_string(&canonical).map_err(|e| {
        format!("读取转写文件失败（{}）：{}", canonical.display(), e)
    })?;
    Ok((raw, canonical))
}

#[tauri::command]
pub async fn video_detect_silence(
    app: tauri::AppHandle,
    path: String,
    noise_db: Option<f64>,
    min_silence_ms: Option<u64>,
    margin_ms: Option<u64>,
) -> Result<crate::video_tool::SilenceReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "静音检测",
            "",
            Some(serde_json::json!({ "command": "video_detect_silence", "path": path_for_retry, "noiseDb": noise_db, "minSilenceMs": min_silence_ms, "marginMs": margin_ms })),
        );
        crate::tasks::tool_progress(&app2, &task.id, Some("检查本机 ffmpeg 与视频时长".into()), Some(10));
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::detect_silence(&path, noise_db, min_silence_ms, margin_ms)
        });
        if res.is_ok() {
            crate::tasks::tool_progress(&app2, &task.id, Some("解析静音段并生成可编辑时间轴".into()), Some(85));
        }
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

/// 粗剪分析：静音检测 + 字幕里的口癖 / 重复词切点，合并成一张可勾选清单。
/// 静音走本地 ffmpeg，口癖只分析用户导入 / 转写出的字幕，全程不上传。
#[tauri::command]
pub async fn video_rough_cut_analysis(
    app: tauri::AppHandle,
    path: String,
    noise_db: Option<f64>,
    min_silence_ms: Option<u64>,
    margin_ms: Option<u64>,
    subtitles: Vec<crate::video_tool::SubtitleCue>,
    filler_terms: Option<Vec<String>>,
) -> Result<crate::video_tool::RoughCutReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let task = crate::tasks::begin(
            &app2,
            "video",
            "粗剪分析",
            "",
            Some(serde_json::json!({
                "command": "video_rough_cut_analysis", "path": path,
                "noiseDb": noise_db, "minSilenceMs": min_silence_ms, "marginMs": margin_ms,
            })),
        );
        crate::tasks::tool_progress(&app2, &task.id, Some("本地 ffmpeg 检测静音段".into()), Some(20));
        let filler_terms = filler_terms.unwrap_or_default();
        let res = crate::tasks::with_current_task(&task.id, || {
            let silence = crate::video_tool::detect_silence(&path, noise_db, min_silence_ms, margin_ms)?;
            crate::tasks::tool_progress(&app2, &task.id, Some("扫描字幕里的口癖与重复词".into()), Some(70));
            let fillers = crate::video_tool::detect_filler_cuts(
                &subtitles,
                filler_terms.clone(),
                silence.duration_ms,
            );
            let mut report = crate::video_tool::build_rough_cut_report(silence, fillers);
            report.filler_terms = crate::video_tool::normalize_filler_terms(filler_terms);
            Ok::<_, String>(report)
        });
        match &res {
            Ok(r) => {
                crate::tasks::tool_progress(&app2, &task.id, Some("生成切点清单".into()), Some(90));
                crate::tasks::finish(&app2, &task.id, &format!("发现 {} 个候选切点", r.cuts.len()));
            }
            Err(e) => { crate::tasks::fail(&app2, &task.id, e); }
        }
        res
    })
    .await
    .map_err(|e| format!("粗剪分析异常: {}", e))?
}

/// 导出粗剪切点清单为本地 SRT / CSV（不覆盖源文件，不上传）。
#[tauri::command]
pub async fn video_export_cut_points(
    app: tauri::AppHandle,
    path: String,
    cuts: Vec<crate::video_tool::TimeRange>,
    labels: Vec<String>,
    format: String,
) -> Result<Vec<crate::video_tool::CutArtifact>, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let task = crate::tasks::begin(
            &app2,
            "video",
            "切点清单导出",
            "",
            Some(serde_json::json!({
                "command": "video_export_cut_points", "path": path,
                "cuts": cuts, "format": format,
            })),
        );
        crate::tasks::tool_progress(&app2, &task.id, Some("写入本地切点文件".into()), Some(40));
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::export_cut_points(&app2, &path, cuts, labels, &format)
        });
        match &res {
            Ok(r) => { crate::tasks::finish(&app2, &task.id, &format!("已导出 {} 个切点文件", r.len())); }
            Err(e) => { crate::tasks::fail(&app2, &task.id, e); }
        }
        res
    })
    .await
    .map_err(|e| format!("导出切点清单异常: {}", e))?
}

/// 导入本机 SRT / VTT 字幕或已有转写 JSON，作为粗剪时间轴的字幕来源（只读原文件）。
#[tauri::command]
pub async fn video_import_subtitle(path: String) -> Result<crate::video_tool::ImportedTimeline, String> {
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::import_subtitle_file(&path))
        .await
        .map_err(|e| format!("导入字幕异常: {}", e))?
}

/// 导出 ffmpeg concat 清单与按新时间轴平移后的 SRT / VTT（不重编码、不删用户文件）。
#[tauri::command]
pub async fn video_export_cut_bundle(
    app: tauri::AppHandle,
    path: String,
    cuts: Vec<crate::video_tool::TimeRange>,
    subtitles: Vec<crate::video_tool::SubtitleCue>,
    subtitle_format: String,
) -> Result<crate::video_tool::CutBundleResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let cuts_for_retry = cuts.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "粗剪清单与字幕导出",
            "",
            Some(serde_json::json!({
                "command": "video_export_cut_bundle",
                "path": path_for_retry,
                "cuts": cuts_for_retry,
                "subtitles": subtitles,
                "subtitleFormat": subtitle_format,
            })),
        );
        crate::tasks::tool_progress(&app2, &task.id, Some("按保留时间轴平移字幕".into()), Some(30));
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::export_cut_bundle(&app2, &path, cuts, subtitles, &subtitle_format)
        });
        if res.is_ok() {
            crate::tasks::tool_progress(&app2, &task.id, Some("写入本地清单与字幕文件".into()), Some(85));
        }
        match &res {
            Ok(r) => {
                crate::tasks::finish(&app2, &task.id, &format!("已导出 {} 个本地文件", r.artifacts.len()));
            }
            Err(e) => { crate::tasks::fail(&app2, &task.id, e); }
        }
        res
    })
    .await
    .map_err(|e| format!("导出粗剪清单异常: {}", e))?
}

/// 校验并归一化用户在时间轴上逐条微调后的字幕起止时间（纯本地计算，不读写文件）。
#[tauri::command]
pub fn video_normalize_cues(
    subtitles: Vec<crate::video_tool::SubtitleCue>,
    duration_ms: u64,
) -> Vec<crate::video_tool::SubtitleCue> {
    crate::video_tool::normalize_edited_cues(subtitles, duration_ms)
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
        crate::tasks::tool_progress(&app2, &task.id, Some("准备本地 ffmpeg 与保留时间轴".into()), Some(10));
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::cut_export(&app2, &path, cuts, subtitles, burn_subtitles.unwrap_or(false))
        });
        if res.is_ok() {
            crate::tasks::tool_progress(&app2, &task.id, Some("写入粗剪视频与对齐字幕".into()), Some(90));
        }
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

// ---------- 短视频可视化分段 / 时间轴导出模板 ----------

/// 读取本机视频元数据（时长 / 分辨率 / 音轨 / ffmpeg 可用性），供时间轴按真实时长绘制。
#[tauri::command]
pub async fn video_probe_media(path: String) -> Result<crate::video_tool::MediaProbe, String> {
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::probe_media(&path))
        .await
        .map_err(|e| format!("读取视频信息异常: {}", e))?
}

///抽取时间轴播放头 / 分段边界处的预览帧（本地 ffmpeg，缓存到应用产物目录）。
#[tauri::command]
pub async fn video_segment_thumbnail(
    path: String,
    time_ms: u64,
) -> Result<crate::video_tool::SegmentThumbnail, String> {
    tauri::async_runtime::spawn_blocking(move || crate::video_tool::segment_thumbnail(&path, time_ms))
        .await
        .map_err(|e| format!("生成预览帧异常: {}", e))?
}

/// 列出内置的导出模板（短视频 9:16 / 静音裁剪+SRT / UP 主复刻）。
#[tauri::command]
pub fn video_export_templates() -> Vec<crate::video_tool::ExportTemplate> {
    crate::video_tool::export_templates()
}

/// 规范化分段动作（纯计算）：拖拽边界后即时同步 keep / cut / mute 状态。
#[tauri::command]
pub fn video_normalize_segments(
    segments: Vec<crate::video_tool::TimelineSegment>,
    duration_ms: u64,
) -> Vec<crate::video_tool::TimelineSegment> {
    crate::video_tool::normalize_segments(&segments, duration_ms)
}

/// 预览分段结果（纯计算）：保留时长、剪除时长与对齐后的字幕时间轴。
#[tauri::command]
pub fn video_segment_preview(
    duration_ms: u64,
    segments: Vec<crate::video_tool::TimelineSegment>,
    subtitles: Vec<crate::video_tool::SubtitleCue>,
) -> crate::video_tool::CutPreview {
    crate::video_tool::segment_preview(duration_ms, &segments, &subtitles)
}

/// 从静音检测结果一键生成可编辑分段（静音=剪除，其余=保留）。
#[tauri::command]
pub fn video_segments_from_silence(
    report: crate::video_tool::SilenceReport,
) -> Vec<crate::video_tool::TimelineSegment> {
    crate::video_tool::segments_from_silence(&report)
}

/// 生成 ffmpeg 命令预览与预估时长（不执行，用户确认后再调用导出）。
#[tauri::command]
pub async fn video_export_plan(
    path: String,
    template_id: String,
    duration_ms: u64,
    segments: Vec<crate::video_tool::TimelineSegment>,
    subtitles: Vec<crate::video_tool::SubtitleCue>,
) -> Result<crate::video_tool::ExportPlan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::video_tool::build_export_plan(&path, &template_id, duration_ms, &segments, &subtitles)
    })
    .await
    .map_err(|e| format!("生成导出计划异常: {}", e))?
}

/// 按确认的模板执行本地导出（ffmpeg + 对齐 SRT，不联网、不覆盖同名文件）。
#[tauri::command]
pub async fn video_template_export(
    app: tauri::AppHandle,
    path: String,
    template_id: String,
    duration_ms: u64,
    segments: Vec<crate::video_tool::TimelineSegment>,
    subtitles: Vec<crate::video_tool::SubtitleCue>,
) -> Result<crate::video_tool::TemplateExportResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "时间轴模板导出",
            "",
            Some(serde_json::json!({
                "command": "video_template_export",
                "path": path_for_retry,
                "templateId": template_id,
                "durationMs": duration_ms,
                "segments": segments,
                "subtitles": subtitles,
            })),
        );
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::export_with_template(&app2, &path, &template_id, duration_ms, &segments, &subtitles)
        });
        match &res {
            Ok(r) => { crate::tasks::finish(&app2, &task.id, &format!("模板导出完成：保留 {:.1}s", r.kept_ms as f64 / 1000.0)); }
            Err(e) => { crate::tasks::fail(&app2, &task.id, e); }
        }
        res
    })
    .await
    .map_err(|e| format!("模板导出异常: {}", e))?
}

// ---------- 短视频节拍网格与本地同步导出 ----------

/// 本地分析音频波形 / BPM / 拍点（ffmpeg 解码，全程不上传音频、不需要 API Key）。
#[tauri::command]
pub async fn analyze_audio_beats(
    app: tauri::AppHandle,
    path: String,
    bpm_hint: Option<f64>,
) -> Result<crate::beat_grid::BeatAnalysis, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "本地节拍分析",
            "",
            Some(serde_json::json!({ "command": "analyze_audio_beats", "path": path_for_retry, "bpmHint": bpm_hint })),
        );
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::analyze_audio_beats(&path, bpm_hint)
        });
        match &res {
            Ok(a) => { crate::tasks::finish(&app2, &task.id, &format!("节拍分析完成：{:.1} BPM，{} 个拍点", a.bpm, a.beat_count)); }
            Err(e) => { crate::tasks::fail(&app2, &task.id, e); }
        }
        res
    })
    .await
    .map_err(|e| format!("本地节拍分析异常: {}", e))?
}

/// 按拍生成切段清单与转场节奏模板（本地 JSON，不改动源视频文件）。
#[tauri::command]
pub async fn export_beat_segments(
    app: tauri::AppHandle,
    path: String,
    analysis: crate::beat_grid::BeatAnalysis,
    beats_per_segment: Option<u64>,
    cut_indices: Vec<usize>,
    snap_to_beats: Option<bool>,
    manual_cut_points: Option<Vec<u64>>,
) -> Result<crate::beat_grid::BeatExport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path_for_retry = path.clone();
        let task = crate::tasks::begin(
            &app2,
            "video",
            "节拍切段导出",
            "",
            Some(serde_json::json!({
                "command": "export_beat_segments",
                "path": path_for_retry,
                "beatsPerSegment": beats_per_segment,
                "cutIndices": cut_indices,
                "snapToBeats": snap_to_beats,
                "manualCutPoints": manual_cut_points,
            })),
        );
        let res = crate::tasks::with_current_task(&task.id, || {
            crate::video_tool::export_beat_segments(
                &app2, &path, &analysis, beats_per_segment, cut_indices.clone(),
                snap_to_beats.unwrap_or(true), manual_cut_points.clone().unwrap_or_default(),
            )
        });
        match &res {
            Ok(r) => { crate::tasks::finish(&app2, &task.id, &format!("节拍切段完成：{} 段（保留 {}）", r.segment_count, r.kept_count)); }
            Err(e) => { crate::tasks::fail(&app2, &task.id, e); }
        }
        res
    })
    .await
    .map_err(|e| format!("节拍切段导出异常: {}", e))?
}

// ---------- 本地产物一致性清单与质检（v2.33.69，全部本机计算） ----------

/// 把 UI 传入的目录解析成实际路径：相对路径按项目根解析，绝对路径由用户显式选择后直接使用。
/// 只解析路径，不删除 / 不改写任何文件；错误信息说清下一步。
fn artifact_root(app: &tauri::AppHandle, project: &str, dir: &str) -> Result<std::path::PathBuf, String> {
    let candidate = std::path::PathBuf::from(dir.trim());
    if candidate.is_absolute() {
        if !candidate.is_dir() {
            return Err(format!("目录不存在或不是文件夹：{}。请重新选择 Blender / Sculta / 短视频的导出目录。", candidate.display()));
        }
        return Ok(candidate);
    }
    if project.trim().is_empty() {
        return Err("还没有选择项目：请先选一个项目，或点「选择目录」指定本机导出目录。".to_string());
    }
    let base = project_dir(app, project)?;
    let joined = base.join(&candidate);
    if !joined.is_dir() {
        return Err(format!("项目里找不到目录「{}」：{}。请确认导出目录在项目内，或点「选择目录」重选。", candidate.display(), joined.display()));
    }
    Ok(joined)
}

/// 扫描目录并写出 manifest.json（只覆盖 Forge 自己生成的清单）。
#[tauri::command]
pub async fn artifact_manifest(
    app: tauri::AppHandle,
    project: String,
    dir: String,
    label: Option<String>,
    recursive: Option<bool>,
) -> Result<crate::artifact_manifest::ArtifactManifest, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = artifact_root(&app2, &project, &dir)?;
        let options = crate::artifact_manifest::ManifestOptions {
            label: label.unwrap_or_default(),
            recursive: recursive.unwrap_or(true),
        };
        let manifest = crate::artifact_manifest::build_manifest(&root, &options)?;
        app2.state::<crate::logger::Logger>().log(
            "INFO", "artifact_manifest",
            &format!("生成本地产物清单：目录={} 文件={} 纯本机", root.display(), manifest.files.len()),
        );
        Ok(manifest)
    })
    .await
    .map_err(|e| format!("生成产物清单异常: {}", e))?
}

/// 按 manifest.json 做一致性自检：缺失 / 损坏 / 规格不一致，全部本地计算。
#[tauri::command]
pub async fn verify_artifacts(
    app: tauri::AppHandle,
    project: String,
    dir: String,
    manifest_path: Option<String>,
) -> Result<crate::artifact_manifest::VerifyReport, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = artifact_root(&app2, &project, &dir)?;
        let report = crate::artifact_manifest::verify_manifest(&root, manifest_path.as_deref())?;
        app2.state::<crate::logger::Logger>().log(
            "INFO", "artifact_manifest",
            &format!("产物一致性自检：目录={} 检查={} 缺失={} 损坏={} 规格={}",
                root.display(), report.checked, report.missing, report.corrupted, report.mismatch),
        );
        Ok(report)
    })
    .await
    .map_err(|e| format!("产物质检异常: {}", e))?
}

/// 产物质检中心：汇总清单、结构化章节 / 字幕 / 关键帧、命名一致性与缺口待办。
/// 只读本机文件，所有路径限制在导出目录内。
#[tauri::command]
pub async fn artifact_qa_inspect(
    app: tauri::AppHandle,
    project: String,
    input: crate::artifact_qa::InspectInput,
) -> Result<crate::artifact_qa::QaView, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = artifact_root(&app2, &project, &input.dir)?;
        let view = crate::artifact_qa::inspect(&root, &input)?;
        app2.state::<crate::logger::Logger>().log(
            "INFO", "artifact_qa",
            &format!("产物质检中心：工具={} 文件={} 缺口={} 纯本机",
                view.overview.tool_label, view.overview.file_count, view.todos.len()),
        );
        Ok(view)
    })
    .await
    .map_err(|e| format!("产物质检异常: {}", e))?
}

/// 把质检待办拼成可直接填进 Claude 输入框的定向重跑提示词（不自动发送、不联网）。
#[tauri::command]
pub async fn artifact_qa_prompt(
    todos: Vec<crate::artifact_qa::QaTodo>,
    tool: String,
) -> Result<String, String> {
    let kind = crate::artifact_qa::ToolKind::parse(&tool);
    Ok(crate::artifact_qa::todo_prompt(kind, &todos))
}

/// 工具导出后登记产物：生成 / 复用本机 manifest，计算校验和并运行质量门禁。
#[tauri::command]
pub async fn artifact_register(
    app: tauri::AppHandle,
    input: crate::artifact_registry::RegisterInput,
) -> Result<crate::artifact_registry::RegistryRecord, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let index_file = crate::artifact_registry::index_path(&app2)?;
        let root = artifact_root(&app2, &input.project, &input.dir)?;
        let record = crate::artifact_registry::register_at(
            &index_file,
            &root,
            &input,
            |project, dir| artifact_root(&app2, project, dir),
        )?;
        app2.state::<crate::logger::Logger>().log(
            "INFO", "artifact_registry",
            &format!("登记工具产物：工具={} 目录={} 状态={} 纯本机", record.tool, record.source_path, record.quality_status),
        );
        Ok(record)
    })
    .await
    .map_err(|e| format!("登记产物失败: {}", e))?
}

/// 复核列表：按项目 / 工具 / 状态 / 时间筛选本机登记记录。
#[tauri::command]
pub async fn artifact_review_list(
    app: tauri::AppHandle,
    filter: crate::artifact_registry::ReviewFilter,
) -> Result<crate::artifact_registry::ReviewView, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let index_file = crate::artifact_registry::index_path(&app2)?;
        let index = crate::artifact_registry::load_index(&index_file)?;
        let mut view = crate::artifact_registry::filter_records(&index, &filter);
        view.index_path = index_file.to_string_lossy().to_string();
        Ok(view)
    })
    .await
    .map_err(|e| format!("读取产物复核列表失败: {}", e))?
}

/// 复核详情：复用本机清单自检与产物质检中心的摘要，只读，不改动用户文件。
#[tauri::command]
pub async fn artifact_review_detail(
    app: tauri::AppHandle,
    project: String,
    id: String,
) -> Result<crate::artifact_registry::ReviewDetail, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let index_file = crate::artifact_registry::index_path(&app2)?;
        let index = crate::artifact_registry::load_index(&index_file)?;
        let record = index.records.iter().find(|r| r.id == id).cloned()
            .ok_or_else(|| format!("找不到这条产物登记（id={}）。请刷新复核列表后重试。", id))?;
        let root = artifact_root(&app2, &project, &record.source_path)?;
        crate::artifact_registry::detail_at(&index_file, &id, &root)
    })
    .await
    .map_err(|e| format!("读取产物复核详情失败: {}", e))?
}

/// 一键回到工具重跑：拼出定向提示词与工具页，只预填，不自动发送、不联网。
#[tauri::command]
pub async fn artifact_rerun_context(
    app: tauri::AppHandle,
    id: String,
    issues: Vec<String>,
) -> Result<crate::artifact_registry::RerunContext, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let index_file = crate::artifact_registry::index_path(&app2)?;
        let index = crate::artifact_registry::load_index(&index_file)?;
        let record = index.records.iter().find(|r| r.id == id).cloned()
            .ok_or_else(|| format!("找不到这条产物登记（id={}）。请刷新复核列表后重试。", id))?;
        Ok(crate::artifact_registry::rerun(&record, &issues))
    })
    .await
    .map_err(|e| format!("生成重跑提示失败: {}", e))?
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
            platforms: vec![],
            brief_docs: vec![],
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
    fn local_error_context_writes_event_stack_actions_to_project_log() {
        let root = tmp();
        let dir = make_project(&root, "恢复上下文项目");
        // 模拟用户文件：写错误上下文前后必须原样存在（绝不删 / 改用户文件）
        let user_file = dir.join("用户手写笔记.txt");
        std::fs::write(&user_file, "这是用户自己的文件，不能被动过").unwrap();
        let actions = vec!["切到原型页".to_string(), "点击重新生成".to_string()];
        let written = write_local_error_context(
            Some(&dir),
            "popstate",
            "TypeError: null is not an object (evaluating 'e.state')",
            "at renderProto (main.js:1:1)\n    at renderView (main.js:2:2)",
            "token=sk-secret-123",
            &actions,
        )
        .unwrap();
        assert!(written, "有项目时应写入 diagnostics/errors.jsonl");
        let text = std::fs::read_to_string(dir.join("diagnostics/errors.jsonl")).unwrap();
        assert!(text.contains("recovery-context"), "{}", text);
        assert!(text.contains("popstate"), "{}", text);
        assert!(text.contains("e.state"), "{}", text);
        assert!(text.contains("at renderProto"), "调用栈换行应保留: {}", text);
        assert!(text.contains("切到原型页 | 点击重新生成"), "最近操作应写入: {}", text);
        assert!(!text.contains("sk-secret-123"), "令牌原文必须脱敏: {}", text);
        // 用户文件不能受影响：写前后源码文件原样存在
        assert_eq!(std::fs::read_to_string(&user_file).unwrap(), "这是用户自己的文件，不能被动过");
        assert!(dir.join(".forge/project.json").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn local_error_context_without_project_is_noop() {
        let missing = std::path::PathBuf::from("/tmp/forge-不存在的恢复上下文项目");
        let written = write_local_error_context(Some(&missing), "popstate", "x", "", "", &[]).unwrap();
        assert!(!written, "项目目录不存在时不应在项目里创建日志");
        assert!(!missing.exists(), "不能凭空创建项目目录");
        let written = write_local_error_context(None, "popstate", "x", "", "", &[]).unwrap();
        assert!(!written);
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


// ---------- 磁盘空间扫描与安全清理（仅本机，不联网） ----------

#[tauri::command]
pub async fn disk_scan_overview() -> Result<crate::disk_scan::DiskOverview, String> {
    tauri::async_runtime::spawn_blocking(crate::disk_scan::scan)
        .await
        .map_err(|e| format!("磁盘扫描异常：{}", e))?
}

#[tauri::command]
pub async fn disk_delete_items(paths: Vec<String>) -> Result<crate::disk_scan::DeleteReport, String> {
    tauri::async_runtime::spawn_blocking(move || crate::disk_scan::delete_items(&paths))
        .await
        .map_err(|e| format!("删除文件异常：{}", e))?
}

// ---------- 小游戏：一条龙全自动生成（自查玩法 / 数值 → 原型 + 质检 → 资产 + 质检 → UI + 质检 → 代码 + 质检） ----------

#[derive(Debug, Clone, serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OneStopStep {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OneStopResult {
    pub project: String,
    pub style_preset: String,
    pub steps: Vec<OneStopStep>,
    pub code_report: Option<crate::game_skill::CodeActionReport>,
    pub summary: String,
}

fn onestop_emit(
    channel: &Channel<StreamEvent>,
    logger: &crate::logger::Logger,
    dir: &std::path::Path,
    project: &str,
    msg: &str,
) {
    let line = format!("【一条龙】{}", msg);
    let _ = channel.send(StreamEvent::Notice {
        message: line.clone(),
    });
    logger.log_for(dir, "INFO", "onestop", &line);
    let _ = project;
}

/// 选一条龙使用的风格预设：优先调用方指定 → editorial → 列表第一个可用预设。
fn onestop_pick_style(app: &tauri::AppHandle, requested: Option<&str>) -> Result<String, String> {
    let cfg_dir = presets_config_dir(app)?;
    let list = crate::design_presets::list_all(&cfg_dir);
    let ids: Vec<String> = list
        .get("presets")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.get("id").and_then(|x| x.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if let Some(req) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        if ids.iter().any(|id| id == req) {
            return Ok(req.to_string());
        }
        return Err(format!(
            "指定的美术风格预设「{}」不存在；请换一个已安装的预设，或留空使用默认风格。",
            req
        ));
    }
    if ids.iter().any(|id| id == "editorial") {
        return Ok("editorial".to_string());
    }
    ids.into_iter()
        .next()
        .ok_or_else(|| "没有可用的设计风格预设：请先在设置 / 资产页添加风格预设。".to_string())
}

/// 自查玩法设计卡 / 数值卡是否已补全并通过校验。
fn onestop_design_balance_issues(dir: &std::path::Path) -> Vec<String> {
    let mut issues = Vec::new();
    let meta = crate::generator::read_meta(dir).unwrap_or_default();
    let pages = crate::generator::design_page_names(dir);
    let template = crate::generator::game_design_template(
        &meta.name,
        &meta.description,
        &meta.frontend,
        &meta.orientation,
        &pages,
        &meta.platforms,
        &meta.platform_strategy,
    );
    match crate::generator::game_design_state(dir) {
        Ok(s) => {
            let text = s.content.trim();
            if s.from_template
                || text == template.trim()
                || text.contains("（必填）")
                || text.contains("（待补充")
                || text.contains("（玩家反复做什么动作")
            {
                issues.push("玩法设计卡还是默认模板 / 留有占位说明（未写入真实玩法设定）".to_string());
            }
            for key in ["核心循环", "主角", "敌人", "技能", "运动轨迹", "特效"] {
                if !s.content.contains(key) {
                    issues.push(format!("玩法设计卡缺少「{}」相关内容", key));
                }
            }
        }
        Err(e) => issues.push(format!("读取玩法设计卡失败：{}", e)),
    }
    match crate::game_balance::game_balance_state(dir) {
        Ok(b) => {
            if b.from_template {
                issues.push("数值卡还是默认模板（未按玩法调整并保存）".to_string());
            }
            if b.params.is_empty() {
                issues.push("数值卡没有任何参数".to_string());
            }
            if b.error_count > 0 {
                let msgs: Vec<String> = b
                    .issues
                    .iter()
                    .filter(|i| i.level == "error")
                    .take(3)
                    .map(|i| i.message.clone())
                    .collect();
                issues.push(format!("数值卡有 {} 项校验错误：{}", b.error_count, msgs.join("；")));
            }
        }
        Err(e) => issues.push(format!("读取数值卡失败：{}", e)),
    }
    issues
}

/// 一条龙第 1 步：Claude 自查玩法并补全玩法设计卡 + 数值卡；不过关把失败原因打回重写，直到通过。
fn onestop_design_balance_blocking(
    app: &tauri::AppHandle,
    dir: &std::path::Path,
    brief: &str,
    channel: &Channel<StreamEvent>,
) -> Result<String, String> {
    let logger = app.state::<crate::logger::Logger>();
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    let meta = crate::generator::read_meta(dir).unwrap_or_default();
    let style_note = crate::game_asset_library::library_state(dir)
        .ok()
        .and_then(|s| s.style.map(|st| crate::game_asset_library::token_block(&st)))
        .unwrap_or_default();
    let mut feedback = String::new();
    let mut last_issues: Vec<String> = Vec::new();
    for round in 1..=3u32 {
        onestop_emit(
            channel,
            &logger,
            dir,
            "",
            &format!("1/5 自查玩法与数值（第 {} 轮）…", round),
        );
        let platform_line = crate::game_platform::platform_line(&meta.platforms);
        let platform_rule = crate::game_platform::platform_prompt_block(dir);
        let docs_rule = crate::brief_docs::prompt_block(dir);
        let need_first = crate::need_first::lead(
            "玩法设计卡与数值卡",
            "先列出本步需要写清的核心循环 / 操作 / 界面 / 角色与动作 / 技能 / 关卡 / 资源 / 验收，以及数值卡参数类别（生命 / 移动速度 / 伤害 / 冷却 / 敌人 / 关卡 / 得分 / 掉落 / 升级成本）与成长公式",
        );
        let prompt = format!(
            "{need_first}【一条龙 · 玩法与数值自查（第 {round} 轮）】\n项目：{}（{}，{}，发布平台：{}）\n一句话玩法：{}\n{}{}{}\n{}\n\n请在当前项目目录内直接改写以下两个文件（只改这两个文件，不要改其它文件）：\n1) `.forge/game-design.md`：补全玩法设计卡全部章节，不得保留「（必填）」「待补充」「示例」等占位字样；必须写清：\n   - 核心循环、操作方式、界面清单、关卡与难度节奏、胜负条件、重新开始、资源与占位规则、验收清单；\n   - 人物设定：主角与敌人（外观、体型、配色、武器、普通怪与精英怪区别）；\n   - 英雄技能：名称 / 按键 / 冷却 / 怒气或消耗 / 伤害 / 前摇·命中·收招时长；每个技能必须写明**运动轨迹**（起手 → 位移方向 / 距离或弧线 / 弹道 → 命中判定范围与帧 → 收招，含大致坐标与秒数）；\n   - **特效提示词**：每个技能 / 命中 / 受击给一条可直接用于 AI 生成特效序列帧的提示词（形状、颜色、层数、时长、是否发光）；\n   - 角色 / 动作 / 精灵图规格：固定 4 列 × 2 行 = 8 帧、同一角色一套素材、普通怪与精英怪都要有可见立绘、脚底接触阴影。\n   - 多端发布与编译策略：按下面平台要求写清共享核心 / 平台适配层 / 每个平台的构建命令与产物目录（多选平台时必须同时编译全部平台）。\n   - 有上传的原型骨架文档（.forge/brief-docs/）时：必须从文档提炼具体玩法设定、规则、关卡、角色技能与数值写进设计卡与数值卡，文档里的玩法点与数值不得遗漏；文档未写的才按通用玩法补齐并标注「（文档未写，按通用补齐）」。\n2) `.forge/game-balance.json`：保持 JSON 结构（version / template / updatedAt / notes / params[]，参数含 category / key / label / value / unit / min / max / note；template 改为 false）；按玩法（及上传文档里的数值）调整全部关键数值（生命 / 移动速度 / 伤害 / 冷却 / 敌人血量与伤害 / 关卡节奏 / 得分 / 掉落 / 升级成本），保证 min ≤ value ≤ max、key 唯一非空、label 非空；notes 写清成长公式与关键规则。\n\n完成后只回复一句简短说明。\n{}",
            meta.name,
            crate::generator::game_engine_label(&meta.frontend),
            crate::generator::orientation_label(&meta.orientation),
            platform_line,
            brief.trim(),
            style_note,
            platform_rule,
            docs_rule,
            if feedback.is_empty() {
                String::new()
            } else {
                format!("【上一轮未通过，请逐项修正】\n{}", feedback)
            },
            need_first = need_first,
            round = round,
        );
        let combat_text = format!("{} {}", meta.description, brief);
        let prompt = format!(
            "{}{}",
            prompt,
            crate::combat_feel::prompt_block_if_combat(&combat_text, &meta.frontend)
        );
        let _ = claude_runner::run_chat_collect(
            &bin,
            &dir.to_string_lossy(),
            &prompt,
            c.model.as_deref(),
            Some(("game", &dir.to_string_lossy())),
            channel,
        )?;
        // 数值卡：若 JSON 合法且无错误，用统一保存入口落盘（template 置 false、按当前时间更新）
        if let Ok(st) = crate::game_balance::game_balance_state(dir) {
            if st.error_count == 0 && !st.params.is_empty() {
                let _ = crate::game_balance::save_game_balance(dir, &st.notes, st.params);
            }
        }
        last_issues = onestop_design_balance_issues(dir);
        if last_issues.is_empty() {
            return Ok(format!("玩法设计卡与数值卡已补全并通过校验（第 {} 轮）", round));
        }
        feedback = last_issues
            .iter()
            .map(|s| format!("- {}", s))
            .collect::<Vec<_>>()
            .join("\n");
        onestop_emit(
            channel,
            &logger,
            dir,
            "",
            &format!("玩法 / 数值自查未通过，打回重写：{}", last_issues.join("；")),
        );
    }
    Err(format!(
        "一条龙自查玩法 / 数值未通过（{} 轮）：{}。请检查玩法描述后重试。",
        last_issues.len(),
        last_issues.join("；")
    ))
}

/// 一条龙第 2 步：生成可点击玩法原型并质检（原型必须写清人物与技能运动轨迹 / 特效提示词）。
fn onestop_prototype_blocking(
    app: &tauri::AppHandle,
    project: &str,
    dir: &std::path::Path,
    brief: &str,
    channel: &Channel<StreamEvent>,
) -> Result<String, String> {
    let logger = app.state::<crate::logger::Logger>();
    let proto_brief = format!(
        "{}\n（全自动一条龙要求：原型只做玩家真正会看到的可玩界面（开始 / 主界面 / 核心玩法 / 结算 / 弹窗），不要把人设、技能弧线、特效提示词、颜色、时长等设定资料单独做成原型页面——这些写进玩法设计卡和原型说明即可；原型正文里仍要写清人物设定（主角 / 敌人）、每个英雄技能的运动轨迹（起手 → 位移 / 弧线 / 弹道 → 命中判定 → 收招）与对应特效提示词（形状 / 颜色 / 时长 / 层级），展示技能命中特效与受击反馈；同时要有完整 HUD 与开始 / 结算流程，并在 prototype/index.html 出具 #forge-asset-manifest 资产清单。）",
        brief.trim()
    );
    let mut last_issues: Vec<String> = Vec::new();
    for round in 1..=2u32 {
        onestop_emit(
            channel,
            &logger,
            dir,
            project,
            &format!("2/5 生成玩法原型并质检（第 {} 轮）…", round),
        );
        prototype_create_brief_blocking(app, project, &proto_brief, channel, false)?;
        let html = crate::prototype::read_html(dir).unwrap_or_default();
        let mut issues: Vec<String> = Vec::new();
        let check = crate::prototype::verify_preview(dir);
        if !check.ok {
            issues.extend(check.issues.clone());
        }
        if !html.contains("技能") {
            issues.push("原型里没有写「技能」相关内容".to_string());
        }
        if !(html.contains("特效") || html.contains("轨迹")) {
            issues.push("原型里没有写技能运动轨迹 / 特效提示词相关内容".to_string());
        }
        if !(html.contains("主角") || html.contains("英雄")) {
            issues.push("原型里没有写主角 / 英雄人物设定".to_string());
        }
        // 小游戏原型必须出具资产需求清单（角色 / 敌人 / Boss / 不同方块 / 道具 / 场景 / 界面 / 动作配套），
        // 后续资产归类直接以它 + 设计卡 / 文档为底稿。
        let manifest_ok = crate::game_asset_plan::prototype_manifest(dir)
            .map(|p| p.items.len() >= 3)
            .unwrap_or(false);
        if !manifest_ok {
            issues.push(
                "原型没有出具资产需求清单（缺 prototype/index.html 里的 <script type=\"application/json\" id=\"forge-asset-manifest\"> 或条目少于 3 条）——需要列出角色 / 敌人 / 精英 / Boss / 不同方块 / 道具 / 场景 / HUD / 特效，以及每个角色需要的动作（idle / walk / attack / skill / hurt / death 等）".to_string(),
            );
        }
        if issues.is_empty() {
            return Ok(format!("玩法原型已生成并通过质检（第 {} 轮）", round));
        }
        last_issues = issues.clone();
        onestop_emit(
            channel,
            &logger,
            dir,
            project,
            &format!("原型质检未通过，打回补齐：{}", issues.join("；")),
        );
        if round < 2 {
            let _ = prototype_edit_blocking(
                app,
                project,
                &format!(
                    "补齐原型（只改 prototype/index.html）：{}. 必须写清人物设定、每个英雄技能的运动轨迹（起手 → 位移 / 弧线 / 弹道 → 命中判定 → 收招）与对应特效提示词，并保持可点击可运行。",
                    issues.join("；")
                ),
                channel,
            );
        }
    }
    Err(format!(
        "一条龙原型质检未通过：{}。请检查玩法描述后重试。",
        last_issues.join("；")
    ))
}

/// 一条龙第 3 步：按风格生成美术资产 → 自动质检（不过关的单个资产打回重出）→ 自动确认合格资产。
fn onestop_assets_blocking(
    app: &tauri::AppHandle,
    dir: &std::path::Path,
    style_preset: &str,
    channel: &Channel<StreamEvent>,
) -> Result<(usize, usize), String> {
    let logger = app.state::<crate::logger::Logger>();
    let cfg_dir = presets_config_dir(app).ok();
    let app_cfg = crate::config::load(app);
    let doubao = crate::game_asset_library::doubao_config_from(&app_cfg);
    crate::game_asset_library::set_style(dir, style_preset, cfg_dir.as_deref())?;
    // 资产归类必须先于生图：按玩法设计卡 / 上传文档归出项目专属清单（角色 / 场景 / 道具 / 界面 / 动画 / 音效），
    // 不再直接套固定类型模板；Claude 不可用 / 解析失败时才回退类型默认模板并注明来源。
    let plan = match asset_plan_blocking(app, dir, channel, false) {
        Ok(p) => p,
        Err(e) => {
            onestop_emit(
                channel,
                &logger,
                dir,
                "",
                &format!("资产归类失败，回退到类型默认资产模板：{}", e),
            );
            let fallback = crate::game_asset_library::template_asset_plan(dir)?;
            crate::game_asset_plan::write_plan(dir, &fallback)?;
            fallback
        }
    };
    let plan_summary = crate::game_asset_plan::counts_summary(&plan);
    onestop_emit(
        channel,
        &logger,
        dir,
        "",
        &format!(
            "3/5 按归类计划生成美术资产（{}：{}）· 风格「{}」{}…",
            plan_summary,
            if plan.summary.trim().is_empty() { "AI 归类" } else { plan.summary.trim() },
            style_preset,
            if doubao.is_some() {
                "（真实生图 + 自动质检，不过关打回重出）"
            } else {
                "（未配置图像生成：使用同风格令牌 SVG 占位）"
            }
        ),
    );
    let mut state = crate::game_asset_library::generate_assets_with_doubao(
        dir,
        None,
        None,
        cfg_dir.as_deref(),
        doubao.as_ref(),
    )?;
    let mut rounds = 0usize;
    for round in 1..=3usize {
        let blocked: Vec<(String, String)> = state
            .assets
            .iter()
            .filter(|a| a.visual_blocking && !a.stale)
            .map(|a| (a.id.clone(), a.name.clone()))
            .collect();
        if blocked.is_empty() {
            break;
        }
        rounds = round;
        onestop_emit(
            channel,
            &logger,
            dir,
            "",
            &format!(
                "画面质检未通过的资产单独重出（第 {} 轮）：{}",
                round,
                blocked.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join("、")
            ),
        );
        for (id, _) in &blocked {
            let _ = crate::game_asset_library::regenerate_asset_with_doubao(dir, id, doubao.as_ref());
        }
        state = crate::game_asset_library::library_state_with_doubao(dir, doubao.as_ref())?;
    }
    // 统一补做透明底抠图（包括此前已存在的资产），确保角色 / 道具 / 动作 / 特效都以透明 PNG 进入 UI / 代码
    let _ = crate::game_asset_library::cutout_all_assets(dir);
    state = crate::game_asset_library::library_state_with_doubao(dir, doubao.as_ref())?;
    let still: Vec<String> = state
        .assets
        .iter()
        .filter(|a| a.visual_blocking && !a.stale)
        .map(|a| format!("{}（{}）", a.name, a.visual_issues.first().cloned().unwrap_or_default()))
        .collect();
    if !still.is_empty() {
        return Err(format!(
            "一条龙资产质检未通过：{} 个资产生成 / 重出 {} 轮后仍不合格：{}。请检查图像生成通道，或到「资产」页手动重新生成后再试。",
            still.len(),
            rounds,
            still.join("；")
        ));
    }
    let confirmed = crate::game_asset_library::confirm_ready_assets(dir)?;
    if confirmed.stale > 0 || confirmed.unconfirmed > 0 || confirmed.confirmed != confirmed.total {
        return Err(format!(
            "一条龙资产确认未完成：已确认 {}/{}，仍有 {} 个待确认 / {} 个待重生成；请到「资产」页检查画面质检提示。",
            confirmed.confirmed, confirmed.total, confirmed.unconfirmed, confirmed.stale
        ));
    }
    // 严格把关风格一致性：所有生成资产必须属于当前风格预设
    let mismatched: Vec<String> = confirmed
        .assets
        .iter()
        .filter(|a| a.source == "generated" && a.preset_id != style_preset)
        .map(|a| a.name.clone())
        .collect();
    if !mismatched.is_empty() {
        return Err(format!(
            "一条龙风格一致性未通过：这些生成资产不属于当前风格「{}」：{}",
            style_preset,
            mismatched.join("、")
        ));
    }
    Ok((confirmed.total, rounds))
}

/// 一条龙第 4 步：按已确认资产生成 UI 设计稿 + 质检（空白 / 占位 / 资产引用 / 清晰度），不过关打回重绘。
fn onestop_ui_blocking(
    app: &tauri::AppHandle,
    project: &str,
    dir: &std::path::Path,
    channel: &Channel<StreamEvent>,
) -> Result<(usize, usize), String> {
    let logger = app.state::<crate::logger::Logger>();
    onestop_emit(channel, &logger, dir, project, "4/5 生成 UI / HUD 设计稿并质检…");
    prototype_to_ui_blocking(app, project, channel)?;
    for round in 0..=2u32 {
        let pages = crate::ui_design::pages_with_status(dir);
        let names: Vec<String> = pages.iter().map(|p| p.name.clone()).collect();
        let issues = if names.is_empty() {
            vec!["UI 页面清单为空".to_string()]
        } else {
            crate::game_asset_library::validate_ui_pages(dir, &names)
        };
        if issues.is_empty() {
            return Ok((names.len(), round as usize));
        }
        if round >= 2 {
            return Err(format!(
                "一条龙 UI 质检未通过：{}。请到「界面 / HUD」页检查设计稿后重试。",
                issues.join("；")
            ));
        }
        onestop_emit(
            channel,
            &logger,
            dir,
            project,
            &format!(
                "UI 设计稿质检未通过，打回重绘（第 {} 轮）：{}",
                round + 1,
                issues.join("；")
            ),
        );
        if names.is_empty() {
            prototype_to_ui_blocking(app, project, channel)?;
        } else {
            ui_redesign_blocking(app, project, None, channel)?;
        }
    }
    unreachable!()
}

/// 一条龙第 5 步：生成最终代码 + 代码动作 / 清晰度质检，不过关把缺失项打回 Claude 修复。
fn onestop_code_blocking(
    app: &tauri::AppHandle,
    project: &str,
    dir: &std::path::Path,
    channel: &Channel<StreamEvent>,
) -> Result<crate::game_skill::CodeActionReport, String> {
    let logger = app.state::<crate::logger::Logger>();
    let c = cfg(app);
    let bin = claude_runner::find_claude(c.claude_bin.as_deref())?;
    onestop_emit(channel, &logger, dir, project, "5/5 生成最终代码并质检…");
    prototype_replicate_blocking(app, project, channel)?;
    let mut report = crate::game_skill::code_action_report(dir);
    let mut round = 0u32;
    while !report.ok {
        if report.scanned_files == 0 {
            return Err(
                "一条龙代码质检未通过：生成后没有找到前端源码文件（frontend/src 或 src），请检查引擎 / 原型后重试。"
                    .to_string(),
            );
        }
        if round >= 2 {
            return Err(format!(
                "一条龙代码质检未通过：还缺 {} 项（{}）。已自动修复 {} 轮仍未通过，请到「专项」页查看代码落地核对并手动补齐后重试。",
                report.missing.len(),
                report.missing.join(" / "),
                round
            ));
        }
        round += 1;
        onestop_emit(
            channel,
            &logger,
            dir,
            project,
            &format!(
                "代码质检发现 {} 项缺失，打回 Claude 修复（第 {} 轮）：{}",
                report.missing.len(),
                round,
                report.missing.join(" / ")
            ),
        );
        let fix = game_action_code_fix_prompt(report.clone())?;
        let need_first = crate::need_first::lead(
            "代码生成 / 修复",
            "先列出本步需要的模块 / 资源 / 动作状态机 / 物理引擎 / 特效 / 音效 / 平台适配，对照缺失项逐项补齐",
        );
        let prompt = format!(
            "{need_first}{fix}\n\n请直接在项目内修改 / 补齐前端源码与运行目录资源，直到以上全部缺失项通过核对；不要改无关文件，不要改动数值卡里的定义。完成后回复简要改动说明。"
        );
        let _ = claude_runner::run_chat_collect(
            &bin,
            &dir.to_string_lossy(),
            &prompt,
            c.model.as_deref(),
            Some(("code", &dir.to_string_lossy())),
            channel,
        )?;
        report = crate::game_skill::code_action_report(dir);
    }
    Ok(report)
}

/// 一条龙全自动生成入口（仅小游戏）：自查玩法 / 数值 → 原型 + 质检 → 资产 + 质检 → UI + 质检 → 代码 + 质检。
/// 后台阻塞跑完整流程，通过 `channel` 持续推送 Notice 进度；无需用户逐步跟进。
#[tauri::command]
pub async fn minigame_onestop_run(
    app: tauri::AppHandle,
    project: String,
    brief: String,
    style_preset: Option<String>,
    channel: Channel<StreamEvent>,
) -> Result<OneStopResult, String> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        minigame_onestop_blocking(&app2, &project, &brief, style_preset.as_deref(), &channel)
    })
    .await
    .map_err(|e| format!("一条龙生成异常：{}；请重试。", e))?
}

fn minigame_onestop_blocking(
    app: &tauri::AppHandle,
    project: &str,
    brief: &str,
    style_preset: Option<&str>,
    channel: &Channel<StreamEvent>,
) -> Result<OneStopResult, String> {
    let _busy = crate::busy::BusyGuard::new("generate", "一条龙全自动生成", project);
    let logger = app.state::<crate::logger::Logger>();
    let dir = project_dir(app, project)?;
    let meta = crate::generator::read_meta(&dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return Err("一条龙生成仅用于小游戏项目".to_string());
    }
    let brief_fallback;
    let brief = if brief.trim().is_empty() && crate::brief_docs::has_archived_docs(&dir) {
        brief_fallback =
            "根据上传的原型骨架文档（.forge/brief-docs/）提炼玩法、数值与详细原型".to_string();
        brief_fallback.as_str()
    } else {
        brief.trim()
    };
    if brief.is_empty() {
        return Err(
            "一条龙生成需要一句话玩法描述或上传原型骨架文档：请先在「原型骨架 / 一句话玩法」里写清玩法（核心循环 / 操作 / 胜负）后再试。"
                .to_string(),
        );
    }
    // 预检：必须能调用 Claude CLI
    let _ = claude_runner::find_claude(cfg(app).claude_bin.as_deref())?;
    let style_preset = onestop_pick_style(app, style_preset)?;
    let cfg_dir = presets_config_dir(app).ok();
    crate::game_asset_library::set_style(&dir, &style_preset, cfg_dir.as_deref())?;
    logger.log_for(&dir, "INFO", "onestop", &format!("一条龙开始：{}（风格 {}）", project, style_preset));
    onestop_emit(
        channel,
        &logger,
        &dir,
        project,
        &format!("开始一条龙全自动生成：{}（风格 {}，{}）", meta.name, style_preset, brief),
    );

    let mut steps: Vec<OneStopStep> = Vec::new();
    let design_detail = onestop_design_balance_blocking(app, &dir, brief, channel)?;
    steps.push(OneStopStep {
        id: "design".into(),
        label: "玩法 / 数值自查".into(),
        ok: true,
        detail: design_detail,
    });

    let proto_detail = onestop_prototype_blocking(app, project, &dir, brief, channel)?;
    steps.push(OneStopStep {
        id: "proto".into(),
        label: "玩法原型 + 质检".into(),
        ok: true,
        detail: proto_detail,
    });

    let (asset_total, asset_rounds) = onestop_assets_blocking(app, &dir, &style_preset, channel)?;
    let plan_note = crate::game_asset_plan::read_plan(&dir)
        .map(|p| {
            format!(
                "；资产归类 {}（{}）",
                crate::game_asset_plan::counts_summary(&p),
                if p.source == "template" { "默认模板兜底" } else { "AI 归类" }
            )
        })
        .unwrap_or_default();
    steps.push(OneStopStep {
        id: "assets".into(),
        label: "美术资产 + 质检".into(),
        ok: true,
        detail: format!(
            "{} 个资产已生成、通过画面质检并自动确认（不过关资产单独重出 {} 轮）；风格：{}{}",
            asset_total, asset_rounds, style_preset, plan_note
        ),
    });

    let (ui_pages, ui_rounds) = onestop_ui_blocking(app, project, &dir, channel)?;
    steps.push(OneStopStep {
        id: "ui".into(),
        label: "界面 / HUD + 质检".into(),
        ok: true,
        detail: format!("{} 页设计稿通过空白 / 占位 / 资产引用质检（打回重绘 {} 轮）", ui_pages, ui_rounds),
    });

    let code_report = onestop_code_blocking(app, project, &dir, channel)?;
    steps.push(OneStopStep {
        id: "code".into(),
        label: "代码生成 + 质检".into(),
        ok: true,
        detail: code_report.summary.clone(),
    });

    let summary = format!(
        "一条龙全自动生成完成：玩法 / 数值自查 → 原型 + 质检 → {} 个资产生成 + 质检 / 自动确认（风格 {}）→ {} 页 UI 设计稿 + 质检 → 代码生成 + 全项核对通过",
        asset_total, style_preset, ui_pages
    );
    onestop_emit(channel, &logger, &dir, project, &summary);
    Ok(OneStopResult {
        project: project.to_string(),
        style_preset,
        steps,
        code_report: Some(code_report),
        summary,
    })
}


#[cfg(test)]
mod onestop_tests {
    use super::*;
    use std::fs;

    #[test]
    fn onestop_design_balance_issues_flag_template_and_pass_filled() {
        let root = std::env::temp_dir().join(format!("forge-onestop-test-{}", uuid::Uuid::new_v4()));
        let dir = root.join("game");
        fs::create_dir_all(dir.join(".forge")).unwrap();
        fs::write(
            dir.join(".forge/project.json"),
            r#"{"name":"一条龙测试","kind":"minigame","frontend":"phaser","orientation":"landscape","description":"横版打斗"}"#,
        )
        .unwrap();
        // 默认模板 → 必须报「还是默认模板」
        let template = crate::generator::game_design_template(
            "一条龙测试",
            "横版打斗",
            "phaser",
            "landscape",
            &[],
            &[],
            "",
        );
        fs::write(dir.join(".forge/game-design.md"), &template).unwrap();
        crate::game_balance::write_default_balance(&dir).unwrap();
        let issues = onestop_design_balance_issues(&dir);
        assert!(issues.iter().any(|s| s.contains("玩法设计卡还是默认模板")), "{:?}", issues);
        assert!(issues.iter().any(|s| s.contains("数值卡还是默认模板")), "{:?}", issues);

        // 补全玩法（含人物 / 技能 / 运动轨迹 / 特效）并保存合法数值 → 通过
        fs::write(
            dir.join(".forge/game-design.md"),
            "# 一条龙测试 · 玩法设计卡
## 核心循环
主角挥砍敌人得分。
## 人物
主角蓝甲剑士；敌人哥布林 / 精英守卫。
## 英雄技能
裂空斩：起手蓄力 0.12s，向前往前突进 180px，扇形弧线 240° 命中判定，收招 0.08s。
## 运动轨迹
起手 → 位移弧线 → 命中判定 → 收招。
## 特效提示词
蓝白色弧形刀光，中心爆闪，持续 0.18s，两层叠加发光。
",
        )
        .unwrap();
        let params = crate::game_balance::default_balance_params();
        crate::game_balance::save_game_balance(&dir, "成长公式：每波 ×1.2；得分 = 命中 × 连击加成。", params).unwrap();
        let issues2 = onestop_design_balance_issues(&dir);
        assert!(issues2.is_empty(), "{:?}", issues2);
        let _ = fs::remove_dir_all(root);
    }
}

// ---------- 工具库 · 零生图动画（无生图 / 纯代码 Canvas 渲染 → 逐帧导出 MP4） ----------

/// 零生图动画：本机状态（工作目录 / Claude / ffmpeg / 作品列表）。
#[tauri::command]
pub async fn zero_anim_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::zero_anim::state(&app))
        .await
        .map_err(|e| format!("读取零生图动画状态异常：{}；请重试。", e))?
}

/// 零生图动画：新建作品目录（写引擎 / 文档 / 示例 / index.html + work.json）。
#[tauri::command]
pub async fn zero_anim_create(
    request: Option<String>,
    style: Option<String>,
    aspect: Option<String>,
    duration: Option<f64>,
    fps: Option<u32>,
    material: Option<String>,
) -> Result<serde_json::Value, String> {
    let request = request.unwrap_or_default();
    let style = style.unwrap_or_else(|| "papercraft".to_string());
    let aspect = aspect.unwrap_or_else(|| "16:9".to_string());
    let duration = duration.unwrap_or(10.0);
    let fps = fps.unwrap_or(24);
    let material = material.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::zero_anim::default_work_root());
        crate::zero_anim::create_work_in(&root, &request, &style, &aspect, duration, fps, Some(material.as_str()))
    })
    .await
    .map_err(|e| format!("新建零生图动画作品异常：{}；请重试。", e))?
}

/// 零生图动画：读取作品（组装预览 HTML：CSP + 内联引擎 + scene.js）。
#[tauri::command]
pub async fn zero_anim_read(work_dir: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::zero_anim::default_work_root());
        crate::zero_anim::read_work_in(&root, &work_dir)
    })
    .await
    .map_err(|e| format!("读取零生图动画作品异常：{}；请重试。", e))?
}

/// 零生图动画：让 Claude 写 / 改 / 修 scene.js + storyboard.md（流式事件走 channel）。
#[tauri::command]
pub async fn zero_anim_chat(
    app: tauri::AppHandle,
    work_dir: Option<String>,
    request: Option<String>,
    mode: Option<String>,
    channel: Channel<crate::claude_runner::StreamEvent>,
) -> Result<serde_json::Value, String> {
    let work_dir = work_dir.unwrap_or_default();
    let request = request.unwrap_or_default();
    let mode = mode.unwrap_or_else(|| "new".to_string());
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::zero_anim::chat(&app2, &work_dir, &request, &mode, &channel)
    })
    .await
    .map_err(|e| format!("零生图动画 Claude 协作异常：{}；请重试。", e))?
}

/// 零生图动画：保存自检结果到 work.json。
#[tauri::command]
pub async fn zero_anim_save_check(work_dir: String, check: serde_json::Value) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::zero_anim::default_work_root());
        crate::zero_anim::save_check_in(&root, &work_dir, &check)
    })
    .await
    .map_err(|e| format!("保存自检结果异常：{}；请重试。", e))?
}

/// 零生图动画：写入一批逐帧 JPEG（base64）到临时目录。
#[tauri::command]
pub async fn zero_anim_write_frames(job_id: String, start: usize, frames: Vec<String>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::zero_anim::write_frames_in(&job_id, start, &frames))
        .await
        .map_err(|e| format!("写入动画帧异常：{}；请重试。", e))?
}

/// 零生图动画：ffmpeg 编码 MP4 + ffprobe 校验 + 记录导出。
#[tauri::command]
pub async fn zero_anim_encode_video(
    work_dir: String,
    job_id: String,
    fps: u32,
    frame_count: usize,
    width: u32,
    height: u32,
    duration: f64,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::zero_anim::default_work_root());
        crate::zero_anim::encode_video_in(&root, &work_dir, &job_id, fps, frame_count, width, height, duration)
    })
    .await
    .map_err(|e| format!("导出 MP4 异常：{}；请重试。", e))?
}

// ---------- 工具库 · 懒人电子衣柜（衣物照片自动拆解 + 超现实拼贴立体模特即时试衣） ----------

/// 电子衣柜：状态（单品 / 拆解缩略图 / 偏好档案 / 搭配反馈 / 本机视觉拆解是否可用）。
#[tauri::command]
pub async fn wardrobe_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        let cfg = crate::config::load(&app);
        let mut st = crate::wardrobe::state_in(&root)?;
        if let Some(obj) = st.as_object_mut() {
            obj.insert("vision".into(), crate::wardrobe::vision_status(Some(&cfg)));
            obj.insert("imageGen".into(), crate::wardrobe::image_gen_status(Some(&cfg)));
        }
        Ok(st)
    })
    .await
    .map_err(|e| format!("读取电子衣柜状态异常：{}；请重试。", e))?
}

/// 电子衣柜：导入一张照片 → 自动拆出多件单品（本机网关视觉模型；不可用时本地裁切兜底）→ 抠图 → 分类归档。
#[tauri::command]
pub async fn wardrobe_import_photo(app: tauri::AppHandle, path: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        let cfg = crate::config::load(&app);
        crate::wardrobe::import_photo_in(&root, Some(&cfg), &path)
    })
    .await
    .map_err(|e| format!("拆解衣物图片异常：{}；请重试。", e))?
}

/// 电子衣柜：读取单件单品透明 PNG（data URL，供超现实拼贴模特本地拼贴试衣；不调用生图）。
#[tauri::command]
pub async fn wardrobe_item_png(id: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::item_png_in(&root, &id)
    })
    .await
    .map_err(|e| format!("读取单品图片异常：{}；请重试。", e))?
}

/// 电子衣柜：读取单件单品缩略图（data URL；系统默认衣物读内置缩略图，用户衣物读 thumbs/）。
#[tauri::command]
pub async fn wardrobe_item_thumb(id: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::item_thumb_json(&root, &id)
    })
    .await
    .map_err(|e| format!("读取单品缩略图异常：{}；请重试。", e))?
}

/// 电子衣柜：调整单品主色（只改主色色值：系统默认衣物写本机覆盖，用户衣物写回单品；不改图片）。
#[tauri::command]
pub async fn wardrobe_set_item_color(id: String, color_hex: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::set_item_color_in(&root, &id, &color_hex)
    })
    .await
    .map_err(|e| format!("调整主色异常：{}；请重试。", e))?
}

/// 电子衣柜：改单品分类 / 名称 / 颜色 / 收藏。
#[tauri::command]
pub async fn wardrobe_update_item(id: String, patch: serde_json::Value) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::update_item_in(&root, &id, &patch)
    })
    .await
    .map_err(|e| format!("更新单品异常：{}；请重试。", e))?
}

/// 电子衣柜：移出衣柜（只把本工具生成的单品文件移到衣柜 trash/，不删除用户原图）。
#[tauri::command]
pub async fn wardrobe_remove_item(id: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::remove_item_in(&root, &id)
    })
    .await
    .map_err(|e| format!("移出衣柜异常：{}；请重试。", e))?
}

/// 电子衣柜：保存偏好档案（「它认识你了」：城市 / 身材特点 / 不穿颜色 / 喜欢风格）。
#[tauri::command]
pub async fn wardrobe_save_profile(profile: serde_json::Value) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::save_profile_in(&root, &profile)
    })
    .await
    .map_err(|e| format!("保存衣柜偏好异常：{}；请重试。", e))?
}

/// 电子衣柜：记录搭配反馈（like 喜欢 / dislike 不太喜欢 / worn 今天穿了），供自动搭配参考。
#[tauri::command]
pub async fn wardrobe_record_outfit(outfit: serde_json::Value, kind: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::record_outfit_in(&root, &outfit, &kind)
    })
    .await
    .map_err(|e| format!("记录搭配反馈异常：{}；请重试。", e))?
}

/// 电子衣柜：生成新模特（可带形象特征描述；豆包 / 混元文生图，正面站姿、浅灰影棚背景）→ 加入模特库并设为当前模特。
#[tauri::command]
pub async fn wardrobe_model_generate(
    app: tauri::AppHandle,
    variant: Option<String>,
    description: Option<String>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        let cfg = crate::config::load(&app);
        crate::wardrobe::model_generate_in(
            &root,
            Some(&cfg),
            variant.as_deref().unwrap_or("female"),
            description.as_deref().unwrap_or(""),
        )
    })
    .await
    .map_err(|e| format!("生成专属模特异常：{}；请重试。", e))?
}

/// 电子衣柜：上传用户自己的照片当模特（本地图片路径）→ 存进模特库并设为当前模特（不动原图）。
#[tauri::command]
pub async fn wardrobe_model_upload(path: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::model_upload_in(&root, &path)
    })
    .await
    .map_err(|e| format!("上传模特照片异常：{}；请重试。", e))?
}

/// 电子衣柜：切换当前使用的模特（从模特库里选一个）。
#[tauri::command]
pub async fn wardrobe_model_select(id: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::model_select_in(&root, &id)
    })
    .await
    .map_err(|e| format!("切换模特异常：{}；请重试。", e))?
}

/// 电子衣柜：从模特库删除一个模特（模特图移到衣柜 trash/model/ 保留，关联试穿缓存失效）。
#[tauri::command]
pub async fn wardrobe_model_remove(id: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::model_remove_in(&root, &id)
    })
    .await
    .map_err(|e| format!("删除模特异常：{}；请重试。", e))?
}

/// 电子衣柜：读取指定（默认当前）模特的全身照（data URL，画布 / 模特库缩略图显示用）。
#[tauri::command]
pub async fn wardrobe_model_png(model_id: Option<String>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::model_png_in(&root, model_id.as_deref())
    })
    .await
    .map_err(|e| format!("读取模特照片异常：{}；请重试。", e))?
}

/// 电子衣柜：「我的喜欢」——喜欢当前这套 AI 试穿成片（复制到 favorites/ 持久保存）。
#[tauri::command]
pub async fn wardrobe_favorite_add(key: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::favorite_add_in(&root, &key)
    })
    .await
    .map_err(|e| format!("收藏试穿成片异常：{}；请重试。", e))?
}

/// 电子衣柜：「我的喜欢」——置顶 / 取消置顶。
#[tauri::command]
pub async fn wardrobe_favorite_pin(key: String, pinned: bool) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::favorite_pin_in(&root, &key, pinned)
    })
    .await
    .map_err(|e| format!("调整置顶异常：{}；请重试。", e))?
}

/// 电子衣柜：「我的喜欢」——取消收藏（收藏图移到衣柜 trash/favorites/ 保留）。
#[tauri::command]
pub async fn wardrobe_favorite_remove(key: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::wardrobe::favorite_remove_in(&root, &key)
    })
    .await
    .map_err(|e| format!("取消收藏异常：{}；请重试。", e))?
}

/// 电子衣柜：AI 试穿（模特 + 所选单品多图参考 → 图生图），同组合命中缓存秒出；`force` 强制重新生成。
#[tauri::command]
pub async fn wardrobe_tryon(app: tauri::AppHandle, item_ids: Vec<String>, force: Option<bool>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        let cfg = crate::config::load(&app);
        crate::wardrobe::tryon_in(&root, Some(&cfg), &item_ids, force.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("AI 试穿异常：{}；请重试。", e))?
}

/// 电子衣柜 · 古风套装：读一张套装素材（封面 / 配套件）为 data URL（前端懒加载封面 / 配套件缩略图）。
#[tauri::command]
pub async fn wardrobe_hanfu_asset(path: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::wardrobe_hanfu::asset_json(&path))
        .await
        .map_err(|e| format!("读取古风套装素材异常：{}；请重试。", e))?
}

/// 电子衣柜 · 古风套装：整套 AI 试穿（模特 + 套装封面 + 朝代共用配套件 → 图生图），同套装命中缓存秒出；`force` 强制重新生成。
#[tauri::command]
pub async fn wardrobe_hanfu_tryon(app: tauri::AppHandle, set_id: String, force: Option<bool>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        let cfg = crate::config::load(&app);
        crate::wardrobe::hanfu_tryon_in(&root, Some(&cfg), &set_id, force.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("古风套装 AI 试穿异常：{}；请重试。", e))?
}

// ---------- 工具库 · 懒人化妆（系统默认化妆品目录 + 一键换色 + AI 妆造 + 归档为衣柜模特） ----------

/// 懒人化妆：状态（系统默认化妆品 / 选中 / 当前妆造 / 衣柜当前模特 / 是否可用生图通道）。
#[tauri::command]
pub async fn makeup_state(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        let cfg = crate::config::load(&app);
        let mut st = crate::makeup::state_in(&root)?;
        if let Some(o) = st.as_object_mut() {
            o.insert("imageGen".into(), crate::wardrobe::image_gen_status(Some(&cfg)));
        }
        Ok(st)
    })
    .await
    .map_err(|e| format!("读取懒人化妆状态异常：{}；请重试。", e))?
}

/// 懒人化妆：一键换色（某件化妆品的颜色，本机 makeup.json 覆盖）。
#[tauri::command]
pub async fn makeup_set_color(id: String, color_hex: String) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::makeup::set_color_in(&root, &id, &color_hex)
    })
    .await
    .map_err(|e| format!("调整化妆品颜色异常：{}；请重试。", e))?
}

/// 懒人化妆：选择 / 取消选择本次要用的化妆品（传完整 ids）。
#[tauri::command]
pub async fn makeup_set_selected(ids: Vec<String>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::makeup::set_selected_in(&root, &ids)
    })
    .await
    .map_err(|e| format!("保存化妆品选择异常：{}；请重试。", e))?
}

/// 懒人化妆：生成妆造（衣柜当前模特全身照 + 所选化妆品 / 颜色 → 图生图，只改妆容）。
#[tauri::command]
pub async fn makeup_generate(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        let cfg = crate::config::load(&app);
        crate::makeup::generate_in(&root, Some(&cfg))
    })
    .await
    .map_err(|e| format!("生成妆造异常：{}；请重试。", e))?
}

/// 懒人化妆：读取当前 / 指定妆造全身照（data URL，桌面显示用）。
#[tauri::command]
pub async fn makeup_look_png(look_id: Option<String>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::makeup::look_png_in(&root, look_id.as_deref())
    })
    .await
    .map_err(|e| format!("读取妆造成片异常：{}；请重试。", e))?
}

/// 懒人化妆：把当前 / 指定妆造归档为衣柜模特（进入懒人电子衣柜「我的模特」）。
#[tauri::command]
pub async fn makeup_archive(look_id: Option<String>) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::makeup::archive_in(&root, look_id.as_deref())
    })
    .await
    .map_err(|e| format!("归档为衣柜模特异常：{}；请重试。", e))?
}

/// 懒人化妆：保存画笔笔画（跨桌面 / 手机共享，按底图 baseKey 绑定）。
#[tauri::command]
pub async fn makeup_set_painting(base_key: String, strokes: serde_json::Value) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::makeup::set_painting_in(&root, &base_key, &strokes)
    })
    .await
    .map_err(|e| format!("保存画笔笔画异常：{}；请重试。", e))?
}

/// 懒人化妆：保存画布手绘妆造（底图 + 笔画合成 PNG；archive=true 同时归档为衣柜模特）。
#[tauri::command]
pub async fn makeup_save_painting(
    data_url: String,
    title: Option<String>,
    item_ids: Option<Vec<String>>,
    archive: Option<bool>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(crate::wardrobe::default_work_root());
        crate::makeup::save_painting_in(&root, &data_url, title.as_deref(), item_ids.as_deref(), archive.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("保存手绘妆造异常：{}；请重试。", e))?
}

/// 电子衣柜 · 手机 H5 访问：启动（同一 Wi-Fi 下用手机浏览器打开，AI 仍在电脑上跑）。
#[tauri::command]
pub async fn wardrobe_h5_start(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || crate::wardrobe_h5::start_for_app(&app))
        .await
        .map_err(|e| format!("开启手机 H5 访问异常：{}；请重试。", e))?
}

/// 电子衣柜 · 手机 H5 访问：当前状态（地址 / 是否运行中）。
#[tauri::command]
pub async fn wardrobe_h5_status() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::wardrobe_h5::status_now)
        .await
        .map_err(|e| format!("读取手机 H5 状态异常：{}；请重试。", e))
}

/// 电子衣柜 · 手机 H5 访问：关闭服务（同时停止外网访问 / 内网穿透）。
#[tauri::command]
pub async fn wardrobe_h5_stop() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::wardrobe_h5::stop_now)
        .await
        .map_err(|e| format!("关闭手机 H5 访问异常：{}；请重试。", e))
}

/// 电子衣柜 · 外网访问（内网穿透）：当前状态（配置 / 是否运行 / 公网地址；不回令牌原文）。
#[tauri::command]
pub async fn wardrobe_tunnel_status(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = crate::config::load(&app);
        let settings = crate::wardrobe_tunnel::TunnelSettings::from_config(Some(&cfg));
        crate::wardrobe_tunnel::status_now(&settings)
    })
    .await
    .map_err(|e| format!("读取外网访问状态异常：{}；请重试。", e))
}

/// 电子衣柜 · 外网访问（内网穿透）：保存配置（服务 / 令牌 / 命令 / 公网地址；改配置会先停掉正在运行的穿透）。
#[tauri::command]
pub async fn wardrobe_tunnel_set_config(
    app: tauri::AppHandle,
    provider: String,
    token: Option<String>,
    command: Option<String>,
    public_url: Option<String>,
    clear_token: Option<bool>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::wardrobe_tunnel::save_settings(
            &app,
            &provider,
            token.as_deref(),
            command.as_deref(),
            public_url.as_deref(),
            clear_token.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| format!("保存外网访问设置异常：{}；请重试。", e))?
}

/// 电子衣柜 · 外网访问（内网穿透）：在 Forge 内开启穿透进程并返回公网手机地址。
#[tauri::command]
pub async fn wardrobe_tunnel_start(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = crate::config::load(&app);
        let settings = crate::wardrobe_tunnel::TunnelSettings::from_config(Some(&cfg));
        crate::wardrobe_tunnel::start_now(&settings)
    })
    .await
    .map_err(|e| format!("开启外网访问异常：{}；请重试。", e))?
}

/// 电子衣柜 · 外网访问（内网穿透）：关闭穿透进程。
#[tauri::command]
pub async fn wardrobe_tunnel_stop() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(crate::wardrobe_tunnel::stop_now)
        .await
        .map_err(|e| format!("关闭外网访问异常：{}；请重试。", e))
}

// ---------- WorkBuddy 管理面板（本机 wb2api 网关：进程可视化 / 账号 / 自动成长计划） ----------
// 只读本机面板目录 + 只访问 127.0.0.1:<port>；api_key 只在 Rust 侧从本机 config.json 读取，
// 不下发前端、不写日志、不进返回值。任何账号信息只在本机界面展示，不上传。

fn workbuddy_panel_dir_for(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    let cfg = crate::config::load(app);
    crate::workbuddy_panel::find_panel_dir(cfg.workbuddy_panel_dir.as_deref())
}

fn workbuddy_panel_config_for(app: &tauri::AppHandle) -> Result<crate::workbuddy_panel::PanelConfig, String> {
    let dir = workbuddy_panel_dir_for(app).ok_or_else(|| {
        "没有找到 workbuddy2api-panel 目录：默认自动查找 ~/WorkBuddy/*/workbuddy2api-panel；如需指定目录，可在本机 forge-config.json 里设置 workbuddyPanelDir。".to_string()
    })?;
    crate::workbuddy_panel::read_panel_config(&dir)
}

/// WorkBuddy 管理面板：完整状态快照（进程可视化 / 账号池 / 排程 / 任务队列 / 运行日志）。
#[tauri::command]
pub async fn workbuddy_panel_status(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = workbuddy_panel_dir_for(&app);
        crate::workbuddy_panel::status_for_dir(dir.as_deref(), None)
    })
    .await
    .map_err(|e| format!("读取 WorkBuddy 管理面板状态异常：{}；请重试。", e))
}

/// WorkBuddy 管理面板：侧栏徽标用的轻量状态（只看 /healthz，不读账号信息）。
#[tauri::command]
pub async fn workbuddy_panel_badge(app: tauri::AppHandle) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = workbuddy_panel_dir_for(&app);
        crate::workbuddy_panel::badge_for_dir(dir.as_deref())
    })
    .await
    .map_err(|e| format!("读取 WorkBuddy 面板徽标异常：{}；请重试。", e))
}

/// WorkBuddy 管理面板 · 添加账号（OAuth 设备授权）：发起登录并返回授权链接与 state。
#[tauri::command]
pub async fn workbuddy_panel_login_start(
    app: tauri::AppHandle,
    site: Option<String>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = workbuddy_panel_config_for(&app)?;
        crate::workbuddy_panel::login_start(&cfg, site.as_deref().unwrap_or("cn"))
    })
    .await
    .map_err(|e| format!("发起 WorkBuddy 账号授权异常：{}；请重试。", e))?
}

/// WorkBuddy 管理面板 · 添加账号（OAuth 设备授权）：轮询登录结果。
#[tauri::command]
pub async fn workbuddy_panel_login_poll(
    app: tauri::AppHandle,
    state: String,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = workbuddy_panel_config_for(&app)?;
        crate::workbuddy_panel::login_poll(&cfg, &state)
    })
    .await
    .map_err(|e| format!("查询 WorkBuddy 账号授权结果异常：{}；请重试。", e))?
}

/// WorkBuddy 管理面板 · 添加账号（API Key 账号）：key 只用一次、不回显、不记录。
#[tauri::command]
pub async fn workbuddy_panel_add_apikey(
    app: tauri::AppHandle,
    access_token: String,
    nickname: Option<String>,
    uid: Option<String>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = workbuddy_panel_config_for(&app)?;
        crate::workbuddy_panel::add_apikey(&cfg, &access_token, nickname.as_deref(), uid.as_deref())
    })
    .await
    .map_err(|e| format!("添加 WorkBuddy API Key 账号异常：{}；请重试。", e))?
}

/// WorkBuddy 管理面板 · 单账号操作：checkin 签到 / pause 暂停选号 / resume 恢复选号 / balance 刷新余额。
#[tauri::command]
pub async fn workbuddy_panel_account_action(
    app: tauri::AppHandle,
    uid: String,
    action: String,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = workbuddy_panel_config_for(&app)?;
        crate::workbuddy_panel::account_action(&cfg, &uid, &action)
    })
    .await
    .map_err(|e| format!("WorkBuddy 账号操作异常：{}；请重试。", e))?
}

/// WorkBuddy 管理面板 · 移除账号（必须 confirmed=true，界面二次确认后才提交；删除 auths/ 凭证）。
#[tauri::command]
pub async fn workbuddy_panel_account_remove(
    app: tauri::AppHandle,
    uid: String,
    confirmed: Option<bool>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = workbuddy_panel_config_for(&app)?;
        crate::workbuddy_panel::account_remove(&cfg, &uid, confirmed.unwrap_or(false))
    })
    .await
    .map_err(|e| format!("移除 WorkBuddy 账号异常：{}；请重试。", e))?
}

/// WorkBuddy 管理面板 · 自动成长计划排程：保存开关 / 时段 / 并发（patch 只含改动的字段）。
#[tauri::command]
pub async fn workbuddy_panel_set_schedule(
    app: tauri::AppHandle,
    patch: serde_json::Value,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = workbuddy_panel_config_for(&app)?;
        crate::workbuddy_panel::set_schedule(&cfg, &patch)
    })
    .await
    .map_err(|e| format!("保存 WorkBuddy 自动成长计划异常：{}；请重试。", e))?
}

/// WorkBuddy 管理面板 · 立即执行一次任务：checkin / travel / activity / keepalive / growth_scan / growth_run。
#[tauri::command]
pub async fn workbuddy_panel_run_task(
    app: tauri::AppHandle,
    kind: String,
    concurrency: Option<u64>,
) -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = workbuddy_panel_config_for(&app)?;
        crate::workbuddy_panel::run_task(&cfg, &kind, concurrency)
    })
    .await
    .map_err(|e| format!("执行 WorkBuddy 面板任务异常：{}；请重试。", e))?
}

