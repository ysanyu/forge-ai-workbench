//! 代码页「一键部署」：使用 WorkBuddy 云服务（CloudStudio 沙箱工作空间）部署静态站点。
//!
//! 协议与 WorkBuddy 内置 `cloudstudio-deploy` 技能同款：
//! 1. PaaS 控制面创建工作空间（没有可复用的旧工作空间时）→ 取 session token
//! 2. 数据面轮询沙箱就绪 → 上传内置静态文件服务 `_serve.js`
//! 3. 本地 tar.gz 打包静态产物 → 上传 → 沙箱内解压
//! 4. 写自启动配置（沙箱重启后恢复）→ 启动静态服务
//! 5. PaaS 取分享链接 → 校验数据面可访问
//!
//! 部署记录写 `<项目>/.forge/deploy.json`（含分享链接 / 工作空间），前端据此把
//! 「一键部署」按钮切换成部署地址、点击直接打开。API Key 只存本机 0600 配置
//! （`forge-config.json` 的 `workbuddyDeployApiKey`），日志与界面不回显。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const ENV_EXTERNAL: &str = "external";
pub const ENV_INTERNAL: &str = "internal";

/// 沙箱里静态文件服务监听的端口（与 WorkBuddy cloudstudio-deploy 技能一致）。
pub const DEFAULT_PORT: u16 = 3000;
/// 部署记录相对项目根目录的路径。
pub const RECORD_REL: &str = ".forge/deploy.json";
/// 沙箱数据面端口：65213 = workspace API（filesystem / console），65310 = PTY（autostart）。
const PORT_API: u16 = 65213;
const PORT_PTY: u16 = 65310;
const REMOTE_ROOT: &str = "/workspace";
const ARCHIVE_NAME: &str = "deploy-bundle.tar.gz";
const READY_TIMEOUT: Duration = Duration::from_secs(120);
const READY_POLL_INTERVAL: Duration = Duration::from_secs(2);
const VERIFY_ATTEMPTS: usize = 3;
const VERIFY_INTERVAL: Duration = Duration::from_secs(2);

const PRESET_EXTERNAL_PAAS: &str = "https://api.ap-beijing.sandbox.cloudstudio.club";
const PRESET_EXTERNAL_DOMAIN: &str = "e2b.ap-beijing.sandbox.cloudstudio.club";
const PRESET_INTERNAL_PAAS: &str = "http://api.tc-nanjing.sandbox.codebuddy.woa.com";
const PRESET_INTERNAL_DOMAIN: &str = "e2b.tc-nanjing.sandbox.codebuddy.woa.com";

/// 缺 Key 时的统一提示（说清哪里错了 + 下一步做什么）。
pub const NO_KEY_MSG: &str = "还没有配置 WorkBuddy 云服务部署 API Key：请打开右上角「设置 → 云服务部署（WorkBuddy）」，填写 CloudStudio API Key（CS_API_KEY）并保存，再点「一键部署」。";

/// 按约定白名单查找的静态产物目录（相对候选根，按顺序优先）。
const STATIC_DIRS: &[&str] = &[
    "dist",
    "build",
    "out",
    "output",
    "public",
    "www",
    "docs",
    "_site",
    ".output/public",
    ".next/out",
];
/// 候选源码根：项目根 + 常见前端 / 小游戏子目录。
const SOURCE_SUBDIRS: &[&str] = &["frontend", "game", "web", "client", "h5"];
/// `package.json` 里可用来构建的脚本名（按顺序优先）。
const BUILD_SCRIPTS: &[&str] = &["build", "build:prod", "build:production", "generate", "export"];

/// 沙箱里运行的通用静态文件服务（SPA fallback / MIME / 路径遍历防护）。
const SERVE_JS: &str = r##"
const http = require("http");
const fs   = require("fs");
const path = require("path");

const PORT = parseInt(process.env.PORT || "3000", 10);
const ROOT = process.env.ROOT || "/workspace";

const MIME = {
  html:"text/html; charset=utf-8", js:"application/javascript; charset=utf-8",
  mjs:"application/javascript; charset=utf-8", css:"text/css; charset=utf-8",
  json:"application/json; charset=utf-8", svg:"image/svg+xml",
  png:"image/png", jpg:"image/jpeg", jpeg:"image/jpeg", gif:"image/gif",
  ico:"image/x-icon", webp:"image/webp", woff:"font/woff", woff2:"font/woff2",
  ttf:"font/ttf", eot:"application/vnd.ms-fontobject", mp4:"video/mp4",
  webm:"video/webm", pdf:"application/pdf", xml:"application/xml",
  txt:"text/plain; charset=utf-8", map:"application/json",
};

http.createServer((req, res) => {
  let url = req.url.split("?")[0].split("#")[0];
  if (url === "/") url = "/index.html";
  const fp = path.join(ROOT, decodeURIComponent(url));
  if (!fp.startsWith(ROOT)) { res.writeHead(403); return res.end("Forbidden"); }
  const ext = path.extname(fp).slice(1).toLowerCase();
  fs.readFile(fp, (err, data) => {
    if (err) {
      fs.readFile(path.join(ROOT, "index.html"), (e2, d2) => {
        res.writeHead(e2 ? 404 : 200, { "Content-Type": "text/html; charset=utf-8" });
        res.end(e2 ? "Not Found" : d2);
      });
    } else {
      res.writeHead(200, { "Content-Type": MIME[ext] || "application/octet-stream" });
      res.end(data);
    }
  });
}).listen(PORT, () => console.log("Static server on port " + PORT + ", root: " + ROOT));
"##;

// ---------------------------------------------------------------------------
// 配置
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct DeployConfig {
    pub api_key: String,
    pub env: String,
    /// 覆盖控制面 API 地址（高级设置 / 测试用）。
    pub paas_api: Option<String>,
    /// 覆盖数据面域名后缀（高级设置 / 测试用）。
    pub ws_domain: Option<String>,
    /// 覆盖数据面地址（测试用：所有端口都指向同一个本地 mock 服务）。
    pub ws_base_override: Option<String>,
}

impl Default for DeployConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            env: ENV_EXTERNAL.to_string(),
            paas_api: None,
            ws_domain: None,
            ws_base_override: None,
        }
    }
}

pub fn normalize_env(raw: Option<&str>) -> &'static str {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("internal") => ENV_INTERNAL,
        _ => ENV_EXTERNAL,
    }
}

pub fn is_configured(cfg: &crate::config::Config) -> bool {
    cfg.workbuddy_deploy_api_key
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
}

pub fn config_from(app_cfg: &crate::config::Config) -> DeployConfig {
    DeployConfig {
        api_key: app_cfg
            .workbuddy_deploy_api_key
            .clone()
            .unwrap_or_default()
            .trim()
            .to_string(),
        env: normalize_env(app_cfg.workbuddy_deploy_env.as_deref()).to_string(),
        paas_api: app_cfg
            .workbuddy_deploy_paas_api
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        ws_domain: app_cfg
            .workbuddy_deploy_ws_domain
            .clone()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        ws_base_override: None,
    }
}

// ---------------------------------------------------------------------------
// 部署记录（.forge/deploy.json）
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeployRecord {
    /// 分享链接（按钮显示 / 点击打开的部署地址）。
    #[serde(default)]
    pub share_link: String,
    /// 数据面直连地址。
    #[serde(default)]
    pub data_plane: String,
    /// 云沙箱工作空间 ID（下次部署复用它更新站点）。
    #[serde(default)]
    pub space_key: String,
    #[serde(default)]
    pub web_ide: String,
    /// 部署后校验数据面是否可访问。
    #[serde(default)]
    pub verified: bool,
    /// 实际部署的本地目录（相对项目根）。
    #[serde(default)]
    pub directory: String,
    #[serde(default)]
    pub entry_html: String,
    #[serde(default)]
    pub deployed_at: String,
    #[serde(default)]
    pub env: String,
}

pub fn record_path(project: &Path) -> PathBuf {
    project.join(RECORD_REL)
}

pub fn read_record(project: &Path) -> Option<DeployRecord> {
    let text = fs::read_to_string(record_path(project)).ok()?;
    serde_json::from_str::<DeployRecord>(&text).ok()
}

fn write_record(project: &Path, record: &DeployRecord) -> Result<(), String> {
    let path = record_path(project);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建部署记录目录（{}）：{}；请检查项目目录权限后重试。", parent.display(), e))?;
    }
    let text = serde_json::to_string_pretty(record)
        .map_err(|e| format!("无法序列化部署记录：{}；请重试。", e))?;
    fs::write(&path, text)
        .map_err(|e| format!("无法写入部署记录（{}）：{}；请检查项目目录权限后重试。", path.display(), e))
}

// ---------------------------------------------------------------------------
// 部署目录识别（静态产物 → 构建 → 纯静态站点）
// ---------------------------------------------------------------------------

fn source_roots(project: &Path) -> Vec<PathBuf> {
    let mut roots = vec![project.to_path_buf()];
    for sub in SOURCE_SUBDIRS {
        let p = project.join(sub);
        if p.is_dir() {
            roots.push(p);
        }
    }
    roots
}

/// 找现成的静态产物目录（含 index.html）：按 `dist` / `build` / `out` … 白名单顺序扫描。
pub fn find_static_dir(project: &Path) -> Option<PathBuf> {
    for root in source_roots(project) {
        for d in STATIC_DIRS {
            let p = root.join(d);
            if p.join("index.html").is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// 找带前端构建脚本的 `package.json`（返回目录 + 脚本名）。
pub fn find_build_root(project: &Path) -> Option<(PathBuf, String)> {
    for root in source_roots(project) {
        let pkg = root.join("package.json");
        if !pkg.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(&pkg) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let scripts = v.get("scripts");
        for name in BUILD_SCRIPTS {
            let ok = scripts
                .and_then(|s| s.get(*name))
                .and_then(|s| s.as_str())
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            if ok {
                return Some((root, (*name).to_string()));
            }
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedDeployDir {
    pub dir: PathBuf,
    /// 这次部署前是否自动跑了构建。
    pub built: bool,
    pub build_command: String,
}

/// 确定要部署的静态目录：已有产物直接用；有 build 脚本就自动构建；纯静态站点用根目录。
pub fn detect_deploy_dir(project: &Path) -> Result<ResolvedDeployDir, String> {
    if let Some(dir) = find_static_dir(project) {
        return Ok(ResolvedDeployDir { dir, built: false, build_command: String::new() });
    }
    if let Some((root, script)) = find_build_root(project) {
        return build_and_rescan(project, &root, &script);
    }
    for root in source_roots(project) {
        if root.join("index.html").is_file() {
            return Ok(ResolvedDeployDir { dir: root, built: false, build_command: String::new() });
        }
    }
    Err("没有找到可部署的静态站点：项目里既没有 dist / build / out 等含 index.html 的产物目录，也没有带 build 脚本的 package.json；请先构建前端，或确认这是根目录带 index.html 的纯静态站点后再试。".to_string())
}

fn build_and_rescan(project: &Path, root: &Path, script: &str) -> Result<ResolvedDeployDir, String> {
    let manager = crate::verify::package_manager(root);
    let Some(bin) = crate::verify::find_program(manager) else {
        return Err(format!(
            "没有找到 {}：一键部署需要先构建前端，请安装 Node.js（含 npm）后再点「一键部署」。",
            manager
        ));
    };
    let build_command = format!("{} run {}", manager, script);
    if !root.join("node_modules").is_dir() {
        let args: Vec<String> = match manager {
            "pnpm" => vec!["install".into(), "--reporter=append-only".into()],
            "npm" => vec!["install".into(), "--no-audit".into(), "--no-fund".into()],
            _ => vec!["install".into()],
        };
        let res = crate::verify::run_capture(root, &bin, &args, Duration::from_secs(240));
        if !res.ok {
            return Err(format!(
                "安装前端依赖失败（{} install）：{}；请先在终端里执行 `{} install` 修复后再点「一键部署」。",
                manager,
                crate::verify::output_tail(&res.output),
                manager
            ));
        }
    }
    let res = crate::verify::run_capture(
        root,
        &bin,
        &["run".to_string(), script.to_string()],
        Duration::from_secs(180),
    );
    if !res.ok {
        return Err(format!(
            "前端构建失败（{}）：{}；请先在终端里执行 `{}` 修复后再点「一键部署」。",
            build_command,
            crate::verify::output_tail(&res.output),
            build_command
        ));
    }
    if let Some(dir) = find_static_dir(project) {
        return Ok(ResolvedDeployDir { dir, built: true, build_command });
    }
    Err(format!(
        "`{}` 已执行成功，但没有找到含 index.html 的产物目录（如 dist / build / out）：请检查构建脚本的产物输出目录。",
        build_command
    ))
}

fn pack_dir(dir: &Path) -> Result<Vec<u8>, String> {
    let tmp = std::env::temp_dir().join(format!("forge-deploy-{}.tar.gz", uuid::Uuid::new_v4()));
    let mut cmd = Command::new("tar");
    cmd.arg("-czf").arg(&tmp).arg("-C").arg(dir).arg(".");
    // macOS 打包时不要带 ._* AppleDouble 伴生文件
    cmd.env("COPYFILE_DISABLE", "1");
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "无法调用系统 tar 打包部署目录（{}）：{}；请确认系统自带 tar 可用后重试。",
                dir.display(),
                e
            ));
        }
    };
    if !out.status.success() {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "打包部署目录失败（{}）：{}",
            dir.display(),
            clip_text(&String::from_utf8_lossy(&out.stderr), 200)
        ));
    }
    let bytes = fs::read(&tmp).map_err(|e| format!("读取部署包失败：{}；请重试。", e));
    let _ = fs::remove_file(&tmp);
    bytes
}

// ---------------------------------------------------------------------------
// 云服务端点与 HTTP
// ---------------------------------------------------------------------------

struct Endpoints {
    paas: String,
    ws_domain: String,
    ws_scheme: String,
}

fn endpoints(cfg: &DeployConfig) -> Endpoints {
    let internal = normalize_env(Some(&cfg.env)) == ENV_INTERNAL;
    let (paas, domain, scheme) = if internal {
        (PRESET_INTERNAL_PAAS, PRESET_INTERNAL_DOMAIN, "http")
    } else {
        (PRESET_EXTERNAL_PAAS, PRESET_EXTERNAL_DOMAIN, "https")
    };
    Endpoints {
        paas: cfg
            .paas_api
            .clone()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| paas.to_string()),
        ws_domain: cfg
            .ws_domain
            .clone()
            .map(|s| s.trim().trim_start_matches('.').trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| domain.to_string()),
        ws_scheme: scheme.to_string(),
    }
}

fn ws_base(ep: &Endpoints, port: u16, space_key: &str) -> String {
    format!("{}://{}-{}.{}", ep.ws_scheme, port, space_key, ep.ws_domain)
}

fn clip_text(s: &str, max: usize) -> String {
    let clean = s.replace(['\r', '\n'], " ");
    let trimmed = clean.trim();
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    let cut: String = trimmed.chars().take(max).collect();
    format!("{}…", cut)
}

fn http_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("无法创建网络客户端：{}；请重试。", e))
}

fn is_auth_error(status: reqwest::StatusCode, message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    status == reqwest::StatusCode::UNAUTHORIZED
        || status == reqwest::StatusCode::FORBIDDEN
        || m.contains("token")
        || m.contains("unauth")
        || m.contains("auth")
        || m.contains("forbidden")
        || m.contains("permission")
}

fn paas_post(
    client: &reqwest::blocking::Client,
    ep: &Endpoints,
    api_key: &str,
    path: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let url = format!("{}{}", ep.paas, path);
    let resp = client
        .post(&url)
        .bearer_auth(api_key)
        .json(body)
        .send()
        .map_err(|e| {
            format!(
                "无法连接 WorkBuddy 云服务（{}）：{}；请检查网络后重试。",
                ep.paas,
                clip_text(&e.to_string(), 160)
            )
        })?;
    let status = resp.status();
    let text = resp.text().unwrap_or_default();
    let data: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
        format!(
            "WorkBuddy 云服务返回了无法解析的内容（{}，HTTP {}）：{}",
            path,
            status.as_u16(),
            clip_text(&text, 160)
        )
    })?;
    let code = data.get("code").and_then(|c| c.as_i64());
    let message = data.get("message").and_then(|m| m.as_str()).unwrap_or("");
    if code != Some(0) {
        if is_auth_error(status, message) {
            return Err(format!(
                "WorkBuddy 云服务鉴权失败（{}）：{}。请打开「设置 → 云服务部署（WorkBuddy）」检查 CloudStudio API Key 是否正确 / 是否过期，保存后再试。",
                path,
                if message.is_empty() { "API Key 无效或无权限" } else { message }
            ));
        }
        return Err(format!(
            "WorkBuddy 云服务返回错误（{}）：{}；请稍后重试。",
            path,
            if message.is_empty() { clip_text(&text, 160) } else { message.to_string() }
        ));
    }
    Ok(data.get("data").cloned().unwrap_or(serde_json::Value::Null))
}

fn create_workspace(
    client: &reqwest::blocking::Client,
    ep: &Endpoints,
    api_key: &str,
) -> Result<(String, String), String> {
    let body = serde_json::json!({
        "expireAt": 0,
        "runtimeSpec": { "cpu": "1", "memory": "2g" },
        "storage": { "type": "cbd", "cbd": { "quota": "1G" } }
    });
    let data = paas_post(client, ep, api_key, "/workspaces", &body)?;
    let space_key = data
        .get("spaceKey")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if space_key.is_empty() {
        return Err("WorkBuddy 云服务没有返回工作空间 ID（spaceKey）：请稍后重试。".to_string());
    }
    let web_ide = data
        .pointer("/connections/webIDE")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok((space_key, web_ide))
}

fn create_session(
    client: &reqwest::blocking::Client,
    ep: &Endpoints,
    api_key: &str,
    space_key: &str,
) -> Result<String, String> {
    let data = paas_post(
        client,
        ep,
        api_key,
        &format!("/workspaces/{}/sessions", space_key),
        &serde_json::json!({}),
    )?;
    let token = data.get("token").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if token.is_empty() {
        return Err("WorkBuddy 云服务没有返回沙箱会话凭证（token）：请稍后重试。".to_string());
    }
    Ok(token)
}

fn get_share_link(
    client: &reqwest::blocking::Client,
    ep: &Endpoints,
    api_key: &str,
    space_key: &str,
    port: u16,
) -> Option<String> {
    let body = serde_json::json!({ "port": port, "expire": 157_680_000u64 });
    let data = paas_post(
        client,
        ep,
        api_key,
        &format!("/workspaces/{}/links", space_key),
        &body,
    )
    .ok()?;
    let host = data.get("host").and_then(|v| v.as_str()).unwrap_or("").trim();
    if host.is_empty() {
        return None;
    }
    let scheme = data.get("scheme").and_then(|v| v.as_str()).unwrap_or("https").trim();
    Some(format!("{}://{}", if scheme.is_empty() { "https" } else { scheme }, host))
}

fn wait_for_ready(
    client: &reqwest::blocking::Client,
    url: &str,
    token: &str,
    timeout: Duration,
) -> Result<(), String> {
    let started = Instant::now();
    loop {
        if let Ok(resp) = client.get(url).bearer_auth(token).send() {
            if resp.status().is_success() {
                return Ok(());
            }
        }
        if started.elapsed() >= timeout {
            return Err(format!(
                "云沙箱工作空间在 {} 秒内没有就绪：请检查网络后重试。",
                timeout.as_secs()
            ));
        }
        std::thread::sleep(READY_POLL_INTERVAL);
    }
}

fn upload_file(
    client: &reqwest::blocking::Client,
    base_api: &str,
    token: &str,
    remote_path: &str,
    bytes: Vec<u8>,
) -> Result<(), String> {
    let seg = remote_path.trim_start_matches('/');
    let url = format!("{}/filesystem/{}", base_api, seg);
    let resp = client
        .post(&url)
        .bearer_auth(token)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
        .body(bytes)
        .send()
        .map_err(|e| format!("上传部署文件失败（{}）：{}；请检查网络后重试。", seg, clip_text(&e.to_string(), 160)))?;
    let status = resp.status();
    if status.is_redirection() {
        return Err("上传被网络代理拦截（302）：请检查本机代理设置后重试。".to_string());
    }
    if !status.is_success() {
        let body = resp.text().unwrap_or_default();
        return Err(format!(
            "上传部署文件失败（{}，HTTP {}）：{}",
            seg,
            status.as_u16(),
            clip_text(&body, 160)
        ));
    }
    Ok(())
}

fn exec_console(
    client: &reqwest::blocking::Client,
    base_api: &str,
    token: &str,
    command: &str,
    timeout_ms: u32,
) -> Result<String, String> {
    let url = format!("{}/console", base_api);
    let resp = client
        .post(&url)
        .bearer_auth(token)
        .json(&serde_json::json!({ "command": command, "shell": "/bin/bash", "timeoutMs": timeout_ms }))
        .send()
        .map_err(|e| format!("云沙箱执行命令失败：{}；请检查网络后重试。", clip_text(&e.to_string(), 160)))?;
    let status = resp.status();
    let text = resp.text().unwrap_or_default();
    if status.is_redirection() {
        return Err("云沙箱执行命令被网络代理拦截（302）：请检查本机代理设置后重试。".to_string());
    }
    let data: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
        format!(
            "云沙箱执行命令返回异常（HTTP {}）：{}",
            status.as_u16(),
            clip_text(&text, 160)
        )
    })?;
    let exit = data.get("exitCode").and_then(|v| v.as_i64()).unwrap_or(-1);
    if exit != 0 {
        let stderr = data.get("stderr").and_then(|v| v.as_str()).unwrap_or("").trim();
        let stdout = data.get("stdout").and_then(|v| v.as_str()).unwrap_or("").trim();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(format!("云沙箱执行命令失败（退出码 {}）：{}", exit, clip_text(detail, 240)));
    }
    Ok(data.get("stdout").and_then(|v| v.as_str()).unwrap_or("").to_string())
}

fn set_auto_start(
    client: &reqwest::blocking::Client,
    base_pty: &str,
    token: &str,
    port: u16,
) -> Result<(), String> {
    let cmd = format!("PORT={} node {}/_serve.js", port, REMOTE_ROOT);
    let body = serde_json::json!({ "app": [{ "name": "app", "port": port, "cmd": cmd }] });
    let url = format!("{}/replaceCloudStudioConfig", base_pty);
    let resp = client
        .post(&url)
        .bearer_auth(token)
        .json(&body)
        .send()
        .map_err(|e| format!("写入云沙箱自启动配置失败：{}；请稍后重试。", clip_text(&e.to_string(), 160)))?;
    let status = resp.status();
    let text = resp.text().unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "写入云沙箱自启动配置失败（HTTP {}）：{}；请稍后重试。",
            status.as_u16(),
            clip_text(&text, 160)
        ));
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
        if v.get("status").and_then(|s| s.as_str()) == Some("error") {
            let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("自启动配置被沙箱拒绝");
            return Err(format!("云沙箱拒绝自启动配置：{}；请稍后重试。", clip_text(msg, 160)));
        }
    }
    Ok(())
}

fn verify_reachable(client: &reqwest::blocking::Client, url: &str) -> bool {
    for attempt in 0..VERIFY_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(VERIFY_INTERVAL);
        }
        if let Ok(resp) = client.get(url).send() {
            let s = resp.status();
            if s.is_success() || s.is_redirection() {
                return true;
            }
        }
    }
    false
}

struct DeployResult {
    share_link: String,
    data_plane: String,
    verified: bool,
}

fn deploy_to_workspace(
    client: &reqwest::blocking::Client,
    ep: &Endpoints,
    api_key: &str,
    space_key: &str,
    archive: &[u8],
    port: u16,
    ws_base_override: Option<&str>,
) -> Result<DeployResult, String> {
    let base_of = |p: u16| match ws_base_override {
        Some(b) => b.trim_end_matches('/').to_string(),
        None => ws_base(ep, p, space_key),
    };
    let token = create_session(client, ep, api_key, space_key)?;
    let base_api = base_of(PORT_API);
    let base_pty = base_of(PORT_PTY);
    let base_app = base_of(port);

    wait_for_ready(client, &format!("{}/getAutoRunLog", base_pty), &token, READY_TIMEOUT)?;

    // 注入静态文件服务 + 上传部署包
    upload_file(
        client,
        &base_api,
        &token,
        &format!("{}/_serve.js", REMOTE_ROOT),
        SERVE_JS.as_bytes().to_vec(),
    )?;
    upload_file(
        client,
        &base_api,
        &token,
        &format!("{}/{}", REMOTE_ROOT, ARCHIVE_NAME),
        archive.to_vec(),
    )?;
    exec_console(
        client,
        &base_api,
        &token,
        &format!(
            "cd {} && tar -xzf {} && rm -f {}",
            REMOTE_ROOT, ARCHIVE_NAME, ARCHIVE_NAME
        ),
        30_000,
    )?;

    // 自启动配置（沙箱重启后恢复）+ 主动启动静态服务
    set_auto_start(client, &base_pty, &token, port)?;
    let start_cmd = format!("PORT={} node {}/_serve.js", port, REMOTE_ROOT);
    exec_console(
        client,
        &base_api,
        &token,
        &format!("nohup bash -c '{}' > /tmp/app.log 2>&1 &\nsleep 2 && cat /tmp/app.log", start_cmd),
        30_000,
    )?;

    let data_plane = format!("{}/", base_app);
    let share_link = get_share_link(client, ep, api_key, space_key, port).unwrap_or_default();
    let verified = verify_reachable(client, &data_plane);
    Ok(DeployResult { share_link, data_plane, verified })
}

/// 一键部署入口：识别 / 构建静态站点 → 部署到 WorkBuddy 云服务 → 写 `.forge/deploy.json`。
pub fn deploy(project: &Path, cfg: &DeployConfig) -> Result<DeployRecord, String> {
    if cfg.api_key.trim().is_empty() {
        return Err(NO_KEY_MSG.to_string());
    }
    if !project.is_dir() {
        return Err(format!(
            "项目目录不存在（{}）：请重新打开项目后再点「一键部署」。",
            project.display()
        ));
    }
    let ep = endpoints(cfg);
    let client = http_client()?;
    let resolved = detect_deploy_dir(project)?;
    let archive = pack_dir(&resolved.dir)?;
    let port = DEFAULT_PORT;

    // 有上次的工作空间就复用它更新站点；复用失败（沙箱过期等）再新建工作空间。
    let prev_space = read_record(project)
        .map(|r| r.space_key)
        .unwrap_or_default()
        .trim()
        .to_string();
    let mut web_ide = String::new();
    let (space_key, result) = if !prev_space.is_empty() {
        match deploy_to_workspace(
            &client,
            &ep,
            &cfg.api_key,
            &prev_space,
            &archive,
            port,
            cfg.ws_base_override.as_deref(),
        ) {
            Ok(r) => (prev_space, r),
            Err(_) => {
                let (sk, ide) = create_workspace(&client, &ep, &cfg.api_key)?;
                web_ide = ide;
                let r = deploy_to_workspace(
                    &client,
                    &ep,
                    &cfg.api_key,
                    &sk,
                    &archive,
                    port,
                    cfg.ws_base_override.as_deref(),
                )?;
                (sk, r)
            }
        }
    } else {
        let (sk, ide) = create_workspace(&client, &ep, &cfg.api_key)?;
        web_ide = ide;
        let r = deploy_to_workspace(
            &client,
            &ep,
            &cfg.api_key,
            &sk,
            &archive,
            port,
            cfg.ws_base_override.as_deref(),
        )?;
        (sk, r)
    };

    let directory = resolved
        .dir
        .strip_prefix(project)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let record = DeployRecord {
        share_link: result.share_link,
        data_plane: result.data_plane,
        space_key,
        web_ide,
        verified: result.verified,
        directory: if directory.is_empty() { ".".to_string() } else { directory },
        entry_html: "index.html".to_string(),
        deployed_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        env: normalize_env(Some(&cfg.env)).to_string(),
    };
    write_record(project, &record)?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn temp_project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-deploy-test-{}-{}", name, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn env_normalization_and_endpoints() {
        assert_eq!(normalize_env(None), ENV_EXTERNAL);
        assert_eq!(normalize_env(Some(" INTERNAL ")), ENV_INTERNAL);
        assert_eq!(normalize_env(Some("unknown")), ENV_EXTERNAL);

        let ext = endpoints(&DeployConfig::default());
        assert_eq!(ext.paas, PRESET_EXTERNAL_PAAS);
        assert_eq!(ext.ws_scheme, "https");
        assert_eq!(ws_base(&ext, 3000, "abc"), "https://3000-abc.e2b.ap-beijing.sandbox.cloudstudio.club");

        let int = endpoints(&DeployConfig { env: ENV_INTERNAL.into(), ..Default::default() });
        assert_eq!(int.paas, PRESET_INTERNAL_PAAS);
        assert_eq!(int.ws_scheme, "http");

        let custom = endpoints(&DeployConfig {
            paas_api: Some("http://127.0.0.1:9999/".into()),
            ws_domain: Some(".example.test/".into()),
            ..Default::default()
        });
        assert_eq!(custom.paas, "http://127.0.0.1:9999");
        assert_eq!(custom.ws_domain, "example.test");
    }

    #[test]
    fn record_round_trip() {
        let dir = temp_project("record");
        assert!(read_record(&dir).is_none());
        let rec = DeployRecord {
            share_link: "https://demo.example.com/".into(),
            data_plane: "https://3000-abc.example.com/".into(),
            space_key: "abc".into(),
            verified: true,
            directory: "frontend/dist".into(),
            deployed_at: "2026-12-26 20:00:00".into(),
            env: ENV_EXTERNAL.into(),
            ..Default::default()
        };
        write_record(&dir, &rec).unwrap();
        assert_eq!(read_record(&dir), Some(rec));
        let raw = fs::read_to_string(record_path(&dir)).unwrap();
        assert!(raw.contains("\"shareLink\""), "{}", raw);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn static_dir_detection_order() {
        let dir = temp_project("detect");
        // 纯静态根 index.html
        fs::write(dir.join("index.html"), "<html>root</html>").unwrap();
        assert_eq!(detect_deploy_dir(&dir).unwrap().dir, dir);

        // dist 优先于根 index.html
        fs::create_dir_all(dir.join("dist")).unwrap();
        fs::write(dir.join("dist/index.html"), "<html>dist</html>").unwrap();
        let hit = detect_deploy_dir(&dir).unwrap();
        assert_eq!(hit.dir, dir.join("dist"));
        assert!(!hit.built);

        // 小游戏 frontend/dist 也能识别（白名单顺序：根 dist 优先）
        let game = temp_project("detect-game");
        fs::create_dir_all(game.join("frontend/dist")).unwrap();
        fs::write(game.join("frontend/dist/index.html"), "<html>game</html>").unwrap();
        assert_eq!(find_static_dir(&game).unwrap(), game.join("frontend/dist"));

        // 没有可部署站点时给出可执行报错
        let empty = temp_project("detect-empty");
        let err = detect_deploy_dir(&empty).unwrap_err();
        assert!(err.contains("没有找到可部署的静态站点"), "{}", err);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&game);
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn build_root_prefers_package_json_with_build_script() {
        let dir = temp_project("build-root");
        fs::create_dir_all(dir.join("frontend")).unwrap();
        fs::write(
            dir.join("frontend/package.json"),
            r#"{ "name": "demo", "scripts": { "dev": "vite", "build": "vite build" } }"#,
        )
        .unwrap();
        let (root, script) = find_build_root(&dir).unwrap();
        assert_eq!(root, dir.join("frontend"));
        assert_eq!(script, "build");

        // 没有 build 脚本的 package.json 不算
        let other = temp_project("build-root-none");
        fs::write(other.join("package.json"), r#"{ "scripts": { "dev": "vite" } }"#).unwrap();
        assert!(find_build_root(&other).is_none());
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&other);
    }

    #[test]
    fn deploy_requires_api_key() {
        let dir = temp_project("no-key");
        let err = deploy(&dir, &DeployConfig::default()).unwrap_err();
        assert!(err.contains("API Key"), "{}", err);
        assert!(err.contains("设置"), "{}", err);
        let _ = fs::remove_dir_all(&dir);
    }

    // ---- 本地 mock 云服务：验证完整部署协议 ----

    fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    struct MockServer {
        port: u16,
        hits: Arc<Mutex<Vec<String>>>,
        workspaces: Arc<Mutex<usize>>,
    }

    fn spawn_mock(require_key: &'static str) -> MockServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let hits2 = hits.clone();
        let workspaces = Arc::new(Mutex::new(0usize));
        let ws2 = workspaces.clone();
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
                let parts: Vec<&str> = req_line.split_whitespace().collect();
                let method = parts.first().copied().unwrap_or("");
                let path = parts.get(1).copied().unwrap_or("/");
                hits2.lock().unwrap().push(format!("{} {}", method, path));

                let (status, body): (&str, String) = if !auth_ok && path.starts_with("/workspaces") {
                    (
                        "401 Unauthorized",
                        r#"{"code":16,"message":"invalid token"}"#.to_string(),
                    )
                } else {
                    match (method, path) {
                        ("POST", "/workspaces") => {
                            *ws2.lock().unwrap() += 1;
                            (
                                "200 OK",
                                r#"{"code":0,"data":{"spaceKey":"space123","connections":{"webIDE":"https://ide.example.com"}}}"#.to_string(),
                            )
                        }
                        ("POST", p) if p.ends_with("/sessions") => {
                            ("200 OK", r#"{"code":0,"data":{"token":"tok-abc"}}"#.to_string())
                        }
                        ("GET", "/getAutoRunLog") => ("200 OK", r#"{"code":0}"#.to_string()),
                        ("POST", "/replaceCloudStudioConfig") => ("200 OK", r#"{"status":"ok"}"#.to_string()),
                        ("POST", "/console") => {
                            ("200 OK", r#"{"exitCode":0,"stdout":"ok","stderr":""}"#.to_string())
                        }
                        ("POST", p) if p.ends_with("/links") => (
                            "200 OK",
                            r#"{"code":0,"data":{"host":"demo.example.com","scheme":"https"}}"#.to_string(),
                        ),
                        ("POST", p) if p.starts_with("/filesystem/") => ("200 OK", String::new()),
                        ("GET", "/") => ("200 OK", "<html>ok</html>".to_string()),
                        _ => ("404 Not Found", r#"{"code":404,"message":"not found"}"#.to_string()),
                    }
                };
                let resp = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });
        MockServer { port, hits, workspaces }
    }

    #[test]
    fn deploy_against_mock_cloud_service_creates_then_reuses_workspace() {
        let mock = spawn_mock("test-key");
        let project = temp_project("mock-deploy");
        fs::create_dir_all(project.join("dist")).unwrap();
        fs::write(project.join("dist/index.html"), "<html>hello</html>").unwrap();

        let base = format!("http://127.0.0.1:{}", mock.port);
        let cfg = DeployConfig {
            api_key: "test-key".into(),
            env: ENV_INTERNAL.into(),
            paas_api: Some(base.clone()),
            ws_domain: None,
            ws_base_override: Some(base.clone()),
        };

        let rec = deploy(&project, &cfg).unwrap();
        assert_eq!(rec.share_link, "https://demo.example.com");
        assert_eq!(rec.space_key, "space123");
        assert_eq!(rec.web_ide, "https://ide.example.com");
        assert_eq!(rec.directory, "dist");
        assert!(rec.verified);
        assert!(*mock.workspaces.lock().unwrap() == 1);
        {
            let hits = mock.hits.lock().unwrap();
            let seq: Vec<&str> = hits.iter().map(|s| s.as_str()).collect();
            let idx = |needle: &str| seq.iter().position(|h| *h == needle);
            assert!(idx("POST /workspaces").is_some(), "{:?}", seq);
            assert!(idx("POST /workspaces/space123/sessions").is_some(), "{:?}", seq);
            assert!(idx("POST /filesystem/workspace/_serve.js").is_some(), "{:?}", seq);
            assert!(idx("POST /filesystem/workspace/deploy-bundle.tar.gz").is_some(), "{:?}", seq);
            assert!(idx("POST /console").is_some(), "{:?}", seq);
            assert!(idx("POST /replaceCloudStudioConfig").is_some(), "{:?}", seq);
            assert!(idx("POST /workspaces/space123/links").is_some(), "{:?}", seq);
            assert!(idx("GET /").is_some(), "{:?}", seq);
            // 顺序：创建工作空间 → 会话 → 上传 → 自启动 → 分享链接
            assert!(idx("POST /workspaces") < idx("POST /workspaces/space123/sessions"));
        }
        // 部署记录落盘，前端据此回显部署地址
        let raw = fs::read_to_string(project.join(RECORD_REL)).unwrap();
        assert!(raw.contains("https://demo.example.com"), "{}", raw);

        // 第二次部署复用上次的工作空间，不再新建
        let rec2 = deploy(&project, &cfg).unwrap();
        assert_eq!(rec2.space_key, "space123");
        assert_eq!(*mock.workspaces.lock().unwrap(), 1);

        // 错误 Key：明确提示去设置里检查 Key
        let bad = deploy(&project, &DeployConfig { api_key: "wrong".into(), ..cfg });
        let err = bad.unwrap_err();
        assert!(err.contains("鉴权失败"), "{}", err);
        assert!(err.contains("设置"), "{}", err);

        let _ = fs::remove_dir_all(&project);
    }
}
