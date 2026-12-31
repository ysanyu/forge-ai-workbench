//! 项目骨架生成。
//!
//! 从 v-next 起项目不再集中放在「产物总目录」，而是每个项目自选一个位置
//! （`GenerateOptions.dir` 是父目录，项目落在 `dir/<项目名>`）。
//!
//! 项目类型 `kind` 决定骨架形态：
//! - `pc`         桌面 Web（React / Vue + 桌面 UI 库）
//! - `mobile`     移动端 H5（React / Vue + 移动 UI 库，视口锁定、默认手机尺寸画布）
//! - `miniprogram` 微信原生小程序（WXML/WXSS，无构建依赖）
//! - `uniapp`     uni-app 工程（HBuilderX 可直接打开）
//! - `minigame`   小游戏（Phaser / PixiJS / Three.js / 原生 Canvas / Godot / LayaAir，全流程 AI 可改；
//!                 Cocos Creator / Unity / Talos Engine 预留为置灰待开发）
//!
//! 后端不等同于「可选装饰」：一旦选择后端，数据库默认就是 MySQL（`database` 字段留空即默认）。

use serde::Serialize;
use std::fs;
use std::path::Path;

pub const KIND_PC: &str = "pc";
pub const KIND_MOBILE: &str = "mobile";
pub const KIND_MINIPROGRAM: &str = "miniprogram";
pub const KIND_UNIAPP: &str = "uniapp";
pub const KIND_MINIGAME: &str = "minigame";

/// 小游戏已支持引擎：纯代码 / 命令行可运行，不依赖可视化编辑器。
pub const GAME_ENGINES: [&str; 6] = ["phaser", "pixi", "three", "canvas", "godot", "laya"];
/// 已列入选项但尚未开发的引擎：前端置灰，选中提示「待开发」，后端拒绝生成。
pub const PENDING_GAME_ENGINES: [&str; 3] = ["cocos", "unity", "talos"];
/// 小游戏可选方向：横屏 16:9 / 竖屏 9:16

pub const DB_MYSQL: &str = "mysql";

fn d_str() -> String {
    String::new()
}

fn d_kind() -> String {
    KIND_PC.into()
}

#[derive(serde::Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct GenerateOptions {
    pub name: String,
    /// 父目录（项目会创建在 dir/<项目名>）。为空时报错，不再有全局默认。
    #[serde(default = "d_str")]
    pub dir: String,
    /// pc | mobile | miniprogram | uniapp | minigame
    #[serde(default = "d_kind")]
    pub kind: String,
    /// react | vue | wechat-native | uni-app | phaser | pixi | three | canvas
    #[serde(default = "d_str")]
    pub frontend: String,
    /// node-express | python-fastapi | java-spring | none
    #[serde(default = "d_str")]
    pub backend: String,
    /// tailwind | antd | element-plus | vant | nutui | antd-mobile | native | none
    #[serde(default = "d_str")]
    pub ui: String,
    /// 数据库；后端不为 none 时留空即默认 mysql
    #[serde(default = "d_str")]
    pub database: String,
    #[serde(default = "d_str")]
    pub description: String,
    /// 小游戏方向：landscape（横屏 16:9）| portrait（竖屏 9:16）
    #[serde(default = "d_str")]
    pub orientation: String,
    /// 小游戏发布平台（可多选）：web | wechat | douyin | alipay | kuaishou | other:<名称>；
    /// 留空默认 web（老客户端 / 老项目兼容）
    #[serde(default)]
    pub platforms: Vec<String>,
    /// 一句话原型描述（新流程：用户只说一句，页面由 Claude 拆）
    #[serde(default = "d_str")]
    pub brief: String,
    /// 上传的原型骨架文档（md / txt / Word 等已提取文本；归档到 `.forge/brief-docs/` 供提炼与后续引用）
    #[serde(default)]
    pub brief_docs: Vec<crate::brief_docs::BriefDocInput>,
    /// Claude 规划出的原型架构。前端先调 `plan_architecture` 拿到再传回来，
    /// 没传时 generate 会自己按 brief 规划（不依赖前端）。
    #[serde(default)]
    pub arch: Option<crate::architect::ArchPlan>,
    /// 原型页面名称列表（老调用保留；有 arch 时以 arch 为准）
    #[serde(default)]
    pub pages: Vec<String>,
    /// 选填：绑定的 TAPD 工作区（缺陷面板直接显示该项目缺陷）
    #[serde(default)]
    pub tapd_workspace_id: String,
    #[serde(default)]
    pub tapd_workspace_name: String,
}

#[derive(Serialize, serde::Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMeta {
    #[serde(default)]
    pub name: String,
    /// pc | mobile | miniprogram | uniapp | minigame（老项目没有这个字段，读出来是空串）
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub frontend: String,
    #[serde(default)]
    pub ui: String,
    #[serde(default)]
    pub backend: String,
    /// 后端选的是「无」时为空
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub description: String,
    /// 小游戏方向：landscape（横屏 16:9）| portrait（竖屏 9:16）；非小游戏为空
    #[serde(default)]
    pub orientation: String,
    /// 小游戏发布平台（可多选）：web | wechat | douyin | alipay | kuaishou | other:<名称>；
    /// 老项目为空，读取时按 web 处理（`game_platform::resolve_platforms`）
    #[serde(default)]
    pub platforms: Vec<String>,
    /// 小游戏多端同时编译策略（创建 / 规划时确定；单平台为构建说明）
    #[serde(default)]
    pub platform_strategy: String,
    /// 上传并归档到 `.forge/brief-docs/` 的原型骨架文档文件名（所有项目类型均可用）
    #[serde(default)]
    pub brief_docs: Vec<String>,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub created_at: String,
    /// 项目根目录绝对路径（现在也是项目的唯一标识）
    #[serde(default)]
    pub path: String,
    /// 本项目绑定的 TAPD 工作区（缺陷面板用）。空 = 未绑定，回落到全局配置里的绑定。
    #[serde(default)]
    pub tapd_workspace_id: String,
    #[serde(default)]
    pub tapd_workspace_name: String,
    /// 是否置顶：列表里排在最前 + 显示星标。跟着项目走，换机器也还在。
    #[serde(default)]
    pub pinned: bool,
    /// 置顶时间（ISO）。多个置顶项目之间按它倒序，后置顶的排更前。
    #[serde(default)]
    pub pinned_at: String,
    /// 上次原型解析耗时（毫秒）。**不落盘**，只由 `list_projects` 现读现填，
    /// 用来在左侧列表里显示「原型 38s」。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub proto_duration_ms: u64,
    /// 上次 UI 设计稿分析耗时（毫秒），同上。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ui_duration_ms: u64,
    /// 导入后结构核对的提醒（不落盘，只随本次导入响应返回给界面）
    #[serde(default, skip_serializing)]
    pub import_warnings: Vec<String>,
    /// 导入前自动创建的本地快照编号（不落盘，界面用它提示可一键回滚）
    #[serde(default, skip_serializing)]
    pub import_snapshot_id: String,
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// 未知类型一律当 pc，避免前端传了脏值就生成不出东西
pub fn normalize_kind(kind: &str) -> &'static str {
    match kind.trim() {
        KIND_MOBILE => KIND_MOBILE,
        KIND_MINIPROGRAM => KIND_MINIPROGRAM,
        KIND_UNIAPP => KIND_UNIAPP,
        KIND_MINIGAME => KIND_MINIGAME,
        _ => KIND_PC,
    }
}

/// 小游戏引擎归一化：未知值回落到最稳妥的 Phaser 3。
pub fn normalize_game_engine(engine: &str) -> &'static str {
    let engine = engine.trim();
    GAME_ENGINES.iter().copied().find(|e| *e == engine).unwrap_or("phaser")
}

/// 是否属于置灰待开发的引擎（Cocos Creator / Unity）。
pub fn is_pending_game_engine(engine: &str) -> bool {
    let engine = engine.trim();
    PENDING_GAME_ENGINES.iter().any(|e| *e == engine)
}

pub fn game_engine_label(engine: &str) -> &'static str {
    match engine.trim() {
        "pixi" => "PixiJS（2D 高性能渲染）",
        "three" => "Three.js（3D）",
        "canvas" => "原生 Canvas（零运行时依赖）",
        "godot" => "Godot 4（GDScript + 纯文本场景）",
        "laya" => "LayaAir 3（TypeScript + CLI）",
        "talos" => "Talos Engine（待开发）",
        "cocos" => "Cocos Creator（待开发）",
        "unity" => "Unity（待开发）",
        _ => "Phaser 3（2D 完整游戏框架）",
    }
}

/// 方向归一化：只认 portrait，其余一律 landscape。
pub fn normalize_orientation(orientation: &str) -> &'static str {
    if orientation.trim().eq_ignore_ascii_case("portrait") || orientation.trim() == "竖屏" {
        "portrait"
    } else {
        "landscape"
    }
}

pub fn orientation_label(orientation: &str) -> &'static str {
    if normalize_orientation(orientation) == "portrait" {
        "竖屏 9:16"
    } else {
        "横屏 16:9"
    }
}

/// 小游戏逻辑画布尺寸：横屏 960×540，竖屏 540×960。
pub fn orientation_size(orientation: &str) -> (f64, f64) {
    if normalize_orientation(orientation) == "portrait" {
        (540.0, 960.0)
    } else {
        (960.0, 540.0)
    }
}

pub fn kind_label(kind: &str) -> &'static str {
    match normalize_kind(kind) {
        KIND_MOBILE => "移动端",
        KIND_MINIPROGRAM => "小程序",
        KIND_UNIAPP => "uni-app",
        KIND_MINIGAME => "小游戏",
        _ => "PC",
    }
}

fn kind_form_desc(kind: &str) -> &'static str {
    match normalize_kind(kind) {
        KIND_MOBILE => "移动端 H5（手机竖屏视口锁定，移动端 UI 组件库）",
        KIND_MINIPROGRAM => "微信原生小程序（WXML/WXSS，750rpx 标准视图 + 状态栏胶囊，miniprogram/ 目录）",
        KIND_UNIAPP => "uni-app 工程（Vue 3 + rpx 750rpx 标准视图，uniapp/ 目录）",
        KIND_MINIGAME => "小游戏（所选游戏引擎的独立工程，按所选横/竖屏方向）",
        _ => "PC 桌面 Web（宽屏 1280×800，桌面 UI 组件库）",
    }
}

/// 给所有 Claude 提示词注入的「项目类型硬门禁」。
/// 用户在下拉/分段选择里选定的类型是最高优先级，优先于一句话描述里的任何字眼。
pub fn kind_gate_rule(kind: &str) -> String {
    let k = normalize_kind(kind);
    let label = kind_label(k);
    format!(
        "\n\n【项目类型硬门禁｜最高优先级】\n用户已明确选择项目类型为「{}」（{}）。这是不可更改的硬门禁，优先级高于用户描述中的任何字眼：即使描述里写的是别的形态（例如选了 PC 却写“小程序”、选了小程序却写“小游戏”），也必须严格按已选类型「{}」的标准实现，禁止生成另一种类型的骨架、目录、技术栈、画布/视口或交互形态。描述与类型冲突时，一律以所选类型为准。\n",
        label,
        kind_form_desc(k),
        label
    )
}

/// 带引擎与方向的硬门禁说明（用于小游戏对话、UI 设计等需要把选型钉死的场景）。
pub fn kind_gate_rule_full(kind: &str, frontend: &str, orientation: &str) -> String {
    let k = normalize_kind(kind);
    let mut out = kind_gate_rule(k);
    if k == KIND_MINIGAME {
        let engine = normalize_game_engine(frontend);
        let (w, h) = orientation_size(orientation);
        out.push_str(&format!(
            "小游戏选型同样锁定：引擎 {}（{}），方向 {}（{:.0}×{:.0}）；禁止改用其它引擎或切换横竖屏。\n小游戏必须是完整可玩循环：开始界面 → 核心玩法（操作 + 分数 / 血量 / 计时反馈）→ 胜负结算 → 可重新开始；禁止只做静态界面、只能移动的占位圆点或没有胜负与重开的半成品。\n",
            normalize_game_engine_label(engine),
            game_engine_label(engine),
            orientation_label(orientation),
            w,
            h
        ));
    }
    out
}

/// 按项目类型给出的质量自检清单（注入对话 / 原型 / 验收修复提示词）。
/// 小游戏走玩法设计卡，不重复注入。
pub fn quality_checklist(kind: &str, _frontend: &str, backend: &str) -> String {
    let k = normalize_kind(kind);
    if k == KIND_MINIGAME {
        return String::new();
    }
    let mut out = String::from("\n\n---\n【项目类型质量清单｜每次产出后逐条自检】\n");
    match k {
        KIND_PC => out.push_str(
            "PC 端质量清单：\n- 布局：优先宽屏（1280px+）组织导航 / 侧栏 / 主内容区，窄窗口不横向溢出；\n- 状态完整：列表、表格、表单、详情都要有加载中 / 空状态 / 错误状态与重试入口；\n- 表单与数据：字段校验、提交中禁用、失败提示明确；长文本截断或换行，危险操作二次确认；\n- 交互反馈：按钮 hover / active / disabled 可辨，表格与卡片有清晰选中态；\n- 工程卫生：不整页绝对定位堆坐标，复用项目已选 UI 组件库，不写占位符与假数据接口。\n",
        ),
        KIND_MOBILE => out.push_str(
            "移动端 H5 质量清单：\n- 画幅：保持 375~430px 手机画幅并居中展示；`index.html` 的 viewport 必须包含 `width=device-width, initial-scale=1`；\n- 触控：可点击目标不小于 44px；关键操作不依赖 hover；底部固定栏加 `env(safe-area-inset-bottom)` 安全区；\n- 布局：页面不出现横向滚动；弹层可关闭且背景锁定滚动；长列表 / 键盘弹起不遮挡提交按钮；\n- 表单：输入类型（`type` / `inputmode`）正确，必填与错误提示就近显示；\n- 状态完整：主流程有加载中 / 空状态 / 错误状态与重试、提交中禁用反馈。\n",
        ),
        KIND_MINIPROGRAM => out.push_str(
            "微信小程序质量清单：\n- 页面登记：所有页面必须在 `miniprogram/app.json` 的 `pages` 中，且 `pages/<路径>.js` / `.wxml` / `.json` / `.wxss` 文件齐全；`tabBar.list` 的 pagePath 必须在 pages 中；\n- 组件与 API：WXML 只能用 `view` / `text` / `image` / `button` / `scroll-view` 等小程序组件，禁止 `div` / `span` / `img` 等 HTML 标签；JS 禁止 `document` / `window` / `localStorage`，存储用 `wx.setStorageSync`，请求用 `wx.request` 且使用 https 合法域名；\n- 尺寸与安全区：统一使用 rpx（750rpx 标准视图）；顶部预留状态栏 + 导航栏并避开右上角胶囊；底部固定栏留安全区；\n- 数据与状态：`setData` 仅传可序列化数据；页面有加载中 / 空状态 / 错误提示；不引用不存在的 npm 包或本地绝对路径；\n- 安全：不把 appid / 密钥 / 令牌写进前端代码，接口域名集中配置。\n",
        ),
        KIND_UNIAPP => out.push_str(
            "uni-app 质量清单：\n- 页面登记：新增页面必须同步登记到 `uniapp/pages.json`，页面文件 `pages/<路径>.vue` 存在；`tabBar.list` 的 pagePath 必须在 pages 中；\n- 跨端 API：优先使用 `uni.*`（`uni.request` / `uni.navigateTo` / `uni.setStorageSync` / `uni.showToast`），避免直接在跨端页面使用 `window` / `document`（必须时用 `#ifdef H5` 条件编译）；\n- 尺寸与安全区：统一使用 rpx（750rpx 标准视图）；顶部预留状态栏 + 胶囊安全区，底部固定栏留安全区；\n- 工程结构：不破坏 `manifest.json` / `App.vue` / `main.js`；静态资源放 `static/` 并用绝对路径引用；\n- 状态与安全：页面有加载中 / 空 / 错误状态；接口地址集中配置，不写死密钥或令牌。\n",
        ),
        _ => {}
    }
    match backend.trim() {
        "node-express" | "node" => out.push_str(
            "后端（Node / Express）质量清单：\n- 路由参数校验、try/catch 或错误中间件兜底，异步错误不能吞掉；\n- 数据库查询使用参数占位（`?` / `$1`），禁止字符串拼接 SQL；\n- 配置从环境变量读取，`.env` 不进仓库；保留 `/api/health` 健康检查；生产环境收敛 CORS 来源。\n",
        ),
        "python-fastapi" => out.push_str(
            "后端（FastAPI）质量清单：\n- 请求体 / 查询参数用 Pydantic 模型校验，异常返回统一 JSON 且不泄露堆栈；\n- 数据库访问使用 SQLAlchemy 参数化查询；新增依赖写入 `requirements.txt`；\n- 配置从环境变量读取，不在代码里写死数据库密码或令牌；保留 `/api/health`。\n",
        ),
        "java-spring" => out.push_str(
            "后端（Spring Boot）质量清单：\n- Controller 只做参数校验与编排，业务逻辑放 Service，数据访问放 Repository；\n- 请求参数使用 `@Valid` / DTO 校验，统一异常处理返回 JSON 错误体；\n- 配置走 `application.yml` + 环境变量，不把密码写进仓库；保留 `/api/health`。\n",
        ),
        "php" => out.push_str(
            "后端（PHP）质量清单：\n- 所有 SQL 使用 PDO 预处理语句，禁止拼接 SQL；\n- 输入字段校验、错误返回统一 JSON 与正确 HTTP 状态码；\n- 配置从环境变量读取，不写死令牌 / 密码；保留 `/api/health`。\n",
        ),
        _ if !backend.trim().is_empty() && backend.trim() != "none" => out.push_str(
            "后端质量清单：接口有参数校验与统一错误处理，数据库访问参数化，敏感配置走环境变量，保留健康检查接口。\n",
        ),
        _ => {}
    }
    out.push_str("交付前自检：不要留占位符 / 空函数 / 只有标题的空壳；改动完成后说明改了哪些文件以及如何验证。\n");
    out
}

fn normalize_game_engine_label(engine: &str) -> &'static str {
    match normalize_game_engine(engine) {
        "pixi" => "PixiJS",
        "three" => "Three.js",
        "canvas" => "原生 Canvas",
        "godot" => "Godot 4",
        "laya" => "LayaAir 3",
        "talos" => "Talos Engine",
        _ => "Phaser 3",
    }
}

/// 类型决定了前端的形态，所以默认框架也由类型给出
pub fn default_frontend(kind: &str) -> &'static str {
    match kind {
        KIND_MINIPROGRAM => "wechat-native",
        KIND_UNIAPP => "uni-app",
        KIND_MINIGAME => "phaser",
        _ => "react",
    }
}

/// 默认 UI：移动端一定给移动端组件库，绝不会落到 antd/element-plus 这种桌面库
pub fn default_ui(kind: &str, frontend: &str) -> &'static str {
    match (kind, frontend) {
        (KIND_MOBILE, "vue") => "vant",
        (KIND_MOBILE, _) => "antd-mobile",
        (KIND_MINIPROGRAM, _) | (KIND_UNIAPP, _) => "native",
        (KIND_MINIGAME, _) => "none",
        (_, "vue") => "element-plus",
        _ => "tailwind",
    }
}

/// 该类型可选的 UI 库。
///
/// 这里**不再按已选框架过滤**：UI 库本身就决定了框架（Element Plus / Vant / NutUI
/// 只存在于 Vue 生态，antd 系只存在于 React 生态）。按框架过滤会让用户
/// 「先选了 React 就再也看不到 Element / Vant」，看起来像没有这个选项。
/// 现在改为「选 UI 自动把框架定下来」，见 [`frontend_for_ui`]。
pub fn ui_options(kind: &str, _frontend: &str) -> Vec<&'static str> {
    match kind {
        KIND_MOBILE => vec!["vant", "antd-mobile", "nutui", "none"],
        KIND_MINIPROGRAM | KIND_UNIAPP => vec!["native"],
        KIND_MINIGAME => vec!["none"],
        _ => vec!["tailwind", "antd", "element-plus", "none"],
    }
}

/// UI 库绑定的前端框架。None = 与框架无关（Tailwind / 原生 / 无）。
pub fn frontend_for_ui(ui: &str) -> Option<&'static str> {
    match ui {
        "element-plus" | "vant" | "nutui" => Some("vue"),
        "antd" | "antd-mobile" => Some("react"),
        _ => None,
    }
}

/// 选了 UI 之后把框架对齐过去：用户选 Element Plus 就是要 Vue 工程，
/// 不能生成一个装着 element-plus 依赖却在 React 里跑的怪东西。
pub fn align_frontend(ui: &str, frontend: &str) -> String {
    match frontend_for_ui(ui) {
        Some(fe) => fe.to_string(),
        None => frontend.to_string(),
    }
}

fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// 数据库名不能带横杠也不算非法，但统一换成下划线更省事
fn db_name(name: &str) -> String {
    safe_name(name).replace('-', "_").to_lowercase()
}

fn write(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {}: {}", parent.display(), e))?;
    }
    fs::write(path, content).map_err(|e| format!("写入失败 {}: {}", path.display(), e))
}

/// 生成一个完整项目骨架。返回项目元数据。
pub fn generate(opts: &GenerateOptions, session_id: &str) -> Result<ProjectMeta, String> {
    // 新流程只让用户写一句话（或上传原型骨架文档），description 由它兜底（README、小程序 project.config.json 都用它）
    let mut opts = opts.clone();
    if opts.description.trim().is_empty() {
        if !opts.brief.trim().is_empty() {
            opts.description = opts.brief.trim().to_string();
        } else if !opts.brief_docs.is_empty() {
            opts.description = crate::brief_docs::first_summary(&opts.brief_docs);
        }
    }
    let opts = &opts;
    let dir_name = safe_name(&opts.name);
    if dir_name.is_empty() {
        return Err("项目名称无效".to_string());
    }
    let parent = opts.dir.trim();
    if parent.is_empty() {
        return Err("请选择项目存放位置".to_string());
    }
    // 待开发引擎在落盘前就拒绝，避免留下空项目目录
    if normalize_kind(&opts.kind) == KIND_MINIGAME && is_pending_game_engine(&opts.frontend) {
        return Err(format!(
            "{} 引擎待开发，请选择已支持的引擎（Phaser 3 / PixiJS / Three.js / 原生 Canvas / Godot / LayaAir）",
            game_engine_label(&opts.frontend).replace("（待开发）", "")
        ));
    }
    let parent = Path::new(parent);
    fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {}: {}", parent.display(), e))?;
    let project_dir = parent.join(&dir_name);
    if project_dir.exists() {
        return Err(format!("项目目录已存在: {}", project_dir.display()));
    }
    fs::create_dir_all(&project_dir).map_err(|e| format!("创建项目目录失败: {}", e))?;

    // 项目记忆体系技能：所有新建项目默认装上（对话会按它管理 CLAUDE.md/问题记录/坑点记录）
    crate::memory_skill::ensure(&project_dir)?;
    // grilling / find-skills：所有项目默认预装，对话里默认开启
    crate::builtin_skills::ensure(&project_dir)?;
    // 上传的原型骨架文档：提取文本归档到 `.forge/brief-docs/`，供提炼与后续原型 / 设计卡 / 数值卡 / 对话引用
    let brief_docs = crate::brief_docs::archive(&project_dir, &opts.brief_docs)?;

    let kind = normalize_kind(&opts.kind);
    let mut frontend = opts.frontend.trim().to_string();
    if frontend.is_empty() {
        frontend = default_frontend(kind).to_string();
    }
    let mut ui = opts.ui.trim().to_string();
    if ui.is_empty() || !ui_options(kind, &frontend).contains(&ui.as_str()) {
        ui = default_ui(kind, &frontend).to_string();
    }
    if kind == KIND_MINIPROGRAM {
        frontend = "wechat-native".to_string();
    } else if kind == KIND_UNIAPP {
        frontend = "uni-app".to_string();
    } else if kind == KIND_MINIGAME {
        // 小游戏只接受已支持引擎；Cocos / Unity 是占位项，后端硬拒绝
        if is_pending_game_engine(&frontend) {
            return Err(format!(
                "{} 引擎待开发，请选择已支持的引擎（Phaser 3 / PixiJS / Three.js / 原生 Canvas / Godot / LayaAir）",
                game_engine_label(&frontend).replace("（待开发）", "")
            ));
        }
        frontend = normalize_game_engine(&frontend).to_string();
        ui = "none".to_string();
    } else {
        // 选 Element Plus / Vant 就等于要 Vue 工程，框架跟着 UI 走
        frontend = align_frontend(&ui, &frontend);
    }

    let backend = opts.backend.trim();
    let backend = if backend.is_empty() { "none" } else { backend };
    // 后端不为「无」就一定有数据库，默认 MySQL（老版本没有这个字段，靠这条默认值兜住）
    let database = if backend == "none" {
        String::new()
    } else if opts.database.trim().is_empty() {
        DB_MYSQL.to_string()
    } else {
        opts.database.trim().to_string()
    };
    if backend != "none" && !SUPPORTED_DBS.contains(&database.as_str()) {
        return Err(format!(
            "暂不支持生成 {} 的数据库脚手架（目前支持 {}）",
            database,
            SUPPORTED_DBS.join(" / ")
        ));
    }

    let orientation = if kind == KIND_MINIGAME {
        normalize_orientation(&opts.orientation).to_string()
    } else {
        String::new()
    };

    let created_at = chrono::Local::now().to_rfc3339();

    // 原型骨架选填：没写一句话、也没给页面规划时直接生成「无原型项目」，
    // 用户之后可在原型页用「一句话创建」补充，不自动塞一套通用三页占位。
    let has_proto = !opts.brief.trim().is_empty()
        || !opts.pages.is_empty()
        || !opts.brief_docs.is_empty()
        || opts.arch.as_ref().map(|a| !a.pages.is_empty()).unwrap_or(false);
    // 原型架构：Claude 规划 > 手填页面名 > 描述关键词 > 通用三页
    let plan = if has_proto {
        resolve_plan(opts)
    } else {
        crate::architect::ArchPlan {
            summary: String::new(),
            pages: Vec::new(),
            source: "empty".to_string(),
            note: "新建时未填写原型骨架，可在原型页补充".to_string(),
            ..Default::default()
        }
    };

    // 小游戏发布平台：空（老客户端）默认 Web；多平台时平台策略优先用 Claude 规划时想好的方案，
    // 没给（纯降级规划 / 老调用）就用按引擎的默认策略兜底。
    let platforms = if kind == KIND_MINIGAME {
        crate::game_platform::resolve_platforms(&opts.platforms)
    } else {
        Vec::new()
    };
    let platform_strategy = if kind == KIND_MINIGAME {
        let from_plan = plan.platform_strategy.trim().to_string();
        if from_plan.is_empty() {
            crate::game_platform::default_strategy(&frontend, &platforms)
        } else {
            from_plan
        }
    } else {
        String::new()
    };

    match kind {
        KIND_MINIPROGRAM => generate_miniprogram(&project_dir, opts)?,
        KIND_UNIAPP => generate_uniapp(&project_dir, opts)?,
        KIND_MINIGAME => generate_minigame(
            &project_dir,
            opts,
            &frontend,
            &orientation,
            &platforms,
            &platform_strategy,
        )?,
        _ => generate_web_frontend(&project_dir, opts, kind, &frontend, &ui)?,
    }
    generate_backend(&project_dir, opts, backend, &database)?;
    if has_proto {
        // 画布是单一数据源：先建画布数据，再由它导出成品原型
        // brief 一起传进去：单页 / 无 tab 的硬约束要在画布上生效
        let canvas = crate::canvas::default_canvas_for_plan_oriented(
            kind,
            &opts.name,
            &ui,
            &plan,
            &opts.brief,
            &orientation,
        );
        generate_prototype(&project_dir, &canvas)?;
        // 把新建项目时这句话归档成全局线索，并按页面规划拆出每页的区块线索，
        // 后续修改原型时能具体看到「哪一页有哪些区块」，而不是只有一句笼统描述。
        let _ = crate::prototype::seed_clues_from_plan(&project_dir, &opts.brief, &plan.pages);
        // 把 Claude 规划里的页面角色 / 跳转 / 状态逻辑落成自动标签，UI 生成与复刻共用
        let _ = crate::prototype::seed_tags_from_plan(&project_dir, &plan.pages);
    }

    let meta = ProjectMeta {
        name: opts.name.clone(),
        kind: kind.to_string(),
        frontend,
        backend: backend.to_string(),
        ui,
        database,
        description: opts.description.clone(),
        orientation,
        platforms,
        platform_strategy,
        brief_docs,
        session_id: session_id.to_string(),
        created_at,
        path: project_dir.to_string_lossy().to_string(),
        tapd_workspace_id: opts.tapd_workspace_id.trim().to_string(),
        tapd_workspace_name: opts.tapd_workspace_name.trim().to_string(),
        // 新建的项目默认不置顶
        pinned: false,
        pinned_at: String::new(),
        // 解析耗时是现读现算的，不写进 project.json
        proto_duration_ms: 0,
        ui_duration_ms: 0,
        import_warnings: Vec::new(),
        import_snapshot_id: String::new(),
    };

    generate_docs(&project_dir, opts, &meta, &plan, has_proto)?;
    generate_arch(&project_dir, opts, &plan)?;

    // 写元数据到 .forge/project.json
    write_meta(&project_dir, &meta)?;
    ensure_forge_ignored(&project_dir);
    let pages: Vec<String> = plan.pages.iter().map(|p| p.name.clone()).collect();
    let desc = if opts.description.trim().is_empty() { &opts.brief } else { &opts.description };
    if kind == KIND_MINIGAME {
        // 新项目先落一份默认玩法设计卡，用户可在「玩法」页直接编辑
        let template = game_design_template(
            &opts.name,
            desc,
            &meta.frontend,
            &meta.orientation,
            &pages,
            &meta.platforms,
            &meta.platform_strategy,
        );
        let _ = write(&project_dir.join(GAME_DESIGN_REL), &template);
        // 同时落一份默认数值卡模板（template: true），用户可在「数值」页修改并保存
        let _ = crate::game_balance::write_default_balance(&project_dir);
        // 落一份默认小游戏专项检查记录（7 项检查 + 3 类证据，模板状态），可在「专项」页更新
        let _ = crate::game_special::write_default_special(&project_dir);
    } else {
        // 非小游戏项目先落一份默认需求 / 验收卡，用户可在顶栏「需求/验收卡」里编辑
        let template = product_spec_template(&opts.name, desc, kind, &pages);
        let _ = write(&project_dir.join(PRODUCT_SPEC_REL), &template);
    }
    Ok(meta)
}

pub fn write_meta(project_dir: &Path, meta: &ProjectMeta) -> Result<(), String> {
    let json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    write(&project_dir.join(".forge/project.json"), &json)
}

// ---------------- 小游戏：玩法设计卡 ----------------

/// 小游戏玩法设计卡的固定落盘位置（随 `.forge/` 被 git 忽略）。
pub const GAME_DESIGN_REL: &str = ".forge/game-design.md";

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GameDesignState {
    pub content: String,
    pub from_template: bool,
}

pub(crate) fn design_page_names(project_dir: &Path) -> Vec<String> {
    let raw = fs::read_to_string(project_dir.join(".forge/arch.json")).unwrap_or_default();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    v.get("pages")
        .and_then(|p| p.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.get("name").and_then(|n| n.as_str()))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 生成默认的玩法设计卡模板。新建小游戏时写入 `.forge/game-design.md`，
/// 老项目 missing 时「玩法」页也拿它兜底，用户直接改就能用。
pub fn game_design_template(
    name: &str,
    description: &str,
    engine: &str,
    orientation: &str,
    pages: &[String],
    platforms: &[String],
    platform_strategy: &str,
) -> String {
    let (w, h) = orientation_size(orientation);
    let platform_line = crate::game_platform::platform_line(platforms);
    let platform_block =
        crate::game_platform::markdown_section(engine, platforms, platform_strategy);
    let brief_line = if description.trim().is_empty() {
        "（待补充：一句话说清玩家做什么、为什么好玩）".to_string()
    } else {
        description.trim().to_string()
    };
    let page_lines = if pages.is_empty() {
        "- 开始界面\n- 核心玩法（HUD：分数 / 血量 / 计时）\n- 结算界面".to_string()
    } else {
        pages
            .iter()
            .map(|p| format!("- {}", p))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let asset_dir_hint = match normalize_game_engine(engine) {
        "godot" => "frontend/assets/（Godot 代码里用 `res://assets/...` 引用）",
        "laya" => "frontend/assets/（LayaAir 代码里用 `assets/...` 引用）",
        _ => "frontend/public/assets/（代码里用 `assets/...` 引用）",
    };
    let genre_block = crate::game_special::genre_markdown_block(description, name);
    let render_block = crate::game_render::render_markdown_block(engine);
    let skill_block = crate::game_skill::skill_markdown_block(engine);
    format!(
        r#"# {name} · 玩法设计卡

> 引擎：{engine} ｜ 方向：{orientation}（{w:.0}×{h:.0}） ｜ 发布平台：{platform_line}
> 一句话玩法：{brief}
> 这张卡是「数值卡 → 玩法原型 → 代码 → 验收」的共同依据；改玩法时先改这里，再同步数值卡、原型和代码。

## 1. 核心循环（必填）
- 开始界面：标题 + 开始按钮（点击 / 空格进入游戏）
- 核心玩法：（玩家反复做什么动作？目标是什么？）
- 分数 / 资源：（怎么得分、扣分或消耗资源？）
- 失败条件：（什么情况算输？血量归零 / 超时 / 撞到障碍……）
- 胜利 / 结算条件：（什么情况算赢或一局结束？）
- 重新开始：结算后按 R 或点击「再来一局」，所有状态重置

## 2. 操作方式
- 键盘：（如 WASD / 方向键移动，空格跳跃，R 重开）
- 鼠标 / 触屏：（如有，写清点击 / 拖拽 / 滑动的作用）

## 3. 界面清单
{page_lines}
- 每个界面都要有明确状态切换；核心玩法界面必须有 HUD（分数 / 血量 / 计时等至少一项）

## 4. 角色与动作（动画 / 素材；动作类项目填写，纯休闲可写「无」）
- 角色 / 单位：（主角、敌人、道具等：名称与用途）
- 动作状态：（至少覆盖 idle 待机 / walk 走路 / run 奔跑 / jump 跳跃 / attack 攻击 / slash 劈砍 / skill 技能 / ult 大招 / hurt 受击 / death 死亡 / dodge 闪避，按玩法取舍；写清每个动作的帧区间、fps、是否循环、命中帧 / 事件帧；主角与敌人 / 普通怪 / 精英怪分别列出动作姿态与节拍：待机小幅呼吸、走路接触-下沉-过渡-上升、奔跑前倾带腾空帧、攻击前摇-命中-收招、技能蓄力-释放-收招、受击后仰回弹、死亡倒下停留；不能只有静态站姿）
- 技能与劈砍表现：（技能用精灵图逐帧还是骨骼动画？劈砍动作与刀光 / 斩击特效如何同步？动作名登记到「资产」页的动画类资产）
- 人物设定与技能运动轨迹：（主角 / 敌人外观、体型、配色、武器；每个英雄技能的起手 → 位移方向 / 距离或弧线 / 弹道 → 命中判定 → 收招，含大致坐标与时长）
- 特效提示词：（每个技能 / 命中 / 受击一条可直接用于生成特效序列帧的提示词：形状、颜色、层数、时长、是否发光）
- 表现方式：（代码绘制占位 / 精灵图逐帧 / 2D 骨骼 Spine・DragonBones / 3D 模型 GLB，可多选）
- 精灵图规格：（图片文件、固定网格行列或帧宽 × 帧高、各动作帧范围、fps、锚点 / 碰撞盒；默认约定 4 列 × 2 行 = 8 帧、每格等大、单格一个完整动作帧、纯色干净底；例：`hero.png`，4×2，attack 0-7，12fps；代码按资产库实测网格 demoRows × demoCols 切帧，不要硬编码 5×5）
- 骨骼 / 模型规格：（图集 .atlas + 图片 / 骨骼 .json・.skel，或 .glb 模型；列出动画裁剪名）
- 素材缺失兜底：（加载失败或尚未导入时用代码图形占位，并保持动作状态机可切换）
- 透明底与投影：（角色 / 怪物 / 道具 / 特效使用透明底 PNG（自动抠图），脚底接触阴影 + 柔和投影融入环境；禁止白 / 灰矩形贴图块与 multiply / screen 盖底）

## 5. 关卡与难度节奏
- （首版至少 1 个可玩关卡 / 波次；难度如何递增？）
- 数值约定：玩家生命 / 速度 / 伤害、敌人属性、刷新间隔、得分与掉落等关键数值统一维护在「数值」页的数值卡（`.forge/game-balance.json`），本节只写节奏与规则，不另写一套数值。

## 6. 资源与占位规则
- 美术资产（角色 / 场景 / 道具 / 界面 / 音效）在「资产」页按风格生成并确认后，复制 / 引用到 `{asset_dir}` 使用（战斗 HUD 与开始 / 结算界面要真正用上界面 / HUD 类资产）；尚未生成资产时用代码绘制的图形 / 渐变 / 内置几何体占位，不引用联网素材。
- 正式素材用顶栏「素材/动画」导入，复制到 `{asset_dir}`，并在 `.forge/game-assets.json` 登记角色 / 动作 / 帧规格（`.forge/` 不进仓库）；本卡「角色与动作」写清规格约定。
- 素材加载失败或缺失时必须回退代码占位，禁止 404 / 白屏 / 控制台报错打断玩法；音效 / 音乐缺失时用静音或代码合成短音。

## 7. 验收清单（每次改完整条确认）
- [ ] 启动后先看到开始界面，点击或按空格能进入核心玩法
- [ ] 核心玩法有明确目标，分数 / 血量 / 计时会随操作变化
- [ ] 达成胜利或失败条件后进入结算界面，显示结果与得分
- [ ] 结算后可重新开始，分数 / 血量 / 位置 / 计时全部重置
- [ ] 首局 30 秒内给出操作与目标引导，引导可跳过或自动消失、不遮挡核心玩法
- [ ] 刷新 / 退出后能恢复进度或明确提示无存档；本地存档有版本号与损坏兜底
- [ ] 角色与动作按设计卡实现：动作状态可切换；技能有精灵图（逐帧）或骨骼动画，劈砍 / 攻击有对应动作资产并与命中特效同步；素材缺失或加载失败时回退代码占位、不白屏
- [ ] 画面按锁定方向 {orientation}（{w:.0}×{h:.0}）适配，不空白、无控制台报错
- [ ] 关键数值（生命 / 速度 / 伤害 / 得分 / 刷新间隔 / 难度成长 / 产出 / 消耗 / 掉落 / 升级成本）与「数值」页数值卡一致，代码里没有另写硬编码
- [ ] 画面清晰、角色不像贴纸（第 8 节）：2D / 2.5D 立绘画面原图原分辨率加载（不先缩到 ≤256px 再放大），不套 HDRI / PBR / ACESFilmic / Bloom / 景深；角色抠图透明底 + 脚底接触阴影 + 状态帧动画，普通 / 精英怪都有可见立绘；背景单张 16:9 等比 cover 不拉伸不重复；HUD 头像 / 图标清晰；真 3D 模型画面才走 AAA 管线且帧率可接受
- [ ] 技能按第 9 节机制实现：英雄动作关键帧（精灵图固定网格单帧 / 骨骼 clip）分 前摇 → 命中 → 收招，命中帧触发独立特效层与伤害判定，技能期间锁定输入，不能把整张精灵图铺满当技能贴图
- [ ] 人物 / 技能 / 特效一致：主角与敌人设定在设计卡、原型与代码中一致；每个英雄技能的运动轨迹（起手 → 位移 / 弧线 / 弹道 → 命中判定 → 收招）与特效提示词在原型里写清楚，命中与受击反馈可见
- [ ] 角色 / 怪物姿态完整：主角与敌人 / 精英怪覆盖待机 / 移动（走・跑）/ 跳跃或闪避 / 攻击（前摇 → 命中 → 收招）/ 技能（蓄力 → 释放 → 收招）/ 受击 / 死亡，同一角色身份 / 服装 / 武器手 / 脚底基线不漂移，命中帧有事件绑定
- [ ] 透明底与环境融合：角色 / 怪物 / 道具 / 特效全部为透明底 PNG，脚底有半透明椭圆接触阴影与柔和投影，落在同一地面线，不出现白 / 灰矩形贴图块，不用 multiply / screen 硬盖底

{render_block}
{skill_block}
{genre_block}
{platform_block}
"#,
        name = name,
        engine = game_engine_label(engine),
        orientation = orientation_label(orientation),
        asset_dir = asset_dir_hint,
        w = w,
        h = h,
        brief = brief_line,
        page_lines = page_lines,
        genre_block = genre_block,
        platform_line = platform_line,
        platform_block = platform_block
    )
}

/// 读取玩法设计卡；不存在时返回默认模板（不落盘），并标记 `from_template`。
pub fn game_design_state(project_dir: &Path) -> Result<GameDesignState, String> {
    let meta = read_meta(project_dir).unwrap_or_default();
    if meta.kind != KIND_MINIGAME {
        return Err("玩法设计卡仅用于小游戏项目".to_string());
    }
    let file = project_dir.join(GAME_DESIGN_REL);
    if let Ok(content) = fs::read_to_string(&file) {
        if !content.trim().is_empty() {
            return Ok(GameDesignState {
                content,
                from_template: false,
            });
        }
    }
    let pages = design_page_names(project_dir);
    Ok(GameDesignState {
        content: game_design_template(
            &meta.name,
            &meta.description,
            &meta.frontend,
            &meta.orientation,
            &pages,
            &meta.platforms,
            &meta.platform_strategy,
        ),
        from_template: true,
    })
}

/// 保存玩法设计卡（仅允许小游戏项目；固定写 `.forge/game-design.md`）。
pub fn save_game_design(project_dir: &Path, content: &str) -> Result<GameDesignState, String> {
    let meta = read_meta(project_dir).unwrap_or_default();
    if meta.kind != KIND_MINIGAME {
        return Err("玩法设计卡仅用于小游戏项目".to_string());
    }
    let text = content.trim();
    if text.is_empty() {
        return Err("玩法设计卡不能为空：请至少写清核心循环、操作和胜负条件".to_string());
    }
    if text.chars().count() > 60_000 {
        return Err("玩法设计卡太长了（最多 60000 字），请精简后再保存".to_string());
    }
    ensure_forge_ignored(project_dir);
    fs::create_dir_all(project_dir.join(".forge"))
        .map_err(|e| format!("创建 .forge 目录失败: {}", e))?;
    fs::write(project_dir.join(GAME_DESIGN_REL), format!("{}\n", text))
        .map_err(|e| format!("保存玩法设计卡失败: {}", e))?;
    Ok(GameDesignState {
        content: format!("{}\n", text),
        from_template: false,
    })
}

/// 给聊天 / 原型提示词注入玩法设计卡（只对小游戏项目生效）。
pub fn game_design_prompt_block(project_dir: &Path) -> String {
    let meta = read_meta(project_dir).unwrap_or_default();
    if meta.kind != KIND_MINIGAME {
        return String::new();
    }
    let Ok(state) = game_design_state(project_dir) else {
        return String::new();
    };
    let clipped: String = state.content.chars().take(3000).collect();
    let template_hint = if state.from_template {
        "（当前还是默认模板：对话里如果用户明确了玩法，请同步把设计卡补全写回 `.forge/game-design.md`）"
    } else {
        ""
    };
    let mut out = format!(
        "\n\n---\n【小游戏玩法设计卡（.forge/game-design.md，玩法 / 原型 / 代码必须对齐）】{}\n{}\n",
        template_hint, clipped
    );
    // 素材清单与各引擎加载 / 占位回退规则跟随设计卡一起注入
    out.push_str(&crate::game_assets::game_assets_prompt_block(project_dir));
    // 数值卡（玩家 / 敌人 / 关卡 / 得分与经济）跟随设计卡一起注入对话 / 原型 / 代码
    out.push_str(&crate::game_balance::game_balance_prompt_block(project_dir));
    // 小游戏专项检查状态 + 类型玩法检查清单 / 常见坑提示词模板
    out.push_str(&crate::game_special::game_special_prompt_block(project_dir));
    // 小游戏美术资产库 + 风格令牌（资产与 UI 共用；尚未选风格 / 无资产时为空）
    out.push_str(&crate::game_asset_library::asset_prompt_block(project_dir));
    // 渲染与画质升级（AAA 管线按引擎落地，专项检查「渲染与画质」）
    out.push_str(&crate::game_render::render_quality_prompt_block(project_dir));
    // 技能机制与英雄动作（技能 = 英雄动作关键帧 + 独立特效层 + 命中反馈，不是整张精灵图贴图）
    out.push_str(&crate::game_skill::skill_mechanism_prompt_block(project_dir));
    // 方向物理与真实物理引擎（重力 / 碰撞 / 冲量 / 朝向 / 弹道 / 击退）
    out.push_str(&crate::game_physics::physics_prompt_block(project_dir));
    // 战斗打击感 6 层规范（涉及战斗的小游戏：顿帧 / 震屏 / 受击闪白 / 击退+形变 / 粒子+跳字 / 分层音效 缺一不可）
    out.push_str(&crate::combat_feel::combat_feel_prompt_block(project_dir));
    // 小游戏交互体验补充规范（事件分级反馈 / 键盘手柄导航 + HUD 更新 / Three.js HUD 遮挡溢出 / 试玩验证）
    out.push_str(&crate::game_ux::prompt_block(project_dir));
    // 发布平台与多端同时编译策略（多平台时强制共享核心 + 适配层 + 多目标构建）
    out.push_str(&crate::game_platform::platform_prompt_block(project_dir));
    // 上传的原型骨架文档：要求提炼成玩法 / 数值并落到设计卡与原型，不要只当一句话描述
    out.push_str(&crate::brief_docs::prompt_block(project_dir));
    // 每个 tab / 步骤开始前先问「我需要什么？」，列清单再产出
    out.push_str(&crate::need_first::block(
        "本步骤（对话 / 玩法 / 原型 / 资产 / UI / 代码）",
        "按当前玩法设计卡 / 数值卡 / 上传文档 / 原型 / 已确认资产，列出这一步需要的角色 / 敌人 / 精英 / Boss / 不同方块 / 道具 / 场景 / 界面 / 动画 / 音效 / 动作 / 页面 / 模块",
    ));
    out
}

// ---------------- 通用：需求 / 验收卡（非小游戏） ----------------

/// 非小游戏项目的需求 / 验收卡落盘位置（随 `.forge/` 被 git 忽略）。
pub const PRODUCT_SPEC_REL: &str = ".forge/product-spec.md";

#[derive(serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProductSpecState {
    pub content: String,
    pub from_template: bool,
}

/// 生成默认需求 / 验收卡模板。新建非小游戏项目时写入 `.forge/product-spec.md`，
/// 老项目缺失时弹窗也用它兜底，用户直接改就能用。
pub fn product_spec_template(
    name: &str,
    description: &str,
    kind: &str,
    pages: &[String],
) -> String {
    let desc_line = if description.trim().is_empty() {
        "（待补充：用一两句话说明产品解决什么问题、给谁用）".to_string()
    } else {
        description.trim().to_string()
    };
    let page_lines = if pages.is_empty() {
        "- 入口页 / 主页面：\n- 核心流程页：\n- 详情 / 设置等支撑页：".to_string()
    } else {
        pages
            .iter()
            .map(|p| format!("- {}", p))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        r#"# {name} · 需求 / 验收卡

> 项目类型：{kind}
> 产品目标：{desc}
> 这张卡是「原型 → 代码 → 验收」的共同依据；需求或验收清单变化时先改这里，再同步原型和代码。

## 1. 产品目标
{desc}

## 2. 用户角色与核心场景
- 角色：
- 核心场景：

## 3. 核心流程与页面
{page_lines}

## 4. 业务规则与关键字段
- 

## 5. 接口 / 数据 / 状态
- 接口：
- 数据与状态（加载中 / 空 / 错误）：

## 6. 验收清单（每次交付逐条确认）
- [ ] 主流程能从入口完整走通，关键按钮 / 跳转真实可用
- [ ] 页面与原型 / 需求中的页面清单一致，详情页不塞进主导航
- [ ] 加载中 / 空状态 / 错误状态都有明确反馈
- [ ] 表单与关键操作有校验、提交中禁用与失败提示
- [ ] 项目能通过「验收」（静态检查 + 构建 / 语法检查）
- [ ] 无占位符、无写死的令牌 / 密码，`.forge/` 与 `.env` 不进仓库
"#,
        name = name,
        kind = kind_label(kind),
        desc = desc_line,
        page_lines = page_lines
    )
}

/// 读取需求 / 验收卡；不存在时返回默认模板（不落盘），并标记 `from_template`。
pub fn product_spec_state(project_dir: &Path) -> Result<ProductSpecState, String> {
    let meta = read_meta(project_dir).unwrap_or_default();
    let kind = normalize_kind(&meta.kind);
    if kind == KIND_MINIGAME {
        return Err("小游戏项目请使用玩法设计卡（.forge/game-design.md），不走通用需求 / 验收卡".to_string());
    }
    let file = project_dir.join(PRODUCT_SPEC_REL);
    if let Ok(content) = fs::read_to_string(&file) {
        if !content.trim().is_empty() {
            return Ok(ProductSpecState {
                content,
                from_template: false,
            });
        }
    }
    let pages = design_page_names(project_dir);
    Ok(ProductSpecState {
        content: product_spec_template(&meta.name, &meta.description, kind, &pages),
        from_template: true,
    })
}

/// 保存需求 / 验收卡（仅允许非小游戏项目；固定写 `.forge/product-spec.md`）。
pub fn save_product_spec(project_dir: &Path, content: &str) -> Result<ProductSpecState, String> {
    let meta = read_meta(project_dir).unwrap_or_default();
    let kind = normalize_kind(&meta.kind);
    if kind == KIND_MINIGAME {
        return Err("小游戏项目请使用玩法设计卡（.forge/game-design.md），不走通用需求 / 验收卡".to_string());
    }
    let text = content.trim();
    if text.is_empty() {
        return Err("需求 / 验收卡不能为空：请至少写清产品目标与验收清单".to_string());
    }
    if text.chars().count() > 20_000 {
        return Err("需求 / 验收卡太长了（最多 20000 字），请精简后再保存".to_string());
    }
    ensure_forge_ignored(project_dir);
    fs::create_dir_all(project_dir.join(".forge"))
        .map_err(|e| format!("创建 .forge 目录失败: {}", e))?;
    fs::write(project_dir.join(PRODUCT_SPEC_REL), format!("{}\n", text))
        .map_err(|e| format!("保存需求 / 验收卡失败: {}", e))?;
    Ok(ProductSpecState {
        content: format!("{}\n", text),
        from_template: false,
    })
}

/// 给聊天 / 原型 / 验收修复提示词注入需求 / 验收卡（非小游戏且文件存在时生效）。
pub fn product_spec_prompt_block(project_dir: &Path) -> String {
    let meta = read_meta(project_dir).unwrap_or_default();
    if normalize_kind(&meta.kind) == KIND_MINIGAME {
        return String::new();
    }
    let mut out = String::new();
    if let Ok(raw) = fs::read_to_string(project_dir.join(PRODUCT_SPEC_REL)) {
        let content = raw.trim();
        if !content.is_empty() {
            let clipped: String = content.chars().take(3000).collect();
            out.push_str(&format!(
                "\n\n---\n【需求 / 验收卡（.forge/product-spec.md，产品目标与验收清单必须对齐）】\n先阅读并在完成前逐条核对验收清单；若需求或验收发生变化，请同步更新 `.forge/product-spec.md`。\n{}\n",
                clipped
            ));
        }
    }
    // 上传的原型骨架文档：提炼成需求 / 验收卡与原型细节，不要只当一句话描述
    out.push_str(&crate::brief_docs::prompt_block(project_dir));
    // 每个 tab / 步骤开始前先问「我需要什么？」，列清单再产出
    out.push_str(&crate::need_first::block(
        "本步骤（对话 / 原型 / UI / 代码）",
        "按需求 / 验收卡、上传文档与原型，列出这一步需要的页面 / 模块 / 字段 / 接口 / 状态 / 资产 / 验收项",
    ));
    out
}

/// 原型架构的优先级：Claude 规划（arch）> 手填页面名（pages）> 描述关键词（brief）> 通用三页。
///
/// 生成这一步永远不调模型：模型调用发生在 `plan_architecture` 命令里，
/// 这样「生成项目」是确定性的，能跑单测，也不会因为网络问题半途失败。
fn resolve_plan(opts: &GenerateOptions) -> crate::architect::ArchPlan {
    let mut plan = if let Some(a) = opts.arch.as_ref() {
        if !a.pages.is_empty() {
            a.clone()
        } else {
            plan_from_pages_or_brief(opts)
        }
    } else {
        plan_from_pages_or_brief(opts)
    };
    // 老客户端可能把未经约束的 arch 直接传回来，这里再收口一次
    crate::architect::apply_brief_constraints(&opts.brief, &mut plan);
    plan
}

fn plan_from_pages_or_brief(opts: &GenerateOptions) -> crate::architect::ArchPlan {
    if !opts.pages.is_empty() {
        return crate::architect::from_pages(&opts.pages);
    }
    if !opts.brief.trim().is_empty() {
        return crate::architect::heuristic_plan(
            opts.brief.trim(),
            "生成时没有带上 Claude 的规划，已按描述关键词拆页面",
        );
    }
    if !opts.brief_docs.is_empty() {
        let seed = crate::brief_docs::combined_brief(&opts.brief_docs);
        if !seed.is_empty() {
            return crate::architect::heuristic_plan(
                &seed,
                "生成时没有带上 Claude 的规划，已按上传文档关键词拆页面",
            );
        }
    }
    crate::architect::from_pages(&[])
}

/// 把规划结果存档：`brief`（用户原话）+ 页面清单。后续对话、人工核对都从这里看结构从哪来。
fn generate_arch(
    dir: &Path,
    opts: &GenerateOptions,
    plan: &crate::architect::ArchPlan,
) -> Result<(), String> {
    let doc = serde_json::json!({
        "brief": opts.brief,
        "summary": plan.summary,
        "source": plan.source,
        "note": plan.note,
        "pages": plan.pages,
        "platformStrategy": plan.platform_strategy,
    });
    let json = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    write(&dir.join(".forge/arch.json"), &json)
}

// ---------------- 前端 ----------------

fn generate_web_frontend(
    dir: &Path,
    opts: &GenerateOptions,
    kind: &str,
    frontend: &str,
    ui: &str,
) -> Result<(), String> {
    let frontend_dir = dir.join("frontend");
    fs::create_dir_all(&frontend_dir).ok();

    // 移动端 H5 要锁死视口，否则真机上会被缩放成「缩小版网页」，
    // 这也是「移动端 UI」和「PC UI」最本质的差别之一
    let viewport = if kind == KIND_MOBILE {
        r#"<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no" />"#
    } else {
        r#"<meta name="viewport" content="width=device-width, initial-scale=1" />"#
    };

    match frontend {
        "vue" => {
            let dep = match ui {
                "element-plus" => ",\n    \"element-plus\": \"^2.8.0\"",
                "vant" => ",\n    \"vant\": \"^4.9.0\"",
                "nutui" => ",\n    \"@nutui/nutui\": \"^4.3.3\"",
                _ => "",
            };
            write(
                &frontend_dir.join("package.json"),
                &format!(
                    r#"{{
  "name": "{}-frontend",
  "version": "0.1.0",
  "private": true,
  "type": "module",
  "scripts": {{
    "dev": "vite",
    "build": "vite build",
    "preview": "vite preview"
  }},
  "dependencies": {{
    "vue": "^3.5.0"{}
  }},
  "devDependencies": {{
    "@vitejs/plugin-vue": "^5.0.0",
    "vite": "^6.0.0"
  }}
}}
"#,
                    safe_name(&opts.name),
                    dep
                ),
            )?;
            write(
                &frontend_dir.join("vite.config.js"),
                "import { defineConfig } from 'vite'\nimport vue from '@vitejs/plugin-vue'\nexport default defineConfig({ plugins: [vue()] })\n",
            )?;
            write(
                &frontend_dir.join("index.html"),
                &format!(
                    "<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head><meta charset=\"UTF-8\" />{}\n<title>{}</title></head>\n<body><div id=\"app\"></div><script type=\"module\" src=\"/src/main.js\"></script></body>\n</html>\n",
                    viewport, opts.name
                ),
            )?;
            let ui_import = match ui {
                "element-plus" => "import ElementPlus from 'element-plus'\nimport 'element-plus/dist/index.css'\napp.use(ElementPlus)\n",
                "vant" => "import Vant from 'vant'\nimport 'vant/lib/index.css'\napp.use(Vant)\n",
                "nutui" => "import NutUI from '@nutui/nutui'\nimport '@nutui/nutui/dist/style.css'\napp.use(NutUI)\n",
                _ => "",
            };
            write(
                &frontend_dir.join("src/main.js"),
                &format!(
                    "import {{ createApp }} from 'vue'\nimport App from './App.vue'\nconst app = createApp(App)\n{}\napp.mount('#app')\n",
                    ui_import
                ),
            )?;
            let shell = if kind == KIND_MOBILE {
                "<div class=\"phone\">".to_string()
            } else {
                "<main class=\"app\">".to_string()
            };
            let shell_end = if kind == KIND_MOBILE { "</div>" } else { "</main>" };
            write(
                &frontend_dir.join("src/App.vue"),
                &format!(
                    "<script setup>\n// {} —— 由 Forge 生成，请通过对话继续开发\n</script>\n\n<template>\n  {}\n    <header class=\"bar\">{}</header>\n    <p>{}</p>\n  {}\n</template>\n\n<style scoped>\n.phone {{ max-width: 390px; margin: 0 auto; min-height: 100vh; background: #fff; padding: 16px; box-sizing: border-box; font-family: system-ui, sans-serif; }}\n.phone .bar {{ font-size: 17px; font-weight: 600; margin-bottom: 12px; }}\n.app {{ padding: 2rem; font-family: system-ui, sans-serif; }}\n</style>\n",
                    opts.name, shell, opts.name, opts.description, shell_end
                ),
            )?;
        }
        _ => {
            let dep = match ui {
                "antd" => ",\n    \"antd\": \"^5.0.0\"",
                "antd-mobile" => ",\n    \"antd-mobile\": \"^5.38.0\"",
                _ => "",
            };
            write(
                &frontend_dir.join("package.json"),
                &format!(
                    r#"{{
  "name": "{}-frontend",
  "version": "0.1.0",
  "private": true,
  "type": "module",
  "scripts": {{
    "dev": "vite",
    "build": "vite build",
    "preview": "vite preview"
  }},
  "dependencies": {{
    "react": "^18.3.0",
    "react-dom": "^18.3.0"{}
  }},
  "devDependencies": {{
    "@vitejs/plugin-react": "^4.3.0",
    "vite": "^6.0.0"
  }}
}}
"#,
                    safe_name(&opts.name),
                    dep
                ),
            )?;
            write(
                &frontend_dir.join("vite.config.js"),
                "import { defineConfig } from 'vite'\nimport react from '@vitejs/plugin-react'\nexport default defineConfig({ plugins: [react()] })\n",
            )?;
            write(
                &frontend_dir.join("index.html"),
                &format!(
                    "<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head><meta charset=\"UTF-8\" />{}\n<title>{}</title></head>\n<body><div id=\"root\"></div><script type=\"module\" src=\"/src/main.jsx\"></script></body>\n</html>\n",
                    viewport, opts.name
                ),
            )?;
            write(
                &frontend_dir.join("src/main.jsx"),
                "import React from 'react'\nimport { createRoot } from 'react-dom/client'\nimport App from './App.jsx'\ncreateRoot(document.getElementById('root')).render(<App />)\n",
            )?;
            let (wrap_start, wrap_end) = if kind == KIND_MOBILE {
                ("<div style={{ maxWidth: 390, margin: '0 auto', padding: 16 }}>", "</div>")
            } else {
                ("<main style={{ padding: '2rem', fontFamily: 'system-ui' }}>", "</main>")
            };
            write(
                &frontend_dir.join("src/App.jsx"),
                &format!(
                    "export default function App() {{\n  return (\n    {}\n      <h1>{}</h1>\n      <p>{}</p>\n    {}\n  )\n}}\n",
                    wrap_start, opts.name, opts.description, wrap_end
                ),
            )?;
            if ui == "tailwind" {
                write(
                    &frontend_dir.join("tailwind.config.js"),
                    "/** @type {import('tailwindcss').Config} */\nexport default { content: ['./index.html','./src/**/*.{js,jsx}'], theme: { extend: {} }, plugins: [] }\n",
                )?;
            }
        }
    }
    Ok(())
}

/// 小游戏工程：全部走纯代码 / 命令行引擎，不依赖可视化编辑器，
/// Claude 可以直接生成 / 修改全部玩法、界面和资源代码。
fn generate_minigame(
    dir: &Path,
    opts: &GenerateOptions,
    engine: &str,
    orientation: &str,
    platforms: &[String],
    platform_strategy: &str,
) -> Result<(), String> {
    let engine = normalize_game_engine(engine);
    let orientation = normalize_orientation(orientation);
    match engine {
        "godot" => {
            return generate_minigame_godot(dir, opts, orientation, platforms, platform_strategy)
        }
        "laya" => {
            return generate_minigame_laya(dir, opts, orientation, platforms, platform_strategy)
        }
        "talos" => {
            return generate_minigame_talos(dir, opts, orientation, platforms, platform_strategy)
        }
        _ => {}
    }
    let root = dir.join("frontend");
    fs::create_dir_all(&root).map_err(|e| format!("创建小游戏目录失败: {}", e))?;
    let title = serde_json::to_string(&opts.name).map_err(|e| e.to_string())?;
    let pkg_name = format!("{}-game", safe_name(&opts.name).to_lowercase());
    let (w, h) = orientation_size(orientation);

    let (deps, dev_deps): (Vec<(&str, &str)>, Vec<(&str, &str)>) = match engine {
        "pixi" => (
            vec![("pixi.js", "^8.6.0")],
            vec![("typescript", "^5.6.0"), ("vite", "^6.0.0")],
        ),
        "three" => (
            vec![("three", "^0.170.0")],
            vec![
                ("@types/three", "^0.170.0"),
                ("typescript", "^5.6.0"),
                ("vite", "^6.0.0"),
            ],
        ),
        "canvas" => (
            vec![],
            vec![("typescript", "^5.6.0"), ("vite", "^6.0.0")],
        ),
        _ => (
            vec![("phaser", "^3.90.0")],
            vec![("typescript", "^5.6.0"), ("vite", "^6.0.0")],
        ),
    };

    let mut deps_obj = serde_json::Map::new();
    for (k, v) in deps {
        deps_obj.insert(k.to_string(), serde_json::Value::String(v.to_string()));
    }
    let mut dev_obj = serde_json::Map::new();
    for (k, v) in dev_deps {
        dev_obj.insert(k.to_string(), serde_json::Value::String(v.to_string()));
    }
    let pkg = serde_json::json!({
        "name": pkg_name,
        "version": "0.1.0",
        "private": true,
        "type": "module",
        "scripts": {
            "dev": "vite",
            "build": "vite build",
            "preview": "vite preview"
        },
        "dependencies": deps_obj,
        "devDependencies": dev_obj
    });
    write(
        &root.join("package.json"),
        &serde_json::to_string_pretty(&pkg).map_err(|e| e.to_string())?,
    )?;
    write(
        &root.join("tsconfig.json"),
        r#"{
  "compilerOptions": {
    "target": "ES2020",
    "useDefineForClassFields": true,
    "module": "ESNext",
    "moduleResolution": "Bundler",
    "strict": true,
    "noEmit": true,
    "lib": ["ES2020", "DOM", "DOM.Iterable"],
    "skipLibCheck": true
  },
  "include": ["src"]
}
"#,
    )?;
    let safe_title = esc_html(&opts.name);
    write(
        &root.join("index.html"),
        &format!(
            "<!DOCTYPE html>\n<html lang=\"zh-CN\">\n<head>\n  <meta charset=\"UTF-8\" />\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n  <title>{}</title>\n  <style>\n    html, body {{ margin: 0; width: 100%; height: 100%; overflow: hidden; background: #0f172a; }}\n    #game-root {{ width: 100%; height: 100%; display: grid; place-items: center; }}\n    canvas {{ display: block; }}\n  </style>\n</head>\n<body>\n  <div id=\"game-root\"></div>\n  <script type=\"module\" src=\"/src/main.ts\"></script>\n</body>\n</html>\n",
            safe_title
        ),
    )?;
    write(
        &root.join("src/main.ts"),
        &minigame_main_ts(engine, &title, w, h),
    )?;
    write(
        &root.join("README.md"),
        &minigame_readme(opts, engine, orientation, platforms, platform_strategy),
    )?;
    Ok(())
}

fn minigame_readme(
    opts: &GenerateOptions,
    engine: &str,
    orientation: &str,
    platforms: &[String],
    platform_strategy: &str,
) -> String {
    let (w, h) = orientation_size(orientation);
    let platform_line = crate::game_platform::platform_line(platforms);
    let platform_section =
        crate::game_platform::markdown_section(engine, platforms, platform_strategy);
    let run = match engine {
        "godot" => format!(
            "## 启动\n\n需要本机安装 Godot 4（`godot` 命令在 PATH 中，或安装到 /Applications/Godot.app）。\n\n```bash\ngodot --path frontend\n# 用编辑器打开\ngodot --path frontend --editor\n```\n\n也可以在 Forge 代码页点「一键启动」。\n"
        ),
        "laya" => format!(
            "## 启动\n\n需要 Node.js 20+，并先安装 LayaAir CLI（参考官方 `layabox/layaair-skills` 的 `layaair-cli` 指引）：\n\n```bash\ncurl -fsSL https://raw.githubusercontent.com/layabox/layaair-cli/master/install.sh | bash && ~/.layaair/layaair install\n```\n\n然后：\n\n```bash\ncd frontend\nnpm install\n~/.layaair/layaair run -p .   # 已把 layaair 加入 PATH 时也可 npm run dev\n```\n\n也可以在 Forge 代码页点「一键启动」。构建 Web 包：`~/.layaair/layaair build web -p .`。\n"
        ),
        "talos" => format!(
            "## 启动\n\nTalos Engine 目前仅支持 Windows 10/11（x64），且处于邀请制早期访问，需先安装 Talos Hub（https://talosengine.ai/，在 Hub 里安装引擎版本）。\n\n通过 Talos Hub 打开 `frontend/`（`argus.project.json` 所在目录）即可在编辑器里 Play。命令行运行：`argus run frontend`（Hub 默认不把 `argus` 加到 PATH，PowerShell 里用 `& \"$env:LOCALAPPDATA\\Argus\\engines\\<版本>\\bin\\argus.exe\" run frontend`）。校验场景：`argus validate frontend/scenes/main.scene.json`。\n\n连接 Claude（项目内 `.mcp.json`）：在 `frontend/` 下执行 `argus-agent mcp install --for claude`，或在 Hub 里点 Connect your AI。脚本化调用 `claude -p` 时需要 `--allowedTools mcp__argus`。\n\n也可以在 Forge 代码页点「一键启动」（本机 PATH 或 Hub 默认目录里有 `argus` 时自动调用）。\n"
        ),
        _ => "## 启动\n\n```bash\nnpm install\nnpm run dev\n```\n\n打开终端提示的本地地址即可在浏览器里试玩；也可以在 Forge 代码页点「一键启动」。\n".to_string(),
    };
    format!(
        "# {} 小游戏\n\n> 引擎：{}\n> 方向：{}（{:.0}×{:.0}）\n> 发布平台：{}\n\n纯代码小游戏工程，不使用可视化编辑器；全部玩法、界面与资源代码都可以直接通过对话让 Claude 生成和修改。\n\n{}\n{}\n",
        opts.name,
        game_engine_label(engine),
        orientation_label(orientation),
        w,
        h,
        platform_line,
        run,
        platform_section.trim()
    )
}

fn generate_minigame_godot(
    dir: &Path,
    opts: &GenerateOptions,
    orientation: &str,
    platforms: &[String],
    platform_strategy: &str,
) -> Result<(), String> {
    let root = dir.join("frontend");
    fs::create_dir_all(root.join("src")).map_err(|e| format!("创建 Godot 目录失败: {}", e))?;
    let (w, h) = orientation_size(orientation);
    let handheld = if normalize_orientation(orientation) == "portrait" { 1 } else { 0 };
    let name = esc_html(&opts.name);
    write(
        &root.join("project.godot"),
        &format!(
            "; Engine configuration file.\nconfig_version=5\n\n[application]\n\nconfig/name=\"{}\"\nrun/main_scene=\"res://main.tscn\"\nconfig/features=PackedStringArray(\"4.3\", \"GL Compatibility\")\n\n[display]\n\nwindow/size/viewport_width={}\nwindow/size/viewport_height={}\nwindow/stretch/mode=\"canvas_items\"\nwindow/stretch/aspect=\"keep\"\nwindow/handheld/orientation={}\n\n[rendering]\n\nrenderer/rendering_method=\"gl_compatibility\"\n",
            name, w, h, handheld
        ),
    )?;
    write(
        &root.join("main.tscn"),
        "[gd_scene load_steps=2 format=3]\n\n[ext_resource type=\"Script\" path=\"res://src/main.gd\" id=\"1_main\"]\n\n[node name=\"Main\" type=\"Node2D\"]\nscript = ExtResource(\"1_main\")\n",
    )?;
    let title = serde_json::to_string(&opts.name).map_err(|e| e.to_string())?;
    write(
        &root.join("src/main.gd"),
        &minigame_godot_gd(&title),
    )?;
    write(
        &root.join("README.md"),
        &minigame_readme(opts, "godot", orientation, platforms, platform_strategy),
    )?;
    Ok(())
}

fn minigame_godot_gd(title: &str) -> String {
    r##"extends Node2D

const TITLE := __TITLE__
const SPEED := 280.0
const COIN_SPOTS := [Vector2(0.68, 0.28), Vector2(0.78, 0.62), Vector2(0.52, 0.78), Vector2(0.30, 0.70)]

var phase := "ready"
var score := 0
var lives := 3
var invuln := 0.0
var player_pos := Vector2.ZERO
var hazard_pos := Vector2.ZERO
var hazard_vel := Vector2(130.0, 95.0)
var coins: Array = []
var view := Vector2.ZERO

func _ready() -> void:
    view = get_viewport_rect().size
    reset_positions()
    queue_redraw()

func reset_positions() -> void:
    player_pos = Vector2(view.x * 0.25, view.y * 0.5)
    hazard_pos = Vector2(view.x * 0.75, view.y * 0.7)
    hazard_vel = Vector2(130.0, 95.0)
    coins = []
    for spot in COIN_SPOTS:
        coins.append(Vector2(view.x * spot.x, view.y * spot.y))
    score = 0
    lives = 3
    invuln = 0.0

func start_game() -> void:
    reset_positions()
    phase = "playing"
    queue_redraw()

func _unhandled_input(event: InputEvent) -> void:
    if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
        if phase != "playing":
            start_game()
    if event is InputEventKey and event.pressed and not event.echo:
        if event.keycode == KEY_R:
            start_game()
        elif (event.keycode == KEY_SPACE or event.keycode == KEY_ENTER) and phase != "playing":
            start_game()

func _process(delta: float) -> void:
    if phase != "playing":
        return
    var dir := Vector2.ZERO
    if Input.is_action_pressed("ui_left") or Input.is_key_pressed(KEY_A):
        dir.x -= 1.0
    if Input.is_action_pressed("ui_right") or Input.is_key_pressed(KEY_D):
        dir.x += 1.0
    if Input.is_action_pressed("ui_up") or Input.is_key_pressed(KEY_W):
        dir.y -= 1.0
    if Input.is_action_pressed("ui_down") or Input.is_key_pressed(KEY_S):
        dir.y += 1.0
    if dir.length() > 0.0:
        dir = dir.normalized()
    player_pos.x = clampf(player_pos.x + dir.x * SPEED * delta, 24.0, view.x - 24.0)
    player_pos.y = clampf(player_pos.y + dir.y * SPEED * delta, 96.0, view.y - 24.0)

    hazard_pos += hazard_vel * delta
    if hazard_pos.x < 24.0 or hazard_pos.x > view.x - 24.0:
        hazard_vel.x = -hazard_vel.x
    if hazard_pos.y < 96.0 or hazard_pos.y > view.y - 24.0:
        hazard_vel.y = -hazard_vel.y

    for i in range(coins.size() - 1, -1, -1):
        if player_pos.distance_to(coins[i]) < 30.0:
            coins.remove_at(i)
            score += 1
    if coins.is_empty():
        phase = "won"
    elif invuln > 0.0:
        invuln -= delta
    elif player_pos.distance_to(hazard_pos) < 36.0:
        lives -= 1
        invuln = 1.0
        player_pos = Vector2(view.x * 0.25, view.y * 0.5)
        if lives <= 0:
            phase = "lost"
    queue_redraw()

func _draw() -> void:
    draw_rect(Rect2(Vector2.ZERO, view), Color("#0f172a"))
    var font := ThemeDB.fallback_font
    draw_string(font, Vector2(24, 44), TITLE, HORIZONTAL_ALIGNMENT_LEFT, -1, 26, Color("#f8fafc"))
    draw_string(font, Vector2(24, 72), "WASD / 方向键移动 · 收集全部金币 · 躲开红色障碍", HORIZONTAL_ALIGNMENT_LEFT, -1, 13, Color("#94a3b8"))
    draw_string(font, Vector2(24, 104), "得分：%d · 生命：%d · 剩余金币：%d" % [score, lives, coins.size()], HORIZONTAL_ALIGNMENT_LEFT, -1, 18, Color("#f8fafc"))
    if phase != "ready":
        for c in coins:
            draw_circle(c, 10.0, Color("#fbbf24"))
        draw_circle(hazard_pos, 18.0, Color("#ef4444"))
        draw_circle(player_pos, 20.0, Color("#5b8cff"))
    if phase != "playing":
        draw_rect(Rect2(Vector2.ZERO, view), Color(0.06, 0.09, 0.16, 0.76))
        var headline := TITLE
        var hint := "按 空格 / 回车 开始\nWASD / 方向键移动，收集金币并躲开红色障碍"
        if phase == "won":
            headline = "胜利！得分：%d" % score
            hint = "按 R 或点击画面 再来一局"
        elif phase == "lost":
            headline = "游戏结束！得分：%d" % score
            hint = "按 R 或点击画面 再来一局"
        draw_string(font, Vector2(0, view.y * 0.42), headline, HORIZONTAL_ALIGNMENT_CENTER, view.x, 34, Color("#f8fafc"))
        draw_string(font, Vector2(0, view.y * 0.42 + 52), hint, HORIZONTAL_ALIGNMENT_CENTER, view.x, 18, Color("#cbd5e1"))
"##.replace("__TITLE__", title)
}

fn generate_minigame_laya(
    dir: &Path,
    opts: &GenerateOptions,
    orientation: &str,
    platforms: &[String],
    platform_strategy: &str,
) -> Result<(), String> {
    let root = dir.join("frontend");
    fs::create_dir_all(root.join("src")).map_err(|e| format!("创建 LayaAir 目录失败: {}", e))?;
    fs::create_dir_all(root.join("assets")).map_err(|e| format!("创建 LayaAir 资源目录失败: {}", e))?;
    fs::create_dir_all(root.join("settings")).map_err(|e| format!("创建 LayaAir 设置目录失败: {}", e))?;
    fs::create_dir_all(root.join("local")).map_err(|e| format!("创建 LayaAir 本地目录失败: {}", e))?;
    let (w, h) = orientation_size(orientation);
    let pkg_name = format!("{}-game", safe_name(&opts.name).to_lowercase());
    write(
        &root.join("project.laya"),
        "{\n  \"version\": \"3.4.0\"\n}\n",
    )?;
    let pkg = serde_json::json!({
        "name": pkg_name,
        "version": "0.1.0",
        "private": true,
        "scripts": {
            "dev": "layaair run -p .",
            "build": "layaair build web -p ."
        },
        "devDependencies": {
            "typescript": "^5.6.0"
        }
    });
    write(
        &root.join("package.json"),
        &serde_json::to_string_pretty(&pkg).map_err(|e| e.to_string())?,
    )?;
    write(
        &root.join("tsconfig.json"),
        r#"{
  "compilerOptions": {
    "module": "es6",
    "target": "es6",
    "strict": true,
    "strictNullChecks": false,
    "noEmitHelpers": true,
    "sourceMap": false,
    "experimentalDecorators": true,
    "skipLibCheck": true,
    "moduleResolution": "bundler",
    "allowSyntheticDefaultImports": true,
    "noEmitOnError": false
  },
  "include": ["src/**/*"]
}
"#,
    )?;
    let screen_mode = if normalize_orientation(orientation) == "portrait" {
        "vertical"
    } else {
        "horizontal"
    };
    write(
        &root.join("settings/PlayerSettings.json"),
        &serde_json::to_string_pretty(&serde_json::json!({
            "resolution": {
                "designWidth": w,
                "designHeight": h,
                "scaleMode": "showall",
                "screenMode": screen_mode,
                "alignH": "center",
                "alignV": "middle",
                "backgroundColor": "#0f172a"
            },
            "modules": { "laya.ui": true }
        }))
        .map_err(|e| e.to_string())?,
    )?;
    let scene_uuid = "9b931ecf-fde9-44dd-acf3-15f8dc807965";
    let script_uuid = "7bad1742-6eed-4d8d-81c0-501dc5bf03d6";
    write(
        &root.join("settings/BuildSettings.json"),
        &serde_json::to_string_pretty(&serde_json::json!({
            "name": opts.name,
            "startupScene": format!("res://{}", scene_uuid)
        }))
        .map_err(|e| e.to_string())?,
    )?;
    write(
        &root.join("settings/DimensionsSettings.json"),
        "{\n  \"dimensions\": {}\n}\n",
    )?;
    let scene = serde_json::json!({
        "_$ver": 1,
        "_$id": "lxforge01",
        "_$type": "Scene",
        "left": 0,
        "right": 0,
        "top": 0,
        "bottom": 0,
        "name": "Scene2D",
        "width": w,
        "height": h,
        "_$comp": [{
            "_$type": script_uuid,
            "scriptPath": "../src/Main.ts"
        }],
        "_$child": []
    });
    write(
        &root.join("assets/Scene.ls"),
        &serde_json::to_string_pretty(&scene).map_err(|e| e.to_string())?,
    )?;
    write(
        &root.join("assets/Scene.ls.meta"),
        &serde_json::to_string_pretty(&serde_json::json!({ "uuid": scene_uuid }))
            .map_err(|e| e.to_string())?,
    )?;
    write(
        &root.join("src/Main.ts.meta"),
        &serde_json::to_string_pretty(&serde_json::json!({ "uuid": script_uuid }))
            .map_err(|e| e.to_string())?,
    )?;
    let title = serde_json::to_string(&opts.name).map_err(|e| e.to_string())?;
    write(
        &root.join("src/Main.ts"),
        &minigame_laya_ts(&title),
    )?;
    write(
        &root.join("README.md"),
        &minigame_readme(opts, "laya", orientation, platforms, platform_strategy),
    )?;
    Ok(())
}

/// Talos Engine 工程：`argus.project.json` + `scenes/main.scene.json` +
/// `scenes/behaviors/*.ts`（TypeScript behaviours）。Talos 原生面向 AI Agent
/// （自带 MCP / CLI），目前仅支持 Windows 10/11 并需邀请制安装 Talos Hub。
fn generate_minigame_talos(
    dir: &Path,
    opts: &GenerateOptions,
    orientation: &str,
    platforms: &[String],
    platform_strategy: &str,
) -> Result<(), String> {
    let root = dir.join("frontend");
    fs::create_dir_all(root.join("scenes/behaviors"))
        .map_err(|e| format!("创建 Talos Engine 工程目录失败: {}", e))?;
    let (w, h) = orientation_size(orientation);
    let title = serde_json::to_string(&opts.name).map_err(|e| e.to_string())?;

    let slug: String = safe_name(&opts.name)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let slug = if slug.is_empty() {
        "game".to_string()
    } else {
        slug
    };
    let executable = format!("forge-{}", slug);
    let app_id = format!("dev.forge.{}", slug.replace('-', "."));
    let manifest = serde_json::json!({
        "schemaVersion": 1,
        "projectId": uuid::Uuid::new_v4().to_string(),
        "kind": "3d",
        "application": {
            "id": app_id,
            "displayName": opts.name,
            "executableName": executable,
            "version": "0.1.0"
        },
        "startupScene": "scenes/main.scene.json",
        "window": {
            "width": w as i64,
            "height": h as i64,
            "resizable": true,
            "frame": "fixed"
        }
    });
    write(
        &root.join("argus.project.json"),
        &serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
    )?;

    let scene = serde_json::json!({
        "version": 1,
        "meta": {
            "name": opts.name,
            "genre": "third-person",
            "bounds": { "min": [-12, -1, -12], "max": [12, 20, 12] },
            "budgets": { "triangles": 50000, "drawCalls": 200, "textureMB": 32, "dynamicBodies": 16 },
            "environment": { "ambient": 0.45 },
            "strings": {}
        },
        "assets": {
            "cube": { "kind": "glb", "path": "builtin:cube", "triangles": 12 }
        },
        "entities": [
            {
                "id": "camera", "name": "camera", "tags": [],
                "transform": { "position": [0, 9, 12], "rotation": [-0.3826834, 0, 0, 0.9238795], "scale": [1, 1, 1] },
                "components": [{ "type": "camera", "kind": "fixed", "fov": 60, "primary": true }]
            },
            {
                "id": "sun", "name": "sun", "tags": [],
                "transform": { "position": [0, 14, 0], "rotation": [-0.3826834, 0, 0, 0.9238795], "scale": [1, 1, 1] },
                "components": [{ "type": "light", "kind": "directional", "color": "#ffffff", "intensity": 2.5, "castShadow": true }]
            },
            {
                "id": "ground", "name": "ground", "tags": [],
                "transform": { "position": [0, -0.25, 0], "rotation": [0, 0, 0, 1], "scale": [20, 0.5, 20] },
                "components": [
                    { "type": "mesh", "asset": "cube", "color": "#1e293b" },
                    { "type": "collider", "shape": "box", "size": [1, 1, 1] },
                    { "type": "rigidbody", "kind": "static" }
                ]
            },
            {
                "id": "player", "name": "player", "tags": ["player"],
                "transform": { "position": [0, 0.4, 2], "rotation": [0, 0, 0, 1], "scale": [0.8, 0.8, 0.8] },
                "components": [
                    { "type": "mesh", "asset": "cube", "color": "#5b8cff", "castShadow": true },
                    { "type": "script", "module": "behaviors/player" }
                ]
            },
            {
                "id": "coin", "name": "coin", "tags": ["coin"],
                "transform": { "position": [2.5, 0.9, -2], "rotation": [0, 0, 0, 1], "scale": [0.6, 0.6, 0.6] },
                "components": [
                    { "type": "mesh", "asset": "cube", "color": "#fbbf24", "castShadow": true },
                    { "type": "script", "module": "behaviors/coin" }
                ]
            }
        ]
    });
    write(
        &root.join("scenes/main.scene.json"),
        &serde_json::to_string_pretty(&scene).map_err(|e| e.to_string())?,
    )?;
    write(
        &root.join("scenes/behaviors/player.ts"),
        &format!("// 玩家移动：WASD / 左摇杆（默认输入映射的 move 动作）\nconst SPEED = 6;\n\n{}", minigame_talos_player_ts()),
    )?;
    write(
        &root.join("scenes/behaviors/coin.ts"),
        &format!("// 金币：旋转 + 靠近收集（得分写日志，可继续扩展计分界面）\nconst TITLE = {};\n\n{}", title, minigame_talos_coin_ts()),
    )?;
    write(
        &root.join("README.md"),
        &minigame_readme(opts, "talos", orientation, platforms, platform_strategy),
    )?;
    Ok(())
}

fn minigame_talos_player_ts() -> String {
    r#"import type { Behavior } from "@argus/api";

const player: Behavior = {
  update(ctx, dt) {
    const input = ctx.input;
    if (!input) return;
    const move = input.axis("move");
    const forward = move[0] ?? 0;
    const right = move[1] ?? 0;
    if (Math.abs(forward) < 0.01 && Math.abs(right) < 0.01) return;
    ctx.entity.translate([right * SPEED * dt, 0, -forward * SPEED * dt]);
  },
};

export default player;
"#
    .to_string()
}

fn minigame_talos_coin_ts() -> String {
    r#"import type { Behavior } from "@argus/api";

const coin: Behavior<{ angle: number; collected: boolean }> = {
  init(ctx) {
    ctx.state.angle = 0;
    ctx.state.collected = false;
  },
  update(ctx, dt) {
    if (ctx.state.collected) return;
    ctx.state.angle = (ctx.state.angle ?? 0) + dt * 2.5;
    const half = ctx.state.angle / 2;
    ctx.entity.rotation = [0, Math.sin(half), 0, Math.cos(half)];
    const player = ctx.world.find("player");
    if (player && ctx.entity.distanceTo(player) < 1.5) {
      ctx.state.collected = true;
      ctx.entity.visible = false;
      ctx.log(`${TITLE}：金币已收集`);
    }
  },
};

export default coin;
"#
    .to_string()
}

fn minigame_laya_ts(title: &str) -> String {
    r##"// Runtime Laya global declaration for TypeScript.
declare var Laya: any;

const { regClass } = Laya;
const TITLE = __TITLE__;
const COIN_SPOTS = [[0.68, 0.28], [0.78, 0.62], [0.52, 0.78], [0.30, 0.70]];

@regClass()
export class Main extends Laya.Script {
  private W = 0;
  private H = 0;
  private player: any;
  private hazard: any;
  private coins: any[] = [];
  private hudText: any;
  private overlayText: any;
  private phase = "ready";
  private score = 0;
  private lives = 3;
  private invuln = 0;
  private hazardVx = 130;
  private hazardVy = 95;
  private keys: Record<string, boolean> = {};
  private speed = 280;

  onStart(): void {
    const stage = Laya.stage;
    this.W = stage.width;
    this.H = stage.height;
    const W = this.W;
    const H = this.H;

    const bg = new Laya.Sprite();
    bg.graphics.drawRect(0, 0, W, H, "#0f172a");
    stage.addChild(bg);

    const titleText = new Laya.Text();
    titleText.text = TITLE;
    titleText.fontSize = 26;
    titleText.color = "#f8fafc";
    titleText.pos(24, 14);
    stage.addChild(titleText);

    const tip = new Laya.Text();
    tip.text = "WASD / 方向键移动 · 收集全部金币 · 躲开红色障碍";
    tip.fontSize = 13;
    tip.color = "#94a3b8";
    tip.pos(24, 48);
    stage.addChild(tip);

    this.hudText = new Laya.Text();
    this.hudText.text = "";
    this.hudText.fontSize = 18;
    this.hudText.color = "#f8fafc";
    this.hudText.pos(24, 76);
    stage.addChild(this.hudText);

    this.hazard = new Laya.Sprite();
    this.hazard.graphics.drawCircle(0, 0, 18, "#ef4444");
    stage.addChild(this.hazard);

    for (let i = 0; i < COIN_SPOTS.length; i++) {
      const coin = new Laya.Sprite();
      coin.graphics.drawCircle(0, 0, 10, "#fbbf24");
      stage.addChild(coin);
      this.coins.push(coin);
    }

    this.player = new Laya.Sprite();
    this.player.graphics.drawCircle(0, 0, 20, "#5b8cff");
    stage.addChild(this.player);

    this.overlayText = new Laya.Text();
    this.overlayText.fontSize = 26;
    this.overlayText.color = "#f8fafc";
    this.overlayText.align = "center";
    this.overlayText.width = W;
    this.overlayText.pos(0, H * 0.38);
    stage.addChild(this.overlayText);

    stage.on(Laya.Event.KEY_DOWN, this, this.onKeyDown);
    stage.on(Laya.Event.KEY_UP, this, this.onKeyUp);
    stage.on(Laya.Event.CLICK, this, this.onStageClick);
    Laya.timer.frameLoop(1, this, this.update);
    this.showOverlay();
  }

  private resetGame(): void {
    this.phase = "playing";
    this.score = 0;
    this.lives = 3;
    this.invuln = 0;
    this.hazardVx = 130;
    this.hazardVy = 95;
    this.player.pos(this.W * 0.25, this.H * 0.5);
    this.hazard.pos(this.W * 0.75, this.H * 0.7);
    for (let i = 0; i < this.coins.length; i++) {
      this.coins[i].visible = true;
      this.coins[i].pos(this.W * COIN_SPOTS[i][0], this.H * COIN_SPOTS[i][1]);
    }
    this.overlayText.visible = false;
    this.updateHud();
  }

  private updateHud(): void {
    const left = this.coins.filter((c) => c.visible).length;
    this.hudText.text = `得分 ${this.score} · 生命 ${this.lives} · 剩余金币 ${left}`;
  }

  private showOverlay(): void {
    const body = this.phase === "ready"
      ? `${TITLE}\n\n按 空格 / 回车 / 点击 开始\nWASD / 方向键移动，收集金币并躲开红色障碍`
      : this.phase === "won"
        ? `胜利！得分：${this.score}\n\n按 R 或点击 再来一局`
        : `游戏结束！得分：${this.score}\n\n按 R 或点击 再来一局`;
    this.overlayText.text = body;
    this.overlayText.visible = true;
    this.updateHud();
  }

  private onKeyDown(e: any): void {
    const code = Number(e.keyCode);
    if ((code === 32 || code === 13) && this.phase !== "playing") {
      this.resetGame();
    }
    if (code === 82 && this.phase !== "ready") this.resetGame();
    this.keys[String(code)] = true;
  }

  private onKeyUp(e: any): void {
    this.keys[String(e.keyCode)] = false;
  }

  private onStageClick(): void {
    if (this.phase !== "playing") this.resetGame();
  }

  private update(): void {
    if (this.phase !== "playing") return;
    const W = this.W;
    const H = this.H;
    const has = (...codes: number[]) => codes.some((c) => this.keys[String(c)]);
    let dx = 0;
    let dy = 0;
    if (has(65, 37)) dx -= 1; // A / Left
    if (has(68, 39)) dx += 1; // D / Right
    if (has(87, 38)) dy -= 1; // W / Up
    if (has(83, 40)) dy += 1; // S / Down
    const len = Math.hypot(dx, dy) || 1;
    const dt = Laya.timer.delta / 1000;
    this.player.x = Math.max(24, Math.min(W - 24, this.player.x + (dx / len) * this.speed * dt));
    this.player.y = Math.max(96, Math.min(H - 24, this.player.y + (dy / len) * this.speed * dt));

    this.hazard.x += this.hazardVx * dt;
    this.hazard.y += this.hazardVy * dt;
    if (this.hazard.x < 24 || this.hazard.x > W - 24) this.hazardVx = -this.hazardVx;
    if (this.hazard.y < 96 || this.hazard.y > H - 24) this.hazardVy = -this.hazardVy;

    for (const coin of this.coins) {
      if (coin.visible && Math.hypot(coin.x - this.player.x, coin.y - this.player.y) < 30) {
        coin.visible = false;
        this.score += 1;
        this.updateHud();
      }
    }
    if (this.coins.every((c) => !c.visible)) {
      this.phase = "won";
      this.showOverlay();
      return;
    }
    if (this.invuln > 0) this.invuln -= dt;
    if (this.invuln <= 0 && Math.hypot(this.hazard.x - this.player.x, this.hazard.y - this.player.y) < 36) {
      this.lives -= 1;
      this.invuln = 1;
      this.player.pos(W * 0.25, H * 0.5);
      this.updateHud();
      if (this.lives <= 0) {
        this.phase = "lost";
        this.showOverlay();
      }
    }
  }
}
"##
    .replace("__TITLE__", title)
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 各引擎的起手示例：一个可操控的占位场景，保证生成后直接能玩，
/// 也作为 Claude 后续迭代玩法逻辑的入口文件。横屏 960×540 / 竖屏 540×960。
fn minigame_main_ts(engine: &str, title: &str, w: f64, h: f64) -> String {
    let wi = w as i64;
    let hi = h as i64;
    let src = match engine {
        "pixi" => r##"import { Application, Graphics, Text } from "pixi.js";

const TITLE = __TITLE__;
const W = __W__;
const H = __H__;

type Phase = "ready" | "playing" | "won" | "lost";

async function boot() {
  const app = new Application();
  await app.init({ width: W, height: H, background: "#0f172a", antialias: true });
  document.getElementById("game-root")!.appendChild(app.canvas);
  const fit = () => {
    const scale = Math.min(window.innerWidth / W, window.innerHeight / H);
    app.canvas.style.width = `${W * scale}px`;
    app.canvas.style.height = `${H * scale}px`;
  };
  window.addEventListener("resize", fit);
  fit();

  const titleText = new Text({ text: TITLE, style: { fill: "#f8fafc", fontSize: 26, fontWeight: "700" } });
  titleText.position.set(24, 16);
  const tip = new Text({ text: "WASD / 方向键移动 · 收集全部金币 · 躲开红色障碍", style: { fill: "#94a3b8", fontSize: 13 } });
  tip.position.set(24, 48);
  const hud = new Text({ text: "", style: { fill: "#f8fafc", fontSize: 18, fontWeight: "600" } });
  hud.position.set(24, 72);
  app.stage.addChild(titleText, tip, hud);

  const spots = [[0.68, 0.28], [0.78, 0.62], [0.52, 0.78], [0.30, 0.70]];
  const coins = spots.map(([x, y]) => {
    const g = new Graphics().circle(0, 0, 10).fill(0xfbbf24);
    g.position.set(W * x, H * y);
    return g;
  });
  const hazard = new Graphics().circle(0, 0, 18).fill(0xef4444);
  const player = new Graphics().circle(0, 0, 20).fill(0x5b8cff);
  app.stage.addChild(hazard, ...coins, player);

  const overlay = new Text({
    text: "",
    style: { fill: "#f8fafc", fontSize: 26, fontWeight: "700", align: "center", wordWrap: true, wordWrapWidth: W - 60 },
  });
  overlay.anchor.set(0.5);
  overlay.position.set(W / 2, H / 2);
  app.stage.addChild(overlay);

  let phase: Phase = "ready";
  let score = 0;
  let lives = 3;
  let invuln = 0;
  let hazardVx = 130;
  let hazardVy = 95;
  const keys = new Set<string>();

  function updateHud() {
    hud.text = `得分 ${score} · 生命 ${lives} · 剩余金币 ${coins.filter((c) => c.visible).length}`;
  }
  function showOverlay() {
    const body = phase === "ready"
      ? `${TITLE}\n\n按 空格 / 回车 / 点击 开始\nWASD / 方向键移动，收集金币并躲开红色障碍`
      : phase === "won"
        ? `胜利！得分：${score}\n\n按 R 或点击 再来一局`
        : `游戏结束！得分：${score}\n\n按 R 或点击 再来一局`;
    overlay.text = body;
    overlay.visible = true;
    updateHud();
  }
  function resetGame() {
    phase = "playing";
    score = 0;
    lives = 3;
    invuln = 0;
    hazardVx = 130;
    hazardVy = 95;
    player.position.set(W * 0.25, H * 0.5);
    hazard.position.set(W * 0.75, H * 0.7);
    coins.forEach((c, i) => {
      c.position.set(W * spots[i][0], H * spots[i][1]);
      c.visible = true;
    });
    overlay.visible = false;
    updateHud();
  }

  window.addEventListener("keydown", (e) => {
    const k = e.key.toLowerCase();
    if ((k === " " || k === "enter") && phase !== "playing") {
      e.preventDefault();
      resetGame();
    }
    if (k === "r" && phase !== "ready") resetGame();
    keys.add(k);
  });
  window.addEventListener("keyup", (e) => keys.delete(e.key.toLowerCase()));
  app.canvas.addEventListener("pointerdown", () => {
    if (phase !== "playing") resetGame();
  });

  showOverlay();
  app.ticker.add((ticker) => {
    const dt = Math.min(0.05, ticker.deltaMS / 1000);
    if (phase !== "playing") return;
    let dx = 0;
    let dy = 0;
    if (keys.has("arrowleft") || keys.has("a")) dx -= 1;
    if (keys.has("arrowright") || keys.has("d")) dx += 1;
    if (keys.has("arrowup") || keys.has("w")) dy -= 1;
    if (keys.has("arrowdown") || keys.has("s")) dy += 1;
    const len = Math.hypot(dx, dy) || 1;
    player.x = Math.max(24, Math.min(W - 24, player.x + (dx / len) * 280 * dt));
    player.y = Math.max(96, Math.min(H - 24, player.y + (dy / len) * 280 * dt));

    hazard.x += hazardVx * dt;
    hazard.y += hazardVy * dt;
    if (hazard.x < 24 || hazard.x > W - 24) hazardVx = -hazardVx;
    if (hazard.y < 96 || hazard.y > H - 24) hazardVy = -hazardVy;

    for (const c of coins) {
      if (c.visible && Math.hypot(c.x - player.x, c.y - player.y) < 30) {
        c.visible = false;
        score += 1;
        updateHud();
      }
    }
    if (coins.every((c) => !c.visible)) {
      phase = "won";
      showOverlay();
      return;
    }
    if (invuln > 0) invuln -= dt;
    if (invuln <= 0 && Math.hypot(hazard.x - player.x, hazard.y - player.y) < 36) {
      lives -= 1;
      invuln = 1;
      player.position.set(W * 0.25, H * 0.5);
      updateHud();
      if (lives <= 0) {
        phase = "lost";
        showOverlay();
      }
    }
  });
}

void boot();
"##.to_string(),
        "three" => r##"import * as THREE from "three";

const TITLE = __TITLE__;
const W = __W__;
const H = __H__;
const root = document.getElementById("game-root")!;

const hud = document.createElement("div");
hud.style.cssText = "position:fixed;left:24px;top:20px;color:#f8fafc;font:700 22px system-ui,sans-serif;pointer-events:none";
document.body.appendChild(hud);
const tip = document.createElement("div");
tip.textContent = "WASD / 方向键移动 · 收集全部金币 · 躲开红色障碍立方";
tip.style.cssText = "position:fixed;left:24px;top:54px;color:#94a3b8;font:13px system-ui,sans-serif;pointer-events:none";
document.body.appendChild(tip);
const overlay = document.createElement("div");
overlay.style.cssText = "position:fixed;inset:0;display:flex;align-items:center;justify-content:center;text-align:center;white-space:pre-line;color:#f8fafc;font:700 24px/1.6 system-ui,sans-serif;background:rgba(15,23,42,.72);padding:24px;box-sizing:border-box";
document.body.appendChild(overlay);

const scene = new THREE.Scene();
scene.background = new THREE.Color(0x0f172a);
const camera = new THREE.PerspectiveCamera(55, window.innerWidth / window.innerHeight, 0.1, 100);
const portrait = H > W;
camera.position.set(0, portrait ? 8.6 : 6.4, portrait ? 9.0 : 6.4);
camera.lookAt(0, 0, 0);

// AAA 渲染管线（按玩法设计卡第 8 节）：ACES 色调映射 + PBR 材质 + 阴影 + 环境光照
const renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
renderer.setSize(window.innerWidth, window.innerHeight);
renderer.outputColorSpace = THREE.SRGBColorSpace;
renderer.toneMapping = THREE.ACESFilmicToneMapping;
renderer.toneMappingExposure = 1.1;
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = THREE.PCFSoftShadowMap;
root.appendChild(renderer.domElement);

// 环境光照：程序生成环境贴图（离线可用、无需联网 HDRI）；有本地 .hdr 时可替换为 RGBELoader
const pmrem = new THREE.PMREMGenerator(renderer);
scene.environment = pmrem.fromScene(new THREE.RoomEnvironment(), 0.04).texture;
scene.background = new THREE.Color(0x0f172a);
scene.fog = new THREE.FogExp2(0x0f172a, 0.035);

const hemi = new THREE.HemisphereLight(0xbcd4ff, 0x1b2436, 0.55);
scene.add(hemi);
const light = new THREE.DirectionalLight(0xfff2dd, 2.4);
light.position.set(4, 8, 3);
light.castShadow = true;
light.shadow.mapSize.set(1024, 1024);
light.shadow.camera.near = 1;
light.shadow.camera.far = 30;
light.shadow.camera.left = -7;
light.shadow.camera.right = 7;
light.shadow.camera.top = 7;
light.shadow.camera.bottom = -7;
light.shadow.bias = -0.0005;
scene.add(light);

const ground = new THREE.Mesh(
  new THREE.PlaneGeometry(12, 12),
  new THREE.MeshStandardMaterial({ color: 0x1e293b, roughness: 0.85, metalness: 0.05 })
);
ground.rotation.x = -Math.PI / 2;
ground.position.y = -0.6;
ground.receiveShadow = true;
scene.add(ground);

// 接触阴影：贴地暗斑，补足实时投影的柔和接触感
const shadowMat = new THREE.MeshBasicMaterial({ color: 0x000000, transparent: true, opacity: 0.28, depthWrite: false });
const blob = (r: number) => {
  const m = new THREE.Mesh(new THREE.CircleGeometry(r, 24), shadowMat);
  m.rotation.x = -Math.PI / 2;
  m.position.y = -0.59;
  scene.add(m);
  return m;
};
const playerShadow = blob(0.5);
const hazardShadow = blob(0.42);
const coinShadowGeo = new THREE.CircleGeometry(0.26, 20);

const player = new THREE.Mesh(
  new THREE.BoxGeometry(0.9, 0.9, 0.9),
  new THREE.MeshStandardMaterial({ color: 0x5b8cff, metalness: 0.35, roughness: 0.32 })
);
player.castShadow = true;
scene.add(player);

const hazard = new THREE.Mesh(
  new THREE.SphereGeometry(0.55, 24, 24),
  new THREE.MeshStandardMaterial({ color: 0xef4444, metalness: 0.2, roughness: 0.25, emissive: 0x550000 })
);
hazard.position.y = 0.05;
hazard.castShadow = true;
scene.add(hazard);

const spots = [
  new THREE.Vector3(2.8, 0, -2.8),
  new THREE.Vector3(-2.8, 0, -2.8),
  new THREE.Vector3(3.2, 0, 2.6),
  new THREE.Vector3(-2.4, 0, 2.8),
];
const coinGeo = new THREE.BoxGeometry(0.55, 0.55, 0.55);
const coinMat = new THREE.MeshStandardMaterial({ color: 0xfbbf24, metalness: 0.75, roughness: 0.22 });
const coins = spots.map((p) => {
  const m = new THREE.Mesh(coinGeo, coinMat);
  m.position.copy(p);
  m.castShadow = true;
  scene.add(m);
  const s = new THREE.Mesh(coinShadowGeo, shadowMat);
  s.rotation.x = -Math.PI / 2;
  s.position.set(p.x, -0.59, p.z);
  scene.add(s);
  m.userData.shadow = s;
  return m;
});

const keys = new Set<string>();
let phase: "ready" | "playing" | "won" | "lost" = "ready";
let score = 0;
let lives = 3;
let invuln = 0;
let hazardVx = 2.4;
let hazardVz = 1.8;

function updateHud() {
  hud.textContent = `${TITLE}　得分 ${score} · 生命 ${lives} · 剩余金币 ${coins.filter((c) => c.visible).length}`;
}
function showOverlay() {
  overlay.textContent = phase === "ready"
    ? `${TITLE}\n\n按 空格 / 回车 / 点击 开始\nWASD / 方向键移动，收集金币并躲开红色障碍`
    : phase === "won"
      ? `胜利！得分：${score}\n\n按 R 或点击 再来一局`
      : `游戏结束！得分：${score}\n\n按 R 或点击 再来一局`;
  overlay.style.display = "flex";
  updateHud();
}
function resetGame() {
  phase = "playing";
  score = 0;
  lives = 3;
  invuln = 0;
  hazardVx = 2.4;
  hazardVz = 1.8;
  player.position.set(0, 0, 0);
  hazard.position.set(3.4, 0.05, 3.2);
  coins.forEach((c, i) => {
    c.position.copy(spots[i]);
    c.visible = true;
    if (c.userData.shadow) c.userData.shadow.visible = true;
  });
  overlay.style.display = "none";
  updateHud();
}

window.addEventListener("keydown", (e) => {
  const k = e.key.toLowerCase();
  if ((k === " " || k === "enter") && phase !== "playing") {
    e.preventDefault();
    resetGame();
  }
  if (k === "r" && phase !== "ready") resetGame();
  keys.add(k);
});
window.addEventListener("keyup", (e) => keys.delete(e.key.toLowerCase()));
window.addEventListener("pointerdown", () => {
  if (phase !== "playing") resetGame();
});
window.addEventListener("resize", () => {
  camera.aspect = window.innerWidth / window.innerHeight;
  camera.updateProjectionMatrix();
  renderer.setSize(window.innerWidth, window.innerHeight);
});

showOverlay();
let last = performance.now();
function animate(now: number) {
  requestAnimationFrame(animate);
  const dt = Math.min(0.05, (now - last) / 1000);
  last = now;
  if (phase === "playing") {
    let dx = 0;
    let dz = 0;
    if (keys.has("arrowleft") || keys.has("a")) dx -= 1;
    if (keys.has("arrowright") || keys.has("d")) dx += 1;
    if (keys.has("arrowup") || keys.has("w")) dz -= 1;
    if (keys.has("arrowdown") || keys.has("s")) dz += 1;
    const len = Math.hypot(dx, dz) || 1;
    player.position.x = THREE.MathUtils.clamp(player.position.x + (dx / len) * 3.6 * dt, -4.5, 4.5);
    player.position.z = THREE.MathUtils.clamp(player.position.z + (dz / len) * 3.6 * dt, -4.5, 4.5);
    player.rotation.y += dt * 0.8;

    hazard.position.x += hazardVx * dt;
    hazard.position.z += hazardVz * dt;
    if (hazard.position.x < -4.2 || hazard.position.x > 4.2) hazardVx = -hazardVx;
    if (hazard.position.z < -4.2 || hazard.position.z > 4.2) hazardVz = -hazardVz;

    for (const c of coins) {
      if (c.visible && Math.hypot(c.position.x - player.position.x, c.position.z - player.position.z) < 0.85) {
        c.visible = false;
        if (c.userData.shadow) c.userData.shadow.visible = false;
        score += 1;
        updateHud();
      }
    }
    // 接触阴影跟随角色 / 障碍，并随高度略微缩小
    playerShadow.position.set(player.position.x, -0.59, player.position.z);
    const ps = 0.5 * (1 - Math.min(0.35, Math.max(0, player.position.y) * 0.3));
    playerShadow.scale.setScalar(ps / 0.5);
    hazardShadow.position.set(hazard.position.x, -0.59, hazard.position.z);
    const hs = 0.42 * (1 - Math.min(0.4, Math.abs(hazard.position.y) * 0.25));
    hazardShadow.scale.setScalar(hs / 0.42);
    if (coins.every((c) => !c.visible)) {
      phase = "won";
      showOverlay();
    } else {
      if (invuln > 0) invuln -= dt;
      if (invuln <= 0 && Math.hypot(hazard.position.x - player.position.x, hazard.position.z - player.position.z) < 1.05) {
        lives -= 1;
        invuln = 1;
        player.position.set(0, 0, 0);
        updateHud();
        if (lives <= 0) {
          phase = "lost";
          showOverlay();
        }
      }
    }
  }
  renderer.render(scene, camera);
}
requestAnimationFrame(animate);
"##.to_string(),
        "canvas" => r##"// 原生 Canvas 2D + TypeScript，零运行时依赖。玩法逻辑直接写在这里。
const TITLE = __TITLE__;
const W = __W__;
const H = __H__;

const canvas = document.createElement("canvas");
const ctx = canvas.getContext("2d")!;
document.getElementById("game-root")!.appendChild(canvas);

type Phase = "ready" | "playing" | "won" | "lost";
const COIN_SPOTS = [
  [0.68, 0.28],
  [0.78, 0.62],
  [0.52, 0.78],
  [0.30, 0.70],
] as const;

const state = {
  phase: "ready" as Phase,
  score: 0,
  lives: 3,
  invuln: 0,
  player: { x: W * 0.25, y: H * 0.5, r: 20 },
  coins: [] as { x: number; y: number; taken: boolean }[],
  hazard: { x: W * 0.75, y: H * 0.7, r: 18, vx: 130, vy: 95 },
};

function resize() {
  const scale = Math.min(window.innerWidth / W, window.innerHeight / H);
  canvas.width = W;
  canvas.height = H;
  canvas.style.width = `${W * scale}px`;
  canvas.style.height = `${H * scale}px`;
}
window.addEventListener("resize", resize);
resize();

const keys = new Set<string>();
function resetGame() {
  state.phase = "playing";
  state.score = 0;
  state.lives = 3;
  state.invuln = 0;
  state.player.x = W * 0.25;
  state.player.y = H * 0.5;
  state.coins = COIN_SPOTS.map(([x, y]) => ({ x: W * x, y: H * y, taken: false }));
  state.hazard.x = W * 0.75;
  state.hazard.y = H * 0.7;
  state.hazard.vx = 130;
  state.hazard.vy = 95;
}

window.addEventListener("keydown", (e) => {
  const k = e.key.toLowerCase();
  if ((k === " " || k === "enter") && state.phase !== "playing") {
    e.preventDefault();
    resetGame();
  }
  if (k === "r" && state.phase !== "ready") resetGame();
  keys.add(k);
});
window.addEventListener("keyup", (e) => keys.delete(e.key.toLowerCase()));
canvas.addEventListener("pointerdown", () => {
  if (state.phase !== "playing") resetGame();
});
resetGame();
state.phase = "ready";

let last = performance.now();
function frame(now: number) {
  const dt = Math.min(0.05, (now - last) / 1000);
  last = now;

  if (state.phase === "playing") {
    let dx = 0;
    let dy = 0;
    if (keys.has("arrowleft") || keys.has("a")) dx -= 1;
    if (keys.has("arrowright") || keys.has("d")) dx += 1;
    if (keys.has("arrowup") || keys.has("w")) dy -= 1;
    if (keys.has("arrowdown") || keys.has("s")) dy += 1;
    const len = Math.hypot(dx, dy) || 1;
    state.player.x = Math.max(24, Math.min(W - 24, state.player.x + (dx / len) * 280 * dt));
    state.player.y = Math.max(96, Math.min(H - 24, state.player.y + (dy / len) * 280 * dt));

    const hz = state.hazard;
    hz.x += hz.vx * dt;
    hz.y += hz.vy * dt;
    if (hz.x < 24 || hz.x > W - 24) hz.vx = -hz.vx;
    if (hz.y < 96 || hz.y > H - 24) hz.vy = -hz.vy;

    for (const c of state.coins) {
      if (!c.taken && Math.hypot(c.x - state.player.x, c.y - state.player.y) < 30) {
        c.taken = true;
        state.score += 1;
      }
    }
    if (state.coins.every((c) => c.taken)) {
      state.phase = "won";
    } else {
      if (state.invuln > 0) state.invuln -= dt;
      if (state.invuln <= 0 && Math.hypot(hz.x - state.player.x, hz.y - state.player.y) < 36) {
        state.lives -= 1;
        state.invuln = 1;
        state.player.x = W * 0.25;
        state.player.y = H * 0.5;
        if (state.lives <= 0) state.phase = "lost";
      }
    }
  }

  ctx.fillStyle = "#0f172a";
  ctx.fillRect(0, 0, W, H);
  ctx.fillStyle = "#f8fafc";
  ctx.font = "700 26px system-ui, sans-serif";
  ctx.fillText(TITLE, 24, 46);
  ctx.fillStyle = "#94a3b8";
  ctx.font = "13px system-ui, sans-serif";
  ctx.fillText("WASD / 方向键移动 · 收集全部金币 · 躲开红色障碍", 24, 72);
  ctx.fillStyle = "#f8fafc";
  ctx.font = "600 18px system-ui, sans-serif";
  const left = state.coins.filter((c) => !c.taken).length;
  ctx.fillText(`得分 ${state.score} · 生命 ${state.lives} · 剩余金币 ${left}`, 24, 102);

  if (state.phase !== "ready") {
    ctx.fillStyle = "#fbbf24";
    for (const c of state.coins) {
      if (c.taken) continue;
      ctx.beginPath();
      ctx.arc(c.x, c.y, 10, 0, Math.PI * 2);
      ctx.fill();
    }
    ctx.fillStyle = "#ef4444";
    ctx.beginPath();
    ctx.arc(state.hazard.x, state.hazard.y, state.hazard.r, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = "#5b8cff";
    ctx.beginPath();
    ctx.arc(state.player.x, state.player.y, state.player.r, 0, Math.PI * 2);
    ctx.fill();
  }

  if (state.phase !== "playing") {
    ctx.fillStyle = "rgba(15, 23, 42, 0.76)";
    ctx.fillRect(0, 0, W, H);
    ctx.textAlign = "center";
    ctx.fillStyle = "#f8fafc";
    ctx.font = "700 32px system-ui, sans-serif";
    const headline = state.phase === "ready" ? TITLE : state.phase === "won" ? `胜利！得分：${state.score}` : `游戏结束！得分：${state.score}`;
    ctx.fillText(headline, W / 2, H / 2 - 20);
    ctx.font = "18px system-ui, sans-serif";
    ctx.fillStyle = "#cbd5e1";
    const hint = state.phase === "ready"
      ? "按 空格 / 回车 / 点击 开始\nWASD / 方向键移动，收集金币并躲开红色障碍"
      : "按 R 或点击 再来一局";
    hint.split("\n").forEach((line, i) => ctx.fillText(line, W / 2, H / 2 + 26 + i * 28));
    ctx.textAlign = "start";
  }
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
"##.to_string(),
        _ => r##"import Phaser from "phaser";

const TITLE = __TITLE__;
const W = __W__;
const H = __H__;
const COIN_SPOTS = [[0.68, 0.28], [0.78, 0.62], [0.52, 0.78], [0.30, 0.70]];

class MainScene extends Phaser.Scene {
  private player!: Phaser.GameObjects.Arc;
  private hazard!: Phaser.GameObjects.Arc;
  private coins: Phaser.GameObjects.Arc[] = [];
  private cursors!: Phaser.Types.Input.Keyboard.CursorKeys;
  private wasd!: Record<"W" | "A" | "S" | "D", Phaser.Input.Keyboard.Key>;
  private hud!: Phaser.GameObjects.Text;
  private overlay!: Phaser.GameObjects.Text;
  private phase: "ready" | "playing" | "won" | "lost" = "ready";
  private score = 0;
  private lives = 3;
  private invuln = 0;
  private hazardVx = 130;
  private hazardVy = 95;

  constructor() {
    super("main");
  }

  create() {
    this.add.rectangle(W / 2, H / 2, W, H, 0x0f172a);
    this.hud = this.add.text(24, 20, "", { fontSize: "20px", color: "#f8fafc", fontStyle: "bold" });
    this.add.text(24, 52, "WASD / 方向键移动 · 收集全部金币 · 躲开红色障碍", { fontSize: "13px", color: "#94a3b8" });
    this.hazard = this.add.circle(W * 0.75, H * 0.7, 18, 0xef4444);
    this.coins = COIN_SPOTS.map(([x, y]) => this.add.circle(W * x, H * y, 10, 0xfbbf24));
    this.player = this.add.circle(W * 0.25, H * 0.5, 20, 0x5b8cff);
    this.overlay = this.add
      .text(W / 2, H / 2, "", { fontSize: "26px", color: "#f8fafc", align: "center", fontStyle: "bold", wordWrap: { width: W - 80 } })
      .setOrigin(0.5);

    this.cursors = this.input.keyboard!.createCursorKeys();
    this.wasd = this.input.keyboard!.addKeys("W,A,S,D") as Record<"W" | "A" | "S" | "D", Phaser.Input.Keyboard.Key>;
    const start = () => {
      if (this.phase !== "playing") this.resetGame();
    };
    this.input.keyboard!.on("keydown-SPACE", start);
    this.input.keyboard!.on("keydown-ENTER", start);
    this.input.keyboard!.on("keydown-R", () => this.resetGame());
    this.input.on("pointerdown", start);
    this.showOverlay();
  }

  private updateHud() {
    const left = this.coins.filter((c) => c.visible).length;
    this.hud.setText(`得分 ${this.score} · 生命 ${this.lives} · 剩余金币 ${left}`);
  }

  private showOverlay() {
    const body = this.phase === "ready"
      ? `${TITLE}\n\n按 空格 / 回车 / 点击 开始\nWASD / 方向键移动，收集金币并躲开红色障碍`
      : this.phase === "won"
        ? `胜利！得分：${this.score}\n\n按 R 或点击 再来一局`
        : `游戏结束！得分：${this.score}\n\n按 R 或点击 再来一局`;
    this.overlay.setText(body).setVisible(true);
    this.updateHud();
  }

  private resetGame() {
    this.phase = "playing";
    this.score = 0;
    this.lives = 3;
    this.invuln = 0;
    this.hazardVx = 130;
    this.hazardVy = 95;
    this.player.setPosition(W * 0.25, H * 0.5);
    this.hazard.setPosition(W * 0.75, H * 0.7);
    this.coins.forEach((c, i) => c.setPosition(W * COIN_SPOTS[i][0], H * COIN_SPOTS[i][1]).setVisible(true));
    this.overlay.setVisible(false);
    this.updateHud();
  }

  update(_time: number, delta: number) {
    if (this.phase !== "playing") return;
    const dt = delta / 1000;
    const speed = 280 * dt;
    let dx = 0;
    let dy = 0;
    if (this.cursors.left.isDown || this.wasd.A.isDown) dx -= 1;
    if (this.cursors.right.isDown || this.wasd.D.isDown) dx += 1;
    if (this.cursors.up.isDown || this.wasd.W.isDown) dy -= 1;
    if (this.cursors.down.isDown || this.wasd.S.isDown) dy += 1;
    const len = Math.hypot(dx, dy) || 1;
    this.player.x = Phaser.Math.Clamp(this.player.x + (dx / len) * speed, 24, W - 24);
    this.player.y = Phaser.Math.Clamp(this.player.y + (dy / len) * speed, 96, H - 24);

    this.hazard.x += this.hazardVx * dt;
    this.hazard.y += this.hazardVy * dt;
    if (this.hazard.x < 24 || this.hazard.x > W - 24) this.hazardVx = -this.hazardVx;
    if (this.hazard.y < 96 || this.hazard.y > H - 24) this.hazardVy = -this.hazardVy;

    for (const c of this.coins) {
      if (c.visible && Phaser.Math.Distance.Between(c.x, c.y, this.player.x, this.player.y) < 30) {
        c.setVisible(false);
        this.score += 1;
        this.updateHud();
      }
    }
    if (this.coins.every((c) => !c.visible)) {
      this.phase = "won";
      this.showOverlay();
      return;
    }
    if (this.invuln > 0) this.invuln -= delta;
    if (this.invuln <= 0 && Phaser.Math.Distance.Between(this.hazard.x, this.hazard.y, this.player.x, this.player.y) < 36) {
      this.lives -= 1;
      this.invuln = 1000;
      this.player.setPosition(W * 0.25, H * 0.5);
      this.updateHud();
      if (this.lives <= 0) {
        this.phase = "lost";
        this.showOverlay();
      }
    }
  }
}

const config: Phaser.Types.Core.GameConfig = {
  type: Phaser.AUTO,
  width: W,
  height: H,
  parent: "game-root",
  backgroundColor: "#0f172a",
  scale: { mode: Phaser.Scale.FIT, autoCenter: Phaser.Scale.CENTER_BOTH },
  scene: [MainScene],
};

new Phaser.Game(config);
"##.to_string(),
    };
    src.replace("__TITLE__", title)
        .replace("__W__", &wi.to_string())
        .replace("__H__", &hi.to_string())
}

/// 微信原生小程序。不引入 npm 构建，开发者工具直接打开 `miniprogram/` 即可运行。
fn generate_miniprogram(dir: &Path, opts: &GenerateOptions) -> Result<(), String> {
    let root = dir.join("miniprogram");
    let name = &opts.name;
    write(
        &root.join("project.config.json"),
        &format!(
            r#"{{
  "description": "{}",
  "projectname": "{}",
  "appid": "touristappid",
  "miniprogramRoot": "./",
  "compileType": "miniprogram",
  "setting": {{
    "urlCheck": false,
    "es6": true,
    "enhance": true,
    "postcss": true,
    "minified": true
  }}
}}
"#,
            opts.description,
            safe_name(name)
        ),
    )?;
    write(
        &root.join("app.json"),
        r##"{
  "pages": ["pages/index/index", "pages/list/list"],
  "window": {
    "navigationBarTitleText": "Forge",
    "navigationBarBackgroundColor": "#ffffff",
    "navigationBarTextStyle": "black",
    "backgroundColor": "#f5f6f8"
  },
  "tabBar": {
    "color": "#8b94a7",
    "selectedColor": "#5b8cff",
    "backgroundColor": "#ffffff",
    "list": [
      { "pagePath": "pages/index/index", "text": "首页" },
      { "pagePath": "pages/list/list", "text": "列表" }
    ]
  },
  "sitemapLocation": "sitemap.json",
  "style": "v2"
}
"##,
    )?;
    write(&root.join("sitemap.json"), r#"{ "desc": "关于本文件的更多信息，请参考文档 https://developers.weixin.qq.com/miniprogram/dev/framework/sitemap.html", "rules": [{ "action": "allow", "page": "*" }] }"#)?;
    write(
        &root.join("app.js"),
        &format!(
            "App({{\n  globalData: {{ project: '{}' }},\n  onLaunch() {{}}\n}})\n",
            name
        ),
    )?;
    write(
        &root.join("app.wxss"),
        "page { background: #f5f6f8; font-family: -apple-system, \"PingFang SC\", sans-serif; }\n.container { padding: 24rpx; }\n.card { background: #fff; border-radius: 16rpx; padding: 24rpx; margin-bottom: 20rpx; }\n",
    )?;
    write(
        &root.join("pages/index/index.json"),
        r#"{ "navigationBarTitleText": "首页", "usingComponents": {} }"#,
    )?;
    write(
        &root.join("pages/index/index.js"),
        &format!(
            "Page({{\n  data: {{\n    title: '{}',\n    desc: '{}'\n  }}\n}})\n",
            name, opts.description
        ),
    )?;
    write(
        &root.join("pages/index/index.wxml"),
        "<view class=\"container\">\n  <view class=\"card\">\n    <text style=\"font-size:36rpx;font-weight:600\">{{title}}</text>\n    <view style=\"color:#8b94a7;margin-top:12rpx\">{{desc}}</view>\n  </view>\n</view>\n",
    )?;
    write(&root.join("pages/index/index.wxss"), ".card { min-height: 160rpx; }\n")?;
    write(
        &root.join("pages/list/list.json"),
        r#"{ "navigationBarTitleText": "列表", "usingComponents": {} }"#,
    )?;
    write(
        &root.join("pages/list/list.js"),
        "Page({\n  data: { items: [1, 2, 3, 4, 5] }\n})\n",
    )?;
    write(
        &root.join("pages/list/list.wxml"),
        "<view class=\"container\">\n  <view class=\"card\" wx:for=\"{{items}}\" wx:key=\"*this\">\n    <text>列表项 {{item}}</text>\n  </view>\n</view>\n",
    )?;
    write(&root.join("pages/list/list.wxss"), ".card { min-height: 96rpx; }\n")
}

/// uni-app 工程：HBuilderX 可直接打开 `uniapp/`；用 CLI 时把 pages/ 与 pages.json 拷过去即可。
/// 不生成 package.json —— 手写 @dcloudio 的版本号只会写出一个装不上的工程。
fn generate_uniapp(dir: &Path, opts: &GenerateOptions) -> Result<(), String> {
    let root = dir.join("uniapp");
    write(
        &root.join("pages.json"),
        &format!(
            r##"{{
  "pages": [
    {{ "path": "pages/index/index", "style": {{ "navigationBarTitleText": "首页" }} }},
    {{ "path": "pages/list/list", "style": {{ "navigationBarTitleText": "列表" }} }}
  ],
  "globalStyle": {{
    "navigationBarTextStyle": "black",
    "navigationBarTitleText": "{}",
    "navigationBarBackgroundColor": "#ffffff",
    "backgroundColor": "#f5f6f8"
  }},
  "tabBar": {{
    "color": "#8b94a7",
    "selectedColor": "#5b8cff",
    "backgroundColor": "#ffffff",
    "list": [
      {{ "pagePath": "pages/index/index", "text": "首页" }},
      {{ "pagePath": "pages/list/list", "text": "列表" }}
    ]
  }}
}}
"##,
            opts.name
        ),
    )?;
    write(
        &root.join("manifest.json"),
        &format!(
            r#"{{
  "name": "{}",
  "appid": "",
  "description": "{}",
  "versionName": "1.0.0",
  "versionCode": "100",
  "transformPx": false,
  "app-plus": {{ "usingComponents": true, "nvueStyleCompiler": "uni-app", "compilerVersion": 3 }},
  "h5": {{ "router": {{ "mode": "hash" }}, "title": "{}" }},
  "mp-weixin": {{ "appid": "", "setting": {{ "urlCheck": false }}, "usingComponents": true }},
  "vueVersion": "3"
}}
"#,
            opts.name, opts.description, opts.name
        ),
    )?;
    write(
        &root.join("main.js"),
        "import App from './App'\nimport { createSSRApp } from 'vue'\n\nexport function createApp() {\n  const app = createSSRApp(App)\n  return { app }\n}\n",
    )?;
    write(
        &root.join("App.vue"),
        &format!(
            "<script>\nexport default {{\n  onLaunch() {{\n    console.log('{} launched')\n  }}\n}}\n</script>\n\n<style>\npage {{ background: #f5f6f8; }}\n</style>\n",
            opts.name
        ),
    )?;
    write(&root.join("uni.scss"), "/* 全局 scss 变量，uni-app 会自动注入 */\n$uni-color-primary: #5b8cff;\n")?;
    write(
        &root.join("pages/index/index.vue"),
        &format!(
            "<template>\n  <view class=\"page\">\n    <view class=\"card\">\n      <text class=\"title\">{}</text>\n      <text class=\"desc\">{}</text>\n    </view>\n  </view>\n</template>\n\n<script>\nexport default {{\n  data() {{\n    return {{}}\n  }}\n}}\n</script>\n\n<style scoped>\n.page {{ padding: 24rpx; }}\n.card {{ background: #fff; border-radius: 16rpx; padding: 24rpx; }}\n.title {{ font-size: 36rpx; font-weight: 600; }}\n.desc {{ display: block; margin-top: 12rpx; color: #8b94a7; font-size: 26rpx; }}\n</style>\n",
            opts.name, opts.description
        ),
    )?;
    write(
        &root.join("pages/list/list.vue"),
        "<template>\n  <view class=\"page\">\n    <view class=\"card\" v-for=\"i in items\" :key=\"i\">列表项 {{ i }}</view>\n  </view>\n</template>\n\n<script>\nexport default {\n  data() {\n    return { items: [1, 2, 3, 4, 5] }\n  }\n}\n</script>\n\n<style scoped>\n.page { padding: 24rpx; }\n.card { background: #fff; border-radius: 12rpx; padding: 24rpx; margin-bottom: 16rpx; }\n</style>\n",
    )
}

// ---------------- 后端 ----------------

/// 数据库脚手架参数。默认 MySQL，但被显式指定成别的库时不能还生成 MySQL 的驱动与连接串。
struct DbSpec {
    /// Python(SQLAlchemy) 连接串
    py_url: String,
    /// Python 侧要装的驱动
    py_driver: String,
    /// Node 连接串
    node_url: String,
    /// Node 侧要装的驱动
    node_driver: String,
    jdbc_url: String,
    jdbc_driver: &'static str,
    maven_group: &'static str,
    maven_artifact: &'static str,
}

/// 目前脚手架支持的数据库。新增一种库要同时改三套后端的驱动与连接串，
/// 所以宁可在这里明确报错，也不要生成一个连不上的工程。
pub const SUPPORTED_DBS: [&str; 2] = [DB_MYSQL, "postgres"];

fn db_spec(db: &str, name: &str) -> DbSpec {
    match db {
        "postgres" => DbSpec {
            py_url: format!("postgresql+psycopg2://postgres:password@127.0.0.1:5432/{}", name),
            py_driver: "psycopg2-binary==2.9.9\n".into(),
            node_url: format!("postgresql://postgres:password@127.0.0.1:5432/{}", name),
            node_driver: "pg".into(),
            jdbc_url: format!("jdbc:postgresql://127.0.0.1:5432/{}", name),
            jdbc_driver: "org.postgresql.Driver",
            maven_group: "org.postgresql",
            maven_artifact: "postgresql",
        },
        // 默认也兜底成 MySQL：新项目只会在选了后端又没指定库时走到这里
        _ => DbSpec {
            py_url: format!("mysql+pymysql://root:password@127.0.0.1:3306/{}?charset=utf8mb4", name),
            py_driver: "pymysql==1.1.1\n".into(),
            node_url: format!("mysql://root:password@127.0.0.1:3306/{}", name),
            node_driver: "mysql2".into(),
            jdbc_url: format!(
                "jdbc:mysql://127.0.0.1:3306/{}?useUnicode=true&characterEncoding=utf8&serverTimezone=Asia/Shanghai",
                name
            ),
            jdbc_driver: "com.mysql.cj.jdbc.Driver",
            maven_group: "com.mysql",
            maven_artifact: "mysql-connector-j",
        },
    }
}

fn generate_backend(
    dir: &Path,
    opts: &GenerateOptions,
    backend: &str,
    database: &str,
) -> Result<(), String> {
    if backend == "none" {
        return Ok(());
    }
    let backend_dir = dir.join("backend");
    fs::create_dir_all(&backend_dir).ok();
    let dbname = db_name(&opts.name);
    let db = if database.trim().is_empty() { DB_MYSQL } else { database.trim() };
    let spec = db_spec(db, &dbname);

    match backend {
        "python-fastapi" => {
            write(
                &backend_dir.join("requirements.txt"),
                &format!(
                    "fastapi==0.115.0\nuvicorn==0.30.0\npydantic==2.9.0\nsqlalchemy==2.0.35\npython-dotenv==1.0.1\n{}",
                    spec.py_driver
                ),
            )?;
            write(
                &backend_dir.join("main.py"),
                &format!(
                    "from fastapi import FastAPI\nfrom fastapi.middleware.cors import CORSMiddleware\n\nimport db\n\napp = FastAPI(title=\"{}\")\napp.add_middleware(\n    CORSMiddleware,\n    allow_origins=[\"*\"],\n    allow_methods=[\"*\"],\n    allow_headers=[\"*\"],\n)\n\n\n@app.get(\"/api/health\")\ndef health():\n    return {{\"status\": \"ok\", \"project\": \"{}\", \"db\": db.dialect()}}\n",
                    opts.name, opts.name
                ),
            )?;
            write(
                &backend_dir.join("db.py"),
                &format!(
                    "import os\n\nfrom sqlalchemy import create_engine, text\n\n# 默认 {}；改 DATABASE_URL 即可换库\nDEFAULT_URL = \"{}\"\nDATABASE_URL = os.getenv(\"DATABASE_URL\", DEFAULT_URL)\n\nengine = create_engine(DATABASE_URL, pool_pre_ping=True, future=True)\n\n\ndef dialect():\n    return engine.dialect.name\n\n\ndef ping():\n    with engine.connect() as conn:\n        conn.execute(text(\"SELECT 1\"))\n",
                    db.to_uppercase(),
                    spec.py_url
                ),
            )?;
            write(
                &backend_dir.join(".env.example"),
                &format!("DATABASE_URL={}\n", spec.py_url),
            )?;
        }
        "java-spring" => {
            let base = backend_dir.join("src/main/java/com/forge/app");
            write(
                &backend_dir.join("pom.xml"),
                &format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0"
         xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
         xsi:schemaLocation="http://maven.apache.org/POM/4.0.0 https://maven.apache.org/xsd/maven-4.0.0.xsd">
  <modelVersion>4.0.0</modelVersion>
  <parent>
    <groupId>org.springframework.boot</groupId>
    <artifactId>spring-boot-starter-parent</artifactId>
    <version>3.3.4</version>
    <relativePath/>
  </parent>
  <groupId>com.forge</groupId>
  <artifactId>{}</artifactId>
  <version>0.1.0</version>
  <name>{}</name>
  <properties>
    <java.version>17</java.version>
  </properties>
  <dependencies>
    <dependency>
      <groupId>org.springframework.boot</groupId>
      <artifactId>spring-boot-starter-web</artifactId>
    </dependency>
    <dependency>
      <groupId>org.springframework.boot</groupId>
      <artifactId>spring-boot-starter-data-jpa</artifactId>
    </dependency>
    <dependency>
      <groupId>{}</groupId>
      <artifactId>{}</artifactId>
      <scope>runtime</scope>
    </dependency>
  </dependencies>
  <build>
    <plugins>
      <plugin>
        <groupId>org.springframework.boot</groupId>
        <artifactId>spring-boot-maven-plugin</artifactId>
      </plugin>
    </plugins>
  </build>
</project>
"#,
                    safe_name(&opts.name).to_lowercase(),
                    opts.name,
                    spec.maven_group,
                    spec.maven_artifact
                ),
            )?;
            write(
                &base.join("Application.java"),
                &format!(
                    "package com.forge.app;\n\nimport org.springframework.boot.SpringApplication;\nimport org.springframework.boot.autoconfigure.SpringBootApplication;\n\n@SpringBootApplication\npublic class Application {{\n    public static void main(String[] args) {{\n        SpringApplication.run(Application.class, args);\n    }}\n}}\n"
                ),
            )?;
            write(
                &base.join("controller/HealthController.java"),
                &format!(
                    "package com.forge.app.controller;\n\nimport org.springframework.web.bind.annotation.GetMapping;\nimport org.springframework.web.bind.annotation.RequestMapping;\nimport org.springframework.web.bind.annotation.RestController;\n\nimport java.util.Map;\n\n@RestController\n@RequestMapping(\"/api\")\npublic class HealthController {{\n\n    @GetMapping(\"/health\")\n    public Map<String, Object> health() {{\n        return Map.of(\"status\", \"ok\", \"project\", \"{}\");\n    }}\n}}\n",
                    opts.name
                ),
            )?;
            write(
                &backend_dir.join("src/main/resources/application.yml"),
                &format!(
                    "server:\n  port: 8080\n\nspring:\n  datasource:\n    url: ${{DB_URL:{}}}\n    username: ${{DB_USER:root}}\n    password: ${{DB_PASSWORD:password}}\n    driver-class-name: {}\n  jpa:\n    hibernate:\n      ddl-auto: update\n    open-in-view: false\n",
                    spec.jdbc_url, spec.jdbc_driver
                ),
            )?;
        }
        "php" => generate_php_backend(&backend_dir, opts, db)?,
        // 剩下的按 Node（Express）处理：这是默认后端，未知值不能静默变成别的栈
        other => {
            if other != "node-express" {
                return Err(format!("暂不支持的后端类型: {}", other));
            }
            write(
                &backend_dir.join("package.json"),
                &format!(
                    "{{\n  \"name\": \"{}-backend\",\n  \"version\": \"0.1.0\",\n  \"type\": \"module\",\n  \"scripts\": {{\n    \"dev\": \"node --watch src/index.js\",\n    \"start\": \"node src/index.js\"\n  }},\n  \"dependencies\": {{\n    \"express\": \"^4.21.0\",\n    \"cors\": \"^2.8.5\",\n    \"{}\": \"{}\"\n  }}\n}}\n",
                    safe_name(&opts.name),
                    spec.node_driver,
                    if db == "postgres" { "^8.13.0" } else { "^3.11.0" }
                ),
            )?;
            write(
                &backend_dir.join("src/index.js"),
                &format!(
                    "import express from 'express'\nimport cors from 'cors'\nimport {{ pool }} from './db.js'\n\nconst app = express()\napp.use(cors())\napp.use(express.json())\n\napp.get('/api/health', async (_req, res) => {{\n  res.json({{ status: 'ok', project: '{}' }})\n}})\n\n// 数据库连通性自检：mysql2 连不上时给出可执行的提示，而不是一句 ECONNREFUSED\napp.get('/api/db/ping', async (_req, res) => {{\n  try {{\n    await pool.query('SELECT 1')\n    res.json({{ ok: true }})\n  }} catch (e) {{\n    res.status(500).json({{ ok: false, error: e.message }})\n  }}\n}})\n\nconst port = process.env.PORT || 3001\napp.listen(port, () => console.log(`Server running on http://localhost:${{port}}`))\n",
                    opts.name
                ),
            )?;
            let db_client = if db == "postgres" {
                format!(
                    "import pg from 'pg'\n\n// 默认 PostgreSQL；换库改 DATABASE_URL 即可\nexport const pool = new pg.Pool({{ connectionString: process.env.DATABASE_URL || '{}' }})\n",
                    spec.node_url
                )
            } else {
                format!(
                    "import mysql from 'mysql2/promise'\n\n// 默认 MySQL；换库改 DATABASE_URL 即可\nexport const pool = mysql.createPool({{\n  uri: process.env.DATABASE_URL || '{}',\n  waitForConnections: true,\n  connectionLimit: 10,\n}})\n",
                    spec.node_url
                )
            };
            write(&backend_dir.join("src/db.js"), &db_client)?;
            write(
                &backend_dir.join(".env.example"),
                &format!("DATABASE_URL={}\nPORT=3001\n", spec.node_url),
            )?;
        }
    }
    Ok(())
}

/// PHP 后端：不引框架（ThinkPHP / Laravel 各自一套约定，脚手架给不全反而添乱），
/// 用官方内置服务器 + PDO 给出一个能立刻 `php -S` 跑起来的单入口 API。
/// 路由、CORS、JSON 响应、健康检查、示例资源都齐，后续可以直接在这个结构上长业务。
fn generate_php_backend(
    backend_dir: &Path,
    opts: &GenerateOptions,
    db: &str,
) -> Result<(), String> {
    let pkg = safe_name(&opts.name).to_lowercase().replace('-', "_");
    // PDO 的 DSN 与 Node/Python 的连接串格式不同，单独拼一份
    let pdo_dsn = if db == "postgres" {
        format!("pgsql:host=127.0.0.1;port=5432;dbname={}", db_name(&opts.name))
    } else {
        format!(
            "mysql:host=127.0.0.1;port=3306;dbname={};charset=utf8mb4",
            db_name(&opts.name)
        )
    };

    write(
        &backend_dir.join("composer.json"),
        &format!(
            r#"{{
  "name": "forge/{}",
  "description": "{} —— 由 Forge 生成的 PHP 后端（无框架，单入口 + PDO）",
  "type": "project",
  "license": "MIT",
  "require": {{
    "php": ">=8.1",
    "ext-pdo": "*",
    "ext-json": "*"
  }},
  "scripts": {{
    "serve": "php -S 127.0.0.1:8000 -t public"
  }},
  "autoload": {{
    "files": ["app/bootstrap.php"]
  }}
}}
"#,
            pkg, opts.name
        ),
    )?;

    // 前端 dev server 与本服务不同端口，CORS、预检、JSON 统一在这里处理
    write(
        &backend_dir.join("public/index.php"),
        r#"<?php
declare(strict_types=1);

/**
 * 单入口：所有请求都从这里进。
 * 启动：php -S 127.0.0.1:8000 -t public（或 composer serve）
 */

require __DIR__ . '/../app/bootstrap.php';

$method = strtoupper($_SERVER['REQUEST_METHOD'] ?? 'GET');
$path = parse_url($_SERVER['REQUEST_URI'] ?? '/', PHP_URL_PATH) ?: '/';
$path = rtrim($path, '/') ?: '/';

// CORS：前端 dev server 与本服务不同端口，开发期直接放开
header('Access-Control-Allow-Origin: *');
header('Access-Control-Allow-Methods: GET, POST, PUT, PATCH, DELETE, OPTIONS');
header('Access-Control-Allow-Headers: Content-Type, Authorization');
header('Content-Type: application/json; charset=utf-8');

if ($method === 'OPTIONS') {
    http_response_code(204);
    exit;
}

$routes = require __DIR__ . '/../app/routes.php';
$handler = $routes["{$method} {$path}"] ?? null;

if ($handler === null) {
    // 路径相符但方法不对 → 405，比笼统的 404 好排查
    $matched = false;
    foreach (array_keys($routes) as $key) {
        if (explode(' ', $key, 2)[1] === $path) {
            $matched = true;
            break;
        }
    }
    json_response($matched ? 405 : 404, [
        'error' => $matched ? 'method_not_allowed' : 'not_found',
        'path' => $path,
        'method' => $method,
    ]);
}

try {
    $handler();
} catch (Throwable $e) {
    // 统一兜底：业务里不用每处都 try/catch，调试信息只在本机开启
    json_response(500, [
        'error' => 'internal_error',
        'message' => env('APP_DEBUG', '1') === '1' ? $e->getMessage() : '服务内部错误',
    ]);
}
"#,
    )?;

    write(
        &backend_dir.join("app/bootstrap.php"),
        &format!(
            r#"<?php
declare(strict_types=1);

/**
 * 启动引导：环境变量、响应助手、数据库连接。
 * 不依赖 Composer 自动加载，clone 下来直接 php -S 就能跑。
 */

require __DIR__ . '/Response.php';
require __DIR__ . '/Database.php';

// 读取 backend/.env（没有就跳过，靠系统环境变量也能跑）
$envFile = dirname(__DIR__) . '/.env';
if (is_file($envFile)) {{
    foreach (file($envFile, FILE_IGNORE_NEW_LINES | FILE_SKIP_EMPTY_LINES) as $line) {{
        if ($line === '' || $line[0] === '#' || !str_contains($line, '=')) {{
            continue;
        }}
        [$k, $v] = explode('=', $line, 2);
        $k = trim($k);
        if ($k !== '' && getenv($k) === false) {{
            putenv($k . '=' . trim($v, " \t\"'"));
        }}
    }}
}}

date_default_timezone_set(env('APP_TIMEZONE', 'Asia/Shanghai'));

// 项目标识（健康检查回显用）
define('PROJECT_NAME', '{project}');

// 默认数据库：{db}（改 .env 里的 DATABASE_URL 即可换库）
define('DATABASE_URL', env('DATABASE_URL', '{dsn}'));
"#,
            project = safe_name(&opts.name),
            db = db.to_uppercase(),
            dsn = pdo_dsn
        ),
    )?;

    write(
        &backend_dir.join("app/Response.php"),
        r#"<?php
declare(strict_types=1);

/** 取环境变量，带默认值 */
function env(string $key, ?string $default = null): ?string
{
    $v = getenv($key);
    return $v === false || $v === '' ? $default : $v;
}

/** 统一 JSON 响应出口：先写状态码再输出，调用后立即结束请求 */
function json_response(int $status, mixed $payload): never
{
    http_response_code($status);
    echo json_encode($payload, JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES);
    exit;
}

/** 读请求体：支持 JSON 与表单两种提交 */
function request_body(): array
{
    $raw = file_get_contents('php://input') ?: '';
    $type = $_SERVER['CONTENT_TYPE'] ?? '';
    if (str_contains($type, 'application/json')) {
        $data = json_decode($raw, true);
        return is_array($data) ? $data : [];
    }
    return $_POST ?: [];
}

/** 必填校验：缺字段直接 422，省掉每个接口重复判断 */
function require_fields(array $body, string ...$fields): array
{
    $missing = array_values(array_filter($fields, fn ($f) => !isset($body[$f]) || $body[$f] === ''));
    if ($missing) {
        json_response(422, ['error' => 'validation_failed', 'missing' => $missing]);
    }
    return $body;
}
"#,
    )?;

    write(
        &backend_dir.join("app/Database.php"),
        r#"<?php
declare(strict_types=1);

/**
 * PDO 单例：连接串来自 DATABASE_URL，未配置时用 bootstrap 里的默认值。
 * 用预处理语句（prepare/execute）即可防注入，业务层不要拼 SQL 字符串。
 */
final class Database
{
    private static ?PDO $pdo = null;

    public static function pdo(): PDO
    {
        if (self::$pdo === null) {
            self::$pdo = new PDO(DATABASE_URL, env('DB_USER', 'root'), env('DB_PASSWORD', 'password'), [
                PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION,
                PDO::ATTR_DEFAULT_FETCH_MODE => PDO::FETCH_ASSOC,
                PDO::ATTR_EMULATE_PREPARES => false,
            ]);
        }
        return self::$pdo;
    }

    /** 连通性探测：健康检查用，连不上会抛 PDOException */
    public static function ping(): string
    {
        $pdo = self::pdo();
        $pdo->query('SELECT 1');
        return $pdo->getAttribute(PDO::ATTR_DRIVER_NAME);
    }
}
"#,
    )?;

    write(
        &backend_dir.join("app/routes.php"),
        r#"<?php
declare(strict_types=1);

/**
 * 路由表：'METHOD /path' => 处理函数。
 * 新增接口在这里加一行即可，处理函数可以直接写在下面，也可以拆到独立文件。
 */
return [
    'GET /api/health' => function (): void {
        $db = 'unknown';
        $dbOk = true;
        try {
            $db = Database::ping();
        } catch (Throwable $e) {
            $dbOk = false;
        }
        json_response(200, [
            'status' => $dbOk ? 'ok' : 'degraded',
            'project' => PROJECT_NAME,
            'php' => PHP_VERSION,
            'db' => $db,
        ]);
    },

    // 示例资源：换成真实业务表时把 SQL 与字段名一起替换
    'GET /api/items' => function (): void {
        $stmt = Database::pdo()->query('SELECT * FROM items ORDER BY id DESC LIMIT 100');
        json_response(200, ['data' => $stmt->fetchAll()]);
    },

    'POST /api/items' => function (): void {
        $body = require_fields(request_body(), 'name');
        $stmt = Database::pdo()->prepare('INSERT INTO items (name) VALUES (:name)');
        $stmt->execute([':name' => $body['name']]);
        json_response(201, ['id' => (int) Database::pdo()->lastInsertId()]);
    },
];
"#,
    )?;

    write(
        &backend_dir.join(".env.example"),
        &format!(
            "# 复制为 .env 后按需修改\nDATABASE_URL={}\nDB_USER=root\nDB_PASSWORD=password\nAPP_DEBUG=1\nAPP_TIMEZONE=Asia/Shanghai\nPORT=8000\n",
            pdo_dsn
        ),
    )?;

    write(
        &backend_dir.join("README.md"),
        &format!(
            "# {} 后端（PHP）\n\n无框架单入口 API：`public/index.php` → `app/routes.php`。\n\n## 启动\n\n```bash\ncd backend\ncp .env.example .env   # 按需改 DATABASE_URL\nphp -S 127.0.0.1:8000 -t public\n```\n\n或 `composer serve`。\n\n## 结构\n\n- `public/index.php` — 入口：CORS、JSON、路由分发、异常兜底\n- `app/routes.php` — 路由表，`'METHOD /path' => fn`\n- `app/Database.php` — PDO 单例（预处理语句防注入）\n- `app/Response.php` — `json_response()` / `require_fields()` 等助手\n- `app/bootstrap.php` — 环境变量与默认配置\n\n健康检查：`GET /api/health`。示例资源：`GET /api/items`、`POST /api/items`。\n\n> 表结构未预置：`items` 表按业务自行建（`CREATE TABLE items (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(128));`），\n> 或把示例路由换成自己的表。\n",
            opts.name
        ),
    )?;

    Ok(())
}

/// 生成原型目录。与 frontend/、backend/ 同级，是项目骨架里固定的组成部分：
/// - prototype/canvas.json  可编辑的画布源文件（客户端原型编辑器读写的唯一数据源）
/// - prototype/index.html   由画布导出的成品原型，可直接用浏览器打开
fn generate_prototype(dir: &Path, canvas: &crate::canvas::Canvas) -> Result<(), String> {
    let proto_dir = dir.join("prototype");
    fs::create_dir_all(&proto_dir).map_err(|e| format!("创建原型目录失败: {}", e))?;
    write(
        &proto_dir.join("canvas.json"),
        &serde_json::to_string_pretty(canvas).map_err(|e| e.to_string())?,
    )?;
    write(&proto_dir.join("index.html"), &crate::canvas::export_html(canvas))?;
    Ok(())
}

fn generate_docs(
    dir: &Path,
    opts: &GenerateOptions,
    meta: &ProjectMeta,
    plan: &crate::architect::ArchPlan,
    has_proto: bool,
) -> Result<(), String> {
    let structure = match meta.kind.as_str() {
        KIND_MINIPROGRAM => "- `miniprogram/` — 微信原生小程序（开发者工具直接打开这个目录）".to_string(),
        KIND_UNIAPP => "- `uniapp/` — uni-app 工程（HBuilderX 直接打开这个目录）".to_string(),
        KIND_MINIGAME => format!(
            "- `frontend/` — 小游戏工程（{} / {}，无需可视化编辑器）",
            game_engine_label(&meta.frontend),
            orientation_label(&meta.orientation)
        ),
        _ => "- `frontend/` — 前端工程".to_string(),
    };
    // 没选后端就别在目录结构里留一条空目录
    let structure = if meta.backend == "none" {
        structure
    } else {
        format!("{}\n- `backend/` — 后端工程", structure)
    };
    let db_line = if meta.database.is_empty() {
        "- 数据库: 无".to_string()
    } else {
        format!("- 数据库: {}（后端不为「无」时默认使用）", meta.database.to_uppercase())
    };

    // 原型架构：让接手的人一眼看到「这些页面是按什么结构生成的」
    let mut arch = if !has_proto {
        "## 原型架构\n新建时未填写原型骨架，暂未生成原型；之后可在 Forge 的原型页用「一句话创建」补充。\n\n".to_string()
    } else {
        format!(
            "## 原型架构（{}）\n{}\n\n",
            match plan.source.as_str() {
                crate::architect::SOURCE_CLAUDE => "由 Claude 依据一句话描述规划",
                crate::architect::SOURCE_FALLBACK => "Claude 未参与，按描述关键词拆分（可在原型编辑器里改）",
                _ => "通用结构",
            },
            if plan.summary.trim().is_empty() {
                String::new()
            } else {
                format!("> {}\n", plan.summary.trim())
            }
        )
    };
    if has_proto {
        for p in &plan.pages {
            let purpose = if p.purpose.trim().is_empty() {
                String::new()
            } else {
                format!(" — {}", p.purpose.trim())
            };
            arch.push_str(&format!("- **{}**{}\n", p.name, purpose));
            if !p.blocks.is_empty() {
                arch.push_str(&format!("  - {}\n", p.blocks.join(" · ")));
            }
        }
    }

    let proto_doc = if has_proto {
        "- `prototype/` — 原型目录（与上面几项同级）\n  - `canvas.json` — 可编辑的画布源文件，客户端原型编辑器直接读写\n  - `index.html` — 由画布导出的成品原型，可直接用浏览器打开\n"
    } else {
        "- 原型未生成：新建时没有填写原型骨架，可在 Forge 的原型页用「一句话创建」补齐\n"
    };
    let game_design_doc = if meta.kind == KIND_MINIGAME {
        "- `.forge/game-design.md` — 玩法设计卡（核心循环 / 操作 / 胜负 / 资源与验收，原型和代码都要对齐）\n- `.forge/game-balance.json` — 数值卡（玩家 / 敌人 / 关卡 / 得分与经济数值，保存前校验，对话 / 原型 / 代码都会读取）\n"
    } else {
        ""
    };
    let product_spec_doc = if meta.kind == KIND_MINIGAME {
        ""
    } else {
        "- `.forge/product-spec.md` — 需求 / 验收卡（产品目标 / 核心流程 / 验收清单，原型、对话与验收都会读取）\n"
    };
    let brief_docs_doc = if meta.brief_docs.is_empty() {
        String::new()
    } else {
        format!(
            "- `.forge/brief-docs/` — 上传的原型骨架文档（{}；已提炼为{}，后续原型 / 对话 / 代码可继续引用）\n",
            meta.brief_docs.join("、"),
            if meta.kind == KIND_MINIGAME {
                "玩法设计卡、数值卡与原型"
            } else {
                "需求 / 验收卡与原型"
            }
        )
    };
    let unit_doc = match meta.kind.as_str() {
        KIND_MINIPROGRAM | KIND_UNIAPP => {
            "\n## 样式单位约定\n- 默认使用 rpx，按 750rpx 标准视图（设计稿宽度 750rpx）编写；不要混用 px / rem。\n".to_string()
        }
        KIND_MINIGAME => {
            let (w, h) = orientation_size(&meta.orientation);
            let run = match meta.frontend.as_str() {
                "godot" => "本机安装 Godot 4 后 `godot --path frontend` 可直接运行；源码入口 `frontend/src/main.gd` 与 `frontend/main.tscn`。".to_string(),
                "laya" => "本机安装 LayaAir CLI 后 `cd frontend && npm install && npm run dev`（即 `layaair run -p .`）可预览；源码入口 `frontend/src/Main.ts`。".to_string(),
                "talos" => "Talos Engine 目前仅支持 Windows 10/11（邀请制），需在 Talos Hub 安装引擎后 `argus run frontend` 运行；工程入口 `frontend/argus.project.json`、场景 `frontend/scenes/main.scene.json`、玩法 behaviours 在 `frontend/scenes/behaviors/`。".to_string(),
                _ => "全部玩法、界面、关卡与资源代码都在 `frontend/src/main.ts`；每次改动保持 `npm install && npm run dev` 可直接在浏览器运行，不使用需要联网加载的未托管资源。".to_string(),
            };
            format!(
                "\n## 小游戏约定\n- 引擎锁定为 {}，方向锁定为 {}（{:.0}×{:.0}）；禁止改用其它引擎或切换横竖屏。\n- {} 不要依赖任何可视化编辑器或外部素材站点。\n",
                game_engine_label(&meta.frontend),
                orientation_label(&meta.orientation),
                w,
                h,
                run
            )
        }
        _ => String::new(),
    };
    let frontend_display = match meta.frontend.as_str() {
        "phaser" => "Phaser 3".to_string(),
        "pixi" => "PixiJS".to_string(),
        "three" => "Three.js".to_string(),
        "canvas" => "原生 Canvas（TypeScript + Vite，零运行时依赖）".to_string(),
        "godot" => "Godot 4（GDScript + 纯文本场景）".to_string(),
        "laya" => "LayaAir 3（TypeScript + CLI）".to_string(),
        "talos" => "Talos Engine（TypeScript + 场景 JSON）".to_string(),
        other => other.to_uppercase(),
    };
    let orientation_line = if meta.kind == KIND_MINIGAME {
        let (w, h) = orientation_size(&meta.orientation);
        format!(
            "\n- 方向: {}（{:.0}×{:.0}）\n- 发布平台: {}",
            orientation_label(&meta.orientation),
            w,
            h,
            crate::game_platform::platform_line(&meta.platforms)
        )
    } else {
        String::new()
    };
    let gate_doc = format!(
        "## 选型硬门禁\n- 项目类型已锁定为「{}」{}；后续所有开发必须严格按已选类型、引擎与方向执行，描述里即使出现其他形态也不得改变选型。\n\n",
        kind_label(&meta.kind),
        if meta.kind == KIND_MINIGAME {
            format!(
                " / 引擎 {} / 方向 {} / 发布平台 {}",
                game_engine_label(&meta.frontend),
                orientation_label(&meta.orientation),
                crate::game_platform::platform_line(&meta.platforms)
            )
        } else {
            String::new()
        }
    );
    let platform_doc = if meta.kind == KIND_MINIGAME {
        format!(
            "\n{}\n",
            crate::game_platform::markdown_section(
                &meta.frontend,
                &meta.platforms,
                &meta.platform_strategy
            )
            .trim_start_matches('\n')
        )
    } else {
        String::new()
    };
    let readme = format!(
        r#"# {name}

> {desc}

## 技术选型
- 类型: {kind}
- 前端: {frontend}
- UI: {ui}
- 后端: {backend}{orientation}
{db}

{gate}## 目录结构
{structure}
{proto_doc}{game_design_doc}{product_spec_doc}{brief_docs_doc}- `.forge/project.json` — 项目元数据
- `.forge/arch.json` — 原型架构（一句话描述 + 页面清单）
{platform_doc}
{arch}{unit_doc}
## 开发方式
在 Forge 桌面端选中本项目后，直接用对话让 Claude 继续开发，无需手写代码。
"#,
        name = opts.name,
        desc = if opts.description.is_empty() { opts.name.as_str() } else { opts.description.as_str() },
        kind = kind_label(&meta.kind),
        frontend = frontend_display,
        ui = meta.ui.to_uppercase(),
        backend = meta.backend.to_uppercase(),
        db = db_line,
        orientation = orientation_line,
        gate = gate_doc,
        structure = structure,
        proto_doc = proto_doc,
        game_design_doc = game_design_doc,
        product_spec_doc = product_spec_doc,
        brief_docs_doc = brief_docs_doc,
        arch = arch,
        unit_doc = unit_doc
    );
    write(&dir.join("README.md"), &readme)?;
    write(
        &dir.join(".gitignore"),
        // 只保留前端 / 后端工程与 README，其余内容（问题记录、原型、.claude、.forge 等）全部忽略，
        // 避免本地记录里夹带的敏感信息随提交推到远端服务器。小程序 / uni-app 本身也是前端工程。
        ".forge/\nnode_modules/\ndist/\nbuild/\nrelease/\nlibrary/\nlocal/\n__pycache__/\n.venv/\nvenv/\n.env\n.env.local\n.env.*.local\ntarget/\n*.log\n.DS_Store\ndiagnostics/\nCLAUDE.md\n问题记录.md\n坑点记录.md\n项目计划.md\n目录结构.md\nmethods/\n.claude/skills/project-memory-system/\n\n# 根目录默认全部忽略：只保留前端 / 后端工程与 README\n/*\n!/.gitignore\n!/frontend/\n!/backend/\n!/miniprogram/\n!/uniapp/\n!/README.md\n!/README.en.md\n",
    )?;
    Ok(())
}

/// 确保项目 `.gitignore` 里有 `.forge/`（幂等）。
///
/// `.forge/` 下有会话、日志、截图和临时 MCP 令牌配置，绝不能进仓库。
/// 新建项目会直接写完整 `.gitignore`；导入的老项目、以及后来才新增的
/// 对话历史 / 项目日志，在写之前都要走这里补一次。
pub fn ensure_forge_ignored(project_dir: &Path) {
    let gi = project_dir.join(".gitignore");
    let cur = fs::read_to_string(&gi).unwrap_or_default();
    let mut next = cur.clone();
    let mut changed = false;
    // 任务中心 / 诊断 / 记忆技能产生的本地内容一律不提交线上。
    for entry in [
        ".forge/",
        "diagnostics/",
        "CLAUDE.md",
        "问题记录.md",
        "坑点记录.md",
        "项目计划.md",
        "目录结构.md",
        "methods/",
        ".claude/skills/project-memory-system/",
    ] {
        let key = entry.trim_end_matches('/');
        if !cur.lines().any(|l| l.trim().trim_end_matches('/') == key) {
            if !next.is_empty() && !next.ends_with('\n') {
                next.push('\n');
            }
            next.push_str(entry);
            next.push('\n');
            changed = true;
        }
    }
    // 有 frontend/ 或 backend/ 的工程：根目录除前后端与 README 外全部忽略
    let structured = project_dir.join("frontend").is_dir() || project_dir.join("backend").is_dir();
    if structured && !next.contains("!/frontend/") && !next.contains("!/backend/") {
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(
            "\n# 根目录默认全部忽略：只保留前后端工程与 README\n/*\n!/.gitignore\n!/frontend/\n!/backend/\n!/README.md\n!/README.en.md\n",
        );
        changed = true;
    }
    if changed {
        let _ = fs::write(&gi, next);
    }
}

/// 列出某个目录下所有项目（含 .forge/project.json 的目录）。用于老配置迁移。
pub fn list_projects(root: &Path) -> Result<Vec<ProjectMeta>, String> {
    let mut projects = Vec::new();
    if !root.exists() {
        return Ok(projects);
    }
    let entries = fs::read_dir(root).map_err(|e| format!("读取目录失败: {}", e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(meta) = read_meta(&path) {
            projects.push(meta);
        }
    }
    projects.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(projects)
}

/// 读单个项目的元数据（没有 .forge/project.json 时返回 None）
pub fn read_meta(project_dir: &Path) -> Option<ProjectMeta> {
    let file = project_dir.join(".forge/project.json");
    let text = fs::read_to_string(&file).ok()?;
    let mut meta: ProjectMeta = serde_json::from_str(&text).ok()?;
    if meta.path.is_empty() {
        meta.path = project_dir.to_string_lossy().to_string();
    }
    if meta.name.is_empty() {
        meta.name = project_dir
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
    }
    Some(meta)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn old_meta_without_pinned_loads_as_unpinned() {
        // 加置顶功能之前写的 project.json 没有 pinned/pinnedAt，必须照常读出且不置顶
        let dir = std::env::temp_dir().join(format!("forge-pin-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let old = r#"{"name":"老项目","kind":"pc","frontend":"react","createdAt":"2026-01-01T00:00:00+08:00"}"#;
        fs::write(dir.join(".forge/project.json"), old).unwrap();
        let meta = read_meta(&dir).expect("老元数据要能读出来");
        assert_eq!(meta.name, "老项目");
        assert!(!meta.pinned);
        assert!(meta.pinned_at.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pinned_roundtrips_through_meta_file() {
        let dir = std::env::temp_dir().join(format!("forge-pin2-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = ProjectMeta {
            name: "置顶项目".into(),
            path: dir.to_string_lossy().to_string(),
            pinned: true,
            pinned_at: "2026-12-10T11:00:00+08:00".into(),
            ..Default::default()
        };
        write_meta(&dir, &meta).unwrap();
        let back = read_meta(&dir).unwrap();
        assert!(back.pinned, "置顶状态要落盘");
        assert_eq!(back.pinned_at, "2026-12-10T11:00:00+08:00");
        // 字段名必须是 camelCase，前端读的是 pinnedAt
        let raw = fs::read_to_string(dir.join(".forge/project.json")).unwrap();
        assert!(raw.contains("\"pinnedAt\""), "要输出 camelCase: {}", raw);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn tmp_root() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-gen-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn opts(dir: &Path, kind: &str, frontend: &str, backend: &str, ui: &str) -> GenerateOptions {
        GenerateOptions {
            name: "电商后台".into(),
            dir: dir.to_string_lossy().to_string(),
            kind: kind.into(),
            frontend: frontend.into(),
            backend: backend.into(),
            ui: ui.into(),
            database: String::new(),
            description: "测试项目".into(),
            brief: String::new(),
            arch: None,
            pages: vec!["首页".into(), "订单".into()],
            orientation: String::new(),
            platforms: vec![],
            brief_docs: vec![],
            tapd_workspace_id: String::new(),
            tapd_workspace_name: String::new(),
        }
    }

    #[test]
    fn react_project_has_full_scaffold() {
        let root = tmp_root();
        let meta = generate(&opts(&root, KIND_PC, "react", "node-express", "tailwind"), "sid-1").unwrap();
        let dir = root.join("电商后台");

        assert!(dir.join("frontend/package.json").exists());
        assert!(dir.join("frontend/src/App.jsx").exists());
        assert!(dir.join("backend/src/index.js").exists());
        assert!(dir.join("prototype/index.html").exists());
        assert!(dir.join("prototype/canvas.json").exists());
        assert!(dir.join(".forge/project.json").exists());
        assert!(dir.join("README.md").exists());

        // prototype/ 必须与 frontend/、backend/ 同级
        assert_eq!(dir.join("prototype").parent().unwrap(), dir.as_path());

        let proto = fs::read_to_string(dir.join("prototype/index.html")).unwrap();
        assert!(proto.contains("首页") && proto.contains("订单"));

        let canvas: crate::canvas::Canvas =
            serde_json::from_str(&fs::read_to_string(dir.join("prototype/canvas.json")).unwrap()).unwrap();
        assert_eq!(canvas.version, crate::canvas::SCHEMA_VERSION);
        assert_eq!(canvas.pages.len(), 2);
        assert_eq!(meta.session_id, "sid-1");
        assert_eq!(meta.frontend, "react");
        assert_eq!(meta.kind, KIND_PC);
        // 后端不为 none：数据库默认 mysql
        assert_eq!(meta.database, DB_MYSQL);
        let pkg = fs::read_to_string(dir.join("backend/package.json")).unwrap();
        assert!(pkg.contains("mysql2"));
        assert!(dir.join("backend/.env.example").exists());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn vue_python_project_has_correct_files() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "vue", "python-fastapi", "element-plus");
        o.name = "data-app".into();
        let meta = generate(&o, "sid-2").unwrap();
        let dir = root.join("data-app");

        assert!(dir.join("frontend/src/App.vue").exists());
        assert!(dir.join("backend/main.py").exists());
        assert!(dir.join("backend/requirements.txt").exists());
        assert!(fs::read_to_string(dir.join("backend/main.py")).unwrap().contains("FastAPI"));
        assert_eq!(meta.database, "mysql");
        let req = fs::read_to_string(dir.join("backend/requirements.txt")).unwrap();
        assert!(req.contains("pymysql"), "默认数据库是 MySQL，依赖里要有驱动");

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn backend_none_has_no_database() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "react", "none", "tailwind");
        o.name = "no-backend".into();
        let meta = generate(&o, "").unwrap();
        assert!(meta.database.is_empty(), "没有后端就不该有数据库");
        assert!(!root.join("no-backend/backend").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mobile_kind_uses_mobile_ui_and_viewport() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_MOBILE, "vue", "none", "vant");
        o.name = "mobile-app".into();
        let meta = generate(&o, "").unwrap();
        let dir = root.join("mobile-app");

        assert_eq!(meta.kind, KIND_MOBILE);
        assert_eq!(meta.ui, "vant");
        let html = fs::read_to_string(dir.join("frontend/index.html")).unwrap();
        assert!(html.contains("user-scalable=no"), "移动端必须锁视口: {}", html);
        let pkg = fs::read_to_string(dir.join("frontend/package.json")).unwrap();
        assert!(pkg.contains("\"vant\""));

        // 移动端画布是手机尺寸，不是 1280 桌面宽
        let canvas: crate::canvas::Canvas =
            serde_json::from_str(&fs::read_to_string(dir.join("prototype/canvas.json")).unwrap()).unwrap();
        assert_eq!(canvas.pages[0].width, crate::canvas::MOBILE_W);
        assert_eq!(canvas.pages[0].height, crate::canvas::MOBILE_H);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn single_page_no_tab_brief_generates_one_page_without_bottom_tabs() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_MOBILE, "vue", "none", "vant");
        o.name = "single".into();
        o.pages = vec![];
        o.brief = "单页项目，无tab".into();
        generate(&o, "").unwrap();
        let dir = root.join("single");

        let canvas: crate::canvas::Canvas =
            serde_json::from_str(&fs::read_to_string(dir.join("prototype/canvas.json")).unwrap()).unwrap();
        assert_eq!(canvas.pages.len(), 1, "单页约束必须落到画布上");
        // 底部导航位置不能再出现任何 tab 文案
        let nav: Vec<&str> = canvas.pages[0]
            .nodes
            .iter()
            .filter(|n| n.kind == "text" && (n.y - (crate::canvas::MOBILE_H - 48.0)).abs() < 0.5)
            .map(|n| n.text.as_str())
            .collect();
        assert!(nav.is_empty(), "不该生成底部 tab: {:?}", nav);

        // 这句话归档成全局线索，同时按页面规划拆出每页线索
        let clues = crate::prototype::read_clues(&dir);
        assert_eq!(clues.clues.len(), 2, "全局描述 + 单页页面线索");
        assert_eq!(clues.clues[0].text, "单页项目，无tab");
        assert!(clues.clues[0].page.is_empty(), "原话是全局约束");
        assert_eq!(clues.clues[1].page, "首页");
        assert!(!clues.clues[1].text.is_empty(), "页面线索要写出区块");
        assert_eq!(clues.clues[1].source, "新建项目时的页面规划");

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mobile_kind_rejects_desktop_ui() {
        let root = tmp_root();
        // 前端传了桌面 UI（antd）时兜底换成移动端 UI，不能把桌面组件库塞进移动端项目
        let mut o = opts(&root, KIND_MOBILE, "react", "none", "antd");
        o.name = "mobile-guard".into();
        let meta = generate(&o, "").unwrap();
        assert_eq!(meta.ui, "antd-mobile");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn generated_project_ships_memory_skill() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "react", "none", "tailwind");
        o.name = "with-skill".into();
        let meta = generate(&o, "").unwrap();
        let dir = std::path::Path::new(&meta.path);
        // 新建项目必须自带 project-memory-system 技能（Claude CLI 在项目内自动可用）
        assert!(crate::memory_skill::installed(dir), "新建项目应内置记忆体系技能");
        let skill = fs::read_to_string(
            dir.join(".claude/skills/project-memory-system/SKILL.md"),
        )
        .unwrap();
        assert!(skill.contains("name: project-memory-system"));
        assert!(dir
            .join(".claude/skills/project-memory-system/references/templates.md")
            .exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn empty_brief_creates_project_without_prototype() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "react", "none", "tailwind");
        o.name = "no-proto".into();
        o.pages = vec![];
        o.brief = String::new();
        o.arch = None;
        generate(&o, "").unwrap();
        let dir = root.join("no-proto");
        assert!(dir.join("frontend/package.json").exists(), "无原型项目仍要生成代码骨架");
        assert!(!dir.join("prototype").exists(), "没填原型骨架就不该生成 prototype/");
        let readme = fs::read_to_string(dir.join("README.md")).unwrap();
        assert!(readme.contains("原型未生成"), "README 要说明原型可后补: {}", readme);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn miniprogram_readme_states_rpx_standard_view() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_MINIPROGRAM, "react", "none", "");
        o.name = "rpx-app".into();
        generate(&o, "").unwrap();
        let readme = fs::read_to_string(root.join("rpx-app/README.md")).unwrap();
        assert!(readme.contains("rpx") && readme.contains("750rpx"), "{}", readme);
        // 生成的样式文件默认用 rpx，不混入 px
        let wxss = fs::read_to_string(root.join("rpx-app/miniprogram/app.wxss")).unwrap();
        assert!(wxss.contains("rpx"), "{}", wxss);
        assert!(!wxss.replace("rpx", "").contains("px"), "样式里不应混用 px: {}", wxss);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn miniprogram_scaffold_is_native() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_MINIPROGRAM, "react", "none", "");
        o.name = "wx-app".into();
        let meta = generate(&o, "").unwrap();
        let dir = root.join("wx-app/miniprogram");

        assert_eq!(meta.kind, KIND_MINIPROGRAM);
        assert_eq!(meta.frontend, "wechat-native");
        assert!(dir.join("project.config.json").exists());
        assert!(dir.join("app.json").exists());
        assert!(dir.join("pages/index/index.wxml").exists());
        assert!(dir.join("pages/list/list.wxss").exists());
        // 小程序项目不该有前端脚手架
        assert!(!root.join("wx-app/frontend").exists());

        let app = fs::read_to_string(dir.join("app.json")).unwrap();
        assert!(app.contains("pages/index/index"));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn uniapp_scaffold_has_pages_json() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_UNIAPP, "react", "none", "");
        o.name = "uni-app".into();
        let meta = generate(&o, "").unwrap();
        let dir = root.join("uni-app/uniapp");

        assert_eq!(meta.frontend, "uni-app");
        assert!(dir.join("pages.json").exists());
        assert!(dir.join("manifest.json").exists());
        assert!(dir.join("pages/index/index.vue").exists());
        let pages = fs::read_to_string(dir.join("pages.json")).unwrap();
        assert!(pages.contains("pages/list/list"));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn java_backend_uses_spring_and_mysql() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "vue", "java-spring", "element-plus");
        o.name = "java-app".into();
        let meta = generate(&o, "").unwrap();
        let backend = root.join("java-app/backend");

        assert_eq!(meta.backend, "java-spring");
        assert_eq!(meta.database, "mysql");
        let pom = fs::read_to_string(backend.join("pom.xml")).unwrap();
        assert!(pom.contains("spring-boot-starter-web"));
        assert!(pom.contains("mysql-connector-j"));
        assert!(backend.join("src/main/java/com/forge/app/Application.java").exists());
        let yml = fs::read_to_string(backend.join("src/main/resources/application.yml")).unwrap();
        assert!(yml.contains("jdbc:mysql://"));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn explicit_database_is_respected() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "react", "node-express", "tailwind");
        o.name = "pg-app".into();
        o.database = "postgres".into();
        let meta = generate(&o, "").unwrap();
        assert_eq!(meta.database, "postgres");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missing_dir_is_rejected() {
        let mut o = GenerateOptions {
            name: "x".into(),
            dir: "".into(),
            kind: KIND_PC.into(),
            frontend: "react".into(),
            backend: "none".into(),
            ui: "tailwind".into(),
            database: "".into(),
            description: "".into(),
            brief: String::new(),
            arch: None,
            pages: vec![],
            orientation: String::new(),
            platforms: vec![],
            brief_docs: vec![],
            tapd_workspace_id: String::new(),
            tapd_workspace_name: String::new(),
        };
        let err = generate(&o, "").unwrap_err();
        assert!(err.contains("存放位置"), "{}", err);
        o.dir = tmp_root().to_string_lossy().to_string();
        o.name = "".into();
        assert!(generate(&o, "").unwrap_err().contains("名称"));
    }

    #[test]
    fn planned_architecture_drives_canvas_and_docs() {
        use crate::architect::{ArchPlan, PlanPage, SOURCE_CLAUDE};
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "react", "none", "tailwind");
        o.name = "planned-app".into();
        o.pages = vec![]; // 新流程不再手填页面名
        o.brief = "一个电商后台，需要商品管理、订单处理和数据看板".into();
        o.arch = Some(ArchPlan {
            summary: "商品 → 订单 → 看板".into(),
            source: SOURCE_CLAUDE.into(),
            pages: vec![
                PlanPage {
                    name: "首页".into(),
                    route: "home".into(),
                    purpose: "看核心指标".into(),
                    blocks: vec!["指标卡".into(), "待办".into(), "趋势图".into()],
                    ..Default::default()
                },
                PlanPage {
                    name: "商品管理".into(),
                    route: "products".into(),
                    purpose: "维护商品".into(),
                    blocks: vec!["筛选栏".into(), "商品表格".into(), "分页".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        generate(&o, "").unwrap();
        let dir = root.join("planned-app");

        let canvas: crate::canvas::Canvas =
            serde_json::from_str(&fs::read_to_string(dir.join("prototype/canvas.json")).unwrap()).unwrap();
        let names: Vec<&str> = canvas.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["首页", "商品管理"], "页面必须来自规划，而不是手填列表");
        // 规划出的区块要真的画进页面，而不是一套通用指标卡
        let texts: Vec<String> = canvas.pages[1]
            .nodes
            .iter()
            .filter(|n| n.kind == "text")
            .map(|n| n.text.clone())
            .collect();
        assert!(texts.iter().any(|t| t == "商品表格"), "区块要出现在画布上: {:?}", texts);
        assert!(texts.iter().any(|t| t == "维护商品"), "页面职责要出现在副标题: {:?}", texts);

        // 区块不能超出画板
        for p in &canvas.pages {
            for n in &p.nodes {
                assert!(n.x + n.w <= p.width + 0.5, "节点越界: {} {}", n.text, n.x + n.w);
                assert!(n.y + n.h <= p.height + 0.5, "节点越界: {} {}", n.text, n.y + n.h);
            }
        }

        let arch = fs::read_to_string(dir.join(".forge/arch.json")).unwrap();
        assert!(arch.contains("商品管理") && arch.contains(SOURCE_CLAUDE));
        let readme = fs::read_to_string(dir.join("README.md")).unwrap();
        assert!(readme.contains("原型架构") && readme.contains("商品表格"), "README 要写清架构:\n{}", readme);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn brief_without_arch_still_produces_pages() {
        // 前端没拿到 Claude 规划（或老调用）时，生成也不能失败
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "react", "none", "tailwind");
        o.name = "brief-only".into();
        o.pages = vec![];
        o.brief = "预约系统，包含门店列表、预约下单和我的订单".into();
        generate(&o, "").unwrap();
        let canvas: crate::canvas::Canvas = serde_json::from_str(
            &fs::read_to_string(root.join("brief-only/prototype/canvas.json")).unwrap(),
        )
        .unwrap();
        let names: Vec<&str> = canvas.pages.iter().map(|p| p.name.as_str()).collect();
        assert!(names.contains(&"门店列表"), "{:?}", names);
        assert!(names.contains(&"预约下单"), "{:?}", names);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn mobile_plan_keeps_blocks_inside_phone_board() {
        use crate::architect::{ArchPlan, PlanPage};
        let root = tmp_root();
        let mut o = opts(&root, KIND_MOBILE, "vue", "none", "vant");
        o.name = "mobile-plan".into();
        o.pages = vec![];
        o.arch = Some(ArchPlan {
            pages: vec![PlanPage {
                name: "首页".into(),
                purpose: "找附近门店".into(),
                blocks: vec![
                    "搜索".into(), "附近门店".into(), "我的预约".into(), "推荐".into(), "活动".into(),
                    "会员".into(),
                ],
                ..Default::default()
            }],
            ..Default::default()
        });
        generate(&o, "").unwrap();
        let canvas: crate::canvas::Canvas = serde_json::from_str(
            &fs::read_to_string(root.join("mobile-plan/prototype/canvas.json")).unwrap(),
        )
        .unwrap();
        let page = &canvas.pages[0];
        assert_eq!(page.width, crate::canvas::MOBILE_W);
        for n in &page.nodes {
            assert!(n.x >= -0.5 && n.x + n.w <= page.width + 0.5, "手机页横向越界: {} {}", n.text, n.x);
            assert!(n.y + n.h <= page.height + 0.5, "手机页纵向越界: {} {}", n.text, n.y + n.h);
        }
        // 6 个区块都要有标题，且不能互相压住
        let cards: Vec<&crate::canvas::Node> = page
            .nodes
            .iter()
            .filter(|n| n.kind == "rect" && (n.x - 16.0).abs() < 0.01 && n.w > 300.0 && n.h > 40.0)
            .collect();
        assert!(cards.len() >= 6, "应给每个区块画一张卡: {}", cards.len());
        for w in cards.windows(2) {
            assert!(w[0].y + w[0].h <= w[1].y + 0.5, "区块卡片重叠了");
        }

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn list_projects_discovers_generated_ones() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_PC, "react", "none", "none");
        o.name = "p1".into();
        o.pages = vec![];
        generate(&o, "s1").unwrap();
        let list = list_projects(&root).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "p1");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_meta_without_kind_still_reads() {
        let root = tmp_root();
        let dir = root.join("legacy");
        fs::create_dir_all(dir.join(".forge")).unwrap();
        fs::write(
            dir.join(".forge/project.json"),
            r#"{"name":"legacy","frontend":"vue","backend":"none","ui":"tailwind","description":"","sessionId":"","createdAt":"2026-01-01","path":""}"#,
        )
        .unwrap();
        let meta = read_meta(&dir).unwrap();
        assert_eq!(meta.kind, "", "老项目没有 kind，读出来是空串而不是报错");
        assert!(meta.path.ends_with("legacy"), "path 为空时用目录路径补上");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn gitignore_keeps_only_frontend_backend_and_readme() {
        let root = tmp_root();
        let dir = root.join("电商后台");
        let o = opts(&root, KIND_PC, "react", "none", "antd");
        generate(&o, "sid-gi").unwrap();
        let gi = fs::read_to_string(dir.join(".gitignore")).unwrap();
        assert!(gi.contains("/*"), "{}", gi);
        assert!(gi.contains("!/frontend/"), "{}", gi);
        assert!(gi.contains("!/backend/"), "{}", gi);
        assert!(gi.contains("!/miniprogram/"), "{}", gi);
        assert!(gi.contains("!/uniapp/"), "{}", gi);
        assert!(gi.contains("!/README.md"), "{}", gi);
        assert!(gi.contains("!/.gitignore"), "{}", gi);
        assert!(gi.contains(".forge/"), "{}", gi);
        assert!(gi.contains("node_modules/"), "{}", gi);
        let old = root.join("old-app");
        fs::create_dir_all(old.join("frontend")).unwrap();
        fs::write(old.join(".gitignore"), "node_modules/\n").unwrap();
        ensure_forge_ignored(&old);
        let gi2 = fs::read_to_string(old.join(".gitignore")).unwrap();
        assert!(gi2.contains(".forge/"), "{}", gi2);
        assert!(gi2.contains("!/frontend/"), "{}", gi2);
        assert!(gi2.contains("/*"), "{}", gi2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn minigame_scaffolds_all_supported_engines() {
        for engine in GAME_ENGINES {
            let root = tmp_root();
            let mut o = opts(&root, KIND_MINIGAME, engine, "none", "");
            o.name = format!("game-{}", engine);
            let meta = generate(&o, "sid-game").unwrap();
            let dir = root.join(format!("game-{}", engine));

            assert_eq!(meta.kind, KIND_MINIGAME);
            assert_eq!(meta.frontend, engine);
            assert_eq!(meta.ui, "none", "小游戏不引入 Web UI 组件库");
            assert_eq!(meta.backend, "none");
            assert!(meta.database.is_empty());
            assert_eq!(meta.orientation, "landscape");
            assert!(dir.join("frontend/README.md").is_file());
            let design = fs::read_to_string(dir.join(".forge/game-design.md")).unwrap();
            assert!(design.contains("核心循环") && design.contains("验收清单") && design.contains("重新开始"), "{}", design);

            match engine {
                "godot" => {
                    assert!(dir.join("frontend/project.godot").is_file());
                    assert!(dir.join("frontend/main.tscn").is_file());
                    assert!(dir.join("frontend/src/main.gd").is_file());
                    assert!(!dir.join("frontend/package.json").exists());
                    let project = fs::read_to_string(dir.join("frontend/project.godot")).unwrap();
                    assert!(project.contains("viewport_width=960") && project.contains("viewport_height=540"), "{}", project);
                    assert!(project.contains("handheld/orientation=0"), "{}", project);
                    let gd = fs::read_to_string(dir.join("frontend/src/main.gd")).unwrap();
                    assert!(gd.contains("extends Node2D") && gd.contains("func _draw"), "{}", gd);
                    assert!(gd.contains("playing") && gd.contains("won") && gd.contains("lost") && gd.contains("开始"), "Godot 起手要有完整循环: {}", gd);
                    let readme = fs::read_to_string(dir.join("frontend/README.md")).unwrap();
                    assert!(readme.contains("godot --path frontend"), "{}", readme);
                }
                "laya" => {
                    assert!(dir.join("frontend/project.laya").is_file());
                    assert!(dir.join("frontend/package.json").is_file());
                    assert!(dir.join("frontend/assets/Scene.ls").is_file());
                    assert!(dir.join("frontend/src/Main.ts").is_file());
                    assert!(dir.join("frontend/settings/PlayerSettings.json").is_file());
                    assert!(!dir.join("frontend/index.html").exists());
                    let ps = fs::read_to_string(dir.join("frontend/settings/PlayerSettings.json")).unwrap();
                    assert!(ps.contains("\"screenMode\": \"horizontal\"") && ps.contains("\"designWidth\": 960") && ps.contains("\"designHeight\": 540"), "{}", ps);
                    let scene = fs::read_to_string(dir.join("frontend/assets/Scene.ls")).unwrap();
                    assert!(scene.contains("\"width\": 960") && scene.contains("\"height\": 540"), "{}", scene);
                    let main_ts = fs::read_to_string(dir.join("frontend/src/Main.ts")).unwrap();
                    assert!(main_ts.contains("Laya.Script") && main_ts.contains("@regClass"), "{}", main_ts);
                    assert!(!main_ts.contains("Laya.KeyBoard"), "LayaAir 3 运行时没有 KeyBoard 常量: {}", main_ts);
                    assert!(
                        main_ts.contains("playing")
                            && main_ts.contains("won")
                            && main_ts.contains("lost")
                            && main_ts.contains("再来一局"),
                        "Laya 起手要有完整循环: {}",
                        main_ts
                    );
                    let readme = fs::read_to_string(dir.join("frontend/README.md")).unwrap();
                    assert!(readme.contains("layaair run -p ."), "{}", readme);
                }
                "talos" => {
                    assert!(dir.join("frontend/argus.project.json").is_file());
                    assert!(dir.join("frontend/scenes/main.scene.json").is_file());
                    assert!(dir.join("frontend/scenes/behaviors/player.ts").is_file());
                    assert!(dir.join("frontend/scenes/behaviors/coin.ts").is_file());
                    assert!(!dir.join("frontend/package.json").exists());
                    assert!(!dir.join("frontend/index.html").exists());
                    let manifest = fs::read_to_string(dir.join("frontend/argus.project.json")).unwrap();
                    let mv: serde_json::Value = serde_json::from_str(&manifest).unwrap();
                    assert_eq!(mv["schemaVersion"], 1);
                    assert_eq!(mv["startupScene"], "scenes/main.scene.json");
                    assert_eq!(mv["window"]["width"], 960);
                    assert_eq!(mv["window"]["height"], 540);
                    assert_eq!(mv["application"]["version"], "0.1.0");
                    let scene = fs::read_to_string(dir.join("frontend/scenes/main.scene.json")).unwrap();
                    let sv: serde_json::Value = serde_json::from_str(&scene).unwrap();
                    assert_eq!(sv["version"], 1);
                    assert!(sv["entities"].as_array().map(|a| a.len() >= 4).unwrap_or(false), "{}", scene);
                    let player_ts = fs::read_to_string(dir.join("frontend/scenes/behaviors/player.ts")).unwrap();
                    assert!(player_ts.contains("@argus/api") && player_ts.contains("export default"), "{}", player_ts);
                    let coin_ts = fs::read_to_string(dir.join("frontend/scenes/behaviors/coin.ts")).unwrap();
                    assert!(coin_ts.contains("@argus/api") && coin_ts.contains("export default"), "{}", coin_ts);
                    let readme = fs::read_to_string(dir.join("frontend/README.md")).unwrap();
                    assert!(readme.contains("argus run frontend"), "{}", readme);
                }
                _ => {
                    assert!(dir.join("frontend/package.json").is_file());
                    assert!(dir.join("frontend/index.html").is_file());
                    assert!(dir.join("frontend/src/main.ts").is_file());
                    let pkg = fs::read_to_string(dir.join("frontend/package.json")).unwrap();
                    let main_ts = fs::read_to_string(dir.join("frontend/src/main.ts")).unwrap();
                    assert!(main_ts.contains("const W = 960;") && main_ts.contains("const H = 540;"), "{}", main_ts);
                    assert!(main_ts.contains("playing") && main_ts.contains("won") && main_ts.contains("lost") && main_ts.contains("开始"), "Web 引擎起手要有完整循环: {}", main_ts);
                    match engine {
                        "phaser" => {
                            assert!(pkg.contains("\"phaser\""), "{}", pkg);
                            assert!(main_ts.contains("new Phaser.Game"), "{}", main_ts);
                        }
                        "pixi" => {
                            assert!(pkg.contains("\"pixi.js\""), "{}", pkg);
                            assert!(main_ts.contains("new Application"), "{}", main_ts);
                        }
                        "three" => {
                            assert!(pkg.contains("\"three\""), "{}", pkg);
                            assert!(main_ts.contains("WebGLRenderer"), "{}", main_ts);
                        }
                        _ => {
                            assert!(!pkg.contains("\"phaser\"") && !pkg.contains("\"pixi.js\"") && !pkg.contains("\"three\""));
                            assert!(main_ts.contains("getContext(\"2d\")"), "{}", main_ts);
                        }
                    }
                    let readme = fs::read_to_string(dir.join("frontend/README.md")).unwrap();
                    assert!(readme.contains("npm run dev"), "{}", readme);
                }
            }
            let readme = fs::read_to_string(dir.join("README.md")).unwrap();
            assert!(readme.contains("小游戏") && readme.contains("引擎"), "{}", readme);
            assert!(readme.contains("横屏 16:9") && readme.contains("960×540"), "{}", readme);
            assert!(readme.contains("game-design.md"), "{}", readme);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn minigame_platforms_default_web_and_multi_platform_strategy_persist() {
        // 老调用 / 没选平台：默认只发布 Web（老项目行为不变）
        let root = tmp_root();
        let mut o = opts(&root, KIND_MINIGAME, "phaser", "none", "");
        o.name = "platform-default".into();
        let meta = generate(&o, "").unwrap();
        assert_eq!(meta.platforms, vec!["web".to_string()]);
        assert!(meta.platform_strategy.contains("浏览器 H5"), "{}", meta.platform_strategy);
        let dir = root.join("platform-default");
        let back = read_meta(&dir).unwrap();
        assert_eq!(back.platforms, vec!["web".to_string()]);
        assert!(back.platform_strategy.contains("浏览器 H5"), "{}", back.platform_strategy);
        let design = fs::read_to_string(dir.join(".forge/game-design.md")).unwrap();
        assert!(design.contains("发布平台：Web（浏览器 H5）"), "{}", design);
        assert!(design.contains("发布平台与编译方式"), "{}", design);
        fs::remove_dir_all(root).unwrap();

        // 多选平台 + 规划阶段给出的多端方案：元数据 / 架构 / 设计卡 / README / 提示词都按同一策略
        let root = tmp_root();
        let mut o = opts(&root, KIND_MINIGAME, "phaser", "none", "");
        o.name = "platform-multi".into();
        o.platforms = vec![
            "web".into(),
            "wechat".into(),
            "douyin".into(),
            "other:QQ 小游戏".into(),
        ];
        o.arch = Some(crate::architect::ArchPlan {
            summary: "跨端打斗".into(),
            source: crate::architect::SOURCE_CLAUDE.into(),
            platform_strategy: "共享核心 src/core + 平台适配层 src/platform + Vite 多目标构建：dist/web、dist/wechat、dist/douyin、dist/other-qq".into(),
            pages: vec![crate::architect::PlanPage {
                name: "开始界面".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let meta = generate(&o, "").unwrap();
        assert_eq!(meta.platforms, vec!["web", "wechat", "douyin", "other:QQ 小游戏"]);
        assert!(meta.platform_strategy.contains("Vite 多目标构建"), "{}", meta.platform_strategy);
        let dir = root.join("platform-multi");
        let raw = fs::read_to_string(dir.join(".forge/project.json")).unwrap();
        assert!(
            raw.contains("\"platforms\"")
                && raw.contains("\"platformStrategy\"")
                && raw.contains("wechat")
                && raw.contains("other:QQ 小游戏"),
            "{}",
            raw
        );
        let back = read_meta(&dir).unwrap();
        assert_eq!(back.platforms, meta.platforms);
        assert_eq!(back.platform_strategy, meta.platform_strategy);
        let arch = fs::read_to_string(dir.join(".forge/arch.json")).unwrap();
        assert!(arch.contains("Vite 多目标构建") && arch.contains("platformStrategy"), "{}", arch);
        let design = fs::read_to_string(dir.join(".forge/game-design.md")).unwrap();
        assert!(
            design.contains("多端发布与编译策略")
                && design.contains("Web（浏览器 H5）、微信小游戏、抖音小游戏、其他（QQ 小游戏）"),
            "{}",
            design
        );
        assert!(design.contains("共享核心 src/core") && design.contains("wx.*") && design.contains("tt.*"), "{}", design);
        let readme = fs::read_to_string(dir.join("README.md")).unwrap();
        assert!(readme.contains("多端发布与编译策略") && readme.contains("微信小游戏") && readme.contains("共享核心 src/core"), "{}", readme);
        let fe_readme = fs::read_to_string(dir.join("frontend/README.md")).unwrap();
        assert!(fe_readme.contains("发布平台：Web（浏览器 H5）、微信小游戏、抖音小游戏、其他（QQ 小游戏）"), "{}", fe_readme);
        assert!(fe_readme.contains("多端发布与编译策略") && fe_readme.contains("共享核心 src/core"), "{}", fe_readme);
        let prompt = game_design_prompt_block(&dir);
        assert!(prompt.contains("多端同时编译") && prompt.contains("禁止按平台各写一份重复玩法"), "{}", prompt);
        assert!(prompt.contains("共享核心 src/core") && prompt.contains("wx.*") && prompt.contains("tt.*"), "{}", prompt);
        assert!(prompt.contains("其他平台「QQ 小游戏」"), "{}", prompt);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn game_design_roundtrip_prompt_and_non_minigame_guard() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_MINIGAME, "phaser", "none", "");
        o.name = "design-game".into();
        o.orientation = "portrait".into();
        o.description = "竖屏躲避赛：吃金币得分，撞障碍扣血".into();
        generate(&o, "").unwrap();
        let dir = root.join("design-game");

        // 新建即落默认设计卡；读取与保存往返
        let state = game_design_state(&dir).unwrap();
        assert!(!state.from_template, "新建小游戏应已写入默认设计卡");
        assert!(state.content.contains("竖屏躲避赛"), "{}", state.content);
        assert!(state.content.contains("核心循环"), "{}", state.content);
        assert!(state.content.contains("540×960"), "{}", state.content);
        assert!(state.content.contains("game-balance.json"), "设计卡模板应提到数值卡: {}", state.content);
        assert!(state.content.contains("类型玩法检查清单与常见坑"), "设计卡模板应自动注入类型检查清单: {}", state.content);
        assert!(state.content.contains("首局"), "设计卡模板应包含首局引导检查项: {}", state.content);
        // 新建小游戏同时落默认数值卡模板与小游戏专项检查模板
        assert!(dir.join(".forge/game-balance.json").is_file());
        assert!(dir.join(".forge/game-special.json").is_file());
        let bal = crate::game_balance::game_balance_state(&dir).unwrap();
        assert!(bal.from_template, "新建默认数值卡应标记为模板");
        assert!(bal.params.iter().any(|p| p.key == "player.maxHp"));
        assert!(bal.params.iter().any(|p| p.key == "cost.upgradeGrowth"));
        assert!(bal.params.iter().any(|p| p.key == "level.totalWaves"));

        let saved = save_game_design(&dir, "## 核心循环\n- 新玩法内容").unwrap();
        assert!(!saved.from_template);
        assert_eq!(game_design_state(&dir).unwrap().content, "## 核心循环\n- 新玩法内容\n");
        let prompt = game_design_prompt_block(&dir);
        assert!(prompt.contains("玩法设计卡") && prompt.contains("新玩法内容"), "{}", prompt);
        assert!(prompt.contains("小游戏数值卡"), "设计卡提示词应同时注入数值卡: {}", prompt);
        assert!(prompt.contains("小游戏专项检查"), "设计卡提示词应注入小游戏专项检查: {}", prompt);
        assert!(prompt.contains("常见坑"), "设计卡提示词应注入类型常见坑: {}", prompt);
        assert!(save_game_design(&dir, "   ").unwrap_err().contains("不能为空"));

        // 非小游戏项目：读取/保存都被拒绝，聊天提示词也不注入设计卡
        let pc_root = tmp_root();
        let mut pc = opts(&pc_root, KIND_PC, "react", "none", "tailwind");
        pc.name = "pc-app".into();
        generate(&pc, "").unwrap();
        let pc_dir = pc_root.join("pc-app");
        assert!(game_design_state(&pc_dir).unwrap_err().contains("仅用于小游戏"));
        assert!(save_game_design(&pc_dir, "x").unwrap_err().contains("仅用于小游戏"));
        assert!(game_design_prompt_block(&pc_dir).is_empty());
        assert!(!pc_dir.join(".forge/game-design.md").exists());
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(pc_root).unwrap();
    }

    #[test]
    fn minigame_portrait_orientation_reaches_all_engines() {
        for engine in GAME_ENGINES {
            let root = tmp_root();
            let mut o = opts(&root, KIND_MINIGAME, engine, "none", "");
            o.name = format!("portrait-{}", engine);
            o.orientation = "portrait".into();
            let meta = generate(&o, "").unwrap();
            let dir = root.join(format!("portrait-{}", engine));
            assert_eq!(meta.orientation, "portrait");
            match engine {
                "godot" => {
                    let project = fs::read_to_string(dir.join("frontend/project.godot")).unwrap();
                    assert!(project.contains("viewport_width=540") && project.contains("viewport_height=960"), "{}", project);
                    assert!(project.contains("handheld/orientation=1"), "{}", project);
                }
                "laya" => {
                    let ps = fs::read_to_string(dir.join("frontend/settings/PlayerSettings.json")).unwrap();
                    assert!(ps.contains("\"screenMode\": \"vertical\"") && ps.contains("\"designWidth\": 540") && ps.contains("\"designHeight\": 960"), "{}", ps);
                    let scene = fs::read_to_string(dir.join("frontend/assets/Scene.ls")).unwrap();
                    assert!(scene.contains("\"width\": 540") && scene.contains("\"height\": 960"), "{}", scene);
                }
                "talos" => {
                    let manifest = fs::read_to_string(dir.join("frontend/argus.project.json")).unwrap();
                    let mv: serde_json::Value = serde_json::from_str(&manifest).unwrap();
                    assert_eq!(mv["window"]["width"], 540);
                    assert_eq!(mv["window"]["height"], 960);
                }
                _ => {
                    let main_ts = fs::read_to_string(dir.join("frontend/src/main.ts")).unwrap();
                    assert!(main_ts.contains("const W = 540;") && main_ts.contains("const H = 960;"), "{}", main_ts);
                }
            }
            let readme = fs::read_to_string(dir.join("README.md")).unwrap();
            assert!(readme.contains("竖屏 9:16") && readme.contains("540×960"), "{}", readme);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn pending_game_engines_are_rejected_with_clear_message() {
        for engine in PENDING_GAME_ENGINES {
            let root = tmp_root();
            let mut o = opts(&root, KIND_MINIGAME, engine, "none", "");
            o.name = format!("pending-{}", engine);
            let err = generate(&o, "").unwrap_err();
            assert!(err.contains("待开发"), "{}", err);
            assert!(err.to_lowercase().contains(engine), "{}", err);
            assert!(!root.join(format!("pending-{}", engine)).exists(), "待开发引擎不应留下半成品目录");
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn kind_gate_lock_is_explicit_for_every_kind() {
        for kind in [KIND_PC, KIND_MOBILE, KIND_MINIPROGRAM, KIND_UNIAPP, KIND_MINIGAME] {
            let gate = kind_gate_rule(kind);
            assert!(gate.contains("项目类型硬门禁"), "{}", gate);
            assert!(gate.contains(kind_label(kind)), "{}", gate);
            assert!(gate.contains("以所选类型为准"), "{}", gate);
        }
        let full = kind_gate_rule_full(KIND_MINIGAME, "godot", "portrait");
        assert!(full.contains("Godot 4"), "{}", full);
        assert!(full.contains("竖屏 9:16") && full.contains("540×960"), "{}", full);
        assert!(full.contains("禁止改用其它引擎或切换横竖屏"), "{}", full);
        assert!(full.contains("完整可玩循环") && full.contains("重新开始"), "{}", full);
        let pc = generate_gate_for_non_game();
        assert!(pc.contains("PC") && !pc.contains("小游戏选型同样锁定"), "{}", pc);
    }

    fn generate_gate_for_non_game() -> String {
        kind_gate_rule_full(KIND_PC, "react", "portrait")
    }

    #[test]
    fn minigame_normalizes_unknown_engine_to_phaser() {
        let root = tmp_root();
        let mut o = opts(&root, KIND_MINIGAME, "react", "none", "antd");
        o.name = "fallback-game".into();
        let meta = generate(&o, "").unwrap();
        assert_eq!(meta.kind, KIND_MINIGAME);
        assert_eq!(meta.frontend, "phaser");
        assert_eq!(meta.ui, "none");
        assert!(root.join("fallback-game/frontend/src/main.ts").is_file());
        assert!(!root.join("fallback-game/frontend/src/App.jsx").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn quality_checklist_is_type_specific_and_skips_minigame() {
        let pc = quality_checklist(KIND_PC, "react", "none");
        assert!(pc.contains("PC 端质量清单") && pc.contains("加载中"), "{}", pc);
        assert!(!pc.contains("rpx") && !pc.contains("后端"), "{}", pc);
        let mobile = quality_checklist(KIND_MOBILE, "react", "node-express");
        assert!(mobile.contains("移动端 H5 质量清单") && mobile.contains("safe-area-inset-bottom"), "{}", mobile);
        assert!(mobile.contains("Node / Express"), "{}", mobile);
        let mini = quality_checklist(KIND_MINIPROGRAM, "wechat-native", "none");
        assert!(mini.contains("微信小程序质量清单") && mini.contains("document") && mini.contains("rpx"), "{}", mini);
        let uni = quality_checklist(KIND_UNIAPP, "uni-app", "python-fastapi");
        assert!(uni.contains("uni-app 质量清单") && uni.contains("#ifdef H5") && uni.contains("FastAPI"), "{}", uni);
        assert!(quality_checklist(KIND_MINIGAME, "phaser", "none").is_empty());
    }

    #[test]
    fn product_spec_generated_roundtrips_and_guards_kind() {
        let root = tmp_root();
        let o = opts(&root, KIND_PC, "react", "none", "tailwind");
        let meta = generate(&o, "").unwrap();
        let dir = std::path::PathBuf::from(&meta.path);
        let file = dir.join(PRODUCT_SPEC_REL);
        assert!(file.is_file(), "非小游戏项目应默认生成需求 / 验收卡");
        let initial = product_spec_state(&dir).unwrap();
        assert!(!initial.from_template);
        assert!(initial.content.contains("验收清单") && initial.content.contains("测试项目"), "{}", initial.content);
        assert!(initial.content.contains("首页") && initial.content.contains("订单"));

        let saved = save_product_spec(&dir, "# 新需求卡\n- [ ] 新验收项").unwrap();
        assert!(!saved.from_template && saved.content.contains("新验收项"));
        let block = product_spec_prompt_block(&dir);
        assert!(block.contains("新验收项") && block.contains(".forge/product-spec.md"), "{}", block);
        assert!(save_product_spec(&dir, "   ").unwrap_err().contains("不能为空"));

        // 小游戏走玩法设计卡，不生成通用需求 / 验收卡
        let mut go = opts(&root, KIND_MINIGAME, "phaser", "none", "none");
        go.name = "小游戏项目".into();
        go.pages.clear();
        let gm = generate(&go, "").unwrap();
        let gdir = std::path::PathBuf::from(&gm.path);
        assert!(!gdir.join(PRODUCT_SPEC_REL).exists());
        assert!(product_spec_state(&gdir).unwrap_err().contains("玩法设计卡"));
        assert!(save_product_spec(&gdir, "内容").unwrap_err().contains("玩法设计卡"));
        assert!(product_spec_prompt_block(&gdir).is_empty());

        fs::remove_dir_all(root).unwrap();
    }

}
