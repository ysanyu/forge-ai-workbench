//! 工具产物质检中心（v2.33.104）。
//!
//! 把短视频 / UP 主解析结果、Blender 渲染、Sculta 3D 产物的既有
//! `manifest.json` 汇总成一份结构化质检视图：章节 / 字幕 / 关键帧是否齐全、
//! 文件存在性与尺寸 / 时长、命名一致性、缺口待办与可发给 Claude 的定向重跑提示词。
//!
//! 硬性边界：
//! - 纯本机计算：不联网、不调用 Claude、不新增依赖；
//! - 只读已有清单和可选的结构化 JSON，绝不写 / 删用户文件；
//! - 路径一律做越界校验，清单里的相对路径不能访问导出目录之外的文件；
//! - 输出只有结构化数据与纯文本，前端负责 `esc()` 渲染。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

use crate::artifact_manifest::{
    load_manifest, verify_manifest, ArtifactManifest, VerifyReport,
};

const MAX_STRUCTURED_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TEXT_ITEMS: usize = 200;

/// 四类工具的稳定标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolKind {
    Video,
    UpCreator,
    Blender,
    Sculta,
}

impl ToolKind {
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        let normalized = trimmed.to_ascii_lowercase().replace(['-', '_'], "");
        if trimmed.starts_with("UP") || trimmed.starts_with("up主") || normalized == "up" || normalized == "upcreator" {
            return Self::UpCreator;
        }
        match normalized.as_str() {
            "creator" | "youtube" | "bilibili" => Self::UpCreator,
            "blender" | "blender3d" | "forge3d" => Self::Blender,
            "sculta" | "sculta3d" => Self::Sculta,
            _ => Self::Video,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Video => "短视频",
            Self::UpCreator => "UP 主",
            Self::Blender => "Blender",
            Self::Sculta => "Sculta",
        }
    }

    /// 该工具期待的章节 / 字幕 / 关键帧能力。
    pub fn needs_structure(self) -> bool {
        matches!(self, Self::Video | Self::UpCreator)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StructureItem {
    /// chapter | subtitle | keyframe
    pub kind: String,
    pub label: String,
    pub time: String,
    pub text: String,
    pub path: String,
    pub present: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StructureSection {
    pub kind: String,
    pub label: String,
    pub count: usize,
    pub present: bool,
    pub items: Vec<StructureItem>,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CheckItem {
    pub key: String,
    pub label: String,
    pub status: String,
    pub detail: String,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QaTodo {
    pub id: String,
    pub tool: String,
    pub step: String,
    pub detail: String,
    pub severity: String,
    pub target: String,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QaOverview {
    pub tool: String,
    pub tool_label: String,
    pub dir: String,
    pub manifest_path: String,
    pub manifest_count: usize,
    pub file_count: usize,
    pub missing: usize,
    pub corrupted: usize,
    pub mismatch: usize,
    pub structure_missing: usize,
    pub naming_issues: usize,
    pub passed: bool,
    pub headline: String,
    pub note: String,
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QaView {
    pub overview: QaOverview,
    pub checks: Vec<CheckItem>,
    pub sections: Vec<StructureSection>,
    pub files: Vec<Value>,
    pub issues: Vec<Value>,
    pub todos: Vec<QaTodo>,
}

/// 质检输入：目录必填；清单 / 章节 / 字幕 / 关键帧路径都限定在目录内。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InspectInput {
    pub tool: String,
    pub dir: String,
    pub manifest_path: Option<String>,
    pub chapters_path: Option<String>,
    pub subtitles_path: Option<String>,
    pub keyframes_path: Option<String>,
}

/// 把用户填的路径限制在导出目录内；绝对路径也必须落在目录里。
pub fn scoped_path(root: &Path, raw: Option<&str>) -> Option<PathBuf> {
    let trimmed = raw.map(|s| s.trim()).filter(|s| !s.is_empty())?;
    if trimmed.contains('\0') || trimmed.contains(':') && !cfg!(windows) {
        return None;
    }
    let candidate = PathBuf::from(trimmed);
    let candidate = if candidate.is_absolute() {
        candidate
    } else {
        root.join(candidate)
    };
    let normalized = candidate.to_string_lossy().replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').collect();
    if parts.iter().any(|p| *p == "..") {
        return None;
    }
    // 先做纯词法校验：无论文件是否存在，`..` 都不能把路径带出目录。
    let root_norm = root.to_string_lossy().replace('\\', "/");
    let root_prefix = root_norm.trim_end_matches('/');
    if !normalized.starts_with(&format!("{}/", root_prefix)) {
        return None;
    }
    let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    if let Some(parent) = candidate.parent() {
        if parent.exists() {
            let parent_canon = parent.canonicalize().unwrap_or_else(|_| parent.to_path_buf());
            if !parent_canon.starts_with(&root_canon) {
                return None;
            }
        }
    }
    Some(candidate)
}

fn json_files(root: &Path, names: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        if !entry.path().is_file() || entry.path().is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if names.iter().any(|n| name.contains(n)) {
            out.push(entry.path().to_string_lossy().replace('\\', "/"));
        }
    }
    out.sort();
    out.truncate(8);
    out
}

fn find_structure_path(root: &Path, explicit: Option<&str>, names: &[&str]) -> Option<String> {
    scoped_path(root, explicit)
        .map(|p| p.to_string_lossy().to_string())
        .or_else(|| json_files(root, names).into_iter().next())
}

fn read_structured_json(path: Option<&str>) -> Option<Value> {
    let raw = path?;
    let p = Path::new(raw);
    if !p.is_file() {
        return None;
    }
    if std::fs::metadata(p).ok()?.len() > MAX_STRUCTURED_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(&text).ok()
}

fn as_array<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Vec<Value>> {
    if let Value::Array(a) = value {
        return Some(a);
    }
    for key in keys {
        if let Some(Value::Array(a)) = value.get(*key) {
            return Some(a);
        }
    }
    // 允许「章节里嵌字幕」：chapter.cues / chapter.subtitles。
    if let Value::Array(chapters) = value {
        for chapter in chapters {
            for key in keys {
                if let Some(Value::Array(a)) = chapter.get(*key) {
                    if !a.is_empty() {
                        return Some(a);
                    }
                }
            }
        }
    }
    None
}

fn pick_text(v: &Value, keys: &[&str]) -> String {
    for key in keys {
        if let Some(s) = v.get(*key).and_then(Value::as_str) {
            return s.trim().to_string();
        }
    }
    String::new()
}

fn format_ms(v: &Value) -> String {
    let ms = v
        .get("startMs")
        .and_then(Value::as_u64)
        .or_else(|| v.get("start").and_then(Value::as_u64))
        .or_else(|| v.get("startMs").and_then(Value::as_f64).map(|f| f.max(0.0) as u64));
    let Some(ms) = ms else {
        return pick_text(v, &["time", "timestamp"]);
    };
    let total = ms / 1000;
    format!("{:02}:{:02}:{:02}", total / 3600, (total / 60) % 60, total % 60)
}

fn structure_section(
    kind: &str,
    label: &str,
    values: Option<&Vec<Value>>,
    path: Option<&str>,
    hint: &str,
) -> StructureSection {
    let items: Vec<StructureItem> = values
        .map(|arr| {
            arr.iter()
                .take(MAX_TEXT_ITEMS)
                .map(|v| StructureItem {
                    kind: kind.to_string(),
                    label: pick_text(v, &["title", "label", "name", "summary"]),
                    time: format_ms(v),
                    text: pick_text(v, &["text", "content", "caption", "description", "path"]),
                    path: String::new(),
                    present: true,
                })
                .collect()
        })
        .unwrap_or_default();
    let present = !items.is_empty();
    StructureSection {
        kind: kind.to_string(),
        label: label.to_string(),
        count: items.len(),
        present,
        items,
        hint: if present { String::new() } else { hint.to_string() },
    }
}

/// 命名一致性：图片帧应为 `frame_001.png` 之类带序号的连续名称；
/// 模型 / 视频 / 字幕应和清单标签或同组主文件同名（忽略 -2 / v2 之类的导出后缀）。
pub fn naming_issues(manifest: &ArtifactManifest) -> Vec<CheckItem> {
    let mut out = Vec::new();
    let mut frames: Vec<&str> = manifest
        .files
        .iter()
        .filter(|f| f.kind == "blender" && matches!(extension(&f.name).as_str(), "png" | "jpg" | "jpeg" | "webp"))
        .map(|f| f.name.as_str())
        .collect();
    frames.sort_unstable();
    if frames.len() >= 2 {
        let mut bad = Vec::new();
        let mut prev: Option<u64> = None;
        for name in &frames {
            let stem = Path::new(name).file_stem().unwrap_or_default().to_string_lossy();
            let num = stem.rsplit('_').next().and_then(|s| s.parse::<u64>().ok());
            if let Some(n) = num {
                if let Some(p) = prev {
                    if n != p + 1 {
                        bad.push(format!("{} 的序号不连续（前一个是 {:03}）", name, p));
                    }
                }
                prev = Some(n);
            } else {
                bad.push(format!("{} 没有连续帧序号", name));
            }
        }
        out.push(CheckItem {
            key: "frame-naming".into(),
            label: "渲染帧命名".into(),
            status: if bad.is_empty() { "pass" } else { "warn" }.into(),
            detail: if bad.is_empty() {
                format!("{} 张渲染帧序号连续", frames.len())
            } else {
                bad.truncate(3);
                bad.join("；")
            },
            hint: if bad.is_empty() {
                String::new()
            } else {
                "让 Blender 用统一前缀 + 三位序号输出帧（如 frame_001.png）。".into()
            },
        });
    }
    // 同组产物主名应该一致：字幕与视频、GLB 与贴图。
    let mut pairs: Vec<(&str, &str, &str)> = Vec::new();
    for f in &manifest.files {
        let ext = extension(&f.name);
        if matches!(ext.as_str(), "srt" | "vtt") {
            let stem = stem_key(&f.name);
            if let Some(video) = manifest.files.iter().find(|v| {
                matches!(extension(&v.name).as_str(), "mp4" | "mov" | "webm")
                    && stem_key(&v.name) == stem
            }) {
                pairs.push((&f.name, &video.name, "字幕文件名与视频主名不一致"));
            }
        }
        if ext == "glb" {
            let stem = stem_key(&f.name);
            if let Some(tex) = manifest.files.iter().find(|t| {
                matches!(extension(&t.name).as_str(), "png" | "jpg" | "jpeg" | "webp")
                    && stem_key(&t.name) == stem
            }) {
                pairs.push((&f.name, &tex.name, "模型与贴图文件名不一致"));
            }
        }
    }
    if !pairs.is_empty() {
        let detail = pairs
            .iter()
            .take(3)
            .map(|(a, b, hint)| format!("{} ↔ {}：{}", a, b, hint))
            .collect::<Vec<_>>()
            .join("；");
        out.push(CheckItem {
            key: "pair-naming".into(),
            label: "产物命名配对".into(),
            status: "warn".into(),
            detail,
            hint: "导出时给同一组产物使用相同主名，只改扩展名 / 帧序号。".into(),
        });
    }
    out
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// 去掉 -2 / _v2 / (1) 等导出副本后缀，得到用于配对的主名。
fn stem_key(name: &str) -> String {
    let mut s = Path::new(name)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    while let Some(idx) = s.rfind(|c: char| c == '-' || c == '_' || c == ' ' || c == '(') {
        let tail = &s[idx + 1..];
        let digits = tail.trim_end_matches(')');
        if digits.parse::<u64>().is_ok() || digits.starts_with('v') && digits[1..].parse::<u64>().is_ok() {
            s.truncate(idx);
        } else {
            break;
        }
    }
    s
}

fn todo(
    id: &str,
    tool: ToolKind,
    step: &str,
    detail: &str,
    severity: &str,
    target: &str,
) -> QaTodo {
    let prompt = format!(
        "请针对 {} 产物重跑「{}」这一步。\n发现的问题：{}\n目标产物：{}\n\
         只处理这个步骤，先说明你将用什么本机命令 / 工具复查，再执行；不要删除已有用户文件，\
         不要覆盖原文件（同名请加 -2），完成后列出需要我重新质检的路径。",
        tool.label(),
        step,
        detail,
        if target.is_empty() { "（见上方路径）" } else { target }
    );
    QaTodo {
        id: id.to_string(),
        tool: tool.label().to_string(),
        step: step.to_string(),
        detail: detail.to_string(),
        severity: severity.to_string(),
        target: target.to_string(),
        prompt,
    }
}

/// 由质检报告生成待办清单（缺失 / 损坏 / 规格 / 章节字幕关键帧缺口 / 命名）。
pub fn build_todos(
    tool: ToolKind,
    verify: Option<&VerifyReport>,
    sections: &[StructureSection],
    naming: &[CheckItem],
    dir: &str,
) -> Vec<QaTodo> {
    let mut out = Vec::new();
    if let Some(report) = verify {
        for issue in &report.issues {
            if issue.level != "error" {
                continue;
            }
            let (step, label) = match issue.kind.as_str() {
                "missing" => ("重新导出缺失产物", "文件缺失"),
                "corrupted" => ("重新导出并校验损坏产物", "文件损坏"),
                "spec" => ("按清单规格重新导出", "规格不一致"),
                "unsafe-path" => ("重新生成清单", "清单路径异常"),
                _ => ("复查产物", "产物异常"),
            };
            let detail = if issue.path.is_empty() {
                format!("{}：{}", label, issue.detail)
            } else {
                format!("{}：{}（{}）", label, issue.detail, issue.path)
            };
            out.push(todo(
                &format!("file:{}:{}", issue.kind, issue.path),
                tool,
                step,
                &detail,
                "error",
                &issue.path,
            ));
        }
    }
    for section in sections {
        if section.present {
            continue;
        }
        let step = match section.kind.as_str() {
            "chapter" => "重新解析章节目录",
            "subtitle" => "重新生成字幕时间轴",
            _ => "重新提取关键帧",
        };
        out.push(todo(
            &format!("structure:{}", section.kind),
            tool,
            step,
            &format!("质检未找到{}：{}", section.label, section.hint),
            "warn",
            dir,
        ));
    }
    for item in naming {
        if item.status == "pass" {
            continue;
        }
        out.push(todo(
            &format!("naming:{}", item.key),
            tool,
            "统一产物命名后重新导出",
            &format!("{}：{}", item.label, item.detail),
            "warn",
            dir,
        ));
    }
    out
}

/// 拼接待办为可填入对话输入框的提示词；只使用本地结构化数据。
pub fn todo_prompt(tool: ToolKind, todos: &[QaTodo]) -> String {
    if todos.is_empty() {
        return format!("{}产物当前没有质检缺口，不需要重跑。", tool.label());
    }
    let mut out = format!("【{}产物质检待办】\n", tool.label());
    for (i, item) in todos.iter().enumerate() {
        out.push_str(&format!(
            "{}. [{}] {} — {}\n   重跑步骤：{}\n",
            i + 1,
            item.severity,
            item.step,
            item.detail,
            item.prompt.replace('\n', " ")
        ));
    }
    out.push_str("\n请按上面的顺序逐项处理，每项完成后给出本地产物路径，我会重新运行质检。\n全程只在本机操作，不上传任何内容。");
    out
}

/// 汇总质检视图：只读本地清单 / 结构化 JSON，不做任何写操作。
pub fn inspect(root: &Path, input: &InspectInput) -> Result<QaView, String> {
    if !root.is_dir() {
        return Err(format!(
            "产物目录不可用：{}。请先在对应工具里导出，或重新选择目录。",
            root.display()
        ));
    }
    let tool = ToolKind::parse(&input.tool);
    let manifest_path = scoped_path(root, input.manifest_path.as_deref())
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| root.join("manifest.json").to_string_lossy().to_string());
    let manifest = load_manifest(root, Some(&manifest_path))
        .map_err(|e| format!("读取产物清单失败：{}。请重新生成清单后再质检。", e))?
        .map(|(_, m)| m)
        .unwrap_or_default();
    let verify = if Path::new(&manifest_path).is_file() {
        Some(verify_manifest(root, Some(&manifest_path))?)
    } else {
        None
    };

    let chapters_path = find_structure_path(root, input.chapters_path.as_deref(), &["chapter", "章节"]);
    let subtitles_path = find_structure_path(root, input.subtitles_path.as_deref(), &["subtitle", "字幕", "transcript", "srt"]);
    let keyframes_path = find_structure_path(root, input.keyframes_path.as_deref(), &["keyframe", "关键帧", "frame"]);

    let chapters_data = read_structured_json(chapters_path.as_deref())
        .or_else(|| read_structured_json(subtitles_path.as_deref()));
    let subtitles_data = read_structured_json(subtitles_path.as_deref())
        .or_else(|| read_structured_json(chapters_path.as_deref()));
    let keyframes_data = read_structured_json(keyframes_path.as_deref());

    let sections = vec![
        structure_section(
            "chapter", "章节",
            chapters_data.as_ref().and_then(|v| as_array(v, &["chapters", "sections"])),
            chapters_path.as_deref(),
            "把解析结果按章节导出为本地 chapters.json。",
        ),
        structure_section(
            "subtitle", "字幕",
            subtitles_data.as_ref().and_then(|v| as_array(v, &["subtitles", "cues", "transcript", "lines"])),
            subtitles_path.as_deref(),
            "生成本地 SRT / JSON 字幕时间轴。",
        ),
        structure_section(
            "keyframe", "关键帧",
            keyframes_data.as_ref().and_then(|v| as_array(v, &["keyframes", "frames", "shots"])),
            keyframes_path.as_deref(),
            "重新提取关键帧并写入本机 JSON。",
        ),
    ];
    // Blender / Sculta 不要求章节字幕：用产物条目填三个分区，让查看器四类工具统一。
    let sections = if tool.needs_structure() {
        sections
    } else {
        let mut s = sections;
        for section in &mut s {
            section.present = true;
            section.hint.clear();
            section.items = manifest
                .files
                .iter()
                .take(MAX_TEXT_ITEMS)
                .map(|f| StructureItem {
                    kind: section.kind.clone(),
                    label: f.name.clone(),
                    time: String::new(),
                    text: f.path.clone(),
                    path: f.path.clone(),
                    present: true,
                })
                .collect();
            section.count = section.items.len();
        }
        s
    };

    let naming = naming_issues(&manifest);
    let todos = build_todos(tool, verify.as_ref(), &sections, &naming, &root.to_string_lossy());
    let structure_missing = if tool.needs_structure() {
        sections.iter().filter(|s| !s.present).count()
    } else {
        0
    };
    let naming_issues_count = naming.iter().filter(|c| c.status != "pass").count();
    let missing = verify.as_ref().map(|v| v.missing).unwrap_or(0);
    let corrupted = verify.as_ref().map(|v| v.corrupted).unwrap_or(0);
    let mismatch = verify.as_ref().map(|v| v.mismatch).unwrap_or(0);
    let passed = missing + corrupted + mismatch + structure_missing == 0;
    let headline = if passed {
        format!(
            "{}产物质检通过：{} 个文件、{} 条命名提示",
            tool.label(),
            manifest.files.len(),
            naming_issues_count
        )
    } else {
        format!(
            "{}产物发现 {} 处缺口：文件缺失 {} / 损坏 {} / 规格 {} / 结构缺失 {}",
            tool.label(),
            missing + corrupted + mismatch + structure_missing,
            missing,
            corrupted,
            mismatch,
            structure_missing
        )
    };
    let mut checks = vec![
        CheckItem {
            key: "manifest".into(),
            label: "产物清单".into(),
            status: if verify.is_some() { "pass" } else { "warn" }.into(),
            detail: if verify.is_some() {
                format!("本机清单记录 {} 个产物", manifest.files.len())
            } else {
                "还没有 manifest.json：先点「生成清单」。".into()
            },
            hint: String::new(),
        },
        CheckItem {
            key: "files".into(),
            label: "文件存在与规格".into(),
            status: if missing + corrupted + mismatch == 0 { "pass" } else { "fail" }.into(),
            detail: format!("缺失 {} / 损坏 {} / 规格不一致 {}", missing, corrupted, mismatch),
            hint: String::new(),
        },
        CheckItem {
            key: "structure".into(),
            label: if tool.needs_structure() { "章节 / 字幕 / 关键帧" } else { "产物条目" }.into(),
            status: if structure_missing == 0 { "pass" } else { "fail" }.into(),
            detail: sections
                .iter()
                .map(|s| format!("{}{}", s.label, if s.present { format!(" {}", s.count) } else { " 缺失".into() }))
                .collect::<Vec<_>>()
                .join(" · "),
            hint: String::new(),
        },
        CheckItem {
            key: "naming".into(),
            label: "命名一致性".into(),
            status: if naming_issues_count == 0 { "pass" } else { "warn" }.into(),
            detail: if naming.is_empty() {
                "没有需要配对的帧 / 字幕 / 贴图。".into()
            } else {
                naming.iter().map(|n| n.detail.clone()).collect::<Vec<_>>().join("；")
            },
            hint: String::new(),
        },
    ];
    checks.extend(naming.clone());

    Ok(QaView {
        overview: QaOverview {
            tool: format!("{:?}", tool).to_ascii_lowercase(),
            tool_label: tool.label().to_string(),
            dir: root.to_string_lossy().to_string(),
            manifest_path,
            manifest_count: manifest.files.len(),
            file_count: manifest.files.len(),
            missing,
            corrupted,
            mismatch,
            structure_missing,
            naming_issues: naming_issues_count,
            passed,
            headline,
            note: "全部字段来自本机清单与本地文件，未联网、未调用模型、未改动任何产物。".into(),
            local_only: true,
        },
        checks,
        sections,
        files: verify
            .as_ref()
            .map(|v| serde_json::to_value(&v.files).unwrap_or_default())
            .unwrap_or_else(|| serde_json::to_value(&manifest.files).unwrap_or_default())
            .as_array()
            .cloned()
            .unwrap_or_default(),
        issues: verify
            .as_ref()
            .map(|v| serde_json::to_value(&v.issues).unwrap_or_default())
            .unwrap_or_default()
            .as_array()
            .cloned()
            .unwrap_or_default(),
        todos,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact_manifest::{ArtifactEntry, ManifestOptions};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-artifact-qa-{}-{}", name, uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn png() -> Vec<u8> {
        let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
        v.extend_from_slice(&[0, 0, 0, 13]);
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&64u32.to_be_bytes());
        v.extend_from_slice(&32u32.to_be_bytes());
        v.extend_from_slice(&[0; 16]);
        v
    }

    #[test]
    fn tool_kind_parses_four_tools() {
        assert_eq!(ToolKind::parse("video"), ToolKind::Video);
        assert_eq!(ToolKind::parse("UP主"), ToolKind::UpCreator);
        assert_eq!(ToolKind::parse("blender-3d"), ToolKind::Blender);
        assert_eq!(ToolKind::parse("sculta"), ToolKind::Sculta);
        assert!(ToolKind::Video.needs_structure());
        assert!(ToolKind::UpCreator.needs_structure());
        assert!(!ToolKind::Blender.needs_structure());
    }

    #[test]
    fn scoped_path_rejects_outside_and_accepts_inside() {
        let root = tmp("scope");
        let inside = scoped_path(&root, Some("sub/chapters.json")).unwrap();
        assert_eq!(inside, root.join("sub/chapters.json"));
        assert!(scoped_path(&root, Some("../outside.json")).is_none());
        assert!(scoped_path(&root, Some("/etc/passwd")).is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn naming_checks_frames_and_pairs() {
        let mut manifest = ArtifactManifest {
            files: vec!["frame_001.png", "frame_003.png", "clip.mp4", "clip-2.srt", "hero.glb", "hero_v2.png"]
                .iter()
                .map(|n| ArtifactEntry { path: n.to_string(), name: n.to_string(), kind: "other".into(), ..Default::default() })
                .collect(),
            ..Default::default()
        };
        for f in &mut manifest.files {
            if f.name.starts_with("frame") { f.kind = "blender".into(); }
            if f.name.starts_with("hero") { f.kind = "sculta".into(); }
        }
        let issues = naming_issues(&manifest);
        assert!(issues.iter().any(|i| i.key == "frame-naming" && i.status == "warn" && i.detail.contains("不连续")));
        assert!(issues.iter().any(|i| i.key == "pair-naming" && i.detail.contains("clip.mp4")));
        assert!(issues.iter().any(|i| i.detail.contains("hero.glb")));
    }

    #[test]
    fn todos_and_prompt_cover_missing_structure_and_naming() {
        let root = tmp("todos");
        let manifest = crate::artifact_manifest::build_manifest(&root, &ManifestOptions::default());
        assert!(manifest.is_err()); // 空目录不生成清单
        let sections = vec![
            StructureSection { kind: "chapter".into(), label: "章节".into(), present: false, hint: "缺章节".into(), ..Default::default() },
            StructureSection { kind: "subtitle".into(), label: "字幕".into(), present: true, count: 2, ..Default::default() },
            StructureSection { kind: "keyframe".into(), label: "关键帧".into(), present: false, hint: "缺关键帧".into(), ..Default::default() },
        ];
        let naming = vec![CheckItem { key: "frame-naming".into(), label: "渲染帧命名".into(), status: "warn".into(), detail: "不连续".into(), hint: String::new() }];
        let todos = build_todos(ToolKind::Video, None, &sections, &naming, root.to_str().unwrap());
        assert_eq!(todos.len(), 3);
        assert!(todos.iter().any(|t| t.step == "重新解析章节目录"));
        assert!(todos.iter().any(|t| t.step == "重新提取关键帧"));
        assert!(todos.iter().any(|t| t.step == "统一产物命名后重新导出"));
        let prompt = todo_prompt(ToolKind::Video, &todos);
        assert!(prompt.contains("短视频产物质检待办"));
        assert!(prompt.contains("重新解析章节目录"));
        assert!(prompt.contains("不上传"));
        assert!(todo_prompt(ToolKind::Video, &[]).contains("没有质检缺口"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn inspect_builds_unified_view_from_local_files() {
        let root = tmp("inspect");
        std::fs::write(root.join("frame_001.png"), png()).unwrap();
        std::fs::write(root.join("frame_002.png"), png()).unwrap();
        crate::artifact_manifest::build_manifest(&root, &ManifestOptions { label: "Blender 渲染".into(), recursive: true }).unwrap();
        let view = inspect(&root, &InspectInput { tool: "blender".into(), dir: root.to_string_lossy().to_string(), ..Default::default() }).unwrap();
        assert_eq!(view.overview.tool_label, "Blender");
        assert_eq!(view.overview.file_count, 2);
        assert!(view.overview.passed);
        assert_eq!(view.sections.len(), 3);
        assert!(view.sections.iter().all(|s| s.present && !s.items.is_empty()));
        assert!(view.files.len() == 2);
        assert!(view.todos.is_empty());

        // 删掉一个已清单产物：质检必须报缺失并生成定向待办。
        std::fs::remove_file(root.join("frame_002.png")).unwrap();
        let broken = inspect(&root, &InspectInput { tool: "blender".into(), dir: root.to_string_lossy().to_string(), ..Default::default() }).unwrap();
        assert!(!broken.overview.passed);
        assert_eq!(broken.overview.missing, 1);
        assert!(broken.todos.iter().any(|t| t.step == "重新导出缺失产物" && t.detail.contains("frame_002.png")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn inspect_reads_chapter_subtitle_keyframe_json() {
        let root = tmp("structure");
        std::fs::write(root.join("demo.mp4"), b"not-a-real-video").unwrap();
        std::fs::write(root.join("chapters.json"), r#"{"chapters":[{"title":"开场","startMs":0,"cues":[{"text":"第一句","startMs":0}]},{"title":"结尾","startMs":4000}]}"#).unwrap();
        std::fs::write(root.join("subtitles.json"), r#"{"subtitles":[{"text":"第一句","startMs":0},{"text":"第二句","startMs":4000}]}"#).unwrap();
        std::fs::write(root.join("keyframes.json"), r#"{"keyframes":[{"path":"shot_001.png","time":"00:00:00"},{"path":"shot_002.png","time":"00:00:04"}]}"#).unwrap();
        crate::artifact_manifest::build_manifest(&root, &ManifestOptions::default()).unwrap();
        let view = inspect(&root, &InspectInput { tool: "video".into(), dir: root.to_string_lossy().to_string(), ..Default::default() }).unwrap();
        let sections: Vec<_> = view.sections.iter().map(|s| (s.kind.as_str(), s.count, s.present)).collect();
        assert!(sections.contains(&("chapter", 2, true)), "{:?}", sections);
        assert!(sections.contains(&("subtitle", 2, true)), "{:?}", sections);
        assert!(sections.contains(&("keyframe", 2, true)), "{:?}", sections);
        assert!(view.overview.passed);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
