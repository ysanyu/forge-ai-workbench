//! 工具库 · Blender 角色资产质量闸门（纯本地）。
//! 输入 .blend / .fbx / .obj，调用随包 Python 脚本在 Blender 后台检查拓扑、对称、
//! 骨架、权重与形变风险，输出 JSON + HTML 报告。不联网、不安装依赖、不删除用户文件。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::Manager;

const QA_SCRIPT: &str = include_str!("../../scripts/blender_character_qa.py");

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterQaConfig {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub out_dir: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub expected_bones: Vec<String>,
    #[serde(default = "default_symmetry")]
    pub symmetry_tolerance: f64,
    #[serde(default = "default_min_symmetry")]
    pub min_symmetry: f64,
    #[serde(default)]
    pub report_path: String,
}

fn default_symmetry() -> f64 { 0.02 }
fn default_min_symmetry() -> f64 { 0.75 }

impl Default for CharacterQaConfig {
    fn default() -> Self {
        Self {
            source: String::new(), out_dir: String::new(), name: "character".into(),
            mode: "check".into(), expected_bones: Vec::new(),
            symmetry_tolerance: default_symmetry(), min_symmetry: default_min_symmetry(),
            report_path: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QaIssue {
    #[serde(default)] pub code: String,
    #[serde(default)] pub severity: String,
    #[serde(default)] pub title: String,
    #[serde(default)] pub detail: String,
    #[serde(default)] pub fix: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QaCheck {
    #[serde(default)] pub status: String,
    #[serde(default)] pub summary: String,
    #[serde(default)] pub issue_count: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QaResult {
    #[serde(default)] pub stage: String,
    #[serde(default)] pub created_at: String,
    #[serde(default)] pub passed: bool,
    #[serde(default)] pub error: String,
    #[serde(default)] pub checks: HashMap<String, QaCheck>,
    #[serde(default)] pub issues: Vec<QaIssue>,
    #[serde(default)] pub report_path: String,
    #[serde(default)] pub meta: serde_json::Value,
    #[serde(default)] pub elapsed_ms: u64,
}

pub fn catalog() -> serde_json::Value {
    serde_json::json!({
        "checks": [
            {"key":"topology","label":"网格拓扑与部件结构","description":"非流形边、孤立点、面数与 AI 生成网格基础质量"},
            {"key":"symmetry","label":"左右对称与关键点","description":"左右顶点匹配率与标准人形比例风险"},
            {"key":"skeleton","label":"骨架命名与层级","description":"是否具备 Mixamo-like 约定骨骼与骨架层级"},
            {"key":"weights","label":"蒙皮权重与归一化","description":"未加权顶点、权重归一化和高风险关节"},
            {"key":"deform","label":"形变与姿势测试","description":"抬手 / 下蹲 / 转头等极端姿势形变风险"}
        ],
        "formats": ["blend","fbx","obj","glb","gltf"],
        "scriptBundled": !QA_SCRIPT.is_empty(),
    })
}

pub fn normalize_config(mut cfg: CharacterQaConfig) -> Result<CharacterQaConfig, String> {
    let src = PathBuf::from(cfg.source.trim());
    if cfg.source.trim().is_empty() || !src.is_file() {
        return Err(format!("找不到角色模型文件：{}。请重新选择本机 .blend / .fbx / .obj / .glb / .gltf 文件。", cfg.source));
    }
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(ext.as_str(), "blend" | "fbx" | "obj" | "glb" | "gltf") {
        return Err(format!("不支持的文件格式 .{}。请选择 .blend / .fbx / .obj / .glb / .gltf。", ext));
    }
    if cfg.out_dir.trim().is_empty() {
        return Err("还没有设置报告目录。请选择本机输出目录。".into());
    }
    if cfg.name.trim().is_empty() {
        cfg.name = "character".into();
    }
    if cfg.mode.trim().is_empty() { cfg.mode = "check".into(); }
    Ok(cfg)
}

fn find_blender() -> Option<PathBuf> {
    if let Ok(p) = which::which("blender") { return Some(p); }
    for p in ["/Applications/Blender.app/Contents/MacOS/Blender", "/usr/bin/blender"] {
        let pb = PathBuf::from(p);
        if pb.is_file() { return Some(pb); }
    }
    None
}

pub fn run(app: &tauri::AppHandle, cfg: CharacterQaConfig) -> Result<QaResult, String> {
    let cfg = normalize_config(cfg)?;
    let blender = match find_blender() {
        Some(p) => p,
        None => return Err(String::from(
            "没有找到本机 Blender。请安装 Blender 桌面版（macOS 装到 /Applications），再重试。",
        )),
    };
    let root = app.path().app_data_dir().map_err(|e| format!("无法获取应用数据目录：{}", e))?
        .join("character-qa");
    fs::create_dir_all(&root).map_err(|e| format!("创建角色质量报告目录失败：{}", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let config_path = root.join(format!("{}-{}.config.json", stamp, cfg.name));
    let result_path = root.join(format!("{}-{}.result.json", stamp, cfg.name));
    let report_path = Path::new(&cfg.out_dir).join(format!("forge-角色质量报告-{}-{}.html", cfg.name, stamp));
    let mut final_cfg = cfg.clone();
    final_cfg.report_path = report_path.to_string_lossy().to_string();
    fs::write(&config_path, serde_json::to_string_pretty(&final_cfg).map_err(|e| format!("序列化配置失败：{}", e))?)
        .map_err(|e| format!("写入配置失败：{}", e))?;
    let script_path = root.join("blender_character_qa.py");
    fs::write(&script_path, QA_SCRIPT).map_err(|e| format!("写入检查脚本失败：{}", e))?;

    let status = Command::new(&blender)
        .arg("--background")
        .arg("--python")
        .arg(&script_path)
        .env("FORGE_CHAR_QA_CONFIG", &config_path)
        .env("FORGE_CHAR_QA_RESULT", &result_path)
        .current_dir(&root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .status()
        .map_err(|e| format!("启动 Blender 失败：{}", e))?;
    if !status.success() {
        return Err(format!("Blender 质量检查失败（退出码 {:?}）。请确认模型文件可正常打开。", status.code()));
    }
    let text = fs::read_to_string(&result_path).map_err(|e| format!("读取检查结果失败：{}", e))?;
    let result: QaResult = serde_json::from_str(&text).map_err(|e| format!("解析检查结果失败：{}", e))?;
    // 报告与结果写回用户选择的工作目录（应用产物，不覆盖用户模型文件）。
    let work_result_path = Path::new(&final_cfg.out_dir).join("forge-角色质量-result.json");
    let _ = fs::write(
        &work_result_path,
        serde_json::to_string_pretty(&result).unwrap_or_default(),
    );
    let logger = app.state::<crate::logger::Logger>();
    logger.log("INFO", "character-qa", &format!("角色质量检查完成：{}，通过={}", final_cfg.source, result.passed));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_lists_five_character_gates() {
        let c = catalog();
        let checks = c.get("checks").and_then(|v| v.as_array()).unwrap();
        assert_eq!(checks.len(), 5);
        assert!(checks.iter().any(|x| x.get("key").and_then(|v| v.as_str()) == Some("deform")));
    }

    #[test]
    fn normalize_rejects_unsupported_format() {
        let dir = std::env::temp_dir().join(format!("forge-char-qa-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("x.txt");
        fs::write(&bad, "x").unwrap();
        let cfg = CharacterQaConfig { source: bad.to_string_lossy().to_string(), out_dir: dir.to_string_lossy().to_string(), ..Default::default() };
        assert!(normalize_config(cfg).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
