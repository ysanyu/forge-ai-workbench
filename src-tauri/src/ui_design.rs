//! UI 设计稿：蓝湖 / CoDesign / Figma 三种来源，经各自的 MCP 让 Claude 分析并"一键复刻"进项目。
//!
//! 产物落在 `<project>/.forge/ui/` 下：
//! - `analysis.md`：Claude 通过 MCP 读设计稿后写出的结构化分析（页面、组件、设计令牌、还原要点）
//! - `replica.md`：一键复刻的结果说明（改了哪些文件、怎么跑）
//! - `meta.json`：来源、类型、绑定项目、更新时间
//!
//! MCP 配置只在调用期间落到 `.forge/ui/mcp-<kind>.json`，结束即删，令牌不长期留在项目里。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const UI_REL: &str = ".forge/ui";
const ANALYSIS_REL: &str = ".forge/ui/analysis.md";
const REPLICA_REL: &str = ".forge/ui/replica.md";
const META_REL: &str = ".forge/ui/meta.json";
/// 分析阶段顺带产出的页面清单，前端据此让用户勾选复刻范围
const PAGES_REL: &str = ".forge/ui/pages.json";

/// 用户选的 UI 平台。前端传 camelCase：lanhu | codesign | figma。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiKind {
    Lanhu,
    Codesign,
    Figma,
}

impl UiKind {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_lowercase().as_str() {
            "lanhu" | "蓝湖" => Ok(UiKind::Lanhu),
            "codesign" | "co-design" | "腾讯设计" => Ok(UiKind::Codesign),
            "figma" => Ok(UiKind::Figma),
            _ => Err(format!("不支持的 UI 类型: {}", s)),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            UiKind::Lanhu => "lanhu",
            UiKind::Codesign => "codesign",
            UiKind::Figma => "figma",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            UiKind::Lanhu => "蓝湖",
            UiKind::Codesign => "CoDesign",
            UiKind::Figma => "Figma",
        }
    }

    /// MCP server 在配置里的 key，也决定预授权前缀 `mcp__<server>`。
    fn server(&self) -> &'static str {
        match self {
            UiKind::Lanhu => "lanhu",
            UiKind::Codesign => "codesign",
            UiKind::Figma => "figma",
        }
    }

    /// 告诉 Claude 用哪些 MCP 工具读设计稿（各平台工具名不同）。
    fn tool_hint(&self) -> &'static str {
        match self {
            UiKind::Lanhu => "- 用 `lanhu_design`（mode=analyze）读取设计稿；需要切图时用 mode=slices，需要设计变量时用 mode=tokens。\n- 分享链接若是邀请链接，先用 `lanhu_resolve_invite` 解析。",
            UiKind::Codesign => "- 先 `list_artboards` 列出画板，再对目标画板 `get_artboard_spec` 读官方标注。\n- 需要视觉对照时用 `get_artboard_image`；需要素材时用 `download_slice`。\n- 若提示未登录，先调用 `codesign_login` 扫码登录，再重试。",
            UiKind::Figma => "- 用 `get_design_context` 读取选中画板的结构化数据，用 `get_variable_defs` 读设计变量。\n- 用 `get_screenshot` 做视觉对照。链接请指向具体 frame/node（Copy link to selection）。",
        }
    }
}

/// 返回给前端的 UI 面板状态。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiState {
    pub has_analysis: bool,
    pub has_replica: bool,
    pub kind: String,
    pub kind_label: String,
    pub link: String,
    pub updated_at: String,
    pub analysis_path: String,
    pub replica_path: String,
    /// 上次分析耗时（毫秒，0 = 没记录）——左侧项目列表要显示它
    #[serde(default)]
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct UiMeta {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    link: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    duration_ms: u64,
}

fn ui_dir(dir: &Path) -> PathBuf {
    dir.join(UI_REL)
}
fn analysis_path(dir: &Path) -> PathBuf {
    dir.join(ANALYSIS_REL)
}
fn replica_path(dir: &Path) -> PathBuf {
    dir.join(REPLICA_REL)
}
fn meta_path(dir: &Path) -> PathBuf {
    dir.join(META_REL)
}
fn mcp_path(dir: &Path, kind: UiKind) -> PathBuf {
    ui_dir(dir).join(format!("mcp-{}.json", kind.as_str()))
}

fn now_label() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

fn non_empty(p: &Path) -> bool {
    p.metadata()
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

/// 读取当前 UI 面板状态。
pub fn state(dir: &Path) -> UiState {
    let meta: UiMeta = fs::read_to_string(meta_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let kind = UiKind::parse(&meta.kind).ok();
    let has_analysis = non_empty(&analysis_path(dir));
    let has_replica = non_empty(&replica_path(dir));
    UiState {
        has_analysis,
        has_replica,
        kind: meta.kind,
        kind_label: kind.map(|k| k.label()).unwrap_or("").to_string(),
        link: meta.link,
        updated_at: meta.updated_at,
        duration_ms: meta.duration_ms,
        analysis_path: if has_analysis {
            dir.join(ANALYSIS_REL).to_string_lossy().to_string()
        } else {
            String::new()
        },
        replica_path: if has_replica {
            dir.join(REPLICA_REL).to_string_lossy().to_string()
        } else {
            String::new()
        },
    }
}

/// 读分析文档（前端展示 / 一键复刻前确认）。
pub fn read_analysis(dir: &Path) -> Result<String, String> {
    if !non_empty(&analysis_path(dir)) {
        return Err("还没有设计稿分析结果，请先点「分析设计稿」".to_string());
    }
    fs::read_to_string(analysis_path(dir)).map_err(|e| format!("读取分析结果失败: {}", e))
}

/// 清空 UI 面板产物（换设计稿 / 重新分析时调用）。
pub fn clear(dir: &Path) -> Result<UiState, String> {
    let _ = fs::remove_file(analysis_path(dir));
    let _ = fs::remove_file(replica_path(dir));
    let _ = fs::remove_file(meta_path(dir));
    for k in [UiKind::Lanhu, UiKind::Codesign, UiKind::Figma] {
        let _ = fs::remove_file(mcp_path(dir, k));
    }
    Ok(state(dir))
}

/// 写元信息。
pub fn write_meta(dir: &Path, kind: UiKind, link: &str, duration_ms: u64) -> Result<(), String> {
    let p = meta_path(dir);
    fs::create_dir_all(p.parent().unwrap()).map_err(|e| format!("创建 UI 目录失败: {}", e))?;
    let meta = UiMeta {
        kind: kind.as_str().to_string(),
        link: link.trim().to_string(),
        updated_at: now_label(),
        duration_ms,
    };
    fs::write(&p, serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入 UI 信息失败: {}", e))
}

/// 生成给 Claude CLI 的 MCP 配置，写到 `.forge/ui/mcp-<kind>.json`，返回（配置路径, 预授权前缀）。
///
/// 令牌/Cookie 在这里落盘，调用方必须在会话结束后删除该文件。
pub fn write_mcp_config(
    dir: &Path,
    kind: UiKind,
    lanhu_cookie: &str,
    codesign_cookie: &str,
    figma_mode: &str,
) -> Result<(PathBuf, String), String> {
    fs::create_dir_all(ui_dir(dir)).map_err(|e| format!("创建 UI 目录失败: {}", e))?;

    let cfg = match kind {
        UiKind::Lanhu => {
            if lanhu_cookie.trim().is_empty() {
                return Err("蓝湖需要 Cookie：请在设置里填写（登录 lanhuapp.com 后从浏览器复制）".to_string());
            }
            serde_json::json!({
                "mcpServers": {
                    "lanhu": {
                        "command": "npx",
                        "args": ["-y", "mcp-lanhu"],
                        "env": { "LANHU_COOKIE": lanhu_cookie }
                    }
                }
            })
        }
        UiKind::Codesign => {
            // 零配置的 codesign-mcp-v2 用本地 Chromium profile 扫码登录；
            // 若用户填了 Cookie，则走 codesign-mcp-server 的 Cookie 模式。
            if !codesign_cookie.trim().is_empty() {
                serde_json::json!({
                    "mcpServers": {
                        "codesign": {
                            "command": "npx",
                            "args": ["-y", "codesign-mcp-server"],
                            "env": { "CODESIGN_COOKIE": codesign_cookie }
                        }
                    }
                })
            } else {
                serde_json::json!({
                    "mcpServers": {
                        "codesign": {
                            "command": "npx",
                            "args": ["-y", "codesign-mcp-v2@latest"]
                        }
                    }
                })
            }
        }
        UiKind::Figma => {
            let url = if figma_mode.eq_ignore_ascii_case("desktop") {
                "http://127.0.0.1:3845/mcp"
            } else {
                "https://mcp.figma.com/mcp"
            };
            serde_json::json!({
                "mcpServers": {
                    "figma": {
                        "type": "http",
                        "url": url
                    }
                }
            })
        }
    };

    let path = mcp_path(dir, kind);
    fs::write(&path, serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入 UI MCP 配置失败: {}", e))?;
    Ok((path, format!("mcp__{}", kind.server())))
}

/// 删除临时的 MCP 配置（含令牌）。
pub fn remove_mcp_config(dir: &Path, kind: UiKind) {
    let _ = fs::remove_file(mcp_path(dir, kind));
}

/// 校验设计稿地址：允许 http/https，以及蓝湖/CoDesign/Figma 常见的深链。
pub fn validate_link(link: &str) -> Result<(), String> {
    let s = link.trim();
    if s.is_empty() {
        return Err("请填写设计稿地址".to_string());
    }
    if !(s.starts_with("http://") || s.starts_with("https://")) {
        return Err("设计稿地址需要以 http:// 或 https:// 开头".to_string());
    }
    Ok(())
}

/// 构造「分析设计稿」提示词。
pub fn build_analyze_prompt(kind: UiKind, link: &str) -> String {
    format!(
        r##"用户绑定了一份 UI 设计稿，请你通过已连接的 MCP 读取它，产出一份结构化的还原分析文档。

平台：{label}
设计稿地址：{link}

请严格按以下步骤执行：
1. 用该平台的 MCP 工具读取设计稿。可用工具与建议：
{hint}
2. 把分析结果写入 `ANALYSIS.md`（相对当前工作目录，覆盖旧文件），用 Markdown 组织，至少包含：
   - 一句话概览（这是什么产品/模块，目标端：桌面 / 移动 / 小程序）
   - 页面与画板清单（名称、尺寸、层级关系）
   - 关键布局与组件拆解（每屏 5~10 个子模块，说明对齐/间距/栅格）
   - 设计令牌（主色/中性色/字号/字重/圆角/阴影，尽量给出具体数值）
   - 切图与图标资源（若有，列出名称与用途）
   - 一键复刻要点：按本项目的现有技术栈，给出要新建/修改的文件清单与实现顺序
3. 再写一份 `.forge/ui/pages.json`（覆盖旧文件），只有一个 JSON 数组，列出上一步的所有页面/画板：
   [{{"name": "首页", "id": "平台侧画板标识", "note": "375x812，含顶部导航"}}]
   - `name` 必须和分析文档里的页面名一致（前端用它勾选复刻范围）
   - `id` 填平台给的画板/section/node 标识，拿不到就留空字符串
   - 只要页面清单，不要写成对象包数组
4. 分析要基于 MCP 返回的真实数据，不要臆造不存在的页面或数值；拿不到的信息标注"设计稿未提供"。
5. 写完 `ANALYSIS.md` 后，用一两句话向用户说明你看到了哪些页面、准备怎么复刻。

注意：不要修改项目里除 `ANALYSIS.md` 与 `.forge/ui/pages.json` 之外的任何文件，这一轮只做分析。"##,
        label = kind.label(),
        link = link.trim(),
        hint = kind.tool_hint(),
    )
}

/// 把 Claude 写在项目根的 `ANALYSIS.md` 归一化到 `.forge/ui/analysis.md`。
/// Claude 有时会直接写到 `.forge/ui/analysis.md`，两种都兼容。
pub fn finish_analysis(dir: &Path, kind: UiKind, link: &str, duration_ms: u64) -> Result<UiState, String> {
    let target = analysis_path(dir);
    let root_analysis = dir.join("ANALYSIS.md");
    if !non_empty(&target) && non_empty(&root_analysis) {
        fs::create_dir_all(target.parent().unwrap())
            .map_err(|e| format!("创建 UI 目录失败: {}", e))?;
        fs::rename(&root_analysis, &target)
            .map_err(|e| format!("归档分析结果失败: {}", e))?;
    }
    if !non_empty(&target) {
        return Err("分析结束，但 Claude 没有写出 ANALYSIS.md".to_string());
    }
    write_meta(dir, kind, link, duration_ms)?;
    Ok(state(dir))
}

/// 设计稿里的一个页面 / 画板。
///
/// `id` 是平台侧的标识（蓝湖 section、Figma node），Claude 拿不到就留空——
/// 复刻时按 name 定位也够用，不强求。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UiPage {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub note: String,
}

/// 读 `pages.json`。任何异常都当"没有清单"处理：
/// 老项目没有这个文件，Claude 也可能写成对象包数组，界面不能因此报错。
pub fn pages(dir: &Path) -> Vec<UiPage> {
    let Ok(raw) = fs::read_to_string(dir.join(PAGES_REL)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let arr = v
        .get("pages")
        .and_then(|x| x.as_array())
        .or_else(|| v.as_array());
    arr.map(|a| {
        a.iter()
            .filter_map(|x| serde_json::from_value::<UiPage>(x.clone()).ok())
            .filter(|p| !p.name.trim().is_empty())
            .collect()
    })
    .unwrap_or_default()
}

/// 构造「一键复刻」提示词：在已有分析基础上，按项目实际技术栈把设计落到代码里。
///
/// `selected` 是用户在界面上勾选的页面名。空 = 全部复刻（老版本分析结果没有
/// pages.json，也只能走这条路）。
pub fn build_replicate_prompt(selected: &[String]) -> String {
    let scope = if selected.is_empty() {
        "复刻范围：analysis.md 里列出的全部页面/画板。".to_string()
    } else {
        let list = selected
            .iter()
            .map(|s| format!("- {}", s.trim()))
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "复刻范围：**只做下面这些页面/画板**。没列到的页面一律不要动，\
             已有代码也不要顺手重构：\n{}",
            list
        )
    };
    format!(
        r##"上一步已经用 MCP 读取设计稿并写出了分析文档。现在请你把这份设计**真正复刻到当前项目里**。

{scope}

必读：
1. 先用 Read 工具打开 `.forge/ui/analysis.md`，它是设计的结构化还原依据。
2. 再看 `.forge/project.json`（若存在）了解项目类型与已有前端/UI/后端技术栈。
3. 严格遵守项目里的规范文件（CLAUDE.md / .cursorrules / 记忆技能等），按现有目录与组件风格来写。

复刻要求：
- 按 analysis.md 里"一键复刻要点"的文件清单动手，新建或修改对应源码文件。
- 优先复用项目已有的组件库、路由、样式方案与设计变量；没有再新建。
- 布局用 Flexbox/Grid 等语义化方式，不要整页绝对定位堆坐标。
- 切图/图标优先用 MCP 下载到项目资源目录后的本地路径，预览图只作视觉对照，不要当生产素材裁切。
- 不要破坏项目现有功能；改动集中在这份设计涉及的页面/模块。
- 若某个页面设计稿信息不足，按合理产品直觉补齐，并在结果里说明哪些是补全的。

完成后：
1. 把复刻结果写入 `REPLICA.md`（项目根目录）：列出改动的文件、实现的页面/模块、如何启动预览、哪些地方是补全的。
2. 用一两句话向用户复述做了什么。"##
    )
}

/// 把项目技术栈信息附到复刻提示词后面，避免提示词模板过长且便于单测。
pub fn with_project_meta(prompt: String, project_meta: &str) -> String {
    if project_meta.trim().is_empty() {
        return prompt;
    }
    format!("{}\n\n---\n项目登记的技术栈（供参考，以实际代码为准）：\n{}", prompt, project_meta)
}

/// 归一化复刻结果文档并写回时间。
pub fn finish_replica(dir: &Path) -> Result<UiState, String> {
    let target = replica_path(dir);
    let root = dir.join("REPLICA.md");
    if !non_empty(&target) && non_empty(&root) {
        fs::create_dir_all(target.parent().unwrap())
            .map_err(|e| format!("创建 UI 目录失败: {}", e))?;
        fs::rename(&root, &target).map_err(|e| format!("归档复刻结果失败: {}", e))?;
    }
    if !non_empty(&target) {
        return Err("复刻结束，但 Claude 没有写出 REPLICA.md".to_string());
    }
    let mut meta: UiMeta = fs::read_to_string(meta_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    meta.updated_at = now_label();
    fs::write(meta_path(dir), serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?)
        .map_err(|e| format!("写入 UI 信息失败: {}", e))?;
    Ok(state(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_kind_accepts_aliases() {
        assert_eq!(UiKind::parse("lanhu").unwrap(), UiKind::Lanhu);
        assert_eq!(UiKind::parse(" CODESIGN ").unwrap(), UiKind::Codesign);
        assert_eq!(UiKind::parse("Figma").unwrap(), UiKind::Figma);
        assert!(UiKind::parse("sketch").is_err());
    }

    #[test]
    fn validate_link_rules() {
        assert!(validate_link("  https://lanhuapp.com/web#/item/x  ").is_ok());
        assert!(validate_link("").is_err());
        assert!(validate_link("ftp://x").is_err());
        assert!(validate_link("www.figma.com/file/x").is_err());
    }

    #[test]
    fn mcp_config_lanhu_requires_cookie_and_writes_env() {
        let dir = std::env::temp_dir().join(format!("forge-ui-lanhu-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(write_mcp_config(&dir, UiKind::Lanhu, "", "", "remote").is_err());
        let (p, allowed) = write_mcp_config(&dir, UiKind::Lanhu, "cookie-abc", "", "remote").unwrap();
        assert_eq!(allowed, "mcp__lanhu");
        let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["lanhu"]["env"]["LANHU_COOKIE"], "cookie-abc");
        remove_mcp_config(&dir, UiKind::Lanhu);
        assert!(!mcp_path(&dir, UiKind::Lanhu).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mcp_config_figma_mode_selects_url() {
        let dir = std::env::temp_dir().join(format!("forge-ui-figma-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let (p, _) = write_mcp_config(&dir, UiKind::Figma, "", "", "remote").unwrap();
        let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["figma"]["url"], "https://mcp.figma.com/mcp");

        let (p2, _) = write_mcp_config(&dir, UiKind::Figma, "", "", "desktop").unwrap();
        let v2: serde_json::Value = serde_json::from_str(&fs::read_to_string(p2).unwrap()).unwrap();
        assert_eq!(v2["mcpServers"]["figma"]["url"], "http://127.0.0.1:3845/mcp");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mcp_config_codesign_zero_config_and_cookie_mode() {
        let dir = std::env::temp_dir().join(format!("forge-ui-cs-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let (p, allowed) = write_mcp_config(&dir, UiKind::Codesign, "", "", "remote").unwrap();
        assert_eq!(allowed, "mcp__codesign");
        let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["codesign"]["args"][1], "codesign-mcp-v2@latest");

        let (p2, _) = write_mcp_config(&dir, UiKind::Codesign, "", "ck", "remote").unwrap();
        let v2: serde_json::Value = serde_json::from_str(&fs::read_to_string(p2).unwrap()).unwrap();
        assert_eq!(v2["mcpServers"]["codesign"]["env"]["CODESIGN_COOKIE"], "ck");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prompts_cover_all_platforms() {
        for k in [UiKind::Lanhu, UiKind::Codesign, UiKind::Figma] {
            let p = build_analyze_prompt(k, "https://x.test/d");
            assert!(p.contains(k.label()));
            assert!(p.contains("ANALYSIS.md"));
            assert!(p.contains("https://x.test/d"));
        }
        let rp = with_project_meta(build_replicate_prompt(&[]), "kind: pc, frontend: Vue3");
        assert!(rp.contains("analysis.md"));
        assert!(rp.contains("REPLICA.md"));
        assert!(rp.contains("Vue3"));
    }

    #[test]
    fn replicate_prompt_limits_scope_to_selected_pages() {
        // 不选 = 全量，提示词里不能出现「只做」
        let all = build_replicate_prompt(&[]);
        assert!(all.contains("全部页面"));
        assert!(!all.contains("只做下面这些页面"));

        let some = build_replicate_prompt(&["首页".into(), " 详情页 ".into()]);
        assert!(some.contains("只做下面这些页面"));
        assert!(some.contains("- 首页"));
        assert!(some.contains("- 详情页")); // 前后空格要去掉
        assert!(!some.contains("全部页面"));
    }

    #[test]
    fn pages_reads_array_and_wrapped_object() {
        let dir = std::env::temp_dir().join(format!("forge-ui-pages-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".forge/ui")).unwrap();

        // 老项目：文件不存在，返回空而不是报错
        assert!(pages(&dir).is_empty());

        fs::write(
            dir.join(PAGES_REL),
            r#"[{"name":"首页","id":"sec-1","note":"375x812"},{"name":"  "},{"name":"详情页"}]"#,
        )
        .unwrap();
        let list = pages(&dir);
        assert_eq!(list.len(), 2, "空名字要过滤掉");
        assert_eq!(list[0].name, "首页");
        assert_eq!(list[0].id, "sec-1");
        assert_eq!(list[1].name, "详情页");

        // Claude 写成 {"pages": [...]} 也要认
        fs::write(dir.join(PAGES_REL), r#"{"pages":[{"name":"设置"}]}"#).unwrap();
        assert_eq!(pages(&dir)[0].name, "设置");

        // 坏 JSON 不能让界面崩
        fs::write(dir.join(PAGES_REL), "{ broken").unwrap();
        assert!(pages(&dir).is_empty());

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn analysis_roundtrip_and_clear() {
        let dir = std::env::temp_dir().join(format!("forge-ui-rt-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        assert!(!state(&dir).has_analysis);
        fs::create_dir_all(dir.join(UI_REL)).unwrap();
        fs::write(dir.join("ANALYSIS.md"), "# 分析").unwrap();
        let st = finish_analysis(&dir, UiKind::Figma, "https://figma.com/file/x", 72000).unwrap();
        assert!(st.has_analysis);
        assert_eq!(st.kind, "figma");
        assert_eq!(st.kind_label, "Figma");
        assert_eq!(st.duration_ms, 72000, "分析耗时要能回传给左侧列表");
        assert_eq!(state(&dir).duration_ms, 72000, "耗时落盘后可读回");
        assert!(read_analysis(&dir).unwrap().contains("分析"));
        assert!(!dir.join("ANALYSIS.md").exists(), "根目录草稿应归档");

        fs::write(replica_path(&dir), "# 复刻").unwrap();
        let st2 = finish_replica(&dir).unwrap();
        assert!(st2.has_replica);

        clear(&dir).unwrap();
        let st3 = state(&dir);
        assert!(!st3.has_analysis && !st3.has_replica);
        assert!(read_analysis(&dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
