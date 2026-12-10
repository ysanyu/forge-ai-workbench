//! 内置 project-memory-system 技能：所有 Forge 项目统一装上（新建默认带、导入缺失补装）。
//!
//! 这个技能定义了「CLAUDE.md 记忆入口 + 问题记录账本 + 坑点库 + methods 手册库」的
//! 项目记忆管理体系。落盘到项目的 `.claude/skills/project-memory-system/` 后，
//! Claude CLI 在该项目工作时会自动把它列为可用技能；规范注入（spec.rs）也会点名它。

use std::path::Path;

pub const NAME: &str = "project-memory-system";

/// (相对技能根的路径, 内容)。内容编译进二进制，生成/导入时不依赖外部文件。
pub const FILES: &[(&str, &str)] = &[
    (
        "SKILL.md",
        include_str!("../resources/project-memory-system/SKILL.md"),
    ),
    (
        "README.md",
        include_str!("../resources/project-memory-system/README.md"),
    ),
    (
        "references/templates.md",
        include_str!("../resources/project-memory-system/references/templates.md"),
    ),
];

fn skill_root(project: &Path) -> std::path::PathBuf {
    project.join(".claude").join("skills").join(NAME)
}

/// 是否已装（以 SKILL.md 存在为准）
pub fn installed(project: &Path) -> bool {
    skill_root(project).join("SKILL.md").is_file()
}

/// 已装则跳过；没有就落盘。返回 (是否新装, 给日志/界面看的说明)。
pub fn ensure(project: &Path) -> Result<(bool, String), String> {
    let root = skill_root(project);
    if installed(project) {
        return Ok((false, format!("项目已有 {} 技能", NAME)));
    }
    for (rel, content) in FILES {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("建技能目录失败: {}", e))?;
        }
        std::fs::write(&p, content).map_err(|e| format!("写技能文件失败({}): {}", rel, e))?;
    }
    Ok((
        true,
        format!(
            "已内置 {} 技能 → 对话会按它维护 CLAUDE.md / 问题记录 / 坑点记录",
            NAME
        ),
    ))
}

/// 规范注入里给这个技能的点名行（装了才返回 Some）
pub fn spec_line() -> &'static str {
    "- project-memory-system（已内置技能）：项目记忆的读写与维护按它执行——当前状态/规则进 CLAUDE.md，需求与问题进「问题记录.md」，踩坑沉淀进「坑点记录.md」（现象/根因/对策格式）；新会话开工先读 CLAUDE.md 续接进度\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("forge-pms-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ensure_installs_all_files_then_skips() {
        let d = tmp();
        assert!(!installed(&d));
        let (fresh, msg) = ensure(&d).unwrap();
        assert!(fresh);
        assert!(msg.contains("已内置"));
        for (rel, content) in FILES {
            let p = skill_root(&d).join(rel);
            assert!(p.is_file(), "{} 应该落盘", rel);
            assert_eq!(std::fs::read_to_string(&p).unwrap(), *content);
        }
        // SKILL.md 必须带 name/description 头，否则 Claude CLI 不认它
        let skill = std::fs::read_to_string(skill_root(&d).join("SKILL.md")).unwrap();
        assert!(skill.starts_with("---\nname: project-memory-system"));
        assert!(skill.contains("description:"));

        let (fresh2, msg2) = ensure(&d).unwrap();
        assert!(!fresh2);
        assert!(msg2.contains("已有"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn spec_line_mentions_the_ledgers() {
        let l = spec_line();
        assert!(l.contains("CLAUDE.md"));
        assert!(l.contains("问题记录"));
        assert!(l.contains("坑点记录"));
        assert!(l.starts_with("- project-memory-system"));
    }
}
