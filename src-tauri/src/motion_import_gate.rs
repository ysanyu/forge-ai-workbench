//! 工具库 · Blender / Sculta：动作导入质量闸门（BVH / GLB）。
//!
//! 与 `motion_gate`（导入后曲线体检）并列，本模块专注「BVH/GLB 导入前先体检」：
//! 骨骼命名一致性、帧率、根节点位移、异常跳跃与空帧五项检查；给出可预览的清理
//! 建议；导出前门禁失败时阻止覆盖原文件，并列出具体修复项。
//!
//! 实现约束：纯 Rust 静态解析，不联网、不安装依赖、不执行用户文件里的脚本；
//! 检查只读，清理预览只返回文本，导出门禁在失败时直接返回 blocked，原文件永不改写。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const CHECKS: &[(&str, &str, &str)] = &[
    ("boneNaming", "骨骼命名一致性", "骨骼命名是否规范、来源间是否一致、是否存在重复/空名"),
    ("frameRate", "帧率", "导入帧率是否与目标帧率一致，是否偏离常见帧率"),
    ("rootMotion", "根节点位移", "根节点位移幅度是否异常（过大/突变）"),
    ("jumpFrames", "异常跳跃", "相邻帧位移突变是否超过阈值"),
    ("emptyFrames", "空帧", "连续无变化的帧是否超过占比阈值"),
];

fn default_fps() -> f64 { 30.0 }
fn default_root_limit() -> f64 { 2.0 }
fn default_jump_limit() -> f64 { 0.5 }
fn default_empty_ratio() -> f64 { 0.6 }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportGateConfig {
    #[serde(default)]
    pub source: String,
    /// 目标帧率；BVH 从 Frame Time 推导，GLB 从动画采样器推导，与该值比对。
    #[serde(default = "default_fps")]
    pub expected_fps: f64,
    /// 根位移单帧幅度上限（米）。
    #[serde(default = "default_root_limit")]
    pub root_limit: f64,
    /// 相邻帧位移突变上限（米）。
    #[serde(default = "default_jump_limit")]
    pub jump_limit: f64,
    /// 连续空帧占比上限（0~1）。
    #[serde(default = "default_empty_ratio")]
    pub empty_ratio: f64,
}

impl Default for ImportGateConfig {
    fn default() -> Self {
        Self {
            source: String::new(),
            expected_fps: default_fps(),
            root_limit: default_root_limit(),
            jump_limit: default_jump_limit(),
            empty_ratio: default_empty_ratio(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportGateIssue {
    #[serde(default)] pub code: String,
    #[serde(default)] pub severity: String,
    #[serde(default)] pub title: String,
    #[serde(default)] pub detail: String,
    #[serde(default)] pub fix: String,
    #[serde(default)] pub bone: String,
    #[serde(default)] pub frame: usize,
    #[serde(default)] pub value: f64,
    #[serde(default)] pub threshold: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportGateCheck {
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
    #[serde(default)] pub detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ImportGateResult {
    #[serde(default)] pub stage: String,
    #[serde(default)] pub source: String,
    #[serde(default)] pub source_kind: String,
    #[serde(default)] pub passed: bool,
    #[serde(default)] pub blocked: bool,
    #[serde(default)] pub risk: String,
    #[serde(default)] pub checks: HashMap<String, ImportGateCheck>,
    #[serde(default)] pub issues: Vec<ImportGateIssue>,
    #[serde(default)] pub samples: HashMap<String, Vec<ImportGateIssue>>,
    #[serde(default)] pub cleanup: Vec<CleanupAdvice>,
    #[serde(default)] pub summary: String,
    #[serde(default)] pub meta: serde_json::Value,
}

#[derive(Clone, Debug, Default)]
struct MotionData {
    bones: Vec<String>,
    fps: f64,
    /// 每帧的根节点平移 (x, y, z)；从 BVH 根通道或 GLB 根骨骼采样器提取。
    root: Vec<[f64; 3]>,
    /// 所有通道逐帧数值，用于跳跃 / 空帧检测。
    rows: Vec<Vec<f64>>,
    source_kind: String,
}

/// 前端目录：检查项、默认阈值、支持的格式。
pub fn catalog() -> serde_json::Value {
    serde_json::json!({
        "checks": CHECKS.iter().map(|(key, label, desc)| serde_json::json!({
            "key": key, "label": label, "description": desc
        })).collect::<Vec<_>>(),
        "defaults": {
            "expectedFps": default_fps(), "rootLimit": default_root_limit(),
            "jumpLimit": default_jump_limit(), "emptyRatio": default_empty_ratio(),
        },
        "inputs": ["bvh", "glb"],
        "offline": true,
    })
}

/// 说人话的配置校验；只接受本机 .bvh / .glb 文件。
pub fn normalize_config(mut cfg: ImportGateConfig) -> Result<ImportGateConfig, String> {
    if cfg.source.trim().is_empty() {
        return Err("还没有选择动作文件。请点「选择文件」从本机挑一个 BVH / GLB 动作文件。".into());
    }
    let src = PathBuf::from(cfg.source.trim());
    if !src.is_file() {
        return Err(format!("找不到动作文件：{}。请重新从本机选择文件，路径不要手写。", src.display()));
    }
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext != "bvh" && ext != "glb" {
        return Err(format!("选中的不是 .bvh / .glb 动作文件（当前是 .{}）。请换一个动作导出文件。", ext));
    }
    if !(1.0..=240.0).contains(&cfg.expected_fps) { cfg.expected_fps = default_fps(); }
    if !(0.01..=100.0).contains(&cfg.root_limit) { cfg.root_limit = default_root_limit(); }
    if !(0.01..=100.0).contains(&cfg.jump_limit) { cfg.jump_limit = default_jump_limit(); }
    if !(0.0..=1.0).contains(&cfg.empty_ratio) { cfg.empty_ratio = default_empty_ratio(); }
    cfg.source = src.to_string_lossy().to_string();
    Ok(cfg)
}

fn issue(code: &str, severity: &str, title: &str, detail: String, fix: &str) -> ImportGateIssue {
    ImportGateIssue {
        code: code.into(), severity: severity.into(), title: title.into(), detail,
        fix: fix.into(), ..Default::default()
    }
}

fn clean_bone(name: &str) -> String {
    name.trim().trim_matches(|c| c == '"' || c == '\'').to_string()
}

fn parse_bvh(path: &Path) -> Result<MotionData, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("读取 BVH 失败：{}。请确认文件是 UTF-8 文本且未被其他程序占用。", e))?;
    let lines: Vec<&str> = text.lines().collect();
    let motion = lines.iter().position(|l| l.trim().eq_ignore_ascii_case("MOTION"))
        .ok_or_else(|| "这个 BVH 没有 MOTION 段，可能不是完整的动作文件。请重新从动捕软件导出。".to_string())?;
    let mut frames_decl = 0usize;
    let mut frame_time = 1.0 / 30.0;
    let mut row_start = motion + 1;
    for line in lines.iter().take(motion + 6).skip(motion + 1) {
        let up = line.trim().to_ascii_uppercase();
        if let Some(v) = up.strip_prefix("FRAMES:") {
            frames_decl = v.trim().parse().unwrap_or(0);
            row_start += 1;
        } else if let Some(v) = up.strip_prefix("FRAME TIME:") {
            frame_time = v.trim().parse().unwrap_or(frame_time);
            row_start += 1;
        }
    }
    let mut rows = Vec::new();
    for line in lines.iter().skip(row_start) {
        let s = line.trim();
        if s.is_empty() { continue; }
        let nums: Vec<f64> = s.replace(',', " ").split_whitespace()
            .filter_map(|p| p.parse::<f64>().ok()).collect();
        if !nums.is_empty() { rows.push(nums); }
    }
    if rows.is_empty() {
        return Err("这个 BVH 没有可读取的动作帧。请确认动捕软件确实导出了动作，而不是空文件。".into());
    }
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    for row in &mut rows { row.resize(width, 0.0); }
    let bones: Vec<String> = lines[..motion].iter().filter_map(|l| {
        let t = l.trim();
        if t.len() >= 6 && t[..6].eq_ignore_ascii_case("JOINT ") {
            Some(clean_bone(&t[6..]))
        } else { None }
    }).collect();
    // BVH 根通道固定为前三个位置值（Xposition / Yposition / Zposition）。
    let root = rows.iter().map(|r| {
        let mut it = r.iter().copied();
        [it.next().unwrap_or(0.0), it.next().unwrap_or(0.0), it.next().unwrap_or(0.0)]
    }).collect();
    Ok(MotionData {
        bones,
        fps: if frame_time > 0.0 { 1.0 / frame_time } else { 30.0 },
        root,
        rows,
        source_kind: "bvh".into(),
        // frames_decl 只用于元信息一致性提示，不据其伪造帧。
    }).map(|mut d| {
        if frames_decl > 0 && frames_decl != d.rows.len() {
            d.source_kind = format!("bvh(declared {} frames)", frames_decl);
        }
        d
    })
}

fn read_glb_accessor(bytes: &[u8], view: &serde_json::Value, acc: &serde_json::Value) -> Vec<f32> {
    let comps = match acc.get("type").and_then(|v| v.as_str()) {
        Some("VEC3") => 3usize,
        Some("VEC2") => 2,
        Some("VEC4") => 4,
        _ => 1,
    };
    let count = acc.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let offset = view.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize
        + acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let stride = view.get("byteStride").and_then(|v| v.as_u64()).unwrap_or((comps * 4) as u64) as usize;
    let mut out = Vec::with_capacity(count.saturating_mul(comps));
    for i in 0..count {
        for c in 0..comps {
            let p = offset + i * stride + c * 4;
            if p + 4 > bytes.len() { return out; }
            let v = f32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]]);
            out.push(if v.is_finite() { v } else { 0.0 });
        }
    }
    out
}

fn parse_glb(path: &Path) -> Result<MotionData, String> {
    let bytes = fs::read(path)
        .map_err(|e| format!("读取 GLB 失败：{}。请确认文件未被其他程序占用。", e))?;
    if bytes.len() < 20 || &bytes[..4] != b"glTF" {
        return Err("这个 GLB 文件头不正确，可能不是完整的 glTF 二进制文件。请重新导出后重试。".into());
    }
    let json_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let json_type = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if json_type != 0x4E4F534A || 20usize.saturating_add(json_len) > bytes.len() {
        return Err("这个 GLB 的 JSON 段损坏，无法读取动作。请重新导出后重试。".into());
    }
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + json_len])
        .map_err(|e| format!("解析 GLB 动作描述失败：{}。请换一个 glTF 动画文件。", e))?;
    let names = json.get("nodes").and_then(|v| v.as_array())
        .map(|a| a.iter().map(|n| clean_bone(n.get("name").and_then(|v| v.as_str()).unwrap_or(""))).collect::<Vec<_>>())
        .unwrap_or_default();
    let mut bin: Option<&[u8]> = None;
    let mut offset = 20usize.saturating_add(json_len);
    while offset + 8 <= bytes.len() {
        let len = u32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]]) as usize;
        let typ = u32::from_le_bytes([bytes[offset + 4], bytes[offset + 5], bytes[offset + 6], bytes[offset + 7]]);
        let start = offset + 8;
        if start + len > bytes.len() { break; }
        if typ == 0x004E4942 { bin = Some(&bytes[start..start + len]); }
        offset = start + len;
    }
    let bin = bin.ok_or_else(|| "这个 GLB 没有二进制数据段，无法读取动作曲线。请导出为带动画的 .glb。".to_string())?;
    let buffer_views = json.get("bufferViews").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let accessors = json.get("accessors").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let anims = json.get("animations").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    if anims.is_empty() {
        return Err("这个 GLB 没有动画片段（animations）。请导出带动作的 glTF 二进制文件。".into());
    }
    let anim = &anims[0];
    let channels = anim.get("channels").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let samplers = anim.get("samplers").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mut time: Vec<f32> = Vec::new();
    let mut translation: Vec<f32> = Vec::new();
    let mut root_node = 0usize;
    for ch in &channels {
        let node = ch.get("target").and_then(|v| v.get("node")).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let path = ch.get("target").and_then(|v| v.get("path")).and_then(|v| v.as_str()).unwrap_or("");
        let sampler = ch.get("sampler").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let s = match samplers.get(sampler) { Some(s) => s, None => continue };
        let input = s.get("input").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let output = s.get("output").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let tacc = match accessors.get(input) { Some(a) => a, None => continue };
        let oacc = match accessors.get(output) { Some(a) => a, None => continue };
        let tview = match buffer_views.get(tacc.get("bufferView").and_then(|v| v.as_u64()).unwrap_or(0) as usize) { Some(v) => v, None => continue };
        let oview = match buffer_views.get(oacc.get("bufferView").and_then(|v| v.as_u64()).unwrap_or(0) as usize) { Some(v) => v, None => continue };
        if path == "translation" && translation.is_empty() {
            translation = read_glb_accessor(bin, oview, oacc);
            time = read_glb_accessor(bin, tview, tacc);
            root_node = node;
        }
    }
    if time.is_empty() {
        // 没有位移曲线时取任意采样器的时间轴。
        for s in &samplers {
            let input = s.get("input").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            if let Some(acc) = accessors.get(input) {
                if let Some(view) = buffer_views.get(acc.get("bufferView").and_then(|v| v.as_u64()).unwrap_or(0) as usize) {
                    time = read_glb_accessor(bin, view, acc);
                    break;
                }
            }
        }
    }
    if time.is_empty() { return Err("这个 GLB 的动作采样器没有时间轴数据。请重新导出动作。".into()); }
    let frames = time.len();
    let duration = time[frames - 1] - time[0];
    let fps = if duration > 0.0 { (frames - 1) as f64 / duration as f64 } else { 30.0 };
    let root = if translation.len() >= frames * 3 {
        (0..frames).map(|i| {
            let j = i * 3;
            [translation[j] as f64, translation[j + 1] as f64, translation[j + 2] as f64]
        }).collect()
    } else {
        vec![[0.0; 3]; frames]
    };
    // 用所有 VEC3 位置采样器拼出逐帧通道，供跳跃 / 空帧检测。
    let mut rows: Vec<Vec<f64>> = vec![Vec::new(); frames];
    for ch in &channels {
        let path = ch.get("target").and_then(|v| v.get("path")).and_then(|v| v.as_str()).unwrap_or("");
        if path != "translation" { continue; }
        let sampler = ch.get("sampler").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let s = match samplers.get(sampler) { Some(s) => s, None => continue };
        let output = s.get("output").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let acc = match accessors.get(output) { Some(a) => a, None => continue };
        let view = match buffer_views.get(acc.get("bufferView").and_then(|v| v.as_u64()).unwrap_or(0) as usize) { Some(v) => v, None => continue };
        let vals = read_glb_accessor(bin, view, acc);
        for (i, row) in rows.iter_mut().enumerate() {
            let j = i * 3;
            if j + 2 < vals.len() {
                row.push(vals[j] as f64);
                row.push(vals[j + 1] as f64);
                row.push(vals[j + 2] as f64);
            }
        }
    }
    if rows.iter().all(|r| r.is_empty()) { rows = root.iter().map(|p| p.to_vec()).collect(); }
    Ok(MotionData { bones: names, fps, root, rows, source_kind: "glb".into() })
        .map(|mut d| { d.source_kind = format!("glb(node {})", root_node); d })
}

fn bad_bone_name(name: &str) -> bool {
    let n = name.trim();
    if n.is_empty() { return true; }
    if n.len() > 64 { return true; }
    // 常见规范：骨骼名用英文字母 / 数字 / _ - .，允许中文名但拒绝控制字符和路径分隔符。
    if n.chars().any(|c| c.is_control() || c == '/' || c == '\\' || c == ':') { return true; }
    !n.chars().next().map(|c| c.is_alphabetic() || c == '_').unwrap_or(false)
}

fn analyse(data: &MotionData, cfg: &ImportGateConfig) -> ImportGateResult {
    let mut r = ImportGateResult {
        stage: "inspect".into(),
        source: cfg.source.clone(),
        source_kind: data.source_kind.clone(),
        meta: serde_json::json!({
            "bones": data.bones.len(), "frames": data.rows.len(),
            "fps": (data.fps * 100.0).round() / 100.0,
        }),
        ..Default::default()
    };

    // 1. 骨骼命名一致性：空名 / 重复 / 不规范命名都按来源格式分组报告。
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut bad: Vec<String> = Vec::new();
    let mut dup: Vec<String> = Vec::new();
    for b in &data.bones {
        if bad_bone_name(b) { bad.push(b.clone()); }
        let key = b.trim().to_ascii_lowercase();
        *seen.entry(key).or_insert(0) += 1;
    }
    for (name, n) in &seen { if *n > 1 { dup.push(name.clone()); } }
    let bone_samples: Vec<ImportGateIssue> = bad.iter().take(20).map(|b| ImportGateIssue {
        code: "boneNaming:invalid".into(), severity: "warn".into(), title: "骨骼命名不规范".into(),
        detail: format!("骨骼「{}」含控制字符 / 路径分隔符或首字母非法。", b),
        fix: "在 Blender / 动捕软件里改为英文 / 数字 / 下划线命名，再做重定向。".into(),
        bone: b.clone(), ..Default::default()
    }).chain(dup.iter().take(20).map(|b| ImportGateIssue {
        code: "boneNaming:duplicate".into(), severity: "warn".into(), title: "骨骼名重复".into(),
        detail: format!("骨骼名「{}」出现多次，重定向时可能指向错误骨骼。", b),
        fix: "给重复骨骼加左右后缀（如 _L / _R）后重新导入。".into(),
        bone: b.clone(), ..Default::default()
    })).collect();
    let bone_status = if bad.is_empty() && dup.is_empty() { "pass" } else { "warn" };
    r.checks.insert("boneNaming".into(), ImportGateCheck {
        status: bone_status.into(), label: "骨骼命名一致性".into(),
        summary: format!("{} 根骨骼，{} 处命名问题", data.bones.len(), bone_samples.len()),
    });
    if !bone_samples.is_empty() {
        r.issues.push(issue("boneNaming:mismatch", "warn", "骨骼命名不一致",
            format!("发现 {} 处命名问题；首例：{}", bone_samples.len(), bone_samples[0].detail),
            "统一骨骼命名规范后再做跨来源重定向；清理预览只提示，不会重命名原文件。"));
    }
    r.samples.insert("boneNaming".into(), bone_samples);

    // 2. 帧率：与目标帧率偏差 > 5%、或非 24/25/30/50/60 常见帧率时警告。
    let fps = data.fps;
    let diff = if cfg.expected_fps > 0.0 { (fps - cfg.expected_fps).abs() / cfg.expected_fps } else { 0.0 };
    let common = [24.0, 25.0, 30.0, 50.0, 60.0].iter().any(|v| (fps - v).abs() / v < 0.02);
    if fps <= 0.0 || diff > 0.05 || !common {
        r.issues.push(issue("frameRate:mismatch", "warn", "帧率不一致",
            format!("动作帧率 {:.2} fps，目标 {:.2} fps（偏差 {:.1}%）。", fps, cfg.expected_fps, diff * 100.0),
            "导出前在项目设置里统一帧率，或在 Blender 场景里按目标帧率重采样动作。"));
    }
    r.checks.insert("frameRate".into(), ImportGateCheck {
        status: if fps <= 0.0 || diff > 0.05 || !common { "warn" } else { "pass" }.into(),
        label: "帧率".into(), summary: format!("{:.2} fps（目标 {:.2}）", fps, cfg.expected_fps),
    });

    // 3. 根节点位移：逐帧幅度超过上限、或总位移异常（>100 米）视为高风险。
    let mut root_samples: Vec<ImportGateIssue> = Vec::new();
    let mut total_root = 0.0f64;
    for i in 0..data.root.len() {
        let p = data.root[i];
        let mag = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        if mag > cfg.root_limit || !mag.is_finite() {
            root_samples.push(ImportGateIssue {
                code: "rootMotion:excess".into(), severity: "error".into(), title: "根节点位移异常".into(),
                detail: format!("第 {} 帧根节点位移幅值 {:.3} m，上限 {:.3} m。", i + 1, mag, cfg.root_limit),
                fix: "检查动捕追踪是否丢失参考坐标；用根节点清零或限制位移后重新导入。".into(),
                bone: "root".into(), frame: i + 1, value: mag, threshold: cfg.root_limit,
            });
        }
        if i > 0 {
            let q = data.root[i - 1];
            total_root += ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
        }
    }
    if total_root > 100.0 {
        root_samples.push(ImportGateIssue {
            code: "rootMotion:drift".into(), severity: "error".into(), title: "根节点累计漂移过大".into(),
            detail: format!("整段根位移累计 {:.1} m，超过 100 m，常见于追踪坐标漂移。", total_root),
            fix: "在动捕软件里做根节点复位或轨迹平滑，再重新导出。".into(),
            bone: "root".into(), ..Default::default()
        });
    }
    root_samples.truncate(40);
    r.checks.insert("rootMotion".into(), ImportGateCheck {
        status: if root_samples.is_empty() { "pass" } else { "error" }.into(),
        label: "根节点位移".into(),
        summary: format!("累计 {:.2} m，{} 处越界", total_root, root_samples.len()),
    });
    if !root_samples.is_empty() {
        r.issues.push(issue("rootMotion:abnormal", "error", "根节点位移异常",
            format!("{} 处根节点位移越界，首例：{}", root_samples.len(), root_samples[0].detail),
            "先复位根坐标再导出；不要直接覆盖原文件，清理建议只会写到新文件。"));
    }
    r.samples.insert("rootMotion".into(), root_samples);

    // 4. 异常跳跃：所有通道相邻帧位移差值超过阈值时定位骨骼与帧号。
    let mut jump_samples: Vec<ImportGateIssue> = Vec::new();
    for i in 1..data.rows.len() {
        let (cur, prev) = (&data.rows[i], &data.rows[i - 1]);
        for (j, v) in cur.iter().enumerate() {
            let delta = (*v - prev.get(j).copied().unwrap_or(0.0)).abs();
            if delta > cfg.jump_limit && delta.is_finite() {
                let bone = data.bones.get(j / 3).cloned().unwrap_or_else(|| "root".into());
                jump_samples.push(ImportGateIssue {
                    code: "jumpFrames:spike".into(), severity: "error".into(), title: "异常跳跃".into(),
                    detail: format!("骨骼「{}」第 {} 帧通道 {} 相邻帧变化 {:.3} m，阈值 {:.3} m。",
                        bone, i + 1, j % 3, delta, cfg.jump_limit),
                    fix: "在曲线编辑器里检查该帧前后是否丢帧；平滑突变后重新导入。".into(),
                    bone, frame: i + 1, value: delta, threshold: cfg.jump_limit,
                });
                if jump_samples.len() >= 40 { break; }
            }
        }
        if jump_samples.len() >= 40 { break; }
    }
    r.checks.insert("jumpFrames".into(), ImportGateCheck {
        status: if jump_samples.is_empty() { "pass" } else { "error" }.into(),
        label: "异常跳跃".into(), summary: format!("{} 处突变", jump_samples.len()),
    });
    if !jump_samples.is_empty() {
        r.issues.push(issue("jumpFrames:spike", "error", "异常跳跃",
            format!("发现 {} 处相邻帧突变，首例：{}", jump_samples.len(), jump_samples[0].detail),
            "用推荐清理平滑突变帧，或仅在预览中查看具体骨骼与帧号后手动修复。"));
    }
    r.samples.insert("jumpFrames".into(), jump_samples);

    // 5. 空帧：连续无变化帧占比超过阈值时按最长连续段报告。
    let mut longest = 0usize;
    let mut current = 0usize;
    let mut start = 0usize;
    let mut longest_start = 0usize;
    let mut empty_total = 0usize;
    for i in 1..data.rows.len() {
        let changed = data.rows[i].iter().zip(data.rows[i - 1].iter())
            .any(|(a, b)| (*a - *b).abs() > 1e-5);
        if changed {
            current = 0;
        } else {
            if current == 0 { start = i; }
            current += 1;
            empty_total += 1;
            if current > longest { longest = current; longest_start = start; }
        }
    }
    let ratio = if data.rows.len() > 1 { empty_total as f64 / (data.rows.len() - 1) as f64 } else { 1.0 };
    let empty_samples = if ratio > cfg.empty_ratio {
        vec![ImportGateIssue {
            code: "emptyFrames:stale".into(), severity: "error".into(), title: "空帧过多".into(),
            detail: format!("连续空帧占比 {:.1}%（阈值 {:.1}%），最长 {} 帧（第 {}~{} 帧）。",
                ratio * 100.0, cfg.empty_ratio * 100.0, longest, longest_start + 1, longest_start + longest + 1),
            fix: "确认录制时没有长时间静止或导出丢帧；必要时重新导入有效动作段。".into(),
            bone: "all".into(), frame: longest_start + 1, ..Default::default()
        }]
    } else { Vec::new() };
    r.checks.insert("emptyFrames".into(), ImportGateCheck {
        status: if empty_samples.is_empty() { "pass" } else { "error" }.into(),
        label: "空帧".into(), summary: format!("空帧占比 {:.1}%，最长 {} 帧", ratio * 100.0, longest),
    });
    if !empty_samples.is_empty() {
        r.issues.push(empty_samples[0].clone());
    }
    r.samples.insert("emptyFrames".into(), empty_samples);

    let errors = r.issues.iter().filter(|i| i.severity == "error").count();
    let warns = r.issues.len() - errors;
    r.passed = errors == 0;
    r.risk = if errors > 0 { "high".into() } else if warns > 0 { "medium".into() } else { "low".into() };
    r.summary = format!("{} 项失败 / {} 项警告；骨骼 {} 根，{} 帧，{:.2} fps。",
        errors, warns, data.bones.len(), data.rows.len(), fps);

    // 清理建议：只描述本机可执行的下一步，不改名 / 不写文件。
    if !r.samples["boneNaming"].is_empty() {
        r.cleanup.push(CleanupAdvice { key: "normalizeNames".into(), label: "统一骨骼命名".into(),
            target: r.samples["boneNaming"][0].bone.clone(), detail: "先在新骨骼命名规范下重新绑定，不改写源文件。".into() });
    }
    if diff > 0.05 {
        r.cleanup.push(CleanupAdvice { key: "resampleFps".into(), label: "按目标帧率重采样".into(),
            target: "timeline".into(), detail: format!("将 {:.2} fps 重采样为 {:.2} fps。", fps, cfg.expected_fps) });
    }
    if !r.samples["rootMotion"].is_empty() {
        r.cleanup.push(CleanupAdvice { key: "resetRoot".into(), label: "根节点轨迹复位".into(),
            target: "root".into(), detail: "清零根轨迹漂移，只写清理预览里指定的新文件。".into() });
    }
    if !r.samples["jumpFrames"].is_empty() {
        r.cleanup.push(CleanupAdvice { key: "smoothJump".into(), label: "平滑跳跃帧".into(),
            target: r.samples["jumpFrames"][0].bone.clone(), detail: "对突变帧前后做滑动均值滤波。".into() });
    }
    if !r.samples["emptyFrames"].is_empty() {
        r.cleanup.push(CleanupAdvice { key: "trimEmpty".into(), label: "裁掉连续空帧".into(),
            target: "timeline".into(), detail: "仅预览裁剪范围，确认前不动原始文件。".into() });
    }
    r
}

fn load(cfg: &ImportGateConfig) -> Result<MotionData, String> {
    let path = Path::new(&cfg.source);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "bvh" => parse_bvh(path),
        "glb" => parse_glb(path),
        _ => Err("只支持 BVH / GLB 动作文件。请换一个动作导出文件。".into()),
    }
}

/// 导入前体检：只读检查，返回五项检查结果与清理建议。
pub fn inspect(cfg: ImportGateConfig) -> Result<ImportGateResult, String> {
    let cfg = normalize_config(cfg)?;
    let data = load(&cfg)?;
    Ok(analyse(&data, &cfg))
}

/// 清理建议预览：只生成可读文本，不执行、不写文件、不覆盖原文件。
pub fn cleanup_preview(cfg: ImportGateConfig) -> Result<String, String> {
    let r = inspect(cfg)?;
    let mut lines = vec![
        "【动作导入清理建议预览 · 未执行】".to_string(),
        format!("源文件：{}", r.source),
        format!("结论：{}", r.summary),
        String::new(),
        "建议按以下顺序处理（全部只在本机新文件上操作，原文件保持不变）：".to_string(),
    ];
    if r.cleanup.is_empty() {
        lines.push("没有需要清理的项目，可以直接导入。".into());
    } else {
        for (i, a) in r.cleanup.iter().enumerate() {
            lines.push(format!("{}. {}（目标：{}）——{}", i + 1, a.label, a.target, a.detail));
        }
    }
    lines.push(String::new());
    lines.push("确认后由 Forge 在产物目录写入新文件；同名自动加序号，绝不覆盖原文件。".into());
    Ok(lines.join("\n"))
}

/// 导出前门禁：失败时返回 blocked=true，列出具体修复项；不覆盖原文件。
pub fn export_gate(cfg: ImportGateConfig) -> Result<ImportGateResult, String> {
    let mut r = inspect(cfg)?;
    r.stage = "export".into();
    r.blocked = !r.passed;
    if r.blocked {
        let fixes: Vec<String> = r.issues.iter().map(|i| format!("[{}] {}：{}", i.severity, i.title, i.fix)).collect();
        r.summary = format!("导出已阻止：{}。具体修复项：\n{}", r.summary, fixes.join("\n"));
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-import-gate-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        fs::write(&p, text).unwrap();
        p
    }

    fn bvh(rows: &[[f64; 3]], bones: &[&str], frame_time: f64) -> String {
        let mut s = String::from("HIERARCHY\nROOT Hips\n{\n");
        for b in bones { s.push_str(&format!("  JOINT {}\n  {{\n  }}\n", b)); }
        s.push_str("}\nMOTION\nFRAMES: ");
        s.push_str(&rows.len().to_string());
        s.push_str(&format!("\nFRAME TIME: {:.6}\n", frame_time));
        for row in rows {
            s.push_str(&format!("{:.4} {:.4} {:.4}\n", row[0], row[1], row[2]));
        }
        s
    }

    fn cfg(p: &Path) -> ImportGateConfig {
        ImportGateConfig { source: p.to_string_lossy().to_string(), ..Default::default() }
    }

    #[test]
    fn catalog_lists_five_checks_and_supported_formats() {
        let c = catalog();
        assert_eq!(c["checks"].as_array().unwrap().len(), 5);
        assert_eq!(c["inputs"].as_array().unwrap().len(), 2);
        assert_eq!(c["inputs"][0], "bvh");
        assert_eq!(c["inputs"][1], "glb");
    }

    #[test]
    fn config_validation_speaks_human_language() {
        let err = normalize_config(ImportGateConfig::default()).unwrap_err();
        assert!(err.contains("选择动作文件"), "{}", err);
        let err = normalize_config(ImportGateConfig { source: "/no/such/a.bvh".into(), ..Default::default() }).unwrap_err();
        assert!(err.contains("找不到动作文件"), "{}", err);
    }

    #[test]
    fn frame_rate_mismatch_is_reported() {
        // 20 fps 与目标 30 fps 偏差超过 5%，必须报警。
        let rows: Vec<[f64; 3]> = (0..30).map(|i| [(i as f64 * 0.001).sin() * 0.01, 0.0, 0.0]).collect();
        let p = fixture("fps.bvh", &bvh(&rows, &["Hips", "LeftFoot"], 0.05));
        let r = inspect(cfg(&p)).unwrap();
        let check = &r.checks["frameRate"];
        assert_eq!(check.status, "warn", "{:?}", r.issues);
        assert!(check.summary.contains("20.00"), "{}", check.summary);
        assert!(r.issues.iter().any(|i| i.code == "frameRate:mismatch"));
    }

    #[test]
    fn root_motion_excess_is_located_to_frame() {
        let mut rows: Vec<[f64; 3]> = (0..30).map(|_| [0.0, 1.0, 0.0]).collect();
        rows[12] = [40.0, 1.0, 0.0]; // 单帧 40 米，超出默认 2 米上限
        let p = fixture("root.bvh", &bvh(&rows, &["Hips"], 1.0 / 30.0));
        let r = inspect(cfg(&p)).unwrap();
        assert!(!r.passed);
        assert_eq!(r.checks["rootMotion"].status, "error");
        let samples = &r.samples["rootMotion"];
        assert!(samples.iter().any(|s| s.frame == 13 && s.value > 30.0), "{:?}", samples);
    }

    #[test]
    fn jump_detection_points_to_bone_and_frame() {
        let mut rows: Vec<[f64; 3]> = (0..30).map(|i| [i as f64 * 0.01, 1.0, 0.0]).collect();
        rows[9] = [50.0, 1.0, 0.0]; // 相邻帧跳 49.9 米
        let p = fixture("jump.bvh", &bvh(&rows, &["Hips", "LeftFoot", "RightFoot"], 1.0 / 30.0));
        let r = inspect(cfg(&p)).unwrap();
        assert!(!r.passed);
        let jumps = &r.samples["jumpFrames"];
        assert!(jumps.iter().any(|j| j.frame == 10 && !j.bone.is_empty()), "{:?}", jumps);
        assert!(r.issues.iter().any(|i| i.code == "jumpFrames:spike"));
    }

    #[test]
    fn empty_frames_are_not_treated_as_success() {
        let rows: Vec<[f64; 3]> = (0..30).map(|_| [0.0, 1.0, 0.0]).collect();
        let p = fixture("empty.bvh", &bvh(&rows, &["Hips"], 1.0 / 30.0));
        let r = inspect(cfg(&p)).unwrap();
        assert!(!r.passed);
        assert_eq!(r.checks["emptyFrames"].status, "error");
        assert!(r.issues.iter().any(|i| i.code == "emptyFrames:stale"), "{:?}", r.issues);
    }

    #[test]
    fn bone_naming_consistency_is_checked() {
        let rows: Vec<[f64; 3]> = (0..30).map(|i| [i as f64 * 0.01, 1.0, 0.0]).collect();
        let p = fixture("bones.bvh", &bvh(&rows, &["Hips", "Hips", "bad/name"], 1.0 / 30.0));
        let r = inspect(cfg(&p)).unwrap();
        let samples = &r.samples["boneNaming"];
        assert!(samples.iter().any(|s| s.code == "boneNaming:duplicate"), "{:?}", samples);
        assert!(samples.iter().any(|s| s.code == "boneNaming:invalid"), "{:?}", samples);
        assert_eq!(r.checks["boneNaming"].status, "warn");
    }

    #[test]
    fn normal_motion_passes_all_checks() {
        let rows: Vec<[f64; 3]> = (0..30).map(|i| {
            let x = (i as f64 * 0.2).sin() * 0.15;
            [x, 1.0, x * 0.5]
        }).collect();
        let p = fixture("ok.bvh", &bvh(&rows, &["Hips", "LeftFoot", "RightFoot"], 1.0 / 30.0));
        let r = inspect(cfg(&p)).unwrap();
        assert!(r.passed, "{:?}", r.issues);
        assert_eq!(r.risk, "low");
        assert_eq!(r.checks.len(), 5);
    }

    #[test]
    fn export_gate_blocks_and_lists_fixes_without_touching_source() {
        let rows: Vec<[f64; 3]> = (0..30).map(|_| [0.0, 1.0, 0.0]).collect();
        let p = fixture("blocked.bvh", &bvh(&rows, &["Hips"], 1.0 / 30.0));
        let before = fs::read(&p).unwrap();
        let r = export_gate(cfg(&p)).unwrap();
        assert!(r.blocked);
        assert!(!r.passed);
        assert!(r.summary.contains("导出已阻止"));
        assert!(r.summary.contains("修复项"));
        assert_eq!(fs::read(&p).unwrap(), before, "门禁绝不改写原始动作文件");
    }

    #[test]
    fn cleanup_preview_is_text_only_and_never_writes() {
        let rows: Vec<[f64; 3]> = (0..30).map(|_| [0.0, 1.0, 0.0]).collect();
        let p = fixture("preview.bvh", &bvh(&rows, &["Hips"], 1.0 / 30.0));
        let before = fs::read(&p).unwrap();
        let text = cleanup_preview(cfg(&p)).unwrap();
        assert!(text.contains("未执行"));
        assert!(text.contains("清理"));
        assert_eq!(fs::read(&p).unwrap(), before);
    }
}
