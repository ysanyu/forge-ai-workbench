//! 原型 / UI 复刻的设计规范预设 + 反模板化检查（全部本地 JSON 与规则，无外部依赖）。
//!
//! 内置预设来自 `src/design-presets.json`（随应用打包），自定义预设保存在应用配置目录
//! `design-presets.custom.json`。检查器从 HTML / CSS 中提取字号、间距、颜色、圆角、阴影与动效，
//! 对照规则列出常见「AI 模板化」问题，前端据此提示一键调整。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const BUILTIN_JSON: &str = include_str!("../../src/design-presets.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignIssue {
    pub id: String,
    pub title: String,
    /// error | warn
    pub severity: String,
    pub detail: String,
    pub suggestion: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignCheckReport {
    pub preset_id: String,
    pub ok: bool,
    pub issue_count: usize,
    pub issues: Vec<DesignIssue>,
    pub stats: DesignStats,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DesignStats {
    pub font_sizes: Vec<f64>,
    pub font_weights: Vec<u32>,
    pub color_count: usize,
    pub spacing_off_scale: Vec<f64>,
    pub radius_variants: usize,
    pub shadow_variants: usize,
    pub transition_rules: usize,
    pub hover_rules: usize,
    pub max_transition_ms: f64,
}

pub fn builtin() -> serde_json::Value {
    serde_json::from_str(BUILTIN_JSON).unwrap_or_else(|_| serde_json::json!({"presets":[],"rules":{}}))
}

fn custom_path(dir: &Path) -> PathBuf {
    dir.join("design-presets.custom.json")
}

pub fn load_custom(dir: &Path) -> Vec<serde_json::Value> {
    let p = custom_path(dir);
    let Ok(text) = std::fs::read_to_string(p) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    v.as_array().cloned().unwrap_or_default()
}

pub fn save_custom(dir: &Path, preset: serde_json::Value) -> Result<Vec<serde_json::Value>, String> {
    let id = preset
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "自定义预设缺少 id".to_string())?
        .to_string();
    if builtin()
        .get("presets")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().any(|p| p.get("id").and_then(|v| v.as_str()) == Some(id.as_str())))
        .unwrap_or(false)
    {
        return Err("不能覆盖内置预设；请换一个自定义预设 id / 名称".to_string());
    }
    let mut list = load_custom(dir);
    if let Some(pos) = list.iter().position(|p| p.get("id").and_then(|v| v.as_str()) == Some(id.as_str())) {
        list[pos] = preset;
    } else {
        list.push(preset);
    }
    if let Some(parent) = custom_path(dir).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建设计预设目录失败: {}", e))?;
    }
    let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    std::fs::write(custom_path(dir), text).map_err(|e| format!("保存设计预设失败: {}", e))?;
    Ok(list)
}

pub fn delete_custom(dir: &Path, id: &str) -> Result<Vec<serde_json::Value>, String> {
    let mut list = load_custom(dir);
    list.retain(|p| p.get("id").and_then(|v| v.as_str()) != Some(id));
    if let Some(parent) = custom_path(dir).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建设计预设目录失败: {}", e))?;
    }
    let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
    std::fs::write(custom_path(dir), text).map_err(|e| format!("保存设计预设失败: {}", e))?;
    Ok(list)
}

pub fn list_all(dir: &Path) -> serde_json::Value {
    let mut data = builtin();
    let custom = load_custom(dir);
    if let Some(arr) = data.get_mut("presets").and_then(|v| v.as_array_mut()) {
        for mut c in custom {
            if let Some(obj) = c.as_object_mut() {
                obj.insert("custom".into(), serde_json::json!(true));
            }
            arr.push(c);
        }
    }
    data
}

pub fn find_preset(id: &str) -> Option<serde_json::Value> {
    let v = builtin();
    v.get("presets")?
        .as_array()?
        .iter()
        .find(|p| p.get("id").and_then(|x| x.as_str()) == Some(id))
        .cloned()
}

/// 在指定配置目录（可空）里查找预设：内置优先，其次自定义预设。
pub fn find_preset_with(dir: Option<&Path>, id: &str) -> Option<serde_json::Value> {
    find_preset(id).or_else(|| load_custom_from_anywhere(dir, id))
}

/// 把预设内容拼成给 Claude 的提示词块（可指定自定义预设所在配置目录）。
pub fn preset_prompt_with(
    dir: Option<&Path>,
    preset_id: &str,
    custom_note: Option<&str>,
) -> Result<String, String> {
    let note = custom_note.map(str::trim).filter(|s| !s.is_empty());
    let Some(p) = find_preset_with(dir, preset_id) else {
        if let Some(n) = note {
            return Ok(format!("【设计规范预设】\n{}\n", n));
        }
        return Err(format!("未找到设计预设：{}", preset_id));
    };
    let name = p.get("name").and_then(|v| v.as_str()).unwrap_or(preset_id);
    let desc = p.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let prompt = p.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
    let mut out = format!("【设计规范预设：{}】\n", name);
    if !desc.is_empty() {
        out.push_str(desc);
        out.push('\n');
    }
    if !prompt.is_empty() {
        out.push_str(prompt);
        out.push('\n');
    }
    if let Some(t) = p.get("typography") {
        if let Some(sizes) = t.get("sizesPx") {
            out.push_str(&format!("字号刻度(px)：{}\n", sizes));
        }
    }
    if let Some(sp) = p.get("spacing").and_then(|s| s.get("scalePx")) {
        out.push_str(&format!("间距刻度(px)：{}\n", sp));
    }
    if let Some(c) = p.get("colors").and_then(|c| c.get("semantic")) {
        out.push_str(&format!("语义色：{}\n", c));
    }
    if let Some(r) = p.get("radiusShadow") {
        out.push_str(&format!("圆角/阴影：{}\n", r));
    }
    if let Some(m) = p.get("motion") {
        out.push_str(&format!("动效：{}\n", m));
    }
    if let Some(n) = note {
        out.push_str(&format!("补充要求：{}\n", n));
    }
    Ok(out)
}

/// 把预设内容拼成给 Claude 的提示词块（旧调用入口，不指定配置目录）。
pub fn preset_prompt(preset_id: &str, custom_note: Option<&str>) -> Result<String, String> {
    preset_prompt_with(None, preset_id, custom_note)
}

/// 优先读取指定配置目录，没有时再回退到系统默认配置目录（仅用于命令层之外的兜底）。
fn load_custom_from_anywhere(dir: Option<&Path>, id: &str) -> Option<serde_json::Value> {
    if let Some(d) = dir {
        if let Some(p) = load_custom(d)
            .into_iter()
            .find(|p| p.get("id").and_then(|x| x.as_str()) == Some(id))
        {
            return Some(p);
        }
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let candidates = [
        PathBuf::from(&home).join("Library/Application Support/com.forge.workbench"),
        PathBuf::from(&home).join("AppData/Roaming/com.forge.workbench"),
        PathBuf::from(&home).join(".config/com.forge.workbench"),
    ];
    for dir in candidates {
        if let Some(p) = load_custom(&dir)
            .into_iter()
            .find(|p| p.get("id").and_then(|x| x.as_str()) == Some(id))
        {
            return Some(p);
        }
    }
    None
}

// ---------- 反模板化检查 ----------

#[derive(Debug, Clone)]
struct Decl {
    prop: String,
    value: String,
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let chars: Vec<char> = css.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn extract_style_blocks(html: &str) -> String {
    let mut out = String::new();
    let lower = html.to_lowercase();
    let mut from = 0usize;
    while let Some(pos) = lower[from..].find("<style") {
        let start = from + pos;
        let Some(gt) = html[start..].find('>') else { break };
        let body_start = start + gt + 1;
        let lower_body = html[body_start..].to_lowercase();
        let Some(end) = lower_body.find("</style") else { break };
        out.push_str(&html[body_start..body_start + end]);
        out.push('\n');
        from = body_start + end + 1;
    }
    out
}

fn extract_inline_styles(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = html.to_lowercase();
    let mut from = 0usize;
    while let Some(pos) = lower[from..].find("style=") {
        let start = from + pos + 6;
        let quote = match html[start..].chars().next() {
            Some(c) if c == '"' || c == '\'' => c,
            _ => {
                from = start;
                continue;
            }
        };
        if let Some(end) = html[start + 1..].find(quote) {
            out.push(html[start + 1..start + 1 + end].to_string());
            from = start + 1 + end + 1;
        } else {
            break;
        }
    }
    out
}

fn collect_decls(css: &str, out: &mut Vec<Decl>) {
    for piece in css.split(['{', '}']) {
        let p = piece.trim();
        if p.is_empty() || p.starts_with('@') {
            continue;
        }
        for raw in p.split(';') {
            let line = raw.trim();
            let Some(colon) = line.find(':') else { continue };
            let prop = line[..colon].trim().to_lowercase();
            let value = line[colon + 1..].trim().to_string();
            if prop.is_empty() || value.is_empty() || prop.contains('{') || prop.contains('}') || prop.contains(' ') {
                continue;
            }
            if !prop.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                continue;
            }
            out.push(Decl { prop, value });
        }
    }
}

fn parse_px(v: &str) -> Option<f64> {
    let t = v.trim().to_lowercase();
    if let Some(n) = t.strip_suffix("px") {
        n.trim().parse::<f64>().ok()
    } else if let Some(n) = t.strip_suffix("rem") {
        n.trim().parse::<f64>().ok().map(|x| x * 16.0)
    } else {
        None
    }
}

fn is_spacing_prop(prop: &str) -> bool {
    prop == "margin"
        || prop == "padding"
        || prop == "gap"
        || prop == "row-gap"
        || prop == "column-gap"
        || prop.starts_with("margin-")
        || prop.starts_with("padding-")
}

fn extract_hex_colors(value: &str) -> Vec<String> {
    let chars: Vec<char> = value.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_hexdigit() && j - i <= 8 {
                j += 1;
            }
            let len = j - i - 1;
            if len == 3 || len == 4 || len == 6 || len == 8 {
                let c: String = chars[i..j].iter().collect();
                out.push(c.to_lowercase());
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let low = value.to_lowercase();
    let mut from = 0;
    while let Some(pos) = low[from..].find("rgb(").or_else(|| low[from..].find("rgba(")) {
        let start = from + pos;
        if let Some(end) = low[start..].find(')') {
            let seg = low[start..start + end + 1].replace(' ', "");
            if !seg.contains("transparent") && !seg.starts_with("rgba(0,0,0,0)") {
                out.push(seg);
            }
            from = start + end + 1;
        } else {
            break;
        }
    }
    out.retain(|c| !c.is_empty() && c != "transparent" && c != "#fff0" && c != "#0000");
    out
}

fn extract_durations_ms(value: &str) -> Vec<f64> {
    let low = value.to_lowercase();
    let chars: Vec<char> = low.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() || chars[i] == '.' {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
                j += 1;
            }
            let num: String = chars[i..j].iter().collect();
            let unit: String = chars[j..(j + 2).min(chars.len())].iter().collect();
            if unit == "ms" {
                if let Ok(n) = num.parse::<f64>() {
                    out.push(n.round());
                }
            } else if unit == "s " || unit == "s;" || unit == "s," || unit == "s)" || (unit.starts_with('s') && j + 1 >= chars.len()) {
                if let Ok(n) = num.parse::<f64>() {
                    out.push((n * 1000.0).round());
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub fn check_design(html: &str, css: Option<&str>, preset_id: Option<&str>) -> DesignCheckReport {
    let base = builtin();
    let preset = preset_id
        .and_then(find_preset)
        .or_else(|| preset_id.and_then(|id| load_custom_from_anywhere(None, id)));
    let rules = base.get("rules").cloned().unwrap_or(serde_json::json!({}));
    let preset_rules = preset.as_ref().and_then(|p| p.get("rules"));
    let rule_num = |key: &str, default: f64| -> f64 {
        preset_rules
            .and_then(|r| r.get(key))
            .and_then(|v| v.as_f64())
            .or_else(|| rules.get(key).and_then(|v| v.as_f64()))
            .unwrap_or(default)
    };
    let max_font_sizes = rule_num("maxFontSizes", 6.0) as usize;
    let min_body = rule_num("minBodyFontPx", 12.0);
    let max_weights = rule_num("maxFontWeights", 4.0) as usize;
    let tolerance = rule_num("spacingTolerancePx", 1.0);
    let max_colors = rule_num("maxColors", 8.0) as usize;
    let max_radius = rule_num("maxRadiusVariants", 5.0) as usize;
    let max_shadow = rule_num("maxShadowVariants", 5.0) as usize;
    let max_transition_rules = rule_num("maxTransitionRules", 12.0) as usize;
    let max_duration = rule_num("maxTransitionDurationMs", 400.0);
    let max_hover = rule_num("maxHoverRules", 24.0) as usize;

    let spacing_scale: Vec<f64> = preset
        .as_ref()
        .and_then(|p| p.get("spacing").and_then(|s| s.get("scalePx")).and_then(|v| v.as_array()))
        .map(|arr| arr.iter().filter_map(|x| x.as_f64()).collect())
        .filter(|v: &Vec<f64>| !v.is_empty())
        .unwrap_or_else(|| {
            rules
                .get("spacingScale")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_f64()).collect())
                .unwrap_or_else(|| vec![0.0, 4.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0])
        });

    // 兼容直接把一段 CSS 传进 html 参数的调用方（例如检查手写样式表时）
    let style_blocks = if html.contains('<') {
        extract_style_blocks(html)
    } else {
        html.to_string()
    };
    let combined_css = format!("{}\n{}", style_blocks, css.unwrap_or(""));
    let clean_css = strip_comments(&combined_css);
    let lower_css = clean_css.to_lowercase();
    let hover_rules = lower_css.matches(":hover").count();
    let transition_rule_count = lower_css.matches("transition").count() + lower_css.matches("animation").count();

    let mut decls: Vec<Decl> = Vec::new();
    collect_decls(&clean_css, &mut decls);
    for inline in extract_inline_styles(html) {
        collect_decls(&inline, &mut decls);
    }

    let mut font_sizes: Vec<f64> = Vec::new();
    let mut weights: Vec<u32> = Vec::new();
    let mut colors: Vec<String> = Vec::new();
    let mut off_scale: Vec<f64> = Vec::new();
    let mut radii: Vec<String> = Vec::new();
    let mut shadows: Vec<String> = Vec::new();
    let mut transition_decls = 0usize;
    let mut max_duration_seen = 0.0f64;
    let mut transition_all = false;
    for d in &decls {
        match d.prop.as_str() {
            "font-size" => {
                if let Some(px) = parse_px(&d.value) {
                    if px > 0.0 && !font_sizes.iter().any(|x| (*x - px).abs() < 0.1) {
                        font_sizes.push(round1(px));
                    }
                }
            }
            "font-weight" => {
                if let Ok(w) = d.value.trim().parse::<u32>() {
                    if !weights.contains(&w) {
                        weights.push(w);
                    }
                }
            }
            "border-radius" => {
                let v = d.value.trim().to_lowercase();
                if !v.is_empty() && !radii.contains(&v) {
                    radii.push(v);
                }
            }
            "box-shadow" => {
                let v = d.value.trim().to_lowercase();
                if !v.is_empty() && v != "none" && !shadows.contains(&v) {
                    shadows.push(v);
                }
            }
            "transition" | "animation" | "transition-duration" | "animation-duration" => {
                transition_decls += 1;
                if d.prop == "transition" && d.value.to_lowercase().contains("all") {
                    transition_all = true;
                }
                for ms in extract_durations_ms(&d.value) {
                    if ms > max_duration_seen {
                        max_duration_seen = ms;
                    }
                }
            }
            p if is_spacing_prop(p) => {
                for tok in d.value.split_whitespace() {
                    if tok == "auto" || tok.starts_with("calc") || tok.starts_with("var") || tok.contains('%') {
                        continue;
                    }
                    if let Some(px) = parse_px(tok) {
                        let abs = px.abs();
                        if abs < 0.01 {
                            continue;
                        }
                        let on_scale = spacing_scale.iter().any(|s| (s - abs).abs() <= tolerance);
                        if !on_scale && !off_scale.iter().any(|x| (*x - abs).abs() < 0.1) && off_scale.len() < 24 {
                            off_scale.push(round1(abs));
                        }
                    }
                }
            }
            _ => {}
        }
        if d.prop != "box-shadow" && d.prop != "text-shadow" && d.prop != "filter" {
            for c in extract_hex_colors(&d.value) {
                if !colors.contains(&c) {
                    colors.push(c);
                }
            }
        }
    }
    font_sizes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    weights.sort_unstable();
    let off_scale_sorted = {
        let mut v = off_scale.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v
    };

    let mut issues: Vec<DesignIssue> = Vec::new();
    if font_sizes.len() > max_font_sizes {
        issues.push(DesignIssue {
            id: "font-hierarchy".into(),
            title: "字号层级过多".into(),
            severity: "warn".into(),
            detail: format!("出现 {} 种字号（上限 {} 种），层级容易显得零散。", font_sizes.len(), max_font_sizes),
            suggestion: "收敛到 3–5 档字号：正文 / 辅助 / 小标题 / 标题 / 展示数字，其余归并到同一档。".into(),
            evidence: font_sizes.iter().map(|x| format!("{}px", x)).collect(),
        });
    }
    let tiny: Vec<f64> = font_sizes.iter().copied().filter(|x| *x < min_body).collect();
    if !tiny.is_empty() {
        issues.push(DesignIssue {
            id: "font-too-small".into(),
            title: "存在过小字号".into(),
            severity: "warn".into(),
            detail: format!("出现小于 {}px 的字号，影响可读性。", min_body),
            suggestion: format!("正文至少 {}px，辅助说明不低于 {}px。", min_body, min_body),
            evidence: tiny.iter().map(|x| format!("{}px", x)).collect(),
        });
    }
    if weights.len() > max_weights {
        issues.push(DesignIssue {
            id: "font-weight-variety".into(),
            title: "字重种类过多".into(),
            severity: "warn".into(),
            detail: format!("使用了 {} 种字重（上限 {} 种）。", weights.len(), max_weights),
            suggestion: "通常 400 / 500 / 600 三档足够表达层级。".into(),
            evidence: weights.iter().map(|x| x.to_string()).collect(),
        });
    }
    if !off_scale_sorted.is_empty() {
        issues.push(DesignIssue {
            id: "spacing-off-scale".into(),
            title: "间距未落在刻度上".into(),
            severity: "warn".into(),
            detail: format!("有 {} 个间距值不在预设刻度上。", off_scale_sorted.len()),
            suggestion: format!("优先使用刻度 {}（允许 ±{}px 误差）。", spacing_scale.iter().map(|x| format!("{}", x)).collect::<Vec<_>>().join("/"), tolerance),
            evidence: off_scale_sorted.iter().take(8).map(|x| format!("{}px", x)).collect(),
        });
    }
    if colors.len() > max_colors {
        issues.push(DesignIssue {
            id: "color-overuse".into(),
            title: "颜色数量超量".into(),
            severity: "warn".into(),
            detail: format!("检测到 {} 个不同颜色值（上限 {} 个）。", colors.len(), max_colors),
            suggestion: "收敛到一套语义色：背景 / 表面 / 正文 / 次要文字 / 描边 / 主色 / 危险色，其他用透明度或同色系衍生。".into(),
            evidence: colors.iter().take(12).cloned().collect(),
        });
    }
    if radii.len() > max_radius {
        issues.push(DesignIssue {
            id: "radius-variety".into(),
            title: "圆角档位过多".into(),
            severity: "warn".into(),
            detail: format!("使用了 {} 种圆角值（上限 {} 种），页面容易失去统一感。", radii.len(), max_radius),
            suggestion: "固定 2–3 档圆角（小 / 中 / 胶囊或全圆），全局复用。".into(),
            evidence: radii.iter().take(8).cloned().collect(),
        });
    }
    if shadows.len() > max_shadow {
        issues.push(DesignIssue {
            id: "shadow-variety".into(),
            title: "阴影样式过多".into(),
            severity: "warn".into(),
            detail: format!("使用了 {} 种阴影（上限 {} 种）。", shadows.len(), max_shadow),
            suggestion: "收敛到 1–2 档阴影：轻抬升 + 浮层，避免每张卡片一个阴影。".into(),
            evidence: shadows.iter().take(6).cloned().collect(),
        });
    }
    if transition_all || transition_decls > max_transition_rules || max_duration_seen > max_duration {
        let mut ev = Vec::new();
        if transition_all {
            ev.push("transition: all".to_string());
        }
        if transition_decls > max_transition_rules {
            ev.push(format!("过渡 / 动画声明 {} 处", transition_decls));
        }
        if max_duration_seen > max_duration {
            ev.push(format!("最长时长 {}ms", max_duration_seen));
        }
        issues.push(DesignIssue {
            id: "motion-abuse".into(),
            title: "动效滥用".into(),
            severity: "warn".into(),
            detail: format!(
                "过渡声明 {} 处（上限 {}），最长 {}ms（上限 {}ms）{}。",
                transition_decls,
                max_transition_rules,
                max_duration_seen.round(),
                max_duration,
                if transition_all { "，且使用了 transition: all" } else { "" }
            ),
            suggestion: "只对具体属性（颜色 / 透明度 / transform）加 120–240ms 过渡，避免 transition: all 和整页 / 列表项位移动画。".into(),
            evidence: ev,
        });
    }
    if hover_rules > max_hover {
        issues.push(DesignIssue {
            id: "hover-overuse".into(),
            title: "悬浮样式滥用".into(),
            severity: "warn".into(),
            detail: format!("检测到 {} 处 :hover 规则（上限 {}）。", hover_rules, max_hover),
            suggestion: "只给可点击的按钮 / 卡片 / 链接加 hover，静态容器不加悬浮效果。".into(),
            evidence: vec![format!("{} 处 :hover", hover_rules)],
        });
    }
    // 额外提示在规则里的 discouragedPatterns
    if let Some(patterns) = rules.get("discouragedPatterns").and_then(|v| v.as_array()) {
        for pat in patterns {
            if let Some(p) = pat.as_str() {
                if lower_css.contains(&p.to_lowercase()) && p != "transition: all" {
                    issues.push(DesignIssue {
                        id: format!("discouraged-{}", p.replace([' ', ':', '-'], "_")),
                        title: format!("不建议的写法：{}", p),
                        severity: "warn".into(),
                        detail: format!("样式中出现了 `{}`，容易带来性能或视觉噪音问题。", p),
                        suggestion: "按预设动效规则替换为克制的过渡，或去掉该写法。".into(),
                        evidence: vec![p.to_string()],
                    });
                }
            }
        }
    }

    let ok = issues.is_empty();
    DesignCheckReport {
        preset_id: preset_id.unwrap_or("").to_string(),
        ok,
        issue_count: issues.len(),
        issues,
        stats: DesignStats {
            font_sizes,
            font_weights: weights,
            color_count: colors.len(),
            spacing_off_scale: off_scale_sorted,
            radius_variants: radii.len(),
            shadow_variants: shadows.len(),
            transition_rules: transition_decls,
            hover_rules,
            max_transition_ms: max_duration_seen,
        },
    }
}

/// 针对检查结果生成「一键调整」提示词。
pub fn check_fix_prompt(report: &DesignCheckReport, preset_id: &str) -> String {
    let mut out = String::new();
    out.push_str("请按以下设计规范问题调整当前页面 / 原型，保留功能与结构不变，只收敛视觉系统：\n");
    if let Ok(p) = preset_prompt(preset_id, None) {
        out.push_str(&p);
    }
    for i in &report.issues {
        out.push_str(&format!("\n- [{}] {}：{}\n  建议：{}", i.severity, i.title, i.detail, i.suggestion));
        if !i.evidence.is_empty() {
            out.push_str(&format!("\n  证据：{}", i.evidence.join("、")));
        }
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_json_has_presets_and_rules() {
        let v = builtin();
        let presets = v["presets"].as_array().expect("presets 应存在");
        assert!(presets.len() >= 3);
        assert!(presets.iter().any(|p| p["id"] == "editorial"));
        assert!(v["rules"]["spacingScale"].as_array().unwrap().len() >= 5);
        // 合并结果至少要带上预设里定义的字号与间距刻度
        let prompt = preset_prompt("editorial", Some("主色用橙色")).unwrap();
        assert!(prompt.contains("编辑部极简"));
        assert!(prompt.contains("字号刻度"));
        assert!(prompt.contains("主色用橙色"));
    }

    #[test]
    fn builtin_game_art_presets_are_fixed_styles() {
        let v = builtin();
        let presets = v["presets"].as_array().expect("presets 应存在");
        let expected = [
            ("cuphead-rubberhose", "茶杯红", "#C82834", "rubber-hose"),
            ("hollow-knight-gothic", "魂火白", "#E4EAF0", "gothic ink"),
            ("zelda-botw-cel", "草原绿", "#7DA65D", "cel-shaded"),
            ("minecraft-voxel", "草方块绿", "#5D9B3A", "voxel"),
            ("stardew-cozy-pixel", "麦田金", "#E8AD32", "16-bit"),
            ("okami-sumi-e", "天青蓝", "#2E9BE6", "sumi-e"),
            ("ori-luminous", "灵光白", "#CBF5EE", "luminous"),
            ("journey-minimal-light", "沙丘金", "#D8A267", "minimalist"),
            ("limbo-monochrome", "雾白", "#E4E4E4", "monochrome"),
            ("persona5-pop-comic", "怪盗红", "#E21836", "pop-art"),
        ];
        for (id, palette_name, hex, needle) in expected {
            let p = presets
                .iter()
                .find(|p| p["id"] == id)
                .unwrap_or_else(|| panic!("缺少内置游戏美术风格预设 {}", id));
            assert_eq!(p["category"], "game-art", "{}", id);
            let palette = p["palette"].as_array().expect("palette 应存在");
            assert_eq!(palette.len(), 4, "{} 应有 4 个色板色", id);
            assert!(
                palette.iter().any(|c| c["name"] == palette_name && c["hex"] == hex),
                "{} 色板缺少 {} {}",
                id,
                palette_name,
                hex
            );
            let prompt = p["prompt"].as_str().unwrap_or("");
            assert!(prompt.contains("【风格配方"), "{} 缺少风格配方", id);
            assert!(prompt.to_lowercase().contains(needle), "{} 提示词缺少 {}", id, needle);
            assert!(p["colors"]["semantic"]["primary"].as_str().is_some(), "{} 缺主色令牌", id);
            assert!(p["typography"]["sizesPx"].as_array().map(|a| !a.is_empty()).unwrap_or(false), "{}", id);
            let block = preset_prompt(id, None).unwrap();
            assert!(block.contains("风格配方") && block.contains(palette_name), "{}", block);
        }
        assert!(presets.len() >= 13, "内置预设应包含 3 个设计预设 + 10 个游戏美术风格");
    }

    #[test]
    fn custom_preset_roundtrip_and_cannot_shadow_builtin() {
        let d = std::env::temp_dir().join(format!("forge-dp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        let custom = serde_json::json!({
            "id": "my-brand",
            "name": "我的品牌",
            "description": "自定义",
            "prompt": "圆角 10px，主色 #ff6600",
            "spacing": { "scalePx": [0, 4, 8, 16, 24] }
        });
        let list = save_custom(&d, custom.clone()).unwrap();
        assert_eq!(list.len(), 1);
        let all = list_all(&d);
        assert!(all["presets"].as_array().unwrap().iter().any(|p| p["id"] == "my-brand" && p["custom"] == true));
        // 更新同 id 不重复
        let list = save_custom(&d, custom).unwrap();
        assert_eq!(list.len(), 1);
        // 覆盖内置 id 应报错
        assert!(save_custom(&d, serde_json::json!({"id":"editorial","name":"x"})).is_err());
        let list = delete_custom(&d, "my-brand").unwrap();
        assert!(list.is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn clean_design_passes_no_issues() {
        let html = r#"<html><head><style>
          body { background: #ffffff; color: #1a1a1a; font-size: 16px; font-weight: 400; margin: 0; padding: 24px; }
          h1 { font-size: 25px; font-weight: 600; margin: 0 0 16px; }
          p { font-size: 14px; color: #6b6b6b; margin: 0 0 8px; line-height: 1.6; }
          .card { background: #f7f7f5; border: 1px solid #e3e3df; border-radius: 12px; box-shadow: 0 1px 2px rgba(0,0,0,0.06); padding: 16px; }
          button { background: #1f5eff; color: #ffffff; border-radius: 6px; padding: 8px 16px; transition: background 180ms ease; }
          button:hover { background: #1849cc; }
        </style></head><body><div class="card"><h1>标题</h1><p>正文</p><button>按钮</button></div></body></html>"#;
        let report = check_design(html, None, Some("editorial"));
        assert!(report.ok, "干净样式不应报问题: {:?}", report.issues);
        assert_eq!(report.stats.color_count, 7);
        assert!(report.stats.font_sizes.contains(&16.0));
    }

    #[test]
    fn detects_template_smells() {
        let css = r#"
          .a { font-size: 10px; font-size: 11px; font-size: 13px; font-size: 15px; font-size: 19px; font-size: 27px; font-size: 41px; font-weight: 300; font-weight: 350; font-weight: 450; font-weight: 550; font-weight: 650; }
          .b { padding: 7px 13px 19px 27px; margin: 3px; gap: 11px; }
          .c { color: #111111; background: #222222; border-color: #333333; }
          .d { color: #444444; background: #555555; border-color: #666666; }
          .e { color: #777777; background: #888888; border-color: #999999; }
          .f { border-radius: 1px; } .g { border-radius: 2px; } .h { border-radius: 3px; }
          .i { border-radius: 4px; } .j { border-radius: 5px; } .k { border-radius: 6px; }
          .l { box-shadow: 0 1px 1px red; } .m { box-shadow: 0 2px 2px blue; } .n { box-shadow: 0 3px 3px green; }
          .o { box-shadow: 0 4px 4px pink; } .p { box-shadow: 0 5px 5px white; } .q { box-shadow: 0 6px 6px black; }
          .r { transition: all 800ms ease; }
          .s:hover { color: red; } .t:hover { color: blue; }
        "#;
        let html = format!("<html><head><style>{}</style></head><body></body></html>", css);
        let report = check_design(&html, None, Some("editorial"));
        assert!(!report.ok);
        let ids: Vec<&str> = report.issues.iter().map(|i| i.id.as_str()).collect();
        for want in [
            "font-hierarchy",
            "font-too-small",
            "font-weight-variety",
            "spacing-off-scale",
            "color-overuse",
            "radius-variety",
            "shadow-variety",
            "motion-abuse",
        ] {
            assert!(ids.contains(&want), "应检出 {}: {:?}", want, ids);
        }
        let motion = report.issues.iter().find(|i| i.id == "motion-abuse").unwrap();
        assert!(motion.detail.contains("transition: all"));
        assert_eq!(report.stats.max_transition_ms, 800.0);
    }

    #[test]
    fn detects_hover_overuse_and_shortcut_prompt() {
        let mut css = String::new();
        for i in 0..30 {
            css.push_str(&format!(".x{}:hover {{ color: #123456; }}\n", i));
        }
        let report = check_design(&css, None, Some("data-dense"));
        assert!(report.issues.iter().any(|i| i.id == "hover-overuse"));
        let prompt = check_fix_prompt(&report, "data-dense");
        assert!(prompt.contains("悬浮样式滥用"));
        assert!(prompt.contains("设计规范预设"));
    }

    #[test]
    fn inline_styles_are_checked_too() {
        let html = r#"<div style="font-size: 9px; padding: 27px; color: #123456;">x</div>"#;
        let report = check_design(html, None, None);
        assert!(report.issues.iter().any(|i| i.id == "font-too-small"));
        assert!(report.issues.iter().any(|i| i.id == "spacing-off-scale"));
    }
}
