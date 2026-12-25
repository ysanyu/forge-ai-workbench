//! 原型架构规划：把用户的一句话需求，交给 Claude 拆成「页面 + 页面里的主要区块」。
//!
//! 这个模块只负责「想出结构」，不碰磁盘——真正落盘发生在 `generator`：
//! 它拿着 `ArchPlan` 调 `canvas::default_canvas_for_plan` 生成可编辑的原型画布。
//!
//! 三条路径，任何一条都能出结果（生成项目这件事不能因为模型不可用而失败）：
//! 1. `claude`    —— 一句话需求 → Claude 返回 JSON 架构（首选）
//! 2. `fallback`  —— 调不到 / 返回的不是 JSON 时，按描述里的顿号逗号拆页面名
//! 3. `default`   —— 连描述都没有（老调用 / 导入项目）：首页、列表页、详情页

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const SOURCE_CLAUDE: &str = "claude";
pub const SOURCE_FALLBACK: &str = "fallback";
pub const SOURCE_DEFAULT: &str = "default";

/// 一页原型最多画这么多个区块卡片（再多画布就挤不下了）
pub const MAX_BLOCKS: usize = 8;
/// 一个原型最多这么多页
pub const MAX_PAGES: usize = 8;

/// 页面里的一个关键交互：用户做什么、跳到哪、带什么参数、触发什么效果。
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanInteraction {
    /// 触发动作与控件文案，例如「点击『去拼团』」
    #[serde(default)]
    pub trigger: String,
    /// 跳转目标页名；页内交互留空
    #[serde(default)]
    pub target: String,
    /// 携带参数，例如「团购 id / groupBuyId」
    #[serde(default)]
    pub params: String,
    /// 触发后的行为、接口调用或状态变化
    #[serde(default)]
    pub effect: String,
}

/// 导航页（tab 常驻） / 详情页（从别的页面点击进入，不放进 tab）
pub const ROLE_TAB: &str = "tab";
pub const ROLE_DETAIL: &str = "detail";

/// 规划出来的一页
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanPage {
    /// 页面名（中文，≤6 字为宜）
    pub name: String,
    /// 英文路由，Claude 会给；仅存档用，不影响画布
    #[serde(default)]
    pub route: String,
    /// 这页解决什么问题
    #[serde(default)]
    pub purpose: String,
    /// 页面里从上到下的主要区块
    #[serde(default)]
    pub blocks: Vec<String>,
    /// tab = 常驻导航主页面；detail = 详情 / 确认 / 编辑等由点击进入的页面
    #[serde(default)]
    pub role: String,
    /// 关键交互（跳转目标、参数、状态 / 接口效果）
    #[serde(default)]
    pub interactions: Vec<PlanInteraction>,
    /// 页面逻辑说明（状态出现条件、校验、接口时机等）
    #[serde(default)]
    pub notes: Vec<String>,
}

/// 名称启发式：详情 / 确认 / 结果等流程页面不应该出现在主导航里。
fn infer_role(name: &str) -> &'static str {
    let n = name.trim();
    const DETAIL_WORDS: [&str; 12] = [
        "详情", "确认", "结算", "编辑", "新增", "创建", "结果", "成功", "失败", "预览", "支付", "提交",
    ];
    if DETAIL_WORDS.iter().any(|w| n.contains(w)) {
        ROLE_DETAIL
    } else {
        ROLE_TAB
    }
}

fn role_from_text(raw: &str) -> Option<&'static str> {
    let t = raw.trim().to_lowercase();
    if t == ROLE_DETAIL
        || t.contains("detail")
        || t.contains("secondary")
        || t.contains("flow")
        || t.contains("sub")
        || t.contains("详情")
        || t.contains("子页")
        || t.contains("流程")
    {
        return Some(ROLE_DETAIL);
    }
    if t == ROLE_TAB
        || t.contains("tab")
        || t.contains("primary")
        || t.contains("nav")
        || t.contains("主导航")
        || t.contains("主页面")
    {
        return Some(ROLE_TAB);
    }
    None
}

fn normalize_role(raw: &str, name: &str) -> String {
    role_from_text(raw)
        .unwrap_or_else(|| infer_role(name))
        .to_string()
}

impl PlanPage {
    /// 是否是详情 / 流程页（不进入 tab 导航）。
    pub fn is_detail(&self) -> bool {
        let r = self.role.trim().to_lowercase();
        if r == ROLE_DETAIL
            || matches!(r.as_str(), "secondary" | "flow" | "sub" | "modal")
            || r.contains("详情")
        {
            return true;
        }
        if r == ROLE_TAB
            || matches!(r.as_str(), "primary" | "nav" | "navigation")
            || r.contains("主导航")
        {
            return false;
        }
        infer_role(&self.name) == ROLE_DETAIL
    }

    /// 是否应该出现在顶部 / 底部导航栏里。
    pub fn shows_in_nav(&self) -> bool {
        !self.is_detail()
    }
}

/// 一套原型的页面架构
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArchPlan {
    /// 一句话概括信息架构
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub pages: Vec<PlanPage>,
    /// 小游戏多平台同时编译策略（多选平台时 Claude 在规划阶段先想好的方案；单平台 / 非小游戏可为空）
    #[serde(default)]
    pub platform_strategy: String,
    /// claude | fallback | default
    #[serde(default)]
    pub source: String,
    /// 降级原因（给 UI 提示用，正常规划时为空）
    #[serde(default)]
    pub note: String,
}

fn clip(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        let mut out: String = t.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// 没有描述时的老三页
pub fn default_page_names() -> Vec<String> {
    vec!["首页".into(), "列表页".into(), "详情页".into()]
}

/// 由页面名直接构造（老调用 / 导入项目 / 用户手填）
pub fn from_pages(pages: &[String]) -> ArchPlan {
    let list: Vec<String> = if pages.is_empty() {
        default_page_names()
    } else {
        pages.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
    };
    ArchPlan {
        summary: String::new(),
        pages: list
            .iter()
            .map(|n| PlanPage {
                name: n.clone(),
                role: infer_role(n).to_string(),
                ..Default::default()
            })
            .collect(),
        source: SOURCE_DEFAULT.into(),
        note: String::new(),
        ..Default::default()
    }
}

// ---------------- 一句话里的硬性约束 ----------------

/// 把约束判断用的文本归一化：小写、去掉空白，避免「无 tab」「无Tab」漏判。
fn brief_key(brief: &str) -> String {
    brief
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// 用户明确说要「单页」/「只有一个页面」。
pub fn wants_single_page(brief: &str) -> bool {
    let t = brief_key(brief);
    [
        "单页",
        "单个页面",
        "只有一个页面",
        "只有一个页",
        "只有一页",
        "仅有一页",
        "仅一个页面",
        "一页搞定",
        "singlepage",
    ]
    .iter()
    .any(|k| t.contains(k))
}

/// 用户明确说不要 tab / 底部导航。
pub fn wants_no_tab(brief: &str) -> bool {
    let t = brief_key(brief);
    [
        "无tab",
        "不带tab",
        "不要tab",
        "没有tab",
        "去掉tab",
        "不需要tab",
        "无需tab",
        "不用tab",
        "无底部导航",
        "不要底部导航",
        "无底部栏",
        "不要底部栏",
        "无底栏",
        "不要底栏",
        "notab",
        "withouttab",
        "no tab",
    ]
    .iter()
    .any(|k| t.contains(k))
}

/// 全角标点归一化，方便按 `:` / `,` 找清单。
fn normalize_brief_punct(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '：' => ':',
            '，' => ',',
            '；' => ';',
            '（' => '(',
            '）' => ')',
            _ => c,
        })
        .collect()
}

/// 去掉清单前后的数量词（「三个」「3 个」「tab」等），避免被当成页面名。
fn strip_count_words(mut s: &str) -> &str {
    s = s.trim();
    loop {
        let prev = s;
        for suf in ["个", "张", "页", "tab", "Tab", "TAB"] {
            if let Some(t) = s.strip_suffix(suf) {
                s = t.trim_end();
            }
        }
        for word in [
            "两个", "三个", "四个", "五个", "六个", "七个", "八个", "九个", "十个",
            "二", "两", "三", "四", "五", "六", "七", "八", "九", "十",
        ] {
            if let Some(t) = s.strip_suffix(word) {
                s = t.trim_end();
            }
        }
        s = s.trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace());
        if s == prev {
            break;
        }
    }
    s
}

/// 判断清单片段是「约束」而不是页面名。
fn is_constraint_fragment(name: &str) -> bool {
    let t = name.to_lowercase();
    if t.contains("tab") {
        return true;
    }
    if t.starts_with("单页") {
        return true;
    }
    const NEG: [&str; 8] = ["不要", "无需", "不用", "不需要", "去掉", "没有", "不带", "无"];
    NEG.iter().any(|p| t.starts_with(p))
}

/// 按顿号 / 斜杠 / 逗号 / 「和」等拆清单，并过滤掉约束词与产品名。
fn parse_page_list(s: &str) -> Vec<String> {
    const PRODUCT_SUFFIX: [&str; 9] = [
        "后台", "系统", "平台", "应用", "小程序", "网站", "门户", "商城", "APP",
    ];
    let mut out: Vec<String> = Vec::new();
    for part in s.split(|c: char| {
        matches!(
            c,
            '、' | '/' | '|' | ';' | ',' | '和' | '与' | '+' | '\n' | '\t' | ' ' | '　'
        )
    }) {
        let mut name = part
            .trim()
            .trim_matches(|c: char| {
                matches!(c, '。' | '"' | '\'' | '“' | '”' | '「' | '」' | ':')
            });
        for pre in ["包括", "包含", "要有", "需要", "分别是", "有", "是"] {
            if let Some(rest) = name.strip_prefix(pre) {
                name = rest.trim();
            }
        }
        for suf in ["等等", "等", "页面", "页签", "功能"] {
            if let Some(rest) = name.strip_suffix(suf) {
                name = rest.trim();
            }
        }
        let n = name.chars().count();
        if n < 2 || n > 10 || is_constraint_fragment(name) {
            continue;
        }
        if PRODUCT_SUFFIX.iter().any(|s| name.to_uppercase().ends_with(s)) {
            continue;
        }
        if !out.iter().any(|x| x == name) {
            out.push(name.to_string());
        }
        if out.len() >= MAX_PAGES {
            break;
        }
    }
    out
}

/// 从一句话里抽取用户明确列出的页面 / tab 清单。
///
/// 支持「三个tab：首页、订单、我的」「首页/地图/我的三个页面」
/// 「页面有：首页、订单、我的」等写法；没明确列清单时返回空。
pub fn explicit_page_names(brief: &str) -> Vec<String> {
    let text = normalize_brief_punct(brief);
    let lower = text.to_lowercase();
    let markers = ["tab", "页面", "页签", "导航"];
    let Some((start, end)) = markers
        .iter()
        .filter_map(|m| lower.find(m).map(|i| (i, i + m.len())))
        .min_by_key(|(i, _)| *i)
    else {
        return Vec::new();
    };

    // 清单通常在标记之后：`三个tab:首页、订单、我的`
    let after = &text[end..];
    let body = match after.find(':') {
        Some(i) => &after[i + 1..],
        None => after,
    };
    let names = parse_page_list(body);
    if names.len() >= 2 {
        return names;
    }

    // 也支持清单在前：`首页/地图/我的三个页面`
    let before = strip_count_words(&text[..start]);
    let tail = before
        .rsplit(|c: char| c == ',' || c == '。' || c == ';')
        .next()
        .unwrap_or(before);
    let names = parse_page_list(tail);
    if names.len() >= 2 {
        names
    } else {
        Vec::new()
    }
}

/// 把规划出的页面与用户明确列出的清单对齐：
/// 名称能被包含的页面复用其区块（如「首页」←「积分首页」），多出来的页面丢弃，
/// 没匹配上的清单项按通用线框新建。
fn reconcile_plan_pages(names: &[String], existing: &[PlanPage]) -> Vec<PlanPage> {
    let mut used = vec![false; existing.len()];
    let mut out = Vec::new();
    for name in names {
        let exact = existing
            .iter()
            .enumerate()
            .position(|(i, p)| !used[i] && p.name == *name);
        let fuzzy = exact.or_else(|| {
            existing.iter().enumerate().position(|(i, p)| {
                !used[i] && (p.name.contains(name.as_str()) || name.contains(p.name.as_str()))
            })
        });
        let matched = fuzzy.or_else(|| {
            let syns: &[&str] = match name.as_str() {
                "我的" => &["个人中心", "我的"],
                "首页" => &["主页", "首页"],
                "订单" => &["订单列表", "我的订单", "订单"],
                _ => &[],
            };
            existing.iter().enumerate().position(|(i, p)| {
                !used[i] && syns.iter().any(|s| p.name.contains(s))
            })
        });
        match matched {
            Some(i) => {
                used[i] = true;
                let mut page = existing[i].clone();
                // 页面名以用户原话为准，区块/职责沿用匹配到的规划页
                page.name = name.clone();
                out.push(page);
            }
            None => out.push(PlanPage {
                name: name.clone(),
                role: infer_role(name).to_string(),
                ..Default::default()
            }),
        }
    }
    out
}

/// 把「单页 / 显式页面清单」这类硬约束落实到规划结果上。
/// 无 tab 约束不影响页面数，由画布生成时决定要不要画底部导航。
pub fn apply_brief_constraints(brief: &str, plan: &mut ArchPlan) {
    if wants_single_page(brief) {
        if plan.pages.len() > 1 {
            plan.pages.truncate(1);
        }
        if plan.summary.is_empty() {
            plan.summary = clip(brief, 60);
        }
        return;
    }
    let names = explicit_page_names(brief);
    if names.len() >= 2 {
        plan.pages = reconcile_plan_pages(&names, &plan.pages);
        if plan.summary.is_empty() {
            plan.summary = clip(brief, 60);
        }
    }
}

// ---------------- 提示词 ----------------

fn layout_hint(kind: &str, orientation: &str) -> String {
    match kind {
        "mobile" => "移动端 H5（手机竖屏，3~5 个页面）".to_string(),
        "miniprogram" => "微信小程序（手机竖屏，3~5 个页面）".to_string(),
        "uniapp" => "uni-app（手机竖屏，3~5 个页面）".to_string(),
        "minigame" => format!(
            "小游戏（{}（{}×{}），通常 1~3 个界面：开始/核心玩法/结算，不套通用 App 底栏）",
            crate::generator::orientation_label(orientation),
            crate::generator::orientation_size(orientation).0,
            crate::generator::orientation_size(orientation).1
        ),
        _ => "桌面 Web（1280 宽，4~6 个页面）".to_string(),
    }
}

fn prompt_oriented(name: &str, kind: &str, ui: &str, brief: &str, orientation: &str) -> String {
    prompt_oriented_full(name, kind, "", ui, brief, orientation, &[], &[])
}

/// 带发布平台、引擎与上传文档的规划提示词：小游戏多选平台时要求先想好并输出多端编译策略；
/// 上传了原型骨架文档时要求先从文档提炼出详细的玩法 / 数值 / 页面结构，不要只复述原文。
fn prompt_oriented_full(
    name: &str,
    kind: &str,
    frontend: &str,
    ui: &str,
    brief: &str,
    orientation: &str,
    platforms: &[String],
    brief_docs: &[crate::brief_docs::BriefDocInput],
) -> String {
    let gate = crate::generator::kind_gate_rule(kind);
    let platform_block = if kind == "minigame" {
        crate::game_platform::plan_prompt_block(frontend, platforms)
    } else {
        String::new()
    };
    let docs_block = crate::brief_docs::plan_prompt_block(kind, brief_docs);
    let platform_field = if kind == "minigame" {
        r#""platformStrategy":"多端同时编译策略（多平台必填：架构模式 / 共享核心与适配层 / 各平台构建命令与产物目录）","#
    } else {
        ""
    };
    format!(
        r#"你是资深产品设计师，正在为一款新产品出「原型页面架构」。

项目名：{name}
产品形态：{layout}
UI 基调：{ui}
一句话需求：{brief}{gate}{platform_block}{docs_block}

请据此设计原型的信息架构。只输出一个 JSON 对象，不要任何解释文字，不要 Markdown 代码块：

{{"summary":"一句话概括这套原型的结构",{platform_field}"pages":[{{
  "name":"页面名（4~6 个汉字）",
  "route":"英文小写路由，如 product-list",
  "purpose":"这页解决什么问题（20 字内）",
  "role":"tab 或 detail",
  "blocks":["页面里的主要区域1","区域2","区域3"],
  "interactions":[{{"trigger":"点击「去拼团」","target":"拼团详情","params":"团购 id","effect":"跳转到拼团详情并加载对应团购数据"}}],
  "notes":["这条页面逻辑的条件 / 时机 / 状态说明，例如：上传进度只在点击「选择」选完文件并调用上传接口后才出现"]
}}]}}

规则：
1. 第一页必须是「首页」（概览 / 总入口），其余按用户真实使用顺序排列。
2. **区分导航页与详情页（硬性）**：只有用户会长期停留在顶部 / 底部导航里的主页面才设 `role":"tab"`；详情、确认、下单、编辑、结果、预览等「从某个页面点击进入」的页面必须设 `role":"detail"`，它们不能放进 tab / 导航栏，只能由其他页面的按钮点击跳转进入。不要为了凑导航把详情页也写成 tab。
3. blocks 是这一页从上到下的主要区域（例如「筛选栏」「数据表格」「分页」），每页 3~5 个，不写颜色。
4. **interactions 写清交互逻辑（硬性）**：列出这一页最重要的 1~4 个交互。`trigger` 要写具体控件（如「点击『去拼团』」）；会切页时 `target` 必须是页面清单里真实存在的页面名，`params` 写清携带的参数（如「团购 id / groupBuyId」，没有就留空），`effect` 写清点击后的行为 / 接口 / 状态变化；页内交互 `target` 留空。示例：「点击『去拼团』」→ 跳转「拼团详情」，携带「团购 id」。
5. **notes 写清状态与条件逻辑（硬性）**：例如「上传进度」区域只在点击「上传新图片」选择文件并调用上传接口后才出现（初始态不显示），以及校验、成功 / 失败态、数据加载时机等无法只靠静态布局表达的逻辑。每页 0~3 条。
6. 页面名要具体到业务对象，禁止「页面1」「模块A」这类占位名。
7. 如果一句话明确说「单页」或「只有一个页面」，就只输出 1 页；说「无 tab / 不要底部导航」时也不要为了凑 tab 而多加页面，页面清单按用户真实需要的功能来。
8. 如果一句话明确列了 tab 或页面清单（例如「三个tab：首页、订单、我的」），必须**严格只输出这些页面**，数量和名字完全一致；不得补充「商品详情」「兑换确认」「个人中心」等用户没列出的页面。
9. 只输出 JSON。"#,
        name = name,
        layout = layout_hint(kind, orientation),
        ui = ui,
        brief = brief,
        gate = gate,
        platform_block = platform_block,
        docs_block = docs_block,
        platform_field = platform_field
    )
}

// ---------------- 解析 ----------------

/// 从模型输出里抠出 JSON 片段：容忍 ```json 围栏、前后多余的说明文字。
pub(crate) fn json_slice(raw: &str) -> Option<&str> {
    let text = raw.trim();
    let text = match text.find("```") {
        Some(i) => {
            let after = &text[i + 3..];
            // 跳过 ```json 这类语言标记
            let after = after.trim_start_matches(|c: char| c.is_ascii_alphanumeric());
            match after.find("```") {
                Some(j) => &after[..j],
                None => after,
            }
        }
        None => text,
    };
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end <= start {
        return None;
    }
    Some(&text[start..=end])
}

fn pick_str(obj: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = obj.get(*k).and_then(|v| v.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

fn pick_list(obj: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> Vec<String> {
    for k in keys {
        let Some(arr) = obj.get(*k).and_then(|v| v.as_array()) else {
            continue;
        };
        let mut out: Vec<String> = Vec::new();
        for item in arr {
            match item {
                serde_json::Value::String(s) => {
                    let t = s.trim();
                    if !t.is_empty() {
                        out.push(t.to_string());
                    }
                }
                serde_json::Value::Object(o) => {
                    if let Some(t) = pick_str(o, &["name", "title", "label", "text"]) {
                        out.push(t);
                    }
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

fn pick_interactions(obj: &serde_json::Map<String, serde_json::Value>) -> Vec<PlanInteraction> {
    for key in ["interactions", "actions", "events", "links", "jumps", "flows"] {
        let Some(arr) = obj.get(key).and_then(|v| v.as_array()) else {
            continue;
        };
        let mut out: Vec<PlanInteraction> = Vec::new();
        for item in arr {
            match item {
                serde_json::Value::String(s) => {
                    let t = s.trim();
                    if !t.is_empty() {
                        out.push(PlanInteraction {
                            effect: t.to_string(),
                            ..Default::default()
                        });
                    }
                }
                serde_json::Value::Object(o) => {
                    let trigger = pick_str(o, &["trigger", "action", "element", "control", "event", "name", "label"])
                        .unwrap_or_default();
                    let target = pick_str(o, &["target", "to", "page", "targetPage", "next"]).unwrap_or_default();
                    let params = pick_str(o, &["params", "param", "payload", "query", "carry", "with", "id"])
                        .unwrap_or_default();
                    let effect = pick_str(o, &["effect", "behavior", "logic", "result", "note", "description", "desc", "rule"])
                        .unwrap_or_default();
                    if trigger.is_empty() && target.is_empty() && effect.is_empty() {
                        continue;
                    }
                    out.push(PlanInteraction {
                        trigger,
                        target,
                        params,
                        effect,
                    });
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

fn pick_notes(obj: &serde_json::Map<String, serde_json::Value>) -> Vec<String> {
    for key in ["notes", "logic", "rules", "requirements", "states"] {
        let Some(arr) = obj.get(key).and_then(|v| v.as_array()) else {
            continue;
        };
        let mut out = Vec::new();
        for item in arr {
            match item {
                serde_json::Value::String(s) => {
                    let t = s.trim();
                    if !t.is_empty() {
                        out.push(t.to_string());
                    }
                }
                serde_json::Value::Object(o) => {
                    if let Some(t) = pick_str(o, &["text", "note", "logic", "description", "desc", "value"]) {
                        out.push(t);
                    }
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

fn pick_role(obj: &serde_json::Map<String, serde_json::Value>) -> String {
    if let Some(r) = pick_str(obj, &["role", "pageRole", "pageType", "type", "navRole"]) {
        if let Some(role) = role_from_text(&r) {
            return role.to_string();
        }
    }
    if let Some(b) = obj.get("nav").or_else(|| obj.get("inNav")).and_then(|v| v.as_bool()) {
        return if b { ROLE_TAB } else { ROLE_DETAIL }.to_string();
    }
    if let Some(b) = obj.get("isDetail").or_else(|| obj.get("detail")).and_then(|v| v.as_bool()) {
        return if b { ROLE_DETAIL } else { ROLE_TAB }.to_string();
    }
    String::new()
}

/// 统一修剪：去空页、去重、截断长度与数量。字段别名很多，模型每次给的键名不一定一样。
fn normalize(plan: &mut ArchPlan) {
    let mut seen: Vec<String> = Vec::new();
    plan.pages.retain_mut(|p| {
        let name: String = p.name.trim().chars().take(10).collect();
        if name.is_empty() {
            return false;
        }
        if seen.iter().any(|s| s == &name) {
            return false;
        }
        seen.push(name.clone());
        p.name = name;
        p.route = p.route.trim().to_string();
        p.purpose = clip(&p.purpose, 30);
        p.role = normalize_role(&p.role, &p.name);

        let mut blocks: Vec<String> = Vec::new();
        for b in p.blocks.iter() {
            let b = clip(b, 12);
            if b.is_empty() || blocks.iter().any(|x| x == &b) {
                continue;
            }
            blocks.push(b);
            if blocks.len() >= MAX_BLOCKS {
                break;
            }
        }
        p.blocks = blocks;

        let mut interactions: Vec<PlanInteraction> = Vec::new();
        for it in p.interactions.iter() {
            let entry = PlanInteraction {
                trigger: clip(&it.trigger, 80),
                target: clip(&it.target, 30),
                params: clip(&it.params, 80),
                effect: clip(&it.effect, 160),
            };
            if entry.trigger.is_empty() && entry.target.is_empty() && entry.effect.is_empty() {
                continue;
            }
            if interactions.iter().any(|old| {
                old.trigger == entry.trigger
                    && old.target == entry.target
                    && old.params == entry.params
                    && old.effect == entry.effect
            }) {
                continue;
            }
            interactions.push(entry);
            if interactions.len() >= 8 {
                break;
            }
        }
        p.interactions = interactions;

        let mut notes: Vec<String> = Vec::new();
        for n in p.notes.iter() {
            let n = clip(n, 200);
            if n.is_empty() || notes.iter().any(|x| x == &n) {
                continue;
            }
            notes.push(n);
            if notes.len() >= 6 {
                break;
            }
        }
        p.notes = notes;
        true
    });
    plan.pages.truncate(MAX_PAGES);
    plan.summary = clip(&plan.summary, 60);
    plan.platform_strategy = clip(&plan.platform_strategy, 500);
}

/// 解析模型输出。解析不出可用结构就返回 None（由调用方走降级）。
pub fn parse_plan(raw: &str) -> Option<ArchPlan> {
    let slice = json_slice(raw)?;
    let v: serde_json::Value = serde_json::from_str(slice).ok()?;
    let arr = v.get("pages").and_then(|p| p.as_array())?;

    let mut pages: Vec<PlanPage> = Vec::new();
    for item in arr {
        match item {
            serde_json::Value::String(s) => pages.push(PlanPage {
                name: s.clone(),
                role: infer_role(s).to_string(),
                ..Default::default()
            }),
            serde_json::Value::Object(o) => {
                let Some(name) = pick_str(o, &["name", "title", "page", "label"]) else {
                    continue;
                };
                pages.push(PlanPage {
                    name,
                    route: pick_str(o, &["route", "path", "url"]).unwrap_or_default(),
                    purpose: pick_str(o, &["purpose", "desc", "description", "summary"])
                        .unwrap_or_default(),
                    blocks: pick_list(
                        o,
                        &["blocks", "sections", "areas", "features", "modules", "parts"],
                    ),
                    role: pick_role(o),
                    interactions: pick_interactions(o),
                    notes: pick_notes(o),
                });
            }
            _ => continue,
        }
    }

    let summary = v
        .get("summary")
        .or_else(|| v.get("overview"))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    let platform_strategy = v
        .get("platformStrategy")
        .or_else(|| v.get("platform_strategy"))
        .or_else(|| v.get("multiPlatformStrategy"))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();

    let mut plan = ArchPlan {
        summary,
        pages,
        platform_strategy,
        ..Default::default()
    };
    normalize(&mut plan);
    if plan.pages.is_empty() {
        None
    } else {
        Some(plan)
    }
}

// ---------------- 降级：按描述拆页面名 ----------------

fn is_home(name: &str) -> bool {
    name.contains("首页") || name.contains("主页") || name.contains("概览") || name.contains("工作台")
}

fn split_candidates(brief: &str) -> Vec<String> {
    const SEP: [char; 11] = ['，', ',', '、', '；', ';', '。', '.', '/', '|', '\n', '＋'];
    const PREFIX: [&str; 12] = [
        "包含", "包括", "要有", "需要有", "需要", "实现", "支持", "以及", "还有", "一个", "这个",
        "功能有",
    ];
    let mut out: Vec<String> = Vec::new();
    for part in brief.split(|c: char| SEP.contains(&c) || c == '和' || c == '与' || c == '+') {
        let mut s = part.trim();
        for pre in PREFIX {
            if let Some(rest) = s.strip_prefix(pre) {
                s = rest.trim();
            }
        }
        for suf in ["等等", "等", "页面"] {
            if let Some(rest) = s.strip_suffix(suf) {
                s = rest.trim();
            }
        }
        let n = s.chars().count();
        if n < 2 || n > 10 {
            continue;
        }
        // 「一个给运营用的后台」这类描述不是页面
        if s.contains('的') && n > 6 {
            continue;
        }
        let name: String = s.chars().take(10).collect();
        if !out.contains(&name) {
            out.push(name);
        }
        if out.len() >= MAX_PAGES - 1 {
            break;
        }
    }
    out
}

/// 没有 Claude（或它没给出可用 JSON）时的兜底：从描述里抠业务名词当页面。
pub fn heuristic_plan(brief: &str, note: &str) -> ArchPlan {
    let mut names = split_candidates(brief);
    // 「电商后台」「预约系统」说的是产品本身，不是页面；只有在还有别的候选时才丢掉
    const PRODUCT_SUFFIX: [&str; 9] = [
        "后台", "系统", "平台", "应用", "小程序", "网站", "门户", "商城", "APP",
    ];
    if names.len() > 1 {
        names.retain(|n| !PRODUCT_SUFFIX.iter().any(|s| n.to_uppercase().ends_with(s)));
    }
    if names.is_empty() {
        let mut plan = from_pages(&[]);
        plan.summary = clip(brief, 60);
        plan.source = SOURCE_DEFAULT.into();
        plan.note = note.to_string();
        return plan;
    }
    if !names.iter().any(|n| is_home(n)) {
        names.insert(0, "首页".to_string());
    }
    names.truncate(MAX_PAGES);
    ArchPlan {
        summary: clip(brief, 60),
        pages: names
            .iter()
            .map(|n| PlanPage {
                name: n.clone(),
                role: infer_role(n).to_string(),
                purpose: if is_home(n) { "总览与入口".into() } else { String::new() },
                ..Default::default()
            })
            .collect(),
        source: SOURCE_FALLBACK.into(),
        note: note.to_string(),
        ..Default::default()
    }
}

// ---------------- 调 Claude ----------------

/// 跑一次 `claude -p` 拿纯文本回答。带超时——规划是生成项目的前置步骤，
/// 卡住比失败更糟：失败还能降级，卡住只能让用户干等。
/// `cwd` 是工作目录：模型能不能读到项目文件取决于它。
pub(crate) fn run_claude(bin: &str, prompt: &str, cwd: &Path, timeout: Duration) -> Result<String, String> {
    let _ = std::fs::create_dir_all(cwd);

    let mut child = Command::new(bin)
        .arg("-p")
        .arg(prompt)
        .arg("--output-format")
        .arg("text")
        .current_dir(cwd)
        // 与对话一致：stdin 置空，否则 -p 模式可能等 EOF 挂住
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动 claude 失败: {}", e))?;

    // stdout / stderr 都要有人读：写满管道缓冲区会互相等死
    let mut out_pipe = child.stdout.take().ok_or_else(|| "无法读取 claude 输出".to_string())?;
    let out_handle = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out_pipe.read_to_string(&mut s);
        s
    });
    let err_handle = child.stderr.take().map(|mut p| {
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = p.read_to_string(&mut s);
            s
        })
    });

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_handle.join().unwrap_or_default();
                let stderr = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
                if !status.success() {
                    return Err(format!(
                        "claude 规划失败（退出码 {:?}）{}",
                        status.code(),
                        if stderr.trim().is_empty() {
                            String::new()
                        } else {
                            format!(": {}", clip(&stderr, 160))
                        }
                    ));
                }
                return Ok(stdout);
            }
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    return Err(format!("claude 规划超时（{} 秒）", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => return Err(format!("等待 claude 失败: {}", e)),
        }
    }
}

/// 规划入口：永远返回一套可用的架构，绝不返回 Err。
///
/// 拿到结果后再按一句话里的硬约束收口（例如「单页」只保留一页），
/// 避免模型忽略描述、按模板给出多页结构。
pub fn plan(
    claude_bin: Option<&str>,
    name: &str,
    kind: &str,
    ui: &str,
    brief: &str,
    timeout: Duration,
) -> ArchPlan {
    plan_oriented(claude_bin, name, kind, ui, brief, "", timeout)
}

/// 与 [`plan`] 相同，但把用户选定的小游戏横/竖屏方向带进规划提示词。
pub fn plan_oriented(
    claude_bin: Option<&str>,
    name: &str,
    kind: &str,
    ui: &str,
    brief: &str,
    orientation: &str,
    timeout: Duration,
) -> ArchPlan {
    plan_oriented_full(
        claude_bin, name, kind, "", ui, brief, orientation, &[], &[], timeout,
    )
}

/// 带游戏引擎、发布平台与上传文档的规划：小游戏多选平台时，创建项目这步就先想好
/// 「同一份代码同时编译多端」的方案并写入 `platformStrategy`（Claude 没给就按引擎兜底）；
/// 上传了原型骨架文档时从文档提炼出详细的页面 / 玩法 / 数值结构。
pub fn plan_oriented_full(
    claude_bin: Option<&str>,
    name: &str,
    kind: &str,
    frontend: &str,
    ui: &str,
    brief: &str,
    orientation: &str,
    platforms: &[String],
    brief_docs: &[crate::brief_docs::BriefDocInput],
    timeout: Duration,
) -> ArchPlan {
    let is_game = crate::generator::normalize_kind(kind) == crate::generator::KIND_MINIGAME;
    let platforms = if is_game {
        crate::game_platform::resolve_platforms(platforms)
    } else {
        Vec::new()
    };
    let mut p = plan_unconstrained(
        claude_bin,
        name,
        kind,
        frontend,
        ui,
        brief,
        orientation,
        &platforms,
        brief_docs,
        timeout,
    );
    apply_brief_constraints(brief, &mut p);
    if is_game && p.platform_strategy.trim().is_empty() {
        p.platform_strategy = crate::game_platform::default_strategy(frontend, &platforms);
    }
    p
}

fn plan_unconstrained(
    claude_bin: Option<&str>,
    name: &str,
    kind: &str,
    frontend: &str,
    ui: &str,
    brief: &str,
    orientation: &str,
    platforms: &[String],
    brief_docs: &[crate::brief_docs::BriefDocInput],
    timeout: Duration,
) -> ArchPlan {
    let brief = brief.trim();
    if brief.is_empty() && brief_docs.is_empty() {
        let mut p = from_pages(&[]);
        p.note = "没有写描述，先给了通用的三页结构".into();
        return p;
    }
    let seed = if brief.is_empty() {
        crate::brief_docs::combined_brief(brief_docs)
    } else {
        brief.to_string()
    };
    let Some(bin) = claude_bin.filter(|b| !b.trim().is_empty()) else {
        return heuristic_plan(&seed, "没找到 claude CLI，已按描述 / 上传文档里的关键词拆页面");
    };
    let cwd = std::env::temp_dir().join("forge-architect");
    let prompt = prompt_oriented_full(
        name, kind, frontend, ui, brief, orientation, platforms, brief_docs,
    );
    match run_claude(bin, &prompt, &cwd, timeout) {
        Ok(raw) => match parse_plan(&raw) {
            Some(mut p) => {
                p.source = SOURCE_CLAUDE.into();
                p.note = String::new();
                if p.summary.is_empty() {
                    p.summary = clip(&seed, 60);
                }
                p
            }
            None => heuristic_plan(&seed, "Claude 返回的不是可用 JSON，已按描述 / 上传文档关键词拆页面"),
        },
        Err(e) => heuristic_plan(&seed, &e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_json() {
        let raw = r#"{"summary":"电商后台的信息架构","pages":[
            {"name":"首页","route":"home","purpose":"看核心指标","blocks":["指标卡","待办","趋势图"]},
            {"name":"商品管理","route":"product-list","purpose":"维护商品","blocks":["筛选栏","商品表格","分页"]}
        ]}"#;
        let plan = parse_plan(raw).expect("应能解析");
        assert_eq!(plan.pages.len(), 2);
        assert_eq!(plan.pages[1].name, "商品管理");
        assert_eq!(plan.pages[1].route, "product-list");
        assert_eq!(plan.pages[1].blocks.len(), 3);
        assert_eq!(plan.summary, "电商后台的信息架构");
    }

    #[test]
    fn parses_fenced_and_chatty_output() {
        let raw = "好的，架构如下：\n```json\n{\"pages\":[{\"title\":\"首页\",\"sections\":[{\"name\":\"搜索\"},\"排行榜\"]}]}\n```\n以上。";
        let plan = parse_plan(raw).expect("围栏 + 前后说明也要能解析");
        assert_eq!(plan.pages.len(), 1);
        assert_eq!(plan.pages[0].name, "首页");
        assert_eq!(plan.pages[0].blocks, vec!["搜索", "排行榜"]);
    }

    #[test]
    fn accepts_bare_string_pages() {
        let plan = parse_plan(r#"{"pages":["首页","订单"]}"#).expect("页面名数组也要能解析");
        assert_eq!(plan.pages.len(), 2);
        assert!(plan.pages[0].blocks.is_empty());
    }

    #[test]
    fn rejects_non_plan_output() {
        assert!(parse_plan("我先看看你的项目……").is_none());
        assert!(parse_plan("{}").is_none(), "没有 pages 不算架构");
        assert!(parse_plan(r#"{"pages":[]}"#).is_none());
        assert!(parse_plan(r#"{"pages":[{"route":"x"}]}"#).is_none(), "没有页面名的条目要丢掉");
    }

    #[test]
    fn normalize_dedupes_and_truncates() {
        let raw = r#"{"pages":[
            {"name":"首页"},{"name":"首页"},{"name":"  "},
            {"name":"订单","blocks":["列表","列表","","筛选","导出","统计","详情","状态","备注","附件"]}
        ]}"#;
        let plan = parse_plan(raw).unwrap();
        assert_eq!(plan.pages.len(), 2, "重名与空名要去掉");
        assert!(plan.pages[1].blocks.len() <= MAX_BLOCKS);
        assert_eq!(plan.pages[1].blocks[0], "列表");
        assert_eq!(plan.pages[1].blocks[1], "筛选", "重复区块要去掉");
    }

    #[test]
    fn heuristic_splits_brief_into_pages() {
        let p = heuristic_plan("电商后台，包含商品管理、订单处理和数据看板", "no claude");
        let names: Vec<&str> = p.pages.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names[0], "首页", "首页总在最前");
        assert!(names.contains(&"商品管理"), "{:?}", names);
        assert!(names.contains(&"订单处理"), "{:?}", names);
        assert!(names.contains(&"数据看板"), "{:?}", names);
        assert!(!names.contains(&"电商后台"), "说的是产品本身，不该当成页面: {:?}", names);
        assert_eq!(p.source, SOURCE_FALLBACK);
        assert_eq!(p.note, "no claude");
    }

    #[test]
    fn heuristic_keeps_explicit_home_page() {
        let p = heuristic_plan("首页、订单、我的", "");
        assert_eq!(p.pages[0].name, "首页");
        assert_eq!(p.pages.len(), 3, "不该再插一个首页");
    }

    #[test]
    fn heuristic_without_nouns_falls_back_to_three_pages() {
        let p = heuristic_plan("做一个好用的系统", "");
        assert_eq!(p.pages.len(), 3);
        assert_eq!(p.source, SOURCE_DEFAULT);
    }

    #[test]
    fn brief_constraints_recognize_single_page_and_no_tab() {
        assert!(wants_single_page("单页项目，无tab"));
        assert!(wants_single_page("只有一个页面"));
        assert!(!wants_single_page("首页、订单、我的"));
        assert!(wants_no_tab("单页项目，无tab"));
        assert!(wants_no_tab("不要底部导航"));
        assert!(!wants_no_tab("首页、订单、我的"));
    }

    #[test]
    fn explicit_tab_list_is_extracted_and_locked() {
        let brief = "积分商城小程序，三个tab:首页、订单、我的";
        assert_eq!(explicit_page_names(brief), vec!["首页", "订单", "我的"]);
        // 清单在前的写法同样认
        assert_eq!(
            explicit_page_names("首页/地图/我的三个页面"),
            vec!["首页", "地图", "我的"]
        );
        // 没明确列清单时不要误抓
        assert!(explicit_page_names("电商后台，包含商品管理、订单处理和数据看板").is_empty());
        assert!(explicit_page_names("单页项目，无tab").is_empty());

        // 模型规划了 5 页，也必须被收回到用户列的 3 页
        let mut plan = ArchPlan {
            pages: vec![
                PlanPage { name: "积分首页".into(), blocks: vec!["积分余额".into()], ..Default::default() },
                PlanPage { name: "商品详情".into(), ..Default::default() },
                PlanPage { name: "兑换确认".into(), ..Default::default() },
                PlanPage { name: "我的订单".into(), blocks: vec!["订单列表".into()], ..Default::default() },
                PlanPage { name: "个人中心".into(), blocks: vec!["用户信息".into()], ..Default::default() },
            ],
            ..Default::default()
        };
        apply_brief_constraints(brief, &mut plan);
        let names: Vec<&str> = plan.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["首页", "订单", "我的"], "页面清单必须与用户原话一致");
        // 匹配到的页面要保留原来的区块
        assert_eq!(plan.pages[0].blocks, vec!["积分余额"]);
        assert_eq!(plan.pages[1].blocks, vec!["订单列表"]);
        assert_eq!(plan.pages[2].blocks, vec!["用户信息"]);
    }

    #[test]
    fn plan_respects_single_page_constraint() {
        // 即使模型规划了多页，一句话明确「单页」也只能保留一页
        let p = plan(None, "测试", "mobile", "antd-mobile", "单页项目，无tab", Duration::from_secs(1));
        assert_eq!(p.pages.len(), 1, "单页约束必须生效: {:?}", p.pages);
        assert!(!p.pages.iter().any(|x| x.name.contains("无tab") || x.name.contains("单页")));
    }

    #[test]
    fn empty_brief_never_errors() {
        let p = plan(None, "x", "pc", "tailwind", "   ", Duration::from_secs(1));
        assert_eq!(p.pages.len(), 3);
        assert_eq!(p.source, SOURCE_DEFAULT);
    }

    #[test]
    fn missing_claude_degrades_to_heuristic() {
        let p = plan(None, "电商后台", "pc", "tailwind", "商品管理、订单处理", Duration::from_secs(1));
        assert_eq!(p.source, SOURCE_FALLBACK);
        assert!(p.pages.iter().any(|x| x.name == "商品管理"));
    }

    #[test]
    fn prompt_carries_kind_gate_and_game_orientation() {
        let game = prompt_oriented("竖屏消除", "minigame", "none", "做一个横版跑酷", "portrait");
        assert!(game.contains("项目类型硬门禁"), "{game}");
        assert!(game.contains("小游戏"), "{game}");
        assert!(game.contains("竖屏 9:16") && game.contains("540×960"), "{game}");
        assert!(game.contains("以所选类型为准"), "{game}");
        // 小游戏规划默认带发布平台（老调用 / 未选按 Web）并要求输出编译策略
        assert!(game.contains("platformStrategy") && game.contains("发布平台"), "{game}");
        assert!(game.contains("Web（浏览器 H5）"), "{game}");
        let pc = prompt_oriented("管理后台", "pc", "antd", "顺便做个小程序版本", "");
        assert!(pc.contains("项目类型硬门禁") && pc.contains("PC"), "{pc}");
        assert!(pc.contains("1280"), "{pc}");
        assert!(!pc.contains("platformStrategy"), "非小游戏不需要平台策略字段: {pc}");
    }

    #[test]
    fn multi_platform_prompt_requires_compile_strategy_and_parses_it() {
        let platforms = vec!["web".to_string(), "wechat".to_string(), "douyin".to_string()];
        let prompt = prompt_oriented_full(
            "跨端打斗",
            "minigame",
            "phaser",
            "none",
            "做一个横版打斗小游戏",
            "landscape",
            &platforms,
            &[],
        );
        assert!(prompt.contains("【发布平台（多选）】Web（浏览器 H5）、微信小游戏、抖音小游戏"), "{prompt}");
        assert!(prompt.contains("多端同时编译方案"), "{prompt}");
        assert!(
            prompt.contains("共享核心层") && prompt.contains("平台适配层") && prompt.contains("多目标构建"),
            "{prompt}"
        );
        assert!(prompt.contains("platformStrategy"), "{prompt}");

        let raw = r#"{"summary":"跨端打斗","platformStrategy":"共享核心 + 平台适配层 + Vite 多目标构建（dist/web、dist/wechat、dist/douyin）","pages":[{"name":"首页","route":"home"}]}"#;
        let plan = parse_plan(raw).expect("应能解析");
        assert!(plan.platform_strategy.contains("Vite 多目标构建"), "{}", plan.platform_strategy);
        assert!(plan.platform_strategy.contains("dist/wechat"), "{}", plan.platform_strategy);

        // Claude 不可用时：多平台仍按引擎给出兜底策略，不能留空 / 只给 Web
        let fallback = plan_oriented_full(
            None,
            "跨端打斗",
            "minigame",
            "phaser",
            "none",
            "做一个横版打斗小游戏",
            "landscape",
            &platforms,
            &[],
            Duration::from_secs(1),
        );
        assert!(fallback.platform_strategy.contains("共享核心玩法"), "{}", fallback.platform_strategy);
        assert!(fallback.platform_strategy.contains("dist/<平台>"), "{}", fallback.platform_strategy);
        assert!(fallback.platform_strategy.contains("wechat") && fallback.platform_strategy.contains("douyin"), "{}", fallback.platform_strategy);
    }

    #[test]
    fn doc_prompt_distills_gameplay_and_numeric_settings() {
        let docs = vec![crate::brief_docs::BriefDocInput {
            name: "玩法设计.md".into(),
            ext: "md".into(),
            text: "# 打斗设计\n主角血量 100，攻击 12，技能烈焰斩冷却 6 秒伤害 35；第 3 波出现远程怪。".into(),
        }];
        let prompt = prompt_oriented_full(
            "跨端打斗", "minigame", "phaser", "none", "", "landscape", &[], &docs,
        );
        assert!(prompt.contains("上传的原型骨架文档"), "{prompt}");
        assert!(prompt.contains("具体玩法设定"), "{prompt}");
        assert!(prompt.contains("烈焰斩") && prompt.contains("血量 100"), "{prompt}");
        assert!(prompt.contains("胜负结算"), "{prompt}");
        let pc = prompt_oriented_full("订单系统", "pc", "react", "antd", "", "", &[], &docs);
        assert!(pc.contains("功能模块") && pc.contains("不遗漏"), "{pc}");
        // 只有文档没有一句话输入时，无 Claude 也不会落到「没有描述」空规划
        let plan = plan_oriented_full(
            None, "订单系统", "pc", "react", "antd", "", "", &[], &docs, Duration::from_secs(1),
        );
        assert!(!plan.pages.is_empty());
    }

    /// 真实端到端：本机有 claude 时，让它按一句话拆架构并校验结构。
    /// 没有 claude（或离线）就跳过，不让 CI 因为外部依赖变红。
    #[test]
    fn claude_plans_real_architecture_e2e() {
        let bin = match crate::claude_runner::find_claude(None) {
            Ok(b) => b,
            Err(_) => {
                eprintln!("跳过：本机无 claude CLI");
                return;
            }
        };
        let p = plan(
            Some(&bin),
            "电商后台",
            "pc",
            "antd",
            "一个电商后台，需要商品管理、订单处理和数据看板",
            Duration::from_secs(180),
        );
        assert!(!p.pages.is_empty());
        eprintln!(
            "规划来源 {} · {} 页: {:?}",
            p.source,
            p.pages.len(),
            p.pages.iter().map(|x| (x.name.clone(), x.blocks.len())).collect::<Vec<_>>()
        );
        if p.source == SOURCE_CLAUDE {
            assert!(p.pages.len() >= 3, "Claude 至少给出 3 页: {:?}", p.pages);
            assert!(p.pages.iter().all(|x| !x.name.is_empty()));
            assert!(p.pages.iter().any(|x| !x.blocks.is_empty()), "至少一页有区块");
        } else {
            eprintln!("claude 未参与规划，降级原因: {}", p.note);
        }
    }

    #[test]
    fn parses_page_role_interactions_and_notes() {
        let raw = r#"{"summary":"拼团流程","pages":[
          {"name":"拼团首页","route":"group-home","purpose":"看团","role":"tab",
           "blocks":["商品列表","去拼团"],
           "interactions":[{"trigger":"点击「去拼团」","target":"拼团详情","params":"团购 id","effect":"跳转到拼团详情"}],
           "notes":["上传进度只在选择文件并调用上传接口后出现"]},
          {"name":"拼团详情","route":"group-detail","purpose":"参团","role":"detail","blocks":["团信息"]}
        ]}"#;
        let plan = parse_plan(raw).unwrap();
        assert_eq!(plan.pages.len(), 2);
        assert_eq!(plan.pages[0].role, ROLE_TAB);
        assert!(plan.pages[0].shows_in_nav());
        assert_eq!(plan.pages[1].role, ROLE_DETAIL);
        assert!(!plan.pages[1].shows_in_nav(), "详情页不能进导航");
        assert_eq!(plan.pages[0].interactions.len(), 1);
        assert_eq!(plan.pages[0].interactions[0].target, "拼团详情");
        assert_eq!(plan.pages[0].interactions[0].params, "团购 id");
        assert!(plan.pages[0].notes[0].contains("上传进度"));

        // 模型没写 role 时按页面名推断详情页
        let inferred = parse_plan(r#"{"pages":[{"name":"下单确认"},{"name":"首页"}]}"#).unwrap();
        assert!(inferred.pages[0].is_detail(), "下单确认应推断为详情页");
        assert!(inferred.pages[1].shows_in_nav());

        let prompt = prompt_oriented("拼团", "mobile", "none", "拼团首页和拼团详情", "");
        assert!(prompt.contains("\"role\""), "{prompt}");
        assert!(prompt.contains("interactions") && prompt.contains("notes"), "{prompt}");
        assert!(prompt.contains("不能放进 tab"), "提示词要明确详情页不能进 tab: {prompt}");
    }
}
