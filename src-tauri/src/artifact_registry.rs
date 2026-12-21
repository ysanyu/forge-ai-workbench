//! 工具产物本地清单与复核索引（v2.33.105）。
//!
//! 在工具导出后登记「来源路径 / 工具名 / 参数 / 时间 / 校验和 / 质量状态」，
//! 并生成目录内的可读 `manifest.json`（已有 Forge 清单则沿用其文件明细，
//! 不覆盖用户手写文件）。复核面板按项目 / 时间 / 状态筛选，复用
//! `artifact_manifest` 的质检结论与 `artifact_qa` 的缺口待办。
//!
//! 硬性边界：纯本机、不联网、不新增依赖；只写应用配置目录的索引与产物目录内
//! Forge 自己生成的清单；绝不删除用户文件；输出文本由前端 `esc()` 渲染。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::Manager;

use crate::artifact_manifest::{
    build_manifest, load_manifest, verify_manifest, ArtifactManifest, ManifestOptions, VerifyReport,
};
use crate::artifact_qa::{inspect, InspectInput, QaView};

const INDEX_NAME: &str = "artifact-registry.json";
const GENERATOR: &str = "forge-artifact-registry/1";
const MAX_INDEX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_RECORDS: usize = 300;
const MAX_PARAMS_CHARS: usize = 4000;
const MAX_LABEL_CHARS: usize = 120;

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 一条登记记录：一条记录对应一次工具导出（一个目录）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RegistryRecord {
    /// 稳定 id：基于「项目 + 产物目录」生成，重复登记幂等。
    pub id: String,
    pub project: String,
    /// 来源路径：产物所在目录（用户选择的本机路径或项目内相对路径）。
    pub source_path: String,
    /// 工具名：video | blender | sculta | up | radar | other。
    pub tool: String,
    pub tool_label: String,
    /// 导出参数：工具页的关键输入，长度受控。
    pub params: String,
    pub created_at: String,
    pub updated_at: String,
    /// 目录内 manifest.json 的本地校验和（SHA-256）。
    pub manifest_sha256: String,
    pub file_count: usize,
    pub quality_status: String,
    pub quality_headline: String,
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RegistryIndex {
    pub generator: String,
    pub version: u32,
    pub updated_at: String,
    pub records: Vec<RegistryRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RegisterInput {
    pub project: String,
    /// 产物目录（绝对路径或项目内相对路径）。
    pub dir: String,
    pub tool: String,
    pub params: String,
    pub label: Option<String>,
    pub recursive: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFilter {
    pub project: Option<String>,
    pub tool: Option<String>,
    pub status: Option<String>,
    /// 只保留该时间点之后登记的记录（ISO `YYYY-MM-DD HH:MM:SS`，可只给日期）。
    pub since: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSummary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub pending: usize,
    pub headline: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReviewView {
    pub records: Vec<RegistryRecord>,
    pub summary: ReviewSummary,
    pub index_path: String,
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDetail {
    pub record: RegistryRecord,
    pub manifest: Option<ArtifactManifest>,
    pub report: Option<VerifyReport>,
    pub qa: Option<QaView>,
    pub manifest_path: String,
}

/// 一键回到工具重跑的上下文：只预填，不自动发送、不联网。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RerunContext {
    pub tool: String,
    pub tool_page: String,
    pub prompt: String,
    pub dir: String,
}

impl RegistryIndex {
    pub fn is_forge_generated(&self) -> bool {
        self.generator == GENERATOR
    }

    pub fn empty() -> Self {
        Self {
            generator: GENERATOR.to_string(),
            version: 1,
            ..Default::default()
        }
    }
}

pub fn index_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| {
        format!("找不到本机应用配置目录：{}。请确认 Forge 有本机配置目录的写入权限。", e)
    })?;
    Ok(dir.join(INDEX_NAME))
}

pub fn load_index(path: &Path) -> Result<RegistryIndex, String> {
    if !path.exists() {
        return Ok(RegistryIndex::empty());
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("读取产物索引失败（{}）：{}。请检查文件权限。", path.display(), e))?;
    if meta.len() > MAX_INDEX_BYTES {
        return Err(format!("产物索引超过 4 MB（{}）：请备份后移走旧索引再试，Forge 不会动你的其它文件。", path.display()));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("读取产物索引失败（{}）：{}。请检查文件编码。", path.display(), e))?;
    let index: RegistryIndex = serde_json::from_str(&text).map_err(|e| {
        format!("产物索引格式不对（{}）：{}。请备份该文件后重试；Forge 不会覆盖看不懂的索引。", path.display(), e)
    })?;
    if !index.is_forge_generated() {
        return Err(format!("产物索引不是 Forge 生成的：{}。为免覆盖你的文件，Forge 拒绝写入。", path.display()));
    }
    Ok(index)
}

pub fn save_index(path: &Path, index: &RegistryIndex) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!("创建本机配置目录失败（{}）：{}。请检查磁盘权限。", parent.display(), e)
        })?;
    }
    let text = serde_json::to_string_pretty(index)
        .map_err(|e| format!("整理产物索引失败：{}。", e))?;
    // 先写临时文件再原子替换，避免中途退出留下半截索引；只碰 Forge 自己的索引。
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| {
        format!("写入产物索引失败（{}）：{}。请检查本机配置目录是否可写。", tmp.display(), e)
    })?;
    std::fs::rename(&tmp, path).map_err(|e| {
        format!("保存产物索引失败（{}）：{}。旧索引仍保留，产物文件未被改动。", path.display(), e)
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// 规范化路径字符串：保留原文用于展示，用 canonicalize 后的值做幂等键。
fn canonical_string(raw: &str) -> String {
    let p = PathBuf::from(raw.trim());
    let canonical = p.canonicalize().unwrap_or_else(|_| p.clone());
    canonical.to_string_lossy().replace('\\', "/").to_ascii_lowercase()
}

pub fn stable_id(project: &str, dir: &str) -> String {
    let seed = format!("{}|{}", project.trim(), canonical_string(dir));
    let hash = crate::artifact_manifest::sha256_text(seed.as_bytes());
    hash[..16].to_string()
}

fn clamp(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for (i, ch) in text.trim().chars().enumerate() {
        if i >= limit {
            out.push_str(" …（已截断）");
            break;
        }
        out.push(ch);
    }
    out
}

pub fn normalize_tool(raw: &str) -> &'static str {
    let compact = raw.trim().to_ascii_lowercase().replace(['-', '_'], "");
    match compact.as_str() {
        "video" | "shortvideo" | "短视频" => "video",
        "blender" | "blender3d" => "blender",
        "sculta" | "sculta3d" => "sculta",
        "up" | "upcreator" | "creator" | "up主" => "up",
        "radar" | "sniff" | "嗅探" => "radar",
        _ => "other",
    }
}

pub fn tool_label(tool: &str) -> &'static str {
    match normalize_tool(tool) {
        "blender" => "Blender",
        "sculta" => "Sculta",
        "up" => "UP 主",
        "radar" => "嗅探",
        "video" => "短视频",
        _ => "其它工具",
    }
}

/// 目录内 manifest.json 的 SHA-256；清单不存在时为空串。
pub fn manifest_hash(root: &Path) -> Result<String, String> {
    let path = root.join("manifest.json");
    if !path.is_file() {
        return Ok(String::new());
    }
    let bytes = std::fs::read(&path).map_err(|e| {
        format!("读取目录内 manifest.json 失败（{}）：{}。请检查文件权限。", path.display(), e)
    })?;
    Ok(crate::artifact_manifest::sha256_text(&bytes))
}

/// 纯函数登记：同一项目 + 目录重复调用只更新时间 / 参数 / 状态，不新增条目。
pub fn upsert(index: &mut RegistryIndex, mut record: RegistryRecord, now: String) -> RegistryRecord {
    if let Some(old) = index.records.iter_mut().find(|r| r.id == record.id) {
        record.created_at.clone_from(&old.created_at);
        *old = record.clone();
    } else {
        index.records.insert(0, record.clone());
        index.records.truncate(MAX_RECORDS);
    }
    index.updated_at = now;
    record
}

/// 纯函数筛选，供命令层与单测共用。
pub fn filter_records(index: &RegistryIndex, filter: &ReviewFilter) -> ReviewView {
    let mut records = index.records.clone();
    if let Some(project) = filter.project.as_deref().filter(|s| !s.trim().is_empty()) {
        records.retain(|r| r.project == project.trim());
    }
    if let Some(tool) = filter.tool.as_deref().filter(|s| !s.trim().is_empty()) {
        records.retain(|r| r.tool == normalize_tool(tool));
    }
    if let Some(status) = filter.status.as_deref().filter(|s| !s.trim().is_empty()) {
        records.retain(|r| r.quality_status == status.trim());
    }
    if let Some(since) = filter.since.as_deref().filter(|s| !s.trim().is_empty()) {
        records.retain(|r| r.updated_at.as_str() >= since.trim());
    }
    records.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    let (total, passed, failed) = summarize(&records);
    let limit = filter.limit.unwrap_or(MAX_RECORDS).clamp(1, MAX_RECORDS);
    records.truncate(limit);
    ReviewView {
        records,
        summary: summary_metadata(total, passed, failed),
        index_path: String::new(),
        local_only: true,
    }
}

fn summarize(records: &[RegistryRecord]) -> (usize, usize, usize) {
    let total = records.len();
    let passed = records.iter().filter(|r| r.quality_status == "通过").count();
    let failed = records.iter().filter(|r| r.quality_status == "未通过").count();
    (total, passed, failed)
}

fn summary_metadata(total: usize, passed: usize, failed: usize) -> ReviewSummary {
    ReviewSummary {
        total,
        passed,
        failed,
        pending: total.saturating_sub(passed + failed),
        headline: format!("共 {} 条登记：通过 {} / 未通过 {} / 待质检 {}", total, passed, failed, total.saturating_sub(passed + failed)),
    }
}

/// 登记一次导出：命令层负责解析目录，这里负责清单 / 校验和 / 质量状态。
pub fn register_at(
    index_file: &Path,
    root: &Path,
    input: &RegisterInput,
    resolve_root: impl Fn(&str, &str) -> Result<PathBuf, String>,
) -> Result<RegistryRecord, String> {
    let resolved = resolve_root(&input.project, &input.dir)?;
    if !resolved.is_dir() {
        return Err(format!("产物目录不存在或不是文件夹：{}。请先完成工具导出，或重新选择目录。", resolved.display()));
    }
    let tool = normalize_tool(&input.tool);
    let options = ManifestOptions {
        label: clamp(input.label.as_deref().unwrap_or(""), MAX_LABEL_CHARS),
        recursive: input.recursive.unwrap_or(true),
    };
    // 没有清单才生成；已有 Forge 清单或用户手写清单都不覆盖。
    // 生成失败也要继续登记，状态写「待质检」并在摘要里说明原因。
    let mut manifest_note = String::new();
    if load_manifest(root, None).ok().flatten().is_none() {
        if let Err(e) = build_manifest(root, &options) {
            manifest_note = format!("本机清单生成未完成：{}", e);
        }
    }
    let mut file_count = 0usize;
    let mut quality_status = "待质检".to_string();
    let mut quality_headline = "已登记，尚未运行本地质检。".to_string();
    if let Ok(Some((_, m))) = load_manifest(root, None) {
        file_count = m.files.len();
        match verify_manifest(root, None) {
            Ok(report) => {
                quality_status = if report.ok { "通过".into() } else { "未通过".into() };
                quality_headline = report.headline.clone();
            }
            Err(e) => quality_headline = format!("本地质检未完成：{}", e),
        }
    } else if !manifest_note.is_empty() {
        quality_headline = manifest_note;
    }
    let now = now_iso();
    let record = RegistryRecord {
        id: stable_id(&input.project, &input.dir),
        project: input.project.clone(),
        source_path: input.dir.trim().to_string(),
        tool: tool.to_string(),
        tool_label: tool_label(tool).to_string(),
        params: clamp(&input.params, MAX_PARAMS_CHARS),
        created_at: now.clone(),
        updated_at: now.clone(),
        manifest_sha256: manifest_hash(root)?,
        file_count,
        quality_status,
        quality_headline,
        local_only: true,
    };
    let mut index = load_index(index_file)?;
    let record = upsert(&mut index, record, now);
    save_index(index_file, &index)?;
    Ok(record)
}

/// 复核详情：清单 + 质检报告 + 产物质检中心摘要，全部只读本机文件。
pub fn detail_at(
    index_file: &Path,
    id: &str,
    root: &Path,
) -> Result<ReviewDetail, String> {
    let index = load_index(index_file)?;
    let record = index.records.iter().find(|r| r.id == id).cloned()
        .ok_or_else(|| format!("找不到这条产物登记（id={}）。请刷新复核列表后重试。", id))?;
    let loaded = load_manifest(root, None)?;
    let (manifest_path, manifest) = loaded
        .map(|(p, m)| (p.to_string_lossy().to_string(), Some(m)))
        .unwrap_or_else(|| (root.join("manifest.json").to_string_lossy().to_string(), None));
    let report = if manifest.is_some() { verify_manifest(root, None).ok() } else { None };
    let qa = inspect(root, &InspectInput {
        tool: record.tool.clone(),
        dir: record.source_path.clone(),
        ..Default::default()
    }).ok();
    Ok(ReviewDetail {
        record,
        manifest,
        report,
        qa,
        manifest_path,
    })
}

pub fn rerun(record: &RegistryRecord, issues: &[String]) -> RerunContext {
    let page = match record.tool.as_str() {
        "blender" => "blender",
        "sculta" => "sculta",
        "up" => "creator",
        "radar" => "radar",
        _ => "video",
    };
    let mut prompt = format!(
        "请在 Forge 的「{}」工具里针对本机产物目录 {} 重新导出。\n上次导出参数：{}\n质检结论：{}",
        record.tool_label,
        record.source_path,
        if record.params.trim().is_empty() { "（未记录）".into() } else { record.params.clone() },
        if record.quality_headline.trim().is_empty() { "（尚未质检）".into() } else { record.quality_headline.clone() },
    );
    for issue in issues.iter().take(12) {
        let one = issue.trim();
        if !one.is_empty() {
            prompt.push_str("\n- ");
            prompt.push_str(&clamp(one, MAX_LABEL_CHARS));
        }
    }
    prompt.push_str("\n只在本机操作，不要上传任何内容；完成后告诉我新的产物目录。");
    RerunContext {
        tool: record.tool.clone(),
        tool_page: page.to_string(),
        prompt,
        dir: record.source_path.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-registry-{}-{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn resolver(r: PathBuf) -> impl Fn(&str, &str) -> Result<PathBuf, String> {
        move |_project, _dir| Ok(r.clone())
    }

    fn input(dir: &str, tool: &str, params: &str) -> RegisterInput {
        RegisterInput {
            project: "项目甲".into(),
            dir: dir.into(),
            tool: tool.into(),
            params: params.into(),
            label: Some("测试产物".into()),
            recursive: Some(true),
        }
    }

    fn record(id: &str, project: &str, status: &str, updated_at: &str) -> RegistryRecord {
        RegistryRecord {
            id: id.into(),
            project: project.into(),
            quality_status: status.into(),
            updated_at: updated_at.into(),
            ..Default::default()
        }
    }

    #[test]
    fn duplicate_register_is_idempotent_and_params_update() {
        let dir = root("dup");
        let index_file = dir.join(INDEX_NAME);
        let exports = dir.join("导出 目录");
        std::fs::create_dir_all(&exports).unwrap();
        std::fs::write(exports.join("frame.png"), b"png").unwrap();
        let resolve = resolver(exports.clone());
        let a = register_at(&index_file, &exports, &input(&exports.to_string_lossy(), "blender", "samples=16"), &resolve).unwrap();
        let b = register_at(&index_file, &exports, &input(&exports.to_string_lossy(), "blender", "samples=64"), &resolve).unwrap();
        assert_eq!(a.id, b.id, "同一项目 + 目录必须命中同一条登记");
        assert_eq!(a.created_at, b.created_at);
        let index = load_index(&index_file).unwrap();
        assert_eq!(index.records.len(), 1);
        assert_eq!(index.records[0].params, "samples=64");
        assert_eq!(b.tool, "blender");
        assert_eq!(b.tool_label, "Blender");
        assert_eq!(b.manifest_sha256.len(), 64, "目录内清单必须写入且计算校验和");
        assert_eq!(b.quality_status, "通过");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_file_and_hash_mismatch_update_quality_status() {
        let dir = root("verify");
        let index_file = dir.join(INDEX_NAME);
        let exports = dir.join("产物");
        std::fs::create_dir_all(&exports).unwrap();
        let file = exports.join("clip.mp4");
        std::fs::write(&file, b"original").unwrap();
        let resolve = resolver(exports.clone());
        register_at(&index_file, &exports, &input(&exports.to_string_lossy(), "video", "fps=30"), &resolve).unwrap();
        std::fs::remove_file(&file).unwrap();
        let missing = register_at(&index_file, &exports, &input(&exports.to_string_lossy(), "video", "fps=30"), &resolve).unwrap();
        assert_eq!(missing.quality_status, "未通过");
        assert!(missing.quality_headline.contains("缺失"), "{}", missing.quality_headline);
        std::fs::write(&file, b"changed").unwrap();
        let mismatch = register_at(&index_file, &exports, &input(&exports.to_string_lossy(), "video", "fps=30"), &resolve).unwrap();
        assert_eq!(mismatch.quality_status, "未通过");
        assert!(mismatch.quality_headline.contains("损坏"), "{}", mismatch.quality_headline);
        assert_eq!(load_index(&index_file).unwrap().records.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn filter_by_project_status_tool_and_since() {
        let dir = root("filter");
        let mut index = RegistryIndex::empty();
        let now = now_iso();
        index.records.push(record("a", "项目甲", "通过", &now));
        let mut b = record("b", "项目乙", "未通过", &now);
        b.tool = "blender".into();
        b.updated_at = "2020-12-20 10:00:00".into();
        index.records.push(b);
        let by_project = filter_records(&index, &ReviewFilter { project: Some("项目甲".into()), ..Default::default() });
        assert_eq!(by_project.records.len(), 1);
        assert_eq!(by_project.records[0].id, "a");
        let by_status = filter_records(&index, &ReviewFilter { status: Some("未通过".into()), ..Default::default() });
        assert_eq!(by_status.records[0].id, "b");
        let by_tool = filter_records(&index, &ReviewFilter { tool: Some("blender".into()), ..Default::default() });
        assert_eq!(by_tool.records[0].id, "b");
        let by_since = filter_records(&index, &ReviewFilter { since: Some("2025-01-01".into()), ..Default::default() });
        assert_eq!(by_since.records.len(), 1, "只保留近期登记，旧记录不混入");
        assert_eq!(by_since.summary.headline.contains("待质检 0"), true);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn special_character_paths_are_stable_and_no_traversal() {
        let unusual = "/tmp/Forge 产物#1/测试 & 复核";
        assert_eq!(stable_id("项目/甲", unusual), stable_id("项目/甲", unusual));
        assert_ne!(stable_id("项目/甲", unusual), stable_id("项目/乙", unusual));
        assert!(stable_id("项目", unusual).chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(normalize_tool("UP主"), "up");
        assert_eq!(normalize_tool("../etc"), "other");
        assert_eq!(tool_label("radar"), "嗅探");
        assert!(clamp("  a  ", 10).len() == 1);
    }

    #[test]
    fn rerun_context_points_back_to_the_right_tool() {
        let record = RegistryRecord {
            tool: "sculta".into(),
            tool_label: "Sculta".into(),
            source_path: "/tmp/带空格 的目录".into(),
            params: "style=lowpoly; seed=7".into(),
            quality_headline: "发现 2 处问题".into(),
            ..Default::default()
        };
        let ctx = rerun(
            &record,
            &["模型缺失: hero.glb".to_string(), "贴图命名不一致".to_string()],
        );
        assert_eq!(ctx.tool_page, "sculta");
        assert!(ctx.prompt.contains("style=lowpoly"));
        assert!(ctx.prompt.contains("模型缺失"));
        assert!(ctx.prompt.contains("不要上传"));
        assert_eq!(ctx.dir, record.source_path);
    }

    #[test]
    fn corrupted_index_is_rejected_without_overwriting() {
        let dir = root("bad-index");
        let path = dir.join(INDEX_NAME);
        std::fs::write(&path, b"{not json").unwrap();
        assert!(load_index(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{not json", "打不开的索引不能被静默覆盖");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
