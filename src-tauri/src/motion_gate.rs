//! 工具库 · Blender / Sculta：动捕导入质量闸门。
//!
//! 与 `animation_gate`（导出配方）和 `blender_quality_gate`（体检清理）并列：
//! 这里专注「导入 BVH/FBX 后先看本地质量报告 → 三种处理路径 → 导出前 pass/fail 卡片」。
//! Python 检查脚本随应用打包，BVH 可用 python3 静态解析，FBX 借本机 Blender 后台读曲线；
//! 全程离线，不删除用户文件，清理产物只写到用户指定的新目录。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PY_SCRIPT: &str = include_str!("../../scripts/blender_motion_gate.py");
const CHECKS: &[(&str, &str, &str)] = &[
    ("curveDensity", "曲线密度", "采样帧数 / 骨骼数 / 有效关键帧密度"),
    ("jumpFrames", "跳跃帧", "位移曲线相邻帧突变"),
    ("footSlip", "脚部滑移", "足部贴地帧水平位移"),
    ("abnormalRotation", "异常旋转", "关节旋转相邻帧突变"),
];
const RUN_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateConfig {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub out_dir: String,
    #[serde(default = "default_name")]
    pub name: String,
    /// 用户选择的处理路径：recommended | review | reimport
    #[serde(default = "default_path")]
    pub path: String,
    #[serde(default = "default_jump")]
    pub jump_threshold: f64,
    #[serde(default = "default_slip")]
    pub slip_threshold: f64,
    #[serde(default = "default_rotation")]
    pub rotation_threshold: f64,
    #[serde(default = "default_min_density")]
    pub min_key_density: f64,
    #[serde(default = "default_max_density")]
    pub max_key_density: f64,
    #[serde(default = "default_filter_window")]
    pub filter_window: u32,
}

fn default_name() -> String { "motion".to_string() }
fn default_path() -> String { "recommended".to_string() }
fn default_jump() -> f64 { 45.0 }
fn default_slip() -> f64 { 0.035 }
fn default_rotation() -> f64 { 65.0 }
fn default_min_density() -> f64 { 0.2 }
fn default_max_density() -> f64 { 6.0 }
fn default_filter_window() -> u32 { 3 }

impl Default for GateConfig {
    fn default() -> Self {
        Self {
            source: String::new(), out_dir: String::new(), name: default_name(), path: default_path(),
            jump_threshold: default_jump(), slip_threshold: default_slip(), rotation_threshold: default_rotation(),
            min_key_density: default_min_density(), max_key_density: default_max_density(),
            filter_window: default_filter_window(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GateIssue {
    #[serde(default)] pub code: String,
    #[serde(default)] pub severity: String,
    #[serde(default)] pub title: String,
    #[serde(default)] pub detail: String,
    #[serde(default)] pub fix: String,
    #[serde(default)] pub metric: String,
    #[serde(default)] pub value: f64,
    #[serde(default)] pub threshold: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GateSample {
    #[serde(default)] pub bone: String,
    #[serde(default)] pub frame: u32,
    #[serde(default)] pub channel: String,
    #[serde(default)] pub detail: String,
    #[serde(default)] pub value: f64,
    #[serde(default)] pub threshold: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GateCheck {
    #[serde(default)] pub status: String,
    #[serde(default)] pub label: String,
    #[serde(default)] pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanupAdvice {
    #[serde(default)] pub key: String,
    #[serde(default)] pub label: String,
    #[serde(default)] pub target: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GateResult {
    #[serde(default)] pub stage: String,
    #[serde(default)] pub source: String,
    #[serde(default)] pub passed: bool,
    #[serde(default)] pub risk: String,
    #[serde(default)] pub checks: HashMap<String, GateCheck>,
    #[serde(default)] pub issues: Vec<GateIssue>,
    #[serde(default)] pub samples: HashMap<String, Vec<GateSample>>,
    #[serde(default)] pub cleanup: Vec<CleanupAdvice>,
    #[serde(default)] pub summary: String,
    #[serde(default)] pub report_path: String,
    #[serde(default)] pub products: Vec<String>,
    #[serde(default)] pub error: String,
    #[serde(default)] pub meta: serde_json::Value,
    #[serde(default)] pub elapsed_ms: u64,
}

/// 界面目录：四项检查、默认阈值、三种处理路径。
pub fn catalog() -> serde_json::Value {
    serde_json::json!({
        "checks": CHECKS.iter().map(|(key, label, desc)| serde_json::json!({
            "key": key, "label": label, "description": desc
        })).collect::<Vec<_>>(),
        "defaults": {
            "jumpThreshold": default_jump(), "slipThreshold": default_slip(),
            "rotationThreshold": default_rotation(),
            "minKeyDensity": default_min_density(), "maxKeyDensity": default_max_density(),
        },
        "paths": [
            { "key": "recommended", "label": "应用推荐清理", "description": "只写新目录里的清理产物，原文件保持不变" },
            { "key": "review", "label": "仅查看问题", "description": "保留检查报告，不改动任何动作文件" },
            { "key": "reimport", "label": "重新导入", "description": "重新选择本机 BVH / FBX 后再次检查" }
        ],
        "inputs": ["bvh", "fbx"],
        "scriptBundled": !PY_SCRIPT.is_empty(),
    })
}

/// 人话校验：文件、目录、路径、阈值。
pub fn normalize_config(mut cfg: GateConfig) -> Result<GateConfig, String> {
    if cfg.source.trim().is_empty() {
        return Err("还没有选择动作文件。请点「选择文件」从本机挑一个 BVH / FBX 动捕文件。".into());
    }
    let src = PathBuf::from(cfg.source.trim());
    if !src.is_file() {
        return Err(format!("找不到动作文件：{}。请重新从本机选择文件，路径不要手写。", src.display()));
    }
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext != "bvh" && ext != "fbx" {
        return Err(format!("选中的不是 .bvh / .fbx 动作文件（当前是 .{}）。请换一个动捕导出文件。", ext));
    }
    if cfg.out_dir.trim().is_empty() {
        return Err("还没有设置产物目录。请点「选择目录」指定本机保存位置；清理产物只写在这里的新文件。".into());
    }
    if cfg.name.trim().is_empty() { cfg.name = default_name(); }
    if cfg.name.contains('/') || cfg.name.contains('\\') || cfg.name == "." || cfg.name == ".." {
        return Err("动作名称不能包含 / 或 \\。请改成简单的英文 / 数字名称。".into());
    }
    if !["recommended", "review", "reimport"].contains(&cfg.path.as_str()) {
        cfg.path = default_path();
    }
    cfg.jump_threshold = if (0.0..=360.0).contains(&cfg.jump_threshold) { cfg.jump_threshold } else { default_jump() };
    cfg.slip_threshold = if (0.0..=10.0).contains(&cfg.slip_threshold) { cfg.slip_threshold } else { default_slip() };
    cfg.rotation_threshold = if (0.0..=360.0).contains(&cfg.rotation_threshold) { cfg.rotation_threshold } else { default_rotation() };
    cfg.min_key_density = if (0.0..=1000.0).contains(&cfg.min_key_density) { cfg.min_key_density } else { default_min_density() };
    cfg.max_key_density = if cfg.max_key_density > cfg.min_key_density && cfg.max_key_density <= 1000.0 {
        cfg.max_key_density
    } else { default_max_density() };
    cfg.filter_window = cfg.filter_window.clamp(1, 9);
    cfg.source = src.to_string_lossy().to_string();
    cfg.out_dir = PathBuf::from(cfg.out_dir.trim()).to_string_lossy().to_string();
    Ok(cfg)
}

fn tail(text: &str, max: usize) -> String {
    let clean: String = text.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    let n = clean.chars().count();
    if n > max { clean.chars().skip(n - max).collect() } else { clean }
}

fn work_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "forge-motion-gate-{}-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        uuid::Uuid::new_v4().to_string().replace('-', "")[..8].to_string()
    ));
    let _ = fs::create_dir_all(&dir);
    dir
}

struct WorkGuard(PathBuf);
impl Drop for WorkGuard {
    fn drop(&mut self) {
        // 只清理本应用刚创建的临时目录，绝不碰用户选定的动作 / 输出目录。
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn find_python3() -> Option<PathBuf> {
    which::which("python3").ok().or_else(|| crate::path_ext::candidate_paths("python3").into_iter().next())
}

/// 运行随包 Python 脚本：配置 / 结果走 JSON 文件，不解析 stdout。
/// `report` 为可选报告路径（写入配置 JSON，Python 侧读取）；清理路径由 stage 决定。
fn run_script(cfg: &GateConfig, stage: &str, report: Option<&Path>) -> Result<GateResult, String> {
    let guard = WorkGuard(work_dir());
    let cfg_path = guard.0.join("motion-config.json");
    let result_path = guard.0.join("motion-result.json");
    let script = guard.0.join("blender_motion_gate.py");
    fs::write(&script, PY_SCRIPT)
        .map_err(|e| format!("写出随包检查脚本失败：{}。请检查临时目录权限。", e))?;
    let mut value = serde_json::to_value(cfg).map_err(|e| format!("整理动捕配置失败：{}", e))?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("stage".into(), serde_json::json!(stage));
        // 清理产物只在用户明确选择「应用推荐清理」后写；检查 / 导出阶段一律不改文件。
        if stage == "cleanup" {
            obj.insert("path".into(), serde_json::json!("apply"));
        }
        if let Some(p) = report {
            obj.insert("reportPath".into(), serde_json::json!(p.to_string_lossy()));
        }
    }
    fs::write(&cfg_path, serde_json::to_vec_pretty(&value).unwrap_or_default())
        .map_err(|e| format!("写入动捕检查配置失败：{}。请检查临时目录权限。", e))?;
    let is_fbx = Path::new(cfg.source.trim()).extension().and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("fbx")).unwrap_or(false);
    let mut cmd = if is_fbx {
        let blender = crate::blender_tool::find_blender().ok_or_else(|| {
            "检查 FBX 动作需要本机 Blender。请先安装 Blender 桌面版，或改用 BVH 文件。".to_string()
        })?;
        let mut c = Command::new(blender);
        c.arg("--background").arg("--factory-startup").arg("--python").arg(&script);
        c
    } else {
        let py = find_python3().ok_or_else(|| "没有找到 python3，请安装 Python 3 后重试。".to_string())?;
        let mut c = Command::new(py);
        c.arg("-I").arg(&script);
        c
    };
    cmd.env("FORGE_MG_STAGE", stage).env("FORGE_MG_CONFIG", &cfg_path)
        .env("FORGE_MG_RESULT", &result_path)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let started = Instant::now();
    let out = crate::video_tool::run_cmd_with_timeout(&mut cmd, RUN_TIMEOUT, "运行 Blender 动捕质量闸门")?;
    let text = fs::read_to_string(&result_path).map_err(|e| {
        let detail = tail(&String::from_utf8_lossy(&out.stderr), 800);
        format!("动捕检查脚本没有返回结果（{}）。{}请确认本机 Python / Blender 可用。",
            e, if detail.is_empty() { String::new() } else { format!("脚本错误：{}。", detail) })
    })?;
    let mut result: GateResult = serde_json::from_str(&text)
        .map_err(|e| format!("动捕检查结果无法解析：{}。请更新到最新版 Forge 后重试。", e))?;
    if !result.error.is_empty() {
        return Err(format!("动捕质量闸门执行失败：{}。请检查动作文件是否完整。", result.error));
    }
    if let Some(r) = report { result.report_path = r.to_string_lossy().to_string(); }
    if let Some(obj) = serde_json::to_value(&result).ok().and_then(|v| v.as_object().cloned()) {
        let mut obj = obj;
        obj.insert("elapsedMs".into(), serde_json::json!(started.elapsed().as_millis() as u64));
        if let Ok(v) = serde_json::from_value(serde_json::Value::Object(obj)) { result = v; }
    }
    Ok(result)
}

/// 检查报告：只读检查，报告 JSON 写到用户选择的产物目录（不覆盖同名文件）。
pub fn inspect(cfg: GateConfig) -> Result<GateResult, String> {
    let cfg = normalize_config(cfg)?;
    let mut run_cfg = cfg.clone();
    let report_dir = Path::new(&cfg.out_dir).join("motion-gate");
    fs::create_dir_all(&report_dir).map_err(|e| {
        format!("创建动捕报告目录失败：{}。请确认产物目录 {} 可写。", e, cfg.out_dir)
    })?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%f");
    let name = sanitize(&cfg.name);
    let report_path = unique_path(&report_dir, &format!("{}-{}.json", stamp, name));
    let result = run_script(&run_cfg, "inspect", Some(&report_path))?;
    Ok(result)
}

/// 处理路径：recommended 只写清理产物；review / reimport 不动文件。
pub fn apply_path(cfg: GateConfig) -> Result<GateResult, String> {
    let cfg = normalize_config(cfg)?;
    if cfg.path == "review" || cfg.path == "reimport" {
        let chosen = cfg.path.clone();
        let mut r = inspect(cfg)?;
        r.stage = format!("path-{}", chosen);
        return Ok(r);
    }
    let mut run_cfg = cfg.clone();
    run_cfg.name = format!("{}-clean", cfg.name);
    let result = run_script(&run_cfg, "cleanup", None)?;
    if result.products.is_empty() {
        return Err("清理没有产出文件。请检查产物目录是否可写后重试；原始动作文件没有被修改。".into());
    }
    Ok(result)
}

/// 导出前门禁卡片：只有 pass 才能继续；返回结构化 pass/fail。
pub fn export_gate(cfg: GateConfig) -> Result<GateResult, String> {
    let cfg = normalize_config(cfg)?;
    let result = run_script(&cfg, "export", None)?;
    if !result.passed {
        return Ok(result); // 失败项由前端卡片定位，不作为命令错误抛出
    }
    Ok(result)
}

fn sanitize(name: &str) -> String {
    let out: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let mut out = out;
    if out.is_empty() { out = "motion".to_string(); }
    if out.len() > 48 { out.truncate(48); }
    out
}

fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let path = dir.join(file_name);
    if !path.exists() { return path; }
    let stem = Path::new(file_name).file_stem().and_then(|s| s.to_str()).unwrap_or("report");
    let ext = Path::new(file_name).extension().and_then(|e| e.to_str()).unwrap_or("json");
    for n in 2..1000 {
        let candidate = dir.join(format!("{}-{}.{}", stem, n, ext));
        if !candidate.exists() { return candidate; }
    }
    dir.join(format!("{}-overflow.{}", stem, ext))
}

/// 状态：检查项、默认阈值、本机依赖。
pub fn state() -> serde_json::Value {
    let mut v = catalog();
    if let Some(obj) = v.as_object_mut() {
        obj.insert("blender".into(), serde_json::json!({
            "available": crate::blender_tool::find_blender().is_some()
        }));
        obj.insert("python3".into(), serde_json::json!({ "available": find_python3().is_some() }));
    }
    v
}

/// 生成一段供用户本地保存的总结文本（纯文本，不含令牌 / 路径以外的外部内容）。
pub fn summary_text(result: &GateResult) -> String {
    let mut lines = vec![
        format!("动捕质量闸门 · {}", if result.passed { "通过" } else { "未通过" }),
        format!("文件：{}", result.source),
        result.summary.clone(),
    ];
    for (key, check) in result.checks.iter() {
        lines.push(format!("- {}（{}）：{}", check.label, key, check.summary));
    }
    for issue in result.issues.iter().take(12) {
        lines.push(format!("[{}] {} · {}；建议：{}", issue.severity, issue.title, issue.detail, issue.fix));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-mg-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.bvh");
        fs::write(&path, text).unwrap();
        path
    }

    fn bvh(rows: &[[f64; 6]]) -> String {
        let mut s = String::from("HIERARCHY\nROOT Hips\n{\n  JOINT LeftFoot\n  {\n  }\n}\nMOTION\nFRAMES: ")
            .to_string();
        s.push_str(&rows.len().to_string());
        s.push_str("\nFRAME TIME: 0.033333\n");
        for row in rows {
            s.push_str(&format!("{:.4} {:.4} {:.4} {:.4} {:.4} {:.4}\n",
                row[0], row[1], row[2], row[3], row[4], row[5]));
        }
        s
    }

    fn cfg(path: &Path) -> GateConfig {
        GateConfig { source: path.to_string_lossy().to_string(),
            out_dir: path.parent().unwrap().to_string_lossy().to_string(), ..Default::default() }
    }

    #[test]
    fn catalog_lists_four_checks_and_three_paths() {
        let v = catalog();
        assert_eq!(v["checks"].as_array().unwrap().len(), 4);
        let paths = v["paths"].as_array().unwrap();
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[0]["key"], "recommended");
        assert_eq!(paths[1]["key"], "review");
        assert_eq!(paths[2]["key"], "reimport");
        assert!(v["scriptBundled"].as_bool().unwrap());
    }

    #[test]
    fn normalize_config_speaks_human_language() {
        let err = normalize_config(GateConfig::default()).unwrap_err();
        assert!(err.contains("还没有选择动作文件"), "{}", err);
        let err = normalize_config(GateConfig { source: "/no/such/motion.bvh".into(), ..Default::default() }).unwrap_err();
        assert!(err.contains("找不到动作文件"), "{}", err);
        let err = normalize_config(GateConfig { source: "/tmp/a.txt".into(), ..Default::default() }).unwrap_err();
        assert!(err.contains("找不到动作文件"), "{}", err);
    }

    #[test]
    fn bundled_script_is_offline_and_covers_four_checks() {
        assert!(PY_SCRIPT.contains("def parse_bvh"));
        assert!(PY_SCRIPT.contains("curveDensity"));
        assert!(PY_SCRIPT.contains("jumpFrames"));
        assert!(PY_SCRIPT.contains("footSlip"));
        assert!(PY_SCRIPT.contains("abnormalRotation"));
        assert!(!PY_SCRIPT.contains("urllib.request"));
        assert!(!PY_SCRIPT.contains("requests."));
    }

    #[test]
    fn normal_motion_passes_all_checks() {
        let rows: Vec<[f64; 6]> = (0..30).map(|i| {
            let x = (i as f64 * 0.05).sin() * 0.02;
            [x, 0.0, 0.0, 0.0, 0.0, x * 2.0]
        }).collect();
        let path = fixture(&bvh(&rows));
        let r = inspect(cfg(&path)).expect("normal motion should inspect");
        assert!(r.passed, "{} / {:?}", r.summary, r.issues);
        assert!(r.checks.contains_key("curveDensity"));
        assert!(r.checks.contains_key("jumpFrames"));
        assert!(r.checks.contains_key("footSlip"));
        assert!(r.checks.contains_key("abnormalRotation"));
        assert!(Path::new(&r.report_path).is_file());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn jump_frames_are_located_to_bone_and_frame() {
        let mut rows: Vec<[f64; 6]> = (0..30).map(|i| [i as f64 * 0.001, 0.0, 0.0, 0.0, 0.0, 0.0]).collect();
        rows[12] = [50.0, 0.0, 0.0, 0.0, 0.0, 0.0]; // 第 13 帧突然跳 50 单位
        let path = fixture(&bvh(&rows));
        let r = inspect(cfg(&path)).unwrap();
        assert!(!r.passed);
        let jumps = r.samples.get("jumpFrames").unwrap();
        assert!(jumps.iter().any(|s| s.frame == 13), "{:?}", jumps);
        assert!(jumps.iter().any(|s| !s.bone.is_empty()), "{:?}", jumps);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn empty_motion_is_not_reported_as_success() {
        let rows: Vec<[f64; 6]> = (0..30).map(|_| [0.0; 6]).collect();
        let path = fixture(&bvh(&rows));
        let r = inspect(cfg(&path)).unwrap();
        assert!(!r.passed);
        assert!(r.issues.iter().any(|i| i.code.starts_with("curveDensity")), "{:?}", r.issues);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn review_path_never_writes_cleanup_products() {
        let rows: Vec<[f64; 6]> = (0..10).map(|i| [i as f64 * 0.01, 0.0, 0.0, 0.0, 0.0, 0.0]).collect();
        let path = fixture(&bvh(&rows));
        let before = fs::read(&path).unwrap();
        let mut c = cfg(&path);
        c.path = "review".to_string();
        let r = apply_path(c).unwrap();
        assert!(r.products.is_empty());
        assert_eq!(fs::read(&path).unwrap(), before);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn recommended_path_writes_new_file_without_touching_source() {
        let mut rows: Vec<[f64; 6]> = (0..20).map(|i| [i as f64 * 0.01, 0.0, 0.0, 0.0, 0.0, 0.0]).collect();
        rows[10][0] = 99.0;
        let path = fixture(&bvh(&rows));
        let before = fs::read(&path).unwrap();
        let mut c = cfg(&path);
        c.path = "recommended".to_string();
        let r = apply_path(c).unwrap();
        assert_eq!(r.products.len(), 1, "{:?}", r.products);
        assert!(Path::new(&r.products[0]).is_file());
        assert_eq!(fs::read(&path).unwrap(), before, "原文件绝不能被改写");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
