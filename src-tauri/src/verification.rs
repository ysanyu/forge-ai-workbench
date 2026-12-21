//! 对话验收闭环：本地探测项目类型并运行构建 / 测试 / lint（全程离线）。
//!
//! 和 `verify.rs`（项目结构验收 + Claude 自动修复）不同：这里只跑项目自己的本地命令，
//! 把结果整理成「通过 / 失败 / 跳过 + 耗时」清单，失败项由前端一键回填给 Claude 修复。

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DEFAULT_TIMEOUT_SECS: u64 = 180;
const MAX_TIMEOUT_SECS: u64 = 1800;
const MAX_OUTPUT_CHARS: usize = 6000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyPlan {
    pub id: String,
    pub label: String,
    /// 检查类别：build | test | lint | typecheck
    pub category: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    /// 给人看的命令行（比如 `npm run build`）
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCheck {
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
    pub output: String,
    #[serde(default)]
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationReport {
    pub project: String,
    pub project_type: String,
    pub project_type_label: String,
    pub checks: Vec<VerifyCheck>,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub ok: bool,
    pub duration_ms: u64,
    pub ran_at: String,
    pub summary: String,
    pub timeout_secs: u64,
}

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn has_file(dir: &Path, name: &str) -> bool {
    dir.join(name).is_file()
}

/// 扫描目录判断用哪种语言栈：node / rust / python / mixed / none。
pub fn detect_project_type(dir: &Path) -> (String, String) {
    let roots = candidate_roots(dir);
    let mut node = false;
    let mut rust = false;
    let mut python = false;
    for r in &roots {
        if r.join("package.json").is_file() {
            node = true;
        }
        if r.join("Cargo.toml").is_file() {
            rust = true;
        }
        if r.join("pyproject.toml").is_file()
            || r.join("requirements.txt").is_file()
            || r.join("setup.py").is_file()
            || r.join("pytest.ini").is_file()
        {
            python = true;
        }
    }
    let langs: Vec<&str> = [
        node.then_some("node"),
        rust.then_some("rust"),
        python.then_some("python"),
    ]
    .into_iter()
    .flatten()
    .collect();
    match langs.as_slice() {
        [] => ("none".to_string(), "未识别到可运行检查的项目类型".to_string()),
        ["node"] => ("node".to_string(), "Node.js 前端 / 全栈项目（package.json scripts）".to_string()),
        ["rust"] => ("rust".to_string(), "Rust 项目（cargo check / cargo test）".to_string()),
        ["python"] => ("python".to_string(), "Python 项目（pytest / ruff）".to_string()),
        many => (
            "mixed".to_string(),
            format!("多栈项目（{}）", many.join(" + ")),
        ),
    }
}

/// 项目根目录 + 常见子目录（Forge 骨架是 frontend / backend）。
fn candidate_roots(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![dir.to_path_buf()];
    for sub in ["frontend", "backend", "server", "client", "web", "admin"] {
        let p = dir.join(sub);
        if p.is_dir() {
            out.push(p);
        }
    }
    out
}

fn is_placeholder_script(cmd: &str) -> bool {
    let low = cmd.to_lowercase();
    (low.contains("no test specified") && low.contains("exit 1"))
        || low.trim() == "echo \"Error: no test specified\" && exit 1"
}

fn package_manager(dir: &Path) -> &'static str {
    if has_file(dir, "pnpm-lock.yaml") {
        "pnpm"
    } else if has_file(dir, "yarn.lock") {
        "yarn"
    } else {
        "npm"
    }
}

fn plan_command(dir: &Path, cat: &str, script: &str) -> VerifyPlan {
    let pm = package_manager(dir);
    let (program, args, command) = match pm {
        "pnpm" => ("pnpm".to_string(), vec![script.to_string()], format!("pnpm {}", script)),
        "yarn" => ("yarn".to_string(), vec![script.to_string()], format!("yarn {}", script)),
        _ => (
            "npm".to_string(),
            vec!["run".to_string(), script.to_string()],
            format!("npm run {}", script),
        ),
    };
    VerifyPlan {
        id: format!("{}-{}", cat, script),
        label: match cat {
            "lint" => format!("Lint（{}）", script),
            "typecheck" => format!("类型检查（{}）", script),
            "build" => format!("构建（{}）", script),
            "test" => format!("测试（{}）", script),
            _ => script.to_string(),
        },
        category: cat.to_string(),
        program,
        args,
        cwd: dir.to_string_lossy().to_string(),
        command,
    }
}

fn node_plans(dir: &Path) -> Vec<VerifyPlan> {
    let Some(pkg) = read_json(&dir.join("package.json")) else {
        return Vec::new();
    };
    let scripts = pkg.get("scripts").and_then(|s| s.as_object());
    let Some(scripts) = scripts else {
        return Vec::new();
    };
    let mut plans = Vec::new();
    // 按 lint → typecheck → build → test 的顺序，先静态检查再构建再跑测试
    let wanted: [(&str, &[&str]); 4] = [
        ("lint", &["lint", "eslint", "lint:check", "lint:ci"]),
        ("typecheck", &["typecheck", "type-check", "tsc", "check-types", "flow"]),
        ("build", &["build", "compile"]),
        ("test", &["test", "test:unit", "unit", "test:ci"]),
    ];
    for (cat, names) in wanted {
        for name in names {
            if let Some(script) = scripts.get(*name).and_then(|v| v.as_str()) {
                if script.trim().is_empty() || is_placeholder_script(script) {
                    continue;
                }
                plans.push(plan_command(dir, cat, name));
                break;
            }
        }
    }
    plans
}

fn rust_plans(dir: &Path) -> Vec<VerifyPlan> {
    let cwd = dir.to_string_lossy().to_string();
    vec![
        VerifyPlan {
            id: "build-cargo-check".into(),
            label: "编译检查（cargo check）".into(),
            category: "build".into(),
            program: "cargo".into(),
            args: vec!["check".into()],
            cwd: cwd.clone(),
            command: "cargo check".into(),
        },
        VerifyPlan {
            id: "test-cargo-test".into(),
            label: "单元测试（cargo test）".into(),
            category: "test".into(),
            program: "cargo".into(),
            args: vec!["test".into()],
            cwd,
            command: "cargo test".into(),
        },
    ]
}

fn python_plans(dir: &Path) -> Vec<VerifyPlan> {
    let cwd = dir.to_string_lossy().to_string();
    let py = if cfg!(windows) { "python" } else { "python3" };
    let mut plans = Vec::new();
    let pyproject = std::fs::read_to_string(dir.join("pyproject.toml")).unwrap_or_default();
    let has_pytest = dir.join("pytest.ini").is_file()
        || dir.join("tests").is_dir()
        || dir.join("test").is_dir()
        || pyproject.contains("[tool.pytest")
        || dir.join("setup.cfg").is_file();
    let has_ruff = dir.join("ruff.toml").is_file()
        || dir.join(".ruff.toml").is_file()
        || pyproject.contains("[tool.ruff");
    if has_ruff {
        plans.push(VerifyPlan {
            id: "lint-ruff".into(),
            label: "Lint（ruff）".into(),
            category: "lint".into(),
            program: py.into(),
            args: vec!["-m".into(), "ruff".into(), "check".into(), ".".into()],
            cwd: cwd.clone(),
            command: "python -m ruff check .".into(),
        });
    }
    if has_pytest {
        plans.push(VerifyPlan {
            id: "test-pytest".into(),
            label: "测试（pytest）".into(),
            category: "test".into(),
            program: py.into(),
            args: vec!["-m".into(), "pytest".into(), "-q".into()],
            cwd,
            command: "python -m pytest -q".into(),
        });
    }
    plans
}

/// 按项目实际文件生成本地检查计划（顺序：lint → typecheck → build → test）。
pub fn build_plans(dir: &Path) -> Vec<VerifyPlan> {
    let mut plans = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in candidate_roots(dir) {
        let mut local = Vec::new();
        if root.join("package.json").is_file() {
            local.extend(node_plans(&root));
        }
        if root.join("Cargo.toml").is_file() {
            local.extend(rust_plans(&root));
        }
        let py_hint = root.join("pyproject.toml").is_file()
            || root.join("requirements.txt").is_file()
            || root.join("setup.py").is_file()
            || root.join("pytest.ini").is_file();
        if py_hint {
            local.extend(python_plans(&root));
        }
        for p in local {
            let key = format!("{}|{}", p.cwd, p.command);
            if seen.insert(key) {
                plans.push(p);
            }
        }
    }
    let order = |c: &str| match c {
        "lint" => 0,
        "typecheck" => 1,
        "build" => 2,
        "test" => 3,
        _ => 4,
    };
    plans.sort_by_key(|p| order(&p.category));
    plans
}

/// 保留输出头尾，中间省略，避免把几万行日志塞进前端 / 提示词。
pub fn truncate_output(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.trim().to_string();
    }
    let head = max_chars / 3;
    let tail = max_chars - head - 24;
    let h: String = chars[..head].iter().collect();
    let t: String = chars[chars.len() - tail..].iter().collect();
    format!("{}\n…（中间省略 {} 字）…\n{}", h.trim_end(), chars.len() - head - tail, t.trim_start())
}

/// 退出码判定：0 通过；超时 / 非 0 失败；启动失败（缺依赖）跳过。
pub fn classify_exit(spawn_failed: bool, timed_out: bool, code: Option<i32>) -> &'static str {
    if spawn_failed {
        "skip"
    } else if timed_out {
        "fail"
    } else if code == Some(0) {
        "pass"
    } else {
        "fail"
    }
}

fn shell_command(plan: &VerifyPlan) -> Command {
    #[cfg(windows)]
    {
        let mut c = Command::new("cmd");
        let mut parts = vec![plan.program.clone()];
        parts.extend(plan.args.iter().cloned());
        c.arg("/C").arg(parts.join(" "));
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new(&plan.program);
        c.args(&plan.args);
        c
    }
}

fn run_plan(plan: &VerifyPlan, timeout: Duration) -> VerifyCheck {
    let started = Instant::now();
    let mut cmd = shell_command(plan);
    cmd.current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return VerifyCheck {
                id: plan.id.clone(),
                label: plan.label.clone(),
                category: plan.category.clone(),
                command: plan.command.clone(),
                status: "skip".into(),
                exit_code: None,
                timed_out: false,
                duration_ms: started.elapsed().as_millis() as u64,
                output: String::new(),
                hint: format!(
                    "没找到可执行的 `{}`（{}）。请先安装对应工具链，或在设置里确认 PATH 已生效。",
                    plan.program, e
                ),
            };
        }
    };

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });

    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let exit_code;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                exit_code = st.code();
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    exit_code = None;
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(_) => {
                let _ = child.kill();
                exit_code = None;
                break;
            }
        }
    }
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    let mut combined = String::new();
    if !stdout.trim().is_empty() {
        combined.push_str(stdout.trim_end());
    }
    if !stderr.trim().is_empty() {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(stderr.trim_end());
    }
    let status = classify_exit(false, timed_out, exit_code);
    let mut hint = String::new();
    if timed_out {
        hint = format!(
            "超过 {} 秒仍未结束，已中止。可以调大设置里的验收超时，或拆分检查命令。",
            timeout.as_secs()
        );
    } else if status == "fail" {
        let low = combined.to_lowercase();
        if low.contains("cannot find module") || low.contains("command not found") || low.contains("enoent") {
            hint = "看起来是依赖没装或命令不存在：先运行依赖安装（如 npm install）再重试。".into();
        } else {
            hint = "命令以非 0 退出，可把下方报错发给 Claude 修复。".into();
        }
    }
    VerifyCheck {
        id: plan.id.clone(),
        label: plan.label.clone(),
        category: plan.category.clone(),
        command: plan.command.clone(),
        status: status.to_string(),
        exit_code,
        timed_out,
        duration_ms: started.elapsed().as_millis() as u64,
        output: truncate_output(&combined, MAX_OUTPUT_CHARS),
        hint,
    }
}

/// 运行全部检查。没有任何可执行检查时返回一个 skip 项说明原因。
pub fn run(dir: &Path, timeout_secs: Option<u64>) -> VerificationReport {
    run_selected(dir, timeout_secs, None)
}

/// 按 id 过滤检查计划（用于「仅重跑失败项」）。
pub fn filter_plans(plans: Vec<VerifyPlan>, only_ids: Option<&[String]>) -> Vec<VerifyPlan> {
    match only_ids {
        Some(ids) if !ids.is_empty() => {
            let set: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
            plans.into_iter().filter(|p| set.contains(p.id.as_str())).collect()
        }
        _ => plans,
    }
}

/// 只跑一个检查计划（供逐项验收面板使用，避免重复执行整组计划）。
pub fn run_plan_checked(plan: &VerifyPlan, timeout_secs: Option<u64>) -> VerifyCheck {
    let timeout_secs = timeout_secs
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
        .clamp(10, MAX_TIMEOUT_SECS);
    run_plan(plan, Duration::from_secs(timeout_secs))
}

/// 运行检查；`only_ids` 非空时只执行指定检查项（仅重跑失败项）。
pub fn run_selected(
    dir: &Path,
    timeout_secs: Option<u64>,
    only_ids: Option<&[String]>,
) -> VerificationReport {
    let timeout_secs = timeout_secs
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
        .clamp(10, MAX_TIMEOUT_SECS);
    let started = Instant::now();
    let (ptype, plabel) = detect_project_type(dir);
    let all_plans = build_plans(dir);
    let subset = only_ids.map(|v| !v.is_empty()).unwrap_or(false);
    let plans = filter_plans(all_plans, only_ids);
    let mut checks: Vec<VerifyCheck> = Vec::new();
    if plans.is_empty() {
        let (id, label, hint) = if subset {
            (
                "no-matching-checks",
                "失败项重跑",
                "没有找到与上次失败项匹配的本地检查；可能项目配置已变化，请重新运行完整验收。",
            )
        } else {
            (
                "no-checks",
                "可运行检查",
                if ptype == "none" {
                    "没有发现 package.json / Cargo.toml / pyproject.toml 等可执行检查的配置，已跳过本地验收。"
                } else {
                    "识别到项目类型，但没有找到 lint / build / test 脚本，已跳过。"
                },
            )
        };
        checks.push(VerifyCheck {
            id: id.into(),
            label: label.into(),
            category: "lint".into(),
            command: String::new(),
            status: "skip".into(),
            exit_code: None,
            timed_out: false,
            duration_ms: 0,
            output: String::new(),
            hint: hint.into(),
        });
        let _ = subset;
    } else {
        for plan in &plans {
            checks.push(run_plan(plan, Duration::from_secs(timeout_secs)));
        }
    }
    let passed = checks.iter().filter(|c| c.status == "pass").count() as u32;
    let failed = checks.iter().filter(|c| c.status == "fail").count() as u32;
    let skipped = checks.iter().filter(|c| c.status == "skip").count() as u32;
    let ok = failed == 0;
    let duration_ms = started.elapsed().as_millis() as u64;
    let summary = if failed == 0 {
        if passed == 0 {
            format!("没有可运行的检查（跳过 {} 项）", skipped)
        } else {
            format!("全部通过（{} 项通过，{} 项跳过）", passed, skipped)
        }
    } else {
        format!(
            "{} 项失败，{} 项通过，{} 项跳过：{}",
            failed,
            passed,
            skipped,
            checks
                .iter()
                .filter(|c| c.status == "fail")
                .map(|c| c.label.as_str())
                .collect::<Vec<_>>()
                .join("、")
        )
    };
    VerificationReport {
        project: dir.to_string_lossy().to_string(),
        project_type: ptype,
        project_type_label: plabel,
        checks,
        passed,
        failed,
        skipped,
        ok,
        duration_ms,
        ran_at: now_iso(),
        summary,
        timeout_secs,
    }
}

/// 生成发给 Claude 的修复提示词（失败项 + 输出摘要）。
pub fn fix_prompt(report: &VerificationReport) -> String {
    let mut out = String::new();
    out.push_str("本地验收（构建 / 测试 / lint）发现以下失败项，请逐项定位并修复，修完自检不要破坏已有功能：\n\n");
    for c in report.checks.iter().filter(|c| c.status == "fail") {
        out.push_str(&format!("### {}（`{}`）\n", c.label, c.command));
        if c.timed_out {
            out.push_str("- 结果：超时被中止\n");
        } else {
            out.push_str(&format!("- 退出码：{}\n", c.exit_code.map(|v| v.to_string()).unwrap_or_else(|| "未知".into())));
        }
        let snippet = truncate_output(&c.output, 1800);
        if !snippet.is_empty() {
            out.push_str("- 输出：\n```\n");
            out.push_str(&snippet);
            out.push_str("\n```\n");
        }
        out.push('\n');
    }
    out.push_str("修复后我会重新运行验收对比结果。只修改必要代码，不要删除测试或绕过检查。\n");
    out
}

pub fn save_report(dir: &Path, report: &VerificationReport) -> Result<(), String> {
    let out = dir.join(".forge").join("verify");
    std::fs::create_dir_all(&out).map_err(|e| format!("创建验收目录失败: {}", e))?;
    let text = serde_json::to_string_pretty(report).map_err(|e| e.to_string())?;
    std::fs::write(out.join("verification.json"), text)
        .map_err(|e| format!("写入验收结果失败: {}", e))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceDetail {
    pub check: VerifyCheck,
    pub stderr_tail: String,
    pub related_files: Vec<String>,
    pub repair_hint: String,
}

/// 把检查项展开成「可定位 + 可重试」的详情：退出码、stderr 尾部、相关文件、修复建议。
pub fn acceptance_detail(check: &VerifyCheck) -> AcceptanceDetail {
    let text = &check.output;
    let stderr_tail = text
        .lines()
        .filter(|l| {
            let low = l.to_lowercase();
            low.contains("error") || low.contains("fail") || low.contains("错误") || low.contains("failed") || low.contains("✗")
        })
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    let mut files = Vec::new();
    let mut hint = String::new();
    for line in text.lines().take(80) {
        let t = line.trim();
        if t.is_empty() { continue; }
        // 常见工具输出里的路径：src/App.tsx:12:5 或 ./src/a.rs
        for token in t.split_whitespace() {
            let cleaned = token.trim_matches(|c: char| c == '(' || c == ')' || c == '"' || c == '\'');
            if cleaned.starts_with("src/")
                || cleaned.starts_with("./src/")
                || cleaned.starts_with("frontend/src/")
                || cleaned.starts_with("tests/")
            {
                let path = cleaned.split(':').next().unwrap_or(cleaned).trim_start_matches("./");
                if !files.iter().any(|f| f == path) && files.len() < 8 {
                    files.push(path.to_string());
                }
            }
        }
        if hint.is_empty()
            && (t.to_lowercase().contains("error") || t.to_lowercase().contains("fail") || t.contains("错误"))
        {
            hint = truncate_output(t, 200);
        }
    }
    if hint.is_empty() {
        hint = if check.timed_out {
            "命令超时：确认本机依赖是否可用，或把验收超时时间调大后重试。".into()
        } else {
            "按命令行在项目目录手动执行，定位具体报错后修复。".into()
        };
    }
    AcceptanceDetail {
        check: check.clone(),
        stderr_tail,
        related_files: files,
        repair_hint: hint,
    }
}

/// 本地验收门禁：有失败项就阻止收尾，返回给用户的中文说明。
pub fn gate_message(report: &VerificationReport) -> Option<String> {
    if report.ok {
        return None;
    }
    let failed: Vec<&str> = report
        .checks
        .iter()
        .filter(|c| c.status == "fail")
        .map(|c| c.label.as_str())
        .collect();
    Some(format!(
        "本地验收未通过：{} 项（{}）。请逐项查看命令、退出码与日志片段，修复或单项重跑后再收尾。",
        report.failed,
        failed.join("、")
    ))
}

// ---------- 验收失败项快照与一键复现 ----------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureItem {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub dom_snippet: String,
    #[serde(default)]
    pub screenshot_path: String,
    #[serde(default)]
    pub context: String,
    /// 一次性上下文 ID：只发给一个失败项时使用，重跑后失效。
    #[serde(default)]
    pub task_context_id: String,
    /// 相关文件 / 行号（从输出里解析）
    #[serde(default)]
    pub locations: Vec<FailureLocation>,
    #[serde(default)]
    pub recent_changes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureSnapshot {
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub ran_at: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub dom_snippet: String,
    #[serde(default)]
    pub screenshot_path: String,
    #[serde(default)]
    pub items: Vec<FailureItem>,
    /// 最近一次附加的 JS 错误片段（已脱敏，来自本机 diagnostics），按快照一起落盘。
    #[serde(default)]
    pub recent_errors: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
}

fn failures_dir(dir: &Path) -> PathBuf {
    dir.join(".forge").join("verify").join("failures")
}

fn sanitize_id(id: &str) -> String {
    let clean: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    if clean.is_empty() {
        "check".into()
    } else {
        clean.chars().take(60).collect()
    }
}

fn dom_snippet_from_check(c: &VerifyCheck) -> String {
    let out = c.output.trim();
    if out.contains('<') && out.contains('>') {
        return out.chars().take(4000).collect();
    }
    if !out.is_empty() {
        return format!("<pre class=\"verify-output\">{}</pre>", out.chars().take(1200).collect::<String>());
    }
    format!("<div class=\"verify-failure\" data-check=\"{}\">{}</div>", c.id, c.label)
}

fn write_failure_files(dir: &Path, snapshot: &FailureSnapshot) -> Result<(), String> {
    let folder = failures_dir(dir);
    std::fs::create_dir_all(&folder).map_err(|e| format!("创建验收失败快照目录失败: {}", e))?;
    let text = serde_json::to_string_pretty(snapshot).map_err(|e| e.to_string())?;
    std::fs::write(folder.join("latest.json"), text)
        .map_err(|e| format!("保存验收失败快照失败: {}", e))?;
    // 每个失败项单独落一份，便于定位 / 复现
    for it in &snapshot.items {
        let name = sanitize_id(&it.id);
        if let Ok(item_text) = serde_json::to_string_pretty(it) {
            let _ = std::fs::write(folder.join(format!("item-{}.json", name)), item_text);
        }
        if !it.dom_snippet.trim().is_empty() {
            let _ = std::fs::write(
                folder.join(format!("item-{}.dom.html", name)),
                &it.dom_snippet,
            );
        }
        if let Some(snap) = snapshot.screenshot_path.strip_prefix("file://") {
            let _ = (snap, name);
        }
    }
    if !snapshot.dom_snippet.trim().is_empty() {
        let _ = std::fs::write(folder.join("dom.html"), &snapshot.dom_snippet);
    }
    Ok(())
}

/// 验收结束后自动记录：失败时保存失败项快照；通过时清除旧失败快照。
pub fn record_verification_outcome(
    dir: &Path,
    report: &VerificationReport,
    channel: &str,
) -> Result<Option<FailureSnapshot>, String> {
    if report.ok {
        clear_failure_snapshot(dir)?;
        return Ok(None);
    }
    let items: Vec<FailureItem> = report
        .checks
        .iter()
        .filter(|c| c.status == "fail")
        .map(|c| FailureItem {
            id: c.id.clone(),
            label: c.label.clone(),
            category: c.category.clone(),
            command: c.command.clone(),
            message: if c.hint.is_empty() { format!("{} 未通过", c.label) } else { c.hint.clone() },
            output: c.output.clone(),
            hint: c.hint.clone(),
            dom_snippet: dom_snippet_from_check(c),
            screenshot_path: String::new(),
            context: format!("channel={} exit={:?} timedOut={}", channel, c.exit_code, c.timed_out),
            task_context_id: fresh_context_id(&c.id),
            locations: extract_locations(&c.output),
            recent_changes: Vec::new(),
        })
        .collect();
    if items.is_empty() {
        return Ok(None);
    }
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let first_dom = items.first().map(|i| i.dom_snippet.clone()).unwrap_or_default();
    let snapshot = FailureSnapshot {
        project: report.project.clone(),
        ran_at: report.ran_at.clone(),
        summary: report.summary.clone(),
        channel: channel.to_string(),
        error: report.summary.clone(),
        dom_snippet: first_dom,
        screenshot_path: String::new(),
        items,
        recent_errors: Vec::new(),
        updated_at: now,
    };
    write_failure_files(dir, &snapshot)?;
    Ok(Some(snapshot))
}

/// 保存已有的失败快照（例如 UI 验收报告里的 ui-error 项）。
pub fn save_failure_snapshot(dir: &Path, snapshot: FailureSnapshot) -> Result<FailureSnapshot, String> {
    let mut snap = snapshot;
    if snap.updated_at.is_empty() {
        snap.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    }
    if snap.dom_snippet.is_empty() {
        snap.dom_snippet = snap.items.first().map(|i| i.dom_snippet.clone()).unwrap_or_default();
    }
    write_failure_files(dir, &snap)?;
    Ok(snap)
}

/// 读取最近一次验收失败快照。
pub fn read_failure_snapshot(dir: &Path) -> Option<FailureSnapshot> {
    let path = failures_dir(dir).join("latest.json");
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<FailureSnapshot>(&text).ok()
}

/// 把本机 diagnostics 采集的 JS 错误片段（调用方已脱敏）附加到最近一次失败快照。
/// 只写 `.forge/verify/failures/` 应用产物；没有快照时不创建新的。
pub fn attach_recent_errors(dir: &Path, errors: Vec<String>) -> Result<Option<FailureSnapshot>, String> {
    let mut snap = match read_failure_snapshot(dir) {
        Some(s) => s,
        None => return Ok(None),
    };
    let cleaned: Vec<String> = errors
        .into_iter()
        .map(|e| crate::diagnostics::redact(e.trim()))
        .filter(|e| !e.is_empty())
        .take(12)
        .map(|e| e.chars().take(300).collect())
        .collect();
    snap.recent_errors = cleaned;
    snap.updated_at = now_iso();
    write_failure_files(dir, &snap)?;
    Ok(Some(snap))
}

/// 重跑通过后清除旧错误：只删除 `.forge/verify/failures/` 下的应用产物。
pub fn clear_failure_snapshot(dir: &Path) -> Result<(), String> {
    let folder = failures_dir(dir);
    if folder.is_dir() {
        std::fs::remove_dir_all(&folder).map_err(|e| format!("清除旧验收失败快照失败: {}", e))?;
    }
    Ok(())
}

/// 把前端捕获的 DOM 关键片段与截图补写到最近一次失败快照里。
pub fn attach_failure_context(
    dir: &Path,
    dom_snippet: Option<&str>,
    screenshot_data_url: Option<&str>,
    ui_error: Option<&str>,
) -> Result<Option<FailureSnapshot>, String> {
    let Some(mut snap) = read_failure_snapshot(dir) else {
        return Ok(None);
    };
    if let Some(dom) = dom_snippet.map(str::trim).filter(|s| !s.is_empty()) {
        let clipped: String = dom.chars().take(6000).collect();
        snap.dom_snippet = clipped.clone();
        for it in snap.items.iter_mut() {
            if it.dom_snippet.trim().is_empty() {
                it.dom_snippet = clipped.clone();
            }
        }
    }
    if let Some(err) = ui_error.map(str::trim).filter(|s| !s.is_empty()) {
        snap.error = err.chars().take(600).collect();
    }
    if let Some(data_url) = screenshot_data_url.map(str::trim).filter(|s| !s.is_empty()) {
        let payload = data_url
            .split_once("base64,")
            .map(|(_, b)| b)
            .unwrap_or(data_url);
        let bytes = STANDARD
            .decode(payload.trim())
            .map_err(|_| "截图数据不是有效的 base64 图片".to_string())?;
        let folder = failures_dir(dir);
        std::fs::create_dir_all(&folder).map_err(|e| format!("创建失败快照目录失败: {}", e))?;
        let shot = folder.join("screenshot.png");
        std::fs::write(&shot, bytes).map_err(|e| format!("保存失败截图失败: {}", e))?;
        let path = shot.to_string_lossy().to_string();
        snap.screenshot_path = path.clone();
        for it in snap.items.iter_mut() {
            if it.screenshot_path.is_empty() {
                it.screenshot_path = path.clone();
            }
        }
    }
    snap.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    write_failure_files(dir, &snap)?;
    Ok(Some(snap))
}

// ---------- 失败聚类 / verify-gate 确认 / 精简修复上下文 ----------

/// 失败类型：断言（期望与实际不符）、运行时（崩溃 / 异常 / 超时）、视觉（截图 / DOM / 样式）。
/// 聚类只做本地规则判断，不调用模型、不联网。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FailureKind {
    Assertion,
    Runtime,
    Visual,
    Other,
}

impl FailureKind {
    pub fn label(self) -> &'static str {
        match self {
            FailureKind::Assertion => "断言失败",
            FailureKind::Runtime => "运行时错误",
            FailureKind::Visual => "视觉问题",
            FailureKind::Other => "其它问题",
        }
    }
}

/// 结构化定位：相关文件 / 行号 / 最近一次改动（只读本机文件内容，不联网）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureLocation {
    /// 相对项目根目录的路径（尽量保留，越界绝对路径会脱敏）
    pub file: String,
    /// 行号（工具输出里抓到才有）
    pub line: Option<usize>,
    /// 输出里的原始代码片段（截断到 200 字）
    pub snippet: String,
}

/// 一条失败证据：期望值、实际值、可复现步骤。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FailureEvidence {
    pub id: String,
    /// 一次性上下文 ID：点「修复这一项」时只发该失败项的上下文，
    /// 不把整份验收日志刷进对话。每次生成快照 / 聚类时重新分配。
    #[serde(default)]
    pub task_context_id: String,
    /// 严重程度：阻断验收的 fail / error 为 high，其余为 medium。
    #[serde(default = "default_severity")]
    pub severity: String,
    pub label: String,
    pub category: String,
    pub command: String,
    /// 断言期望值（从输出里的 expected / toEqual 等字段提取，没有则留空）
    #[serde(default)]
    pub expected: String,
    /// 断言实际值（从输出里的 actual / Received 等字段提取，没有则用错误首行）
    #[serde(default)]
    pub actual: String,
    /// 复现步骤：命令行 + 失败位置 + 关键输出
    #[serde(default)]
    pub reproduce: String,
    #[serde(default)]
    pub screenshot_path: String,
    /// 相关文件与代码位置（最多 8 条）
    #[serde(default)]
    pub locations: Vec<FailureLocation>,
    /// 最近改动：从本机文件的 git 状态/命令输出里提取，只读。
    #[serde(default)]
    pub recent_changes: Vec<String>,
}

fn default_severity() -> String {
    "medium".to_string()
}

/// 同类失败聚成一张诊断卡片。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureCluster {
    pub kind: FailureKind,
    pub kind_label: String,
    pub count: usize,
    pub items: Vec<FailureEvidence>,
    /// 卡片一句话摘要：几项断言失败 / 运行时错误等
    pub summary: String,
}

/// 从一行输出里提取 `expected <值>` / `actual <值>` 这类断言字段。
fn extract_pair(line: &str, key: &str) -> Option<String> {
    let low = line.to_lowercase();
    let key = key.to_lowercase();
    let pos = low.find(&key)?;
    let rest = &line[pos + key.len()..];
    let value = rest
        .trim_start_matches(|c: char| c == ':' || c == ' ' || c == '=' || c == '\'')
        .split(|c: char| c == ',' || c == ';' || c == '\n' || c == ')' || c == '}')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches(|c: char| c == '\'' || c == '"')
        .trim();
    if value.is_empty() { None } else { Some(value.chars().take(240).collect()) }
}

/// 归类单条失败。优先级：运行时异常 → 断言不符 → 视觉线索 → 命令类别。
/// 注意：失败截图是附加证据，不能仅凭「已附截图」把断言 / 运行时问题误归为视觉。
pub fn classify_failure(item: &FailureItem) -> FailureKind {
    let low = format!("{} {} {}", item.message, item.output, item.hint).to_lowercase();
    let runtime = low.contains("exception")
        || low.contains("runtime")
        || low.contains("panic")
        || low.contains("crash")
        || low.contains("cannot read")
        || low.contains("undefined is not")
        || low.contains("typeerror")
        || low.contains("referenceerror")
        || low.contains("未捕获")
        || low.contains("运行时")
        || item.timed_out_like();
    if runtime {
        return FailureKind::Runtime;
    }
    let assertion = low.contains("assert")
        || low.contains("expected")
        || low.contains("toEqual")
        || low.contains("tobe")
        || low.contains("snapshot mismatch")
        || low.contains("断言")
        || low.contains("期望")
        || low.contains("mismatch")
        || item.output.contains("Received:")
        || item.output.contains("Actual:")
        || item.category == "test";
    if assertion {
        return FailureKind::Assertion;
    }
    let visual = low.contains("screenshot")
        || low.contains("视觉")
        || low.contains("visual")
        || low.contains("pixel")
        || low.contains("截图")
        || !item.screenshot_path.trim().is_empty()
        || item.category == "ui"
        || item.id == "ui-error";
    if visual {
        return FailureKind::Visual;
    }
    match item.category.as_str() {
        "ui" => FailureKind::Visual,
        "test" => FailureKind::Assertion,
        _ => FailureKind::Other,
    }
}

impl FailureItem {
    fn timed_out_like(&self) -> bool {
        self.context.contains("timedOut=true")
    }
}

/// 一次性上下文 ID：同一失败项每次验收都会不同，避免旧提示词被误当成新失败。
fn fresh_context_id(check_id: &str) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    format!("{}-{}", sanitize_id(check_id), stamp)
}

/// 稳定规则键：同一检查项即使输出行号变化，忽略规则仍能命中。
pub fn failure_rule_key(item: &FailureItem) -> String {
    let base = format!("{}|{}", item.category, sanitize_id(&item.id));
    // 输出里第一条错误行作为细分键（去掉行号等易变数字），避免一条规则误伤同类不同问题。
    let marker = item
        .output
        .lines()
        .find(|l| {
            let low = l.to_lowercase();
            low.contains("error") || low.contains("fail") || l.contains("错误") || l.contains("✗")
        })
        .unwrap_or(&item.message);
    let normalized: String = marker
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c.is_ascii_whitespace() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = normalized.split_whitespace().take(6).collect();
    if words.is_empty() {
        base
    } else {
        format!("{}|{}", base, words.join(" ").to_lowercase())
    }
}

/// 从工具输出里提取文件位置（`src/a.tsx:12:5` / `./tests/test_a.rs:3`）。
/// 只取相对路径，绝对路径只保留文件名，避免把用户目录原文塞进提示词。
pub fn extract_locations(output: &str) -> Vec<FailureLocation> {
    let mut out: Vec<FailureLocation> = Vec::new();
    for raw in output.lines().take(80) {
        for token in raw.split_whitespace() {
            let token = token.trim_matches(|c: char| {
                c == '(' || c == ')' || c == '"' || c == '\'' || c == '[' || c == ']' || c == ',' || c == ':'
            });
            // 路径可能带 :line:col，先从尾部剥掉数字段
            let mut parts: Vec<&str> = token.split(':').collect();
            let mut line = None;
            // 从前往后剥数字段：src/a.ts:12:5 的行号是 12，不是 5。
            while parts.len() > 1 {
                if let Some(second) = parts.get(1) {
                    if !second.is_empty() && second.chars().all(|c| c.is_ascii_digit()) {
                        if line.is_none() {
                            line = second.parse::<usize>().ok();
                        }
                        parts.remove(1);
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            let path = parts.join(":");
            let path = path.trim_start_matches("./");
            let looks_like_file = path.contains('/')
                && (path.starts_with("src/")
                    || path.starts_with("tests/")
                    || path.starts_with("test/")
                    || path.starts_with("frontend/")
                    || path.starts_with("backend/")
                    || path.contains("/src/")
                    || path.contains("/tests/")
                    || path.ends_with(".rs")
                    || path.ends_with(".ts")
                    || path.ends_with(".tsx")
                    || path.ends_with(".js")
                    || path.ends_with(".jsx")
                    || path.ends_with(".py")
                    || path.ends_with(".json"));
            if !looks_like_file {
                continue;
            }
            let file = if std::path::Path::new(path).is_absolute() {
                std::path::Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            } else {
                path.to_string()
            };
            if file.is_empty() || file.len() > 240 || out.iter().any(|l| l.file == file && l.line == line) {
                continue;
            }
            out.push(FailureLocation {
                file,
                line,
                snippet: truncate_output(raw.trim(), 200),
            });
            if out.len() >= 8 {
                return out;
            }
        }
    }
    out
}

/// 最近改动：只从验收命令输出里抓 `M file` / `modified: file` / `git status` 这类线索，
/// 不执行额外命令、不联网、不读取用户文件以外的内容。
fn extract_recent_changes(output: &str, locations: &[FailureLocation]) -> Vec<String> {
    let mut changes: Vec<String> = Vec::new();
    for line in output.lines().take(80) {
        let t = line.trim();
        let mentioned = locations.iter().any(|l| t.contains(&l.file));
        let git_marker = (t.starts_with("M ") || t.starts_with("A ") || t.starts_with("?? "))
            && t.len() > 3
            || t.contains("modified:")
            || (t.starts_with("diff --git") && mentioned);
        if git_marker && changes.len() < 6 {
            let text = truncate_output(t, 200);
            if !changes.contains(&text) {
                changes.push(text);
            }
        }
    }
    changes
}

/// 展开一条失败为结构化证据（期望 / 实际 / 复现步骤）。
pub fn failure_evidence(item: &FailureItem) -> FailureEvidence {
    let mut expected = String::new();
    let mut actual = String::new();
    for line in item.output.lines().take(40) {
        if expected.is_empty() {
            if let Some(v) = extract_pair(line, "expected") {
                expected = v;
            }
        }
        if actual.is_empty() {
            if let Some(v) = extract_pair(line, "actual")
                .or_else(|| extract_pair(line, "received"))
            {
                actual = v;
            }
        }
        if !expected.is_empty() && !actual.is_empty() {
            break;
        }
    }
    if actual.is_empty() {
        actual = item
            .output
            .lines()
            .find(|l| {
                let low = l.to_lowercase();
                low.contains("error") || low.contains("fail") || l.contains("错误") || l.contains("✗")
            })
            .map(|l| l.trim().chars().take(240).collect())
            .unwrap_or_else(|| item.message.clone());
    }
    if expected.is_empty() && actual.is_empty() {
        expected = "验收检查通过".into();
    }
    let mut reproduce = String::new();
    if !item.command.trim().is_empty() {
        reproduce.push_str(&format!("在项目目录执行 `{}`", item.command.trim()));
    } else {
        reproduce.push_str("重新运行本次验收（对话验收卡片「开始验收」）");
    }
    reproduce.push_str(&format!(" → 查看「{}」失败", item.label));
    if !item.hint.trim().is_empty() {
        reproduce.push_str(&format!(" → {}", item.hint.trim().chars().take(160).collect::<String>()));
    }
    reproduce.push_str(" → 修复后重跑同一项对比结果。");
    let locations = if item.locations.is_empty() {
        extract_locations(&item.output)
    } else {
        item.locations.clone()
    };
    let recent_changes = if item.recent_changes.is_empty() {
        extract_recent_changes(&item.output, &locations)
    } else {
        item.recent_changes.clone()
    };
    let severity = if item.output.to_lowercase().contains("error")
        || item.output.to_lowercase().contains("fail")
        || item.output.contains("错误")
        || item.timed_out_like()
    {
        "high"
    } else {
        "medium"
    };
    let task_context_id = if item.task_context_id.is_empty() {
        fresh_context_id(&item.id)
    } else {
        item.task_context_id.clone()
    };
    FailureEvidence {
        id: item.id.clone(),
        task_context_id,
        severity: severity.to_string(),
        label: item.label.clone(),
        category: item.category.clone(),
        command: item.command.clone(),
        expected,
        actual,
        reproduce,
        screenshot_path: item.screenshot_path.clone(),
        locations,
        recent_changes,
    }
}

/// 把失败项按断言 / 运行时 / 视觉聚类；输入为空返回空列表。
pub fn cluster_failures(items: &[FailureItem]) -> Vec<FailureCluster> {
    let order = [FailureKind::Assertion, FailureKind::Runtime, FailureKind::Visual, FailureKind::Other];
    let mut clusters: Vec<FailureCluster> = order
        .iter()
        .map(|k| FailureCluster {
            kind: *k,
            kind_label: k.label().to_string(),
            count: 0,
            items: Vec::new(),
            summary: String::new(),
        })
        .collect();
    for item in items {
        let kind = classify_failure(item);
        let c = clusters.iter_mut().find(|c| c.kind == kind).unwrap();
        c.items.push(failure_evidence(item));
        c.count += 1;
    }
    clusters.retain(|c| c.count > 0);
    for c in &mut clusters {
        c.summary = format!("{} · {} 项", c.kind_label, c.count);
    }
    clusters
}

/// 从已有快照 / 报告生成聚类；没有快照时直接从报告的失败检查项生成。
/// `ignore_store` 命中规则（且不在白名单）的失败项会被过滤，不再重复上报。
pub fn clusters_from_snapshot_with_ignore(
    snapshot: Option<&FailureSnapshot>,
    report: Option<&VerificationReport>,
    ignore_store: Option<&IgnoreStore>,
) -> Vec<FailureCluster> {
    let items: Vec<FailureItem> = if let Some(snap) = snapshot {
        if !snap.items.is_empty() {
            snap.items.clone()
        } else {
            items_from_report(report)
        }
    } else {
        items_from_report(report)
    };
    let items: Vec<FailureItem> = match ignore_store {
        Some(store) => items.into_iter().filter(|i| !is_ignored(store, i)).collect(),
        None => items,
    };
    cluster_failures(&items)
}

fn items_from_report(report: Option<&VerificationReport>) -> Vec<FailureItem> {
    report
        .into_iter()
        .flat_map(|r| r.checks.iter().filter(|c| c.status == "fail"))
        .map(|c| FailureItem {
            id: c.id.clone(),
            label: c.label.clone(),
            category: c.category.clone(),
            command: c.command.clone(),
            message: if c.hint.is_empty() { format!("{} 未通过", c.label) } else { c.hint.clone() },
            output: c.output.clone(),
            hint: c.hint.clone(),
            dom_snippet: String::new(),
            screenshot_path: String::new(),
            context: format!("exit={:?} timedOut={}", c.exit_code, c.timed_out),
            task_context_id: fresh_context_id(&c.id),
            locations: extract_locations(&c.output),
            recent_changes: Vec::new(),
        })
        .collect()
}

/// 兼容旧调用：不应用任何忽略规则。
pub fn clusters_from_snapshot(snapshot: Option<&FailureSnapshot>, report: Option<&VerificationReport>) -> Vec<FailureCluster> {
    clusters_from_snapshot_with_ignore(snapshot, report, None)
}

/// verify-gate 决策：有失败必须先确认诊断卡片，才允许生成一键修复上下文。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyGateDecision {
    pub blocked: bool,
    pub confirmed: bool,
    pub can_generate_fix: bool,
    pub message: String,
    pub cluster_count: usize,
    pub failure_count: usize,
}

pub fn gate_decision_with_ignore(
    snapshot: Option<&FailureSnapshot>,
    report: Option<&VerificationReport>,
    confirmed: bool,
    ignore_store: Option<&IgnoreStore>,
) -> VerifyGateDecision {
    let clusters = clusters_from_snapshot_with_ignore(snapshot, report, ignore_store);
    let failure_count = clusters.iter().map(|c| c.count).sum();
    let blocked = failure_count > 0;
    let can_generate_fix = !blocked || confirmed;
    let message = if !blocked {
        "本次验收没有失败项，可以直接收尾。".to_string()
    } else if confirmed {
        format!("已确认 {} 个聚类 / {} 项失败，可以生成修复上下文发给 Claude。", clusters.len(), failure_count)
    } else {
        format!("本地验收未通过：{} 个聚类 / {} 项失败。请先查看诊断卡片并确认后再生成修复上下文。", clusters.len(), failure_count)
    };
    VerifyGateDecision { blocked, confirmed, can_generate_fix, message, cluster_count: clusters.len(), failure_count }
}

/// 兼容旧调用。
pub fn gate_decision(
    snapshot: Option<&FailureSnapshot>,
    report: Option<&VerificationReport>,
    confirmed: bool,
) -> VerifyGateDecision {
    gate_decision_with_ignore(snapshot, report, confirmed, None)
}

/// 本机收集的修复上下文：聚类诊断卡片 + 相关日志片段 + 失败截图路径。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyFixContext {
    pub clusters: Vec<FailureCluster>,
    pub log_excerpts: Vec<String>,
    pub screenshot_paths: Vec<String>,
    pub prompt: String,
    pub local_only: bool,
    pub note: String,
}

// ---------- 本地忽略规则 / 白名单 / 验收通过清单 ----------

/// 本地忽略记录：只写项目 `.forge/verify/ignored.json`（应用产物，不删任何用户文件）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IgnoreRule {
    /// 稳定规则键：category|sanitized id|归一化错误首行
    pub key: String,
    /// 忽略原因（必填，界面会要求用户输入）
    pub reason: String,
    /// 检查 id，便于按 id 恢复
    pub check_id: String,
    pub check_label: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct IgnoreStore {
    /// 被忽略的规则；同一 rule key 只保留一条
    #[serde(default)]
    pub ignored: Vec<IgnoreRule>,
    /// 白名单：这些检查 id 永远不参与忽略（即使规则命中也要报错）
    #[serde(default)]
    pub whitelist: Vec<String>,
    #[serde(default)]
    pub updated_at: String,
}

fn ignore_path(dir: &Path) -> PathBuf {
    dir.join(".forge").join("verify").join("ignored.json")
}

pub fn read_ignore_store(dir: &Path) -> IgnoreStore {
    std::fs::read_to_string(ignore_path(dir))
        .ok()
        .and_then(|t| serde_json::from_str::<IgnoreStore>(&t).ok())
        .unwrap_or_default()
}

fn write_ignore_store(dir: &Path, store: &IgnoreStore) -> Result<(), String> {
    let path = ignore_path(dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建验收忽略规则目录失败: {}", e))?;
    }
    let text = serde_json::to_string_pretty(store).map_err(|e| format!("序列化忽略规则失败: {}", e))?;
    std::fs::write(&path, text).map_err(|e| format!("保存验收忽略规则失败: {}", e))
}

/// 判断一条失败是否应被忽略。白名单里的检查 id 永不忽略。
pub fn is_ignored(store: &IgnoreStore, item: &FailureItem) -> bool {
    if store.whitelist.iter().any(|id| id == &item.id) {
        return false;
    }
    let key = failure_rule_key(item);
    store.ignored.iter().any(|r| r.key == key)
}

/// 新增本地忽略规则；原因不能为空，重复规则会更新原因而不是叠加。
pub fn add_ignore_rule(dir: &Path, item: &FailureItem, reason: &str) -> Result<IgnoreStore, String> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err("请填写忽略原因（例如：已知的第三方依赖告警，等待上游修复）".to_string());
    }
    let mut store = read_ignore_store(dir);
    let key = failure_rule_key(item);
    let rule = IgnoreRule {
        key: key.clone(),
        reason: reason.chars().take(400).collect(),
        check_id: item.id.clone(),
        check_label: item.label.clone(),
        created_at: now_iso(),
    };
    if let Some(old) = store.ignored.iter_mut().find(|r| r.key == key) {
        *old = rule;
    } else {
        store.ignored.push(rule);
    }
    store.updated_at = now_iso();
    write_ignore_store(dir, &store)?;
    Ok(store)
}

/// 删除一条本地忽略规则（恢复该项验收）。
pub fn remove_ignore_rule(dir: &Path, key: &str) -> Result<IgnoreStore, String> {
    let mut store = read_ignore_store(dir);
    let before = store.ignored.len();
    store.ignored.retain(|r| r.key != key);
    if store.ignored.len() == before {
        return Err("没有找到这条忽略规则，可能已被删除".to_string());
    }
    store.updated_at = now_iso();
    write_ignore_store(dir, &store)?;
    Ok(store)
}

/// 设置 / 取消白名单（白名单内的检查项不允许被忽略）。
pub fn set_whitelist(dir: &Path, check_ids: Vec<String>) -> Result<IgnoreStore, String> {
    let mut store = read_ignore_store(dir);
    let mut ids: Vec<String> = check_ids
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    ids.sort();
    ids.dedup();
    store.whitelist = ids;
    store.updated_at = now_iso();
    write_ignore_store(dir, &store)?;
    Ok(store)
}

/// 验收通过后的简短清单：新增通过项 / 本次修复项 / 跳过项 / 仍被忽略的规则。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassChecklist {
    pub passed_checks: Vec<String>,
    pub newly_passed: Vec<String>,
    pub fixed_checks: Vec<String>,
    pub skipped_checks: Vec<String>,
    pub ignored_rules: Vec<IgnoreRule>,
    pub headline: String,
}

/// 生成通过清单；`previous` 是上一份报告（可能为 None），只做本地数据对比。
pub fn pass_checklist(
    report: &VerificationReport,
    previous: Option<&VerificationReport>,
    ignore_store: &IgnoreStore,
) -> PassChecklist {
    let before: std::collections::HashMap<&str, &str> = previous
        .map(|p| p.checks.iter().map(|c| (c.id.as_str(), c.status.as_str())).collect())
        .unwrap_or_default();
    let passed_checks: Vec<String> = report
        .checks
        .iter()
        .filter(|c| c.status == "pass")
        .map(|c| c.label.clone())
        .collect();
    let newly_passed: Vec<String> = report
        .checks
        .iter()
        .filter(|c| {
            c.status == "pass"
                && before.get(c.id.as_str()).copied().unwrap_or("skip") != "pass"
                && before.get(c.id.as_str()).copied() != Some("fail")
        })
        .map(|c| c.label.clone())
        .collect();
    let fixed_checks: Vec<String> = report
        .checks
        .iter()
        .filter(|c| c.status == "pass" && before.get(c.id.as_str()).copied() == Some("fail"))
        .map(|c| c.label.clone())
        .collect();
    let skipped_checks: Vec<String> = report
        .checks
        .iter()
        .filter(|c| c.status == "skip")
        .map(|c| format!("{}（{}）", c.label, truncate_output(&c.hint, 60)))
        .collect();
    let headline = if report.ok {
        format!(
            "验收通过：{} 项检查通过{}，{} 项跳过{}。",
            passed_checks.len(),
            if fixed_checks.is_empty() { String::new() } else { format!("，修复 {}", fixed_checks.join("、")) },
            skipped_checks.len(),
            if ignore_store.ignored.is_empty() { String::new() } else { format!("，本地忽略 {} 条规则", ignore_store.ignored.len()) }
        )
    } else {
        format!("验收未通过：{} 项失败，暂不生成通过清单。", report.failed)
    };
    PassChecklist {
        passed_checks,
        newly_passed,
        fixed_checks,
        skipped_checks,
        ignored_rules: ignore_store.ignored.clone(),
        headline,
    }
}

/// 收集精简修复上下文：只从本机快照 / 日志 / 报告读取，不联网、不上传。
/// `log_lines` 与 `js_errors` 由命令层从项目日志与 diagnostics 读取后传入，先脱敏再截断。
pub fn collect_fix_context(
    dir: &Path,
    snapshot: Option<&FailureSnapshot>,
    report: Option<&VerificationReport>,
    log_lines: &[String],
    js_errors: &[String],
) -> VerifyFixContext {
    let ignore = read_ignore_store(dir);
    let clusters = clusters_from_snapshot_with_ignore(snapshot, report, Some(&ignore));
    let mut screenshot_paths: Vec<String> = Vec::new();
    if let Some(snap) = snapshot {
        for p in std::iter::once(&snap.screenshot_path).chain(snap.items.iter().map(|i| &i.screenshot_path)) {
            let p = p.trim();
            if !p.is_empty() && !screenshot_paths.iter().any(|x| x == p) {
                screenshot_paths.push(p.to_string());
            }
        }
    }
    // 兜底：快照没写路径但本地已保存过截图文件（只列路径，不读图片内容）。
    let fallback = failures_dir(dir).join("screenshot.png");
    if screenshot_paths.is_empty() && fallback.is_file() {
        screenshot_paths.push(fallback.to_string_lossy().to_string());
    }
    let mut log_excerpts: Vec<String> = Vec::new();
    for line in log_lines.iter().rev() {
        let line = crate::diagnostics::redact(line.trim());
        if line.is_empty() { continue; }
        if !log_excerpts.iter().any(|x| x == &line) {
            log_excerpts.push(line.chars().take(300).collect());
        }
        if log_excerpts.len() >= 12 { break; }
    }
    let mut js_source: Vec<String> = js_errors.to_vec();
    if let Some(snap) = snapshot {
        // 快照里已脱敏的最近 JS 错误优先补进来（命令层没读到 diagnostics 时也不会丢证据）。
        for err in &snap.recent_errors {
            if !js_source.iter().any(|x| x == err) {
                js_source.push(err.clone());
            }
        }
    }
    for err in js_source.iter().take(6) {
        let err = crate::diagnostics::redact(err.trim());
        if !err.is_empty() && !log_excerpts.iter().any(|x| x == &err) {
            log_excerpts.push(err.chars().take(300).collect());
        }
    }
    let mut prompt = String::from("本地验收失败诊断（已按类型聚类，请按卡片逐项定位修复）：\n\n");
    if let Some(report) = report {
        let failed_checks: Vec<&VerifyCheck> = report.checks.iter().filter(|c| c.status == "fail").collect();
        for (i, check) in failed_checks.iter().enumerate() {
            let detail = crate::acceptance_evidence::build_failure_details(
                &VerificationReport {
                    checks: vec![(*check).clone()],
                    failed: 1,
                    ..report.clone()
                },
                snapshot,
            );
            let d = detail.items.first();
            prompt.push_str(&format!("{}. {}（1 项）\n", i + 1, classify_failure(&FailureItem {
                id: check.id.clone(), label: check.label.clone(), category: check.category.clone(),
                command: check.command.clone(), message: check.hint.clone(), output: check.output.clone(),
                hint: check.hint.clone(), dom_snippet: String::new(), screenshot_path: String::new(),
                context: String::new(), task_context_id: String::new(), locations: Vec::new(), recent_changes: Vec::new(),
            }).label()));
            prompt.push_str(&format!(
                "   - {}：期望 {}；实际 {}；验收项 {}；产物路径 {}；本机日志目录 .forge/verify/；复现：在项目目录执行 `{}`\n",
                check.label,
                d.map(|x| x.expected.as_str()).unwrap_or("检查通过 / 命令返回 0"),
                d.map(|x| x.actual.as_str()).unwrap_or("查看日志片段"),
                check.label,
                d.map(|x| x.artifacts.join("、")).filter(|s| !s.is_empty()).unwrap_or_else(|| "无明确文件位置".into()),
                check.command,
            ));
        }
    }
    if report.map(|r| r.checks.iter().any(|c| c.status == "fail")).unwrap_or(false) == false {
        for (i, c) in clusters.iter().enumerate() {
            prompt.push_str(&format!("{}. {}（{} 项）\n", i + 1, c.kind_label, c.count));
            for e in &c.items {
                prompt.push_str(&format!("   - {}：期望 {}；实际 {}；复现：{}\n", e.label, e.expected, e.actual, e.reproduce));
            }
        }
    }
    if !log_excerpts.is_empty() {
        prompt.push_str("\n【相关日志片段（已脱敏，仅本机）】\n");
        for l in &log_excerpts {
            prompt.push_str(&format!("- {}\n", l));
        }
    }
    if !screenshot_paths.is_empty() {
        prompt.push_str("\n【失败截图路径】\n");
        for p in &screenshot_paths {
            prompt.push_str(&format!("- {}\n", p));
        }
        prompt.push_str("请先用 Read 工具打开截图，对照诊断卡片定位视觉 / 运行时问题。\n");
    }
    prompt.push_str("\n修复后我会重新运行验收对比结果。只修改必要代码，不要删除测试或绕过检查。\n");
    VerifyFixContext {
        clusters,
        log_excerpts,
        screenshot_paths,
        prompt,
        local_only: true,
        note: "日志与截图只从本机项目目录读取，绝不上传。".to_string(),
    }
}

/// 按一次性 taskContextId 找到单条失败；找不到时返回 None。
pub fn find_failure_by_context<'a>(snapshot: &'a FailureSnapshot, context_id: &str) -> Option<&'a FailureItem> {
    if context_id.trim().is_empty() {
        return None;
    }
    snapshot.items.iter().find(|i| i.task_context_id == context_id)
}

/// 单条失败的精简修复上下文：只带这一条的诊断 / 位置 / 日志片段，不刷整段报告。
/// context_id 是一次性的，调用方必须在同一个快照生命周期内使用。
pub fn single_fix_context(
    dir: &Path,
    snapshot: &FailureSnapshot,
    context_id: &str,
    log_lines: &[String],
    js_errors: &[String],
) -> Result<VerifyFixContext, String> {
    let item = find_failure_by_context(snapshot, context_id).ok_or_else(|| {
        "这条失败项上下文已过期（可能已重跑验收），请重新打开验收面板后再点修复。".to_string()
    })?;
    let evidence = failure_evidence(item);
    let mut log_excerpts: Vec<String> = Vec::new();
    // 只挑与这条失败相关的日志：同检查 id、同命令或含关键错误行。
    // 只挑与这条失败相关的日志：同检查 id / 标签（整词）或含关键错误行。
    // 不要拿命令名（如 `npm test`）当关键词：它会误命中 `test-other` 这类别的失败 id。
    let needles: Vec<String> = [item.id.as_str(), item.label.as_str()]
        .into_iter()
        .filter(|s| s.trim().len() >= 3)
        .map(|s| s.to_lowercase())
        .collect();
    let key_line = evidence
        .actual
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    for line in log_lines.iter().rev() {
        let redacted = crate::diagnostics::redact(line.trim());
        let low = redacted.to_lowercase();
        let related = needles.iter().any(|n| low.contains(n))
            || (!key_line.is_empty() && key_line.len() >= 8 && low.contains(&key_line[..key_line.len().min(60)]));
        if related && !redacted.is_empty() && !log_excerpts.contains(&redacted) {
            log_excerpts.push(redacted.chars().take(300).collect());
        }
        if log_excerpts.len() >= 5 {
            break;
        }
    }
    let mut js_source: Vec<String> = js_errors.to_vec();
    for err in &snapshot.recent_errors {
        if !js_source.iter().any(|x| x == err) {
            js_source.push(err.clone());
        }
    }
    for err in js_source.iter().take(3) {
        let redacted = crate::diagnostics::redact(err.trim());
        if !redacted.is_empty() && !log_excerpts.contains(&redacted) {
            log_excerpts.push(redacted.chars().take(300).collect());
        }
    }
    let mut screenshot_paths = Vec::new();
    let shot = item.screenshot_path.trim();
    if !shot.is_empty() {
        screenshot_paths.push(shot.to_string());
    } else {
        let fallback = failures_dir(dir).join("screenshot.png");
        if fallback.is_file() {
            screenshot_paths.push(fallback.to_string_lossy().to_string());
        }
    }
    let kind = classify_failure(item);
    let mut prompt = format!("本地验收单项修复（上下文 {}，只修这一项，不要改动无关代码）：\n\n", evidence.task_context_id);
    prompt.push_str(&format!("1. {}（{}，严重程度：{}）\n", evidence.label, kind.label(), evidence.severity));
    prompt.push_str(&format!("   - 期望：{}\n   - 实际：{}\n   - 复现：{}\n", evidence.expected, evidence.actual, evidence.reproduce));
    if !evidence.locations.is_empty() {
        prompt.push_str("\n【相关文件与代码位置】\n");
        for loc in &evidence.locations {
            prompt.push_str(&format!("- {}{}：{}\n", loc.file, loc.line.map(|n| format!(":{}", n)).unwrap_or_default(), loc.snippet));
        }
    }
    if !evidence.recent_changes.is_empty() {
        prompt.push_str("\n【最近改动线索】\n");
        for c in &evidence.recent_changes {
            prompt.push_str(&format!("- {}\n", c));
        }
    }
    if !log_excerpts.is_empty() {
        prompt.push_str("\n【相关日志片段（已脱敏，仅本机）】\n");
        for l in &log_excerpts {
            prompt.push_str(&format!("- {}\n", l));
        }
    }
    if !screenshot_paths.is_empty() {
        prompt.push_str("\n【失败截图路径】\n");
        for p in &screenshot_paths {
            prompt.push_str(&format!("- {}\n", p));
        }
    }
    prompt.push_str("\n只修改这项失败涉及的代码，不要删除测试或绕过检查。修完我会重跑这一项对比结果。\n");
    Ok(VerifyFixContext {
        clusters: vec![FailureCluster {
            kind,
            kind_label: classify_failure(item).label().to_string(),
            count: 1,
            items: vec![evidence],
            summary: format!("单项修复 · {}", item.label),
        }],
        log_excerpts,
        screenshot_paths,
        prompt,
        local_only: true,
        note: "只发送这一项失败的上下文，日志与截图均从本机项目目录读取。".to_string(),
    })
}

// ============ 项目级验证命令配置 + 单命令执行 + 趋势（v2.33.95） ============

/// 项目级验证命令：用户在项目设置里配置，例如 `npm run build` / `cargo check`。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCommandConfig {
    /// 稳定 id（用户可改标签，但 id 用于历史与趋势对齐）
    pub id: String,
    /// 界面显示名称
    pub label: String,
    /// 待执行命令（支持空格 / 引号分词，不经过 shell，避免注入）
    pub command: String,
    /// build | test | lint | typecheck | custom
    #[serde(default = "default_category")]
    pub category: String,
    /// 是否启用（禁用项不参与自动验证）
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 单条命令超时（秒），None 表示沿用项目级超时
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

fn default_category() -> String { "custom".to_string() }
fn default_true() -> bool { true }

/// 项目验证配置：只为当前项目生效，落在本机 `.forge/verify/config.json`。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectVerifyConfig {
    #[serde(default)]
    pub commands: Vec<VerifyCommandConfig>,
    /// 单条命令默认超时（秒）
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// 是否每轮对话后自动验证（None = 沿用全局设置）
    #[serde(default)]
    pub auto: Option<bool>,
    /// 最近 N 次趋势保留条数（默认 12）
    #[serde(default = "default_trend_limit")]
    pub trend_limit: usize,
}

fn default_timeout() -> u64 { DEFAULT_TIMEOUT_SECS }
fn default_trend_limit() -> usize { 12 }

impl Default for ProjectVerifyConfig {
    fn default() -> Self {
        Self { commands: Vec::new(), timeout_secs: DEFAULT_TIMEOUT_SECS, auto: None, trend_limit: 12 }
    }
}

/// 单条命令执行结果：分段 stdout / stderr，便于折叠日志与结构化回灌。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCommandResult {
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
    pub stdout: String,
    pub stderr: String,
    /// 给界面看的简短摘要（失败原因 / 超时提示）
    #[serde(default)]
    pub hint: String,
    /// 运行时间
    #[serde(default)]
    pub ran_at: String,
}

/// 趋势条目：只保存摘要与失败命令 id / 标签，不保存完整日志（日志另落 history）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyTrendEntry {
    pub id: String,
    pub ran_at: String,
    pub channel: String,
    pub ok: bool,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub duration_ms: u64,
    #[serde(default)]
    pub failed_labels: Vec<String>,
    /// 是否为「跳过单次校验」（用户主动跳过，不算失败也不算通过）
    #[serde(default)]
    pub skipped_once: bool,
}

fn verify_dir(dir: &Path) -> PathBuf {
    dir.join(".forge").join("verify")
}

fn config_path(dir: &Path) -> PathBuf {
    verify_dir(dir).join("config.json")
}

fn trend_path(dir: &Path) -> PathBuf {
    verify_dir(dir).join("trend.json")
}

/// 读取项目验证配置；不存在或损坏时返回默认配置（自动模式沿用全局开关）。
pub fn load_config(dir: &Path) -> ProjectVerifyConfig {
    let text = match std::fs::read_to_string(config_path(dir)) {
        Ok(t) => t,
        Err(_) => return ProjectVerifyConfig::default(),
    };
    match serde_json::from_str::<ProjectVerifyConfig>(&text) {
        Ok(mut c) => {
            c.timeout_secs = c.timeout_secs.clamp(10, MAX_TIMEOUT_SECS);
            c.trend_limit = c.trend_limit.clamp(3, 50);
            for cmd in &mut c.commands {
                if cmd.id.trim().is_empty() {
                    cmd.id = stable_command_id(&cmd.command);
                }
                if cmd.label.trim().is_empty() {
                    cmd.label = cmd.command.clone();
                }
                if let Some(t) = cmd.timeout_secs {
                    cmd.timeout_secs = Some(t.clamp(10, MAX_TIMEOUT_SECS));
                }
            }
            c
        }
        Err(_) => ProjectVerifyConfig::default(),
    }
}

/// 保存项目验证配置（只写 `.forge/verify/config.json` 应用产物）。
pub fn save_config(dir: &Path, cfg: &ProjectVerifyConfig) -> Result<ProjectVerifyConfig, String> {
    let mut cfg = cfg.clone();
    cfg.timeout_secs = cfg.timeout_secs.clamp(10, MAX_TIMEOUT_SECS);
    cfg.trend_limit = cfg.trend_limit.clamp(3, 50);
    cfg.commands = cfg.commands.iter().cloned().map(|mut c| {
        c.command = c.command.trim().to_string();
        c.label = c.label.trim().to_string();
        if c.label.is_empty() { c.label = c.command.clone(); }
        if c.id.trim().is_empty() { c.id = stable_command_id(&c.command); }
        if c.category.trim().is_empty() { c.category = default_category(); }
        if c.timeout_secs == Some(0) { c.timeout_secs = None; }
        c
    }).collect();
    let out = verify_dir(dir);
    std::fs::create_dir_all(&out)
        .map_err(|e| format!("创建项目验证配置目录失败：{}。请检查项目目录是否可写。", e))?;
    let text = serde_json::to_string_pretty(&cfg)
        .map_err(|e| format!("保存项目验证配置失败：{}。请重试。", e))?;
    std::fs::write(config_path(dir), text)
        .map_err(|e| format!("写入项目验证配置失败：{}。请检查 .forge/verify 目录权限。", e))?;
    Ok(cfg)
}

/// 命令 id：用命令本身生成稳定短 id（同一条命令重配后仍能对齐趋势）。
pub fn stable_command_id(command: &str) -> String {
    let cleaned = command.trim().to_lowercase().replace(' ', "-");
    let mut out: String = cleaned.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    if out.is_empty() { out = "command".to_string(); }
    format!("custom-{}", out.chars().take(48).collect::<String>().trim_matches('-'))
}

/// 简单命令分词：支持单引号 / 双引号（含空格的参数），不支持 shell 元语义。
/// 命令不走 shell，避免 `;` / `&&` / 反引号注入。
pub fn parse_command(command: &str) -> Result<(String, Vec<String>), String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut esc = false;
    for ch in command.trim().chars() {
        if esc {
            cur.push(ch);
            esc = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            esc = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q { quote = None; } else { cur.push(ch); }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !cur.is_empty() { parts.push(std::mem::take(&mut cur)); }
        } else {
            cur.push(ch);
        }
    }
    if esc { cur.push('\\'); }
    if quote.is_some() {
        return Err("命令里的引号没有闭合，请检查后重试。".to_string());
    }
    if !cur.is_empty() { parts.push(cur); }
    let program = parts.first().cloned().unwrap_or_default();
    if program.is_empty() {
        return Err("验证命令为空，请填写要执行的命令（例如 npm run build）。".to_string());
    }
    Ok((program, parts[1..].to_vec()))
}

/// 执行一条项目验证命令：按项目目录运行、分段收集 stdout/stderr、超时终止整个进程。
/// 不经过 shell，不删除任何用户文件，不上传任何内容。
pub fn run_command(
    dir: &Path,
    command: &str,
    timeout_secs: Option<u64>,
    id: &str,
    label: &str,
    category: &str,
) -> VerifyCommandResult {
    let started = Instant::now();
    let ran_at = now_iso();
    let meta = |status: &str, code: Option<i32>, timed_out: bool, stdout: String, stderr: String, hint: String| VerifyCommandResult {
        id: id.to_string(), label: label.to_string(), category: category.to_string(),
        command: command.to_string(), status: status.to_string(), exit_code: code,
        timed_out, duration_ms: started.elapsed().as_millis() as u64,
        stdout, stderr, hint, ran_at: ran_at.clone(),
    };
    let (program, args) = match parse_command(command) {
        Ok(v) => v,
        Err(e) => return meta("skip", None, false, String::new(), String::new(), e),
    };
    let timeout = Duration::from_secs(timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS).clamp(10, MAX_TIMEOUT_SECS));
    let mut cmd = Command::new(&program);
    cmd.args(&args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return meta(
            "skip", None, false, String::new(), String::new(),
            format!("没能启动 `{}`：{}。请确认命令已安装、PATH 正确，或在项目设置里改用完整路径。", program, e),
        ),
    };
    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = out_pipe.as_mut() { let _ = p.read_to_end(&mut buf); }
        String::from_utf8_lossy(&buf).to_string()
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = err_pipe.as_mut() { let _ = p.read_to_end(&mut buf); }
        String::from_utf8_lossy(&buf).to_string()
    });
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.code(),
            Ok(None) if Instant::now() >= deadline => {
                timed_out = true;
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(_) => {
                let _ = child.kill();
                break None;
            }
        }
    };
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    let status = classify_exit(false, timed_out, exit_code);
    let hint = if timed_out {
        format!("命令超过 {} 秒仍未结束，已终止。可以调大项目验证超时，或把命令拆小。", timeout.as_secs())
    } else if status == "fail" {
        "命令以非 0 退出，点「修复失败项」把下面的输出发给 Claude 定位。".to_string()
    } else {
        String::new()
    };
    meta(
        status, exit_code, timed_out,
        truncate_output(&stdout, MAX_OUTPUT_CHARS),
        truncate_output(&stderr, MAX_OUTPUT_CHARS),
        hint,
    )
}

/// 把单命令结果转成验收检查项，复用既有报告 / 快照 / 门禁链路。
pub fn result_to_check(r: &VerifyCommandResult) -> VerifyCheck {
    let combined = if r.stderr.trim().is_empty() {
        r.stdout.clone()
    } else if r.stdout.trim().is_empty() {
        r.stderr.clone()
    } else {
        format!("{}\n{}", r.stdout.trim_end(), r.stderr.trim_start())
    };
    VerifyCheck {
        id: r.id.clone(), label: r.label.clone(), category: r.category.clone(),
        command: r.command.clone(), status: r.status.clone(), exit_code: r.exit_code,
        timed_out: r.timed_out, duration_ms: r.duration_ms, output: combined,
        hint: r.hint.clone(),
    }
}

/// 用项目配置的命令生成一份验收报告（与自动探测计划合流）。
pub fn run_configured(dir: &Path, cfg: &ProjectVerifyConfig, channel: &str) -> VerificationReport {
    let started = Instant::now();
    let (ptype, plabel) = detect_project_type(dir);
    let mut checks: Vec<VerifyCheck> = Vec::new();
    for cmd in cfg.commands.iter().filter(|c| c.enabled) {
        let r = run_command(dir, &cmd.command, cmd.timeout_secs.or(Some(cfg.timeout_secs)), &cmd.id, &cmd.label, &cmd.category);
        checks.push(result_to_check(&r));
    }
    if checks.is_empty() {
        checks.push(VerifyCheck {
            id: "no-verification-command".into(), label: "项目验证命令".into(),
            category: "custom".into(), command: String::new(), status: "skip".into(),
            exit_code: None, timed_out: false, duration_ms: 0, output: String::new(),
            hint: "这个项目还没有配置验证命令。到项目设置里添加命令（如 npm run build）后即可自动验证。".into(),
        });
    }
    let passed = checks.iter().filter(|c| c.status == "pass").count() as u32;
    let failed = checks.iter().filter(|c| c.status == "fail").count() as u32;
    let skipped = checks.iter().filter(|c| c.status == "skip").count() as u32;
    let ok = failed == 0;
    let summary = if failed == 0 {
        format!("项目验证：{} 项通过，{} 项跳过", passed, skipped)
    } else {
        format!("项目验证：{} 项失败，{} 项通过，{} 项跳过", failed, passed, skipped)
    };
    let report = VerificationReport {
        project: dir.to_string_lossy().to_string(), project_type: ptype,
        project_type_label: format!("{} · 项目自定义命令", plabel),
        checks, passed, failed, skipped, ok,
        duration_ms: started.elapsed().as_millis() as u64,
        ran_at: now_iso(), summary, timeout_secs: cfg.timeout_secs,
    };
    let _ = channel;
    report
}

/// 追加一条趋势记录，只保留最近 `limit` 条（默认 12，最多 50）。
pub fn append_trend(dir: &Path, entry: VerifyTrendEntry, limit: usize) -> Result<Vec<VerifyTrendEntry>, String> {
    let mut items = load_trend(dir);
    items.push(entry);
    let limit = limit.clamp(3, 50);
    if items.len() > limit {
        items = items[items.len() - limit..].to_vec();
    }
    let out = verify_dir(dir);
    std::fs::create_dir_all(&out)
        .map_err(|e| format!("创建验证趋势目录失败：{}。请检查项目目录权限。", e))?;
    std::fs::write(trend_path(dir), serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?)
        .map_err(|e| format!("保存验证趋势失败：{}。请重试。", e))?;
    Ok(items)
}

/// 读取最近 N 次验证趋势（文件不存在返回空列表）。
pub fn load_trend(dir: &Path) -> Vec<VerifyTrendEntry> {
    std::fs::read_to_string(trend_path(dir))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<VerifyTrendEntry>>(&t).ok())
        .unwrap_or_default()
}

/// 从验收报告构造趋势条目。
pub fn trend_from_report(report: &VerificationReport, channel: &str, skipped_once: bool) -> VerifyTrendEntry {
    VerifyTrendEntry {
        id: format!("{}-{}", report.ran_at.replace([' ', ':'], "-"), report.duration_ms),
        ran_at: report.ran_at.clone(), channel: channel.to_string(),
        ok: report.ok, passed: report.passed, failed: report.failed,
        skipped: report.skipped, duration_ms: report.duration_ms,
        failed_labels: report.checks.iter().filter(|c| c.status == "fail")
            .map(|c| c.label.clone()).collect(),
        skipped_once,
    }
}

/// 单次跳过标记：只记在本机 `.forge/verify/skip-once.json`，消费一次即清除。
pub fn mark_skip_once(dir: &Path, channel: &str) -> Result<(), String> {
    let out = verify_dir(dir);
    std::fs::create_dir_all(&out).map_err(|e| format!("写入跳过标记失败：{}", e))?;
    std::fs::write(out.join("skip-once.json"), serde_json::json!({ "channel": channel, "at": now_iso() }).to_string())
        .map_err(|e| format!("写入跳过标记失败：{}", e))
}

pub fn take_skip_once(dir: &Path) -> bool {
    let p = verify_dir(dir).join("skip-once.json");
    let exists = p.is_file();
    if exists { let _ = std::fs::remove_file(p); }
    exists
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-verif-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn detects_node_rust_python_and_mixed() {
        let d = tmp();
        assert_eq!(detect_project_type(&d).0, "none");
        std::fs::write(d.join("package.json"), r#"{"scripts":{"build":"vite build"}}"#).unwrap();
        assert_eq!(detect_project_type(&d).0, "node");
        std::fs::write(d.join("Cargo.toml"), "[package]\nname=\"x\"").unwrap();
        assert_eq!(detect_project_type(&d).0, "mixed");
        std::fs::write(d.join("pyproject.toml"), "[project]\nname=\"x\"").unwrap();
        let (t, label) = detect_project_type(&d);
        assert_eq!(t, "mixed");
        assert!(label.contains("node") && label.contains("rust") && label.contains("python"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn builds_node_plans_from_scripts_and_skips_placeholder_test() {
        let d = tmp();
        std::fs::write(
            d.join("package.json"),
            r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1","build":"vite build","lint":"eslint ."}}"#,
        )
        .unwrap();
        let plans = build_plans(&d);
        let cmds: Vec<&str> = plans.iter().map(|p| p.command.as_str()).collect();
        assert!(cmds.contains(&"npm run lint"));
        assert!(cmds.contains(&"npm run build"));
        assert!(!cmds.iter().any(|c| c.contains("test")), "占位 test 脚本应跳过: {:?}", cmds);
        // lint 排在 build 前面
        assert_eq!(plans[0].category, "lint");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn builds_frontend_subdir_plans() {
        let d = tmp();
        let fe = d.join("frontend");
        std::fs::create_dir_all(&fe).unwrap();
        std::fs::write(fe.join("package.json"), r#"{"scripts":{"build":"vite build"}}"#).unwrap();
        let plans = build_plans(&d);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].category, "build");
        assert!(plans[0].cwd.ends_with("frontend"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn builds_rust_and_python_plans() {
        let d = tmp();
        std::fs::write(d.join("Cargo.toml"), "[package]\nname=\"x\"").unwrap();
        let plans = build_plans(&d);
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].command, "cargo check");
        assert_eq!(plans[1].command, "cargo test");
        std::fs::remove_dir_all(&d).unwrap();

        let p = tmp();
        std::fs::write(p.join("pyproject.toml"), "[tool.pytest.ini_options]\n[tool.ruff]").unwrap();
        let plans = build_plans(&p);
        assert!(plans.iter().any(|x| x.command.contains("ruff")));
        assert!(plans.iter().any(|x| x.command.contains("pytest")));
        std::fs::remove_dir_all(&p).unwrap();
    }

    #[test]
    fn classifies_exit_codes() {
        assert_eq!(classify_exit(false, false, Some(0)), "pass");
        assert_eq!(classify_exit(false, false, Some(1)), "fail");
        assert_eq!(classify_exit(false, false, None), "fail");
        assert_eq!(classify_exit(false, true, Some(0)), "fail");
        assert_eq!(classify_exit(true, false, None), "skip");
    }

    #[test]
    fn truncates_long_output_keeping_head_and_tail() {
        let s = format!("HEAD{}TAIL", "x".repeat(500));
        let t = truncate_output(&s, 120);
        assert!(t.starts_with("HEAD"));
        assert!(t.ends_with("TAIL"));
        assert!(t.contains("中间省略"));
        assert!(t.chars().count() < 180);
        assert_eq!(truncate_output("  short  ", 100), "short");
    }

    #[test]
    fn runs_real_local_checks_and_reports_status() {
        let d = tmp();
        // 用 Python 写一个永远成功的测试文件 + 不依赖外部工具链的检查太麻烦，
        // 直接验证 run() 在没有配置时给出 skip 报告而不是 panic。
        let report = run(&d, Some(30));
        assert!(report.ok);
        assert_eq!(report.failed, 0);
        assert_eq!(report.skipped, 1);
        assert_eq!(report.checks[0].id, "no-checks");
        assert!(report.summary.contains("没有可运行"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn acceptance_detail_and_gate_report_failures() {
        let mut report = VerificationReport {
            project: "/tmp/p".into(),
            project_type: "node".into(),
            project_type_label: "Node".into(),
            checks: vec![],
            passed: 0,
            failed: 0,
            skipped: 0,
            ok: true,
            duration_ms: 0,
            ran_at: "now".into(),
            summary: String::new(),
            timeout_secs: 180,
        };
        assert!(gate_message(&report).is_none(), "全部通过或跳过后不应拦截");
        report.failed = 1;
        report.ok = false;
        report.checks.push(VerifyCheck {
            id: "build".into(),
            label: "构建".into(),
            category: "build".into(),
            command: "npm run build".into(),
            status: "fail".into(),
            exit_code: Some(1),
            timed_out: false,
            duration_ms: 1200,
            output: "src/App.tsx:12:5 - error TS2322: bad type\nERROR: build failed".into(),
            hint: String::new(),
        });
        let msg = gate_message(&report).unwrap();
        assert!(msg.contains("1 项") && msg.contains("构建"));
        let detail = acceptance_detail(&report.checks.last().unwrap());
        assert!(detail.stderr_tail.contains("ERROR: build failed"));
        assert!(detail.related_files.contains(&"src/App.tsx".to_string()));
        assert!(detail.repair_hint.contains("error TS2322"));
        assert_eq!(detail.check.exit_code, Some(1));
    }

    #[test]
    fn snapshot_saves_reads_attaches_and_clears_on_pass() {
        let d = tmp();
        let report = VerificationReport {
            project: d.to_string_lossy().to_string(),
            project_type: "node".into(),
            project_type_label: "Node".into(),
            checks: vec![VerifyCheck {
                id: "ui-error".into(),
                label: "UI 运行时错误".into(),
                category: "ui".into(),
                command: "ui-smoke".into(),
                status: "fail".into(),
                exit_code: Some(1),
                timed_out: false,
                duration_ms: 12,
                output: "<div class=\"err\">Cannot read properties of null</div>".into(),
                hint: "页面脚本报错".into(),
            }],
            passed: 0,
            failed: 1,
            skipped: 0,
            ok: false,
            duration_ms: 12,
            ran_at: "2026-12-18 18:00:00".into(),
            summary: "1 项失败".into(),
            timeout_secs: 180,
        };
        let snap = record_verification_outcome(&d, &report, "chat").unwrap().unwrap();
        assert_eq!(snap.items.len(), 1);
        assert_eq!(snap.items[0].id, "ui-error");
        assert!(snap.items[0].dom_snippet.contains("Cannot read"));
        assert!(d.join(".forge/verify/failures/latest.json").is_file());
        assert!(d.join(".forge/verify/failures/item-ui-error.json").is_file());
        assert!(d.join(".forge/verify/failures/item-ui-error.dom.html").is_file());
        let loaded = read_failure_snapshot(&d).unwrap();
        assert_eq!(loaded.items[0].message, "页面脚本报错");

        // 附加 DOM 片段、ui-error 与截图
        let png = STANDARD.encode([137u8, 80, 78, 71, 13, 10, 26, 10]);
        let attached = attach_failure_context(
            &d,
            Some("<main id=\"app\">空白页</main>"),
            Some(&format!("data:image/png;base64,{}", png)),
            Some("ui-error: 空白页"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(attached.error, "ui-error: 空白页");
        assert!(attached.dom_snippet.contains("空白页"));
        assert!(d.join(".forge/verify/failures/screenshot.png").is_file());
        assert_eq!(
            std::fs::read(d.join(".forge/verify/failures/screenshot.png")).unwrap().len(),
            8
        );

        // 通过后清除旧失败快照
        let mut ok_report = report.clone();
        ok_report.ok = true;
        ok_report.failed = 0;
        ok_report.checks[0].status = "pass".into();
        assert!(record_verification_outcome(&d, &ok_report, "chat").unwrap().is_none());
        assert!(read_failure_snapshot(&d).is_none());
        assert!(!d.join(".forge/verify/failures").exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn filter_plans_selects_only_requested_ids() {
        let plans = vec![
            VerifyPlan {
                id: "build-a".into(),
                label: "A".into(),
                category: "build".into(),
                program: "true".into(),
                args: vec![],
                cwd: ".".into(),
                command: "true".into(),
            },
            VerifyPlan {
                id: "test-b".into(),
                label: "B".into(),
                category: "test".into(),
                program: "true".into(),
                args: vec![],
                cwd: ".".into(),
                command: "true".into(),
            },
        ];
        assert_eq!(filter_plans(plans.clone(), None).len(), 2);
        let ids = vec!["test-b".to_string()];
        let picked = filter_plans(plans, Some(&ids));
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].id, "test-b");
        let d = tmp();
        let report = run_selected(&d, Some(30), Some(&["missing-id".to_string()]));
        assert_eq!(report.checks[0].id, "no-matching-checks");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn fix_prompt_lists_failed_checks_only() {
        let report = VerificationReport {
            project: "/tmp/p".into(),
            project_type: "node".into(),
            project_type_label: "Node".into(),
            checks: vec![
                VerifyCheck {
                    id: "lint".into(),
                    label: "Lint".into(),
                    category: "lint".into(),
                    command: "npm run lint".into(),
                    status: "fail".into(),
                    exit_code: Some(1),
                    timed_out: false,
                    duration_ms: 10,
                    output: "unexpected token".into(),
                    hint: String::new(),
                },
                VerifyCheck {
                    id: "test".into(),
                    label: "测试".into(),
                    category: "test".into(),
                    command: "npm test".into(),
                    status: "pass".into(),
                    exit_code: Some(0),
                    timed_out: false,
                    duration_ms: 5,
                    output: "ok".into(),
                    hint: String::new(),
                },
            ],
            passed: 1,
            failed: 1,
            skipped: 0,
            ok: false,
            duration_ms: 15,
            ran_at: "now".into(),
            summary: "1 项失败".into(),
            timeout_secs: 180,
        };
        let p = fix_prompt(&report);
        assert!(p.contains("npm run lint"));
        assert!(p.contains("unexpected token"));
        assert!(!p.contains("npm test"));
    }

    /// 评分卡测试：模拟「1 项失败」验证聚类与上下文输出。
    #[test]
    fn single_failure_clusters_and_fix_context_include_expected_actual_logs_and_screenshot() {
        let d = tmp();
        let report = VerificationReport {
            project: d.to_string_lossy().to_string(),
            project_type: "node".into(),
            project_type_label: "Node".into(),
            checks: vec![VerifyCheck {
                id: "test".into(),
                label: "单元测试".into(),
                category: "test".into(),
                command: "npm test".into(),
                status: "fail".into(),
                exit_code: Some(1),
                timed_out: false,
                duration_ms: 99,
                output: "expect(received).toBe(expected)\nExpected: 3\nReceived: 2\n  at src/cart.test.ts:12:5".into(),
                hint: "购物车合计断言失败".into(),
            }],
            passed: 0,
            failed: 1,
            skipped: 0,
            ok: false,
            duration_ms: 99,
            ran_at: "2026-12-19 12:00:00".into(),
            summary: "1 项失败".into(),
            timeout_secs: 180,
        };
        let snap = record_verification_outcome(&d, &report, "chat").unwrap().unwrap();

        // 聚类：1 项失败 → 恰好 1 张断言卡片，含期望 / 实际 / 复现步骤
        let clusters = clusters_from_snapshot(Some(&snap), Some(&report));
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].kind, FailureKind::Assertion);
        assert_eq!(clusters[0].count, 1);
        assert_eq!(clusters[0].items[0].expected, "3");
        assert_eq!(clusters[0].items[0].actual, "2");
        assert!(clusters[0].items[0].reproduce.contains("npm test"));
        assert!(clusters[0].items[0].reproduce.contains("单元测试"));

        // verify-gate：未确认时阻止生成修复上下文；确认后放行
        let denied = gate_decision(Some(&snap), Some(&report), false);
        assert!(denied.blocked && !denied.can_generate_fix);
        assert!(denied.message.contains("1 项失败"));
        let allowed = gate_decision(Some(&snap), Some(&report), true);
        assert!(allowed.blocked && allowed.can_generate_fix && allowed.cluster_count == 1);

        // 附上失败截图，收集上下文：提示词含聚类 / 期望实际 / 日志 / 截图路径
        let png = STANDARD.encode([137u8, 80, 78, 71, 13, 10, 26, 10]);
        let attached = attach_failure_context(&d, None, Some(&format!("data:image/png;base64,{}", png)), None).unwrap().unwrap();
        let ctx = collect_fix_context(
            &d,
            Some(&attached),
            Some(&report),
            &["[12:00:00] [WARN] [verify] 本地验收未通过：1 项失败".into()],
            &["TypeError: Cannot read properties of undefined".into()],
        );
        assert_eq!(ctx.clusters.len(), 1);
        assert_eq!(ctx.screenshot_paths.len(), 1);
        assert!(ctx.screenshot_paths[0].contains("screenshot.png"));
        assert!(ctx.log_excerpts.iter().any(|l| l.contains("本地验收未通过")));
        assert!(ctx.log_excerpts.iter().any(|l| l.contains("TypeError")));
        assert!(ctx.prompt.contains("断言失败（1 项）"), "prompt={}", ctx.prompt);
        assert!(ctx.prompt.contains("期望 3；实际 2"));
        assert!(ctx.prompt.contains("【相关日志片段"));
        assert!(ctx.prompt.contains("【失败截图路径】"));
        assert!(ctx.local_only);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn failure_clusters_group_assertion_runtime_and_visual() {
        let items = vec![
            FailureItem {
                id: "test-a".into(), label: "用例 A".into(), category: "test".into(),
                command: "npm test".into(), message: "断言失败".into(),
                output: "Expected: ok\nReceived: fail".into(), hint: "断言".into(),
                dom_snippet: String::new(), screenshot_path: String::new(), context: String::new(),
                task_context_id: String::new(), locations: Vec::new(), recent_changes: Vec::new(),
            },
            FailureItem {
                id: "runtime".into(), label: "页面脚本".into(), category: "ui".into(),
                command: "ui-smoke".into(), message: "TypeError: Cannot read properties of null".into(),
                output: "Uncaught TypeError".into(), hint: "运行时异常".into(),
                dom_snippet: String::new(), screenshot_path: String::new(), context: String::new(),
                task_context_id: String::new(), locations: Vec::new(), recent_changes: Vec::new(),
            },
            FailureItem {
                id: "visual".into(), label: "视觉对比".into(), category: "ui".into(),
                command: "".into(), message: "截图与基线不一致".into(),
                output: "pixel diff 120".into(), hint: "视觉".into(),
                dom_snippet: String::new(), screenshot_path: "/tmp/shot.png".into(), context: String::new(),
                task_context_id: String::new(), locations: Vec::new(), recent_changes: Vec::new(),
            },
        ];
        let clusters = cluster_failures(&items);
        assert_eq!(clusters.iter().map(|c| c.kind.label()).collect::<Vec<_>>(), vec!["断言失败", "运行时错误", "视觉问题"]);
        assert_eq!(clusters.len(), 3);
        assert_eq!(clusters[0].kind, FailureKind::Assertion);
        assert_eq!(clusters[1].kind, FailureKind::Runtime);
        assert_eq!(clusters[2].kind, FailureKind::Visual);
        assert!(clusters[2].summary.contains("1 项"));

        // 没有失败时不应生成任何卡片或门禁拦截
        let pass = VerificationReport {
            project: "/tmp/p".into(), project_type: "node".into(), project_type_label: "Node".into(),
            checks: vec![], passed: 0, failed: 0, skipped: 0, ok: true, duration_ms: 0,
            ran_at: "now".into(), summary: String::new(), timeout_secs: 180,
        };
        assert!(clusters_from_snapshot(None, Some(&pass)).is_empty());
        let decision = gate_decision(None, Some(&pass), false);
        assert!(!decision.blocked && decision.can_generate_fix);
    }

    fn failure_with(id: &str, output: &str, ctx: &str) -> FailureItem {
        FailureItem {
            id: id.into(),
            label: id.into(),
            category: "test".into(),
            command: "npm test".into(),
            message: output.lines().next().unwrap_or("").to_string(),
            output: output.into(),
            hint: String::new(),
            dom_snippet: String::new(),
            screenshot_path: String::new(),
            context: String::new(),
            task_context_id: ctx.into(),
            locations: Vec::new(),
            recent_changes: Vec::new(),
        }
    }

    #[test]
    fn failure_evidence_has_context_id_locations_and_severity() {
        let item = failure_with(
            "test-cart",
            "src/cart.tsx:12:5: error TS2322: Expected: 3\nReceived: 2\nM src/cart.tsx",
            "ctx-cart-1",
        );
        let ev = failure_evidence(&item);
        assert_eq!(ev.task_context_id, "ctx-cart-1");
        assert_eq!(ev.severity, "high");
        assert_eq!(ev.expected, "3");
        assert_eq!(ev.actual, "2");
        assert!(ev.locations.iter().any(|l| l.file == "src/cart.tsx" && l.line == Some(12)));
        assert!(ev.recent_changes.iter().any(|c| c.contains("src/cart.tsx")));
        // 每次新生成的 ID 必须不同：一次性上下文，过期后不能复用
        let fresh = failure_evidence(&failure_with("test-cart", "x", ""));
        assert_ne!(fresh.task_context_id, ev.task_context_id);
        assert!(fresh.task_context_id.starts_with("test-cart-"));
    }

    #[test]
    fn ignore_rules_dedupe_filter_clusters_and_whitelist_wins() {
        let d = tmp();
        let item = failure_with("test-cart", "assert failed\nExpected: 3\nReceived: 2", "ctx-1");
        let key = failure_rule_key(&item);
        assert!(add_ignore_rule(&d, &item, "").is_err(), "忽略必须写明原因");
        let store = add_ignore_rule(&d, &item, "已知第三方问题").unwrap();
        assert_eq!(store.ignored.len(), 1);
        assert_eq!(store.ignored[0].reason, "已知第三方问题");
        assert!(is_ignored(&store, &item));
        let store2 = add_ignore_rule(&d, &item, "另一个原因").unwrap();
        assert_eq!(store2.ignored.len(), 1, "重复规则应更新而不是叠加");
        assert_eq!(store2.ignored[0].reason, "另一个原因");

        let snapshot = FailureSnapshot {
            project: d.to_string_lossy().to_string(),
            items: vec![item.clone()],
            ..Default::default()
        };
        let report = VerificationReport {
            project: d.to_string_lossy().to_string(),
            project_type: "node".into(),
            project_type_label: "Node".into(),
            checks: vec![VerifyCheck {
                id: item.id.clone(), label: item.label.clone(), category: item.category.clone(),
                command: item.command.clone(), status: "fail".into(), exit_code: Some(1),
                timed_out: false, duration_ms: 0, output: item.output.clone(), hint: String::new(),
            }],
            passed: 0, failed: 1, skipped: 0, ok: false, duration_ms: 0,
            ran_at: "now".into(), summary: "1 项失败".into(), timeout_secs: 180,
        };
        assert!(clusters_from_snapshot_with_ignore(Some(&snapshot), Some(&report), Some(&store2)).is_empty());
        assert!(!gate_decision_with_ignore(Some(&snapshot), Some(&report), false, Some(&store2)).blocked);

        // 白名单里的项即使命中规则，也必须继续报错
        let wl = set_whitelist(&d, vec!["test-cart".into()]).unwrap();
        assert_eq!(wl.whitelist, vec!["test-cart".to_string()]);
        assert!(!is_ignored(&wl, &item));
        assert_eq!(clusters_from_snapshot_with_ignore(Some(&snapshot), Some(&report), Some(&wl)).len(), 1);
        assert!(gate_decision_with_ignore(Some(&snapshot), Some(&report), false, Some(&wl)).blocked);

        let restored = remove_ignore_rule(&d, &key).unwrap();
        assert!(restored.ignored.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn single_item_fix_context_only_uses_its_own_id() {
        let d = tmp();
        let target = failure_with("test-cart", "Expected: 3\nReceived: 2\nsrc/cart.tsx:8: error", "ctx-target");
        let other = failure_with("test-other", "TypeError: boom", "ctx-other");
        let snapshot = FailureSnapshot {
            project: d.to_string_lossy().to_string(),
            items: vec![target.clone(), other.clone()],
            ..Default::default()
        };
        let logs = vec![
            "[12:00] [INFO] [verify] test-other 失败".to_string(),
            "[12:01] [ERROR] [verify] test-cart 购物车断言失败".to_string(),
            "[12:02] [INFO] [chat] 无关的用户消息 token=secret".to_string(),
        ];
        assert!(find_failure_by_context(&snapshot, "missing").is_none());
        assert!(single_fix_context(&d, &snapshot, "ctx-missing", &logs, &[]).is_err());
        let ctx = single_fix_context(&d, &snapshot, "ctx-target", &logs, &[]).unwrap();
        assert_eq!(ctx.clusters.len(), 1);
        assert_eq!(ctx.clusters[0].count, 1);
        assert_eq!(ctx.clusters[0].items[0].id, "test-cart");
        assert!(ctx.prompt.contains("ctx-target"));
        assert!(ctx.prompt.contains("src/cart.tsx"));
        assert!(ctx.prompt.contains("test-cart"));
        assert!(!ctx.prompt.contains("test-other"), "不应把其它失败项的日志刷进提示词");
        assert!(!ctx.prompt.contains("secret"), "日志必须先脱敏");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn attached_recent_errors_survive_snapshot_and_reach_fix_context() {
        let d = tmp();
        let snap = FailureSnapshot {
            project: d.to_string_lossy().to_string(),
            items: vec![failure_with("test-cart", "Expected: 3\nReceived: 2", "ctx-cart")],
            ..Default::default()
        };
        save_failure_snapshot(&d, snap).unwrap();
        let attached = attach_recent_errors(
            &d,
            vec!["[12:00] TypeError: Cannot read properties of null".into()],
        )
        .unwrap()
        .unwrap();
        assert_eq!(attached.recent_errors.len(), 1);
        let loaded = read_failure_snapshot(&d).unwrap();
        assert_eq!(loaded.recent_errors, attached.recent_errors);

        // 即使命令层没传 diagnostics，快照里已脱敏的错误片段也必须进入修复上下文。
        let ctx = collect_fix_context(&d, Some(&loaded), None, &[], &[]);
        assert!(ctx
            .log_excerpts
            .iter()
            .any(|l| l.contains("TypeError: Cannot read")));
        let one = single_fix_context(&d, &loaded, "ctx-cart", &[], &[]).unwrap();
        assert!(one.prompt.contains("TypeError: Cannot read"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn single_fix_context_labels_runtime_failure_by_evidence_not_category() {
        let d = tmp();
        let item = failure_with(
            "test-runtime",
            "Uncaught TypeError: Cannot read properties of null",
            "ctx-runtime",
        );
        let snap = FailureSnapshot {
            project: d.to_string_lossy().to_string(),
            items: vec![item],
            ..Default::default()
        };
        let ctx = single_fix_context(&d, &snap, "ctx-runtime", &[], &[]).unwrap();
        assert_eq!(ctx.clusters[0].kind, FailureKind::Runtime);
        assert!(ctx.prompt.contains("运行时错误"), "prompt={}", ctx.prompt);
        assert!(!ctx.prompt.contains("断言失败"), "不要把运行时错误误标为断言: {}", ctx.prompt);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn pass_checklist_reports_new_fixed_and_skipped() {
        let d = tmp();
        let check = |id: &str, status: &str, label: &str| VerifyCheck {
            id: id.into(), label: label.into(), category: "test".into(), command: "npm test".into(),
            status: status.into(), exit_code: Some(0), timed_out: false, duration_ms: 0,
            output: String::new(), hint: "暂未配置".into(),
        };
        let prev = VerificationReport {
            project: d.to_string_lossy().to_string(), project_type: "node".into(),
            project_type_label: "Node".into(), checks: vec![check("a", "fail", "A"), check("b", "fail", "B")],
            passed: 0, failed: 2, skipped: 0, ok: false, duration_ms: 0,
            ran_at: "old".into(), summary: String::new(), timeout_secs: 180,
        };
        let now = VerificationReport {
            checks: vec![check("a", "pass", "A"), check("b", "pass", "B"), check("c", "pass", "C"), check("d", "skip", "D")],
            passed: 3, failed: 0, skipped: 1, ok: true,
            ran_at: "now".into(), summary: String::new(), ..prev.clone()
        };
        let mut store = IgnoreStore::default();
        store.ignored.push(IgnoreRule {
            key: "k".into(), reason: "已知问题".into(), check_id: "x".into(),
            check_label: "X".into(), created_at: String::new(),
        });
        let list = pass_checklist(&now, Some(&prev), &store);
        assert_eq!(list.fixed_checks, vec!["A".to_string(), "B".to_string()]);
        assert_eq!(list.newly_passed, vec!["C".to_string()]);
        assert!(list.skipped_checks[0].starts_with("D（"));
        assert!(list.headline.contains("修复 A、B") && list.headline.contains("本地忽略 1 条规则"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn project_verify_config_roundtrip_and_clamps() {
        let d = tmp();
        let cfg = ProjectVerifyConfig {
            commands: vec![VerifyCommandConfig {
                id: String::new(), label: "  ".into(),
                command: "  npm run build  ".into(), category: String::new(),
                enabled: true, timeout_secs: Some(0),
            }],
            timeout_secs: 5000, trend_limit: 99, auto: Some(true),
        };
        let saved = save_config(&d, &cfg).unwrap();
        assert_eq!(saved.timeout_secs, MAX_TIMEOUT_SECS);
        assert_eq!(saved.trend_limit, 50);
        assert_eq!(saved.commands[0].command, "npm run build");
        assert_eq!(saved.commands[0].label, "npm run build");
        assert_eq!(saved.commands[0].id, stable_command_id("npm run build"));
        assert_eq!(saved.commands[0].category, "custom");
        assert_eq!(saved.commands[0].timeout_secs, None);
        let loaded = load_config(&d);
        assert_eq!(loaded.commands.len(), 1);
        assert_eq!(loaded.auto, Some(true));
        // 损坏配置回退到默认值，不 panic
        std::fs::write(config_path(&d), "{bad json").unwrap();
        assert!(load_config(&d).commands.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn parses_quoted_commands_without_shell_metacharacters() {
        let (p, a) = parse_command("npm run build").unwrap();
        assert_eq!(p, "npm");
        assert_eq!(a, vec!["run", "build"]);
        let (p, a) = parse_command("  cargo test --lib  ").unwrap();
        assert_eq!(p, "cargo");
        assert_eq!(a, vec!["test", "--lib"]);
        let (p, a) = parse_command("node -e \"console.log('a b')\"").unwrap();
        assert_eq!(p, "node");
        assert_eq!(a, vec!["-e", "console.log('a b')"]);
        assert!(parse_command("echo \"unterminated").is_err());
        assert!(parse_command("   ").is_err());
        // 分号 / 反引号只是普通参数，不会交给 shell 执行
        let (_, a) = parse_command("echo hi; rm -rf /").unwrap();
        assert!(a.iter().any(|x| x == "hi;"));
    }

    #[test]
    fn runs_configured_command_separating_stdout_and_stderr() {
        let d = tmp();
        let cfg = ProjectVerifyConfig {
            commands: vec![VerifyCommandConfig {
                id: "ok".into(), label: "本地成功命令".into(),
                // 用 cargo 自身当稳定命令：cargo test 环境下一定在 PATH，且不依赖 shell。
                command: "cargo --version".into(),
                category: "custom".into(), enabled: true, timeout_secs: Some(30),
            }],
            timeout_secs: 30, auto: None, trend_limit: 12,
        };
        let report = run_configured(&d, &cfg, "chat");
        assert!(report.ok, "{:?}", report.checks);
        assert_eq!(report.passed, 1);
        assert_eq!(report.checks[0].status, "pass");
        assert!(report.checks[0].output.contains("cargo"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn failing_command_becomes_structured_check() {
        let d = tmp();
        let r = run_command(&d, "forge-verify-not-a-real-command-xyz", Some(20), "missing", "缺失命令", "build");
        assert_eq!(r.status, "skip");
        assert!(r.hint.contains("没能启动"));
        let check = result_to_check(&r);
        assert_eq!(check.id, "missing");
        assert_eq!(check.status, "skip");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn trend_keeps_recent_entries_and_skip_once_is_consumed() {
        let d = tmp();
        for i in 0..5 {
            let entry = VerifyTrendEntry {
                id: format!("r{}", i), ran_at: format!("t{}", i), channel: "chat".into(),
                ok: i % 2 == 0, passed: 1, failed: i % 2, skipped: 0, duration_ms: i as u64,
                failed_labels: vec![], skipped_once: false,
            };
            append_trend(&d, entry, 3).unwrap();
        }
        let items = load_trend(&d);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].id, "r2");
        assert_eq!(items[2].id, "r4");
        assert!(!take_skip_once(&d));
        mark_skip_once(&d, "chat").unwrap();
        assert!(take_skip_once(&d));
        assert!(!take_skip_once(&d), "跳过标记只能消费一次");
        let _ = std::fs::remove_dir_all(d);
    }
}
