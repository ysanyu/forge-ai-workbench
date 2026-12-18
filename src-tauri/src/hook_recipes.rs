//! 项目级 Claude Code Hooks 配方（全本地，只读写当前项目内的 `.claude/`）。
//!
//! - 根据项目结构与嗅探到的技能标签，从内置配方库挑出可落地的 SessionStart /
//!   PreToolUse / PostToolUse 片段；
//! - 预览时只生成 JSON 文本与差异，不碰磁盘；
//! - 应用时先备份既有 `.claude/settings.json`（`.forge/hooks/backups/`），
//!   幂等合并已有配置，出错可从备份恢复；
//! - 绝不安装技能、不执行 hook 命令、不上传任何内容。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// 内置配方库（随仓库维护；没有外部依赖）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HookRecipe {
    pub id: String,
    pub title: String,
    pub stage: String,
    pub description: String,
    pub tags: Vec<String>,
    /// 与 Claude Code settings.json 一致的事件名（SessionStart 等）。
    pub event: String,
    /// 写进 hooks[event] 的完整条目。
    pub entry: Value,
}

fn hook_entry(event_suffix: &str, command: &str) -> Value {
    serde_json::json!([{
        "hooks": [{
            "type": "command",
            "command": command
        }]
    }])
}

/// 配方默认命令都是本地只读检查；`npx skills find` 属于本地嗅探，不安装、不联网上传。
pub fn builtin_recipes() -> Vec<HookRecipe> {
    let recipe = |id: &str, title: &str, stage: &str, description: &str, event: &str, tags: &[&str], cmd: &str| HookRecipe {
        id: id.into(),
        title: title.into(),
        stage: stage.into(),
        description: description.into(),
        tags: tags.iter().map(|s| s.to_string()).collect(),
        event: event.into(),
        entry: hook_entry(event, cmd),
    };
    vec![
        recipe(
            "session-project-memory", "启动时读取项目记忆与问题记录", "对话",
            "SessionStart 时提示 Claude 先读 CLAUDE.md、.forge 下的问题记录与坑点，会话自动带上项目上下文。",
            "SessionStart", &["memory", "chat"],
            "如果项目中存在 CLAUDE.md 或 .forge/，请先用 Read 读取 CLAUDE.md、.forge/ 下的问题记录与坑点，再开始本轮任务。",
        ),
        recipe(
            "session-skill-policy", "启动时加载本机技能约定", "对话",
            "让会话先读 .claude/skills/ 中已安装技能的 SKILL.md（Forge 内置 grilling / find-skills）。",
            "SessionStart", &["skill", "chat"],
            "列出 .claude/skills/ 下已安装的技能并阅读其 SKILL.md；本轮任务如匹配技能，先告知用户再按技能约定执行。",
        ),
        recipe(
            "pre-tool-write-guard", "写文件前核对项目规范", "对话",
            "PreToolUse 在写 / 覆盖文件前提醒读取项目规范与验收卡，避免覆盖用户文件。",
            "PreToolUse", &["chat", "memory"],
            "在写入或覆盖项目文件前，先确认已读 CLAUDE.md 与 .forge/product-spec.md；不要删除或覆盖用户已有文件。",
        ),
        recipe(
            "post-tool-verify", "改动后执行本地验收", "验收",
            "PostToolUse 在改动源码后提醒跑项目已有的本地构建 / 测试命令（不联网、不自动上传）。",
            "PostToolUse", &["verify", "chat"],
            "修改源码后，按项目 package.json / Cargo.toml / pyproject.toml 中已有的脚本运行本地构建或测试；只在本机执行。",
        ),
        recipe(
            "prototype-check", "原型产出后做结构自检", "原型",
            "提醒检查原型 index.html 非空、有 </html> 收尾且没有占位符。",
            "PostToolUse", &["prototype"],
            "生成或修改 prototype/index.html 后，读取文件确认正文非空、以 </html> 收尾且没有 TODO 占位符。",
        ),
        recipe(
            "ui-design-check", "UI 复刻后核对设计规范", "UI",
            "提醒检查设计稿的间距刻度、Token 一致性与响应式断点。",
            "PostToolUse", &["ui"],
            "生成或修改 .forge/ui/designs/ 下的设计稿后，检查 4/8pt 间距、设计令牌与响应式断点是否一致。",
        ),
        recipe(
            "new-project-brief", "新建项目先生成速览卡", "新建",
            "SessionStart 时提醒先了解技术栈、入口文件与运行命令。",
            "SessionStart", &["new"],
            "先扫描项目根目录，列出技术栈、入口文件、运行与构建命令，作为本轮会话的上下文。",
        ),
        recipe(
            "import-project-scan", "导入项目先列目录地图", "导入",
            "导入后第一轮对话自动给出目录地图与关键配置，便于后续对话定位。",
            "SessionStart", &["import"],
            "导入项目首次对话时，先给出目录地图与关键配置文件清单，再开始修改代码。",
        ),
        recipe(
            "tool-journal", "长任务结束后记录本地日志", "工具",
            "提醒把短视频 / Blender / Sculta 等长任务的产物路径写进 .forge/logs，便于回溯。",
            "PostToolUse", &["tool", "video"],
            "长工具任务完成后，把产物路径与关键参数记录到项目 .forge/logs/ 的当日日志；不要上传。",
        ),
        recipe(
            "skill-sniff-recipe", "嗅探技能阶段提示词（说明型）", "嗅探",
            "嗅探结果只给出可落地的方法说明；不安装技能、不改全局配置。",
            "SessionStart", &["sniff"],
            "嗅探到新技能时，只在当前项目 .forge/ 内给出可落地的阶段建议与预览，不执行安装、不修改全局配置。",
        ),
    ]
}

/// 根据项目结构与技能标签挑配方，按“新建 / 导入”优先，最多 6 条。
pub fn recommend(project: &Path, tags: &[String]) -> Vec<HookRecipe> {
    let all = builtin_recipes();
    let tag_set: std::collections::BTreeSet<&str> = tags.iter().map(|s| s.as_str()).collect();
    let has = |name: &str| project.join(name).exists();
    let mut out = Vec::new();
    let push = |id: &str, out: &mut Vec<HookRecipe>| {
        if let Some(r) = all.iter().find(|r| r.id == id) {
            out.push(r.clone());
        }
    };
    if tag_set.contains("new") || !has("package.json") && !has("Cargo.toml") && !has("pyproject.toml") {
        push("new-project-brief", &mut out);
    }
    if tag_set.contains("import") {
        push("import-project-scan", &mut out);
    }
    if has(".claude/skills") || tag_set.contains("skill") || tag_set.contains("sniff") {
        push("session-skill-policy", &mut out);
    }
    if has("CLAUDE.md") || has(".forge") || tag_set.contains("memory") {
        push("session-project-memory", &mut out);
    }
    push("pre-tool-write-guard", &mut out);
    push("post-tool-verify", &mut out);
    if has("prototype") || tag_set.contains("prototype") {
        push("prototype-check", &mut out);
    }
    if has(".forge/ui") || tag_set.contains("ui") {
        push("ui-design-check", &mut out);
    }
    if tag_set.contains("tool") || tag_set.contains("video") {
        push("tool-journal", &mut out);
    }
    if tag_set.contains("sniff") {
        push("skill-sniff-recipe", &mut out);
    }
    // 按内置配方库的稳定顺序去重
    let seen: std::collections::BTreeSet<String> = out.iter().map(|r| r.id.clone()).collect();
    all.into_iter().filter(|r| seen.contains(&r.id)).take(6).collect()
}

/// 把配方合并进 settings.json：同名 command 不重复添加；保留未知字段。
pub fn merge_recipes(settings: &Value, recipes: &[HookRecipe]) -> Value {
    let mut root = settings.as_object().cloned().unwrap_or_default();
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .unwrap();
    for recipe in recipes {
        let list = hooks
            .entry(recipe.event.clone())
            .or_insert_with(|| Value::Array(vec![]))
            .as_array_mut()
            .unwrap();
        let entry = recipe.entry.clone();
        let exists = list.iter().any(|v| v == &entry);
        if !exists {
            list.push(entry);
        }
    }
    Value::Object(root)
}

/// 只接受安全的项目内相对路径；拒绝 `..`、绝对路径和 Windows 盘符。
pub fn safe_relative(path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    if path.trim().is_empty() || p.is_absolute() {
        return Err("路径必须是项目内的相对路径（例如 .claude/settings.json）".into());
    }
    for c in p.components() {
        match c {
            Component::Normal(_) => {}
            _ => return Err("路径越界：只允许项目内的相对路径，不接受 .. 或绝对路径".into()),
        }
    }
    Ok(p.to_path_buf())
}

fn settings_path(project: &Path) -> PathBuf {
    project.join(".claude").join("settings.json")
}

fn backup_dir(project: &Path) -> PathBuf {
    project.join(".forge").join("hooks").join("backups")
}

/// 预览应用后的 settings.json 以及逐行差异（给弹窗展示，不写盘）。
pub fn preview(project: &Path, recipes: &[HookRecipe]) -> Result<(String, String), String> {
    let path = settings_path(project);
    let current = match fs::read_to_string(&path) {
        Ok(t) => serde_json::from_str::<Value>(&t).map_err(|e| format!("项目 .claude/settings.json 不是合法 JSON：{}（请先修复或移走该文件）", e))?,
        Err(_) => Value::Object(Map::new()),
    };
    let merged = merge_recipes(&current, recipes);
    let after = serde_json::to_string_pretty(&merged).map_err(|e| format!("生成配置预览失败：{}", e))?;
    let before = serde_json::to_string_pretty(&current).unwrap_or_default();
    let diff = line_diff(&before, &after);
    Ok((after, diff))
}

/// 极简逐行差异：只标新增 / 删除，够预览用，不引入依赖。
pub fn line_diff(before: &str, after: &str) -> String {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            i += 1;
            j += 1;
        } else if j < b.len() && (i >= a.len() || !a[i..].contains(&b[j])) {
            out.push(format!("+ {}", b[j]));
            j += 1;
        } else if i < a.len() {
            out.push(format!("- {}", a[i]));
            i += 1;
        }
    }
    out.join("\n")
}

/// 应用配方：先备份原文件，再幂等写入；失败自动恢复备份。
/// 返回备份路径（没有原文件时为空字符串）。
pub fn apply(project: &Path, recipes: &[HookRecipe]) -> Result<String, String> {
    let path = settings_path(project);
    let dir = backup_dir(project);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建项目 .claude 目录失败：{}（请确认项目目录可写）", e))?;
    }
    let original = match fs::read_to_string(&path) {
        Ok(t) => {
            let v: Value = serde_json::from_str(&t).map_err(|e| format!("项目 .claude/settings.json 不是合法 JSON：{}（请先修复或移走该文件）", e))?;
            Some((t, v))
        }
        Err(_) => None,
    };
    let merged = merge_recipes(
        &original.as_ref().map(|(_, v)| v.clone()).unwrap_or_else(|| Value::Object(Map::new())),
        recipes,
    );
    let text = serde_json::to_string_pretty(&merged).map_err(|e| format!("生成配置失败：{}", e))? + "\n";
    if original.as_ref().map(|(t, _)| t.as_str()) == Some(text.as_str()) {
        return Ok(String::new()); // 幂等：内容没变就不重复备份 / 写盘
    }
    let mut backup = String::new();
    if let Some((old, _)) = &original {
        fs::create_dir_all(&dir).map_err(|e| format!("创建备份目录失败：{}", e))?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string();
        let bp = dir.join(format!("settings-{}.json", stamp.replace('.', "")));
        fs::write(&bp, old).map_err(|e| format!("备份项目配置失败：{}（原文件未改动）", e))?;
        backup = bp.to_string_lossy().to_string();
    }
    if let Err(e) = fs::write(&path, &text) {
        if !backup.is_empty() {
            if let Ok(old) = fs::read_to_string(&backup) {
                let _ = fs::write(&path, old);
            }
        }
        return Err(format!("写入 .claude/settings.json 失败：{}（已尝试恢复原文件）", e));
    }
    Ok(backup)
}

/// 从指定备份恢复（只接受本项目内的路径）。
pub fn rollback(project: &Path, backup: &str) -> Result<(), String> {
    let rel = safe_relative(backup)?;
    let source = project.join(rel);
    if !source.starts_with(backup_dir(project)) {
        return Err("只能从本项目的 .forge/hooks/backups/ 目录恢复".into());
    }
    let text = fs::read_to_string(&source).map_err(|e| format!("读取备份失败：{}", e))?;
    let path = settings_path(project);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 .claude 目录失败：{}", e))?;
    }
    fs::write(&path, text).map_err(|e| format!("恢复备份失败：{}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-hooks-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn builtin_recipes_have_valid_events_and_stages() {
        let all = builtin_recipes();
        assert!(all.len() >= 8);
        for r in &all {
            assert!(["SessionStart", "PreToolUse", "PostToolUse"].contains(&r.event.as_str()));
            assert!(r.entry.is_array());
            assert!(!r.title.is_empty() && !r.description.is_empty());
        }
    }

    #[test]
    fn recommend_uses_project_structure_and_tags() {
        let d = tmp();
        fs::write(d.join("package.json"), "{}").unwrap();
        let tags = vec!["prototype".to_string(), "memory".to_string()];
        let rec = recommend(&d, &tags);
        let ids: Vec<&str> = rec.iter().map(|r| r.id.as_str()).collect();
        assert!(ids.contains(&"prototype-check"));
        assert!(ids.contains(&"session-project-memory"));
        assert!(ids.len() <= 6);
        let mut counts = std::collections::BTreeMap::new();
        for id in &ids {
            *counts.entry(id).or_insert(0) += 1;
        }
        assert!(counts.values().all(|n| *n == 1));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn merge_is_idempotent_and_keeps_existing_fields() {
        let base: Value = serde_json::from_str(r#"{"permissions":{"allow":["Bash(git status)"]},"hooks":{}}"#).unwrap();
        let r = builtin_recipes().remove(0);
        let first = merge_recipes(&base, &[r.clone()]);
        let second = merge_recipes(&first, &[r.clone()]);
        assert_eq!(first, second);
        assert_eq!(first["permissions"]["allow"][0], "Bash(git status)");
        assert_eq!(first["hooks"][&r.event].as_array().unwrap().len(), 1);
    }

    #[test]
    fn apply_backs_up_and_rolls_back_without_deleting_user_files() {
        let d = tmp();
        fs::create_dir_all(d.join(".claude")).unwrap();
        let original = r#"{"permissions":{"allow":["Bash(npm run build)"]}}"#;
        fs::write(d.join(".claude/settings.json"), original).unwrap();
        let r = builtin_recipes().remove(0);
        let backup = apply(&d, &[r.clone()]).unwrap();
        assert!(backup.contains(".forge/hooks/backups/"));
        let after = fs::read_to_string(d.join(".claude/settings.json")).unwrap();
        assert!(after.contains("permissions"));
        assert_eq!(apply(&d, &[r]).unwrap(), "", "重复应用必须是幂等的");
        let rel = Path::new(&backup)
            .strip_prefix(&d)
            .unwrap()
            .to_string_lossy()
            .to_string();
        rollback(&d, &rel).unwrap();
        assert_eq!(fs::read_to_string(d.join(".claude/settings.json")).unwrap(), original);
        assert!(fs::read_to_string(d.join(".claude/settings.json")).unwrap().contains("Bash(npm"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn rejects_path_traversal() {
        assert!(safe_relative(".claude/settings.json").is_ok());
        assert!(safe_relative("../outside").is_err());
        assert!(safe_relative("/tmp/settings.json").is_err());
        assert!(safe_relative("a/../b").is_err());
    }

    #[test]
    fn preview_shows_added_hook_lines() {
        let d = tmp();
        let r = builtin_recipes().remove(0);
        let (after, diff) = preview(&d, &[r]).unwrap();
        assert!(after.contains("hooks"));
        assert!(diff.contains("+"));
        let _ = fs::remove_dir_all(d);
    }
}
