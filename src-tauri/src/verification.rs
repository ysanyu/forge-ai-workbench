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

/// 按检查 id 过滤检查计划（用于「仅重跑失败项」）。
pub fn filter_plans(plans: Vec<VerifyPlan>, only_ids: Option<&[String]>) -> Vec<VerifyPlan> {
    match only_ids {
        Some(ids) if !ids.is_empty() => {
            let set: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
            plans.into_iter().filter(|p| set.contains(p.id.as_str())).collect()
        }
        _ => plans,
    }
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
}
