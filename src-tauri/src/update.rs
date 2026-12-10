//! 版本与更新检查。
//!
//! 「版本更新」不做自动替换二进制（那需要签名密钥与应用内自更新下载器，
//! 对一个没上架的应用是过度设计，反而容易把用户装上一个坏的包），
//! 而是做**检查 + 告知 + 给官方下载页**：
//! 拉 GitHub Releases 的 latest，跟当前 `tauri.conf.json` 里的版本比，
//! 有新版就告诉用户版本号、更新说明和下载地址，由用户自己决定。
//!
//! 仓库地址是编译期常量——发版时只改这一处（或改 `UPDATE_REPO` 即可指向 fork）。

/// 发布仓库。改 fork 时只改这里。
pub const UPDATE_REPO: &str = "ysanyu/forge-ai-workbench";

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

/// 真正发请求的那一层（阻塞）。命令行与测试都可直接调用。
pub fn fetch_latest(current: &str) -> Result<UpdateInfo, String> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", UPDATE_REPO);
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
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

    let v: serde_json::Value = resp.json().map_err(|e| format!("解析 GitHub 响应失败: {}", e))?;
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
