use std::fs;
use std::path::PathBuf;
use tauri::Manager;

/// 配置文件名，放在应用数据目录下。
const CONFIG_FILE: &str = "forge-config.json";

/// 缺陷列表的筛选条件。存本机，用户调过一次之后不用每次重设。
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct TapdFilter {
    /// open = 未关闭（默认），all = 全部
    #[serde(default)]
    pub status: String,
    /// 优先级标签；空 = 不限
    #[serde(default)]
    pub priority: String,
    /// 只看我负责的
    #[serde(default)]
    pub mine: bool,
    /// 标题 / ID 关键字
    #[serde(default)]
    pub keyword: String,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// 已废弃：早期版本的「项目总目录」。项目现在可以放在任意位置（见 `projects`），
    /// 这个字段只为让老配置能正常读出来，迁移时用来找回老项目，之后不再参与任何逻辑。
    #[serde(default)]
    pub output_root: Option<String>,
    /// 当前项目（项目根目录的绝对路径）
    pub active_project: Option<String>,
    pub claude_bin: Option<String>,
    pub model: Option<String>,
    /// 项目注册表：项目根目录的绝对路径列表。项目可放在任意目录，靠这张表聚合进来。
    #[serde(default)]
    pub projects: Vec<String>,
    /// 新建项目时默认展开的父目录（记住上次选的位置）
    #[serde(default)]
    pub last_project_dir: Option<String>,
    /// TAPD 个人访问令牌。存本机配置目录（不进项目仓库）。
    pub tapd_token: Option<String>,
    /// 当前绑定用于拉缺陷的项目
    pub tapd_workspace_id: Option<String>,
    pub tapd_workspace_name: Option<String>,
    /// TAPD 账号昵称，写评论时作为作者默认值
    pub tapd_nick: Option<String>,
    /// 缺陷筛选条件（重启后沿用）
    #[serde(default)]
    pub tapd_filter: Option<TapdFilter>,
    /// 蓝湖 Cookie（只存本机配置文件，不进项目仓库）
    #[serde(default)]
    pub ui_lanhu_cookie: Option<String>,
    /// Figma MCP 模式：remote（官方远程，需浏览器授权）| desktop（桌面端 3845 端口）
    #[serde(default)]
    pub ui_figma_mode: Option<String>,
    /// CoDesign 是否使用 Cookie 模式（否则用扫码登录的本地 profile）
    #[serde(default)]
    pub ui_codesign_cookie: Option<String>,
    /// 界面主题：system（跟随系统）| light | dark。空 = 跟随系统
    #[serde(default)]
    pub theme: Option<String>,
    /// 微信开发者工具路径（CLI / .app / exe 均可）。只存本机，留空自动探测。
    #[serde(default)]
    pub wechat_devtools_path: Option<String>,
    /// HBuilderX 路径（CLI / .app / exe 均可）。只存本机，留空自动探测。
    #[serde(default)]
    pub hbuilderx_path: Option<String>,
    /// Godot 4 路径（.app / 解压目录 / 可执行文件均可）。只存本机，留空自动探测。
    #[serde(default)]
    pub godot_path: Option<String>,
    /// 工具库 · 短视频解析服务（Redfox）API Key。只存本机配置文件，绝不回传前端。
    #[serde(default)]
    pub tool_redfox_key: Option<String>,
    /// 小游戏美术资产：豆包 / 火山方舟图像生成 API Key。只存本机 0600 配置，绝不回传前端或日志。
    #[serde(default)]
    pub doubao_api_key: Option<String>,
    /// 小游戏美术资产：豆包图像生成模型名（留空用内置默认值）。
    #[serde(default)]
    pub doubao_model: Option<String>,
    /// 小游戏美术资产：图像生成通道 doubao（火山方舟）| local（本机 OpenAI 兼容代理网关）。
    #[serde(default)]
    pub image_provider: Option<String>,
    /// 本地图像代理网关 API Key（只存本机 0600，不进项目、不回显）。
    #[serde(default)]
    pub local_image_api_key: Option<String>,
    /// 本地图像代理网关 Base URL（默认 http://127.0.0.1:7863/v1）。
    #[serde(default)]
    pub local_image_base_url: Option<String>,
    /// 本地图像代理模型名（默认 cn:hunyuan-image-alpha）。
    #[serde(default)]
    pub local_image_model: Option<String>,
    /// 代码页「一键部署」：WorkBuddy 云服务（CloudStudio）部署 API Key（CS_API_KEY）。
    /// 只存本机 0600 配置，绝不回传前端或写进日志。
    #[serde(default)]
    pub workbuddy_deploy_api_key: Option<String>,
    /// 代码页「一键部署」：云服务环境 external（外网，默认）| internal（内网 IOA）。
    #[serde(default)]
    pub workbuddy_deploy_env: Option<String>,
    /// 代码页「一键部署」：覆盖控制面 API 地址（高级设置，留空用环境预设）。
    #[serde(default)]
    pub workbuddy_deploy_paas_api: Option<String>,
    /// 代码页「一键部署」：覆盖数据面域名后缀（高级设置，留空用环境预设）。
    #[serde(default)]
    pub workbuddy_deploy_ws_domain: Option<String>,
    /// 工具库 · 短视频导出目录（记住上次成功导出的位置）。
    #[serde(default)]
    pub tool_export_dir: Option<String>,
    /// 工具库 · 短视频本地转写：用户指定的 whisper 可执行文件绝对路径。
    /// 只存本机 forge-config.json（0600），绝不回传原文到日志；留空时自动探测 PATH。
    #[serde(default)]
    pub tool_whisper_path: Option<String>,
    /// 工具库 · 短视频本地转写：使用的模型名（留空用内置默认值）。
    #[serde(default)]
    pub tool_whisper_model: Option<String>,
    /// 全局录制快捷键（tauri accelerator，例如 CommandOrControl+Alt+R）。空 = 默认值。
    #[serde(default)]
    pub recording_shortcut: Option<String>,
    /// 自升级开关：开启后持续在本机嗅探新技术 / 新功能并按确认流程自我迭代（不上传 GitHub）。
    #[serde(default)]
    pub self_upgrade: Option<bool>,
    /// 本地 bug 收集（默认开启，仅存本机，绝不上传）。
    #[serde(default)]
    pub bug_collect: Option<bool>,
    /// 运行期间优秀轮子 / 技能沉淀（默认开启，仅存本机，绝不上传）。
    #[serde(default)]
    pub wheel_collect: Option<bool>,
    /// 对话验收闭环：每轮对话后自动运行本地构建 / 测试 / lint（默认开启）。
    #[serde(default)]
    pub verify_auto: Option<bool>,
    /// 本地验收单条检查的超时时间（秒），默认 180。
    #[serde(default)]
    pub verify_timeout_secs: Option<u64>,
    /// 对话上下文估算预算（tokens），默认 200000。
    #[serde(default)]
    pub context_budget: Option<u32>,
    /// 上下文预算预警阈值（百分比），默认 70。
    #[serde(default)]
    pub context_warn_percent: Option<u32>,
    /// 达到阈值时自动压缩历史（默认关闭，避免打断用户）。
    #[serde(default)]
    pub context_auto_compress: Option<bool>,
    /// 上次选择的设计规范预设 id。
    #[serde(default)]
    pub design_preset: Option<String>,
    /// 懒人电子衣柜 · 手机外网访问（内网穿透）服务：cloudflared / natapp / cpolar / custom；空 = 未配置
    #[serde(default)]
    pub wardrobe_tunnel_provider: Option<String>,
    /// 内网穿透服务令牌（只存本机配置，界面 / 日志不回显原文）
    #[serde(default)]
    pub wardrobe_tunnel_token: Option<String>,
    /// 内网穿透命令模板（可用 {port} / {token} 占位；留空用服务默认命令）
    #[serde(default)]
    pub wardrobe_tunnel_command: Option<String>,
    /// 内网穿透公网地址（可留空自动从输出识别；识别不到时手动填）
    #[serde(default)]
    pub wardrobe_tunnel_public_url: Option<String>,
    /// WorkBuddy 管理面板：本机 workbuddy2api-panel 目录（可选，配置键 `workbuddyPanelDir`；留空自动查找 ~/WorkBuddy/*/workbuddy2api-panel）
    #[serde(default)]
    pub workbuddy_panel_dir: Option<String>,
}

fn non_empty_path(v: Option<&str>) -> Option<String> {
    v.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn first_existing(candidates: Vec<std::path::PathBuf>) -> Option<String> {
    candidates
        .into_iter()
        .find(|p| p.is_file() || p.is_dir())
        .map(|p| p.to_string_lossy().to_string())
}

fn home_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
}

/// 自动探测微信开发者工具。支持环境变量覆盖，其次查常见安装位置。
pub fn detect_wechat_devtools() -> Option<String> {
    if let Some(p) = non_empty_path(std::env::var("WECHAT_DEVTOOLS_PATH").ok().as_deref()) {
        if std::path::Path::new(&p).exists() {
            return Some(p);
        }
    }
    let mut c = Vec::new();
    #[cfg(target_os = "macos")]
    {
        for root in ["/Applications", "/Applications/Utilities"] {
            c.push(std::path::PathBuf::from(root).join("wechatwebdevtools.app/Contents/MacOS/cli"));
            c.push(std::path::PathBuf::from(root).join("微信web开发者工具.app/Contents/MacOS/cli"));
            c.push(std::path::PathBuf::from(root).join("微信开发者工具.app/Contents/MacOS/cli"));
            c.push(std::path::PathBuf::from(root).join("wechatwebdevtools.app"));
        }
        if let Some(home) = home_dir() {
            c.push(home.join("Applications/wechatwebdevtools.app/Contents/MacOS/cli"));
            c.push(home.join("Applications/微信开发者工具.app/Contents/MacOS/cli"));
        }
    }
    #[cfg(windows)]
    {
        for key in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(key) {
                let b = std::path::PathBuf::from(base);
                c.push(b.join("Tencent/微信web开发者工具/cli.bat"));
                c.push(b.join("Tencent/微信开发者工具/cli.bat"));
                c.push(b.join("微信开发者工具/cli.bat"));
                c.push(b.join("Programs/微信开发者工具/cli.bat"));
            }
        }
    }
    first_existing(c)
}

/// 自动探测 HBuilderX（uni-app 运行环境）。支持环境变量覆盖。
pub fn detect_hbuilderx() -> Option<String> {
    if let Some(p) = non_empty_path(std::env::var("HBUILDERX_PATH").ok().as_deref()) {
        if std::path::Path::new(&p).exists() {
            return Some(p);
        }
    }
    let mut c = Vec::new();
    #[cfg(target_os = "macos")]
    {
        c.push(std::path::PathBuf::from("/Applications/HBuilderX.app/Contents/MacOS/cli"));
        c.push(std::path::PathBuf::from("/Applications/HBuilderX.app/Contents/MacOS/HBuilderX"));
        c.push(std::path::PathBuf::from("/Applications/HBuilderX.app"));
        if let Some(home) = home_dir() {
            c.push(home.join("Applications/HBuilderX.app/Contents/MacOS/cli"));
        }
    }
    #[cfg(windows)]
    {
        for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(key) {
                let b = std::path::PathBuf::from(base);
                c.push(b.join("HBuilderX/HBuilderX.exe"));
                c.push(b.join("HBuilderX/cli.exe"));
                c.push(b.join("Programs/HBuilderX/HBuilderX.exe"));
            }
        }
    }
    if let Some(home) = home_dir() {
        c.push(home.join("HBuilderX/cli"));
        c.push(home.join("HBuilderX/HBuilderX"));
    }
    first_existing(c)
}

/// 只认这三个值，别的一律当「跟随系统」，避免脏配置把界面搞成无色。
pub fn normalize_theme(v: Option<&str>) -> &'static str {
    match v.map(|s| s.trim()) {
        Some("light") => "light",
        Some("dark") => "dark",
        _ => "system",
    }
}

fn config_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("无法获取应用配置目录: {}", e))?;
    Ok(dir.join(CONFIG_FILE))
}

pub fn load(app: &tauri::AppHandle) -> Config {
    match config_path(app) {
        Ok(path) if path.exists() => {
            let content = fs::read_to_string(&path).ok();
            match content.and_then(|c| serde_json::from_str::<Config>(&c).ok()) {
                Some(cfg) => cfg,
                None => Config::default(),
            }
        }
        _ => Config::default(),
    }
}

/// 把项目根目录登记进注册表（幂等）。返回是否真的新增了。
pub fn register(cfg: &mut Config, dir: &std::path::Path) -> bool {
    let abs = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let key = abs.to_string_lossy().to_string();
    if cfg.projects.iter().any(|p| p == &key) {
        return false;
    }
    cfg.projects.push(key);
    true
}

pub fn save(app: &tauri::AppHandle, cfg: &Config) -> Result<(), String> {
    let path = config_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {}", e))?;
    }
    let content = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(&path, content).map_err(|e| format!("写入配置失败: {}", e))?;
    // 配置里有 TAPD 访问令牌，收紧到仅本人可读（Windows 上跳过）
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_without_filter_still_loads() {
        // 老配置文件没有 tapdFilter 字段，加了筛选功能后不能因此读不出配置
        let old = r#"{"outputRoot":"/tmp/x","activeProject":"p1","tapdToken":"tok"}"#;
        let c: Config = serde_json::from_str(old).expect("老配置必须能解析");
        assert_eq!(c.output_root.as_deref(), Some("/tmp/x"));
        assert!(c.tapd_filter.is_none());
    }

    #[test]
    fn old_config_without_projects_registry_loads() {
        // 加注册表之前的配置没有 projects / lastProjectDir，必须照常读出
        let old = r#"{"outputRoot":"/tmp/x","activeProject":"p1"}"#;
        let c: Config = serde_json::from_str(old).unwrap();
        assert!(c.projects.is_empty());
        assert!(c.last_project_dir.is_none());
    }

    #[test]
    fn register_is_idempotent_and_ignores_duplicates() {
        let dir = std::env::temp_dir().join(format!("forge-reg-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let mut c = Config::default();
        assert!(register(&mut c, &dir));
        assert!(!register(&mut c, &dir), "同一个目录不该登记两次");
        assert_eq!(c.projects.len(), 1);
        // 存的是绝对路径，前端与命令层统一按路径寻址
        assert!(std::path::Path::new(&c.projects[0]).is_absolute());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn filter_roundtrips_in_camel_case() {
        let f = TapdFilter {
            status: "all".into(),
            priority: "紧急".into(),
            mine: true,
            keyword: "乱码".into(),
        };
        let json = serde_json::to_string(&f).unwrap();
        assert!(json.contains("\"status\":\"all\""), "要输出 camelCase: {}", json);
        assert!(json.contains("\"keyword\":\"乱码\""));
        let back: TapdFilter = serde_json::from_str(&json).unwrap();
        assert!(back.mine && back.priority == "紧急");
    }

    #[test]
    fn partial_filter_json_falls_back_to_defaults() {
        // 前端只传变动字段时，缺的字段要取默认值而不是报错
        let f: TapdFilter = serde_json::from_str(r#"{"mine":true}"#).unwrap();
        assert!(f.mine);
        assert_eq!(f.status, "");
        assert_eq!(f.keyword, "");
    }

    #[test]
    fn theme_normalizes_unknown_to_system() {
        // 手改配置写了个 "solarized"，界面不能因此变透明：一律回落跟随系统
        assert_eq!(normalize_theme(Some("light")), "light");
        assert_eq!(normalize_theme(Some(" dark ")), "dark");
        assert_eq!(normalize_theme(Some("solarized")), "system");
        assert_eq!(normalize_theme(None), "system");
    }

    #[test]
    fn old_config_without_theme_loads() {
        let c: Config = serde_json::from_str(r#"{"activeProject":"/tmp/p"}"#).unwrap();
        assert!(c.theme.is_none());
    }

    #[test]
    fn old_config_without_tool_fields_loads() {
        let c: Config = serde_json::from_str(r#"{"activeProject":"/tmp/p"}"#).unwrap();
        assert!(c.tool_redfox_key.is_none());
        assert!(c.doubao_api_key.is_none());
        assert!(c.doubao_model.is_none());
        assert!(c.image_provider.is_none());
        assert!(c.local_image_api_key.is_none());
        assert!(c.tool_export_dir.is_none());
    }

    #[test]
    fn old_config_without_local_insights_loads() {
        let c: Config = serde_json::from_str(r#"{"activeProject":"/tmp/p"}"#).unwrap();
        assert!(c.bug_collect.is_none());
        assert!(c.wheel_collect.is_none());
        assert!(c.self_upgrade.is_none());
    }

    #[test]
    fn old_config_without_verify_and_context_loads() {
        let c: Config = serde_json::from_str(r#"{"activeProject":"/tmp/p"}"#).unwrap();
        assert!(c.verify_auto.is_none());
        assert!(c.verify_timeout_secs.is_none());
        assert!(c.context_budget.is_none());
        assert!(c.design_preset.is_none());
    }

    #[test]
    fn old_config_without_devtools_paths_loads() {
        let c: Config = serde_json::from_str(r#"{"activeProject":"/tmp/p"}"#).unwrap();
        assert!(c.wechat_devtools_path.is_none());
        assert!(c.hbuilderx_path.is_none());
        assert!(c.godot_path.is_none());
    }

    #[test]
    fn devtools_detection_ignores_blank_saved_path() {
        assert_eq!(non_empty_path(Some("   ")), None);
        assert_eq!(non_empty_path(Some("  /Applications/x ")), Some("/Applications/x".into()));
        // 自动检测不会因为常见目录都不存在而报错，只返回 None
        let _ = detect_wechat_devtools();
        let _ = detect_hbuilderx();
    }
}
