//! 项目流程检查点与一键恢复（全程本机，只写项目 `.forge/checkpoints/`，不删除用户文件）。
//!
//! 设计原则（对应项目硬性约定）：
//! 1. 关键流程节点（新建 / 导入 / 对话里程碑 / 原型版本 / UI 版本 / 验收完成）保存一份受管文件
//!    快照与索引，崩溃或误操作后可恢复到最近稳定状态；
//! 2. 每条检查点同时记录工具产物路径与当时的验收结论，方便从项目流程跳回工具流程；
//! 3. 恢复前自动把当前状态保存为「恢复前检查点」，避免二次丢失；
//! 4. 恢复只把快照里有的文件写回项目，**绝不删除快照外的任何用户文件**；
//! 5. 全部在本机完成：`.forge/checkpoints/index.json` + `.forge/checkpoints/snapshots/<id>/`，不上传。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 临时文件序号，避免同一秒内并发恢复 / 保存互相覆盖
static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

const CHECKPOINT_REL: &str = ".forge/checkpoints";
const INDEX_REL: &str = ".forge/checkpoints/index.json";
const SNAPSHOTS_REL: &str = ".forge/checkpoints/snapshots";
/// 最多保留多少份检查点（超出只清理应用自己的旧快照目录，不碰用户文件）
const MAX_CHECKPOINTS: usize = 40;
/// 单份快照最多复制多少文件 / 单文件大小 / 总大小，避免把大媒体复制进快照卡住界面
const MAX_SNAPSHOT_FILES: usize = 300;
const MAX_SNAPSHOT_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SNAPSHOT_TOTAL_BYTES: u64 = 60 * 1024 * 1024;
const MAX_ARTIFACTS: usize = 60;
const MAX_NOTE: usize = 400;
const MAX_NAME: usize = 80;

/// 纳入快照的受管目录（相对项目根）：原型 / 原型版本 / UI 设计稿 / 验收清单 / 验收与评审报告 / 配方。
const SNAPSHOT_DIRS: &[&str] = &[
    "prototype",
    ".forge/prototype",
    ".forge/ui",
    ".forge/checklist",
    ".forge/verify",
    ".forge/design-review",
    ".forge/recipes",
    ".forge/game-asset-previews",
];

/// 纳入快照的受管单文件。
const SNAPSHOT_FILES: &[&str] = &[
    ".forge/project.json",
    ".forge/product-spec.md",
    ".forge/game-design.md",
    ".forge/game-assets.json",
    ".forge/game-asset-library.json",
    ".forge/import-preflight.md",
    ".forge/import-preflight.json",
];

/// 目录遍历时跳过的名字（嵌套仓库 / 依赖 / 构建产物 / 系统垃圾文件）。
const SKIP_NAMES: &[&str] = &[".git", "node_modules", "target", "dist", "__pycache__", ".DS_Store"];

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn clip(value: &str, max: usize) -> String {
    let v = value.trim();
    let n = v.chars().count();
    if n <= max {
        return v.to_string();
    }
    let mut out: String = v.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn default_local_only() -> bool {
    true
}

/// 快照清单里单个文件：相对路径 + 字节数 + 内容哈希（用于对比与完整性判断）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointFileInfo {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub hash: String,
}

/// 检查点记录的工具 / 项目产物引用（原型、UI 设计稿、截图、验收报告或外部工具输出路径）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointArtifact {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub abs_path: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub exists: bool,
}

/// 检查点里的验收结论快照（来自验收清单或本地验收报告）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointAcceptance {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub passed: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub pending: usize,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub updated_at: String,
}

/// 一条检查点记录：流程节点 / 命名 / 快照文件清单 / 工具产物 / 验收结论。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub kind_label: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub files: Vec<CheckpointFileInfo>,
    #[serde(default)]
    pub file_count: usize,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub artifacts: Vec<CheckpointArtifact>,
    #[serde(default)]
    pub acceptance: CheckpointAcceptance,
    #[serde(default)]
    pub source: String,
}

/// 时间线完整视图（新检查点在前）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointState {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub checkpoints: Vec<CheckpointEntry>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub latest_id: String,
    #[serde(default)]
    pub latest_summary: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

/// 恢复结果：包含自动生成的「恢复前检查点」与恢复后最新时间线。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointRestore {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub restored_id: String,
    #[serde(default)]
    pub restored_name: String,
    #[serde(default)]
    pub pre_restore_id: String,
    #[serde(default)]
    pub restored_files: usize,
    #[serde(default)]
    pub skipped_files: usize,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub state: CheckpointState,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

/// 两个检查点之间的差异（文件增删改 + 产物 + 验收结论）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointCompare {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub from_id: String,
    #[serde(default)]
    pub to_id: String,
    #[serde(default)]
    pub from_name: String,
    #[serde(default)]
    pub to_name: String,
    #[serde(default)]
    pub added_files: Vec<String>,
    #[serde(default)]
    pub removed_files: Vec<String>,
    #[serde(default)]
    pub changed_files: Vec<String>,
    #[serde(default)]
    pub unchanged_count: usize,
    #[serde(default)]
    pub added_artifacts: Vec<String>,
    #[serde(default)]
    pub removed_artifacts: Vec<String>,
    #[serde(default)]
    pub from_acceptance: CheckpointAcceptance,
    #[serde(default)]
    pub to_acceptance: CheckpointAcceptance,
    #[serde(default)]
    pub acceptance_changed: bool,
    #[serde(default)]
    pub summary: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SnapshotManifest {
    #[serde(default)]
    id: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    files: Vec<CheckpointFileInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CheckpointIndex {
    #[serde(default)]
    project: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    entries: Vec<CheckpointEntry>,
}

fn index_path(dir: &Path) -> PathBuf {
    dir.join(INDEX_REL)
}

fn snapshot_dir(dir: &Path, id: &str) -> PathBuf {
    dir.join(SNAPSHOTS_REL).join(id)
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn next_checkpoint_id() -> String {
    let short = uuid::Uuid::new_v4().simple().to_string();
    format!(
        "cp-{}-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        &short[..8]
    )
}

fn hash_bytes(bytes: &[u8]) -> String {
    let mut hash: u64 = 1469598103934665603;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{:016x}", hash)
}

/// 归一相对路径：拒绝绝对路径、盘符、`..`、空字符与空路径。
fn sanitize_rel(raw: &str) -> Option<String> {
    let s = raw.trim().replace('\\', "/");
    if s.is_empty() || s.contains('\0') || s.starts_with('/') {
        return None;
    }
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in s.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn normalize_kind(raw: &str) -> (String, String) {
    let s = raw.trim().to_ascii_lowercase();
    let (key, label) = match s.as_str() {
        "create" | "new" | "project_create" | "project-create" => ("create", "新建项目"),
        "import" | "imported" | "import_done" | "import-done" => ("import", "导入完成"),
        "chat" | "chat_milestone" | "chat-milestone" | "milestone" => ("chat", "对话里程碑"),
        "prototype" | "proto" | "prototype_version" => ("prototype", "原型版本"),
        "assets" | "asset" | "asset_library" | "asset-library" | "asset_library_saved" => {
            ("assets", "美术资产")
        }
        "ui" | "ui_design" | "ui-design" | "ui_version" => ("ui", "UI 版本"),
        "acceptance" | "accept" | "verify" | "verification" => ("acceptance", "验收完成"),
        "pre-restore" | "pre_restore" | "restore-protect" | "restore_protect" => {
            ("pre-restore", "恢复前保护")
        }
        _ => ("manual", "手动检查点"),
    };
    (key.to_string(), label.to_string())
}

fn derive_artifact_kind(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.starts_with("prototype/") {
        "prototype"
    } else if lower.starts_with(".forge/ui/designs/") {
        "ui"
    } else if lower.starts_with(".forge/verify/")
        || lower.starts_with(".forge/design-review/")
        || (lower.starts_with(".forge/checklist/") && lower.ends_with(".json"))
    {
        "report"
    } else if lower.starts_with(".forge/game-asset") {
        "asset"
    } else if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
    {
        "screenshot"
    } else if lower.starts_with(".forge/tool")
        || lower.starts_with(".forge/blender")
        || lower.starts_with(".forge/sculta")
        || lower.starts_with(".forge/video")
    {
        "tool"
    } else {
        "file"
    }
}

fn normalize_artifact_kind(raw: &str, path: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "prototype" | "proto" => "prototype".to_string(),
        "asset" | "assets" | "asset-library" => "asset".to_string(),
        "ui" | "design" => "ui".to_string(),
        "screenshot" | "image" | "shot" => "screenshot".to_string(),
        "report" | "acceptance" | "verify" => "report".to_string(),
        "tool" | "artifact" | "tool-artifact" => "tool".to_string(),
        "file" => "file".to_string(),
        _ => derive_artifact_kind(path).to_string(),
    }
}

fn walk_dir(root: &Path, cur: &Path, set: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(cur) else {
        return;
    };
    let mut list: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    list.sort();
    for p in list {
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if SKIP_NAMES.contains(&name) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            walk_dir(root, &p, set);
        } else if meta.is_file() && meta.len() <= MAX_SNAPSHOT_FILE_BYTES {
            if let Ok(rel) = p.strip_prefix(root) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if let Some(safe) = sanitize_rel(&rel) {
                    set.insert(safe);
                }
            }
        }
    }
}

fn collect_snapshot_files(dir: &Path) -> Vec<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    for rel in SNAPSHOT_FILES {
        let p = dir.join(rel);
        if let Ok(meta) = fs::symlink_metadata(&p) {
            if meta.file_type().is_file() && meta.len() <= MAX_SNAPSHOT_FILE_BYTES {
                set.insert((*rel).to_string());
            }
        }
    }
    for root in SNAPSHOT_DIRS {
        let root_path = dir.join(root);
        let Ok(meta) = fs::symlink_metadata(&root_path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        walk_dir(dir, &root_path, &mut set);
    }
    let mut total: u64 = 0;
    let mut files: Vec<String> = Vec::new();
    for rel in set {
        if files.len() >= MAX_SNAPSHOT_FILES {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(dir.join(&rel)) else {
            continue;
        };
        if !meta.file_type().is_file() || meta.len() > MAX_SNAPSHOT_FILE_BYTES {
            continue;
        }
        if total.saturating_add(meta.len()) > MAX_SNAPSHOT_TOTAL_BYTES {
            continue;
        }
        total += meta.len();
        files.push(rel);
    }
    files
}

fn collect_acceptance(dir: &Path) -> CheckpointAcceptance {
    let checklist_path = dir.join(".forge/checklist/state.json");
    if let Ok(text) = fs::read_to_string(&checklist_path) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(items) = value.get("items").and_then(|i| i.as_array()) {
                if !items.is_empty() {
                    let total = items.len();
                    let status_of = |it: &serde_json::Value| {
                        it.get("status")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_ascii_lowercase()
                    };
                    let passed = items.iter().filter(|it| status_of(it) == "pass").count();
                    let failed = items.iter().filter(|it| status_of(it) == "fail").count();
                    let pending = total.saturating_sub(passed + failed);
                    let conclusion = if failed > 0 {
                        format!(
                            "{} 项未通过 · {} 项通过 · {} 项待验收",
                            failed, passed, pending
                        )
                    } else if pending > 0 {
                        format!("{} 项待验收 · {} 项通过", pending, passed)
                    } else {
                        format!("全部 {} 项验收通过", total)
                    };
                    return CheckpointAcceptance {
                        available: true,
                        conclusion,
                        source: "checklist".to_string(),
                        passed,
                        failed,
                        pending,
                        total,
                        updated_at: value
                            .get("updatedAt")
                            .and_then(|u| u.as_str())
                            .unwrap_or("")
                            .to_string(),
                    };
                }
            }
        }
    }
    if let Some(report) = crate::acceptance_report::load(dir) {
        let total = report.items.len();
        let passed = report.passed as usize;
        let failed = report.failed as usize;
        if total > 0 || passed + failed > 0 {
            return CheckpointAcceptance {
                available: true,
                conclusion: report.summary.clone(),
                source: "acceptance".to_string(),
                passed,
                failed,
                pending: report.skipped as usize,
                total,
                updated_at: report.ran_at.clone(),
            };
        }
    }
    CheckpointAcceptance::default()
}

fn sanitize_artifact(raw: &CheckpointArtifact, dir: &Path) -> Option<CheckpointArtifact> {
    let raw_path = raw.path.trim().replace('\\', "/");
    let raw_abs = raw.abs_path.trim().replace('\\', "/");
    let mut candidate = if raw_path.is_empty() {
        raw_abs.clone()
    } else {
        raw_path.clone()
    };
    if candidate.is_empty() || candidate.contains('\0') {
        return None;
    }
    let dir_norm = dir.to_string_lossy().replace('\\', "/");
    let dir_trim = dir_norm.trim_end_matches('/');
    let prefix = format!("{}/", dir_trim);
    if let Some(rest) = candidate.strip_prefix(&prefix) {
        candidate = rest.to_string();
    }
    let is_external_abs =
        candidate.starts_with('/') || (candidate.len() >= 2 && candidate.as_bytes()[1] == b':');
    if is_external_abs {
        let exists = Path::new(&candidate).is_file();
        let kind = normalize_artifact_kind(&raw.kind, &candidate);
        let label = if raw.label.trim().is_empty() {
            let name = candidate
                .rsplit('/')
                .next()
                .unwrap_or("artifact")
                .to_string();
            clip(&name, 120)
        } else {
            clip(raw.label.trim(), 120)
        };
        return Some(CheckpointArtifact {
            path: clip(&candidate, 260),
            abs_path: clip(&candidate, 520),
            kind,
            label,
            exists,
        });
    }
    let rel = sanitize_rel(&candidate)?;
    let p = dir.join(&rel);
    let kind = normalize_artifact_kind(&raw.kind, &rel);
    let label = if raw.label.trim().is_empty() {
        let name = rel.rsplit('/').next().unwrap_or("artifact").to_string();
        clip(&name, 120)
    } else {
        clip(raw.label.trim(), 120)
    };
    Some(CheckpointArtifact {
        path: rel.clone(),
        abs_path: p.to_string_lossy().to_string(),
        kind,
        label,
        exists: p.is_file(),
    })
}

fn collect_artifacts(dir: &Path, extra: Option<Vec<CheckpointArtifact>>) -> Vec<CheckpointArtifact> {
    let mut out: Vec<CheckpointArtifact> = Vec::new();
    for a in crate::checklist::scan_artifacts(dir) {
        if out.len() >= MAX_ARTIFACTS {
            break;
        }
        if a.exists && !out.iter().any(|x| x.path == a.path) {
            out.push(CheckpointArtifact {
                path: a.path.clone(),
                abs_path: a.abs_path,
                kind: normalize_artifact_kind(&a.kind, &a.path),
                label: if a.label.trim().is_empty() {
                    a.path.rsplit('/').next().unwrap_or("").to_string()
                } else {
                    a.label
                },
                exists: true,
            });
        }
    }
    for rel in [
        ".forge/verify/latest.json",
        ".forge/verify/acceptance.json",
        ".forge/design-review/latest.json",
    ] {
        let p = dir.join(rel);
        if p.is_file() && out.len() < MAX_ARTIFACTS && !out.iter().any(|x| x.path == rel) {
            out.push(CheckpointArtifact {
                path: rel.to_string(),
                abs_path: p.to_string_lossy().to_string(),
                kind: "report".to_string(),
                label: rel.rsplit('/').next().unwrap_or(rel).to_string(),
                exists: true,
            });
        }
    }
    let asset_lib = dir.join(".forge/game-asset-library.json");
    if asset_lib.is_file()
        && out.len() < MAX_ARTIFACTS
        && !out.iter().any(|x| x.path == ".forge/game-asset-library.json")
    {
        out.push(CheckpointArtifact {
            path: ".forge/game-asset-library.json".to_string(),
            abs_path: asset_lib.to_string_lossy().to_string(),
            kind: "asset".to_string(),
            label: "小游戏美术资产库".to_string(),
            exists: true,
        });
    }
    if let Some(extra) = extra {
        for raw in extra.into_iter().take(MAX_ARTIFACTS * 2) {
            if out.len() >= MAX_ARTIFACTS {
                break;
            }
            if let Some(item) = sanitize_artifact(&raw, dir) {
                if !out.iter().any(|x| x.path == item.path) {
                    out.push(item);
                }
            }
        }
    }
    out
}

fn build_summary(
    file_count: usize,
    size_bytes: u64,
    acceptance: &CheckpointAcceptance,
    artifact_count: usize,
) -> String {
    let size_text = if size_bytes >= 1024 * 1024 {
        format!("{:.1} MB", size_bytes as f64 / 1024.0 / 1024.0)
    } else if size_bytes >= 1024 {
        format!("{:.1} KB", size_bytes as f64 / 1024.0)
    } else {
        format!("{} B", size_bytes)
    };
    let acc = if acceptance.available {
        format!("验收：{}", acceptance.conclusion)
    } else {
        "尚未验收".to_string()
    };
    format!(
        "{} 个文件（{}）· {} · {} 个产物",
        file_count, size_text, acc, artifact_count
    )
}

fn acceptance_line(a: &CheckpointAcceptance) -> String {
    if a.available && !a.conclusion.trim().is_empty() {
        a.conclusion.clone()
    } else {
        "无验收结论".to_string()
    }
}

fn load_index(dir: &Path) -> Result<CheckpointIndex, String> {
    let path = index_path(dir);
    if !path.is_file() {
        return Ok(CheckpointIndex::default());
    }
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("读取检查点索引失败：{}；请检查项目 .forge/checkpoints 目录权限后重试。", e))?;
    if text.trim().is_empty() {
        return Ok(CheckpointIndex::default());
    }
    serde_json::from_str(&text).map_err(|e| {
        format!(
            "检查点索引文件损坏：{}；请备份或修复 .forge/checkpoints/index.json 后重试。",
            e
        )
    })
}

fn tmp_path_for(path: &Path) -> PathBuf {
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    name.push_str(&format!(".cp-tmp-{}-{}", std::process::id(), seq));
    path.with_file_name(name)
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录失败：{}；请检查项目目录权限后重试。", e))?;
    }
    let tmp = tmp_path_for(path);
    {
        let mut f = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)
            .map_err(|e| format!("创建临时文件失败：{}；请检查目录权限后重试。", e))?;
        f.write_all(bytes).and_then(|_| f.flush()).map_err(|e| {
            format!("写入文件失败：{}；请检查磁盘空间与目录权限后重试。", e)
        })?;
        let _ = f.sync_data();
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换文件失败：{}；请确认目标文件未被占用后重试。", e)
    })
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T, what: &str) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| format!("整理{}失败：{}；请重试。", what, e))?;
    write_bytes_atomic(path, text.as_bytes()).map_err(|e| format!("保存{}失败：{}", what, e))
}

fn state_from_index(project: &str, index: CheckpointIndex) -> CheckpointState {
    let total = index.entries.len();
    let latest_id = index.entries.first().map(|e| e.id.clone()).unwrap_or_default();
    let latest_summary = index
        .entries
        .first()
        .map(|e| e.summary.clone())
        .unwrap_or_default();
    CheckpointState {
        project: project.to_string(),
        checkpoints: index.entries,
        total,
        latest_id,
        latest_summary,
        local_only: true,
    }
}

/// 读取检查点时间线（不存在时返回空列表；不创建任何文件）。
pub fn load_state(dir: &Path, project: &str) -> Result<CheckpointState, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法读取检查点。请重新选择项目后重试。".into());
    }
    let index = load_index(dir)?;
    Ok(state_from_index(project, index))
}

/// 在关键流程节点创建检查点：复制受管文件到 `.forge/checkpoints/snapshots/<id>/` 并更新索引。
pub fn create_checkpoint(
    dir: &Path,
    project: &str,
    kind: &str,
    name: Option<&str>,
    note: Option<&str>,
    artifacts: Option<Vec<CheckpointArtifact>>,
) -> Result<CheckpointState, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法创建检查点。请重新选择项目后重试。".into());
    }
    let (kind_key, kind_label) = normalize_kind(kind);
    let created_at = now_iso();
    let mut index = load_index(dir)?;
    let id = next_checkpoint_id();
    let snap_dir = snapshot_dir(dir, &id);
    let files_dir = snap_dir.join("files");
    fs::create_dir_all(&files_dir).map_err(|e| {
        format!(
            "创建检查点目录失败：{}；请检查项目 .forge 目录权限后重试。",
            e
        )
    })?;

    let rels = collect_snapshot_files(dir);
    let mut infos: Vec<CheckpointFileInfo> = Vec::new();
    let mut total: u64 = 0;
    for rel in &rels {
        let src = dir.join(rel);
        let Ok(bytes) = fs::read(&src) else {
            continue;
        };
        let dest = files_dir.join(rel);
        if let Some(parent) = dest.parent() {
            if fs::create_dir_all(parent).is_err() {
                continue;
            }
        }
        if fs::write(&dest, &bytes).is_err() {
            continue;
        }
        total += bytes.len() as u64;
        infos.push(CheckpointFileInfo {
            path: rel.clone(),
            size_bytes: bytes.len() as u64,
            hash: hash_bytes(&bytes),
        });
    }
    let manifest = SnapshotManifest {
        id: id.clone(),
        created_at: created_at.clone(),
        files: infos.clone(),
    };
    if let Err(e) = write_json_atomic(&snap_dir.join("manifest.json"), &manifest, "检查点快照清单") {
        let _ = fs::remove_dir_all(&snap_dir);
        return Err(e);
    }

    let acceptance = collect_acceptance(dir);
    let artifact_list = collect_artifacts(dir, artifacts);
    let default_name = if kind_key == "pre-restore" {
        "恢复前检查点".to_string()
    } else {
        format!(
            "{} · {}",
            kind_label,
            chrono::Local::now().format("%m-%d %H:%M")
        )
    };
    let final_name = name
        .map(|s| clip(s, MAX_NAME))
        .filter(|s| !s.is_empty())
        .unwrap_or(default_name);
    let summary = build_summary(
        infos.len(),
        total,
        &acceptance,
        artifact_list.len(),
    );
    let source = if kind_key == "pre-restore" {
        "restore-protect"
    } else if name.is_some() {
        "manual"
    } else {
        "auto"
    };
    let entry = CheckpointEntry {
        id: id.clone(),
        name: final_name,
        kind: kind_key,
        kind_label,
        created_at,
        note: clip(note.unwrap_or("").trim(), MAX_NOTE),
        summary,
        files: infos,
        file_count: rels.len(),
        size_bytes: total,
        artifacts: artifact_list,
        acceptance,
        source: source.to_string(),
    };
    index.project = project.to_string();
    index.entries.insert(0, entry);
    let mut dropped: Vec<String> = Vec::new();
    if index.entries.len() > MAX_CHECKPOINTS {
        let extra = index.entries.split_off(MAX_CHECKPOINTS);
        dropped = extra.into_iter().map(|e| e.id).collect();
    }
    index.updated_at = now_iso();
    if let Err(e) = write_json_atomic(&index_path(dir), &index, "检查点索引") {
        let _ = fs::remove_dir_all(&snap_dir);
        return Err(e);
    }
    for old_id in dropped {
        if is_safe_id(&old_id) {
            let _ = fs::remove_dir_all(snapshot_dir(dir, &old_id));
        }
    }
    Ok(state_from_index(project, index))
}

/// 给检查点命名（只改显示名，不改快照与文件内容）。
pub fn rename_checkpoint(
    dir: &Path,
    project: &str,
    id: &str,
    name: &str,
) -> Result<CheckpointState, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法重命名检查点。请重新选择项目后重试。".into());
    }
    let clean = clip(name.trim(), MAX_NAME);
    if clean.is_empty() {
        return Err("检查点名称不能为空；请给这个节点起一个能认出它的名字。".into());
    }
    let mut index = load_index(dir)?;
    let key = id.trim();
    let entry = index
        .entries
        .iter_mut()
        .find(|e| e.id == key)
        .ok_or_else(|| "找不到这个检查点，可能已被清理；请点「刷新」后重试。".to_string())?;
    entry.name = clean;
    index.project = project.to_string();
    index.updated_at = now_iso();
    write_json_atomic(&index_path(dir), &index, "检查点索引")?;
    Ok(state_from_index(project, index))
}

/// 恢复到指定检查点：先自动保存「恢复前检查点」，再只把快照里的文件写回项目。
pub fn restore_checkpoint(dir: &Path, project: &str, id: &str) -> Result<CheckpointRestore, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法恢复检查点。请重新选择项目后重试。".into());
    }
    let index = load_index(dir)?;
    let key = id.trim();
    let target = index
        .entries
        .iter()
        .find(|e| e.id == key)
        .cloned()
        .ok_or_else(|| "找不到要恢复的检查点，可能已被清理；请刷新时间线后重试。".to_string())?;
    if !is_safe_id(&target.id) {
        return Err("检查点编号不合法，已拒绝恢复；请刷新时间线后重选。".into());
    }
    let snap_root = snapshot_dir(dir, &target.id);
    let manifest_text = fs::read_to_string(snap_root.join("manifest.json")).map_err(|e| {
        format!(
            "读取检查点「{}」的快照清单失败：{}；请确认 .forge/checkpoints/snapshots/{} 目录完整。",
            target.name, e, target.id
        )
    })?;
    let manifest: SnapshotManifest = serde_json::from_str(&manifest_text).map_err(|e| {
        format!(
            "检查点「{}」的快照清单损坏：{}；请选择其它检查点恢复。",
            target.name, e
        )
    })?;
    if manifest.id != target.id {
        return Err("检查点快照与索引不一致，已拒绝恢复；请刷新时间线后重试。".into());
    }

    // 恢复前先把当前状态存成「恢复前检查点」，避免二次丢失。
    let pre_state = create_checkpoint(
        dir,
        project,
        "pre-restore",
        Some("恢复前检查点"),
        Some(&format!("恢复到「{}」前自动保存的当前状态", target.name)),
        None,
    )?;
    let pre_id = pre_state
        .checkpoints
        .first()
        .map(|e| e.id.clone())
        .unwrap_or_default();

    let files_root = snap_root.join("files");
    let mut restored = 0usize;
    let mut skipped = 0usize;
    for f in &manifest.files {
        let Some(rel) = sanitize_rel(&f.path) else {
            skipped += 1;
            continue;
        };
        let src = files_root.join(&rel);
        let Ok(src_meta) = fs::symlink_metadata(&src) else {
            skipped += 1;
            continue;
        };
        if !src_meta.file_type().is_file() {
            skipped += 1;
            continue;
        }
        let Ok(bytes) = fs::read(&src) else {
            skipped += 1;
            continue;
        };
        let dest = dir.join(&rel);
        if write_bytes_atomic(&dest, &bytes).is_err() {
            skipped += 1;
            continue;
        }
        restored += 1;
    }
    if restored == 0 && !manifest.files.is_empty() {
        return Err(format!(
            "检查点「{}」的快照文件缺失，未能写回任何文件；当前状态已保存为「恢复前检查点」（{}）。",
            target.name, pre_id
        ));
    }

    let state = load_state(dir, project)?;
    let mut message = format!("已恢复到检查点「{}」：写回 {} 个文件", target.name, restored);
    if skipped > 0 {
        message.push_str(&format!("，跳过 {} 个缺失或无效条目", skipped));
    }
    message.push_str(&format!(
        "；恢复前状态已保存为「恢复前检查点」（{}），可随时切回。",
        pre_id
    ));
    Ok(CheckpointRestore {
        project: project.to_string(),
        restored_id: target.id,
        restored_name: target.name,
        pre_restore_id: pre_id,
        restored_files: restored,
        skipped_files: skipped,
        message,
        state,
        local_only: true,
    })
}

/// 对比两个检查点：文件新增 / 移除 / 修改、产物差异与验收结论变化。
pub fn compare_checkpoints(
    dir: &Path,
    project: &str,
    from_id: &str,
    to_id: &str,
) -> Result<CheckpointCompare, String> {
    if !dir.is_dir() {
        return Err("找不到项目目录，无法对比检查点。请重新选择项目后重试。".into());
    }
    let index = load_index(dir)?;
    let find = |id: &str| {
        index
            .entries
            .iter()
            .find(|e| e.id == id.trim())
            .cloned()
    };
    let from = find(from_id)
        .ok_or_else(|| "找不到作为对比基准的检查点；请刷新时间线后重新选择。".to_string())?;
    let to = find(to_id)
        .ok_or_else(|| "找不到要对比的检查点；请刷新时间线后重新选择。".to_string())?;

    let file_map = |e: &CheckpointEntry| -> BTreeMap<String, String> {
        e.files
            .iter()
            .map(|f| (f.path.clone(), f.hash.clone()))
            .collect()
    };
    let a = file_map(&from);
    let b = file_map(&to);
    let mut added_files: Vec<String> = Vec::new();
    let mut removed_files: Vec<String> = Vec::new();
    let mut changed_files: Vec<String> = Vec::new();
    let mut unchanged_count = 0usize;
    for (path, hash) in &b {
        match a.get(path) {
            None => added_files.push(path.clone()),
            Some(old) if old != hash => changed_files.push(path.clone()),
            Some(_) => unchanged_count += 1,
        }
    }
    for path in a.keys() {
        if !b.contains_key(path) {
            removed_files.push(path.clone());
        }
    }

    let art_set = |e: &CheckpointEntry| -> BTreeSet<String> {
        e.artifacts.iter().map(|x| x.path.clone()).collect()
    };
    let from_arts = art_set(&from);
    let to_arts = art_set(&to);
    let added_artifacts: Vec<String> = to_arts.difference(&from_arts).cloned().collect();
    let removed_artifacts: Vec<String> = from_arts.difference(&to_arts).cloned().collect();

    let acceptance_changed = from.acceptance.available != to.acceptance.available
        || from.acceptance.conclusion != to.acceptance.conclusion
        || from.acceptance.passed != to.acceptance.passed
        || from.acceptance.failed != to.acceptance.failed
        || from.acceptance.pending != to.acceptance.pending;
    let summary = format!(
        "「{}」→「{}」：新增 {} 个文件、修改 {} 个、移除 {} 个、未变 {} 个；验收：{} → {}",
        from.name,
        to.name,
        added_files.len(),
        changed_files.len(),
        removed_files.len(),
        unchanged_count,
        acceptance_line(&from.acceptance),
        acceptance_line(&to.acceptance)
    );

    Ok(CheckpointCompare {
        project: project.to_string(),
        from_id: from.id,
        to_id: to.id,
        from_name: from.name,
        to_name: to.name,
        added_files,
        removed_files,
        changed_files,
        unchanged_count,
        added_artifacts,
        removed_artifacts,
        from_acceptance: from.acceptance,
        to_acceptance: to.acceptance,
        acceptance_changed,
        summary,
        local_only: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_project(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-checkpoint-{}-{}",
            tag,
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(dir.join("prototype")).unwrap();
        fs::create_dir_all(dir.join(".forge/ui/designs")).unwrap();
        fs::create_dir_all(dir.join(".forge/checklist")).unwrap();
        fs::write(dir.join(".forge/project.json"), r#"{"name":"demo"}"#).unwrap();
        fs::write(
            dir.join("prototype/index.html"),
            "<html><body>首页 v1</body></html>",
        )
        .unwrap();
        fs::write(dir.join(".forge/ui/designs/home.html"), "<html>设计稿</html>").unwrap();
        fs::write(
            dir.join(".forge/checklist/state.json"),
            json!({
                "updatedAt": "2026-12-21 10:00:00",
                "items": [
                    { "id": "cl-1", "title": "布局", "status": "pass" },
                    { "id": "cl-2", "title": "交互", "status": "fail" },
                    { "id": "cl-3", "title": "资产", "status": "pending" }
                ]
            })
            .to_string(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn create_checkpoint_snapshots_files_and_records_acceptance_and_artifacts() {
        let dir = temp_project("create");
        let state = create_checkpoint(
            &dir,
            "demo",
            "chat",
            None,
            Some("完成第一轮对话"),
            Some(vec![CheckpointArtifact {
                path: "/Users/demo/Downloads/ForgeSculta/model.glb".into(),
                kind: "tool".into(),
                label: "model.glb".into(),
                ..Default::default()
            }]),
        )
        .unwrap();
        assert_eq!(state.total, 1);
        let entry = &state.checkpoints[0];
        assert!(entry.id.starts_with("cp-"));
        assert_eq!(entry.kind, "chat");
        assert_eq!(entry.kind_label, "对话里程碑");
        assert!(entry.file_count >= 4);
        assert!(entry.files.iter().any(|f| f.path == "prototype/index.html"));
        assert!(entry.files.iter().any(|f| f.path == ".forge/project.json"));
        assert!(entry.files.iter().any(|f| f.path == ".forge/ui/designs/home.html"));
        assert!(entry.acceptance.available);
        assert_eq!(entry.acceptance.source, "checklist");
        assert_eq!(entry.acceptance.passed, 1);
        assert_eq!(entry.acceptance.failed, 1);
        assert_eq!(entry.acceptance.pending, 1);
        assert!(entry.acceptance.conclusion.contains("1 项未通过"));
        assert!(entry.artifacts.iter().any(|a| a.path == "prototype/index.html"));
        assert!(entry.artifacts.iter().any(|a| a.path == ".forge/ui/designs/home.html"));
        assert!(entry
            .artifacts
            .iter()
            .any(|a| a.path == "/Users/demo/Downloads/ForgeSculta/model.glb"
                && a.kind == "tool"
                && a.label == "model.glb"));
        // 快照目录里有真实文件与清单
        let snap = snapshot_dir(&dir, &entry.id);
        assert!(snap.join("manifest.json").is_file());
        assert_eq!(
            fs::read_to_string(snap.join("files/prototype/index.html")).unwrap(),
            "<html><body>首页 v1</body></html>"
        );
        // 重新读取索引一致（不创建任何文件）
        let loaded = load_state(&dir, "demo").unwrap();
        assert_eq!(loaded.total, 1);
        assert_eq!(loaded.latest_id, entry.id);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn create_checkpoint_default_names_and_pre_restore_kind() {
        let dir = temp_project("names");
        let st = create_checkpoint(&dir, "demo", "prototype", None, None, None).unwrap();
        assert_eq!(st.checkpoints[0].kind, "prototype");
        assert_eq!(st.checkpoints[0].kind_label, "原型版本");
        assert!(st.checkpoints[0].name.starts_with("原型版本 · "));
        let st2 = create_checkpoint(&dir, "demo", "pre-restore", None, None, None).unwrap();
        assert_eq!(st2.total, 2);
        assert_eq!(st2.checkpoints[0].kind, "pre-restore");
        assert_eq!(st2.checkpoints[0].name, "恢复前检查点");
        assert_eq!(st2.checkpoints[0].source, "restore-protect");
        // 未知节点归为手动检查点，不报错
        let st3 = create_checkpoint(&dir, "demo", "whatever", None, None, None).unwrap();
        assert_eq!(st3.checkpoints[0].kind, "manual");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rename_persists_and_compare_reports_file_and_acceptance_changes() {
        let dir = temp_project("compare");
        let first = create_checkpoint(&dir, "demo", "create", Some("初始"), None, None).unwrap();
        let first_id = first.checkpoints[0].id.clone();
        // 改名
        let renamed = rename_checkpoint(&dir, "demo", &first_id, "初始骨架").unwrap();
        assert_eq!(renamed.checkpoints[0].name, "初始骨架");
        assert!(rename_checkpoint(&dir, "demo", &first_id, "   ").is_err());
        assert!(rename_checkpoint(&dir, "demo", "cp-missing", "x").is_err());

        // 修改现有文件 + 新增文件 + 验收清单全部通过
        fs::write(
            dir.join("prototype/index.html"),
            "<html><body>首页 v2</body></html>",
        )
        .unwrap();
        fs::write(dir.join("prototype/about.html"), "<html>about</html>").unwrap();
        fs::write(
            dir.join(".forge/checklist/state.json"),
            json!({
                "updatedAt": "2026-12-21 10:05:00",
                "items": [
                    { "id": "cl-1", "title": "布局", "status": "pass" },
                    { "id": "cl-2", "title": "交互", "status": "pass" }
                ]
            })
            .to_string(),
        )
        .unwrap();
        let second = create_checkpoint(&dir, "demo", "ui", Some("第二轮"), None, None).unwrap();
        let second_id = second.checkpoints[0].id.clone();

        let cmp = compare_checkpoints(&dir, "demo", &first_id, &second_id).unwrap();
        assert_eq!(cmp.from_name, "初始骨架");
        assert_eq!(cmp.to_name, "第二轮");
        assert!(cmp.changed_files.iter().any(|p| p == "prototype/index.html"));
        assert!(cmp.added_files.iter().any(|p| p == "prototype/about.html"));
        assert!(cmp
            .changed_files
            .iter()
            .any(|p| p == ".forge/checklist/state.json"));
        assert!(cmp.unchanged_count >= 1);
        assert!(cmp.acceptance_changed);
        assert!(cmp.from_acceptance.conclusion.contains("未通过"));
        assert!(cmp.to_acceptance.conclusion.contains("全部 2 项验收通过"));
        assert!(cmp.summary.contains("修改 1 个") || cmp.summary.contains("修改 2 个"));
        assert!(cmp.summary.contains("全部 2 项验收通过"));
        assert!(compare_checkpoints(&dir, "demo", &first_id, "cp-missing").is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restore_saves_pre_restore_checkpoint_and_never_deletes_extra_files() {
        let dir = temp_project("restore");
        let cp = create_checkpoint(&dir, "demo", "prototype", Some("稳定版"), None, None).unwrap();
        let cp_id = cp.checkpoints[0].id.clone();
        // 之后误操作：改坏原型、新增页面、加一个用户文件
        fs::write(dir.join("prototype/index.html"), "<html><body>误改坏了</body></html>")
            .unwrap();
        fs::write(dir.join("prototype/extra.html"), "<html>后来新增</html>").unwrap();
        fs::write(dir.join("notes-user.txt"), "用户自己的文件").unwrap();
        // 同期也改坏验收清单
        fs::write(
            dir.join(".forge/checklist/state.json"),
            json!({ "items": [ { "id": "cl-1", "status": "fail" } ] }).to_string(),
        )
        .unwrap();

        let res = restore_checkpoint(&dir, "demo", &cp_id).unwrap();
        assert_eq!(res.restored_id, cp_id);
        assert_eq!(res.restored_name, "稳定版");
        assert!(res.restored_files >= 4);
        assert_eq!(
            fs::read_to_string(dir.join("prototype/index.html")).unwrap(),
            "<html><body>首页 v1</body></html>",
            "原型应回到检查点内容"
        );
        assert!(fs::read_to_string(dir.join(".forge/checklist/state.json"))
            .unwrap()
            .contains("pending"));
        // 绝不删除用户文件或检查点之后新建的文件
        assert!(dir.join("prototype/extra.html").is_file());
        assert_eq!(
            fs::read_to_string(dir.join("notes-user.txt")).unwrap(),
            "用户自己的文件"
        );
        // 恢复前自动保存了「恢复前检查点」，内容包含误改后的状态
        assert!(!res.pre_restore_id.is_empty());
        let pre = res
            .state
            .checkpoints
            .iter()
            .find(|e| e.id == res.pre_restore_id)
            .unwrap();
        assert_eq!(pre.kind, "pre-restore");
        assert_eq!(pre.name, "恢复前检查点");
        assert!(pre.note.contains("稳定版"));
        let pre_snap = snapshot_dir(&dir, &res.pre_restore_id);
        assert_eq!(
            fs::read_to_string(pre_snap.join("files/prototype/index.html")).unwrap(),
            "<html><body>误改坏了</body></html>",
            "恢复前检查点必须保存恢复前（误改后）的状态"
        );
        assert_eq!(res.state.total, 2);
        assert!(restore_checkpoint(&dir, "demo", "cp-missing").is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restore_skips_unsafe_manifest_paths_and_handles_missing_snapshot_files() {
        let dir = temp_project("unsafe");
        let outside = dir.parent().unwrap().join(format!(
            "forge-checkpoint-outside-{}.txt",
            uuid::Uuid::new_v4()
        ));
        fs::write(&outside, "outside").unwrap();
        let cp = create_checkpoint(&dir, "demo", "manual", Some("快照"), None, None).unwrap();
        let cp_id = cp.checkpoints[0].id.clone();
        // 篡改快照清单：插入越界路径与缺失文件
        let manifest_path = snapshot_dir(&dir, &cp_id).join("manifest.json");
        let mut manifest: SnapshotManifest =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let outside_rel = format!("../{}", outside.file_name().unwrap().to_string_lossy());
        manifest.files.push(CheckpointFileInfo {
            path: outside_rel,
            size_bytes: 7,
            hash: String::new(),
        });
        manifest.files.push(CheckpointFileInfo {
            path: "prototype/missing.html".into(),
            size_bytes: 1,
            hash: String::new(),
        });
        fs::write(&manifest_path, serde_json::to_string_pretty(&manifest).unwrap()).unwrap();

        fs::write(dir.join("prototype/index.html"), "changed").unwrap();
        let res = restore_checkpoint(&dir, "demo", &cp_id).unwrap();
        assert_eq!(res.skipped_files, 2, "越界路径与缺失文件都必须跳过");
        assert_eq!(
            fs::read_to_string(dir.join("prototype/index.html")).unwrap(),
            "<html><body>首页 v1</body></html>"
        );
        assert_eq!(fs::read_to_string(&outside).unwrap(), "outside", "项目外文件绝不能被改写");
        assert!(sanitize_rel("../x").is_none());
        assert!(sanitize_rel("/etc/passwd").is_none());
        assert!(sanitize_rel("C:/Windows/x").is_none());
        let _ = fs::remove_file(&outside);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn create_checkpoint_snapshots_and_restores_asset_library_and_previews() {
        let dir = temp_project("assets");
        fs::create_dir_all(dir.join(".forge/game-asset-previews")).unwrap();
        fs::write(
            dir.join(".forge/game-asset-library.json"),
            r#"{"version":1,"style":{"presetId":"editorial"},"assets":[]}"#,
        )
        .unwrap();
        fs::write(
            dir.join(".forge/game-asset-previews/gen-character-hero.svg"),
            "<svg viewBox=\"0 0 320 200\"><title>主角</title></svg>",
        )
        .unwrap();
        let cp = create_checkpoint(&dir, "demo", "assets", Some("资产确认"), None, None).unwrap();
        let entry = &cp.checkpoints[0];
        assert_eq!(entry.kind, "assets");
        assert_eq!(entry.kind_label, "美术资产");
        assert!(entry
            .files
            .iter()
            .any(|f| f.path == ".forge/game-asset-library.json"));
        assert!(entry
            .files
            .iter()
            .any(|f| f.path == ".forge/game-asset-previews/gen-character-hero.svg"));
        assert!(entry.artifacts.iter().any(|a| a.path == ".forge/game-asset-library.json"
            && a.kind == "asset"));

        // 误改资产库后恢复：文件内容回到检查点，且不删除额外用户文件
        fs::write(
            dir.join(".forge/game-asset-library.json"),
            r#"{"version":1,"style":null,"assets":[]}"#,
        )
        .unwrap();
        fs::write(dir.join("user-note.txt"), "保留").unwrap();
        let restored = restore_checkpoint(&dir, "demo", &entry.id).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(".forge/game-asset-library.json")).unwrap(),
            r#"{"version":1,"style":{"presetId":"editorial"},"assets":[]}"#
        );
        assert!(dir
            .join(".forge/game-asset-previews/gen-character-hero.svg")
            .is_file());
        assert_eq!(
            fs::read_to_string(dir.join("user-note.txt")).unwrap(),
            "保留"
        );
        assert!(!restored.pre_restore_id.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

}
