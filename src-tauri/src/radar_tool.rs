//! 工具库 · 技能 / 工具嗅探（技术雷达）：
//! 让本机 Claude CLI 借助内置 find-skills 技能运行 `npx skills find`，搜索社区技能 / 工具，
//! 再结合用户主题输出一份中文技术雷达报告：发现的技能工具 + 可补充 Forge 的工具 / 技术帖选题。
//!
//! 报告保存到 `~/Downloads/ForgeRadar/<时间>-<slug>/report.md` + `meta.json`，不删除、不覆盖。

use chrono::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::ipc::Channel;

const OUTPUT_FOLDER: &str = "ForgeRadar";
const MAX_QUERY_CHARS: usize = 500;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct RadarWork {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub dir: String,
    #[serde(default)]
    pub report_path: String,
    #[serde(default)]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub created_at: u64,
    /// 仅在 search 返回给前端时带内容；meta.json 里不写正文
    #[serde(default)]
    pub markdown: String,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn default_output_dir() -> String {
    match home_dir() {
        Some(h) => h.join("Downloads").join(OUTPUT_FOLDER).to_string_lossy().to_string(),
        None => std::env::temp_dir().join(OUTPUT_FOLDER).to_string_lossy().to_string(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn find_bin(name: &str) -> Option<PathBuf> {
    if let Ok(p) = which::which(name) {
        return Some(p);
    }
    crate::path_ext::candidate_paths(name).into_iter().next()
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

pub fn state(app: &tauri::AppHandle) -> Value {
    let cfg = crate::config::load(app);
    let claude_ok = crate::claude_runner::find_claude(cfg.claude_bin.as_deref()).is_ok();
    let npx = find_bin("npx");
    let node = find_bin("node");
    serde_json::json!({
        "claude": { "available": claude_ok },
        "npx": {
            "available": npx.is_some() && node.is_some(),
            "path": npx.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            "node": node.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        },
        "outputDir": default_output_dir(),
    })
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in s.chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
            last_dash = false;
        } else if c.is_whitespace() || c == '-' || c == '/' || c == '\\' {
            if !out.is_empty() && !last_dash {
                out.push('-');
                last_dash = true;
            }
        }
        if out.chars().count() >= 26 {
            break;
        }
    }
    let t = out.trim_matches('-').to_string();
    if t.is_empty() { "radar".to_string() } else { t }
}

fn prompt_title(s: &str) -> String {
    truncate_chars(&s.split_whitespace().collect::<Vec<_>>().join(" "), 28)
}

fn create_work_dir(root: &Path, query: &str) -> Result<(String, PathBuf), String> {
    let now = now_ms();
    let stamp = chrono::Local
        .timestamp_millis_opt(now as i64)
        .single()
        .map(|d| d.format("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_else(|| format!("{}", now));
    let slug = slugify(query);
    for n in 1..=50 {
        let id = if n == 1 { format!("{}-{}", stamp, slug) } else { format!("{}-{}-{}", stamp, slug, n) };
        let dir = root.join(&id);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok((id, dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("创建雷达报告目录失败：{}", e)),
        }
    }
    Err("创建雷达报告目录失败：同名目录太多".into())
}

fn clean_markdown(raw: &str) -> String {
    let mut t = raw.trim().to_string();
    if t.starts_with("```") {
        if let Some(nl) = t.find('\n') {
            t = t[nl + 1..].to_string();
        }
        let trimmed = t.trim_end();
        if trimmed.ends_with("```") {
            t = trimmed[..trimmed.len() - 3].trim_end().to_string();
        }
    }
    t.trim().to_string()
}

fn build_prompt(query: &str) -> String {
    let q = query.replace("```", " ").trim().to_string();
    format!(
        "你是 Forge 的技术雷达。请使用 find-skills 技能（按技能说明运行 `npx skills find <关键词>`；每条命令单独执行，不要用 ; && | 拼接其他命令，也不要加 echo），围绕下面的主题嗅探社区里可用的 agent skills / 工具 / 开源方案，并帮 Forge 思考可以补充的工具或技术帖子选题。\n\n\
用户主题：{q}\n\n\
要求：\n\
1. 至少用 `npx skills find` 搜索 1~3 个相关关键词（英文关键词通常效果更好）；结果不足时换近义词再搜。\n\
2. 不要执行 `npx skills add` 安装任何技能，不要读写工作目录以外的文件；只在报告里给出建议的安装命令。\n\
3. 最终只输出一份中文 Markdown 报告，固定结构如下：\n\
# 技术雷达｜<主题>\n\
## 一、嗅探结论\n\
## 二、发现的技能 / 工具\n\
每条包含：名称、来源与可信度（安装量 / 仓库 / 作者）、安装命令、能做什么、可如何补充 Forge（工具库 / 对话能力 / 技术帖）\n\
## 三、可补充 Forge 的工具 / 技术帖子选题\n\
给出 2~4 个选题：标题、要解决的问题、可复用的技能或做法、实现要点\n\
## 四、建议与风险\n\
说明可信度判断、哪些不建议引入以及原因。\n\
如果没搜到合适结果，也请如实说明，并基于已有知识给出可落地的工具 / 技术帖选题。\n"
    )
}

fn refresh_paths(w: &mut RadarWork, dir: &Path) {
    let candidate = dir.join("report.md");
    if candidate.is_file() {
        w.report_path = candidate.to_string_lossy().to_string();
    }
    if w.dir.is_empty() {
        w.dir = dir.to_string_lossy().to_string();
    }
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn search(
    app: &tauri::AppHandle,
    query: &str,
    channel: &Channel<crate::claude_runner::StreamEvent>,
) -> Result<RadarWork, String> {
    use crate::claude_runner::StreamEvent;
    let emit = |msg: String| {
        let _ = channel.send(StreamEvent::Notice { message: msg });
    };
    let query = query.trim();
    if query.is_empty() {
        return Err("请先输入想嗅探的技术方向 / 技能关键词，例如：视频剪辑自动化、PDF 处理、3D 打印".to_string());
    }
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(format!(
            "主题太长了（{} 字），请精简到 {} 字以内再试",
            query.chars().count(),
            MAX_QUERY_CHARS
        ));
    }
    let cfg = crate::config::load(app);
    let claude = crate::claude_runner::find_claude(cfg.claude_bin.as_deref())
        .map_err(|e| format!("技能嗅探需要 Claude CLI：{}", e))?;
    if find_bin("npx").is_none() || find_bin("node").is_none() {
        return Err("技能嗅探需要本机 Node.js / npx（用于运行 `npx skills find`）。请安装 Node.js 18+ 后重试，或直接让 Claude 在项目对话里搜索技能。".to_string());
    }

    let started = Instant::now();
    let ws = std::env::temp_dir().join(format!("forge-radar-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&ws).map_err(|e| format!("创建临时工作目录失败：{}", e))?;
    let _guard = TempDirGuard(ws.clone());
    // 把内置技能（find-skills / grilling）落盘到这个临时工作目录，Claude 才能通过 Skill 调用
    for (name, files) in crate::builtin_skills::SKILLS {
        for (rel, content) in *files {
            let p = ws.join(".claude").join("skills").join(name).join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("准备技能目录失败：{}", e))?;
            }
            std::fs::write(&p, content).map_err(|e| format!("写入内置技能失败：{}", e))?;
        }
    }

    emit("正在调用 Claude + find-skills 搜索社区技能与工具…".to_string());
    let prompt = build_prompt(query);
    let (_session, raw) = crate::claude_runner::run_chat_collect(
        &claude,
        &ws.to_string_lossy(),
        &prompt,
        cfg.model.as_deref(),
        Some(("radar", "skill-radar")),
        channel,
    )?;
    let markdown = clean_markdown(&raw);
    if markdown.is_empty() {
        return Err("Claude 没有返回嗅探报告内容，请稍后重试".to_string());
    }

    let root = PathBuf::from(default_output_dir());
    std::fs::create_dir_all(&root).map_err(|e| format!("创建输出目录失败：{}", e))?;
    let (id, dir) = create_work_dir(&root, query)?;
    let report_path = dir.join("report.md");
    std::fs::write(&report_path, &markdown).map_err(|e| format!("写入雷达报告失败：{}", e))?;

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let mut work = RadarWork {
        id,
        title: prompt_title(query),
        query: query.to_string(),
        dir: dir.to_string_lossy().to_string(),
        report_path: report_path.to_string_lossy().to_string(),
        elapsed_ms,
        created_at: now_ms(),
        markdown: String::new(),
    };
    let meta = serde_json::to_string_pretty(&work).unwrap_or_else(|_| "{}".to_string());
    std::fs::write(dir.join("meta.json"), meta)
        .map_err(|e| format!("写入雷达元数据失败：{}", e))?;
    // 运行期间发现的优秀技能 / 工具沉淀到本地轮子库（仅本机，不上传）
    crate::self_upgrade::record_wheels_from_report(app, &markdown);
    work.markdown = markdown;
    emit(format!("✓ 嗅探报告已保存：{}（耗时 {:.1}s）", work.dir, elapsed_ms as f64 / 1000.0));
    Ok(work)
}

pub fn history() -> Value {
    let root = PathBuf::from(default_output_dir());
    let mut works: Vec<RadarWork> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&root) {
        for entry in rd.flatten() {
            let dir = entry.path();
            if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(dir.join("meta.json")) else {
                continue;
            };
            let Ok(mut work) = serde_json::from_str::<RadarWork>(&text) else {
                continue;
            };
            refresh_paths(&mut work, &dir);
            if !work.report_path.is_empty() {
                works.push(work);
            }
        }
    }
    works.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    let count = works.len();
    if works.len() > 300 {
        works.truncate(300);
    }
    serde_json::json!({
        "dir": root.to_string_lossy().to_string(),
        "exists": root.is_dir(),
        "reports": works,
        "count": count,
    })
}

pub fn report(path: &str) -> Result<String, String> {
    let root = PathBuf::from(default_output_dir());
    let root_canon = std::fs::canonicalize(&root).unwrap_or(root);
    let p = PathBuf::from(path);
    let canon = std::fs::canonicalize(&p)
        .map_err(|_| "找不到这份雷达报告（可能已被移走）".to_string())?;
    if !canon.starts_with(&root_canon) {
        return Err("报告不在技能雷达输出目录内，拒绝读取".to_string());
    }
    std::fs::read_to_string(&canon).map_err(|e| format!("读取雷达报告失败：{}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_fenced_markdown() {
        assert_eq!(clean_markdown("```markdown\n# 标题\n正文\n```\n"), "# 标题\n正文");
        assert_eq!(clean_markdown("  # 标题  "), "# 标题");
    }

    #[test]
    fn prompt_mentions_find_skills_and_forge() {
        let p = build_prompt("PDF 处理");
        assert!(p.contains("find-skills"));
        assert!(p.contains("npx skills find"));
        assert!(p.contains("可补充 Forge"));
        assert!(p.contains("PDF 处理"));
    }

    #[test]
    fn slug_and_output_dir() {
        assert_eq!(slugify("!!!"), "radar");
        assert!(default_output_dir().ends_with("ForgeRadar"));
    }
}
