//! 验收失败项快照与一键复现（全程本机，不联网、不上传）。
//!
//! 复用 `verification.rs` 里已有的 `.forge/verify/failures/` 快照结构，额外提供：
//! 1. 按失败项 id 保存带 DOM 关键片段 / 提示文案 / 截图的单条快照；
//! 2. 读取最近一次快照并把截图还原为 data URL（仅限本机快照目录）；
//! 3. 生成「仅重跑失败项」的 id 列表（ui-error 无本地命令时给出人话说明）；
//! 4. 把最近一次验收失败打包成一个独立的本机诊断目录，便于后续排查。
//!
//! 只写项目 `.forge/verify/failure-repro/` 应用产物；绝不删除用户文件，
//! 截图读取限制在快照目录内，打包前会脱敏令牌与用户目录。

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

const MAX_DETAIL_CHARS: usize = 4000;
const MAX_MESSAGE_CHARS: usize = 800;
const MAX_SCREENSHOT_BYTES: usize = 8 * 1024 * 1024;
const SNAPSHOT_FILE: &str = "repro.json";

/// 一条可复现的失败项：检查 id + 提示文案 + DOM 关键片段 + 截图（可选）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReproFailureItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub command: String,
    /// 验收失败提示文案（前端 ui-error 文案或命令输出）
    #[serde(default)]
    pub message: String,
    /// DOM 关键片段（已截断）
    #[serde(default)]
    pub dom_snippet: String,
    /// 截图相对路径（相对失败快照目录，如 screenshot.png）
    #[serde(default)]
    pub screenshot: String,
    #[serde(default)]
    pub saved_at: String,
}

/// 一次失败快照：保留最近一次，历史只在 `.forge/verify/failures/` 由 verification 记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReproSnapshot {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub items: Vec<ReproFailureItem>,
    #[serde(default)]
    pub updated_at: String,
    /// 仅本机：没有上传步骤
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

fn default_local_only() -> bool {
    true
}

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn repro_dir(dir: &Path) -> PathBuf {
    dir.join(".forge").join("verify").join("failure-repro")
}

fn failures_dir(dir: &Path) -> PathBuf {
    dir.join(".forge").join("verify").join("failures")
}

/// 只保留安全 id：字母数字、下划线、连字符；避免路径穿越。
pub fn sanitize_id(id: &str) -> String {
    let clean: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let clean = clean.trim_matches('-');
    if clean.is_empty() {
        "check".to_string()
    } else {
        clean.chars().take(80).collect()
    }
}

/// 截断文本并保留末尾换行提示，避免超长日志塞爆快照。
fn clip(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let head: String = t.chars().take(max.saturating_sub(40)).collect();
    format!("{}…（已截断，完整输出见项目日志）", head)
}

/// 规范化一条失败项：清空无效字段、截断文本、补时间戳。
pub fn normalize_item(mut item: ReproFailureItem) -> ReproFailureItem {
    item.id = sanitize_id(&item.id);
    item.label = if item.label.trim().is_empty() {
        item.id.clone()
    } else {
        clip(&item.label, 120)
    };
    item.category = clip(&item.category, 60);
    item.command = clip(&item.command, 400);
    item.message = clip(&item.message, MAX_MESSAGE_CHARS);
    item.dom_snippet = clip(&item.dom_snippet, MAX_DETAIL_CHARS);
    item.screenshot = if item.screenshot.trim().is_empty() {
        String::new()
    } else {
        // 只接受简单文件名，不允许路径穿越
        sanitize_id(&item.screenshot)
    };
    if item.saved_at.trim().is_empty() {
        item.saved_at = now_iso();
    }
    item
}

/// 规范化整份快照：去重、限量、清理文本。
pub fn normalize_snapshot(mut snap: ReproSnapshot) -> ReproSnapshot {
    let stamp = now_iso();
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    for item in snap.items {
        let item = normalize_item(item);
        if item.id.is_empty() || !seen.insert(item.id.clone()) {
            continue;
        }
        items.push(item);
        if items.len() >= 24 {
            break;
        }
    }
    snap.items = items;
    snap.project = clip(&snap.project, 600);
    snap.summary = clip(&snap.summary, 600);
    snap.channel = clip(&snap.channel, 60);
    if snap.updated_at.trim().is_empty() {
        snap.updated_at = stamp;
    }
    snap.local_only = true;
    snap
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建失败快照目录失败：{}；请检查项目目录权限。", e))?;
    }
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    let mut f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)
        .map_err(|e| format!("写入失败快照失败：{}；请检查项目目录权限。", e))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("写入失败快照失败：{}。", e))?;
    f.flush().map_err(|e| format!("刷新失败快照失败：{}。", e))?;
    let _ = f.sync_data();
    fs::rename(&tmp, path).map_err(|e| format!("提交失败快照失败：{}。", e))
}

/// 读取最近一次失败快照（不存在返回 None，不创建文件）。
pub fn load(dir: &Path) -> Option<ReproSnapshot> {
    let text = fs::read_to_string(repro_dir(dir).join(SNAPSHOT_FILE)).ok()?;
    serde_json::from_str::<ReproSnapshot>(&text).ok()
}

/// 保存最近一次失败快照，并给每个失败项单独落一份 JSON + DOM 片段，便于定位。
pub fn save(dir: &Path, snap: ReproSnapshot) -> Result<ReproSnapshot, String> {
    let snap = normalize_snapshot(snap);
    let folder = repro_dir(dir);
    write_atomic(&folder.join(SNAPSHOT_FILE), &serde_json::to_string_pretty(&snap).map_err(|e| format!("整理失败快照失败：{}。", e))?)?;
    for item in &snap.items {
        let base = folder.join(format!("item-{}", item.id));
        if let Ok(text) = serde_json::to_string_pretty(item) {
            let _ = write_atomic(&base.with_extension("json"), &text);
        }
        if !item.dom_snippet.trim().is_empty() {
            let _ = write_atomic(&base.with_extension("dom.html"), &item.dom_snippet);
        }
    }
    Ok(snap)
}

/// 从 verification 快照 / 验收报告构造可复现快照；同时保留 UI 报来的 DOM 与截图。
pub fn from_verification(
    dir: &Path,
    channel: &str,
    dom_snippet: Option<&str>,
    screenshot: Option<&str>,
) -> Option<ReproSnapshot> {
    let snap = crate::verification::read_failure_snapshot(dir)?;
    let items = snap
        .items
        .iter()
        .map(|it| ReproFailureItem {
            id: it.id.clone(),
            label: it.label.clone(),
            category: it.category.clone(),
            command: it.command.clone(),
            message: if it.message.trim().is_empty() {
                snap.error.clone()
            } else {
                it.message.clone()
            },
            dom_snippet: if it.dom_snippet.trim().is_empty() {
                dom_snippet.unwrap_or(&snap.dom_snippet).to_string()
            } else {
                // 外部捕获的 DOM 片段优先：比命令输出里的兜底 <pre> 更贴近现场
                let captured = dom_snippet.unwrap_or("").trim();
                if !captured.is_empty() {
                    captured.to_string()
                } else {
                    it.dom_snippet.clone()
                }
            },
            screenshot: if it.screenshot_path.trim().is_empty() {
                screenshot.unwrap_or(&snap.screenshot_path).to_string()
            } else {
                it.screenshot_path.clone()
            },
            saved_at: snap.updated_at.clone(),
        })
        .collect();
    Some(ReproSnapshot {
        project: snap.project,
        summary: snap.summary,
        channel: channel.to_string(),
        items,
        updated_at: snap.updated_at,
        local_only: true,
    })
}

/// 生成「仅重跑失败项」id 列表；过滤掉没有本地命令的 ui-error 项。
/// 返回 (ids, note)：ids 可直接传给 run_verification 的 only_ids；note 用于说人话。
pub fn rerun_ids(snap: &ReproSnapshot) -> (Vec<String>, String) {
    let mut ids = Vec::new();
    let mut skipped = Vec::new();
    for item in &snap.items {
        if item.id == "ui-error" || item.command.trim().is_empty() {
            skipped.push(item.label.clone());
            continue;
        }
        ids.push(item.id.clone());
    }
    let note = if skipped.is_empty() {
        String::new()
    } else {
        format!("{} 没有本地命令，不能作为重跑项；请在界面冒烟 / 页面审查里复现。", skipped.join("、"))
    };
    (ids, note)
}

/// 从快照构造一键复现命令：项目目录 + 命令 + 失败项 id + DOM 片段位置。
pub fn reproduce_steps(dir: &Path, item: &ReproFailureItem) -> Vec<String> {
    let mut steps = vec![
        format!("cd {}", dir.display()),
    ];
    if item.command.trim().is_empty() {
        steps.push("（无本地命令）在界面冒烟 / 页面审查中打开对应页面并触发 ui-error".to_string());
    } else {
        steps.push(item.command.clone());
    }
    if !item.dom_snippet.trim().is_empty() {
        let p = repro_dir(dir).join(format!("item-{}.dom.html", item.id));
        steps.push(format!("查看 DOM 关键片段：{}", p.display()));
    }
    if !item.screenshot.trim().is_empty() {
        steps.push(format!("查看截图：{}", repro_dir(dir).join(&item.screenshot).display()));
    }
    steps
}

/// 清除失败项快照（供重跑通过后调用；只删应用产物，不碰用户文件）。
pub fn clear(dir: &Path) -> Result<(), String> {
    let folder = repro_dir(dir);
    if folder.is_dir() {
        fs::remove_dir_all(&folder)
            .map_err(|e| format!("清除失败项快照失败：{}；请检查项目目录权限。", e))?;
    }
    Ok(())
}

/// 重跑全部通过时同时清除复现快照与 verification 失败快照。
pub fn clear_all(dir: &Path) {
    let _ = clear(dir);
    let _ = crate::verification::clear_failure_snapshot(dir);
}

/// 安全地解析快照目录内的截图路径，拒绝绝对路径与 `..`。
pub fn screenshot_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name.contains("..") || name.contains('/') || name.contains('\\') {
        return None;
    }
    let path = repro_dir(dir).join(name);
    let canonical = path.canonicalize().ok()?;
    let root = repro_dir(dir).canonicalize().ok()?;
    if !canonical.starts_with(&root) {
        return None;
    }
    Some(canonical)
}

/// 读取快照截图并返回 data URL（仅 png/jpeg/gif/webp，≤8MB）。
pub fn screenshot_data_url(dir: &Path, name: &str) -> Result<String, String> {
    let path = screenshot_path(dir, name)
        .ok_or_else(|| "截图路径不在本机失败快照目录内，无法读取。".to_string())?;
    let meta = fs::metadata(&path)
        .map_err(|e| format!("读取失败截图失败：{}；请重新保存快照。", e))?;
    if meta.len() > MAX_SCREENSHOT_BYTES as u64 {
        return Err("失败截图超过 8MB，无法在界面显示；请到本机快照目录直接查看。".to_string());
    }
    let bytes = fs::read(&path)
        .map_err(|e| format!("读取失败截图失败：{}；请重新保存快照。", e))?;
    let mime = match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return Err("失败截图不是常见图片格式，无法在界面显示。".to_string()),
    };
    Ok(format!("data:{};base64,{}", mime, STANDARD.encode(&bytes)))
}

/// 把 base64 截图数据写入快照目录；只接受图片 data URL，≤8MB。
pub fn save_screenshot(dir: &Path, data_url: &str) -> Result<String, String> {
    let payload = data_url
        .split_once("base64,")
        .map(|(_, b)| b)
        .unwrap_or(data_url);
    let bytes = STANDARD
        .decode(payload.trim())
        .map_err(|_| "截图数据不是有效的 base64 图片；请重新截图后重试。".to_string())?;
    if bytes.is_empty() || bytes.len() > MAX_SCREENSHOT_BYTES {
        return Err("截图为空或超过 8MB，无法保存；请压缩后重试。".to_string());
    }
    let folder = repro_dir(dir);
    fs::create_dir_all(&folder).map_err(|e| format!("创建失败快照目录失败：{}；请检查项目目录权限。", e))?;
    let name = "screenshot.png";
    fs::write(folder.join(name), &bytes)
        .map_err(|e| format!("保存失败截图失败：{}；请检查项目目录权限。", e))?;
    Ok(name.to_string())
}

/// 脱敏令牌 / Cookie / 用户目录，诊断文本只保留本机可排查信息。
pub fn redact(text: &str) -> String {
    crate::diagnostics::redact(text)
}

/// 打包最近一次失败快照到独立本机诊断目录（JSON + DOM + 截图 + README），
/// 不上传、不删用户文件；每次生成独立目录，不覆盖已有产物。
pub fn export_diagnostic_dir(dir: &Path, dest: &Path, snap: &ReproSnapshot) -> Result<PathBuf, String> {
    let snap = normalize_snapshot(snap.clone());
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let target = dest.join(format!("forge-验收失败诊断-{}", stamp));
    fs::create_dir_all(&target)
        .map_err(|e| format!("创建诊断目录失败：{}；请确认目标目录可写。", e))?;
    let write = |name: &str, text: &str| -> Result<(), String> {
        fs::write(target.join(name), text)
            .map_err(|e| format!("写入诊断文件 {} 失败：{}；请确认目标目录可写。", name, e))
    };
    let clean = |v: &ReproSnapshot| -> Value {
        match serde_json::to_value(v) {
            Ok(mut x) => {
                redact_value(&mut x);
                x
            }
            Err(_) => json!({}),
        }
    };
    write("snapshot.json", &serde_json::to_string_pretty(&clean(&snap)).unwrap_or_default())?;
    for item in &snap.items {
        if !item.dom_snippet.trim().is_empty() {
            write(&format!("{}.dom.html", item.id), &redact(&item.dom_snippet))?;
        }
        let steps = reproduce_steps(dir, item).into_iter().map(|s| redact(&s)).collect::<Vec<_>>();
        write(&format!("{}.repro.txt", item.id), &steps.join("\n"))?;
        if let Some(path) = screenshot_path(dir, &item.screenshot) {
            if let Ok(bytes) = fs::read(&path) {
                let _ = fs::write(target.join(format!("{}.png", item.id)), bytes);
            }
        }
    }
    let readme = format!(
        "Forge 本地验收失败诊断\n======================\n导出时间：{}\n项目：{}\n\n内容：\n- snapshot.json：失败项快照（id / 提示 / DOM / 截图路径 / 复现命令，已脱敏）\n- <id>.dom.html：DOM 关键片段\n- <id>.repro.txt：一键复现步骤\n- <id>.png：失败截图（如有）\n\n说明：全部在本机生成，不上传、不外传；不会删除或修改你的项目文件。\n",
        snap.updated_at,
        redact(&dir.to_string_lossy())
    );
    write("README.txt", &readme)?;
    Ok(target)
}

fn redact_value(v: &mut Value) {
    match v {
        Value::String(s) => *s = redact(s),
        Value::Array(a) => a.iter_mut().for_each(redact_value),
        Value::Object(o) => o.values_mut().for_each(redact_value),
        _ => {}
    }
}

/// 检查路径是否位于项目目录内（只允许子路径，不允许 `..` 或绝对路径）。
/// 目标目录可能还不存在，因此逐段比较路径而不是依赖 canonicalize。
fn is_within(dir: &Path, target: &Path) -> bool {
    let Ok(base) = dir.canonicalize() else { return false; };
    let base = base.components().collect::<Vec<_>>();
    let target = target.components().collect::<Vec<_>>();
    target.len() >= base.len() && target.iter().zip(base.iter()).all(|(a, b)| a == b)
}

/// 断言辅助：确保目标目录位于项目内（调用方在命令层校验）。
pub fn validate_dest(dir: &Path, dest: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(dest.trim());
    if p.as_os_str().is_empty() {
        return Err("请先选择本机诊断目录，再导出失败快照。".to_string());
    }
    for c in p.components() {
        if matches!(c, Component::RootDir | Component::Prefix(_) | Component::ParentDir) {
            return Err("诊断目录必须是项目内的相对路径；请不要填写系统绝对路径或 ..。".to_string());
        }
    }
    // macOS /var ↔ /private/var：先 canonicalize 基准目录再比较，否则会误判越界。
    let base = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let full = base.join(&p);
    if !is_within(&base, &full) {
        return Err("诊断目录必须在当前项目目录内；请重新选择项目内的目录。".to_string());
    }
    Ok(full)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verification::{FailureItem, FailureSnapshot, VerifyCheck};

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-repro-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn item(id: &str, cmd: &str) -> ReproFailureItem {
        ReproFailureItem {
            id: id.into(),
            label: id.into(),
            category: "test".into(),
            command: cmd.into(),
            message: "Expected: 3 / Received: 2".into(),
            dom_snippet: "<div class=\"err\">ui-error</div>".into(),
            screenshot: String::new(),
            saved_at: String::new(),
        }
    }

    #[test]
    fn sanitize_id_rejects_path_traversal() {
        assert_eq!(sanitize_id("ui-error"), "ui-error");
        assert_eq!(sanitize_id("../etc/passwd"), "etc-passwd");
        assert!(!sanitize_id("").is_empty());
    }

    #[test]
    fn save_load_roundtrip_keeps_items_and_dom_files() {
        let d = tmp();
        let snap = ReproSnapshot {
            project: "/tmp/demo".into(),
            summary: "1 项失败".into(),
            channel: "chat".into(),
            items: vec![item("ui-error", "")],
            ..Default::default()
        };
        let saved = save(&d, snap).unwrap();
        assert!(saved.local_only && !saved.updated_at.is_empty());
        let loaded = load(&d).unwrap();
        assert_eq!(loaded.items.len(), 1);
        assert_eq!(loaded.items[0].id, "ui-error");
        assert!(repro_dir(&d).join("item-ui-error.dom.html").is_file());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rerun_ids_skips_ui_error_with_human_note() {
        let snap = ReproSnapshot {
            items: vec![item("test", "npm test"), item("ui-error", "")],
            ..Default::default()
        };
        let (ids, note) = rerun_ids(&snap);
        assert_eq!(ids, vec!["test"]);
        assert!(note.contains("ui-error") && note.contains("不能作为重跑项"));
    }

    #[test]
    fn reproduce_steps_include_project_command_and_dom_path() {
        let d = tmp();
        let steps = reproduce_steps(&d, &item("test", "npm test"));
        assert!(steps[0].contains("cd "));
        assert!(steps.iter().any(|s| s == "npm test"));
        assert!(steps.iter().any(|s| s.contains("item-test.dom.html")));
    }

    #[test]
    fn screenshot_rejects_outside_paths_and_invalid_data() {
        let d = tmp();
        assert!(screenshot_path(&d, "../outside.png").is_none());
        assert!(screenshot_path(&d, "a/b.png").is_none());
        // 无效 base64 必须说人话，不落盘
        let err = save_screenshot(&d, "not-base64!").unwrap_err();
        assert!(err.contains("base64"));
        assert!(!repro_dir(&d).join("screenshot.png").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn from_verification_attaches_dom_and_screenshot() {
        let d = tmp();
        let check = VerifyCheck {
            id: "ui-error".into(), label: "页面脚本".into(), category: "ui".into(),
            command: "ui-smoke".into(), status: "fail".into(), exit_code: Some(1),
            timed_out: false, duration_ms: 10, output: "TypeError".into(), hint: "页面异常".into(),
        };
        let report = crate::verification::VerificationReport {
            project: "/tmp/demo".into(), project_type: "node".into(), project_type_label: "Node".into(),
            checks: vec![check], passed: 0, failed: 1, skipped: 0, ok: false, duration_ms: 10,
            ran_at: "2026-12-20 10:00:00".into(), summary: "1 项失败".into(), timeout_secs: 180,
        };
        crate::verification::save_report(&d, &report).unwrap();
        crate::verification::record_verification_outcome(&d, &report, "chat").unwrap();
        let snap = from_verification(&d, "chat", Some("<div>err</div>"), Some("screenshot.png")).unwrap();
        assert_eq!(snap.items[0].id, "ui-error");
        assert!(snap.items[0].dom_snippet.contains("<div>err</div>"));
        assert_eq!(snap.items[0].screenshot, "screenshot.png");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn export_dir_writes_local_only_bundle_without_touching_user_files() {
        let d = tmp();
        fs::write(d.join("用户文件.txt"), "不能删").unwrap();
        let snap = ReproSnapshot {
            project: "/tmp/demo".into(),
            summary: "1 项失败".into(),
            channel: "chat".into(),
            items: vec![item("test", "npm test")],
            ..Default::default()
        };
        save(&d, snap.clone()).unwrap();
        let dest = d.join("diag");
        let out = export_diagnostic_dir(&d, &dest, &snap).unwrap();
        assert!(out.join("snapshot.json").is_file());
        assert!(out.join("test.repro.txt").is_file());
        assert!(out.join("test.dom.html").is_file());
        assert!(fs::read_to_string(out.join("README.txt")).unwrap().contains("不上传"));
        assert_eq!(fs::read_to_string(d.join("用户文件.txt")).unwrap(), "不能删");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn redact_hides_secrets() {
        let out = redact("token=secret123 Authorization: Bearer abc.def file=/Users/alice/x");
        assert!(!out.contains("secret123"));
        assert!(!out.contains("abc.def"));
        assert!(!out.contains("/Users/alice"));
    }

    #[test]
    fn validate_dest_rejects_absolute_path() {
        let d = tmp();
        assert!(validate_dest(&d, "/tmp/out").is_err());
        let ok = validate_dest(&d, "diag/out").unwrap();
        assert!(ok.ends_with("diag/out"));
        let _ = fs::remove_dir_all(&d);
    }
}
