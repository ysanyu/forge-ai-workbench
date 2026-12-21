//! 设计稿复刻自检评分与反模板化门禁（纯本地规则，不联网）。
//!
//! 对原型 / UI 设计稿的 HTML + CSS 做五项检查：排版、间距刻度、对比度、可访问性、
//! 响应式断点；同时识别常见 AI 模板化设计问题，并给出可定位到元素 / 文件行号的选择器、
//! 片段与修改建议。阻断级问题会拦截通过状态，前端可逐项重检并记录前后分数。
//!
//! 审查报告只写项目 `.forge/design-review/`（应用产物，下次生成覆盖 latest.json，
//! 历史报告只增不删），一键修复会把问题清单整理成提示词回填给 Claude。

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// 迭代记录目录：同一面板反复复刻时，前后评分与改进清单都按轮次留在这里。
/// 只写应用产物目录，不碰用户的原型 / 设计稿源文件。
pub fn iteration_dir(project: &Path) -> PathBuf {
    reports_dir(project).join("iterations")
}

/// 项目内应用产物目录：审查报告存在这里，不碰用户的原型 / 设计稿源文件。
pub fn reports_dir(project: &Path) -> PathBuf {
    project.join(".forge").join("design-review")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewFinding {
    pub id: String,
    pub category: String,
    /// blocking | warn | info
    pub severity: String,
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub selector: String,
    /// 产物相对路径（prototype/index.html、.forge/ui/designs/xxx.html …）
    #[serde(default)]
    pub file: String,
    /// 产物内的行号（1 起；全局 CSS 拼接时会换算回原文件行号）
    #[serde(default)]
    pub line: usize,
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub suggestion: String,
}

impl ReviewFinding {
    fn new(
        id: &str,
        category: &str,
        severity: &str,
        title: &str,
        detail: impl Into<String>,
        selector: &str,
        snippet: &str,
        suggestion: &str,
    ) -> Self {
        let (file, line) = parse_location(snippet);
        Self {
            id: id.into(),
            category: category.into(),
            severity: severity.into(),
            title: title.into(),
            detail: detail.into(),
            selector: selector.into(),
            file,
            line,
            snippet: truncate(snippet, 180),
            suggestion: suggestion.into(),
        }
    }
}

/// 从 elem_ref() 生成的 "L12 <div …>" 片段里拆出文件内行号。
/// 审查本身不持有产物路径，命令层会把 file 替换为真实相对路径。
fn parse_location(snippet: &str) -> (String, usize) {
    let s = snippet.trim();
    if let Some(rest) = s.strip_prefix('L') {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<usize>() {
            if rest[digits.len()..].starts_with(' ') {
                return (String::new(), n);
            }
        }
    }
    (String::new(), 0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreItem {
    pub id: String,
    pub label: String,
    /// 0..=100
    pub score: u32,
    pub max: u32,
    /// pass | warn | fail
    pub status: String,
    pub blocking: bool,
    pub summary: String,
    pub findings: Vec<ReviewFinding>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateReview {
    pub score: u32,
    pub blocked: bool,
    pub findings: Vec<ReviewFinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewReport {
    pub preset_id: String,
    pub overall: u32,
    pub grade: String,
    /// 无阻断级问题时为 true
    pub ok: bool,
    pub blocked: bool,
    pub blocking_count: usize,
    pub warn_count: usize,
    pub categories: Vec<ScoreItem>,
    pub template: TemplateReview,
    pub checked_at: String,
}

const CATEGORY_LABELS: [(&str, &str); 6] = [
    ("layout", "排版"),
    ("spacing", "间距刻度"),
    ("contrast", "对比度"),
    ("accessibility", "可访问性"),
    ("responsive", "响应式断点"),
    ("tokens", "Token 一致性"),
];

fn truncate(s: &str, max_chars: usize) -> String {
    let cleaned = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() <= max_chars {
        cleaned
    } else {
        let mut out: String = cleaned.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

fn now_label() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[derive(Debug, Clone, Default)]
struct Element {
    tag: String,
    id: String,
    classes: Vec<String>,
    selector: String,
    snippet: String,
    line: usize,
    inline: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
struct CssRule {
    selector: String,
    decls: Vec<(String, String)>,
    line: usize,
}

fn attr_value(attrs: &str, name: &str) -> String {
    let low = attrs.to_ascii_lowercase();
    let needle = format!("{}=", name.to_ascii_lowercase());
    let mut search_from = 0usize;
    while let Some(pos) = low[search_from..].find(&needle) {
        let start = search_from + pos;
        let boundary = start == 0
            || !low.as_bytes()[start - 1].is_ascii_alphanumeric()
                && low.as_bytes()[start - 1] != b'-';
        if boundary {
            let rest = &attrs[start + needle.len()..];
            let rest = rest.trim_start();
            if let Some(stripped) = rest.strip_prefix('"').or_else(|| rest.strip_prefix('\'')) {
                if let Some(end) = stripped.find(['"', '\'']) {
                    return stripped[..end].to_string();
                }
            } else {
                let end = rest
                    .find(|c: char| c.is_whitespace() || c == '>')
                    .unwrap_or(rest.len());
                return rest[..end].trim_end_matches('/').to_string();
            }
        }
        search_from = start + needle.len();
    }
    String::new()
}

fn parse_decls(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for part in text.split(';') {
        let Some((k, v)) = part.split_once(':') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim().trim_end_matches("!important").trim().to_string();
        if !k.is_empty() && !v.is_empty() {
            out.push((k, v));
        }
    }
    out
}

fn extract_style_blocks(html: &str) -> String {
    let mut css = String::new();
    let low = html.to_ascii_lowercase();
    let mut from = 0usize;
    while let Some(pos) = low[from..].find("<style") {
        let start = from + pos;
        let Some(gt) = html[start..].find('>') else { break };
        let body_start = start + gt + 1;
        if let Some(end_pos) = low[body_start..].find("</style") {
            let end = body_start + end_pos;
            css.push_str(&html[body_start..end]);
            css.push('\n');
            from = end + 8;
        } else {
            css.push_str(&html[body_start..]);
            break;
        }
    }
    css
}

fn parse_rules(css: &str, base_line: usize) -> Vec<CssRule> {
    // 去注释（保持行号大致不变）
    let mut clean = String::new();
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        clean.push_str(&rest[..i]);
        if let Some(j) = rest[i + 2..].find("*/") {
            let skipped = &rest[i..i + 6 + j];
            for ch in skipped.chars() {
                if ch == '\n' {
                    clean.push('\n');
                }
            }
            rest = &rest[i + 6 + j..];
        } else {
            rest = "";
            break;
        }
    }
    clean.push_str(rest);

    let mut rules = Vec::new();
    let mut offset = 0usize;
    let bytes = clean.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let Some(open_rel) = clean[i..].find('{') else { break };
        let open = i + open_rel;
        let header = clean[i..open].trim();
        let header_start = offset + i;
        let _ = header_start;
        let Some(close_rel) = clean[open + 1..].find('}') else { break };
        let close = open + 1 + close_rel;
        let body = &clean[open + 1..close];
        let line = base_line + clean[..open].matches('\n').count();
        // 跳过 @media / @keyframes / @font-face 等块本身；@media 内的嵌套只做粗略处理
        if header.starts_with('@') {
            if header.to_ascii_lowercase().starts_with("@media") {
                let inner = parse_rules(body, line);
                rules.extend(inner);
            }
        } else {
            let decls = parse_decls(body);
            if !decls.is_empty() {
                for sel in header.split(',') {
                    let sel = sel.trim();
                    if !sel.is_empty() && !sel.contains('%') && !sel.starts_with("from") && !sel.starts_with("to") {
                        rules.push(CssRule {
                            selector: sel.to_string(),
                            decls: decls.clone(),
                            line,
                        });
                    }
                }
            }
        }
        i = close + 1;
        offset = 0;
    }
    rules
}

fn parse_elements(html: &str) -> Vec<Element> {
    let mut out = Vec::new();
    let bytes = html.as_bytes();
    let low = html.to_ascii_lowercase();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut counted = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if low[i..].starts_with("<!--") {
            if let Some(end) = low[i + 4..].find("-->") {
                let seg = &html[i..i + 7 + end];
                counted += seg.matches('\n').count();
                line += counted;
                counted = 0;
                i += 7 + end;
                continue;
            }
            break;
        }
        let next = bytes.get(i + 1).copied().unwrap_or(b' ');
        if next == b'/' || next == b'!' || next == b'?' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-') {
            j += 1;
        }
        if j == i + 1 {
            i += 1;
            continue;
        }
        let tag = low[i + 1..j].to_string();
        let mut k = j;
        let mut quote: Option<u8> = None;
        while k < bytes.len() {
            let c = bytes[k];
            if let Some(q) = quote {
                if c == q {
                    quote = None;
                }
            } else if c == b'"' || c == b'\'' {
                quote = Some(c);
            } else if c == b'>' {
                break;
            }
            k += 1;
        }
        if k >= bytes.len() {
            break;
        }
        let attrs = &html[j..k];
        let snippet = &html[i..=k];
        let start_line = line;
        counted += snippet.matches('\n').count();
        line += counted;
        counted = 0;
        let id = attr_value(attrs, "id");
        let class_raw = attr_value(attrs, "class");
        let classes: Vec<String> = class_raw
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        let selector = if !id.is_empty() {
            format!("#{}", id)
        } else if !classes.is_empty() {
            format!("{}.{}", tag, classes.iter().take(2).cloned().collect::<Vec<_>>().join("."))
        } else {
            tag.clone()
        };
        let inline = parse_decls(&attr_value(attrs, "style"));
        out.push(Element {
            tag,
            id,
            classes,
            selector,
            snippet: snippet.to_string(),
            line: start_line,
            inline,
        });
        i = k + 1;
    }
    out
}

fn find_element<'a>(elements: &'a [Element], selector: &str) -> Option<&'a Element> {
    let sel = selector.trim();
    // 取最后一段（后代选择器取最右）
    let last = sel.split_whitespace().last().unwrap_or(sel);
    let last = last.trim_start_matches(['>', '+', '~']);
    if let Some(id) = last.strip_prefix('#') {
        let id: String = id.chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
        if let Some(el) = elements.iter().find(|e| e.id == id) {
            return Some(el);
        }
    }
    if let Some(cls) = last.strip_prefix('.') {
        let cls: String = cls.chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
        if let Some(el) = elements.iter().find(|e| e.classes.iter().any(|c| *c == cls)) {
            return Some(el);
        }
    }
    let tag: String = last
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if !tag.is_empty() {
        if let Some(el) = elements.iter().find(|e| e.tag == tag) {
            return Some(el);
        }
    }
    None
}

fn elem_ref(elements: &[Element], selector: &str) -> (String, String) {
    if let Some(el) = find_element(elements, selector) {
        (el.selector.clone(), format!("L{} {}", el.line, truncate(&el.snippet, 120)))
    } else {
        (
            selector.to_string(),
            truncate(selector, 120),
        )
    }
}

// ---------- 颜色 / 对比度 ----------

fn parse_color(value: &str) -> Option<(u8, u8, u8)> {
    let low = value.to_ascii_lowercase();
    if low.contains("transparent") || low.contains("currentcolor") || low.contains("inherit") || low.contains("var(") {
        return None;
    }
    for token in low.split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == ')' || c == '(') {
        let t = token.trim();
        if let Some(hex) = t.strip_prefix('#') {
            if let Some((r, g, b, a)) = crate::ui_audit::parse_hex(hex) {
                if a > 0.01 {
                    return Some((r, g, b));
                }
            }
        }
    }
    if let Some(pos) = low.find("rgb(").or_else(|| low.find("rgba(")) {
        let rest = &low[pos..];
        let start = rest.find('(')? + 1;
        let body = &rest[start..];
        let body = body.split(')').next().unwrap_or(body);
        let nums: Vec<f64> = body
            .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
            .filter_map(|s| s.trim().parse::<f64>().ok())
            .collect();
        if nums.len() >= 3 {
            let a = nums.get(3).copied().unwrap_or(1.0);
            if a > 0.01 {
                return Some((
                    nums[0].clamp(0.0, 255.0) as u8,
                    nums[1].clamp(0.0, 255.0) as u8,
                    nums[2].clamp(0.0, 255.0) as u8,
                ));
            }
        }
    }
    None
}

fn decl_color(decls: &[(String, String)], key: &str) -> Option<(u8, u8, u8)> {
    decls
        .iter()
        .find(|(k, _)| k == key || (key == "background" && k == "background-color"))
        .and_then(|(_, v)| parse_color(v))
}

fn parse_px(v: &str) -> Option<f64> {
    let mut num = String::new();
    for ch in v.trim().chars() {
        if ch.is_ascii_digit() || ch == '.' || (ch == '-' && num.is_empty()) {
            num.push(ch);
        } else if ch == 'p' || ch == 'x' {
            continue;
        } else if ch.is_whitespace() {
            continue;
        } else {
            return None;
        }
    }
    if num.is_empty() {
        return None;
    }
    num.parse::<f64>().ok()
}

fn preset_scale(preset_id: &str) -> (Vec<f64>, Vec<f64>) {
    let mut spacing = vec![0.0, 4.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0];
    let mut typography = vec![12.0, 14.0, 16.0, 20.0, 24.0, 32.0];
    if let Some(p) = crate::design_presets::find_preset(preset_id) {
        if let Some(arr) = p.pointer("/spacing/scalePx").and_then(|v| v.as_array()) {
            let vals: Vec<f64> = arr.iter().filter_map(|v| v.as_f64()).collect();
            if !vals.is_empty() {
                spacing = vals;
            }
        }
        if let Some(arr) = p.pointer("/typography/sizesPx").and_then(|v| v.as_array()) {
            let vals: Vec<f64> = arr.iter().filter_map(|v| v.as_f64()).collect();
            if !vals.is_empty() {
                typography = vals;
            }
        }
    }
    (spacing, typography)
}

fn is_spacing_prop(prop: &str) -> bool {
    matches!(
        prop,
        "margin"
            | "margin-top"
            | "margin-right"
            | "margin-bottom"
            | "margin-left"
            | "padding"
            | "padding-top"
            | "padding-right"
            | "padding-bottom"
            | "padding-left"
            | "gap"
            | "row-gap"
            | "column-gap"
    )
}

fn spacing_values(decls: &[(String, String)]) -> Vec<(String, f64, String)> {
    let mut out = Vec::new();
    for (k, v) in decls {
        if !is_spacing_prop(k) {
            continue;
        }
        for part in v.split_whitespace() {
            if let Some(px) = parse_px(part) {
                out.push((k.clone(), px, v.clone()));
            }
        }
    }
    out
}

fn near_scale(v: f64, scale: &[f64]) -> bool {
    scale.iter().any(|s| (s - v).abs() <= 1.0)
}

fn radius_values(decls: &[(String, String)]) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for (k, v) in decls {
        if k.starts_with("border-radius") {
            for part in v.split_whitespace() {
                if let Some(px) = parse_px(part) {
                    out.push((k.clone(), px));
                }
            }
        }
    }
    out
}

fn check_spacing(elements: &[Element], rules: &[CssRule], scale: &[f64]) -> ScoreItem {
    let mut findings = Vec::new();
    let mut seen_bad: BTreeSet<i64> = BTreeSet::new();
    let mut off_values: Vec<f64> = Vec::new();
    let mut all_rules = rules.to_vec();
    for el in elements {
        if !el.inline.is_empty() {
            all_rules.push(CssRule {
                selector: el.selector.clone(),
                decls: el.inline.clone(),
                line: el.line,
            });
        }
    }
    for rule in &all_rules {
        for (prop, px, raw) in spacing_values(&rule.decls) {
            if px <= 0.0 || near_scale(px, scale) {
                continue;
            }
            let key = (px * 10.0).round() as i64;
            if seen_bad.insert(key) {
                off_values.push(px);
                let (sel, snip) = elem_ref(elements, &rule.selector);
                findings.push(ReviewFinding::new(
                    "spacing-off-scale",
                    "spacing",
                    "warn",
                    "间距不在规范刻度上",
                    format!("{} 使用了 {}（{}）", prop, raw, px),
                    &sel,
                    &snip,
                    &format!(
                        "改用间距刻度：{}px；统一用设计 token 而不是零散数值。",
                        scale.iter().map(|s| format!("{:.0}", s)).collect::<Vec<_>>().join("/")
                    ),
                ));
            }
        }
    }
    let bad = off_values.len();
    let score = (100i32 - (bad as i32 * 12).min(80)).max(20) as u32;
    ScoreItem {
        id: "spacing".into(),
        label: "间距刻度".into(),
        score,
        max: 100,
        status: if bad == 0 { "pass" } else if score >= 70 { "warn" } else { "fail" }.into(),
        blocking: false,
        summary: if bad == 0 {
            format!("间距都落在预设刻度（{} 项）", scale.len())
        } else {
            format!("{} 个间距值偏离预设刻度", bad)
        },
        findings,
        checked_at: now_label(),
    }
}

fn check_contrast(elements: &[Element], rules: &[CssRule]) -> ScoreItem {
    let mut findings = Vec::new();
    let mut all_rules = rules.to_vec();
    for el in elements {
        if !el.inline.is_empty() {
            all_rules.push(CssRule {
                selector: el.selector.clone(),
                decls: el.inline.clone(),
                line: el.line,
            });
        }
    }
    let page_bg = all_rules
        .iter()
        .find(|r| {
            let s = r.selector.to_ascii_lowercase();
            s.contains("body") || s.contains("html") || s == ":root"
        })
        .and_then(|r| decl_color(&r.decls, "background"))
        .unwrap_or((255, 255, 255));
    let page_fg = all_rules
        .iter()
        .find(|r| {
            let s = r.selector.to_ascii_lowercase();
            s.contains("body") || s.contains("html") || s == ":root"
        })
        .and_then(|r| decl_color(&r.decls, "color"));
    let mut blocking = 0usize;
    let mut warn = 0usize;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut consider = |selector: &str, decls: &[(String, String)]| {
        let Some(fg) = decl_color(decls, "color") else { return };
        let bg = decl_color(decls, "background").unwrap_or(page_bg);
        let font_px = decls
            .iter()
            .find(|(k, _)| k == "font-size")
            .and_then(|(_, v)| parse_px(v))
            .unwrap_or(16.0);
        let bold = decls.iter().any(|(k, v)| {
            k == "font-weight"
                && (v.eq_ignore_ascii_case("bold") || v.parse::<u32>().map(|n| n >= 600).unwrap_or(false))
        });
        let ratio = crate::ui_audit::contrast_ratio(fg, bg);
        let required = crate::ui_audit::required_contrast(font_px, bold);
        let key = format!("{}|{}|{}", selector, ratio.round(), required.round());
        if !seen.insert(key) {
            return;
        }
        if ratio < 3.0 || (required >= 4.5 && ratio < required - 0.85 && ratio < 3.6) {
            blocking += 1;
            let (sel, snip) = elem_ref(elements, selector);
            findings.push(ReviewFinding::new(
                "contrast-blocking",
                "contrast",
                "blocking",
                "文字对比度严重不足",
                format!("{:.2}:1，低于可读底线（要求 ≥ {:.1}:1）", ratio, required),
                &sel,
                &snip,
                "加深文字颜色或提亮 / 压暗背景，正文至少达到 4.5:1；不要用浅灰字配浅色底。",
            ));
        } else if ratio + 0.01 < required {
            warn += 1;
            let (sel, snip) = elem_ref(elements, selector);
            findings.push(ReviewFinding::new(
                "contrast-low",
                "contrast",
                "warn",
                "文字对比度偏低",
                format!("{:.2}:1，要求 ≥ {:.1}:1", ratio, required),
                &sel,
                &snip,
                "略微加深前景色或调整背景明度，满足 WCAG AA 对比度。",
            ));
        }
    };
    for rule in &all_rules {
        consider(&rule.selector, &rule.decls);
    }
    if let Some(fg) = page_fg {
        let ratio = crate::ui_audit::contrast_ratio(fg, page_bg);
        if ratio + 0.01 < 4.5 {
            let sev = if ratio < 3.0 { "blocking" } else { "warn" };
            let (sel, snip) = elem_ref(elements, "body");
            findings.push(ReviewFinding::new(
                "page-contrast",
                "contrast",
                sev,
                "页面正文对比度不足",
                format!("正文与背景对比度 {:.2}:1（要求 ≥ 4.5:1）", ratio),
                &sel,
                &snip,
                "调整 body 的文字 / 背景色组合，保证正文清晰可读。",
            ));
            if sev == "blocking" {
                blocking += 1;
            } else {
                warn += 1;
            }
        }
    }
    let score = (100i32 - blocking as i32 * 30 - warn as i32 * 8).max(20) as u32;
    ScoreItem {
        id: "contrast".into(),
        label: "对比度".into(),
        score,
        max: 100,
        status: if blocking > 0 { "fail" } else if warn > 0 { "warn" } else { "pass" }.into(),
        blocking: blocking > 0,
        summary: if blocking + warn == 0 {
            "文字与背景对比度符合 WCAG AA".into()
        } else {
            format!("阻断 {} 项 · 提醒 {} 项", blocking, warn)
        },
        findings,
        checked_at: now_label(),
    }
}

fn check_typography(elements: &[Element], rules: &[CssRule], preset_sizes: &[f64]) -> ScoreItem {
    let mut findings = Vec::new();
    let mut sizes: BTreeSet<i64> = BTreeSet::new();
    let mut all_rules = rules.to_vec();
    for el in elements {
        if !el.inline.is_empty() {
            all_rules.push(CssRule {
                selector: el.selector.clone(),
                decls: el.inline.clone(),
                line: el.line,
            });
        }
    }
    let mut too_small = 0usize;
    for rule in &all_rules {
        for (k, v) in &rule.decls {
            if k != "font-size" {
                continue;
            }
            let Some(px) = parse_px(v) else { continue };
            sizes.insert((px * 10.0).round() as i64);
            if px < 12.0 {
                too_small += 1;
                if too_small <= 4 {
                    let (sel, snip) = elem_ref(elements, &rule.selector);
                    findings.push(ReviewFinding::new(
                        "font-too-small",
                        "typography",
                        if px < 10.0 { "blocking" } else { "warn" },
                        "字号过小",
                        format!("font-size: {}", v),
                        &sel,
                        &snip,
                        "正文不小于 14px，辅助文字不小于 12px；移动端最小 12px。",
                    ));
                }
            }
        }
    }
    let distinct: Vec<f64> = sizes.iter().map(|v| *v as f64 / 10.0).collect();
    let blocking = distinct.iter().filter(|s| **s < 10.0).count() > 0;
    let mut penalty = 0i32;
    let min = distinct.first().copied().unwrap_or(16.0);
    let max = distinct.last().copied().unwrap_or(16.0);
    if distinct.len() > 6 {
        penalty += ((distinct.len() - 6) as i32 * 10).min(30);
        findings.push(ReviewFinding::new(
            "font-too-many",
            "typography",
            "warn",
            "字号阶梯过多",
            format!("使用了 {} 种字号：{:?}", distinct.len(), distinct),
            "body",
            &format!("字号集合 {:?}", distinct),
            "收敛为 3~5 档字号（如 12/14/16/20/28px），建立清晰层级。",
        ));
    }
    if distinct.len() >= 2 && (max - min) < 4.0 {
        penalty += 15;
        findings.push(ReviewFinding::new(
            "font-hierarchy-weak",
            "typography",
            "warn",
            "字号层级不明显",
            format!("最大 {}px 与最小 {}px 仅差 {:.1}px", max, min, max - min),
            "body",
            &format!("字号范围 {:.1}~{:.1}px", min, max),
            "标题与正文至少拉开 1.4 倍差距，突出页面主次。",
        ));
    }
    if distinct.len() == 1 {
        penalty += 20;
        findings.push(ReviewFinding::new(
            "font-flat",
            "typography",
            "warn",
            "缺少字号层级",
            format!("全文只有一个字号 {}", min),
            "body",
            &format!("font-size: {}px", min),
            "至少区分标题 / 正文 / 辅助说明三级字号，并参考预设刻度 {}。",
        ));
    }
    if too_small > 4 {
        penalty += ((too_small - 4) as i32 * 5).min(20);
    }
    let scale_ok = distinct.iter().all(|s| preset_sizes.iter().any(|p| (p - s).abs() <= 1.0));
    if !distinct.is_empty() && !scale_ok && distinct.len() <= 6 {
        penalty += 8;
        findings.push(ReviewFinding::new(
            "font-off-scale",
            "typography",
            "warn",
            "字号未对齐预设刻度",
            format!("当前字号 {:?}，预设 {:?}", distinct, preset_sizes),
            "body",
            &format!("字号集合 {:?}", distinct),
            "尽量复用预设字号刻度，减少临时数值。",
        ));
    }
    if blocking {
        penalty += 20;
    }
    let score = (100 - penalty).max(20) as u32;
    ScoreItem {
        id: "typography".into(),
        label: "排版字号".into(),
        score,
        max: 100,
        status: if blocking { "fail" } else if !findings.is_empty() { "warn" } else { "pass" }.into(),
        blocking,
        summary: if findings.is_empty() {
            format!("使用 {} 档字号，层级清晰", distinct.len())
        } else {
            format!("{} 档字号 · {} 条建议", distinct.len(), findings.len())
        },
        findings,
        checked_at: now_label(),
    }
}

/// 可访问性静态检查：图片 alt、纯图标按钮的可访问名称、表单控件 label、语言声明。
/// 只做轻量规则，真正的 DOM 审查仍由 `ui_audit.js` 在 sandbox iframe 里完成。
fn check_accessibility(html: &str, elements: &[Element]) -> ScoreItem {
    let low = html.to_ascii_lowercase();
    let mut findings = Vec::new();
    let mut penalty = 0i32;
    let mut blocking = false;

    let mut bad_imgs = 0usize;
    let mut first_img: Option<&Element> = None;
    for el in elements.iter().filter(|e| e.tag == "img") {
        let has_alt = attr_value(&el.snippet, "alt");
        // alt="" 对装饰图是合法的；缺 alt 属性才是问题
        if !el.snippet.to_ascii_lowercase().contains("alt=") || has_alt.is_empty() && !el.snippet.to_ascii_lowercase().contains("alt=\"\"") {
            bad_imgs += 1;
            if first_img.is_none() {
                first_img = Some(el);
            }
        }
    }
    if bad_imgs > 0 {
        penalty += (bad_imgs as i32 * 6).min(24);
        let (sel, snip) = first_img
            .map(|e| (e.selector.clone(), format!("L{} {}", e.line, truncate(&e.snippet, 120))))
            .unwrap_or_else(|| elem_ref(elements, "img"));
        findings.push(ReviewFinding::new(
            "a11y-image-alt",
            "accessibility",
            "warn",
            "图片缺少 alt 说明",
            format!("{} 张 <img> 没有 alt 属性", bad_imgs),
            &sel,
            &snip,
            "为每张有内容的图片写简短 alt；纯装饰图用 alt=\"\"。",
        ));
    }

    let mut unnamed = 0usize;
    let mut first_btn: Option<&Element> = None;
    for el in elements.iter().filter(|e| e.tag == "button") {
        let s = el.snippet.to_ascii_lowercase();
        let visible_text = s
            .split('>')
            .nth(1)
            .map(|t| t.chars().filter(|c| c.is_alphanumeric()).count())
            .unwrap_or(0);
        let named = s.contains("aria-label=") || s.contains("aria-labelledby=") || s.contains("title=") || visible_text > 0;
        if !named {
            unnamed += 1;
            if first_btn.is_none() {
                first_btn = Some(el);
            }
        }
    }
    if unnamed > 0 {
        penalty += (unnamed as i32 * 8).min(32);
        let (sel, snip) = first_btn
            .map(|e| (e.selector.clone(), format!("L{} {}", e.line, truncate(&e.snippet, 120))))
            .unwrap_or_else(|| elem_ref(elements, "button"));
        findings.push(ReviewFinding::new(
            "a11y-button-name",
            "accessibility",
            "warn",
            "按钮缺少可访问名称",
            format!("{} 个按钮没有文字 / aria-label / title", unnamed),
            &sel,
            &snip,
            "纯图标按钮补 aria-label=\"按钮用途\"，保证读屏软件能识别。",
        ));
    }

    let inputs = elements
        .iter()
        .filter(|e| e.tag == "input" && !matches!(attr_value(&e.snippet, "type").to_ascii_lowercase().as_str(), "hidden" | "submit" | "button" | "checkbox" | "radio"))
        .count();
    let labels = elements.iter().filter(|e| e.tag == "label").count();
    if inputs > 0 && labels == 0 && !low.contains("aria-label=") {
        penalty += 16;
        let (sel, snip) = elem_ref(elements, "input");
        findings.push(ReviewFinding::new(
            "a11y-form-label",
            "accessibility",
            "warn",
            "表单控件缺少标签",
            format!("{} 个输入框，但没有 <label> 或 aria-label", inputs),
            &sel,
            &snip,
            "给每个输入框加 <label for=…> 或 aria-label，placeholder 不能代替标签。",
        ));
    }

    if !low.contains("<html") || !low.contains("lang=") {
        penalty += 8;
        findings.push(ReviewFinding::new(
            "a11y-lang",
            "accessibility",
            "warn",
            "页面未声明语言",
            "缺少 <html lang=\"zh-CN\">，读屏软件无法选择发音",
            "html",
            "<html>",
            "在 <html> 上补 lang=\"zh-CN\"（或其他实际语言）。",
        ));
    }
    let _ = blocking;
    let score = (100 - penalty).max(20) as u32;
    ScoreItem {
        id: "accessibility".into(),
        label: "可访问性".into(),
        score,
        max: 100,
        status: if findings.is_empty() { "pass" } else if score >= 70 { "warn" } else { "fail" }.into(),
        blocking: false,
        summary: if findings.is_empty() {
            "图片 / 按钮 / 表单都有基本可访问标注".into()
        } else {
            format!("{} 条可访问性建议", findings.len())
        },
        findings,
        checked_at: now_label(),
    }
}

fn check_responsive(html: &str, elements: &[Element], css: &str, rules: &[CssRule]) -> ScoreItem {
    let low = html.to_ascii_lowercase();
    let has_viewport = low.contains("<meta")
        && (low.contains("name=\"viewport\"") || low.contains("name='viewport'") || low.contains("name=viewport"));
    let mut findings = Vec::new();
    let mut blocking = false;
    let mut penalty = 0i32;
    if !has_viewport {
        blocking = true;
        penalty += 40;
        let (sel, snip) = elem_ref(elements, "body");
        findings.push(ReviewFinding::new(
            "responsive-viewport",
            "responsive",
            "blocking",
            "缺少 viewport 响应式声明",
            "页面没有 <meta name=\"viewport\" ...>，移动端会按桌面宽度缩放",
            &sel,
            &snip,
            "在 <head> 加入 <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />。",
        ));
    }
    let mut fixed_bad = 0usize;
    for rule in rules {
        let has_max = rule.decls.iter().any(|(k, _)| k == "max-width" || k == "width" && rule.decls.iter().any(|(k2, _)| k2 == "max-width"));
        for (k, v) in &rule.decls {
            if k != "width" && k != "min-width" {
                continue;
            }
            if let Some(px) = parse_px(v) {
                if px > 480.0 && !has_max {
                    fixed_bad += 1;
                    if fixed_bad <= 4 {
                        penalty += 12;
                        let (sel, snip) = elem_ref(elements, &rule.selector);
                        findings.push(ReviewFinding::new(
                            "responsive-fixed-width",
                            "responsive",
                            if px > 900.0 { "blocking" } else { "warn" },
                            "固定宽度可能撑破小屏",
                            format!("{}: {}（缺少 max-width / 百分比约束）", k, v),
                            &sel,
                            &snip,
                            "改用 max-width: 100% + 栅格 / clamp()，或补充媒体查询断点。",
                        ));
                        if px > 900.0 {
                            blocking = true;
                            penalty += 10;
                        }
                    }
                }
            }
        }
    }
    let has_media = css.to_ascii_lowercase().contains("@media");
    if !has_media && !elements.is_empty() && (fixed_bad > 0 || elements.len() > 12) {
        penalty += 8;
        findings.push(ReviewFinding::new(
            "responsive-no-media",
            "responsive",
            "warn",
            "没有响应式断点",
            "未发现 @media 媒体查询，多端布局可能挤在一起",
            "body",
            &format!("{} 个元素，未发现 @media", elements.len()),
            "至少补充一个窄屏断点（如 max-width: 768px），让栅格 / 导航折叠。",
        ));
    }
    let score = (100 - penalty).max(20) as u32;
    ScoreItem {
        id: "responsive".into(),
        label: "响应式断点".into(),
        score,
        max: 100,
        status: if blocking { "fail" } else if !findings.is_empty() { "warn" } else { "pass" }.into(),
        blocking,
        summary: if findings.is_empty() {
            "viewport 与弹性宽度配置正常".into()
        } else {
            format!("{} 条响应式建议", findings.len())
        },
        findings,
        checked_at: now_label(),
    }
}

fn check_tokens(html: &str, elements: &[Element], css: &str, rules: &[CssRule]) -> ScoreItem {
    let mut findings = Vec::new();
    let mut colors: BTreeSet<String> = BTreeSet::new();
    let mut radii: BTreeSet<i64> = BTreeSet::new();
    let mut shadows: BTreeSet<String> = BTreeSet::new();
    let mut var_uses = 0usize;
    let mut var_defs = 0usize;
    let mut all_rules = rules.to_vec();
    for el in elements {
        if !el.inline.is_empty() {
            all_rules.push(CssRule {
                selector: el.selector.clone(),
                decls: el.inline.clone(),
                line: el.line,
            });
        }
    }
    for rule in &all_rules {
        for (k, v) in &rule.decls {
            if k.starts_with("--") {
                var_defs += 1;
            }
            if v.contains("var(--") {
                var_uses += 1;
            }
            if k == "color" || k.starts_with("background") || k == "border-color" {
                if let Some((r, g, b)) = parse_color(v) {
                    colors.insert(format!("#{:02x}{:02x}{:02x}", r, g, b));
                }
            }
            for (_, px) in radius_values(std::slice::from_ref(&(k.clone(), v.clone()))) {
                radii.insert((px * 10.0).round() as i64);
            }
            if k == "box-shadow" && v != "none" {
                shadows.insert(v.clone());
            }
        }
    }
    let _ = (html, css);
    let mut penalty = 0i32;
    if colors.len() > 6 {
        penalty += (((colors.len() - 6) as i32) * 5).min(30);
        findings.push(ReviewFinding::new(
            "tokens-color-overflow",
            "tokens",
            "warn",
            "颜色数量超出 token 范围",
            format!("发现 {} 个独立颜色值", colors.len()),
            "body",
            &colors.iter().take(8).cloned().collect::<Vec<_>>().join(", "),
            "把主色 / 中性色 / 状态色收敛到 6 个以内，并写入 CSS 变量。",
        ));
    }
    if var_defs == 0 && var_uses == 0 && colors.len() > 3 {
        penalty += 15;
        findings.push(ReviewFinding::new(
            "tokens-no-css-vars",
            "tokens",
            "warn",
            "未使用 CSS 变量 token",
            format!("存在 {} 个硬编码颜色，但没有 --token 定义", colors.len()),
            "body",
            &format!("硬编码颜色：{}", colors.len()),
            "在 :root 定义颜色 / 间距 / 圆角变量，组件统一 var(--xxx) 引用。",
        ));
    }
    if radii.len() > 4 {
        penalty += ((radii.len() - 4) as i32 * 6).min(18);
        findings.push(ReviewFinding::new(
            "tokens-radius-overflow",
            "tokens",
            "warn",
            "圆角种类过多",
            format!("发现 {} 种圆角值", radii.len()),
            "body",
            &format!("radius: {:?}", radii.iter().map(|v| *v as f64 / 10.0).collect::<Vec<_>>()),
            "统一为 2~3 档圆角（如 6 / 12 / 999px）。",
        ));
    }
    if shadows.len() > 3 {
        penalty += ((shadows.len() - 3) as i32 * 6).min(18);
        findings.push(ReviewFinding::new(
            "tokens-shadow-overflow",
            "tokens",
            "warn",
            "阴影样式过多",
            format!("发现 {} 种 box-shadow", shadows.len()),
            "body",
            &shadows.iter().take(3).cloned().collect::<Vec<_>>().join(" | "),
            "收敛为 2~3 档阴影 token（如 sm / md / lg）。",
        ));
    }
    let score = (100 - penalty).max(20) as u32;
    let blocking = false;
    ScoreItem {
        id: "tokens".into(),
        label: "Token 一致性".into(),
        score,
        max: 100,
        status: if !findings.is_empty() {
            if score >= 70 { "warn" } else { "fail" }
        } else {
            "pass"
        }
        .into(),
        blocking,
        summary: if findings.is_empty() {
            format!("颜色 {} 个 · 圆角 {} 种 · CSS 变量 {} 处", colors.len(), radii.len(), var_uses)
        } else {
            format!(
                "颜色 {} 个 · 圆角 {} 种 · 变量 {} 处 · {} 条建议",
                colors.len(),
                radii.len(),
                var_uses,
                findings.len()
            )
        },
        findings,
        checked_at: now_label(),
    }
}

fn contains_emoji(s: &str) -> usize {
    s.chars()
        .filter(|c| {
            let u = *c as u32;
            (0x1F300..=0x1FAFF).contains(&u) || (0x2600..=0x27BF).contains(&u)
        })
        .count()
}

fn check_template(html: &str, elements: &[Element], css: &str, rules: &[CssRule]) -> TemplateReview {
    let mut findings = Vec::new();
    let low_html = html.to_ascii_lowercase();
    let low_css = css.to_ascii_lowercase();
    let mut blocking = 0usize;
    let mut warn = 0usize;

    if low_html.contains("lorem ipsum") {
        blocking += 1;
        findings.push(ReviewFinding::new(
            "template-lorem",
            "template",
            "blocking",
            "模板占位文案 Lorem ipsum",
            "页面仍包含 Lorem ipsum 占位文案，不能作为真实设计稿交付",
            "body",
            &truncate(html, 140),
            "替换为真实业务文案；没有内容时至少写清楚字段含义与状态。",
        ));
    }

    let purple_tokens = ["#6366f1", "#8b5cf6", "#7c3aed", "#4f46e5", "#a855f7", "#6d28d9", "139, 92, 246", "99, 102, 241"];
    let gradient_rule = rules.iter().find(|r| {
        r.decls.iter().any(|(k, v)| {
            (k == "background" || k == "background-image")
                && v.to_ascii_lowercase().contains("linear-gradient")
                && purple_tokens.iter().any(|t| v.to_ascii_lowercase().contains(t))
        })
    });
    if gradient_rule.is_some()
        || (low_css.contains("linear-gradient")
            && purple_tokens.iter().any(|t| low_css.contains(t))
            && (low_html.contains("hero") || low_html.contains("<h1")))
    {
        blocking += 1;
        let sel = gradient_rule.map(|r| r.selector.as_str()).unwrap_or("body");
        let (sel, snip) = elem_ref(elements, sel);
        findings.push(ReviewFinding::new(
            "template-purple-gradient",
            "template",
            "blocking",
            "AI 模板化紫蓝渐变主视觉",
            "检测到常见 AI 落地页的紫蓝渐变背景 + 大标题模板",
            &sel,
            &snip,
            "换成符合业务气质的主色与真实内容构图，避免默认紫蓝渐变 hero。",
        ));
    }

    let emoji_count = contains_emoji(html);
    let has_cards = low_html.contains("card") || low_html.matches("<article").count() >= 2 || low_html.matches("<section").count() >= 2;
    if emoji_count >= 3 && has_cards {
        warn += 1;
        findings.push(ReviewFinding::new(
            "template-emoji-cards",
            "template",
            "warn",
            "Emoji 图标卡片堆叠",
            format!("页面含 {} 个 Emoji，配合卡片 / 分栏使用，像通用模板", emoji_count),
            ".card",
            &truncate(html, 120),
            "改用统一风格的图标库（或项目已有图标），每个卡片只保留 1 个视觉重点。",
        ));
    }

    let mutated_pills = rules
        .iter()
        .filter(|r| {
            r.decls.iter().any(|(k, v)| k.starts_with("border-radius") && parse_px(v).map(|p| p >= 999.0).unwrap_or(false))
        })
        .count();
    if mutated_pills >= 3 {
        warn += 1;
        let sel = rules
            .iter()
            .find(|r| r.decls.iter().any(|(k, v)| k.starts_with("border-radius") && parse_px(v).map(|p| p >= 999.0).unwrap_or(false)))
            .map(|r| r.selector.as_str())
            .unwrap_or("button");
        let (sel, snip) = elem_ref(elements, sel);
        findings.push(ReviewFinding::new(
            "template-pill-overuse",
            "template",
            "warn",
            "胶囊圆角滥用",
            format!("{} 处元素使用 999px 胶囊圆角", mutated_pills),
            &sel,
            &snip,
            "胶囊只留给标签 / 开关等小组件，卡片与按钮收敛到 8~12px 圆角。",
        ));
    }

    let big_radius = rules
        .iter()
        .filter(|r| {
            r.decls.iter().any(|(k, v)| {
                k.starts_with("border-radius")
                    && parse_px(v).map(|p| p >= 28.0 && p < 999.0).unwrap_or(false)
            })
        })
        .count();
    if big_radius >= 3 {
        warn += 1;
        let sel = rules
            .iter()
            .find(|r| r.decls.iter().any(|(k, v)| k.starts_with("border-radius") && parse_px(v).map(|p| p >= 28.0 && p < 999.0).unwrap_or(false)))
            .map(|r| r.selector.as_str())
            .unwrap_or("body");
        let (sel, snip) = elem_ref(elements, sel);
        findings.push(ReviewFinding::new(
            "template-big-radius",
            "template",
            "warn",
            "超大圆角卡片",
            format!("{} 处卡片类元素圆角 ≥ 28px", big_radius),
            &sel,
            &snip,
            "卡片圆角收敛到 10~16px，避免所有模块都像气泡卡片。",
        ));
    }

    if low_css.contains("text-align: center") && low_html.contains("hero") && low_css.contains("linear-gradient") {
        warn += 1;
        findings.push(ReviewFinding::new(
            "template-centered-hero",
            "template",
            "warn",
            "居中 Hero 模板结构",
            "检测到居中大标题 + 渐变背景的通用落地页结构",
            ".hero",
            &truncate(html, 120),
            "按业务信息结构调整布局，例如左文右图、数据面板或工作台首屏。",
        ));
    }

    let score = (100i32 - blocking as i32 * 35 - warn as i32 * 10).max(10) as u32;
    TemplateReview {
        score,
        blocked: blocking > 0,
        findings,
    }
}

/// 运行完整的设计稿复刻自检。
pub fn run_review(html: &str, css: Option<&str>, preset_id: Option<&str>) -> ReviewReport {
    let preset_id = preset_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("editorial")
        .to_string();
    let style_css = extract_style_blocks(html);
    let extra_css = css.unwrap_or("");
    let combined_css = format!("{}\n{}", style_css, extra_css);
    let elements = parse_elements(html);
    let rules = parse_rules(&combined_css, 1);
    let (spacing_scale, font_scale) = preset_scale(&preset_id);

    let typography = check_typography(&elements, &rules, &font_scale);
    let categories = vec![
        ScoreItem {
            id: "layout".into(),
            label: "排版".into(),
            ..typography.clone()
        },
        check_spacing(&elements, &rules, &spacing_scale),
        check_contrast(&elements, &rules),
        check_accessibility(html, &elements),
        check_responsive(html, &elements, &combined_css, &rules),
        check_tokens(html, &elements, &combined_css, &rules),
    ];
    let template = check_template(html, &elements, &combined_css, &rules);
    let blocking_count: usize = categories
        .iter()
        .flat_map(|c| c.findings.iter())
        .filter(|f| f.severity == "blocking")
        .count()
        + template
            .findings
            .iter()
            .filter(|f| f.severity == "blocking")
            .count();
    let warn_count: usize = categories
        .iter()
        .flat_map(|c| c.findings.iter())
        .filter(|f| f.severity == "warn")
        .count()
        + template
            .findings
            .iter()
            .filter(|f| f.severity == "warn")
            .count();
    let cat_avg: u32 = if categories.is_empty() {
        0
    } else {
        categories.iter().map(|c| c.score).sum::<u32>() / categories.len() as u32
    };
    let overall = ((cat_avg as f64 * 0.8) + (template.score as f64 * 0.2)).round() as u32;
    let grade = match overall {
        95..=100 => "A+",
        88..=94 => "A",
        78..=87 => "B",
        68..=77 => "C",
        56..=67 => "D",
        _ => "E",
    }
    .to_string();
    let ok = blocking_count == 0;
    ReviewReport {
        preset_id,
        overall,
        grade,
        ok,
        blocked: !ok,
        blocking_count,
        warn_count,
        categories,
        template,
        checked_at: now_label(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DualTrackScores {
    /// 结构轨：排版 / 间距 / 响应式 / Token（决定页面骨架是否还原）
    pub structure: Vec<ScoreItem>,
    /// 视觉规范轨：对比度 / 可访问性 / 反模板化（决定视觉规范是否达标）
    pub visual: Vec<ScoreItem>,
    pub structure_score: u32,
    pub visual_score: u32,
    /// 四维细分：结构还原 / 间距 / 色彩 / 字体。
    pub dimensions: Vec<FourDimension>,
}

/// 四维评分：覆盖结构、间距、色彩、字体；每维可点击定位到对应评分项。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FourDimension {
    pub id: String,
    pub label: String,
    pub score: u32,
    pub max: u32,
    pub status: String,
    pub item_id: String,
    pub summary: String,
}

/// 从六维审查结果映射到「结构 / 间距 / 色彩 / 字体」四个维度。
/// 色彩取对比度 + Token 一致性均值，字体取排版分，结构取响应式分，保证四维都可回链到原评分项。
pub fn four_dimensions(report: &ReviewReport, tracks: &DualTrackScores) -> Vec<FourDimension> {
    let get = |id: &str| -> (u32, &str, &str) {
        report
            .categories
            .iter()
            .find(|c| c.id == id)
            .map(|c| (c.score, c.status.as_str(), c.summary.as_str()))
            .unwrap_or((0, "fail", "没有对应审查项"))
    };
    let (layout, layout_status, layout_summary) = get("layout");
    let (spacing, spacing_status, spacing_summary) = get("spacing");
    let (contrast, contrast_status, contrast_summary) = get("contrast");
    let (tokens, tokens_status, tokens_summary) = get("tokens");
    let (responsive, responsive_status, responsive_summary) = get("responsive");
    let color = (contrast + tokens) / 2;
    let color_status = if contrast_status == "fail" || tokens_status == "fail" {
        "fail"
    } else if contrast_status == "warn" || tokens_status == "warn" {
        "warn"
    } else {
        "pass"
    };
    let _ = tracks; // 四维由报告项直接派生，保留参数便于后续扩展轨权重
    vec![
        FourDimension {
            id: "structure".into(),
            label: "结构还原".into(),
            score: responsive,
            max: 100,
            status: responsive_status.to_string(),
            item_id: "responsive".into(),
            summary: format!("响应式：{}", truncate(responsive_summary, 80)),
        },
        FourDimension {
            id: "spacing".into(),
            label: "间距".into(),
            score: spacing,
            max: 100,
            status: spacing_status.to_string(),
            item_id: "spacing".into(),
            summary: truncate(spacing_summary, 90),
        },
        FourDimension {
            id: "color".into(),
            label: "色彩".into(),
            score: color,
            max: 100,
            status: color_status.to_string(),
            item_id: "contrast".into(),
            summary: format!("对比度 {} · Token {}（{}）", contrast, tokens, truncate(tokens_summary, 60)),
        },
        FourDimension {
            id: "typography".into(),
            label: "字体".into(),
            score: layout,
            max: 100,
            status: layout_status.to_string(),
            item_id: "layout".into(),
            summary: truncate(layout_summary, 90),
        },
    ]
}

/// 把六维 + 反模板化评分归到「结构还原」与「视觉规范」两轨，便于同面板反复迭代对比。
pub fn dual_track(report: &ReviewReport) -> DualTrackScores {
    let mut structure = Vec::new();
    let mut visual = Vec::new();
    for c in &report.categories {
        match c.id.as_str() {
            "contrast" | "accessibility" => visual.push(c.clone()),
            _ => structure.push(c.clone()),
        }
    }
    visual.push(ScoreItem {
        id: "template".into(),
        label: "反模板化".into(),
        score: report.template.score,
        max: 100,
        status: if report.template.blocked { "fail".into() } else { "pass".into() },
        blocking: report.template.blocked,
        summary: format!("模板化问题 {} 项", report.template.findings.len()),
        findings: report.template.findings.clone(),
        checked_at: report.checked_at.clone(),
    });
    let avg = |items: &[ScoreItem]| -> u32 {
        if items.is_empty() { 0 } else { items.iter().map(|i| i.score).sum::<u32>() / items.len() as u32 }
    };
    let mut tracks = DualTrackScores {
        structure_score: avg(&structure),
        visual_score: avg(&visual),
        structure,
        visual,
        dimensions: Vec::new(),
    };
    tracks.dimensions = four_dimensions(report, &tracks);
    tracks
}

/// 生成逐条可点击定位的改进清单（按严重度与分数排序）。
pub fn improvement_list(report: &ReviewReport) -> Vec<ReviewFinding> {
    let rank = |s: &str| match s { "blocking" => 0, "warn" => 1, _ => 2 };
    let mut out: Vec<ReviewFinding> = report
        .categories
        .iter()
        .flat_map(|c| c.findings.iter().cloned())
        .chain(report.template.findings.iter().cloned())
        .collect();
    out.sort_by(|a, b| rank(&a.severity).cmp(&rank(&b.severity)).then(a.id.cmp(&b.id)));
    out
}

/// 一次迭代的评分快照（双轨 + 四维 + 改进清单），只落本机项目应用产物目录。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewIteration {
    pub id: String,
    pub scope: String,
    pub label: String,
    pub checked_at: String,
    pub overall: u32,
    pub structure_score: u32,
    pub visual_score: u32,
    pub dimensions: Vec<FourDimension>,
    pub improvements: Vec<ReviewFinding>,
}

/// 同一 scope / 页面的一轮迭代记录，最多保留 30 轮，历史只增不删用户文件。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewIterationState {
    pub scope: String,
    pub rounds: Vec<ReviewIteration>,
}

fn iteration_file(project: &Path, scope: &str) -> PathBuf {
    let safe: String = scope
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(80)
        .collect();
    iteration_dir(project).join(format!("{}.json", if safe.is_empty() { "all" } else { &safe }))
}

/// 读取某 scope 的迭代记录；文件不存在 / 损坏时返回空列表，不阻断审查。
pub fn load_iterations(project: &Path, scope: &str) -> ReviewIterationState {
    let text = fs::read_to_string(iteration_file(project, scope)).unwrap_or_default();
    serde_json::from_str::<ReviewIterationState>(&text)
        .unwrap_or_else(|_| ReviewIterationState { scope: scope.to_string(), rounds: Vec::new() })
}

/// 记录一轮自检评分，返回最新状态（最多 30 轮）。失败时给人话错误，不写用户项目文件。
pub fn append_iteration(
    project: &Path,
    scope: &str,
    label: &str,
    report: &ReviewReport,
    tracks: &DualTrackScores,
) -> Result<ReviewIterationState, String> {
    let mut state = load_iterations(project, scope);
    state.scope = scope.to_string();
    state.rounds.push(ReviewIteration {
        id: chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string(),
        scope: scope.to_string(),
        label: label.trim().chars().take(120).collect(),
        checked_at: report.checked_at.clone(),
        overall: report.overall,
        structure_score: tracks.structure_score,
        visual_score: tracks.visual_score,
        dimensions: tracks.dimensions.clone(),
        improvements: improvement_list(report),
    });
    if state.rounds.len() > 30 {
        state.rounds.drain(0..state.rounds.len() - 30);
    }
    fs::create_dir_all(iteration_dir(project))
        .map_err(|e| format!("创建迭代评分目录失败：{}（请确认项目 .forge 目录可写）", e))?;
    let text = serde_json::to_string_pretty(&state)
        .map_err(|e| format!("序列化迭代评分失败：{}", e))?;
    fs::write(iteration_file(project, scope), text)
        .map_err(|e| format!("保存迭代评分失败：{}（请确认 .forge/design-review/iterations 可写）", e))?;
    Ok(state)
}

/// 把最近两轮评分拼成「修复前 → 修复后」对比文本，供面板与提示词复用。
pub fn iteration_compare_text(state: &ReviewIterationState) -> String {
    let n = state.rounds.len();
    if n < 2 {
        return "这是第一轮自检，完成修复后再次审查即可看到前后评分变化。".to_string();
    }
    let prev = &state.rounds[n - 2];
    let curr = &state.rounds[n - 1];
    let delta = |a: u32, b: u32| -> String {
        let d = b as i32 - a as i32;
        if d > 0 { format!("+{}", d) } else { d.to_string() }
    };
    let mut out = format!(
        "第 {} 轮 → 第 {} 轮：总分 {} → {}（{}）· 结构 {} → {}（{}）· 视觉 {} → {}（{}）",
        n - 1, n, prev.overall, curr.overall, delta(prev.overall, curr.overall),
        prev.structure_score, curr.structure_score, delta(prev.structure_score, curr.structure_score),
        prev.visual_score, curr.visual_score, delta(prev.visual_score, curr.visual_score),
    );
    let prev_ids: BTreeSet<&str> = prev.improvements.iter().map(|f| f.id.as_str()).collect();
    let curr_ids: BTreeSet<&str> = curr.improvements.iter().map(|f| f.id.as_str()).collect();
    let fixed = prev_ids.difference(&curr_ids).count();
    let added = curr_ids.difference(&prev_ids).count();
    if fixed > 0 || added > 0 {
        out.push_str(&format!("；已修复 {} 项，新出现 {} 项", fixed, added));
    }
    out
}

/// 单项重检的前后分数变化，前端用它展示「修复前 → 修复后」并判定门禁是否解除。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecheckDelta {
    pub score_before: u32,
    pub score_after: u32,
    /// after - before
    pub delta: i32,
    pub status_before: String,
    pub status_after: String,
    pub blocking_before: bool,
    pub blocking_after: bool,
    pub resolved: bool,
    pub summary_before: String,
    pub summary_after: String,
}

/// 对比单项重检前后的分数与阻断状态。`resolved` 只在「原来阻断、现在不阻断」时为真，
/// 避免把单纯分数上涨误报成问题已修复（门禁只认阻断级问题是否消除）。
pub fn recheck_delta(before: &ScoreItem, after: &ScoreItem) -> RecheckDelta {
    RecheckDelta {
        score_before: before.score,
        score_after: after.score,
        delta: after.score as i32 - before.score as i32,
        status_before: before.status.clone(),
        status_after: after.status.clone(),
        blocking_before: before.blocking,
        blocking_after: after.blocking,
        resolved: before.blocking && !after.blocking,
        summary_before: before.summary.clone(),
        summary_after: after.summary.clone(),
    }
}

/// 单项重检：只返回指定分类的最新评分与问题（前端用于对比前后分数）。
pub fn recheck_category(
    html: &str,
    css: Option<&str>,
    category: &str,
    preset_id: Option<&str>,
) -> Result<ScoreItem, String> {
    let valid = CATEGORY_LABELS.iter().any(|(id, _)| *id == category);
    if !valid {
        return Err(format!("不支持的自检项：{}（可选 layout / spacing / contrast / accessibility / responsive / tokens）", category));
    }
    let report = run_review(html, css, preset_id);
    report
        .categories
        .into_iter()
        .find(|c| c.id == category)
        .ok_or_else(|| format!("自检项 {} 未返回结果", category))
}

// ---------- 报告落盘 / 对比 / 修复提示词 ----------

/// 给报告里每条问题补上产物路径（审查引擎只知道片段行号，命令层知道文件）。
pub fn with_source(mut report: ReviewReport, file: &str) -> ReviewReport {
    for cat in &mut report.categories {
        for f in &mut cat.findings {
            f.file = file.to_string();
        }
    }
    for f in &mut report.template.findings {
        f.file = file.to_string();
    }
    report
}

fn findings_for<'a>(report: &'a ReviewReport, severity: Option<&str>) -> Vec<&'a ReviewFinding> {
    report
        .categories
        .iter()
        .flat_map(|c| c.findings.iter())
        .chain(report.template.findings.iter())
        .filter(|f| severity.map(|s| f.severity == s).unwrap_or(true))
        .collect()
}

/// 保存本次审查到 `.forge/design-review/`（latest.json 覆盖，历史只增不删）。
/// 返回保存路径；绝不会删除用户的原型 / 设计稿源文件。
pub fn save_report(project: &Path, report: &ReviewReport) -> Result<PathBuf, String> {
    let dir = reports_dir(project);
    fs::create_dir_all(&dir).map_err(|e| format!("创建审查报告目录失败：{}（请确认项目 .forge 目录可写）", e))?;
    let text = serde_json::to_string_pretty(report).map_err(|e| format!("序列化审查报告失败：{}", e))?;
    let latest = dir.join("latest.json");
    fs::write(&latest, &text).map_err(|e| format!("保存审查报告失败：{}（请确认 .forge/design-review/latest.json 可写）", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut history = dir.join(format!("{}.json", stamp));
    for n in 2..1000 {
        if !history.exists() {
            break;
        }
        history = dir.join(format!("{}-{}.json", stamp, n));
    }
    let _ = fs::write(&history, &text); // 历史存不下不影响主流程
    Ok(latest)
}

/// 读取最近一次审查报告（用于打开弹窗时直接展示 / 与后一次对比）。
pub fn load_last_report(project: &Path) -> Option<ReviewReport> {
    let text = fs::read_to_string(reports_dir(project).join("latest.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// 与上一次保存的报告对比：总分变化、修复的问题、新增 / 仍存在的问题。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComparison {
    pub previous_overall: u32,
    pub current_overall: u32,
    pub overall_delta: i32,
    pub fixed: Vec<String>,
    pub added: Vec<String>,
    pub still_open: Vec<String>,
    pub has_previous: bool,
}

pub fn compare_with_last(project: &Path, current: &ReviewReport) -> ReviewComparison {
    let Some(prev) = load_last_report(project) else {
        return ReviewComparison {
            previous_overall: current.overall,
            current_overall: current.overall,
            overall_delta: 0,
            fixed: Vec::new(),
            added: Vec::new(),
            still_open: Vec::new(),
            has_previous: false,
        };
    };
    let ids = |r: &ReviewReport, sev: &str| -> BTreeSet<String> {
        findings_for(r, Some(sev))
            .into_iter()
            .map(|f| format!("{}:{}", f.category, f.id))
            .collect()
    };
    let prev_warn = ids(&prev, "warn");
    let curr_warn = ids(current, "warn");
    let prev_block = ids(&prev, "blocking");
    let curr_block = ids(current, "blocking");
    let label = |key: &str| -> String {
        let id = key.split_once(':').map(|(_, i)| i).unwrap_or(key);
        id.to_string()
    };
    ReviewComparison {
        previous_overall: prev.overall,
        current_overall: current.overall,
        overall_delta: current.overall as i32 - prev.overall as i32,
        fixed: prev_warn
            .difference(&curr_warn)
            .chain(prev_block.difference(&curr_block))
            .map(|k| label(k))
            .collect(),
        added: curr_warn
            .difference(&prev_warn)
            .chain(curr_block.difference(&prev_block))
            .map(|k| label(k))
            .collect(),
        still_open: curr_warn.intersection(&prev_warn).chain(curr_block.intersection(&prev_block)).map(|k| label(k)).collect(),
        has_previous: true,
    }
}

/// 把问题清单整理成回填给 Claude 的中文修复提示词。
pub fn fix_prompt(report: &ReviewReport, page_label: &str, scope: &str) -> Result<String, String> {
    let issues = findings_for(report, None);
    if issues.is_empty() {
        return Err("本次审查没有发现问题，不需要生成修复提示词。".to_string());
    }
    let mut out = String::new();
    out.push_str(&format!(
        "请按以下验收审查结果修复{}，保持功能与页面结构不变，只改必要的样式 / 语义 / 响应式规则：\n",
        if page_label.trim().is_empty() { "当前页面".to_string() } else { format!("「{}」", page_label.trim()) }
    ));
    out.push_str(&format!(
        "总分 {}/100（{}），阻断 {} 项 / 提醒 {} 项；目标：逐项修到无阻断、总分明显提升。\n",
        report.overall, report.grade, report.blocking_count, report.warn_count
    ));
    for (n, f) in issues.iter().enumerate().take(40) {
        out.push_str(&format!(
            "\n{}. [{}][{}] {}：{}\n   位置：{} · {}（第 {} 行）\n   建议：{}",
            n + 1,
            match f.severity.as_str() {
                "blocking" => "阻断",
                "warn" => "提醒",
                _ => "提示",
            },
            f.category,
            f.title,
            f.detail,
            if f.file.is_empty() { "当前产物" } else { &f.file },
            f.selector,
            f.line,
            f.suggestion,
        ));
    }
    let tracks = dual_track(report);
    out.push_str(&format!(
        "\n\n双轨基线：结构还原 {}/100、视觉规范 {}/100；四维：{}。\n",
        tracks.structure_score,
        tracks.visual_score,
        tracks.dimensions.iter().map(|d| format!("{} {}/100", d.label, d.score)).collect::<Vec<_>>().join("、"),
    ));
    out.push_str(&format!(
        "\n\n修复范围是{}（不要动项目业务代码）。修完自查：五项评分是否提升、反模板化告警是否消失、是否引入新的对比度 / 可访问性问题。\n",
        if scope == "proto" { " prototype/ 目录下的原型产物" } else { "当前 UI 设计稿（.forge/ui/designs/）" }
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"<!doctype html><html><head>
<meta name="viewport" content="width=device-width, initial-scale=1" />
<style>
:root { --ink: #111827; --bg: #ffffff; --accent: #2563eb; --space: 16px; }
body { margin: 0; padding: 16px; color: var(--ink); background: var(--bg); font-size: 16px; }
h1 { font-size: 28px; margin: 0 0 16px; color: var(--ink); }
p { font-size: 14px; color: #374151; margin: 0 0 12px; }
.card { padding: 12px; border-radius: 12px; box-shadow: 0 2px 8px rgba(0,0,0,.08); max-width: 100%; }
@media (max-width: 768px) { .card { padding: 8px; } }
</style></head><body><h1>订单工作台</h1><p>今日新增订单 12 笔</p><div class="card">列表</div></body></html>"#;

    const BAD: &str = r#"<html><head><style>
body { color: #999999; background: #ffffff; font-size: 16px; }
.hero { background: linear-gradient(135deg, #6366f1, #8b5cf6); text-align: center; padding: 27px; }
.card { width: 1200px; border-radius: 999px; padding: 13px; }
.btn { border-radius: 999px; }
.tag { border-radius: 999px; }
h1 { font-size: 16px; color: #777777; }
</style></head><body><div class="hero"><h1>Lorem ipsum dolor</h1><p>🚀 🎉 ✨</p></div><div class="card">卡片</div><button class="btn">开始</button><span class="tag">标签</span></body></html>"#;

    #[test]
    fn good_page_scores_high_without_blockers() {
        let r = run_review(GOOD, None, Some("editorial"));
        assert!(r.ok, "不该有阻断项: {:?}", r.categories.iter().map(|c| &c.findings).collect::<Vec<_>>());
        assert_eq!(r.blocking_count, 0);
        assert!(r.overall >= 80, "overall={}", r.overall);
        assert_eq!(r.categories.len(), 6);
        let ids: Vec<&str> = r.categories.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["layout", "spacing", "contrast", "accessibility", "responsive", "tokens"]);
        assert!(r.categories.iter().any(|c| c.label == "排版" && c.score >= 80));
    }

    #[test]
    fn accessibility_flags_missing_alt_and_aria_labels() {
        let html = r#"<html><body><img src="a.png"><button><svg></svg></button></body></html>"#;
        let r = run_review(html, None, None);
        let a11y = r.categories.iter().find(|c| c.id == "accessibility").unwrap();
        assert!(a11y.findings.iter().any(|f| f.id == "a11y-image-alt"));
        assert!(a11y.findings.iter().any(|f| f.id == "a11y-button-name"));
        assert!(a11y.score < 100);
    }

    #[test]
    fn bad_page_triggers_scores_selectors_and_template_gate() {
        let r = run_review(BAD, None, Some("editorial"));
        assert!(!r.ok && r.blocked);
        assert!(r.blocking_count >= 2, "blocking={}", r.blocking_count);
        assert!(r.template.blocked);
        let all: Vec<&ReviewFinding> = r
            .categories
            .iter()
            .flat_map(|c| c.findings.iter())
            .chain(r.template.findings.iter())
            .collect();
        assert!(all.iter().any(|f| f.id == "responsive-viewport"));
        assert!(all.iter().any(|f| f.id == "spacing-off-scale" && f.suggestion.contains("刻度")));
        assert!(all.iter().any(|f| f.id == "contrast-blocking" || f.id == "contrast-low"));
        assert!(all.iter().any(|f| f.id == "template-purple-gradient"));
        assert!(all.iter().any(|f| f.id == "template-lorem"));
        // 每条问题都能定位到元素 / 片段
        for f in &all {
            assert!(!f.selector.is_empty(), "finding {} 缺少定位选择器", f.id);
            assert!(!f.snippet.is_empty(), "finding {} 缺少元素片段", f.id);
            assert!(!f.suggestion.is_empty(), "finding {} 缺少修改建议", f.id);
        }
        assert!(r.overall < 80);
        let contrast = r.categories.iter().find(|c| c.id == "contrast").unwrap();
        assert!(contrast.blocking);
    }

    #[test]
    fn single_category_recheck_matches_full_report() {
        let full = run_review(GOOD, None, Some("data-dense"));
        let one = recheck_category(GOOD, None, "layout", Some("data-dense")).unwrap();
        let base = full.categories.iter().find(|c| c.id == "layout").unwrap();
        assert_eq!(one.score, base.score);
        assert_eq!(one.status, base.status);
        assert!(recheck_category(GOOD, None, "nope", None).is_err());
    }

    #[test]
    fn report_saves_compares_and_builds_fix_prompt() {
        let dir = std::env::temp_dir().join(format!("forge-review-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let bad = with_source(run_review(BAD, None, None), "prototype/index.html");
        assert!(bad.categories.iter().flat_map(|c| c.findings.iter()).chain(bad.template.findings.iter()).all(|f| f.file == "prototype/index.html"));
        assert!(bad.categories.iter().flat_map(|c| c.findings.iter()).any(|f| f.line > 0));
        save_report(&dir, &bad).unwrap();
        assert!(reports_dir(&dir).join("latest.json").is_file());
        let same = with_source(run_review(BAD, None, None), "prototype/index.html");
        let cmp = compare_with_last(&dir, &same);
        assert!(cmp.has_previous);
        assert_eq!(cmp.overall_delta, 0);
        let good = with_source(run_review(GOOD, None, None), "prototype/index.html");
        let cmp2 = compare_with_last(&dir, &good);
        assert!(cmp2.overall_delta > 0, "delta={}", cmp2.overall_delta);
        assert!(!cmp2.fixed.is_empty());
        let prompt = fix_prompt(&bad, "首页", "proto").unwrap();
        assert!(prompt.contains("首页"));
        assert!(prompt.contains("prototype/index.html"));
        assert!(prompt.contains("第 "));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn dual_track_splits_structure_and_visual_with_improvements() {
        let bad = run_review(BAD, None, None);
        let tracks = dual_track(&bad);
        let ids: Vec<&str> = tracks.structure.iter().map(|i| i.id.as_str()).collect();
        assert!(ids.contains(&"layout") && ids.contains(&"spacing"));
        assert!(!ids.contains(&"contrast"));
        let vids: Vec<&str> = tracks.visual.iter().map(|i| i.id.as_str()).collect();
        assert!(vids.contains(&"contrast") && vids.contains(&"template"));
        assert!(tracks.structure_score <= 100 && tracks.visual_score <= 100);
        let list = improvement_list(&bad);
        assert!(!list.is_empty());
        assert!(list.windows(2).all(|w| {
            let rank = |s: &str| match s { "blocking" => 0, "warn" => 1, _ => 2 };
            rank(&w[0].severity) <= rank(&w[1].severity)
        }));
        let dims: Vec<&str> = tracks.dimensions.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(dims, vec!["structure", "spacing", "color", "typography"]);
        assert!(tracks.dimensions.iter().all(|d| d.score <= 100 && !d.item_id.is_empty()));
    }

    #[test]
    fn iteration_rounds_keep_history_and_compare_before_after() {
        let dir = std::env::temp_dir().join(format!("forge-review-iter-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = run_review(BAD, None, None);
        let good = run_review(GOOD, None, None);
        let bad_tracks = dual_track(&bad);
        let good_tracks = dual_track(&good);
        let first = append_iteration(&dir, "proto", "首页", &bad, &bad_tracks).unwrap();
        assert_eq!(first.rounds.len(), 1);
        let state = append_iteration(&dir, "proto", "首页", &good, &good_tracks).unwrap();
        assert_eq!(state.rounds.len(), 2);
        let text = iteration_compare_text(&state);
        assert!(text.contains("第 1 轮 → 第 2 轮"), "{}", text);
        assert!(text.contains("+"), "修复后应有正向分数变化: {}", text);
        // 历史只增不删，重复读取与损坏文件都不影响主流程
        assert_eq!(load_iterations(&dir, "proto").rounds.len(), 2);
        let _ = fs::write(iteration_file(&dir, "ui"), "not json");
        assert!(load_iterations(&dir, "ui").rounds.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn recheck_delta_reports_score_change_and_only_resolves_cleared_blockers() {
        let before = recheck_category(BAD, None, "contrast", None).unwrap();
        assert!(before.blocking, "坏页面的对比度分项应阻断");
        let after = recheck_category(GOOD, None, "contrast", None).unwrap();
        let d = recheck_delta(&before, &after);
        assert_eq!(d.score_before, before.score);
        assert_eq!(d.score_after, after.score);
        assert_eq!(d.delta, after.score as i32 - before.score as i32);
        assert!(d.delta > 0, "修复后分数应提升: {:?}", d);
        assert!(d.resolved, "阻断解除才算已修复: {:?}", d);
        assert_eq!(d.status_before, "fail");
        assert_eq!(d.status_after, "pass");

        // 分数上涨但仍阻断（或未阻断只是分数变化）都不能算「已修复」。
        let still_blocked = ScoreItem {
            score: before.score + 5,
            blocking: true,
            status: "fail".into(),
            ..before.clone()
        };
        assert!(!recheck_delta(&before, &still_blocked).resolved);
        assert_eq!(recheck_delta(&before, &still_blocked).delta, 5);
        assert!(!recheck_delta(&after, &after).resolved);
        assert_eq!(recheck_delta(&after, &after).delta, 0);
    }

    #[test]
    fn parses_inline_styles_and_rules_without_regex() {
        let html = r#"<div class="x" style="padding:27px;color:#fff;background:#000">x</div>"#;
        let r = run_review(html, None, None);
        let spacing = r.categories.iter().find(|c| c.id == "spacing").unwrap();
        assert!(spacing.findings.iter().any(|f| f.selector == "div.x"));
    }
}
