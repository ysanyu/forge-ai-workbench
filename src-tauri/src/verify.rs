//! 非小游戏项目的确定性验收：静态检查 + 构建 / 语法检查。
//!
//! 与 `prototype::verify_preview` 的思路一致：先做工具能确定判定的检查，
//! 失败时把具体问题交给 Claude 按验收清单自动修复（最多 2 轮），
//! 而不是把「看起来能跑」当成交付。

use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_SCAN_FILES: usize = 400;
const MAX_OUTPUT_CHARS: usize = 1600;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VerifyCheck {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub ok: bool,
    pub kind: String,
    pub kind_label: String,
    pub checks: Vec<VerifyCheck>,
    pub issues: Vec<String>,
    pub warnings: Vec<String>,
    pub build_attempted: bool,
    pub build_command: String,
    pub verified_at: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyFixResult {
    pub report: VerifyReport,
    pub summary: String,
    pub rounds: u32,
}

struct Collector {
    checks: Vec<VerifyCheck>,
    issues: Vec<String>,
    warnings: Vec<String>,
    build_attempted: bool,
    build_command: String,
}

impl Collector {
    fn new() -> Self {
        Self {
            checks: Vec::new(),
            issues: Vec::new(),
            warnings: Vec::new(),
            build_attempted: false,
            build_command: String::new(),
        }
    }

    fn pass(&mut self, id: &str, label: &str, detail: impl Into<String>) {
        self.checks.push(VerifyCheck {
            id: id.to_string(),
            label: label.to_string(),
            ok: true,
            detail: detail.into(),
        });
    }

    fn fail(&mut self, id: &str, label: &str, detail: impl Into<String>) {
        let detail = detail.into();
        self.issues.push(format!("【{}】{}", label, detail));
        self.checks.push(VerifyCheck {
            id: id.to_string(),
            label: label.to_string(),
            ok: false,
            detail,
        });
    }

    fn warn(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        if !self.warnings.contains(&msg) && !msg.trim().is_empty() {
            self.warnings.push(msg);
        }
    }
}

pub(crate) struct RunResult {
    pub(crate) ok: bool,
    pub(crate) timed_out: bool,
    pub(crate) output: String,
}

/// 执行确定性验收。小游戏不走这里（按玩法设计卡验收）。
pub fn run(project: &Path) -> Result<VerifyReport, String> {
    let started = Instant::now();
    let dir = fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    let meta = crate::generator::read_meta(&dir)
        .ok_or_else(|| "不是 Forge 项目（缺 .forge/project.json），无法验收".to_string())?;
    let kind = crate::generator::normalize_kind(&meta.kind);
    if kind == crate::generator::KIND_MINIGAME {
        return Err(
            "小游戏项目请在「玩法」页按玩法设计卡验收；项目构建验收只用于 PC / 移动端 / 小程序 / uni-app 项目。"
                .to_string(),
        );
    }
    let mut c = Collector::new();
    check_gitignore(&dir, &mut c);
    match kind {
        crate::generator::KIND_MINIPROGRAM => check_miniprogram(&dir, &mut c),
        crate::generator::KIND_UNIAPP => check_uniapp(&dir, &mut c),
        _ => check_web(&dir, kind, &meta.frontend, &mut c),
    }
    let backend = meta.backend.trim();
    if !backend.is_empty() && backend != "none" {
        check_backend(&dir, backend, &mut c);
    }
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    Ok(VerifyReport {
        ok: c.issues.is_empty(),
        kind: kind.to_string(),
        kind_label: crate::generator::kind_label(kind).to_string(),
        checks: c.checks,
        issues: c.issues,
        warnings: c.warnings,
        build_attempted: c.build_attempted,
        build_command: c.build_command,
        verified_at: now,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// 最近一次验收报告落盘到 `.forge/verify/latest.json`（随 `.forge/` 忽略）。
pub fn save_last_report(dir: &Path, report: &VerifyReport) -> Result<(), String> {
    let folder = dir.join(".forge/verify");
    fs::create_dir_all(&folder).map_err(|e| format!("创建验收目录失败: {}", e))?;
    let json = serde_json::to_string_pretty(report).map_err(|e| e.to_string())?;
    fs::write(folder.join("latest.json"), json).map_err(|e| format!("保存验收报告失败: {}", e))
}

/// 自动修复提示词：把验收问题、项目选型和轮次约束一起交给 Claude。
pub fn fix_prompt(
    meta: &crate::generator::ProjectMeta,
    report: &VerifyReport,
    round: u32,
    max_rounds: u32,
) -> String {
    let issues = if report.issues.is_empty() {
        "（没有阻断问题）".to_string()
    } else {
        report
            .issues
            .iter()
            .map(|x| format!("- {}", x))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let warnings = if report.warnings.is_empty() {
        "（无）".to_string()
    } else {
        report
            .warnings
            .iter()
            .map(|x| format!("- {}", x))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let checks = report
        .checks
        .iter()
        .map(|c| {
            format!(
                "- [{}] {}：{}",
                if c.ok { "通过" } else { "未通过" },
                c.label,
                c.detail
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "项目自动验收没有通过。请按下面的验收问题修复项目，让下一轮验收通过。\n\n\
【项目】{name}（{kind}）｜前端：{frontend}｜后端：{backend}\n\
【自动修复轮次】第 {round}/{max_rounds} 轮\n\
【最近一次验收命令】{build_cmd}\n\n\
【必须修复的验收问题】\n{issues}\n\n\
【提醒 / 警告】\n{warnings}\n\n\
【全部检查项】\n{checks}\n\n\
【修复要求】\n\
- 优先修复阻断构建 / 语法 / 页面文件缺失的问题；构建失败时先运行对应命令定位真实报错再改代码。\n\
- 只修复问题本身，不要改变项目类型、框架、后端技术栈与目录结构约定；不要删除已有业务功能。\n\
- 不要通过删除页面、路由、脚本、依赖或检查文件来「伪造通过」。\n\
- 不得把令牌 / 密码写进代码或提交到仓库，配置项走环境变量。\n\
- 修复完成后用一两句话说明改了哪些文件、具体怎么修的；不要声称已通过，最终以实际验收结果为准。\n",
        name = meta.name,
        kind = crate::generator::kind_label(&meta.kind),
        frontend = meta.frontend,
        backend = meta.backend,
        build_cmd = if report.build_command.is_empty() {
            "（无）"
        } else {
            &report.build_command
        },
    )
}

// ---------------- 公共检查 ----------------

fn check_gitignore(dir: &Path, c: &mut Collector) {
    let path = dir.join(".gitignore");
    let content = fs::read_to_string(&path).unwrap_or_default();
    if !path.is_file() {
        c.fail(
            "gitignore",
            "Git 忽略规则",
            "缺少 `.gitignore`：需忽略 `.forge/`、`node_modules/`、`dist/`、`.env` 等，避免令牌 / 日志 / 依赖进仓库",
        );
        return;
    }
    let has_forge = content
        .lines()
        .any(|l| l.trim().trim_end_matches('/') == ".forge");
    if has_forge {
        c.pass("gitignore", "Git 忽略规则", ".gitignore 存在且已忽略 .forge/");
    } else {
        c.fail(
            "gitignore",
            "Git 忽略规则",
            "`.gitignore` 缺少 `.forge/`：会话 / 日志 / 令牌配置不能进仓库",
        );
    }
    let has_env = content.lines().any(|l| {
        let t = l.trim().trim_end_matches('/');
        t == ".env" || t == ".env*" || t == ".env.local"
    });
    if !has_env {
        c.warn(".gitignore 建议补充忽略 `.env` / `.env.local`，避免本地密钥进仓库");
    }
}

fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("无法读取：{}", e))?;
    serde_json::from_str(&text).map_err(|e| {
        format!(
            "JSON 格式错误（第 {} 行第 {} 列）：{}",
            e.line(),
            e.column(),
            e
        )
    })
}

pub(crate) fn package_manager(dir: &Path) -> &'static str {
    if dir.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if dir.join("yarn.lock").is_file() {
        "yarn"
    } else if dir.join("bun.lockb").is_file() || dir.join("bun.lock").is_file() {
        "bun"
    } else {
        "npm"
    }
}

pub(crate) fn find_program(name: &str) -> Option<PathBuf> {
    if let Ok(p) = which::which(name) {
        return Some(p);
    }
    let exts: &[&str] = if cfg!(windows) {
        &["exe", "cmd", "bat"]
    } else {
        &[""]
    };
    let mut dirs = crate::path_ext::candidate_dirs();
    if let Some(paths) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&paths));
    }
    for dir in dirs {
        for ext in exts {
            let file = if ext.is_empty() {
                name.to_string()
            } else {
                format!("{}.{}", name, ext)
            };
            let p = dir.join(file);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    crate::path_ext::candidate_paths(name).into_iter().next()
}

fn build_command(program: &Path, args: &[String]) -> Command {
    #[cfg(windows)]
    {
        let ext = program
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext == "cmd" || ext == "bat" {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(program);
            c.args(args);
            return c;
        }
    }
    let mut c = Command::new(program);
    c.args(args);
    c
}

pub(crate) fn run_capture(cwd: &Path, program: &Path, args: &[String], timeout: Duration) -> RunResult {
    let id = uuid::Uuid::new_v4();
    let tmp = std::env::temp_dir();
    let out_path = tmp.join(format!("forge-verify-{}.out", id));
    let err_path = tmp.join(format!("forge-verify-{}.err", id));
    let out_file = match fs::File::create(&out_path) {
        Ok(f) => f,
        Err(e) => {
            return RunResult {
                ok: false,
                timed_out: false,
                output: format!("无法创建临时文件: {}", e),
            }
        }
    };
    let err_file = match fs::File::create(&err_path) {
        Ok(f) => f,
        Err(e) => {
            let _ = fs::remove_file(&out_path);
            return RunResult {
                ok: false,
                timed_out: false,
                output: format!("无法创建临时文件: {}", e),
            };
        }
    };
    let mut cmd = build_command(program, args);
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    cmd.env("CI", "true").env("NO_COLOR", "1");
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&out_path);
            let _ = fs::remove_file(&err_path);
            return RunResult {
                ok: false,
                timed_out: false,
                output: format!("无法启动 `{}`: {}", program.display(), e),
            };
        }
    };
    let started = Instant::now();
    let mut timed_out = false;
    let mut wait_err = String::new();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {
                if started.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => {
                wait_err = format!("等待进程失败: {}", e);
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let out_raw = fs::read(&out_path).unwrap_or_default();
    let err_raw = fs::read(&err_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&err_path);
    let mut text = String::from_utf8_lossy(&out_raw).to_string();
    let err_text = String::from_utf8_lossy(&err_raw).to_string();
    let err_trim = err_text.trim();
    if !err_trim.is_empty() {
        if !text.trim().is_empty() {
            text.push('\n');
        }
        text.push_str(err_trim);
    }
    if !wait_err.is_empty() {
        if !text.trim().is_empty() {
            text.push('\n');
        }
        text.push_str(&wait_err);
    }
    RunResult {
        ok: ok && !timed_out,
        timed_out,
        output: text,
    }
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub(crate) fn output_tail(s: &str) -> String {
    let clean = strip_ansi(s);
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return "命令没有输出".to_string();
    }
    let count = trimmed.chars().count();
    if count <= MAX_OUTPUT_CHARS {
        trimmed.to_string()
    } else {
        let tail: String = trimmed.chars().skip(count - MAX_OUTPUT_CHARS).collect();
        format!("…{}", tail)
    }
}

fn fmt_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{} B", n)
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / 1024.0 / 1024.0)
    }
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn collect_files(root: &Path, exts: &[&str], extra_skip: &[&str]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if !root.is_dir() {
        return out;
    }
    let base_skip = [
        ".git",
        ".forge",
        "node_modules",
        "dist",
        "build",
        "coverage",
        "target",
        "__pycache__",
        ".venv",
        "venv",
        ".next",
        ".nuxt",
        "vendor",
        "miniprogram_npm",
        ".idea",
        ".cache",
    ];
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        if out.len() >= MAX_SCAN_FILES {
            break;
        }
        let Ok(rd) = fs::read_dir(&d) else {
            continue;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for ent in entries {
            if out.len() >= MAX_SCAN_FILES {
                break;
            }
            let path = ent.path();
            let Ok(ft) = ent.file_type() else {
                continue;
            };
            let name = ent.file_name().to_string_lossy().to_string();
            if ft.is_dir() {
                if base_skip.contains(&name.as_str()) || extra_skip.contains(&name.as_str()) {
                    continue;
                }
                stack.push(path);
            } else if ft.is_file() {
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    let ext = ext.to_lowercase();
                    if exts.iter().any(|x| x.eq_ignore_ascii_case(&ext)) {
                        out.push(path);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

fn first_line(s: &str) -> String {
    for line in s.lines() {
        let t = strip_ansi(line);
        let t = t.trim();
        if !t.is_empty() {
            return t.chars().take(180).collect();
        }
    }
    "未知错误".to_string()
}

// ---------------- PC / 移动端 Web ----------------

fn check_web(dir: &Path, kind: &str, _frontend: &str, c: &mut Collector) {
    let fdir = dir.join("frontend");
    if !fdir.is_dir() {
        c.fail(
            "frontend-dir",
            "前端目录",
            "缺少 `frontend/` 目录，无法构建或启动前端",
        );
        return;
    }
    let pkg_path = fdir.join("package.json");
    let pkg = match read_json(&pkg_path) {
        Ok(v) => v,
        Err(e) => {
            if pkg_path.is_file() {
                c.fail(
                    "package-json",
                    "package.json",
                    format!("`frontend/package.json` 无法解析：{}", e),
                );
            } else {
                c.fail("package-json", "package.json", "缺少 `frontend/package.json`");
            }
            return;
        }
    };
    let index_path = fdir.join("index.html");
    match fs::read_to_string(&index_path) {
        Ok(html) => {
            if kind == crate::generator::KIND_MOBILE {
                let lower = html.to_lowercase();
                let has_viewport = lower.contains("name=\"viewport\"")
                    || lower.contains("name='viewport'");
                if !has_viewport || !lower.contains("width=device-width") {
                    c.fail(
                        "mobile-viewport",
                        "移动端视口",
                        "`frontend/index.html` 缺少移动端 viewport（需包含 `width=device-width, initial-scale=1`）",
                    );
                } else {
                    c.pass(
                        "mobile-viewport",
                        "移动端视口",
                        "index.html 已设置 width=device-width 视口",
                    );
                }
            } else {
                c.pass("index-html", "入口页面", "frontend/index.html 存在");
            }
        }
        Err(_) => c.fail(
            "index-html",
            "入口页面",
            "缺少 `frontend/index.html`，前端无法启动",
        ),
    }
    let src_files = collect_files(
        &fdir.join("src"),
        &["js", "jsx", "ts", "tsx", "vue", "css", "scss", "sass", "html"],
        &[],
    );
    if src_files.is_empty() {
        c.fail(
            "frontend-src",
            "前端源码",
            "`frontend/src/` 下没有源码文件（.js / .jsx / .ts / .tsx / .vue）",
        );
    } else {
        c.pass(
            "frontend-src",
            "前端源码",
            format!("frontend/src/ 共 {} 个源码文件", src_files.len()),
        );
    }
    let build_script = pkg
        .pointer("/scripts/build")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if build_script.is_none() {
        c.fail(
            "build-script",
            "构建脚本",
            "`frontend/package.json` 缺少 `scripts.build`，无法执行构建验收",
        );
        return;
    }
    let manager = package_manager(&fdir);
    c.build_command = format!("{} run build", manager);
    let Some(bin) = find_program(manager) else {
        c.warn(format!(
            "未找到 `{}`，已跳过依赖安装与构建验收（安装 Node.js 后重新验收）",
            manager
        ));
        c.pass(
            "build",
            "前端构建",
            format!("未找到 {}，跳过依赖安装与构建", manager),
        );
        return;
    };
    if !fdir.join("node_modules").is_dir() {
        let args: Vec<String> = match manager {
            "pnpm" => vec!["install".into(), "--reporter=append-only".into()],
            "npm" => vec!["install".into(), "--no-audit".into(), "--no-fund".into()],
            _ => vec!["install".into()],
        };
        let label = format!("{} install", manager);
        let res = run_capture(&fdir, &bin, &args, Duration::from_secs(240));
        c.build_attempted = true;
        if !res.ok {
            let reason = if res.timed_out {
                format!("`{}` 超过 240 秒未完成，已中止", label)
            } else {
                format!("`{}` 失败：{}", label, output_tail(&res.output))
            };
            c.fail("install-deps", "安装前端依赖", reason);
            return;
        }
        c.pass("install-deps", "安装前端依赖", format!("{} 执行成功", label));
    }
    c.build_attempted = true;
    let res = run_capture(
        &fdir,
        &bin,
        &["run".into(), "build".into()],
        Duration::from_secs(180),
    );
    if !res.ok {
        let reason = if res.timed_out {
            format!("`{}` 超过 180 秒未完成，已中止", c.build_command)
        } else {
            format!(
                "`{}` 失败：{}",
                c.build_command,
                output_tail(&res.output)
            )
        };
        c.fail("build", "前端构建", reason);
        return;
    }
    let dist_index = fdir.join("dist/index.html");
    let dist_len = dist_index.metadata().map(|m| m.len()).unwrap_or(0);
    if dist_len > 0 {
        c.pass(
            "build",
            "前端构建",
            format!(
                "{} 通过，产物 frontend/dist/index.html（{}）",
                c.build_command,
                fmt_bytes(dist_len)
            ),
        );
    } else if fdir.join("dist").is_dir() {
        c.pass(
            "build",
            "前端构建",
            format!(
                "{} 通过，已生成 frontend/dist/（未发现 dist/index.html，请确认构建产物路径）",
                c.build_command
            ),
        );
        c.warn("构建通过但未发现 frontend/dist/index.html，请确认构建产物路径是否为 dist/");
    } else {
        c.fail(
            "build",
            "前端构建",
            format!(
                "{} 返回成功，但未找到 frontend/ 下的 dist/ 产物，构建可能没有真正产出",
                c.build_command
            ),
        );
    }
}

// ---------------- 微信小程序 ----------------

const BROWSER_APIS: &[&str] = &[
    "document.",
    "window.",
    "localStorage",
    "sessionStorage",
    "navigator.",
];

const HTML_ONLY_TAGS: &[&str] = &[
    "div", "span", "p", "ul", "ol", "li", "a", "h1", "h2", "h3", "h4", "h5", "h6", "img", "table",
    "tr", "td", "select",
];

fn line_has_html_tag(line: &str, tag: &str) -> bool {
    let needle = format!("<{}", tag);
    let mut rest = line;
    while let Some(idx) = rest.find(&needle) {
        let after = &rest[idx + needle.len()..];
        if after.is_empty()
            || after.starts_with(' ')
            || after.starts_with('\t')
            || after.starts_with('>')
            || after.starts_with('/')
            || after.starts_with('\r')
            || after.starts_with('\n')
        {
            return true;
        }
        rest = after;
    }
    false
}

fn check_miniprogram(dir: &Path, c: &mut Collector) {
    let root = dir.join("miniprogram");
    if !root.is_dir() {
        c.fail(
            "miniprogram-dir",
            "小程序目录",
            "缺少 `miniprogram/` 目录，微信开发者工具无法打开项目",
        );
        return;
    }
    match read_json(&root.join("project.config.json")) {
        Ok(v) => {
            let appid = v
                .get("appid")
                .and_then(|x| x.as_str())
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            if appid.is_empty() || appid == "touristappid" {
                c.pass(
                    "project-config",
                    "project.config.json",
                    "可解析（当前为测试号 touristappid，发布前替换为真实 AppID）",
                );
            } else {
                c.pass("project-config", "project.config.json", "config 可解析");
            }
        }
        Err(e) => {
            if root.join("project.config.json").is_file() {
                c.fail(
                    "project-config",
                    "project.config.json",
                    format!("无法解析：{}", e),
                );
            } else {
                c.fail(
                    "project-config",
                    "project.config.json",
                    "缺少 `miniprogram/project.config.json`",
                );
            }
        }
    }
    let app = match read_json(&root.join("app.json")) {
        Ok(v) => v,
        Err(e) => {
            c.fail("app-json", "app.json", format!("`miniprogram/app.json` 无法解析：{}", e));
            return;
        }
    };
    let pages: Vec<String> = app
        .get("pages")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.trim().trim_start_matches('/').to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if pages.is_empty() {
        c.fail(
            "app-pages",
            "页面登记",
            "`miniprogram/app.json` 的 `pages` 为空或缺失，至少需要登记一个页面",
        );
        return;
    }
    let page_set: BTreeSet<String> = pages.iter().cloned().collect();
    let mut missing = Vec::new();
    let mut missing_extra = Vec::new();
    for page in &pages {
        let base = root.join(page);
        for ext in ["js", "wxml"] {
            if !base.with_extension(ext).is_file() {
                missing.push(format!("{}.{}", page, ext));
            }
        }
        for ext in ["json", "wxss"] {
            if !base.with_extension(ext).is_file() {
                missing_extra.push(format!("{}.{}", page, ext));
            }
        }
    }
    if missing.is_empty() {
        c.pass(
            "app-pages",
            "页面登记",
            format!("app.json 共登记 {} 个页面，页面文件齐全", pages.len()),
        );
    } else {
        c.fail(
            "app-pages",
            "页面登记",
            format!(
                "app.json 登记了但缺少页面文件：{}",
                missing.join("、")
            ),
        );
    }
    if !missing_extra.is_empty() {
        c.warn(format!(
            "以下页面缺少 .json / .wxss 文件（建议补齐）：{}",
            missing_extra.join("、")
        ));
    }
    if let Some(list) = app
        .pointer("/tabBar/list")
        .and_then(|v| v.as_array())
    {
        let bad: Vec<String> = list
            .iter()
            .filter_map(|item| item.get("pagePath").and_then(|x| x.as_str()))
            .map(|s| s.trim().trim_start_matches('/').to_string())
            .filter(|s| !s.is_empty() && !page_set.contains(s))
            .collect();
        if bad.is_empty() {
            c.pass("tabbar", "tabBar 配置", "tabBar 页面都已登记在 pages 中");
        } else {
            c.fail(
                "tabbar",
                "tabBar 配置",
                format!("tabBar 里的页面未登记在 app.json pages 中：{}", bad.join("、")),
            );
        }
    }
    if let Some(loc) = app.get("sitemapLocation").and_then(|x| x.as_str()) {
        if !loc.trim().is_empty() && !root.join(loc.trim()).is_file() {
            c.fail(
                "sitemap",
                "sitemap",
                format!("app.json 指向的 sitemap 文件不存在：{}", loc),
            );
        }
    }
    if !root.join("app.js").is_file() {
        c.fail("app-js", "app.js", "缺少 `miniprogram/app.js`");
    }
    // JSON 全部可解析
    let json_files = collect_files(&root, &["json"], &[]);
    let mut bad_json = Vec::new();
    for f in &json_files {
        if let Err(e) = read_json(f) {
            bad_json.push(format!("{}（{}）", rel(&root, f), e));
        }
    }
    if bad_json.is_empty() {
        c.pass(
            "mini-json",
            "JSON 语法",
            format!("{} 个 JSON 文件格式正确", json_files.len()),
        );
    } else {
        c.fail(
            "mini-json",
            "JSON 语法",
            format!("存在无法解析的 JSON：{}", bad_json.join("；")),
        );
    }
    let js_files = collect_files(&root, &["js"], &[]);
    // JS 语法：node --check
    if let Some(node) = find_program("node") {
        let mut bad_js = Vec::new();
        for f in &js_files {
            let r = run_capture(
                &root,
                &node,
                &["--check".into(), f.to_string_lossy().to_string()],
                Duration::from_secs(15),
            );
            if !r.ok {
                bad_js.push(format!(
                    "{}（{}）",
                    rel(&root, f),
                    first_line(&r.output)
                ));
            }
        }
        if bad_js.is_empty() {
            c.pass(
                "mini-js",
                "JS 语法检查",
                format!("{} 个 JS 文件通过 node --check", js_files.len()),
            );
        } else {
            c.fail(
                "mini-js",
                "JS 语法检查",
                format!("JS 语法错误：{}", bad_js.join("；")),
            );
        }
    } else {
        c.warn("未找到 Node.js，已跳过小程序 JS 语法检查");
    }
    // 浏览器 API 扫描
    let mut api_hits = Vec::new();
    for f in &js_files {
        let Ok(text) = fs::read_to_string(f) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//")
                || trimmed.starts_with('*')
                || trimmed.starts_with("/*")
            {
                continue;
            }
            let code = line.split("//").next().unwrap_or(line);
            for api in BROWSER_APIS {
                if code.contains(api) {
                    api_hits.push(format!(
                        "{}:{} 使用了浏览器 API `{}`（请改用 wx.* / this.setData）",
                        rel(&root, f),
                        i + 1,
                        api
                    ));
                    break;
                }
            }
            if api_hits.len() >= 8 {
                break;
            }
        }
    }
    if api_hits.is_empty() {
        c.pass("mini-api", "小程序 API 检查", "未发现浏览器 DOM/BOM API");
    } else {
        c.fail(
            "mini-api",
            "小程序 API 检查",
            format!("发现小程序不支持的浏览器 API：{}", api_hits.join("；")),
        );
    }
    // WXML 组件扫描
    let wxml_files = collect_files(&root, &["wxml"], &[]);
    let mut tag_hits = Vec::new();
    for f in &wxml_files {
        let Ok(text) = fs::read_to_string(f) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            for tag in HTML_ONLY_TAGS {
                if line_has_html_tag(line, tag) {
                    tag_hits.push(format!(
                        "{}:{} 使用了 HTML 标签 <{}>（请改为 view / text / image / navigator 等小程序组件）",
                        rel(&root, f),
                        i + 1,
                        tag
                    ));
                    break;
                }
            }
            if tag_hits.len() >= 8 {
                break;
            }
        }
    }
    if tag_hits.is_empty() {
        c.pass(
            "mini-wxml",
            "WXML 组件检查",
            format!("{} 个 WXML 文件未发现 HTML 标签", wxml_files.len()),
        );
    } else {
        c.fail(
            "mini-wxml",
            "WXML 组件检查",
            format!("WXML 使用了不支持的 HTML 标签：{}", tag_hits.join("；")),
        );
    }
    let mut http_hits = Vec::new();
    for f in wxml_files.iter().chain(js_files.iter()) {
        let Ok(text) = fs::read_to_string(f) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            let lower = line.to_lowercase();
            if lower.contains("http://")
                && !lower.contains("localhost")
                && !lower.contains("127.0.0.1")
                && !lower.contains("w3.org")
            {
                http_hits.push(format!("{}:{}", rel(&root, f), i + 1));
                break;
            }
        }
        if http_hits.len() >= 4 {
            break;
        }
    }
    if !http_hits.is_empty() {
        c.warn(format!(
            "发现明文 http:// 地址（{}）：正式环境需改为 https 并配置合法域名",
            http_hits.join("、")
        ));
    }
}

// ---------------- uni-app ----------------

fn uniapp_page_paths(app: &serde_json::Value) -> Vec<String> {
    app.get("pages")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.as_str().map(|s| s.to_string()).or_else(|| {
                        item.get("path")
                            .and_then(|p| p.as_str())
                            .map(|s| s.to_string())
                    })
                })
                .map(|s| {
                    s.trim()
                        .trim_start_matches('/')
                        .trim_end_matches(".vue")
                        .to_string()
                })
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn check_uniapp(dir: &Path, c: &mut Collector) {
    let root = dir.join("uniapp");
    if !root.is_dir() {
        c.fail(
            "uniapp-dir",
            "uni-app 目录",
            "缺少 `uniapp/` 目录，HBuilderX 无法打开项目",
        );
        return;
    }
    let pages_json_path = root.join("pages.json");
    let pages_json = match read_json(&pages_json_path) {
        Ok(v) => v,
        Err(e) => {
            if pages_json_path.is_file() {
                c.fail(
                    "pages-json",
                    "pages.json",
                    format!("`uniapp/pages.json` 无法解析：{}", e),
                );
            } else {
                c.fail("pages-json", "pages.json", "缺少 `uniapp/pages.json`");
            }
            return;
        }
    };
    let pages = uniapp_page_paths(&pages_json);
    if pages.is_empty() {
        c.fail(
            "uniapp-pages",
            "页面登记",
            "`uniapp/pages.json` 的 `pages` 为空或缺失，至少需要登记一个页面",
        );
    } else {
        let mut missing = Vec::new();
        for page in &pages {
            if !root.join(format!("{}.vue", page)).is_file() {
                missing.push(format!("pages/{}.vue", page));
            }
        }
        if missing.is_empty() {
            c.pass(
                "uniapp-pages",
                "页面登记",
                format!("pages.json 共登记 {} 个页面，页面文件齐全", pages.len()),
            );
        } else {
            c.fail(
                "uniapp-pages",
                "页面登记",
                format!(
                    "pages.json 登记了但缺少页面文件：{}",
                    missing.join("、")
                ),
            );
        }
        let page_set: BTreeSet<String> = pages.iter().cloned().collect();
        if let Some(list) = pages_json
            .pointer("/tabBar/list")
            .and_then(|v| v.as_array())
        {
            let bad: Vec<String> = list
                .iter()
                .filter_map(|item| item.get("pagePath").and_then(|x| x.as_str()))
                .map(|s| {
                    s.trim()
                        .trim_start_matches('/')
                        .trim_end_matches(".vue")
                        .to_string()
                })
                .filter(|s| !s.is_empty() && !page_set.contains(s))
                .collect();
            if bad.is_empty() {
                c.pass("uniapp-tabbar", "tabBar 配置", "tabBar 页面都已登记在 pages 中");
            } else {
                c.fail(
                    "uniapp-tabbar",
                    "tabBar 配置",
                    format!("tabBar 里的页面未登记在 pages.json 中：{}", bad.join("、")),
                );
            }
        }
    }
    match read_json(&root.join("manifest.json")) {
        Ok(v) => {
            let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("").trim();
            let appid = v.get("appid").and_then(|x| x.as_str()).unwrap_or("").trim();
            if name.is_empty() {
                c.warn("manifest.json 缺少 name，发布前请补充应用名称");
            }
            if appid.is_empty() {
                c.warn("manifest.json 的 appid 为空：打包 App 前需在 HBuilderX 中配置 DCloud AppID");
            }
            c.pass("manifest-json", "manifest.json", "manifest.json 格式正确");
        }
        Err(e) => {
            if root.join("manifest.json").is_file() {
                c.fail(
                    "manifest-json",
                    "manifest.json",
                    format!("`uniapp/manifest.json` 无法解析：{}", e),
                );
            } else {
                c.fail("manifest-json", "manifest.json", "缺少 `uniapp/manifest.json`");
            }
        }
    }
    let mut missing_core = Vec::new();
    for f in ["main.js", "App.vue"] {
        if !root.join(f).is_file() {
            missing_core.push(format!("uniapp/{}", f));
        }
    }
    if missing_core.is_empty() {
        c.pass("uniapp-core", "工程入口", "main.js / App.vue 存在");
    } else {
        c.fail(
            "uniapp-core",
            "工程入口",
            format!("缺少工程入口文件：{}", missing_core.join("、")),
        );
    }
    let json_files = collect_files(&root, &["json"], &[]);
    let mut bad_json = Vec::new();
    for f in &json_files {
        if let Err(e) = read_json(f) {
            bad_json.push(format!("{}（{}）", rel(&root, f), e));
        }
    }
    if bad_json.is_empty() {
        c.pass(
            "uniapp-json",
            "JSON 语法",
            format!("{} 个 JSON 文件格式正确", json_files.len()),
        );
    } else {
        c.fail(
            "uniapp-json",
            "JSON 语法",
            format!("存在无法解析的 JSON：{}", bad_json.join("；")),
        );
    }
    let vue_files = collect_files(&root, &["vue"], &[]);
    let mut cross_hits = Vec::new();
    for f in &vue_files {
        let Ok(text) = fs::read_to_string(f) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//")
                || trimmed.starts_with('*')
                || trimmed.starts_with("/*")
                || trimmed.contains("#ifdef")
            {
                continue;
            }
            let code = line.split("//").next().unwrap_or(line);
            if code.contains("window.") || code.contains("document.") {
                cross_hits.push(format!("{}:{}", rel(&root, f), i + 1));
                if cross_hits.len() >= 4 {
                    break;
                }
            }
        }
    }
    if !cross_hits.is_empty() {
        c.warn(format!(
            "跨端页面直接使用了 window / document（{}）：非 H5 端可能报错，建议改用 uni.* 或条件编译",
            cross_hits.join("、")
        ));
    }
}

// ---------------- 后端 ----------------

fn find_python(bdir: &Path) -> Option<PathBuf> {
    let venv = if cfg!(windows) {
        bdir.join(".venv/Scripts/python.exe")
    } else {
        bdir.join(".venv/bin/python")
    };
    if venv.is_file() {
        return Some(venv);
    }
    find_program("python3").or_else(|| find_program("python"))
}

fn check_backend(dir: &Path, backend: &str, c: &mut Collector) {
    let bdir = dir.join("backend");
    if !bdir.is_dir() {
        c.fail(
            "backend-dir",
            "后端目录",
            "项目配置了后端，但缺少 `backend/` 目录",
        );
        return;
    }
    match backend {
        "node-express" | "node" => {
            let pkg = match read_json(&bdir.join("package.json")) {
                Ok(v) => v,
                Err(e) => {
                    c.fail(
                        "backend-package",
                        "后端 package.json",
                        format!("`backend/package.json` 无法解析：{}", e),
                    );
                    return;
                }
            };
            let has_start = pkg
                .pointer("/scripts/start")
                .and_then(|v| v.as_str())
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let has_entry = bdir.join("src/index.js").is_file() || bdir.join("index.js").is_file();
            if has_entry || has_start {
                c.pass("backend-entry", "后端入口", "Node 后端入口与启动脚本存在");
            } else {
                c.fail(
                    "backend-entry",
                    "后端入口",
                    "未找到 `backend/src/index.js` 且 package.json 缺少 `scripts.start`",
                );
            }
            if !bdir.join(".env.example").is_file() {
                c.warn("后端建议保留 `.env.example` 说明所需环境变量（不要提交真实 .env）");
            }
            let js_files = collect_files(&bdir, &["js", "mjs", "cjs"], &[]);
            if let Some(node) = find_program("node") {
                let mut bad = Vec::new();
                for f in &js_files {
                    let r = run_capture(
                        &bdir,
                        &node,
                        &["--check".into(), f.to_string_lossy().to_string()],
                        Duration::from_secs(15),
                    );
                    if !r.ok {
                        bad.push(format!("{}（{}）", rel(&bdir, f), first_line(&r.output)));
                    }
                }
                if bad.is_empty() {
                    c.pass(
                        "backend-js",
                        "后端 JS 语法",
                        format!("{} 个后端 JS 文件通过 node --check", js_files.len()),
                    );
                } else {
                    c.fail(
                        "backend-js",
                        "后端 JS 语法",
                        format!("JS 语法错误：{}", bad.join("；")),
                    );
                }
            } else {
                c.warn("未找到 Node.js，已跳过后端 JS 语法检查");
            }
        }
        "python-fastapi" => {
            let mut missing = Vec::new();
            if !bdir.join("main.py").is_file() {
                missing.push("backend/main.py");
            }
            if !bdir.join("requirements.txt").is_file() {
                missing.push("backend/requirements.txt");
            }
            if missing.is_empty() {
                c.pass("backend-entry", "后端入口", "main.py / requirements.txt 存在");
            } else {
                c.fail(
                    "backend-entry",
                    "后端入口",
                    format!("缺少后端文件：{}", missing.join("、")),
                );
            }
            let py_files = collect_files(&bdir, &["py"], &[]);
            if let Some(py) = find_python(&bdir) {
                if py_files.is_empty() {
                    c.fail("backend-py", "Python 语法", "backend/ 下没有 .py 源码文件");
                } else {
                    let script = "import ast, sys\nfor p in sys.argv[1:]:\n    with open(p, encoding='utf-8') as f:\n        ast.parse(f.read(), filename=p)\nprint('OK')\n";
                    let mut args: Vec<String> = vec!["-c".into(), script.into()];
                    for f in &py_files {
                        args.push(f.to_string_lossy().to_string());
                    }
                    let r = run_capture(&bdir, &py, &args, Duration::from_secs(30));
                    if r.ok {
                        c.pass(
                            "backend-py",
                            "Python 语法",
                            format!("{} 个 Python 文件通过 ast.parse", py_files.len()),
                        );
                    } else {
                        c.fail(
                            "backend-py",
                            "Python 语法",
                            format!("Python 语法错误：{}", output_tail(&r.output)),
                        );
                    }
                }
            } else {
                c.warn("未找到 Python，已跳过 Python 语法检查");
            }
        }
        "java-spring" => {
            let mut missing = Vec::new();
            if !bdir.join("pom.xml").is_file() {
                missing.push("backend/pom.xml");
            }
            if !bdir.join("src/main/resources/application.yml").is_file()
                && !bdir.join("src/main/resources/application.properties").is_file()
            {
                missing.push("backend/src/main/resources/application.yml");
            }
            let java_files = collect_files(&bdir.join("src"), &["java"], &[]);
            if java_files.is_empty() {
                missing.push("backend/src/main/java/**/*.java");
            }
            if missing.is_empty() {
                c.pass(
                    "backend-java",
                    "Spring 工程结构",
                    format!("pom.xml / 配置 / {} 个 Java 文件存在", java_files.len()),
                );
            } else {
                c.fail(
                    "backend-java",
                    "Spring 工程结构",
                    format!("缺少后端文件：{}", missing.join("、")),
                );
            }
            c.warn("Spring Boot 完整编译较慢，本次只做结构与配置检查；需要时请手动执行 `mvn -q -DskipTests compile`");
        }
        "php" => {
            let mut missing = Vec::new();
            if !bdir.join("public/index.php").is_file() {
                missing.push("backend/public/index.php");
            }
            if !bdir.join("composer.json").is_file() {
                missing.push("backend/composer.json");
            }
            if missing.is_empty() {
                c.pass("backend-entry", "后端入口", "public/index.php / composer.json 存在");
            } else {
                c.fail(
                    "backend-entry",
                    "后端入口",
                    format!("缺少后端文件：{}", missing.join("、")),
                );
            }
            let php_files = collect_files(&bdir, &["php"], &[]);
            if let Some(php) = find_program("php") {
                if php_files.is_empty() {
                    c.fail("backend-php", "PHP 语法", "backend/ 下没有 .php 源码文件");
                } else {
                    let mut bad = Vec::new();
                    for f in &php_files {
                        let r = run_capture(
                            &bdir,
                            &php,
                            &["-l".into(), f.to_string_lossy().to_string()],
                            Duration::from_secs(15),
                        );
                        if !r.ok {
                            bad.push(format!("{}（{}）", rel(&bdir, f), first_line(&r.output)));
                        }
                    }
                    if bad.is_empty() {
                        c.pass(
                            "backend-php",
                            "PHP 语法",
                            format!("{} 个 PHP 文件通过 php -l", php_files.len()),
                        );
                    } else {
                        c.fail(
                            "backend-php",
                            "PHP 语法",
                            format!("PHP 语法错误：{}", bad.join("；")),
                        );
                    }
                }
            } else {
                c.warn("未找到 PHP，已跳过 PHP 语法检查");
            }
        }
        other => {
            c.warn(format!("未知后端类型 `{}`，只检查了 backend/ 目录是否存在", other));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-verify-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(dir: &Path, rel: &str, content: &str) {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }

    fn project(kind: &str) -> PathBuf {
        let d = tmp();
        write(
            &d,
            ".forge/project.json",
            &format!(
                r#"{{"name":"测试项目","kind":"{}","frontend":"react","backend":"none"}}"#,
                kind
            ),
        );
        write(&d, ".gitignore", ".forge/\nnode_modules/\ndist/\n.env\n");
        d
    }

    #[test]
    fn minigame_is_rejected_with_clear_message() {
        let d = project("minigame");
        let err = run(&d).unwrap_err();
        assert!(err.contains("玩法设计卡"), "{}", err);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn miniprogram_checks_pages_browser_api_and_html_tags() {
        let d = project("miniprogram");
        write(
            &d,
            "miniprogram/project.config.json",
            r#"{"appid":"touristappid","miniprogramRoot":"./"}"#,
        );
        write(
            &d,
            "miniprogram/app.json",
            r#"{"pages":["pages/index/index"],"tabBar":{"list":[{"pagePath":"pages/index/index","text":"首页"}]}}"#,
        );
        write(&d, "miniprogram/app.js", "App({ onLaunch() {} })\n");
        write(&d, "miniprogram/pages/index/index.js", "Page({ data: { title: '首页' } })\n");
        write(&d, "miniprogram/pages/index/index.wxml", "<view class=\"container\">{{title}}</view>\n");
        write(&d, "miniprogram/pages/index/index.json", r#"{"navigationBarTitleText":"首页"}"#);
        write(&d, "miniprogram/pages/index/index.wxss", ".container { padding: 24rpx; }\n");
        let ok = run(&d).expect("验收失败");
        assert!(ok.ok, "合法小程序应通过: {:?}", ok.issues);

        // 浏览器 API 必须拦下
        write(
            &d,
            "miniprogram/pages/index/index.js",
            "Page({ onLoad() { const el = document.querySelector('#x'); } })\n",
        );
        let bad = run(&d).unwrap();
        assert!(!bad.ok && bad.issues.iter().any(|x| x.contains("document.")), "{:?}", bad.issues);

        // WXML 使用 HTML 标签必须拦下
        write(
            &d,
            "miniprogram/pages/index/index.js",
            "Page({ data: {} })\n",
        );
        write(&d, "miniprogram/pages/index/index.wxml", "<div class=\"box\">x</div>\n");
        let bad2 = run(&d).unwrap();
        assert!(!bad2.ok && bad2.issues.iter().any(|x| x.contains("<div>")), "{:?}", bad2.issues);

        // 缺页面文件必须拦下
        write(&d, "miniprogram/pages/index/index.wxml", "<view>x</view>\n");
        fs::remove_file(d.join("miniprogram/pages/index/index.wxml")).unwrap();
        let bad3 = run(&d).unwrap();
        assert!(!bad3.ok && bad3.issues.iter().any(|x| x.contains("index.wxml")), "{:?}", bad3.issues);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn uniapp_checks_pages_and_manifest() {
        let d = project("uniapp");
        write(
            &d,
            "uniapp/pages.json",
            r#"{"pages":[{"path":"pages/index/index","style":{}}]}"#,
        );
        write(&d, "uniapp/manifest.json", r#"{"name":"测试项目","appid":"","vueVersion":"3"}"#);
        write(&d, "uniapp/main.js", "export function createApp() { return {} }\n");
        write(&d, "uniapp/App.vue", "<script>export default {}</script>\n");
        write(&d, "uniapp/pages/index/index.vue", "<template><view>首页</view></template>\n");
        let ok = run(&d).expect("验收失败");
        assert!(ok.ok, "合法 uni-app 应通过: {:?}", ok.issues);

        fs::remove_file(d.join("uniapp/pages/index/index.vue")).unwrap();
        let bad = run(&d).unwrap();
        assert!(!bad.ok && bad.issues.iter().any(|x| x.contains("pages/index/index.vue")), "{:?}", bad.issues);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn web_checks_mobile_viewport_and_static_files() {
        let d = project("mobile");
        write(&d, "frontend/package.json", r#"{"scripts":{"dev":"vite"}}"#);
        write(&d, "frontend/index.html", "<html><body><div id=\"app\"></div></body></html>");
        write(&d, "frontend/src/main.js", "console.log('hi')\n");
        let r = run(&d).unwrap();
        assert!(!r.ok, "缺 viewport 和 build 脚本都应报错");
        assert!(r.issues.iter().any(|x| x.contains("viewport")), "{:?}", r.issues);
        assert!(r.issues.iter().any(|x| x.contains("scripts.build")), "{:?}", r.issues);

        write(
            &d,
            "frontend/index.html",
            r#"<html><head><meta name="viewport" content="width=device-width, initial-scale=1" /></head><body></body></html>"#,
        );
        let r2 = run(&d).unwrap();
        assert!(!r2.issues.iter().any(|x| x.contains("viewport")), "{:?}", r2.issues);
        assert!(!r2.build_attempted, "没有 build 脚本时不应尝试构建");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn fix_prompt_contains_issues_and_rounds() {
        let meta = crate::generator::ProjectMeta {
            name: "测试项目".into(),
            kind: "pc".into(),
            frontend: "react".into(),
            backend: "none".into(),
            ..Default::default()
        };
        let report = VerifyReport {
            ok: false,
            kind: "pc".into(),
            kind_label: "PC Web".into(),
            checks: vec![VerifyCheck {
                id: "build".into(),
                label: "前端构建".into(),
                ok: false,
                detail: "npm run build 失败：SyntaxError".into(),
            }],
            issues: vec!["【前端构建】npm run build 失败：SyntaxError".into()],
            warnings: vec!["示例警告".into()],
            build_attempted: true,
            build_command: "npm run build".into(),
            verified_at: "2026-12-16 10:00:00".into(),
            duration_ms: 100,
        };
        let prompt = fix_prompt(&meta, &report, 1, 2);
        assert!(prompt.contains("第 1/2 轮"), "{}", prompt);
        assert!(prompt.contains("npm run build 失败"), "{}", prompt);
        assert!(prompt.contains("示例警告"), "{}", prompt);
        assert!(prompt.contains("不要改变项目类型"), "{}", prompt);
    }
}
