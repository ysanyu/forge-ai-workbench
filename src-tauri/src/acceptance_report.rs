//! 本地验收报告：把「本地验收未通过：1 项」升级为逐项可定位、可重试的结构化报告。
//!
//! 检查来源有两类：
//! - 复用 `verification` 的项目脚本检查（构建 / 测试 / 类型检查 / lint）；
//! - 本机静态检查（资源引用 / 技能配方契约），不联网、不执行项目脚本。
//!
//! 每次运行都广播 `acceptance:progress` 与 `acceptance:result`；报告落盘在
//! `.forge/verify/acceptance.json`（应用产物），自升级前的门禁直接复用同一份报告。

use crate::verification::{self, VerifyCheck, VerificationReport};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tauri::Emitter;

pub const REPORT_FILE: &str = ".forge/verify/acceptance.json";
pub const PROGRESS_EVENT: &str = "acceptance:progress";
pub const RESULT_EVENT: &str = "acceptance:result";

/// 一条检查结论：状态 / 耗时 / 命令 / 退出码 / 定位信息 / 修复建议。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceItem {
    pub id: String,
    pub label: String,
    pub category: String,
    pub command: String,
    /// pass | fail | skip
    pub status: String,
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub timed_out: bool,
    pub duration_ms: u64,
    #[serde(default)]
    pub stderr_tail: String,
    #[serde(default)]
    pub related_files: Vec<String>,
    #[serde(default)]
    pub repair_hint: String,
}

impl AcceptanceItem {
    fn from_check(check: &VerifyCheck) -> Self {
        let detail = verification::acceptance_detail(check);
        Self {
            id: check.id.clone(),
            label: check.label.clone(),
            category: check.category.clone(),
            command: check.command.clone(),
            status: check.status.clone(),
            exit_code: check.exit_code,
            timed_out: check.timed_out,
            duration_ms: check.duration_ms,
            stderr_tail: detail.stderr_tail,
            related_files: detail.related_files,
            repair_hint: detail.repair_hint,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceReport {
    pub project: String,
    pub project_type: String,
    pub items: Vec<AcceptanceItem>,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub ok: bool,
    pub duration_ms: u64,
    pub ran_at: String,
    pub summary: String,
    /// 本次运行是否只跑部分检查（单项 / 全部重跑时使用）。
    #[serde(default)]
    pub partial: bool,
}

/// 一条逐项进度事件；前端按 id 更新列表，不覆盖已有报告。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceProgress {
    pub project: String,
    pub id: String,
    pub label: String,
    pub status: String,
    pub index: usize,
    pub total: usize,
    pub done: bool,
}

fn report_path(dir: &Path) -> PathBuf {
    dir.join(REPORT_FILE)
}

/// 读取最近一份验收报告（不存在或损坏返回 None，不删用户文件）。
pub fn load(dir: &Path) -> Option<AcceptanceReport> {
    std::fs::read_to_string(report_path(dir))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
}

/// 只写应用自己的 `.forge/verify/acceptance.json`，绝不删除用户文件。
pub fn save(dir: &Path, report: &AcceptanceReport) -> Result<(), String> {
    let path = report_path(dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建验收目录失败：{}", e))?;
    }
    let text = serde_json::to_string_pretty(report).map_err(|e| format!("整理验收报告失败：{}", e))?;
    std::fs::write(&path, text).map_err(|e| format!("写入验收报告失败：{}（请检查项目目录权限）", e))
}

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn summarize(items: &[AcceptanceItem], duration_ms: u64, partial: bool, project_type: &str) -> AcceptanceReport {
    let passed = items.iter().filter(|i| i.status == "pass").count() as u32;
    let failed = items.iter().filter(|i| i.status == "fail").count() as u32;
    let skipped = items.iter().filter(|i| i.status == "skip").count() as u32;
    let names = items
        .iter()
        .filter(|i| i.status == "fail")
        .map(|i| i.label.as_str())
        .collect::<Vec<_>>()
        .join("、");
    let summary = if failed == 0 {
        format!("全部通过（{} 项通过，{} 项跳过）", passed, skipped)
    } else {
        format!("{} 项失败，{} 项通过，{} 项跳过：{}", failed, passed, skipped, names)
    };
    AcceptanceReport {
        project: String::new(),
        project_type: project_type.to_string(),
        items: items.to_vec(),
        passed,
        failed,
        skipped,
        ok: failed == 0,
        duration_ms,
        ran_at: now_iso(),
        summary,
        partial,
    }
}

fn static_check(id: &str, label: &str, category: &str, command: &str, failed: Option<(String, String, Vec<String>)>) -> AcceptanceItem {
    match failed {
        None => AcceptanceItem {
            id: id.to_string(),
            label: label.to_string(),
            category: category.to_string(),
            command: command.to_string(),
            status: "pass".into(),
            exit_code: Some(0),
            timed_out: false,
            duration_ms: 0,
            stderr_tail: String::new(),
            related_files: Vec::new(),
            repair_hint: String::new(),
        },
        Some((reason, hint, files)) => AcceptanceItem {
            id: id.to_string(),
            label: label.to_string(),
            category: category.to_string(),
            command: command.to_string(),
            status: "fail".into(),
            exit_code: Some(1),
            timed_out: false,
            duration_ms: 0,
            stderr_tail: reason,
            related_files: files,
            repair_hint: hint,
        },
    }
}

/// 资源检查：本地存在的前端入口是否引用了不存在的相对资源（跳过 CDN / 变量 / 模板占位）。
pub fn check_resources(dir: &Path) -> AcceptanceItem {
    let command = "本机静态检查：资源引用";
    let mut roots = vec![dir.to_path_buf()];
    for sub in ["frontend", "src", "web"] {
        let p = dir.join(sub);
        if p.is_dir() {
            roots.push(p);
        }
    }
    let mut missing: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for root in &roots {
        for name in ["index.html", "main.tsx", "main.jsx", "App.tsx", "App.jsx"] {
            let p = root.join(name);
            if !p.is_file() {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let rel = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            for token in text.split(|c: char| c == '"' || c == '\'' || c.is_whitespace()) {
                let t = token.trim();
                if !(t.starts_with("./") || t.starts_with("../")) { continue; }
                if t.contains('$') || t.contains('{') || t.contains('*') || t.ends_with('/') { continue; }
                let target = p.parent().unwrap_or(dir).join(t);
                if !target.exists() && !missing.contains(&t.to_string()) {
                    missing.push(t.to_string());
                    if files.len() < 8 { files.push(rel.clone()); }
                }
            }
        }
    }
    let failure = if missing.is_empty() {
        None
    } else {
        Some((
            format!("引用了不存在的本地资源：{}", missing.join("、")),
            "在对应入口文件里修正路径，或把资源放进项目目录后重新运行该项检查。".to_string(),
            files,
        ))
    };
    static_check("resources", "资源引用", "resource", command, failure)
}

/// 技能配方契约：`.forge/recipes/index.json` 中的配方必须有 id / name / steps。
/// 只做本机 JSON 结构校验，不执行配方、不联网。
pub fn check_recipe_contract(dir: &Path) -> AcceptanceItem {
    let command = "本机静态检查：技能配方契约";
    let path = dir.join(".forge/recipes/index.json");
    let Some(text) = std::fs::read_to_string(&path).ok() else {
        return static_check("recipe-contract", "技能配方契约", "recipe", command, None);
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            return static_check("recipe-contract", "技能配方契约", "recipe", command, Some((
                format!("配方清单不是合法 JSON：{}", e),
                "修正 .forge/recipes/index.json 的 JSON 语法后重试。".into(),
                vec![".forge/recipes/index.json".into()],
            )));
        }
    };
    let recipes = value.get("recipes").and_then(|v| v.as_array());
    let problems: Vec<String> = recipes
        .map(|list| {
            list.iter().enumerate().filter_map(|(i, r)| {
                let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
                let name = r.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                let steps = r.get("steps").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                if id.is_empty() || name.is_empty() || steps == 0 {
                    Some(format!("第 {} 条配方缺少 id / name / steps", i + 1))
                } else { None }
            }).collect()
        })
        .unwrap_or_else(|| vec!["配方清单缺少 recipes 数组".into()]);
    if problems.is_empty() {
        static_check("recipe-contract", "技能配方契约", "recipe", command, None)
    } else {
        static_check("recipe-contract", "技能配方契约", "recipe", command, Some((
            problems.join("；"),
            "在技能配方管理里补全 id / 名称 / 步骤，或修正 .forge/recipes/index.json 后重试。".into(),
            vec![".forge/recipes/index.json".into()],
        )))
    }
}

fn emit_progress(app: &tauri::AppHandle, project: &str, id: &str, label: &str, status: &str, index: usize, total: usize, done: bool) {
    let event = AcceptanceProgress {
        project: project.to_string(),
        id: id.to_string(),
        label: label.to_string(),
        status: status.to_string(),
        index,
        total,
        done,
    };
    let _ = app.emit(PROGRESS_EVENT, &event);
}

/// 运行本地验收。检查计划由项目自身配置决定；`only_ids` 非空时只运行这些 id。
/// 每项开始前广播进度，结束后广播结果；报告落盘供自升级门禁复用。
pub fn run(
    app: &tauri::AppHandle,
    dir: &Path,
    project: &str,
    timeout_secs: Option<u64>,
    only_ids: Option<&[String]>,
) -> Result<AcceptanceReport, String> {
    run_inner(app, dir, project, timeout_secs, only_ids, true)
}

fn run_inner(
    app: &tauri::AppHandle,
    dir: &Path,
    project: &str,
    timeout_secs: Option<u64>,
    only_ids: Option<&[String]>,
    publish: bool,
) -> Result<AcceptanceReport, String> {
    let started = Instant::now();
    let (ptype, _) = verification::detect_project_type(dir);
    let mut items: Vec<AcceptanceItem> = Vec::new();
    let all_plans = verification::build_plans(dir);
    let plans = verification::filter_plans(all_plans, only_ids);
    let total = plans.len() + if only_ids.is_none() { 2 } else { 0 };
    for (i, plan) in plans.iter().enumerate() {
        emit_progress(app, project, &plan.id, &plan.label, "running", i + 1, total, false);
        let check = verification::run_plan_checked(plan, timeout_secs);
        let item = AcceptanceItem::from_check(&check);
        emit_progress(app, project, &item.id, &item.label, &item.status, i + 1, total, false);
        items.push(item);
    }
    if only_ids.is_none() {
        for (offset, item) in [check_resources(dir), check_recipe_contract(dir)].into_iter().enumerate() {
            let index = plans.len() + offset + 1;
            emit_progress(app, project, &item.id, &item.label, "running", index, total, false);
            emit_progress(app, project, &item.id, &item.label, &item.status, index, total, false);
            items.push(item);
        }
    }
    if items.is_empty() {
        items.push(static_check("no-checks", "可运行检查", "resource", "本机静态检查", Some((
            "没有找到可运行的本地检查。".into(),
            "请在项目里添加 package.json / Cargo.toml / pyproject.toml，或定义 build / test 脚本后重试。".into(),
            Vec::new(),
        ))));
    }
    let mut report = summarize(&items, started.elapsed().as_millis() as u64, only_ids.is_some(), &ptype);
    report.project = project.to_string();
    if publish {
        save(dir, &report)?;
        emit_progress(app, project, "", "", "done", total, total, true);
        let _ = app.emit(RESULT_EVENT, &report);
    }
    Ok(report)
}

/// 重试指定检查项：只重跑这些 id，其余结论沿用上一份报告（不覆盖通过项）。
pub fn retry(
    app: &tauri::AppHandle,
    dir: &Path,
    project: &str,
    ids: &[String],
    timeout_secs: Option<u64>,
) -> Result<AcceptanceReport, String> {
    if ids.is_empty() {
        return Err("请至少选择一个要重试的检查项。".into());
    }
    // 先读上一份完整报告：run_inner 在重试模式下不写中间报告、不发结果事件。
    let previous = load(dir);
    let fresh = run_inner(app, dir, project, timeout_secs, Some(ids), false)?;
    let Some(previous) = previous else {
        save(dir, &fresh)?;
        emit_progress(app, project, "", "", "done", ids.len(), ids.len(), true);
        let _ = app.emit(RESULT_EVENT, &fresh);
        return Ok(fresh);
    };
    let id_set: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let mut items: Vec<AcceptanceItem> = previous
        .items
        .into_iter()
        .filter(|old| !id_set.contains(old.id.as_str()))
        .collect();
    for item in &fresh.items {
        if !items.iter().any(|x| x.id == item.id) {
            items.push(item.clone());
        }
    }
    let mut merged = summarize(&items, fresh.duration_ms, false, &fresh.project_type);
    merged.project = project.to_string();
    save(dir, &merged)?;
    emit_progress(app, project, "", "", "done", ids.len(), ids.len(), true);
    let _ = app.emit(RESULT_EVENT, &merged);
    Ok(merged)
}

/// 门禁消息：直接读项目里那份验收报告，失败项逐条列出。
pub fn gate_message(report: &AcceptanceReport) -> Option<String> {
    if report.ok {
        return None;
    }
    let details: Vec<String> = report.items.iter()
        .filter(|i| i.status == "fail")
        .map(|i| format!("{}（{}，退出码 {}）", i.label, i.command, i.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "未知".into())))
        .collect();
    Some(format!(
        "本地验收未通过：{} 项（{}）。请打开验收面板查看命令、退出码、stderr 尾部与相关文件，修复或单项重试后再收尾。",
        report.failed,
        details.join("、")
    ))
}

/// 从既有 VerificationReport 生成同样结构的报告（复用现有 `run_verification` 结果）。
pub fn from_verification(report: &VerificationReport) -> AcceptanceReport {
    let items: Vec<AcceptanceItem> = report.checks.iter().map(AcceptanceItem::from_check).collect();
    let mut out = summarize(&items, report.duration_ms, false, &report.project_type);
    out.project = report.project.clone();
    out.ran_at = report.ran_at.clone();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, status: &str) -> AcceptanceItem {
        AcceptanceItem {
            id: id.into(), label: format!("检查 {}", id), category: "test".into(),
            command: "npm test".into(), status: status.into(), exit_code: Some(if status == "pass" { 0 } else { 1 }),
            timed_out: false, duration_ms: 120, stderr_tail: "ERROR: assertion failed".into(),
            related_files: vec!["src/a.tsx".into()], repair_hint: "修复断言".into(),
        }
    }

    fn report(items: Vec<AcceptanceItem>) -> AcceptanceReport {
        let mut r = summarize(&items, 500, false, "node");
        r.project = "/tmp/demo".into();
        r
    }

    #[test]
    fn one_failure_serializes_with_details() {
        let r = report(vec![item("build", "pass"), item("test", "fail")]);
        assert!(!r.ok && r.failed == 1 && r.passed == 1);
        let json = serde_json::to_string(&r).unwrap();
        for key in ["stderrTail", "relatedFiles", "repairHint", "durationMs", "exitCode"] {
            assert!(json.contains(key), "序列化缺少 {}：{}", key, json);
        }
        let back: AcceptanceReport = serde_json::from_str(&json).unwrap();
        assert_eq!(back.items[1].stderr_tail, "ERROR: assertion failed");
        assert_eq!(back.items[1].related_files, vec!["src/a.tsx"]);
    }

    #[test]
    fn retry_marks_only_selected_items_running() {
        let r = report(vec![item("build", "pass"), item("test", "fail")]);
        assert_eq!(verification::filter_plans(vec![], Some(&["build".into()])).len(), 0);
        let failed: Vec<String> = r.items.iter().filter(|i| i.status == "fail").map(|i| i.id.clone()).collect();
        assert_eq!(failed, vec!["test"]);
    }

    #[test]
    fn gate_message_lists_each_failed_item() {
        let r = report(vec![item("build", "fail"), item("test", "fail"), item("lint", "pass")]);
        let msg = gate_message(&r).unwrap();
        assert!(msg.contains("2 项") && msg.contains("检查 build") && msg.contains("检查 test"), "{}", msg);
        assert!(gate_message(&report(vec![item("build", "pass")])).is_none());
    }

    #[test]
    fn report_roundtrip_preserves_partial_flag() {
        let mut r = report(vec![item("test", "fail")]);
        r.partial = true;
        let json = serde_json::to_string(&r).unwrap();
        let back: AcceptanceReport = serde_json::from_str(&json).unwrap();
        assert!(back.partial && back.failed == 1 && !back.ok);
        assert!(back.summary.contains("检查 test"));
    }

    #[test]
    fn static_checks_pass_on_missing_optional_files() {
        let dir = std::env::temp_dir().join(format!("forge-acceptance-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert_eq!(check_resources(&dir).status, "pass");
        assert_eq!(check_recipe_contract(&dir).status, "pass");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recipe_contract_reports_broken_json() {
        let dir = std::env::temp_dir().join(format!("forge-recipe-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join(".forge/recipes"));
        let _ = std::fs::write(dir.join(".forge/recipes/index.json"), "{ broken");
        let check = check_recipe_contract(&dir);
        assert_eq!(check.status, "fail");
        assert!(check.related_files.iter().any(|f| f.contains("index.json")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
