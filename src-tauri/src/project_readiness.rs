//! 新建 / 导入完成后的本地就绪检查。
//!
//! 和设置页的凭证体检（`doctor.rs`）分工：这里是「项目能不能开工」的四个本地前提：
//! Claude CLI 可执行、项目目录可写、必要配置文件存在、工具依赖可用。
//! 全部只读本机磁盘 / 进程，不联网、不上传，也不会替用户改权限或删文件。
//!
//! 每条结论都是 `ok | warn | fail`，带人话的「现状 + 下一步」。检查失败不阻断项目创建，
//! 前端据此把项目标成「未就绪」并给重试按钮。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 项目就绪检查的来源：新建 / 导入 / 手动重试。
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReadinessInput {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub source: String,
}

/// 单项检查结论。字段与设置页体检一致，前端可以复用 `renderCheck` 的三档配色思路。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReadinessItem {
    /// 稳定 id：cli / writable / config / tools
    pub id: &'static str,
    pub title: String,
    /// ok | warn | fail
    pub level: &'static str,
    pub summary: String,
    pub detail: String,
    /// 本地修复指引（说清用户下一步能做什么）
    pub hint: String,
    /// 对应修复动作：install-cli / retry（没有动作时为空）
    pub action: &'static str,
    /// 可复用的既有产物（仅 reuse 项有值）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<ReusableAsset>,
}

/// 导入时发现的可复用本地产物 / 质检数据。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReusableAsset {
    /// 相对项目的路径（只回相对路径，不让界面暴露用户机器上的绝对路径）
    pub path: String,
    pub label: String,
    /// ready = 有内容可直接复用；empty = 存在但空；missing = 没有
    pub state: &'static str,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadinessReport {
    pub project: String,
    pub source: String,
    pub checked_at: String,
    /// ready | not-ready
    pub level: String,
    pub summary: String,
    pub items: Vec<ReadinessItem>,
    /// 每个可用产物一行人话提示；新建项目时通常为空
    pub reusable: Vec<String>,
    /// 本地诊断片段（不上传、不含令牌）
    pub diagnostic: String,
}

fn item(
    id: &'static str,
    title: &str,
    level: &'static str,
    summary: impl Into<String>,
    detail: impl Into<String>,
    hint: impl Into<String>,
    action: &'static str,
) -> ReadinessItem {
    ReadinessItem {
        id,
        title: title.into(),
        level,
        summary: summary.into(),
        detail: detail.into(),
        hint: hint.into(),
        action,
        assets: Vec::new(),
    }
}

fn short(s: &str, n: usize) -> String {
    let clean = s.lines().next().unwrap_or("").trim();
    if clean.chars().count() <= n {
        clean.to_string()
    } else {
        format!("{}…", clean.chars().take(n).collect::<String>())
    }
}

/// 可复用的本地产物清单：只判断存在与是否为空，不读内容、不改文件。
const REUSABLE: &[(&str, &str)] = &[
    (".forge/project.json", "Forge 项目配置"),
    (".forge/import-preflight.json", "导入预检报告"),
    (".forge/import-preflight.md", "导入预检笔记"),
    (".forge/verify/latest.json", "最近一次验收报告"),
    (".forge/product-spec.md", "需求 / 验收卡"),
    (".forge/game-design.md", "玩法设计卡"),
    (".forge/chat/history.jsonl", "历史对话记录"),
    ("prototype/index.html", "原型页面"),
    ("CLAUDE.md", "项目约定"),
];

pub(crate) fn reusable_assets(dir: &Path) -> Vec<ReusableAsset> {
    let mut out = Vec::new();
    for (rel, label) in REUSABLE {
        let path = dir.join(rel);
        let (state, note) = match std::fs::metadata(&path) {
            Ok(m) if m.is_file() && m.len() == 0 => (
                "empty",
                "文件存在但是空的；可以在对话里让 Claude 补全，不会覆盖用户其它文件。".to_string(),
            ),
            Ok(m) if m.is_file() => (
                "ready",
                format!("{}，可在对话 / 验收里直接引用。", format_bytes(m.len())),
            ),
            Ok(_) => continue,
            Err(_) => continue,
        };
        out.push(ReusableAsset {
            path: (*rel).to_string(),
            label: (*label).to_string(),
            state,
            note,
        });
    }
    out
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    } else {
        format!("{} KB", bytes / 1024)
    }
}

/// CLI 可执行状态的纯判定：找到路径、跑过 `--version` 之后只按退出码与输出下结论。
/// 抽成纯函数是为了单测「CLI 缺失 / 存在但不可执行」两条失败路径，不依赖本机是否装了 claude。
pub(crate) fn cli_result(executable: Option<&str>, status: Option<i32>, stdout: &str, stderr: &str) -> ReadinessItem {
    let path = match executable {
        Some(p) => p,
        None => {
            return item(
                "cli", "Claude Code CLI", "fail", "没找到 Claude CLI",
                "未找到 claude CLI，请确认已安装 Claude Code 并在 PATH 中，或在设置里指定路径",
                "到设置页点「一键安装」，装好后回来点「重新检查」；也可以自己装好并在设置里指定路径。",
                "install-cli",
            )
        }
    };
    if status == Some(0) {
        let version = short(stdout, 60);
        let version = if version.is_empty() { short(stderr, 60) } else { version };
        return item(
            "cli", "Claude Code CLI", "ok",
            if version.is_empty() { "Claude CLI 可执行".to_string() } else { format!("Claude CLI 可执行（{}）", version) },
            format!("可执行文件：{}", path),
            "", "",
        );
    }
    let detail = match status {
        Some(code) => format!("可执行文件：{}；退出码 {}；{}", path, code, short(stderr, 160)),
        None => format!("可执行文件：{}；启动失败：{}", path, short(stderr, 160)),
    };
    item(
        "cli", "Claude Code CLI", "fail", "找到了 claude，但它跑不起来", detail,
        "常见原因是安装残留的占位脚本或没执行权限。到设置页重新「一键安装」，装好后点「重新检查」。",
        "install-cli",
    )
}

/// CLI 检查。带配置里指定的路径时直接用它；否则沿 PATH 与常见安装目录找。
/// 找到后跑一次 `--version`，把「装了但跑不起来」（例如本机踩过的 stub 占位脚本）判成 fail。
pub(crate) fn check_cli(app: &tauri::AppHandle) -> ReadinessItem {
    let configured = crate::commands::readiness_claude_bin(app);
    let path = match crate::claude_runner::find_claude(configured.as_deref()) {
        Ok(p) => p,
        Err(e) => return cli_result(None, None, "", &e),
    };
    match Command::new(&path).arg("--version").output() {
        Ok(out) => cli_result(Some(&path), out.status.code(), &String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr)),
        Err(e) => cli_result(Some(&path), None, "", &e.to_string()),
    }
}

/// 目录可写：只读探测权限位 + 真建一个临时文件后立即清理（只碰 `.forge/` 应用产物）。
/// 没有写权限时绝不 chmod、绝不删用户文件，只给本机修复指引。
pub(crate) fn check_writable(dir: &Path) -> ReadinessItem {
    if !dir.is_dir() {
        return item(
            "writable", "项目目录可写", "fail", "项目目录不存在或不是文件夹",
            format!("目录：{}", dir.display()),
            "确认项目目录还在本机；如果被移走，请在项目列表里移除后重新导入正确目录（移除只摘注册表，不删文件）。",
            "retry",
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::metadata(dir) {
            Ok(m) if m.permissions().mode() & 0o222 == 0 => {
                return item(
                    "writable", "项目目录可写", "fail", "当前账号没有这个目录的写入权限",
                    format!("目录：{}；Forge 需要写 .forge/project.json 等应用产物。", dir.display()),
                    "在本机终端执行 chmod u+w <目录> 后点「重新检查」；Forge 不会替你改权限。",
                    "retry",
                );
            }
            Ok(_) => {}
            Err(e) => {
                return item(
                    "writable", "项目目录可写", "fail", "读不到目录权限",
                    format!("目录：{}；{}", dir.display(), e),
                    "确认目录存在且当前账号可访问，再点「重新检查」。", "retry",
                );
            }
        }
    }
    #[cfg(windows)]
    {
        if std::fs::metadata(dir).map(|m| m.permissions().readonly()).unwrap_or(false) {
            return item(
                "writable", "项目目录可写", "fail", "目录是只读属性",
                format!("目录：{}；Forge 需要写 .forge/project.json 等应用产物。", dir.display()),
                "在资源管理器取消该目录的「只读」属性后点「重新检查」。", "retry",
            );
        }
    }
    // 权限位只是近似判断（ACL / 只读文件系统仍可能拒绝写入），再做一次真实探测。
    let probe = dir.join(".forge/.forge-write-probe");
    match std::fs::create_dir_all(probe.parent().unwrap_or(dir))
        .and_then(|_| std::fs::write(&probe, "ok"))
    {
        Ok(_) => {
            // 只清理自己刚建的探针文件，绝不递归删目录、绝不碰用户文件。
            let _ = std::fs::remove_file(&probe);
            let level = if probe.exists() { "warn" } else { "ok" };
            if level == "warn" {
                item(
                    "writable", "项目目录可写", "warn", "探针文件写进去了，但没能自动清理",
                    format!("目录：{}；可以正常写 .forge/ 应用产物，探针残留在 .forge/.forge-write-probe。", dir.display()),
                    "可在文件管理器里手动删除这个空的探针文件，不影响项目使用。", "retry",
                )
            } else {
                item(
                    "writable", "项目目录可写", "ok", "项目目录可写",
                    "已在本机 .forge/ 下写入并清理一个临时探针文件；未改动任何用户文件。", "", "",
                )
            }
        }
        Err(e) => item(
            "writable", "项目目录可写", "fail", "目录看着可写，但探针文件写不进去",
            format!("目录：{}；{}", dir.display(), e),
            "检查磁盘是否已满 / 目录是否被系统保护，处理后点「重新检查」。", "retry",
        ),
    }
}

/// 必要配置文件：`.forge/project.json` 必须有，README / 内置技能缺失只提醒。
pub(crate) fn check_config(dir: &Path) -> ReadinessItem {
    let meta = dir.join(".forge/project.json");
    let has_meta = match std::fs::read_to_string(&meta) {
        Ok(text) => serde_json::from_str::<serde_json::Value>(&text).is_ok(),
        Err(_) => false,
    };
    if !has_meta {
        return item(
            "config", "必要配置文件", "fail", "缺 .forge/project.json 或文件损坏",
            format!("目录：{}；Forge 靠这份元数据识别项目，对话 / 原型 / 验收都会读它。", dir.display()),
            "重新导入该项目目录（导入会重建元数据，导入前会自动快照）；不要手改项目里的其它文件。",
            "retry",
        );
    }
    let mut missing = Vec::new();
    if !dir.join("README.md").exists()
        && !std::fs::read_dir(dir)
            .map(|it| it.flatten().any(|e| e.file_name().to_string_lossy().to_ascii_lowercase().starts_with("readme")))
            .unwrap_or(false)
    {
        missing.push("README（只影响项目速览，不影响运行）");
    }
    if !crate::builtin_skills::all_installed(dir) {
        missing.push("内置技能 grilling / find-skills（对话时会自动补装）");
    }
    if !crate::memory_skill::installed(dir) {
        missing.push("project-memory-system 技能（导入 / 切换项目时会自动补装）");
    }
    if missing.is_empty() {
        item(
            "config", "必要配置文件", "ok", "项目元数据齐全",
            ".forge/project.json 可以正常解析；内置技能与速览文件都在。", "", "",
        )
    } else {
        item(
            "config", "必要配置文件", "warn", "核心配置齐全，有可补的辅助文件",
            format!("缺少：{}", missing.join("；")),
            "不影响开工；下次导入 / 切换项目时 Forge 会自动补装技能。需要现在补齐可点「重新检查」。",
            "retry",
        )
    }
}

/// 工具依赖：Node / npm / npx 是 MCP 与开发者工具依赖；小程序 / uni-app 项目再看厂商 CLI。
pub(crate) fn check_tools(app: &tauri::AppHandle, dir: &Path) -> ReadinessItem {
    let missing: Vec<&str> = ["node", "npm", "npx"]
        .iter()
        .copied()
        .filter(|name| {
            which::which(name).is_err() && crate::path_ext::candidate_paths(name).is_empty()
        })
        .collect();
    let meta = crate::generator::read_meta(dir);
    let kind = meta.as_ref().map(|m| m.kind.as_str()).unwrap_or("");
    let c = crate::commands::readiness_config(app);
    let mut devtools: Vec<(&str, Option<String>)> = Vec::new();
    if kind == "miniprogram" {
        devtools.push(("微信开发者工具", c.wechat_devtools_path.clone().or_else(crate::config::detect_wechat_devtools)));
    }
    if kind == "uniapp" {
        devtools.push(("HBuilderX", c.hbuilderx_path.clone().or_else(crate::config::detect_hbuilderx)));
    }
    let missing_devtools: Vec<&str> = devtools
        .iter()
        .filter(|(_, path)| path.as_ref().map(|p| PathBuf::from(p).exists()).unwrap_or(false) == false)
        .map(|(name, _)| *name)
        .collect();
    if missing.is_empty() && missing_devtools.is_empty() {
        let detail = if devtools.is_empty() {
            "node / npm / npx 已在本机找到；当前项目类型不额外要求厂商工具。".to_string()
        } else {
            format!(
                "node / npm / npx 已在本机找到；{} 已配置。",
                devtools.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(" / ")
            )
        };
        item("tools", "工具依赖", "ok", "工具依赖可用", detail, "", "")
    } else {
        let mut parts = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("缺 {}（MCP / 设计稿分析会用到）", missing.join(" / ")));
        }
        if !missing_devtools.is_empty() {
            parts.push(format!(
                "未找到 {}；可在设置页填写路径，或装上开发者工具后点「重新检查」",
                missing_devtools.join(" / ")
            ));
        }
        item(
            "tools", "工具依赖", "warn", "部分工具依赖缺失", parts.join("；"),
            "装好 Node.js（含 npm / npx，MCP 依赖它）后点「重新检查」；缺失只影响对应能力，项目已创建成功。",
            "retry",
        )
    }
}

/// 生成诊断文本，复制 / 记日志都用它；只含相对路径与本机结论，不含令牌。
fn diagnostic(report: &ReadinessReport) -> String {
    let mut lines = vec![
        "Forge 项目就绪检查（本机生成，不上传）".to_string(),
        format!("来源：{} · 结论：{} — {}", report.source, report.level, report.summary),
        String::new(),
    ];
    for it in &report.items {
        lines.push(format!("[{}] {}：{} — {}", it.level, it.title, it.summary, it.detail));
        if !it.hint.is_empty() {
            lines.push(format!("  修复指引：{}", it.hint));
        }
    }
    if !report.reusable.is_empty() {
        lines.push(String::new());
        lines.push("可复用产物：".to_string());
        for line in &report.reusable {
            lines.push(format!("  - {}", line));
        }
    }
    lines.join("\n")
}

/// 本地就绪检查主入口：只依赖传入的项目路径，不读写全局注册表。
/// `app` 仅用于读取本机配置（CLI 指定路径 / 开发者工具路径）。
pub fn check(app: &tauri::AppHandle, project: &str, source: &str) -> Result<ReadinessReport, String> {
    let dir = Path::new(project.trim());
    if !dir.is_dir() {
        return Err(format!("就绪检查失败：项目目录不存在 — {}。请确认项目还在本机，或从项目列表重新导入。", dir.display()));
    }
    let src = match source.trim() {
        "create" => "新建",
        "import" => "导入",
        "retry" => "手动重试",
        "" => "就绪检查",
        other => other,
    };
    let reusable = reusable_assets(dir);
    let mut items = vec![
        check_cli(app),
        check_writable(dir),
        check_config(dir),
        check_tools(app, dir),
    ];
    let mut hints = Vec::new();
    let mut reuse_info = Vec::new();
    for a in &reusable {
        let state_label = match a.state {
            "ready" => "可复用",
            "empty" => "空文件",
            _ => "未找到",
        };
        hints.push(format!("{}（{}）：{} — {}", a.label, a.path, state_label, a.note));
        if a.state == "ready" {
            reuse_info.push(format!("{} {}", a.label, a.path));
        }
    }
    // 可复用产物只在「导入」时挂到配置检查项上；新建项目通常没有这些文件。
    if src == "导入" {
        if let Some(cfg) = items.iter_mut().find(|i| i.id == "config") {
            cfg.assets = reusable;
        }
    }
    let failed = items.iter().any(|i| i.level == "fail");
    let warnings = items.iter().filter(|i| i.level == "warn").count();
    let level = if failed { "not-ready" } else { "ready" }.to_string();
    let summary = if failed {
        format!(
            "未就绪：{} 项必须处理{}。项目已{}完成，处理完点「重新检查」即可开工。",
            items.iter().filter(|i| i.level == "fail").count(),
            if warnings > 0 { format!("，另有 {} 项提醒", warnings) } else { String::new() },
            src
        )
    } else if warnings > 0 {
        format!("已就绪，有 {} 项可优化的提醒；不影响开工。", warnings)
    } else {
        format!("已就绪：CLI、目录、配置与工具依赖全部通过（{}）。", src)
    };
    let report = ReadinessReport {
        project: project.trim().to_string(),
        source: src.to_string(),
        checked_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        level,
        summary,
        items,
        reusable: hints,
        diagnostic: String::new(),
    };
    let mut report = report;
    report.diagnostic = diagnostic(&report);
    // 输出不含绝对路径以外的敏感信息；只记动作，日志不记令牌。
    crate::commands::readiness_log(app, project, &format!("{}检查：{}", src, report.summary));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-readiness-{}-{}", name, uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, text).unwrap();
    }

    #[test]
    fn missing_cli_is_fail_with_install_hint() {
        // CLI 缺失：不传路径。结论必须是 fail，并给出「去设置一键安装」的下一步。
        let r = cli_result(None, None, "", "未找到 claude CLI，请确认已安装 Claude Code 并在 PATH 中");
        assert_eq!(r.level, "fail");
        assert!(r.summary.contains("没找到"), "{}", r.summary);
        assert!(r.hint.contains("一键安装"), "{}", r.hint);
        assert_eq!(r.action, "install-cli");
    }

    #[test]
    fn cli_found_but_not_executable_is_fail_not_ok() {
        // 本机踩过的坑：claude.exe 是 500B 占位脚本、无执行位。
        // 只看「文件存在」会误判就绪，必须按 --version 的退出码判 fail。
        let r = cli_result(
            Some("/Users/demo/.npm-global/bin/claude.exe"),
            Some(126), "", "Permission denied",
        );
        assert_eq!(r.level, "fail", "{:?}", r);
        assert!(r.detail.contains("Permission denied"), "{}", r.detail);
        assert!(r.hint.contains("一键安装"), "{}", r.hint);
        assert_eq!(r.action, "install-cli");

        let ok = cli_result(Some("/usr/local/bin/claude"), Some(0), "2.1.205\n", "");
        assert_eq!(ok.level, "ok");
        assert!(ok.summary.contains("2.1.205"), "{}", ok.summary);
        assert!(ok.action.is_empty());
    }

    #[test]
    fn unwritable_directory_is_fail_without_chmod() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let d = tmp("readonly");
            fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
            let r = check_writable(&d);
            assert_eq!(r.level, "fail", "{:?}", r);
            assert!(r.hint.contains("chmod u+w"), "{}", r.hint);
            assert_eq!(fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o555, "检查不得改权限");
            assert!(!d.join(".forge/.forge-write-probe").exists(), "失败路径不能留探针");
            fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
            fs::remove_dir_all(&d).unwrap();
        }
    }

    #[test]
    fn writable_directory_probe_cleans_up_only_its_own_file() {
        let d = tmp("writable");
        write(&d, "user.txt", "用户文件不能动");
        let r = check_writable(&d);
        assert_eq!(r.level, "ok", "{:?}", r);
        assert!(!d.join(".forge/.forge-write-probe").exists(), "探针必须清理");
        assert_eq!(fs::read_to_string(d.join("user.txt")).unwrap(), "用户文件不能动");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn config_requires_valid_project_meta_and_reports_missing_helpers() {
        let d = tmp("config");
        let r = check_config(&d);
        assert_eq!(r.level, "fail");
        assert!(r.summary.contains("project.json"), "{}", r.summary);
        write(&d, ".forge/project.json", "{ broken json");
        let r = check_config(&d);
        assert_eq!(r.level, "fail", "损坏的元数据不能当成功");
        write(&d, ".forge/project.json", "{\"name\":\"ok\"}");
        // 内置技能缺失只提醒，不阻断开工
        let r = check_config(&d);
        assert_eq!(r.level, "warn", "{:?}", r);
        assert!(r.hint.contains("自动补装"), "{}", r.hint);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn reusable_assets_detect_qa_data_and_never_expose_absolute_paths() {
        let d = tmp("reuse");
        write(&d, ".forge/project.json", "{\"name\":\"x\"}");
        write(&d, ".forge/import-preflight.json", "{\"level\":\"ok\"}");
        write(&d, ".forge/verify/latest.json", "{\"ok\":true}");
        write(&d, ".forge/product-spec.md", "");
        let assets = reusable_assets(&d);
        let by_path: std::collections::HashMap<_, _> = assets.iter().map(|a| (a.path.as_str(), a)).collect();
        assert_eq!(by_path[".forge/project.json"].state, "ready");
        assert_eq!(by_path[".forge/import-preflight.json"].state, "ready");
        assert_eq!(by_path[".forge/verify/latest.json"].state, "ready");
        assert_eq!(by_path[".forge/product-spec.md"].state, "empty");
        assert!(assets.iter().all(|a| !a.path.starts_with('/')), "只回相对路径");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn diagnostic_text_has_local_only_remediation_and_no_token() {
        let d = tmp("diagnostic");
        let item = item("writable", "项目目录可写", "fail", "没有写权限", "目录不可写", "chmod u+w 后重试", "retry");
        let report = ReadinessReport {
            project: d.to_string_lossy().to_string(),
            source: "导入".into(),
            checked_at: String::new(),
            level: "not-ready".into(),
            summary: "未就绪".into(),
            items: vec![item],
            reusable: vec!["导入预检报告 .forge/import-preflight.json：可复用".into()],
            diagnostic: String::new(),
        };
        let text = diagnostic(&report);
        assert!(text.contains("不上传"), "{}", text);
        assert!(text.contains("chmod u+w"), "{}", text);
        assert!(text.contains("可复用"), "{}", text);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn report_serializes_camel_case_fields() {
        let r = ReadinessItem {
            id: "cli", title: "CLI".into(), level: "fail", summary: "s".into(),
            detail: "d".into(), hint: "h".into(), action: "install-cli", assets: Vec::new(),
        };
        let j = serde_json::to_string(&r).unwrap();
        for key in ["\"id\"", "\"level\"", "\"summary\"", "\"detail\"", "\"hint\"", "\"action\""] {
            assert!(j.contains(key), "{} missing {}: {}", key, key, j);
        }
        assert!(j.contains("install-cli"), "{}", j);
    }
}
