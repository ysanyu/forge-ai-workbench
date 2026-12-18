//! 对话上下文预算与项目速览卡（全部本地计算，不请求外部服务）。
//!
//! - `estimate_context`：按字符粗略估算当前会话 token 用量，给前端进度条 / 阈值提醒用；
//! - `summarize_conversation`：本地启发式摘要（不调模型），压缩时保留最近轮次与关键结论；
//! - `generate_project_brief`：只读扫描项目文件，生成技术栈 / 入口 / 命令 / 目录地图速览卡，
//!   保存到 `.forge/project-brief.md`，支持查看、编辑、清除。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_BUDGET_TOKENS: u32 = 200_000;
pub const WARN_THRESHOLD_PERCENT: u32 = 70;
pub const DEFAULT_KEEP_RECENT: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ContextMessage {
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub thinking: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextBreakdown {
    pub user: u32,
    pub assistant: u32,
    pub thinking: u32,
    pub summary: u32,
    pub overhead: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextEstimate {
    pub used_tokens: u32,
    pub budget: u32,
    pub percent: f32,
    pub threshold_percent: u32,
    pub over_threshold: bool,
    pub message_count: usize,
    pub breakdown: ContextBreakdown,
    pub suggestion: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryResult {
    pub summary: String,
    pub dropped_count: usize,
    pub kept_count: usize,
    pub tokens_before: u32,
    pub tokens_after: u32,
    pub path: String,
    pub saved_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BriefCommand {
    pub name: String,
    pub command: String,
    pub cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBrief {
    pub project: String,
    pub generated_at: String,
    pub stack: Vec<String>,
    pub entry_files: Vec<String>,
    pub commands: Vec<BriefCommand>,
    pub directory_map: String,
    pub file_count: usize,
    pub markdown: String,
    pub path: String,
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x3000..=0x303F)
}

/// 粗略估算 token：CJK 字符约 1 token/字，英文 / 数字约 4 字符 1 token，其它符号按 4 字符 1 token。
pub fn estimate_tokens(text: &str) -> u32 {
    if text.is_empty() {
        return 0;
    }
    let mut cjk = 0u32;
    let mut other = 0u32;
    for c in text.chars() {
        if is_cjk(c) {
            cjk += 1;
        } else if !c.is_whitespace() {
            other += 1;
        }
    }
    cjk + (other + 3) / 4
}

pub fn estimate_context(
    messages: &[ContextMessage],
    budget: Option<u32>,
    summary: Option<&str>,
) -> ContextEstimate {
    let budget = budget.unwrap_or(DEFAULT_BUDGET_TOKENS).max(1000);
    let mut user = 0u32;
    let mut assistant = 0u32;
    let mut thinking = 0u32;
    for m in messages {
        let t = estimate_tokens(&m.text);
        if m.role == "user" {
            user += t;
        } else {
            assistant += t;
        }
        thinking += estimate_tokens(&m.thinking);
    }
    let summary_tokens = summary.map(estimate_tokens).unwrap_or(0);
    // 每条消息的角色 / 格式开销 + 固定系统提示词开销
    let overhead = messages.len() as u32 * 12 + 1600;
    let used = user + assistant + thinking + summary_tokens + overhead;
    let percent = (used as f32 / budget as f32 * 1000.0).round() / 10.0;
    let over = percent >= WARN_THRESHOLD_PERCENT as f32;
    let suggestion = if percent >= 90.0 {
        "上下文接近上限：建议立即生成摘要并压缩历史，保留最近轮次与关键结论。".to_string()
    } else if over {
        "上下文已超过提醒阈值：建议生成摘要并压缩较早的对话记录。".to_string()
    } else {
        "上下文用量正常。".to_string()
    };
    ContextEstimate {
        used_tokens: used,
        budget,
        percent,
        threshold_percent: WARN_THRESHOLD_PERCENT,
        over_threshold: over,
        message_count: messages.len(),
        breakdown: ContextBreakdown {
            user,
            assistant,
            thinking,
            summary: summary_tokens,
            overhead,
        },
        suggestion,
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        t.chars().take(max).collect::<String>() + "…"
    }
}

fn extract_paths(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '`' {
            let start = i + 1;
            let mut j = start;
            while j < bytes.len() && bytes[j] != '`' && bytes[j] != '\n' {
                j += 1;
            }
            if j > start && j < bytes.len() && bytes[j] == '`' {
                let tok: String = bytes[start..j].iter().collect();
                let low = tok.to_lowercase();
                let looks_path = (tok.contains('/') || tok.contains('.'))
                    && !tok.contains(' ')
                    && tok.len() <= 120
                    && !low.starts_with("http");
                if looks_path && !out.contains(&tok) {
                    out.push(tok);
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// 本地摘要：从被压缩掉的较早消息里提炼用户需求、关键结论与涉及文件。
pub fn summarize_conversation(
    messages: &[ContextMessage],
    keep_recent: usize,
    project_dir: Option<&Path>,
) -> SummaryResult {
    let keep = keep_recent.min(messages.len());
    let split = messages.len().saturating_sub(keep);
    let dropped = &messages[..split];
    let kept = &messages[split..];

    let mut asks: Vec<String> = Vec::new();
    let mut points: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for m in dropped {
        for p in extract_paths(&m.text) {
            if !files.contains(&p) && files.len() < 24 {
                files.push(p);
            }
        }
        if m.role == "user" {
            let line = m.text.lines().map(str::trim).filter(|l| !l.is_empty()).next().unwrap_or("");
            if !line.is_empty() {
                let entry = truncate_chars(line, 120);
                if !asks.contains(&entry) && asks.len() < 12 {
                    asks.push(entry);
                }
            }
        } else {
            let mut picked = false;
            for raw in m.text.lines() {
                let l = raw.trim();
                if l.is_empty() {
                    continue;
                }
                let low = l.to_lowercase();
                let is_key = l.starts_with("- ")
                    || l.starts_with("* ")
                    || l.starts_with("结论")
                    || l.starts_with("已")
                    || l.starts_with("完成")
                    || l.starts_with("修复")
                    || low.starts_with("done")
                    || low.starts_with("fixed");
                if is_key {
                    let entry = truncate_chars(l.trim_start_matches(['-', '*', ' ']), 140);
                    if !entry.is_empty() && !points.contains(&entry) && points.len() < 16 {
                        points.push(entry);
                    }
                    picked = true;
                    if points.len() >= 16 {
                        break;
                    }
                }
            }
            if !picked && !m.text.trim().is_empty() && points.len() < 16 {
                let last_line = m.text.lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or("");
                let entry = truncate_chars(last_line, 140);
                if !entry.is_empty() && !points.contains(&entry) {
                    points.push(entry);
                }
            }
        }
    }

    let mut summary = String::from("# 对话摘要（本地生成）\n\n");
    summary.push_str(&format!(
        "> 已压缩较早的 {} 轮消息，保留最近 {} 条原始消息。\n\n",
        dropped.len(),
        kept.len()
    ));
    if asks.is_empty() && points.is_empty() {
        summary.push_str("较早的对话没有可提炼的需求或结论。\n");
    }
    if !asks.is_empty() {
        summary.push_str("## 关键需求\n");
        for a in &asks {
            summary.push_str(&format!("- {}\n", a));
        }
        summary.push('\n');
    }
    if !points.is_empty() {
        summary.push_str("## 关键结论\n");
        for p in &points {
            summary.push_str(&format!("- {}\n", p));
        }
        summary.push('\n');
    }
    if !files.is_empty() {
        summary.push_str("## 涉及文件\n");
        for f in &files {
            summary.push_str(&format!("- `{}`\n", f));
        }
        summary.push('\n');
    }

    let mut path = String::new();
    if let Some(dir) = project_dir {
        if let Ok(p) = summary_path(dir) {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::write(&p, &summary).is_ok() {
                path = p.to_string_lossy().to_string();
            }
        }
    }

    let tokens_before = messages.iter().map(|m| estimate_tokens(&m.text) + estimate_tokens(&m.thinking)).sum();
    let tokens_after = estimate_tokens(&summary)
        + kept.iter().map(|m| estimate_tokens(&m.text) + estimate_tokens(&m.thinking)).sum::<u32>();
    SummaryResult {
        summary,
        dropped_count: dropped.len(),
        kept_count: kept.len(),
        tokens_before,
        tokens_after,
        path,
        saved_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    }
}

fn context_dir(dir: &Path) -> PathBuf {
    dir.join(".forge").join("context")
}

pub fn summary_path(dir: &Path) -> Result<PathBuf, String> {
    Ok(context_dir(dir).join("summary.md"))
}

pub fn read_summary(dir: &Path) -> Option<String> {
    let p = summary_path(dir).ok()?;
    std::fs::read_to_string(p).ok().filter(|s| !s.trim().is_empty())
}

pub fn save_summary(dir: &Path, markdown: &str) -> Result<String, String> {
    let p = summary_path(dir)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建摘要目录失败: {}", e))?;
    }
    std::fs::write(&p, markdown).map_err(|e| format!("写入摘要失败: {}", e))?;
    Ok(p.to_string_lossy().to_string())
}

pub fn clear_summary(dir: &Path) -> Result<(), String> {
    let p = summary_path(dir)?;
    if p.exists() {
        std::fs::remove_file(&p).map_err(|e| format!("清除摘要失败: {}", e))?;
    }
    Ok(())
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "dist",
    "build",
    "target",
    ".forge",
    ".next",
    ".nuxt",
    "__pycache__",
    ".venv",
    "venv",
    "coverage",
    ".idea",
    ".vscode",
];

/// 生成目录地图（最多 depth 层，忽略依赖 / 构建产物目录，最多 90 行）。
pub fn build_directory_map(dir: &Path, depth: usize, max_lines: usize) -> (String, usize) {
    let mut lines: Vec<String> = Vec::new();
    let mut file_count = 0usize;
    fn walk(
        base: &Path,
        cur: &Path,
        depth_left: usize,
        prefix: &str,
        lines: &mut Vec<String>,
        file_count: &mut usize,
        max_lines: usize,
    ) {
        if lines.len() >= max_lines {
            return;
        }
        let Ok(rd) = std::fs::read_dir(cur) else { return };
        let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| {
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            (!is_dir, e.file_name().to_string_lossy().to_lowercase())
        });
        let total = entries.len();
        for (idx, entry) in entries.into_iter().enumerate() {
            if lines.len() >= max_lines {
                lines.push(format!("{}…（目录过多，已截断）", prefix));
                return;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let Ok(ft) = entry.file_type() else { continue };
            let last = idx + 1 == total;
            let branch = if last { "└── " } else { "├── " };
            if ft.is_dir() {
                if IGNORED_DIRS.contains(&name.as_str()) {
                    continue;
                }
                lines.push(format!("{}{}{}/", prefix, branch, name));
                if depth_left > 0 {
                    let next_prefix = format!("{}{}", prefix, if last { "    " } else { "│   " });
                    walk(base, &entry.path(), depth_left - 1, &next_prefix, lines, file_count, max_lines);
                }
            } else {
                *file_count += 1;
                lines.push(format!("{}{}{}", prefix, branch, name));
            }
        }
        let _ = base;
    }
    let root_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "project".to_string());
    lines.push(format!("{}/", root_name));
    walk(dir, dir, depth.min(4), "", &mut lines, &mut file_count, max_lines);
    (lines.join("\n"), file_count)
}

fn package_commands(dir: &Path, label: &str) -> Vec<BriefCommand> {
    let Some(pkg) = read_json(&dir.join("package.json")) else {
        return Vec::new();
    };
    let Some(scripts) = pkg.get("scripts").and_then(|s| s.as_object()) else {
        return Vec::new();
    };
    let pm = if dir.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if dir.join("yarn.lock").is_file() {
        "yarn"
    } else {
        "npm"
    };
    let mut out = Vec::new();
    for name in ["dev", "start", "build", "test", "lint", "typecheck"] {
        if let Some(script) = scripts.get(name).and_then(|v| v.as_str()) {
            if script.trim().is_empty() {
                continue;
            }
            let cmd = match pm {
                "pnpm" => format!("pnpm {}", name),
                "yarn" => format!("yarn {}", name),
                _ => format!("npm run {}", name),
            };
            out.push(BriefCommand {
                name: format!("{} · {}", label, name),
                command: cmd,
                cwd: dir.to_string_lossy().to_string(),
            });
        }
    }
    out
}

fn relative_or_dash(dir: &Path, p: &Path) -> String {
    p.strip_prefix(dir)
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|_| p.to_string_lossy().to_string())
}

fn exists_rel(dir: &Path, rel: &str) -> Option<String> {
    if dir.join(rel).exists() {
        Some(rel.to_string())
    } else {
        None
    }
}

/// 只读扫描本地项目，生成速览卡并落盘到 `.forge/project-brief.md`。
pub fn generate_project_brief(dir: &Path) -> Result<ProjectBrief, String> {
    if !dir.is_dir() {
        return Err(format!("项目目录不存在：{}", dir.display()));
    }
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let mut stack: Vec<String> = Vec::new();

    // Forge 项目元数据
    if let Some(meta) = read_json(&dir.join(".forge").join("project.json")) {
        let pick = |k: &str| meta.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let kind = pick("kind");
        let frontend = pick("frontend");
        let ui = pick("ui");
        let backend = pick("backend");
        let database = pick("database");
        if !kind.is_empty() {
            stack.push(format!("项目类型：{}", kind));
        }
        if !frontend.is_empty() {
            stack.push(format!("前端框架：{}", frontend));
        }
        if !ui.is_empty() && ui != "none" {
            stack.push(format!("UI 组件库：{}", ui));
        }
        if !backend.is_empty() && backend != "none" {
            stack.push(format!("后端：{}", backend));
        }
        if !database.is_empty() && database != "none" {
            stack.push(format!("数据库：{}", database));
        }
    }

    let roots = {
        let mut v = vec![dir.to_path_buf()];
        for sub in ["frontend", "backend"] {
            let p = dir.join(sub);
            if p.is_dir() {
                v.push(p);
            }
        }
        v
    };
    let mut commands: Vec<BriefCommand> = Vec::new();
    for root in &roots {
        let label = if root == dir {
            "根目录".to_string()
        } else {
            root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
        };
        if let Some(pkg) = read_json(&root.join("package.json")) {
            let name = pkg.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !name.is_empty() && !stack.iter().any(|s| s.contains(name)) {
                stack.push(format!("Node 包：{}", name));
            }
            if let Some(deps) = pkg.get("dependencies").and_then(|v| v.as_object()) {
                let keys: Vec<&str> = deps.keys().map(|s| s.as_str()).take(10).collect();
                if !keys.is_empty() {
                    stack.push(format!("{}依赖：{}", label, keys.join("、")));
                }
            }
            commands.extend(package_commands(root, &label));
        }
        if let Ok(cargo) = std::fs::read_to_string(root.join("Cargo.toml")) {
            if !stack.iter().any(|s| s.starts_with("Rust / Cargo")) {
                stack.push("Rust / Cargo".to_string());
            }
            if let Some(name) = cargo
                .lines()
                .find(|l| l.trim_start().starts_with("name"))
                .and_then(|l| l.split('=').nth(1))
            {
                stack.push(format!("Cargo 包：{}", name.trim().trim_matches('"')));
            }
            let cwd = root.to_string_lossy().to_string();
            for (n, c) in [("check", "cargo check"), ("test", "cargo test"), ("build", "cargo build"), ("run", "cargo run")] {
                commands.push(BriefCommand {
                    name: format!("{} · {}", label, n),
                    command: c.to_string(),
                    cwd: cwd.clone(),
                });
            }
        }
        if root.join("pyproject.toml").is_file() || root.join("requirements.txt").is_file() {
            if !stack.iter().any(|s| s.contains("Python")) {
                stack.push("Python".to_string());
            }
            commands.push(BriefCommand {
                name: format!("{} · pytest", label),
                command: "python3 -m pytest -q".into(),
                cwd: root.to_string_lossy().to_string(),
            });
        }
    }

    let mut entry_files: Vec<String> = Vec::new();
    let entry_candidates = [
        "package.json",
        "frontend/package.json",
        "index.html",
        "src/main.js",
        "src/main.jsx",
        "src/main.ts",
        "src/main.tsx",
        "src/App.jsx",
        "src/App.tsx",
        "src/App.vue",
        "frontend/index.html",
        "frontend/src/main.jsx",
        "frontend/src/main.tsx",
        "frontend/src/main.js",
        "frontend/src/main.ts",
        "frontend/src/App.vue",
        "frontend/src/App.jsx",
        "frontend/src/App.tsx",
        "backend/main.py",
        "backend/app.py",
        "backend/src/main.py",
        "backend/src/main.ts",
        "backend/src/index.js",
        "backend/src/app.js",
        "src-tauri/Cargo.toml",
        "src-tauri/src/lib.rs",
        "src-tauri/src/main.rs",
        "prototype/index.html",
        "public/index.html",
        "main.py",
        "app.py",
    ];
    if let Some(pkg) = read_json(&dir.join("package.json")) {
        for key in ["main", "module"] {
            if let Some(m) = pkg.get(key).and_then(|v| v.as_str()) {
                if !m.is_empty() && dir.join(m).exists() && !entry_files.contains(&m.to_string()) {
                    entry_files.push(m.to_string());
                }
            }
        }
    }
    for rel in entry_candidates {
        if let Some(hit) = exists_rel(dir, rel) {
            if !entry_files.contains(&hit) && entry_files.len() < 16 {
                entry_files.push(hit);
            }
        }
    }
    if stack.is_empty() {
        stack.push("未识别到常见技术栈标记文件".into());
    }
    if commands.is_empty() {
        commands.push(BriefCommand {
            name: "提示".into(),
            command: "未在 package.json / Cargo.toml / pyproject.toml 中找到常用脚本".into(),
            cwd: dir.to_string_lossy().to_string(),
        });
    }
    let (directory_map, file_count) = build_directory_map(dir, 2, 90);

    let mut md = String::new();
    md.push_str("# 项目速览卡\n\n");
    md.push_str(&format!("> 本地只读扫描生成 · {} · 目录 {}", now, dir.display()));
    md.push_str("\n\n## 技术栈\n");
    for s in &stack {
        md.push_str(&format!("- {}\n", s));
    }
    md.push_str("\n## 入口文件\n");
    if entry_files.is_empty() {
        md.push_str("- 未发现常见入口文件\n");
    } else {
        for f in &entry_files {
            md.push_str(&format!("- `{}`\n", f));
        }
    }
    md.push_str("\n## 运行 / 构建命令\n");
    for c in &commands {
        let cwd = relative_or_dash(dir, Path::new(&c.cwd));
        let where_str = if cwd.is_empty() { ".".to_string() } else { format!("./{}", cwd) };
        md.push_str(&format!("- {}：`{}`（{}）\n", c.name, c.command, where_str));
    }
    md.push_str(&format!("\n## 目录地图（深度 2，共 {} 个文件）\n```\n{}\n```\n", file_count, directory_map));

    let brief_path = dir.join(".forge").join("project-brief.md");
    if let Some(parent) = brief_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&brief_path, &md).map_err(|e| format!("写入项目速览卡失败: {}", e))?;

    Ok(ProjectBrief {
        project: dir.to_string_lossy().to_string(),
        generated_at: now,
        stack,
        entry_files,
        commands,
        directory_map,
        file_count,
        markdown: md,
        path: brief_path.to_string_lossy().to_string(),
    })
}

pub fn brief_path(dir: &Path) -> PathBuf {
    dir.join(".forge").join("project-brief.md")
}

/// 读取速览卡；不存在返回 exists=false。
pub fn read_brief(dir: &Path) -> Result<serde_json::Value, String> {
    let p = brief_path(dir);
    if p.is_file() {
        let md = std::fs::read_to_string(&p).map_err(|e| format!("读取项目速览卡失败: {}", e))?;
        let modified = std::fs::metadata(&p)
            .and_then(|m| m.modified())
            .ok()
            .map(|t| {
                let dt: chrono::DateTime<chrono::Local> = t.into();
                dt.format("%Y-%m-%d %H:%M:%S").to_string()
            })
            .unwrap_or_default();
        Ok(serde_json::json!({
            "exists": true,
            "markdown": md,
            "path": p.to_string_lossy().to_string(),
            "updatedAt": modified,
        }))
    } else {
        Ok(serde_json::json!({
            "exists": false,
            "markdown": "",
            "path": p.to_string_lossy().to_string(),
            "updatedAt": "",
        }))
    }
}

pub fn save_brief(dir: &Path, markdown: &str) -> Result<serde_json::Value, String> {
    let p = brief_path(dir);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建速览卡目录失败: {}", e))?;
    }
    std::fs::write(&p, markdown).map_err(|e| format!("保存项目速览卡失败: {}", e))?;
    read_brief(dir)
}

pub fn clear_brief(dir: &Path) -> Result<(), String> {
    let p = brief_path(dir);
    if p.exists() {
        std::fs::remove_file(&p).map_err(|e| format!("清除项目速览卡失败: {}", e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-ctx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn estimates_tokens_for_cjk_and_ascii() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("你好世界"), 4);
        assert_eq!(estimate_tokens("abcdefgh"), 2);
        // 混合：4 个中文 + 4 个英文 = 4 + 1
        assert_eq!(estimate_tokens("你好世界abcd"), 5);
    }

    #[test]
    fn context_estimate_reports_threshold() {
        let msgs = vec![
            ContextMessage { role: "user".into(), text: "请帮我实现登录页面".into(), thinking: String::new() },
            ContextMessage { role: "assistant".into(), text: "好的，已完成。".into(), thinking: "先看文件".into() },
        ];
        let est = estimate_context(&msgs, Some(2000), None);
        assert_eq!(est.message_count, 2);
        assert_eq!(est.budget, 2000);
        assert!(est.used_tokens > 1600, "应包含 overhead: {}", est.used_tokens);
        assert!(est.over_threshold);
        assert!(est.suggestion.contains("压缩"));
        let low = estimate_context(&msgs, Some(200_000), None);
        assert!(!low.over_threshold);
        assert_eq!(low.threshold_percent, 70);
    }

    #[test]
    fn summary_keeps_recent_and_extracts_points() {
        let msgs = vec![
            ContextMessage { role: "user".into(), text: "把首页改成三列并修改 `src/pages/Home.vue`".into(), thinking: String::new() },
            ContextMessage { role: "assistant".into(), text: "- 已完成三列布局\n- 修改了 `src/pages/Home.vue`".into(), thinking: String::new() },
            ContextMessage { role: "user".into(), text: "再加一个搜索框".into(), thinking: String::new() },
            ContextMessage { role: "assistant".into(), text: "好的，已加搜索框。".into(), thinking: String::new() },
        ];
        let r = summarize_conversation(&msgs, 2, None);
        assert_eq!(r.kept_count, 2);
        assert_eq!(r.dropped_count, 2);
        assert!(r.summary.contains("关键需求"));
        assert!(r.summary.contains("三列"));
        assert!(r.summary.contains("src/pages/Home.vue"));
        assert!(r.summary.contains("关键结论"));
        assert!(r.tokens_after < r.tokens_before + estimate_tokens(&r.summary) + 1);
    }

    #[test]
    fn summary_is_saved_to_forge_context() {
        let d = tmp();
        let msgs = vec![
            ContextMessage { role: "user".into(), text: "早期需求".into(), thinking: String::new() },
            ContextMessage { role: "assistant".into(), text: "已处理".into(), thinking: String::new() },
            ContextMessage { role: "user".into(), text: "最近消息".into(), thinking: String::new() },
        ];
        let r = summarize_conversation(&msgs, 1, Some(&d));
        assert!(Path::new(&r.path).is_file());
        assert!(d.join(".forge/context/summary.md").is_file());
        assert_eq!(read_summary(&d).unwrap(), r.summary);
        clear_summary(&d).unwrap();
        assert!(read_summary(&d).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn directory_map_ignores_dependencies_and_respects_depth() {
        let d = tmp();
        std::fs::create_dir_all(d.join("src/components")).unwrap();
        std::fs::create_dir_all(d.join("node_modules/pkg")).unwrap();
        std::fs::create_dir_all(d.join(".forge")).unwrap();
        std::fs::write(d.join("src/main.ts"), "x").unwrap();
        std::fs::write(d.join("src/components/Card.tsx"), "x").unwrap();
        std::fs::write(d.join("node_modules/pkg/index.js"), "x").unwrap();
        let (map, count) = build_directory_map(&d, 1, 50);
        assert!(map.contains("src/"));
        assert!(map.contains("main.ts"));
        assert!(!map.contains("node_modules"));
        assert!(!map.contains(".forge"));
        // 深度 1 不展开更深层目录
        assert!(!map.contains("Card.tsx"));
        assert_eq!(count, 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn generates_project_brief_and_roundtrips() {
        let d = tmp();
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::create_dir_all(d.join(".forge")).unwrap();
        std::fs::write(
            d.join("package.json"),
            r#"{"name":"demo","main":"src/index.js","scripts":{"dev":"vite","build":"vite build","test":"vitest run"},"dependencies":{"react":"^18","vite":"^5"}}"#,
        )
        .unwrap();
        std::fs::write(d.join("src/index.js"), "console.log(1)").unwrap();
        std::fs::write(
            d.join(".forge/project.json"),
            r#"{"kind":"pc","frontend":"react","ui":"antd","backend":"node","database":"mysql"}"#,
        )
        .unwrap();
        let brief = generate_project_brief(&d).unwrap();
        assert!(brief.markdown.contains("项目速览卡"));
        assert!(brief.markdown.contains("React") || brief.markdown.contains("项目类型：pc"));
        assert!(brief.markdown.contains("npm run build"));
        assert!(brief.markdown.contains("src/index.js"));
        assert!(brief.markdown.contains("目录地图"));
        assert!(Path::new(&brief.path).is_file());
        let read = read_brief(&d).unwrap();
        assert_eq!(read["exists"], serde_json::json!(true));
        let saved = save_brief(&d, "# 手改速览卡").unwrap();
        assert!(saved["markdown"].as_str().unwrap().contains("手改"));
        clear_brief(&d).unwrap();
        assert_eq!(read_brief(&d).unwrap()["exists"], serde_json::json!(false));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
