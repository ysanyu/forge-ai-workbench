//! Agent observation channel: turn generator validation failures into compact,
//! machine-readable feedback that can be fed back to Claude for one bounded repair.
//!
//! Design goal (borrowed from Sculta): clean runs emit zero extra context; failures
//! carry a stable code, a metric and a concrete fix hint, so the repair prompt stays
//! short and deterministic instead of pasting a long human-readable report.

use serde::{Deserialize, Serialize};

pub const MAX_REPAIR_ROUNDS: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GateIssue {
    /// Stable, machine-readable failure code.
    pub code: String,
    /// Human-readable page/asset name, if any.
    pub target: String,
    /// Actionable fix instruction for the agent.
    pub fix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub gate: String,
    pub ok: bool,
    pub issues: Vec<GateIssue>,
}

impl Observation {
    pub fn pass(gate: &str) -> Self {
        Self { gate: gate.to_string(), ok: true, issues: Vec::new() }
    }

    pub fn fail(gate: &str, issues: Vec<GateIssue>) -> Self {
        Self { gate: gate.to_string(), ok: false, issues }
    }

    /// Compact one-line summary for logs and UI notices. Clean builds are 0-token:
    /// callers should skip emitting anything when `ok` is true.
    pub fn summary(&self) -> String {
        if self.ok {
            return String::new();
        }
        let mut seen = std::collections::BTreeSet::new();
        let codes: Vec<&str> = self
            .issues
            .iter()
            .map(|i| i.code.as_str())
            .filter(|c| seen.insert(*c))
            .collect();
        format!(
            "FAIL | gate={} | issues={} | codes={}",
            self.gate,
            self.issues.len(),
            codes.join(",")
        )
    }

    /// Prompt block to feed back into the agent. Deliberately short and structured.
    pub fn repair_prompt(&self) -> String {
        if self.ok {
            return String::new();
        }
        let mut out = format!(
            "SELF-CHECK FAILED (gate={}). Fix every issue below, then re-write the affected files completely. Do not change unrelated files.\n",
            self.gate
        );
        for issue in &self.issues {
            out.push_str(&format!(
                "- [{}] {}: {}\n",
                issue.code,
                if issue.target.is_empty() { "target" } else { &issue.target },
                issue.fix
            ));
        }
        out
    }
}

/// Classify a prototype verifier issue into a stable code + fix hint.
pub fn prototype_issue(why: &str) -> GateIssue {
    let (code, fix) = if why.contains("没有生成") || why.contains("空文件") {
        (
            "PROTO_MISSING_OR_EMPTY",
            "把完整的单文件 HTML 原型写入 prototype/index.html，不要留空文件。",
        )
    } else if why.contains("<body") {
        (
            "PROTO_NO_BODY",
            "输出完整 HTML 骨架，必须包含 <body> 和真实页面 DOM。",
        )
    } else if why.contains("</html>") || why.contains("结尾不完整") {
        (
            "PROTO_TRUNCATED",
            "重新写完整原型并确保以 </html> 收尾，不要截断输出。",
        )
    } else if why.contains("占位符") {
        (
            "PROTO_PLACEHOLDER",
            "把所有模板占位符替换成真实的页面内容和交互，不要留下任何 __...__ 标记。",
        )
    } else if why.contains("空壳") || why.contains("可见正文") {
        (
            "PROTO_EMPTY_SHELL",
            "把页面模板补成真实内容：按页面清单写出可见文案、控件和布局，不要只留骨架。",
        )
    } else {
        ("PROTO_UNKNOWN", "按需求重写完整的单文件 HTML 原型，结构完整、内容真实。")
    };
    GateIssue { code: code.to_string(), target: "prototype/index.html".to_string(), fix: fix.to_string() }
}

/// Classify a ui_design human-readable problem into a stable code + fix hint.
pub fn design_issue(target: &str, why: &str) -> GateIssue {
    let (code, fix) = if why.contains("不存在") || why.contains("读不出来") || why.contains("过少") {
        (
            "DESIGN_MISSING_OR_EMPTY",
            "写完整的 HTML 设计稿（含 <html>、<head>、<style>、<body>），正文和样式都要真实内容，不要空文件。",
        )
    } else if why.contains("收尾") {
        (
            "DESIGN_UNCLOSED",
            "确保设计稿以完整的 </html> 收尾，不要截断。",
        )
    } else if why.contains("内联样式") {
        (
            "DESIGN_NO_STYLE",
            "在设计稿的 <head> 里写内联 <style>，不要只靠外部 CSS。",
        )
    } else if why.contains("原型嵌") || why.contains("没有重绘") {
        (
            "DESIGN_EMBEDDED_PROTOTYPE",
            "不要用 <iframe> 或引用 prototype/index.html；按项目 UI 库规范从零重绘页面，直接输出 DOM 与样式。",
        )
    } else if why.contains("设计令牌") {
        (
            "DESIGN_NO_TOKENS",
            "在 :root 里定义成体系的 CSS 变量（颜色 / 间距 / 圆角 / 字号），并在组件中引用它们。",
        )
    } else if why.contains("界面 / HUD") || why.contains("HUD 资产") {
        (
            "DESIGN_UI_ASSET_UNUSED",
            "工具栏 / HUD / 开始结算界面必须真实引用已确认的界面 / HUD 类资产文件（<img> 或 CSS 背景取用部件），不能只列在清单或注释里。",
        )
    } else if why.contains("未确认") || why.contains("待重生成") {
        (
            "DESIGN_ASSET_UNCONFIRMED",
            "只引用已确认且未失效的资产；未确认 / 待重生成的资产先在「资产」页确认或重新生成，或从设计稿里去掉。",
        )
    } else {
        ("DESIGN_UNKNOWN", "按项目 UI 规范重写该页设计稿，确保结构完整、可离线预览。")
    };
    GateIssue { code: code.to_string(), target: target.to_string(), fix: fix.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_observation_has_no_prompt_cost() {
        let obs = Observation::pass("ui-design");
        assert!(obs.ok);
        assert_eq!(obs.summary(), "");
        assert_eq!(obs.repair_prompt(), "");
    }

    #[test]
    fn failure_summary_deduplicates_codes() {
        let obs = Observation::fail("ui-design", vec![
            design_issue("首页", "文件不存在"),
            design_issue("详情", "文件不存在或内容过少"),
        ]);
        assert_eq!(
            obs.summary(),
            "FAIL | gate=ui-design | issues=2 | codes=DESIGN_MISSING_OR_EMPTY"
        );
    }

    #[test]
    fn repair_prompt_is_actionable() {
        let obs = Observation::fail("ui-design", vec![design_issue("首页", "直接把原型嵌进来了，没有重绘")]);
        let p = obs.repair_prompt();
        assert!(p.contains("SELF-CHECK FAILED"));
        assert!(p.contains("[DESIGN_EMBEDDED_PROTOTYPE] 首页"));
        assert!(p.contains("不要用 <iframe>"));
    }

    #[test]
    fn prototype_issues_map_to_stable_codes() {
        let cases = [
            ("没有生成 prototype/index.html 文件", "PROTO_MISSING_OR_EMPTY"),
            ("prototype/index.html 是空文件", "PROTO_MISSING_OR_EMPTY"),
            ("成品缺少 <body>，不像是完整的页面", "PROTO_NO_BODY"),
            ("成品结尾不完整（没有 </html>），可能写到一半被截断", "PROTO_TRUNCATED"),
            ("成品里还留着占位符 __ROUTES__，这些位置本该是真实的页面内容", "PROTO_PLACEHOLDER"),
            ("成品可见正文只有 5 个字符，基本是空壳（页面模板没写进去）", "PROTO_EMPTY_SHELL"),
            ("其它问题", "PROTO_UNKNOWN"),
        ];
        for (why, code) in cases {
            assert_eq!(prototype_issue(why).code, code, "why={why}");
        }
    }

    #[test]
    fn all_design_problem_strings_map_to_stable_codes() {
        let cases = [
            ("文件不存在", "DESIGN_MISSING_OR_EMPTY"),
            ("文件读不出来", "DESIGN_MISSING_OR_EMPTY"),
            ("文件不存在或内容过少", "DESIGN_MISSING_OR_EMPTY"),
            ("HTML 没有正常收尾", "DESIGN_UNCLOSED"),
            ("缺少内联样式", "DESIGN_NO_STYLE"),
            ("直接把原型嵌进来了，没有重绘", "DESIGN_EMBEDDED_PROTOTYPE"),
            ("没有成体系的设计令牌（CSS 变量）", "DESIGN_NO_TOKENS"),
            ("未知问题", "DESIGN_UNKNOWN"),
        ];
        for (why, code) in cases {
            assert_eq!(design_issue("页", why).code, code, "why={why}");
        }
    }
}
