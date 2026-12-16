//! 版本与更新检查（检查层）。
//!
//! 这里只负责「发现新版本」：拉 GitHub Releases 的 latest，跟当前版本比，
//! 返回版本号、更新说明与安装包直链。真正的下载 / 验签 / 替换 / 重启由前端
//! 调用 `tauri-plugin-updater` 完成（v1.0.5 起），失败时回退到下载页。
//!
//! 仓库地址是编译期常量——发版时只改这一处（或改 `UPDATE_REPO` 即可指向 fork）。

/// 发布仓库。改 fork 时只改这里。
pub const UPDATE_REPO: &str = "ysanyu/forge-ai-workbench";

/// 可选的 CDN 镜像清单（Cloudflare R2 等），由发版 CI 同步。
///
/// 配了就先走镜像：比 GitHub API 快、不占每小时 60 次的限流额度；镜像不可用时
/// 自动回落到 `api.github.com`。空串表示没配，行为和以前一致。
pub const UPDATE_MIRROR_MANIFEST: &str = "";

/// Gitee 镜像仓库（`owner/repo`）。发版 CI 会把安装包与改写后的 `latest.json`
/// 同步到这个仓库；应用优先从 Gitee 读清单，国内网络更稳。仓库未创建 / 未同步时
/// 请求快速失败并自动回落到 GitHub，不影响更新检查。
pub const UPDATE_GITEE_REPO: &str = "ysanyu/forge-ai-workbench";

/// 解析语义化版本。允许前缀 `v`，预发布后缀（`-beta.1`）与构建元数据（`+sha`）忽略。
///
/// 返回 `(major, minor, patch)`；不是版本号就返回 `None`（用来拒绝脏 tag）。
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let s = raw.trim();
    let s = s.strip_prefix('v').or_else(|| s.strip_prefix('V')).unwrap_or(s);
    // 掐掉预发布/构建元数据：1.2.3-beta.1+build.7 → 1.2.3
    let core = s.split(['-', '+']).next().unwrap_or("");
    let mut it = core.split('.');
    let major = it.next()?.parse::<u64>().ok()?;
    let minor = it.next()?.parse::<u64>().ok()?;
    // 1.2 这种缺一位的也认（patch 记 0），但多了就不认
    let patch = match it.next() {
        Some(p) => p.parse::<u64>().ok()?,
        None => 0,
    };
    if it.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// `latest` 是否比 `current` 新。任一方不是合法版本号时按「不新」处理——宁可少报一次更新，也不误报。
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// 选一个当前平台能用的安装包：优先 Apple Silicon 的 dmg，其次任意 dmg，再次 app 压缩包。
fn pick_asset(platform: &str, names: &[String]) -> Option<String> {
    let prefer: &[&str] = match platform {
        "macos-aarch64" => &["aarch64.dmg", "aarch64.app.tar.gz", ".dmg", ".app.tar.gz"],
        "macos-x64" => &["x64.dmg", ".dmg", ".app.tar.gz"],
        "windows" => &[".msi", "setup.exe", ".exe"],
        _ => &[".dmg", ".app.tar.gz", ".msi", ".exe"],
    };
    for want in prefer {
        if let Some(n) = names.iter().find(|n| n.to_ascii_lowercase().contains(want)) {
            return Some(n.clone());
        }
    }
    None
}

/// 当前平台标识，只用于挑安装包。
pub fn platform_tag() -> &'static str {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "macos-aarch64"
        } else {
            "macos-x64"
        }
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// 给前端的更新检查结果。
#[derive(Debug, Clone, serde::Serialize)]
pub struct UpdateInfo {
    /// 当前版本（来自应用包元信息）
    pub current: String,
    /// 线上最新版本（已去掉 `v` 前缀）
    pub latest: String,
    /// 是否真的有新版
    pub has_update: bool,
    /// Release 页面地址，一定有
    pub url: String,
    /// 安装包直链（挑不到就为空，让用户去 Release 页面自己下）
    pub asset_url: Option<String>,
    pub asset_name: Option<String>,
    /// 更新说明，按 1200 字截断（前端还要再折一次）
    pub notes: String,
    pub published_at: String,
    /// 发布仓库，前端拼「在 GitHub 查看」用
    pub repo: String,
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("\n…（更新说明已截断，完整内容见 Release 页面）");
    out
}

/// Release 静态清单地址：`github.com/.../releases/latest/download/latest.json`。
///
/// 这是 Tauri updater 的标准端点，GitHub 会用 302 跳到资产 CDN。
/// 它**不消耗 `api.github.com` 的匿名配额**（60 次/小时/IP），所以优先走它。
pub fn web_manifest_url() -> String {
    format!(
        "https://github.com/{}/releases/latest/download/latest.json",
        UPDATE_REPO
    )
}

/// 直接从 Release 资产取 `latest.json`。
///
/// 弱网 / 国内网络可能连不上 `github.com`，超时设短一点（8 秒），
/// 失败后由调用方回落到 `api.github.com`，两条路都能出结果。
fn fetch_web_manifest(current: &str) -> Result<serde_json::Value, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| format!("创建网络客户端失败: {}", e))?;
    let resp = client
        .get(web_manifest_url())
        .header("User-Agent", format!("Forge/{}", current))
        .send()
        .map_err(|e| format!("连不上 GitHub 发布页：{}", e))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub 发布页返回 {}", resp.status()));
    }
    let v: serde_json::Value = resp
        .json()
        .map_err(|e| format!("更新清单格式不对：{}", e))?;
    if v.get("version").and_then(|x| x.as_str()).is_none() {
        return Err("更新清单里没有版本号".into());
    }
    Ok(v)
}

/// 限流时给一个「还有多久能再试」的提示，读 GitHub 的 `x-ratelimit-reset`。
fn rate_limit_hint(resp: &reqwest::blocking::Response) -> String {
    let reset = resp
        .headers()
        .get("x-ratelimit-reset")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let Some(reset) = reset else {
        return String::new();
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mins = reset.saturating_sub(now).div_ceil(60);
    if mins > 0 {
        format!("，约 {} 分钟后再试", mins)
    } else {
        String::new()
    }
}

/// 拉 GitHub Releases 的 latest（走 `api.github.com`，在多数网络下都能通）。
fn fetch_release_json(current: &str) -> Result<serde_json::Value, String> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", UPDATE_REPO);
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("创建网络客户端失败: {}", e))?;
    let resp = client
        .get(&url)
        .header("User-Agent", format!("Forge/{}", current))
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("连不上 GitHub：{}", e))?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(format!(
            "{} 还没有发布任何版本，暂时无从检查更新",
            UPDATE_REPO
        ));
    }
    if resp.status() == reqwest::StatusCode::FORBIDDEN {
        return Err(format!(
            "GitHub 接口限流了（未登录时每小时 60 次）{}。也可以稍后重试，或到 https://github.com/{}/releases 手动下载",
            rate_limit_hint(&resp),
            UPDATE_REPO
        ));
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub 返回 {}", resp.status()));
    }

    resp.json()
        .map_err(|e| format!("解析 GitHub 响应失败: {}", e))
}

/// Release 里 `latest.json` 的 API 资产地址。
///
/// 应用内更新不读 `github.com/.../releases/latest/download/latest.json`（部分网络连不上
/// github.com），而是用 API 把清单取回来。纯函数，方便单测。
pub fn manifest_asset_url(release: &serde_json::Value) -> Result<String, String> {
    let tag = release
        .get("tag_name")
        .and_then(|x| x.as_str())
        .unwrap_or("这个版本");
    let id = release
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|arr| {
            arr.iter().find(|a| {
                a.get("name").and_then(|n| n.as_str()) == Some("latest.json")
            })
        })
        .and_then(|a| a.get("id"))
        .and_then(|i| i.as_u64())
        .ok_or_else(|| {
            format!(
                "{} 还没有自动更新包（latest.json），请到发布页手动下载安装包",
                tag
            )
        })?;
    Ok(format!(
        "https://api.github.com/repos/{}/releases/assets/{}",
        UPDATE_REPO, id
    ))
}

/// 当前平台可接受的清单键，按优先级排列。
///
/// Windows 的 Tauri 清单只有 `-nsis` / `-msi` 两个变体，没有裸的
/// `windows-x86_64`；这里兼容三种写法，避免拿不到安装包地址。
fn manifest_target_keys() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            &["darwin-aarch64", "darwin-aarch64-app"]
        } else {
            &["darwin-x86_64", "darwin-x86_64-app"]
        }
    } else if cfg!(target_os = "windows") {
        &["windows-x86_64-nsis", "windows-x86_64", "windows-x86_64-msi"]
    } else {
        &["linux-x86_64"]
    }
}

/// 从 CDN 镜像取清单；没配或取失败返回 `None`，由调用方回落 GitHub API。
fn fetch_mirror_manifest(current: &str) -> Option<serde_json::Value> {
    if UPDATE_MIRROR_MANIFEST.is_empty() {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .ok()?;
    let resp = client
        .get(UPDATE_MIRROR_MANIFEST)
        .header("User-Agent", format!("Forge/{}", current))
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: serde_json::Value = resp.json().ok()?;
    // 格式不对（比如 CDN 返回了错误页）就当没有镜像，别把坏数据交给 updater
    v.get("version").and_then(|x| x.as_str())?;
    Some(v)
}

/// Gitee 镜像的静态清单地址（仓库默认分支可能是 master 或 main，两个都试）。
pub fn gitee_manifest_urls() -> Vec<String> {
    if UPDATE_GITEE_REPO.is_empty() {
        return Vec::new();
    }
    vec![
        format!("https://gitee.com/{}/raw/master/latest.json", UPDATE_GITEE_REPO),
        format!("https://gitee.com/{}/raw/main/latest.json", UPDATE_GITEE_REPO),
    ]
}

/// 从 Gitee 镜像仓库读取 `latest.json`；未配置 / 仓库还没同步 / 网络不通时返回 None。
///
/// 加时间戳查询参数绕开 Gitee raw 的 CDN 缓存，避免发新版后还读到旧清单。
fn fetch_gitee_manifest(current: &str) -> Option<serde_json::Value> {
    let urls = gitee_manifest_urls();
    if urls.is_empty() {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .build()
        .ok()?;
    let bust = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    for base in urls {
        let sep = if base.contains('?') { '&' } else { '?' };
        let url = format!("{}{}t={}", base, sep, bust);
        let Ok(resp) = client
            .get(&url)
            .header("User-Agent", format!("Forge/{}", current))
            .send()
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(v) = resp.json::<serde_json::Value>() else {
            continue;
        };
        // 格式不对（比如仓库不存在返回 HTML 错误页）就当没有镜像
        if v.get("version").and_then(|x| x.as_str()).is_some() {
            return Some(v);
        }
    }
    None
}

/// 按用户选择的更新线路改写清单里的平台下载地址。
///
/// Gitee 镜像清单的 `platforms[target].url` 保留 GitHub 标准地址（给 GitHub /
/// ghfast / gh-proxy 用），并额外带 `forge_gitee[target]` 映射；选 Gitee 线路时
/// 把平台地址换成 Gitee 镜像地址。其它线路不改清单。
pub fn apply_channel_to_manifest(
    manifest: &mut serde_json::Value,
    channel: Option<&str>,
) -> Result<(), String> {
    if normalize_channel(channel) != "gitee" {
        return Ok(());
    }
    let gitee: std::collections::HashMap<String, String> = manifest
        .get("forge_gitee")
        .and_then(|m| m.as_object())
        .ok_or_else(|| "这个版本还没有同步 Gitee 镜像，请换 GitHub 官方或加速线路".to_string())?
        .iter()
        .filter_map(|(k, v)| {
            v.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| (k.clone(), s.to_string()))
        })
        .collect();
    let supported = manifest_target_keys()
        .iter()
        .any(|k| gitee.contains_key(*k));
    if !supported {
        return Err("Gitee 镜像里没有当前平台的安装包，请换其它下载线路".to_string());
    }
    let Some(platforms) = manifest.get_mut("platforms").and_then(|p| p.as_object_mut()) else {
        return Err("更新清单里没有可用的平台安装包".to_string());
    };
    for (key, entry) in platforms.iter_mut() {
        if let Some(url) = gitee.get(key) {
            entry["url"] = serde_json::Value::String(url.clone());
        }
    }
    Ok(())
}

/// 由 `latest.json` 直接组装检查结果（镜像路径用，不再请求 GitHub API）。
fn info_from_manifest(current: &str, v: &serde_json::Value) -> Result<UpdateInfo, String> {
    let raw = v
        .get("version")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "更新清单里没有版本号".to_string())?;
    let latest = parse_semver(raw)
        .ok_or_else(|| format!("更新清单里的版本号「{}」不合法", raw))?;
    let latest_str = format!("{}.{}.{}", latest.0, latest.1, latest.2);
    let entry = v
        .get("platforms")
        .and_then(|p| manifest_target_keys().iter().find_map(|k| p.get(*k)));
    let asset_url = entry
        .and_then(|e| e.get("url"))
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());
    let asset_name = asset_url
        .as_deref()
        .and_then(|u| u.rsplit('/').next())
        .map(|s| s.to_string());
    let use_gitee_page = v.get("forge_gitee").is_some() && !UPDATE_GITEE_REPO.is_empty();
    Ok(UpdateInfo {
        current: current.to_string(),
        has_update: is_newer(&latest_str, current),
        latest: latest_str.clone(),
        // 清单里没有 Release 页面地址；按版本号拼出对应 tag 的发布页。
        // 来自 Gitee 镜像的清单优先给 Gitee 发布页，国内打开更快。
        url: if use_gitee_page {
            format!(
                "https://gitee.com/{}/releases/tag/v{}",
                UPDATE_GITEE_REPO, latest_str
            )
        } else {
            format!(
                "https://github.com/{}/releases/tag/v{}",
                UPDATE_REPO, latest_str
            )
        },
        asset_url,
        asset_name,
        notes: truncate_chars(v.get("notes").and_then(|x| x.as_str()).unwrap_or(""), 1200),
        published_at: v
            .get("pub_date")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        repo: UPDATE_REPO.to_string(),
    })
}

/// 把清单里的 `api.github.com/.../assets/<id>` 换成 Release 资产的
/// `browser_download_url`（`github.com/.../download/<tag>/<file>`）。
///
/// 原因：api 资产地址在部分网络会卡在重定向、速度只有十几 KB/s；而
/// `github.com/.../download/...` 是标准下载地址，第三方反代（ghfast 等）
/// 也认这个形式，可以做加速兜底。包仍然由 updater 校验签名，代理改不了包。
pub fn apply_release_download_urls(manifest: &mut serde_json::Value, release: &serde_json::Value) {
    let mut by_api = std::collections::HashMap::new();
    if let Some(assets) = release.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            if let (Some(api), Some(web)) = (
                a.get("url").and_then(|x| x.as_str()),
                a.get("browser_download_url").and_then(|x| x.as_str()),
            ) {
                by_api.insert(api.to_string(), web.to_string());
            }
        }
    }
    if let Some(platforms) = manifest.get_mut("platforms").and_then(|p| p.as_object_mut()) {
        for entry in platforms.values_mut() {
            if let Some(url) = entry.get("url").and_then(|u| u.as_str()) {
                if let Some(web) = by_api.get(url) {
                    entry["url"] = serde_json::Value::String(web.clone());
                }
            }
        }
    }
}

/// 从 Release 的 `expanded_assets` 页面抠出所有 `releases/download/...` 链接。
///
/// 静态 `latest.json` 里的 url 是 `api.github.com/.../assets/<id>`，不带文件名；
/// 换回标准下载地址后，ghfast / gh-proxy 才能代理。纯函数，方便单测。
pub fn extract_asset_links(html: &str) -> Vec<String> {
    let needle = format!("/{}/releases/download/", UPDATE_REPO);
    let mut out: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find(&needle) {
        let tail = &rest[i..];
        let end = tail.find('"').unwrap_or(tail.len());
        let path = &tail[..end];
        // .sig 是签名文件，不是要下载的安装包
        if !path.ends_with(".sig") {
            let full = format!("https://github.com{}", path);
            if !out.contains(&full) {
                out.push(full);
            }
        }
        rest = &rest[i + needle.len()..];
    }
    out
}

/// 平台键 → 安装包文件名特征（Tauri 产物命名约定）。
fn pick_platform_asset(platform: &str, links: &[String]) -> Option<String> {
    let prefers: &[&str] = match platform {
        "darwin-aarch64" | "darwin-aarch64-app" => &["_aarch64.app.tar.gz"],
        "darwin-x86_64" | "darwin-x86_64-app" => &["_x64.app.tar.gz"],
        // Windows 应用内更新优先 NSIS（不需要管理员权限）
        "windows-x86_64" | "windows-x86_64-nsis" => &["_x64-setup.exe", "_x64_en-US.msi"],
        "windows-x86_64-msi" => &["_x64_en-US.msi", "_x64-setup.exe"],
        "linux-x86_64" => &[".appimage.tar.gz", ".appimage"],
        _ => &[],
    };
    for want in prefers {
        let want = want.to_ascii_lowercase();
        if let Some(u) = links.iter().find(|u| u.to_ascii_lowercase().contains(&want)) {
            return Some(u.clone());
        }
    }
    None
}

/// 把静态清单里的 `api.github.com/.../assets/<id>` 换成标准下载地址。
///
/// 取一次 Release 的 `expanded_assets` 网页（不占 API 配额）拿文件名；
/// 取不到就保留原地址——下载仍能工作，只是不能走反代加速。
fn rewrite_web_manifest_urls(manifest: &mut serde_json::Value, current: &str) {
    let Some(version) = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::to_string)
    else {
        return;
    };
    let needs_rewrite = manifest
        .get("platforms")
        .and_then(|p| p.as_object())
        .map(|p| {
            p.values().any(|e| {
                e.get("url")
                    .and_then(|u| u.as_str())
                    .map(|u| u.contains("api.github.com/"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    if !needs_rewrite {
        return;
    }
    let Ok(links) = fetch_release_asset_links(&version, current) else {
        return;
    };
    let Some(platforms) = manifest.get_mut("platforms").and_then(|p| p.as_object_mut()) else {
        return;
    };
    for (key, entry) in platforms.iter_mut() {
        let Some(url) = entry.get("url").and_then(|u| u.as_str()) else {
            continue;
        };
        if !url.contains("api.github.com/") {
            continue;
        }
        if let Some(link) = pick_platform_asset(key, &links) {
            entry["url"] = serde_json::Value::String(link);
        }
    }
}

/// 取 Release 资产列表页面上的下载链接。
fn fetch_release_asset_links(version: &str, current: &str) -> Result<Vec<String>, String> {
    let url = format!(
        "https://github.com/{}/releases/expanded_assets/v{}",
        UPDATE_REPO, version
    );
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|e| format!("创建网络客户端失败: {}", e))?;
    let resp = client
        .get(&url)
        .header("User-Agent", format!("Forge/{}", current))
        .send()
        .map_err(|e| format!("连不上 GitHub 发布页：{}", e))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub 发布页返回 {}", resp.status()));
    }
    let html = resp.text().map_err(|e| format!("读取发布页失败：{}", e))?;
    Ok(extract_asset_links(&html))
}

/// 下载线路。默认走 GitHub 官方地址；用户可在更新弹窗里自主选加速线路。
/// 反代只当传输通道用；`Update::install` 会校验 minisign 签名，改过的包装不上。
pub const UPDATE_CHANNELS: &[(&str, &str)] = &[
    ("github", "GitHub 官方"),
    ("gitee", "Gitee 镜像"),
    ("ghfast", "ghfast 加速"),
    ("ghproxy", "gh-proxy 加速"),
];

/// 归一化前端传来的线路名，未知值一律回落到 GitHub 官方。
pub fn normalize_channel(raw: Option<&str>) -> &'static str {
    let s = raw.unwrap_or("").trim();
    UPDATE_CHANNELS
        .iter()
        .find(|(id, _)| *id == s)
        .map(|(id, _)| *id)
        .unwrap_or("github")
}

/// 按用户选择的线路生成下载地址。只返回一条，不再自动切换。
pub fn download_candidates(primary: &str, channel: Option<&str>) -> Vec<String> {
    match normalize_channel(channel) {
        "ghfast" if primary.starts_with("https://github.com/") => {
            vec![format!("https://ghfast.top/{}", primary)]
        }
        "ghproxy" if primary.starts_with("https://github.com/") => {
            vec![format!("https://gh-proxy.com/{}", primary)]
        }
        // 官方线路走原地址；非 GitHub 地址（自有 CDN）也原样使用
        _ => vec![primary.to_string()],
    }
}

/// 取应用内更新用的清单（`latest.json`）。
///
/// 优先 CDN 镜像（`UPDATE_MIRROR_MANIFEST`），没配或不可用时走 `api.github.com`。
/// 清单里的下载地址在镜像模式下指向 CDN；GitHub API 模式下本来就是
/// `api.github.com` 的资产接口。两条路都不依赖 github.com。
/// 返回原始 JSON，安装时交给 `Updater::restore_update`，不用再联网。
pub fn fetch_manifest(current: &str) -> Result<serde_json::Value, String> {
    if let Some(v) = fetch_mirror_manifest(current) {
        return Ok(v);
    }
    if let Some(v) = fetch_gitee_manifest(current) {
        return Ok(v);
    }
    // 静态 latest.json 不占 API 配额，优先走；连不上 github.com 再回落 API。
    // 清单里的 api 资产地址换回标准下载地址，保留 ghfast / gh-proxy 加速能力。
    if let Ok(mut v) = fetch_web_manifest(current) {
        rewrite_web_manifest_urls(&mut v, current);
        return Ok(v);
    }
    let release = fetch_release_json(current)?;
    let url = manifest_asset_url(&release)?;
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("创建网络客户端失败: {}", e))?;
    let resp = client
        .get(&url)
        // 资产接口必须显式要二进制，否则回的是资产的 JSON 元信息
        .header("Accept", "application/octet-stream")
        .header("User-Agent", format!("Forge/{}", current))
        .send()
        .map_err(|e| format!("下载更新清单失败：{}", e))?;
    if !resp.status().is_success() {
        return Err(format!("下载更新清单失败：GitHub 返回 {}", resp.status()));
    }
    let mut v: serde_json::Value = resp
        .json()
        .map_err(|e| format!("更新清单格式不对：{}", e))?;
    if v.get("version").and_then(|x| x.as_str()).is_none() {
        return Err("更新清单里没有版本号，可能没传完整，请到发布页手动下载".into());
    }
    // 换成标准下载地址（github.com/.../download/...），既能直连，也能走反代加速
    apply_release_download_urls(&mut v, &release);
    Ok(v)
}

/// 真正发请求的那一层（阻塞）。命令行与测试都可直接调用。
pub fn fetch_latest(current: &str) -> Result<UpdateInfo, String> {
    // 配了 CDN 镜像就先走镜像，拿不到再问 GitHub
    if let Some(v) = fetch_mirror_manifest(current) {
        return info_from_manifest(current, &v);
    }
    // Gitee 镜像清单同样带版本、说明与下载地址，国内优先走它
    if let Some(v) = fetch_gitee_manifest(current) {
        if let Ok(info) = info_from_manifest(current, &v) {
            return Ok(info);
        }
    }
    // 优先读 Release 上的静态 latest.json：不消耗 api.github.com 的匿名配额，
    // 避免共享出口 IP 把 60 次/小时用完导致「接口限流」。
    if let Ok(v) = fetch_web_manifest(current) {
        if let Ok(info) = info_from_manifest(current, &v) {
            return Ok(info);
        }
    }
    let v = fetch_release_json(current)?;
    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "响应里没有 tag_name".to_string())?;
    let latest = parse_semver(tag)
        .ok_or_else(|| format!("tag「{}」不是合法的语义化版本号", tag))?;

    let names: Vec<String> = v
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let picked = pick_asset(platform_tag(), &names);
    let asset_url = picked.as_ref().and_then(|name| {
        v.get("assets")
            .and_then(|a| a.as_array())
            .and_then(|arr| {
                arr.iter()
                    .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(name.as_str()))
            })
            .and_then(|a| a.get("browser_download_url"))
            .and_then(|u| u.as_str())
            .map(|s| s.to_string())
    });

    let latest_str = format!("{}.{}.{}", latest.0, latest.1, latest.2);
    let fallback_url = format!("https://github.com/{}/releases", UPDATE_REPO);
    Ok(UpdateInfo {
        current: current.to_string(),
        has_update: is_newer(&latest_str, current),
        latest: latest_str,
        url: v
            .get("html_url")
            .and_then(|x| x.as_str())
            .unwrap_or(&fallback_url)
            .to_string(),
        asset_url,
        asset_name: picked,
        notes: truncate_chars(
            v.get("body").and_then(|x| x.as_str()).unwrap_or(""),
            1200,
        ),
        published_at: v
            .get("published_at")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        repo: UPDATE_REPO.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_prefixed_versions() {
        assert_eq!(parse_semver("1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("  V0.1.0  "), Some((0, 1, 0)));
        // 预发布与构建元数据不影响排序
        assert_eq!(parse_semver("1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_semver("1.2.3+build.7"), Some((1, 2, 3)));
        // 缺 patch 认 0
        assert_eq!(parse_semver("1.2"), Some((1, 2, 0)));
    }

    #[test]
    fn rejects_non_versions() {
        for bad in ["", "latest", "1.2.3.4", "1.x.0", "v", "1..2"] {
            assert_eq!(parse_semver(bad), None, "{:?} 不该被当成版本号", bad);
        }
    }

    #[test]
    fn newer_compares_each_component_not_lexically() {
        // 字符串比较会把 1.10.0 判成比 1.9.0 旧，这是最常见的低级错
        assert!(is_newer("1.10.0", "1.9.0"));
        assert!(is_newer("2.0.0", "1.99.99"));
        assert!(!is_newer("1.2.3", "1.2.3"));
        assert!(!is_newer("1.2.3", "1.2.4"));
        assert!(is_newer("v1.2.4", "1.2.3"));
    }

    #[test]
    fn finds_latest_json_asset_for_in_app_update() {
        let release = serde_json::json!({
            "tag_name": "v1.2.0",
            "assets": [
                { "id": 11, "name": "Forge_1.2.0_aarch64.app.tar.gz" },
                { "id": 42, "name": "latest.json" }
            ]
        });
        assert_eq!(
            manifest_asset_url(&release).unwrap(),
            format!(
                "https://api.github.com/repos/{}/releases/assets/42",
                UPDATE_REPO
            )
        );
    }

    #[test]
    fn explains_missing_manifest_instead_of_silent_spinner() {
        let release = serde_json::json!({ "tag_name": "v1.2.0", "assets": [] });
        let err = manifest_asset_url(&release).unwrap_err();
        assert!(err.contains("v1.2.0"), "错误信息要带上版本号：{}", err);
        assert!(err.contains("latest.json"), "错误信息要说清缺什么：{}", err);
    }

    /// 真实网络端到端：取一次线上 latest.json，确认格式能被 updater 解析、
    /// 且下载地址是可用的 https 链接。
    /// 平时不跑（`cargo test --lib -- --ignored` 才跑），发版前手动验一次。
    #[test]
    #[ignore]
    fn e2e_manifest_is_parseable_and_downloadable() {
        let manifest = fetch_manifest("1.0.5").expect("线上应能取到 latest.json");
        let release: tauri_plugin_updater::RemoteRelease =
            serde_json::from_value(manifest).expect("latest.json 应能被 updater 解析");
        assert!(!release.version.to_string().is_empty());
        let url = release
            .download_url(platform_tag_for_test())
            .expect("当前平台应有下载地址");
        assert_eq!(url.scheme(), "https", "下载地址必须是 https：{}", url);
    }

    #[test]
    fn extracts_and_matches_release_asset_links() {
        let html = r#"
            <a href="/ysanyu/forge-ai-workbench/releases/download/v1.1.12/Forge_1.1.12_aarch64.app.tar.gz">arm</a>
            <a href="/ysanyu/forge-ai-workbench/releases/download/v1.1.12/Forge_1.1.12_aarch64.app.tar.gz.sig">sig</a>
            <a href="/ysanyu/forge-ai-workbench/releases/download/v1.1.12/Forge_1.1.12_x64.app.tar.gz">x64</a>
            <a href="/ysanyu/forge-ai-workbench/releases/download/v1.1.12/Forge_1.1.12_x64-setup.exe">win</a>
            <a href="/ysanyu/forge-ai-workbench/releases/download/v1.1.12/Forge_1.1.12_x64_en-US.msi">msi</a>
            <a href="/ysanyu/forge-ai-workbench/releases/download/v1.1.12/latest.json">manifest</a>
        "#;
        let links = extract_asset_links(html);
        assert_eq!(links.len(), 5, "签名文件不该进列表: {:?}", links);
        assert!(links.iter().all(|l| l.starts_with("https://github.com/")));

        assert!(pick_platform_asset("darwin-aarch64", &links).unwrap().ends_with("_aarch64.app.tar.gz"));
        assert!(pick_platform_asset("darwin-x86_64", &links).unwrap().ends_with("_x64.app.tar.gz"));
        assert!(pick_platform_asset("windows-x86_64-nsis", &links).unwrap().ends_with("_x64-setup.exe"));
        assert!(pick_platform_asset("windows-x86_64-msi", &links).unwrap().ends_with("_x64_en-US.msi"));
    }

    #[test]
    fn web_manifest_url_avoids_api_rate_limit() {
        let url = web_manifest_url();
        assert!(url.starts_with("https://github.com/"), "{}", url);
        assert!(url.ends_with("/releases/latest/download/latest.json"), "{}", url);
        assert!(!url.contains("api.github.com"), "静态清单不该占 API 配额：{}", url);
    }

    #[test]
    fn rewrites_asset_api_urls_to_browser_download_urls() {
        let release = serde_json::json!({
            "assets": [{
                "url": "https://api.github.com/repos/o/r/releases/assets/42",
                "browser_download_url": "https://github.com/o/r/releases/download/v1.2.0/F.app.tar.gz"
            }]
        });
        let mut manifest = serde_json::json!({
            "version": "1.2.0",
            "platforms": {
                "darwin-aarch64": {
                    "signature": "sig",
                    "url": "https://api.github.com/repos/o/r/releases/assets/42"
                }
            }
        });
        apply_release_download_urls(&mut manifest, &release);
        assert_eq!(
            manifest["platforms"]["darwin-aarch64"]["url"],
            "https://github.com/o/r/releases/download/v1.2.0/F.app.tar.gz"
        );
    }

    #[test]
    fn download_channels_follow_user_choice() {
        let gh = "https://github.com/o/r/releases/download/v1/F.tar.gz";
        // 默认或未知值都走 GitHub 官方，且只给一条，不再自动换线路
        assert_eq!(download_candidates(gh, None), vec![gh.to_string()]);
        assert_eq!(download_candidates(gh, Some("bogus")), vec![gh.to_string()]);
        assert_eq!(
            download_candidates(gh, Some("ghfast")),
            vec!["https://ghfast.top/https://github.com/o/r/releases/download/v1/F.tar.gz".to_string()]
        );
        assert_eq!(
            download_candidates(gh, Some("ghproxy")),
            vec!["https://gh-proxy.com/https://github.com/o/r/releases/download/v1/F.tar.gz".to_string()]
        );
        // 自有 CDN（R2 等）没有代理选项，原样使用
        let cdn = "https://pub-x.r2.dev/v1/F.tar.gz";
        assert_eq!(download_candidates(cdn, Some("ghfast")), vec![cdn.to_string()]);
        // Gitee 线路使用清单里替换后的 Gitee 地址，不再套其它反代
        let gitee = "https://gitee.com/o/r/releases/download/v1/F.tar.gz";
        assert_eq!(download_candidates(gitee, Some("gitee")), vec![gitee.to_string()]);
        assert!(UPDATE_CHANNELS.iter().any(|(id, _)| *id == "gitee"));
    }

    #[test]
    fn gitee_channel_switches_platform_urls_and_reports_missing_mirror() {
        let mut manifest = serde_json::json!({
            "version": "2.8.0",
            "platforms": {
                "darwin-aarch64": {
                    "signature": "sig",
                    "url": "https://github.com/o/r/releases/download/v2.8.0/F_aarch64.app.tar.gz"
                },
                "windows-x86_64-nsis": {
                    "signature": "sig2",
                    "url": "https://github.com/o/r/releases/download/v2.8.0/F_x64-setup.exe"
                }
            },
            "forge_gitee": {
                "darwin-aarch64": "https://gitee.com/o/r/releases/download/v2.8.0/F_aarch64.app.tar.gz",
                "windows-x86_64-nsis": "https://gitee.com/o/r/releases/download/v2.8.0/F_x64-setup.exe"
            }
        });
        // 其它线路不改动清单
        apply_channel_to_manifest(&mut manifest, Some("github")).unwrap();
        assert!(manifest["platforms"]["darwin-aarch64"]["url"]
            .as_str()
            .unwrap()
            .starts_with("https://github.com/"));
        // Gitee 线路换成镜像地址
        apply_channel_to_manifest(&mut manifest, Some("gitee")).unwrap();
        assert_eq!(
            manifest["platforms"][manifest_target_keys()[0]]["url"]
                .as_str()
                .unwrap()
                .contains("gitee.com"),
            true
        );
        assert_eq!(
            manifest["platforms"]["windows-x86_64-nsis"]["url"],
            "https://gitee.com/o/r/releases/download/v2.8.0/F_x64-setup.exe"
        );
        // 老版本清单没有 forge_gitee：明确报错而不是悄悄走 GitHub
        let mut old = serde_json::json!({
            "version": "2.7.0",
            "platforms": {
                manifest_target_keys()[0]: { "signature": "sig", "url": "https://github.com/o/r/F" }
            }
        });
        let err = apply_channel_to_manifest(&mut old, Some("gitee")).unwrap_err();
        assert!(err.contains("Gitee"), "{err}");
        // Gitee 清单地址包含 master / main 两个候选分支
        let urls = gitee_manifest_urls();
        assert!(urls.iter().any(|u| u.contains("/raw/master/latest.json")), "{urls:?}");
        assert!(urls.iter().any(|u| u.contains("/raw/main/latest.json")), "{urls:?}");
    }

    #[test]
    fn manifest_info_carries_version_notes_and_asset() {
        let mut platforms = serde_json::Map::new();
        platforms.insert(
            manifest_target_keys()[0].to_string(),
            serde_json::json!({
                "signature": "sig",
                "url": "https://pub-xxx.r2.dev/v1.2.0/Forge_1.2.0_aarch64.app.tar.gz"
            }),
        );
        let manifest = serde_json::json!({
            "version": "1.2.0",
            "notes": "修复了更新卡住的问题",
            "pub_date": "2026-12-11T02:39:16Z",
            "platforms": platforms
        });
        let info = info_from_manifest("1.1.1", &manifest).unwrap();
        assert_eq!(info.latest, "1.2.0");
        assert!(info.has_update);
        assert!(info.notes.contains("更新卡住"));
        assert_eq!(
            info.asset_url.as_deref(),
            Some("https://pub-xxx.r2.dev/v1.2.0/Forge_1.2.0_aarch64.app.tar.gz")
        );
        assert_eq!(info.asset_name.as_deref(), Some("Forge_1.2.0_aarch64.app.tar.gz"));
    }

    fn platform_tag_for_test() -> &'static str {
        manifest_target_keys()[0]
    }

    #[test]
    fn dirty_versions_never_report_update() {
        assert!(!is_newer("latest", "1.0.0"));
        assert!(!is_newer("1.0.0", "dev"));
    }

    #[test]
    fn picks_matching_installer_per_platform() {
        let names = vec![
            "Forge_1.0.0_x64.dmg".to_string(),
            "Forge_1.0.0_aarch64.dmg".to_string(),
            "Forge_1.0.0_x64-setup.exe".to_string(),
        ];
        assert_eq!(
            pick_asset("macos-aarch64", &names).as_deref(),
            Some("Forge_1.0.0_aarch64.dmg")
        );
        assert_eq!(pick_asset("macos-x64", &names).as_deref(), Some("Forge_1.0.0_x64.dmg"));
        assert_eq!(
            pick_asset("windows", &names).as_deref(),
            Some("Forge_1.0.0_x64-setup.exe")
        );
        // 只有 Windows 包时，macOS 不该硬塞一个 exe
        let only_win = vec!["Forge_1.0.0_x64-setup.exe".to_string()];
        assert_eq!(pick_asset("macos-aarch64", &only_win), None);
    }
}
