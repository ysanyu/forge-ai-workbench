//! UI 审查（无障碍 / 对比度 / 溢出 / 点击区 / 响应式）的本地辅助与规则校验。
//!
//! DOM 扫描由 `src/assets/ui-audit.js` 注入 iframe 执行（sandbox 没有 allow-same-origin，
//! 父页面无法直接访问 contentDocument）。本模块负责：
//! - 对比度等纯规则计算与阈值常量（与 JS 脚本保持一致，便于离线单测）；
//! - 把前端回传的问题列表整理成「让 Claude 按清单修复」的提示词；
//! - 校验本地审查脚本确实包含各条规则。

use serde::{Deserialize, Serialize};

pub const AUDIT_SCRIPT: &str = include_str!("../../src/assets/ui-audit.js");
pub const MIN_TARGET_PX: u32 = 32;
pub const FIXED_WIDTH_PX: u32 = 480;
pub const RULE_IDS: &[&str] = &[
    "contrast",
    "image-alt",
    "aria-name",
    "form-label",
    "overflow",
    "tap-target",
    "fixed-width",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditIssue {
    #[serde(default)]
    pub index: usize,
    pub rule: String,
    #[serde(default)]
    pub severity: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub suggestion: String,
    #[serde(default)]
    pub selector: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub contrast: Option<f64>,
    #[serde(default)]
    pub required_contrast: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudiReportSummary {
    pub total: usize,
    pub errors: usize,
    pub warnings: usize,
    pub by_rule: Vec<(String, usize)>,
    pub ok: bool,
}

pub fn parse_hex(s: &str) -> Option<(u8, u8, u8, f64)> {
    let t = s.trim().trim_start_matches('#').to_lowercase();
    let full = match t.len() {
        3 | 4 => t.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 | 8 => t,
        _ => return None,
    };
    let r = u8::from_str_radix(&full[0..2], 16).ok()?;
    let g = u8::from_str_radix(&full[2..4], 16).ok()?;
    let b = u8::from_str_radix(&full[4..6], 16).ok()?;
    let a = if full.len() == 8 {
        u8::from_str_radix(&full[6..8], 16).ok()? as f64 / 255.0
    } else {
        1.0
    };
    Some((r, g, b, a))
}

fn channel_lum(v: u8) -> f64 {
    let x = v as f64 / 255.0;
    if x <= 0.03928 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

pub fn luminance(r: u8, g: u8, b: u8) -> f64 {
    0.2126 * channel_lum(r) + 0.7152 * channel_lum(g) + 0.0722 * channel_lum(b)
}

pub fn contrast_ratio(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f64 {
    let l1 = luminance(fg.0, fg.1, fg.2);
    let l2 = luminance(bg.0, bg.1, bg.2);
    let hi = l1.max(l2);
    let lo = l1.min(l2);
    (hi + 0.05) / (lo + 0.05)
}

/// 对比度阈值：大号文字（>=24px 或 >=18.66px 粗体）3:1，其余 4.5:1。
pub fn required_contrast(font_px: f64, bold: bool) -> f64 {
    if font_px >= 24.0 || (font_px >= 18.66 && bold) {
        3.0
    } else {
        4.5
    }
}

pub fn summarize(issues: &[AuditIssue]) -> AudiReportSummary {
    let mut map: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut errors = 0;
    let mut warnings = 0;
    for i in issues {
        *map.entry(i.rule.clone()).or_insert(0) += 1;
        if i.severity == "error" {
            errors += 1;
        } else {
            warnings += 1;
        }
    }
    AudiReportSummary {
        total: issues.len(),
        errors,
        warnings,
        by_rule: map.into_iter().collect(),
        ok: issues.is_empty(),
    }
}

/// 把审查结果整理成可回填给对话 / 原型修改的修复提示词。
pub fn fix_prompt(issues: &[AuditIssue], page_label: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "UI 审查发现 {} 个问题{}，请按清单逐项修复（保持现有布局与功能不变，只改必要样式 / 语义属性）：\n",
        issues.len(),
        if page_label.trim().is_empty() { String::new() } else { format!("（{}）", page_label.trim()) }
    ));
    for (n, i) in issues.iter().enumerate().take(40) {
        out.push_str(&format!(
            "\n{}. [{}][{}] {}：{}\n   位置：{}（{}）\n   建议：{}",
            n + 1,
            if i.severity == "error" { "错误" } else { "提醒" },
            i.rule,
            if i.title.is_empty() { &i.rule } else { &i.title },
            i.message,
            if i.selector.is_empty() { i.tag.as_str() } else { i.selector.as_str() },
            i.snippet,
            i.suggestion
        ));
        if let (Some(c), Some(req)) = (i.contrast, i.required_contrast) {
            out.push_str(&format!("\n   对比度：{:.2}:1（要求 ≥ {:.1}:1）", c, req));
        }
    }
    out.push_str("\n\n修完请自查：对比度、alt/ARIA、横向溢出、点击区、固定宽度全部处理。\n");
    out
}

/// 从审计脚本里校验每条规则都被实现（防止误删本地脚本里的规则）。
pub fn script_has_rules() -> Vec<&'static str> {
    let mut missing = Vec::new();
    for rule in RULE_IDS {
        if !AUDIT_SCRIPT.contains(&format!("\"{}\"", rule)) {
            missing.push(*rule);
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_ratio_known_pairs() {
        assert!((contrast_ratio((255, 255, 255), (0, 0, 0)) - 21.0).abs() < 0.01);
        // #777 on white ≈ 4.48，不满足正文 4.5
        let c = contrast_ratio((119, 119, 119), (255, 255, 255));
        assert!(c > 4.4 && c < 4.6, "got {}", c);
        assert!(c < 4.5);
        // #000 on #fff 大号文字需要 3:1
        assert_eq!(required_contrast(32.0, false), 3.0);
        assert_eq!(required_contrast(19.0, true), 3.0);
        assert_eq!(required_contrast(16.0, false), 4.5);
    }

    #[test]
    fn parse_hex_variants() {
        assert_eq!(parse_hex("#fff"), Some((255, 255, 255, 1.0)));
        assert_eq!(parse_hex("000000"), Some((0, 0, 0, 1.0)));
        let (r, g, b, a) = parse_hex("#ff008080").unwrap();
        assert_eq!((r, g, b), (255, 0, 128));
        assert!((a - 0.5019).abs() < 0.01);
        assert!(parse_hex("zzz").is_none());
    }

    #[test]
    fn summary_counts_by_rule_and_severity() {
        let issues = vec![
            AuditIssue {
                index: 0,
                rule: "contrast".into(),
                severity: "error".into(),
                title: "对比度不足".into(),
                message: "m".into(),
                suggestion: "s".into(),
                selector: ".a".into(),
                tag: "p".into(),
                text: "x".into(),
                snippet: "<p>x</p>".into(),
                contrast: Some(3.1),
                required_contrast: Some(4.5),
            },
            AuditIssue {
                index: 1,
                rule: "tap-target".into(),
                severity: "warn".into(),
                title: "点击区过小".into(),
                message: "m".into(),
                suggestion: "s".into(),
                selector: "button".into(),
                tag: "button".into(),
                text: "ok".into(),
                snippet: "<button>ok</button>".into(),
                contrast: None,
                required_contrast: None,
            },
        ];
        let s = summarize(&issues);
        assert_eq!(s.total, 2);
        assert_eq!(s.errors, 1);
        assert_eq!(s.warnings, 1);
        assert!(!s.ok);
        assert_eq!(s.by_rule[0], ("contrast".to_string(), 1));
        let prompt = fix_prompt(&issues, "首页");
        assert!(prompt.contains("首页"));
        assert!(prompt.contains("对比度不足"));
        assert!(prompt.contains("<p>x</p>"));
        assert!(prompt.contains("3.10:1"));
        assert!(summarize(&[]).ok);
    }

    #[test]
    fn local_audit_script_contains_all_rules_and_no_network() {
        let missing = script_has_rules();
        assert!(missing.is_empty(), "审查脚本缺少规则: {:?}", missing);
        assert!(AUDIT_SCRIPT.contains("forge-ui-audit-run"));
        assert!(AUDIT_SCRIPT.contains("forge-ui-audit-result"));
        assert!(AUDIT_SCRIPT.contains("forge-ui-audit-highlight"));
        // 本地脚本不应依赖任何外部请求 / CDN
        assert!(!AUDIT_SCRIPT.contains("fetch("));
        assert!(!AUDIT_SCRIPT.contains("XMLHttpRequest"));
        assert!(!AUDIT_SCRIPT.contains("https://"));
        // 阈值常量与 JS 脚本一致
        assert!(AUDIT_SCRIPT.contains("MIN_TARGET_PX = 32"));
        assert!(AUDIT_SCRIPT.contains("FIXED_WIDTH_PX = 480"));
        assert_eq!(MIN_TARGET_PX, 32);
        assert_eq!(FIXED_WIDTH_PX, 480);
    }
}
