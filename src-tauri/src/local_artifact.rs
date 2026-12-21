//! 本地产物安全打开 / 定位 / 重新扫描。
//!
//! 产物路径来自报告、模型输出或远端平台，可能带中文标点、冒号、省略号、空格、
//! 超长文件名，也可能已经被移动、删除或没有读取权限。这里统一做四件事：
//! 1. 只接受明确的文件 / 目录路径，不把 URL、shell 片段交给系统；
//! 2. 打开前校验路径存在、可读、长度（整体字节数与单组件字节数）；
//! 3. 超长路径（或系统打开失败）自动改用应用数据目录里的短别名（符号链接）打开，
//!    并把短别名 → 原路径的映射写到本机 `artifact-aliases/aliases.json`；
//! 4. 失败时返回结构化错误码（not_found / path_too_long / permission_denied /
//!    invalid_path / open_failed），并提示「打开所在目录 / 复制路径 / 重新扫描产物」。
//!
//! 本模块只启动系统工具、创建应用自己的短别名文件，不读写 / 删除用户产物内容，也不联网。

use serde::Serialize;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// macOS 单路径组件上限（APFS 255 UTF-8 字节）；路径整体超过 4096 一律判定过长。
const MAX_COMPONENT_BYTES: usize = 255;
const MAX_PATH_BYTES: usize = 4096;
/// 超过这个字节数时系统 `open` 容易失败（中文 3 字节 / 字），改用应用内短别名。
pub const ALIAS_THRESHOLD_BYTES: usize = 512;
/// 短别名映射最多保留的条目数（超出时丢弃最旧写入的键）。
const MAX_ALIAS_ENTRIES: usize = 200;
/// 重新扫描最多收集的目录项与返回候选数。
const MAX_SCAN_ENTRIES: usize = 1500;
const MAX_SCAN_MATCHES: usize = 20;

/// 打开成功的结果；前端据此显示路径、别名与回退按钮。
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactOpenResult {
    pub action: String,
    pub path: String,
    pub exists: bool,
    pub directory: bool,
    pub note: String,
    #[serde(default)]
    pub via_alias: bool,
    #[serde(default)]
    pub alias_path: String,
    #[serde(default)]
    pub original_path: String,
    #[serde(default)]
    pub code: String,
}

/// 结构化打开失败：区分文件不存在 / 路径过长 / 权限不足 / 路径无效 / 系统打开失败。
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactFailure {
    pub code: String,
    pub message: String,
    pub path: String,
    pub actions: Vec<String>,
    pub recoverable: bool,
}

impl ArtifactFailure {
    pub fn new(code: &str, message: impl Into<String>, path: impl Into<String>) -> Self {
        let actions = match code {
            "not_allowed" => vec!["copy_path".to_string(), "rescan".to_string()],
            _ => vec![
                "reveal_parent".to_string(),
                "copy_path".to_string(),
                "rescan".to_string(),
            ],
        };
        Self {
            code: code.to_string(),
            message: message.into(),
            path: path.into(),
            actions,
            recoverable: true,
        }
    }

    /// 命令层 `Result<_, String>` 的错误字符串：前端统一按 JSON 解析成错误码与恢复动作。
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| self.message.clone())
    }
}

/// 给命令层/其它模块复用：把已有的人话错误包装成结构化 JSON（附带恢复动作）。
pub fn failure_json(code: &str, message: &str, path: &str) -> String {
    ArtifactFailure::new(code, message, path).to_json()
}

/// 重新扫描到的候选产物。
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactCandidate {
    pub path: String,
    pub name: String,
    pub reason: String,
    pub size: u64,
    pub modified: String,
}

/// 重新扫描结果：原路径是否还在、扫描目录、可打开的候选与本机说明。
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactRescanResult {
    pub original: String,
    pub exists: bool,
    pub directory: bool,
    pub scanned_dir: String,
    pub matches: Vec<ArtifactCandidate>,
    pub note: String,
    #[serde(default)]
    pub code: String,
}

fn clean_input(raw: &str) -> String {
    // 去掉两端空白与包裹引号（从日志 / JSON 复制时常见），内部字符一律保留。
    raw.trim().trim_matches('"').trim().to_string()
}

/// 折叠重复的错误前缀：`打开失败：打开失败: Launcher /usr/bin/open ...` → `打开失败：Launcher /usr/bin/open ...`。
/// 只处理开头的「前缀 + 冒号」重复，不吞掉正文里的冒号。
pub fn dedupe_error_prefix(prefix: &str, message: &str) -> String {
    let trimmed = message.trim();
    let mut rest = trimmed.lines().next().unwrap_or(trimmed).trim();
    loop {
        let Some(after_prefix) = rest.strip_prefix(prefix) else { break };
        let after_space = after_prefix.trim_start();
        let Some(after_colon) = after_space
            .strip_prefix(':')
            .or_else(|| after_space.strip_prefix('：'))
        else {
            break;
        };
        rest = after_colon.trim_start();
    }
    if rest.is_empty() {
        prefix.to_string()
    } else {
        format!("{}：{}", prefix, rest)
    }
}

fn path_bytes(path: &Path) -> usize {
    path.as_os_str().as_encoded_bytes().len()
}

/// 语法 / 长度校验：不要求文件存在，返回绝对路径。
fn validate_path_with(raw: &str, verb: &str) -> Result<PathBuf, ArtifactFailure> {
    let value = clean_input(raw);
    if value.is_empty() {
        let msg = match verb {
            "定位" => "没有可定位的本机路径；请先选择一个产物。",
            "扫描" => "没有可扫描的本机路径；请先选择一个产物。",
            _ => "没有可打开的本机路径；请从报告里选一个产物，或先在设置里指定导出目录。",
        };
        return Err(ArtifactFailure::new("invalid_path", msg, raw));
    }
    if value.len() > MAX_PATH_BYTES {
        return Err(ArtifactFailure::new(
            "path_too_long",
            format!(
                "这个路径太长（{} 字符，上限 {}），系统无法{}；请把产物移到更浅的目录后重试，或选「在 Finder 中显示」。",
                value.len(),
                MAX_PATH_BYTES,
                verb
            ),
            value,
        ));
    }
    if value.contains('\0') {
        return Err(ArtifactFailure::new(
            "special_chars",
            "路径里含有系统不允许的特殊字符（空字符），无法打开。请重新复制报告路径，或点「复制完整路径」确认原文。",
            value,
        ));
    }
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.contains("://") {
        return Err(ArtifactFailure::new(
            "invalid_path",
            "这是一个网址，不是本机文件；请用浏览器打开链接。",
            value,
        ));
    }
    // 冒号、引号等中文标点在文件系统里是合法字符，绝不按 shell 解析；只挡真正的控制符。
    if value.chars().any(|c| c == '\n' || c == '\r' || c == '\t' || c.is_control()) {
        return Err(ArtifactFailure::new(
            "special_chars",
            "路径里含有换行、制表符等特殊字符，无法安全打开；请重命名文件后重试，或点「在 Finder 中显示」定位文件。",
            value,
        ));
    }
    #[cfg(target_os = "windows")]
    if value.chars().any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*')) {
        return Err(ArtifactFailure::new(
            "special_chars",
            "路径里含有 Windows 不允许的字符（< > \" | ? *），无法打开；请重命名文件后重试，或点「在 Finder 中显示」。",
            value,
        ));
    }
    let path = PathBuf::from(&value);
    if let Some(name) = path.file_name() {
        if name.as_encoded_bytes().len() > MAX_COMPONENT_BYTES {
            return Err(ArtifactFailure::new(
                "path_too_long",
                format!(
                    "文件名太长（{} 字节，系统上限 {}），无法{}；请缩短文件名或把产物移到更浅的目录。",
                    name.as_encoded_bytes().len(),
                    MAX_COMPONENT_BYTES,
                    verb
                ),
                value,
            ));
        }
    }
    if path.is_absolute() {
        Ok(path)
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&path))
            .map_err(|e| {
                ArtifactFailure::new(
                    "invalid_path",
                    format!("读取当前目录失败：{}；请改用绝对路径。", e),
                    value,
                )
            })
    }
}

fn failure_from_io(err: &io::Error, path: &Path, raw: &str) -> ArtifactFailure {
    match err.kind() {
        io::ErrorKind::NotFound => ArtifactFailure::new(
            "not_found",
            format!(
                "这个文件不在本机了：{}。请确认产物是否被移动 / 删除，点「在 Finder 中显示」查看旁边文件，或「重新扫描产物」查找新位置。",
                truncate_display(&path.to_string_lossy(), 64)
            ),
            raw,
        ),
        io::ErrorKind::PermissionDenied => ArtifactFailure::new(
            "permission_denied",
            format!(
                "没有权限读取这个产物：{}。请在 Finder 中检查文件权限（或关闭只读 / 解锁所在目录）后再重试。",
                truncate_display(&path.to_string_lossy(), 64)
            ),
            raw,
        ),
        _ => ArtifactFailure::new(
            "not_found",
            format!(
                "无法访问这个产物：{}（{}）。请确认产物是否被移动 / 删除后重试。",
                truncate_display(&path.to_string_lossy(), 64),
                err
            ),
            raw,
        ),
    }
}

/// 校验存在性与可读性：文件用只读打开，目录用列目录试探。
fn inspect_readable(path: &Path, raw: &str) -> Result<fs::Metadata, ArtifactFailure> {
    let meta = fs::metadata(path).map_err(|e| failure_from_io(&e, path, raw))?;
    let probe = if meta.is_dir() {
        fs::read_dir(path).map(|_| ())
    } else {
        File::open(path).map(|_| ())
    };
    if let Err(e) = probe {
        return Err(failure_from_io(&e, path, raw));
    }
    Ok(meta)
}

fn classify_legacy_message(message: &str, raw: &str) -> ArtifactFailure {
    let lower = message.to_lowercase();
    let code = if message.contains("路径太长") || message.contains("文件名太长") || lower.contains("too long") {
        "path_too_long"
    } else if message.contains("权限") || lower.contains("permission") || lower.contains("denied") {
        "permission_denied"
    } else if message.contains("不在本机") || message.contains("找不到") || lower.contains("not found") {
        "not_found"
    } else {
        "invalid_path"
    };
    ArtifactFailure::new(code, message, raw)
}

/// 路径校验：返回规范化的绝对路径（未存在的路径给出结构化错误）。
pub fn resolve_artifact_path(raw: &str) -> Result<PathBuf, String> {
    let value = clean_input(raw);
    let path = validate_path_with(&value, "打开").map_err(|f| f.message)?;
    if let Err(f) = inspect_readable(&path, &value) {
        return Err(f.message);
    }
    if let Ok(canonical) = fs::canonicalize(&path) {
        Ok(canonical)
    } else {
        Ok(path)
    }
}

/// 只取父目录：即使文件已被删除也能定位到它原来所在的目录。
pub fn resolve_artifact_parent(raw: &str) -> Result<PathBuf, String> {
    let value = clean_input(raw);
    let path = validate_path_with(&value, "定位").map_err(|f| f.message)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(&path)
        .to_path_buf();
    // 父目录里可能已有别的文件：能 canonicalize 就用规范路径（macOS /var → /private/var）。
    Ok(fs::canonicalize(&parent).unwrap_or(parent))
}

/// 路径是否超过系统 `open` 能稳定处理的长度。
pub fn needs_short_alias(path: &Path) -> bool {
    path_bytes(path) > ALIAS_THRESHOLD_BYTES
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// 短别名文件名：纯 ASCII、稳定可复现，保留常见扩展名方便系统识别打开方式。
pub fn short_alias_name(path: &Path) -> String {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let hash = fnv1a(target.as_os_str().as_encoded_bytes());
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.len() <= 12 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default();
    format!("a-{:016x}{}", hash, ext)
}

fn alias_map_path(alias_dir: &Path) -> PathBuf {
    alias_dir.join("aliases.json")
}

fn record_alias(alias_dir: &Path, alias: &Path, target: &Path) {
    let map_file = alias_map_path(alias_dir);
    let mut map: BTreeMap<String, String> = fs::read_to_string(&map_file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let key = alias
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if key.is_empty() {
        return;
    }
    map.insert(key, target.to_string_lossy().to_string());
    while map.len() > MAX_ALIAS_ENTRIES {
        let Some(first) = map.keys().next().cloned() else { break };
        map.remove(&first);
    }
    if let Ok(text) = serde_json::to_string_pretty(&map) {
        let tmp = map_file.with_extension(format!("json.tmp.{}", std::process::id()));
        if fs::write(&tmp, text.as_bytes()).is_ok() {
            let _ = fs::rename(&tmp, &map_file);
        }
    }
}

/// 在应用自己的别名目录里创建 / 复用指向原路径的短符号链接，并写入本机映射。
pub fn ensure_short_alias(path: &Path, alias_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(alias_dir)
        .map_err(|e| format!("创建应用内短别名目录失败：{}", e))?;
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let alias = alias_dir.join(short_alias_name(path));
    let mut reuse = false;
    if let Ok(existing) = fs::read_link(&alias) {
        if existing == target {
            reuse = true;
        }
    }
    if !reuse {
        // 只清理应用自己的旧别名链接，绝不触碰用户产物。
        let _ = fs::remove_file(&alias);
        create_symlink(&target, &alias)?;
    }
    record_alias(alias_dir, &alias, &target);
    Ok(alias)
}

#[cfg(unix)]
fn create_symlink(target: &Path, link: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, link)
        .map_err(|e| format!("创建应用内短别名失败：{}", e))
}

#[cfg(windows)]
fn create_symlink(target: &Path, link: &Path) -> Result<(), String> {
    let is_dir = fs::metadata(target).map(|m| m.is_dir()).unwrap_or(false);
    if is_dir {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
    .map_err(|e| format!("创建应用内短别名失败：{}", e))
}

#[cfg(not(any(unix, windows)))]
fn create_symlink(_target: &Path, _link: &Path) -> Result<(), String> {
    Err("当前平台不支持创建应用内短别名".to_string())
}

/// 在 Finder / 资源管理器中「显示」某个条目的命令与参数（`open -R` 选中、`explorer /select,`）。
/// 只构造参数列，不经 shell；路径里的中文标点 / 冒号 / 空格原样作为单个参数传入。
pub fn reveal_command_spec(path: &Path) -> (String, Vec<std::ffi::OsString>) {
    #[cfg(target_os = "windows")]
    {
        (
            "explorer".to_string(),
            vec![std::ffi::OsString::from("/select,"), path.as_os_str().to_os_string()],
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        (
            "open".to_string(),
            vec![std::ffi::OsString::from("-R"), path.as_os_str().to_os_string()],
        )
    }
}

#[cfg(target_os = "windows")]
fn launch(reveal: bool, path: &Path) -> Result<(), String> {
    // explorer 的 /select, 要拼成一个参数；仍然不经 shell，路径原文传入。
    let mut cmd = std::process::Command::new("explorer");
    if reveal {
        cmd.arg("/select,").arg(path.as_os_str());
    } else {
        cmd.arg(path.as_os_str());
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("启动系统文件管理器失败：{}", e))
}

#[cfg(not(target_os = "windows"))]
fn launch(reveal: bool, path: &Path) -> Result<(), String> {
    // open -R <path> 在 Finder 里选中条目；普通打开直接把路径作为独立参数传入。
    let (program, args) = if reveal {
        reveal_command_spec(path)
    } else {
        ("open".to_string(), vec![path.as_os_str().to_os_string()])
    };
    // 等 open 返回才能识别 Launcher 失败（例如路径过长 / 没有默认程序）；
    // 这里永远跑在 spawn_blocking 里，不会卡住 UI 主线程。
    let output = std::process::Command::new(&program)
        .args(&args)
        .output()
        .map_err(|e| format!("启动系统打开命令失败：{}", e))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let code = output.status.code().map(|c| c.to_string()).unwrap_or_else(|| "信号终止".into());
        Err(if stderr.is_empty() {
            format!("系统打开命令退出码 {}", code)
        } else {
            format!("{}（退出码 {}）", stderr, code)
        })
    }
}

fn open_failed_failure(canonical: &Path, raw: &str) -> ArtifactFailure {
    ArtifactFailure::new(
        "open_failed",
        format!(
            "系统默认程序无法打开这个路径（可能是中文标点、冒号或路径过长）：{}。请点「在 Finder 中显示」定位文件，或「复制完整路径」手动打开。",
            truncate_display(&canonical.to_string_lossy(), 64)
        ),
        raw,
    )
}

fn default_alias_dir() -> PathBuf {
    std::env::temp_dir().join("forge-artifact-aliases")
}

fn open_artifact_in(raw: &str, alias_dir: Option<&Path>) -> Result<ArtifactOpenResult, ArtifactFailure> {
    let clean = clean_input(raw);
    let abs = validate_path_with(&clean, "打开")?;
    let meta = inspect_readable(&abs, &clean)?;
    let canonical = fs::canonicalize(&abs).unwrap_or(abs);
    let fallback_dir;
    let alias_root: &Path = match alias_dir {
        Some(dir) => dir,
        None => {
            fallback_dir = default_alias_dir();
            &fallback_dir
        }
    };
    let bytes = path_bytes(&canonical);
    let dir_flag = meta.is_dir();
    let make_result = |action: &str, path: &Path, note: String, via_alias: bool, alias: &Path, code: &str| ArtifactOpenResult {
        action: action.to_string(),
        path: path.to_string_lossy().to_string(),
        exists: true,
        directory: dir_flag,
        note,
        via_alias,
        alias_path: if via_alias { alias.to_string_lossy().to_string() } else { String::new() },
        original_path: canonical.to_string_lossy().to_string(),
        code: code.to_string(),
    };

    let mut alias_error: Option<String> = None;
    if needs_short_alias(&canonical) {
        match ensure_short_alias(&canonical, alias_root) {
            Ok(alias) => {
                launch(false, &alias).map_err(|_| {
                    ArtifactFailure::new(
                        "path_too_long",
                        format!(
                            "这个路径太长（{} 字节），系统无法直接打开，短别名启动也失败；请点「在 Finder 中显示」定位，或把产物移到更浅的目录后重试。",
                            bytes
                        ),
                        clean.clone(),
                    )
                })?;
                return Ok(make_result(
                    "open",
                    &canonical,
                    "路径过长，已通过应用内短别名打开本机产物".to_string(),
                    true,
                    &alias,
                    "ok",
                ));
            }
            Err(e) => alias_error = Some(e),
        }
    }

    match launch(false, &canonical) {
        Ok(()) => Ok(make_result(
            "open",
            &canonical,
            "已用系统默认程序打开本机产物".to_string(),
            false,
            Path::new(""),
            "ok",
        )),
        Err(_) => {
            // 系统默认打开失败（含 Launcher 错误）时，无论长度多少都再尝试一次短别名。
            if let Ok(alias) = ensure_short_alias(&canonical, alias_root) {
                if launch(false, &alias).is_ok() {
                    return Ok(make_result(
                        "open",
                        &canonical,
                        "系统默认打开失败，已改用应用内短别名打开本机产物".to_string(),
                        true,
                        &alias,
                        "ok",
                    ));
                }
            }
            if needs_short_alias(&canonical) && alias_error.is_some() {
                Err(ArtifactFailure::new(
                    "path_too_long",
                    format!(
                        "这个路径太长（{} 字节），系统无法直接打开，且创建应用内短别名失败；请点「在 Finder 中显示」定位（{}），或把产物移到更浅的目录后重试。",
                        bytes,
                        truncate_display(&canonical.to_string_lossy(), 64)
                    ),
                    clean,
                ))
            } else {
                Err(open_failed_failure(&canonical, &clean))
            }
        }
    }
}

/// 打开产物；不存在 / 过长 / 无权限 / 系统打开失败时返回结构化原因与恢复动作。
pub fn open_artifact(raw: &str) -> Result<ArtifactOpenResult, ArtifactFailure> {
    open_artifact_in(raw, None)
}

/// 带应用内别名目录的打开入口（Tauri 命令把应用数据目录传进来）。
pub fn open_artifact_with_alias_dir(
    raw: &str,
    alias_dir: Option<&Path>,
) -> Result<ArtifactOpenResult, ArtifactFailure> {
    open_artifact_in(raw, alias_dir)
}

/// 打开产物所在目录（在 Finder / 资源管理器中显示）；文件不存在时也能定位到父目录。
pub fn reveal_artifact_parent_in(
    raw: &str,
    alias_dir: Option<&Path>,
) -> Result<ArtifactOpenResult, ArtifactFailure> {
    let clean = clean_input(raw);
    let parent = resolve_artifact_parent(&clean).map_err(|msg| classify_legacy_message(&msg, &clean))?;
    let meta = fs::metadata(&parent).map_err(|e| failure_from_io(&e, &parent, &clean))?;
    if !meta.is_dir() {
        return Err(ArtifactFailure::new(
            "not_found",
            format!(
                "所在目录不是文件夹：{}。请确认产物路径是否正确，或重新扫描产物。",
                parent.display()
            ),
            clean,
        ));
    }
    if let Err(e) = fs::read_dir(&parent) {
        return Err(failure_from_io(&e, &parent, &clean));
    }
    let fallback_dir;
    let alias_root: &Path = match alias_dir {
        Some(dir) => dir,
        None => {
            fallback_dir = default_alias_dir();
            &fallback_dir
        }
    };
    let mut via_alias = false;
    let mut alias_path = PathBuf::new();
    let mut note = "已在 Finder 中打开所在目录".to_string();
    if needs_short_alias(&parent) {
        if let Ok(alias) = ensure_short_alias(&parent, alias_root) {
            if launch(false, &alias).is_ok() {
                via_alias = true;
                alias_path = alias;
                note = "目录路径过长，已通过应用内短别名在 Finder 中打开所在目录".to_string();
            }
        }
    }
    if !via_alias {
        match launch(false, &parent) {
            Ok(()) => {}
            Err(_) => {
                if let Ok(alias) = ensure_short_alias(&parent, alias_root) {
                    launch(false, &alias).map_err(|_| ArtifactFailure::new(
                        "open_failed",
                        format!(
                            "系统默认程序无法打开所在目录：{}。请点「复制完整路径」手动前往，或重新扫描产物。",
                            truncate_display(&parent.to_string_lossy(), 64)
                        ),
                        clean.clone(),
                    ))?;
                    via_alias = true;
                    alias_path = alias;
                    note = "系统默认打开失败，已改用应用内短别名在 Finder 中打开所在目录".to_string();
                } else {
                    return Err(ArtifactFailure::new(
                        "open_failed",
                        format!(
                            "系统默认程序无法打开所在目录：{}。请点「复制完整路径」手动前往，或重新扫描产物。",
                            truncate_display(&parent.to_string_lossy(), 64)
                        ),
                        clean,
                    ));
                }
            }
        }
    }
    Ok(ArtifactOpenResult {
        action: "reveal".into(),
        path: parent.to_string_lossy().to_string(),
        exists: true,
        directory: true,
        note,
        via_alias,
        alias_path: if via_alias { alias_path.to_string_lossy().to_string() } else { String::new() },
        original_path: clean,
        code: "ok".into(),
    })
}

/// 在 Finder / 资源管理器中打开所在目录；文件不存在时也能定位到父目录。
pub fn reveal_artifact_parent(raw: &str) -> Result<ArtifactOpenResult, ArtifactFailure> {
    reveal_artifact_parent_in(raw, None)
}

/// 在 Finder / 资源管理器中「显示」产物：文件存在时用 `open -R` 选中条目；
/// 文件已被移动 / 删除、路径过长或系统无法选中时，退回打开所在目录（仍可用短别名）。
pub fn reveal_in_finder_in(
    raw: &str,
    alias_dir: Option<&Path>,
) -> Result<ArtifactOpenResult, ArtifactFailure> {
    let clean = clean_input(raw);
    let abs = validate_path_with(&clean, "定位")?;
    let exists = fs::metadata(&abs).is_ok();
    if exists {
        let canonical = fs::canonicalize(&abs).unwrap_or(abs.clone());
        // 超长路径直接走父目录回退，避免 `open -R` 再次触发 Launcher 失败。
        if !needs_short_alias(&canonical) && launch(true, &canonical).is_ok() {
            let is_dir = fs::metadata(&canonical).map(|m| m.is_dir()).unwrap_or(false);
            return Ok(ArtifactOpenResult {
                action: "reveal_in_finder".into(),
                path: canonical.to_string_lossy().to_string(),
                exists: true,
                directory: is_dir,
                note: "已在 Finder 中显示这个产物".into(),
                via_alias: false,
                alias_path: String::new(),
                original_path: clean,
                code: "ok".into(),
            });
        }
    }
    let mut result = reveal_artifact_parent_in(&clean, alias_dir)?;
    result.action = "reveal_in_finder".into();
    result.original_path = clean;
    result.note = if exists {
        "无法在 Finder 中直接选中该条目（可能是路径过长或系统限制），已改为打开所在目录".into()
    } else {
        "文件不在本机，已打开所在目录方便你查看旁边文件".into()
    };
    Ok(result)
}

/// 在 Finder / 资源管理器中显示产物（独立命令入口名）。
pub fn reveal_in_finder(raw: &str) -> Result<ArtifactOpenResult, ArtifactFailure> {
    reveal_in_finder_in(raw, None)
}

fn fmt_modified(meta: &fs::Metadata) -> String {
    meta.modified()
        .ok()
        .map(|t| {
            let dt: chrono::DateTime<chrono::Local> = t.into();
            dt.format("%Y-%m-%d %H:%M").to_string()
        })
        .unwrap_or_default()
}

fn modified_key(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn collect_entries(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    if out.len() >= MAX_SCAN_ENTRIES || depth > 2 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for ent in entries.flatten() {
        if out.len() >= MAX_SCAN_ENTRIES {
            break;
        }
        let p = ent.path();
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_dir() {
            // 跳过隐藏目录与常见巨型目录，避免重新扫描拖慢界面。
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            collect_entries(&p, depth + 1, out);
        } else if ft.is_file() || ft.is_symlink() {
            out.push(p);
        }
    }
}

fn match_score(original: &Path, candidate: &Path) -> Option<(u8, &'static str)> {
    if candidate == original {
        return Some((0, "原路径"));
    }
    let o_name = original.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let c_name = candidate.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !o_name.is_empty() && c_name == o_name {
        return Some((1, "同名文件"));
    }
    let o_stem = original.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let c_stem = candidate.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let o_ext = original.extension().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let c_ext = candidate.extension().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !o_stem.is_empty() && c_stem == o_stem {
        return Some((2, "同文件名（扩展名不同）"));
    }
    if !o_stem.is_empty()
        && !c_stem.is_empty()
        && (c_stem.contains(&o_stem) || o_stem.contains(&c_stem))
    {
        return Some((4, "名称相近"));
    }
    if !o_ext.is_empty() && c_ext == o_ext {
        return Some((6, "同类型产物"));
    }
    None
}

/// 重新扫描产物：原路径还在时列出同目录候选；被移动 / 改名时在最近存在的上级目录里查找。
pub fn rescan_artifact(raw: &str) -> Result<ArtifactRescanResult, ArtifactFailure> {
    let clean = clean_input(raw);
    let original = validate_path_with(&clean, "扫描")?;
    let metadata = fs::metadata(&original).ok();
    let exists = metadata.is_some();
    let is_dir = metadata.as_ref().map(|m| m.is_dir()).unwrap_or(false);
    let original_canonical = fs::canonicalize(&original).unwrap_or_else(|_| original.clone());

    let mut scan_dir = if exists && is_dir {
        Some(original.clone())
    } else {
        original.parent().map(|p| p.to_path_buf())
    };
    let mut climbed = 0;
    while let Some(dir) = scan_dir.clone() {
        if dir.is_dir() {
            break;
        }
        if climbed >= 4 {
            scan_dir = None;
            break;
        }
        scan_dir = dir.parent().map(|p| p.to_path_buf());
        climbed += 1;
    }

    let Some(dir) = scan_dir else {
        return Ok(ArtifactRescanResult {
            original: original.to_string_lossy().to_string(),
            exists,
            directory: is_dir,
            scanned_dir: String::new(),
            matches: Vec::new(),
            note: "原路径所在目录也不存在；请确认导出目录，或重新生成 / 导出产物。".to_string(),
            code: if exists { "ok" } else { "not_found" }.to_string(),
        });
    };

    if let Err(e) = fs::read_dir(&dir) {
        return Err(failure_from_io(&e, &dir, &clean));
    }

    let mut files = Vec::new();
    collect_entries(&dir, 0, &mut files);

    let mut scored: Vec<(u8, u64, ArtifactCandidate)> = Vec::new();
    for candidate in files {
        let candidate_cmp = fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
        let Some((score, reason)) = match_score(&original_canonical, &candidate_cmp) else {
            continue;
        };
        let Ok(meta) = fs::metadata(&candidate) else { continue };
        let name = candidate
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        scored.push((
            score,
            modified_key(&meta),
            ArtifactCandidate {
                path: candidate.to_string_lossy().to_string(),
                name,
                reason: reason.to_string(),
                size: meta.len(),
                modified: fmt_modified(&meta),
            },
        ));
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let matches: Vec<ArtifactCandidate> = scored
        .into_iter()
        .take(MAX_SCAN_MATCHES)
        .map(|(_, _, c)| c)
        .collect();

    let note = if exists {
        format!(
            "原路径仍存在；已重新扫描所在目录（{} 个匹配）",
            matches.len()
        )
    } else if !matches.is_empty() {
        format!(
            "原路径不存在；已在 {} 找到 {} 个候选产物，可直接打开或复制路径",
            dir.display(),
            matches.len()
        )
    } else {
        format!(
            "原路径不存在，且 {} 里没有找到同类候选；请确认导出目录或重新生成产物",
            dir.display()
        )
    };
    Ok(ArtifactRescanResult {
        original: original.to_string_lossy().to_string(),
        exists,
        directory: is_dir,
        scanned_dir: dir.to_string_lossy().to_string(),
        matches,
        note,
        code: if exists { "ok" } else { "not_found" }.to_string(),
    })
}

/// 前端路径截断显示：中间保留文件名，悬浮由 title 提供完整路径。
/// 中文按字符计宽，按字节截断容易把 UTF-8 字符切成两半。
pub fn truncate_display(raw: &str, max_chars: usize) -> String {
    let chars: Vec<char> = clean_input(raw).chars().collect();
    if chars.len() <= max_chars {
        return chars.into_iter().collect();
    }
    if max_chars <= 5 {
        return chars.into_iter().take(max_chars).collect();
    }
    let head = max_chars / 2;
    let tail = max_chars - head - 1;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(chars[chars.len() - tail..].iter());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_base(tag: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("forge-{}-{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("临时测试目录应可创建");
        base
    }

    #[test]
    fn chinese_punctuation_and_colon_stay_literal() {
        let dir = std::env::temp_dir().join(format!("forge_产物：测试【一】-{}", std::process::id()));
        let file = dir.join("报告：2026：12：20【终版】.html");
        std::fs::create_dir_all(&dir).expect("临时测试目录应可创建");
        std::fs::write(&file, "<html>forge</html>").expect("临时测试文件应可写入");
        let shown = file.to_string_lossy().to_string();
        let resolved = resolve_artifact_path(&shown).expect("中文标点与冒号应作为普通字符");
        assert_eq!(resolved, std::fs::canonicalize(&file).unwrap_or(file.clone()));
        assert!(shown.contains('：') && shown.contains('【'));
        // 只清理本测试自己创建的临时文件，绝不碰用户产物。
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn shell_metacharacters_are_never_interpreted() {
        // 分号 / 空格是文件名里的合法字符，校验只做路径规范化，不按 shell 解析。
        let raw = "/tmp/报告; rm -rf /tmp/x.html";
        let resolved = resolve_artifact_path(raw).unwrap_err();
        assert!(resolved.contains("不在本机"), "分号段不能被执行，只当路径的一部分：{}", resolved);
    }

    #[test]
    fn args_are_passed_as_single_path_without_shell() {
        // Command 的参数由 OS 直接传给进程；构造出的参数列表里路径永远是一个整体。
        let raw = "/tmp/报告：一【终版】; touch /tmp/never.html";
        let mut cmd = std::process::Command::new(if cfg!(windows) { "explorer" } else { "open" });
        cmd.arg(raw);
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args.len(), 1);
        assert_eq!(args[0], raw);
        assert!(!args[0].to_string_lossy().contains(" | "));
    }

    #[test]
    fn long_filename_gives_readable_error() {
        let long = format!("{}.html", "很长".repeat(160));
        let raw = format!("/tmp/forge-artifacts/{}", long);
        let err = resolve_artifact_path(&raw).unwrap_err();
        assert!(err.contains("文件名太长") && err.contains("系统上限"), "{}", err);
    }

    #[test]
    fn long_path_gives_readable_error() {
        let raw = format!("/tmp/{}/x.html", "a".repeat(MAX_PATH_BYTES));
        let err = resolve_artifact_path(&raw).unwrap_err();
        assert!(err.contains("路径太长") && err.contains("上限"), "{}", err);
    }

    #[test]
    fn missing_path_explains_next_action() {
        let raw = "/tmp/forge-artifact-不存在-2026/report.html";
        let err = resolve_artifact_path(raw).unwrap_err();
        assert!(err.contains("不在本机") && err.contains("Finder"), "{}", err);
    }

    #[test]
    fn parent_resolves_even_when_file_is_missing() {
        let parent = std::env::temp_dir().join("forge-父目录回退-测试");
        let raw = parent.join("已经删掉的报告.html").to_string_lossy().to_string();
        let resolved = resolve_artifact_parent(&raw).expect("父目录回退不要求文件存在");
        assert_eq!(resolved, std::fs::canonicalize(&parent).unwrap_or(parent));
    }

    #[test]
    fn urls_are_rejected() {
        for raw in ["https://example.com/report.html", "file:///tmp/a.html"] {
            assert!(resolve_artifact_path(raw).unwrap_err().contains("网址"));
            assert!(resolve_artifact_parent(raw).unwrap_err().contains("网址"));
        }
    }

    #[test]
    fn empty_path_is_rejected() {
        assert!(resolve_artifact_path("   ").unwrap_err().contains("没有可打开"));
        assert!(resolve_artifact_parent("").unwrap_err().contains("没有可定位"));
    }

    #[test]
    fn truncation_keeps_utf8_and_tail() {
        let raw = format!("/Users/demo/产物/{}/报告：终版.html", "很长的目录".repeat(30));
        let short = truncate_display(&raw, 40);
        assert!(short.chars().count() <= 40);
        assert!(short.contains('…'));
        assert!(short.ends_with("报告：终版.html"));
        assert!(truncate_display("短路径.html", 40).ends_with("短路径.html"));
    }

    #[test]
    fn long_chinese_path_uses_short_alias_and_maps_back() {
        let base = unique_temp_base("alias");
        let mut dir = base.clone();
        for i in 0..9 {
            dir = dir.join(format!("第{}章这是一个非常长的中文目录名称用于测试短别名", i));
        }
        fs::create_dir_all(&dir).expect("超长中文目录应可创建");
        let file = dir.join("报告：终版【一】 含空格与省略号….html");
        fs::write(&file, "<html>alias</html>").expect("超长中文文件应可写入");
        let canonical = fs::canonicalize(&file).unwrap_or(file.clone());
        assert!(needs_short_alias(&canonical), "构造路径应超过短别名阈值");
        assert!(resolve_artifact_path(&file.to_string_lossy()).is_ok(), "超长中文路径仍应通过存在 / 可读校验");

        let alias_dir = base.join("aliases");
        let alias = ensure_short_alias(&canonical, &alias_dir).expect("应创建应用内短别名");
        assert!(path_bytes(&alias) < 220, "短别名路径必须足够短: {}", alias.display());
        assert!(alias.exists(), "短别名应可解析到原文件");
        assert_eq!(fs::read_link(&alias).unwrap(), canonical);
        assert_eq!(fs::read_to_string(&alias).unwrap(), "<html>alias</html>");

        let map_text = fs::read_to_string(alias_map_path(&alias_dir)).expect("应写入短别名映射");
        let map: BTreeMap<String, String> = serde_json::from_str(&map_text).unwrap();
        let key = alias.file_name().unwrap().to_string_lossy().to_string();
        assert_eq!(map.get(&key).map(String::as_str), Some(canonical.to_string_lossy().as_ref()));
        // 再次调用复用同一个别名，不重复创建。
        let again = ensure_short_alias(&canonical, &alias_dir).unwrap();
        assert_eq!(again, alias);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn spaces_and_ellipsis_path_is_readable() {
        let base = unique_temp_base("space");
        let file = base.join("报告 含空格 与省略号…【终版】.html");
        fs::write(&file, "ok").unwrap();
        let raw = file.to_string_lossy().to_string();
        let abs = validate_path_with(&raw, "打开").expect("空格与省略号应作为普通字符");
        assert!(inspect_readable(&abs, &raw).is_ok(), "普通长度中文路径应校验通过");
        assert!(!needs_short_alias(&abs));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_file_reports_not_found_with_recovery_actions() {
        let base = unique_temp_base("missing");
        let missing = base.join("已经删除的报告.html");
        let failure = open_artifact_with_alias_dir(
            &missing.to_string_lossy(),
            Some(&base.join("aliases")),
        )
        .unwrap_err();
        assert_eq!(failure.code, "not_found", "{:?}", failure);
        assert!(failure.message.contains("重新扫描产物") || failure.message.contains("打开所在目录"));
        for act in ["reveal_parent", "copy_path", "rescan"] {
            assert!(failure.actions.iter().any(|a| a == act), "缺少恢复动作 {}: {:?}", act, failure.actions);
        }
        let parsed: serde_json::Value = serde_json::from_str(&failure.to_json()).unwrap();
        assert_eq!(parsed["code"], "not_found");
        assert!(parsed["actions"].as_array().map(|a| a.len() == 3).unwrap_or(false));
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_reports_permission_denied() {
        use std::os::unix::fs::PermissionsExt;
        let base = unique_temp_base("perm");
        let file = base.join("无权限报告.html");
        fs::write(&file, "secret").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(&file).is_ok() {
            // 以 root 运行时无法制造权限不足，跳过断言并恢复权限。
            let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&base);
            return;
        }
        let failure = open_artifact_with_alias_dir(
            &file.to_string_lossy(),
            Some(&base.join("aliases")),
        )
        .unwrap_err();
        assert_eq!(failure.code, "permission_denied", "{:?}", failure);
        assert!(failure.message.contains("权限") && failure.message.contains("Finder"), "{}", failure.message);
        let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn too_long_path_and_component_report_path_too_long() {
        let raw = format!("/tmp/{}/x.html", "a".repeat(MAX_PATH_BYTES));
        let f = open_artifact_with_alias_dir(&raw, None).unwrap_err();
        assert_eq!(f.code, "path_too_long");
        assert!(f.message.contains("路径太长") && f.message.contains("上限"), "{}", f.message);

        let long_name = format!("{}.html", "很长".repeat(160));
        let raw2 = format!("/tmp/forge-artifacts/{}", long_name);
        let f2 = open_artifact_with_alias_dir(&raw2, None).unwrap_err();
        assert_eq!(f2.code, "path_too_long");
        assert!(f2.message.contains("文件名太长") && f2.message.contains("系统上限"), "{}", f2.message);
    }

    #[test]
    fn invalid_paths_report_invalid_path_code() {
        let url = open_artifact_with_alias_dir("https://example.com/a.html", None).unwrap_err();
        assert_eq!(url.code, "invalid_path");
        assert!(url.message.contains("网址"));
        let empty = open_artifact_with_alias_dir("   ", None).unwrap_err();
        assert_eq!(empty.code, "invalid_path");
    }

    #[test]
    fn rescan_finds_renamed_and_sibling_products() {
        let base = unique_temp_base("rescan");
        let old = base.join("旧报告.html");
        let sibling = base.join("同类型产物.html");
        let other = base.join("说明.txt");
        fs::write(&sibling, "sibling").unwrap();
        fs::write(&other, "other").unwrap();
        let r = rescan_artifact(&old.to_string_lossy()).expect("重新扫描应成功");
        assert!(!r.exists);
        assert_eq!(r.code, "not_found");
        assert_eq!(r.matches.len(), 1, "同目录只有 .html 匹配: {:?}", r.matches);
        assert_eq!(r.matches[0].path, sibling.to_string_lossy());
        assert_eq!(r.matches[0].reason, "同类型产物");
        assert!(r.note.contains("找到"));

        // 文件还在时，原路径排在第一位。
        let exists = rescan_artifact(&sibling.to_string_lossy()).expect("存在路径也应可扫描");
        assert!(exists.exists);
        assert_eq!(exists.matches[0].path, sibling.to_string_lossy());
        assert_eq!(exists.matches[0].reason, "原路径");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn error_prefix_is_deduped_to_single_layer() {
        assert_eq!(
            dedupe_error_prefix("打开失败", "打开失败: 打开失败: Launcher /usr/bin/open error"),
            "打开失败：Launcher /usr/bin/open error"
        );
        assert_eq!(
            dedupe_error_prefix("打开失败", "打开失败：打开失败: Launcher /usr/bin/open error"),
            "打开失败：Launcher /usr/bin/open error"
        );
        assert_eq!(
            dedupe_error_prefix("打开失败", "打开失败：Launcher /usr/bin/open error"),
            "打开失败：Launcher /usr/bin/open error"
        );
        assert_eq!(
            dedupe_error_prefix("打开失败", "Launcher /usr/bin/open error"),
            "打开失败：Launcher /usr/bin/open error"
        );
        assert_eq!(
            dedupe_error_prefix("打开链接失败", "打开链接失败：打开链接失败: 网络不可用"),
            "打开链接失败：网络不可用"
        );
    }

    #[test]
    fn special_chars_report_explicit_reason() {
        let nl = open_artifact_with_alias_dir("/tmp/forge/报告\n换行.html", None).unwrap_err();
        assert_eq!(nl.code, "special_chars", "{:?}", nl);
        assert!(nl.message.contains("特殊字符") && nl.message.contains("Finder"), "{}", nl.message);
        assert!(nl.actions.iter().any(|a| a == "reveal_parent") && nl.actions.iter().any(|a| a == "copy_path"));
        assert_eq!(nl.path, "/tmp/forge/报告\n换行.html", "真实路径必须完整保留");

        let nul = open_artifact_with_alias_dir("/tmp/forge/报告\0空字符.html", None).unwrap_err();
        assert_eq!(nul.code, "special_chars", "{:?}", nul);
        assert!(nul.message.contains("特殊字符") && nul.message.contains("空字符"), "{}", nul.message);
    }

    #[test]
    fn reveal_in_finder_reports_not_found_when_parent_missing() {
        let base = unique_temp_base("reveal-missing");
        // 父目录也不存在：不会启动 Finder，只返回结构化原因与兜底动作。
        let missing = base.join("已删除目录").join("报告：终版【一】.html");
        let raw = missing.to_string_lossy().to_string();
        let failure = reveal_in_finder_in(&raw, Some(&base.join("aliases"))).unwrap_err();
        assert_eq!(failure.code, "not_found", "{:?}", failure);
        assert!(failure.message.contains("Finder") || failure.message.contains("重新扫描产物"), "{}", failure.message);
        assert!(failure.actions.iter().any(|a| a == "reveal_parent"));
        assert!(failure.actions.iter().any(|a| a == "copy_path"));
        assert_eq!(failure.path, raw, "失败结果里的真实路径不应被截断");
        let parsed: serde_json::Value = serde_json::from_str(&failure.to_json()).unwrap();
        assert_eq!(parsed["path"], raw);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn reveal_in_finder_rejects_invalid_and_too_long_paths() {
        let url = reveal_in_finder_in("https://example.com/报告.html", None).unwrap_err();
        assert_eq!(url.code, "invalid_path");
        let control = reveal_in_finder_in("/tmp/报告\t制表符.html", None).unwrap_err();
        assert_eq!(control.code, "special_chars");
        let long = format!("/tmp/{}/报告.html", "a".repeat(MAX_PATH_BYTES));
        let too_long = reveal_in_finder_in(&long, None).unwrap_err();
        assert_eq!(too_long.code, "path_too_long");
        assert_eq!(too_long.path, long, "超长真实路径仍完整保留给复制动作");
    }

    #[test]
    fn reveal_command_spec_selects_item_without_shell() {
        let raw = "/tmp/Forge 产物/报告：第一章【终版】 含空格与省略号….html";
        let path = PathBuf::from(raw);
        let (program, args) = reveal_command_spec(&path);
        assert_eq!(args.len(), 2);
        assert_eq!(args[1], std::ffi::OsString::from(raw), "中文标点 / 冒号 / 空格应作为单个参数原样传入");
        if cfg!(target_os = "windows") {
            assert_eq!(program, "explorer");
            assert_eq!(args[0], std::ffi::OsString::from("/select,"));
        } else {
            assert_eq!(program, "open");
            assert_eq!(args[0], std::ffi::OsString::from("-R"));
        }
        let mut cmd = std::process::Command::new(&program);
        cmd.args(&args);
        assert_eq!(cmd.get_args().count(), 2, "不经 shell，参数数固定");
    }

    #[test]
    fn missing_path_message_truncates_display_but_keeps_full_path() {
        let base = unique_temp_base("display-truncate");
        let deep = "第1234567890章非常长的中文目录名称用于展示截断".repeat(2);
        let path = base.join(&deep).join("报告：第一章【终版】" ).join("结果.html");
        let raw = path.to_string_lossy().to_string();
        let failure = open_artifact_with_alias_dir(&raw, Some(&base.join("aliases"))).unwrap_err();
        assert_eq!(failure.code, "not_found", "{:?}", failure);
        assert!(failure.message.contains('…'), "提示文案里的超长路径应截断显示: {}", failure.message);
        assert!(!failure.message.contains(&raw), "提示文案不应塞入完整超长路径: {}", failure.message);
        assert_eq!(failure.path, raw, "结构化失败里的真实路径必须完整保留");
        let parsed: serde_json::Value = serde_json::from_str(&failure.to_json()).unwrap();
        assert_eq!(parsed["path"], raw);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn chinese_punctuation_missing_report_mentions_finder_and_copy() {
        let base = unique_temp_base("cn-missing");
        let path = base.join("报告：2026：12：21【终版】·含空格与冒号… .html");
        let raw = path.to_string_lossy().to_string();
        let failure = open_artifact_with_alias_dir(&raw, Some(&base.join("aliases"))).unwrap_err();
        assert_eq!(failure.code, "not_found");
        assert!(failure.message.contains("在 Finder 中显示") && failure.message.contains("重新扫描产物"), "{}", failure.message);
        assert_eq!(failure.path, raw, "中文标点文件名不应被改写或截断");
        let _ = fs::remove_dir_all(&base);
    }
}
