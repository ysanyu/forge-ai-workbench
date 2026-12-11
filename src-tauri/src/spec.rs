//! 项目规范发现与注入。
//!
//! 很多真实仓库自带「规范」：CLAUDE.md / AGENTS.md、坑点记录、约定手册、
//! `.claude/skills` 技能库……这些是这个仓库的最高工作约定。Forge 导入项目时
//! 把它们找出来（导入弹窗里展示），每次对话/一键修复时注入强制遵守的指令：
//!
//! - 小规范（单文件 ≤ 12k 字、总量 ≤ 24k 字）：全文内联进第一条消息，不依赖模型自觉
//! - 大规范（如 19 万字的 CLAUDE.md）：只列清单，要求动手前先 Read 相关章节
//!   （Claude Code 本身会把工作区根的 CLAUDE.md 载入上下文，这里再补一层强制）
//!
//! 续接会话不重复注入全文（历史里已经有了），只发一条简短提醒压住行为。

use serde::Serialize;
use std::fs;
use std::path::Path;

/// 单个规范文件内联进提示词的字符上限
const INLINE_PER_FILE: usize = 12_000;
/// 全部内联内容的总量上限，超出后剩余文件只列清单
const INLINE_TOTAL: usize = 24_000;

/// 固定候选：这些文件名是社区通用的「项目规范」载体，按优先级排列
const FIXED: [&str; 6] = [
    "CLAUDE.md",
    "AGENTS.md",
    "GEMINI.md",
    ".cursorrules",
    ".clinerules",
    ".claude/CLAUDE.md",
];

/// 中文名扫描：根目录下的 *.md 命中这些关键字也当规范（坑点记录.md / 前端规范.md …）
const KEYWORDS: [&str; 8] = ["规范", "约定", "铁律", "坑", "手册", "convention", "rule", "style"];

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SpecFile {
    /// 展示名（相对路径）
    pub name: String,
    pub chars: usize,
    /// true = 全文已内联进对话首条消息
    pub inlined: bool,
}

#[derive(Serialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SpecPack {
    pub files: Vec<SpecFile>,
    /// .claude/skills 下的技能数（只提示存在，不内联内容）
    pub skills: usize,
    /// .claude/agents 下的子代理数
    pub agents: usize,
    /// 一句话摘要，如「3 份规范 · 2 份已随对话注入」
    pub summary: String,
    /// 新会话用：完整前导（清单 + 内联内容 + 执行要求）
    pub preamble: String,
    /// 续接会话用：简短提醒
    pub short: String,
}

fn dir_count(dir: &Path) -> usize {
    fs::read_dir(dir)
        .map(|it| it.flatten().filter(|e| e.path().is_dir()).count())
        .unwrap_or(0)
}

fn discover_files(project: &Path) -> Vec<SpecFile> {
    let mut files: Vec<SpecFile> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    let push = |rel: &str, files: &mut Vec<SpecFile>, seen: &mut Vec<String>| {
        let p = project.join(rel);
        if p.is_file() && !seen.iter().any(|s| s == rel) {
            seen.push(rel.to_string());
            files.push(SpecFile {
                name: rel.to_string(),
                chars: 0,
                inlined: false,
            });
        }
    };

    for rel in FIXED {
        push(rel, &mut files, &mut seen);
    }
    // 根目录的关键字命名 md（坑点记录 / 铁律 / 前端规范……）
    if let Ok(entries) = fs::read_dir(project) {
        let mut names: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().is_file())
            .filter(|e| {
                e.path()
                    .extension()
                    .map(|x| x.eq_ignore_ascii_case("md"))
                    .unwrap_or(false)
            })
            .filter_map(|e| e.file_name().to_string_lossy().to_string().into())
            .collect();
        names.sort();
        for name in names {
            if KEYWORDS.iter().any(|k| name.to_lowercase().contains(&k.to_lowercase())) {
                push(&name, &mut files, &mut seen);
            }
        }
    }
    files
}

/// 扫描项目里的规范文件，产出注入用的前导文本。永远可用：没有规范就返回空 Pack。
pub fn discover(project: &Path) -> SpecPack {
    let mut files = discover_files(project);

    // 读内容、决定谁内联
    let mut inlined = String::new();
    let mut total = 0usize;
    for f in files.iter_mut() {
        let content = fs::read_to_string(project.join(&f.name)).unwrap_or_default();
        let n = content.chars().count();
        f.chars = n;
        if n > 0 && n <= INLINE_PER_FILE && total + n <= INLINE_TOTAL {
            f.inlined = true;
            total += n;
            inlined.push_str(&format!("\n===== {}（全文） =====\n{}\n", f.name, content.trim()));
        }
    }
    files.retain(|f| f.chars > 0);

    let skills = dir_count(&project.join(".claude/skills"));
    let agents = dir_count(&project.join(".claude/agents"));
    // 内置记忆体系技能单独点名：它的「记到哪个文件」纪律要靠这条强调落地
    let has_memory_skill = crate::memory_skill::installed(project);

    let mut pack = SpecPack {
        files,
        skills,
        agents,
        ..Default::default()
    };
    if pack.files.is_empty() && pack.skills == 0 {
        return pack;
    }

    // 清单
    let mut list = String::new();
    for f in &pack.files {
        let note = if f.inlined {
            "内容已附在下方".to_string()
        } else {
            format!("{} 字，较长未内联——动手前先用 Read 工具读取相关章节", f.chars)
        };
        list.push_str(&format!("- {}（{}）\n", f.name, note));
    }
    if pack.skills > 0 {
        list.push_str(&format!(
            "- .claude/skills/（{} 个项目技能）：与当前任务相关的技能，先读它的 SKILL.md 再动手\n",
            pack.skills
        ));
    }
    if has_memory_skill {
        list.push_str(crate::memory_skill::spec_line());
    }
    if pack.agents > 0 {
        list.push_str(&format!(
            "- .claude/agents/（{} 个项目子代理）：任务匹配时按其定义执行\n",
            pack.agents
        ));
    }

    pack.preamble = format!(
        "【项目规范 · 本仓库最高工作约定】\n\
         以下规范文件位于项目根目录，是这个仓库的既定约定，优先级高于你的通用默认习惯：\n\n\
         {list}\n\
         {inlined}\n\
         执行要求（强制）：\n\
         1. 动手改代码/写配置之前，先确认要用的写法在规范（或其引用的文档）里有依据；查不到就先读规范与相关文档，禁止凭记忆臆造。\n\
         2. 规范与你默认做法冲突时，一律以规范为准。\n\
         3. 规范里规定了流程的（如「开工先读某文件」「改动先登记」），严格按流程执行。\n",
        list = list,
        inlined = if inlined.is_empty() {
            String::new()
        } else {
            format!("以下是小体积规范的全文：\n{}", inlined)
        }
    );

    let names: Vec<String> = pack.files.iter().map(|f| f.name.clone()).collect();
    pack.short = if names.is_empty() {
        "【项目规范提醒】继续严格遵守本项目规范，并按 project-memory-system 技能维护项目记忆（CLAUDE.md / 问题记录 / 坑点记录）。涉及细节先用 Read 工具确认原文，不要凭记忆。".to_string()
    } else {
        format!(
            "【项目规范提醒】继续严格遵守本项目规范：{}。涉及坑点/铁律/约定等细节时，先用 Read 工具确认原文，不要凭记忆。",
            names.join("、")
        )
    };

    let inlined_n = pack.files.iter().filter(|f| f.inlined).count();
    pack.summary = if pack.files.is_empty() {
        format!("记忆体系技能已内置{}", if pack.skills > 0 { format!(" · {} 个技能", pack.skills) } else { String::new() })
    } else {
        format!(
            "{} 份规范 · {} 份已随对话注入{}",
            pack.files.len(),
            inlined_n,
            if pack.skills > 0 {
                format!(" · {} 个技能", pack.skills)
            } else {
                String::new()
            }
        )
    };
    pack
}

/// 把规范前导包在用户提示词外面。没有规范时原样返回。
pub fn wrap(pack: &SpecPack, prompt: &str, full: bool) -> String {
    // grilling / find-skills 是「默认开启」的内置技能，任何对话都要点名，
    // 哪怕项目里没有任何规范文件也不能省。
    let policy = crate::builtin_skills::policy_block();
    if pack.files.is_empty() && pack.skills == 0 {
        return format!("{}\n\n---\n\n{}", policy, prompt);
    }
    let body = if full { &pack.preamble } else { &pack.short };
    format!("{}\n\n{}\n\n---\n\n{}", body, policy, prompt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("forge-spec-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn w(dir: &Path, name: &str, content: &str) {
        let p = dir.join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }

    #[test]
    fn empty_project_has_no_spec() {
        let d = tmp();
        let pack = discover(&d);
        assert!(pack.files.is_empty());
        assert!(pack.preamble.is_empty());
        // 没有项目规范文件也要带上「内置技能默认开启」的约定，原文放在最后
        let wrapped = wrap(&pack, "改一下首页", true);
        assert!(wrapped.starts_with("【技能使用约定"));
        assert!(wrapped.ends_with("改一下首页"));
        assert!(wrapped.contains("find-skills"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn discovers_fixed_and_keyword_files() {
        let d = tmp();
        w(&d, "CLAUDE.md", "# 铁律\n禁止 history.push");
        w(&d, "坑点记录.md", "坑1：路由新增后要重启 dev");
        w(&d, "随便聊聊.md", "这不是规范");
        let pack = discover(&d);
        let names: Vec<&str> = pack.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["CLAUDE.md", "坑点记录.md"], "关键字命名也要算规范: {:?}", names);
        assert!(pack.preamble.contains("禁止 history.push"));
        assert!(pack.preamble.contains("坑1"));
        assert!(pack.summary.contains("2 份规范"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn oversized_spec_is_listed_not_inlined() {
        let d = tmp();
        // 一份超过单文件内联上限的大规范
        let big = format!("# 大规范\n{}", "很长的一行。".repeat(4000));
        assert!(big.chars().count() > INLINE_PER_FILE);
        w(&d, "CLAUDE.md", &big);
        w(&d, "坑点记录.md", "小规范全文");
        let pack = discover(&d);
        let claude = pack.files.iter().find(|f| f.name == "CLAUDE.md").unwrap();
        let pit = pack.files.iter().find(|f| f.name == "坑点记录.md").unwrap();
        assert!(!claude.inlined, "超大文件只列清单");
        assert!(claude.chars > INLINE_PER_FILE);
        assert!(pit.inlined, "小文件全文内联");
        assert!(pack.preamble.contains("先用 Read 工具读取相关章节"));
        assert!(pack.preamble.contains("小规范全文"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn counts_claude_skills_and_agents() {
        let d = tmp();
        w(&d, "CLAUDE.md", "# 规范");
        fs::create_dir_all(d.join(".claude/skills/frontend-skill")).unwrap();
        fs::create_dir_all(d.join(".claude/skills/ui-components")).unwrap();
        fs::create_dir_all(d.join(".claude/agents/code-agent")).unwrap();
        w(&d, ".claude/skills/frontend-skill/SKILL.md", "x");
        let pack = discover(&d);
        assert_eq!(pack.skills, 2);
        assert_eq!(pack.agents, 1);
        assert!(pack.preamble.contains("2 个项目技能"));
        assert!(pack.summary.contains("2 个技能"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn wrap_full_and_short_both_reference_files() {
        let d = tmp();
        w(&d, "CLAUDE.md", "# 铁律");
        let pack = discover(&d);
        let full = wrap(&pack, "修个 bug", true);
        assert!(full.starts_with("【项目规范"));
        assert!(full.ends_with("修个 bug"));
        assert!(full.contains("CLAUDE.md"));
        let short = wrap(&pack, "再修一个", false);
        assert!(short.contains("项目规范提醒"));
        assert!(short.contains("CLAUDE.md"));
        assert!(short.ends_with("再修一个"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn memory_skill_is_named_in_preamble_even_without_spec_files() {
        let d = tmp();
        // 只有内置记忆技能、没有规范文件的空项目（新建 Forge 项目的常态）
        crate::memory_skill::ensure(&d).unwrap();
        let pack = discover(&d);
        assert_eq!(pack.files.len(), 0);
        assert!(pack.skills >= 1);
        assert!(pack.summary.contains("记忆体系技能已内置"), "{}", pack.summary);

        let full = wrap(&pack, "加个按钮", true);
        assert!(full.contains("project-memory-system"), "前导必须点名记忆体系技能:\n{}", full);
        assert!(full.contains("CLAUDE.md"));
        assert!(full.contains("坑点记录"));
        assert!(full.ends_with("加个按钮"));

        let short = wrap(&pack, "继续", false);
        assert!(short.contains("project-memory-system"));
        assert!(short.ends_with("继续"));

        // 装了技能但换成人写的规范文件时，点名行依然在
        w(&d, "CLAUDE.md", "# 铁律");
        let pack2 = discover(&d);
        assert!(wrap(&pack2, "x", true).contains("project-memory-system"));
        fs::remove_dir_all(d).unwrap();
    }
}
