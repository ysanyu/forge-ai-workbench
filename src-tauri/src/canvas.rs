//! 原型画布：schema 定义、默认线框生成、旧数据迁移、导出成品 HTML。
//!
//! canvas.json v3 结构（供客户端可视化编辑器读写）：
//! {
//!   "version": 3, "project": "电商后台", "ui": "antd",
//!   "pages": [{ "id":"p1","name":"首页","width":1280,"height":800,
//!               "background":"#ffffff",
//!               "nodes":[{ "id":"n1","type":"rect","x":0,"y":0,"w":100,"h":40, ... }] }]
//! }
//!
//! 组合/嵌套：节点可选带 `parentId`。空表示直接位于页面上；非空表示它是该父节点的子元素，
//! 且 x/y 为**相对父节点左上角**的坐标。组合本身是 `type:"group"` 的透明容器。
//! nodes 仍是扁平的数组（用 parentId 建树），这样查找、z 序、撤销快照都不需要特殊处理。
//!
//! 交互跳转：节点可选带 `linkTo`。空 = 不可点；页面 id = 点击跳到该页；
//! 保留值 `@back` = 返回上一页。导出时渲染成真正可点击的原型，带页内历史栈。
//!
//! Flex 布局（v3）：容器节点带 `layout`。mode = none 时子元素按 x/y 绝对定位（v2 行为）；
//! mode = row / column 时**子元素的 x/y 被忽略**，由浏览器按 CSS flex 排布——导出直接用
//! `display:flex`，因此画布所见与浏览器所得同构，不需要把布局换算成坐标。
//! 子元素用 `grow`（主轴填充）与 `alignSelf`（交叉轴 self 对齐）表达伸缩意图。
//! v2 → v3 是非破坏迁移：只补默认布局字段，几何数据一个像素都不动。
//!
//! 元素状态（v4）：节点带 `states`。hover / active 是**样式补丁**（只写变化的属性），
//! 导出成带 `!important` 的伪类规则——因为节点自身是内联样式，不加 `!important` 压不住。
//! `disabled` 是设计期属性：整节点变淡、不响应点击，导出时直接烘焙进内联样式，不用伪类。
//!
//! 覆盖层（v4）：页面带 `overlay`。开启后被别的页面跳转过来时**不替换当前页**，
//! 而是浮在当前页之上（可带遮罩、可点遮罩关闭），用来表达弹窗 / 抽屉 / 提示条。
//! 导出时这类页面不占顶部页签，切换与关闭由页面内历史栈处理。

use crate::architect::PlanPage;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 4;
pub const PAGE_W: f64 = 1280.0;
pub const PAGE_H: f64 = 800.0;
/// 移动端 H5 项目的默认画板尺寸（iPhone 14 逻辑分辨率）
pub const MOBILE_W: f64 = 390.0;
pub const MOBILE_H: f64 = 844.0;
/// 小程序 / uni-app 的默认画板尺寸：750rpx 标准视图宽度（1rpx = 屏幕宽 / 750）
pub const MINI_W: f64 = 750.0;
pub const MINI_H: f64 = 1624.0;
/// linkTo 的保留值：返回上一个访问过的页面（不会与页面 id 冲突，页面 id 由客户端生成为 p 前缀）
pub const LINK_BACK: &str = "@back";

/// layout.mode 的取值：none = 自由定位（沿用 v2 绝对坐标），row / column = Flex 容器
pub const LAYOUT_NONE: &str = "none";
pub const LAYOUT_ROW: &str = "row";
pub const LAYOUT_COLUMN: &str = "column";

fn d_fill() -> String { "#ffffff".into() }
fn d_stroke() -> String { "#e5e8ef".into() }
fn d_color() -> String { "#1a1f2b".into() }
fn d_align() -> String { "left".into() }
fn d_valign() -> String { "middle".into() }
fn d_kind() -> String { "rect".into() }
fn d_opacity() -> f64 { 1.0 }
fn d_fs() -> f64 { 14.0 }
fn d_fw() -> f64 { 400.0 }
fn d_layout_mode() -> String { LAYOUT_NONE.into() }
fn d_justify() -> String { "start".into() }
fn d_layout_align() -> String { "start".into() }

/// 容器的 Flex 布局参数。默认值 = 自由布局，等价于 v2 行为。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    /// none | row | column
    #[serde(default = "d_layout_mode")]
    pub mode: String,
    /// 子元素间距（px）
    #[serde(default)]
    pub gap: f64,
    #[serde(default)]
    pub pad_t: f64,
    #[serde(default)]
    pub pad_r: f64,
    #[serde(default)]
    pub pad_b: f64,
    #[serde(default)]
    pub pad_l: f64,
    /// 主轴对齐：start | center | end | between | around
    #[serde(default = "d_justify")]
    pub justify: String,
    /// 交叉轴对齐：start | center | end | stretch
    #[serde(default = "d_layout_align")]
    pub align: String,
    #[serde(default)]
    pub wrap: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            mode: d_layout_mode(),
            gap: 0.0,
            pad_t: 0.0,
            pad_r: 0.0,
            pad_b: 0.0,
            pad_l: 0.0,
            justify: d_justify(),
            align: d_layout_align(),
            wrap: false,
        }
    }
}

/// 交互状态的样式补丁：空字符串 / None = 该属性不改，沿用基础样式。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct StatePatch {
    #[serde(default)]
    pub fill: String,
    #[serde(default)]
    pub stroke: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub opacity: Option<f64>,
}

impl StatePatch {
    /// 一个字段都没填的补丁等于没写，导出时直接跳过
    fn is_blank(&self) -> bool {
        self.fill.is_empty()
            && self.stroke.is_empty()
            && self.color.is_empty()
            && self.opacity.is_none()
    }
}

/// 节点状态。hover / active 只在导出与预览时通过伪类生效，
/// disabled 是设计期属性（静态变淡 + 不可点），两者不要混在一起理解。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct States {
    #[serde(default)]
    pub hover: Option<StatePatch>,
    #[serde(default)]
    pub active: Option<StatePatch>,
    /// 设计期禁用
    #[serde(default)]
    pub disabled: bool,
}

/// 禁用态的不透明度系数：与前端 canvas.js 的取值必须一致
pub const DISABLED_OPACITY: f64 = 0.45;

fn d_ov_pos() -> String {
    "center".into()
}
fn d_ov_kind() -> String {
    "modal".into()
}
fn d_true() -> bool {
    true
}

/// 页面作为覆盖层（浮层）出现时的行为
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Overlay {
    /// 开启后：从其它页面跳转到本页 = 浮在当前页之上，而不是整页替换
    #[serde(default)]
    pub enabled: bool,
    /// modal | sheet | toast | dropdown，只影响界面上的命名与默认位置
    #[serde(default = "d_ov_kind")]
    pub kind: String,
    /// center | top | bottom
    #[serde(default = "d_ov_pos")]
    pub position: String,
    /// 是否画半透明遮罩
    #[serde(default = "d_true")]
    pub backdrop: bool,
    /// 点遮罩是否关闭
    #[serde(default = "d_true")]
    pub dismiss: bool,
}

impl Default for Overlay {
    fn default() -> Self {
        Overlay {
            enabled: false,
            kind: d_ov_kind(),
            position: d_ov_pos(),
            backdrop: true,
            dismiss: true,
        }
    }
}

/// 画布节点。字段都有默认值，便于前后端宽松传递。
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "type", default = "d_kind")]
    pub kind: String,
    /// 父节点 id。空 = 直接位于页面上；非空 = 该父节点的子元素（x/y 为相对坐标）。
    #[serde(default)]
    pub parent_id: String,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub w: f64,
    #[serde(default)]
    pub h: f64,
    #[serde(default = "d_fill")]
    pub fill: String,
    #[serde(default = "d_stroke")]
    pub stroke: String,
    #[serde(default)]
    pub radius: f64,
    #[serde(default = "d_opacity")]
    pub opacity: f64,
    #[serde(default)]
    pub text: String,
    #[serde(default = "d_fs")]
    pub font_size: f64,
    #[serde(default = "d_fw")]
    pub font_weight: f64,
    #[serde(default = "d_color")]
    pub color: String,
    #[serde(default = "d_align")]
    pub align: String,
    #[serde(default = "d_valign")]
    pub valign: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub locked: bool,
    /// 交互跳转目标：空 = 不可点；页面 id = 跳到该页；`@back` = 返回上一页。
    #[serde(default)]
    pub link_to: String,
    /// 作为容器时的布局参数。mode = none 表示自由定位（子元素按 x/y），否则按 Flex 排布。
    #[serde(default)]
    pub layout: Layout,
    /// 作为 Flex 子元素时在主轴上的伸缩权重（>0 表示吃掉剩余空间，此时主轴尺寸由布局决定）
    #[serde(default)]
    pub grow: f64,
    /// 作为 Flex 子元素时的交叉轴对齐覆盖：空 = 继承容器；start | center | end | stretch
    #[serde(default)]
    pub align_self: String,
    /// 交互状态（悬停 / 按下 / 禁用）
    #[serde(default)]
    pub states: States,
}

impl Node {
    /// 本节点是否把子元素按 Flex 排布
    #[allow(dead_code)]
    pub fn is_flex_container(&self) -> bool {
        self.layout.mode != LAYOUT_NONE
    }
}

/// 该 mode 是否启用 Flex 排布
fn is_flex_mode(mode: &str) -> bool {
    mode != LAYOUT_NONE
}

/// layout.mode → CSS flex-direction
fn flex_direction(mode: &str) -> &'static str {
    if mode == LAYOUT_COLUMN {
        "column"
    } else {
        "row"
    }
}

impl Default for Node {
    fn default() -> Self {
        Node {
            id: String::new(),
            kind: d_kind(),
            parent_id: String::new(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            fill: d_fill(),
            stroke: d_stroke(),
            radius: 0.0,
            opacity: 1.0,
            text: String::new(),
            font_size: d_fs(),
            font_weight: d_fw(),
            color: d_color(),
            align: d_align(),
            valign: d_valign(),
            hidden: false,
            locked: false,
            link_to: String::new(),
            layout: Layout::default(),
            grow: 0.0,
            align_self: String::new(),
            states: States::default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_page_w")]
    pub width: f64,
    #[serde(default = "default_page_h")]
    pub height: f64,
    #[serde(default = "d_fill")]
    pub background: String,
    /// 本页作为覆盖层打开的行为
    #[serde(default)]
    pub overlay: Overlay,
    #[serde(default)]
    pub nodes: Vec<Node>,
}

fn default_page_w() -> f64 { PAGE_W }
fn default_page_h() -> f64 { PAGE_H }

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Canvas {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub ui: String,
    #[serde(default)]
    pub pages: Vec<Page>,
}

// ---------------- 线框构建 ----------------

struct Builder {
    nodes: Vec<Node>,
    seq: usize,
}

impl Builder {
    fn new() -> Self {
        Builder { nodes: Vec::new(), seq: 0 }
    }

    fn add(&mut self, kind: &str, x: f64, y: f64, w: f64, h: f64, text: &str) -> &mut Self {
        self.seq += 1;
        let mut n = Node {
            id: format!("n{}", self.seq),
            kind: kind.to_string(),
            x,
            y,
            w,
            h,
            ..Default::default()
        };
        if !text.is_empty() {
            n.text = text.to_string();
        }
        self.nodes.push(n);
        self
    }

    /// 取最后一个节点做样式微调
    fn style<F: FnOnce(&mut Node)>(&mut self, f: F) -> &mut Self {
        if let Some(n) = self.nodes.last_mut() {
            f(n);
        }
        self
    }
}

/// 桌面线框的顶栏（logo + 导航项 + 头像），桌面 / 规划两种页共用。
/// 导航项来自页面清单；为空时只画 logo 与头像，不摆通用入口。
fn add_top_nav(b: &mut Builder, project: &str, nav: &[String]) {
    b.add("rect", 0.0, 0.0, PAGE_W, 64.0, "")
        .style(|n| { n.fill = "#ffffff".into(); n.stroke = "#e5e8ef".into(); n.radius = 0.0; });
    b.add("rect", 24.0, 19.0, 26.0, 26.0, "")
        .style(|n| { n.fill = "#5b8cff".into(); n.stroke = "#5b8cff".into(); n.radius = 7.0; });
    b.add("text", 60.0, 21.0, 180.0, 22.0, project)
        .style(|n| { n.font_size = 14.0; n.font_weight = 700.0; });
    // 右侧导航项：有规划页面就按页面名排，单页 / 无导航时不画占位入口
    let items: Vec<&String> = nav.iter().take(4).collect();
    if !items.is_empty() {
        let w = 64.0;
        let gap = 6.0;
        let total = items.len() as f64 * (w + gap) - gap;
        let start = PAGE_W - 64.0 - total;
        for (i, name) in items.iter().enumerate() {
            b.add("text", start + i as f64 * (w + gap), 22.0, w, 20.0, &clip_text(name, 4))
                .style(|n| { n.font_size = 13.0; n.color = "#5b6a85".into(); n.align = "center".into(); });
        }
    }
    b.add("rect", PAGE_W - 48.0, 18.0, 28.0, 28.0, "")
        .style(|n| { n.fill = "#dfe5f2".into(); n.stroke = "#dfe5f2".into(); n.radius = 14.0; });
}

/// 生成一页默认线框（顶部导航 + 标题行 + 三个指标卡 + 数据列表）
fn wireframe_page(name: &str, index: usize, project: &str, nav: &[String]) -> Page {
    let mut b = Builder::new();
    let pad = 40.0;
    let content_w = PAGE_W - pad * 2.0;

    add_top_nav(&mut b, project, nav);

    // 标题行
    b.add("text", pad, 100.0, 420.0, 32.0, name)
        .style(|n| { n.font_size = 22.0; n.font_weight = 700.0; });
    b.add("text", pad, 140.0, 520.0, 20.0, "在这里查看与管理所有相关内容")
        .style(|n| { n.font_size = 13.0; n.color = "#8b94a7".into(); });
    b.add("rect", PAGE_W - pad - 272.0, 100.0, 128.0, 40.0, "导出")
        .style(|n| {
            n.fill = "#ffffff".into(); n.stroke = "#d6dce8".into(); n.radius = 8.0;
            n.font_size = 14.0; n.font_weight = 500.0; n.align = "center".into(); n.color = "#5b6a85".into();
        });
    b.add("rect", PAGE_W - pad - 128.0, 100.0, 128.0, 40.0, "新建")
        .style(|n| {
            n.fill = "#5b8cff".into(); n.stroke = "#5b8cff".into(); n.radius = 8.0;
            n.font_size = 14.0; n.font_weight = 600.0; n.align = "center".into(); n.color = "#ffffff".into();
        });

    // 三个指标卡
    let card_w = (content_w - 48.0) / 3.0;
    for i in 0..3 {
        let x = pad + i as f64 * (card_w + 24.0);
        b.add("rect", x, 188.0, card_w, 108.0, "")
            .style(|n| { n.radius = 12.0; });
        b.add("text", x + 20.0, 210.0, 200.0, 18.0, &format!("指标 {}", i + 1))
            .style(|n| { n.font_size = 12.0; n.color = "#8b94a7".into(); });
        b.add("text", x + 20.0, 240.0, 240.0, 34.0, &format!("{}", 1288 * (i + 1)))
            .style(|n| { n.font_size = 24.0; n.font_weight = 700.0; });
    }

    // 数据列表面板
    let panel_y = 324.0;
    b.add("rect", pad, panel_y, content_w, 436.0, "")
        .style(|n| { n.radius = 12.0; });
    b.add("text", pad + 20.0, panel_y + 20.0, 240.0, 22.0, "数据列表")
        .style(|n| { n.font_size = 15.0; n.font_weight = 600.0; });
    let head_y = panel_y + 64.0;
    b.add("divider", pad, head_y, content_w, 1.0, "")
        .style(|n| { n.fill = "#eef1f6".into(); n.stroke = "#eef1f6".into(); });

    let cols = [
        (pad + 20.0, 280.0, "名称"),
        (pad + 360.0, 120.0, "状态"),
        (pad + 520.0, 200.0, "更新时间"),
        (pad + 760.0, 120.0, "操作"),
    ];
    for (cx, cw, label) in cols {
        b.add("text", cx, head_y + 16.0, cw, 20.0, label)
            .style(|n| { n.font_size = 12.0; n.font_weight = 600.0; n.color = "#8b94a7".into(); });
    }

    let row_h = 60.0;
    for r in 0..4 {
        let y = head_y + 48.0 + r as f64 * row_h;
        b.add("divider", pad, y, content_w, 1.0, "")
            .style(|n| { n.fill = "#eef1f6".into(); n.stroke = "#eef1f6".into(); });
        b.add("text", pad + 20.0, y + 18.0, 280.0, 22.0, &format!("项目 {}-{}", index + 1, r + 1))
            .style(|n| { n.font_size = 13.0; });
        // 状态胶囊
        b.add("rect", pad + 360.0, y + 16.0, 64.0, 26.0, "")
            .style(|n| { n.fill = "#e9f6ef".into(); n.stroke = "#e9f6ef".into(); n.radius = 13.0; });
        b.add("text", pad + 360.0, y + 16.0, 64.0, 26.0, "进行中")
            .style(|n| { n.font_size = 12.0; n.color = "#2f9e6b".into(); n.align = "center".into(); });
        b.add("text", pad + 520.0, y + 18.0, 200.0, 22.0, "2026-12-09 10:00")
            .style(|n| { n.font_size = 13.0; n.color = "#8b94a7".into(); });
        b.add("text", pad + 760.0, y + 18.0, 120.0, 22.0, "查看")
            .style(|n| { n.font_size = 13.0; n.color = "#5b8cff".into(); });
    }

    Page {
        id: format!("p{}", index + 1),
        name: name.to_string(),
        width: PAGE_W,
        height: PAGE_H,
        background: "#f7f9fc".to_string(),
        overlay: Overlay::default(),
        nodes: b.nodes,
    }
}

/// 由页面名生成一份完整的 v2 画布
pub fn default_canvas(project: &str, ui: &str, pages: &[String]) -> Canvas {
    let names: Vec<String> = if pages.is_empty() {
        vec!["首页".to_string()]
    } else {
        pages.to_vec()
    };
    let nav = vec!["概览".to_string(), "数据".to_string(), "设置".to_string()];
    Canvas {
        version: SCHEMA_VERSION,
        project: project.to_string(),
        ui: ui.to_string(),
        pages: names
            .iter()
            .enumerate()
            .map(|(i, n)| wireframe_page(n, i, project, &nav))
            .collect(),
    }
}

// ---------------- 按规划出的架构建画布 ----------------

/// 截断长文本（线框里的标题/说明都不该撑破容器）
fn clip_text(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        let mut out: String = t.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// 按「Claude 规划出的页面 + 每页区块」建画布。
///
/// 与 `default_canvas_for` 的区别：那套是千篇一律的「指标卡 + 数据列表」，
/// 这里按规划出的区块摆卡片——「商品管理」页画出来就是筛选栏 + 表格 + 分页。
/// 某页没有区块信息时回落通用线框，保证永远能出图。
///
/// 移动端底部导航**从页面清单推导**，不再写死「首页/分类/消息/我的」：
/// 单页或用户明确说「无 tab」时不画底部导航，多页时只列规划出的页面。
#[allow(dead_code)]
pub fn default_canvas_for_plan(
    kind: &str,
    project: &str,
    ui: &str,
    plan: &crate::architect::ArchPlan,
    brief: &str,
) -> Canvas {
    default_canvas_for_plan_oriented(kind, project, ui, plan, brief, "")
}

/// 与 [`default_canvas_for_plan`] 相同，但小游戏按所选横/竖屏方向设置画板尺寸
/// （横屏 16:9 → 960×540；竖屏 9:16 → 540×960）。
pub fn default_canvas_for_plan_oriented(
    kind: &str,
    project: &str,
    ui: &str,
    plan: &crate::architect::ArchPlan,
    brief: &str,
    orientation: &str,
) -> Canvas {
    let mobile = matches!(kind, "mobile" | "miniprogram" | "uniapp");
    let mini = matches!(kind, "miniprogram" | "uniapp");
    let game = kind == "minigame";
    let (game_w, game_h) = crate::generator::orientation_size(orientation);
    let fallback = PlanPage {
        name: "首页".to_string(),
        ..Default::default()
    };
    let pages: Vec<PlanPage> = if plan.pages.is_empty() {
        vec![fallback]
    } else {
        plan.pages.clone()
    };
    // 单页 / 明确无 tab 时不画底部导航；多页时导航项只收 tab 主页面，
    // 详情 / 确认 / 编辑等页面由点击进入，不能出现在导航栏里。
    let show_nav = pages.len() > 1
        && !crate::architect::wants_single_page(brief)
        && !crate::architect::wants_no_tab(brief);
    let nav: Vec<String> = if show_nav {
        pages
            .iter()
            .filter(|p| p.shows_in_nav())
            .take(5)
            .map(|p| p.name.clone())
            .collect()
    } else {
        Vec::new()
    };
    Canvas {
        version: SCHEMA_VERSION,
        project: project.to_string(),
        ui: ui.to_string(),
        pages: pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if game {
                    wireframe_plan_game(p, i, game_w, game_h)
                } else {
                    // 详情页不挂主导航，避免原型和后续 UI 把详情页当 tab 抄进去
                    let page_nav: &[String] = if p.shows_in_nav() { &nav } else { &[] };
                    if mobile {
                        let mut page = wireframe_plan_mobile(p, i, project, page_nav);
                        if mini {
                            scale_page(&mut page, MINI_W, MINI_H);
                            add_mini_capsule(&mut page);
                        }
                        page
                    } else {
                        wireframe_plan_page(p, i, project, page_nav)
                    }
                }
            })
            .collect(),
    }
}

/// 小游戏页：按横屏 16:9 / 竖屏 9:16 的画板生成 HUD + 可玩区域线框，
/// 不套桌面/移动端 App 模板，方便后续在原形编辑器里继续调整。
fn wireframe_plan_game(p: &PlanPage, index: usize, w: f64, h: f64) -> Page {
    let mut b = Builder::new();
    let pad = 24.0;
    let hud_h = 64.0;

    b.add("rect", 0.0, 0.0, w, hud_h, "")
        .style(|n| { n.fill = "#111c33".into(); n.stroke = "#1e293b".into(); n.radius = 0.0; });
    b.add("text", pad, 18.0, w - 180.0, 28.0, &clip_text(&p.name, 16))
        .style(|n| { n.font_size = 20.0; n.font_weight = 700.0; n.color = "#f8fafc".into(); });
    b.add("rect", w - 148.0, 16.0, 116.0, 32.0, "")
        .style(|n| { n.fill = "#1e293b".into(); n.stroke = "#334155".into(); n.radius = 16.0; });
    b.add("text", w - 148.0, 22.0, 116.0, 20.0, "得分 0")
        .style(|n| {
            n.font_size = 14.0; n.font_weight = 600.0; n.color = "#fbbf24".into();
            n.align = "center".into();
        });

    let play_y = hud_h + 20.0;
    let play_h = h - play_y - 64.0;
    b.add("rect", pad, play_y, w - pad * 2.0, play_h, "")
        .style(|n| { n.fill = "#0b1326".into(); n.stroke = "#1e293b".into(); n.radius = 20.0; });
    b.add("text", pad + 24.0, play_y + play_h / 2.0 - 28.0, w - pad * 2.0 - 48.0, 28.0,
          &format!("第 {} 屏 · {}", index + 1, p.name))
        .style(|n| {
            n.font_size = 18.0; n.font_weight = 700.0; n.color = "#e2e8f0".into();
            n.align = "center".into();
        });
    let hint = if p.blocks.is_empty() {
        "可玩区域 · 玩法与 HUD 在后续页面任务中完善".to_string()
    } else {
        clip_text(&p.blocks.join(" · "), 42)
    };
    b.add("text", pad + 24.0, play_y + play_h / 2.0 + 12.0, w - pad * 2.0 - 48.0, 22.0, &hint)
        .style(|n| {
            n.font_size = 13.0; n.color = "#94a3b8".into(); n.align = "center".into();
        });
    b.add("text", pad, h - 40.0, w - pad * 2.0, 20.0, "方向键 / WASD 移动 · 游戏方向与比例已锁定")
        .style(|n| { n.font_size = 13.0; n.color = "#94a3b8".into(); n.align = "center".into(); });

    Page {
        id: format!("p{}", index + 1),
        name: p.name.clone(),
        width: w,
        height: h,
        background: "#0f172a".to_string(),
        overlay: Overlay::default(),
        nodes: b.nodes,
    }
}

/// 桌面页：顶栏 + 标题（页面名 + 职责）+ 区块卡片（两列网格）
fn wireframe_plan_page(p: &PlanPage, index: usize, project: &str, nav: &[String]) -> Page {
    if p.blocks.is_empty() {
        let mut page = wireframe_page(&p.name, index, project, nav);
        if !p.purpose.trim().is_empty() {
            // 通用线框的副标题在 y=140，用页面职责替换掉那句套话
            if let Some(n) = page
                .nodes
                .iter_mut()
                .find(|n| n.kind == "text" && (n.y - 140.0).abs() < 0.01)
            {
                n.text = clip_text(&p.purpose, 40);
            }
        }
        if p.is_detail() {
            page.nodes.push(Node {
                id: "detail-back".into(),
                kind: "text".into(),
                x: 40.0,
                y: 100.0,
                w: 100.0,
                h: 28.0,
                text: "← 返回".into(),
                font_size: 13.0,
                font_weight: 500.0,
                color: "#5b8cff".into(),
                ..Default::default()
            });
        }
        return page;
    }

    let mut b = Builder::new();
    let pad = 40.0;
    let content_w = PAGE_W - pad * 2.0;
    add_top_nav(&mut b, project, nav);

    // 标题行
    b.add("text", pad, 100.0, 520.0, 32.0, &p.name)
        .style(|n| { n.font_size = 22.0; n.font_weight = 700.0; });
    if p.is_detail() {
        b.add("text", pad, 68.0, 120.0, 20.0, "← 返回")
            .style(|n| { n.font_size = 13.0; n.color = "#5b8cff".into(); });
    }
    let sub = if p.purpose.trim().is_empty() {
        format!("第 {} 屏 · {}", index + 1, project)
    } else {
        clip_text(&p.purpose, 40)
    };
    b.add("text", pad, 140.0, 720.0, 20.0, &sub)
        .style(|n| { n.font_size = 13.0; n.color = "#8b94a7".into(); });
    b.add("rect", PAGE_W - pad - 128.0, 100.0, 128.0, 40.0, "新建")
        .style(|n| {
            n.fill = "#5b8cff".into(); n.stroke = "#5b8cff".into(); n.radius = 8.0;
            n.font_size = 14.0; n.font_weight = 600.0; n.align = "center".into(); n.color = "#ffffff".into();
        });

    // 区块网格：默认两列，最后一行只剩一个区块时铺满整行
    let blocks: Vec<&String> = p.blocks.iter().take(crate::architect::MAX_BLOCKS).collect();
    let cols = 2usize;
    let rows = (blocks.len() + cols - 1) / cols;
    let gap = 20.0;
    let start_y = 196.0;
    let avail = PAGE_H - start_y - 28.0;
    let card_h = ((avail - gap * (rows as f64 - 1.0)) / rows as f64).max(88.0);
    let col_w = (content_w - gap) / 2.0;

    for (i, name) in blocks.iter().enumerate() {
        let r = i / cols;
        let c = i % cols;
        let last_single = i + 1 == blocks.len() && blocks.len() % cols == 1;
        let x = if last_single { pad } else { pad + c as f64 * (col_w + gap) };
        let w = if last_single { content_w } else { col_w };
        let y = start_y + r as f64 * (card_h + gap);

        b.add("rect", x, y, w, card_h, "")
            .style(|n| { n.radius = 12.0; });
        b.add("text", x + 18.0, y + 16.0, w - 36.0, 20.0, name)
            .style(|n| { n.font_size = 14.0; n.font_weight = 600.0; });

        // 占位线条示意内容，不写死具体文案（Claude 只给区域，不给假数据）
        let lines = if card_h >= 150.0 {
            3
        } else if card_h >= 100.0 {
            2
        } else {
            1
        };
        for l in 0..lines {
            let ly = y + 48.0 + l as f64 * 24.0;
            if ly + 10.0 > y + card_h - 14.0 {
                break;
            }
            let lw = if l + 1 == lines { (w - 36.0) * 0.55 } else { w - 36.0 };
            b.add("rect", x + 18.0, ly, lw, 10.0, "")
                .style(|n| { n.fill = "#f0f3f9".into(); n.stroke = "#f0f3f9".into(); n.radius = 5.0; });
        }
    }

    Page {
        id: format!("p{}", index + 1),
        name: p.name.clone(),
        width: PAGE_W,
        height: PAGE_H,
        background: "#f7f9fc".to_string(),
        overlay: Overlay::default(),
        nodes: b.nodes,
    }
}

/// 手机页：状态栏 + 标题栏 + 区块卡片（单列堆叠）+ 底部导航（有页面清单时才画）
fn wireframe_plan_mobile(p: &PlanPage, index: usize, project: &str, nav: &[String]) -> Page {
    if p.blocks.is_empty() {
        let mut page = wireframe_mobile(&p.name, index, project, nav);
        if p.is_detail() {
            page.nodes.push(Node {
                id: "detail-back".into(),
                kind: "text".into(),
                x: 16.0,
                y: 55.0,
                w: 72.0,
                h: 22.0,
                text: "← 返回".into(),
                font_size: 12.0,
                font_weight: 500.0,
                color: "#5b8cff".into(),
                ..Default::default()
            });
        }
        return page;
    }

    let mut b = Builder::new();
    let pad = 16.0;
    let content_w = MOBILE_W - pad * 2.0;

    // 状态栏
    b.add("rect", 0.0, 0.0, MOBILE_W, 44.0, "")
        .style(|n| { n.fill = "#ffffff".into(); n.stroke = "#ffffff".into(); n.radius = 0.0; });
    b.add("text", 20.0, 14.0, 60.0, 16.0, "9:41")
        .style(|n| { n.font_size = 12.0; n.font_weight = 600.0; });
    b.add("rect", MOBILE_W - 44.0, 16.0, 22.0, 11.0, "")
        .style(|n| { n.fill = "#dfe5f2".into(); n.stroke = "#dfe5f2".into(); n.radius = 3.0; });

    // 标题栏
    b.add("rect", 0.0, 44.0, MOBILE_W, 44.0, "")
        .style(|n| { n.fill = "#ffffff".into(); n.stroke = "#eef1f6".into(); n.radius = 0.0; });
    if p.is_detail() {
        b.add("text", pad, 55.0, 72.0, 22.0, "← 返回")
            .style(|n| { n.font_size = 12.0; n.color = "#5b8cff".into(); });
    }
    b.add("text", pad, 55.0, content_w, 22.0, &p.name)
        .style(|n| { n.font_size = 16.0; n.font_weight = 700.0; n.align = "center".into(); });

    let mut y = 100.0;
    if !p.purpose.trim().is_empty() {
        b.add("text", pad, y, content_w, 18.0, &clip_text(&p.purpose, 26))
            .style(|n| { n.font_size = 12.0; n.color = "#8b94a7".into(); });
        y += 26.0;
    }

    // 区块卡片：等分可用高度；没有底部导航时内容铺到屏幕底部
    let blocks: Vec<&String> = p.blocks.iter().take(crate::architect::MAX_BLOCKS).collect();
    let bottom = if nav.is_empty() { MOBILE_H - 16.0 } else { MOBILE_H - 88.0 };
    let gap = 12.0;
    let avail = bottom - y;
    let card_h = ((avail - gap * (blocks.len() as f64 - 1.0)) / blocks.len() as f64)
        .clamp(56.0, 132.0);
    for name in blocks.iter() {
        b.add("rect", pad, y, content_w, card_h, "")
            .style(|n| { n.radius = 12.0; });
        b.add("text", pad + 16.0, y + 14.0, content_w - 32.0, 20.0, name)
            .style(|n| { n.font_size = 14.0; n.font_weight = 600.0; });
        if card_h >= 88.0 {
            b.add("rect", pad + 16.0, y + 44.0, (content_w - 32.0) * 0.85, 8.0, "")
                .style(|n| { n.fill = "#f0f3f9".into(); n.stroke = "#f0f3f9".into(); n.radius = 4.0; });
        }
        if card_h >= 112.0 {
            b.add("rect", pad + 16.0, y + 60.0, (content_w - 32.0) * 0.55, 8.0, "")
                .style(|n| { n.fill = "#f0f3f9".into(); n.stroke = "#f0f3f9".into(); n.radius = 4.0; });
        }
        y += card_h + gap;
    }

    // 底部导航：导航项来自页面清单，当前页高亮；单页 / 无 tab 时不画
    add_bottom_nav(&mut b, nav, &p.name);

    Page {
        id: format!("p{}", index + 1),
        name: p.name.clone(),
        width: MOBILE_W,
        height: MOBILE_H,
        background: "#f5f6f8".to_string(),
        overlay: Overlay::default(),
        nodes: b.nodes,
    }
}

/// 手机底部导航栏。`nav` 为空表示单页或用户要求无 tab，直接不画。
fn add_bottom_nav(b: &mut Builder, nav: &[String], current: &str) {
    if nav.is_empty() {
        return;
    }
    b.add("rect", 0.0, MOBILE_H - 80.0, MOBILE_W, 80.0, "")
        .style(|n| { n.fill = "#ffffff".into(); n.stroke = "#eef1f6".into(); n.radius = 0.0; });
    let tw = MOBILE_W / nav.len() as f64;
    let active = nav.iter().position(|n| n == current);
    for (i, t) in nav.iter().enumerate() {
        b.add("text", i as f64 * tw, MOBILE_H - 48.0, tw, 18.0, &clip_text(t, 4))
            .style(|n| {
                n.font_size = 11.0;
                n.align = "center".into();
                n.color = if Some(i) == active { "#5b8cff".into() } else { "#8b94a7".into() };
            });
    }
}

/// 手机尺寸的一页线框：状态栏 + 标题栏 + 主卡 + 列表 + 底部导航
fn wireframe_mobile(name: &str, index: usize, project: &str, nav: &[String]) -> Page {
    let mut b = Builder::new();
    let pad = 16.0;
    let content_w = MOBILE_W - pad * 2.0;

    // 状态栏
    b.add("rect", 0.0, 0.0, MOBILE_W, 44.0, "")
        .style(|n| { n.fill = "#ffffff".into(); n.stroke = "#ffffff".into(); n.radius = 0.0; });
    b.add("text", 20.0, 14.0, 60.0, 16.0, "9:41")
        .style(|n| { n.font_size = 12.0; n.font_weight = 600.0; });
    b.add("rect", MOBILE_W - 44.0, 16.0, 22.0, 11.0, "")
        .style(|n| { n.fill = "#dfe5f2".into(); n.stroke = "#dfe5f2".into(); n.radius = 3.0; });

    // 标题栏
    b.add("rect", 0.0, 44.0, MOBILE_W, 44.0, "")
        .style(|n| { n.fill = "#ffffff".into(); n.stroke = "#eef1f6".into(); n.radius = 0.0; });
    b.add("text", pad, 55.0, MOBILE_W - pad * 2.0, 22.0, name)
        .style(|n| { n.font_size = 16.0; n.font_weight = 700.0; n.align = "center".into(); });

    // 主卡
    b.add("rect", pad, 108.0, content_w, 116.0, "")
        .style(|n| { n.fill = "#5b8cff".into(); n.stroke = "#5b8cff".into(); n.radius = 14.0; });
    b.add("text", pad + 20.0, 128.0, content_w - 40.0, 24.0, project)
        .style(|n| { n.font_size = 15.0; n.font_weight = 700.0; n.color = "#ffffff".into(); });
    b.add("text", pad + 20.0, 158.0, content_w - 40.0, 20.0, &format!("第 {} 屏 · 手机线框", index + 1))
        .style(|n| { n.font_size = 12.0; n.color = "#e6edff".into(); });
    b.add("rect", pad + 20.0, 184.0, 96.0, 28.0, "开始")
        .style(|n| {
            n.fill = "#ffffff".into(); n.stroke = "#ffffff".into(); n.radius = 14.0;
            n.font_size = 12.0; n.font_weight = 600.0; n.color = "#3f6fd8".into(); n.align = "center".into();
        });

    // 列表卡片
    for i in 0..3 {
        let y = 244.0 + i as f64 * 92.0;
        b.add("rect", pad, y, content_w, 80.0, "")
            .style(|n| { n.radius = 12.0; });
        b.add("rect", pad + 14.0, y + 18.0, 44.0, 44.0, "")
            .style(|n| { n.fill = "#eef2fb".into(); n.stroke = "#eef2fb".into(); n.radius = 10.0; });
        b.add("text", pad + 70.0, y + 20.0, content_w - 100.0, 20.0, &format!("条目 {}-{}", index + 1, i + 1))
            .style(|n| { n.font_size = 14.0; n.font_weight = 600.0; });
        b.add("text", pad + 70.0, y + 44.0, content_w - 100.0, 18.0, "点击进入详情")
            .style(|n| { n.font_size = 12.0; n.color = "#8b94a7".into(); });
    }

    // 底部导航：与规划出的页面清单一致；单页 / 无 tab 时不画
    add_bottom_nav(&mut b, nav, name);

    Page {
        id: format!("p{}", index + 1),
        name: name.to_string(),
        width: MOBILE_W,
        height: MOBILE_H,
        background: "#f5f6f8".to_string(),
        overlay: Overlay::default(),
        nodes: b.nodes,
    }
}

/// 把手机线框整体缩放成目标画板尺寸（小程序 / uni-app 使用 750rpx 标准视图）。
/// 所有几何与字号等比缩放，保证节点仍落在画板内。
/// 小程序 / uni-app 的顶部胶囊按钮：状态栏 + 导航栏右上角保留真实胶囊位置，
/// 原型/UI 生成时不能把标题和操作压到这块区域上。
fn add_mini_capsule(page: &mut Page) {
    let w = 174.0;
    let h = 64.0;
    let x = page.width - w - 14.0;
    let y = 94.0;
    page.nodes.push(Node {
        id: "mini-capsule".into(),
        kind: "rect".into(),
        x,
        y,
        w,
        h,
        fill: "#ffffff".into(),
        stroke: "#dfe3ea".into(),
        radius: h / 2.0,
        ..Default::default()
    });
    page.nodes.push(Node {
        id: "mini-capsule-text".into(),
        kind: "text".into(),
        x,
        y: y + 18.0,
        w,
        h: 26.0,
        text: "···  ◉".into(),
        font_size: 22.0,
        font_weight: 600.0,
        align: "center".into(),
        color: "#1a1f2b".into(),
        ..Default::default()
    });
}

fn scale_page(page: &mut Page, width: f64, height: f64) {
    let sx = width / MOBILE_W;
    let sy = height / MOBILE_H;
    let r = |v: f64| (v * 100.0).round() / 100.0;
    for n in page.nodes.iter_mut() {
        n.x = r(n.x * sx);
        n.y = r(n.y * sy);
        n.w = r(n.w * sx);
        n.h = r(n.h * sy);
        n.font_size = r(n.font_size * sx);
        n.radius = r(n.radius * sx);
    }
    page.width = width;
    page.height = height;
}

/// 读取/迁移：能解析且版本正确就直接用，否则按已有页面名重建。
pub fn normalize(raw: Option<&str>, project: &str, ui: &str, fallback_pages: &[String]) -> Canvas {
    if let Some(text) = raw {
        if let Ok(mut c) = serde_json::from_str::<Canvas>(text) {
            // v4 = 当前版本；v3 = 有布局字段但没有状态/覆盖层；v2 = 连布局字段都没有。
            // 三者都由 serde 默认值补齐，读入时统一升到 v4。
            if (2..=SCHEMA_VERSION).contains(&c.version) && !c.pages.is_empty() {
                // 组合/嵌套可能因为手工改文件或旧版本残留出现悬空父级，读入时统一修好
                for p in c.pages.iter_mut() {
                    repair_tree(p);
                }
                // 页面被删过之后可能有指向不存在页面的跳转，一并清掉
                repair_links(&mut c);
                // v2 / v3 → v4 是非破坏迁移：新增字段由 serde 默认值补齐（状态为空、覆盖层关闭），
                // 只把版本号升上去，绝不重建或改写任何几何数据。
                c.version = SCHEMA_VERSION;
                return c;
            }
            // 旧版描述式画布：保留页面名，重建为可编辑线框
            if !c.pages.is_empty() {
                let names: Vec<String> = c
                    .pages
                    .iter()
                    .map(|p| if p.name.is_empty() { "页面".to_string() } else { p.name.clone() })
                    .collect();
                let mut rebuilt = default_canvas(project, ui, &names);
                rebuilt.project = project.to_string();
                return rebuilt;
            }
        } else if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
            // 连结构都对不上，尽量从 pages[].name 里抢救页面名
            if let Some(arr) = v.get("pages").and_then(|p| p.as_array()) {
                let names: Vec<String> = arr
                    .iter()
                    .filter_map(|p| p.get("name").and_then(|n| n.as_str()).map(str::to_string))
                    .collect();
                if !names.is_empty() {
                    return default_canvas(project, ui, &names);
                }
            }
        }
    }
    default_canvas(project, ui, fallback_pages)
}

// ---------------- 导出成品原型 ----------------

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn justify(align: &str) -> &'static str {
    match align {
        "center" => "center",
        "right" => "flex-end",
        _ => "flex-start",
    }
}

fn align_items(valign: &str) -> &'static str {
    match valign {
        "top" => "flex-start",
        "bottom" => "flex-end",
        _ => "center",
    }
}

fn justify_value(v: &str) -> &'static str {
    match v {
        "center" => "center",
        "end" => "flex-end",
        "between" => "space-between",
        "around" => "space-around",
        _ => "flex-start",
    }
}

fn align_value(v: &str) -> &'static str {
    match v {
        "center" => "center",
        "end" => "flex-end",
        "stretch" => "stretch",
        _ => "flex-start",
    }
}

/// 几何部分：父级是自由布局时按 x/y 绝对定位；父级是 Flex 容器时交给浏览器排布，
/// 主轴尺寸由 grow 决定、交叉轴尺寸由「有效对齐」决定，此时**不再输出 x/y**。
///
/// 有效对齐 = 自身 alignSelf（非空）覆盖父级 align。拉伸时故意不输出交叉轴尺寸，
/// 否则写死的宽/高会盖掉 align-items:stretch，容器的「拉伸填充」就形同虚设。
fn geometry_style(n: &Node, parent: Option<&Node>) -> String {
    let parent_mode = parent.map(|p| p.layout.mode.as_str()).unwrap_or(LAYOUT_NONE);
    if !is_flex_mode(parent_mode) {
        return format!(
            "position:absolute;left:{}px;top:{}px;width:{}px;height:{}px;",
            n.x, n.y, n.w, n.h
        );
    }
    let row = parent_mode == LAYOUT_ROW;
    let mut s = String::from("position:relative;");
    if n.grow > 0.0 {
        // flex-basis 归零，剩余空间按 grow 分配；min-* 防止内容撑破容器
        s.push_str(&format!("flex:{} 1 0%;", n.grow));
        s.push_str(if row { "min-width:0;" } else { "min-height:0;" });
    } else {
        s.push_str("flex:0 0 auto;");
    }
    if !n.align_self.is_empty() {
        s.push_str(&format!("align-self:{};", align_value(&n.align_self)));
    }
    let eff_align = if n.align_self.is_empty() {
        parent.map(|p| p.layout.align.as_str()).unwrap_or("start")
    } else {
        n.align_self.as_str()
    };
    let stretch = eff_align == "stretch";
    if row {
        if n.grow <= 0.0 {
            s.push_str(&format!("width:{}px;", n.w));
        }
        if !stretch {
            s.push_str(&format!("height:{}px;", n.h));
        }
    } else {
        if n.grow <= 0.0 {
            s.push_str(&format!("height:{}px;", n.h));
        }
        if !stretch {
            s.push_str(&format!("width:{}px;", n.w));
        }
    }
    s
}

/// 本节点作为容器时的 Flex 声明
fn layout_style(l: &Layout) -> String {
    if !is_flex_mode(&l.mode) {
        return String::new();
    }
    let mut s = format!(
        "display:flex;flex-direction:{};gap:{}px;padding:{}px {}px {}px {}px;justify-content:{};align-items:{};",
        flex_direction(&l.mode),
        l.gap,
        l.pad_t,
        l.pad_r,
        l.pad_b,
        l.pad_l,
        justify_value(&l.justify),
        align_value(&l.align)
    );
    if l.wrap {
        s.push_str("flex-wrap:wrap;");
    }
    s
}

fn node_style(n: &Node, parent: Option<&Node>, has_kids: bool) -> String {
    let mut s = geometry_style(n, parent);
    // 禁用态直接把系数烘焙进内联样式（不用伪类：它是静态属性，不是鼠标态）
    let op = if n.states.disabled {
        n.opacity * DISABLED_OPACITY
    } else {
        n.opacity
    };
    s.push_str(&format!("opacity:{};box-sizing:border-box;", op));
    if n.states.disabled {
        // pointer-events 关掉点击，cursor 只是视觉提示
        s.push_str("cursor:not-allowed;pointer-events:none;");
    }
    // 有子元素时文字不落在容器上（与 render_nodes 的处理一致），避免和子元素争抢布局
    let text_here = !has_kids && !n.text.is_empty();
    match n.kind.as_str() {
        "text" => {
            s.push_str(&format!(
                "color:{};font-size:{}px;font-weight:{};text-align:{};display:flex;align-items:{};justify-content:{};white-space:pre-wrap;line-height:1.5;",
                n.color,
                n.font_size,
                n.font_weight,
                n.align,
                align_items(&n.valign),
                justify(&n.align)
            ));
        }
        "divider" => {
            s.push_str(&format!("background:{};", n.stroke));
        }
        "image" => {
            s.push_str(&format!(
                "background:{};border:1px dashed {};border-radius:{}px;display:flex;align-items:center;justify-content:center;color:#9aa4b8;font-size:12px;",
                n.fill, n.stroke, n.radius
            ));
        }
        "input" => {
            s.push_str(&format!(
                "background:{};border:1px solid {};border-radius:{}px;color:{};font-size:{}px;display:flex;align-items:center;padding:0 12px;",
                n.fill, n.stroke, n.radius, n.color, n.font_size
            ));
        }
        "button" => {
            s.push_str(&format!(
                "background:{};border:1px solid {};border-radius:{}px;color:{};font-size:{}px;font-weight:{};display:flex;align-items:center;justify-content:center;",
                n.fill, n.stroke, n.radius, n.color, n.font_size, n.font_weight
            ));
        }
        // 组合：纯容器，自身不绘制任何外观，只通过内部子元素体现
        "group" => {
            s.push_str("background:transparent;border:0;");
        }
        // rect 及未知类型：纯容器
        _ => {
            s.push_str(&format!(
                "background:{};border:1px solid {};border-radius:{}px;",
                n.fill, n.stroke, n.radius
            ));
            if text_here {
                s.push_str(&format!(
                    "color:{};font-size:{}px;font-weight:{};display:flex;align-items:center;justify-content:{};",
                    n.color,
                    n.font_size,
                    n.font_weight,
                    justify(&n.align)
                ));
            }
        }
    }
    // 容器布局声明必须放在外观之后，否则按钮/输入框的 display:flex 会被覆盖
    s.push_str(&layout_style(&n.layout));
    s
}

/// 节点状态 → 伪类声明的属性清单。
///
/// 节点自身是内联样式，内联优先级高于任何选择器，所以这里必须全部带 `!important`，
/// 否则悬停/按下状态在导出后根本不会生效（这是最容易踩的坑）。
fn patch_decls(p: &StatePatch, kind: &str) -> String {
    let mut d = String::new();
    if !p.fill.is_empty() {
        d.push_str(&format!("background:{} !important;", p.fill));
    }
    if !p.stroke.is_empty() {
        if kind == "divider" {
            // 分割线没有边框，线条本身就是背景
            d.push_str(&format!("background:{} !important;", p.stroke));
        } else {
            d.push_str(&format!("border-color:{} !important;", p.stroke));
        }
    }
    if !p.color.is_empty() {
        d.push_str(&format!("color:{} !important;", p.color));
    }
    if let Some(o) = p.opacity {
        d.push_str(&format!("opacity:{} !important;", o));
    }
    d
}

/// 全量状态样式表：每个带 hover / active 补丁的节点一条规则
fn state_css(canvas: &Canvas) -> String {
    let mut out = String::new();
    for p in &canvas.pages {
        for n in &p.nodes {
            let pairs = [
                (":hover", n.states.hover.as_ref()),
                (":active", n.states.active.as_ref()),
            ];
            for (pseudo, patch) in pairs {
                let Some(pt) = patch else { continue };
                if pt.is_blank() {
                    continue;
                }
                let decls = patch_decls(pt, &n.kind);
                if decls.is_empty() {
                    continue;
                }
                // id 只允许出现在属性选择器里，去掉可能破坏选择器的字符
                let safe: String = n.id.chars().filter(|c| *c != '"' && *c != '\\').collect();
                out.push_str(&format!(".n[data-id=\"{}\"]{}{{{}}}\n", safe, pseudo, decls));
            }
        }
    }
    out
}

const EXPORT_CSS: &str = r#"
*{box-sizing:border-box;margin:0;padding:0}
html,body{background:#eef1f6;color:#1a1f2b;font-family:-apple-system,BlinkMacSystemFont,"PingFang SC","Microsoft YaHei",system-ui,sans-serif}
.bar{position:sticky;top:0;z-index:10;display:flex;gap:6px;align-items:center;padding:10px 18px;background:#fff;border-bottom:1px solid #e2e6ef}
.bar b{font-size:14px;margin-right:16px;letter-spacing:.02em}
.bar button{border:1px solid #e0e4ec;background:#fff;padding:6px 15px;border-radius:8px;font-size:13px;cursor:pointer;color:#5b6a85;font-family:inherit}
.bar button:hover{border-color:#b9c4d8;color:#33405a}
.bar button.on{background:#5b8cff;border-color:#5b8cff;color:#fff}
.bar #backBtn{color:#5b8cff;border-color:#cfdcff}
.bar #backBtn:hover{background:#f2f6ff}
.stage{position:relative;padding:28px;display:flex;justify-content:center;align-items:flex-start}
.frame{position:relative;overflow:hidden;border-radius:10px;box-shadow:0 12px 44px rgba(20,30,60,.14);display:none}
.frame.on{display:block;animation:fade .18s ease-out}
@keyframes fade{from{opacity:0;transform:translateY(4px)}to{opacity:1;transform:none}}
@keyframes pop{from{opacity:0;transform:scale(.97)}to{opacity:1;transform:none}}
.n{position:absolute}
[data-go]{cursor:pointer;transition:filter .12s ease}
[data-go]:hover{filter:brightness(.96)}
/* 覆盖层：不占顶部页签，浮在当前页之上；居中/贴顶/贴底靠 inset + margin auto 完成，
   不用 transform 居中，这样 fit() 的 zoom 缩放不会和位移打架 */
.backdrop{position:absolute;inset:0;background:rgba(18,26,45,.36);z-index:20;animation:fade .16s ease-out}
.frame.ov{position:absolute;inset:0;margin:auto;z-index:30;border-radius:14px;box-shadow:0 30px 90px rgba(15,25,55,.32)}
.frame.ov.on{animation:pop .16s ease-out}
.frame.ov.ov-top{inset:0;bottom:auto;top:28px;margin:0 auto}
.frame.ov.ov-bottom{inset:0;top:auto;bottom:28px;margin:0 auto}
.n.is-off{cursor:not-allowed;pointer-events:none}
"#;

/// 导出的页面切换脚本：支持点击 [data-go] 跳页、返回上一页、页签切换、以及覆盖层开关。
///
/// 两套历史：`stack` 管整页跳转，`ovOpen` 管叠在当前页上的覆盖层。
/// 返回键先关最上层的覆盖层，覆盖层清空后才回退整页——和真实产品的返回行为一致。
/// 页面 id 与覆盖层配置都由 serde_json 序列化后注入，避免手工拼接 JSON 的转义问题。
fn export_script(page_ids: &[String], overlays: &serde_json::Value) -> String {
    let ids = serde_json::to_string(page_ids).unwrap_or_else(|_| "[]".to_string());
    let ov = serde_json::to_string(overlays).unwrap_or_else(|_| "{}".to_string());
    format!(
        r#"(function(){{
  var IDS = {ids};
  var OV = {ov};
  var stack = [];      // 整页历史
  var ovOpen = [];     // 已打开的覆盖层（页面索引，按打开顺序叠放）
  var cur = 0;
  var frames = [].slice.call(document.querySelectorAll('.frame'));
  var tabs = [].slice.call(document.querySelectorAll('.bar [data-p]'));
  var backBtn = document.getElementById('backBtn');
  var backdrop = document.getElementById('backdrop');
  function isOv(i){{ return !!(OV[IDS[i]]); }}
  // 顶部页签按顺序映射到「非覆盖层页面」
  var norm = [];
  for (var q = 0; q < IDS.length; q++) {{ if (!isOv(q)) norm.push(q); }}
  function paint(){{
    for (var i = 0; i < frames.length; i++) {{
      var f = frames[i];
      var open = ovOpen.indexOf(i) >= 0;
      f.classList.toggle('on', i === cur || open);
      if (isOv(i)) f.style.zIndex = open ? String(30 + ovOpen.indexOf(i)) : '';
    }}
    var bd = false;
    for (var k = 0; k < ovOpen.length; k++) {{
      var c = OV[IDS[ovOpen[k]]];
      if (c && c.backdrop) bd = true;
    }}
    if (backdrop) backdrop.hidden = !bd;
    tabs.forEach(function(t){{ t.classList.toggle('on', Number(t.getAttribute('data-p')) === cur); }});
    if (backBtn) backBtn.hidden = (stack.length === 0 && ovOpen.length === 0);
  }}
  function go(id){{
    var i = IDS.indexOf(id);
    if (i < 0) return;
    if (isOv(i)) {{
      if (ovOpen.indexOf(i) < 0) {{ ovOpen.push(i); paint(); }}
      return;
    }}
    if (i === cur) {{ ovOpen.length = 0; paint(); return; }}
    stack.push(cur);
    ovOpen.length = 0;
    cur = i;
    paint();
    if (frames[i]) frames[i].scrollTop = 0;
  }}
  function back(){{
    if (ovOpen.length) {{ ovOpen.pop(); paint(); return; }}
    if (!stack.length) return;
    cur = stack.pop();
    paint();
  }}
  // 点遮罩：只关「可点遮罩关闭」的最上层
  function dismissTop(){{
    if (!ovOpen.length) return;
    var c = OV[IDS[ovOpen[ovOpen.length - 1]]];
    if (c && c.dismiss) {{ ovOpen.pop(); paint(); }}
  }}
  if (backdrop) backdrop.onclick = dismissTop;
  if (backBtn) backBtn.onclick = back;
  tabs.forEach(function(t){{
    t.onclick = function(){{
      stack.length = 0;
      ovOpen.length = 0;
      cur = Number(t.getAttribute('data-p'));
      paint();
    }};
  }});
  // 窗口比画板窄时整体缩小，避免导出后在小屏/分屏下被裁掉。
  // 只按普通页面算缩放基准：覆盖层通常更小，不该反过来把主页缩没。
  function fit(){{
    var maxW = 0, maxH = 0;
    frames.forEach(function(f, i){{
      if (isOv(i)) return;
      maxW = Math.max(maxW, parseFloat(f.style.width) || 0);
      maxH = Math.max(maxH, parseFloat(f.style.height) || 0);
    }});
    if (!maxW || !maxH) return;
    var stage = document.querySelector('.stage');
    var bar = document.querySelector('.bar');
    var availW = (stage ? stage.clientWidth : window.innerWidth) - 60;
    var availH = window.innerHeight - (bar ? bar.offsetHeight : 0) - 60;
    var s = Math.min(1, availW / maxW, availH / maxH);
    if (!(s > 0)) s = 1;
    frames.forEach(function(f){{ f.style.zoom = s; }});
  }}
  window.addEventListener('resize', fit);
  document.addEventListener('click', function(e){{
    var el = e.target && e.target.closest ? e.target.closest('[data-go]') : null;
    if (!el) return;
    var v = el.getAttribute('data-go');
    if (v === '{LINK_BACK}') back(); else go(v);
  }});
  // 键盘：← 返回（先关覆盖层），数字键切普通页面（演示时方便）
  document.addEventListener('keydown', function(e){{
    if (e.key === 'ArrowLeft' || e.key === 'Backspace') {{
      if (stack.length || ovOpen.length) {{ e.preventDefault(); back(); }}
      return;
    }}
    var n = parseInt(e.key, 10);
    if (isNaN(n) || n < 1 || n > norm.length) return;
    stack.length = 0;
    ovOpen.length = 0;
    cur = norm[n - 1];
    paint();
  }});
  paint();
  fit();
}})();"#
    )
}


/// 递归渲染某一父节点下的所有子节点（parent 为空表示页面本身）。
///
/// 子元素在导出结果里是**真正嵌套**的 div：父级已是绝对定位容器，子级的 x/y 相对父级，
/// 于是浏览器自动帮我们完成坐标累加，组合整体移动/缩放都不需要重算子孙坐标。
/// 节点的可点击标记。空 linkTo 不输出，避免每行都带无用属性；
/// 禁用节点即使配了跳转也不输出，否则「禁用」在导出后还能点，等于没禁用。
fn link_attr(n: &Node) -> String {
    if n.link_to.is_empty() || n.states.disabled {
        String::new()
    } else {
        format!(" data-go=\"{}\"", esc(&n.link_to))
    }
}

fn render_nodes(out: &mut String, nodes: &[Node], parent: &str, parent_node: Option<&Node>, depth: usize) {
    if depth > 32 {
        return; // 防御异常深度，避免构造出畸形数据后无限递归
    }
    for n in nodes {
        if n.parent_id.as_str() != parent || n.hidden {
            continue;
        }
        let has_kids = nodes.iter().any(|k| k.parent_id == n.id);
        let go = link_attr(n);
        let style = node_style(n, parent_node, has_kids);
        // data-id 有两个用处：状态伪类选择器的锚点，以及排查导出结果时的定位线索
        let cls = if n.states.disabled { "n is-off" } else { "n" };
        let id_attr = format!(" data-id=\"{}\"", esc(&n.id));
        if has_kids {
            // 有子元素的容器只负责定位与裁剪，文字交给子文本节点，避免与子元素争抢布局
            out.push_str(&format!("<div class=\"{}\"{} {} style=\"{}\">\n", cls, id_attr, go, style));
            render_nodes(out, nodes, &n.id, Some(n), depth + 1);
            out.push_str("</div>\n");
        } else {
            out.push_str(&format!(
                "<div class=\"{}\"{} {} style=\"{}\">{}</div>\n",
                cls,
                id_attr,
                go,
                style,
                esc(&n.text)
            ));
        }
    }
}

/// 清理失效的跳转目标：指向已删除页面的 linkTo 一律清空，避免导出后点了没反应。
/// 保留 `@back`。顺带把指向自己的页面自环也去掉（点了等于没点）。
fn repair_links(canvas: &mut Canvas) {
    use std::collections::HashSet;
    let page_ids: HashSet<String> = canvas.pages.iter().map(|p| p.id.clone()).collect();
    for p in canvas.pages.iter_mut() {
        let self_id = p.id.clone();
        for n in p.nodes.iter_mut() {
            if n.link_to.is_empty() {
                continue;
            }
            if n.link_to == LINK_BACK {
                continue;
            }
            if n.link_to == self_id || !page_ids.contains(&n.link_to) {
                n.link_to.clear();
            }
        }
    }
}

/// 修复父级引用：指向不存在的父、指向自己、或成环的节点一律提升为页面根节点。
/// 否则这些节点在按 parentId 建树时会整棵消失（编辑器和导出都看不到）。
fn repair_tree(page: &mut Page) {
    use std::collections::{HashMap, HashSet};
    let ids: HashSet<&str> = page.nodes.iter().map(|n| n.id.as_str()).collect();

    let mut fixes: Vec<(usize, String)> = Vec::new();
    for (i, n) in page.nodes.iter().enumerate() {
        if n.parent_id.is_empty() {
            continue;
        }
        if n.parent_id == n.id || !ids.contains(n.parent_id.as_str()) {
            fixes.push((i, String::new()));
        }
    }
    for (i, v) in fixes {
        page.nodes[i].parent_id = v;
    }

    // 成环检测：沿父链向上走，若回到自己说明成环
    let up: HashMap<String, String> = page
        .nodes
        .iter()
        .map(|n| (n.id.clone(), n.parent_id.clone()))
        .collect();
    let mut cycles: Vec<(usize, String)> = Vec::new();
    for (i, n) in page.nodes.iter().enumerate() {
        if n.parent_id.is_empty() {
            continue;
        }
        let mut cur = n.parent_id.clone();
        let mut steps = 0;
        while !cur.is_empty() && steps < 64 {
            if cur == n.id {
                cycles.push((i, String::new()));
                break;
            }
            cur = up.get(&cur).cloned().unwrap_or_default();
            steps += 1;
        }
    }
    for (i, v) in cycles {
        page.nodes[i].parent_id = v;
    }
}

/// 覆盖层位置 → CSS 类名
fn ov_class(pos: &str) -> &'static str {
    match pos {
        "top" => "ov-top",
        "bottom" => "ov-bottom",
        _ => "ov-center",
    }
}

/// 把画布渲染成可独立打开的原型 HTML（每页一个画板 + 顶部页面切换）
pub fn export_html(canvas: &Canvas) -> String {
    let mut out = String::new();
    out.push_str("<!doctype html>\n<html lang=\"zh-CN\">\n<head>\n<meta charset=\"utf-8\" />\n");
    out.push_str(&format!("<title>{} · 原型</title>\n", esc(&canvas.project)));
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n<style>");
    out.push_str(EXPORT_CSS);
    // 悬停 / 按下状态是伪类驱动的，只能放在样式表里（并带 !important 压内联样式）
    out.push_str(&state_css(canvas));
    out.push_str("</style>\n</head>\n<body>\n");

    // 初始可见页：第一个「非覆盖层」页面。
    // 全是覆盖层时退化为第一页并把它按普通页处理，否则打开导出文件会是一片空白。
    let first_normal_opt = canvas.pages.iter().position(|p| !p.overlay.enabled);
    let all_overlay = first_normal_opt.is_none();
    let first_normal = first_normal_opt.unwrap_or(0);
    // 该页是否真的按覆盖层渲染
    let as_overlay = |i: usize, p: &Page| p.overlay.enabled && !(all_overlay && i == 0);

    // 顶部页面切换：覆盖层不占页签；这是工作台预览外壳，不属于产品 UI
    out.push_str("<div class=\"bar\" data-forge-chrome=\"1\" title=\"原型预览切换（仅工作台预览用，不是产品界面）\">");
    out.push_str(&format!("<b>{}</b>", esc(&canvas.project)));
    out.push_str("<button id=\"backBtn\" hidden>← 返回</button>");
    for (i, p) in canvas.pages.iter().enumerate() {
        if as_overlay(i, p) {
            continue;
        }
        out.push_str(&format!(
            "<button class=\"{}\" data-p=\"{}\">{}</button>",
            if i == first_normal { "on" } else { "" },
            i,
            esc(&p.name)
        ));
    }
    out.push_str("</div>\n<div class=\"stage\">\n<div class=\"backdrop\" id=\"backdrop\" hidden></div>\n");

    for (i, p) in canvas.pages.iter().enumerate() {
        let cls = if as_overlay(i, p) {
            format!("frame ov {}", ov_class(&p.overlay.position))
        } else if i == first_normal {
            "frame on".to_string()
        } else {
            "frame".to_string()
        };
        // data-page 让「逐页重做」的模型能按页面名精确定位容器，不用猜第几个 frame
        out.push_str(&format!(
            "<div class=\"{}\" id=\"frame-{}\" data-page=\"{}\" style=\"width:{}px;height:{}px;background:{}\">\n",
            cls, i, esc(&p.name), p.width, p.height, p.background
        ));
        render_nodes(&mut out, &p.nodes, "", None, 0);
        out.push_str("</div>\n");
    }
    out.push_str("</div>\n<script>\n");
    let ids: Vec<String> = canvas.pages.iter().map(|p| p.id.clone()).collect();
    let mut ovmap = serde_json::Map::new();
    for (i, p) in canvas.pages.iter().enumerate() {
        if as_overlay(i, p) {
            ovmap.insert(
                p.id.clone(),
                serde_json::json!({ "backdrop": p.overlay.backdrop, "dismiss": p.overlay.dismiss }),
            );
        }
    }
    out.push_str(&export_script(&ids, &serde_json::Value::Object(ovmap)));
    out.push_str("\n</script>\n</body>\n</html>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_canvas_has_editable_absolute_nodes() {
        let c = default_canvas("电商后台", "antd", &["首页".into(), "订单".into()]);
        assert_eq!(c.version, SCHEMA_VERSION);
        assert_eq!(c.pages.len(), 2);
        let p = &c.pages[0];
        assert_eq!(p.name, "首页");
        assert_eq!(p.width, PAGE_W);
        assert!(!p.nodes.is_empty());
        // 每个节点都必须有真实尺寸与唯一 id，否则无法在编辑器里选中/拖动
        for n in &p.nodes {
            assert!(!n.id.is_empty());
            assert!(n.w > 0.0 && n.h > 0.0, "节点 {} 尺寸无效", n.id);
        }
        let ids: std::collections::HashSet<&str> = p.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids.len(), p.nodes.len(), "节点 id 必须唯一");
        // 至少要有一个文本节点承载页面名
        assert!(p.nodes.iter().any(|n| n.kind == "text" && n.text == "首页"));
    }

    #[test]
    fn empty_pages_falls_back_to_one_page() {
        let c = default_canvas("p", "none", &[]);
        assert_eq!(c.pages.len(), 1);
        assert_eq!(c.pages[0].name, "首页");
    }

    #[test]
    fn mobile_kinds_get_phone_sized_canvas() {
        let cases = [
            ("mobile", MOBILE_W, MOBILE_H),
            ("miniprogram", MINI_W, MINI_H),
            ("uniapp", MINI_W, MINI_H),
        ];
        for (kind, w, h) in cases {
            let plan = crate::architect::from_pages(&["首页".into()]);
            let c = default_canvas_for_plan(kind, "移动应用", "vant", &plan, "");
            let p = &c.pages[0];
            assert_eq!((p.width, p.height), (w, h), "{} 应该是手机画板", kind);
            // 手机线框不能画到画板外，否则导出后一半内容看不见
            for n in &p.nodes {
                assert!(n.x >= 0.0 && n.y >= 0.0, "节点 {} 越界", n.id);
                assert!(n.x + n.w <= w + 0.5, "节点 {} 横向越界", n.id);
                assert!(n.y + n.h <= h + 0.5, "节点 {} 纵向越界", n.id);
            }
            let html = export_html(&c);
            assert!(html.contains(&format!("width:{}px", w)));
            let has_capsule = p.nodes.iter().any(|n| n.id == "mini-capsule");
            assert_eq!(has_capsule, kind != "mobile", "{} 胶囊按钮只应出现在小程序 / uni-app", kind);
            if kind != "mobile" {
                let cap = p.nodes.iter().find(|n| n.id == "mini-capsule").unwrap();
                assert!(cap.x + cap.w <= w + 0.5, "胶囊不能画出画板");
                assert!(cap.y >= 85.0, "胶囊要位于状态栏下方");
            }
        }
        // 小程序 / uni-app 固定 750rpx 标准视图
        assert_eq!(MINI_W, 750.0);
        // 桌面类型保持原样
        let pc = default_canvas_for_plan("pc", "后台", "antd", &crate::architect::from_pages(&[]), "");
        assert_eq!(pc.pages[0].width, PAGE_W);
    }

    #[test]
    fn mobile_nav_follows_plan_and_hides_for_single_page_or_no_tab() {
        let plan = crate::architect::ArchPlan {
            pages: vec![
                PlanPage { name: "待办首页".into(), blocks: vec!["概览".into()], ..Default::default() },
                PlanPage { name: "待办清单".into(), blocks: vec!["列表".into()], ..Default::default() },
            ],
            ..Default::default()
        };
        let nav_texts = |page: &Page| -> Vec<String> {
            page.nodes
                .iter()
                .filter(|n| n.kind == "text" && (n.y - (MOBILE_H - 48.0)).abs() < 0.5)
                .map(|n| n.text.clone())
                .collect()
        };

        // 多页：底部导航就是规划出的页面名，不再写死「首页/分类/消息/我的」
        let c = default_canvas_for_plan("mobile", "测试", "antd-mobile", &plan, "");
        assert_eq!(nav_texts(&c.pages[0]), vec!["待办首页".to_string(), "待办清单".to_string()]);
        assert!(!nav_texts(&c.pages[0]).iter().any(|t| t == "分类" || t == "消息" || t == "我的"));

        // 用户明确无 tab：即使规划出多页也不画底部导航
        let no_tab = default_canvas_for_plan("mobile", "测试", "antd-mobile", &plan, "单页项目，无tab");
        assert!(nav_texts(&no_tab.pages[0]).is_empty(), "无 tab 的成品不该有底部导航");

        // 单页：不画底部导航
        let single_plan = crate::architect::from_pages(&["首页".into()]);
        let single = default_canvas_for_plan("mobile", "测试", "antd-mobile", &single_plan, "");
        assert!(nav_texts(&single.pages[0]).is_empty());
    }

    #[test]
    fn minigame_canvas_follows_orientation_and_stays_in_bounds() {
        let plan = crate::architect::ArchPlan {
            pages: vec![
                PlanPage { name: "开始界面".into(), blocks: vec!["标题".into(), "开始按钮".into()], ..Default::default() },
                PlanPage { name: "核心玩法".into(), blocks: vec!["HUD".into(), "可玩区".into()], ..Default::default() },
            ],
            ..Default::default()
        };
        for (orientation, w, h) in [("landscape", 960.0, 540.0), ("portrait", 540.0, 960.0)] {
            let c = default_canvas_for_plan_oriented("minigame", "小游戏", "none", &plan, "", orientation);
            assert_eq!(c.pages.len(), 2);
            for p in &c.pages {
                assert_eq!((p.width, p.height), (w, h), "{} 画板尺寸不对", orientation);
                for n in &p.nodes {
                    assert!(n.x >= 0.0 && n.y >= 0.0, "节点 {} 越界", n.id);
                    assert!(n.x + n.w <= w + 0.5, "节点 {} 横向越界", n.id);
                    assert!(n.y + n.h <= h + 0.5, "节点 {} 纵向越界", n.id);
                }
            }
            let html = export_html(&c);
            assert!(html.contains(&format!("width:{}px", w)));
            assert!(html.contains(&format!("height:{}px", h)));
        }
        // 未知方向回落到默认横屏
        let d = default_canvas_for_plan_oriented("minigame", "小游戏", "none", &plan, "", "");
        assert_eq!((d.pages[0].width, d.pages[0].height), (960.0, 540.0));
    }

    #[test]
    fn legacy_descriptive_canvas_is_migrated() {
        // 旧格式：只有描述、没有坐标
        let legacy = r#"{"project":"demo","ui":"antd","pages":[
            {"id":"p0","name":"首页","nodes":[{"type":"header","label":"首页"}]},
            {"id":"p1","name":"列表","nodes":[]}
        ]}"#;
        let c = normalize(Some(legacy), "demo", "antd", &[]);
        assert_eq!(c.version, SCHEMA_VERSION);
        assert_eq!(c.pages.len(), 2);
        assert_eq!(c.pages[0].name, "首页");
        assert_eq!(c.pages[1].name, "列表");
        assert!(c.pages[0].nodes.iter().all(|n| n.w > 0.0 && n.h > 0.0));
    }

    #[test]
    fn valid_v2_canvas_is_kept_as_is() {
        let c = default_canvas("demo", "none", &["A".into()]);
        let text = serde_json::to_string(&c).unwrap();
        let back = normalize(Some(&text), "other", "none", &[]);
        assert_eq!(back.project, "demo");
        assert_eq!(back.pages.len(), 1);
        assert_eq!(back.pages[0].nodes.len(), c.pages[0].nodes.len());
    }

    #[test]
    fn broken_json_falls_back_to_default() {
        let c = normalize(Some("not json at all"), "demo", "none", &["首页".into()]);
        assert_eq!(c.version, SCHEMA_VERSION);
        assert_eq!(c.pages.len(), 1);
    }

    #[test]
    fn export_html_contains_pages_and_escapes_text() {
        let mut c = default_canvas("电商后台 <b>", "none", &["首页".into(), "订单".into()]);
        c.pages[0].nodes.push(Node {
            id: "x1".into(),
            kind: "text".into(),
            x: 10.0,
            y: 10.0,
            w: 100.0,
            h: 20.0,
            text: "<script>alert(1)</script>".into(),
            ..Default::default()
        });
        c.pages[0].nodes.push(Node {
            id: "x2".into(),
            kind: "rect".into(),
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            hidden: true,
            ..Default::default()
        });

        let html = export_html(&c);
        assert!(html.starts_with("<!doctype html>"));
        // 页面名进导航，同时给逐页任务留定位锚点
        assert!(html.contains("首页") && html.contains("订单"));
        assert!(html.contains("data-page=\"首页\""));
        assert!(html.contains("data-page=\"订单\""));
        // 文本必须被转义，不能注入脚本
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!html.contains("<script>alert(1)</script>"));
        // 标题也要转义
        assert!(html.contains("电商后台 &lt;b&gt;"));
        // 隐藏节点不导出
        assert!(!html.contains("id=\"x2\""));
        // 每页一个 frame
        assert_eq!(html.matches("class=\"frame").count(), 2);
    }

    #[test]
    fn grouped_children_are_exported_nested() {
        let mut c = default_canvas("g", "none", &["首页".into()]);
        c.pages[0].nodes.clear();
        // 两个子元素 + 一个包裹它们的组合
        c.pages[0].nodes.push(Node {
            id: "g1".into(),
            kind: "group".into(),
            x: 100.0,
            y: 50.0,
            w: 300.0,
            h: 120.0,
            ..Default::default()
        });
        c.pages[0].nodes.push(Node {
            id: "c1".into(),
            kind: "text".into(),
            parent_id: "g1".into(),
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 20.0,
            text: "子元素".into(),
            ..Default::default()
        });
        c.pages[0].nodes.push(Node {
            id: "c2".into(),
            kind: "rect".into(),
            parent_id: "g1".into(),
            x: 10.0,
            y: 40.0,
            w: 80.0,
            h: 40.0,
            ..Default::default()
        });

        let html = export_html(&c);
        // 组合本身是透明容器
        assert!(html.contains("background:transparent;border:0;"));
        // 子元素必须出现在组合内部（同一层 div 里嵌套），而不是页面上平铺
        let g_start = html.find("left:100px;top:50px").expect("组合应被导出");
        let c1 = html.find("子元素").expect("子元素应被导出");
        assert!(c1 > g_start, "子元素必须位于组合之后（嵌套在其内部）");
        // 一段 group 的 div 在子元素之后闭合
        let tail = &html[c1..];
        assert!(tail.find("</div>").is_some());
        // 组合不应把子元素重复导出成页面级节点
        assert_eq!(html.matches("子元素").count(), 1);
    }

    #[test]
    fn orphan_and_cyclic_parents_are_repaired() {
        let raw = r##"{"version":2,"project":"p","ui":"none","pages":[{"id":"p1","name":"首页","width":1280,"height":800,
            "background":"#fff","nodes":[
              {"id":"a","type":"rect","x":0,"y":0,"w":10,"h":10,"parentId":"missing"},
              {"id":"b","type":"rect","x":0,"y":0,"w":10,"h":10,"parentId":"b"},
              {"id":"c","type":"group","x":0,"y":0,"w":10,"h":10,"parentId":"d"},
              {"id":"d","type":"group","x":0,"y":0,"w":10,"h":10,"parentId":"c"},
              {"id":"e","type":"rect","x":0,"y":0,"w":10,"h":10,"parentId":"c"}
            ]}]}"##;
        let c = normalize(Some(raw), "p", "none", &[]);
        let nodes = &c.pages[0].nodes;
        let by_id = |id: &str| nodes.iter().find(|n| n.id == id).unwrap();
        // 悬空父级 / 指向自己 → 提升为根
        assert!(by_id("a").parent_id.is_empty());
        assert!(by_id("b").parent_id.is_empty());
        // 互相指向的环 → 至少断开一侧，且 e 不会因此丢失
        assert!(by_id("c").parent_id.is_empty() || by_id("d").parent_id.is_empty());
        // 所有节点在导出里都必须可见（不能因父级成环而整棵消失）
        let html = export_html(&c);
        assert_eq!(html.matches("class=\"n\"").count(), 5, "5 个节点都应被导出");
        assert_eq!(nodes.len(), 5);
    }

    #[test]
    fn hidden_group_hides_whole_subtree() {
        let mut c = default_canvas("g", "none", &["首页".into()]);
        c.pages[0].nodes.clear();
        c.pages[0].nodes.push(Node {
            id: "g1".into(),
            kind: "group".into(),
            w: 100.0,
            h: 100.0,
            hidden: true,
            ..Default::default()
        });
        c.pages[0].nodes.push(Node {
            id: "c1".into(),
            kind: "text".into(),
            parent_id: "g1".into(),
            w: 50.0,
            h: 20.0,
            text: "不该出现".into(),
            ..Default::default()
        });
        let html = export_html(&c);
        assert!(!html.contains("不该出现"));
    }

    #[test]
    fn links_are_exported_as_clickable_targets() {
        let mut c = default_canvas("l", "none", &["首页".into(), "详情".into()]);
        c.pages[0].nodes.clear();
        c.pages[0].nodes.push(Node {
            id: "btn1".into(),
            kind: "button".into(),
            w: 120.0,
            h: 40.0,
            text: "去详情".into(),
            link_to: "p2".into(), // 指向第二页
            ..Default::default()
        });
        c.pages[0].nodes.push(Node {
            id: "btn2".into(),
            kind: "button".into(),
            w: 120.0,
            h: 40.0,
            text: "返回".into(),
            link_to: LINK_BACK.into(),
            ..Default::default()
        });
        c.pages[0].nodes.push(Node {
            id: "btn3".into(),
            kind: "button".into(),
            w: 120.0,
            h: 40.0,
            text: "没链接".into(),
            ..Default::default()
        });

        let html = export_html(&c);
        assert!(html.contains("data-go=\"p2\""), "页面跳转应带 data-go");
        assert!(html.contains("data-go=\"@back\""), "返回上一页应带 @back");
        // 没配链接的节点不该被标记成可点击
        assert_eq!(html.matches("data-go=").count(), 2);
        // 脚本要拿到页面 id 列表才能把 data-go 解析成索引
        assert!(html.contains("\"p1\",\"p2\""), "页面 id 列表应注入脚本");
        assert!(html.contains("id=\"backBtn\""), "顶部应有返回按钮");
    }

    #[test]
    fn dangling_and_self_links_are_cleared_on_load() {
        let raw = r##"{"version":2,"project":"p","ui":"none","pages":[
          {"id":"p1","name":"首页","nodes":[
            {"id":"a","type":"button","linkTo":"deleted-page"},
            {"id":"b","type":"button","linkTo":"p1"},
            {"id":"c","type":"button","linkTo":"p2"},
            {"id":"d","type":"button","linkTo":"@back"}
          ]},
          {"id":"p2","name":"详情","nodes":[]}]}"##;
        let c = normalize(Some(raw), "p", "none", &[]);
        let by_id = |id: &str| c.pages[0].nodes.iter().find(|n| n.id == id).unwrap();
        assert_eq!(by_id("a").link_to, "", "指向已删页面的链接要清空");
        assert_eq!(by_id("b").link_to, "", "指向自己所在页的链接要清空");
        assert_eq!(by_id("c").link_to, "p2", "有效链接要保留");
        assert_eq!(by_id("d").link_to, LINK_BACK, "@back 要保留");
    }

    /// v2 画布（无任何布局字段）读入后必须升级到 v3，且几何数据一个像素都不变。
    #[test]
    fn v2_canvas_migrates_to_v3_without_touching_geometry() {
        let v2 = r##"{"version":2,"project":"老项目","ui":"antd","pages":[
          {"id":"p1","name":"首页","width":1280,"height":800,"background":"#f7f9fc","nodes":[
            {"id":"a","type":"rect","x":40,"y":60,"w":300,"h":120,"radius":12,
             "fill":"#ffffff","stroke":"#e5e8ef","text":"卡片","fontSize":14},
            {"id":"b","type":"text","parentId":"a","x":10,"y":10,"w":100,"h":20,"text":"嵌套"}
          ]}]}"##;
        let c = normalize(Some(v2), "老项目", "antd", &[]);
        assert_eq!(c.version, SCHEMA_VERSION);
        assert_eq!(c.pages.len(), 1);
        let nodes = &c.pages[0].nodes;
        assert_eq!(nodes.len(), 2, "不能丢节点");
        let a = nodes.iter().find(|n| n.id == "a").unwrap();
        // 几何原封不动
        assert_eq!((a.x, a.y, a.w, a.h), (40.0, 60.0, 300.0, 120.0));
        assert_eq!(a.radius, 12.0);
        assert_eq!(a.text, "卡片");
        // 嵌套关系也保留
        assert_eq!(nodes.iter().find(|n| n.id == "b").unwrap().parent_id, "a");
        // 存量节点一律补上布局字段的默认值（= 旧行为：自由定位）
        for n in nodes {
            assert_eq!(n.layout.mode, LAYOUT_NONE, "存量节点默认不改布局");
            assert_eq!(n.layout.gap, 0.0);
            assert_eq!(n.grow, 0.0);
            assert_eq!(n.align_self, "");
        }
        // 导出必须与 v2 完全一致（仍然是绝对定位）
        let html = export_html(&c);
        assert!(html.contains("position:absolute;left:40px;top:60px;width:300px;height:120px"));
    }

    fn flex_canvas(mode: &str) -> Canvas {
        let mut c = default_canvas("flex", "none", &["首页".into()]);
        c.pages[0].nodes.clear();
        let mut box_ = Node {
            id: "box".into(),
            kind: "rect".into(),
            x: 100.0,
            y: 100.0,
            w: 400.0,
            h: 200.0,
            ..Default::default()
        };
        box_.layout = Layout {
            mode: mode.into(),
            gap: 12.0,
            pad_t: 16.0,
            pad_r: 16.0,
            pad_b: 16.0,
            pad_l: 16.0,
            justify: "between".into(),
            align: "center".into(),
            wrap: false,
        };
        c.pages[0].nodes.push(box_);
        c.pages[0].nodes.push(Node {
            id: "c1".into(),
            parent_id: "box".into(),
            kind: "button".into(),
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 40.0,
            text: "左".into(),
            ..Default::default()
        });
        c.pages[0].nodes.push(Node {
            id: "c2".into(),
            parent_id: "box".into(),
            kind: "button".into(),
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 40.0,
            text: "右".into(),
            grow: 1.0,
            align_self: "stretch".into(),
            ..Default::default()
        });
        c
    }

    #[test]
    fn row_flex_container_exports_css_flex() {
        let html = export_html(&flex_canvas(LAYOUT_ROW));
        // 容器自身仍是绝对定位（父级是页面）
        assert!(html.contains("position:absolute;left:100px;top:100px;width:400px;height:200px"));
        // 布局声明齐全
        assert!(html.contains("display:flex;flex-direction:row;"));
        assert!(html.contains("gap:12px;"));
        assert!(html.contains("padding:16px 16px 16px 16px;"));
        assert!(html.contains("justify-content:space-between;"));
        assert!(html.contains("align-items:center;"));
  }

    #[test]
    fn column_flex_container_uses_column_direction() {
        let html = export_html(&flex_canvas(LAYOUT_COLUMN));
        assert!(html.contains("flex-direction:column;"));
    }

    #[test]
    fn flex_child_drops_coordinates_and_honors_grow() {
        let html = export_html(&flex_canvas(LAYOUT_ROW));
        // 固定尺寸的子元素：不输出 left/top，宽度固定、高度固定
        assert!(html.contains("flex:0 0 auto;width:100px;height:40px;"));
        // grow 子元素：主轴交给 flex，交叉轴交给 align-self:stretch，两者都不该有固定尺寸
        assert!(html.contains("flex:1 1 0%;min-width:0;align-self:stretch;"));
        // 子元素一律不写 left/top
        let after_box = &html[html.find("left:100px;top:100px").unwrap()..];
        let start = after_box.find("data-id=\"c1\"").unwrap();
        let tag = &after_box[start..start + after_box[start..].find('>').unwrap()];
        assert!(!tag.contains("left:"), "Flex 子元素不应出现 left 定位");
    }

    #[test]
    fn flex_child_geometry_ignored_but_stored() {
        // 子元素 x/y 被忽略是渲染层的事，数据层必须原样保留，否则切回自由布局就丢位置了
        let c = flex_canvas(LAYOUT_ROW);
        let json = serde_json::to_string(&c).unwrap();
        let back = normalize(Some(&json), "flex", "none", &[]);
        let box_ = back.pages[0].nodes.iter().find(|n| n.id == "box").unwrap();
        assert_eq!(box_.layout.mode, LAYOUT_ROW);
        assert_eq!(box_.layout.gap, 12.0);
        assert_eq!(box_.layout.justify, "between");
        let c1 = back.pages[0].nodes.iter().find(|n| n.id == "c1").unwrap();
        assert_eq!((c1.x, c1.y), (0.0, 0.0));
    }

    // ---------- v4：元素状态 ----------

    fn state_canvas() -> Canvas {
        let mut c = default_canvas("s", "none", &["首页".into()]);
        c.pages[0].nodes.clear();
        c.pages[0].nodes.push(Node {
            id: "btn".into(),
            kind: "button".into(),
            w: 120.0,
            h: 40.0,
            fill: "#5b8cff".into(),
            stroke: "#5b8cff".into(),
            color: "#ffffff".into(),
            text: "主按钮".into(),
            link_to: "p2".into(),
            ..Default::default()
        });
        c
    }

    #[test]
    fn hover_and_active_states_export_as_important_rules() {
        let mut c = state_canvas();
        c.pages[0].nodes[0].states.hover = Some(StatePatch {
            fill: "#7aa2ff".into(),
            ..Default::default()
        });
        c.pages[0].nodes[0].states.active = Some(StatePatch {
            fill: "#3f6ee0".into(),
            opacity: Some(0.9),
            ..Default::default()
        });
        let html = export_html(&c);
        // 内联样式优先级最高，必须带 !important 才压得住
        assert!(
            html.contains(".n[data-id=\"btn\"]:hover{background:#7aa2ff !important;}"),
            "悬停规则缺失或没带 !important"
        );
        assert!(html.contains(
            ".n[data-id=\"btn\"]:active{background:#3f6ee0 !important;opacity:0.9 !important;}"
        ));
        // 节点必须带 data-id，否则选择器指不到任何元素
        assert!(html.contains("data-id=\"btn\""));
    }

    #[test]
    fn blank_state_patch_emits_no_rule() {
        let mut c = state_canvas();
        c.pages[0].nodes[0].states.hover = Some(StatePatch::default());
        let html = export_html(&c);
        assert!(
            !html.contains(".n[data-id=\"btn\"]"),
            "空补丁不该生成任何规则"
        );
    }

    #[test]
    fn disabled_node_is_faded_and_unclickable() {
        let mut c = state_canvas();
        c.pages[0].nodes[0].states.disabled = true;
        let html = export_html(&c);
        // 配了跳转的禁用节点：既不能带 data-go，也要有禁用外观
        assert!(!html.contains("data-go="), "禁用节点不该可点");
        assert!(html.contains("class=\"n is-off\""), "禁用节点要带标记类");
        assert!(html.contains("pointer-events:none"), "禁用节点要关闭点击");
        // 不透明度按系数衰减（默认 1 × 0.45）
        assert!(html.contains("opacity:0.45;"), "禁用节点应变淡");
    }

    #[test]
    fn v3_canvas_migrates_to_v4_and_defaults_states() {
        // v3 = 有布局字段、没有 states / overlay
        let v3 = r##"{"version":3,"project":"老项目","ui":"antd","pages":[
          {"id":"p1","name":"首页","width":1280,"height":800,"background":"#f7f9fc","nodes":[
            {"id":"box","type":"rect","x":40,"y":60,"w":400,"h":200,
             "layout":{"mode":"row","gap":8,"justify":"between","align":"stretch"},
             "text":"容器"}]}]}"##;
        let c = normalize(Some(v3), "老项目", "antd", &[]);
        assert_eq!(c.version, SCHEMA_VERSION);
        let n = &c.pages[0].nodes[0];
        // 布局与几何原封不动
        assert_eq!((n.x, n.y, n.w, n.h), (40.0, 60.0, 400.0, 200.0));
        assert_eq!(n.layout.mode, LAYOUT_ROW);
        assert_eq!(n.layout.align, "stretch");
        // 新增字段全部取默认值
        assert!(n.states.hover.is_none() && n.states.active.is_none());
        assert!(!n.states.disabled);
        assert!(!c.pages[0].overlay.enabled);
    }

    // ---------- v4：覆盖层 ----------

    fn overlay_canvas() -> Canvas {
        let mut c = default_canvas("o", "none", &["首页".into(), "详情".into()]);
        // 第一页放一个按钮，点了弹覆盖层（第三页）
        c.pages[0].nodes.clear();
        c.pages[0].nodes.push(Node {
            id: "open".into(),
            kind: "button".into(),
            w: 120.0,
            h: 40.0,
            text: "打开弹窗".into(),
            link_to: "p3".into(),
            ..Default::default()
        });
        c.pages.push(Page {
            id: "p3".into(),
            name: "确认弹窗".into(),
            width: 420.0,
            height: 200.0,
            background: "#ffffff".into(),
            overlay: Overlay {
                enabled: true,
                kind: "modal".into(),
                position: "center".into(),
                backdrop: true,
                dismiss: true,
            },
            nodes: vec![Node {
                id: "ok".into(),
                kind: "button".into(),
                w: 100.0,
                h: 36.0,
                text: "确定".into(),
                link_to: LINK_BACK.into(),
                ..Default::default()
            }],
        });
        c
    }

    #[test]
    fn overlay_page_gets_no_tab_and_renders_as_layer() {
        let html = export_html(&overlay_canvas());
        // 覆盖层不占页签：只渲染两个页签按钮（首页 / 详情）
        assert_eq!(html.matches("data-p=\"").count(), 2, "覆盖层不该出现在顶部页签里");
        // 但要作为画板存在，并带浮层类与位置类
        assert!(html.contains("class=\"frame ov ov-center\""));
        assert!(html.contains("id=\"frame-2\""));
        // 遮罩层存在
        assert!(html.contains("id=\"backdrop\""));
        // 覆盖层配置注入脚本，供点击时判断「浮上去」还是「换页」
        assert!(html.contains("\"backdrop\":true"), "覆盖层配置应注入脚本");
        assert!(html.contains("\"dismiss\":true"));
    }

    #[test]
    fn overlay_position_maps_to_class() {
        let mut c = overlay_canvas();
        c.pages[2].overlay.position = "bottom".into();
        assert!(export_html(&c).contains("frame ov ov-bottom"));
        c.pages[2].overlay.position = "top".into();
        assert!(export_html(&c).contains("frame ov ov-top"));
    }

    #[test]
    fn all_pages_overlay_still_shows_first_frame() {
        // 极端数据：全部页面都是覆盖层。不能让打开导出文件是白屏。
        let mut c = overlay_canvas();
        for p in c.pages.iter_mut() {
            p.overlay.enabled = true;
        }
        let html = export_html(&c);
        assert!(
            html.contains("class=\"frame on\""),
            "至少要有一页默认可见，否则打开就是白屏"
        );
    }

    #[test]
    fn states_and_overlay_survive_save_load_roundtrip() {
        let mut c = overlay_canvas();
        c.pages[0].nodes[0].states.hover = Some(StatePatch {
            fill: "#333333".into(),
            opacity: Some(0.5),
            ..Default::default()
        });
        c.pages[0].nodes[0].states.disabled = true;
        let json = serde_json::to_string(&c).unwrap();
        let back = normalize(Some(&json), "o", "none", &[]);
        assert_eq!(back.version, SCHEMA_VERSION);
        let n = &back.pages[0].nodes[0];
        assert_eq!(n.states.hover.as_ref().unwrap().fill, "#333333");
        assert_eq!(n.states.hover.as_ref().unwrap().opacity, Some(0.5));
        assert!(n.states.disabled);
        let ov = &back.pages[2].overlay;
        assert!(ov.enabled);
        assert_eq!(ov.position, "center");
        assert!(ov.backdrop && ov.dismiss);
    }

    #[test]
    fn flex_container_without_layout_renders_like_v2() {
        let mut c = default_canvas("plain", "none", &["首页".into()]);
        c.pages[0].nodes.clear();
        c.pages[0].nodes.push(Node {
            id: "p".into(),
            kind: "rect".into(),
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 50.0,
            ..Default::default()
        });
        c.pages[0].nodes.push(Node {
            id: "k".into(),
            parent_id: "p".into(),
            kind: "text".into(),
            x: 5.0,
            y: 6.0,
            w: 40.0,
            h: 18.0,
            text: "子".into(),
            ..Default::default()
        });
        let html = export_html(&c);
        // mode=none 的容器不做 flex 声明，子元素仍按相对坐标绝对定位
        assert!(!html.contains("display:flex;flex-direction"));
        assert!(html.contains("position:absolute;left:5px;top:6px;width:40px;height:18px"));
    }

    #[test]
    fn detail_pages_stay_out_of_nav_and_get_back_affordance() {
        let plan = crate::architect::parse_plan(
            r#"{"pages":[
              {"name":"拼团首页","role":"tab","blocks":["商品列表","去拼团"],
               "interactions":[{"trigger":"点击「去拼团」","target":"拼团详情","params":"团购 id","effect":"跳转详情"}]},
              {"name":"拼团详情","role":"detail","blocks":["团信息","参团按钮"]},
              {"name":"我的拼单","role":"tab","blocks":["订单列表"]}
            ]}"#,
        )
        .unwrap();
        let c = default_canvas_for_plan_oriented("mobile", "拼嘻嘻", "none", &plan, "", "");
        assert_eq!(c.pages.len(), 3);
        let bottom_labels = |page: &Page| -> Vec<String> {
            page.nodes
                .iter()
                .filter(|n| n.kind == "text" && n.y > 780.0)
                .map(|n| n.text.trim().to_string())
                .collect()
        };
        let home_nav = bottom_labels(&c.pages[0]);
        assert!(home_nav.iter().any(|t| t == "拼团首页"), "{:?}", home_nav);
        assert!(home_nav.iter().any(|t| t == "我的拼单"), "{:?}", home_nav);
        assert!(!home_nav.iter().any(|t| t == "拼团详情"), "详情页不能进底部 tab: {:?}", home_nav);
        let detail_nav = bottom_labels(&c.pages[1]);
        assert!(detail_nav.is_empty(), "详情页不应挂导航: {:?}", detail_nav);
        assert!(
            c.pages[1].nodes.iter().any(|n| n.kind == "text" && n.text.contains("← 返回")),
            "详情页应有返回入口"
        );
        let html = export_html(&c);
        assert!(
            html.contains("data-forge-chrome=\"1\""),
            "预览切换条要标记为工作台 chrome，避免被 UI 当成产品界面抄走"
        );
    }
}
