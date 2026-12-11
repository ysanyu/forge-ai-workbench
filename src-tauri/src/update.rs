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
        return Err("GitHub 接口限流了（未登录时每小时 60 次），过一会儿再试".into());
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

/// 平台在更新清单里的键（`darwin-aarch64` / `windows-x86_64` …）。
pub fn manifest_target() -> &'static str {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "darwin-aarch64"
        } else {
            "darwin-x86_64"
        }
    } else if cfg!(target_os = "windows") {
        "windows-x86_64"
    } else {
        "linux-x86_64"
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

/// 由 `latest.json` 直接组装检查结果（镜像路径用，不再请求 GitHub API）。
fn info_from_manifest(current: &str, v: &serde_json::Value) -> Result<UpdateInfo, String> {
    let raw = v
        .get("version")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "更新清单里没有版本号".to_string())?;
    let latest = parse_semver(raw)
        .ok_or_else(|| format!("更新清单里的版本号「{}」不合法", raw))?;
    let latest_str = format!("{}.{}.{}", latest.0, latest.1, latest.2);
    let entry = v.get("platforms").and_then(|p| p.get(manifest_target()));
    let asset_url = entry
        .and_then(|e| e.get("url"))
        .and_then(|u| u.as_str())
        .map(|s| s.to_string());
    let asset_name = asset_url
        .as_deref()
        .and_then(|u| u.rsplit('/').next())
        .map(|s| s.to_string());
    Ok(UpdateInfo {
        current: current.to_string(),
        has_update: is_newer(&latest_str, current),
        latest: latest_str,
        // 清单里没有 Release 页面地址；浏览器打开的是发布页，不影响应用内更新
        url: format!("https://github.com/{}/releases", UPDATE_REPO),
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

/// 下载线路。默认走 GitHub 官方地址；用户可在更新弹窗里自主选加速线路。
/// 反代只当传输通道用；`Update::install` 会校验 minisign 签名，改过的包装不上。
pub const UPDATE_CHANNELS: &[(&str, &str)] = &[
    ("github", "GitHub 官方"),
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
    // 配了 CDN 镜像就先走镜像，拿不到再问 GitHub API
    if let Some(v) = fetch_mirror_manifest(current) {
        return info_from_manifest(current, &v);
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
    /// 且下载地址是 api.github.com（不经过 github.com）。
    /// 平时不跑（`cargo test --lib -- --ignored` 才跑），发版前手动验一次。
    #[test]
    #[ignore]
    fn e2e_manifest_is_parseable_and_stays_on_api_github() {
        let manifest = fetch_manifest("1.0.5").expect("线上应能取到 latest.json");
        let release: tauri_plugin_updater::RemoteRelease =
            serde_json::from_value(manifest).expect("latest.json 应能被 updater 解析");
        assert!(!release.version.to_string().is_empty());
        let url = release
            .download_url(platform_tag_for_test())
            .expect("当前平台应有下载地址");
        assert_eq!(
            url.host_str(),
            Some("api.github.com"),
            "下载地址不应依赖 github.com：{}",
            url
        );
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
    }

    #[test]
    fn manifest_info_carries_version_notes_and_asset() {
        let mut platforms = serde_json::Map::new();
        platforms.insert(
            manifest_target().to_string(),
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
        manifest_target()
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
