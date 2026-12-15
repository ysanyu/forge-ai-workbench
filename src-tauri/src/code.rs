//! 代码 tab 后端：项目文件浏览 / 读写 + Git 推送。
//!
//! 所有文件操作都限定在项目根目录内：路径只接受相对路径，拒绝 `..`、
//! 绝对路径与符号链接逃逸；`.git/`、`.forge/` 这类内部目录不在代码 tab 里
//! 读写，避免误改仓库元数据或应用产物。

use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// 编辑器单文件上限：超过 1.2MB 直接拒绝，避免 WebView 卡死或写出截断内容。
const MAX_FILE_BYTES: u64 = 1_200_000;
/// 树里最多列出的文件数，防止超大仓库拖垮界面。
const MAX_TREE_FILES: usize = 2500;

/// 资源管理器里隐藏的目录（依赖 / 构建 / 应用产物 / VCS 内部目录）。
const SKIP_DIRS: &[&str] = &[
    ".git",
    ".forge",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "coverage",
    ".next",
    ".nuxt",
    ".cache",
    ".parcel-cache",
    ".turbo",
    "__pycache__",
    ".venv",
    "venv",
    ".idea",
];

/// 推送时一并排除的路径前缀（即使项目没写 .gitignore，也不把大目录/内部文件推上去）。
const PUSH_EXCLUDES: &[&str] = &[
    ".forge",
    ".git",
    "node_modules",
    "dist",
    "build",
    "target",
    "out",
    "coverage",
    ".next",
    ".nuxt",
    "__pycache__",
];

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GitInfo {
    pub is_repo: bool,
    pub remote: String,
    pub branch: String,
    pub changes: usize,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPushResult {
    pub branch: String,
    pub remote: String,
    pub summary: String,
    pub files: Vec<String>,
    pub committed: bool,
    pub commit: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChangeEntry {
    code: String,
    path: String,
}

/// 推送前确定性检查结果（.gitignore 是否存在、待提交内容是否含敏感信息）。
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Preflight {
    pub ok: bool,
    pub gitignore_exists: bool,
    pub sensitive_files: Vec<String>,
    pub issues: Vec<String>,
    pub checked_files: usize,
}

/// 相对路径里被禁止的目录（仓库内部 / 应用内部产物）。
fn blocked_prefix(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or("");
    matches!(first, ".git" | ".forge")
}

/// 把用户给的相对路径解析到项目目录内。
///
/// 只允许普通路径段；拼好后再用 canonicalize 复核，防止符号链接指到项目外。
fn safe_join(project: &Path, rel: &str) -> Result<PathBuf, String> {
    let project = fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    let normalized = rel.trim().replace('\\', "/");
    if normalized.is_empty() {
        return Err("文件路径不能为空".to_string());
    }
    if normalized.starts_with('/') || Path::new(&normalized).is_absolute() {
        return Err(format!("只允许项目内的相对路径: {}", rel));
    }
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("非法文件路径: {}", rel));
        }
        if seg.contains('\0') {
            return Err("文件路径包含非法字符".to_string());
        }
    }
    if blocked_prefix(&normalized) {
        return Err(format!("不能访问项目内部目录: {}", normalized));
    }
    let joined = project.join(&normalized);
    if joined.exists() {
        let real = fs::canonicalize(&joined)
            .map_err(|e| format!("无法解析路径 {}: {}", normalized, e))?;
        if !real.starts_with(&project) {
            return Err(format!("文件路径超出项目目录: {}", rel));
        }
        return Ok(real);
    }
    // 新文件：往上找到最近存在的祖先，确认它仍在项目目录内
    let mut ancestor = joined.parent();
    while let Some(dir) = ancestor {
        if dir.exists() {
            let real = fs::canonicalize(dir)
                .map_err(|e| format!("无法解析目录 {}: {}", dir.display(), e))?;
            if !real.starts_with(&project) {
                return Err(format!("文件路径超出项目目录: {}", rel));
            }
            break;
        }
        ancestor = dir.parent();
    }
    Ok(project.join(normalized))
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    if out.len() >= MAX_TREE_FILES {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| {
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        (!is_dir, e.file_name().to_string_lossy().to_lowercase())
    });
    for ent in entries {
        if out.len() >= MAX_TREE_FILES {
            return;
        }
        let Ok(ft) = ent.file_type() else { continue };
        let name = ent.file_name().to_string_lossy().to_string();
        if name == ".DS_Store" {
            continue;
        }
        let path = ent.path();
        if ft.is_dir() {
            if SKIP_DIRS.iter().any(|d| *d == name) {
                continue;
            }
            // 不跟随目录符号链接，避免跑到项目外或死循环
            if fs::symlink_metadata(&path).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                continue;
            }
            walk(root, &path, out);
        } else if ft.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

/// 列出项目里所有可浏览的代码文件（相对路径，按目录/文件名排序）。
pub fn list_files(project: &Path) -> Result<Vec<String>, String> {
    let root = fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    if !root.is_dir() {
        return Err(format!("项目路径不是目录: {}", root.display()));
    }
    let mut out = Vec::new();
    walk(&root, &root, &mut out);
    out.sort();
    Ok(out)
}

/// 读取一个文本文件。二进制 / 超大文件直接给出人话错误。
pub fn read_text(project: &Path, rel: &str) -> Result<String, String> {
    let path = safe_join(project, rel)?;
    let meta = fs::metadata(&path).map_err(|_| format!("文件不存在: {}", rel))?;
    if !meta.is_file() {
        return Err(format!("不是文件: {}", rel));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "文件过大（{} KB），暂不在编辑器中打开（上限 {} KB）",
            meta.len() / 1024,
            MAX_FILE_BYTES / 1024
        ));
    }
    let bytes = fs::read(&path).map_err(|e| format!("读取文件失败: {}", e))?;
    if bytes.contains(&0) {
        return Err(format!("这是二进制文件，无法按文本打开: {}", rel));
    }
    String::from_utf8(bytes).map_err(|_| format!("文件不是 UTF-8 文本，无法编辑: {}", rel))
}

/// 保存已有文件内容（也允许把内容写入一个还不存在的相对路径，但会先建目录）。
pub fn write_text(project: &Path, rel: &str, content: &str) -> Result<usize, String> {
    let path = safe_join(project, rel)?;
    if path.is_dir() {
        return Err(format!("目标是目录，不能写入: {}", rel));
    }
    if content.len() as u64 > MAX_FILE_BYTES {
        return Err(format!(
            "内容过大（{} KB），超过编辑器 {} KB 上限",
            content.len() / 1024,
            MAX_FILE_BYTES / 1024
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    fs::write(&path, content).map_err(|e| format!("写入文件失败: {}", e))?;
    Ok(content.len())
}

/// 新建一个空文件（插入文件入口）；已存在时拒绝覆盖。
pub fn create_empty(project: &Path, rel: &str) -> Result<String, String> {
    let path = safe_join(project, rel)?;
    if path.exists() {
        return Err(format!("文件已存在: {}", rel));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    fs::write(&path, "").map_err(|e| format!("创建文件失败: {}", e))?;
    Ok(rel.trim().replace('\\', "/"))
}

/// 解析一个已存在的项目内路径（供「在访达中显示」等操作使用）。
pub fn resolve_existing(project: &Path, rel: &str) -> Result<PathBuf, String> {
    let path = safe_join(project, rel)?;
    if !path.exists() {
        return Err(format!("路径不存在: {}", rel));
    }
    Ok(path)
}

/// 重命名项目内的文件或目录。
pub fn rename_path(project: &Path, rel: &str, new_name: &str) -> Result<String, String> {
    let name = new_name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err("新名称不能为空，也不能是 . 或 ..".to_string());
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err("新名称不能包含路径分隔符".to_string());
    }
    let old_path = safe_join(project, rel)?;
    if !old_path.exists() {
        return Err(format!("路径不存在: {}", rel));
    }
    let normalized = rel.trim().replace('\\', "/");
    let parent_rel = normalized
        .rsplit_once('/')
        .map(|(p, _)| p.to_string())
        .unwrap_or_default();
    let new_rel = if parent_rel.is_empty() {
        name.to_string()
    } else {
        format!("{}/{}", parent_rel, name)
    };
    let new_path = old_path.with_file_name(name);
    if new_path.exists() {
        return Err(format!("目标已存在: {}", new_rel));
    }
    fs::rename(&old_path, &new_path).map_err(|e| format!("重命名失败: {}", e))?;
    Ok(new_rel)
}

/// 删除项目内的文件或目录（调用方负责二次确认）。
pub fn delete_path(project: &Path, rel: &str) -> Result<(), String> {
    let root = fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    let normalized = rel.trim().replace('\\', "/");
    if normalized.is_empty() {
        return Err("不能删除项目根目录".to_string());
    }
    // 先用 safe_join 校验路径在项目内（且不是 .git / .forge）
    let resolved = safe_join(&root, &normalized)?;
    if resolved == root {
        return Err("不能删除项目根目录".to_string());
    }
    let target = root.join(&normalized);
    let meta = fs::symlink_metadata(&target).map_err(|_| format!("路径不存在: {}", rel))?;
    if meta.file_type().is_symlink() || meta.is_file() {
        fs::remove_file(&target).map_err(|e| format!("删除失败: {}", e))?;
    } else if meta.is_dir() {
        fs::remove_dir_all(&target).map_err(|e| format!("删除失败: {}", e))?;
    } else {
        return Err(format!("不支持的路径类型: {}", rel));
    }
    Ok(())
}

// ---------- Git ----------

fn find_git() -> Result<String, String> {
    if let Ok(p) = which::which("git") {
        return Ok(p.to_string_lossy().to_string());
    }
    for cand in [
        "/usr/bin/git",
        "/usr/local/bin/git",
        "/opt/homebrew/bin/git",
        "C:\\Program Files\\Git\\cmd\\git.exe",
    ] {
        if Path::new(cand).is_file() {
            return Ok(cand.to_string());
        }
    }
    Err("没有找到 git 命令。请先安装 Git 并确保它在 PATH 里，再重试。".to_string())
}

fn git_output(project: &Path, args: &[&str]) -> Result<Output, String> {
    let bin = find_git()?;
    Command::new(bin)
        .args(args)
        .current_dir(project)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("执行 git 失败: {}", e))
}

fn git_ok(project: &Path, args: &[&str]) -> Result<String, String> {
    let out = git_output(project, args)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let err = if err.is_empty() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            err
        };
        Err(if err.is_empty() {
            format!("git {} 失败", args.first().copied().unwrap_or(""))
        } else {
            err
        })
    }
}

fn is_git_repo(project: &Path) -> bool {
    project.join(".git").exists()
        && git_output(project, &["rev-parse", "--is-inside-work-tree"])
            .map(|o| o.status.success())
            .unwrap_or(false)
}

fn current_remote(project: &Path) -> String {
    git_output(project, &["remote", "get-url", "origin"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn parse_status(text: &str) -> Vec<ChangeEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.len() < 3 {
            continue;
        }
        let code = line[..2].trim().to_string();
        let code = if code.is_empty() { "M".to_string() } else { code };
        let mut path = line[3..].trim().to_string();
        // rename/copy: "old -> new" 取新路径
        if let Some((_, new)) = path.rsplit_once(" -> ") {
            path = new.trim().to_string();
        }
        if path.is_empty() {
            continue;
        }
        // 去掉 git 对含特殊字符路径加的引号
        let path = path.trim_matches('"').replace('\\', "/");
        if PUSH_EXCLUDES
            .iter()
            .any(|d| path == *d || path.starts_with(&format!("{}/", d)))
        {
            continue;
        }
        out.push(ChangeEntry { code, path });
    }
    out
}

fn status_entries(project: &Path) -> Result<Vec<ChangeEntry>, String> {
    let text = git_ok(project, &["status", "--porcelain", "-uall"])?;
    Ok(parse_status(&text))
}

// ---------- 推送前强制检查（.gitignore / 敏感信息 / 审查结论） ----------

fn is_sensitive_filename(path: &str) -> bool {
    let lower = path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    if name == ".env" || name.starts_with(".env.") {
        let allowed_example = name.ends_with(".example")
            || name.ends_with(".sample")
            || name.ends_with(".template")
            || name.ends_with(".dist");
        if !allowed_example {
            return true;
        }
    }
    if matches!(
        name,
        "id_rsa"
            | "id_dsa"
            | "id_ecdsa"
            | "id_ed25519"
            | "credentials.json"
            | "secrets.json"
            | "secrets.yml"
            | "secrets.yaml"
            | "service-account.json"
            | "serviceaccount.json"
    ) {
        return true;
    }
    if lower.contains("serviceaccount") && lower.ends_with(".json") {
        return true;
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    matches!(ext, "pem" | "key" | "p12" | "pfx" | "jks" | "keystore" | "ppk")
}

fn has_prefix_at_boundary(line: &str, prefix: &str) -> bool {
    let mut rest = line;
    let mut offset = 0usize;
    while let Some(pos) = rest.find(prefix) {
        let idx = offset + pos;
        let boundary = match line[..idx].chars().last() {
            None => true,
            Some(c) => !(c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        };
        if boundary {
            return true;
        }
        offset = idx + 1;
        rest = &line[offset..];
    }
    false
}

fn has_prefixed_secret(line: &str, prefix: &str, min_tail: usize) -> bool {
    let mut rest = line;
    let mut offset = 0usize;
    while let Some(pos) = rest.find(prefix) {
        let idx = offset + pos;
        let before_ok = match line[..idx].chars().last() {
            None => true,
            Some(c) => !(c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        };
        let after = &line[idx + prefix.len()..];
        let tail_len = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .count();
        if before_ok && tail_len >= min_tail {
            return true;
        }
        offset = idx + 1;
        rest = &line[offset..];
    }
    false
}

fn is_placeholder_secret(value: &str) -> bool {
    let low = value.to_lowercase();
    if low.len() < 8 {
        return true;
    }
    const PLACEHOLDERS: &[&str] = &[
        "example",
        "placeholder",
        "your_",
        "your-",
        "changeme",
        "change_me",
        "todo",
        "dummy",
        "sample",
        "xxxx",
        "****",
        "process.env",
        "os.environ",
        "import.meta.env",
        "os.getenv",
        "${",
        "{{",
        "<",
        ">",
    ];
    if PLACEHOLDERS.iter().any(|p| low.contains(p)) {
        return true;
    }
    if low
        .chars()
        .all(|c| c == 'x' || c == '*' || c == '.' || c == '0' || c == '-' || c == '_')
    {
        return true;
    }
    false
}

fn line_has_hardcoded_credential(line: &str) -> bool {
    const KEYS: &[&str] = &[
        "password",
        "passwd",
        "secret",
        "api_key",
        "apikey",
        "api-key",
        "access_token",
        "auth_token",
        "access-key",
        "secret_key",
        "secret-key",
        "client_secret",
        "private_key",
        "private-key",
        "token",
    ];
    let lower = line.to_ascii_lowercase();
    for key in KEYS {
        let mut search_from = 0usize;
        while let Some(pos) = lower[search_from..].find(key) {
            let idx = search_from + pos;
            let end = idx + key.len();
            let before_ok = match lower[..idx].chars().last() {
                None => true,
                Some(c) => !(c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            };
            let after_ok = match lower[end..].chars().next() {
                None => true,
                Some(c) => !(c.is_ascii_alphanumeric() || c == '_' || c == '-'),
            };
            search_from = end;
            if !(before_ok && after_ok) {
                continue;
            }
            let mut after = line[end..].trim_start();
            if let Some(rest) = after.strip_prefix('"') {
                after = rest.trim_start();
            } else if let Some(rest) = after.strip_prefix('\'') {
                after = rest.trim_start();
            }
            if let Some(rest) = after.strip_prefix('"') {
                after = rest.trim_start();
            }
            let op_len = if after.starts_with(":=") {
                2
            } else if after.starts_with("=>") {
                2
            } else if after.starts_with('=') || after.starts_with(':') {
                1
            } else {
                continue;
            };
            after = after[op_len..].trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'');
            if quote.is_some() {
                after = &after[1..];
            }
            let value: String = if let Some(q) = quote {
                after.chars().take_while(|c| *c != q && *c != '\n').collect()
            } else {
                after
                    .chars()
                    .take_while(|c| {
                        !c.is_whitespace() && !matches!(*c, ';' | ',' | ')' | '}' | ']')
                    })
                    .collect()
            };
            let trimmed = value.trim();
            if trimmed.contains('(')
                || trimmed.contains('[')
                || trimmed.contains('{')
                || trimmed.starts_with('$')
                || trimmed.starts_with('"')
            {
                continue;
            }
            if quote.is_none()
                && trimmed.len() < 16
                && !trimmed
                    .chars()
                    .any(|c| c.is_ascii_digit() || matches!(c, '!' | '@' | '#' | '%' | '^' | '&' | '*' | '-' | '_' | '+' | '='))
            {
                // 未加引号的短标识符（如 TS 类型标注 `token: AccessToken`）不当作硬编码密钥
                continue;
            }
            if !is_placeholder_secret(trimmed) {
                return true;
            }
        }
    }
    false
}

fn scan_sensitive_content(text: &str) -> Option<&'static str> {
    if text.lines().any(|l| {
        l.contains("-----BEGIN") && l.contains("PRIVATE KEY-----") && l.contains("-----")
    }) {
        return Some("私钥");
    }
    for line in text.lines() {
        if line.contains("Bearer ") {
            if let Some(pos) = line.find("Bearer ") {
                let after = &line[pos + "Bearer ".len()..];
                let tail = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(*c, '.' | '_' | '-'))
                    .count();
                if tail >= 16 && !is_placeholder_secret(after.trim()) {
                    return Some("Bearer 令牌");
                }
            }
        }
        if has_prefix_at_boundary(line, "AKIA")
            && has_prefixed_secret(line, "AKIA", 16)
        {
            return Some("AWS Access Key");
        }
        for p in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"] {
            if has_prefixed_secret(line, p, 20) {
                return Some("GitHub 令牌");
            }
        }
        for p in ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"] {
            if has_prefixed_secret(line, p, 12) {
                return Some("Slack 令牌");
            }
        }
        if has_prefixed_secret(line, "sk-", 20) {
            return Some("API 密钥");
        }
        if has_prefixed_secret(line, "AIza", 30) {
            return Some("Google API 密钥");
        }
        if line_has_hardcoded_credential(line) {
            return Some("疑似硬编码密钥/密码/令牌");
        }
    }
    None
}

/// 推送前确定性检查：项目根目录是否有 .gitignore、待提交文件/内容是否含敏感信息。
pub fn preflight_check(project: &Path) -> Result<Preflight, String> {
    let root = fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    if !root.is_dir() {
        return Err(format!("项目路径不是目录: {}", root.display()));
    }
    let mut issues: Vec<String> = Vec::new();
    let gitignore_exists = root.join(".gitignore").is_file();
    if !gitignore_exists {
        issues.push(
            "项目根目录缺少 .gitignore：请先创建并忽略 .forge/、node_modules/、dist/、.env 等目录与文件"
                .to_string(),
        );
    } else {
        let content = fs::read_to_string(root.join(".gitignore")).unwrap_or_default();
        if content.trim().is_empty() {
            issues.push(
                ".gitignore 是空文件：请至少加入 .forge/、node_modules/、dist/、.env 等忽略规则"
                    .to_string(),
            );
        }
    }

    let paths: Vec<String> = if is_git_repo(&root) {
        status_entries(&root)?
            .into_iter()
            .map(|e| e.path)
            .collect()
    } else {
        list_files(&root)?
    };
    let mut sensitive_files: Vec<String> = Vec::new();
    let mut checked_files = 0usize;
    for rel in &paths {
        let full = root.join(rel);
        let Ok(meta) = fs::metadata(&full) else { continue };
        if !meta.is_file() {
            continue;
        }
        checked_files += 1;
        if is_sensitive_filename(rel) {
            sensitive_files.push(rel.clone());
            issues.push(format!("即将提交敏感文件：{}", rel));
            continue;
        }
        if meta.len() > 800_000 {
            continue;
        }
        let Ok(bytes) = fs::read(&full) else { continue };
        if bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        if let Some(kind) = scan_sensitive_content(&text) {
            sensitive_files.push(rel.clone());
            issues.push(format!("疑似敏感信息：{}（{}）", rel, kind));
        }
    }
    sensitive_files.sort();
    sensitive_files.dedup();
    issues.sort();
    issues.dedup();
    Ok(Preflight {
        ok: issues.is_empty(),
        gitignore_exists,
        sensitive_files,
        issues,
        checked_files,
    })
}

/// 解析代码审查结论：只有明确 PASS / 结论通过才算合格，其余一律按不通过处理。
pub fn review_verdict(report: &str) -> Result<bool, String> {
    let report = report.trim();
    if report.is_empty() {
        return Err("还没有生成代码审查结论，无法提交代码。请先完成代码审查。".to_string());
    }
    let upper = report.to_ascii_uppercase();
    for line in upper.lines() {
        if let Some(pos) = line.find("REVIEW_VERDICT") {
            let rest = line[pos + "REVIEW_VERDICT".len()..]
                .trim_start_matches(|c: char| {
                    c == ':' || c == '：' || c == ' ' || c == '`' || c == '*' || c == '#' || c == '-' || c == '>'
                });
            if rest.starts_with("FAIL") {
                return Ok(false);
            }
            if rest.starts_with("PASS") {
                return Ok(true);
            }
            if rest.contains("FAIL") {
                return Ok(false);
            }
            if rest.contains("PASS") {
                return Ok(true);
            }
        }
    }
    for line in report.lines() {
        let l = line.trim();
        if l.contains("结论") {
            if l.contains("需修复")
                || l.contains("不通过")
                || l.contains("未通过")
                || l.contains("失败")
            {
                return Ok(false);
            }
            if l.contains("通过") {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// 归纳改动：新增 / 修改 / 删除数量 + 文件列表（最多列 8 个，避免摘要过长）。
fn summarize_changes(entries: &[ChangeEntry]) -> String {
    if entries.is_empty() {
        return "工作区没有新的改动".to_string();
    }
    let added = entries.iter().filter(|e| e.code.contains('A') || e.code == "??").count();
    let deleted = entries.iter().filter(|e| e.code.contains('D')).count();
    let modified = entries.len().saturating_sub(added).saturating_sub(deleted);
    let mut parts = Vec::new();
    if added > 0 {
        parts.push(format!("新增 {}", added));
    }
    if modified > 0 {
        parts.push(format!("修改 {}", modified));
    }
    if deleted > 0 {
        parts.push(format!("删除 {}", deleted));
    }
    let names: Vec<&str> = entries.iter().take(8).map(|e| e.path.as_str()).collect();
    let more = if entries.len() > names.len() {
        format!(" 等 {} 个文件", entries.len())
    } else {
        String::new()
    };
    format!(
        "共 {} 个文件：{}；涉及 {}{}",
        entries.len(),
        parts.join(" / "),
        names.join("、"),
        more
    )
}

/// 只允许常见 Git 地址形式，防止把奇怪参数当 URL 传进 git。
pub fn validate_remote_url(url: &str) -> Result<String, String> {
    let u = url.trim();
    if u.is_empty() {
        return Err("请填写 Git 仓库地址".to_string());
    }
    if u.chars().count() > 500 || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Git 仓库地址格式不对：不能包含空格或换行".to_string());
    }
    let lower = u.to_lowercase();
    let scheme_ok = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("ssh://")
        || lower.starts_with("git://")
        || lower.starts_with("file://");
    let scp_like = u.contains('@') && u.contains(':') && !lower.starts_with('-');
    if !scheme_ok && !scp_like {
        return Err("Git 仓库地址需以 https://、http://、ssh:// 或 git@host:path 开头".to_string());
    }
    Ok(u.to_string())
}

/// 日志里隐藏 URL 中的账号/令牌（https://token@host/... → https://***@host/...）。
pub fn redact_remote(url: &str) -> String {
    let Some(pos) = url.find("://") else {
        return url.to_string();
    };
    let rest = &url[pos + 3..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..host_end];
    if let Some(at) = authority.rfind('@') {
        format!("{}://***@{}", &url[..pos], &rest[at + 1..])
    } else {
        url.to_string()
    }
}

pub fn git_info(project: &Path) -> Result<GitInfo, String> {
    if !is_git_repo(project) {
        return Ok(GitInfo::default());
    }
    let remote = current_remote(project);
    let branch = git_ok(project, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let entries = status_entries(project).unwrap_or_default();
    Ok(GitInfo {
        is_repo: true,
        remote,
        branch,
        changes: entries.len(),
        files: entries.iter().take(80).map(|e| e.path.clone()).collect(),
    })
}

fn ensure_repo(project: &Path) -> Result<(), String> {
    if is_git_repo(project) {
        return Ok(());
    }
    git_ok(project, &["init"])?;
    Ok(())
}

fn set_remote(project: &Path, url: &str) -> Result<String, String> {
    let url = validate_remote_url(url)?;
    ensure_repo(project)?;
    let remotes = git_ok(project, &["remote"]).unwrap_or_default();
    if remotes.lines().any(|r| r.trim() == "origin") {
        git_ok(project, &["remote", "set-url", "origin", &url])?;
    } else {
        git_ok(project, &["remote", "add", "origin", &url])?;
    }
    Ok(url)
}

fn ensure_dev_branch(project: &Path) -> Result<(), String> {
    let exists = git_output(project, &["rev-parse", "--verify", "--quiet", "refs/heads/forge-dev"])
        .map(|o| o.status.success())
        .unwrap_or(false);
    if exists {
        git_ok(project, &["checkout", "forge-dev"])
            .map_err(|e| format!("切换到 forge-dev 分支失败（可能有未提交冲突）：{}", e))?;
    } else {
        git_ok(project, &["checkout", "-b", "forge-dev"])
            .map_err(|e| format!("创建 forge-dev 分支失败：{}", e))?;
    }
    Ok(())
}

fn git_identity(project: &Path) -> (String, String) {
    let name = git_output(project, &["config", "user.name"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Forge".to_string());
    let email = git_output(project, &["config", "user.email"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "forge@localhost".to_string());
    (name, email)
}

fn has_head(project: &Path) -> bool {
    git_output(project, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn add_all(project: &Path) -> Result<(), String> {
    let excludes: Vec<String> = PUSH_EXCLUDES
        .iter()
        .map(|d| format!(":(exclude){}/**", d))
        .collect();
    let mut args = vec!["add", "-A", "--", "."];
    for e in &excludes {
        args.push(e.as_str());
    }
    // 如果文件系统 / git 版本不接受 exclude pathspec，回落到普通 git add -A
    match git_output(project, &args) {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => {
            let first_err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            git_ok(project, &["add", "-A"]).map_err(|e| {
                if first_err.is_empty() {
                    format!("暂存改动失败：{}", e)
                } else {
                    format!("暂存改动失败：{}", e)
                }
            })?;
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn commit_all(project: &Path, message: &str) -> Result<String, String> {
    let (name, email) = git_identity(project);
    // 仓库没配 user.name / user.email 时用临时身份提交，不改用户 git 配置
    let out = git_output(
        project,
        &[
            "-c",
            &format!("user.name={}", name),
            "-c",
            &format!("user.email={}", email),
            "commit",
            "-m",
            message,
        ],
    )?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let err = if err.is_empty() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            err
        };
        return Err(format!("提交改动失败：{}", err));
    }
    git_ok(project, &["rev-parse", "--short", "HEAD"])
}

fn push_branch(project: &Path) -> Result<(), String> {
    let bin = find_git()?;
    let out = Command::new(bin)
        .args(["push", "-u", "origin", "forge-dev"])
        .current_dir(project)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| format!("执行 git push 失败: {}", e))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let err = if err.is_empty() {
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    } else {
        err
    };
    Err(format!(
        "推送到 forge-dev 分支失败：{}。请确认 Git 仓库地址正确、本机已配置访问凭据（SSH Key 或 Token），且远端没有需要先合并的更新。",
        err
    ))
}

/// 归纳改动 → 强制审查结论校验 → .gitignore/敏感信息检查 → 切/建 forge-dev 分支 → 提交 → 推送到 origin。
///
/// `review_report` 必须包含合格的审查结论（`REVIEW_VERDICT: PASS` 或明确「结论：通过」）；
/// 审查不通过、缺少 .gitignore 或发现敏感信息时直接拒绝，不会创建分支 / 提交 / 推送。
pub fn git_push(
    project: &Path,
    url: Option<&str>,
    review_report: &str,
) -> Result<GitPushResult, String> {
    let root = fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    if !root.is_dir() {
        return Err(format!("项目路径不是目录: {}", root.display()));
    }
    if !review_verdict(review_report)? {
        return Err(
            "代码审查未通过，已阻止提交。请根据审查报告修复问题后，重新点击「git推送」触发审查。"
                .to_string(),
        );
    }
    let preflight = preflight_check(&root)?;
    if !preflight.ok {
        return Err(format!(
            "推送前检查未通过，已阻止提交：{}",
            preflight.issues.join("；")
        ));
    }
    // .gitignore 已存在；幂等补上 .forge/，避免内部产物被提交
    crate::generator::ensure_forge_ignored(&root);

    if let Some(u) = url.map(str::trim).filter(|s| !s.is_empty()) {
        set_remote(&root, u)?;
    }
    ensure_repo(&root)?;
    let remote = current_remote(&root);
    if remote.trim().is_empty() {
        return Err("还没有填写 Git 地址。请先填写仓库地址（如 https://github.com/user/repo.git 或 git@github.com:user/repo.git）再推送。".to_string());
    }
    validate_remote_url(&remote)?;

    ensure_dev_branch(&root)?;
    let entries = status_entries(&root)?;
    let summary = summarize_changes(&entries);

    let mut committed = false;
    let mut commit = String::new();
    if !entries.is_empty() {
        add_all(&root)?;
        // 排除后可能没有真正暂存到任何文件（例如只有 .forge 变化）
        let staged = git_output(&root, &["diff", "--cached", "--quiet"])
            .map(|o| !o.status.success())
            .unwrap_or(false);
        if staged {
            let message = format!("chore: 更新项目代码（{}）", summary);
            commit = commit_all(&root, &message)?;
            committed = true;
        }
    }
    if !has_head(&root) {
        return Err("项目还没有任何提交，无法推送 forge-dev 分支。请先修改或创建文件后重试。".to_string());
    }
    push_branch(&root)?;
    Ok(GitPushResult {
        branch: "forge-dev".to_string(),
        remote,
        summary,
        files: entries.iter().map(|e| e.path.clone()).collect(),
        committed,
        commit,
    })
}

/// 代码审查提示词：强制覆盖合规 / 漏洞与 bug / 敏感信息泄露 + .gitignore 检查。
///
/// 代码由 AI 辅助编写，允许存在风格 / 可访问性 / 工程化建议；这些只作为
/// 「建议」列出、不阻断提交。只有真正的高危阻断项才判定 FAIL。
pub fn review_prompt() -> &'static str {
    "请对当前项目里的前端和后端代码做一次审查。只读审查，不要修改、新建或删除任何文件。\n\
\n\
审查重点（最高优先级）：敏感信息泄露。请重点检查密钥/令牌/密码/私钥、Cookie、.env 与配置文件、\n\
真实个人敏感信息（姓名、手机号、证件号、地址等 PII）、日志与界面中暴露的敏感信息、前端暴露\n\
服务端密钥、内网地址/账号等，以及项目根目录 .gitignore 是否齐全、待提交文件是否包含敏感文件或敏感内容。\n\
\n\
重要前提：本项目代码主要由 AI 辅助编写，不要用吹毛求疵的代码评审标准。\n\
第一行必须严格输出以下两者之一（不要加引号、不要加代码块标记）：\n\
REVIEW_VERDICT: PASS\n\
REVIEW_VERDICT: FAIL\n\
只有发现以下阻断项才判定 FAIL：\n\
- 发现敏感信息泄露风险：硬编码真实密钥/密码/令牌/私钥/Cookie、真实个人敏感信息（PII）被写入\n\
  待提交代码/界面/日志/文档，日志打印敏感信息，前端暴露服务端密钥，内网地址/账号泄露等；\n\
- 项目缺少 .gitignore、.gitignore 为空，或待提交文件中明显包含 .env / 私钥 / 令牌等敏感文件/内容；\n\
- 直接导致敏感信息泄露并可能被利用的高危安全漏洞。\n\
除「敏感信息泄露」之外的问题（代码风格、命名、注释、可访问性细节、文档、测试覆盖、可选重构、\n\
依赖使用、构建建议、一般性 bug 与工程化建议）一律只写为「建议（不阻断提交）」，不得因此判定 FAIL。\n\
只有敏感信息泄露相关阻断项或 .gitignore / 敏感文件问题才会 FAIL；没有上述阻断项时一律 PASS。\n\
如果 PASS 但存在非敏感类建议，请明确写「结论：通过（仅有非阻断建议）」。\n\
\n\
必须逐项检查并给出明确结论，不能省略任何一节：\n\
1. 合规性：是否符合项目根目录的 CLAUDE.md、README、.claude/skills 等规范，以及常见工程约定（命名、分层、错误处理、依赖使用、可维护性）。本节仅作参考建议，不阻断提交。\n\
2. 漏洞与 Bug：安全漏洞（注入、XSS、越权、不安全反序列化、命令执行、路径穿越、依赖风险等）、逻辑错误、边界条件、空值/异常处理、并发与状态同步问题。除会导致敏感信息泄露的高危问题外，本节仅作建议，不阻断提交。\n\
3. 敏感信息泄露风险（重点）：硬编码令牌/密码、Cookie、私钥、提交进仓库的 .env 或配置文件、日志打印敏感信息、前端暴露服务端密钥、内网地址/账号信息等；真实个人姓名/手机号/证件号等 PII 也需指出。必须检查项目根目录 .gitignore 是否存在并包含 .forge/、node_modules/ 等必要规则；必须检查将要提交的改动中是否添加了 .env、私钥、令牌、密码、Cookie 等敏感信息。\n\
\n\
输出格式（Markdown，第一行仍是上面要求的 REVIEW_VERDICT 判定行）：\n\
## 审查结论\n\
- 结论：通过 / 需修复\n\
- 一句话概括最重要的敏感信息泄露问题（没有则写「未发现敏感信息泄露阻断项」）\n\
## 1. 合规性\n\
## 2. 漏洞与 Bug\n\
## 3. 敏感信息泄露风险\n\
每个敏感信息泄露阻断问题请写清：文件与行号（如 `src/a.ts:12`）、严重级别（高）、泄露内容类型（不要复述完整密钥原文）、问题说明与修复建议。\n\
非阻断建议请单独标注「建议（不阻断提交）」并尽量简短。某一类没有问题也要明确写「未发现」。\n\
不要泛泛而谈，必须基于实际读到的代码。"
}

/// 一键修复提示词：只针对审查报告中的阻断项 / 高优先级问题修，不扩大改动范围。
pub fn fix_prompt(report: &str) -> String {
    let trimmed: String = report.chars().take(20_000).collect();
    format!(
        "下面是刚才对当前项目出具的代码审查报告。请直接修改项目代码来修复报告里的问题。\n\
\n\
要求：\n\
1. 最优先修复敏感信息泄露问题：硬编码密钥/令牌/密码/私钥/Cookie、真实个人敏感信息、日志或界面暴露敏感信息、.gitignore 缺失或待提交敏感文件；其次是直接导致泄露的高危安全问题。\n\
2. 除敏感信息泄露外的普通 bug 能安全修复的可以顺手修复；纯风格、可访问性、文档、命名、重构类「建议（不阻断提交）」可以跳过，不要为了改而改。\n\
3. 只做必要的最小改动，保留现有功能和界面结构；不要删除用户文件，不要改动 .git 元数据，不要执行 git commit / git push / git 配置修改。\n\
4. 不要把任何真实令牌、密码、私钥写进代码或文档；遇到需要隐藏的硬编码敏感信息，改成环境变量/占位常量或安全移除。\n\
5. 修改完成后，用简洁中文总结：改了哪些文件、修复了哪些问题、还有哪些非阻断建议未处理。\n\
\n\
审查报告如下：\n\
----- BEGIN REVIEW REPORT -----\n{}\n----- END REVIEW REPORT -----",
        trimmed
    )
}

/// 审查报告列表里的一条元数据。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewReportMeta {
    pub name: String,
    pub kind: String,
    pub title: String,
    pub time: String,
    pub passed: Option<bool>,
}

/// 报告目录（位于 .forge 下，默认随 .forge/ 被 git 忽略）。
pub fn review_reports_dir(project: &Path) -> PathBuf {
    project.join(".forge").join("code-reviews")
}

fn report_kind(name: &str) -> &'static str {
    if name.contains("复查报告") {
        "recheck"
    } else {
        "review"
    }
}

fn report_title(name: &str) -> String {
    name.strip_suffix(".md").unwrap_or(name).to_string()
}

/// 生成「YYYY-MM-DD hh:mm:ss 审查报告.md」/「... 复查报告.md」并保存到 .forge/code-reviews/。
pub fn save_review_report(
    project: &Path,
    report: &str,
    recheck: bool,
) -> Result<ReviewReportMeta, String> {
    let root = fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    if !root.is_dir() {
        return Err(format!("项目路径不是目录: {}", root.display()));
    }
    let dir = review_reports_dir(&root);
    fs::create_dir_all(&dir).map_err(|e| format!("创建审查报告目录失败: {}", e))?;
    // 默认进 .gitignore：项目已有 .gitignore 时确保包含 .forge/
    if root.join(".gitignore").is_file() {
        crate::generator::ensure_forge_ignored(&root);
    }
    let now = chrono::Local::now();
    let display_time = now.format("%Y-%m-%d %H:%M:%S").to_string();
    // Windows 文件名不允许冒号，文件名换成 '-'，展示时间仍保留冒号
    let file_stamp = if cfg!(windows) {
        display_time.replace(':', "-")
    } else {
        display_time.clone()
    };
    let label = if recheck { "复查报告" } else { "审查报告" };
    let base = format!("{} {}", file_stamp, label);
    let mut name = format!("{}.md", base);
    let mut n = 2;
    while dir.join(&name).exists() {
        name = format!("{} ({}).md", base, n);
        n += 1;
    }
    fs::write(dir.join(&name), format!("{}\n", report.trim_end()))
        .map_err(|e| format!("写入审查报告失败: {}", e))?;
    Ok(ReviewReportMeta {
        name,
        kind: if recheck { "recheck" } else { "review" }.to_string(),
        title: format!("{} {}", display_time, label),
        time: display_time,
        passed: review_verdict(report).ok(),
    })
}

/// 列出历史审查 / 复查报告，最新在前。
pub fn list_review_reports(project: &Path) -> Result<Vec<ReviewReportMeta>, String> {
    let root = fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    let dir = review_reports_dir(&root);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut rows: Vec<(std::time::SystemTime, ReviewReportMeta)> = Vec::new();
    let entries = fs::read_dir(&dir).map_err(|e| format!("读取审查报告目录失败: {}", e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".md") || !(name.contains("审查报告") || name.contains("复查报告")) {
            continue;
        }
        let passed = fs::read_to_string(&path)
            .ok()
            .and_then(|text| review_verdict(&text).ok());
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        let stem = name.strip_suffix(".md").unwrap_or(name);
        let time = if stem.len() >= 19 {
            if cfg!(windows) {
                let raw: String = stem.chars().take(19).collect();
                let mut chars: Vec<char> = raw.chars().collect();
                for i in [13, 16] {
                    if chars.get(i) == Some(&'-') {
                        chars[i] = ':';
                    }
                }
                chars.into_iter().collect()
            } else {
                stem.chars().take(19).collect()
            }
        } else {
            String::new()
        };
        let kind = report_kind(name).to_string();
        rows.push((
            mtime,
            ReviewReportMeta {
                name: name.to_string(),
                kind,
                title: report_title(name),
                time,
                passed,
            },
        ));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.name.cmp(&a.1.name)));
    Ok(rows.into_iter().map(|(_, m)| m).collect())
}

/// 读取历史审查 / 复查报告内容。只接受报告目录下的单层 .md 文件名。
pub fn read_review_report(project: &Path, name: &str) -> Result<String, String> {
    let root = fs::canonicalize(project)
        .map_err(|e| format!("无法定位项目目录 {}: {}", project.display(), e))?;
    let clean = name.trim();
    if clean.is_empty()
        || clean.contains('/')
        || clean.contains('\\')
        || clean.contains("..")
        || !clean.ends_with(".md")
        || std::path::Path::new(clean).components().count() != 1
    {
        return Err("报告文件名不合法".to_string());
    }
    let path = review_reports_dir(&root).join(clean);
    fs::read_to_string(&path).map_err(|e| format!("读取报告失败：{}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_project() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-code-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn list_files_skips_dependency_and_internal_dirs() {
        let d = tmp_project();
        fs::create_dir_all(d.join("frontend/src")).unwrap();
        fs::create_dir_all(d.join("backend/src")).unwrap();
        fs::create_dir_all(d.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(d.join(".forge/ui")).unwrap();
        fs::create_dir_all(d.join(".git")).unwrap();
        fs::write(d.join("frontend/src/App.vue"), "<template></template>").unwrap();
        fs::write(d.join("backend/src/main.py"), "print('hi')").unwrap();
        fs::write(d.join("node_modules/pkg/index.js"), "x").unwrap();
        fs::write(d.join(".forge/ui/pages.json"), "[]").unwrap();
        fs::write(d.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
        let files = list_files(&d).unwrap();
        assert!(files.contains(&"frontend/src/App.vue".to_string()));
        assert!(files.contains(&"backend/src/main.py".to_string()));
        assert!(!files.iter().any(|f| f.starts_with("node_modules/")));
        assert!(!files.iter().any(|f| f.starts_with(".forge/")));
        assert!(!files.iter().any(|f| f.starts_with(".git/")));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn safe_join_blocks_traversal_absolute_and_internal_dirs() {
        let d = tmp_project();
        for bad in ["", "../outside.txt", "a/../../b", "/etc/passwd", ".git/config", ".forge/project.json"] {
            assert!(safe_join(&d, bad).is_err(), "应拒绝路径: {}", bad);
        }
        assert!(safe_join(&d, "src/a.ts").is_ok());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn read_write_create_roundtrip_and_refuse_overwrite() {
        let d = tmp_project();
        let rel = "frontend/src/NewView.vue";
        assert_eq!(create_empty(&d, rel).unwrap(), rel);
        assert!(create_empty(&d, rel).is_err(), "已存在的文件不能被新建覆盖");
        write_text(&d, rel, "<template>你好</template>").unwrap();
        assert_eq!(read_text(&d, rel).unwrap(), "<template>你好</template>");
        assert!(write_text(&d, "../escape.txt", "x").is_err());
        fs::write(d.join("bin.dat"), [0u8, 1, 2]).unwrap();
        assert!(read_text(&d, "bin.dat").is_err());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn summarize_changes_counts_added_modified_deleted() {
        let entries = parse_status("?? a.txt\n M b.txt\nD  c.txt\nA  d.txt\n");
        assert_eq!(entries.len(), 4);
        let s = summarize_changes(&entries);
        assert!(s.contains("新增 2"), "{}", s);
        assert!(s.contains("修改 1"), "{}", s);
        assert!(s.contains("删除 1"), "{}", s);
        assert!(s.contains("a.txt"), "{}", s);
    }

    #[test]
    fn remote_url_validation_and_redaction() {
        assert!(validate_remote_url("https://github.com/u/r.git").is_ok());
        assert!(validate_remote_url("git@github.com:u/r.git").is_ok());
        assert!(validate_remote_url("ssh://git@host/u/r").is_ok());
        assert!(validate_remote_url("").is_err());
        assert!(validate_remote_url("not a url").is_err());
        assert!(validate_remote_url("--upload-pack=x").is_err());
        assert_eq!(
            redact_remote("https://token@github.com/u/r.git"),
            "https://***@github.com/u/r.git"
        );
        assert_eq!(redact_remote("git@github.com:u/r.git"), "git@github.com:u/r.git");
    }

    #[test]
    fn review_prompt_covers_required_sections_and_relaxes_non_blockers() {
        let p = review_prompt();
        assert!(p.contains("合规性"));
        assert!(p.contains("漏洞与 Bug"));
        assert!(p.contains("敏感信息泄露"));
        assert!(p.contains("只读审查"));
        assert!(p.contains("REVIEW_VERDICT: PASS"));
        assert!(p.contains(".gitignore"));
        assert!(p.contains("建议（不阻断提交）"), "应说明非阻断建议不影响结论");
        assert!(p.contains("AI 辅助编写"), "应放宽对 AI 代码的非阻断问题");
    }

    #[test]
    fn review_reports_are_saved_listed_and_loaded() {
        let d = tmp_project();
        fs::write(d.join(".gitignore"), "node_modules/\n").unwrap();
        let pass = "REVIEW_VERDICT: PASS\n## 审查结论\n- 结论：通过";
        let fail = "REVIEW_VERDICT: FAIL\n## 审查结论\n- 结论：需修复";
        let m1 = save_review_report(&d, pass, false).unwrap();
        assert!(m1.name.ends_with(" 审查报告.md"), "{}", m1.name);
        assert_eq!(m1.kind, "review");
        assert_eq!(m1.passed, Some(true));
        assert!(m1.name.starts_with("20"), "{}", m1.name);
        // 保存报告时默认把 .forge/ 加入 .gitignore
        let gi = fs::read_to_string(d.join(".gitignore")).unwrap();
        assert!(gi.contains(".forge/"), "{}", gi);
        let m2 = save_review_report(&d, fail, true).unwrap();
        assert!(m2.name.ends_with(" 复查报告.md"), "{}", m2.name);
        assert_eq!(m2.kind, "recheck");
        assert_eq!(m2.passed, Some(false));
        let list = list_review_reports(&d).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|r| r.name == m1.name));
        assert!(list.iter().any(|r| r.name == m2.name));
        assert_eq!(read_review_report(&d, &m2.name).unwrap().trim_end(), fail);
        assert!(read_review_report(&d, "../project.json").is_err());
        assert!(list_review_reports(&tmp_project()).unwrap().is_empty());
        // 同一秒内再次审查不会覆盖旧报告
        let m3 = save_review_report(&d, pass, true).unwrap();
        assert_ne!(m3.name, m2.name);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn fix_prompt_mentions_blockers_and_safety_rules() {
        let p = fix_prompt("REVIEW_VERDICT: FAIL\n- 高危：src/a.js:1 泄露令牌");
        assert!(p.contains("高危"));
        assert!(p.contains("不要执行 git commit"));
        assert!(p.contains("REVIEW_VERDICT: FAIL"));
    }

    #[test]
    fn review_verdict_parses_marker_and_fails_closed() {
        assert!(review_verdict("REVIEW_VERDICT: PASS\n## 审查结论\n- 结论：通过").unwrap());
        assert!(!review_verdict("REVIEW_VERDICT: FAIL\n- 结论：需修复").unwrap());
        assert!(review_verdict("").is_err());
        assert!(!review_verdict("看起来还行，没有明显问题").unwrap());
        assert!(!review_verdict("## 审查结论\n- 结论：需修复").unwrap());
        assert!(review_verdict("## 审查结论\n- 结论：通过").unwrap());
    }

    #[test]
    fn preflight_requires_gitignore_and_flags_sensitive_content() {
        let d = tmp_project();
        fs::create_dir_all(d.join("src")).unwrap();
        fs::write(
            d.join("src/app.js"),
            "const password = \"correcthorsebattery\";\nconsole.log('ok');",
        )
        .unwrap();
        let p1 = preflight_check(&d).unwrap();
        assert!(!p1.ok);
        assert!(!p1.gitignore_exists);
        assert!(p1.issues.iter().any(|s| s.contains(".gitignore")), "{:?}", p1.issues);
        assert!(p1.issues.iter().any(|s| s.contains("敏感")), "{:?}", p1.issues);
        // 补齐 .gitignore 但加入 .env 仍应拦截
        fs::write(d.join(".gitignore"), "node_modules/\n.forge/\n").unwrap();
        fs::write(d.join("src/app.js"), "console.log('ok');\n").unwrap();
        fs::write(d.join(".env"), "API_KEY=abc").unwrap();
        let p2 = preflight_check(&d).unwrap();
        assert!(!p2.ok);
        assert!(p2.issues.iter().any(|s| s.contains(".env")), "{:?}", p2.issues);
        fs::remove_file(d.join(".env")).unwrap();
        // GitHub 令牌格式也应命中
        fs::write(d.join("src/app.js"), "const t = 'ghp_1234567890abcdefghij';\n").unwrap();
        let p3 = preflight_check(&d).unwrap();
        assert!(!p3.ok);
        assert!(p3.issues.iter().any(|s| s.contains("令牌")), "{:?}", p3.issues);
        fs::write(d.join("src/app.js"), "console.log('clean');\n").unwrap();
        let p4 = preflight_check(&d).unwrap();
        assert!(p4.ok, "{:?}", p4.issues);
        assert!(p4.gitignore_exists);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn git_push_requires_passing_review_gitignore_and_no_secrets() {
        let d = tmp_project();
        fs::write(d.join("README.md"), "hello").unwrap();
        // 无 .gitignore：即使审查 PASS 也拒绝，且不初始化 git
        let err = git_push(&d, None, "REVIEW_VERDICT: PASS").unwrap_err();
        assert!(err.contains(".gitignore"), "{}", err);
        assert!(!d.join(".git").exists());
        fs::write(d.join(".gitignore"), "node_modules/\n.forge/\n").unwrap();
        // 审查不通过：拒绝
        let err = git_push(&d, None, "REVIEW_VERDICT: FAIL").unwrap_err();
        assert!(err.contains("审查未通过"), "{}", err);
        // 有敏感信息：拒绝
        fs::write(d.join(".env"), "SECRET=x").unwrap();
        let err = git_push(&d, None, "REVIEW_VERDICT: PASS").unwrap_err();
        assert!(err.contains("敏感"), "{}", err);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn git_push_creates_forge_dev_branch_and_pushes() {
        if which::which("git").is_err() {
            return;
        }
        let base = tmp_project();
        let bare = base.join("remote.git");
        let repo = base.join("proj");
        fs::create_dir_all(&repo).unwrap();
        let out = Command::new("git").args(["init", "--bare"]).arg(&bare).output().unwrap();
        assert!(out.status.success());
        let out = Command::new("git").args(["init"]).current_dir(&repo).output().unwrap();
        assert!(out.status.success());
        fs::write(repo.join(".gitignore"), "node_modules/\n.forge/\n").unwrap();
        fs::write(repo.join("README.md"), "hello").unwrap();
        let url = format!("file://{}", bare.display());
        let pass = "REVIEW_VERDICT: PASS\n## 审查结论\n- 结论：通过";
        let res = git_push(&repo, Some(&url), pass).unwrap();
        assert_eq!(res.branch, "forge-dev");
        assert!(res.committed);
        assert!(res.summary.contains("README.md"), "{}", res.summary);
        let out = Command::new("git")
            .args(["--git-dir"])
            .arg(&bare)
            .args(["rev-parse", "--verify", "refs/heads/forge-dev"])
            .output()
            .unwrap();
        assert!(out.status.success(), "远端应收到 forge-dev 分支");
        // 第二次推送：没有新改动也应成功（不再新建提交）
        let res2 = git_push(&repo, None, pass).unwrap();
        assert!(!res2.committed);
        assert!(res2.summary.contains("没有新的改动"), "{}", res2.summary);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn rename_and_delete_stay_inside_project() {
        let d = tmp_project();
        fs::create_dir_all(d.join("frontend/src")).unwrap();
        fs::write(d.join("frontend/src/a.js"), "x").unwrap();
        let renamed = rename_path(&d, "frontend/src/a.js", "b.js").unwrap();
        assert_eq!(renamed, "frontend/src/b.js");
        assert!(d.join("frontend/src/b.js").is_file());
        assert!(!rename_path(&d, "frontend/src/b.js", "../escape.js").is_ok());
        assert!(!rename_path(&d, "frontend/src/b.js", "c/d.js").is_ok());
        delete_path(&d, "frontend/src/b.js").unwrap();
        assert!(!d.join("frontend/src/b.js").exists());
        assert!(delete_path(&d, ".forge/x").is_err());
        assert!(delete_path(&d, "../outside").is_err());
        fs::remove_dir_all(d).unwrap();
    }
}
