//! 工具库 · Blender 动捕动画质量闸门。
//!
//! 把「BVH 导入 → 重定向 → 烘焙 → FBX/BVH 导出」串成本机可复用配方，
//! 导出前自动跑五项质量检查（帧范围 / 足部滑移 / 关节角度 / 曲线噪声 / 骨骼命名）。
//! 检查与导出都由随应用打包的 `scripts/blender_quality_gate.py` 在 Blender 后台执行，
//! 全程不联网、不执行模型生成的任意代码、不删除用户文件；产物只写新目录。

use serde::{Deserialize, Serialize};
use tauri::Manager;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 随包 Python 脚本：源码树里在仓库根 scripts/，打包后 CMake 会带上源码树。
const GATE_SCRIPT: &str = include_str!("../../scripts/blender_quality_gate.py");

const CHECK_KEYS: &[&str] = &[
    "frameRange",
    "footSlip",
    "jointAngle",
    "curveNoise",
    "boneNaming",
    "rootDrift",
    "boneMapping",
];
const CHECK_LABELS: &[(&str, &str)] = &[
    ("frameRange", "帧范围与时长"),
    ("footSlip", "足部滑移"),
    ("jointAngle", "关节角度"),
    ("curveNoise", "曲线噪声"),
    ("boneNaming", "骨骼命名规范"),
    ("rootDrift", "根位移漂移"),
    ("boneMapping", "骨骼映射完整性"),
];
const DEFAULT_MIN_FRAMES: u32 = 2;
const DEFAULT_MAX_FRAMES: u32 = 20_000;
const DEFAULT_FOOT_SLIP: f64 = 0.035;
const DEFAULT_JOINT_ANGLE: f64 = 65.0;
const DEFAULT_NOISE: f64 = 12.0;
const DEFAULT_ROOT_DRIFT: f64 = 0.12;
const GATE_TIMEOUT: Duration = Duration::from_secs(900);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityGateConfig {
    #[serde(default)]
    pub bvh: String,
    #[serde(default)]
    pub out_dir: String,
    #[serde(default = "default_name")]
    pub name: String,
    #[serde(default = "default_formats")]
    pub formats: Vec<String>,
    #[serde(default)]
    pub frame_start: u32,
    #[serde(default)]
    pub frame_end: u32,
    #[serde(default = "default_bake_step")]
    pub bake_step: u32,
    #[serde(default = "default_min_frames")]
    pub min_frames: u32,
    #[serde(default = "default_max_frames")]
    pub max_frames: u32,
    #[serde(default = "default_foot_slip")]
    pub foot_slip_threshold: f64,
    #[serde(default = "default_joint_angle")]
    pub joint_angle_threshold: f64,
    #[serde(default = "default_noise")]
    pub noise_threshold: f64,
    #[serde(default = "default_root_drift")]
    pub root_drift_threshold: f64,
    #[serde(default)]
    pub expected_bones: Vec<String>,
    #[serde(default)]
    pub report_path: String,
    #[serde(default)]
    pub created_at: String,
}

fn default_name() -> String { "motion".to_string() }
fn default_formats() -> Vec<String> { vec!["fbx".to_string()] }
fn default_bake_step() -> u32 { 1 }
fn default_min_frames() -> u32 { DEFAULT_MIN_FRAMES }
fn default_max_frames() -> u32 { DEFAULT_MAX_FRAMES }
fn default_foot_slip() -> f64 { DEFAULT_FOOT_SLIP }
fn default_joint_angle() -> f64 { DEFAULT_JOINT_ANGLE }
fn default_noise() -> f64 { DEFAULT_NOISE }
fn default_root_drift() -> f64 { DEFAULT_ROOT_DRIFT }

impl Default for QualityGateConfig {
    fn default() -> Self {
        Self {
            bvh: String::new(),
            out_dir: String::new(),
            name: default_name(),
            formats: default_formats(),
            frame_start: 0,
            frame_end: 0,
            bake_step: default_bake_step(),
            min_frames: DEFAULT_MIN_FRAMES,
            max_frames: DEFAULT_MAX_FRAMES,
            foot_slip_threshold: DEFAULT_FOOT_SLIP,
            joint_angle_threshold: DEFAULT_JOINT_ANGLE,
            noise_threshold: DEFAULT_NOISE,
            root_drift_threshold: DEFAULT_ROOT_DRIFT,
            expected_bones: Vec::new(),
            report_path: String::new(),
            created_at: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GateIssue {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub fix: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub count: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GateCheck {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub issue_count: u32,
}

/// 异常样本：直接定位到骨骼 / 帧号 / 通道，前端与报告共用同一套数据。
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GateSample {
    #[serde(default)]
    pub bone: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub frame: u32,
    #[serde(default)]
    pub distance: Option<f64>,
    #[serde(default)]
    pub delta_deg: Option<f64>,
    #[serde(default)]
    pub jitter: Option<f64>,
    #[serde(default)]
    pub threshold: Option<f64>,
    #[serde(default)]
    pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GateResult {
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub checks: HashMap<String, GateCheck>,
    #[serde(default)]
    pub issues: Vec<GateIssue>,
    /// 按检查项分组的异常样本（bone / frame / channel / 数值 / 阈值）。
    #[serde(default)]
    pub samples: HashMap<String, Vec<GateSample>>,
    #[serde(default)]
    pub passed: bool,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub exports: Vec<String>,
    #[serde(default)]
    pub blend: String,
    #[serde(default)]
    pub mapped_bones: u32,
    #[serde(default)]
    pub report_path: String,
    #[serde(default)]
    pub meta: serde_json::Value,
    #[serde(default)]
    pub elapsed_ms: u64,
}

/// 界面上的五张检查卡（纯本地常量，不依赖执行结果）。
pub fn checks_catalog() -> serde_json::Value {
    serde_json::json!({
        "checks": CHECK_LABELS.iter().map(|(key, label)| serde_json::json!({
            "key": key,
            "label": label,
            "description": match *key {
                "frameRange" => "帧数、帧率、时长与通道数据完整性",
                "footSlip" => "足部贴近地面时的水平位移（默认 0.035 m）",
                "jointAngle" => "膝 / 肘 / 髋 / 肩相邻帧角度突变（默认 65°）",
                "curveNoise" => "旋转 / 位移曲线二阶差分抖动（默认 12.0）",
                "rootDrift" => "根骨骼 X/Z 位移逐帧跳变（默认 0.12 m）",
                "boneMapping" => "源骨骼到标准人形骨架的映射完整性",
                _ => "左右对称、非法字符与约定骨骼完整性",
            },
        })).collect::<Vec<_>>(),
        "defaults": {
            "minFrames": DEFAULT_MIN_FRAMES,
            "maxFrames": DEFAULT_MAX_FRAMES,
            "footSlipThreshold": DEFAULT_FOOT_SLIP,
            "jointAngleThreshold": DEFAULT_JOINT_ANGLE,
            "noiseThreshold": DEFAULT_NOISE,
            "rootDriftThreshold": DEFAULT_ROOT_DRIFT,
        },
        "formats": ["fbx", "bvh"],
        "inputs": ["bvh", "fbx"],
        "scriptBundled": !GATE_SCRIPT.is_empty(),
    })
}

/// 配置层校验：错误信息说人话，写清楚哪里错了 + 用户下一步怎么做。
pub fn normalize_config(mut cfg: QualityGateConfig) -> Result<QualityGateConfig, String> {
    let bvh = PathBuf::from(cfg.bvh.trim());
    if cfg.bvh.trim().is_empty() {
        return Err("还没有选择动作文件。请点「选择文件」从本机挑一个 BVH / FBX 动作文件。".into());
    }
    if !bvh.is_file() {
        return Err(format!(
            "找不到动作文件：{}。请重新选择本机文件（路径不要手写）。",
            bvh.display()
        ));
    }
    let ext = bvh
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "bvh" && ext != "fbx" {
        return Err(format!(
            "选中的文件不是 .bvh / .fbx（当前是 .{}）。请选动捕导出的动作文件。",
            ext
        ));
    }
    if cfg.out_dir.trim().is_empty() {
        return Err("还没有设置导出目录。请点「选择目录」指定本机输出位置。".into());
    }
    if cfg.name.trim().is_empty() {
        cfg.name = default_name();
    }
    // 名字只作为新文件名的一部分，禁止目录分隔符与路径穿越
    if cfg.name.contains('/') || cfg.name.contains('\\') || cfg.name == "." || cfg.name == ".." {
        return Err("动作名称不能包含 / 或 \\。请改成简单的英文 / 数字名称。".into());
    }
    if cfg.formats.is_empty() {
        cfg.formats = default_formats();
    }
    cfg.formats.retain(|f| f == "fbx" || f == "bvh");
    if cfg.formats.is_empty() {
        return Err("导出格式至少要选一个 FBX 或 BVH。".into());
    }
    cfg.frame_start = cfg.frame_start.max(1);
    // 结束帧 0 表示「用 BVH 的全部帧」；显式指定时必须晚于开始帧，
    // 否则 Blender 导出阶段会因为空帧范围失败（报错说人话在这里就拦住）。
    if cfg.frame_end > 0 && cfg.frame_end <= cfg.frame_start {
        return Err("导出结束帧必须大于开始帧。请检查帧范围设置（结束帧填 0 表示全部）。".into());
    }
    cfg.bake_step = cfg.bake_step.clamp(1, 60);
    cfg.min_frames = cfg.min_frames.clamp(1, 1000);
    cfg.max_frames = cfg.max_frames.clamp(cfg.min_frames, 1_000_000);
    if !(0.0..=10.0).contains(&cfg.foot_slip_threshold) {
        cfg.foot_slip_threshold = DEFAULT_FOOT_SLIP;
    }
    if !(0.0..=360.0).contains(&cfg.joint_angle_threshold) {
        cfg.joint_angle_threshold = DEFAULT_JOINT_ANGLE;
    }
    if !(0.0..=1000.0).contains(&cfg.noise_threshold) {
        cfg.noise_threshold = DEFAULT_NOISE;
    }
    if !(0.0..=10.0).contains(&cfg.root_drift_threshold) {
        cfg.root_drift_threshold = DEFAULT_ROOT_DRIFT;
    }
    cfg.expected_bones.truncate(64);
    cfg.created_at = chrono::Local::now().to_rfc3339();
    Ok(cfg)
}

fn run_python_gate(blender: Option<&Path>, cfg: &QualityGateConfig, stage: &str, work: &Path) -> Result<GateResult, String> {
    let cfg_path = work.join("gate-config.json");
    let result_path = work.join("gate-result.json");
    fs::write(&cfg_path, serde_json::to_vec_pretty(cfg).unwrap_or_default())
        .map_err(|e| format!("写入闸门配置失败：{}。请检查临时目录权限。", e))?;
    let script = work.join("blender_quality_gate.py");
    fs::write(&script, GATE_SCRIPT)
        .map_err(|e| format!("写出随包检查脚本失败：{}。请检查临时目录权限。", e))?;
    // 优先用本机 Blender 跑（导出阶段必须）；没有 Blender 时检查阶段退回 python3（纯 BVH 解析）。
    let mut cmd = match blender {
        Some(bin) => {
            let mut c = Command::new(bin);
            c.arg("--background")
                .arg("--factory-startup")
                .arg("--python")
                .arg(&script);
            c
        }
        None => {
            let mut c = Command::new("python3");
            c.arg("-I").arg(&script);
            c
        }
    };
    cmd.env("FORGE_GATE_STAGE", stage)
        .env("FORGE_GATE_CONFIG", &cfg_path)
        .env("FORGE_GATE_RESULT", &result_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let started = Instant::now();
    let out = crate::video_tool::run_cmd_with_timeout(&mut cmd, GATE_TIMEOUT, "运行 Blender 动画质量闸门")?;
    let elapsed = started.elapsed().as_millis() as u64;
    let text = fs::read_to_string(&result_path).map_err(|e| {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = tail(&stderr, 900);
        format!(
            "检查脚本没有返回结果（{}）。{}请确认本机已安装 Blender 或 python3。",
            e,
            if detail.is_empty() { String::new() } else { format!("脚本错误：{}。", detail) }
        )
    })?;
    let mut result: GateResult = serde_json::from_str(&text)
        .map_err(|e| format!("检查脚本返回的结果无法解析：{}。请更新到最新版 Forge 后重试。", e))?;
    result.elapsed_ms = elapsed;
    if !result.error.is_empty() {
        return Err(format!("动画质量闸门执行失败：{}。请检查动作文件是否完整。", result.error));
    }
    Ok(result)
}

fn is_fbx(cfg: &QualityGateConfig) -> bool {
    Path::new(cfg.bvh.trim())
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("fbx"))
        .unwrap_or(false)
}

fn tail(text: &str, max: usize) -> String {
    let clean: String = text.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    let n = clean.chars().count();
    if n > max {
        clean.chars().skip(n - max).collect()
    } else {
        clean
    }
}

fn work_dir() -> PathBuf {
    let base = std::env::temp_dir().join("forge-animation-gate");
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let id = uuid::Uuid::new_v4().to_string().replace('-', "")[..10].to_string();
    let dir = base.join(format!("{}-{}", stamp, id));
    let _ = fs::create_dir_all(&dir);
    dir
}

struct WorkGuard(PathBuf);
impl Drop for WorkGuard {
    fn drop(&mut self) {
        // 只清理本应用刚创建的临时目录，绝不碰用户选定的 BVH / 输出目录。
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 状态：Blender 是否可用、检查项、默认阈值。
pub fn state(app: &tauri::AppHandle) -> serde_json::Value {
    let _ = app;
    let blender = crate::blender_tool::find_blender();
    let mut v = checks_catalog();
    let obj = v.as_object_mut().unwrap();
    obj.insert("blender".into(), serde_json::json!({
        "available": blender.is_some(),
        "path": blender.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
    }));
    obj.insert("python3".into(), serde_json::json!({
        "available": Command::new("python3").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status()
            .map(|s| s.success()).unwrap_or(false),
    }));
    v
}

/// 纯检查：跑七项质量检查，失败项附修复建议，并写出本地 HTML 报告。
/// 报告写到输出目录新建的 `quality-reports/` 子目录，不覆盖任何用户文件。
pub fn check(app: &tauri::AppHandle, cfg: QualityGateConfig) -> Result<GateResult, String> {
    let mut cfg = normalize_config(cfg)?;
    let logger = app.state::<crate::logger::Logger>();
    let guard = WorkGuard(work_dir());
    // FBX 是二进制格式，必须借本机 Blender 读取动作曲线；BVH 用 python3 静态解析即可。
    let blender = if is_fbx(&cfg) {
        Some(crate::blender_tool::find_blender().ok_or_else(|| {
            "检查 FBX 动作需要本机 Blender。请先安装 Blender 桌面版，或改用 BVH 文件（BVH 检查只需 python3）。".to_string()
        })?)
    } else {
        None
    };
    // 报告写到输出目录新建的 `quality-reports/` 子目录，文件名带时间戳，不覆盖任何用户文件。
    let report_dir = Path::new(&cfg.out_dir).join("quality-reports");
    fs::create_dir_all(&report_dir).map_err(|e| {
        format!("创建质量报告目录失败：{}。请检查输出目录 {} 是否可写。", e, cfg.out_dir)
    })?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let report_path = report_dir.join(format!("{}-{}.html", stamp, sanitize_file_name(&cfg.name)));
    cfg.report_path = report_path.to_string_lossy().to_string();
    // BVH 是纯文本，python3 即可完成；FBX 需要 Blender 读取动作曲线。
    let result = run_python_gate(blender.as_deref(), &cfg, "check", &guard.0)?;
    logger.log("INFO", "animation-gate", &format!(
        "动画质量闸门检查：{}（{} 帧，{} 项问题）",
        cfg.bvh, result.meta.get("frames").and_then(|v| v.as_u64()).unwrap_or(0), result.issues.len()
    ));
    Ok(result)
}

fn sanitize_file_name(name: &str) -> String {
    let mut out: String = name.chars().map(|c| {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }
    }).collect();
    if out.is_empty() { out = "motion".to_string(); }
    if out.len() > 48 { out.truncate(48); }
    out
}

/// 导出：检查通过后，导入 BVH → 重定向 → 烘焙 → 导出 FBX/BVH + 报告。
/// 检查有 error 级问题时拒绝导出，并提示先看报告。
pub fn export(app: &tauri::AppHandle, mut cfg: QualityGateConfig, allow_warn: bool) -> Result<GateResult, String> {
    let logger = app.state::<crate::logger::Logger>();
    let cfg = normalize_config(cfg)?;
    let _ = app;
    let blender = crate::blender_tool::find_blender().ok_or_else(|| {
        "导出动画需要本机 Blender。请先安装 Blender 桌面版（macOS 装到「应用程序」/Applications），装好后再试。".to_string()
    })?;
    let guard = WorkGuard(work_dir());
    // 先静态检查（BVH 用 python3；FBX 必须借已找到的 Blender 读取动作曲线），有 error 直接拒绝导出。
    let mut pre = run_python_gate(if is_fbx(&cfg) { Some(blender.as_path()) } else { None }, &cfg, "check", &guard.0)?;
    if !pre.passed {
        let titles: Vec<String> = pre.issues.iter().filter(|i| i.severity == "error")
            .take(4).map(|i| format!("· {}", i.title)).collect();
        return Err(format!(
            "质量检查有 {} 项失败，已阻止导出：\n{}\n请先按修复建议处理，或勾选「忽略警告后仍导出」（仅当失败项其实可接受时）。",
            pre.issues.iter().filter(|i| i.severity == "error").count(),
            titles.join("\n")
        ));
    }
    if !allow_warn && pre.issues.iter().any(|i| i.severity == "warn") {
        return Err("质量检查有警告项，已暂停导出。请勾选「忽略警告后仍导出」继续，或先看报告按建议处理。".into());
    }
    // 导出到输出目录下新建的子目录（绝不覆盖用户已有文件）
    let out_base = Path::new(&cfg.out_dir);
    fs::create_dir_all(out_base).map_err(|e| format!("创建导出目录失败：{}。请检查输出目录权限。", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let name = sanitize_file_name(&cfg.name);
    let mut out = out_base.join(format!("anim-{}-{}", stamp, name));
    let mut n = 1u32;
    while out.exists() {
        out = out_base.join(format!("anim-{}-{}-{}", stamp, name, n));
        n += 1;
        if n > 999 { return Err("同名导出目录过多，请换个动作名称再试。".into()); }
    }
    fs::create_dir(&out).map_err(|e| format!("创建导出目录失败：{}。", e))?;
    let mut export_cfg = cfg.clone();
    export_cfg.out_dir = out.to_string_lossy().to_string();
    let mut result = run_python_gate(Some(&blender), &export_cfg, "export", &guard.0)?;
    if result.exports.is_empty() {
        return Err("Blender 执行结束但没有导出文件。请检查 BVH 是否包含有效动作数据后重试。".into());
    }
    result.checks = pre.checks;
    result.issues = pre.issues;
    result.passed = true;
    // 写报告（只写本次新建目录，不碰用户文件）
    let report_path = out.join("quality-report.html");
    let mut report_cfg = export_cfg.clone();
    report_cfg.report_path = report_path.to_string_lossy().to_string();
    if let Ok(with_report) = run_python_gate(None, &report_cfg, "check", &guard.0) {
        result.report_path = with_report.report_path;
    }
    let meta = serde_json::json!({
        "dir": out.to_string_lossy().to_string(),
        "bvh": cfg.bvh,
        "exports": result.exports.clone(),
        "blend": result.blend.clone(),
        "report": result.report_path.clone(),
        "mappedBones": result.mapped_bones,
        "createdAt": unix_ms(),
    });
    if let Err(e) = fs::write(out.join("meta.json"), serde_json::to_vec_pretty(&meta).unwrap_or_default()) {
        return Err(format!("保存导出信息失败：{}。导出文件仍在 {}，可直接使用。", e, out.display()));
    }
    result.meta = meta;
    logger.log("INFO", "animation-gate", &format!("动画质量闸门导出：{} → {}", cfg.bvh, out.display()));
    Ok(result)
}

fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 只读载入本应用生成的质量报告 HTML，供工具页在 sandbox iframe 中预览。
/// 仅接受文件名以 `quality-report.html` 结尾或位于 `quality-reports/` 目录下的
/// `.html` 文件，且限制大小；绝不修改 / 删除用户文件，也不读取任意路径。
pub fn read_report_html(path: &str) -> Result<String, String> {
    let p = Path::new(path.trim());
    if path.trim().is_empty() {
        return Err("还没有可预览的报告路径。请先点「一键质量检查」生成报告。".into());
    }
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    let in_report_dir = p.parent()
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .map(|n| n == "quality-reports")
        .unwrap_or(false);
    if !((name == "quality-report.html") || (in_report_dir && name.ends_with(".html"))) {
        return Err("这个路径不是 Forge 生成的质量报告，拒绝预览。请从检查报告里的「打开 HTML 报告」入口进入。".into());
    }
    let meta = fs::metadata(p).map_err(|e| {
        format!("读取质量报告失败：{}。请确认报告文件还在原来的位置。", e)
    })?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return Err("质量报告不存在或超过 4MB，无法在页面内预览。可点「打开 HTML 报告」用系统浏览器查看。".into());
    }
    fs::read_to_string(p).map_err(|e| {
        format!("质量报告不是有效的 UTF-8 文本（{}）。请用系统浏览器打开。", e)
    })
}

/// 判断用户是否在对话里问到动捕 / BVH 动画配方问题。
/// 只做关键词匹配，不联网、不调用模型；命中后把本地配方注入提示词，
/// 让 Claude 直接按 Forge 内置的可复用步骤回答，而不是临场编一套可能无法执行的流程。
pub fn should_inject_recipe(prompt: &str) -> bool {
    let p = prompt.to_ascii_lowercase();
    let has_animation_subject = p.contains("bvh")
        || p.contains("fbx")
        || p.contains("动捕")
        || p.contains("动作捕捉")
        || p.contains("mocap")
        || p.contains("blender")
        || p.contains("重定向")
        || p.contains("烘焙")
        || p.contains("曲线清理")
        || p.contains("清理曲线")
        || p.contains("足部滑移");
    if !has_animation_subject {
        return false;
    }
    p.contains("怎么")
        || p.contains("如何")
        || p.contains("如何做")
        || p.contains("怎么弄")
        || p.contains("配方")
        || p.contains("步骤")
        || p.contains("教程")
        || p.contains("clean")
        || p.contains("bake")
        || p.contains("retarget")
        || p.contains("recipe")
        || p.contains("清理")
        || p.contains("检查")
        || p.contains("导出")
        || p.contains("?")
        || p.contains("？")
}

/// 给 Claude 的本地配方提示词：对话里问「BVH 怎么烘焙 / 怎么清理曲线」时直接可复用。
pub fn recipe_prompt() -> &'static str {
    "【Blender 动捕动画本地配方（Forge 内置，离线可复用）】\n\
     当用户问到「导入 BVH / FBX 后怎么烘焙动作 / 怎么清理曲线 / 动捕怎么重定向 / 动画导出前怎么检查」时，\
     直接给出下面这套本地可执行步骤，并说明 Forge 工具库 →「动画质量闸门」可一键完成：\n\
     1. 检查：blender --background --factory-startup --python scripts/blender_quality_gate.py，\
     环境变量 FORGE_GATE_STAGE=check、FORGE_GATE_CONFIG=<配置 JSON>、FORGE_GATE_RESULT=<结果 JSON>。\
     BVH 可只用 python3；FBX 需本机 Blender 读取动作曲线。\
     检查帧范围、足部滑移、关节角度、曲线噪声、骨骼命名、根位移漂移、骨骼映射七项；\
     失败项会带骨骼名 + 帧号定位、修复建议与本地 HTML 报告。\n\
     2. 导入：在 Blender 后台用 bpy.ops.import_anim.bvh / import_scene.fbx 导入本地动作，按帧范围读取。\n\
     3. 重定向：按 Mixamo / foot.L 风格把源骨骼映射到目标人形骨架（COPY_ROTATION 约束 + LOCAL 空间），\
     映射缺失会指出缺少哪些标准骨骼。\n\
     4. 烘焙：逐帧把约束结果 keyframe_insert 到目标骨架的 rotation_quaternion / location，然后移除约束。\n\
     5. 清理曲线：在 Graph Editor 对高频抖动通道做 Smooth，删除坏帧；足部接触帧锁定水平位移；\
     根位移跳变则平滑 Hips 的 X/Z 位移曲线。\n\
     6. 导出：bpy.ops.export_scene.fbx / export_anim.bvh 写到新建目录，附带质量报告与 meta.json。\n\
     约束：只在用户本机运行，不联网、不安装依赖、不删除用户文件；用户没确认前不要覆盖任何已有文件。\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_bvh(name: &str, frame_time: f64, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-gate-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        fs::write(&p, body.replace("__FRAME_TIME__", &frame_time.to_string())).unwrap();
        p
    }

    fn good_bvh() -> &'static str {
        "HIERARCHY\n\
         ROOT Hips\n\
         {\n\
           OFFSET 0 1 0\n\
           CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation\n\
           JOINT LeftFoot\n\
           {\n\
             OFFSET 0.1 -0.9 0\n\
             CHANNELS 3 Zrotation Xrotation Yrotation\n\
             End Site\n\
             {\n\
               OFFSET 0 -0.1 0\n\
             }\n\
           }\n\
           JOINT RightFoot\n\
           {\n\
             OFFSET -0.1 -0.9 0\n\
             CHANNELS 3 Zrotation Xrotation Yrotation\n\
             End Site\n\
             {\n\
               OFFSET 0 -0.1 0\n\
             }\n\
           }\n\
         }\n\
         MOTION\n\
         Frames: 10\n\
         Frame Time: __FRAME_TIME__\n\
         0 1 0 0 0 0 0 0 0 0 0 0\n\
         0 1 0 1 0 0 0 0 0 0 0 0\n\
         0 1 0 2 0 0 0 0 0 0 0 0\n\
         0 1 0 3 0 0 0 0 0 0 0 0\n\
         0 1 0 4 0 0 0 0 0 0 0 0\n\
         0 1 0 5 0 0 0 0 0 0 0 0\n\
         0 1 0 6 0 0 0 0 0 0 0 0\n\
         0 1 0 7 0 0 0 0 0 0 0 0\n\
         0 1 0 8 0 0 0 0 0 0 0 0\n\
         0 1 0 9 0 0 0 0 0 0 0 0\n"
    }

    fn run_check_script(cfg: &QualityGateConfig) -> GateResult {
        let work = work_dir();
        let guard = WorkGuard(work.clone());
        let r = run_python_gate(None, cfg, "check", &guard.0).expect("检查脚本应成功");
        assert_eq!(r.checks.len(), 7, "七项检查应有结果：{:?}", r.checks);
        r
    }

    #[test]
    fn bundled_script_is_present_and_offline() {
        assert!(GATE_SCRIPT.contains("check_bvh"));
        assert!(GATE_SCRIPT.contains("export_animation"));
        assert!(GATE_SCRIPT.contains("render_html"));
        assert!(!GATE_SCRIPT.contains("requests.") && !GATE_SCRIPT.contains("urllib.request"),
            "脚本不应联网");
        let cat = checks_catalog();
        let checks = cat["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 7);
        assert_eq!(checks[0]["key"], "frameRange");
        assert_eq!(checks[4]["key"], "boneNaming");
        assert_eq!(checks[5]["key"], "rootDrift");
        assert_eq!(checks[6]["key"], "boneMapping");
        assert!(GATE_SCRIPT.contains("check_root_drift"));
        assert!(GATE_SCRIPT.contains("check_bone_mapping"));
        assert!(GATE_SCRIPT.contains("check_fbx"));
    }

    #[test]
    fn read_report_html_only_allows_forge_reports() {
        let dir = std::env::temp_dir().join(format!("forge-gate-report-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let report = dir.join("quality-report.html");
        fs::write(&report, "<html><body>动画质量闸门报告</body></html>").unwrap();
        assert!(read_report_html(report.to_str().unwrap()).unwrap().contains("质量闸门报告"));
        let other = dir.join("secret.txt");
        fs::write(&other, "private").unwrap();
        assert!(read_report_html(other.to_str().unwrap()).unwrap_err().contains("拒绝预览"));
        assert!(read_report_html("").unwrap_err().contains("先点"));
    }

    #[test]
    fn prompt_teaches_bvh_bake_and_curve_cleanup() {
        let p = recipe_prompt();
        assert!(p.contains("BVH") && p.contains("烘焙") && p.contains("曲线"));
        assert!(p.contains("重定向") && p.contains("离线"));
        assert!(p.contains("不删除用户文件"));
    }

    #[test]
    fn recipe_injection_matches_bvh_questions_only() {
        assert!(should_inject_recipe("导入 BVH 后怎么烘焙动作？"));
        assert!(should_inject_recipe("动捕曲线怎么清理？"));
        assert!(should_inject_recipe("How do I retarget mocap in Blender?"));
        assert!(should_inject_recipe("帮我看看足部滑移怎么修"));
        assert!(should_inject_recipe("给我一套 BVH 检查配方"));
        assert!(!should_inject_recipe("帮我写一个 React 登录页"));
        assert!(!should_inject_recipe("今天天气怎么样？"));
        assert!(!should_inject_recipe("bvh"), "只有关键词没有提问意图时不注入");
    }

    #[test]
    fn config_normalization_is_user_friendly() {
        let mut cfg = QualityGateConfig::default();
        assert!(normalize_config(cfg.clone()).unwrap_err().contains("选择动作文件"));
        cfg.bvh = "/nonexistent/file.bvh".into();
        assert!(normalize_config(cfg.clone()).unwrap_err().contains("找不到动作文件"));
        let p = fixture_bvh("walk.txt", 1.0 / 30.0, good_bvh());
        cfg.bvh = p.to_string_lossy().to_string();
        assert!(normalize_config(cfg.clone()).unwrap_err().contains("不是 .bvh"));
        fs::write(p.with_extension("bvh"), good_bvh().replace("__FRAME_TIME__", "0.033333")).unwrap();
        cfg.bvh = p.with_extension("bvh").to_string_lossy().to_string();
        assert!(normalize_config(cfg.clone()).unwrap_err().contains("导出目录"));
        cfg.out_dir = std::env::temp_dir().join("forge-gate-out").to_string_lossy().to_string();
        cfg.name = "../evil".into();
        assert!(normalize_config(cfg.clone()).unwrap_err().contains("不能包含"));
        cfg.name = "walk".into();
        cfg.frame_end = 3;
        cfg.frame_start = 9;
        assert!(normalize_config(cfg.clone()).unwrap_err().contains("结束帧"));
        cfg.frame_end = 0;
        cfg.bake_step = 0;
        cfg.foot_slip_threshold = 999.0;
        let ok = normalize_config(cfg).unwrap();
        assert_eq!(ok.bake_step, 1);
        assert_eq!(ok.foot_slip_threshold, DEFAULT_FOOT_SLIP);
        assert_eq!(ok.formats, vec!["fbx"]);
        assert!(ok.created_at.len() > 8);
    }

    #[test]
    fn detects_bad_frame_range_from_fixture() {
        let good = good_bvh().replace("__FRAME_TIME__", "0.333333"); // 低帧率触发 FPS_ABNORMAL
        let p = fixture_bvh("bad-fps.bvh", 1.0 / 3.0, &good);
        let cfg = QualityGateConfig {
            bvh: p.to_string_lossy().to_string(),
            ..QualityGateConfig::default()
        };
        let r = run_check_script(&cfg);
        let codes: Vec<&str> = r.issues.iter().map(|i| i.code.as_str()).collect();
        assert!(codes.contains(&"FPS_ABNORMAL"), "低帧率应报警: {:?}", codes);
        assert!(r.checks.get("frameRange").unwrap().status == "warn");
    }

    #[test]
    fn detects_foot_slip_from_fixture() {
        // 两帧间左脚水平移动 0.5m，但 Z 保持贴地 → 足部滑移
        let raw = good_bvh().replace("0 1 0 0 0 0", "0 1 0 0 0 0")
            .replace("0 1 0 1 0 0", "0.5 1 0 1 0 0");
        let p = fixture_bvh("slip.bvh", 1.0 / 30.0, &raw);
        let cfg = QualityGateConfig {
            bvh: p.to_string_lossy().to_string(),
            ..QualityGateConfig::default()
        };
        let r = run_check_script(&cfg);
        let slip: Vec<&GateIssue> = r.issues.iter().filter(|i| i.code == "FOOT_SLIP").collect();
        assert!(!slip.is_empty(), "足部滑移应被检出: {:?}", r.issues);
        assert!(slip[0].fix.contains("Blender"), "失败项应附修复建议");
        assert!(r.checks.get("footSlip").unwrap().status == "warn");
    }

    #[test]
    fn clean_fixture_passes_all_checks() {
        let p = fixture_bvh("clean.bvh", 1.0 / 30.0, good_bvh());
        let cfg = QualityGateConfig {
            bvh: p.to_string_lossy().to_string(),
            ..QualityGateConfig::default()
        };
        let r = run_check_script(&cfg);
        assert!(r.passed, "干净样本应通过：{:?}", r.issues);
        // 示例 fixture 只有 3 根骨骼，不完整的人形映射只给警告，不算失败。
        assert!(r.checks.values().all(|c| c.status != "error"), "{:?}", r.checks);
        assert_eq!(r.checks.get("rootDrift").unwrap().status, "pass");
        assert_eq!(r.checks.get("boneMapping").unwrap().status, "warn");
        assert_eq!(r.meta["frames"], 10);
        assert_eq!(r.meta["fps"], 30.0);
        assert_eq!(r.meta["mappedBones"], 3);
        assert!(!r.samples.is_empty(), "异常样本应透传到前端（此处含缺失映射）");
    }

    #[test]
    fn checked_in_sample_files_cover_three_scenarios() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/motion_samples");
        let cases = [
            ("normal.walk.bvh", true, "frameRange"),
            ("jitter.spike.bvh", true, "curveNoise"),
            ("missing-bone-mapping.bvh", false, "boneMapping"),
        ];
        for (name, expect_pass, failing_check) in cases {
            let p = base.join(name);
            assert!(p.is_file(), "缺少样例文件 {}", p.display());
            let cfg = QualityGateConfig {
                bvh: p.to_string_lossy().to_string(),
                ..QualityGateConfig::default()
            };
            let r = run_check_script(&cfg);
            assert_eq!(r.passed, expect_pass, "样例 {} 的通过判定不对: {:?}", name, r.issues);
            if !expect_pass {
                assert_ne!(r.checks.get(failing_check).unwrap().status, "pass",
                    "样例 {} 应命中 {}", name, failing_check);
            }
        }
    }

    #[test]
    fn detects_curve_jitter_with_frame_and_bone_location() {
        // 正常动作每帧平滑 +1°；在第 6 帧注入 ±40° 抖动。
        let raw = good_bvh()
            .replace("0 1 0 4 0 0 0 0 0 0 0 0", "0 1 0 4 40 0 0 0 0 0 0 0")
            .replace("0 1 0 5 0 0 0 0 0 0 0 0", "0 1 0 5 -40 0 0 0 0 0 0 0");
        let p = fixture_bvh("jitter.bvh", 1.0 / 30.0, &raw);
        let cfg = QualityGateConfig {
            bvh: p.to_string_lossy().to_string(),
            ..QualityGateConfig::default()
        };
        let r = run_check_script(&cfg);
        let codes: Vec<&str> = r.issues.iter().map(|i| i.code.as_str()).collect();
        assert!(codes.contains(&"CURVE_NOISE"), "抖动应被检出: {:?}", codes);
        let noise = r.samples.get("curveNoise").expect("样本应透传");
        assert!(noise.iter().any(|s| s.bone == "Hips" && s.frame > 0 && s.jitter.unwrap_or(0.0) > 12.0),
            "样本应带骨骼名与帧号: {:?}", noise);
    }

    #[test]
    fn detects_root_drift_with_frame_location() {
        // 根骨骼 X 在第 4 帧突变 0.5m（正常每帧 0）。
        let raw = good_bvh().replace("0 1 0 3 0 0 0 0 0 0 0 0", "0.5 1 0 3 0 0 0 0 0 0 0 0");
        let p = fixture_bvh("root-drift.bvh", 1.0 / 30.0, &raw);
        let cfg = QualityGateConfig {
            bvh: p.to_string_lossy().to_string(),
            ..QualityGateConfig::default()
        };
        let r = run_check_script(&cfg);
        assert_eq!(r.checks.get("rootDrift").unwrap().status, "error");
        let drift = r.samples.get("rootDrift").expect("根漂移样本应透传");
        assert!(drift.iter().any(|s| s.bone == "Hips" && s.frame == 4 && s.distance.unwrap_or(0.0) > 0.12),
            "根漂移应定位到帧号: {:?}", drift);
    }

    #[test]
    fn detects_missing_bone_mapping_as_failure() {
        // 骨骼名完全不可映射（AltRoot / ThingA / ThingB），应判定映射失败而不是警告。
        let raw = good_bvh()
            .replace("ROOT Hips", "ROOT AltRoot")
            .replace("JOINT LeftFoot", "JOINT ThingA")
            .replace("JOINT RightFoot", "JOINT ThingB");
        let p = fixture_bvh("no-mapping.bvh", 1.0 / 30.0, &raw);
        let cfg = QualityGateConfig {
            bvh: p.to_string_lossy().to_string(),
            ..QualityGateConfig::default()
        };
        let r = run_check_script(&cfg);
        assert_eq!(r.checks.get("boneMapping").unwrap().status, "error");
        assert!(r.issues.iter().any(|i| i.code == "BONE_MAPPING_MISSING"));
        let mapping = r.samples.get("boneMapping").expect("映射缺失样本应透传");
        assert!(mapping.iter().any(|s| s.bone == "Hips" || s.bone == "LeftFoot"),
            "缺失样本应指出具体标准骨骼: {:?}", mapping);
        assert!(!r.passed, "映射完全失败应拒绝导出");
    }

    #[test]
    fn html_report_escapes_bone_names() {
        // 文件名里放 <script>，报告里必须是转义后的文本，不能变成可执行脚本
        let p = fixture_bvh("escape<script>.bvh", 1.0 / 30.0, good_bvh());
        let work = work_dir();
        let guard = WorkGuard(work.clone());
        let report = work.join("report.html");
        let cfg = QualityGateConfig {
            bvh: p.to_string_lossy().to_string(),
            report_path: report.to_string_lossy().to_string(),
            ..QualityGateConfig::default()
        };
        let cfg_path = work.join("c.json");
        let result_path = work.join("r.json");
        fs::write(&cfg_path, serde_json::to_vec_pretty(&cfg).unwrap()).unwrap();
        let script = work.join("gate.py");
        fs::write(&script, GATE_SCRIPT).unwrap();
        let mut cmd = Command::new("python3");
        cmd.arg("-I").arg(&script)
            .env("FORGE_GATE_STAGE", "check")
            .env("FORGE_GATE_CONFIG", &cfg_path)
            .env("FORGE_GATE_RESULT", &result_path)
            .stdout(Stdio::null()).stderr(Stdio::null());
        let _ = cmd.status();
        let html = fs::read_to_string(&report).expect("HTML 报告应生成");
        assert!(html.contains("&lt;script&gt;"), "报告必须转义外部文本");
        assert!(!html.contains("<script>"), "报告不能出现原始 script 标签");
        assert!(html.contains("动画质量闸门报告"));
    }
}
