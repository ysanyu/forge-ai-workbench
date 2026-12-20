//! 内置技能：grilling + find-skills + blender-motion-quality-gate，所有 Forge 项目默认预装。
//!
//! - `grilling`（mattpocock/skills，MIT）：把方案/需求拆成设计树，分轮追问并给推荐答案。
//! - `find-skills`（Anthropic skills）：用 `npx skills` 搜索并安装合适的社区技能。
//! - `blender-motion-quality-gate`（Forge 本地）：BVH/FBX 动捕七项质量检查与曲线清理 / 烘焙配方。
//!
//! 装到项目的 `.claude/skills/<name>/` 后，Claude CLI 在该项目工作时会自动发现；
//! 提示词里再显式点名这两个技能，保证「默认开启」而不是只是躺在目录里。

use std::path::Path;

pub const GRILLING: &str = "grilling";
pub const FIND_SKILLS: &str = "find-skills";
pub const MOTION_GATE: &str = "blender-motion-quality-gate";

/// (技能名, [(相对技能根的路径, 内容)])
pub const SKILLS: &[(&str, &[(&str, &str)])] = &[
    (
        GRILLING,
        &[("SKILL.md", include_str!("../resources/grilling/SKILL.md"))],
    ),
    (
        FIND_SKILLS,
        &[("SKILL.md", include_str!("../resources/find-skills/SKILL.md"))],
    ),
    (
        MOTION_GATE,
        &[("SKILL.md", include_str!("../resources/blender-motion-quality-gate/SKILL.md"))],
    ),
];

fn skill_root(project: &Path, name: &str) -> std::path::PathBuf {
    project.join(".claude").join("skills").join(name)
}

pub fn installed(project: &Path, name: &str) -> bool {
    skill_root(project, name).join("SKILL.md").is_file()
}

/// 两个技能是否都装了
pub fn all_installed(project: &Path) -> bool {
    SKILLS.iter().all(|(name, _)| installed(project, name))
}

/// 缺失才补装，已有则跳过（不覆盖用户自己改过的技能）。
/// 返回 (新装数量, 给界面/日志看的说明)。
pub fn ensure(project: &Path) -> Result<(usize, String), String> {
    let mut fresh = 0usize;
    let mut skipped = Vec::new();
    for (name, files) in SKILLS {
        if installed(project, name) {
            skipped.push(*name);
            continue;
        }
        let root = skill_root(project, name);
        for (rel, content) in *files {
            let p = root.join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("建技能目录失败: {}", e))?;
            }
            std::fs::write(&p, content).map_err(|e| format!("写技能文件失败({}/{}): {}", name, rel, e))?;
        }
        fresh += 1;
    }
    let msg = if fresh == 0 {
        format!("内置技能已就绪（{}）", skipped.join(" / "))
    } else {
        format!("已预装内置技能：{}", SKILLS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(" / "))
    };
    Ok((fresh, msg))
}

/// 注入到所有提示词里的「默认开启」约定。
///
/// 关键行为：find-skills 要自动去搜、替用户选最合适的方案并直接调用；
/// grilling 在关键决策没定时分轮追问，确认后再动手。
pub const SKIP_POLICY_MARKER: &str = "【本次任务仅在限定目录内修改，不搜索或安装技能】";

pub fn policy_block() -> &'static str {
    "【技能使用约定（默认开启）】\n\
     本项目已内置 grilling、find-skills 与 blender-motion-quality-gate 三个技能，任何对话都要主动使用：\n\
     - find-skills：当任务涉及原型创建/修改、UI 设计稿复刻、写代码/选型/实现方案时，\
     先按该技能说明搜索（`npx skills find <关键词>`）适合的做法/技能；从结果里替用户挑出最合适的一个并直接采用，\
     不要只罗列选项让用户自己选。没有合适的就按项目现有规范动手，并在回复里说明已查过。\
     执行搜索时必须保持单条命令：不要用 `;`、`&&`、`|` 拼别的命令，也不要加 `echo`（权限规则只放行完整的 `npx skills …`）。\n\
     - grilling：需求或方案还有关键决策未定时，按 grilling 的方式分轮追问——每轮列出当前能问的问题并给出你的推荐答案，\
     等用户确认后再进入下一轮；用户明确说“直接做/别问了”时不要反复追问。\n\
     - blender-motion-quality-gate：用户问到 BVH/FBX 动捕导入、骨骼映射、曲线清理、重定向或烘焙动作时，\
     直接按该技能的七项检查与六步配方回答，并说明 Forge 工具库「动作质量门禁」可一键完成；不要临场编另一套流程。\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("forge-skills-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn installs_both_skills_then_skips() {
        let d = tmp();
        assert!(!all_installed(&d));
        let (fresh, msg) = ensure(&d).unwrap();
        assert_eq!(fresh, 3);
        assert!(msg.contains("grilling") && msg.contains("find-skills") && msg.contains("blender-motion-quality-gate"));
        for (name, files) in SKILLS {
            for (rel, content) in *files {
                let p = skill_root(&d, name).join(rel);
                assert_eq!(std::fs::read_to_string(&p).unwrap(), *content);
            }
            let skill = std::fs::read_to_string(skill_root(&d, name).join("SKILL.md")).unwrap();
            assert!(skill.starts_with("---\nname: "), "{} 缺少技能头", name);
        }
        let (fresh2, msg2) = ensure(&d).unwrap();
        assert_eq!(fresh2, 0);
        assert!(msg2.contains("已就绪"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn existing_skill_is_not_overwritten() {
        let d = tmp();
        let p = skill_root(&d, GRILLING).join("SKILL.md");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "my own grilling").unwrap();
        let (fresh, _) = ensure(&d).unwrap();
        assert_eq!(fresh, 2, "只应补装缺失的 find-skills 与 blender-motion-quality-gate");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "my own grilling");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn policy_tells_model_to_pick_and_invoke() {
        let p = policy_block();
        assert!(p.contains("find-skills"));
        assert!(p.contains("grilling"));
        assert!(p.contains("blender-motion-quality-gate"));
        assert!(p.contains("直接采用"), "必须要求模型替用户选方案");
        assert!(p.contains("单条命令"), "必须提醒不要拼 shell 命令，否则权限规则匹配不到");
        assert!(p.contains("npx skills find"), "要给出具体可执行的搜索命令");
    }
}
