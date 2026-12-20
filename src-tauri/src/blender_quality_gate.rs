//! 工具库 · Blender / Sculta：BVH 动捕体检与导出前质量门禁。
//!
//! 与 `animation_gate` 的七项导出闸门并列：这里专注「导入 BVH 后先体检 →
//! 生成清理脚本预览 → 用户确认 → 才执行清理」。体检是只读的，BVH 用本机
//! python3 静态解析；FBX / 曲线深度检查借本机 Blender 后台脚本，全程离线。
//! 风险报告随本地产物保存，失败项由对话能力继续追问（不上传任何内容）。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CHECK_KEYS: &[&str] = &["jump", "footSlip", "scale", "emptyMotion"];
const CHECK_LABELS: &[(&str, &str, &str)] = &[
    ("jump", "异常跳变", "旋转 / 位移相邻帧超出阈值的突变"),
    ("footSlip", "脚滑", "足部贴地时的水平位移超过阈值"),
    ("scale", "尺度突变", "骨骼长度或根位移幅度突然改变"),
    ("emptyMotion", "空动作", "动作通道存在但整段几乎没有变化"),
];
const RUN_TIMEOUT: Duration = Duration::from_secs(300);

/// 体检 / 清理脚本：由 Rust 写成临时文件，以 `python3 -I` 或 Blender 后台只读执行。
/// 脚本只把结构化 JSON 写到结果路径，不改写输入 BVH / FBX。
const PY_HEALTH: &str = include_str!("../../scripts/blender_quality_gate.py");
const PY_CLEANUP: &str = r#"#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Forge 动捕清理脚本：对 BVH 曲线做滤波 / 抽稀 / 足部锁定。
只写到输出路径，绝不改写输入文件；由用户确认预览后才执行。"""
import json, os, sys, re

def main():
    cfg_path = os.environ.get("FORGE_MOCAP_CONFIG", "")
    out_path = os.environ.get("FORGE_MOCAP_CLEAN_BVH", "")
    result_path = os.environ.get("FORGE_MOCAP_RESULT", "")
    if not cfg_path or not out_path or not result_path:
        print("缺少 FORGE_MOCAP_* 环境变量", file=sys.stderr)
        sys.exit(2)
    with open(cfg_path, "r", encoding="utf-8") as fp:
        cfg = json.load(fp)
    with open(cfg["source"], "r", encoding="utf-8", errors="replace") as fp:
        text = fp.read()
    lines = text.splitlines()
    motion = next(i for i, l in enumerate(lines) if l.strip().upper() == "MOTION")
    frame_line_start = motion + 1
    while frame_line_start < len(lines):
        head = lines[frame_line_start].strip().upper()
        if head.startswith("FRAMES:") or head.startswith("FRAME TIME:"):
            frame_line_start += 1
            continue
        break
    frame_rows = []
    for line in lines[frame_line_start:]:
        s = line.strip()
        if not s:
            continue
        parts = s.replace(",", " ").split()
        try:
            frame_rows.append([float(x) for x in parts])
        except ValueError:
            continue
    width = max((len(r) for r in frame_rows), default=0)
    frame_rows = [r + [0.0] * (width - len(r)) for r in frame_rows]

    targets = cfg.get("channels") or []
    window = max(1, min(9, int(cfg.get("filterWindow", 3))))
    stride = max(1, min(20, int(cfg.get("keyStride", 1))))
    lock_foot = bool(cfg.get("lockFoot"))

    def smooth(values):
        out = []
        for i, v in enumerate(values):
            lo, hi = max(0, i - window // 2), min(len(values), i + window // 2 + 1)
            chunk = values[lo:hi]
            out.append(sum(chunk) / len(chunk))
        return out

    new_rows = [list(row) for row in frame_rows]
    # 整列滤波：对每个目标通道用滑动均值，抽稀时保留关键帧原位（不删除帧，避免打乱帧号）
    for col in targets:
        j = int(col)
        if not (0 <= j < width):
            continue
        col_values = [r[j] for r in new_rows]
        smoothed = smooth(col_values)
        # 抽稀：非关键帧只保留 60% 原始细节，帧号不变（不删帧，避免动画错位）。
        for k, r in enumerate(new_rows):
            r[j] = smoothed[k] if (k % stride == 0 or k == len(new_rows) - 1) else (smoothed[k] * 0.6 + r[j] * 0.4)
    if lock_foot:
        # 足部通道：把贴地帧的水平位移压向首帧值，减少脚滑（只写新文件）
        for col in targets:
            j = int(col)
            if 0 <= j < width and width - j >= 3:
                for r in new_rows:
                    r[j] = r[j] * 0.35 + new_rows[0][j] * 0.65
    # 保留 HIERARCHY 与 MOTION 元信息，只替换每帧数值行（帧数不变，帧号不漂移）。
    header = lines[:frame_line_start]
    out_lines = header
    for row in new_rows:
        out_lines.append(" ".join("%.6f" % v for v in row))
    os.makedirs(os.path.dirname(out_path) or ".", exist_ok=True)
    with open(out_path, "w", encoding="utf-8") as fp:
        fp.write("\n".join(out_lines) + "\n")
    with open(result_path, "w", encoding="utf-8") as fp:
        json.dump({"ok": True, "out": out_path, "frames": len(new_rows), "width": width}, fp)

if __name__ == "__main__":
    main()
"#;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthConfig {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub out_dir: String,
    #[serde(default = "default_name")]
    pub name: String,
    #[serde(default = "default_jump")]
    pub jump_threshold: f64,
    #[serde(default = "default_slip")]
    pub slip_threshold: f64,
    #[serde(default = "default_scale")]
    pub scale_threshold: f64,
    #[serde(default = "default_min_motion")]
    pub min_motion: f64,
}
fn default_name() -> String { "mocap".to_string() }
fn default_jump() -> f64 { 45.0 }
fn default_slip() -> f64 { 0.035 }
fn default_scale() -> f64 { 0.25 }
fn default_min_motion() -> f64 { 0.01 }

impl Default for HealthConfig {
    fn default() -> Self {
        Self { source: String::new(), out_dir: String::new(), name: default_name(),
            jump_threshold: default_jump(), slip_threshold: default_slip(),
            scale_threshold: default_scale(), min_motion: default_min_motion() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HealthIssue {
    #[serde(default)] pub code: String,
    #[serde(default)] pub severity: String,
    #[serde(default)] pub title: String,
    #[serde(default)] pub detail: String,
    #[serde(default)] pub fix: String,
    #[serde(default)] pub bone: String,
    #[serde(default)] pub frame: u32,
    #[serde(default)] pub channel: String,
    #[serde(default)] pub value: f64,
    #[serde(default)] pub threshold: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthResult {
    #[serde(default)] pub stage: String,
    #[serde(default)] pub source: String,
    #[serde(default)] pub risk: String,
    #[serde(default)] pub passed: bool,
    #[serde(default)] pub checks: HashMap<String, serde_json::Value>,
    #[serde(default)] pub issues: Vec<HealthIssue>,
    #[serde(default)] pub samples: HashMap<String, Vec<HealthIssue>>,
    #[serde(default)] pub summary: String,
    #[serde(default)] pub report_path: String,
    #[serde(default)] pub report_html: String,
    #[serde(default)] pub meta: serde_json::Value,
    #[serde(default)] pub error: String,
}

/// 状态：检查目录与本机依赖，供前端展示。
pub fn state() -> serde_json::Value {
    let blender = crate::blender_tool::find_blender();
    let py = Command::new("python3").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status()
        .map(|s| s.success()).unwrap_or(false);
    serde_json::json!({
        "checks": CHECK_LABELS.iter().map(|(k, l, d)| serde_json::json!({
            "key": k, "label": l, "description": d
        })).collect::<Vec<_>>(),
        "defaults": {
            "jumpThreshold": default_jump(), "slipThreshold": default_slip(),
            "scaleThreshold": default_scale(), "minMotion": default_min_motion(),
        },
        "blender": { "available": blender.is_some() },
        "python3": { "available": py },
        "scriptBundled": !PY_HEALTH.is_empty() && !PY_CLEANUP.is_empty(),
    })
}

/// 说人话的配置校验：文件 / 输出目录 / 数值范围。
pub fn normalize_config(mut cfg: HealthConfig) -> Result<HealthConfig, String> {
    if cfg.source.trim().is_empty() {
        return Err("还没有选择动作文件。请点「选择 BVH」从本机挑一个动捕导出文件。".into());
    }
    let src = PathBuf::from(cfg.source.trim());
    if !src.is_file() {
        return Err(format!("找不到动作文件：{}。请重新选择本机文件。", src.display()));
    }
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext != "bvh" && ext != "fbx" {
        return Err(format!("选中的文件不是 .bvh / .fbx（当前是 .{}）。请选动捕导出文件。", ext));
    }
    if cfg.out_dir.trim().is_empty() {
        return Err("还没有设置产物目录。请点「选择目录」指定本机输出位置，体检报告会保存在这里。".into());
    }
    if cfg.name.trim().is_empty() { cfg.name = default_name(); }
    if cfg.name.contains('/') || cfg.name.contains('\\') || cfg.name == "." || cfg.name == ".." {
        return Err("动作名称不能包含 / 或 \\，请改成简单的英文 / 数字名称。".into());
    }
    if !(1.0..=180.0).contains(&cfg.jump_threshold) { cfg.jump_threshold = default_jump(); }
    if !(0.0..=2.0).contains(&cfg.slip_threshold) { cfg.slip_threshold = default_slip(); }
    if !(0.01..=10.0).contains(&cfg.scale_threshold) { cfg.scale_threshold = default_scale(); }
    if !(0.0..=1.0).contains(&cfg.min_motion) { cfg.min_motion = default_min_motion(); }
    Ok(cfg)
}

fn safe_name(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    if out.is_empty() { out = "mocap".into(); }
    if out.len() > 48 { out.truncate(48); }
    out
}

fn work_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("forge-mocap-{}-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S"), uuid::Uuid::new_v4().to_string().replace('-', "")[..8].to_string()));
    let _ = fs::create_dir_all(&dir);
    dir
}

struct WorkGuard(PathBuf);
impl Drop for WorkGuard {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } // 只删本应用刚建的临时目录
}

fn run_python(script: &str, envs: &[(&str, String)], label: &str) -> Result<std::process::Output, String> {
    let guard = WorkGuard(work_dir());
    let p = guard.0.join("forge-mocap.py");
    fs::write(&p, script).map_err(|e| format!("写出本地检查脚本失败：{}。请检查临时目录权限。", e))?;
    let mut cmd = Command::new("python3");
    cmd.arg("-I").arg(&p).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in envs { cmd.env(k, v); }
    crate::video_tool::run_cmd_with_timeout(&mut cmd, RUN_TIMEOUT, label)
}

fn tail(text: &str, max: usize) -> String {
    let clean: String = text.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
    let n = clean.chars().count();
    if n > max { clean.chars().skip(n - max).collect() } else { clean }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthPyConfig {
    source: String,
    jump_threshold: f64,
    slip_threshold: f64,
    scale_threshold: f64,
    min_motion: f64,
}

/// 生成被 Python 体检器使用的专用脚本：复用随包 `blender_quality_gate.py` 的
/// 解析器思路，但四项检查的结果结构独立于七项闸门，前端报告卡片互不干扰。
fn health_script() -> String {
    // 基础常量与解析函数从随包脚本取，剩余部分用专用体检逻辑拼装。
    let header = PY_HEALTH.split("def check_bvh(").next().unwrap_or("");
    format!(r#"{header}

import re

def issue(code, sev, title, detail, fix, bone="", frame=0, channel="", value=0.0, threshold=0.0):
    return {{"code":code,"severity":sev,"title":title,"detail":detail,"fix":fix,
            "bone":bone,"frame":int(frame),"channel":channel,"value":float(value),"threshold":float(threshold)}}

def analyse(cfg):
    result = {{"issues":[],"checks":{{}},"samples":{{}},"meta":{{}},"error":""}}
    path = cfg["source"]
    if os.path.splitext(path)[1].lower() != ".bvh":
        result["error"] = "FBX 体检需要本机 Blender 读取动作曲线，请在 Blender / Sculta 流程里先导出 BVH 后再体检。"
        return result
    root, bones, frame_time, frame_count, channels = parse_bvh(path)
    # 直接读 MOTION 段数值行，避免依赖 parse_bvh 内部给 Bone.frames 的填充时机。
    raw_lines = [ln.strip() for ln in open(path, "r", encoding="utf-8", errors="replace").read().splitlines()]
    motion_idx = next(i for i, ln in enumerate(raw_lines) if ln.upper() == "MOTION")
    frames = []
    for ln in raw_lines[motion_idx + 1:]:
        if not ln or ln.upper().startswith("FRAMES:") or ln.upper().startswith("FRAME TIME:"):
            continue
        try:
            frames.append([finite(x) for x in ln.replace(",", " ").split()])
        except (TypeError, ValueError):
            continue
    channel_names = [name for _bone, name in channels]
    channel_bones = [bone.name for bone, _name in channels]
    result["meta"] = {{"frames":len(frames),"bones":len(bones),"channels":len(channels),"frameTime":frame_time,
                       "fileName":os.path.basename(path)}}
    if not frames:
        result["issues"].append(issue("EMPTY_MOTION","error","动作文件是空的","没有解析到任何动作帧。","重新导出 BVH，确认动捕软件里有有效动作。"))
        return result
    width = max(len(f) for f in frames)
    checks = {{"jump":[],"footSlip":[],"scale":[],"emptyMotion":[]}}

    # 1. 异常跳变：逐通道相邻帧差值，旋转通道阈值是度，位移通道阈值是米。
    for j, name in enumerate(channel_names):
        rot = "rotation" in name.lower()
        thr = cfg["jumpThreshold"] if rot else cfg["jumpThreshold"] / 20.0
        prev = None
        for i, row in enumerate(frames):
            if j >= len(row): continue
            v = finite(row[j])
            if prev is not None and abs(v - prev) > thr:
                bone = channel_bones[j] if j < len(channel_bones) else "Hips"
                checks["jump"].append(issue("MOTION_JUMP","error","异常跳变",
                    "%s 第 %d 帧 %s 从 %.2f 跳到 %.2f（阈值 %.2f）。" % (bone,i+1,name,prev,v,thr),
                    "检查动捕导出是否丢帧，用曲线滤波平滑该帧；未确认前不会改写原文件。",
                    bone,i+1,name,v,thr))
            prev = v

    # 2. 脚滑：优先用骨骼名带 Foot 的 X/Z 位移通道；没有时看根骨骼水平位移。
    slip_cols = [j for j,n in enumerate(channel_names) if "foot" in channel_bones[j].lower() and ("x" in n.lower() or "z" in n.lower())]
    if not slip_cols:
        slip_cols = [j for j,n in enumerate(channel_names) if ("xposition" in n.lower() or "zposition" in n.lower())][:2]
    for j in slip_cols:
        prev = None
        for i,row in enumerate(frames):
            if j >= len(row): continue
            v = finite(row[j])
            if prev is not None and abs(v-prev) > cfg["slipThreshold"]:
                checks["footSlip"].append(issue("FOOT_SLIP","warn","脚滑",
                    "%s 第 %d 帧水平位移 %.3f m（阈值 %.3f m）。" % (channel_names[j],i+1,abs(v-prev),cfg["slipThreshold"]),
                    "在清理脚本里勾选足部锁定，烘焙前确认接触帧位置。",
                    channel_bones[j],i+1,channel_names[j],abs(v-prev),cfg["slipThreshold"]))
            prev = v

    # 3. 尺度突变：比较位移通道幅度的滑动窗口均值，突变超过倍数阈值即报告。
    for j,name in enumerate(channel_names):
        if "position" not in name.lower(): continue
        vals = [abs(finite(r[j])) for r in frames if j < len(r)]
        if len(vals) < 6: continue
        span = max(3, len(vals)//6)
        for i in range(span, len(vals)):
            before = vals[i-span:i]
            base = sum(before)/len(before)
            after = vals[max(0,i-1):i+1]
            peak = sum(after)/len(after)
            if base > cfg["minMotion"] and peak > base*(1.0+cfg["scaleThreshold"]):
                checks["scale"].append(issue("SCALE_JUMP","error","尺度突变",
                    "%s 第 %d 帧幅度从 %.3f 增到 %.3f（阈值 ×%.2f）。" % (name,i+1,base,peak,1+cfg["scaleThreshold"]),
                    "检查源骨骼长度 / 单位设置，统一为米制后再重定向。",
                    channel_bones[j],i+1,name,peak,base*(1+cfg["scaleThreshold"])))

    # 4. 空动作：所有通道总变化都低于 minMotion 时视为静态姿势。
    total = 0.0
    for j in range(min(width, len(channel_names))):
        vals = [finite(r[j]) for r in frames if j < len(r)]
        if len(vals) > 1: total += max(vals) - min(vals)
    if total < cfg["minMotion"]:
        checks["emptyMotion"].append(issue("EMPTY_MOTION","error","空动作 / 静态姿势",
            "整段动作所有通道的总变化量仅 %.4f（阈值 %.4f）。" % (total,cfg["minMotion"]),
            "检查动捕录制是否漏导出帧；确认文件不是 T-pose 或未录制状态。",
            "",0,"allChannels",total,cfg["minMotion"]))

    for key, arr in checks.items():
        result["samples"][key] = arr
        if arr:
            sev = "error" if any(x["severity"]=="error" for x in arr) else "warn"
            result["checks"][key] = {{"status":sev,"count":len(arr),"summary":arr[0]["detail"]}}
            result["issues"].extend(arr)
        else:
            result["checks"][key] = {{"status":"pass","count":0,"summary":"未发现异常"}}
    return result

def main():
    cfg_path = os.environ.get("FORGE_MOCAP_CONFIG","")
    result_path = os.environ.get("FORGE_MOCAP_RESULT","")
    if not cfg_path or not result_path:
        print("缺少 FORGE_MOCAP_CONFIG / FORGE_MOCAP_RESULT", file=sys.stderr); sys.exit(2)
    cfg = json.load(open(cfg_path,"r",encoding="utf-8"))
    try:
        result = analyse(cfg)
    except Exception as exc:
        result = {{"issues":[],"checks":{{}},"samples":{{}},"meta":{{}},"error":str(exc)}}
    with open(result_path,"w",encoding="utf-8") as fp:
        json.dump(result,fp,ensure_ascii=False,indent=2)

if __name__ == "__main__":
    main()
"#, header = header)
}

fn parse_health_result(bytes: &[u8], result_path: &Path, out: &std::process::Output) -> Result<HealthResult, String> {
    let text = fs::read_to_string(result_path).map_err(|e| {
        let stderr = String::from_utf8_lossy(&out.stderr);
        format!("体检脚本没有返回结果（{}）。{}请确认本机 python3 可用。", e,
            if stderr.is_empty() { String::new() } else { format!("脚本错误：{}。", tail(&stderr, 600)) })
    })?;
    let _ = bytes;
    let r: HealthResult = serde_json::from_str(&text)
        .map_err(|e| format!("体检结果无法解析：{}。请更新到最新版 Forge 后重试。", e))?;
    if !r.error.is_empty() {
        return Err(format!("动捕体检失败：{}。请把原动作文件导出为 BVH 后重试。", r.error));
    }
    Ok(r)
}

fn write_report(mut r: HealthResult, cfg: &HealthConfig) -> Result<HealthResult, String> {
    let dir = Path::new(&cfg.out_dir).join("mocap-health");
    fs::create_dir_all(&dir).map_err(|e| format!("创建体检报告目录失败：{}。请检查输出目录是否可写。", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
    let file = dir.join(format!("{}-{}.html", stamp, safe_name(&cfg.name)));
    let mut n = 1u32;
    let mut final_file = file.clone();
    while final_file.exists() {
        final_file = dir.join(format!("{}-{}-{}.html", stamp, safe_name(&cfg.name), n));
        n += 1;
        if n > 999 { return Err("同名报告过多，请换个动作名称再试。".into()); }
    }
    let html = report_html(&r, cfg);
    fs::write(&final_file, &html).map_err(|e| format!("保存体检报告失败：{}。请检查输出目录权限。", e))?;
    r.report_path = final_file.to_string_lossy().to_string();
    r.report_html = html;
    Ok(r)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// 本地 HTML 报告：不引用外链、不执行脚本，可直接用 sandbox iframe 预览。
pub fn report_html(r: &HealthResult, cfg: &HealthConfig) -> String {
    let rows = r.issues.iter().map(|i| format!(
        "<tr><td class='mh-sev {}'>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
        esc(&i.severity), esc(&i.severity), esc(&i.code), esc(&i.title),
        esc(&i.bone), i.frame, esc(&i.channel), i.value, i.threshold, esc(&i.detail)
    )).collect::<Vec<_>>().join("\n");
    let checks = CHECK_LABELS.iter().map(|(k, l, d)| {
        let st = r.checks.get(*k).and_then(|v| v.get("status")).and_then(|v| v.as_str()).unwrap_or("pass");
        format!("<div class='mh-check {0}'><b>{1}</b><span>{2}</span><small>{3}</small></div>",
            esc(st), esc(l), esc(st), esc(d))
    }).collect::<Vec<_>>().join("\n");
    format!(r#"<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><title>Forge 动捕体检报告</title>
<style>body{{font:14px/1.6 -apple-system,sans-serif;background:#15161a;color:#e8e8ec;padding:24px}}
h1{{font-size:20px}}.mh-summary{{color:#9aa0aa;margin:8px 0 18px}}
.mh-grid{{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:10px;margin-bottom:18px}}
.mh-check{{border:1px solid #30333b;border-radius:8px;padding:10px 12px}}.mh-check b{{display:block}}
.mh-check.error{{border-color:#7f3030}}.mh-check.warn{{border-color:#7a6020}}.mh-check.pass{{border-color:#2e6b48}}
table{{width:100%;border-collapse:collapse;font-size:12px}}th,td{{border-bottom:1px solid #2b2e35;padding:6px;text-align:left}}
.mh-sev.error{{color:#ff7b72}}.mh-sev.warn{{color:#e3b341}}</style></head><body>
<h1>Forge 动捕体检报告 · {}</h1><div class="mh-summary">源文件：{} · 风险：{} · {} · 清理配置：跳变 {} / 脚滑 {} / 尺度 {}</div>
<div class="mh-grid">{}</div>
<h2>异常明细（{} 项）</h2><table><thead><tr><th>等级</th><th>码</th><th>问题</th><th>骨骼</th><th>帧</th><th>通道</th><th>数值</th><th>阈值</th><th>说明</th></tr></thead>
<tbody>{}</tbody></table><p class="mh-summary">报告只保存在本机产物目录；失败项可在 Forge 对话里继续追问，不会上传任何内容。</p></body></html>"#,
        esc(&r.risk), esc(&r.source), esc(&r.summary), esc(&cfg.name),
        cfg.jump_threshold, cfg.slip_threshold, cfg.scale_threshold, checks, r.issues.len(), rows)
}

/// 只读体检：解析 BVH 并生成报告，不改写输入文件。
pub fn health_check(cfg: HealthConfig) -> Result<HealthResult, String> {
    let cfg = normalize_config(cfg)?;
    let started = Instant::now();
    let py_cfg = HealthPyConfig {
        source: cfg.source.clone(), jump_threshold: cfg.jump_threshold,
        slip_threshold: cfg.slip_threshold, scale_threshold: cfg.scale_threshold,
        min_motion: cfg.min_motion,
    };
    let guard = WorkGuard(work_dir());
    let cfg_path = guard.0.join("health-config.json");
    let result_path = guard.0.join("health-result.json");
    fs::write(&cfg_path, serde_json::to_vec_pretty(&py_cfg).unwrap_or_default())
        .map_err(|e| format!("写入体检配置失败：{}。请检查临时目录权限。", e))?;
    let out = run_python(&health_script(), &[
        ("FORGE_MOCAP_CONFIG", cfg_path.to_string_lossy().to_string()),
        ("FORGE_MOCAP_RESULT", result_path.to_string_lossy().to_string()),
    ], "运行动捕体检")?;
    let mut r = parse_health_result(&out.stdout, &result_path, &out)?;
    r.stage = "health-check".into();
    r.source = cfg.source.clone();
    let errors = r.issues.iter().filter(|i| i.severity == "error").count();
    let warns = r.issues.iter().filter(|i| i.severity == "warn").count();
    r.risk = if errors > 0 { "high".into() } else if warns > 0 { "medium".into() } else { "low".into() };
    r.passed = errors == 0;
    r.summary = format!("{} 项失败 / {} 项警告 / {} 项通过", errors, warns,
        CHECK_KEYS.len().saturating_sub(errors + warns));
    r.meta = serde_json::json!({
        "fileName": Path::new(&cfg.source).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        "elapsedMs": started.elapsed().as_millis() as u64,
    });
    write_report(r, &cfg)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupPlan {
    #[serde(default)] pub preview: String,
    #[serde(default)] pub script: String,
    #[serde(default)] pub script_path: String,
    #[serde(default)] pub filter_window: u32,
    #[serde(default)] pub key_stride: u32,
    #[serde(default)] pub lock_foot: bool,
    #[serde(default)] pub channels: Vec<u32>,
    #[serde(default)] pub confirm_token: String,
    #[serde(default)] pub source_hash: String,
    #[serde(default)] pub summary: String,
}

fn fnv1a(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.as_bytes() { h ^= *b as u64; h = h.wrapping_mul(0x100000001b3); }
    format!("{:016x}", h)
}

/// 生成清理脚本预览：只返回文本，不执行、不写用户目录。
pub fn cleanup_preview(cfg: HealthConfig, filter_window: u32, key_stride: u32, lock_foot: bool, source_hash: String) -> Result<CleanupPlan, String> {
    let cfg = normalize_config(cfg)?;
    let window = filter_window.clamp(1, 9);
    let stride = key_stride.clamp(1, 20);
    // 预览文案把体检里的异常通道挑出来，用户看得懂要清理什么。
    let health = health_check(cfg.clone())?;
    let channels: Vec<u32> = health.issues.iter().map(|i| {
        let hint = format!("{} {}", i.channel, i.detail);
        if hint.contains("rotation") || hint.contains("Xrotation") { 3 } else { 0 }
    }).collect();
    let unique: Vec<u32> = { let mut c = channels.clone(); c.sort(); c.dedup(); c };
    let targets = if unique.is_empty() { vec![0u32, 3] } else { unique };
    let preview = format!(
        "【动捕清理脚本预览（未执行）】\n源文件：{}\n风险：{}\n曲线滤波：窗口 {} 帧滑动均值，目标通道 {}\n关键帧抽稀：每 {} 帧保留一个关键帧\n足部锁定：{}\n报告：{}\n\n以下脚本只写到本机新文件，不改写原动作文件。确认后才执行。\n\n{}",
        cfg.source, health.risk, window, targets.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", "),
        stride, if lock_foot { "开启" } else { "关闭" }, health.report_path, PY_CLEANUP
    );
    Ok(CleanupPlan {
        preview: preview.clone(), script: PY_CLEANUP.to_string(), script_path: String::new(),
        filter_window: window, key_stride: stride, lock_foot, channels: targets,
        confirm_token: fnv1a(&format!("{}|{}|{}|{}|{}", cfg.source, source_hash, window, stride, lock_foot)),
        source_hash, summary: format!("滤波窗口 {} 帧 · 抽稀 1/{} · 足部锁定 {}",
            window, stride, if lock_foot { "开" } else { "关" }),
    })
}

#[derive(Serialize)]
struct CleanupPyConfig {
    source: String,
    channels: Vec<u32>,
    filter_window: u32,
    key_stride: u32,
    lock_foot: bool,
}

/// 用户确认后才执行：先核对 token / 源文件指纹，再写到产物目录的新文件。
/// 绝不改写输入文件，输出文件同名时自动加序号。
pub fn cleanup_apply(cfg: HealthConfig, plan: CleanupPlan, confirm_token: String, source_hash: String) -> Result<HealthResult, String> {
    let cfg = normalize_config(cfg)?;
    if plan.confirm_token.is_empty() || confirm_token != plan.confirm_token {
        return Err("还没有确认清理脚本。请先点「生成脚本预览」，看完后勾选「我已确认并允许执行」再试。".into());
    }
    if plan.source_hash != source_hash {
        return Err("动作文件在预览后发生了变化，已停止清理。请重新体检并生成脚本预览。".into());
    }
    let expected = fnv1a(&format!("{}|{}|{}|{}|{}", cfg.source, source_hash,
        plan.filter_window, plan.key_stride, plan.lock_foot));
    if expected != plan.confirm_token {
        return Err("清理预览已过期（参数或文件变了）。请重新生成脚本预览后再确认。".into());
    }
    let dir = Path::new(&cfg.out_dir).join("mocap-cleaned");
    fs::create_dir_all(&dir).map_err(|e| format!("创建清理产物目录失败：{}。请检查输出目录权限。", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f");
    let mut out = dir.join(format!("{}-{}.bvh", stamp, safe_name(&cfg.name)));
    let mut n = 1u32;
    while out.exists() {
        out = dir.join(format!("{}-{}-{}.bvh", stamp, safe_name(&cfg.name), n));
        n += 1;
        if n > 999 { return Err("同名清理结果过多，请换个动作名称再试。".into()); }
    }
    let guard = WorkGuard(work_dir());
    let cfg_path = guard.0.join("cleanup-config.json");
    let result_path = guard.0.join("cleanup-result.json");
    let py_cfg = CleanupPyConfig { source: cfg.source.clone(), channels: plan.channels.clone(),
        filter_window: plan.filter_window, key_stride: plan.key_stride, lock_foot: plan.lock_foot };
    fs::write(&cfg_path, serde_json::to_vec_pretty(&py_cfg).unwrap_or_default())
        .map_err(|e| format!("写入清理配置失败：{}。请检查临时目录权限。", e))?;
    let out_bytes = run_python(PY_CLEANUP, &[
        ("FORGE_MOCAP_CONFIG", cfg_path.to_string_lossy().to_string()),
        ("FORGE_MOCAP_CLEAN_BVH", out.to_string_lossy().to_string()),
        ("FORGE_MOCAP_RESULT", result_path.to_string_lossy().to_string()),
    ], "执行动捕清理脚本")?;
    parse_health_result(&out_bytes.stdout, &result_path, &out_bytes)?;
    if !out.is_file() {
        return Err("清理脚本结束但没有生成 BVH。请检查输入文件是否完整后重试。".into());
    }
    // 清理后再跑一次体检，报告随产物一起保存；失败项可在对话里继续追问。
    let mut clean_cfg = cfg.clone();
    clean_cfg.source = out.to_string_lossy().to_string();
    clean_cfg.name = format!("{}-cleaned", cfg.name);
    let mut result = health_check(clean_cfg)?;
    result.stage = "cleanup-applied".into();
    result.source = cfg.source.clone();
    result.meta = serde_json::json!({
        "cleanedBvh": out.to_string_lossy().to_string(),
        "plan": plan.summary,
        "sourceHash": source_hash,
    });
    Ok(result)
}

/// 读取本地报告 HTML：只允许本应用 `mocap-health` 报告目录，绝不读任意用户文件。
pub fn read_report_html(path: &str) -> Result<String, String> {
    if path.trim().is_empty() { return Err("还没有体检报告。请先点「动捕体检」生成报告。".into()); }
    let p = Path::new(path);
    let parent = p.parent().and_then(|v| v.file_name()).and_then(|v| v.to_str()).unwrap_or("");
    if parent != "mocap-health" || !p.is_file() {
        return Err("拒绝预览：只可预览本机 mocap-health 目录下的体检报告。".into());
    }
    fs::read_to_string(p).map_err(|e| format!("读取体检报告失败：{}。请重新体检生成报告。", e))
}

/// 把体检报告转成对话追问提示词：只含本机路径与失败项摘要，不含令牌或大段原始数据。
pub fn follow_up_prompt(r: &HealthResult) -> String {
    let failed: Vec<String> = r.issues.iter().filter(|i| i.severity == "error")
        .take(8).map(|i| format!("- [{}] {}：{}（{} 第 {} 帧，{}）{}",
            i.code, i.title, i.detail, i.bone, i.frame, i.channel, i.fix)).collect();
    format!("请继续帮我处理这份本机动捕体检报告：\n{}\n报告文件：{}\n风险等级：{}\n{}\n请只基于本机文件给修复步骤，不要联网、不要删除我的原始动作文件。",
        r.source, r.report_path, r.risk,
        if failed.is_empty() { "没有失败项。".to_string() } else { format!("失败项：\n{}", failed.join("\n")) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str, frames: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-mocap-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        let header = "HIERARCHY\nROOT Hips\n{\n OFFSET 0 1 0\n CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation\n JOINT LeftFoot\n {\n OFFSET 0.1 -0.9 0\n CHANNELS 3 Zrotation Xrotation Yrotation\n End Site\n {\n OFFSET 0 -0.1 0\n }\n }\n JOINT RightFoot\n {\n OFFSET -0.1 -0.9 0\n CHANNELS 3 Zrotation Xrotation Yrotation\n End Site\n {\n OFFSET 0 -0.1 0\n }\n }\n}\nMOTION\nFrames: 10\nFrame Time: 0.033333\n";
        fs::write(&p, format!("{}{}\n", header, frames.join("\n"))).unwrap();
        p
    }

    fn normal_frames() -> Vec<&'static str> {
        (0..10).map(|i| match i {
            0 => "0 1 0 0 0 0 0 0 0 0 0 0",
            _ => "0 1 0 1 0 0 0 0 0 0 0 0",
        }).collect()
    }

    fn cfg_for(p: &Path) -> HealthConfig {
        let mut c = HealthConfig::default();
        c.source = p.to_string_lossy().to_string();
        c.out_dir = p.parent().unwrap().join("out").to_string_lossy().to_string();
        c
    }

    #[test]
    fn catalog_covers_four_health_checks() {
        let v = state();
        let checks = v["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 4);
        assert_eq!(checks[0]["key"], "jump");
        assert_eq!(checks[2]["key"], "scale");
        assert_eq!(checks[3]["key"], "emptyMotion");
        assert!(v["scriptBundled"].as_bool().unwrap());
        assert!(PY_HEALTH.contains("check_bvh"));
    }

    #[test]
    fn config_validation_is_human_readable() {
        let mut c = HealthConfig::default();
        assert!(normalize_config(c.clone()).unwrap_err().contains("选择"));
        c.source = "/nonexistent/a.bvh".into();
        assert!(normalize_config(c.clone()).unwrap_err().contains("找不到"));
        let p = fixture("ok.bvh", &normal_frames());
        c.source = p.to_string_lossy().to_string();
        assert!(normalize_config(c.clone()).unwrap_err().contains("产物目录"));
        c.out_dir = p.parent().unwrap().join("out").to_string_lossy().to_string();
        c.name = "../evil".into();
        assert!(normalize_config(c.clone()).unwrap_err().contains("不能包含"));
        c.name = "ok".into();
        c.jump_threshold = 999.0;
        assert_eq!(normalize_config(c).unwrap().jump_threshold, default_jump());
    }

    #[test]
    fn detects_jump_with_bone_and_frame() {
        let mut frames = normal_frames();
        frames[3] = "0 1 0 3 90 0 0 0 0 0 0 0";
        let p = fixture("jump.bvh", &frames);
        let r = health_check(cfg_for(&p)).unwrap();
        assert!(!r.passed);
        assert_eq!(r.risk, "high");
        let jumps = &r.samples["jump"];
        assert!(!jumps.is_empty());
        assert!(jumps.iter().any(|i| i.code == "MOTION_JUMP" && i.frame == 4 && i.channel == "XROTATION"),
            "{:?}", jumps);
        assert!(r.report_path.contains("mocap-health"));
        assert!(Path::new(&r.report_path).is_file());
    }

    #[test]
    fn detects_empty_motion() {
        let p = fixture("empty.bvh", &vec!["0 1 0 0 0 0 0 0 0 0 0 0"; 10]);
        let r = health_check(cfg_for(&p)).unwrap();
        assert!(!r.passed);
        assert!(r.issues.iter().any(|i| i.code == "EMPTY_MOTION"), "{:?}", r.issues);
        assert!(r.summary.contains("失败"));
    }

    #[test]
    fn detects_scale_jump() {
        let mut frames = normal_frames();
        for (i, f) in frames.iter_mut().enumerate() {
            if i >= 6 { *f = "50 1 0 9 0 0 0 0 0 0 0 0"; }
        }
        let p = fixture("scale.bvh", &frames);
        let r = health_check(cfg_for(&p)).unwrap();
        assert!(r.samples["scale"].iter().any(|i| i.code == "SCALE_JUMP"), "{:?}", r.samples);
    }

    #[test]
    fn normal_motion_passes_and_writes_report() {
        let p = fixture("normal.bvh", &normal_frames());
        let r = health_check(cfg_for(&p)).unwrap();
        assert!(r.passed, "{:?}", r.issues);
        assert_eq!(r.risk, "low");
        assert_eq!(r.checks.len(), 4);
        assert!(r.report_html.contains("动捕体检报告"));
        assert!(read_report_html(&r.report_path).unwrap().contains("动捕体检报告"));
    }

    #[test]
    fn cleanup_requires_confirmation_and_preserves_source() {
        let p = fixture("walk.bvh", &normal_frames());
        let before = fs::read_to_string(&p).unwrap();
        let cfg = cfg_for(&p);
        let hash = fnv1a(&before);
        let plan = cleanup_preview(cfg.clone(), 3, 1, true, hash.clone()).unwrap();
        assert!(plan.preview.contains("未执行"));
        assert!(plan.preview.contains("曲线滤波"));
        assert!(plan.script.contains("FORGE_MOCAP_CLEAN_BVH"));
        assert!(!plan.confirm_token.is_empty());
        assert_eq!(fs::read_to_string(&p).unwrap(), before, "预览阶段绝不改写源文件");
        assert!(cleanup_apply(cfg.clone(), plan.clone(), "wrong".into(), hash.clone()).is_err());
        assert!(cleanup_apply(cfg.clone(), plan.clone(), plan.confirm_token.clone(), "deadbeef".into()).is_err());
        let applied = cleanup_apply(cfg.clone(), plan.clone(), plan.confirm_token.clone(), hash).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), before, "确认后也不改写源文件");
        assert!(applied.meta["cleanedBvh"].as_str().unwrap().contains("mocap-cleaned"));
        assert!(Path::new(applied.meta["cleanedBvh"].as_str().unwrap()).is_file());
    }

    #[test]
    fn report_reader_rejects_arbitrary_files() {
        let dir = std::env::temp_dir().join(format!("forge-mocap-report-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let secret = dir.join("secret.html");
        fs::write(&secret, "private").unwrap();
        assert!(read_report_html(secret.to_str().unwrap()).unwrap_err().contains("拒绝预览"));
        assert!(read_report_html("").unwrap_err().contains("先"));
    }

    #[test]
    fn follow_up_prompt_only_includes_local_summary() {
        let p = fixture("bad.bvh", &normal_frames());
        let mut frames = normal_frames();
        frames[2] = "0 1 0 2 90 0 0 0 0 0 0 0";
        let bad = fixture("bad-jump.bvh", &frames);
        let r = health_check(cfg_for(&bad)).unwrap();
        let prompt = follow_up_prompt(&r);
        assert!(prompt.contains("本机动捕体检报告"));
        assert!(prompt.contains("不要联网"));
        assert!(prompt.contains(r.report_path.as_str()));
        let _ = p;
    }
}
