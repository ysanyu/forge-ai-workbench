//! 磁盘空间扫描与安全清理（仅本机，不联网）。
//!
//! 目标：给用户一个「磁盘里到底有什么」的清单——每个文件/应用说明用途、
//! 是否可删除与删除风险；用户勾选后二次确认删除。
//! 安全边界：只扫描用户目录与 /Applications 顶层应用；删除只允许这些根目录内、
//! 非 Forge 自身数据 / 非 Forge 转写模型 / 非密钥目录的路径。

use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const MAX_LIST_ITEMS: usize = 2000;
const MAX_VISITED: usize = 180_000;
const MAX_SCAN_SECS: u64 = 12;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskCategory {
    pub key: String,
    pub label: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskItem {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    pub is_dir: bool,
    pub category: String,
    pub category_label: String,
    pub purpose: String,
    /// safe | caution | no
    pub deletable: String,
    pub delete_reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskOverview {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub percent_used: f64,
    pub scan_root: String,
    pub scanned_files: usize,
    pub truncated: bool,
    pub categories: Vec<DiskCategory>,
    pub items: Vec<DiskItem>,
    pub generated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteFailure {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteReport {
    pub deleted: Vec<String>,
    pub failed: Vec<DeleteFailure>,
    pub freed_bytes: u64,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

fn category_label(key: &str) -> &'static str {
    match key {
        "apps" => "应用程序",
        "developer" => "开发者",
        "documents" => "文稿",
        "photos" => "照片",
        "icloud" => "iCloud 云盘",
        "caches" => "缓存",
        "system" => "系统数据",
        _ => "其他",
    }
}

fn path_category(path: &Path, home: &Path) -> &'static str {
    let s = path.to_string_lossy().replace('\\', "/");
    let home_s = home.to_string_lossy().replace('\\', "/");
    if s.starts_with("/Applications/") || s.starts_with(&format!("{}/Applications/", home_s)) {
        return "apps";
    }
    let low = s.to_lowercase();
    if low.contains("/node_modules/")
        || low.contains("/target/")
        || low.contains("/.cargo/")
        || low.contains("/.rustup/")
        || low.contains("/.npm/")
        || low.contains("/.pnpm-store/")
        || low.contains("/.venv/")
        || low.contains("/venv/")
        || low.contains("/site-packages/")
        || low.contains("/deriveddata/")
        || low.contains("/.vscode/")
        || low.contains("/xcode/")
        || low.contains("/forge-app/")
    {
        return "developer";
    }
    if low.contains("/library/mobile documents/") {
        return "icloud";
    }
    if low.contains("/library/application support/photos/")
        || low.contains("/pictures/photos library.photoslibrary/")
        || s.starts_with(&format!("{}/Pictures/", home_s))
    {
        return "photos";
    }
    if low.contains("/.cache/") || low.contains("/library/caches/") || low.contains("/.trash/") {
        return "caches";
    }
    if s.starts_with(&format!("{}/Library/", home_s)) || low.contains("/library/application support/") {
        return "system";
    }
    for dir in ["Desktop", "Documents", "Downloads", "Movies", "Music", "Public"] {
        if s.starts_with(&format!("{}/{}/", home_s, dir)) {
            return "documents";
        }
    }
    "other"
}

fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default()
}

/// 判断路径是否受保护（禁止通过磁盘清理删除），返回原因。
pub fn protected_reason(path: &Path) -> Option<&'static str> {
    let s = path.to_string_lossy().replace('\\', "/");
    let low = s.to_lowercase();
    if low.contains("/library/application support/com.forge.workbench") {
        return Some("Forge 自身的配置 / 待办 / 任务中心 / 自升级数据，删除会丢失本地记录");
    }
    if low.contains("/.cache/huggingface/hub/models--mlx-community--whisper-")
        || low.contains("/.cache/huggingface/hub/blobs/")
    {
        return Some("Forge 本地转写（Whisper）模型，删除后本地转写字幕不可用");
    }
    if s.starts_with("/Applications/Forge.app/") || s == "/Applications/Forge.app" {
        return Some("Forge 应用本体，不能在自身磁盘清理里删除");
    }
    if low.contains("/library/keychains/") || low.contains("/.ssh/") {
        return Some("系统钥匙串 / SSH 密钥目录，删除会导致登录或远程访问失效");
    }
    if low.contains("/.git/objects/") {
        return Some("Git 仓库对象，删除会损坏仓库");
    }
    None
}

fn describe(path: &Path, is_dir: bool) -> (String, &'static str, String) {
    if let Some(why) = protected_reason(path) {
        return ("受保护的本机关键数据".to_string(), "no", why.to_string());
    }
    let s = path.to_string_lossy().replace('\\', "/");
    let low = s.to_lowercase();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    let ext = extension_of(path);
    let inside = |seg: &str| low.contains(&format!("/{}/", seg));

    if is_dir && low.ends_with(".app") {
        return ("已安装的 macOS 应用程序（.app 包）".to_string(), "caution", "删除会卸载该应用；请确认不是系统或常用软件".to_string());
    }
    if inside("node_modules") {
        return ("Node.js 项目依赖（可由 npm/pnpm install 重建）".to_string(), "safe", "项目依赖缓存，删除后重新安装即可".to_string());
    }
    if inside("target") {
        return ("Rust 编译产物（可由 cargo build 重建）".to_string(), "safe", "编译缓存，删除后下次构建会重新生成".to_string());
    }
    if inside(".git") {
        return ("Git 仓库内部数据".to_string(), "no", "删除会破坏版本库，请勿在这里删除".to_string());
    }
    if low.contains("/library/caches/") || inside(".cache") {
        return ("应用 / 工具缓存（通常会自动重建）".to_string(), "safe", "缓存文件，可删除；首次使用会重新生成".to_string());
    }
    if low.contains("/library/logs/") || ext == "log" || name.contains("log.") {
        return ("应用 / 系统日志".to_string(), "safe", "日志文件，可删除，不影响功能".to_string());
    }
    if low.contains("/.trash/") {
        return ("废纸篓里的文件".to_string(), "safe", "已移入废纸篓，可删除".to_string());
    }
    if matches!(ext.as_str(), "safetensors" | "ckpt" | "pt" | "pth" | "onnx" | "gguf") {
        return ("模型权重文件（AI / 语音 / 视觉等）".to_string(), "caution", "模型文件通常很大，确认不再使用后可删除".to_string());
    }
    if low.contains("/downloads/") {
        return ("下载目录里的文件".to_string(), "caution", "可能是你下载的资料 / 安装包，删除前请确认".to_string());
    }
    if low.contains("/desktop/") || low.contains("/documents/") || low.contains("/pictures/") || low.contains("/movies/") || low.contains("/music/") {
        return ("个人文件（桌面 / 文稿 / 媒体）".to_string(), "caution", "个人资料，删除前请确认".to_string());
    }
    if ext == "dmg" || ext == "pkg" || ext == "zip" || ext == "tar" || ext == "gz" || ext == "xz" {
        return ("安装包 / 压缩包".to_string(), "caution", "确认不再需要安装或解压后可删除".to_string());
    }
    if matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "avi" | "webm" | "mp3" | "wav" | "m4a") {
        return ("音视频媒体文件".to_string(), "caution", "个人媒体素材，删除前请确认".to_string());
    }
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "psd") {
        return ("图片 / 设计素材".to_string(), "caution", "图片素材，删除前请确认".to_string());
    }
    if matches!(ext.as_str(), "db" | "sqlite" | "sqlite3") {
        return ("数据库 / 本地数据文件".to_string(), "caution", "可能保存业务或应用数据，删除前请确认".to_string());
    }
    if matches!(ext.as_str(), "js" | "ts" | "jsx" | "tsx" | "rs" | "py" | "go" | "java" | "vue" | "html" | "css" | "json" | "toml" | "yaml" | "yml" | "md") {
        return ("项目源码 / 配置 / 文档".to_string(), "caution", "可能是正在使用的项目文件，删除前请确认".to_string());
    }
    if low.contains("/applications/") {
        return ("已安装应用的数据或文件".to_string(), "caution", "删除前请确认应用是否仍需要".to_string());
    }
    ("普通文件".to_string(), "caution", "删除前请确认不再需要".to_string())
}

fn prune_items(items: &mut Vec<DiskItem>) {
    if items.len() <= MAX_LIST_ITEMS * 3 {
        return;
    }
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    items.truncate(MAX_LIST_ITEMS * 2);
}

fn walk(
    root: &Path,
    dir: &Path,
    depth: usize,
    home: &Path,
    cats: &mut HashMap<&'static str, u64>,
    items: &mut Vec<DiskItem>,
    visited: &mut usize,
    truncated: &mut bool,
    started: Instant,
) {
    if depth > 12 || *visited >= MAX_VISITED || started.elapsed().as_secs() >= MAX_SCAN_SECS {
        *truncated = true;
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for ent in rd.flatten() {
        if *visited >= MAX_VISITED || started.elapsed().as_secs() >= MAX_SCAN_SECS {
            *truncated = true;
            return;
        }
        let path = ent.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        *visited += 1;
        if meta.is_dir() {
            walk(root, &path, depth + 1, home, cats, items, visited, truncated, started);
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        let bytes = meta.len();
        if bytes == 0 {
            continue;
        }
        let cat = path_category(&path, home);
        *cats.entry(cat).or_insert(0) += bytes;
        let (purpose, deletable, reason) = describe(&path, false);
        let rel = path.strip_prefix(root).unwrap_or(&path);
        items.push(DiskItem {
            path: path.to_string_lossy().to_string(),
            name: rel.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string(),
            bytes,
            is_dir: false,
            category: cat.to_string(),
            category_label: category_label(cat).to_string(),
            purpose,
            deletable: deletable.to_string(),
            delete_reason: reason,
        });
        prune_items(items);
    }
}

fn dir_size(path: &Path, started: Instant, budget_secs: u64) -> u64 {
    if started.elapsed().as_secs() >= budget_secs {
        return 0;
    }
    let Ok(rd) = fs::read_dir(path) else { return 0 };
    let mut total = 0u64;
    for ent in rd.flatten() {
        if started.elapsed().as_secs() >= budget_secs {
            break;
        }
        let p = ent.path();
        let Ok(meta) = fs::symlink_metadata(&p) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            total = total.saturating_add(dir_size(&p, started, budget_secs));
        } else if meta.is_file() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn scan_applications(home: &Path, cats: &mut HashMap<&'static str, u64>, items: &mut Vec<DiskItem>, started: Instant) {
    let apps = Path::new("/Applications");
    let Ok(rd) = fs::read_dir(apps) else { return };
    for ent in rd.flatten() {
        if started.elapsed().as_secs() >= MAX_SCAN_SECS {
            break;
        }
        let path = ent.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if !meta.is_dir() || !path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("app")).unwrap_or(false) {
            continue;
        }
        let bytes = dir_size(&path, started, MAX_SCAN_SECS);
        let cat = "apps";
        *cats.entry(cat).or_insert(0) += bytes;
        let (purpose, deletable, reason) = describe(&path, true);
        items.push(DiskItem {
            path: path.to_string_lossy().to_string(),
            name: path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string(),
            bytes,
            is_dir: true,
            category: cat.to_string(),
            category_label: category_label(cat).to_string(),
            purpose,
            deletable: deletable.to_string(),
            delete_reason: reason,
        });
    }
    let _ = home;
}

fn disk_usage() -> (u64, u64, u64) {
    #[cfg(unix)]
    {
        let target = if Path::new("/System/Volumes/Data").exists() {
            "/System/Volumes/Data"
        } else {
            "/"
        };
        if let Ok(out) = Command::new("df").args(["-kP", target]).output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(line) = text.lines().nth(1) {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() >= 4 {
                        let total = cols[1].parse::<u64>().unwrap_or(0) * 1024;
                        let used = cols[2].parse::<u64>().unwrap_or(0) * 1024;
                        let free = cols[3].parse::<u64>().unwrap_or(0) * 1024;
                        return (total, used, free);
                    }
                }
            }
        }
    }
    (0, 0, 0)
}

pub fn scan() -> Result<DiskOverview, String> {
    let home = home_dir().ok_or_else(|| "无法定位当前用户目录，磁盘扫描需要本机用户目录".to_string())?;
    let root = fs::canonicalize(&home).unwrap_or(home.clone());
    let started = Instant::now();
    let mut cats: HashMap<&'static str, u64> = HashMap::new();
    let mut items: Vec<DiskItem> = Vec::new();
    let mut visited = 0usize;
    let mut truncated = false;
    walk(&root, &root, 0, &root, &mut cats, &mut items, &mut visited, &mut truncated, started);
    scan_applications(&root, &mut cats, &mut items, started);
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    if items.len() > MAX_LIST_ITEMS {
        items.truncate(MAX_LIST_ITEMS);
        truncated = true;
    }
    let mut categories: Vec<DiskCategory> = ["apps", "developer", "documents", "photos", "icloud", "caches", "system", "other"]
        .iter()
        .map(|k| DiskCategory {
            key: k.to_string(),
            label: category_label(k).to_string(),
            bytes: *cats.get(k).unwrap_or(&0),
        })
        .collect();
    categories.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    let (total, used, free) = disk_usage();
    let percent = if total > 0 { used as f64 / total as f64 * 100.0 } else { 0.0 };
    Ok(DiskOverview {
        total_bytes: total,
        used_bytes: used,
        free_bytes: free,
        percent_used: percent,
        scan_root: root.to_string_lossy().to_string(),
        scanned_files: visited,
        truncated,
        categories,
        items,
        generated_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    })
}

fn allowed_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = home_dir() {
        roots.push(fs::canonicalize(&home).unwrap_or(home));
    }
    if Path::new("/Applications").is_dir() {
        roots.push(fs::canonicalize("/Applications").unwrap_or_else(|_| PathBuf::from("/Applications")));
    }
    roots
}

fn validate_delete_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("空路径不能删除".into());
    }
    if !path.exists() {
        return Err("文件不存在（可能已被移动或删除）".into());
    }
    let canon = fs::canonicalize(path).map_err(|e| format!("无法定位该路径：{}", e))?;
    if canon == Path::new("/") || canon == Path::new("/Applications") {
        return Err("不能删除根目录".into());
    }
    if let Some(home) = home_dir() {
        let h = fs::canonicalize(&home).unwrap_or(home);
        if canon == h {
            return Err("不能删除整个用户目录".into());
        }
    }
    let roots = allowed_roots();
    if !roots.iter().any(|r| canon.starts_with(r)) {
        return Err("只允许删除用户目录或 /Applications 内的文件".into());
    }
    if let Some(why) = protected_reason(&canon) {
        return Err(format!("受保护，不能删除：{}", why));
    }
    Ok(canon)
}

pub fn delete_items(paths: &[String]) -> Result<DeleteReport, String> {
    if paths.is_empty() {
        return Err("请先勾选要删除的文件".into());
    }
    let mut report = DeleteReport { deleted: Vec::new(), failed: Vec::new(), freed_bytes: 0 };
    let mut seen: Vec<PathBuf> = Vec::new();
    for raw in paths {
        let raw_path = Path::new(raw);
        match validate_delete_path(raw_path) {
            Ok(canon) => {
                if seen.iter().any(|p| p == &canon) {
                    continue;
                }
                seen.push(canon.clone());
                let meta = match fs::symlink_metadata(&canon) {
                    Ok(m) => m,
                    Err(e) => {
                        report.failed.push(DeleteFailure { path: raw.clone(), reason: format!("读取文件信息失败：{}", e) });
                        continue;
                    }
                };
                let bytes = if meta.is_dir() {
                    dir_size(&canon, Instant::now(), 5)
                } else {
                    meta.len()
                };
                let res = if meta.is_dir() {
                    fs::remove_dir_all(&canon)
                } else {
                    fs::remove_file(&canon)
                };
                match res {
                    Ok(()) => {
                        report.freed_bytes = report.freed_bytes.saturating_add(bytes);
                        report.deleted.push(canon.to_string_lossy().to_string());
                    }
                    Err(e) => {
                        report.failed.push(DeleteFailure {
                            path: raw.clone(),
                            reason: format!("删除失败：{}", e),
                        });
                    }
                }
            }
            Err(e) => report.failed.push(DeleteFailure { path: raw.clone(), reason: e }),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_paths_are_never_deletable() {
        assert!(protected_reason(Path::new("/Applications/Forge.app")).is_some());
        assert!(protected_reason(Path::new("/Users/a/Library/Application Support/com.forge.workbench/forge-config.json")).is_some());
        assert!(protected_reason(Path::new("/Users/a/.cache/huggingface/hub/models--mlx-community--whisper-small-fp16/x")).is_some());
        assert!(protected_reason(Path::new("/Users/a/Downloads/foo.zip")).is_none());
    }

    #[test]
    fn describe_classifies_common_files() {
        let (p, d, _) = describe(Path::new("/Users/a/project/node_modules/react/index.js"), false);
        assert!(p.contains("Node.js") && d == "safe");
        let (p, d, _) = describe(Path::new("/Users/a/project/target/debug/app"), false);
        assert!(p.contains("Rust") && d == "safe");
        let (p, d, _) = describe(Path::new("/Users/a/Downloads/a.safetensors"), false);
        assert!(p.contains("模型") && d == "caution");
        let (p, d, why) = describe(Path::new("/Users/a/.git/objects/ab/cd"), false);
        assert!(p.contains("受保护") && d == "no" && why.contains("Git"));
    }

    #[test]
    fn category_routes_common_dirs() {
        let home = Path::new("/Users/a");
        assert_eq!(path_category(Path::new("/Applications/X.app"), home), "apps");
        assert_eq!(path_category(Path::new("/Users/a/project/node_modules/x"), home), "developer");
        assert_eq!(path_category(Path::new("/Users/a/.cache/x"), home), "caches");
        assert_eq!(path_category(Path::new("/Users/a/Documents/x.txt"), home), "documents");
        assert_eq!(path_category(Path::new("/Users/a/Library/Preferences/x"), home), "system");
        assert_eq!(path_category(Path::new("/Users/a/Pictures/a.png"), home), "photos");
        assert_eq!(path_category(Path::new("/Users/a/Library/Mobile Documents/com~apple~CloudDocs/x"), home), "icloud");
    }
}
