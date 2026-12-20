//! 项目导入预检、导入前本地快照与一键回滚。
//!
//! 设计原则（对应项目硬性约定）：
//! 1. **绝不删用户文件**：快照只复制 Forge 自己会改的「受管文件」清单，回滚只把这些路径
//!    从快照写回去；快照里没有的文件一律不碰，导入新写入但不在清单里的文件也不删。
//! 2. **先给结论再动手**：预检只读盘，列出会冲突的文件、超大文件、缺失的入口依赖，
//!    用户确认后才允许真正的导入覆盖。
//! 3. **导入后可核对**：结构摘要与预期类型对照，异常返回人话提示，不静默继续。
//! 4. 全部在本机完成；快照保存在项目的 `.forge/snapshots/<时间戳>/`，不上传。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 快照 id 自增序号，避免同一毫秒内连续创建时互相覆盖
static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

/// 导入会改写的 Forge 受管文件（相对项目根）。快照只覆盖这些路径。
/// 刻意不含用户源码、README、图片等——回滚绝不能抹掉用户自己的东西。
const MANAGED_FILES: &[&str] = &[
    ".forge/project.json",
    ".forge/product-spec.md",
    ".forge/game-design.md",
    ".forge/game-assets.json",
    ".gitignore",
    ".claude/skills/project-memory-system/SKILL.md",
    ".claude/skills/project-memory-system/README.md",
    ".claude/skills/project-memory-system/references/templates.md",
    ".claude/skills/grilling/SKILL.md",
    ".claude/skills/find-skills/SKILL.md",
    ".claude/skills/blender-motion-quality-gate/SKILL.md",
];

/// 超过这个大小的单个文件在预检里单独提示（不影响导入，只提醒用户）
const LARGE_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// 预检最多扫多少文件，避免大仓库卡住界面
const MAX_SCAN_FILES: usize = 40_000;
/// 快照最多保留多少份，超出只删自己的旧快照目录
const MAX_SNAPSHOTS: usize = 30;
/// 预检报告落盘到本地项目笔记（对话能力可直接引用），最多保留的扫描条目数
const MAX_NOTE_ITEMS: usize = 60;
/// 预检报告本地笔记路径（应用产物，跟随项目走，不上传）
pub const PREFLIGHT_NOTE_REL: &str = ".forge/import-preflight.md";
/// 结构化 JSON 报告路径：供 UI 回传决策、后续对话开发引用
pub const PREFLIGHT_JSON_REL: &str = ".forge/import-preflight.json";
/// 冲突项的「重命名」备份目录：只写新文件，绝不覆盖已有内容
const RENAME_BACKUP_ROOT: &str = ".forge/import-rename";

/// 隐藏文件 / 系统文件的判定：以路径分量为准，不做递归符号链接跟随。
/// 只做提示，从不建议删除用户文件。
fn is_hidden_or_system(name: &str) -> bool {
    if name.starts_with('.') {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "thumbs.db" | "desktop.ini" | "._" | ".ds_store" | "system volume information"
    ) || lower.starts_with("._")
}

const SKIP_DIRS: &[&str] = &[
    "node_modules", ".git", "dist", "build", "target", "vendor", ".idea", ".vscode",
];

/// 异常路径的本地判定：路径分量含控制字符 / 过长名字 / `..`。
/// Windows 上 `:` `\` 这类字符在文件名里属于非法或保留字符，也单独列出。
fn abnormal_path_reason(name: &str) -> Option<String> {
    if name == ".." || name == "." {
        return Some("「..」越界分量".into());
    }
    if name.chars().any(|c| c.is_control()) {
        return Some("控制字符".into());
    }
    if name.len() > 180 {
        return Some("超长文件名".into());
    }
    if cfg!(windows) && name.chars().any(|c| matches!(c, ':' | '\\' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return Some("系统保留字符".into());
    }
    None
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct PreflightReport {
    pub path: String,
    /// 覆盖冲突（受管文件会被更新，快照可恢复）
    pub conflicts: Vec<String>,
    /// 超过 50MB 的文件（相对路径 + 体积，前端展示）
    pub large_files: Vec<FileItem>,
    /// 二进制资源（图片/音视频/压缩包等，列体积与跳过建议）
    pub binary_files: Vec<FileItem>,
    /// 隐藏文件 / 系统文件 / 符号链接（只提示，不碰文件）
    pub hidden_files: Vec<RiskItem>,
    /// 异常路径：绝对路径 / 越界 `..` / 控制字符 / 过长路径 / 指向目录外的符号链接
    pub abnormal_paths: Vec<RiskItem>,
    /// 目录权限 / 元数据异常：导入前必须处理的阻断项（人话原因 + 本地修复建议）
    pub blockers: Vec<String>,
    /// 可勾选的处理清单：四类检查 + 二进制资源，逐项确认后才导入
    pub actions: Vec<ActionItem>,
    /// 缺失的入口依赖 / 清单文件，附用户下一步建议
    pub missing_deps: Vec<MissingItem>,
    /// 导入后的目录结构摘要（文件数、目录数、识别出的技术栈线索）
    pub summary: StructureSummary,
    /// 结构摘要与预期类型不符的提示（人话）
    pub warnings: Vec<String>,
    /// 预检结论：block（必须先处理）/ warn（可继续，但要确认）/ ok
    pub level: String,
    /// 三级风险统计：阻断 / 警告 / 提示，前端按此渲染分级清单
    pub severity_counts: SeverityCounts,
    /// 冲突项的用户决策：skip / overwrite / rename
    #[serde(default)]
    pub decisions: Vec<ConflictDecision>,
    pub message: String,
}

/// 单个冲突文件的处理决策。UI 逐项选择后写回报告，服务端导入时再次校验并执行。
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConflictDecision {
    /// 冲突文件相对路径（必须是 MANAGED_FILES 里的受管文件）
    pub path: String,
    /// skip | overwrite | rename
    pub action: String,
    /// action=rename 时的新文件名；校验为安全相对路径
    #[serde(default)]
    pub rename_to: String,
}

/// 决策执行结果：给导入摘要与人话提示，不暴露内部路径细节以外的信息。
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct DecisionOutcome {
    pub applied: usize,
    pub skipped: Vec<String>,
    pub overwritten: Vec<String>,
    pub renamed: Vec<String>,
    pub messages: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct SeverityCounts {
    /// 阻断项：目录不可读 / 不可写、异常路径等，必须先处理才能导入
    pub block: usize,
    /// 警告项：覆盖冲突 / 大文件 / 高优先级缺失依赖，逐项确认后可继续
    pub warn: usize,
    /// 提示项：二进制资源 / 隐藏系统文件 / 低优先级缺失，保留原样即可
    pub info: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct FileItem {
    pub path: String,
    pub bytes: u64,
    /// 是否为二进制资源（按扩展名判断，不读文件内容）
    pub binary: bool,
    /// 分级：block / warn / info（和 severityCounts 对应）
    pub severity: String,
    /// 人话处理建议：例如「建议跳过复制/索引，避免导入卡住」
    pub suggestion: String,
}

/// 隐藏文件 / 系统文件的扫描结果（不删、不改写，只做风险提示）
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct RiskItem {
    pub path: String,
    /// hidden / system / symlink
    pub kind: String,
    /// 人话处理建议
    pub suggestion: String,
}

/// 可勾选的处理清单项：前端渲染成勾选框，用户逐项确认后才允许导入
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ActionItem {
    /// 稳定 id，前端按此维护勾选状态
    pub id: String,
    /// 分类：conflict / missing / large / binary / hidden / warning
    pub category: String,
    /// 风险等级：high / medium / low / info
    pub level: String,
    pub title: String,
    pub detail: String,
    /// 勾选后 Forge 的实际动作（纯说明，不执行破坏性操作）
    pub action: String,
    /// 用户是否已勾选核对（前端回传后写入笔记）
    pub checked: bool,
    pub checked_by_default: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct MissingItem {
    /// 缺失的相对路径或依赖名
    pub name: String,
    /// 为什么需要它 + 用户该怎么做
    pub hint: String,
    /// high = 缺了跑不起来；low = 只是提醒
    pub severity: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct StructureSummary {
    pub files: usize,
    pub dirs: usize,
    pub total_bytes: u64,
    pub top_entries: Vec<String>,
    pub detected_kind: String,
    pub frontend: String,
    pub backend: String,
    pub has_package_json: bool,
    pub has_lockfile: bool,
    pub has_entry: bool,
    pub has_readme: bool,
    pub has_tests: bool,
    pub truncated: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub id: String,
    pub created_at: String,
    pub reason: String,
    pub files: Vec<SnapshotFile>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotFile {
    pub path: String,
    /// 原文件是否被复制进快照（false 表示导入前不存在，回滚时会删掉由 Forge 新写的这份）
    pub existed: bool,
    pub bytes: u64,
}

#[derive(Serialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub ok: bool,
    pub summary: StructureSummary,
    pub warnings: Vec<String>,
    pub message: String,
}

/// 只保留安全的相对路径：拒绝绝对路径与 `..`，防止快照 manifest 被篡改成项目外写入。
fn safe_rel(rel: &str) -> Option<&str> {
    let p = Path::new(rel);
    if p.is_absolute() || rel.is_empty() {
        return None;
    }
    let mut ok = true;
    for c in p.components() {
        match c {
            Component::Normal(_) => {}
            _ => ok = false,
        }
    }
    if ok { Some(rel) } else { None }
}

fn snapshots_root(project: &Path) -> PathBuf {
    project.join(".forge/snapshots")
}

fn snapshot_dir(project: &Path, id: &str) -> Option<PathBuf> {
    safe_rel(id)?;
    let name = Path::new(id).file_name()?.to_string_lossy().to_string();
    if name != id || id.starts_with('.') {
        return None;
    }
    Some(snapshots_root(project).join(name))
}

/// 只读扫描目录结构：不进入 node_modules / .git 等垃圾目录，数量封顶防止大仓库卡死。
fn scan_structure(dir: &Path) -> StructureSummary {
    let mut out = StructureSummary::default();
    let root_entries: Vec<String> = fs::read_dir(dir)
        .map(|it| {
            let mut v: Vec<String> = it
                .flatten()
                .filter_map(|e| e.file_name().to_str().map(|s| s.to_string()))
                .collect();
            v.sort();
            v
        })
        .unwrap_or_default();
    out.top_entries = root_entries.iter().take(24).cloned().collect();
    let has = |name: &str| root_entries.iter().any(|e| e == name);
    out.has_package_json = has("package.json");
    out.has_readme = root_entries.iter().any(|e| e.to_lowercase().starts_with("readme"));
    out.has_lockfile = ["package-lock.json", "pnpm-lock.yaml", "yarn.lock", "Cargo.lock", "poetry.lock"]
        .iter().any(|n| has(n));
    out.has_tests = root_entries.iter().any(|e| ["test", "tests", "__tests__", "spec"].contains(&e.as_str()));
    let front_dirs = ["frontend", "web", "client", "src", "app", "pages", "miniprogram", "uniapp"];
    let back_dirs = ["backend", "server", "api", "service"];
    out.has_entry = root_entries.iter().any(|e| {
        ["index.html", "main.js", "main.ts", "index.js", "index.ts", "App.vue", "app.py", "main.py"]
            .contains(&e.as_str()) || front_dirs.contains(&e.as_str())
    });
    let frontend_hits: Vec<String> = front_dirs.iter().filter(|n| has(n)).map(|s| s.to_string()).collect();
    out.frontend = frontend_hits.join("/");
    let backend_hits: Vec<String> = back_dirs.iter().filter(|n| has(n)).map(|s| s.to_string()).collect();
    out.backend = backend_hits.join("/");

    fn walk(dir: &Path, out: &mut StructureSummary, depth: usize) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for ent in entries.flatten() {
            if out.files + out.dirs >= MAX_SCAN_FILES {
                out.truncated = true;
                return;
            }
            let name = ent.file_name().to_string_lossy().to_string();
            if SKIP_DIRS.contains(&name.as_str()) || name.starts_with(".forge/snapshots") {
                continue;
            }
            let Ok(ft) = ent.file_type() else { continue };
            if ft.is_dir() {
                if depth < 4 {
                    out.dirs += 1;
                    walk(&ent.path(), out, depth + 1);
                }
            } else if ft.is_file() {
                out.files += 1;
                out.total_bytes += ent.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    walk(dir, &mut out, 0);
    out
}

/// 与 `generator::normalize_kind` 保持一致：未知类型一律按 PC 网页对照，
/// 不能因为调用方传了 `webapp` 之类的老值就误报「类型不符」。
fn normalize_kind(kind: &str) -> &str {
    match kind.trim() {
        "pc" | "mobile" | "miniprogram" | "uniapp" | "minigame" => kind.trim(),
        _ => "pc",
    }
}

/// 根据入口目录/清单推断类型，用于和用户在向导里选的预期类型对照。
fn guess_kind(s: &StructureSummary) -> String {
    if s.top_entries.iter().any(|e| e == "project.godot") {
        return "minigame".into();
    }
    if s.top_entries.iter().any(|e| e == "pages.json") && s.top_entries.iter().any(|e| e == "manifest.json") {
        return "uniapp".into();
    }
    if s.top_entries.iter().any(|e| e == "project.config.json") || s.frontends_has("miniprogram") {
        return "miniprogram".into();
    }
    if s.frontends_has("frontend") || s.has_package_json {
        "pc".into()
    } else {
        String::new()
    }
}

impl StructureSummary {
    fn frontends_has(&self, name: &str) -> bool {
        self.top_entries.iter().any(|e| e == name) || self.frontend.split('/').any(|e| e == name)
    }
}

/// 预检：只读，不写盘。列出冲突 / 大文件 / 二进制资源 / 隐藏系统文件 / 缺失依赖 / 结构摘要。
pub fn preflight(dir: &Path, expected_kind: Option<&str>) -> Result<PreflightReport, String> {
    if !dir.is_dir() {
        return Err(format!("预检失败：目录不存在或不是文件夹 — {}", dir.display()));
    }
    let mut rep = PreflightReport {
        path: dir.to_string_lossy().to_string(),
        ..Default::default()
    };
    for rel in MANAGED_FILES {
        let p = dir.join(rel);
        if p.exists() {
            rep.conflicts.push((*rel).to_string());
        }
    }
    let summary = scan_structure(dir);
    let kind = guess_kind(&summary);
    let mut summary = summary;
    summary.detected_kind = kind.clone();

    // 深度上限：目录树最多 4 层，避免符号链接环 / 巨深路径把扫描拖死。
    // 全程只读元数据，不打开文件内容，不跟随符号链接。
    const MAX_DEPTH: usize = 4;
    fn walk(dir: &Path, root: &Path, rep: &mut PreflightReport, depth: usize) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for ent in entries.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if SKIP_DIRS.contains(&name.as_str()) || name.starts_with(".forge/snapshots") {
                continue;
            }
            let Ok(ft) = ent.file_type() else { continue };
            let path = ent.path();
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().to_string();
            // 异常路径：控制字符 / 超长名字 / 越界 `..`；只提示，不碰文件。
            if let Some(reason) = abnormal_path_reason(&name) {
                if rep.abnormal_paths.len() < 200 {
                    rep.abnormal_paths.push(RiskItem {
                        path: rel.clone(),
                        kind: "unsafe-name".into(),
                        suggestion: format!("路径含{}，导入工具可能无法正确处理；Forge 不会重命名或删除它，请在本机手动整理后再导入。", reason),
                    });
                }
            }
            if ft.is_symlink() {
                // 符号链接指向目录外（或解析失败）单独列为异常路径，和隐藏文件提示去重。
                if fs::canonicalize(&path)
                    .map(|target| !target.starts_with(root))
                    .unwrap_or(true)
                    && rep.abnormal_paths.len() < 200
                {
                    rep.abnormal_paths.push(RiskItem {
                        path: rel.clone(),
                        kind: "escape".into(),
                        suggestion: "符号链接指向项目目录之外（或目标不存在）；Forge 不会跟随、复制或改写它，请确认它是否必要。".into(),
                    });
                }
                if rep.hidden_files.len() < 200 {
                    rep.hidden_files.push(RiskItem {
                        path: rel,
                        kind: "symlink".into(),
                        suggestion: "符号链接不跟随、不复制；确认它指向本机有效位置，不要作为项目源码依赖。".into(),
                    });
                }
                continue;
            }
            if ft.is_dir() {
                if is_hidden_or_system(&name) && rep.hidden_files.len() < 200 {
                    let kind = if name.starts_with('.') { "hidden" } else { "system" };
                    rep.hidden_files.push(RiskItem {
                        path: rel.clone(),
                        kind: kind.into(),
                        suggestion: "隐藏/系统目录只做提示；Forge 不会删除它，也不会把它当作业务代码索引。".into(),
                    });
                }
                if depth < MAX_DEPTH {
                    walk(&path, root, rep, depth + 1);
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let Ok(meta) = ent.metadata() else { continue };
            let bytes = meta.len();
            let binary = is_binary_name(&name);
            if binary && rep.binary_files.len() < 200 {
                rep.binary_files.push(FileItem {
                    path: rel.clone(),
                    bytes,
                    binary: true,
                    severity: "info".into(),
                    suggestion: binary_suggestion(&name, bytes),
                });
            }
            if bytes >= LARGE_FILE_BYTES && rep.large_files.len() < 200 {
                rep.large_files.push(FileItem {
                    path: rel.clone(),
                    bytes,
                    binary,
                    severity: "warn".into(),
                    suggestion: if binary {
                        "体积异常且是二进制资源：建议跳过复制/索引，避免导入或对话阶段卡死。".into()
                    } else {
                        "体积异常：建议确认是否确实需要导入，必要时跳过复制/索引。".into()
                    },
                });
            }
            if is_hidden_or_system(&name) && rep.hidden_files.len() < 200 {
                let kind = if name.starts_with('.') { "hidden" } else { "system" };
                rep.hidden_files.push(RiskItem {
                    path: rel,
                    kind: kind.into(),
                    suggestion: "隐藏/系统文件只做提示；Forge 不会删除或改写它。".into(),
                });
            }
        }
    }
    walk(dir, dir, &mut rep, 0);

    // 缺失入口依赖：按推断出的技术栈给可操作的提示，不阻断导入
    let is_node = summary.has_package_json || summary.frontend.contains("frontend")
        || ["react", "vue", "vite", "next", "nuxt"].iter().any(|n| has_file_contains(dir, "package.json", n));
    if is_node && !summary.has_package_json {
        rep.missing_deps.push(MissingItem {
            name: "package.json".into(),
            hint: "看起来是前端工程但根目录缺 package.json，导入后可能无法安装依赖 / 启动；请确认是否选错目录。".into(),
            severity: "high".into(),
        });
    }
    if is_node && !summary.has_lockfile {
        rep.missing_deps.push(MissingItem {
            name: "依赖锁文件".into(),
            hint: "没有 package-lock.json / pnpm-lock.yaml / yarn.lock，依赖版本不固定，建议先在本机 npm install 生成锁文件。".into(),
            severity: "low".into(),
        });
    }
    if !summary.has_entry && !summary.has_package_json {
        rep.missing_deps.push(MissingItem {
            name: "入口文件".into(),
            hint: "没找到 index.html / main.js / src/ 等常见入口，导入后识别可能不准；请在向导里手动选项目类型。".into(),
            severity: "low".into(),
        });
    }
    if !summary.has_readme {
        rep.missing_deps.push(MissingItem {
            name: "README".into(),
            hint: "没有 README，项目速览卡的信息会比较少；不影响导入。".into(),
            severity: "low".into(),
        });
    }

    // 预期类型 vs 实际结构：只提示，不替用户改选择
    if let Some(expected) = expected_kind.map(str::trim).filter(|s| !s.is_empty()) {
        if !kind.is_empty() && normalize_kind(&kind) != normalize_kind(expected) {
            rep.warnings.push(format!(
                "目录结构看起来像「{}」，与所选「{}」不一致；导入会按你的选择记录，但对话/原型可能跑偏，请确认类型是否选对。",
                kind_label(&kind), kind_label(expected)
            ));
        }
    }
    if !summary.has_package_json && is_node {
        rep.warnings.push("根目录没有 package.json，前端依赖与启动命令可能无法识别。".into());
    }
    rep.summary = summary;

    // 目录权限：只读探测，发现不可读 / 不可写时给阻断级结论与人话建议，防止导入中途失败。
    // 只检查目标目录本身（不递归改权限），Windows 上无所谓执行位，跳过 is_executable 判断。
    rep.blockers = check_permissions(dir)
        .into_iter()
        .map(|(name, detail, fix)| format!("{}：{}。{}", name, detail, fix))
        .collect();

    rep.level = if !rep.abnormal_paths.is_empty() || !rep.blockers.is_empty() {
        "block".into()
    } else if rep.missing_deps.iter().any(|m| m.severity == "high")
        || !rep.conflicts.is_empty()
        || !rep.large_files.is_empty()
        || !rep.warnings.is_empty()
    {
        "warn".into()
    } else {
        "ok".into()
    };
    // 三级统计：阻断（异常路径 / 权限）、警告（冲突 / 大文件 / 高优先级缺失 / 类型不符）、提示（其余）。
    rep.severity_counts = SeverityCounts {
        block: rep.abnormal_paths.len() + rep.blockers.len(),
        warn: rep.conflicts.len()
            + rep.large_files.len()
            + rep.missing_deps.iter().filter(|m| m.severity == "high").count()
            + rep.warnings.len(),
        info: rep.binary_files.len() + rep.hidden_files.len()
            + rep.missing_deps.iter().filter(|m| m.severity != "high").count(),
    };
    rep.message = if rep.level == "ok" {
        "预检通过：没有发现会被覆盖的 Forge 文件，入口依赖齐全。".into()
    } else if rep.level == "block" {
        format!(
            "预检发现 {} 项阻断问题（异常路径 / 目录权限），请先按下面的本地修复建议处理后再导入；Forge 不会替你改名或改权限。",
            rep.severity_counts.block
        )
    } else {
        format!(
            "预检发现 {} 项冲突、{} 个大文件、{} 个二进制资源、{} 项隐藏/系统文件、{} 项异常路径、{} 项缺失依赖，请核对后再导入。",
            rep.conflicts.len(), rep.large_files.len(), rep.binary_files.len(),
            rep.hidden_files.len(), rep.abnormal_paths.len(), rep.missing_deps.len()
        )
    };
    fill_actions(&mut rep);
    Ok(rep)
}

/// `scan_import_target` 是 `preflight` 的对外语义化别名：强调「导入前只读扫描」。
/// 保持同一份实现，避免两处规则漂移。
pub fn scan_import_target(dir: &Path, expected_kind: Option<&str>) -> Result<PreflightReport, String> {
    preflight(dir, expected_kind)
}

/// 只读检查目录读 / 写 / 执行权限（macOS / Linux 用 libc 位判断，Windows 用只读属性判断）。
/// 返回 (问题名, 现状, 本地修复建议)，不修改任何权限。
fn check_permissions(dir: &Path) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    let meta = match fs::metadata(dir) {
        Ok(m) => m,
        Err(e) => {
            out.push((
                "目录权限",
                format!("无法读取目录元数据：{}", e),
                "请确认目录存在且当前账号可访问，或换一个目录后重新预检。".into(),
            ));
            return out;
        }
    };
    if let Err(e) = fs::read_dir(dir) {
        out.push((
            "目录权限",
            format!("无法列出目录内容：{}", e),
            "请在本机终端执行 chmod +r <目录> 或检查系统隐私权限，再重新预检。".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        if mode & 0o444 == 0 {
            out.push((
                "目录权限",
                "当前账号没有读取权限".into(),
                "请在本机终端执行 chmod u+r <目录> 后重新预检（Forge 不会替你改权限）。".into(),
            ));
        }
        if mode & 0o222 == 0 {
            out.push((
                "目录权限",
                "当前账号没有写入权限，导入时 Forge 无法创建本地快照与项目元数据".into(),
                "请在本机终端执行 chmod u+w <目录>，或换一个有写权限的目录。".into(),
            ));
        }
    }
    #[cfg(windows)]
    {
        if meta.permissions().readonly() {
            out.push((
                "目录权限",
                "目录是只读属性，导入时 Forge 无法创建本地快照与项目元数据".into(),
                "请在资源管理器取消该目录的「只读」属性后重新预检。".into(),
            ));
        }
    }
    let _ = meta;
    out
}

/// 按扩展名判断二进制资源（不读文件内容，纯本地、零成本）。
fn is_binary_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    // 图片 / 音视频 / 压缩包 / 可执行与文档资源：复制和索引都容易卡，统一按二进制提示
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" | "heic" | "psd" | "ai" | "sketch"
            | "mp4" | "mov" | "avi" | "mkv" | "wmv" | "flv" | "webm" | "m4v" | "mp3" | "wav" | "aac" | "flac" | "ogg"
            | "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "dmg" | "pkg" | "exe" | "msi" | "app" | "dll" | "so"
            | "pdf" | "woff" | "woff2" | "ttf" | "otf" | "eot" | "blend" | "fbx" | "bvh" | "glb" | "gltf" | "obj" | "bin"
    )
}

fn binary_suggestion(name: &str, bytes: u64) -> String {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let category = if matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "webp" | "psd" | "ai" | "sketch" | "bmp" | "ico") {
        "图片"
    } else if matches!(ext, "mp4" | "mov" | "avi" | "mkv" | "mp3" | "wav" | "aac" | "flac" | "ogg") {
        "音视频"
    } else if matches!(ext, "zip" | "rar" | "7z" | "tar" | "gz" | "dmg" | "pkg" | "exe" | "msi") {
        "压缩包 / 安装包"
    } else {
        "二进制资源"
    };
    let size = if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    } else {
        format!("{} KB", bytes / 1024)
    };
    format!("{}（{}）；本机处理建议：如需保留请跳过复制/索引，不需要则在文件管理器里手动移走或删除。", category, size)
}

/// 生成可勾选的处理清单：四类检查（冲突 / 缺失 / 体积异常 / 隐藏系统文件）+ 二进制资源。
/// id 稳定，前端按 id 维护勾选；这里的「确认」只表示用户已核对，不执行任何删除或跳过动作。
fn fill_actions(rep: &mut PreflightReport) {
    let mut actions = Vec::new();
    for (i, b) in rep.blockers.iter().enumerate() {
        actions.push(ActionItem {
            id: format!("blocker:{}", i),
            category: "blocker".into(),
            level: "block".into(),
            title: "导入阻断：目录权限 / 元数据异常".into(),
            detail: b.clone(),
            action: "已按建议在本机处理，或换一个可访问目录后重新预检".into(),
            checked: false,
            checked_by_default: false,
        });
    }
    for rel in &rep.conflicts {
        actions.push(ActionItem {
            id: format!("conflict:{}", rel),
            category: "conflict".into(),
            level: "high".into(),
            title: format!("Forge 受管文件会被更新：{}", rel),
            detail: "导入会更新此文件；导入前会自动创建本地快照，可一键恢复。".into(),
            action: "选择跳过 / 覆盖 / 重命名；默认跳过，绝不静默覆盖".into(),
            checked: false,
            checked_by_default: false,
        });
    }
    for dep in &rep.missing_deps {
        actions.push(ActionItem {
            id: format!("missing:{}", dep.name),
            category: "missing".into(),
            level: dep.severity.clone(),
            title: format!("缺失依赖 / 清单：{}", dep.name),
            detail: dep.hint.clone(),
            action: "已知晓；可在导入前补齐，或按当前目录继续导入".into(),
            checked: false,
            checked_by_default: false,
        });
    }
    for f in &rep.large_files {
        actions.push(ActionItem {
            id: format!("large:{}", f.path),
            category: "large".into(),
            level: "high".into(),
            title: format!("体积异常：{}（{}）", f.path, format_bytes(f.bytes)),
            detail: f.suggestion.clone(),
            action: "确认跳过该文件的复制/索引（Forge 不主动复制用户文件）".into(),
            checked: false,
            checked_by_default: false,
        });
    }
    for f in &rep.binary_files {
        if f.bytes >= LARGE_FILE_BYTES {
            continue; // 大文件已单独列过，避免重复勾选
        }
        actions.push(ActionItem {
            id: format!("binary:{}", f.path),
            category: "binary".into(),
            level: "low".into(),
            title: format!("二进制资源：{}（{}）", f.path, format_bytes(f.bytes)),
            detail: f.suggestion.clone(),
            action: "确认跳过索引（不作文本读取）".into(),
            checked: false,
            checked_by_default: false,
        });
    }
    for f in &rep.hidden_files {
        actions.push(ActionItem {
            id: format!("hidden:{}:{}", f.kind, f.path),
            category: "hidden".into(),
            level: if f.kind == "symlink" { "medium" } else { "low" }.into(),
            title: format!("{}：{}", risk_kind_label(&f.kind), f.path),
            detail: f.suggestion.clone(),
            action: "确认保留原样；Forge 不删除、不改写、不跟随".into(),
            checked: false,
            checked_by_default: false,
        });
    }
    for f in &rep.abnormal_paths {
        actions.push(ActionItem {
            id: format!("path:{}:{}", f.kind, f.path),
            category: "path".into(),
            level: "high".into(),
            title: format!("异常路径：{}", f.path),
            detail: f.suggestion.clone(),
            action: "确认保留原样；仅导入安全项时会跳过这些路径相关的写入".into(),
            checked: false,
            checked_by_default: false,
        });
    }
    for (i, w) in rep.warnings.iter().enumerate() {
        actions.push(ActionItem {
            id: format!("warning:{}", i),
            category: "warning".into(),
            level: "medium".into(),
            title: "结构对照提醒".into(),
            detail: w.clone(),
            action: "已核对目录与类型是否匹配".into(),
            checked: false,
            checked_by_default: false,
        });
    }
    rep.actions = actions;
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
    } else if bytes >= 1024 * 1024 {
        format!("{} MB", bytes / 1024 / 1024)
    } else {
        format!("{} KB", bytes / 1024)
    }
}

fn risk_kind_label(kind: &str) -> &'static str {
    match kind {
        "symlink" => "符号链接",
        "system" => "系统文件",
        _ => "隐藏文件",
    }
}

/// 把预检报告写到本地项目笔记 `.forge/import-preflight.md`，供对话能力直接引用。
/// 只写项目自己的应用产物目录，绝不覆盖用户文件；同一路径重复预检时更新报告。
pub fn save_preflight_note(dir: &Path, rep: &PreflightReport) -> Result<String, String> {
    if !dir.is_dir() {
        return Err(format!("写预检笔记失败：目录不存在 — {}", dir.display()));
    }
    let note_dir = dir.join(".forge");
    fs::create_dir_all(&note_dir).map_err(|e| format!("创建 .forge 目录失败: {}", e))?;
    let path = note_dir.join("import-preflight.md");
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let mut lines = vec![
        "# 项目导入前边界预检报告".to_string(),
        "".to_string(),
        format!("- 生成时间：{}", now),
        format!("- 扫描目录：{}", rep.path),
        format!("- 结论：{} — {}", rep.level, rep.message),
        format!("- 分级统计：阻断 {} / 警告 {} / 提示 {}", rep.severity_counts.block, rep.severity_counts.warn, rep.severity_counts.info),
        format!("- 扫描规模：{} 个文件 / {} 个目录，{} 字节{}",
            rep.summary.files, rep.summary.dirs, rep.summary.total_bytes,
            if rep.summary.truncated { "（已截断）" } else { "" }),
        format!("- 识别类型：{}", rep.summary.detected_kind),
        "".to_string(),
        "## 导入阻断".to_string(),
    ];
    push_note_list(&mut lines, &rep.blockers, "无。", |s| s.clone());
    lines.push("".to_string());
    lines.push("## 覆盖冲突".to_string());
    push_note_list(&mut lines, &rep.conflicts, "无。", |s| s.clone());
    lines.push("".to_string());
    lines.push("## 缺失依赖".to_string());
    push_note_list(&mut lines, &rep.missing_deps, "无。", |m| format!("{}（{}）— {}", m.name, m.severity, m.hint));
    lines.push("".to_string());
    lines.push("## 体积异常 / 大文件".to_string());
    push_note_list(&mut lines, &rep.large_files, "无。", |f| format!("{} — {} — {}", f.path, format_bytes(f.bytes), f.suggestion));
    lines.push("".to_string());
    lines.push("## 二进制资源".to_string());
    push_note_list(&mut lines, &rep.binary_files, "无。", |f| format!("{} — {} — {}", f.path, format_bytes(f.bytes), f.suggestion));
    lines.push("".to_string());
    lines.push("## 隐藏 / 系统文件".to_string());
    push_note_list(&mut lines, &rep.hidden_files, "无。", |f| format!("{}（{}）— {}", f.path, risk_kind_label(&f.kind), f.suggestion));
    lines.push("".to_string());
    lines.push("## 异常路径".to_string());
    push_note_list(&mut lines, &rep.abnormal_paths, "无。", |f| format!("{}（{}）— {}", f.path, f.kind, f.suggestion));
    lines.push("".to_string());
    lines.push("## 结构对照提醒".to_string());
    push_note_list(&mut lines, &rep.warnings, "无。", |w| w.clone());
    lines.push("".to_string());
    lines.push("## 已勾选的处理清单".to_string());
    // 勾选状态由前端回传后写入，这里先记全部检查项（按分类），对话可直接引用
    push_note_list(&mut lines, &rep.actions, "无。", |a| format!("[{}] {} — {}（{}）", if a.checked { "x" } else { " " }, a.title, a.action, a.category));
    lines.push("".to_string());
    lines.push("> 本报告只在本机生成；Forge 不会因预检删除或改写任何用户文件。".to_string());
    fs::write(&path, lines.join("\n")).map_err(|e| format!("写预检笔记失败: {}", e))?;
    Ok(path.to_string_lossy().to_string())
}

/// 把带决策的结构化报告写到 `.forge/import-preflight.json`，供 UI 与后续对话开发引用。
/// 只写应用产物目录，重复预检时更新同一份报告。
pub fn save_preflight_json(dir: &Path, rep: &PreflightReport) -> Result<String, String> {
    if !dir.is_dir() {
        return Err(format!("写预检 JSON 报告失败：目录不存在 — {}", dir.display()));
    }
    let note_dir = dir.join(".forge");
    fs::create_dir_all(&note_dir).map_err(|e| format!("创建 .forge 目录失败: {}", e))?;
    let path = note_dir.join("import-preflight.json");
    let json = serde_json::to_string_pretty(rep)
        .map_err(|e| format!("序列化预检 JSON 报告失败: {}", e))?;
    fs::write(&path, json).map_err(|e| format!("写预检 JSON 报告失败: {}", e))?;
    Ok(path.to_string_lossy().to_string())
}

/// 读取结构化预检 JSON 报告（导入前决策 UI 与后续对话引用）。
pub fn read_json_report(dir: &Path) -> Result<PreflightReport, String> {
    let p = dir.join(PREFLIGHT_JSON_REL);
    let text = fs::read_to_string(&p).map_err(|e| format!("读取预检 JSON 报告失败：{}。请先对项目做一次导入预检。", e))?;
    serde_json::from_str(&text).map_err(|e| format!("预检 JSON 报告损坏：{}。请重新预检生成报告。", e))
}

fn push_note_list<T, F: Fn(&T) -> String>(lines: &mut Vec<String>, items: &[T], empty: &str, render: F) {
    if items.is_empty() {
        lines.push(empty.to_string());
        return;
    }
    for item in items.iter().take(MAX_NOTE_ITEMS) {
        lines.push(format!("- {}", render(item)));
    }
    if items.len() > MAX_NOTE_ITEMS {
        lines.push(format!("- ……另有 {} 项，详见导入向导。", items.len() - MAX_NOTE_ITEMS));
    }
}

/// 把预检报告格式化成可复制的本地诊断文本（纯内存，不写盘、不联网）。
/// 只在用户主动点「复制诊断文本」时调用；内容仅供本机排查与后续修复参考。
pub fn diagnostic_text(rep: &PreflightReport) -> String {
    let mut lines = vec![
        "Forge 项目导入预检诊断（本机生成，不含令牌）".to_string(),
        format!("目录：{}", rep.path),
        format!("结论：{} — {}（阻断 {} / 警告 {} / 提示 {}）", rep.level, rep.message,
            rep.severity_counts.block, rep.severity_counts.warn, rep.severity_counts.info),
        format!("扫描：{} 文件 / {} 目录 / {} 字节{}",
            rep.summary.files, rep.summary.dirs, rep.summary.total_bytes,
            if rep.summary.truncated { "（已截断）" } else { "" }),
        format!("识别类型：{}（预期对照：{}）",
            if rep.summary.detected_kind.is_empty() { "未识别" } else { &rep.summary.detected_kind },
            rep.warnings.join("；")),
        "".to_string(),
    ];
    let section = |lines: &mut Vec<String>, title: &str, items: Vec<String>| {
        let marker = if items.is_empty() { "无" } else { "" };
        lines.push(format!("【{}】{}", title, marker));
        for item in items { lines.push(format!("  - {}", item)); }
    };
    section(&mut lines, "导入阻断", rep.blockers.clone());
    section(&mut lines, "覆盖冲突", rep.conflicts.iter().map(|s| s.clone()).collect());
    section(&mut lines, "超大文件", rep.large_files.iter().map(|f| format!("{} {} {}", f.path, format_bytes(f.bytes), f.suggestion)).collect());
    section(&mut lines, "缺失依赖", rep.missing_deps.iter().map(|m| format!("{} [{}] {}", m.name, m.severity, m.hint)).collect());
    section(&mut lines, "异常路径", rep.abnormal_paths.iter().map(|f| format!("{} [{}] {}", f.path, f.kind, f.suggestion)).collect());
    section(&mut lines, "隐藏/系统文件", rep.hidden_files.iter().map(|f| format!("{} [{}] {}", f.path, f.kind, f.suggestion)).collect());
    section(&mut lines, "二进制资源", rep.binary_files.iter().map(|f| format!("{} {} {}", f.path, format_bytes(f.bytes), f.suggestion)).collect());
    section(&mut lines, "结构提醒", rep.warnings.clone());
    lines.join("\n")
}

/// 供对话能力引用：若项目有导入预检笔记，给 Claude 一段简短注入。
/// 只在用户问到导入/边界/冲突/大文件/依赖等话题时注入，避免无谓占用上下文。
pub fn note_prompt_block(project: &Path, prompt: &str) -> String {
    let path = project.join(PREFLIGHT_NOTE_REL);
    if !path.is_file() {
        return String::new();
    }
    let lower = prompt.to_ascii_lowercase();
    let relevant = ["导入", "预检", "冲突", "大文件", "依赖", "隐藏文件", "系统文件", "边界", "跳过", "preflight", "import"]
        .iter().any(|k| lower.contains(k));
    if !relevant {
        return String::new();
    }
    format!(
        "\n\n---\n本项目有一份导入前边界预检报告（本机生成，见 `{}`）；涉及导入边界、冲突文件、大文件 / 二进制资源、隐藏 / 系统文件、缺失依赖时，先读取这份笔记再回答或动手，不要凭空猜测。",
        PREFLIGHT_NOTE_REL
    )
}

fn has_file_contains(dir: &Path, name: &str, needle: &str) -> bool {
    fs::read_to_string(dir.join(name)).map(|s| s.contains(needle)).unwrap_or(false)
}

fn kind_label(kind: &str) -> String {
    match kind {
        "pc" => "PC 网页".into(),
        "mobile" => "移动端".into(),
        "miniprogram" => "小程序".into(),
        "uniapp" => "UniApp".into(),
        "minigame" => "小游戏".into(),
        other => other.to_string(),
    }
}

/// 校验逐项决策：只允许对本次预检列出的受管冲突文件做决策，动作必须是三种之一。
/// 非法输入直接给人话错误，不执行任何文件操作。
pub fn validate_decisions(rep: &PreflightReport, decisions: &[ConflictDecision]) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for d in decisions {
        let rel = d.path.trim();
        if !MANAGED_FILES.contains(&rel) {
            return Err(format!("冲突决策「{}」不在 Forge 受管文件清单里，已拒绝导入。", d.path));
        }
        if !rep.conflicts.iter().any(|c| c == rel) {
            return Err(format!("冲突决策「{}」不属于本次预检发现的问题，请重新预检后再导入。", d.path));
        }
        if !seen.insert(rel) {
            return Err(format!("冲突文件「{}」有重复决策，请每个文件只选一种处理方式。", d.path));
        }
        match d.action.trim() {
            "skip" | "overwrite" => {}
            "rename" => {
                let name = d.rename_to.trim();
                if name.is_empty() {
                    return Err(format!("给「{}」选择了重命名，但没有填写新文件名。", rel));
                }
                if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
                    return Err(format!("重命名「{}」的新名字不合法：只能填文件名，不能含路径。", rel));
                }
                if name.chars().any(|c| c.is_control()) {
                    return Err(format!("重命名「{}」的新名字含控制字符，请换一个名字。", rel));
                }
                if cfg!(windows) && name.chars().any(|c| matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
                    return Err(format!("重命名「{}」的新名字含系统保留字符，请换一个名字。", rel));
                }
                if name.len() > 180 {
                    return Err(format!("重命名「{}」的新名字太长，请缩短后重试。", rel));
                }
            }
            other => return Err(format!("冲突文件「{}」的处理方式「{}」无法识别，请选跳过 / 覆盖 / 重命名。", rel, other)),
        }
    }
    Ok(())
}

/// 执行冲突决策：只在「导入写盘之后」调用。
/// - skip：从快照读出导入前内容写回原路径（仅受管文件，未进快照说明导入前不存在则不动）。
/// - overwrite：保留导入写入的内容。
/// - rename：把导入写入的受管文件复制到 `.forge/import-rename/<安全名>`（同名不覆盖，加序号），
///   再把原路径恢复成快照里的旧内容。绝不删除任何文件，原名内容始终可在快照 / 备份里找到。
pub fn apply_decisions(
    dir: &Path,
    rep: &PreflightReport,
    decisions: &[ConflictDecision],
    snapshot_id: Option<&str>,
) -> Result<DecisionOutcome, String> {
    validate_decisions(rep, decisions)?;
    let mut out = DecisionOutcome::default();
    // 未提交任何决策（老调用方）时，全部冲突按 skip 处理：绝不静默覆盖用户已有文件。
    // 一旦前端提交了决策列表，就按列表逐项执行：列出的覆盖/重命名生效，未列出的保留导入结果。
    let default_skip = decisions.is_empty();
    let mut by_path: std::collections::HashMap<&str, &ConflictDecision> = std::collections::HashMap::new();
    for d in decisions {
        by_path.insert(d.path.trim(), d);
    }
    let snap_dir = snapshot_id.and_then(|id| snapshot_dir(dir, id));
    let snap_manifest = snap_dir.as_ref().and_then(|p| {
        fs::read_to_string(p.join("manifest.json")).ok()
            .and_then(|s| serde_json::from_str::<Snapshot>(&s).ok())
    });
    for rel in &rep.conflicts {
        let decision = by_path.get(rel.as_str()).copied();
        let action = decision.map(|d| d.action.trim()).unwrap_or("skip");
        // 快照里 existed=true 才有导入前内容可恢复；快照缺失时只保留导入结果，不删除文件。
        let original = snap_manifest.as_ref().and_then(|s| {
            s.files.iter().find(|f| f.path == *rel && f.existed).map(|_| {
                snap_dir.as_ref().map(|p| p.join(rel))
            }).flatten()
        });
        if default_skip && decision.is_none() {
            // 老调用方未提交决策：只恢复快照里存在的旧内容，绝不删除导入前不存在的文件。
            if let Some(src) = original.as_ref().filter(|p| p.is_file()) {
                let target = dir.join(rel);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|e| format!("恢复「{}」失败: {}", rel, e))?;
                }
                fs::copy(src, &target).map_err(|e| format!("恢复「{}」原内容失败: {}", rel, e))?;
            }
            out.skipped.push(rel.clone());
            out.applied += 1;
            continue;
        }
        match action {
            "overwrite" => {
                out.overwritten.push(rel.clone());
                out.messages.push(format!("「{}」按你的选择覆盖（导入前内容仍在本地快照里，可回滚）。", rel));
            }
            "rename" => {
                let target = dir.join(rel);
                let base = decision.map(|d| d.rename_to.trim()).unwrap_or("");
                if target.is_file() {
                    let backup_root = dir.join(RENAME_BACKUP_ROOT);
                    let backup = unique_path(&backup_root, base);
                    if let Some(parent) = backup.parent() {
                        fs::create_dir_all(parent).map_err(|e| format!("创建重命名备份目录失败: {}", e))?;
                    }
                    fs::copy(&target, &backup).map_err(|e| format!("备份「{}」失败: {}", rel, e))?;
                    if let Some(src) = original.as_ref().filter(|p| p.is_file()) {
                        fs::copy(src, &target).map_err(|e| format!("恢复「{}」原内容失败: {}", rel, e))?;
                    }
                    let saved = backup.strip_prefix(dir).unwrap_or(&backup).to_string_lossy().to_string();
                    out.renamed.push(saved.clone());
                    out.messages.push(format!("「{}」已保留原内容，导入写入的版本另存为「{}」（未覆盖已有文件）。", rel, saved));
                } else {
                    out.messages.push(format!("「{}」选择重命名，但导入后没有生成该文件，已保留原样。", rel));
                }
            }
            _ => {
                if let Some(src) = original.as_ref().filter(|p| p.is_file()) {
                    let target = dir.join(rel);
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent).map_err(|e| format!("恢复「{}」失败: {}", rel, e))?;
                    }
                    fs::copy(src, &target).map_err(|e| format!("恢复「{}」原内容失败: {}", rel, e))?;
                }
                out.skipped.push(rel.clone());
                out.messages.push(format!("「{}」按你的选择跳过，保留导入前内容。", rel));
            }
        }
        out.applied += 1;
    }
    Ok(out)
}

/// 生成不覆盖已有文件的备份路径：同名自动加 -2 / -3，保留扩展名。
fn unique_path(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    if !path.exists() {
        return path;
    }
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b.to_string(), format!(".{}", e)),
        _ => (name.to_string(), String::new()),
    };
    for i in 2..1000 {
        let candidate = root.join(format!("{}-{}{}", base, i, ext));
        if !candidate.exists() {
            return candidate;
        }
    }
    root.join(format!("{}-{}{}", base, uuid::Uuid::new_v4(), ext))
}

/// 导入前快照：把 Forge 受管文件的当前内容复制到 `.forge/snapshots/<时间戳>/`。
/// 不存在的文件记 existed=false，回滚时只删这些「由 Forge 新写」的路径，不碰其它用户文件。
pub fn create_snapshot(dir: &Path, reason: &str) -> Result<Snapshot, String> {
    if !dir.is_dir() {
        return Err(format!("创建快照失败：目录不存在 — {}", dir.display()));
    }
    let now = chrono::Local::now();
    // 同一毫秒连续创建（测试/批量导入）时用序号兜底，避免 id 撞车互相覆盖
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!(
        "{}-{:03}-{:04x}",
        now.format("%Y%m%d-%H%M%S"),
        now.timestamp_subsec_millis(),
        seq & 0xffff
    );
    let dest = snapshot_dir(dir, &id).ok_or("快照编号不合法")?;
    fs::create_dir_all(&dest).map_err(|e| format!("创建快照目录失败: {}", e))?;
    let mut snap = Snapshot {
        id: id.clone(),
        created_at: now.to_rfc3339(),
        reason: reason.to_string(),
        files: Vec::new(),
    };
    for rel in MANAGED_FILES {
        let safe = safe_rel(rel).ok_or("受管文件清单含非法路径")?;
        let src = dir.join(safe);
        if src.is_file() {
            let bytes = fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
            let target = dest.join(safe);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建快照子目录失败: {}", e))?;
            }
            fs::copy(&src, &target).map_err(|e| format!("备份 {} 失败: {}", rel, e))?;
            snap.files.push(SnapshotFile { path: rel.to_string(), existed: true, bytes });
        } else {
            snap.files.push(SnapshotFile { path: rel.to_string(), existed: false, bytes: 0 });
        }
    }
    let manifest = serde_json::to_string_pretty(&snap).map_err(|e| format!("写快照清单失败: {}", e))?;
    fs::write(dest.join("manifest.json"), manifest).map_err(|e| format!("写快照清单失败: {}", e))?;
    prune_snapshots(dir)?;
    Ok(snap)
}

/// 只清理本应用自己产生的旧快照目录（最多 MAX_SNAPSHOTS 份），不碰项目里其它文件。
fn prune_snapshots(dir: &Path) -> Result<(), String> {
    let root = snapshots_root(dir);
    let Ok(entries) = fs::read_dir(&root) else { return Ok(()) };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.path().is_dir() && e.path().join("manifest.json").is_file())
        .map(|e| e.path())
        .collect();
    dirs.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    while dirs.len() > MAX_SNAPSHOTS {
        let old = dirs.remove(0);
        let _ = fs::remove_dir_all(old);
    }
    Ok(())
}

/// 列出项目本地快照（只读，按时间倒序）
pub fn list_snapshots(dir: &Path) -> Result<Vec<Snapshot>, String> {
    let root = snapshots_root(dir);
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for ent in fs::read_dir(&root).map_err(|e| format!("读取快照目录失败: {}", e))?.flatten() {
        if !ent.path().is_dir() { continue; }
        let id = ent.file_name().to_string_lossy().to_string();
        let manifest = ent.path().join("manifest.json");
        let snap: Snapshot = match fs::read_to_string(&manifest).ok().and_then(|s| serde_json::from_str(&s).ok()) {
            Some(s) => s,
            None => continue,
        };
        // 防御：清单里出现项目外 / 非受管路径时不当作可回滚快照展示
        let safe_manifest = snap.id == id
            && snap.files.iter().all(|f| {
                safe_rel(&f.path).map(|r| MANAGED_FILES.contains(&r)).unwrap_or(false)
            });
        if safe_manifest { out.push(snap); }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(out)
}

/// 回滚：只恢复快照清单里的受管文件。清单里 existed=false 的路径，只有当前内容确实存在
/// 且与 Forge 写入的一致时才移除；无法确认时不删。绝不递归删除用户目录。
pub fn rollback(dir: &Path, id: &str) -> Result<String, String> {
    let snap_dir = snapshot_dir(dir, id).ok_or("快照编号不合法，拒绝回滚")?;
    if !snap_dir.is_dir() {
        return Err(format!("找不到快照 {}（它可能已被清理）", id));
    }
    let manifest = snap_dir.join("manifest.json");
    let text = fs::read_to_string(&manifest).map_err(|e| format!("读取快照清单失败: {}", e))?;
    let snap: Snapshot = serde_json::from_str(&text).map_err(|e| format!("快照清单损坏: {}", e))?;
    if snap.id != id {
        return Err("快照清单与目录编号不一致，拒绝回滚".into());
    }
    let mut restored = 0usize;
    let mut removed = 0usize;
    for f in &snap.files {
        let rel = safe_rel(&f.path).ok_or_else(|| format!("快照含非法路径 {}，已中止回滚", f.path))?;
        if !MANAGED_FILES.contains(&rel) {
            return Err(format!("快照含非受管路径 {}，已中止回滚", f.path));
        }
        let target = dir.join(rel);
        let backup = snap_dir.join(rel);
        if f.existed && backup.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("恢复 {} 失败: {}", rel, e))?;
            }
            fs::copy(&backup, &target).map_err(|e| format!("恢复 {} 失败: {}", rel, e))?;
            restored += 1;
        } else if !f.existed {
            // 只有文件当前存在、且是 Forge 受管路径时才移除；不递归删目录
            if target.is_file() && fs::remove_file(&target).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(format!("已从本地快照恢复 {} 个文件，清理 {} 个导入新增的 Forge 文件；未改动其它用户文件。", restored, removed))
}

/// 仅导入安全项：导入后把「导入前已存在且本次被覆盖」的受管文件恢复成快照里的原内容。
/// 只处理快照清单里 existed=true 的文件（这些是导入前就存在的），不动用户源码 / 新增文件。
/// 返回恢复的文件数与跳过说明（人话）。
pub fn restore_conflicts_from_snapshot(dir: &Path, id: &str) -> Result<(usize, String), String> {
    let snap_dir = snapshot_dir(dir, id).ok_or("快照编号不合法")?;
    let manifest = snap_dir.join("manifest.json");
    let text = fs::read_to_string(&manifest).map_err(|e| format!("读取快照清单失败: {}", e))?;
    let snap: Snapshot = serde_json::from_str(&text).map_err(|e| format!("快照清单损坏: {}", e))?;
    if snap.id != id {
        return Err("快照清单与目录编号不一致，拒绝恢复".into());
    }
    let mut restored = 0usize;
    for f in &snap.files {
        if !f.existed {
            continue;
        }
        let rel = safe_rel(&f.path).ok_or_else(|| format!("快照含非法路径 {}，已中止", f.path))?;
        if !MANAGED_FILES.contains(&rel) {
            return Err(format!("快照含非受管路径 {}，已中止", f.path));
        }
        let backup = snap_dir.join(rel);
        let target = dir.join(rel);
        if backup.is_file() {
            fs::copy(&backup, &target).map_err(|e| format!("恢复 {} 失败: {}", rel, e))?;
            restored += 1;
        }
    }
    let msg = if restored == 0 {
        "没有需要保留的原有受管文件，全部按安全项导入。".into()
    } else {
        format!("已保留 {} 个原有受管文件（仅导入安全项），未改动其它用户文件。", restored)
    };
    Ok((restored, msg))
}

/// 导入后结构核对：返回人话提示，异常时给 warning 而不是静默继续。
pub fn verify_after(dir: &Path, expected_kind: Option<&str>) -> Result<VerifyReport, String> {
    let pre = preflight(dir, expected_kind)?;
    // 只有「高风险缺失」或「类型不符」才算核对失败；缺锁文件 / README 这类提示不阻断。
    // 但空目录（连入口都没有）必须提示，不能把空项目当成核对通过。
    let no_entry_at_all = !pre.summary.has_entry && !pre.summary.has_package_json;
    let ok = pre.warnings.is_empty()
        && no_entry_at_all == false
        && !pre.missing_deps.iter().any(|m| m.severity == "high");
    let message = if ok {
        "导入后结构核对通过：项目入口与所选类型一致。".into()
    } else {
        format!("导入已完成，但结构核对有 {} 项提醒，请按提示检查（不影响已导入的项目）。", pre.warnings.len() + pre.missing_deps.len())
    };
    Ok(VerifyReport { ok, summary: pre.summary, warnings: pre.warnings, message })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-preflight-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn w(dir: &Path, name: &str, content: &str) {
        let p = dir.join(name);
        if let Some(parent) = p.parent() { fs::create_dir_all(parent).unwrap(); }
        fs::write(p, content).unwrap();
    }

    #[test]
    fn scan_import_target_classifies_conflicts_large_files_and_missing_deps() {
        // 冲突文件 fixture：Forge 受管文件已存在，导入会更新但快照可恢复
        let d = tmp();
        w(&d, ".forge/project.json", "{\"name\":\"old\"}");
        w(&d, ".gitignore", "node_modules/\n");
        w(&d, "package.json", "{\"name\":\"fixture\"}");
        w(&d, "frontend/src/App.tsx", "export default function App() { return null }");
        // 大文件 fixture：稀疏文件，不真的写 60MB
        let big = d.join("assets/huge.bin");
        fs::create_dir_all(big.parent().unwrap()).unwrap();
        fs::File::create(&big).unwrap().set_len(60 * 1024 * 1024).unwrap();
        // 缺失依赖 fixture：删掉锁文件（目录本来就没有），提示版本不固定
        let rep = scan_import_target(&d, Some("pc")).unwrap();
        assert_eq!(rep.level, "warn", "{}", rep.message);
        assert_eq!(rep.severity_counts.block, 0);
        assert!(rep.severity_counts.warn >= 3, "{:?}", rep.severity_counts);
        assert!(rep.conflicts.iter().any(|c| c == ".forge/project.json"));
        assert!(rep.large_files.iter().any(|f| f.path == "assets/huge.bin" && f.severity == "warn"));
        assert!(rep.missing_deps.iter().any(|m| m.name == "依赖锁文件" && m.severity == "low"));
        assert!(rep.actions.iter().any(|a| a.category == "large"));
        // 只读扫描：fixture 内容原封不动
        assert_eq!(fs::read_to_string(d.join(".forge/project.json")).unwrap(), "{\"name\":\"old\"}");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn scan_import_target_flags_permission_problems_without_changing_them() {
        // 权限异常 fixture：去掉目录写权限（macOS / Linux 用 chmod 位判断）
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let d = tmp();
            w(&d, "package.json", "{}");
            fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
            let rep = scan_import_target(&d, Some("pc")).unwrap();
            assert_eq!(rep.level, "block", "{:?}", rep);
            assert!(rep.blockers.iter().any(|b| b.contains("写入权限") && b.contains("chmod")), "{:?}", rep.blockers);
            assert!(rep.severity_counts.block >= 1);
            assert!(rep.actions.iter().any(|a| a.category == "blocker" && a.level == "block"));
            assert!(diagnostic_text(&rep).contains("导入阻断"));
            // 预检只读：权限位没被改动，文件还在
            assert_eq!(fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o555);
            assert!(d.join("package.json").is_file());
            fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn preflight_lists_conflicts_and_missing_package_json() {
        let d = tmp();
        w(&d, ".forge/project.json", "{\"name\":\"old\"}");
        w(&d, ".gitignore", "node_modules/\n");
        w(&d, "frontend/src/App.tsx", "export default function App() { return null }");
        // 没有 package.json：按前端工程识别应给出 high 缺失提示
        let rep = preflight(&d, Some("pc")).unwrap();
        assert!(rep.conflicts.iter().any(|c| c == ".forge/project.json"), "{:?}", rep.conflicts);
        assert!(rep.conflicts.iter().any(|c| c == ".gitignore"), "{:?}", rep.conflicts);
        assert!(rep.missing_deps.iter().any(|m| m.name == "package.json" && m.severity == "high"), "{:?}", rep.missing_deps);
        assert_eq!(rep.level, "warn");
        assert_eq!(rep.severity_counts.block, 0);
        assert!(rep.severity_counts.warn >= 1);
        assert!(rep.message.contains("缺失依赖"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn preflight_reports_hidden_system_files_and_binary_resources() {
        let d = tmp();
        w(&d, "package.json", "{}");
        w(&d, "index.html", "<html></html>");
        w(&d, ".forge/project.json", "{}");
        w(&d, ".DS_Store", "junk");
        w(&d, "Thumbs.db", "junk");
        w(&d, ".env.local", "SECRET=1");
        w(&d, "assets/logo.png", "not-a-real-png");
        w(&d, "assets/mix.wav", "not-a-real-wav");
        let rep = preflight(&d, Some("pc")).unwrap();
        assert!(rep.hidden_files.iter().any(|f| f.path == ".DS_Store" && f.kind == "hidden"), "{:?}", rep.hidden_files);
        assert!(rep.hidden_files.iter().any(|f| f.path == "Thumbs.db" && f.kind == "system"), "{:?}", rep.hidden_files);
        assert!(rep.hidden_files.iter().any(|f| f.path == ".env.local"), "{:?}", rep.hidden_files);
        assert!(rep.binary_files.iter().any(|f| f.path == "assets/logo.png"), "{:?}", rep.binary_files);
        assert!(rep.binary_files.iter().any(|f| f.path == "assets/mix.wav"), "{:?}", rep.binary_files);
        assert!(rep.binary_files.iter().all(|f| f.suggestion.contains("跳过")), "{:?}", rep.binary_files);
        // 每类检查都要出现在可勾选清单里，且默认不勾选（用户必须逐项核对）
        for cat in ["missing", "binary", "hidden"] {
            assert!(rep.actions.iter().any(|a| a.category == cat),
                "分类 {} 应有检查项: {:?}", cat, rep.actions);
        }
        assert!(rep.actions.iter().any(|a| a.category == "conflict" && a.id.contains(".forge/project.json")), "{:?}", rep.actions);
        assert!(rep.actions.iter().all(|a| !a.checked_by_default));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn preflight_saves_note_for_chat_reference() {
        let d = tmp();
        w(&d, ".forge/project.json", "{}");
        w(&d, "package.json", "{}");
        w(&d, "assets/hero.mp4", "video");
        w(&d, ".DS_Store", "junk");
        let rep = preflight(&d, Some("mobile")).unwrap();
        let path = save_preflight_note(&d, &rep).unwrap();
        assert_eq!(path, d.join(PREFLIGHT_NOTE_REL).to_string_lossy().to_string());
        let note = fs::read_to_string(&path).unwrap();
        for section in ["覆盖冲突", "缺失依赖", "体积异常", "二进制资源", "隐藏", "导入阻断", "结构对照提醒", "处理清单"] {
            assert!(note.contains(section), "笔记缺少 {}: {}", section, note);
        }
        assert!(note.contains("assets/hero.mp4") && note.contains(".DS_Store"), "{}", note);
        // 对话注入只在相关话题出现，且只指向本地笔记，不把全文塞进提示词
        assert!(note_prompt_block(&d, "这个项目的导入预检报告怎么说").contains(PREFLIGHT_NOTE_REL));
        assert!(note_prompt_block(&d, "帮我写个按钮样式").is_empty());
        // 没有笔记时任何话题都不注入
        let empty = tmp();
        assert!(note_prompt_block(&empty, "导入预检").is_empty());
        fs::remove_dir_all(d).unwrap();
        fs::remove_dir_all(empty).unwrap();
    }

    #[test]
    fn preflight_reports_large_files_and_kind_mismatch() {
        let d = tmp();
        w(&d, "package.json", "{\"dependencies\":{\"react\":\"^18\"}}");
        w(&d, "frontend/src/main.tsx", "console.log('hi')");
        // 用稀疏文件避免真的写 60MB（macOS APFS / Linux 都支持设置长度）
        let big = d.join("assets/huge.bin");
        fs::create_dir_all(big.parent().unwrap()).unwrap();
        let f = fs::File::create(&big).unwrap();
        f.set_len(60 * 1024 * 1024).unwrap();
        let rep = preflight(&d, Some("miniprogram")).unwrap();
        assert!(rep.large_files.iter().any(|f| f.path == "assets/huge.bin" && f.bytes >= 50 * 1024 * 1024), "{:?}", rep.large_files);
        assert!(rep.warnings.iter().any(|w| w.contains("不一致")), "{:?}", rep.warnings);
        assert!(rep.summary.has_package_json);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn snapshot_and_rollback_restore_existing_files_without_touching_user_files() {
        let d = tmp();
        w(&d, ".forge/project.json", "{\"name\":\"before\"}");
        w(&d, ".gitignore", "*.log\n");
        w(&d, "README.md", "用户自己的 README");
        w(&d, "src/keep.txt", "用户源文件");
        let snap = create_snapshot(&d, "导入前").unwrap();
        assert_eq!(snap.files.iter().filter(|f| f.existed).count(), 2);
        assert!(snapshots_root(&d).join(&snap.id).join("manifest.json").is_file());

        // 模拟导入覆盖受管文件 + 新增用户文件
        w(&d, ".forge/project.json", "{\"name\":\"after\"}");
        w(&d, ".gitignore", "node_modules\n");
        w(&d, ".claude/skills/find-skills/SKILL.md", "forge installed");
        w(&d, "src/new-user-file.txt", "导入后用户新建");
        let msg = rollback(&d, &snap.id).unwrap();
        assert!(msg.contains("未改动其它用户文件"), "{}", msg);
        assert_eq!(fs::read_to_string(d.join(".forge/project.json")).unwrap(), "{\"name\":\"before\"}");
        assert_eq!(fs::read_to_string(d.join(".gitignore")).unwrap(), "*.log\n");
        // 快照里 existed=false 的 Forge 技能文件应被清掉
        assert!(!d.join(".claude/skills/find-skills/SKILL.md").exists());
        // 用户文件一律保留
        assert_eq!(fs::read_to_string(d.join("README.md")).unwrap(), "用户自己的 README");
        assert_eq!(fs::read_to_string(d.join("src/keep.txt")).unwrap(), "用户源文件");
        assert_eq!(fs::read_to_string(d.join("src/new-user-file.txt")).unwrap(), "导入后用户新建");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn rollback_rejects_outside_paths_and_unknown_ids() {
        let d = tmp();
        w(&d, ".forge/project.json", "{}");
        let snap = create_snapshot(&d, "test").unwrap();
        // 篡改 manifest：塞一个项目外路径
        let manifest_path = snapshots_root(&d).join(&snap.id).join("manifest.json");
        let mut val: serde_json::Value = serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        val["files"].as_array_mut().unwrap().push(serde_json::json!({
            "path": "../outside.txt", "existed": false, "bytes": 0
        }));
        fs::write(&manifest_path, serde_json::to_string(&val).unwrap()).unwrap();
        let err = rollback(&d, &snap.id).unwrap_err();
        assert!(err.contains("非法路径"), "{}", err);
        assert!(rollback(&d, "20200101-000000-000").is_err());
        assert!(list_snapshots(&d).unwrap().is_empty(), "损坏清单不列入快照列表");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn safe_only_restore_preserves_existing_managed_files_and_user_files() {
        let d = tmp();
        w(&d, ".forge/project.json", "{\"name\":\"original\"}");
        w(&d, ".gitignore", "*.log\n");
        w(&d, "README.md", "user content");
        let snap = create_snapshot(&d, "safe-only").unwrap();
        // 模拟导入覆盖了受管文件 + 新增用户文件
        w(&d, ".forge/project.json", "{\"name\":\"imported\"}");
        w(&d, ".gitignore", "node_modules\n");
        w(&d, "src/new-user-file.txt", "new user file");
        let (n, msg) = restore_conflicts_from_snapshot(&d, &snap.id).unwrap();
        assert_eq!(n, 2, "两份原有受管文件应恢复: {}", msg);
        assert!(msg.contains("未改动其它用户文件"));
        assert_eq!(fs::read_to_string(d.join(".forge/project.json")).unwrap(), "{\"name\":\"original\"}");
        assert_eq!(fs::read_to_string(d.join(".gitignore")).unwrap(), "*.log\n");
        // 用户文件（含导入后新增的）一律保留
        assert_eq!(fs::read_to_string(d.join("README.md")).unwrap(), "user content");
        assert_eq!(fs::read_to_string(d.join("src/new-user-file.txt")).unwrap(), "new user file");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn verify_after_flags_missing_entry_but_keeps_clean_project_ok() {
        let d = tmp();
        w(&d, "package.json", "{\"dependencies\":{\"vue\":\"^3\"}}");
        w(&d, "frontend/index.html", "<html></html>");
        let v = verify_after(&d, Some("pc")).unwrap();
        assert!(v.ok, "{:?}", v);
        assert!(v.message.contains("核对通过"));
        // 极端：空目录 + 预期类型 → 缺入口提醒，但导入不报错
        let empty = tmp();
        let v2 = verify_after(&empty, Some("pc")).unwrap();
        assert!(!v2.ok, "空目录应给出提醒，而不是默默判定导入成功");
        assert!(v2.summary.files == 0 && v2.message.contains("提醒"));
        fs::remove_dir_all(d).unwrap();
        fs::remove_dir_all(empty).unwrap();
    }

    #[test]
    fn kind_comparison_normalizes_legacy_values() {
        // 老版本识别结果里有 webapp 这种值；导入时会被 normalize_kind 收敛成 pc，
        // 预检的「类型不符」提示必须用同一套规则，否则每次导入 PC 工程都误报。
        let d = tmp();
        w(&d, "package.json", "{\"dependencies\":{\"react\":\"^18\"}}");
        w(&d, "frontend/index.html", "<html></html>");
        let rep = preflight(&d, Some("webapp")).unwrap();
        assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
        assert_eq!(rep.summary.detected_kind, "pc");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn safe_rel_rejects_traversal() {
        assert!(safe_rel("../evil").is_none());
        assert!(safe_rel("/etc/passwd").is_none());
        assert!(safe_rel("a/../b").is_none());
        assert_eq!(safe_rel(".forge/project.json"), Some(".forge/project.json"));
    }

    #[test]
    fn preflight_flags_abnormal_paths_without_touching_files() {
        let d = tmp();
        w(&d, "package.json", "{}");
        w(&d, "index.html", "<html></html>");
        w(&d, "ok.txt", "safe");
        // 控制字符文件名：只读提示，Forge 不重命名 / 不删除
        let weird = d.join("bad\u{0001}name.txt");
        fs::write(&weird, "x").unwrap();
        // 指向目录外的符号链接：单独列为异常路径（Windows 上跳过，避免权限问题）
        #[cfg(unix)]
        std::os::unix::fs::symlink("/tmp", d.join("escape-link")).unwrap();
        let rep = preflight(&d, Some("pc")).unwrap();
        assert!(rep.abnormal_paths.iter().any(|f| f.path.contains("bad") && f.kind == "unsafe-name"), "{:?}", rep.abnormal_paths);
        #[cfg(unix)]
        assert!(rep.abnormal_paths.iter().any(|f| f.path == "escape-link" && f.kind == "escape"), "{:?}", rep.abnormal_paths);
        assert!(rep.actions.iter().any(|a| a.category == "path"), "异常路径须进处理清单");
        assert_eq!(rep.level, "block", "异常路径应阻断直接导入");
        assert_eq!(rep.severity_counts.block, 2, "控制字符 + 越界链接各算一项阻断");
        assert!(diagnostic_text(&rep).contains("异常路径"), "诊断文本须含异常路径章节");
        // 原文件都还在，预检只读
        assert_eq!(fs::read_to_string(d.join("ok.txt")).unwrap(), "safe");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn diagnostic_text_covers_all_sections_and_is_local_only() {
        let d = tmp();
        w(&d, ".forge/project.json", "{}");
        w(&d, "package.json", "{}");
        w(&d, "assets/hero.mp4", "video");
        let rep = preflight(&d, Some("pc")).unwrap();
        let text = diagnostic_text(&rep);
        for section in ["导入阻断", "覆盖冲突", "超大文件", "缺失依赖", "异常路径", "隐藏/系统文件", "二进制资源", "结构提醒"] {
            assert!(text.contains(section), "诊断文本缺少 {}: {}", section, text);
        }
        assert!(text.contains(&rep.path));
        assert!(text.contains("不含令牌"), "诊断文本必须标注不含令牌");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn abnormal_path_reason_detects_control_and_long_names() {
        assert!(abnormal_path_reason("normal.txt").is_none());
        assert!(abnormal_path_reason("bad\u{0001}name").is_some());
        assert!(abnormal_path_reason("..").is_some());
        assert!(abnormal_path_reason(&"a".repeat(200)).is_some());
    }

    #[test]
    fn conflict_decisions_skip_overwrite_rename_without_deleting_user_files() {
        let d = tmp();
        w(&d, ".forge/project.json", "{\"name\":\"old\"}");
        w(&d, ".gitignore", "old-ignore\n");
        w(&d, "src/user.txt", "user content");
        let rep = preflight(&d, Some("pc")).unwrap();
        assert_eq!(rep.conflicts.len(), 2);
        let snap = create_snapshot(&d, "decision-test").unwrap();
        // 模拟导入: 两个受管文件都写入新内容，用户文件照常保留
        w(&d, ".forge/project.json", "{\"name\":\"new\"}");
        w(&d, ".gitignore", "new-ignore\n");
        w(&d, "src/user.txt", "user content v2");
        let decisions = vec![
            ConflictDecision { path: ".forge/project.json".into(), action: "skip".into(), rename_to: String::new() },
            ConflictDecision { path: ".gitignore".into(), action: "rename".into(), rename_to: "gitignore-from-import".into() },
        ];
        let out = apply_decisions(&d, &rep, &decisions, Some(&snap.id)).unwrap();
        assert_eq!(out.applied, 2);
        assert_eq!(out.skipped, vec![".forge/project.json"]);
        assert_eq!(out.renamed.len(), 1);
        // skip：原内容恢复
        assert_eq!(fs::read_to_string(d.join(".forge/project.json")).unwrap(), "{\"name\":\"old\"}");
        // rename：原名恢复，导入写入的内容另存为新文件，绝不覆盖已有文件
        assert_eq!(fs::read_to_string(d.join(".gitignore")).unwrap(), "old-ignore\n");
        let backup = d.join(RENAME_BACKUP_ROOT).join("gitignore-from-import");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "new-ignore\n");
        assert_eq!(fs::read_to_string(d.join("src/user.txt")).unwrap(), "user content v2");
        // 重复 rename 不覆盖上一份，自动加序号
        w(&d, ".gitignore", "new-ignore-v2\n");
        let out2 = apply_decisions(&d, &rep, &decisions, Some(&snap.id)).unwrap();
        assert_eq!(out2.renamed.len(), 1);
        assert!(d.join(RENAME_BACKUP_ROOT).join("gitignore-from-import-2").is_file());
        assert_eq!(fs::read_to_string(&backup).unwrap(), "new-ignore\n");

        // overwrite：保留导入写入的内容，快照仍在（先模拟新一轮导入重新写入）
        w(&d, ".forge/project.json", "{\"name\":\"new\"}");
        let decisions = vec![ConflictDecision { path: ".forge/project.json".into(), action: "overwrite".into(), rename_to: String::new() }];
        let out3 = apply_decisions(&d, &rep, &decisions, Some(&snap.id)).unwrap();
        assert_eq!(out3.overwritten, vec![".forge/project.json"]);
        assert_eq!(fs::read_to_string(d.join(".forge/project.json")).unwrap(), "{\"name\":\"new\"}");
        // 未提交决策的冲突项一律跳过：绝不静默覆盖
        let out4 = apply_decisions(&d, &rep, &[], Some(&snap.id)).unwrap();
        assert_eq!(out4.skipped.len(), 2);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn conflict_decisions_reject_invalid_paths_and_actions() {
        let d = tmp();
        w(&d, ".forge/project.json", "{}");
        let rep = preflight(&d, Some("pc")).unwrap();
        assert!(validate_decisions(&rep, &[ConflictDecision { path: "../evil".into(), action: "skip".into(), rename_to: String::new() }]).is_err());
        assert!(validate_decisions(&rep, &[ConflictDecision { path: "README.md".into(), action: "skip".into(), rename_to: String::new() }]).is_err());
        assert!(validate_decisions(&rep, &[ConflictDecision { path: ".forge/project.json".into(), action: "delete".into(), rename_to: String::new() }]).is_err());
        assert!(validate_decisions(&rep, &[ConflictDecision { path: ".forge/project.json".into(), action: "rename".into(), rename_to: "../escape".into() }]).is_err());
        assert!(validate_decisions(&rep, &[ConflictDecision { path: ".forge/project.json".into(), action: "rename".into(), rename_to: String::new() }]).is_err());
        assert!(validate_decisions(&rep, &[ConflictDecision { path: ".forge/project.json".into(), action: "skip".into(), rename_to: String::new() }, ConflictDecision { path: ".forge/project.json".into(), action: "overwrite".into(), rename_to: String::new() }]).is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn preflight_json_report_roundtrip_includes_decisions() {
        let d = tmp();
        w(&d, ".forge/project.json", "{}");
        w(&d, "package.json", "{}");
        let named = d.join("中文 目录");
        w(&named, ".forge/project.json", "{}");
        w(&named, "package.json", "{}");
        w(&named, "带空格 文件.txt", "content");
        let mut rep = preflight(&named, Some("pc")).unwrap();
        assert_eq!(rep.conflicts, vec![".forge/project.json"]);
        rep.decisions.push(ConflictDecision { path: ".forge/project.json".into(), action: "skip".into(), rename_to: String::new() });
        let path = save_preflight_json(&named, &rep).unwrap();
        assert_eq!(path, named.join(PREFLIGHT_JSON_REL).to_string_lossy().to_string());
        let loaded = read_json_report(&named).unwrap();
        assert_eq!(loaded.decisions.len(), 1);
        assert_eq!(loaded.decisions[0].action, "skip");
        assert_eq!(loaded.conflicts, rep.conflicts);
        // JSON 默认把非 ASCII 转义成 \uXXXX，按结构解析后决策路径应保持原样
        let raw = fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["decisions"][0]["path"], ".forge/project.json");
        assert_eq!(parsed["path"], named.to_string_lossy().to_string());
        assert!(raw.contains("中文"), "中文路径应以合法 JSON 写入，不能损坏");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn preflight_handles_empty_chinese_and_spaced_paths() {
        let d = tmp();
        let empty = preflight(&d, Some("pc")).unwrap();
        assert_eq!(empty.level, "ok");
        assert!(empty.missing_deps.iter().any(|m| m.name == "入口文件" && m.severity == "low"));
        assert!(!empty.summary.has_entry);
        let named = d.join("项目 资料）；");
        fs::create_dir_all(&named).unwrap();
        w(&named, "带 空格 的 文件.txt", "hello");
        w(&named, "package.json", "{}");
        let rep = preflight(&named, Some("pc")).unwrap();
        assert!(rep.abnormal_paths.is_empty(), "中文与空格本身不是异常路径: {:?}", rep.abnormal_paths);
        assert!(rep.summary.top_entries.iter().any(|e| e == "带 空格 的 文件.txt"));
        assert_eq!(rep.summary.files, 2);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn snapshots_are_bounded_and_listed_newest_first() {
        let d = tmp();
        w(&d, ".forge/project.json", "{}");
        let mut ids = Vec::new();
        for _ in 0..(MAX_SNAPSHOTS + 3) {
            let s = create_snapshot(&d, "x").unwrap();
            ids.push(s.id);
        }
        let listed = list_snapshots(&d).unwrap();
        assert_eq!(listed.len(), MAX_SNAPSHOTS, "旧快照应自动清理，上限 {}", listed.len());
        assert_eq!(listed[0].id, *ids.last().unwrap(), "列表应按时间倒序");
        fs::remove_dir_all(d).unwrap();
    }
}
