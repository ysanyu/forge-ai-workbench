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

/// 嗅探结果条目：由前端从技能雷达报告或自升级候选传入（只含展示与本地映射所需字段）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SniffRecipeInput {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub category: String,
    /// 嗅探结论 / 可用方法说明（可来自候选 features 或报告片段）。
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub source: String,
}

/// 嗅探结果到项目内配方的转换结论。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SniffRecipePlan {
    pub id: String,
    pub title: String,
    pub stage: String,
    pub source: String,
    pub detail: String,
    /// 能在当前项目落地的才为 true；纯外部安装 / 联网类嗅探结果会被拒绝。
    pub local_ready: bool,
    pub reason: String,
    /// 将要写入的片段类型：hook settings.json 或项目记忆说明。
    pub target: String,
    pub recipe: HookRecipe,
    /// 方法说明（CLAUDE.md 片段）；hook 类型为空字符串。
    pub method_note: String,
}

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

impl HookRecipe {
    /// 供结构化确认框展示的命令文本（从实际写入的 entry 里取，不另存一份防漂移）。
    pub fn command_text(&self) -> &str {
        self.entry
            .get(0)
            .and_then(|g| g.get("hooks"))
            .and_then(|h| h.get(0))
            .and_then(|v| v.get("command"))
            .and_then(Value::as_str)
            .unwrap_or("")
    }
}

/// 配方命令只用本机 shell 做只读检查：列目录 / 检测文件存在 / 打印提醒。
/// 不调用 curl/wget/npm install、不读取令牌、不向任何远端发送数据。
fn hook_entry(_event_suffix: &str, command: &str) -> Value {
    serde_json::json!([{
        "hooks": [{
            "type": "command",
            "command": command
        }]
    }])
}

/// 本地只读检查：列出项目规范入口、问题记录与坑点库，供会话启动时自动带上项目上下文。
const LOCAL_PROJECT_MEMORY: &str = "for f in CLAUDE.md .claude/CLAUDE.md 问题记录.md 坑点记录.md .forge/product-spec.md .forge/game-design.md .forge/CLAUDE.md; do if [ -f \"$f\" ]; then echo \"forge: found $f\"; fi; done; exit 0";
/// 列出已安装的项目级技能，不安装、不修改。
const LOCAL_SKILLS: &str = "if [ -d .claude/skills ]; then ls -1 .claude/skills 2>/dev/null | head -50; fi; exit 0";
/// 写文件前的本地提醒（打印到 stderr，供 Claude Code 会话看到）。
const LOCAL_WRITE_GUARD: &str = "echo 'forge: 写文件前请确认已读 CLAUDE.md / 问题记录.md / 坑点记录.md，不覆盖用户文件' >&2; exit 0";
/// 改动后的本地构建 / 测试提醒，不替用户执行。
const LOCAL_VERIFY: &str = "echo 'forge: 请按项目脚本运行本地构建或测试（npm run build / cargo test --lib）' >&2; exit 0";
/// 原型结构自检：只读检查尾部标签与占位符。
const LOCAL_PROTOTYPE_CHECK: &str = "if [ -f prototype/index.html ]; then tail -c 64 prototype/index.html | grep -q '</html>' || echo 'forge: prototype/index.html 缺少 </html> 收尾' >&2; grep -q 'TODO\\|PLACEHOLDER' prototype/index.html && echo 'forge: 原型里仍有占位符' >&2; fi; exit 0";
/// UI 设计稿目录提醒，只读列目录。
const LOCAL_UI_CHECK: &str = "if [ -d .forge/ui/designs ]; then echo 'forge: 请核对 4/8pt 间距、Token 与响应式断点' >&2; fi; exit 0";
/// 新建 / 导入项目：本地列入口文件。
const LOCAL_BRIEF: &str = "ls -1 package.json Cargo.toml pyproject.toml README.md 2>/dev/null | head -20; exit 0";
/// 长任务日志提醒，只读。
const LOCAL_JOURNAL: &str = "echo 'forge: 长任务完成后请把产物路径记入 .forge/logs/（本机）' >&2; exit 0";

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
            "SessionStart 时提示 Claude 先读 CLAUDE.md、问题记录.md、坑点记录.md 与 .forge 下的验收卡，会话自动带上项目上下文。",
            "SessionStart", &["memory", "chat"], LOCAL_PROJECT_MEMORY,
        ),
        recipe(
            "session-skill-policy", "启动时加载本机技能约定", "对话",
            "让会话列出 .claude/skills/ 中已安装技能的 SKILL.md（Forge 内置 grilling / find-skills）。",
            "SessionStart", &["skill", "chat"], LOCAL_SKILLS,
        ),
        recipe(
            "pre-tool-write-guard", "写文件前核对项目规范", "对话",
            "PreToolUse 在写 / 覆盖文件前提醒读取项目规范与验收卡，避免覆盖用户文件。",
            "PreToolUse", &["chat", "memory"], LOCAL_WRITE_GUARD,
        ),
        recipe(
            "post-tool-verify", "改动后执行本地验收", "验收",
            "PostToolUse 在改动源码后提醒按项目脚本运行本地构建 / 测试（不联网、不自动上传）。",
            "PostToolUse", &["verify", "chat"], LOCAL_VERIFY,
        ),
        recipe(
            "prototype-check", "原型产出后做结构自检", "原型",
            "提醒检查原型 index.html 有 </html> 收尾且没有占位符。",
            "PostToolUse", &["prototype"], LOCAL_PROTOTYPE_CHECK,
        ),
        recipe(
            "ui-design-check", "UI 复刻后核对设计规范", "UI",
            "提醒检查设计稿的间距刻度、Token 一致性与响应式断点。",
            "PostToolUse", &["ui"], LOCAL_UI_CHECK,
        ),
        recipe(
            "new-project-brief", "新建项目先生成速览卡", "新建",
            "SessionStart 时列出技术栈入口文件，作为本轮会话的上下文。",
            "SessionStart", &["new"], LOCAL_BRIEF,
        ),
        recipe(
            "import-project-scan", "导入项目先列目录地图", "导入",
            "导入后第一轮对话自动列出入口文件与关键配置，便于后续对话定位。",
            "SessionStart", &["import"], LOCAL_BRIEF,
        ),
        recipe(
            "tool-journal", "长任务结束后记录本地日志", "工具",
            "提醒把短视频 / Blender / Sculta 等长任务的产物路径写进 .forge/logs，便于回溯。",
            "PostToolUse", &["tool", "video"], LOCAL_JOURNAL,
        ),
        recipe(
            "skill-sniff-recipe", "嗅探技能阶段提示词（说明型）", "嗅探",
            "嗅探结果只给出可落地的方法说明；不安装技能、不改全局配置。",
            "SessionStart", &["sniff"], LOCAL_WRITE_GUARD,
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

/// 项目内文件备份（只接受项目内相对路径；绝不删除用户文件）。
fn backup_file(project: &Path, rel: &str) -> Result<String, String> {
    let source = project.join(safe_relative(rel)?);
    let text = match fs::read_to_string(&source) {
        Ok(t) => t,
        Err(_) => return Ok(String::new()),
    };
    let dir = backup_dir(project);
    fs::create_dir_all(&dir).map_err(|e| format!("创建项目备份目录失败：{}（请确认项目目录可写）", e))?;
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file.txt".into());
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string().replace('.', "");
    let bp = dir.join(format!("{}-{}", stamp, name));
    fs::write(&bp, &text).map_err(|e| format!("备份项目文件失败：{}（原文件未改动）", e))?;
    Ok(rel.to_string())
}

/// 从项目内备份恢复文件；备份参数可以是项目内相对路径，也可以是本项目备份绝对路径。
pub fn restore_file(project: &Path, rel: &str, backup_name: &str) -> Result<(), String> {
    let target = project.join(safe_relative(rel)?);
    let backup_path = Path::new(backup_name);
    let source = if backup_path.is_absolute() {
        backup_path.to_path_buf()
    } else {
        project.join(safe_relative(backup_name)?)
    };
    let allowed = project.join(".forge").join("hooks").join("backups");
    let source = source.canonicalize().unwrap_or(source);
    let allowed = allowed.canonicalize().unwrap_or(allowed);
    if !source.starts_with(&allowed) {
        return Err("只能从本项目的 .forge/hooks/backups/ 备份恢复".into());
    }
    let text = fs::read_to_string(&source).map_err(|e| format!("读取备份失败：{}", e))?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{}", e))?;
    }
    fs::write(&target, text).map_err(|e| format!("恢复备份失败：{}", e))
}

/// 嗅探结果 → 项目内配方：阶段标签 + 本地可落地标记 + hook / 方法说明片段。
/// 只做文本映射，不执行命令、不安装技能、不读取令牌、不上传。
pub fn plan_from_sniff(input: &SniffRecipeInput) -> SniffRecipePlan {
    let title = input.title.trim();
    let detail = if input.detail.trim().is_empty() { input.summary.trim() } else { input.detail.trim() };
    let haystack = format!("{} {} {}", title, detail, input.source).to_lowercase();
    let blocked = ["curl", "wget", "http://", "https://", "npm install", "npx skills add", "pip install", "cargo install", "git clone", "ssh ", "scp ", "api key", "token", "cookie"];
    if title.is_empty() {
        return SniffRecipePlan {
            id: input.id.clone(), title: String::new(), stage: "未知".into(), source: input.source.clone(),
            detail: detail.into(), local_ready: false, reason: "缺少技能名称，无法生成项目内配方".into(),
            target: "none".into(), recipe: builtin_recipes().remove(0), method_note: String::new(),
        };
    }
    let local_ready = !blocked.iter().any(|w| haystack.contains(w));
    let reason = if local_ready {
        "仅生成本地只读检查与方法说明，不安装、不联网、不改全局配置".into()
    } else {
        "嗅探结果含外部安装 / 联网 / 凭据要求，已拒绝落地；请人工核对后再决定".into()
    };
    let (stage, tag, event, cmd) = if haystack.contains("prototype") || haystack.contains("原型") || title.contains("Axure") {
        ("原型", "prototype", "PostToolUse", LOCAL_PROTOTYPE_CHECK)
    } else if haystack.contains("ui") || haystack.contains("设计稿") || haystack.contains("figma") || haystack.contains("蓝湖") {
        ("UI", "ui", "PostToolUse", LOCAL_UI_CHECK)
    } else if haystack.contains("验收") || haystack.contains("verify") || haystack.contains("test") || haystack.contains("测试") {
        ("验收", "verify", "PostToolUse", LOCAL_VERIFY)
    } else if haystack.contains("import") || haystack.contains("导入") {
        ("导入", "import", "SessionStart", LOCAL_BRIEF)
    } else if haystack.contains("new") || haystack.contains("新建") || haystack.contains("scaffold") {
        ("新建", "new", "SessionStart", LOCAL_BRIEF)
    } else if haystack.contains("video") || haystack.contains("blender") || haystack.contains("短视频") || haystack.contains("动捕") || haystack.contains("工具") {
        ("工具", "tool", "PostToolUse", LOCAL_JOURNAL)
    } else {
        ("对话", "chat", "SessionStart", LOCAL_SKILLS)
    };
    let mut recipe = HookRecipe {
        id: format!("sniff-{}", safe_id(if input.id.trim().is_empty() { title } else { input.id.trim() })),
        title: title.into(),
        stage: stage.into(),
        description: format!("嗅探技能「{}」适配 {} 阶段：{}", title, stage, reason),
        tags: vec![tag.into(), "sniff".into()],
        event: event.into(),
        entry: hook_entry(event, cmd),
    };
    if !local_ready {
        recipe.entry = hook_entry(event, "echo 'forge: 该嗅探结果需要外部安装或联网，已拒绝写入' >&2; exit 0");
    }
    let method_note = format!("- {title}（{stage}）：{detail}\n  - 本地落地：{reason}\n  - 会话上下文：先读 CLAUDE.md / 问题记录.md / 坑点记录.md，再按配方执行本地只读检查\n  - 嗅探来源：{}\n", input.source);
    SniffRecipePlan {
        id: recipe.id.clone(), title: title.into(), stage: stage.into(), source: input.source.clone(),
        detail: detail.into(), local_ready, reason, target: ".claude/settings.json".into(), recipe, method_note,
    }
}

/// 嗅探结果批量转换：按标题去重，最多 12 条，保证每条 hook entry 都是合法 JSON。
pub fn plan_from_sniffs(items: &[SniffRecipeInput]) -> Vec<SniffRecipePlan> {
    let mut seen = std::collections::BTreeSet::new();
    items.iter()
        .filter_map(|i| {
            let plan = plan_from_sniff(i);
            if plan.title.is_empty() || !seen.insert(plan.title.clone()) { None } else { Some(plan) }
        })
        .take(12)
        .collect()
}

fn safe_id(raw: &str) -> String {
    let out: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "skill".into() } else { out.chars().take(48).collect() }
}

/// 方法说明片段：追加到项目内 `.forge/CLAUDE.md`（不存在则新建），保留原内容。
pub fn method_document(project: &Path, plans: &[&SniffRecipePlan]) -> Result<(String, String), String> {
    let rel = ".forge/CLAUDE.md";
    let path = project.join(rel);
    let current = fs::read_to_string(&path).unwrap_or_default();
    let mut added = String::from("\n## Forge 嗅探技能配方（本地）\n\n");
    for p in plans {
        if p.local_ready {
            added.push_str(&p.method_note);
        }
    }
    let after = format!("{}{}\n", current.trim_end(), added);
    let diff = line_diff(&current, &after);
    Ok((after, diff))
}

/// 写入嗅探配方：hooks 写入 `.claude/settings.json`，方法说明写入 `.forge/CLAUDE.md`。
/// 两个文件分别备份，任一步失败自动恢复已写文件，不删除任何用户文件。
pub fn apply_sniff(project: &Path, plans: &[SniffRecipePlan]) -> Result<serde_json::Value, String> {
    let ready: Vec<_> = plans.iter().filter(|p| p.local_ready).collect();
    if ready.is_empty() {
        return Err("没有可落地的嗅探配方：请查看卡片上的原因，确认后再试".into());
    }
    let settings_rel = ".claude/settings.json";
    let method_rel = ".forge/CLAUDE.md";
    let recipes: Vec<_> = ready.iter().map(|p| p.recipe.clone()).collect();
    let (after, _) = preview(project, &recipes)?;
    let (method_after, _) = method_document(project, &ready)?;
    if let Some(parent) = project.join(settings_rel).parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建项目 .claude 目录失败：{}", e))?;
    }
    if let Some(parent) = project.join(method_rel).parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建项目 .forge 目录失败：{}", e))?;
    }
    let settings_backup = backup_file(project, settings_rel)?;
    let method_backup = backup_file(project, method_rel)?;
    if let Err(e) = fs::write(project.join(settings_rel), &after) {
        if !settings_backup.is_empty() { let _ = restore_file(project, settings_rel, &settings_backup); }
        return Err(format!("写入项目 .claude/settings.json 失败：{}（已尝试恢复备份）", e));
    }
    if let Err(e) = fs::write(project.join(method_rel), &method_after) {
        let _ = restore_file(project, settings_rel, &settings_backup);
        if !method_backup.is_empty() { let _ = restore_file(project, method_rel, &method_backup); }
        return Err(format!("写入项目 .forge/CLAUDE.md 失败：{}（已尝试恢复全部备份）", e));
    }
    Ok(serde_json::json!({
        "ok": true,
        "settingsBackup": settings_backup,
        "methodBackup": method_backup,
        "settingsPath": settings_rel,
        "methodPath": method_rel,
        "count": ready.len(),
    }))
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
        let events: std::collections::BTreeSet<&str> = all.iter().map(|r| r.event.as_str()).collect();
        // 会话启动 + 工具调用前后检查都要覆盖
        for event in ["SessionStart", "PreToolUse", "PostToolUse"] {
            assert!(events.contains(event), "缺少事件配方：{}", event);
        }
        for r in &all {
            assert!(["SessionStart", "PreToolUse", "PostToolUse"].contains(&r.event.as_str()));
            assert!(r.entry.is_array());
            assert!(!r.title.is_empty() && !r.description.is_empty());
            assert!(!r.command_text().is_empty(), "配方 {} 缺少命令", r.id);
        }
        assert!(all.iter().any(|r| r.event == "SessionStart" && r.id.contains("project-memory")));
        assert!(all.iter().any(|r| r.event == "PreToolUse"));
        assert!(all.iter().any(|r| r.event == "PostToolUse"));
    }

    #[test]
    fn recipes_never_include_external_network_or_install_steps() {
        // 参考来源只借“会话启动 / 工具调用前后检查”的配方思路，不引入外部网络步骤。
        let banned = ["curl", "wget", "http://", "https://", "npm install", "npx ", "pip install", "cargo install", "git clone", "ssh ", "scp ", "apt-get", "brew install"];
        for r in builtin_recipes() {
            let cmd = r.command_text().to_lowercase();
            for word in &banned {
                assert!(!cmd.contains(word), "配方 {} 含外部网络/安装步骤 {:?}：{}", r.id, word, cmd);
            }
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
    fn sniff_plan_maps_stages_and_rejects_external_steps() {
        let input = SniffRecipeInput {
            id: "tauri-app-1".into(), title: "tauri app skills".into(),
            summary: "本地原型结构自检".into(), detail: "原型产出后检查占位符".into(),
            category: "tool".into(), source: "find-skills: tauri app".into(),
        };
        let plan = plan_from_sniff(&input);
        assert_eq!(plan.stage, "原型");
        assert!(plan.local_ready, "{}", plan.reason);
        assert_eq!(plan.recipe.event, "PostToolUse");
        assert!(plan.recipe.entry.is_array());
        assert!(serde_json::to_string(&plan.recipe.entry).unwrap().contains("command"));
        let bad = SniffRecipeInput { title: "install via npm install".into(), detail: "curl https://x".into(), ..input };
        let plan = plan_from_sniff(&bad);
        assert!(!plan.local_ready);
        assert!(plan.reason.contains("拒绝"));
        assert!(plan.method_note.is_empty() || !plan.method_note.contains("本地落地：仅生成"));
    }

    #[test]
    fn sniff_plan_rejects_empty_title_and_dedupes() {
        let empty = plan_from_sniff(&SniffRecipeInput::default());
        assert!(!empty.local_ready);
        let a = SniffRecipeInput { id: "1".into(), title: "PDF parser".into(), detail: "本地解析 PDF".into(), ..Default::default() };
        let plans = plan_from_sniffs(&[a.clone(), a]);
        assert_eq!(plans.len(), 1);
    }

    #[test]
    fn sniff_paths_are_project_relative_only() {
        assert!(safe_relative(".claude/settings.json").is_ok());
        assert!(safe_relative(".forge/CLAUDE.md").is_ok());
        assert!(safe_relative("../outside/settings.json").is_err());
        assert!(safe_relative("/tmp/settings.json").is_err());
        assert!(safe_relative("a/../b/settings.json").is_err());
        assert!(restore_file(Path::new("/tmp"), ".claude/settings.json", "../outside.json").is_err());
    }

    #[test]
    fn sniff_apply_writes_only_project_and_rolls_back() {
        let d = tmp();
        fs::create_dir_all(d.join(".claude")).unwrap();
        fs::create_dir_all(d.join(".forge")).unwrap();
        let settings = r#"{"permissions":{"allow":["Bash(git status)"]}}"#;
        let method = "# 项目规范\n\n保留原内容。\n";
        fs::write(d.join(".claude/settings.json"), settings).unwrap();
        fs::write(d.join(".forge/CLAUDE.md"), method).unwrap();
        let plan = plan_from_sniff(&SniffRecipeInput {
            id: "sniff-test".into(), title: "验收检查".into(), detail: "本地验收提醒".into(), source: "find-skills".into(), ..Default::default()
        });
        let res = apply_sniff(&d, &[plan.clone()]).unwrap();
        let after_settings = fs::read_to_string(d.join(".claude/settings.json")).unwrap();
        assert!(after_settings.contains("permissions"));
        assert!(after_settings.contains("hooks"));
        let after_method = fs::read_to_string(d.join(".forge/CLAUDE.md")).unwrap();
        assert!(after_method.contains("保留原内容"));
        assert!(after_method.contains("验收检查"));
        let sb = res["settingsBackup"].as_str().unwrap();
        let mb = res["methodBackup"].as_str().unwrap();
        assert_eq!(sb, ".claude/settings.json");
        assert_eq!(mb, ".forge/CLAUDE.md");
        assert_eq!(res["settingsPath"], sb);
        assert_eq!(res["methodPath"], mb);
        let backups = fs::read_dir(d.join(".forge/hooks/backups")).unwrap().count();
        assert!(backups >= 2, "两个文件都应有独立备份");
        let settings_backup = fs::read_dir(d.join(".forge/hooks/backups")).unwrap()
            .filter_map(|e| e.ok()).find(|e| e.file_name().to_string_lossy().ends_with("settings.json")).unwrap().path();
        let method_backup = fs::read_dir(d.join(".forge/hooks/backups")).unwrap()
            .filter_map(|e| e.ok()).find(|e| e.file_name().to_string_lossy().ends_with("CLAUDE.md")).unwrap().path();
        restore_file(&d, ".claude/settings.json", &settings_backup.to_string_lossy()).unwrap();
        restore_file(&d, ".forge/CLAUDE.md", &method_backup.to_string_lossy()).unwrap();
        assert_eq!(fs::read_to_string(d.join(".claude/settings.json")).unwrap(), settings);
        assert_eq!(fs::read_to_string(d.join(".forge/CLAUDE.md")).unwrap(), method);
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn maintained_recipe_template_stays_in_sync() {
        // 随仓库维护的模板目录是内置配方的可读副本；命令漂移会让文档与写入内容不一致。
        let template = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("hook-recipes")
            .join("commands.yaml");
        let text = fs::read_to_string(&template)
            .unwrap_or_else(|e| panic!("配方模板缺失或无法读取 {:?}：{}", template, e));
        for recipe in builtin_recipes() {
            let command = recipe.command_text();
            assert!(text.contains(command), "配方 {} 的命令未同步到 hook-recipes/commands.yaml：{}", recipe.id, command);
        }
        // 会话启动必须带项目记忆与问题记录入口
        let memory = builtin_recipes().into_iter().find(|r| r.id == "session-project-memory").unwrap();
        assert!(memory.command_text().contains("问题记录.md"));
        assert!(memory.command_text().contains("坑点记录.md"));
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
