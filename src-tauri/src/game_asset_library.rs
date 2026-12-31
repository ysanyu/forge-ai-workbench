//! 小游戏美术资产库 + 原型「风格 → 资产 → 确认 → UI」分步流程（全程本机）。
//!
//! 目标：
//! 1. 用统一资产库按角色 / 场景 / 道具 / 界面 / 动画 / 音效登记资产，记录来源、用途与关联（数值卡 / 角色配置），
//!    支持缩略图预览与单文件定位；
//! 2. 复用 `design_presets` 的设计规范预设作为风格令牌，资产提示词与 UI 提示词共享同一套令牌；
//! 3. 资产与 UI 产物分步独立落盘（`.forge/game-asset-library.json` + `.forge/game-asset-previews/`），
//!    可单独重新生成单个资产或切换风格；UI 生成前必须先生成并确认资产；
//! 4. 产物必须通过非空白 / 非占位校验，否则明确报错拦截，不把空白页当成功；
//! 5. 不删除用户文件、不联网，所有状态只写项目 `.forge/` 内。

use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::time::Duration;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const GAME_ASSET_LIBRARY_REL: &str = ".forge/game-asset-library.json";
pub const ASSET_PREVIEW_DIR_REL: &str = ".forge/game-asset-previews";
const MAX_ASSETS: usize = 120;
const MAX_NAME_CHARS: usize = 80;
const MAX_USAGE_CHARS: usize = 300;
const MAX_LINKED_CHARS: usize = 160;
const MAX_NOTE_CHARS: usize = 400;
const MAX_PROMPT_ASSETS: usize = 40;
const MAX_PREVIEW_IMAGE_BYTES: u64 = 8_000_000;
/// 视频类资产（起手 → 释放全过程演示）单文件上限；只做本机读取与协议流式播放，不进 JSON。
const MAX_PREVIEW_VIDEO_BYTES: u64 = 200 * 1024 * 1024;
/// 视频内联 data URL 上限；更大的视频改走本地资源协议（支持 Range 流式播放）。
const MAX_VIDEO_DATA_URL_BYTES: u64 = 24 * 1024 * 1024;
pub const DEFAULT_DOUBAO_MODEL: &str = "doubao-seedream-4-0-250828";
pub const DEFAULT_DOUBAO_BASE_URL: &str = "https://ark.cn-beijing.volces.com/api/v3";
pub const DEFAULT_LOCAL_IMAGE_BASE_URL: &str = "http://127.0.0.1:7863/v1";
pub const DEFAULT_LOCAL_IMAGE_MODEL: &str = "cn:hunyuan-image-alpha";

/// 豆包 / 火山方舟图像生成配置。API Key 只从本机 config 传入，不写进项目或状态。
#[derive(Debug, Clone)]
pub struct DoubaoConfig {
    pub api_key: String,
    pub model: String,
    pub base_url: String,
}

fn image_provider(cfg: &crate::config::Config) -> &'static str {
    match cfg.image_provider.as_deref().unwrap_or("doubao").trim().to_ascii_lowercase().as_str() {
        "local" | "gateway" | "openai" => "local",
        _ => "doubao",
    }
}

pub fn doubao_config_from(cfg: &crate::config::Config) -> Option<DoubaoConfig> {
    let provider = image_provider(cfg);
    if provider == "local" {
        let key = cfg.local_image_api_key.as_deref().unwrap_or("").trim();
        if key.is_empty() {
            return None;
        }
        // 防串通道：本地通道绝不把本地 Key 发到火山方舟域名；旧配置误填的豆包地址 / 模型自动回退本地默认。
        let raw_base = cfg
            .local_image_base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_LOCAL_IMAGE_BASE_URL);
        let low = raw_base.to_ascii_lowercase();
        let base = if low.contains("volces.com") || low.contains("ark.cn") {
            DEFAULT_LOCAL_IMAGE_BASE_URL
        } else {
            raw_base
        };
        let raw_model = cfg
            .local_image_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_LOCAL_IMAGE_MODEL);
        let model = if raw_model.to_ascii_lowercase().starts_with("doubao-") {
            DEFAULT_LOCAL_IMAGE_MODEL
        } else {
            raw_model
        };
        return Some(DoubaoConfig {
            api_key: key.to_string(),
            model: model.to_string(),
            base_url: base.to_string(),
        });
    }
    let key = cfg.doubao_api_key.as_deref().unwrap_or("").trim();
    if key.is_empty() {
        return None;
    }
    let model = cfg
        .doubao_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_DOUBAO_MODEL);
    Some(DoubaoConfig {
        api_key: key.to_string(),
        model: model.to_string(),
        base_url: DEFAULT_DOUBAO_BASE_URL.to_string(),
    })
}

pub fn doubao_status(cfg: &crate::config::Config) -> serde_json::Value {
    let provider = image_provider(cfg);
    let local = provider == "local";
    let configured = if local {
        cfg.local_image_api_key
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    } else {
        cfg.doubao_api_key
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    };
    let (model, default_model, base_url, default_base_url) = if local {
        let raw_base = cfg.local_image_base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_LOCAL_IMAGE_BASE_URL);
        let low = raw_base.to_ascii_lowercase();
        let base = if low.contains("volces.com") || low.contains("ark.cn") {
            DEFAULT_LOCAL_IMAGE_BASE_URL
        } else {
            raw_base
        };
        let raw_model = cfg.local_image_model.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_LOCAL_IMAGE_MODEL);
        let model = if raw_model.to_ascii_lowercase().starts_with("doubao-") {
            DEFAULT_LOCAL_IMAGE_MODEL
        } else {
            raw_model
        };
        (model, DEFAULT_LOCAL_IMAGE_MODEL, base, DEFAULT_LOCAL_IMAGE_BASE_URL)
    } else {
        (
            cfg.doubao_model.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_DOUBAO_MODEL),
            DEFAULT_DOUBAO_MODEL,
            DEFAULT_DOUBAO_BASE_URL,
            DEFAULT_DOUBAO_BASE_URL,
        )
    };
    serde_json::json!({
        "configured": configured,
        "provider": provider,
        "model": model,
        "defaultModel": default_model,
        "baseUrl": base_url,
        "defaultBaseUrl": default_base_url,
        "defaults": {
            "doubao": {"model": DEFAULT_DOUBAO_MODEL, "baseUrl": DEFAULT_DOUBAO_BASE_URL},
            "local": {"model": DEFAULT_LOCAL_IMAGE_MODEL, "baseUrl": DEFAULT_LOCAL_IMAGE_BASE_URL},
        },
        "localOnly": true,
    })
}

/// 资产分类：id + 中文标签（与前端 `ASSET_CATEGORIES` 一致）。
pub const ASSET_CATEGORIES: [(&str, &str); 6] = [
    ("character", "角色"),
    ("scene", "场景"),
    ("prop", "道具"),
    ("ui", "界面"),
    ("animation", "动画"),
    ("audio", "音效"),
];

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn default_local_only() -> bool {
    true
}

fn clip_chars(value: &str, max: usize) -> String {
    let chars: Vec<char> = value.trim().chars().collect();
    if chars.len() <= max {
        return chars.into_iter().collect();
    }
    let mut out: String = chars.into_iter().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn char_len(value: &str) -> usize {
    value.chars().count()
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn has_placeholder(text: &str) -> bool {
    if text.trim().is_empty() {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    let markers = [
        "todo",
        "tbd",
        "placeholder",
        "__routes__",
        "__pages__",
        "__content__",
        "lorem ipsum",
        "待补充",
        "待实现",
        "占位",
    ];
    markers.iter().any(|m| lower.contains(m) || text.contains(*m))
}

/// 归一分类；未知值默认当道具（读取旧文件时兜底）。
pub fn normalize_category(raw: &str) -> String {
    parse_category(raw).unwrap_or("prop").to_string()
}

pub(crate) fn parse_category(raw: &str) -> Option<&'static str> {
    let s = raw.trim().to_ascii_lowercase();
    let id = match s.as_str() {
        "character" | "char" | "actor" | "hero" | "角色" | "人物" | "主角" | "敌人" => "character",
        "scene" | "background" | "bg" | "map" | "level" | "场景" | "背景" | "关卡" => "scene",
        "prop" | "item" | "object" | "道具" | "物件" | "收集物" => "prop",
        "ui" | "hud" | "interface" | "icon" | "界面" | "图标" | "hud界面" => "ui",
        "animation" | "anim" | "motion" | "action" | "sprite" | "spritesheet" | "skeleton" | "vfx" | "动画" | "动作" | "动作帧" | "骨骼" | "精灵图" | "特效" => "animation",
        "audio" | "sfx" | "sound" | "music" | "bgm" | "音效" | "音乐" | "声音" => "audio",
        _ => return None,
    };
    Some(id)
}

pub fn category_label(cat: &str) -> &'static str {
    let id = normalize_category(cat);
    ASSET_CATEGORIES
        .iter()
        .find(|(c, _)| *c == id)
        .map(|(_, l)| *l)
        .unwrap_or("道具")
}

/// 动画类资产的形态：精灵图逐帧 / 骨骼（骨架）动画 / 特效序列；未知值归一为空（未标注）。
pub fn normalize_anim_type(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "spritesheet" | "sprite" | "sheet" | "frames" | "精灵图" | "逐帧" | "帧动画" => "spritesheet",
        "skeleton" | "bone" | "bones" | "spine" | "骨骼" | "骨架" | "骨骼动画" => "skeleton",
        "effect" | "vfx" | "fx" | "特效" => "effect",
        "video" | "mp4" | "webm" | "movie" | "clip" | "视频" | "视频演示" | "全过程" => "video",
        _ => "",
    }
    .to_string()
}

pub fn anim_type_label(raw: &str) -> &'static str {
    match normalize_anim_type(raw).as_str() {
        "spritesheet" => "精灵图（逐帧）",
        "skeleton" => "骨骼（骨架动画）",
        "effect" => "特效序列",
        "video" => "视频（全过程）",
        _ => "未标注",
    }
}

/// 视频类资产扩展名（小游戏资产库里可作为动画视频登记 / 导入）。
pub const VIDEO_EXTS: [&str; 4] = ["mp4", "webm", "mov", "m4v"];

fn is_video_ext(ext: &str) -> bool {
    VIDEO_EXTS.iter().any(|e| *e == ext.to_ascii_lowercase())
}

fn normalize_source(raw: &str) -> &'static str {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "generated" | "ai" | "生成" | "ai生成" => "generated",
        "imported" | "import" | "导入" | "本机导入" => "imported",
        _ => "manual",
    }
}

pub fn source_label(src: &str) -> &'static str {
    match normalize_source(src) {
        "generated" => "AI 生成",
        "imported" => "本机导入",
        _ => "手动登记",
    }
}

/// 风格令牌（从 design_presets 预设提取，资产与 UI 共用）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StyleTokens {
    #[serde(default)]
    pub primary: String,
    #[serde(default)]
    pub background: String,
    #[serde(default)]
    pub surface: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub muted: String,
    #[serde(default)]
    pub border: String,
    #[serde(default)]
    pub success: String,
    #[serde(default)]
    pub warning: String,
    #[serde(default)]
    pub danger: String,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub sizes_px: Vec<u32>,
    #[serde(default)]
    pub spacing_px: Vec<u32>,
    #[serde(default)]
    pub radius_px: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetStyle {
    #[serde(default)]
    pub preset_id: String,
    #[serde(default)]
    pub preset_name: String,
    /// design_presets 生成的提示词块（内含令牌说明）。
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub tokens: StyleTokens,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryAsset {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub usage: String,
    #[serde(default)]
    pub linked_to: String,
    /// 主文件（生成资产 = 预览 SVG；手动登记可指向项目内用户文件）。
    #[serde(default)]
    pub file: String,
    /// Forge 生成的缩略图 SVG（`.forge/game-asset-previews/<id>.svg`）。
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub preset_id: String,
    #[serde(default)]
    pub note: String,
    /// 由精灵图自动切帧生成的循环演示动图（APNG，`.forge/game-asset-previews/<id>-demo.png`）。
    #[serde(default)]
    pub demo: String,
    /// 可选：额外导入的全过程演示视频（mp4 / webm / mov，起手 → 释放结束）。
    #[serde(default)]
    pub video: String,
    /// 演示动图的帧数 / fps / 网格（生成时记录）。
    #[serde(default)]
    pub demo_frames: u32,
    #[serde(default)]
    pub demo_fps: u32,
    #[serde(default)]
    pub demo_rows: u32,
    #[serde(default)]
    pub demo_cols: u32,
    /// 动画类资产形态：spritesheet（精灵图逐帧）/ skeleton（骨骼动画）/ effect（特效序列）/ video（视频全过程）。
    #[serde(default)]
    pub anim_type: String,
    /// 动画类资产覆盖的动作名（如 idle, run, attack, slash, skill, ult）。
    #[serde(default)]
    pub actions: String,
    /// 自动透明抠图后的 PNG 路径（生成资产会原地透明化并指向自身；手动素材另存 `<id>-cut.png`）。
    #[serde(default)]
    pub cutout: String,
    /// 用户为该资产指定的骨架运动参考 id（工具箱「骨架运动图鉴」；空 = AI 自生成 / 跟随项目已选）。
    #[serde(default)]
    pub motion_ref: String,
    /// 身份参考立绘 id（主角→gen-character-hero / 敌人→gen-character-enemy）。
    #[serde(default)]
    pub identity_ref: String,
    /// 与身份参考立绘的整身配色 / 服装相似度（0~1；低于阈值会被打回重出）。
    #[serde(default)]
    pub identity_score: f32,
    /// 与身份参考立绘的头部 / 发型 / 头盔区域相似度中位数（0~1；配色相近但不同角色会被它拦下）。
    #[serde(default)]
    pub identity_head_score: f32,
    /// 视觉一致性质检结论摘要（本地网关多模态模型：同角色 / 不是同一角色 + 置信度 + 理由；未运行为空）。
    #[serde(default)]
    pub identity_judge: String,
    /// 视觉画面质检结论摘要（网格是否符合计划 / 动作节拍是否清楚 / 特效是否混入人物）。
    #[serde(default)]
    pub action_judge: String,
    /// 生成后自动画面质检提醒（分辨率 / 模糊 / 透明底 / 精灵图实测网格）。
    #[serde(default)]
    pub visual_issues: Vec<String>,
    /// 画面质检是否存在阻断项（分辨率过低 / 过糊 / 没有可用动作帧）；自动确认会跳过。
    #[serde(default)]
    pub visual_blocking: bool,
    /// 是否已跑过自动画面质检（老项目首次读取状态时自动补跑一轮）。
    #[serde(default)]
    pub visual_checked: bool,
    /// 画面质检规则版本（2 = 含逐格 / 角色一致性；老资产自动补跑）。
    #[serde(default)]
    pub visual_version: u32,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AssetProgress {
    #[serde(default)]
    style_done: bool,
    #[serde(default)]
    assets_done: bool,
    #[serde(default)]
    confirmed_done: bool,
    #[serde(default)]
    ui_done: bool,
    #[serde(default)]
    updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct LibraryFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    style: Option<AssetStyle>,
    #[serde(default)]
    assets: Vec<LibraryAsset>,
    #[serde(default)]
    progress: AssetProgress,
}

/// 前端编辑 / 手动登记资产的入参。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetInput {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub usage: String,
    #[serde(default)]
    pub linked_to: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub anim_type: String,
    #[serde(default)]
    pub actions: String,
    /// 可选：绑定项目内视频文件（起手 → 释放结束全过程演示）。
    #[serde(default)]
    pub video: String,
    /// 手动指定演示动图的网格行数 / 列数 / fps（留空自动识别）。
    #[serde(default)]
    pub demo_rows: Option<u32>,
    #[serde(default)]
    pub demo_cols: Option<u32>,
    #[serde(default)]
    pub demo_fps: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetFlowStep {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetFlowState {
    pub steps: Vec<AssetFlowStep>,
    pub style_done: bool,
    pub assets_done: bool,
    pub confirmed_done: bool,
    pub ui_done: bool,
    /// 允许生成 UI 的唯一门槛：已选风格 + 资产生成 + 全部确认 + 无待重生成。
    pub ui_available: bool,
    pub stale_count: usize,
    pub unconfirmed_count: usize,
    pub next_step: String,
    pub next_label: String,
    pub percent: u32,
    pub conclusion: String,
    pub gate_message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryAssetView {
    pub id: String,
    pub category: String,
    pub category_label: String,
    pub name: String,
    pub source: String,
    pub source_label: String,
    pub usage: String,
    pub linked_to: String,
    pub file: String,
    pub preview: String,
    pub preset_id: String,
    pub note: String,
    pub anim_type: String,
    pub actions: String,
    pub confirmed: bool,
    pub stale: bool,
    pub created_at: String,
    pub updated_at: String,
    pub abs_path: String,
    pub exists: bool,
    pub size_bytes: u64,
    pub preview_data_url: String,
    /// 是否是视频类资产（file 扩展名为 mp4 / webm / mov）。
    #[serde(default)]
    pub is_video: bool,
    /// 视频超过上限（不返回 data URL，界面提示文件过大 / 用「定位文件」打开）。
    #[serde(default)]
    pub too_large: bool,
    /// 绑定 / 自身对应的全过程演示视频（项目内相对路径；空 = 未导入视频）。
    #[serde(default)]
    pub video: String,
    #[serde(default)]
    pub video_exists: bool,
    #[serde(default)]
    pub video_too_large: bool,
    /// 视频播放用 data URL（≤ 200MB；本地读取，不上传）。
    #[serde(default)]
    pub video_data_url: String,
    /// 视频的本地资源协议 URL（forgeasset://，支持 Range 流式播放；小程序 / 大视频用）。
    #[serde(default)]
    pub video_url: String,
    /// 自动切帧生成的演示动图（APNG）相对路径与 data URL，以及帧数 / fps / 网格。
    #[serde(default)]
    pub demo: String,
    #[serde(default)]
    pub demo_exists: bool,
    #[serde(default)]
    pub demo_data_url: String,
    #[serde(default)]
    pub demo_frames: u32,
    #[serde(default)]
    pub demo_fps: u32,
    #[serde(default)]
    pub demo_rows: u32,
    #[serde(default)]
    pub demo_cols: u32,
    /// 自动画面质检问题与是否阻断。
    #[serde(default)]
    pub visual_issues: Vec<String>,
    #[serde(default)]
    pub visual_blocking: bool,
    /// 透明背景抠图版本（生成资产 = 自身 file；手动素材 = `<id>-cut.png`）。
    #[serde(default)]
    pub cutout: String,
    /// 该资产绑定的骨架运动参考（工具箱图鉴 id；空 = AI 自生成）。
    #[serde(default)]
    pub motion_ref: String,
    /// 身份参考立绘与一致度（整身配色 / 头部发型 / 视觉判定摘要）。
    #[serde(default)]
    pub identity_ref: String,
    #[serde(default)]
    pub identity_score: f32,
    #[serde(default)]
    pub identity_head_score: f32,
    #[serde(default)]
    pub identity_judge: String,
    #[serde(default)]
    pub action_judge: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetLibraryState {
    pub project: String,
    pub style: Option<AssetStyle>,
    pub assets: Vec<LibraryAssetView>,
    pub total: usize,
    pub confirmed: usize,
    pub stale: usize,
    pub unconfirmed: usize,
    pub style_name: String,
    pub flow: AssetFlowState,
    pub asset_prompt: String,
    pub ui_prompt: String,
    pub ui_issues: Vec<String>,
    /// 动作资产缺口（技能需要有精灵图或骨骼动画；劈砍需要有对应动作资产）。
    #[serde(default)]
    pub action_issues: Vec<String>,
    /// 资产画面质检问题（聚合：`资产名：问题`）。
    #[serde(default)]
    pub visual_issues: Vec<String>,
    /// 资产规划 / 归类结果（`.forge/game-asset-plan.json`；未规划时为 null）。
    #[serde(default)]
    pub plan: Option<crate::game_asset_plan::AssetPlan>,
    pub updated_at: String,
    pub path: String,
    pub preview_dir: String,
    #[serde(default = "default_local_only")]
    pub local_only: bool,
}

/// 给流程条 / 小游戏流程用的小结（不含大预览数据）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetFlowSummary {
    pub style_done: bool,
    pub assets_generated: bool,
    pub assets_done: bool,
    pub confirmed_done: bool,
    pub ui_done: bool,
    pub ready: bool,
    pub stale_count: usize,
    pub unconfirmed_count: usize,
    pub hint: String,
}

fn library_path(project_dir: &Path) -> PathBuf {
    project_dir.join(GAME_ASSET_LIBRARY_REL)
}

fn preview_dir(project_dir: &Path) -> PathBuf {
    project_dir.join(ASSET_PREVIEW_DIR_REL)
}

fn require_minigame(project_dir: &Path) -> Result<crate::generator::ProjectMeta, String> {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return Err("小游戏美术资产库仅用于小游戏项目".to_string());
    }
    Ok(meta)
}

/// 归一相对路径：拒绝绝对路径、盘符、`..`、空字符与空路径。
fn sanitize_rel(raw: &str) -> Option<String> {
    let s = raw.trim().replace('\\', "/");
    if s.is_empty() || s.contains('\0') || s.starts_with('/') {
        return None;
    }
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in s.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn read_library_file(project_dir: &Path) -> Result<Option<LibraryFile>, String> {
    let path = library_path(project_dir);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("读取美术资产库失败：{}；请检查项目目录权限后重试。", e))?;
    if raw.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str::<LibraryFile>(&raw).map(Some).map_err(|e| {
        format!(
            "美术资产库文件 .forge/game-asset-library.json 无法解析：{}。请修复该文件内容，或从项目检查点恢复后重试（Forge 不会自动覆盖或删除你的文件）。",
            e
        )
    })
}

fn write_library_file(project_dir: &Path, file: &mut LibraryFile) -> Result<(), String> {
    crate::generator::ensure_forge_ignored(project_dir);
    file.version = 1;
    let now = now_iso();
    file.updated_at = now.clone();
    // 流程进度写入文件（`.forge/game-asset-library.json` 的 progress 字段）。
    let flow = compute_flow(project_dir, file);
    file.progress = AssetProgress {
        style_done: flow.style_done,
        assets_done: flow.assets_done,
        confirmed_done: flow.confirmed_done,
        ui_done: flow.ui_done,
        updated_at: now,
    };
    let path = library_path(project_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建 .forge 目录失败：{}；请检查项目目录权限后重试。", e))?;
    }
    let text = serde_json::to_string_pretty(file)
        .map_err(|e| format!("整理美术资产库失败：{}；请重试。", e))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp, format!("{}\n", text))
        .map_err(|e| format!("写入美术资产库失败：{}；请检查项目目录权限后重试。", e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("保存美术资产库失败：{}；请重试。", e)
    })
}

// ---------------- 设计预设 → 风格令牌 ----------------

fn value_str(v: &serde_json::Value, ptr: &str) -> String {
    v.pointer(ptr)
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_string()
}

fn value_nums(v: &serde_json::Value, ptr: &str) -> Vec<u32> {
    v.pointer(ptr)
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|n| n.as_f64())
                .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 400.0)
                .map(|n| n.round() as u32)
                .collect()
        })
        .unwrap_or_default()
}

fn safe_color(raw: &str, fallback: &str) -> String {
    let s = raw.trim();
    let ok = if let Some(hex) = s.strip_prefix('#') {
        (hex.len() == 3 || hex.len() == 4 || hex.len() == 6 || hex.len() == 8)
            && hex.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        false
    };
    if ok {
        s.to_string()
    } else {
        fallback.to_string()
    }
}

fn tokens_from_preset(preset: &serde_json::Value) -> StyleTokens {
    let font_family = value_str(preset, "/typography/fontFamily");
    let mut sizes_px = value_nums(preset, "/typography/sizesPx");
    let mut spacing_px = value_nums(preset, "/spacing/scalePx");
    let mut radius_px = value_nums(preset, "/radiusShadow/radiusPx");
    if sizes_px.is_empty() {
        sizes_px = vec![12, 14, 16, 20, 25, 31];
    }
    if spacing_px.is_empty() {
        spacing_px = vec![0, 4, 8, 12, 16, 24, 32];
    }
    if radius_px.is_empty() {
        radius_px = vec![0, 6, 12];
    }
    StyleTokens {
        primary: safe_color(&value_str(preset, "/colors/semantic/primary"), "#1f5eff"),
        background: safe_color(&value_str(preset, "/colors/semantic/background"), "#ffffff"),
        surface: safe_color(&value_str(preset, "/colors/semantic/surface"), "#f7f7f5"),
        text: safe_color(&value_str(preset, "/colors/semantic/text"), "#1a1a1a"),
        muted: safe_color(&value_str(preset, "/colors/semantic/muted"), "#6b6b6b"),
        border: safe_color(&value_str(preset, "/colors/semantic/border"), "#e3e3df"),
        success: safe_color(&value_str(preset, "/colors/semantic/success"), "#1f7a4d"),
        warning: safe_color(&value_str(preset, "/colors/semantic/warning"), "#b26a00"),
        danger: safe_color(&value_str(preset, "/colors/semantic/danger"), "#d33a2c"),
        font_family: if font_family.is_empty() {
            "system-ui, -apple-system, 'PingFang SC', sans-serif".to_string()
        } else {
            font_family
        },
        sizes_px,
        spacing_px,
        radius_px,
    }
}

fn default_tokens() -> StyleTokens {
    tokens_from_preset(&serde_json::json!({}))
}

fn resolve_style(preset_id: &str, config_dir: Option<&Path>) -> Result<AssetStyle, String> {
    let id = preset_id.trim();
    if id.is_empty() {
        return Err("请先选择美术风格预设（复用设计规范预设令牌），再生成资产。".to_string());
    }
    let preset = crate::design_presets::find_preset_with(config_dir, id).ok_or_else(|| {
        format!(
            "未找到设计预设「{}」；请在风格下拉里重新选择，或在设置里新建自定义预设后重试。",
            id
        )
    })?;
    let prompt = crate::design_presets::preset_prompt_with(config_dir, id, None).unwrap_or_default();
    let name = value_str(&preset, "/name");
    Ok(AssetStyle {
        preset_id: id.to_string(),
        preset_name: if name.is_empty() {
            id.to_string()
        } else {
            name
        },
        prompt,
        tokens: tokens_from_preset(&preset),
        updated_at: now_iso(),
    })
}

fn nums_text(nums: &[u32]) -> String {
    nums.iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// 资产与 UI 共用的风格令牌文本块。
pub fn token_block(style: &AssetStyle) -> String {
    let t = &style.tokens;
    format!(
        "风格预设：{}（{}）\n主色 {} · 背景 {} · 面板 {} · 正文 {} · 次要文字 {} · 描边 {} · 成功 {} · 警告 {} · 危险 {}\n字体 {} · 字号刻度 {} · 间距刻度 {} · 圆角刻度 {}",
        style.preset_name,
        style.preset_id,
        t.primary,
        t.background,
        t.surface,
        t.text,
        t.muted,
        t.border,
        t.success,
        t.warning,
        t.danger,
        t.font_family,
        nums_text(&t.sizes_px),
        nums_text(&t.spacing_px),
        nums_text(&t.radius_px),
    )
}

fn style_prompt_block(style: &AssetStyle) -> String {
    let mut out = format!("【美术风格令牌：{}】\n", style.preset_name);
    if !style.prompt.trim().is_empty() {
        out.push_str(style.prompt.trim());
        out.push('\n');
    }
    out.push_str(&token_block(style));
    out.push('\n');
    // 画风硬约束：资产与 UI 必须真按画风做（禁贴片假人 / 默认 UI / 程序化绘制整包糊弄 / 色板锁定）
    out.push_str(crate::style_guard::block());
    out.push('\n');
    out
}

// ---------------- SVG 预览与校验 ----------------

fn safe_id_part(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "asset".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn preview_rel_for(id: &str) -> String {
    format!("{}/{}.svg", ASSET_PREVIEW_DIR_REL, safe_id_part(id))
}

fn category_shape(category: &str, t: &StyleTokens) -> String {
    let primary = safe_color(&t.primary, "#1f5eff");
    let surface = safe_color(&t.surface, "#f7f7f5");
    let border = safe_color(&t.border, "#e3e3df");
    let text = safe_color(&t.text, "#1a1a1a");
    let muted = safe_color(&t.muted, "#6b6b6b");
    let warning = safe_color(&t.warning, "#b26a00");
    let success = safe_color(&t.success, "#1f7a4d");
    let danger = safe_color(&t.danger, "#d33a2c");
    match normalize_category(category).as_str() {
        "character" => format!(
            r##"<circle cx="160" cy="80" r="30" fill="{p}" opacity="0.92"/><rect x="122" y="112" width="76" height="58" rx="22" fill="{p}"/><rect x="136" y="170" width="18" height="22" rx="7" fill="{t}"/><rect x="166" y="170" width="18" height="22" rx="7" fill="{t}"/><circle cx="150" cy="78" r="4" fill="{bg}"/><circle cx="170" cy="78" r="4" fill="{bg}"/><path d="M150 94 Q160 102 170 94" stroke="{bg}" stroke-width="3" fill="none" stroke-linecap="round"/><rect x="104" y="118" width="14" height="36" rx="7" fill="{s}" stroke="{b}" stroke-width="2"/>"##,
            p = primary,
            t = text,
            s = surface,
            b = border,
            bg = safe_color(&t.background, "#ffffff"),
        ),
        "scene" => format!(
            r##"<circle cx="258" cy="56" r="24" fill="{w}" opacity="0.85"/><path d="M0 176 L92 84 L154 142 L214 78 L320 168 L320 200 L0 200 Z" fill="{p}" opacity="0.82"/><path d="M0 186 L74 132 L138 172 L210 128 L320 190 L320 200 L0 200 Z" fill="{s}" stroke="{b}" stroke-width="2"/><rect x="24" y="164" width="12" height="22" rx="4" fill="{su}"/><rect x="284" y="158" width="12" height="28" rx="4" fill="{su}"/>"##,
            p = primary,
            s = surface,
            b = border,
            w = warning,
            su = success,
        ),
        "prop" => format!(
            r##"<polygon points="160,62 214,100 214,154 160,186 106,154 106,100" fill="{p}" opacity="0.9"/><polygon points="160,62 214,100 160,130 106,100" fill="{bg}" opacity="0.35"/><path d="M160 62 L160 130" stroke="{bg}" stroke-width="3" opacity="0.6"/><circle cx="252" cy="70" r="10" fill="{w}"/><circle cx="72" cy="146" r="7" fill="{su}"/><circle cx="246" cy="158" r="6" fill="{d}"/>"##,
            p = primary,
            bg = safe_color(&t.background, "#ffffff"),
            w = warning,
            su = success,
            d = danger,
        ),
        "animation" => format!(
            r##"<g stroke="{b}" stroke-width="2" fill="{s}"><rect x="74" y="48" width="52" height="72" rx="10"/><rect x="134" y="48" width="52" height="72" rx="10"/><rect x="194" y="48" width="52" height="72" rx="10"/></g><path d="M84 68 Q100 88 116 68" stroke="{p}" stroke-width="5" fill="none" stroke-linecap="round"/><path d="M144 68 Q160 88 176 68" stroke="{p}" stroke-width="5" fill="none" stroke-linecap="round"/><path d="M204 68 Q220 88 236 68" stroke="{p}" stroke-width="5" fill="none" stroke-linecap="round"/><circle cx="96" cy="106" r="6" fill="{p}"/><circle cx="168" cy="106" r="6" fill="{p}"/><circle cx="232" cy="106" r="6" fill="{p}"/><path d="M92 150 L236 130" stroke="{w}" stroke-width="7" stroke-linecap="round"/><path d="M118 166 L244 146" stroke="{p}" stroke-width="5" stroke-linecap="round" opacity="0.75"/><circle cx="156" cy="60" r="7" fill="{su}"/><circle cx="214" cy="60" r="7" fill="{su}"/>"##,
            p = primary,
            s = surface,
            b = border,
            w = warning,
            su = success,
        ),
        "ui" => format!(
            r##"<rect x="108" y="42" width="104" height="150" rx="16" fill="{s}" stroke="{b}" stroke-width="3"/><rect x="120" y="54" width="80" height="12" rx="6" fill="{p}"/><rect x="120" y="78" width="80" height="38" rx="8" fill="{p}" opacity="0.18" stroke="{p}" stroke-width="2"/><rect x="130" y="90" width="34" height="8" rx="4" fill="{t}"/><rect x="130" y="102" width="52" height="6" rx="3" fill="{m}"/><rect x="120" y="124" width="80" height="26" rx="8" fill="{p}"/><rect x="138" y="133" width="44" height="8" rx="4" fill="{bg}"/><rect x="120" y="158" width="38" height="22" rx="6" fill="{s}" stroke="{b}" stroke-width="2"/><rect x="162" y="158" width="38" height="22" rx="6" fill="{s}" stroke="{b}" stroke-width="2"/>"##,
            p = primary,
            s = surface,
            b = border,
            t = text,
            m = muted,
            bg = safe_color(&t.background, "#ffffff"),
        ),
        _ => format!(
            r##"<rect x="78" y="114" width="22" height="42" rx="8" fill="{p}" opacity="0.6"/><rect x="112" y="92" width="22" height="64" rx="8" fill="{p}" opacity="0.75"/><rect x="146" y="68" width="22" height="88" rx="8" fill="{p}"/><rect x="180" y="96" width="22" height="60" rx="8" fill="{p}" opacity="0.75"/><rect x="214" y="80" width="22" height="76" rx="8" fill="{p}" opacity="0.6"/><rect x="248" y="108" width="22" height="48" rx="8" fill="{w}"/><circle cx="236" cy="54" r="10" fill="{su}"/>"##,
            p = primary,
            w = warning,
            su = success,
        ),
    }
}

fn render_asset_svg(name: &str, category: &str, style: &AssetStyle) -> String {
    let t = &style.tokens;
    let primary = safe_color(&t.primary, "#1f5eff");
    let background = safe_color(&t.background, "#ffffff");
    let surface = safe_color(&t.surface, "#f7f7f5");
    let text = safe_color(&t.text, "#1a1a1a");
    let muted = safe_color(&t.muted, "#6b6b6b");
    let border = safe_color(&t.border, "#e3e3df");
    let cat = normalize_category(category);
    let cat_label = category_label(&cat);
    let display = clip_chars(name, 16);
    let escaped_name = xml_escape(name);
    let escaped_display = xml_escape(&display);
    let escaped_cat = xml_escape(cat_label);
    let shape = category_shape(&cat, t);
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200" viewBox="0 0 320 200" role="img" aria-label="{name}">
<title>{name}</title>
<rect width="320" height="200" rx="14" fill="{bg}"/>
<rect x="10" y="10" width="300" height="180" rx="12" fill="{surface}" stroke="{border}" stroke-width="2"/>
<rect x="18" y="18" width="86" height="24" rx="12" fill="{primary}" opacity="0.16"/>
<text x="61" y="34" text-anchor="middle" font-size="12" font-family="{font}" font-weight="700" fill="{primary}">{cat}</text>
{shape}
<text x="160" y="190" text-anchor="middle" font-size="13" font-family="{font}" font-weight="600" fill="{text}">{display}</text>
</svg>"##,
        name = escaped_name,
        bg = background,
        surface = surface,
        border = border,
        primary = primary,
        font = xml_escape(&t.font_family),
        cat = escaped_cat,
        shape = shape,
        text = text,
        display = escaped_display,
    )
}

/// 产物非空白 / 非占位校验：生成的资产预览 SVG 必须完整、有内容且包含当前风格令牌。
pub fn validate_asset_svg(svg: &str, style: &AssetStyle, name: &str) -> Result<(), String> {
    let trimmed = svg.trim();
    if trimmed.len() < 180 {
        return Err("资产预览内容过短（疑似空白页）".to_string());
    }
    if !trimmed.starts_with("<svg") || !trimmed.ends_with("</svg>") {
        return Err("资产预览 SVG 结构不完整".to_string());
    }
    if !trimmed.contains("viewBox=\"0 0 320 200\"") {
        return Err("资产预览缺少尺寸 / viewBox".to_string());
    }
    if !trimmed.contains(&xml_escape(name)) {
        return Err("资产预览缺少资产名称".to_string());
    }
    if !trimmed.contains(&style.tokens.primary) {
        return Err("资产预览未继承当前风格主色令牌".to_string());
    }
    if has_placeholder(trimmed) {
        return Err("资产预览里还留着占位内容".to_string());
    }
    Ok(())
}

/// 取美术风格提示词里的「风格配方」段（游戏美术风格预设）：完整保留色板 / 视觉拆解 / 中英文配方，
/// 截到 design 令牌段（字号刻度）之前；没有风格配方的普通设计预设按原样取前 max 字。
fn style_recipe_excerpt(prompt: &str, max: usize) -> String {
    if let Some(pos) = prompt.find("【风格配方") {
        let tail = &prompt[pos..];
        let end = tail.find("字号刻度").unwrap_or(tail.len());
        return tail[..end].trim().chars().take(max).collect();
    }
    prompt.chars().take(max).collect()
}

fn doubao_prompt(style: &AssetStyle, name: &str, category: &str, usage: &str) -> String {
    let style_name = if style.preset_name.trim().is_empty() {
        "游戏美术风格"
    } else {
        style.preset_name.trim()
    };
    let primary = safe_color(&style.tokens.primary, "#1f5eff");
    let is_ui = normalize_category(category) == "ui";
    let category_hint = match normalize_category(category).as_str() {
        "character" => "单一角色、单一姿势的全身立绘（不要多姿势 / 多角度 / 分格 / 设定集），居中构图、主体占画面 70~80%、轮廓锐利边缘清晰，纯白或单一纯色干净背景（无渐变 / 无地面阴影 / 无烟雾 / 无光晕外溢 / 无暗角），不要景深 / 柔焦 / 模糊，适合自动抠成透明底用于 2D 横版游戏",
        "scene" => "单张完整的横向 16:9 宽幅场景原画 / 关卡背景（不要分格、不要多联画、不要重复排列同一建筑），远近层次清晰、主体对比度高、不要整幅景深模糊，适合 2D 横版游戏 cover 铺满",
        "ui" => "游戏 UI / HUD 组件素材图，把多个独立部件（血条底框、头像框、金币 / 道具图标、按钮、面板、开始 / 结算界面部件）按等距网格整齐排在一张图上，每个部件等大、四周留 8% 空隙、不跨格不粘连、边缘锐利、无光晕溢出、无透视变形、背景统一干净，方便裁切后用于游戏界面与 HUD，适合 2D 游戏界面使用",
        "animation" => "游戏动作帧 / 特效序列精灵图：严格按下方「动作姿态计划」规定的列 × 行网格排满（格子总数与计划帧数一致，不能多画 / 少画 / 合并帧 / 改行列），每格等大、每格只放一个完整帧、不跨格不裁切武器披风尾巴；纯白或单一纯色干净背景（无地面投影 / 无场景 / 无渐变 / 无烟雾，生成后自动抠成透明 PNG）；不要水印 / 文字 / 模糊；适合按网格切分播放",
        "audio" => "音效 / 音乐封面图标，主体明确、轮廓清晰，适合游戏内提示与资产列表展示",
        _ => "单张道具 / 方块图标：只画 1 个完整独立主体、居中占画面 70%，纯白或单一纯色干净背景，轮廓锐利、无光晕溢出；禁止多个副本并排 / 多格图集 / 重复阵列 / 网格线 / 文字水印，适合自动抠成透明底用于 2D 游戏棋盘与拾取展示",
    };
    let usage = usage.trim();
    let mut out = format!(
        "{style_name}游戏美术资产：{name}。用途：{}。{category_hint}。主色参考：{primary}。",
        if usage.is_empty() { "游戏内美术资产" } else { usage }
    );
    if !style.prompt.trim().is_empty() {
        let excerpt = style_recipe_excerpt(&style.prompt, 1100);
        out.push_str(&format!("风格设定：{}。", excerpt.replace('\n', " ")));
    }
    let is_anim = normalize_category(category) == "animation";
    if is_anim {
        out.push_str("高质量游戏动作素材，严格按动作姿态计划的等距网格排满、连续帧姿态变化清晰、节奏连贯，角色或特效轮廓统一且边缘锐利；不要景深 / 运动模糊 / 强泛光；画面中不要出现任何文字、数字、水印、logo 或边框。");
    } else if is_ui {
        // 界面类资产会被 UI 设计稿 / HUD 直接引用裁切，禁用文字与整幅单图构图，避免生成带文字 / 水印的整张拼图
        out.push_str("高质量游戏界面素材，细节精致但不过曝、各部件边缘锐利清晰、彼此独立不粘连、无光晕溢出；画面中不要出现任何文字、数字、水印、logo 或界面文字，不要画成单幅完整场景、整页界面截图或带透视的 3D 渲染。");
    } else {
        out.push_str("高质量游戏美术，细节精致、边缘锐利、主体清晰、构图完整，避免景深柔焦与大面积泛光；画面中不要出现任何文字、水印、logo、边框或界面文字。");
    }
    out
}

/// 资产生图完整提示词：基础风格提示词 + 动作姿态规范（动画类按动作名追加对应节拍）。
fn doubao_prompt_with_actions(
    project_dir: &Path,
    style: &AssetStyle,
    name: &str,
    category: &str,
    usage: &str,
    anim_type: &str,
    actions: &str,
    motion_id: Option<&str>,
) -> String {
    // 资产规划里的 `[ref:<角色 id>]` 是内部身份参考标记，不进生图提示词文本。
    let clean_usage = crate::game_asset_plan::strip_ref_token(usage);
    // 非动画单图资产：清掉用途里的图集规格 + 强约束只画 1 个完整主体（防多份复制 / 网格拼图）。
    let cat_probe = normalize_category(category);
    let clean_usage = if cat_probe != "animation" && cat_probe != "ui" {
        sanitize_single_asset_usage(&clean_usage, &cat_probe)
    } else {
        clean_usage
    };
    let mut base = doubao_prompt(style, name, category, &clean_usage);
    let cat = normalize_category(category);
    if cat == "animation" && normalize_anim_type(anim_type) != "video" {
        base.push('\n');
        base.push_str(&crate::game_pose::pose_spec_for_actions_with_type(actions, name, usage, anim_type));
        // 骨架运动参考：资产单独指定了骨架运动 → 用强制参考；否则用项目级已选（工具箱「骨架运动图鉴」）
        let forced = motion_id
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .and_then(crate::motion_atlas::motion_ref_prompt);
        if let Some(p) = forced {
            base.push_str(&p);
        } else {
            base.push_str(&crate::motion_atlas::selected_refs_prompt(project_dir));
        }
        if normalize_anim_type(anim_type) == "effect" {
            // 特效序列帧：禁止把角色画进特效格（实测模型会画成持剑角色挥砍图）
            base.push_str("\n纯特效序列帧硬性要求：画面里只允许刀光 / 斩击弧线 / 冲击波 / 粒子 / 能量残影的阶段变化，禁止出现任何人物、角色身体、手、脸或握持武器的人；每格只画对应阶段的特效本体，格子数严格等于计划帧数。");
        } else {
            base.push_str("\n角色动作硬性要求：动作角色必须与主角 / 敌人立绘保持同一角色设计（同发型、同配色、同服装 / 盔甲 / 武器、同画风），不要换成另一个角色；动作节拍必须按上面的逐格计划画清楚，不能多格几乎一样或只是站着举武器。");
        }
        // 构图安全区与连贯性（实测：人物 / 武器 / 刀光越出格子会被网格切帧裁掉，呈现「人物不完整」）
        base.push_str("\n构图安全区与连贯性（硬性）：每一格里的角色 / 武器 / 披风 / 盾牌 / 刀光 / 特效必须完整落在本格内并居中，四周至少留 8% 纯背景安全空白（头顶、脚底、左右都不贴边、不越格、不跨格）；所有帧角色大小一致、脚底基线一致、统一面朝画面右侧（朝左由游戏翻转精灵实现，不要画反向帧），帧与帧之间重心不要左右漂移；格子之间不要画任何分隔线 / 网格线 / 边框 / 文字。");
    } else if cat == "character" {
        base.push_str("\n构图：单一角色、单一姿势（待机站姿）完整居中，纯白或单一纯色干净背景（无渐变 / 无地面阴影 / 无文字 / 无水印），生成后自动抠成透明 PNG；这张立绘会作为该角色所有动作 / 技能精灵图（以及敌人 / 怪物动作）的唯一身份参考图——其他动作必须与它是同一个人，所以不要画多姿势 / 多角度 / 分格 / 设定集，也不要夸张遮挡脸的发型或姿势。");
    } else if cat == "prop" {
        base.push_str("\n构图：单一主体、单一姿势完整居中，纯白或单一纯色干净背景（无渐变 / 无地面阴影 / 无文字 / 无水印），生成后自动抠成透明 PNG。");
    }
    base
}

fn image_ext_from_bytes(bytes: &[u8], content_type: Option<&str>) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else if content_type
        .map(|c| c.to_lowercase().contains("jpeg") || c.to_lowercase().contains("jpg"))
        .unwrap_or(false)
    {
        "jpg"
    } else if content_type
        .map(|c| c.to_lowercase().contains("webp"))
        .unwrap_or(false)
    {
        "webp"
    } else {
        "png"
    }
}

fn doubao_error_message(status: reqwest::StatusCode, body: &str) -> String {
    let msg = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.get("message").or_else(|| v.get("message")))
                .and_then(|m| m.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.trim().chars().take(300).collect());
    format!(
        "图像生成失败（HTTP {}）：{}。请检查当前通道（豆包 / 本地代理）的 API Key、模型名、地址与账号额度。",
        status.as_u16(),
        if msg.trim().is_empty() { "服务返回空错误" } else { msg.trim() }
    )
}

/// 当前图像模型 / 通道是否支持参考图（Seedream 4.0 `/images/generations` 的 `image` 字段）。
fn supports_reference_image(cfg: &DoubaoConfig) -> bool {
    let m = cfg.model.to_ascii_lowercase();
    let base = cfg.base_url.to_ascii_lowercase();
    m.contains("seedream-4")
        || m.contains("seedream4")
        || ((base.contains("volces.com") || base.contains("ark.cn")) && m.contains("seedream"))
}

fn is_local_gateway(cfg: &DoubaoConfig) -> bool {
    let b = cfg.base_url.to_ascii_lowercase();
    b.contains("127.0.0.1") || b.contains("localhost") || b.contains("0.0.0.0") || b.contains("[::1]")
}

/// 参考图传入方式：不同图像通道的图生图能力不一样，不能只用纯文本提示词「求」模型守住角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReferenceMode {
    /// 通道不支持参考图（只能纯文本生图 + 文字身份锁定）。
    None,
    /// Seedream 4 / 方舟：`/images/generations` 的 `image` 字段。
    Inline,
    /// 本地代理网关：`/images/edits` 图生图（模型自动用 `-edit` 变体，参考图走 `image` data URL）。
    EditEndpoint,
}

fn reference_mode(cfg: &DoubaoConfig) -> ReferenceMode {
    if supports_reference_image(cfg) {
        ReferenceMode::Inline
    } else if is_local_gateway(cfg) {
        ReferenceMode::EditEndpoint
    } else {
        ReferenceMode::None
    }
}

/// 本地网关图生图模型名：默认 `cn:hunyuan-image-alpha` → `cn:hunyuan-image-alpha-edit`；
/// 配置里已经写了 `-edit` 模型的直接用。
fn edit_model_for(cfg: &DoubaoConfig) -> String {
    let m = cfg.model.trim();
    if m.to_ascii_lowercase().contains("edit") {
        m.to_string()
    } else {
        format!("{}-edit", m)
    }
}

fn reference_data_url(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    Some(format!("data:{};base64,{}", mime, STANDARD.encode(bytes)))
}

fn doubao_error_from_code(code: u16, text: &str) -> String {
    if code == 0 {
        return text.to_string();
    }
    match reqwest::StatusCode::from_u16(code) {
        Ok(st) => doubao_error_message(st, text),
        Err(_) => format!("图像生成失败（HTTP {}）：{}", code, text.trim().chars().take(300).collect::<String>()),
    }
}

fn doubao_image_request(
    client: &reqwest::blocking::Client,
    cfg: &DoubaoConfig,
    model: &str,
    endpoint: &str,
    prompt: &str,
    image: Option<&str>,
) -> Result<Vec<u8>, (u16, String)> {
    let url = format!("{}{}", cfg.base_url.trim_end_matches('/'), endpoint);
    let mut payload = serde_json::json!({
        "model": model,
        "prompt": prompt,
        "size": "1024x1024",
        "response_format": "url",
        "watermark": false,
    });
    if let Some(img) = image {
        // 参考图（身份参考 / 图生图）：Seedream 4.0 `image` 字段或本地网关 `/images/edits` 的 `image` data URL
        payload["image"] = serde_json::Value::String(img.to_string());
    }
    let resp = client
        .post(&url)
        .header(reqwest::header::AUTHORIZATION, format!("Bearer {}", cfg.api_key))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&payload)
        .send()
        .map_err(|e| (0u16, format!("请求图像生成服务失败：{}。请检查本机网络后重试。", e)))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| (0u16, format!("读取图像生成返回失败：{}", e)))?;
    if !status.is_success() {
        return Err((status.as_u16(), text));
    }
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| (0u16, format!("图像生成返回不是合法 JSON：{}", e)))?;
    let item = v
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| (0u16, "图像生成没有返回图片：请检查模型名是否支持图像生成".to_string()))?;
    if let Some(b64) = item.get("b64_json").and_then(|x| x.as_str()).filter(|s| !s.trim().is_empty()) {
        let bytes = STANDARD
            .decode(b64.trim())
            .map_err(|e| (0u16, format!("解码图像 b64_json 失败：{}", e)))?;
        if bytes.len() > 1000 {
            return Ok(bytes);
        }
        return Err((0u16, "图像生成返回的图片数据过短".into()));
    }
    let image_url = item
        .get("url")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| (0u16, "图像生成返回里没有图片 URL 或 b64_json".to_string()))?;
    let img_resp = client
        .get(image_url)
        .send()
        .map_err(|e| (0u16, format!("下载生成图片失败：{}", e)))?;
    let st2 = img_resp.status();
    if !st2.is_success() {
        return Err((0u16, format!("下载生成图片失败（HTTP {}）", st2.as_u16())));
    }
    let ct = img_resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let bytes = img_resp
        .bytes()
        .map(|b| b.to_vec())
        .map_err(|e| (0u16, format!("读取生成图片失败：{}", e)))?;
    if bytes.len() < 1000 {
        return Err((0u16, "图像生成内容为空或过短".into()));
    }
    let _ext = image_ext_from_bytes(&bytes, ct.as_deref());
    Ok(bytes)
}

/// 生成图片：
/// - Seedream 4.0：参考图走 `/images/generations` 的 `image` 字段（HTTP 400 自动退回纯文本重试）；
/// - 本地代理网关：参考图走 `/images/edits` 图生图（模型自动推导 `-edit` 变体），失败时退回纯文生图；
/// - 其它通道：纯文本生图（后面仍会做身份一致性质检）。
pub(crate) fn doubao_generate_image(cfg: &DoubaoConfig, prompt: &str, reference: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("初始化图像生成请求客户端失败：{}", e))?;
    let ref_data = reference.and_then(reference_data_url);
    match (reference_mode(cfg), ref_data) {
        (ReferenceMode::Inline, Some(img)) => {
            match doubao_image_request(&client, cfg, &cfg.model, "/images/generations", prompt, Some(&img)) {
                Ok(bytes) => Ok(bytes),
                Err((code, text)) => {
                    // 通道 / 模型不支持参考图字段时，退回纯文本生图（后面仍会做一致性质检）
                    if code == 400 {
                        doubao_image_request(&client, cfg, &cfg.model, "/images/generations", prompt, None)
                            .map_err(|(c2, t2)| doubao_error_from_code(c2, &t2))
                    } else {
                        Err(doubao_error_from_code(code, &text))
                    }
                }
            }
        }
        (ReferenceMode::EditEndpoint, Some(img)) => {
            let edit_model = edit_model_for(cfg);
            match doubao_image_request(&client, cfg, &edit_model, "/images/edits", prompt, Some(&img)) {
                Ok(bytes) => Ok(bytes),
                Err((code, text)) => {
                    // 本地网关没有图生图接口 / 没有 -edit 模型 → 退回纯文生图（仍做一致性质检）
                    if matches!(code, 400 | 404 | 405 | 415 | 422) {
                        doubao_image_request(&client, cfg, &cfg.model, "/images/generations", prompt, None)
                            .map_err(|(c2, t2)| doubao_error_from_code(c2, &t2))
                    } else {
                        Err(doubao_error_from_code(code, &text))
                    }
                }
            }
        }
        _ => doubao_image_request(&client, cfg, &cfg.model, "/images/generations", prompt, None)
            .map_err(|(code, text)| doubao_error_from_code(code, &text)),
    }
}

/* ------------------------------------------------------------------ */
/* 角色身份一致性：参考立绘 + 配色相似度质检                             */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone)]
struct IdentityReference {
    /// 参考主资产 id（gen-character-hero / gen-character-enemy 等）
    id: String,
    /// 读取到的参考图相对路径（优先 -raw 原图，保证参考图干净）
    rel: String,
    bytes: Vec<u8>,
}

fn raw_backup_rel(rel: &str) -> Option<String> {
    let clean = rel.replace('\\', "/");
    let (dir, name) = clean.rsplit_once('/')?;
    if !name.to_ascii_lowercase().ends_with(".png") {
        return None;
    }
    let stem = &name[..name.len() - 4];
    if stem.ends_with("-raw") || stem.ends_with("-demo") || stem.ends_with("-cut") {
        return None;
    }
    Some(format!("{}/{}-raw.png", dir, stem))
}

/// 判断一个动作资产属于「主角」还是「敌人」身份（只对角色动作类生效）。
fn identity_side(id: &str, name: &str, usage: &str) -> Option<&'static str> {
    let hay = format!("{} {} {}", id, name, usage).to_lowercase();
    if ["enemy", "monster", "boss", "敌人", "怪物", "首领"].iter().any(|k| hay.contains(k)) {
        return Some("enemy");
    }
    if ["hero", "player", "主角", "玩家", "技能", "skill", "大招", "ult"]
        .iter()
        .any(|k| hay.contains(k))
    {
        return Some("hero");
    }
    None
}

fn is_bitmap_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        || bytes.starts_with(&[0xFF, 0xD8])
        || (bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

/// 为动作类资产找身份参考图：主角动作 → 主角立绘，敌人动作 → 敌人立绘。
fn identity_reference_for(
    project_dir: &Path,
    id: &str,
    name: &str,
    usage: &str,
    category: &str,
    anim_type: &str,
) -> Option<IdentityReference> {
    if normalize_category(category) != "animation" {
        return None;
    }
    let at = normalize_anim_type(anim_type);
    if at == "video" || at == "effect" {
        return None;
    }
    // 0) 资产规划里显式指定了参考角色（`；参考角色：[ref:<角色资产 id>]`）：
    //    直接找该角色立绘（即使角色刚在同一次批量生成里落盘、库文件还没写回也能从预览路径读到）。
    if let Some(ref_id) = crate::game_asset_plan::extract_ref_id(usage) {
        let file = read_library_file(project_dir).ok().flatten().unwrap_or_default();
        let mut cands: Vec<(String, String)> = Vec::new();
        if let Some(a) = file.assets.iter().find(|a| a.id == ref_id) {
            let rel = if !a.file.trim().is_empty() {
                a.file.clone()
            } else {
                a.cutout.clone()
            };
            cands.push((a.id.clone(), rel));
        }
        cands.push((
            ref_id.clone(),
            format!("{}/{}.png", ASSET_PREVIEW_DIR_REL, ref_id),
        ));
        if let Some(r) = read_identity_candidate(project_dir, cands) {
            return Some(r);
        }
    }
    let side = identity_side(id, name, usage)?;
    let want_id = if side == "enemy" { "gen-character-enemy" } else { "gen-character-hero" };
    let file = read_library_file(project_dir).ok().flatten().unwrap_or_default();
    let mut cands: Vec<(String, String)> = Vec::new();
    for a in &file.assets {
        if normalize_category(&a.category) != "character" {
            continue;
        }
        let hay = format!("{} {} {}", a.id, a.name, a.usage).to_lowercase();
        let matched = a.id == want_id
            || if side == "enemy" {
                ["敌人", "enemy", "怪物", "monster", "boss"].iter().any(|k| hay.contains(k))
            } else {
                ["主角", "玩家", "hero", "player"].iter().any(|k| hay.contains(k))
            };
        if matched {
            let rel = if !a.file.trim().is_empty() { a.file.clone() } else { a.cutout.clone() };
            cands.push((a.id.clone(), rel));
        }
    }
    cands.push((want_id.to_string(), format!("{}/{}.png", ASSET_PREVIEW_DIR_REL, want_id)));
    read_identity_candidate(project_dir, cands)
}

/// 逐个候选角色读取参考图（优先 `-raw` 原图，其次登记文件 / 标准预览路径）。
fn read_identity_candidate(
    project_dir: &Path,
    cands: Vec<(String, String)>,
) -> Option<IdentityReference> {
    for (cid, file_rel) in cands {
        let mut tries: Vec<String> = Vec::new();
        if let Some(raw) = raw_backup_rel(&file_rel) {
            tries.push(raw);
        }
        if !file_rel.trim().is_empty() {
            tries.push(file_rel.clone());
        }
        for ext in ["png", "jpg", "jpeg", "webp"] {
            tries.push(format!("{}/{}-raw.{}", ASSET_PREVIEW_DIR_REL, cid, ext));
            tries.push(format!("{}/{}.{}", ASSET_PREVIEW_DIR_REL, cid, ext));
        }
        let mut seen: HashSet<String> = HashSet::new();
        for rel in tries {
            let Some(clean) = sanitize_rel(&rel) else { continue };
            if !seen.insert(clean.clone()) {
                continue;
            }
            let ext = Path::new(&clean)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                continue;
            }
            let p = project_dir.join(&clean);
            if !p.is_file() {
                continue;
            }
            let Ok(bytes) = fs::read(&p) else { continue };
            if bytes.len() < 200 || bytes.len() as u64 > MAX_PREVIEW_IMAGE_BYTES || !is_bitmap_magic(&bytes) {
                continue;
            }
            return Some(IdentityReference { id: cid, rel: clean, bytes });
        }
    }
    None
}

/// 身份一致提示词：参考图是唯一身份来源，只改动作姿态不重设计角色。
fn identity_prompt_block(r: &IdentityReference) -> String {
    format!(
        "\n\n【身份一致锁定（参考角色立绘：{}；参考图已随请求附带，图生图时是底图 / 身份来源）】\n必须以随请求附带的参考立绘里的角色为唯一身份来源：新图必须是同一个角色——脸型、发型发色、头饰 / 头盔、肤色、性别与年龄感、服装 / 盔甲结构、披风与护肩、主配色、标志性配饰、武器外观与长度（参考图有盾牌等装备要保留）、体型比例、描边与上色画风（写实厚涂 / 动漫赛璐璐不能换）全部一致；只改变动作姿态与帧格布局，把参考图的角色逐格重画成动作帧。禁止重新设计角色、换画风、换衣服 / 配色 / 武器、加参考图没有的头盔 / 王冠 / 翅膀、变成「同系列另一个角色」；参考图里的排版 / 姿势 / 背景不要照搬，只取角色外观。若无法完全复刻，优先保住画风 + 发型发色 + 盔甲主配色 + 武器这四个身份特征。",
        r.id
    )
}

/* ------------------------------------------------------------------ */
/* 视觉一致性质检（本地网关多模态模型：两张图是不是同一个角色）            */
/* ------------------------------------------------------------------ */

/// 本地网关视觉判定使用的多模态文本模型（WorkBuddy 网关内置）。
const VISION_JUDGE_MODEL: &str = "cn:fast-model";

/// 视觉一致性质检结论。
#[derive(Debug, Clone)]
struct IdentityVerdict {
    same: bool,
    confidence: f32,
    reason: String,
}

impl IdentityVerdict {
    fn summary(&self) -> String {
        format!(
            "{}（{:.0}%）：{}",
            if self.same { "同角色" } else { "不是同一角色" },
            self.confidence * 100.0,
            clip_chars(&self.reason, 60)
        )
    }
}

/// 取文本里第一个 `{` 到最后一个 `}` 之间的 JSON 对象（模型可能夹带解释 / 代码块）。
fn extract_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end <= start {
        return None;
    }
    Some(&text[start..=end])
}

fn json_bool_field(v: &serde_json::Value, keys: &[&str]) -> Option<bool> {
    for k in keys {
        match v.get(*k) {
            Some(serde_json::Value::Bool(b)) => return Some(*b),
            Some(serde_json::Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "是" => return Some(true),
                "false" | "no" | "否" => return Some(false),
                _ => {}
            },
            Some(serde_json::Value::Number(n)) => {
                if let Some(i) = n.as_i64() {
                    return Some(i != 0);
                }
            }
            _ => {}
        }
    }
    None
}

fn json_u32_field(v: &serde_json::Value, keys: &[&str]) -> Option<u32> {
    for k in keys {
        if let Some(n) = v.get(*k) {
            if let Some(i) = n.as_u64() {
                return Some(i as u32);
            }
            if let Some(f) = n.as_f64() {
                return Some(f.round().max(0.0) as u32);
            }
            if let Some(s) = n.as_str() {
                let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
                if let Ok(i) = digits.parse::<u32>() {
                    return Some(i);
                }
            }
        }
    }
    None
}

/// 解析视觉判定返回的 JSON（容忍字符串布尔、百分比置信度、代码块 / 夹带解释）。
fn parse_identity_verdict(text: &str) -> Option<IdentityVerdict> {
    let v: serde_json::Value = serde_json::from_str(extract_json_object(text)?).ok()?;
    let same = json_bool_field(&v, &["same"])?;
    let raw = v
        .get("confidence")
        .and_then(|c| c.as_f64().or_else(|| c.as_str().and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok())))
        .unwrap_or(0.8);
    let confidence = if raw > 1.0 { (raw / 100.0).clamp(0.0, 1.0) } else { raw.clamp(0.0, 1.0) } as f32;
    let reason = v
        .get("reason")
        .and_then(|r| r.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Some(IdentityVerdict { same, confidence, reason })
}

/// 把项目内图片最近邻缩到最长边 ≤ `max_side`、合成白底后编码成 PNG data URL，供视觉判定使用。
fn judge_image_data_url(path: &Path, max_side: u32) -> Option<String> {
    let img = crate::game_anim_demo::decode_any(path).ok()?;
    let (w, h) = (img.w, img.h);
    if w == 0 || h == 0 {
        return None;
    }
    let long = w.max(h);
    let step = ((long + max_side - 1) / max_side).max(1);
    let nw = (w / step).max(1);
    let nh = (h / step).max(1);
    let mut px = vec![0u8; (nw * nh * 3) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let sx = ((x * step + step / 2).min(w - 1)) as usize;
            let sy = ((y * step + step / 2).min(h - 1)) as usize;
            let i = (sy * w as usize + sx) * 4;
            let a = img.px[i + 3] as u32;
            let blend = |c: u8| -> u8 { ((c as u32 * a + 255 * (255 - a)) / 255).min(255) as u8 };
            let o = ((y * nw + x) * 3) as usize;
            px[o] = blend(img.px[i]);
            px[o + 1] = blend(img.px[i + 1]);
            px[o + 2] = blend(img.px[i + 2]);
        }
    }
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, nw, nh);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut wtr = enc.write_header().ok()?;
        wtr.write_image_data(&px).ok()?;
    }
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

/// 调本地网关多模态模型（`/v1/chat/completions`），返回 assistant 文本内容。
/// 仅本地网关可用；推理模型偶发把 token 全花在思考上导致 content 为空，空内容自动重试 1 次。
fn gateway_chat_content(cfg: &DoubaoConfig, content: serde_json::Value) -> Option<String> {
    if !is_local_gateway(cfg) {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .ok()?;
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let payload = serde_json::json!({
        "model": VISION_JUDGE_MODEL,
        "temperature": 0,
        "max_tokens": 4096,
        "messages": [{"role": "user", "content": content}]
    });
    for _ in 0..2 {
        let resp = client
            .post(&url)
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {}", cfg.api_key))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&payload)
            .send()
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let text = resp.text().ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        if let Some(c) = v.pointer("/choices/0/message/content").and_then(|c| c.as_str()) {
            if !c.trim().is_empty() {
                return Some(c.to_string());
            }
        }
    }
    None
}

/// 本地网关多模态视觉判定：动作精灵图与参考立绘是不是同一个角色。
/// 仅本地网关（`/v1/chat/completions` 有视觉文本模型）尝试；失败 / 非本地通道返回 None，
/// 调用方退回配色 + 头部区域相似度的确定性质检。
fn vision_identity_verdict(
    cfg: &DoubaoConfig,
    project_dir: &Path,
    reference: &IdentityReference,
    action_rel: &str,
) -> Option<IdentityVerdict> {
    if !is_local_gateway(cfg) {
        return None;
    }
    let ref_url = judge_image_data_url(&project_dir.join(&reference.rel), 512)?;
    let act_url = judge_image_data_url(&project_dir.join(action_rel), 512)?;
    let prompt = "你是游戏美术质检员。第一张图是主角 / 敌人的身份参考立绘，第二张图是待检查的动作精灵图（可能包含多帧网格）。请判断第二张图里的角色与第一张立绘是不是同一个人：逐项对比脸型、发型发色、头饰 / 头盔、服装 / 盔甲结构、标志性配饰 / 武器、画风、性别与年龄感；不要因为动作姿势不同就判不同人，也不要因为主色相近就判同一人。只输出一个 JSON 对象，不要输出其他文字：{\"same\":true 或 false,\"confidence\":0 到 1 之间的小数,\"reason\":\"不超过 40 字的中文理由\"}";
    let content = serde_json::json!([
        {"type": "text", "text": prompt},
        {"type": "image_url", "image_url": {"url": ref_url}},
        {"type": "image_url", "image_url": {"url": act_url}},
    ]);
    let text = gateway_chat_content(cfg, content)?;
    parse_identity_verdict(&text)
}

/* ------------------------------------------------------------------ */
/* 画面质检（视觉模型）：网格 / 动作节拍 / 特效不能混入人物                 */
/* ------------------------------------------------------------------ */

/// 动作精灵图 / 特效序列帧的视觉画面质检结论（单图判定）。
#[derive(Debug, Clone)]
struct ActionQcVerdict {
    rows: u32,
    cols: u32,
    frames: u32,
    grid_ok: bool,
    has_character: bool,
    action_ok: bool,
    reason: String,
}

impl ActionQcVerdict {
    /// 对照片计划 / 资产类型折成阻断问题（空数组 = 通过）。
    fn evaluate(&self, plan: &crate::game_pose::PosePlan, is_effect: bool) -> Vec<String> {
        let mut issues = Vec::new();
        let reason = if self.reason.trim().is_empty() {
            "未给理由".to_string()
        } else {
            clip_chars(&self.reason, 60)
        };
        let counts_known = self.rows > 0 && self.cols > 0;
        let grid_bad = if counts_known {
            self.rows != plan.rows
                || self.cols != plan.cols
                || (self.frames > 0 && self.frames != plan.frames)
        } else {
            !self.grid_ok
        };
        if grid_bad {
            issues.push(format!(
                "画面质检不通过：精灵图网格不符——必须严格 {} 列 × {} 行（共 {} 帧，每格一个完整帧、不并排两人、不裁切），实际约 {} 行 × {} 列 / {} 帧（{}）；请按动作姿态计划重画，格子数不多不少",
                plan.cols, plan.rows, plan.frames, self.rows, self.cols, self.frames, reason
            ));
        }
        if is_effect && self.has_character {
            issues.push(format!(
                "画面质检不通过：特效序列帧里出现了人物 / 角色本体（{}）——特效资产只允许刀光 / 斩击弧线 / 冲击波 / 粒子逐帧变化，不能画持剑角色；请只画纯特效",
                reason
            ));
        }
        if !self.action_ok {
            issues.push(format!(
                "画面质检不通过：动作节拍不达标（{}）——必须按逐格帧计划「{}」把关键姿态画清楚（受击要有冲击 / 后仰 / 硬直 / 回弹，技能要有明显蓄力 → 释放 → 大特效 → 收招，死亡要失衡 → 倒下 → 落地 → 静止，攻击要有起手 → 挥砍命中 → 收招，待机是细微呼吸循环），不能多格几乎一样或只是站着举武器",
                reason, plan.label
            ));
        }
        issues
    }

    fn summary(&self) -> String {
        format!(
            "画面质检 {}：{} 行 × {} 列 / {} 帧 · {}{}（{}）",
            if self.grid_ok { "网格符合" } else { "网格不符" },
            self.rows,
            self.cols,
            self.frames,
            if self.action_ok { "动作节拍清楚" } else { "动作节拍不达标" },
            if self.has_character { " · 含人物" } else { " · 无人物" },
            clip_chars(&self.reason, 40)
        )
    }
}

fn parse_action_qc(text: &str) -> Option<ActionQcVerdict> {
    let v: serde_json::Value = serde_json::from_str(extract_json_object(text)?).ok()?;
    let grid_ok = json_bool_field(&v, &["grid_ok", "gridOk"])?;
    let action_ok = json_bool_field(&v, &["action_ok", "actionOk"])?;
    let has_character = json_bool_field(&v, &["has_character", "hasCharacter"]).unwrap_or(false);
    let reason = v
        .get("reason")
        .and_then(|r| r.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Some(ActionQcVerdict {
        rows: json_u32_field(&v, &["rows"]).unwrap_or(0),
        cols: json_u32_field(&v, &["cols"]).unwrap_or(0),
        frames: json_u32_field(&v, &["frames"]).unwrap_or(0),
        grid_ok,
        has_character,
        action_ok,
        reason,
    })
}

/// 视觉画面质检：把生成的动作 / 特效精灵图发给本地网关多模态模型，
/// 判定实际网格是否符合 PosePlan、动作节拍是否清楚（特效还要判断有没有混入人物角色）。
/// 仅本地网关可用；不可用 / 失败返回 None（调用方退回确定性网格 / 帧格 / 身份质检）。
fn vision_action_qc(
    cfg: &DoubaoConfig,
    project_dir: &Path,
    action_rel: &str,
    plan: &crate::game_pose::PosePlan,
    is_effect: bool,
) -> Option<ActionQcVerdict> {
    if !is_local_gateway(cfg) {
        return None;
    }
    let img_url = judge_image_data_url(&project_dir.join(action_rel), 512)?;
    let kind = if is_effect { "特效序列帧" } else { "角色动作精灵图" };
    let detail = crate::game_pose::plan_prompt(plan);
    let rule = if is_effect {
        "特效帧只允许纯刀光 / 斩击弧线 / 冲击波 / 粒子 / 能量残影的阶段变化，画面里不能出现完整人物 / 角色身体 / 手 / 持剑者（has_character 表示是否出现人物角色）；各格特效要有阶段变化（起手细弧 → 展开 → 命中爆点 → 消散）"
    } else if plan.action == "idle" {
        "待机动作允许各格只有细微呼吸差别（甚至接近静止站姿，游戏运行时会用轻微上下浮动补足）；只要各格都是同一个完整角色、不空格、不裁切错位，就判 action_ok=true，不要因为姿态变化小就判不通过"
    } else {
        "每格应为同一个角色的完整动作帧，逐格姿态要体现上面的帧计划与关键节拍（受击要有冲击 / 后仰 / 硬直 / 回弹；技能要有明显蓄力 → 释放 → 大特效 → 收招；死亡要失衡 → 倒下 → 落地 → 静止；攻击要有起手 → 挥砍命中 → 收招）。判定从宽：只要主要节拍大体可辨、不是多格几乎一样的复制 / 全程站桩举武器，就判 action_ok=true；不要因为轻微裁切、特效不够炫或个别帧姿势不够标准就判 false"
    };
    let prompt = format!(
        "你是游戏美术质检员。这是刚生成的游戏{kind}（动作：{}）。\n预期规格：{} 列 × {} 行（共 {} 帧）；{detail}\n质检要求：\n1. 实际排布必须正好 {} 行 × {} 列、共 {} 帧（数一数实际画了几个角色 / 几格特效），每格恰好一个完整帧，不能多画 / 少画 / 并排两个人 / 跨格；grid_ok 主要看行列与帧数是否等于预期（边缘轻微裁切不算网格不符）；\n2. {rule}；\n3. 只输出一个 JSON 对象，不要输出其他文字：{{\"rows\":实际行数(整数),\"cols\":实际列数(整数),\"frames\":实际有内容的帧数(整数),\"grid_ok\":true/false,\"has_character\":true/false,\"action_ok\":true/false,\"reason\":\"不超过 50 字的中文理由\"}}",
        plan.label, plan.cols, plan.rows, plan.frames, plan.rows, plan.cols, plan.frames
    );
    let content = serde_json::json!([
        {"type": "text", "text": prompt},
        {"type": "image_url", "image_url": {"url": img_url}},
    ]);
    let text = gateway_chat_content(cfg, content)?;
    parse_action_qc(&text)
}

/// 一次角色一致性质检的结果（动作精灵图 vs 主角 / 敌人身份参考立绘）。
#[derive(Debug, Clone, Default)]
struct IdentityCheck {
    ref_id: String,
    /// 整身配色 / 服装余弦相似度（0~1）。
    palette: f32,
    /// 头部 / 发型 / 头盔区域相似度中位数（0~1）。
    head: f32,
    /// 视觉判定结论（本地网关可用时）。
    judge: Option<IdentityVerdict>,
    issues: Vec<String>,
    passed: bool,
}

impl IdentityCheck {
    fn judge_summary(&self) -> String {
        self.judge
            .as_ref()
            .map(|v| format!("视觉判定 {}", v.summary()))
            .unwrap_or_default()
    }
}

/// 统一的身份一致性门禁：
/// - 本地网关：视觉判定说了算（同角色通过 / 不是同一角色打回）；
/// - 其它通道或视觉判定不可用：退回「整身配色 + 头部区域」双阈值确定性质检。
fn identity_gate(
    project_dir: &Path,
    id: &str,
    name: &str,
    usage: &str,
    category: &str,
    anim_type: &str,
    file_rel: &str,
    rows: u32,
    cols: u32,
    doubao: Option<&DoubaoConfig>,
) -> Option<IdentityCheck> {
    let verdict = doubao.and_then(|cfg| {
        let r = identity_reference_for(project_dir, id, name, usage, category, anim_type)?;
        vision_identity_verdict(cfg, project_dir, &r, file_rel)
    });
    identity_gate_with_judge(project_dir, id, name, usage, category, anim_type, file_rel, rows, cols, verdict)
}

fn identity_gate_with_judge(
    project_dir: &Path,
    id: &str,
    name: &str,
    usage: &str,
    category: &str,
    anim_type: &str,
    file_rel: &str,
    rows: u32,
    cols: u32,
    judge: Option<IdentityVerdict>,
) -> Option<IdentityCheck> {
    let r = identity_reference_for(project_dir, id, name, usage, category, anim_type)?;
    let palette_opt = crate::game_visual::palette_similarity(project_dir, &r.rel, file_rel);
    let head_opt = crate::game_visual::head_similarity(project_dir, &r.rel, file_rel, rows, cols);
    let palette = palette_opt.unwrap_or(0.0);
    let head = head_opt.unwrap_or(0.0);
    let mut issues: Vec<String> = Vec::new();
    let mut passed = true;
    match &judge {
        Some(v) if !v.same => {
            passed = false;
            issues.push(format!(
                "角色一致性不通过：视觉质检判定动作图与身份参考立绘「{}」不是同一个角色（{}；{:.0}% 置信度；整身配色相似度 {:.0}%、头部 / 发型相似度 {:.0}%）——脸型、发型发色、服装盔甲、武器与画风必须与参考立绘一致，不能重新设计角色；请严格照着参考图里的同一角色重画",
                r.id,
                clip_chars(&v.reason, 60),
                v.confidence * 100.0,
                palette * 100.0,
                head * 100.0
            ));
        }
        Some(_) => {}
        None => {
            if let Some(p) = palette_opt {
                if p < crate::game_visual::IDENTITY_MIN_SIMILARITY {
                    passed = false;
                    issues.push(format!(
                        "角色一致性不通过：与身份参考立绘「{}」的配色 / 服装相似度只有 {:.0}%（低于 {:.0}%），看起来不是同一个角色（可能被重新设计成同系列另一角色）；必须按参考图保持同一角色（同发型、服装、配色、武器）重画",
                        r.id,
                        p * 100.0,
                        crate::game_visual::IDENTITY_MIN_SIMILARITY * 100.0
                    ));
                }
            }
            if let Some(h) = head_opt {
                if h < crate::game_visual::IDENTITY_HEAD_MIN_SIMILARITY {
                    passed = false;
                    issues.push(format!(
                        "角色一致性不通过：与身份参考立绘「{}」的头部 / 发型 / 头盔区域相似度只有 {:.0}%（低于 {:.0}%），虽然整身配色接近（{:.0}%）但脸型 / 发型 / 画风看起来不是同一个角色；必须按参考图保持同一角色重画",
                        r.id,
                        h * 100.0,
                        crate::game_visual::IDENTITY_HEAD_MIN_SIMILARITY * 100.0,
                        palette * 100.0
                    ));
                }
            }
        }
    }
    Some(IdentityCheck {
        ref_id: r.id.clone(),
        palette,
        head,
        judge,
        issues,
        passed,
    })
}


/// 生成后自动质检最多尝试次数（1 次初稿 + 3 次打回重出）。
const MAX_VISUAL_ATTEMPTS: u32 = 4;

#[derive(Debug, Clone, Default)]
struct ArtifactOutcome {
    rel: String,
    attempts: u32,
    passed: bool,
    issues: Vec<String>,
    cutout: String,
    identity_ref: String,
    identity_score: f32,
    identity_head_score: f32,
    identity_judge: String,
    action_judge: String,
}

/// 是否是需要透明底抠图的位图分类（角色 / 道具 / 动作 / 特效；场景 / UI 拼图 / 音效封面不抠）。
fn category_needs_cutout(category: &str, anim_type: &str) -> bool {
    let cat = normalize_category(category);
    if normalize_anim_type(anim_type) == "video" {
        return false;
    }
    matches!(cat.as_str(), "character" | "prop" | "animation")
}

/// 画面质检不合格时拼给图像模型的打回重出提示。
fn visual_retry_feedback(attempt: u32, issues: &[String]) -> String {
    let list = if issues.is_empty() {
        "上一版画面清晰度 / 角色一致性 / 网格未达标".to_string()
    } else {
        issues.iter().map(|s| format!("- {}", s)).collect::<Vec<_>>().join("\n")
    };
    format!(
        "【上一版画面质检未通过（第 {} 次打回重出），请严格按以下问题修正后重新出图】\n{}\n修正要求：1024×1024 高分辨率；主体边缘锐利、不要景深 / 柔焦 / 大面积泛光；纯白或单一纯色干净背景（无烟雾 / 无暗角 / 无地面投影）；精灵图严格按提示词里的「动作姿态计划」列 × 行等距网格，逐格画出不同姿态（不能空格、不能多格一样、不能多画少画、不能裁切角色 / 武器）、不跨格；动作节拍必须清楚（受击要有后仰 / 硬直，技能要有蓄力 → 释放 → 大特效，死亡要倒下 → 静止，攻击要有起手 → 命中 → 收招，待机是细微呼吸），不能只是站着举武器；若提示是特效序列帧，只画纯刀光 / 冲击波 / 粒子，禁止出现人物角色；每格角色 / 武器 / 披风 / 刀光 / 特效必须完整居中并留至少 8% 纯背景安全边距，不贴格边、不跨格、不画网格线 / 分隔线（否则按网格切帧会被裁掉）；所有帧统一面朝画面右侧、脚底基线一致、大小一致、重心不左右漂移；不要文字 / 水印 / 标题 / 设定板排版。若提示里有身份参考图，角色必须与参考图是同一个人（发型 / 服装 / 配色 / 武器 / 画风一致），不要重新设计角色。",
        attempt, list
    )
}

/// 生成一张图并自动质检：不过关（分辨率过低 / 过糊 / 没有可用动作帧 / 逐格空格或重复姿态 / 与身份参考图不一致）
/// 就打回按失败原因重出，最多 `MAX_VISUAL_ATTEMPTS` 次；仍不过关时保留最后一版并把阻断项写进结果（不会伪装成通过）。
fn generate_checked_asset<F, J, Q>(
    project_dir: &Path,
    id: &str,
    name: &str,
    category: &str,
    usage: &str,
    style: &AssetStyle,
    anim_type: &str,
    actions: &str,
    motion_id: Option<&str>,
    mut generate: F,
    mut judge: J,
    mut action_qc: Q,
) -> Result<ArtifactOutcome, String>
where
    F: FnMut(&str, Option<&[u8]>) -> Result<Vec<u8>, String>,
    J: FnMut(&IdentityReference, &str) -> Option<IdentityVerdict>,
    Q: FnMut(&str, &crate::game_pose::PosePlan) -> Option<ActionQcVerdict>,
{
    // 角色动作类资产：自动以主角 / 敌人立绘作为身份参考图（强调只改动作不重设计角色）
    let identity = identity_reference_for(project_dir, id, name, usage, category, anim_type);
    let mut base = doubao_prompt_with_actions(project_dir, style, name, category, usage, anim_type, actions, motion_id);
    if let Some(r) = &identity {
        base.push_str(&identity_prompt_block(r));
    }
    let mut feedback = String::new();
    let mut last: Option<ArtifactOutcome> = None;
    for attempt in 1..=MAX_VISUAL_ATTEMPTS {
        let prompt = if feedback.is_empty() {
            base.clone()
        } else {
            format!("{}\n\n{}", base, feedback)
        };
        let bytes = match generate(&prompt, identity.as_ref().map(|r| r.bytes.as_slice())) {
            Ok(b) => b,
            Err(e) => {
                if let Some(prev) = last {
                    return Ok(prev);
                }
                return Err(e);
            }
        };
        let ext = image_ext_from_bytes(&bytes, None);
        let rel = format!("{}/{}.{}", ASSET_PREVIEW_DIR_REL, safe_id_part(id), ext);
        let path = project_dir.join(&rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("创建资产预览目录失败：{}；请检查项目目录权限后重试。", e))?;
        }
        fs::write(&path, &bytes)
            .map_err(|e| format!("保存图像模型生成图片失败：{}；请检查项目目录权限后重试。", e))?;
        // 透明底自动抠图：角色 / 怪物 / 道具 / 动作 / 特效生成后立刻把白 / 灰底抠成透明 PNG
        // （原图备份 `<id>-raw.png`，透明版写回原路径，UI 设计稿与代码立刻可正常 alpha 叠加）。
        let mut cutout = String::new();
        if category_needs_cutout(category, anim_type) {
            if let Ok(c) = crate::game_cutout::cutout_asset_file(project_dir, id, &rel, true) {
                if !c.skipped {
                    cutout = c.output_rel;
                }
            }
        }
        let plan = if normalize_category(category) == "animation" && normalize_anim_type(anim_type) != "video" {
            Some(crate::game_pose::plan_for_actions(actions, name, usage, anim_type))
        } else {
            None
        };
        let mut ins = crate::game_visual::inspect_asset_image_with_plan(
            project_dir,
            &rel,
            category,
            anim_type,
            plan.as_ref().map(|p| (p.rows, p.cols)),
        );
        if let Some(p) = &plan {
            // 逐格帧计划质检：动画 / 特效精灵图必须按计划网格逐格有姿态且相邻格有变化（待机允许接近静止的细微呼吸）
            let cell_issues = crate::game_visual::sprite_sheet_cell_issues_opt(
                project_dir,
                &rel,
                p.rows,
                p.cols,
                p.action == "idle",
            );
            if !cell_issues.is_empty() {
                ins.issues.extend(cell_issues);
                ins.blocking = true;
            }
            // 格边裁切质检：内容贴到格子边缘会被网格切帧裁掉（人物 / 武器 / 特效不完整）
            let edge_issues = crate::game_visual::sprite_sheet_edge_issues(project_dir, &rel, p.rows, p.cols);
            if !edge_issues.is_empty() {
                ins.issues.extend(edge_issues);
                ins.blocking = true;
            }
        }
        // 角色身份一致性质检：动作 / 技能精灵图必须与主角 / 敌人立绘是同一角色
        // （本地网关用视觉判定；其它通道 / 判定不可用时退回整身配色 + 头部 / 发型区域相似度）
        let mut identity_ref = String::new();
        let mut identity_score = 0f32;
        let mut identity_head_score = 0f32;
        let mut identity_judge = String::new();
        if let Some(r) = &identity {
            let (rows, cols) = plan.as_ref().map(|p| (p.rows, p.cols)).unwrap_or((1, 1));
            let verdict = judge(r, &rel);
            if let Some(check) = identity_gate_with_judge(
                project_dir,
                id,
                name,
                usage,
                category,
                anim_type,
                &rel,
                rows,
                cols,
                verdict,
            ) {
                identity_ref = check.ref_id.clone();
                identity_score = check.palette;
                identity_head_score = check.head;
                identity_judge = check.judge_summary();
                if !check.issues.is_empty() {
                    ins.issues.extend(check.issues.clone());
                    ins.blocking = true;
                }
            }
        }
        // 画面质检（视觉模型）：网格是否符合计划 / 动作节拍是否清楚 / 特效是否混入人物角色
        // 每次生成必过：不过关就拼失败原因打回重出（重新抽卡）；视觉模型不可用时退回确定性网格校验
        let mut action_judge = String::new();
        if let Some(p) = &plan {
            let is_effect = normalize_anim_type(anim_type) == "effect";
            if let Some(v) = action_qc(&rel, p) {
                action_judge = v.summary();
                let grid_confirmed = v.grid_ok && v.rows == p.rows && v.cols == p.cols;
                if grid_confirmed {
                    // 视觉判定网格正确时，去掉像素检测器误报的计划网格提醒
                    ins.issues.retain(|it| !(it.contains("实测网格") && it.contains("动作姿态计划要求")));
                }
                let qc_issues = v.evaluate(p, is_effect);
                if !qc_issues.is_empty() {
                    ins.issues.extend(qc_issues);
                    ins.blocking = true;
                }
            } else if let Some(issue) = crate::game_visual::plan_grid_issue(project_dir, &rel, p.rows, p.cols) {
                ins.issues.push(issue);
                ins.blocking = true;
            }
        }
        let outcome = ArtifactOutcome {
            rel: rel.clone(),
            attempts: attempt,
            passed: !ins.blocking,
            issues: ins.issues.clone(),
            cutout,
            identity_ref,
            identity_score,
            identity_head_score,
            identity_judge,
            action_judge,
        };
        if outcome.passed {
            return Ok(outcome);
        }
        feedback = visual_retry_feedback(attempt, &ins.issues);
        last = Some(outcome);
    }
    Ok(last.unwrap_or_default())
}

fn write_doubao_asset(
    project_dir: &Path,
    id: &str,
    name: &str,
    category: &str,
    usage: &str,
    style: &AssetStyle,
    cfg: &DoubaoConfig,
    anim_type: &str,
    actions: &str,
    motion_id: Option<&str>,
) -> Result<ArtifactOutcome, String> {
    generate_checked_asset(
        project_dir,
        id,
        name,
        category,
        usage,
        style,
        anim_type,
        actions,
        motion_id,
        |prompt, reference| doubao_generate_image(cfg, prompt, reference),
        |r, rel| vision_identity_verdict(cfg, project_dir, r, rel),
        |rel, plan| vision_action_qc(cfg, project_dir, rel, plan, normalize_anim_type(anim_type) == "effect"),
    )
}

fn write_asset_artifact(
    project_dir: &Path,
    doubao: Option<&DoubaoConfig>,
    id: &str,
    name: &str,
    category: &str,
    usage: &str,
    style: &AssetStyle,
    anim_type: &str,
    actions: &str,
    motion_id: Option<&str>,
) -> Result<ArtifactOutcome, String> {
    // 视频形态的动画资产：缩略图用 SVG 占位（真正内容由用户导入 mp4 / webm / mov），
    // 不走图像模型生成，也不覆盖已导入的 video 字段。
    if normalize_anim_type(anim_type) == "video" {
        let rel = write_asset_preview(project_dir, id, name, category, style)?;
        return Ok(ArtifactOutcome {
            rel,
            attempts: 0,
            passed: true,
            issues: Vec::new(),
            ..Default::default()
        });
    }
    if let Some(cfg) = doubao {
        return write_doubao_asset(project_dir, id, name, category, usage, style, cfg, anim_type, actions, motion_id)
            .map_err(|e| format!("「{}」资产生成未完成：{}", name, e));
    }
    let rel = write_asset_preview(project_dir, id, name, category, style)?;
    Ok(ArtifactOutcome {
        rel,
        attempts: 0,
        passed: true,
        issues: Vec::new(),
        ..Default::default()
    })
}

/// 把打回重出次数写进资产备注。
fn note_with_attempts(base: &str, outcome: &ArtifactOutcome) -> String {
    if outcome.attempts <= 1 {
        base.to_string()
    } else if outcome.passed {
        format!(
            "{}；生成后自动画面质检打回重出 {} 次后通过",
            base,
            outcome.attempts - 1
        )
    } else {
        format!(
            "{}；生成后自动画面质检打回重出 {} 次仍未通过（{}）",
            base,
            outcome.attempts - 1,
            clip_chars(&outcome.issues.join(" "), 120)
        )
    }
}

fn write_asset_preview(
    project_dir: &Path,
    id: &str,
    name: &str,
    category: &str,
    style: &AssetStyle,
) -> Result<String, String> {
    let svg = render_asset_svg(name, category, style);
    validate_asset_svg(&svg, style, name).map_err(|e| {
        format!(
            "资产生成未通过非空白 / 非占位校验：{}（{}）；请重试或更换风格预设。",
            e, name
        )
    })?;
    let rel = preview_rel_for(id);
    let path = project_dir.join(&rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建资产预览目录失败：{}；请检查项目目录权限后重试。", e))?;
    }
    fs::write(&path, format!("{}\n", svg))
        .map_err(|e| format!("写入资产预览失败：{}；请检查项目目录权限后重试。", e))?;
    Ok(rel)
}

// ---------------- UI 产物校验 ----------------

/// UI 设计稿 HTML 非空白 / 非占位校验（返回问题列表，空 = 通过）。
pub fn validate_ui_html(html: &str) -> Vec<String> {
    let mut issues = Vec::new();
    if html.trim().is_empty() {
        issues.push("内容为空".to_string());
        return issues;
    }
    let lower = html.to_lowercase();
    if html.len() < 500 {
        issues.push("内容过短，可能是空白页".to_string());
    }
    if !lower.contains("<body") {
        issues.push("缺少 <body>，页面结构不完整".to_string());
    }
    if !lower.contains("</html>") {
        issues.push("没有 </html> 收尾，可能被截断".to_string());
    }
    let mut found: Vec<&str> = Vec::new();
    // 模板占位符（ASCII 标记）按原文严格检查；中文状态词先去掉 HTML / CSS / JS 注释再查，
    // 与 prototype::verify_preview 口径一致，避免 <input placeholder="..."> 属性
    // 和实现说明注释里的「占位」被误判成未完成占位。
    let cleaned = crate::prototype::strip_markup_comments(html).to_lowercase();
    for m in crate::prototype::PLACEHOLDER_MARKERS {
        let hay = if m.is_ascii() { &lower } else { &cleaned };
        if hay.contains(&m.to_lowercase()) {
            found.push(m);
        }
    }
    if !found.is_empty() {
        issues.push(format!("还有占位符 {}", found.join(" / ")));
    }
    let visible = crate::prototype::visible_text_len(html);
    if visible < 60 {
        issues.push(format!("可见正文只有 {} 个字符，基本是空壳", visible));
    }
    issues
}

/// 界面 / HUD 类已确认资产（用于 UI 设计稿必须引用它们的硬校验）。
fn confirmed_ui_assets(file: &LibraryFile) -> Vec<&LibraryAsset> {
    file.assets
        .iter()
        .filter(|a| a.confirmed && !a.stale && normalize_category(&a.category) == "ui")
        .collect()
}

fn asset_file_name(rel: &str) -> String {
    rel.replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

/// 设计稿是否引用了某个资产文件：接受相对路径（含 `../../game-asset-previews/...`、
/// `.forge/game-asset-previews/...`）、按文件名引用（Claude 常把资产复制到 designs/assets/ 下）
/// 以及同一资产换扩展名后的路径（重新生成后 svg → png / webp）。
fn html_references_asset(html: &str, asset_rel: &str, _asset_name: &str) -> bool {
    let rel = asset_rel.replace('\\', "/");
    let rel = rel.trim_start_matches("./");
    let name = asset_file_name(rel);
    if name.is_empty() {
        return false;
    }
    if html.contains(&name) {
        return true;
    }
    // 同一资产重新生成后扩展名可能从 svg 变成 png / webp：按 `<file>.` 或
    // `<id>.<扩展名>` 匹配，且要求前面是斜杠 / 引号 / 括号，避免 `hud.png` 撞到 `x-hud.png`
    if let Some((stem, _)) = name.rsplit_once('.') {
        if stem.chars().count() >= 6 {
            for ext in ["png", "svg", "jpg", "jpeg", "webp"] {
                for quote in ['"', '\''] {
                    let tail = format!("{}.{}", stem, ext);
                    if html.contains(&format!("{}{}", quote, tail)) || html.contains(&format!("/{}", tail)) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// 资产可能被引用的文件名：主 file + 透明抠图 cutout（手动素材另存 `-cut.png`）。
fn asset_ref_names(a: &LibraryAsset) -> Vec<String> {
    let mut names = vec![a.file.clone()];
    if !a.cutout.trim().is_empty() && a.cutout != a.file {
        names.push(a.cutout.clone());
    }
    names
}

/// 设计稿是否引用了该资产的主文件或透明抠图文件。
fn html_refs_asset(html: &str, a: &LibraryAsset) -> bool {
    asset_ref_names(a)
        .iter()
        .any(|rel| html_references_asset(html, rel, &a.name))
}

/// 设计稿 HTML 对已确认资产（尤其界面 / HUD 类）的引用校验。
/// 返回问题列表；空 = 通过。`file` 为资产库登记表，界面类已确认资产至少要被一页设计稿引用，
/// 单页内引用了未确认 / 待重生成 / 项目外资产也算问题。
pub fn validate_ui_asset_refs(html: &str, file: &LibraryFile, page_label: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let confirmed_ui = confirmed_ui_assets(file);
    for a in &confirmed_ui {
        if !html_refs_asset(html, a) {
            issues.push(format!(
                "{}：未使用已确认的界面 / HUD 资产「{}」（{}）；UI 设计稿的 HUD / 开始结算界面必须引用它，不要只列在清单里不用。",
                page_label,
                clip_chars(&a.name, 40),
                a.file
            ));
        }
    }
    issues
}

/// 整个设计稿目录级别的资产引用校验：界面 / HUD 类已确认资产必须至少出现在一页设计稿里，
/// 且不能引用未确认 / 待重生成的资产。
/// 提取 HTML 里所有 <style> 块的内容。
fn inline_style_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::new();
    let mut from = 0usize;
    while from < lower.len() {
        let Some(pos) = lower[from..].find("<style") else { break };
        let start_tag = from + pos;
        let Some(gt_rel) = lower[start_tag..].find('>') else { break };
        let content_start = start_tag + gt_rel + 1;
        let Some(end_rel) = lower[content_start..].find("</style>") else { break };
        out.push_str(&html[content_start..content_start + end_rel]);
        out.push('\n');
        from = content_start + end_rel + "</style>".len();
    }
    out
}

/// 简易 CSS 规则拆分：返回 (选择器, 声明)。
fn css_rule_pairs(css: &str) -> Vec<(String, String)> {
    let mut rules: Vec<(String, String)> = Vec::new();
    for chunk in css.split('}') {
        let Some((sel, decls)) = chunk.split_once('{') else { continue };
        let sel = sel.trim();
        if sel.is_empty() || sel.starts_with('@') {
            continue;
        }
        rules.push((sel.to_string(), decls.trim().to_string()));
    }
    rules
}

fn selector_classes(sel: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let chars: Vec<char> = sel.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '.' {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '-' || chars[j] == '_') {
                j += 1;
            }
            if j > i + 1 {
                let c: String = chars[i + 1..j].iter().collect();
                if !out.contains(&c) {
                    out.push(c);
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// 声明的 background-size 里是否有 > 150% 的百分比（把单图当图集放大裁切的典型写法）。
fn suspicious_bg_crop_pct(decls: &str) -> Option<u32> {
    let lower = decls.to_ascii_lowercase();
    let mut from = 0usize;
    while from < lower.len() {
        let Some(pos) = lower[from..].find("background-size") else { break };
        let val_start = from + pos + "background-size".len();
        let rest = &lower[val_start..];
        let val_end = rest.find(|c| c == ';' || c == '}').unwrap_or(rest.len());
        let val = &rest[..val_end.min(96)];
        let mut num = String::new();
        for ch in val.chars() {
            if ch.is_ascii_digit() {
                num.push(ch);
            } else if ch == '%' {
                if let Ok(n) = num.parse::<u32>() {
                    if n > 150 {
                        return Some(n);
                    }
                }
                num.clear();
            } else {
                num.clear();
            }
        }
        from = val_start + val_end.max(1);
    }
    None
}

/// 检查 UI 设计稿是否把「单张非动画资产」当图集裁切（例如 block-red.png 是单个方块整图，
/// 却写 `background-size: 324% 324%` 按 3×2 图集切格子）。
fn single_image_crop_issues_for_html(file: &LibraryFile, label: &str, html: &str) -> Vec<String> {
    let mut issues: Vec<String> = Vec::new();
    let single: Vec<&LibraryAsset> = file
        .assets
        .iter()
        .filter(|a| {
            a.confirmed
                && !a.stale
                && matches!(normalize_category(&a.category).as_str(), "character" | "scene" | "prop")
        })
        .collect();
    if single.is_empty() {
        return issues;
    }
    let css = inline_style_text(html);
    let rules = css_rule_pairs(&css);
    let html_lower = html.to_ascii_lowercase();
    for a in single {
        let mut names: Vec<String> = Vec::new();
        for rel in [a.file.as_str(), a.cutout.as_str()] {
            let name = asset_file_name(rel).to_ascii_lowercase();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        for fname in names {
            if !html_lower.contains(&fname) {
                continue;
            }
            let mut hit_pct: Option<u32> = None;
            for (sel, decls) in &rules {
                if !decls.to_ascii_lowercase().contains(&fname) {
                    continue;
                }
                // 同一规则里的 background-size
                if let Some(p) = suspicious_bg_crop_pct(decls) {
                    hit_pct = Some(p);
                    break;
                }
                // 基础类（如 .bk.r 的 background-size 写在 .bk 规则里）
                for cls in selector_classes(sel) {
                    let base = format!(".{}", cls);
                    for (sel2, decls2) in &rules {
                        if sel2.trim() == base {
                            if let Some(p) = suspicious_bg_crop_pct(decls2) {
                                hit_pct = Some(p);
                                break;
                            }
                        }
                    }
                    if hit_pct.is_some() {
                        break;
                    }
                }
                if hit_pct.is_some() {
                    break;
                }
            }
            if let Some(pct) = hit_pct {
                issues.push(format!(
                    "{}：把单张非动画资产「{}」（{}）当图集裁切（background-size: {}%）：非动画资产文件本身就是一张完整单图，请用 <img> 或 background-size: contain / cover 整张显示；只有动画精灵图才能按 demoRows × demoCols 网格切帧。",
                    label,
                    clip_chars(&a.name, 40),
                    fname,
                    pct
                ));
                break;
            }
        }
    }
    issues
}

pub fn validate_ui_design_assets_with_file(project_dir: &Path, file: &LibraryFile) -> Vec<String> {
    let mut issues = Vec::new();
    let confirmed_ui = confirmed_ui_assets(file);
    let confirmed_anim: Vec<&LibraryAsset> = file
        .assets
        .iter()
        .filter(|a| {
            a.confirmed
                && !a.stale
                && normalize_category(&a.category) == "animation"
                && normalize_anim_type(&a.anim_type) != "video"
        })
        .collect();
    let has_anim = file.assets.iter().any(|a| {
        a.confirmed && !a.stale && normalize_category(&a.category) == "animation"
    });
    let has_char = file.assets.iter().any(|a| {
        a.confirmed && !a.stale && normalize_category(&a.category) == "character"
    });
    if confirmed_ui.is_empty() && !has_anim && !has_char {
        return issues;
    }
    let dir = project_dir.join(".forge/ui/designs");
    let Ok(entries) = fs::read_dir(&dir) else {
        return issues;
    };
    let mut htmls: Vec<(String, String)> = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let is_html = p
            .extension()
            .and_then(|x| x.to_str())
            .map(|x| x.eq_ignore_ascii_case("html"))
            .unwrap_or(false);
        if !is_html {
            continue;
        }
        if let Ok(h) = fs::read_to_string(&p) {
            htmls.push((
                p.file_name().and_then(|n| n.to_str()).unwrap_or("design.html").to_string(),
                h,
            ));
        }
    }
    if htmls.is_empty() {
        return issues;
    }
    for a in &confirmed_ui {
        let hit = htmls.iter().any(|(_, h)| html_refs_asset(h, a));
        if !hit {
            issues.push(format!(
                "界面 / HUD 类已确认资产「{}」（{}）没有出现在任何 UI 设计稿里：请在战斗 HUD / 开始结算页引用它（`<img>` 或 CSS 背景）。",
                clip_chars(&a.name, 40),
                a.file
            ));
        }
    }
    // 单图资产不能被当成图集裁切（例如 block-red.png 是单个方块整图，却写 background-size: 324% 切格子）
    for (label, html) in &htmls {
        for it in single_image_crop_issues_for_html(file, label, html) {
            if !issues.contains(&it) {
                issues.push(it);
            }
        }
    }
    // 已确认的动画资产（精灵图 / 骨骼 / 特效序列）必须在设计稿里出现：界面 / HUD 要按规范引入动作库动作，
    // 攻击 / 技能 / 受击 / 技能特效状态不能只画静态站姿或纯 CSS 手绘而不用动作资产。
    for a in &confirmed_anim {
        let hit = htmls.iter().any(|(_, h)| html_refs_asset(h, a));
        if !hit {
            issues.push(format!(
                "动画类已确认资产「{}」（{}，{}）没有出现在任何 UI 设计稿里：请在对应的攻击 / 技能 / 受击 / 技能特效状态里引用它（按固定网格单帧裁切），不能只画静态站姿或纯 CSS 手绘。",
                clip_chars(&a.name, 40),
                a.file,
                anim_type_label(&a.anim_type)
            ));
        }
    }
    // 动画 / 动作资产（精灵图、骨骼图）只能单帧裁切给角色动作使用，不能整张铺满当技能 / 全屏特效底图
    let anim_names: Vec<String> = file
        .assets
        .iter()
        .filter(|a| a.confirmed && !a.stale && normalize_category(&a.category) == "animation")
        .flat_map(asset_ref_names)
        .map(|r| asset_file_name(&r))
        .filter(|n| !n.is_empty())
        .collect();
    if !anim_names.is_empty() {
        for (label, html) in &htmls {
            for it in crate::game_skill::spritesheet_fullbleed_issues(html, &anim_names) {
                issues.push(format!("{}：{}", label, it));
            }
        }
    }
    // 透明底与环境融合校验：角色 / 怪物素材必须已透明抠图（否则 UI 露白 / 灰矩形块），
    // 且引用角色的设计稿必须有脚底接触阴影 / 投影，不能拿 mix-blend-mode 硬盖不透明底。
    let char_assets: Vec<&LibraryAsset> = file
        .assets
        .iter()
        .filter(|a| {
            a.confirmed
                && !a.stale
                && matches!(normalize_category(&a.category).as_str(), "character" | "animation")
                && normalize_anim_type(&a.anim_type) != "video"
        })
        .collect();
    for a in &char_assets {
        let effective = if a.cutout.trim().is_empty() { a.file.as_str() } else { a.cutout.as_str() };
        if crate::game_visual::image_is_opaque(project_dir, effective) == Some(true) {
            issues.push(format!(
                "角色 / 动作资产「{}」（{}）还没有透明底：UI 设计稿或游戏里会露出白 / 灰矩形贴图块；请到「资产」页点「透明底抠图」或重新生成后再用。",
                clip_chars(&a.name, 40),
                effective
            ));
        }
    }
    for (label, html) in &htmls {
        let lower = html.to_lowercase();
        let referenced: Vec<&LibraryAsset> = char_assets
            .iter()
            .copied()
            .filter(|a| html_refs_asset(html, a))
            .collect();
        if referenced.is_empty() {
            continue;
        }
        let names: Vec<String> = referenced
            .iter()
            .map(|a| clip_chars(&a.name, 24))
            .collect();
        let has_shadow = lower.contains("shadow")
            || lower.contains("投影")
            || lower.contains("影子")
            || lower.contains("radial-gradient(ellipse")
            || lower.contains("radial-gradient(ellipse");
        if !has_shadow {
            issues.push(format!(
                "{}：设计稿引用了角色 / 怪物「{}」但没有任何脚底接触阴影 / 投影（.unit-shadow / radial-gradient ellipse / drop-shadow）：角色会像浮在背景上的贴纸，请给每个角色 / 怪物补半透明椭圆接触阴影并落在同一地面。",
                label,
                names.join("、")
            ));
        }
        if lower.contains("mix-blend-mode") && (lower.contains("multiply") || lower.contains("screen")) {
            issues.push(format!(
                "{}：设计稿对角色 / 怪物用了 mix-blend-mode（multiply / screen）硬盖底色，会露白框 / 发灰；改用透明底 PNG（file / cutout）正常 alpha 叠加 + 脚底接触阴影 / 柔和投影融入环境。",
                label
            ));
        }
    }
    // 设计稿引用了资产文件名但没有登记 / 已失效时，提示不要把资产换成纯色块或远程图
    let unconfirmed: Vec<&LibraryAsset> = file
        .assets
        .iter()
        .filter(|a| !a.confirmed || a.stale)
        .collect();
    for a in &unconfirmed {
        let name = asset_file_name(&a.file);
        if name.is_empty() {
            continue;
        }
        if let Some((label, _)) = htmls.iter().find(|(_, h)| h.contains(&name)) {
            issues.push(format!(
                "{}：引用了未确认 / 待重生成的资产「{}」（{}）；请先在「资产」页确认或重新生成该资产。",
                label,
                clip_chars(&a.name, 40),
                a.file
            ));
        }
    }
    issues
}

/// 把设计稿 / 原型 HTML 里指向 `.forge/game-asset-previews/` 的相对路径
/// （`../../game-asset-previews/x.png`、`.forge/game-asset-previews/x.png` 等）
/// 改写成本地资源协议 URL。`data:text/html` 预览 iframe 没有可解析的 base，
/// 相对路径会裂图；改写只发生在「读出来给预览」这一步，不改设计稿文件本身。
pub const ASSET_PROTOCOL: &str = "forgeasset";

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn percent_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// 构造本地资源协议 URL（按平台口径，与 Tauri convertFileSrc 一致）。
pub fn asset_protocol_url(project_dir: &Path, asset_rel: &str) -> String {
    let project = project_dir.to_string_lossy();
    let path = percent_encode(asset_rel);
    let query = format!("project={}", percent_encode(&project));
    if cfg!(windows) {
        format!("http://{}.localhost/{}?{}", ASSET_PROTOCOL, path, query)
    } else {
        format!("{}://localhost/{}?{}", ASSET_PROTOCOL, path, query)
    }
}

/// 把相对路径（可以带任意层 `../` 或 `.forge/` 前缀）归一到项目内 `.forge/game-asset-previews/<file>`。
/// 只接受资产预览目录里的文件；越界 / 非该目录一律拒绝。
pub fn asset_rel_from_href(raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    if cleaned.is_empty()
        || cleaned.starts_with("data:")
        || cleaned.starts_with("http://")
        || cleaned.starts_with("https://")
    {
        return None;
    }
    let marker = "game-asset-previews/";
    let idx = cleaned.find(marker)?;
    let rest = cleaned[idx + marker.len()..]
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches('/');
    if rest.is_empty() || rest.contains("..") || rest.contains('\\') {
        return None;
    }
    Some(format!("{}/{}", ASSET_PREVIEW_DIR_REL, rest))
}

/// 改写 HTML 里所有指向 `.forge/game-asset-previews/` 的 `src=` / `href=` / CSS `url(...)`
/// 引用为本地资源协议 URL。找不到文件（或不是资产预览目录）时保持原样。
pub fn rewrite_local_asset_previews(project_dir: &Path, html: &str) -> String {
    let mut cache: std::collections::HashMap<String, Option<String>> = std::collections::HashMap::new();
    let mut resolve = |raw: &str| -> Option<String> {
        let rel = asset_rel_from_href(raw)?;
        if let Some(v) = cache.get(&rel) {
            return v.clone();
        }
        let abs = project_dir.join(&rel);
        let ok = abs.is_file();
        let v = if ok {
            Some(asset_protocol_url(project_dir, &rel))
        } else {
            None
        };
        cache.insert(rel, v.clone());
        v
    };

    let mut out = String::with_capacity(html.len());
    let mut i = 0usize;
    let bytes = html.as_bytes();
    while i < bytes.len() {
        let tail = &html[i..];
        let mut best: Option<(usize, &str)> = None;
        for needle in ["src=\"", "src='", "url("] {
            if let Some(p) = tail.find(needle) {
                if best.map(|(b, _)| p < b).unwrap_or(true) {
                    best = Some((p, needle));
                }
            }
        }
        let Some((pos, kind)) = best else { break };
        out.push_str(&tail[..pos]);
        if kind == "url(" {
            let after = &tail[pos + 4..];
            let close = after.find(')').unwrap_or(after.len());
            let inner = &after[..close];
            let consumed = pos + 4 + close + usize::from(close < after.len());
            if let Some(url) = resolve(inner) {
                out.push_str("url(\"");
                out.push_str(&url);
                out.push_str("\")");
            } else {
                out.push_str(&tail[pos..consumed]);
            }
            i += consumed;
            continue;
        }
        let quote = if kind.ends_with('\'') { '\'' } else { '"' };
        let after = &tail[pos + kind.len()..];
        let end = after.find(quote).unwrap_or(after.len());
        let val = &after[..end];
        let consumed = pos + kind.len() + end + usize::from(end < after.len());
        if let Some(url) = resolve(val) {
            out.push_str(kind);
            out.push_str(&url);
            out.push(quote);
        } else {
            out.push_str(&tail[pos..consumed]);
        }
        i += consumed;
    }
    out.push_str(&html[i..]);
    out
}

/// 本地资源协议处理：只放行已登记项目 `.forge/game-asset-previews/` 下的文件，
/// 其它路径（项目外、配置、源码、`..`）一律 404，避免把协议变成任意文件读取口子。
/// 解析单段 `Range: bytes=start-end` 请求头；返回 (start, end) 闭区间，None 表示不支持 / 无该头。
fn parse_byte_range(header: &str, total: usize) -> Option<(usize, usize)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let spec = spec.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    if total == 0 {
        return None;
    }
    let (start, end) = if a.trim().is_empty() {
        // 后缀范围：bytes=-N 表示最后 N 字节
        let n: usize = b.trim().parse().ok()?;
        let n = n.min(total);
        (total - n, total - 1)
    } else {
        let start: usize = a.trim().parse().ok()?;
        let end = if b.trim().is_empty() {
            total - 1
        } else {
            b.trim().parse::<usize>().ok()?.min(total - 1)
        };
        (start, end)
    };
    if start > end || start >= total {
        return None;
    }
    Some((start, end))
}

pub fn asset_protocol_response(
    registered_projects: &[String],
    uri_path: &str,
    query: Option<&str>,
) -> (u16, &'static str, Vec<u8>) {
    let not_found = || (404u16, "text/plain; charset=utf-8", b"not found".to_vec());
    let project_raw = query
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("project="))
        .map(|v| String::from_utf8_lossy(&percent_decode(v)).to_string());
    let Some(project_raw) = project_raw else {
        return not_found();
    };
    // 项目必须有应用自己的 `.forge/project.json` 元数据（由 Forge 新建 / 导入生成），
    // 再同时要求路径在已登记项目列表里（任意用户目录不能借这个协议读文件）。
    if crate::generator::read_meta(Path::new(&project_raw)).is_none() {
        return not_found();
    }
    let project_canon = Path::new(&project_raw)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(&project_raw));
    let allowed = registered_projects.iter().any(|p| {
        Path::new(p)
            .canonicalize()
            .map(|c| c == project_canon)
            .unwrap_or_else(|_| p == &project_raw)
    });
    if !allowed {
        return not_found();
    }
    let rel_raw = String::from_utf8_lossy(&percent_decode(uri_path.trim_start_matches('/'))).to_string();
    let Some(rel) = sanitize_rel(&rel_raw) else {
        return not_found();
    };
    if !rel.starts_with(&format!("{}/", ASSET_PREVIEW_DIR_REL)) {
        return not_found();
    }
    let full = project_canon.join(&rel);
    let Ok(canon) = full.canonicalize() else {
        return not_found();
    };
    let root = project_canon
        .join(ASSET_PREVIEW_DIR_REL)
        .canonicalize()
        .unwrap_or_else(|_| project_canon.join(ASSET_PREVIEW_DIR_REL));
    if !canon.starts_with(&root) || !canon.is_file() {
        return not_found();
    }
    let Some(mime) = mime_of_path(&canon) else {
        return not_found();
    };
    match fs::read(&canon) {
        Ok(bytes) => (200, mime, bytes),
        Err(_) => not_found(),
    }
}

/// 带 `Range` 支持的资产协议响应（视频拖动进度 / 流式播放需要 206 分段）。
/// `range_header` 是请求的 `Range` 头；`accept_ranges=true` 时响应带 `Accept-Ranges: bytes`。
pub fn asset_protocol_response_range(
    registered_projects: &[String],
    uri_path: &str,
    query: Option<&str>,
    range_header: Option<&str>,
) -> (u16, &'static str, Vec<u8>, Option<String>, bool) {
    let (status, mime, body) = asset_protocol_response(registered_projects, uri_path, query);
    if status != 200 {
        return (status, mime, body, None, false);
    }
    let total = body.len();
    let is_media = mime.starts_with("video/") || mime == "image/gif";
    if !is_media {
        return (status, mime, body, None, false);
    }
    if let Some(range) = range_header.and_then(|h| parse_byte_range(h, total)) {
        let (start, end) = range;
        let slice = body[start..=end].to_vec();
        let content_range = format!("bytes {}-{}/{}", start, end, total);
        return (206, mime, slice, Some(content_range), true);
    }
    (status, mime, body, None, true)
}

const INLINE_IMAGE_MIME: [(&str, &str); 9] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("gif", "image/gif"),
    ("mp4", "video/mp4"),
    ("webm", "video/webm"),
    ("mov", "video/quicktime"),
];

fn mime_of_path(path: &Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    INLINE_IMAGE_MIME
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|(_, m)| *m)
}

fn scan_ui_design_issues(project_dir: &Path) -> (usize, Vec<String>) {
    let dir = project_dir.join(".forge/ui/designs");
    let Ok(entries) = fs::read_dir(&dir) else {
        return (0, Vec::new());
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x.eq_ignore_ascii_case("html"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    let mut issues = Vec::new();
    for p in &files {
        let label = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("design.html")
            .to_string();
        let html = fs::read_to_string(p).unwrap_or_default();
        for it in validate_ui_html(&html) {
            issues.push(format!("{}：{}", label, it));
        }
    }
    if let Ok(Some(file)) = read_library_file(project_dir) {
        for it in validate_ui_design_assets_with_file(project_dir, &file) {
            if !issues.contains(&it) {
                issues.push(it);
            }
        }
    }
    (files.len(), issues)
}

/// 读资产库文件后检查整个设计稿目录的资产引用（界面 / HUD 类已确认资产必须被引用）。
pub fn validate_ui_design_assets(project_dir: &Path) -> Vec<String> {
    let Ok(Some(file)) = read_library_file(project_dir) else {
        return Vec::new();
    };
    validate_ui_design_assets_with_file(project_dir, &file)
}

/// 校验指定页面名的 UI 设计稿（生成完成后调用）。
pub fn validate_ui_pages(project_dir: &Path, names: &[String]) -> Vec<String> {
    let mut issues = Vec::new();
    for name in names {
        let rel = crate::ui_design::design_rel(name);
        let path = project_dir.join(".forge/ui").join(&rel);
        let html = match fs::read_to_string(&path) {
            Ok(h) => h,
            Err(_) => {
                issues.push(format!("{}：设计稿文件不存在", name));
                continue;
            }
        };
        for it in validate_ui_html(&html) {
            issues.push(format!("{}：{}", name, it));
        }
    }
    for it in validate_ui_design_assets(project_dir) {
        if !issues.contains(&it) {
            issues.push(it);
        }
    }
    issues
}

// ---------------- 流程计算 ----------------

fn compute_flow(project_dir: &Path, file: &LibraryFile) -> AssetFlowState {
    let style_done = file
        .style
        .as_ref()
        .map(|s| !s.preset_id.trim().is_empty())
        .unwrap_or(false);
    let total_assets = file.assets.len();
    let stale_count = file.assets.iter().filter(|a| a.stale).count();
    let unconfirmed_count = file.assets.iter().filter(|a| !a.confirmed).count();
    let assets_generated = total_assets > 0;
    let assets_done = assets_generated && stale_count == 0;
    let confirmed_done = assets_done && unconfirmed_count == 0;
    let (ui_total, ui_issues) = scan_ui_design_issues(project_dir);
    let ui_done = ui_total > 0 && ui_issues.is_empty();
    let ui_available = style_done && confirmed_done;

    let style_hint = if style_done {
        "已选择风格预设（资产与 UI 共用同一套令牌）".to_string()
    } else {
        "从设计规范预设里选择一种美术风格（主色 / 字体 / 字号 / 间距 / 圆角令牌）".to_string()
    };
    let assets_hint = if !assets_generated {
        "按当前风格生成角色 / 场景 / 道具 / 界面 / 动画 / 音效资产清单与预览".to_string()
    } else if stale_count > 0 {
        format!(
            "风格已更换：还有 {} 个资产未按新风格重新生成（可单独重生成或全部重生成）",
            stale_count
        )
    } else if assets_done {
        format!("已生成 {} 个资产预览，可继续单资产重生成或调整登记信息", total_assets)
    } else {
        "先按当前风格生成资产清单与预览".to_string()
    };
    let confirm_hint = if confirmed_done {
        format!("{} 个资产已全部确认，可生成 UI 设计稿", total_assets)
    } else if !assets_generated {
        "先生成资产，再逐个确认（也可一键确认全部）".to_string()
    } else if stale_count > 0 {
        format!("请先按新风格重新生成 {} 个资产，再重新确认", stale_count)
    } else {
        format!("还有 {} 个资产待确认；确认后才能生成 UI 设计稿", unconfirmed_count)
    };
    let action_gap = action_asset_issues(project_dir, file);
    let ui_hint = if ui_done {
        "UI 设计稿已生成并通过非空白 / 非占位校验".to_string()
    } else if !ui_available {
        "尚未满足资产门槛：先完成风格选择、生成并确认资产".to_string()
    } else if !ui_issues.is_empty() {
        format!("已有 UI 设计稿未通过校验：{}", clip_chars(&ui_issues[0], 80))
    } else {
        "基于已确认资产与同一套风格令牌，把原型整理成界面 / HUD 设计稿".to_string()
    };

    let steps = vec![
        AssetFlowStep {
            id: "style".into(),
            label: "风格预设".into(),
            hint: style_hint,
            done: style_done,
        },
        AssetFlowStep {
            id: "assets".into(),
            label: "生成资产".into(),
            hint: assets_hint,
            done: assets_done,
        },
        AssetFlowStep {
            id: "confirm".into(),
            label: "确认资产".into(),
            hint: confirm_hint,
            done: confirmed_done,
        },
        AssetFlowStep {
            id: "ui".into(),
            label: "生成 UI".into(),
            hint: ui_hint,
            done: ui_done,
        },
    ];

    let gate_message = if !style_done {
        "请先选择美术风格预设（复用设计预设令牌），再生成资产。".to_string()
    } else if !assets_generated {
        "还没有生成美术资产：先点「生成资产清单与预览」，确认后再生成 UI 设计稿。".to_string()
    } else if stale_count > 0 {
        format!(
            "风格已更换，还有 {} 个资产未按新风格重新生成；请先重新生成并确认资产，再生成 UI 设计稿。",
            stale_count
        )
    } else if unconfirmed_count > 0 {
        format!(
            "还有 {} 个资产待确认；请逐个确认或点「确认全部资产」后再生成 UI 设计稿。",
            unconfirmed_count
        )
    } else {
        "资产已全部确认且与当前风格一致，可以生成 UI 设计稿。".to_string()
    };

    let next = steps.iter().find(|s| !s.done);
    let next_step = next.map(|s| s.id.clone()).unwrap_or_default();
    let next_label = next.map(|s| s.label.clone()).unwrap_or_default();
    let done_count = steps.iter().filter(|s| s.done).count();
    let percent = ((done_count as f64 / steps.len() as f64) * 100.0).round() as u32;
    let conclusion = if steps.iter().all(|s| s.done) {
        "「风格 → 资产 → 确认 → UI」流程已完成；可单独重生成资产或换风格后再生成 UI。".to_string()
    } else if let Some(n) = next {
        format!("已完成 {}/{} 步，下一步：{}。", done_count, steps.len(), n.label)
    } else {
        format!("已完成 {}/{} 步。", done_count, steps.len())
    };

    let gate_message = if action_gap.is_empty() { gate_message } else { format!("{} 另有动作资产提醒：{}", gate_message, clip_chars(&action_gap[0], 120)) };
    let visual_blocks: Vec<String> = file
        .assets
        .iter()
        .filter(|a| a.visual_blocking && !a.stale)
        .map(|a| clip_chars(&a.name, 30))
        .collect();
    let gate_message = if visual_blocks.is_empty() {
        gate_message
    } else {
        format!(
            "{} 另有 {} 个资产画面质检未通过（分辨率过低 / 过糊 / 没有可用动作帧）：{}，建议先重新生成。",
            gate_message,
            visual_blocks.len(),
            visual_blocks.join("、")
        )
    };
    AssetFlowState {
        steps,
        style_done,
        assets_done,
        confirmed_done,
        ui_done,
        ui_available,
        stale_count,
        unconfirmed_count,
        next_step,
        next_label,
        percent,
        conclusion,
        gate_message,
    }
}

/// 给 `game_balance::game_flow_state` 用的资产流程小结（非小游戏返回 None）。
pub fn asset_flow_summary(project_dir: &Path) -> Option<AssetFlowSummary> {
    let meta = crate::generator::read_meta(project_dir)?;
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return None;
    }
    let file = read_library_file(project_dir).ok().flatten().unwrap_or_default();
    let flow = compute_flow(project_dir, &file);
    let assets_generated = !file.assets.is_empty();
    let hint = if flow.confirmed_done {
        "已选风格并确认美术资产，可生成界面 / HUD".to_string()
    } else if !flow.style_done {
        "先选风格 / 美术预设，生成角色、场景、道具、界面、动画、音效资产并确认".to_string()
    } else if !assets_generated {
        "已选风格，生成资产清单与预览并确认".to_string()
    } else if flow.stale_count > 0 {
        format!(
            "风格已更换：按新风格重新生成并确认 {} 个资产",
            flow.stale_count
        )
    } else {
        format!("还有 {} 个资产待确认", flow.unconfirmed_count)
    };
    Some(AssetFlowSummary {
        style_done: flow.style_done,
        assets_generated,
        assets_done: flow.assets_done,
        confirmed_done: flow.confirmed_done,
        ui_done: flow.ui_done,
        ready: flow.ui_available,
        stale_count: flow.stale_count,
        unconfirmed_count: flow.unconfirmed_count,
        hint,
    })
}

// ---------------- 提示词 ----------------

fn balance_keys(project_dir: &Path) -> HashSet<String> {
    crate::game_balance::game_balance_state(project_dir)
        .map(|s| s.params.into_iter().map(|p| p.key).collect())
        .unwrap_or_default()
}

fn link_line(keys: &HashSet<String>, want: &str, fallback: &str) -> String {
    if keys.contains(want) {
        format!("数值卡：{}", want)
    } else {
        fallback.to_string()
    }
}

struct PlanDraft {
    id: String,
    category: &'static str,
    name: String,
    usage: String,
    linked: String,
    note: String,
    anim_type: String,
    actions: String,
    /// 默认演示视频路径（仅 video 形态的动画资产用；其它留空）。
    video: &'static str,
}

fn draft(
    id: impl Into<String>,
    category: &'static str,
    name: &str,
    usage: &str,
    linked: String,
    anim_type: impl Into<String>,
    actions: impl Into<String>,
) -> PlanDraft {
    PlanDraft {
        id: id.into(),
        category,
        name: name.into(),
        usage: usage.into(),
        linked,
        note: "由风格预设生成；可单独重新生成或换风格".into(),
        anim_type: anim_type.into(),
        actions: actions.into(),
        video: "",
    }
}

/// 按小游戏类型生成动作类资产计划：
/// - 横版动作 / 平台 / RPG / 休闲 / 通用：沿用默认完整动作表；
/// - 跑酷 / 射击 / 塔防 / 消除 / 解谜 / 模拟经营 / 放置：按类型替换成对应的动作表（不硬塞劈砍 / 技能）。
fn genre_animation_drafts(genre: &str) -> Vec<PlanDraft> {
    let d = |id: &'static str, name: &'static str, usage: &'static str, anim_type: &'static str, actions: &'static str| {
        draft(id, "animation", name, usage, "玩法设计卡：动作与反馈".into(), anim_type, actions)
    };
    match genre {
        "runner" => vec![
            d("gen-action-run", "主角奔跑动作", "跑酷循环奔跑（4×2 8 帧）：落地接触 → 下压 → 蹬离抬膝 → 腾空", "spritesheet", "run"),
            d("gen-action-jump", "主角跳跃动作", "起跳蓄力 → 蹬地 → 滞空 → 下落 → 落地缓冲（4×2 8 帧）", "spritesheet", "jump"),
            d("gen-action-slide", "主角滑铲 / 下蹲动作", "下蹲压低滑过障碍再起身（2×2 4 帧）", "spritesheet", "slide"),
            d("gen-action-dodge", "主角闪避 / 冲刺动作", "高速冲刺残影与回位（2×2 4 帧）", "spritesheet", "dodge"),
            d("gen-action-hurt", "主角受击 / 撞障碍动作", "撞击冲击 → 后仰 / 缩身 → 回弹 → 恢复（2×2 4 帧）", "spritesheet", "hurt"),
            d("gen-fx-run-hit", "撞击 / 得分特效", "障碍撞击火花与吃金币 / 得分爆闪序列帧（4×2 8 帧）", "effect", "hit, clear"),
        ],
        "shooter" => vec![
            d("gen-action-hero-aim", "主角瞄准动作", "举枪瞄准、微调准星与回正（2×2 4 帧循环）", "spritesheet", "aim"),
            d("gen-action-hero-shoot", "主角射击 / 开火动作", "举枪 → 预备 → 开火瞬间（命中帧第 3 格）→ 后坐 → 回正（4×2 8 帧）", "spritesheet", "shoot"),
            d("gen-action-hero-reload", "主角换弹动作", "收枪 → 退弹匣 → 装填上膛 → 回位瞄准（2×2 4 帧）", "spritesheet", "reload"),
            d("gen-action-hero-run", "主角移动 / 奔跑动作", "射击游戏移动 / 奔跑循环（4×2 8 帧）", "spritesheet", "run"),
            d("gen-action-hero-dodge", "主角闪避翻滚动作", "翻滚 / 冲刺残影与回位（2×2 4 帧）", "spritesheet", "dodge"),
            d("gen-action-hero-hurt", "主角受击动作", "受击冲击 → 后仰 → 回弹 → 恢复（2×2 4 帧）", "spritesheet", "hurt"),
            d("gen-action-hero-death", "主角死亡动作", "失衡 → 倒下 → 落地 → 静止停留（4×2 8 帧）", "spritesheet", "death"),
            d("gen-action-enemy-shoot", "敌人射击 / 受击动作", "敌人瞄准 → 开火（命中帧）→ 后坐 + 受击 4 帧（4×3 12 帧）", "spritesheet", "shoot, hurt"),
            d("gen-fx-bullet-hit", "子弹命中 / 爆炸特效", "子弹命中火花、爆炸与消散序列帧（4×2 8 帧）", "effect", "hit, clear"),
        ],
        "tower_defense" => vec![
            d("gen-action-enemy-walk", "敌人行进动作", "敌人沿路径行走 / 飞行循环（4×2 8 帧循环）", "spritesheet", "walk"),
            d("gen-action-enemy-hurt", "敌人受击动作", "被炮塔命中时受击冲击 → 后仰 → 回弹 → 恢复（2×2 4 帧）", "spritesheet", "hurt"),
            d("gen-action-enemy-death", "敌人死亡动作", "倒下 → 落地 → 消散停留（4×2 8 帧）", "spritesheet", "death"),
            d("gen-action-tower-fire", "炮塔开火动作", "炮塔待机 → 锁定预警 → 开火炮口闪光（命中帧第 3 格）→ 后坐回正（2×2 4 帧）", "spritesheet", "fire"),
            d("gen-action-tower-upgrade", "炮塔建造 / 升级动作", "待机 → 升级光效启动 → 峰值 → 升级完成（2×2 4 帧）", "spritesheet", "upgrade"),
            d("gen-fx-tower-hit", "炮击命中 / 爆炸特效", "炮弹命中爆炸、范围扩散与消散序列帧（4×2 8 帧）", "effect", "hit, clear"),
        ],
        "match" => vec![
            d("gen-action-tile-idle", "棋盘元素待机 / 选中", "消除元素默认外观与选中放大反馈（2×2 4 帧循环）", "spritesheet", "idle"),
            d("gen-action-tile-clear", "消除元素爆闪消失", "选中放大 → 爆闪命中帧（第 3 格）→ 消散（2×2 4 帧）", "spritesheet", "clear"),
            d("gen-action-tile-spawn", "元素掉落 / 出现", "新元素从上方落入棋盘并回弹出现（4×2 8 帧）", "spritesheet", "spawn"),
            d("gen-fx-combo", "连击 / 消除特效", "连击数字、消除爆闪与清屏冲击波序列帧（4×2 8 帧）", "effect", "clear, hit"),
        ],
        "puzzle" => vec![
            d("gen-action-hero-idle", "主角待机动作", "解谜场景主角待机呼吸（2×2 4 帧循环）", "spritesheet", "idle"),
            d("gen-action-hero-interact", "主角交互 / 推拉拾取动作", "伸手 → 操作 / 推拉 / 拾取 → 收回（2×2 4 帧）", "spritesheet", "interact"),
            d("gen-action-prop-clear", "机关开启 / 状态变化", "机关 / 箱子开启：待机 → 选中 → 开启峰值 → 完成（2×2 4 帧）", "spritesheet", "clear"),
            d("gen-fx-puzzle", "解谜成功 / 机关特效", "机关触发、解锁与通关闪光序列帧（4×2 8 帧）", "effect", "hit, clear"),
        ],
        "sim" => vec![
            d("gen-action-hero-idle", "角色 / 员工待机动作", "经营场景员工 / 顾客待机呼吸（2×2 4 帧循环）", "spritesheet", "idle"),
            d("gen-action-hero-walk", "角色 / 员工走路动作", "员工 / 顾客走路循环（4×2 8 帧）", "spritesheet", "walk"),
            d("gen-action-hero-work", "工作 / 生产动作", "准备工具 → 操作 → 产出敲击 → 回位（2×2 4 帧循环）", "spritesheet", "work"),
            d("gen-action-hero-interact", "接待 / 交互动作", "伸手接待 / 收银 / 交付 → 收回（2×2 4 帧）", "spritesheet", "interact"),
            d("gen-action-building-upgrade", "建筑 / 地块升级动作", "待机 → 升级光效启动 → 峰值 → 升级完成（2×2 4 帧）", "spritesheet", "upgrade"),
            d("gen-fx-service", "产出 / 升级特效", "产出得分、升级完成与庆祝特效序列帧（4×2 8 帧）", "effect", "hit, clear"),
        ],
        "idle" => vec![
            d("gen-action-hero-idle", "主角待机动作", "挂机场景主角待机呼吸（2×2 4 帧循环）", "spritesheet", "idle"),
            d("gen-action-hero-attack", "主角自动攻击动作", "自动战斗中主角普攻（命中帧第 5 格，4×2 8 帧）", "spritesheet", "attack, slash"),
            d("gen-action-hero-skill", "主角自动技能 / 大招动作", "自动战斗技能释放（命中帧第 5 格，4×2 8 帧）", "spritesheet", "skill, ult"),
            d("gen-action-enemy-hurt", "敌人受击动作", "敌人受击冲击 → 后仰 → 回弹 → 恢复（2×2 4 帧）", "spritesheet", "hurt"),
            d("gen-action-enemy-death", "敌人死亡动作", "倒下 → 落地 → 静止停留（4×2 8 帧）", "spritesheet", "death"),
            d("gen-fx-slash", "劈砍 / 技能特效", "刀光弧线与技能命中特效序列帧（4×2 8 帧）", "effect", "slash, hit"),
        ],
        _ => Vec::new(),
    }
}

fn plan_assets_for(keys: &HashSet<String>, genre: &str) -> Vec<PlanDraft> {
    let base = plan_assets(keys);
    let custom = genre_animation_drafts(genre);
    if custom.is_empty() {
        return base;
    }
    let mut out: Vec<PlanDraft> = base
        .into_iter()
        .filter(|d| d.category != "animation")
        .collect();
    out.extend(custom);
    out
}

/// 生成资产时实际使用的清单：优先项目专属的 AI 资产规划（`.forge/game-asset-plan.json`），
/// 没有可用的规划才回退到按类型的默认模板。
fn plan_drafts_for(project_dir: &Path, keys: &HashSet<String>) -> Vec<PlanDraft> {
    if let Some(plan) = crate::game_asset_plan::read_plan(project_dir) {
        let drafts = drafts_from_plan(&plan, keys);
        if !drafts.is_empty() {
            return drafts;
        }
    }
    let genre = crate::game_pose::project_genre(project_dir);
    plan_assets_for(keys, genre)
}

/// 把资产规划（AI 归类 / 模板兜底）转成生成用的 PlanDraft 列表：
/// 把规划里的 `artDirection` 并入非 UI 资产的用途描述（游戏画面美术风格），
/// 动画资产带上 `[ref:<role-id>]` 精确绑定参考角色立绘；角色先于动画排序。
/// 非动画单图资产（角色 / 场景 / 道具）的用途描述：去掉设计卡里「3 列 × 2 行图集 / 整图 384×256 / 第 N 格」等
/// 图集规格（否则生图模型会把单个方块画成多份复制 / 网格拼图），并补上「只画 1 个完整主体」硬约束。
fn sanitize_single_asset_usage(usage: &str, category: &str) -> String {
    if usage.contains("只画 1 个完整") {
        return usage.trim().to_string();
    }
    let mut kept: Vec<String> = Vec::new();
    for part in usage.split(|c: char| c == '，' || c == ',' || c == '；' || c == ';' || c == '。' || c == '\n') {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        let lower = t.to_ascii_lowercase();
        let has_grid = lower.contains("图集")
            || (lower.contains("整图") && (lower.contains('×') || lower.contains('x')))
            || (lower.contains("列") && lower.contains("行") && (lower.contains("格") || lower.contains("帧")))
            || (lower.contains("单帧") && (lower.contains('×') || lower.contains('x')))
            || lower.contains("图集中的");
        if has_grid {
            continue;
        }
        kept.push(t.to_string());
    }
    let mut out = kept.join("，");
    if out.trim().is_empty() {
        out = usage.trim().to_string();
    }
    let rule = match category {
        "character" => "只画 1 个完整角色（单一姿势全身立绘），禁止多个角色并排 / 多格 / 设定集 / 重复排列",
        "scene" => "只画 1 张完整场景（不分格 / 不多联画 / 不重复平铺）",
        "prop" => "只画 1 个完整独立的方块 / 道具（单个主体居中，禁止多个副本 / 多格图集 / 重复排列 / 网格线）",
        _ => "只画 1 个完整主体（禁止多格 / 多副本 / 图集 / 重复排列）",
    };
    format!("{}；{}", out.trim_end_matches('，'), rule)
}

fn drafts_from_plan(plan: &crate::game_asset_plan::AssetPlan, keys: &HashSet<String>) -> Vec<PlanDraft> {
    let _ = keys;
    let art = plan.art_direction.trim();
    let from_template = plan.source.trim().eq_ignore_ascii_case("template");
    let summary_label: String = if plan.summary.trim().is_empty() {
        if from_template { "类型默认模板" } else { "AI 归类" }.to_string()
    } else {
        clip_chars(plan.summary.trim(), 60)
    };
    let linked = format!("资产规划：{}", summary_label);
    let mut out: Vec<PlanDraft> = Vec::new();
    for item in &plan.items {
        let category = normalize_category(&item.category);
        let Some(cat_static) = parse_category(&category) else {
            continue;
        };
        let name = item.name.trim();
        if name.is_empty() {
            continue;
        }
        let id = if item.id.trim().is_empty() {
            format!("plan-{}-{}", cat_static, out.len() + 1)
        } else {
            item.id.trim().to_string()
        };
        let mut usage = item.usage.trim().to_string();
        if usage.is_empty() {
            usage = format!("{}（{}）", name, category_label(cat_static));
        }
        if cat_static != "animation" && cat_static != "ui" {
            usage = sanitize_single_asset_usage(&usage, cat_static);
        }
        if !art.is_empty() && cat_static != "ui" {
            usage.push_str(&format!("；画面美术风格：{}", art));
        }
        if cat_static == "animation" && !item.ref_character.trim().is_empty() {
            usage.push_str(&format!("；参考角色：[ref:{}]", item.ref_character.trim()));
        }
        let mut anim_type = normalize_anim_type(&item.anim_type);
        let mut actions = item.actions.trim().to_ascii_lowercase();
        if cat_static == "animation" {
            if anim_type.is_empty() {
                anim_type = if name.contains("特效") || usage.contains("特效") {
                    "effect".to_string()
                } else {
                    "spritesheet".to_string()
                };
            }
            if actions.is_empty() {
                actions = if anim_type == "effect" {
                    "hit, clear".to_string()
                } else {
                    "idle".to_string()
                };
            }
            if anim_type == "effect" {
                // 特效序列不需要身份参考角色标记
                if let Some(pos) = usage.find("；参考角色：[ref:") {
                    if let Some(end) = usage[pos..].find(']') {
                        usage.replace_range(pos..pos + end + 1, "");
                    }
                }
            }
        } else {
            anim_type.clear();
            actions.clear();
        }
        out.push(PlanDraft {
            id,
            category: cat_static,
            name: name.to_string(),
            usage,
            linked: linked.clone(),
            note: if from_template {
                "由类型默认模板生成；可单独重新生成或换风格".to_string()
            } else {
                "由资产规划（AI 归类）生成；可单独重新生成或换风格".to_string()
            },
            anim_type,
            actions,
            video: "",
        });
    }
    let rank = |c: &str| match c {
        "character" => 0,
        "scene" => 1,
        "prop" => 2,
        "ui" => 3,
        "animation" => 4,
        "audio" => 5,
        _ => 9,
    };
    out.sort_by_key(|d| rank(d.category));
    out
}

/// 用当前类型默认模板生成一份兜底资产规划（Claude 不可用 / 归类失败时写盘，界面仍能看到清单）。
pub fn template_asset_plan(project_dir: &Path) -> Result<crate::game_asset_plan::AssetPlan, String> {
    let _ = require_minigame(project_dir)?;
    let keys = balance_keys(project_dir);
    let genre = crate::game_pose::project_genre(project_dir);
    let items: Vec<crate::game_asset_plan::AssetPlanItem> = plan_assets_for(&keys, genre)
        .into_iter()
        .map(|d| crate::game_asset_plan::AssetPlanItem {
            id: d.id,
            category: d.category.to_string(),
            name: d.name,
            usage: d.usage,
            anim_type: normalize_anim_type(&d.anim_type),
            actions: d.actions,
            ref_character: String::new(),
        })
        .collect();
    Ok(crate::game_asset_plan::AssetPlan {
        source: "template".to_string(),
        genre: genre.to_string(),
        summary: format!(
            "按「{}」类型默认模板生成的资产清单（AI 归类不可用时的兜底）",
            crate::game_special::genre_guide(genre).label
        ),
        art_direction: String::new(),
        items,
        updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        note: String::new(),
    })
}

fn plan_assets(keys: &HashSet<String>) -> Vec<PlanDraft> {
    vec![
        draft(
            "gen-character-hero",
            "character",
            "主角（玩家角色）",
            "玩家操控角色的待机 / 移动 / 跳跃 / 攻击等状态外观",
            link_line(keys, "player.maxHp", "角色配置：玩家状态机"),
            "",
            "",
        ),
        draft(
            "gen-character-enemy",
            "character",
            "敌人（关卡敌人）",
            "关卡敌人 / Boss 的待机、移动与受击外观",
            link_line(keys, "enemy.hp", "角色配置：敌人状态机"),
            "",
            "",
        ),
        draft(
            "gen-action-hero-attack",
            "animation",
            "主角劈砍 / 攻击动作",
            "主角挥砍的起始 → 命中 → 收招动作（劈砍 / 斩击），按精灵图逐帧或骨骼动画播放",
            link_line(keys, "player.attack", "角色配置：玩家动作状态机 attack / slash"),
            "spritesheet",
            "attack, slash",
        ),
        draft(
            "gen-action-skill",
            "animation",
            "技能 / 大招动作",
            "释放技能 / 大招的角色动作（蓄力 → 释放 → 收招），劈砍类技能要包含挥砍帧",
            link_line(keys, "skill.damage", "角色配置：玩家动作状态机 skill / ult"),
            "skeleton",
            "skill, ult",
        ),
        PlanDraft {
            id: "gen-action-hero-attack-video".into(),
            category: "animation",
            name: "主角劈砍全过程演示视频".into(),
            usage: "从起手蓄力 → 挥砍命中 → 收招回到待机的完整动作演示，用于核对攻击动作与刀光节奏".into(),
            linked: link_line(keys, "player.attack", "角色配置：玩家动作状态机 attack / slash"),
            note: "在「素材/动画」或资产页点「导入视频」选择本机 mp4 / webm / mov；可循环播放核对起手与收招".into(),
            anim_type: "video".into(),
            actions: "attack, slash".into(),
            video: "",
        },
        PlanDraft {
            id: "gen-action-skill-video".into(),
            category: "animation",
            name: "技能全过程演示视频".into(),
            usage: "从起手蓄力 → 技能释放（挥砍 / 斩击）→ 命中特效 → 收招结束的完整演示，用于核对技能分段与命中帧".into(),
            linked: link_line(keys, "skill.damage", "角色配置：玩家动作状态机 skill / ult"),
            note: "在「素材/动画」或资产页点「导入视频」选择本机 mp4 / webm / mov；视频里要能看清前摇 / 命中 / 收招三段".into(),
            anim_type: "video".into(),
            actions: "skill, ult, slash, hit".into(),
            video: "",
        },
        draft(
            "gen-fx-slash",
            "animation",
            "劈砍刀光 / 斩击特效",
            "劈砍命中的刀光弧线、斩击轨迹与冲击波特效序列帧，配合攻击动作播放",
            "玩法设计卡：动作与打击反馈".into(),
            "effect",
            "slash, hit",
        ),
        draft(
            "gen-action-enemy-attack",
            "animation",
            "敌人攻击 / 受击动作",
            "敌人 / Boss 的攻击前摇、劈砍命中与受击反馈动作",
            link_line(keys, "enemy.hp", "角色配置：敌人动作状态机 attack / hurt"),
            "spritesheet",
            "attack, hurt",
        ),
        draft(
            "gen-scene-main",
            "scene",
            "主场景（关卡背景）",
            "核心玩法的关卡背景与可探索区域",
            link_line(keys, "level.totalWaves", "玩法设计卡：关卡结构"),
            "",
            "",
        ),
        draft(
            "gen-scene-result",
            "scene",
            "开始 / 结算场景",
            "开始界面、胜利与失败结算的背景",
            "玩法设计卡：核心循环".into(),
            "",
            "",
        ),
        draft(
            "gen-prop-collect",
            "prop",
            "可收集道具",
            "关卡内可拾取的金币 / 能量 / 奖励物",
            link_line(keys, "drop.chance", "玩法设计卡：奖励与掉落"),
            "",
            "",
        ),
        draft(
            "gen-prop-obstacle",
            "prop",
            "障碍 / 危险物",
            "关卡内的障碍、陷阱或敌方弹道",
            link_line(keys, "player.maxHp", "角色配置：受击与失败"),
            "",
            "",
        ),
        draft(
            "gen-prop-reward",
            "prop",
            "奖励 / 升级道具",
            "结算奖励、宝箱或升级材料图标",
            link_line(keys, "cost.upgradeGrowth", "数值卡：升级成本"),
            "",
            "",
        ),
        draft(
            "gen-ui-hud",
            "ui",
            "HUD（生命 / 得分 / 关卡）",
            "游戏内顶部状态栏：生命、得分、波次 / 计时",
            link_line(keys, "player.maxHp", "数值卡：玩家与得分"),
            "",
            "",
        ),
        draft(
            "gen-ui-screens",
            "ui",
            "开始 / 结算界面",
            "开始按钮、规则提示、胜利 / 失败与重开按钮",
            "玩法设计卡：核心循环".into(),
            "",
            "",
        ),
        draft(
            "gen-audio-bgm",
            "audio",
            "背景音乐（主循环）",
            "开始界面与核心玩法的循环背景音乐",
            "玩法设计卡：节奏与时长".into(),
            "",
            "",
        ),
        draft(
            "gen-audio-sfx",
            "audio",
            "音效（交互 / 得分 / 受伤）",
            "按钮点击、拾取得分、受伤与失败重开的音效",
            "角色配置：交互反馈".into(),
            "",
            "",
        ),
    ]
}

use crate::game_anim_demo::{build_animation_demo, DemoOptions, DemoResult};

/// 为某个动画资产从精灵图生成演示动图；失败时返回 None（不阻断资产生成，界面会提示原因）。
fn build_demo_for_asset(
    project_dir: &Path,
    asset_id: &str,
    source_rel: &str,
    opts: &DemoOptions,
) -> Option<DemoResult> {
    let ext = Path::new(source_rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return None;
    }
    build_animation_demo(project_dir, asset_id, source_rel, opts).ok()
}

/// 动作资产覆盖的动作名列表（小写拆词）。
fn asset_action_list(a: &LibraryAsset) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in a.actions.split(|c| c == ',' || c == '，' || c == '/' || c == '、' || c == ';' || c == ' ') {
        let t = raw.trim().to_lowercase();
        if !t.is_empty() {
            out.push(t);
        }
    }
    // 没填动作名时按资产名称兜底（如「主角劈砍 / 攻击动作」）；用途里常写"包含劈砍帧"
    // 之类的说明，不能作为覆盖依据，否则技能描述会把劈砍缺口掩盖掉。
    if out.is_empty() {
        let name = a.name.to_lowercase();
        for key in ["slash", "attack", "hit", "skill", "ult", "劈砍", "斩", "攻击", "技能", "大招"] {
            if name.contains(key) {
                out.push(key.to_string());
            }
        }
    }
    out
}

fn asset_covers_any(a: &LibraryAsset, keys: &[&str]) -> bool {
    let list = asset_action_list(a);
    keys.iter().any(|k| list.iter().any(|x| x == k || x.contains(k)))
}

/// 动作资产缺口：技能需要有精灵图或骨骼动画；劈砍需要有对应动作资产。
/// 只看「已确认」资产（非已确认的资产不算交付），返回给人话的问题列表。
pub fn action_asset_issues(project_dir: &Path, file: &LibraryFile) -> Vec<String> {
    let mut issues: Vec<String> = Vec::new();
    let confirmed: Vec<&LibraryAsset> = file
        .assets
        .iter()
        .filter(|a| a.confirmed && !a.stale)
        .collect();
    if confirmed.is_empty() {
        return issues;
    }
    let anim_assets: Vec<&LibraryAsset> = confirmed
        .iter()
        .copied()
        .filter(|a| normalize_category(&a.category) == "animation")
        .collect();
    let has_core_character = confirmed
        .iter()
        .any(|a| normalize_category(&a.category) == "character");
    if anim_assets.is_empty() {
        issues.push(
            "还没有「动画」类已确认资产：技能需要有精灵图或骨骼动画，攻击 / 劈砍需要有对应动作资产（如主角劈砍动作、技能 / 大招动作、劈砍刀光）。请先生成或登记动画资产并确认。".to_string(),
        );
        return issues;
    }
    // 每个动画资产都要有明确形态（精灵图 / 骨骼 / 特效序列）
    let untyped: Vec<String> = anim_assets
        .iter()
        .filter(|a| normalize_anim_type(&a.anim_type).is_empty())
        .map(|a| clip_chars(&a.name, 30))
        .collect();
    if !untyped.is_empty() {
        issues.push(format!(
            "动画资产没有标注形态（精灵图 / 骨骼）：{}。请在资产详情选择形态，确认真实可播放。",
            untyped.join("、")
        ));
    }
    // 可播放的角色动作只认精灵图 / 骨骼：特效序列只是打击特效，全过程视频是动作参考，
    // 两者都不能替代游戏里真正播放的角色动作。
    let action_anims: Vec<&LibraryAsset> = anim_assets
        .iter()
        .copied()
        .filter(|a| matches!(normalize_anim_type(&a.anim_type).as_str(), "spritesheet" | "skeleton"))
        .collect();
    // 视频形态的动画资产必须真的绑定到视频文件，否则只是空壳
    let missing_video: Vec<String> = anim_assets
        .iter()
        .filter(|a| {
            if normalize_anim_type(&a.anim_type) != "video" {
                return false;
            }
            let rel = a.video.trim();
            if rel.is_empty() {
                return true;
            }
            sanitize_rel(rel).map(|r| !project_dir.join(r).is_file()).unwrap_or(true)
        })
        .map(|a| clip_chars(&a.name, 30))
        .collect();
    if !missing_video.is_empty() {
        issues.push(format!(
            "动画视频资产还没导入视频文件：{}。请在资产详情点「导入视频」选择本机 mp4 / webm / mov，记录起手 → 释放结束全过程。",
            missing_video.join("、")
        ));
    }
    // 非视频形态的动画资产：应能从精灵图切出演示动图（APNG）；还没生成时提醒（不阻断）
    // 只有登记了可切帧的位图（png / jpg / webp）却还没生成演示动图时才提醒；
    // SVG 占位缩略图无法切帧，不催促。
    let missing_demo: Vec<String> = anim_assets
        .iter()
        .filter(|a| {
            normalize_anim_type(&a.anim_type) != "video"
                && a.demo.trim().is_empty()
                && matches!(
                    Path::new(a.file.trim())
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str(),
                    "png" | "jpg" | "jpeg" | "webp"
                )
        })
        .map(|a| clip_chars(&a.name, 30))
        .collect();
    if !missing_demo.is_empty() {
        issues.push(format!(
            "动画资产还没有生成全过程演示动图：{}。打开资产详情点「生成演示动图」（可指定行 × 列与 fps），从精灵图切帧自动生成循环 APNG。",
            missing_demo.join("、")
        ));
    }
    let genre = crate::game_pose::project_genre(project_dir);
    let require_battle = crate::game_pose::genre_requires_battle_actions(genre);
    if has_core_character && require_battle {
        let has_attack = action_anims
            .iter()
            .any(|a| asset_covers_any(a, &["attack", "slash", "劈砍", "斩", "攻击"]));
        if !has_attack {
            issues.push(
                "缺少「劈砍 / 攻击」动作资产：已有角色资产，但没有登记已确认的劈砍 / 攻击动作（精灵图逐帧或骨骼动画，动作名含 attack / slash / 劈砍）。".to_string(),
            );
        }
        let has_skill = action_anims
            .iter()
            .any(|a| asset_covers_any(a, &["skill", "ult", "skill_", "大招", "技能"]));
        if !has_skill {
            issues.push(
                "缺少「技能」动作资产：技能需要有精灵图或骨骼动画（如技能 / 大招动作或劈砍技能对应的动作序列），请在动画类资产里登记并确认。".to_string(),
            );
        }
        let type_set: Vec<String> = action_anims
            .iter()
            .map(|a| normalize_anim_type(&a.anim_type))
            .filter(|t| !t.is_empty())
            .collect();
        if !type_set.iter().any(|t| t == "spritesheet" || t == "skeleton") {
            issues.push(
                "动画资产只有特效序列，没有角色动作：技能与劈砍需要「精灵图（逐帧）」或「骨骼（骨架动画）」形态的角色动作资产（「视频（全过程）」只作参考，不能替代可播放动作）。".to_string(),
            );
        }
    }
    issues
}

fn assets_prompt_lines(file: &LibraryFile) -> String {
    let mut out = String::new();
    if file.assets.is_empty() {
        out.push_str("（资产库尚未生成任何资产）\n");
        return out;
    }
    for a in file.assets.iter().take(MAX_PROMPT_ASSETS) {
        let state = if a.stale {
            "待重生成"
        } else if a.confirmed {
            "已确认"
        } else {
            "待确认"
        };
        let anim = if normalize_category(&a.category) == "animation" {
            let vid = if !a.video.trim().is_empty() {
                format!("；全过程视频 `{}`", a.video)
            } else {
                String::new()
            };
            let grid = if a.demo_rows > 0 && a.demo_cols > 0 {
                format!("；实测网格 {} 行 × {} 列（{} 帧，切帧以此为准，禁止硬猜 5×5）", a.demo_rows, a.demo_cols, (a.demo_frames.max(1)))
            } else {
                String::new()
            };
            let plan = crate::game_pose::plan_for_actions(&a.actions, &a.name, &a.usage, &a.anim_type);
            let plan_txt = format!("；帧计划：{}", crate::game_pose::plan_brief(&plan));
            format!(
                "；形态 {}；动作 {}{}{}{}",
                anim_type_label(&a.anim_type),
                if a.actions.trim().is_empty() { "未标注" } else { a.actions.trim() },
                grid,
                plan_txt,
                vid
            )
        } else if !a.video.trim().is_empty() {
            format!("；全过程视频 `{}`", a.video)
        } else {
            String::new()
        };
        let check = if a.visual_issues.is_empty() {
            String::new()
        } else {
            format!("；画面质检：{}", clip_chars(&a.visual_issues.join(" "), 160))
        };
        let cut = if a.cutout.trim().is_empty() || a.cutout == a.file {
            String::new()
        } else {
            format!("；透明底抠图 `{}`（优先使用）", a.cutout)
        };
        let ident = if !a.identity_ref.trim().is_empty() {
            format!(
                "；身份参考 {}（配色一致度 {:.0}% / 头部相似度 {:.0}%{}）",
                a.identity_ref,
                a.identity_score * 100.0,
                a.identity_head_score * 100.0,
                if a.identity_judge.trim().is_empty() {
                    String::new()
                } else {
                    format!("；{}", a.identity_judge)
                }
            )
        } else {
            String::new()
        };
        out.push_str(&format!(
            "- [{}] {}（{}）：用途 {}；关联 {}{}；文件 `{}`{}{}{}\n",
            category_label(&a.category),
            clip_chars(&a.name, 40),
            state,
            clip_chars(&a.usage, 80),
            clip_chars(&a.linked_to, 60),
            anim,
            a.file,
            cut,
            ident,
            check
        ));
    }
    if file.assets.len() > MAX_PROMPT_ASSETS {
        out.push_str("- …（其余资产见 `.forge/game-asset-library.json`）\n");
    }
    out
}

/// 资产文件使用硬性规则：单图 vs 动画精灵图（防把单个文件当图集裁切）。
pub const SINGLE_ASSET_USAGE_RULES: &str = "【资产文件使用硬性规则（单图 vs 动画精灵图，防错切）】\n- 非动画资产（角色 / 场景 / 道具 / 界面）每个文件是一张完整单图：直接用 `<img>` 或 CSS `background-size: contain / cover; background-position: center` 显示整张图；禁止对单个文件用 `background-size: 200%+` 百分比 / 负 `background-position` / 多格网格去裁切（例如 `block-red.png` 是 1 个方块整图，不是 3×2 图集，不能用 `background-size: 324% 324%` 切格子）。\n- 只有动画类资产（anim_type=spritesheet / skeleton）才按实测 `demoRows × demoCols` 网格单帧裁切或播放 `.demo`；effect 特效序列同样按网格取帧。\n- 设计卡 / 文档里写的「方块图集 3×2 / 整图 384×256」等图集规格如果与资产库登记的文件不一致，一律以资产库实际 `file` / `animType` / `demoRows` / `demoCols` 为准；按颜色逐个登记的单图就用单图整张显示，不要凭空造图集切格。\n";

fn build_asset_prompt(file: &LibraryFile, meta: &crate::generator::ProjectMeta, project_dir: &Path) -> String {
    let mut out = String::from(
        "【小游戏美术资产库（.forge/game-asset-library.json，资产与 UI 共用同一套风格令牌）】\n",
    );
    out.push_str(&format!(
        "项目：{}（{}）\n",
        meta.name, meta.description
    ));
    match file.style.as_ref() {
        Some(style) => out.push_str(&style_prompt_block(style)),
        None => out.push_str("（尚未选择风格预设：请先在「资产」页选择风格，再生成资产与 UI）\n"),
    }
    out.push_str(&format!(
        "资产数量：{}（已确认 {}）\n",
        file.assets.len(),
        file.assets.iter().filter(|a| a.confirmed && !a.stale).count()
    ));
    out.push_str(&assets_prompt_lines(file));
    out.push_str(crate::game_visual::VISUAL_CLARITY_PROMPT);
    out.push('\n');
    out.push_str(crate::game_visual::CHARACTER_DEPTH_PROMPT);
    out.push('\n');
    out.push_str(&crate::game_pose::genre_action_prompt_block(project_dir));
    out.push_str("【角色身份一致性（硬性）】主角立绘 `gen-character-hero` / 敌人立绘 `gen-character-enemy` 是各自角色的身份锚点：立绘只画单一姿势作为参考图；所有主角 / 敌人动作 / 技能资产生成时会自动附带对应立绘参考图（Seedream 4.0 参考图），生成后按配色 / 服装余弦相似度核对必须 ≥52%，低于阈值视为「不是同一个人」打回重出；重新生成立绘会把同角色动作标记待重生成。同一角色在立绘 / 动作 / 技能 / UI / 代码中必须保持同发型、同服装、同配色、同武器；不同角色素材不能混贴成同一角色。\n");
    out.push_str("【透明底与环境融合（硬性）】角色 / 怪物 / 动作 / 特效 / 道具使用透明底 PNG（生成后 Forge 自动抠图并写回 file / cutout；手动素材优先引用 `cutout` 透明版本）；禁止把白 / 灰 / 黑底整图直接贴进界面或游戏；按正常 alpha 叠加，不要用 mix-blend-mode multiply / screen 硬盖；每个角色 / 怪物脚底要有半透明椭圆接触阴影 + 柔和投影（drop-shadow 或阴影节点）落在同一地面，背景与环境光向一致，让角色融入场景。精灵图一个动作一张表（4×2 = 8 帧约定），姿态按动作名覆盖待机 / 走路 / 奔跑 / 跳跃 / 普攻 / 技能 / 受击 / 死亡，写清前摇 → 命中 → 收招与命中帧，脚底基线 / 角色身份 / 武器手固定。\n");
    out.push_str("【资产库专属硬性要求】普通怪与精英怪都要有可见立绘（敌人立绘不能被普通怪只剩血条；精英怪可放大 / 变色调区分）；主角立绘 / 劈砍 / 技能精灵图必须是同一角色设计；精灵图请用固定网格（推荐 4 列 × 2 行 = 8 帧），资产生成后自动质检会记录实测网格，代码切帧以实测网格（demoRows × demoCols）为准。\n");
    out.push_str(
        "硬性要求：角色 / 场景 / 道具 / 界面 / 动画 / 音效的风格必须与上述令牌一致（主色、字体、字号、间距、圆角）；引用资产时使用登记文件路径（原型 / 代码里按相对项目根目录写 `.forge/game-asset-previews/...`，缺失时用同令牌的代码绘制图形回退）；已确认的界面 / HUD 类资产必须真正用在战斗 HUD（生命 / 得分 / 关卡 / 计时）与开始 / 结算界面里，不能只列在清单里不用；角色与技能不能静态站桩：技能需要有精灵图（逐帧）或骨骼（骨架动画），主角与敌人的每次劈砍 / 攻击都要有对应的动作资产（攻击 / 劈砍 / 受击帧或骨骼 clip），并同步登记形态与动作名到 `.forge/game-asset-library.json`；技能 / 劈砍必须做成「英雄动作关键帧（前摇 → 命中 → 收招）+ 独立特效层 + 命中反馈（hitstop / 闪烁 / 震动 / 飘字）」，精灵图按固定网格单帧裁切，严禁把整张精灵图放大铺满当技能底图或全屏特效；修改资产或新增素材后同步更新该文件。所有产物仅保存在本机项目内，不上传。\n",
    );
    if !file.assets.is_empty() {
        let anim_assets: Vec<&LibraryAsset> = file.assets.iter()
            .filter(|a| normalize_category(&a.category) == "animation")
            .collect();
        if anim_assets.is_empty() {
            out.push_str("【动画与动作缺口】资产库里还没有「动画」类资产：角色 / 技能需要有精灵图或骨骼动画，劈砍要有对应的动作资产（主角劈砍 / 攻击动作、技能 / 大招动作、劈砍刀光特效、敌人攻击 / 受击动作）。请先生成或登记这些动画资产并确认，再写攻击 / 技能逻辑。\n");
        } else {
            for a in &anim_assets {
                let demo = if !a.demo.trim().is_empty() {
                    format!("；演示动图 `{}`（{} 帧）", a.demo, a.demo_frames.max(1))
                } else {
                    String::new()
                };
                let vid = if !a.video.trim().is_empty() {
                    format!("；全过程视频 `{}`", a.video)
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "- 动画资产：{}（形态 {}；动作 {}；{}{}{}）\n",
                    clip_chars(&a.name, 40),
                    anim_type_label(&a.anim_type),
                    if a.actions.trim().is_empty() { "未标注" } else { a.actions.trim() },
                    if a.confirmed && !a.stale { "已确认" } else { "待确认 / 待重生成" },
                    demo,
                    vid
                ));
            }
            out.push_str("动画资产的「全过程演示」默认由精灵图自动切帧生成循环动图（APNG，`.forge/game-asset-previews/<id>-demo.png`）：按固定网格把精灵图切成单帧、去掉水印与空白后循环播放，用来核对起手 → 命中 → 收招的节奏与命中帧；实现时仍要按网格单帧 / 骨骼 clip 播放并在命中帧触发独立特效层。也支持额外导入 mp4 / webm / mov 全过程视频作参考（可选）。精灵图要按网格排帧（单格等尺寸、无文字水印），不要整张铺满或只有静态站姿。\n");
            out.push_str("【最终代码必须体现（落地硬性要求）】把已确认动画资产与该资产的处理逻辑复制 / 引入前端运行目录（优先 `frontend/public/assets/`），源码里真实加载并播放：技能释放 = 英雄技能动作 + 独立技能特效 + 音效；普攻劈砍 = 攻击动作 + 刀光 + 命中音效；怪物受击 = 受击动作 + 闪白 / 火花 / 击退 + 受击音效；命中帧同步触发伤害判定、hitstop、震屏与飘字；不能只在注释里写资产名而代码里没用。\n");
        }
    }
    out.push_str(SINGLE_ASSET_USAGE_RULES);
    out
}

fn build_ui_prompt(file: &LibraryFile, meta: &crate::generator::ProjectMeta, project_dir: &Path) -> String {
    let mut out = String::from(
        "【小游戏 UI 生成令牌（风格 → 资产 → UI，与资产库共用同一套设计令牌）】\n",
    );
    out.push_str(&format!(
        "项目：{}（{}）\n",
        meta.name, meta.description
    ));
    match file.style.as_ref() {
        Some(style) => out.push_str(&style_prompt_block(style)),
        None => out.push_str("（尚未选择风格预设）\n"),
    }
    let confirmed: Vec<&LibraryAsset> = file
        .assets
        .iter()
        .filter(|a| a.confirmed && !a.stale)
        .collect();
    if confirmed.is_empty() {
        out.push_str("（还没有已确认资产：请先在「资产」页完成资产生成与确认，再生成 UI 设计稿）\n");
    } else {
        out.push_str(&format!(
            "已确认资产（{} 个，UI 设计稿必须复用这些资产与同一套风格令牌）：\n",
            confirmed.len()
        ));
        for a in confirmed.iter().take(MAX_PROMPT_ASSETS) {
            let cut = if a.cutout.trim().is_empty() || a.cutout == a.file {
                String::new()
            } else {
                format!("；透明底抠图 `{}`（优先使用）", a.cutout)
            };
            out.push_str(&format!(
                "- [{}] {}：用途 {}；关联 {}；文件 `{}`{}\n",
                category_label(&a.category),
                clip_chars(&a.name, 40),
                clip_chars(&a.usage, 80),
                clip_chars(&a.linked_to, 60),
                a.file,
                cut
            ));
        }
        if confirmed.len() > MAX_PROMPT_ASSETS {
            out.push_str("- …（其余已确认资产见 `.forge/game-asset-library.json`）\n");
        }
        let anim_assets: Vec<&LibraryAsset> = confirmed
            .iter()
            .copied()
            .filter(|a| normalize_category(&a.category) == "animation")
            .collect();
        if !anim_assets.is_empty() {
            out.push_str("【动画 / 动作资产（技能与劈砍表现必须引用）】\n");
            for a in &anim_assets {
                let demo = if !a.demo.trim().is_empty() {
                    format!("；演示动图 `{}`（{} 帧）", a.demo, a.demo_frames.max(1))
                } else {
                    String::new()
                };
                let vid = if !a.video.trim().is_empty() {
                    format!("；全过程视频 `{}`", a.video)
                } else {
                    String::new()
                };
                let grid = if a.demo_rows > 0 && a.demo_cols > 0 {
                    let plan = crate::game_pose::plan_for_actions(&a.actions, &a.name, &a.usage, &a.anim_type);
                    format!("；实测网格 {} 行 × {} 列；帧计划：{}", a.demo_rows, a.demo_cols, crate::game_pose::plan_summary(&plan))
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "- {}（{}；动作 {}{}）：文件 `{}`{}{}\n",
                    clip_chars(&a.name, 40),
                    anim_type_label(&a.anim_type),
                    if a.actions.trim().is_empty() { "未标注" } else { a.actions.trim() },
                    grid,
                    a.file,
                    demo,
                    vid
                ));
            }
            out.push_str("动画资产的「全过程演示」默认由精灵图自动切帧生成循环动图（APNG，`.forge/game-asset-previews/<id>-demo.png`）：按固定网格切成单帧、去掉水印与空白后循环播放，用来核对起手 → 命中 → 收招的节奏与命中帧；实现时仍要按网格单帧 / 骨骼 clip 播放并在命中帧触发独立特效层。也支持额外导入 mp4 / webm / mov 全过程视频作参考（可选）。精灵图要按网格排帧（单格等尺寸、无文字水印），不要整张铺满或只有静态站姿。\n");
            out.push_str("动画资产用法（硬性）：上面列出的每个已确认动画资产都必须在设计稿里真实出现（按文件名引用，缺失会被校验拦下）：角色动作类（精灵图 / 骨骼）用于角色立绘 / 战斗 / 技能状态，特效序列用于命中 / 劈砍 / 技能特效层；精灵图 / 骨骼图只能按固定网格单帧裁切给角色动作使用（`background-position` + `background-size: 300%` 之类的帧网格，或 `<img>` 单格裁切，动作名对应到帧区间），并把技能 / 劈砍拆成 前摇 → 命中 → 收招 三个状态；使命中帧在命中点生成独立特效层（刀光弧线 / 冲击波 / 粒子，可用 CSS 渐变 / 伪元素 / 代码绘制或单独的特效序列帧），配合屏幕震动、伤害飘字与 hitstop 示意。严禁把整张精灵图 / 骨骼图 `background-size: 100% / cover / ≥90%` 铺满当技能底图或全屏特效；整张动画图只允许作为单帧裁切的来源出现。\n");
        }
        let ui_assets: Vec<&LibraryAsset> = confirmed
            .iter()
            .copied()
            .filter(|a| normalize_category(&a.category) == "ui")
            .collect();
        if !ui_assets.is_empty() {
            out.push_str("【界面 / HUD 类资产（必须用进 UI 设计稿）】\n");
            for a in &ui_assets {
                out.push_str(&format!(
                    "- {}：文件 `{}`\n",
                    clip_chars(&a.name, 40),
                    a.file
                ));
            }
            out.push_str(
                "界面 / HUD 类资产不能只列在清单里不用：战斗 / 核心玩法页的顶部状态栏（生命 / 得分 / 关卡 / 计时等）必须引用 HUD 资产的 `file` 路径（例如 `<img>` 放在 HUD 头像框 / 状态条 / 图标位，配合 CSS 裁切或 `background-position` 取用部件；也可以用 `object-fit` / `clip-path` / `background-size` 只取需要的部件），开始 / 结算页必须引用「开始 / 结算界面」资产（按钮、面板、图标位）。其余角色 / 场景 / 道具资产按用途引用。所有已确认资产都不能只出现在注释或说明里。\n",
            );
        }
    }
    out.push_str(&crate::game_pose::genre_action_prompt_block(project_dir));
    out.push_str("【画面清晰度与角色立体感（UI 设计稿硬性）】\n");
    out.push_str(crate::game_visual::VISUAL_CLARITY_PROMPT);
    out.push('\n');
    out.push_str(crate::game_visual::CHARACTER_DEPTH_PROMPT);
    out.push('\n');
    out.push_str(
        "UI 设计稿落地：战斗页背景单张 16:9 等比 cover 铺满（不重复 / 不拉伸）；角色 / 怪物 / 道具 / 动作 / 特效只引用透明底 PNG（`file` 或 `cutout` 透明版本），按正常 alpha 叠加，不要再画白 / 灰底方块，也不要用 radial-gradient 遮罩、mix-blend-mode: multiply / screen 或 AdditiveBlending 去盖底 / 叠亮；每个角色 / 怪物脚底必须有半透明椭圆接触阴影（`radial-gradient(ellipse at center, rgba(0,0,0,.35), transparent 72%)`，z-index 在角色下方、紧贴脚底并落在同一地面线），可叠加柔和 drop-shadow（如 `filter: drop-shadow(0 8px 14px rgba(0,0,0,.32))`）与环境色统一，让角色融进环境；普通怪与精英怪状态都要画出可见立绘；HUD 头像用头肩特写裁切或独立图标（不要把整身立绘缩进 44px 小圆），HUD 图标优先内联 SVG，小元素上不叠 blur / 大发光；技能 / 命中特效做成短时锐利的小范围层（不要常驻大圆环 + blur + screen）；素材写清实测网格（例如 `background-size: 400% 200%` 对应 4 列 × 2 行），不要写死 5×5；角色 / 敌人的待机 / 移动 / 跳跃 / 攻击 / 技能 / 受击 / 死亡等状态要按姿态规范画出对应剪影（前摇 → 命中 → 收招）。\n",
    );
    out.push_str(
        "硬性要求：UI 设计稿只能引用已确认资产，不得引用未确认 / 待重生成的资产；技能与劈砍表现要在设计稿对应状态里体现（攻击 → 劈砍刀光帧、技能 → 技能动作帧），不能只有静态站姿；已确认资产的 `file` 路径必须原样写进 HTML（相对项目根目录写 `.forge/game-asset-previews/...` 或按设计稿位置写 `../../game-asset-previews/...` 均可，预览时由 Forge 自动解析为可显示地址），禁止改成远程图片或纯色块占位；界面 / HUD 类资产必须体现到 HUD 与开始 / 结算界面中；主色、字体、字号刻度、间距刻度与圆角必须沿用上面的风格令牌；禁止空白页、无正文空壳与 TODO / 占位符，生成后必须自检；未确认资产时不得继续生成 UI（需先回「资产」页确认）。\n",
    );
    out.push_str(SINGLE_ASSET_USAGE_RULES);
    // 项目铁律 · UI 要求（界面信息克制）：小游戏 UI 设计稿同样遵守
    out.push_str("\n\n");
    out.push_str(crate::ui_rule::block());
    out.push('\n');
    // 小游戏交互体验补充规范：键盘 / 手柄导航 + HUD 状态更新（Three.js 另加 3D HUD 规范）
    out.push_str(&crate::game_ux::ui_prompt_block(project_dir));
    out
}

/// 给对话 / 代码 / 原型提示词注入资产库摘要（非小游戏或尚未选择风格返回空串）。
pub fn asset_prompt_block(project_dir: &Path) -> String {
    let Some(meta) = crate::generator::read_meta(project_dir) else {
        return String::new();
    };
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let file = read_library_file(project_dir).ok().flatten().unwrap_or_default();
    if file.style.is_none() && file.assets.is_empty() {
        return String::new();
    }
    format!("\n\n---\n{}", build_asset_prompt(&file, &meta, project_dir))
}

/// 给 UI 设计稿生成提示词注入风格 + 已确认资产（非小游戏 / 未选风格返回空串）。
pub fn ui_prompt_block(project_dir: &Path) -> String {
    let Some(meta) = crate::generator::read_meta(project_dir) else {
        return String::new();
    };
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let file = read_library_file(project_dir).ok().flatten().unwrap_or_default();
    if file.style.is_none() && file.assets.is_empty() {
        return String::new();
    }
    build_ui_prompt(&file, &meta, project_dir)
}

/// 生成 UI 前的硬门槛：小游戏项目必须先完成「风格 → 资产 → 全部确认」。
/// 通过时返回要注入 UI 提示词的风格 + 已确认资产块；非小游戏返回空串。
pub fn ui_generation_block(project_dir: &Path) -> Result<String, String> {
    let Some(meta) = crate::generator::read_meta(project_dir) else {
        return Ok(String::new());
    };
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return Ok(String::new());
    }
    let file = read_library_file(project_dir)?.unwrap_or_default();
    let flow = compute_flow(project_dir, &file);
    if !flow.ui_available {
        return Err(format!(
            "还不能生成 UI 设计稿：{} 请先到「资产」页完成「风格 → 资产 → 确认」后再生成（现有原型与其它文件不会被改动）。",
            flow.gate_message
        ));
    }
    Ok(format!("\n\n---\n{}", build_ui_prompt(&file, &meta, project_dir)))
}

// ---------------- 状态与操作 ----------------

/// 读取项目内视频文件的 data URL；返回 (rel, exists, too_large, data_url)。
fn video_preview(project_dir: &Path, raw: &str) -> (String, bool, bool, String, String) {
    let Some(rel) = sanitize_rel(raw) else {
        return (String::new(), false, false, String::new(), String::new());
    };
    let p = project_dir.join(&rel);
    if !p.is_file() {
        return (rel, false, false, String::new(), String::new());
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !is_video_ext(&ext) {
        return (rel, true, false, String::new(), String::new());
    }
    let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    if size > MAX_PREVIEW_VIDEO_BYTES {
        return (rel, true, true, String::new(), String::new());
    }
    let mime = match ext.as_str() {
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        _ => "video/mp4",
    };
    let data_url = if size <= MAX_VIDEO_DATA_URL_BYTES {
        fs::read(&p)
            .map(|bytes| format!("data:{};base64,{}", mime, STANDARD.encode(bytes)))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let proto_url = asset_protocol_url(project_dir, &rel);
    (rel, true, false, data_url, proto_url)
}

/// 读取演示动图（APNG）的 data URL 与帧数信息；返回 (rel, exists, data_url, frames)。
fn demo_preview(project_dir: &Path, raw: &str) -> (String, bool, String, u32) {
    let Some(rel) = sanitize_rel(raw) else {
        return (String::new(), false, String::new(), 0);
    };
    let p = project_dir.join(&rel);
    if !p.is_file() {
        return (rel, false, String::new(), 0);
    }
    let size = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    if size == 0 || size > MAX_PREVIEW_IMAGE_BYTES * 2 {
        return (rel, true, String::new(), 0);
    }
    let frames = crate::game_anim_demo::apng_info(&p).map(|x| x.2 as u32).unwrap_or(1);
    let url = fs::read(&p)
        .map(|bytes| format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
        .unwrap_or_default();
    (rel, true, url, frames)
}

/// 画面质检规则版本（4 = 清晰度 / 姿态计划网格 + 角色一致性 + 视觉画面质检；
/// 老资产首次读取状态自动补跑）。
const VISUAL_RULE_VERSION: u32 = 4;

fn needs_visual_refresh(a: &LibraryAsset) -> bool {
    !a.file.trim().is_empty() && (!a.visual_checked || a.visual_version < VISUAL_RULE_VERSION)
}

/// 判断一个资产是不是「身份参考主立绘」（主角 / 敌人角色本体）以及属于哪一侧。
fn identity_side_of_master(id: &str, name: &str, usage: &str) -> Option<&'static str> {
    let hay = format!("{} {} {}", id, name, usage).to_lowercase();
    if ["enemy", "敌人", "怪物", "boss"].iter().any(|k| hay.contains(k)) {
        return Some("enemy");
    }
    if ["hero", "主角", "玩家", "player"].iter().any(|k| hay.contains(k)) {
        return Some("hero");
    }
    None
}

/// 对单个资产跑一次自动画面质检（只读图片，不删改用户文件），回写问题 / 实测网格 / 身份一致度。
/// `doubao` 有值且是本地网关时，角色动作资产在确定性质检通过后再追加视觉一致性质检
/// （两张图是不是同一个角色）；确定性质检已拦下时不再花时间调用视觉模型。
fn refresh_visual_check(project_dir: &Path, a: &mut LibraryAsset, doubao: Option<&DoubaoConfig>) {
    let is_sheet =
        normalize_category(&a.category) == "animation" && normalize_anim_type(&a.anim_type) != "video";
    let plan = if is_sheet {
        Some(crate::game_pose::plan_for_actions(&a.actions, &a.name, &a.usage, &a.anim_type))
    } else {
        None
    };
    let ins = crate::game_visual::inspect_asset_image_with_plan(
        project_dir,
        &a.file,
        &a.category,
        &a.anim_type,
        plan.as_ref().map(|p| (p.rows, p.cols)),
    );
    let mut issues = ins.issues;
    let mut blocking = ins.blocking;
    if let Some(plan) = &plan {
        if ins.grid_frames > 1 && (a.demo_rows == 0 || a.demo_cols == 0) {
            a.demo_rows = ins.grid_rows;
            a.demo_cols = ins.grid_cols;
        }
        // 格边裁切质检：内容贴格边会被网格切帧裁掉
        let edge_issues = crate::game_visual::sprite_sheet_edge_issues(project_dir, &a.file, plan.rows, plan.cols);
        if !edge_issues.is_empty() {
            issues.extend(edge_issues);
            blocking = true;
        }
        // 姿态网格校验：实测网格与计划不符（多画 / 少画 / 合并帧）直接阻断
        if let Some(grid_issue) = crate::game_visual::plan_grid_issue(project_dir, &a.file, plan.rows, plan.cols) {
            if !issues.iter().any(|s| s.contains("画面质检不通过：精灵图实测网格")
                || s.contains("画面质检不通过：没有识别出多个动作帧"))
            {
                issues.push(grid_issue);
            }
            blocking = true;
        }
        let (rows, cols) = if a.demo_rows > 0 && a.demo_cols > 0 {
            (a.demo_rows, a.demo_cols)
        } else {
            (plan.rows, plan.cols)
        };
        // 角色一致性：动作素材必须是主角 / 敌人立绘同一个人（整身配色 + 头部 / 发型区域）
        let mut check = identity_gate(
            project_dir,
            &a.id,
            &a.name,
            &a.usage,
            &a.category,
            &a.anim_type,
            &a.file,
            rows,
            cols,
            None,
        );
        // 确定性质检通过 + 本地网关可用 → 再用视觉判定确认一次（防止同色系不同角色被放行）
        if let (Some(first), Some(cfg)) = (check.as_ref(), doubao) {
            if first.passed && !blocking && is_local_gateway(cfg) {
                let verdict = identity_reference_for(project_dir, &a.id, &a.name, &a.usage, &a.category, &a.anim_type)
                    .and_then(|r| vision_identity_verdict(cfg, project_dir, &r, &a.file));
                if verdict.is_some() {
                    check = identity_gate_with_judge(
                        project_dir,
                        &a.id,
                        &a.name,
                        &a.usage,
                        &a.category,
                        &a.anim_type,
                        &a.file,
                        rows,
                        cols,
                        verdict,
                    );
                }
            }
        }
        if let Some(check) = check {
            a.identity_ref = check.ref_id.clone();
            a.identity_score = check.palette;
            a.identity_head_score = check.head;
            a.identity_judge = check.judge_summary();
            if !check.passed && !issues.iter().any(|s| s.contains("角色一致性")) {
                issues.extend(check.issues);
                blocking = true;
            }
        }
    }
    a.visual_issues = issues;
    a.visual_blocking = blocking;
    a.visual_checked = true;
    a.visual_version = VISUAL_RULE_VERSION;
}

fn view_asset(project_dir: &Path, a: &LibraryAsset) -> LibraryAssetView {
    let rel = sanitize_rel(&a.file).unwrap_or_default();
    let primary = if rel.is_empty() {
        None
    } else {
        Some(project_dir.join(&rel))
    };
    let preview_rel = sanitize_rel(&a.preview)
        .or_else(|| Some(preview_rel_for(&a.id)))
        .unwrap_or_default();
    let preview_path = project_dir.join(&preview_rel);
    let (abs_path, exists, size_bytes) = match primary.as_ref() {
        Some(p) if p.is_file() => (
            p.to_string_lossy().to_string(),
            true,
            fs::metadata(p).map(|m| m.len()).unwrap_or(0),
        ),
        _ => {
            let p = preview_path.clone();
            let exists = p.is_file();
            (
                if exists {
                    p.to_string_lossy().to_string()
                } else {
                    String::new()
                },
                exists,
                fs::metadata(&p).map(|m| m.len()).unwrap_or(0),
            )
        }
    };
    // 视频：动画资产自身的全过程视频（file 是视频）或额外绑定的演示视频（video 字段）
    let (video_rel_raw, video_self) = if !a.video.trim().is_empty() {
        (a.video.clone(), false)
    } else if is_video_ext(
        &PathBuf::from(&abs_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase(),
    ) {
        (a.file.clone(), true)
    } else {
        (String::new(), false)
    };
    let (video_rel, video_exists, video_too_large, video_data_url, video_url) =
        if video_rel_raw.trim().is_empty() {
            (String::new(), false, false, String::new(), String::new())
        } else {
            video_preview(project_dir, &video_rel_raw)
        };
    let file_ext_lower = PathBuf::from(&abs_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_video = is_video_ext(&file_ext_lower) || !video_rel.is_empty();
    let too_large = is_video_ext(&file_ext_lower) && size_bytes > MAX_PREVIEW_VIDEO_BYTES;
    // 缩略图：主文件是视频时退回 preview（首帧 SVG / 图片）；图片 / SVG 直接内联。
    let preview_data_url = if is_video_ext(&file_ext_lower) {
        if preview_path.is_file() {
            svg_data_url(project_dir, &preview_path)
        } else if exists {
            fs::read(&PathBuf::from(&abs_path))
                .map(|b| format!("data:image/png;base64,{}", STANDARD.encode(b)))
                .unwrap_or_default()
        } else {
            String::new()
        }
    } else if exists {
        let p = PathBuf::from(&abs_path);
        let ext = file_ext_lower.as_str();
        if matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "gif") {
            if size_bytes <= MAX_PREVIEW_IMAGE_BYTES {
                fs::read(&p)
                    .map(|bytes| {
                        let mime = match ext {
                            "jpg" | "jpeg" => "image/jpeg",
                            "webp" => "image/webp",
                            "gif" => "image/gif",
                            _ => "image/png",
                        };
                        format!("data:{};base64,{}", mime, STANDARD.encode(bytes))
                    })
                    .unwrap_or_default()
            } else {
                svg_data_url(project_dir, &preview_path)
            }
        } else if ext == "svg" {
            fs::read_to_string(&p)
                .map(|s| format!("data:image/svg+xml;base64,{}", STANDARD.encode(s.as_bytes())))
                .or_else(|_| Ok::<_, ()>(svg_data_url(project_dir, &preview_path)))
                .unwrap_or_default()
        } else {
            svg_data_url(project_dir, &preview_path)
        }
    } else {
        String::new()
    };
    let (demo_rel, demo_exists, demo_data_url, demo_frames_actual) = if a.demo.trim().is_empty() {
        (String::new(), false, String::new(), 0)
    } else {
        demo_preview(project_dir, &a.demo)
    };
    LibraryAssetView {
        id: a.id.clone(),
        category: normalize_category(&a.category),
        category_label: category_label(&a.category).to_string(),
        name: a.name.clone(),
        source: normalize_source(&a.source).to_string(),
        source_label: source_label(&a.source).to_string(),
        usage: a.usage.clone(),
        linked_to: a.linked_to.clone(),
        file: a.file.clone(),
        preview: a.preview.clone(),
        preset_id: a.preset_id.clone(),
        note: a.note.clone(),
        anim_type: normalize_anim_type(&a.anim_type),
        actions: a.actions.clone(),
        confirmed: a.confirmed,
        stale: a.stale,
        created_at: a.created_at.clone(),
        updated_at: a.updated_at.clone(),
        abs_path,
        exists,
        size_bytes,
        preview_data_url,
        is_video,
        too_large,
        video: video_rel,
        video_exists,
        video_too_large,
        video_data_url,
        video_url,
        demo: demo_rel,
        demo_exists,
        demo_data_url,
        demo_frames: if a.demo_frames > 0 { a.demo_frames } else { demo_frames_actual },
        demo_fps: a.demo_fps,
        demo_rows: a.demo_rows,
        demo_cols: a.demo_cols,
        visual_issues: a.visual_issues.clone(),
        visual_blocking: a.visual_blocking,
        cutout: if a.cutout.trim().is_empty() { a.file.clone() } else { a.cutout.clone() },
        motion_ref: a.motion_ref.clone(),
        identity_ref: a.identity_ref.clone(),
        identity_score: a.identity_score,
        identity_head_score: a.identity_head_score,
        identity_judge: a.identity_judge.clone(),
        action_judge: a.action_judge.clone(),
    }
}

fn svg_data_url(_project_dir: &Path, preview_path: &Path) -> String {
    fs::read_to_string(preview_path)
        .map(|s| format!("data:image/svg+xml;base64,{}", STANDARD.encode(s.as_bytes())))
        .unwrap_or_else(|_| String::new())
}

fn preview_style(file: &LibraryFile) -> AssetStyle {
    file.style.clone().unwrap_or_else(|| AssetStyle {
        preset_id: String::new(),
        preset_name: "默认中性风格".to_string(),
        prompt: String::new(),
        tokens: default_tokens(),
        updated_at: now_iso(),
    })
}

fn build_state(
    project_dir: &Path,
    meta: &crate::generator::ProjectMeta,
    file: &LibraryFile,
) -> AssetLibraryState {
    let flow = compute_flow(project_dir, file);
    let (_, ui_issues) = scan_ui_design_issues(project_dir);
    let action_issues = action_asset_issues(project_dir, file);
    let visual_issues: Vec<String> = file
        .assets
        .iter()
        .flat_map(|a| {
            a.visual_issues
                .iter()
                .map(move |it| format!("{}：{}", clip_chars(&a.name, 24), it))
        })
        .collect();
    let assets: Vec<LibraryAssetView> = file.assets.iter().map(|a| view_asset(project_dir, a)).collect();
    let confirmed = assets.iter().filter(|a| a.confirmed && !a.stale).count();
    let stale = assets.iter().filter(|a| a.stale).count();
    let unconfirmed = assets.iter().filter(|a| !a.confirmed).count();
    AssetLibraryState {
        project: project_dir.to_string_lossy().to_string(),
        style_name: file
            .style
            .as_ref()
            .map(|s| s.preset_name.clone())
            .unwrap_or_default(),
        style: file.style.clone(),
        assets,
        total: file.assets.len(),
        confirmed,
        stale,
        unconfirmed,
        flow,
        asset_prompt: build_asset_prompt(file, meta, project_dir),
        ui_prompt: build_ui_prompt(file, meta, project_dir),
        ui_issues,
        action_issues,
        visual_issues,
        plan: crate::game_asset_plan::read_plan(project_dir),
        updated_at: file.updated_at.clone(),
        path: GAME_ASSET_LIBRARY_REL.to_string(),
        preview_dir: ASSET_PREVIEW_DIR_REL.to_string(),
        local_only: true,
    }
}

/// 读取美术资产库状态（不存在时返回空库 + 默认令牌提示，不落盘）。
/// 老项目（资产还没有 `visualChecked`）首次读取时自动补跑一轮只读画面质检，并回写结果。
pub fn library_state(project_dir: &Path) -> Result<AssetLibraryState, String> {
    library_state_with_doubao(project_dir, None)
}

/// 同 `library_state`，但带上图像生成配置：本地网关可用时，老资产补跑的一致性质检会追加视觉判定。
pub fn library_state_with_doubao(
    project_dir: &Path,
    doubao: Option<&DoubaoConfig>,
) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    let pending = file.assets.iter().any(needs_visual_refresh);
    if pending {
        for i in 0..file.assets.len() {
            if !needs_visual_refresh(&file.assets[i]) {
                continue;
            }
            let mut a = file.assets[i].clone();
            refresh_visual_check(project_dir, &mut a, doubao);
            file.assets[i] = a;
        }
        let _ = write_library_file(project_dir, &mut file);
    }
    Ok(build_state(project_dir, &meta, &file))
}

fn apply_style_to_file(file: &mut LibraryFile, style: AssetStyle) -> bool {
    let changed = file
        .style
        .as_ref()
        .map(|s| s.preset_id != style.preset_id)
        .unwrap_or(true);
    if changed {
        let now = now_iso();
        for a in file.assets.iter_mut() {
            // 只有按风格生成 / 重生成的资产会随风格过期；手动登记 / 导入的外部资产保留文件与确认状态。
            if normalize_source(&a.source) == "generated" && a.preset_id != style.preset_id {
                a.stale = true;
                a.confirmed = false;
                a.updated_at = now.clone();
            }
        }
    }
    file.style = Some(style);
    changed
}

/// 选择 / 切换美术风格预设（复用 design_presets 令牌；已有资产会在风格变化后标记待重生成）。
pub fn set_style(
    project_dir: &Path,
    preset_id: &str,
    config_dir: Option<&Path>,
) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    let style = resolve_style(preset_id, config_dir)?;
    apply_style_to_file(&mut file, style);
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 生成资产清单与预览。`categories` 为空 = 全部分类；只替换所选分类下的生成资产，
/// 手动登记资产保留不动。`preset_id` 非空时同时切换风格。
pub fn generate_assets(
    project_dir: &Path,
    categories: Option<Vec<String>>,
    preset_id: Option<String>,
    config_dir: Option<&Path>,
) -> Result<AssetLibraryState, String> {
    generate_assets_with_doubao(project_dir, categories, preset_id, config_dir, None)
}

pub fn generate_assets_with_doubao(
    project_dir: &Path,
    categories: Option<Vec<String>>,
    preset_id: Option<String>,
    config_dir: Option<&Path>,
    doubao: Option<&DoubaoConfig>,
) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();

    if let Some(pid) = preset_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let style = resolve_style(pid, config_dir)?;
        apply_style_to_file(&mut file, style);
    }
    let Some(style) = file.style.clone() else {
        return Err("还没有选择美术风格预设：请先选择风格（复用设计预设令牌），再生成资产。".to_string());
    };

    let wanted_cats: Vec<&'static str> = match categories {
        Some(list) if !list.is_empty() => {
            let mut out = Vec::new();
            for raw in list {
                let Some(cat) = parse_category(&raw) else {
                    return Err(format!(
                        "不认识的美术资产分类「{}」；可选：角色 / 场景 / 道具 / 界面 / 动画 / 音效。",
                        raw
                    ));
                };
                if !out.contains(&cat) {
                    out.push(cat);
                }
            }
            out
        }
        _ => ASSET_CATEGORIES.iter().map(|(c, _)| *c).collect(),
    };

    let keys = balance_keys(project_dir);
    let drafts: Vec<PlanDraft> = plan_drafts_for(project_dir, &keys)
        .into_iter()
        .filter(|d| wanted_cats.contains(&d.category))
        .collect();
    if drafts.is_empty() {
        return Err("所选分类没有可生成的资产；请至少选择一个分类（角色 / 场景 / 道具 / 界面 / 动画 / 音效）。".to_string());
    }

    // 保留未选中分类的资产和所有手动登记资产。
    let now = now_iso();
    let old_created: std::collections::HashMap<String, String> = file
        .assets
        .iter()
        .map(|a| (a.id.clone(), a.created_at.clone()))
        .collect();
    let old_videos: std::collections::HashMap<String, String> = file
        .assets
        .iter()
        .map(|a| (a.id.clone(), a.video.clone()))
        .collect();
    let old_motion_refs: std::collections::HashMap<String, String> = file
        .assets
        .iter()
        .map(|a| (a.id.clone(), a.motion_ref.clone()))
        .collect();
    let mut kept: Vec<LibraryAsset> = file
        .assets
        .iter()
        .filter(|a| {
            let generated = normalize_source(&a.source) == "generated";
            !(generated && wanted_cats.contains(&normalize_category(&a.category).as_str()))
        })
        .cloned()
        .collect();

    let mut generated: Vec<LibraryAsset> = Vec::new();
    for d in drafts {
        if let Some(style_check) = Some(&style) {
            let motion_ref = old_motion_refs.get(&d.id).cloned().unwrap_or_default();
            let motion_arg = if motion_ref.trim().is_empty() { None } else { Some(motion_ref.as_str()) };
            let outcome = write_asset_artifact(
                project_dir,
                doubao,
                &d.id,
                &d.name,
                d.category,
                &d.usage,
                style_check,
                &d.anim_type,
                &d.actions,
                motion_arg,
            )?;
            let preview = outcome.rel.clone();
            let now2 = now.clone();
            let video_rel = if d.anim_type == "video" {
                d.video.to_string()
            } else {
                old_videos.get(&d.id).cloned().unwrap_or_default()
            };
            // 动画 / 动作资产（非视频形态）：按动作帧计划（PosePlan）的网格 / fps 切帧生成演示动图（APNG）
            let demo = if d.category == "animation" && normalize_anim_type(&d.anim_type) != "video" {
                let plan = crate::game_pose::plan_for_actions(&d.actions, &d.name, &d.usage, &d.anim_type);
                let opts = DemoOptions {
                    rows: Some(plan.rows),
                    cols: Some(plan.cols),
                    fps: Some(plan.fps),
                };
                build_demo_for_asset(project_dir, &d.id, &preview, &opts)
            } else {
                None
            };
            let mut fresh = LibraryAsset {
                id: d.id.clone(),
                category: d.category.to_string(),
                name: d.name,
                source: "generated".to_string(),
                usage: d.usage,
                linked_to: d.linked,
                file: preview.clone(),
                preview,
                preset_id: style.preset_id.clone(),
                note: if doubao.is_some() {
                    note_with_attempts("由豆包图像模型生成；可单独重新生成或换风格", &outcome)
                } else {
                    d.note
                },
                video: video_rel,
                anim_type: normalize_anim_type(&d.anim_type),
                actions: d.actions.clone(),
                cutout: outcome.cutout.clone(),
                motion_ref: motion_ref.clone(),
                identity_ref: outcome.identity_ref.clone(),
                identity_score: outcome.identity_score,
                identity_head_score: outcome.identity_head_score,
                identity_judge: outcome.identity_judge.clone(),
                action_judge: outcome.action_judge.clone(),
                visual_issues: outcome.issues.clone(),
                visual_blocking: !outcome.passed,
                visual_checked: true,
                visual_version: VISUAL_RULE_VERSION,
                demo: demo.as_ref().map(|x| x.rel_path.clone()).unwrap_or_default(),
                demo_frames: demo.as_ref().map(|x| x.frames as u32).unwrap_or(0),
                demo_fps: demo.as_ref().map(|x| x.fps).unwrap_or(0),
                demo_rows: demo.as_ref().map(|x| x.rows).unwrap_or(0),
                demo_cols: demo.as_ref().map(|x| x.cols).unwrap_or(0),
                confirmed: false,
                stale: false,
                created_at: old_created.get(&d.id).cloned().unwrap_or_else(|| now2.clone()),
                updated_at: now2,
                ..Default::default()
            };
            generated.push(fresh);
        }
    }
    let total_after = kept.len() + generated.len();
    if total_after > MAX_ASSETS {
        return Err(format!(
            "资产数量超过上限（{} 个，最多 {} 个）；请先移除一些手动登记资产后重试。",
            total_after, MAX_ASSETS
        ));
    }
    generated.extend(kept);
    file.assets = generated;
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 单独重新生成某个资产（只更新它的预览与风格版本，不影响其它资产与已有 UI 产物）。
pub fn regenerate_asset(project_dir: &Path, id: &str) -> Result<AssetLibraryState, String> {
    regenerate_asset_with_doubao(project_dir, id, None)
}

pub fn regenerate_asset_with_doubao(
    project_dir: &Path,
    id: &str,
    doubao: Option<&DoubaoConfig>,
) -> Result<AssetLibraryState, String> {
    regenerate_asset_with_motion(project_dir, id, doubao, None)
}

/// 重新生成单个资产；`motion_id`：
/// - `None` = 沿用资产已有的骨架运动参考（asset.motionRef）；
/// - `Some("")` = 清空骨架运动参考（AI 自生成 / 跟随项目图鉴）；
/// - `Some(id)` = 指定工具箱「骨架运动图鉴」里的骨架动作，按该动作强制参考重画。
pub fn regenerate_asset_with_motion(
    project_dir: &Path,
    id: &str,
    doubao: Option<&DoubaoConfig>,
    motion_id: Option<&str>,
) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    let Some(style) = file.style.clone() else {
        return Err("还没有选择美术风格预设：请先选择风格后再重新生成资产。".to_string());
    };
    let target_id = id.trim();
    let Some(pos) = file.assets.iter().position(|a| a.id == target_id) else {
        return Err(format!(
            "找不到要重新生成的资产「{}」；请刷新资产库后重试。",
            target_id
        ));
    };
    let (asset_name, category, usage, anim_type, actions, stored_motion) = {
        let a = &file.assets[pos];
        (
            a.name.clone(),
            a.category.clone(),
            a.usage.clone(),
            normalize_anim_type(&a.anim_type),
            a.actions.clone(),
            a.motion_ref.clone(),
        )
    };
    let next_motion = match motion_id {
        Some(m) => m.trim().to_string(),
        None => stored_motion,
    };
    if !next_motion.is_empty() && !crate::motion_atlas::exists(&next_motion) {
        return Err(format!(
            "不认识的骨架运动「{}」：请从工具箱「骨架运动图鉴」里选择一个动作后再重新生成。",
            next_motion
        ));
    }
    let motion_arg = if next_motion.is_empty() { None } else { Some(next_motion.as_str()) };
    let outcome = write_asset_artifact(
        project_dir,
        doubao,
        target_id,
        &asset_name,
        &category,
        &usage,
        &style,
        &anim_type,
        &actions,
        motion_arg,
    )?;
    let preview = outcome.rel.clone();
    // 动画资产重新生成后，按当前登记的 grid / fps 重新切帧生成演示动图
    let demo_opts = {
        let a = &file.assets[pos];
        if doubao.is_some() {
            let plan = crate::game_pose::plan_for_actions(&actions, &asset_name, &usage, &anim_type);
            DemoOptions {
                rows: Some(plan.rows),
                cols: Some(plan.cols),
                fps: Some(plan.fps),
            }
        } else {
            DemoOptions {
                rows: (a.demo_rows > 0).then_some(a.demo_rows),
                cols: (a.demo_cols > 0).then_some(a.demo_cols),
                fps: (a.demo_fps > 0).then_some(a.demo_fps),
            }
        }
    };
    let demo_source = {
        let a = &file.assets[pos];
        if normalize_source(&a.source) == "generated" || a.file.trim().is_empty() {
            preview.clone()
        } else {
            a.file.clone()
        }
    };
    let demo = if normalize_category(&category) == "animation" && anim_type != "video" {
        build_demo_for_asset(project_dir, target_id, &demo_source, &demo_opts)
    } else {
        None
    };
    {
        let a = &mut file.assets[pos];
        let is_generated = normalize_source(&a.source) == "generated";
        a.preview = preview.clone();
        if is_generated {
            a.file = preview;
        }
        if let Some(d) = &demo {
            a.demo = d.rel_path.clone();
            a.demo_frames = d.frames as u32;
            a.demo_fps = d.fps;
            a.demo_rows = d.rows;
            a.demo_cols = d.cols;
        }
        a.preset_id = style.preset_id.clone();
        a.stale = false;
        a.confirmed = false;
        a.cutout = outcome.cutout.clone();
        a.motion_ref = next_motion.clone();
        a.identity_ref = outcome.identity_ref.clone();
        a.identity_score = outcome.identity_score;
        a.identity_head_score = outcome.identity_head_score;
        a.identity_judge = outcome.identity_judge.clone();
        a.action_judge = outcome.action_judge.clone();
        a.visual_issues = outcome.issues.clone();
        a.visual_blocking = !outcome.passed;
        a.visual_checked = true;
        a.visual_version = VISUAL_RULE_VERSION;
        a.updated_at = now_iso();
        if doubao.is_some() {
            a.note = note_with_attempts("由豆包图像模型生成；可单独重新生成或换风格", &outcome);
        }
    }
    // 主角 / 敌人立绘是全部动作资产的身份参考：重新生成立绘后，同角色的动作资产标记待重生成，
    // 避免「新立绘 + 旧动作」继续出现不是同一个人的情况。
    if normalize_category(&category) == "character" {
        let master_side = identity_side_of_master(&id, &asset_name, &usage);
        if let Some(side) = master_side {
            let now = now_iso();
            for a in file.assets.iter_mut() {
                if a.id == id
                    || normalize_category(&a.category) != "animation"
                    || normalize_anim_type(&a.anim_type) == "video"
                    || normalize_anim_type(&a.anim_type) == "effect"
                {
                    continue;
                }
                if identity_side(&a.id, &a.name, &a.usage) == Some(side) {
                    a.stale = true;
                    a.confirmed = false;
                    a.updated_at = now.clone();
                    a.note = format!("身份参考立绘「{}」已更新：动作需重新生成以保持同一角色", asset_name);
                }
            }
        }
    }
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 给某个资产（或待登记动画）导入本机动画全过程视频：复制到 `.forge/game-asset-previews/<id>-demo.<ext>`，
/// 同名存在时自动另存 `-2` / `-3`，绝不覆盖、绝不删除源文件。返回项目内相对路径。
pub fn import_asset_video(
    project_dir: &Path,
    asset_id: Option<&str>,
    source_path: &str,
) -> Result<String, String> {
    let _ = require_minigame(project_dir)?;
    let src = PathBuf::from(source_path.trim());
    if source_path.trim().is_empty() || !src.is_file() {
        return Err(format!(
            "找不到要导入的视频文件：{}；请重新选择本机的 mp4 / webm / mov 文件。",
            source_path.trim()
        ));
    }
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !is_video_ext(&ext) {
        return Err(format!(
            "只能导入 mp4 / webm / mov / m4v 视频，选中的文件是「{}」。",
            src.file_name().and_then(|n| n.to_str()).unwrap_or("未知文件")
        ));
    }
    let size = fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        return Err("选中的视频文件是空文件，请换一个能正常播放的视频。".to_string());
    }
    if size > MAX_PREVIEW_VIDEO_BYTES {
        return Err(format!(
            "视频文件太大（{:.1} MB），单个视频最多 {} MB；请先压缩或截取起手 → 释放结束的关键片段。",
            size as f64 / 1024.0 / 1024.0,
            MAX_PREVIEW_VIDEO_BYTES / 1024 / 1024
        ));
    }
    let dir = project_dir.join(ASSET_PREVIEW_DIR_REL);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建资产预览目录失败：{}；请检查项目目录权限后重试。", e))?;
    let base_id = asset_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(safe_id_part)
        .unwrap_or_else(|| "asset-video".to_string());
    let mut name = format!("{}-demo.{}", base_id, ext);
    let mut n = 2usize;
    while dir.join(&name).exists() {
        name = format!("{}-demo-{}.{}", base_id, n, ext);
        n += 1;
        if n > 9999 {
            return Err("同名视频太多，请先整理 .forge/game-asset-previews/ 后再导入。".to_string());
        }
    }
    let dest = dir.join(&name);
    fs::copy(&src, &dest).map_err(|e| format!("复制视频到项目失败：{}；请确认目标目录可写。", e))?;
    Ok(format!("{}/{}", ASSET_PREVIEW_DIR_REL, name))
}

/// 给已有资产绑定 / 替换全过程视频（只改登记表的 `video` 字段与更新时间，不动图片、不重置确认状态、不删文件）。
/// `video_rel` 为空表示解绑。返回最新状态。
pub fn set_asset_video(
    project_dir: &Path,
    id: &str,
    video_rel: &str,
) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    let target = id.trim();
    let Some(a) = file.assets.iter_mut().find(|a| a.id == target) else {
        return Err(format!(
            "找不到要绑定视频的资产「{}」；请刷新资产库后重试。",
            target
        ));
    };
    let rel = video_rel.trim();
    if !rel.is_empty() {
        let Some(clean) = sanitize_rel(rel) else {
            return Err(format!("视频路径不合法「{}」：请使用项目内相对路径。", rel));
        };
        let abs = project_dir.join(&clean);
        if !abs.is_file() {
            return Err(format!("绑定的视频文件不存在：{}。", clean));
        }
        let ext = abs
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !is_video_ext(&ext) {
            return Err("绑定的视频需要是 mp4 / webm / mov / m4v。".to_string());
        }
        a.video = clean;
        if a.anim_type.trim().is_empty() {
            a.anim_type = "video".to_string();
        }
    } else {
        a.video = String::new();
    }
    a.updated_at = now_iso();
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 为已有动画资产重新切帧生成演示动图（手动指定 grid / fps 时覆盖自动识别）。
/// 只写 `.forge/game-asset-previews/<id>-demo.png`，不动源精灵图与其它字段。
pub fn rebuild_asset_demo(
    project_dir: &Path,
    id: &str,
    opts: &DemoOptions,
) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    let target = id.trim();
    let Some(pos) = file.assets.iter().position(|a| a.id == target) else {
        return Err(format!(
            "找不到要生成演示动图的资产「{}」；请刷新资产库后重试。",
            target
        ));
    };
    let source_rel = {
        let a = &file.assets[pos];
        if normalize_category(&a.category) != "animation" {
            return Err("只有「动画」类资产才能从精灵图切帧生成演示动图；请先在资产详情把分类改为动画。".to_string());
        }
        if normalize_anim_type(&a.anim_type) == "video" {
            return Err("这是视频形态资产：直接播放 / 导入视频即可；演示动图只从精灵图 / 骨骼图切帧生成。".to_string());
        }
        let file_rel = a.file.trim();
        let preview_rel = a.preview.trim();
        if !file_rel.is_empty()
            && matches!(
                Path::new(file_rel)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "png" | "jpg" | "jpeg" | "webp"
            )
            && project_dir.join(file_rel).is_file()
        {
            file_rel.to_string()
        } else if !preview_rel.is_empty() && project_dir.join(preview_rel).is_file() {
            preview_rel.to_string()
        } else {
            return Err(format!(
                "「{}」还没有可切帧的精灵图（PNG 图片）：请先在精灵图 / 手动登记里指定项目内的精灵图文件，再生成演示动图。",
                clip_chars(&a.name, 30)
            ));
        }
    };
    let res = crate::game_anim_demo::build_animation_demo(project_dir, target, &source_rel, opts)?;
    {
        let a = &mut file.assets[pos];
        a.demo = res.rel_path.clone();
        a.demo_frames = res.frames as u32;
        a.demo_fps = res.fps;
        a.demo_rows = res.rows;
        a.demo_cols = res.cols;
        a.updated_at = now_iso();
    }
    {
        let mut fresh = file.assets[pos].clone();
        refresh_visual_check(project_dir, &mut fresh, None);
        file.assets[pos] = fresh;
    }
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 新建一个视频形态的动画资产（只登记视频，缩略图用 SVG 占位）。
pub fn create_video_asset(
    project_dir: &Path,
    name: &str,
    actions: &str,
    video_rel: &str,
) -> Result<AssetLibraryState, String> {
    let clean_name = if name.trim().is_empty() { "动画全过程演示视频" } else { name.trim() };
    let input = AssetInput {
        category: "animation".into(),
        name: clean_name.to_string(),
        usage: "技能 / 劈砍从起手到释放结束的全过程演示视频".into(),
        anim_type: "video".into(),
        actions: actions.to_string(),
        video: video_rel.to_string(),
        ..Default::default()
    };
    save_asset(project_dir, input)
}

/// 登记或更新一个手动资产（可关联数值卡 / 角色配置，缩略图自动生成或读取项目内图片）。
pub fn save_asset(project_dir: &Path, input: AssetInput) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();

    let Some(category) = parse_category(&input.category) else {
        return Err(format!(
            "不支持的美术资产分类「{}」；可选：角色 / 场景 / 道具 / 界面 / 动画 / 音效。",
            input.category.trim()
        ));
    };
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err("资产名称不能为空：请填一个能看出用途的名称（如「主角 - 跳跃帧」）。".to_string());
    }
    if char_len(&name) > MAX_NAME_CHARS {
        return Err(format!(
            "资产名称太长（{} 字，最多 {} 字）；请精简后再保存。",
            char_len(&name),
            MAX_NAME_CHARS
        ));
    }
    if has_placeholder(&name) {
        return Err("资产名称含占位 / 待补充字样，请改成真实资产名称后再保存。".to_string());
    }
    let usage = clip_chars(input.usage.trim(), MAX_USAGE_CHARS);
    let linked = clip_chars(input.linked_to.trim(), MAX_LINKED_CHARS);
    let note = clip_chars(input.note.trim(), MAX_NOTE_CHARS);
    let anim_type = normalize_anim_type(&input.anim_type);
    if category == "animation" && !input.anim_type.trim().is_empty() && anim_type.is_empty() {
        return Err(format!(
            "不认识的动画形态「{}」：可选 精灵图（spritesheet）/ 骨骼（skeleton）/ 特效序列（effect）/ 视频（video）。",
            input.anim_type.trim()
        ));
    }
    let actions = clip_chars(input.actions.trim(), MAX_LINKED_CHARS);
    let style = preview_style(&file);
    let preset_id = file
        .style
        .as_ref()
        .map(|s| s.preset_id.clone())
        .unwrap_or_default();

    let provided_file = input.file.trim();
    let existing_pos = if input.id.trim().is_empty() {
        None
    } else {
        let pos = file.assets.iter().position(|a| a.id == input.id.trim());
        if pos.is_none() {
            return Err(format!(
                "找不到要更新的资产「{}」；请刷新资产库后重试。",
                input.id.trim()
            ));
        }
        pos
    };

    // 全过程视频：可选字段；填了就必须是项目内存在的 mp4 / webm / mov / m4v
    let provided_video = input.video.trim();
    let video_file = if provided_video.is_empty() {
        existing_pos
            .map(|pos| file.assets[pos].video.clone())
            .unwrap_or_default()
    } else {
        let Some(rel) = sanitize_rel(provided_video) else {
            return Err(format!(
                "视频文件路径不合法「{}」：请填当前项目目录内的相对路径（不能是绝对路径或包含 ..）。",
                provided_video
            ));
        };
        let abs = project_dir.join(&rel);
        if !abs.is_file() {
            return Err(format!(
                "登记的视频文件不存在：{}；请先点「导入视频」把本机的全过程视频复制到项目，或留空。",
                rel
            ));
        }
        let ext = abs
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !is_video_ext(&ext) {
            return Err(format!(
                "视频文件需要是 mp4 / webm / mov / m4v，收到的是「{}」。",
                rel
            ));
        }
        rel
    };
    if has_placeholder(&usage) && !input.usage.trim().is_empty() {
        return Err("资产用途含占位 / 待补充字样，请写清真实用途后再保存。".to_string());
    }

    let id = match existing_pos {
        Some(pos) => file.assets[pos].id.clone(),
        None => {
            let base = format!("asset-{}", safe_id_part(&name));
            let mut candidate = base.clone();
            let mut i = 2usize;
            while file.assets.iter().any(|a| a.id == candidate) {
                candidate = format!("{}-{}", base, i);
                i += 1;
            }
            candidate
        }
    };

    let primary_file = if !provided_file.is_empty() {
        let Some(rel) = sanitize_rel(provided_file) else {
            return Err(format!(
                "资产文件路径不合法「{}」：请填当前项目目录内的相对路径（不能是绝对路径或包含 ..）。",
                provided_file
            ));
        };
        let abs = project_dir.join(&rel);
        if !abs.is_file() {
            return Err(format!(
                "登记的资产文件不存在：{}；请确认文件在当前项目目录内，或留空由 Forge 生成缩略图。",
                rel
            ));
        }
        rel
    } else if let Some(pos) = existing_pos {
        file.assets[pos].file.clone()
    } else {
        String::new()
    };

    let preview = write_asset_preview(project_dir, &id, &name, category, &style)?;
    // 动画 / 动作资产：从精灵图切帧生成演示动图（手动网格 / fps 可覆盖自动识别）；失败不阻断保存
    let demo_source = if !primary_file.is_empty() {
        primary_file.as_str()
    } else {
        preview.as_str()
    };
    let demo = if category == "animation" && normalize_anim_type(&anim_type) != "video" {
        build_demo_for_asset(
            project_dir,
            &id,
            demo_source,
            &DemoOptions {
                rows: input.demo_rows,
                cols: input.demo_cols,
                fps: input.demo_fps,
            },
        )
    } else {
        None
    };
    let now = now_iso();

    let source = if normalize_source(&input.source) != "manual" {
        normalize_source(&input.source).to_string()
    } else if let Some(pos) = existing_pos {
        normalize_source(&file.assets[pos].source).to_string()
    } else {
        "manual".to_string()
    };

    let mut asset = LibraryAsset {
        id: id.clone(),
        category: category.to_string(),
        name,
        source,
        usage,
        linked_to: linked,
        file: if primary_file.is_empty() {
            preview.clone()
        } else {
            primary_file
        },
        preview,
        preset_id,
        note,
        video: video_file,
        anim_type,
        actions,
        demo: demo
            .as_ref()
            .map(|d| d.rel_path.clone())
            .or_else(|| existing_pos.and_then(|p| Some(file.assets[p].demo.clone())))
            .unwrap_or_default(),
        demo_frames: demo
            .as_ref()
            .map(|d| d.frames as u32)
            .or_else(|| existing_pos.map(|p| file.assets[p].demo_frames))
            .unwrap_or(0),
        demo_fps: demo
            .as_ref()
            .map(|d| d.fps)
            .or_else(|| existing_pos.map(|p| file.assets[p].demo_fps))
            .unwrap_or(0),
        demo_rows: demo
            .as_ref()
            .map(|d| d.rows)
            .or_else(|| existing_pos.map(|p| file.assets[p].demo_rows))
            .unwrap_or(0),
        demo_cols: demo
            .as_ref()
            .map(|d| d.cols)
            .or_else(|| existing_pos.map(|p| file.assets[p].demo_cols))
            .unwrap_or(0),
        confirmed: existing_pos
            .map(|pos| file.assets[pos].confirmed && !file.assets[pos].stale)
            .unwrap_or(false),
        stale: false,
        created_at: existing_pos
            .map(|pos| file.assets[pos].created_at.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
        ..Default::default()
    };
    // 手动登记 / 导入的角色 / 道具 / 动作素材：不覆盖用户原图，另存 `<id>-cut.png` 作为透明版本；
    // 生成资产且文件在资产预览目录内则原地透明化（保留 `-raw` 备份）。
    if category_needs_cutout(&asset.category, &asset.anim_type) {
        let in_place = normalize_source(&asset.source) == "generated"
            && asset.file.to_ascii_lowercase().ends_with(".png")
            && asset.file.replace('\\', "/").starts_with(&format!("{}/", ASSET_PREVIEW_DIR_REL));
        if let Ok(out) = crate::game_cutout::cutout_asset_file(project_dir, &id, &asset.file, in_place) {
            if !out.skipped {
                asset.cutout = out.output_rel;
            }
        }
    }
    refresh_visual_check(project_dir, &mut asset, None);

    match existing_pos {
        Some(pos) => file.assets[pos] = asset,
        None => {
            if file.assets.len() >= MAX_ASSETS {
                return Err(format!(
                    "资产数量已达上限（最多 {} 个）；请先移除一些资产后重试。",
                    MAX_ASSETS
                ));
            }
            file.assets.push(asset);
        }
    }
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 从登记表移除一个资产（只改 `.forge/game-asset-library.json`，**不删除任何文件**）。
pub fn remove_asset(project_dir: &Path, id: &str) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    let before = file.assets.len();
    file.assets.retain(|a| a.id != id.trim());
    if file.assets.len() == before {
        return Err(format!(
            "找不到要移除的资产「{}」；请刷新资产库后重试。",
            id.trim()
        ));
    }
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 确认 / 取消确认资产（`ids` 为空 = 全部）；待重生成资产不允许确认。
pub fn confirm_assets(
    project_dir: &Path,
    ids: Option<Vec<String>>,
    confirmed: bool,
) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    if file.assets.is_empty() {
        return Err("资产库还没有资产：请先生成或登记资产，再确认。".to_string());
    }
    if confirmed && file.style.is_none() {
        return Err("还没有选择美术风格预设：请先选择风格并生成资产，再确认。".to_string());
    }
    let targets: Vec<String> = match ids {
        Some(list) if !list.is_empty() => list,
        _ => file.assets.iter().map(|a| a.id.clone()).collect(),
    };
    let mut matched = 0usize;
    let mut stale_targets = 0usize;
    let now = now_iso();
    for a in file.assets.iter_mut() {
        if targets.iter().any(|t| t == &a.id) {
            if confirmed && a.stale {
                stale_targets += 1;
                continue;
            }
            matched += 1;
            a.confirmed = confirmed;
            a.updated_at = now.clone();
        }
    }
    if matched == 0 && stale_targets == 0 {
        return Err("没有找到要确认的资产；请刷新资产库后重试。".to_string());
    }
    if confirmed && stale_targets > 0 {
        return Err(format!(
            "有 {} 个资产还没按当前风格重新生成，不能确认；请先点「重新生成」后再确认。",
            stale_targets
        ));
    }
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 自动确认合格资产：非待重生成、且画面质检没有阻断项的资产一次确认；
/// 有阻断项（分辨率过低 / 过糊 / 没有可用动作帧）的资产保留待确认，由用户重生成或手动确认。
pub fn confirm_ready_assets(project_dir: &Path) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    if file.assets.is_empty() {
        return Err("资产库还没有资产：请先生成或登记资产，再自动确认。".to_string());
    }
    if file.style.is_none() {
        return Err("还没有选择美术风格预设：请先选择风格并生成资产，再自动确认。".to_string());
    }
    // 先给还没质检过的资产补跑检查，保证「合格」判断是新的
    for i in 0..file.assets.len() {
        if needs_visual_refresh(&file.assets[i]) {
            let mut a = file.assets[i].clone();
            refresh_visual_check(project_dir, &mut a, None);
            file.assets[i] = a;
        }
    }
    if file.assets.iter().all(|a| a.stale) {
        return Err("所有资产都还没按当前风格重新生成，不能确认；请先重新生成后再自动确认。".to_string());
    }
    let now = now_iso();
    let mut confirmed_now = 0usize;
    let mut skipped_blocking = 0usize;
    let mut skipped_stale = 0usize;
    for a in file.assets.iter_mut() {
        if a.stale {
            skipped_stale += 1;
            continue;
        }
        if a.visual_blocking {
            skipped_blocking += 1;
            continue;
        }
        if !a.confirmed {
            a.confirmed = true;
            a.updated_at = now.clone();
            confirmed_now += 1;
        }
    }
    if confirmed_now == 0 && skipped_blocking == 0 && skipped_stale == 0 {
        return Ok(build_state(project_dir, &meta, &file));
    }
    if confirmed_now == 0 && skipped_blocking > 0 {
        return Err(format!(
            "有 {} 个资产画面质检未通过（分辨率过低 / 过糊 / 没有可用动作帧），没有可自动确认的合格资产；请先重新生成这些资产，或到资产详情逐个确认。",
            skipped_blocking
        ));
    }
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 一键给现有资产补做透明底抠图：角色 / 怪物 / 道具 / 动作 / 特效位图逐个处理；
/// 生成资产原地透明化（原图备份 `<id>-raw.png`），手动 / 导入素材另存 `<id>-cut.png` 不覆盖用户文件。
pub fn cutout_all_assets(project_dir: &Path) -> Result<AssetLibraryState, String> {
    let meta = require_minigame(project_dir)?;
    let mut file = read_library_file(project_dir)?.unwrap_or_default();
    if file.assets.is_empty() {
        return Err("资产库还没有资产：请先生成或登记资产，再做透明底抠图。".to_string());
    }
    for i in 0..file.assets.len() {
        let (id, category, anim_type, file_rel, source, is_video_file) = {
            let a = &file.assets[i];
            let ext = Path::new(a.file.trim())
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            (a.id.clone(), a.category.clone(), a.anim_type.clone(), a.file.clone(), a.source.clone(), is_video_ext(&ext))
        };
        if is_video_file || !category_needs_cutout(&category, &anim_type) {
            continue;
        }
        let rel_lower = file_rel.replace('\\', "/").to_ascii_lowercase();
        let ext = Path::new(&file_rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        let in_place = normalize_source(&source) == "generated"
            && rel_lower.ends_with(".png")
            && rel_lower.starts_with(&format!("{}/", ASSET_PREVIEW_DIR_REL).to_ascii_lowercase());
        if let Ok(out) = crate::game_cutout::cutout_asset_file(project_dir, &id, &file_rel, in_place) {
            if !out.skipped {
                file.assets[i].cutout = out.output_rel;
            } else if in_place {
                // 已是透明图：若保留了 -raw 原图，用最新抠图规则（含清理被包围的白色背景空洞）重抠一遍
                let raw_path = project_dir.join(format!(
                    "{}/{}-raw.png",
                    ASSET_PREVIEW_DIR_REL,
                    safe_id_part(&id)
                ));
                if raw_path.is_file() {
                    if let Ok(img) = crate::game_anim_demo::decode_any(&raw_path) {
                        if let Some((bytes, _removed)) = crate::game_cutout::cutout_to_transparent(&img) {
                            if fs::write(project_dir.join(&file_rel), &bytes).is_ok() {
                                file.assets[i].cutout = file_rel.clone();
                            }
                        }
                    }
                }
            }
        }
    }
    for a in file.assets.iter_mut() {
        refresh_visual_check(project_dir, a, None);
    }
    write_library_file(project_dir, &mut file)?;
    Ok(build_state(project_dir, &meta, &file))
}

/// 同步资产库 progress（UI 生成完成后调用，把 uiDone 写回 `.forge/game-asset-library.json`）。
pub fn sync_progress(project_dir: &Path) {
    let Ok(_meta) = require_minigame(project_dir) else {
        return;
    };
    let Ok(Some(mut file)) = read_library_file(project_dir) else {
        return;
    };
    let _ = write_library_file(project_dir, &mut file);
}

// ---------------- 单元测试 ----------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_root() -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "forge-asset-lib-test-{}-{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn make_game_dir(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = serde_json::json!({
            "name": name,
            "kind": "minigame",
            "frontend": "phaser",
            "orientation": "landscape",
            "description": "小游戏美术资产库测试",
        });
        fs::write(
            dir.join(".forge/project.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
        dir
    }

    fn make_pc_dir(root: &Path) -> PathBuf {
        let dir = root.join("pc-app");
        fs::create_dir_all(dir.join(".forge")).unwrap();
        fs::write(
            dir.join(".forge/project.json"),
            r#"{"name":"pc-app","kind":"pc","frontend":"react","description":"普通网页"}"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn doubao_config_and_prompt_are_local_safe() {
        let mut cfg = crate::config::Config::default();
        assert!(!doubao_status(&cfg)["configured"].as_bool().unwrap());
        assert!(doubao_config_from(&cfg).is_none());
        cfg.doubao_api_key = Some("ark-test-key".into());
        cfg.doubao_model = Some("doubao-seedream-4-0-250828".into());
        let dc = doubao_config_from(&cfg).unwrap();
        assert_eq!(dc.api_key, "ark-test-key");
        assert_eq!(dc.model, "doubao-seedream-4-0-250828");
        let st = doubao_status(&cfg);
        assert_eq!(st["configured"], true);
        assert!(!st.to_string().contains("ark-test-key"), "状态不能泄漏 API Key");
        let style = AssetStyle {
            preset_name: "暗黑地下城风格".into(),
            prompt: "暗黑地下城风格".into(),
            tokens: default_tokens(),
            ..Default::default()
        };
        let prompt = doubao_prompt(&style, "主角（玩家角色）", "character", "玩家操控角色");
        assert!(prompt.contains("暗黑地下城风格") && prompt.contains("主角") && prompt.contains("不要出现任何文字"));
        cfg.image_provider = Some("local".into());
        cfg.local_image_api_key = Some("local-test-key".into());
        cfg.local_image_base_url = Some("http://127.0.0.1:7863/v1".into());
        let lc = doubao_config_from(&cfg).unwrap();
        assert_eq!(lc.base_url, "http://127.0.0.1:7863/v1");
        assert_eq!(lc.model, DEFAULT_LOCAL_IMAGE_MODEL);
        let st2 = doubao_status(&cfg);
        assert_eq!(st2["provider"], "local");
        assert_eq!(st2["configured"], true);
        assert!(!st2.to_string().contains("local-test-key"));
        // 旧配置把本地通道误填成火山方舟地址 / 豆包模型时，自愈回本地默认，绝不把本地 Key 发到外部。
        cfg.local_image_base_url = Some("https://ark.cn-beijing.volces.com/api/v3".into());
        cfg.local_image_model = Some("doubao-seedream-4-0-250828".into());
        let lc2 = doubao_config_from(&cfg).unwrap();
        assert_eq!(lc2.base_url, DEFAULT_LOCAL_IMAGE_BASE_URL);
        assert_eq!(lc2.model, DEFAULT_LOCAL_IMAGE_MODEL);
        assert_eq!(doubao_status(&cfg)["baseUrl"], DEFAULT_LOCAL_IMAGE_BASE_URL);
    }

    #[test]
    fn style_then_generate_confirm_unlocks_ui_and_shares_tokens() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "asset-game");
        let st0 = library_state(&dir).unwrap();
        assert_eq!(st0.total, 0);
        assert!(!st0.flow.ui_available);
        assert!(st0.flow.gate_message.contains("选择美术风格预设"), "{}", st0.flow.gate_message);

        let styled = set_style(&dir, "editorial", None).unwrap();
        assert_eq!(styled.style.as_ref().unwrap().preset_id, "editorial");
        assert_eq!(styled.style.as_ref().unwrap().tokens.primary, "#1f5eff");
        assert!(styled.flow.style_done);

        let generated = generate_assets(&dir, None, None, None).unwrap();
        assert!(generated.total >= 10, "应生成多分类资产: {}", generated.total);
        assert!(generated.total <= MAX_ASSETS);
        for cat in ["character", "scene", "prop", "ui", "audio"] {
            assert!(generated.assets.iter().any(|a| a.category == cat), "缺少分类 {}", cat);
        }
        assert!(generated.assets.iter().all(|a| !a.confirmed && !a.stale));
        assert!(generated.assets.iter().all(|a| a.exists && !a.preview_data_url.is_empty()));
        assert!(generated.assets.iter().all(|a| a.preview_data_url.starts_with("data:image/svg+xml;base64,")));
        assert!(generated.flow.assets_done && !generated.flow.confirmed_done && !generated.flow.ui_available);
        assert!(generated.flow.gate_message.contains("待确认"), "{}", generated.flow.gate_message);
        // 资产提示词与 UI 提示词共享同一风格令牌
        for prompt in [&generated.asset_prompt, &generated.ui_prompt] {
            assert!(prompt.contains("编辑部极简"), "{}", prompt);
            assert!(prompt.contains("#1f5eff"), "{}", prompt);
            assert!(prompt.contains("Inter"), "{}", prompt);
        }
        assert!(generated.asset_prompt.contains("主角（玩家角色）"));
        assert!(generated.asset_prompt.contains("数值卡："));
        // 文件与 progress 落盘
        let raw: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(dir.join(GAME_ASSET_LIBRARY_REL)).unwrap(),
        )
        .unwrap();
        assert_eq!(raw["progress"]["styleDone"], true);
        assert_eq!(raw["progress"]["assetsDone"], true);
        assert_eq!(raw["progress"]["confirmedDone"], false);

        // 未确认时门槛拦截
        let err = ui_generation_block(&dir).unwrap_err();
        assert!(err.contains("还不能生成 UI 设计稿") && err.contains("待确认"), "{}", err);

        let confirmed = confirm_assets(&dir, None, true).unwrap();
        assert_eq!(confirmed.confirmed, confirmed.total);
        assert!(confirmed.flow.confirmed_done && confirmed.flow.ui_available);
        assert!(confirmed.flow.gate_message.contains("可以生成 UI 设计稿"));
        assert!(confirmed.ui_prompt.contains("已确认资产"));
        let block = ui_generation_block(&dir).unwrap();
        assert!(block.contains("编辑部极简") && block.contains("#1f5eff"), "{}", block);

        // 非小游戏拒绝
        let pc = make_pc_dir(&root);
        assert!(library_state(&pc).unwrap_err().contains("仅用于小游戏"));
        assert_eq!(ui_generation_block(&pc).unwrap(), "");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn style_change_marks_stale_and_single_regenerate_keeps_others() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "stale-game");
        set_style(&dir, "editorial", None).unwrap();
        generate_assets(&dir, None, None, None).unwrap();
        confirm_assets(&dir, None, true).unwrap();
        assert!(library_state(&dir).unwrap().flow.ui_available);

        // 换风格：资产全部标记待重生成，UI 门槛关闭；确认待重生成资产会被拒绝
        let changed = set_style(&dir, "soft-product", None).unwrap();
        assert_eq!(changed.style.as_ref().unwrap().preset_id, "soft-product");
        assert!(changed.stale > 0 && changed.stale == changed.total);
        assert!(!changed.flow.ui_available);
        assert!(changed.flow.gate_message.contains("风格已更换"), "{}", changed.flow.gate_message);
        let err = confirm_assets(&dir, None, true).unwrap_err();
        assert!(err.contains("重新生成"), "{}", err);

        // 单独重生成一个资产：只更新它，其它仍待重生成
        let target = changed.assets[0].id.clone();
        let one = regenerate_asset(&dir, &target).unwrap();
        let t = one.assets.iter().find(|a| a.id == target).unwrap();
        assert!(!t.stale && !t.confirmed);
        assert_eq!(t.preset_id, "soft-product");
        assert_eq!(t.preview_data_url.starts_with("data:image/svg+xml;base64,"), true);
        assert!(one.stale == one.total - 1);

        // 按分类重生成：保留手动登记资产不覆盖
        let manual = save_asset(
            &dir,
            AssetInput {
                category: "prop".into(),
                name: "自定义钥匙".into(),
                source: "manual".into(),
                usage: "关卡宝箱钥匙".into(),
                linked_to: "数值卡：player.maxHp".into(),
                file: String::new(),
                note: "手动登记".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(manual.assets.iter().any(|a| a.name == "自定义钥匙" && a.source_label == "手动登记"));
        let regen = generate_assets(&dir, Some(vec!["prop".into()]), None, None).unwrap();
        assert!(regen.assets.iter().any(|a| a.name == "自定义钥匙"), "按分类重生成不应删除手动资产");
        assert!(regen.assets.iter().filter(|a| a.category == "prop").all(|a| !a.stale));
        // 生成其它分类并确认全部 → UI 门槛恢复
        generate_assets(&dir, None, None, None).unwrap();
        let ready = confirm_assets(&dir, None, true).unwrap();
        assert!(ready.flow.ui_available);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn asset_registration_validates_and_ui_html_rejects_blank_placeholder() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "validate-game");
        // 手动登记：非法分类 / 空名称 / 占位 / 缺失文件 / 越界路径
        assert!(save_asset(&dir, AssetInput { category: "vehicle".into(), name: "车".into(), ..Default::default() })
            .unwrap_err()
            .contains("不支持的美术资产分类"));
        assert!(save_asset(&dir, AssetInput { category: "prop".into(), name: " ".into(), ..Default::default() })
            .unwrap_err()
            .contains("名称不能为空"));
        assert!(save_asset(&dir, AssetInput { category: "prop".into(), name: "TODO 占位".into(), ..Default::default() })
            .unwrap_err()
            .contains("占位"));
        assert!(save_asset(&dir, AssetInput { category: "prop".into(), name: "金币".into(), file: "../secret.png".into(), ..Default::default() })
            .unwrap_err()
            .contains("路径不合法"));
        assert!(save_asset(&dir, AssetInput { category: "prop".into(), name: "金币".into(), file: "assets/missing.png".into(), ..Default::default() })
            .unwrap_err()
            .contains("不存在"));
        // 正常手动登记（无文件 → 自动生成缩略图）
        let saved = save_asset(&dir, AssetInput { category: "道具".into(), name: "金币".into(), source: "manual".into(), usage: "拾取得分".into(), ..Default::default() })
            .unwrap();
        assert_eq!(saved.total, 1);
        let coin = &saved.assets[0];
        assert_eq!(coin.category, "prop");
        assert!(coin.exists && coin.preview_data_url.starts_with("data:image/svg+xml;base64,"));
        // 移除只改登记表，不删预览文件
        let preview_abs = PathBuf::from(&coin.abs_path);
        assert!(preview_abs.is_file());
        let removed = remove_asset(&dir, &coin.id).unwrap();
        assert_eq!(removed.total, 0);
        assert!(preview_abs.is_file(), "移除登记不应删除用户 / 预览文件");

        // UI HTML 非空白 / 非占位校验
        assert!(!validate_ui_html("<html><body>短</body></html>").is_empty());
        let placeholder_html = format!(
            "<!doctype html><html><body><p>TODO: 待补充</p>{}</body></html>",
            "真实内容 ".repeat(80)
        );
        assert!(validate_ui_html(&placeholder_html).iter().any(|s| s.contains("占位符")));
        // 合法表单 placeholder 属性与说明注释里的「占位」不应被误判成未完成占位符
        let attr_html = format!(
            "<!doctype html><html><head><style>/* 代码绘制角色占位，素材缺失兜底 */</style></head><body><h1>开始游戏</h1><input placeholder=\"搜索道具\" /><p>点击开始按钮进入关卡，收集道具并结算。</p>{}</body></html>",
            "真实玩法内容 ".repeat(60)
        );
        assert!(
            validate_ui_html(&attr_html).is_empty(),
            "{:?}",
            validate_ui_html(&attr_html)
        );
        let good_html = format!(
            "<!doctype html><html><head><style>:root{{--a:#111;--b:#222;--c:#333}}</style></head><body><h1>开始游戏</h1><p>点击开始按钮进入关卡，收集道具并结算。</p><div>得分：120</div><span class=\"unit-shadow\"></span><img src=\"../../game-asset-previews/gen-ui-hud.png\" alt=\"HUD\"><img src=\"../../game-asset-previews/gen-ui-screens.png\" alt=\"开始界面\"><img src=\"../../game-asset-previews/gen-action-hero-attack.svg\" alt=\"劈砍动作\"><img src=\"../../game-asset-previews/gen-action-skill.svg\" alt=\"技能动作\"><img src=\"../../game-asset-previews/gen-fx-slash.svg\" alt=\"刀光\"><img src=\"../../game-asset-previews/gen-action-enemy-attack.svg\" alt=\"受击动作\">{}</body></html>",
            "真实玩法内容 ".repeat(60)
        );
        assert!(validate_ui_html(&good_html).is_empty(), "{:?}", validate_ui_html(&good_html));

        // 存在不合格设计稿时 flow.uiDone=false 且有 uiIssues
        fs::create_dir_all(dir.join(".forge/ui/designs")).unwrap();
        fs::write(dir.join(".forge/ui/designs/home.html"), "<html><body>占位</body></html>").unwrap();
        set_style(&dir, "editorial", None).unwrap();
        generate_assets(&dir, None, None, None).unwrap();
        confirm_assets(&dir, None, true).unwrap();
        let bad = library_state(&dir).unwrap();
        assert!(!bad.flow.ui_done);
        assert!(!bad.ui_issues.is_empty());
        fs::write(dir.join(".forge/ui/designs/home.html"), &good_html).unwrap();
        let synced = library_state(&dir).unwrap();
        assert!(synced.flow.ui_done);
        assert!(synced.flow.steps.iter().all(|s| s.done));
        // sync_progress 把 uiDone 写回文件
        sync_progress(&dir);
        let raw: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(dir.join(GAME_ASSET_LIBRARY_REL)).unwrap(),
        )
        .unwrap();
        assert_eq!(raw["progress"]["uiDone"], true);
        let summary = asset_flow_summary(&dir).unwrap();
        assert!(summary.ready && summary.ui_done);
        assert!(asset_flow_summary(&make_pc_dir(&root)).is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn ui_prompt_requires_ui_assets_and_design_without_hud_asset_is_flagged() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "hud-game");
        set_style(&dir, "editorial", None).unwrap();
        generate_assets(&dir, None, None, None).unwrap();
        confirm_assets(&dir, None, true).unwrap();

        // UI 提示词必须把界面 / HUD 类资产单独列出并要求用于设计稿
        let st = library_state(&dir).unwrap();
        assert!(st.ui_prompt.contains("界面 / HUD 类资产"), "{}", st.ui_prompt);
        assert!(st.ui_prompt.contains("gen-ui-hud"), "{}", st.ui_prompt);
        assert!(st.ui_prompt.contains("gen-ui-screens"), "{}", st.ui_prompt);
        assert!(st.ui_prompt.contains("必须用进 UI 设计稿"), "{}", st.ui_prompt);
        assert!(
            st.ui_prompt.contains("【界面信息克制（项目硬性 UI 规范）】"),
            "小游戏 UI 设计稿提示词缺少界面信息克制规范"
        );
        assert!(
            st.ui_prompt.contains("【键盘 / 手柄导航与 HUD 状态更新】"),
            "小游戏 UI 设计稿提示词缺少键盘 / 手柄导航与 HUD 状态更新规范"
        );
        assert!(
            st.ui_prompt.contains("【画风硬约束（选了画风 = 硬门禁，不是参考）】"),
            "小游戏 UI 设计稿提示词缺少画风硬约束"
        );
        assert!(
            st.asset_prompt.contains("【画风硬约束（选了画风 = 硬门禁，不是参考）】"),
            "小游戏资产提示词缺少画风硬约束"
        );
        assert!(
            st.ui_prompt.contains("禁止「贴片假人」") && st.ui_prompt.contains("禁止「默认 UI」"),
            "画风硬约束应禁止贴片假人与默认 UI"
        );
        // 界面类生图提示词要求排布独立部件、不要文字 / 水印
        let style = st.style.clone().unwrap();
        let ui_prompt = doubao_prompt(&style, "HUD（生命 / 得分 / 关卡）", "ui", "顶部状态栏");
        assert!(ui_prompt.contains("独立部件"), "{}", ui_prompt);
        assert!(ui_prompt.contains("不要出现任何文字"), "{}", ui_prompt);
        // 非界面类资产仍保持原来的「构图完整」要求
        let hero_prompt = doubao_prompt(&style, "主角（玩家角色）", "character", "角色立绘");
        assert!(!hero_prompt.contains("独立部件"), "{}", hero_prompt);

        // 设计稿只引用角色 / 场景，不用界面 / HUD 资产 → 校验必须报出来
        fs::create_dir_all(dir.join(".forge/ui/designs")).unwrap();
        let html_no_hud = format!(
            "<!doctype html><html><head><style>:root{{--a:#111;--b:#222;--c:#333}}</style></head><body><h1>战斗</h1><p>点击开始按钮进入关卡，收集道具并结算。</p><span class=\"unit-shadow\"></span><img src=\"../../game-asset-previews/gen-character-hero.png\" alt=\"主角\">{}</body></html>",
            "真实玩法内容 ".repeat(60)
        );
        fs::write(dir.join(".forge/ui/designs/battle.html"), &html_no_hud).unwrap();
        let issues = validate_ui_design_assets(&dir);
        assert!(
            issues.iter().any(|s| s.contains("HUD（生命 / 得分 / 关卡）")),
            "没引用界面类资产应报错: {:?}",
            issues
        );
        assert!(!library_state(&dir).unwrap().flow.ui_done, "缺少界面资产引用的设计稿不能算完成");

        // 补上界面 / HUD 引用（相对路径 / 文件名 / 换扩展名均可）后通过
        let html_with_hud = html_no_hud.replace(
            "</body>",
            "<span class=\"unit-shadow\"></span><img src=\"../../game-asset-previews/gen-ui-hud.png\" alt=\"HUD\"><img src=\"gen-ui-screens.svg\" alt=\"开始界面\"><img src=\"../../game-asset-previews/gen-action-hero-attack.svg\" alt=\"劈砍动作\"><img src=\"../../game-asset-previews/gen-action-skill.svg\" alt=\"技能动作\"><img src=\"../../game-asset-previews/gen-fx-slash.svg\" alt=\"刀光\"><img src=\"../../game-asset-previews/gen-action-enemy-attack.svg\" alt=\"受击动作\"></body>",
        );
        fs::write(dir.join(".forge/ui/designs/battle.html"), &html_with_hud).unwrap();
        assert!(validate_ui_design_assets(&dir).is_empty(), "{:?}", validate_ui_design_assets(&dir));
        assert!(library_state(&dir).unwrap().flow.ui_done);

        // 相对路径改写成本地资源协议 URL（只改 .forge/game-asset-previews/ 内的现有文件）
        fs::write(dir.join(ASSET_PREVIEW_DIR_REL).join("gen-ui-hud.png"), b"\x89PNGfake").unwrap();
        let rewritten = rewrite_local_asset_previews(&dir, &html_with_hud);
        assert!(!rewritten.contains("../../game-asset-previews/gen-ui-hud.png"), "{}", rewritten);
        assert!(rewritten.contains("forgeasset://localhost/"), "{}", rewritten);
        assert!(rewritten.contains(".forge%2Fgame-asset-previews%2Fgen-ui-hud.png"), "{}", rewritten);
        // 不存在的资产保持原样，不伪造地址
        let missing = "<img src=\"../../game-asset-previews/not-found.png\">";
        assert_eq!(rewrite_local_asset_previews(&dir, missing), missing);
        // CSS url() 也能改写
        let css = "<div style=\"background:url('../../game-asset-previews/gen-ui-screens.svg')\"></div>";
        assert!(rewrite_local_asset_previews(&dir, css).contains("url(\""));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn animation_assets_and_action_gaps_are_tracked() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "anim-game");
        set_style(&dir, "editorial", None).unwrap();
        let gen = generate_assets(&dir, None, None, None).unwrap();
        // 默认计划包含动画：精灵图 / 骨骼 / 特效序列都有
        let anims: Vec<_> = gen.assets.iter().filter(|a| a.category == "animation").collect();
        assert!(anims.len() >= 4, "默认资产计划应包含动画类资产: {}", anims.len());
        assert!(anims.iter().any(|a| a.id == "gen-action-hero-attack" && a.anim_type == "spritesheet"));
        assert!(anims.iter().any(|a| a.id == "gen-action-skill" && a.anim_type == "skeleton"));
        assert!(anims.iter().any(|a| a.id == "gen-fx-slash" && a.anim_type == "effect"));
        assert!(anims.iter().any(|a| a.actions.contains("attack") && a.actions.contains("slash")));
        // 未确认前不报动作缺口（资产还没交付）
        assert!(gen.action_issues.is_empty(), "{:?}", gen.action_issues);
        // 资产提示词列出动画形态与动作名，并要求技能 / 劈砍要有动作资产
        assert!(gen.asset_prompt.contains("形态 精灵图（逐帧）"), "{}", gen.asset_prompt);
        assert!(gen.asset_prompt.contains("形态 骨骼（骨架动画）"), "{}", gen.asset_prompt);
        assert!(gen.asset_prompt.contains("动画资产：主角劈砍 / 攻击动作"), "{}", gen.asset_prompt);
        assert!(gen.asset_prompt.contains("技能需要有精灵图（逐帧）或骨骼"), "{}", gen.asset_prompt);
        // UI 提示词列出动画资产并要求技能与劈砍表现体现
        let confirmed = confirm_assets(&dir, None, true).unwrap();
        let ui = confirmed.ui_prompt;
        assert!(ui.contains("【动画 / 动作资产（技能与劈砍表现必须引用）】"), "{}", ui);
        assert!(ui.contains("主角劈砍 / 攻击动作") && ui.contains("技能 / 大招动作"), "{}", ui);
        assert!(ui.contains("不能只有静态站姿"), "{}", ui);
        // 默认新生成的全过程视频资产还没导入视频：给出提醒，但不算缺动作缺口
        assert!(
            confirmed.action_issues.iter().all(|s| s.contains("还没导入视频文件")),
            "默认动画资产已确认后只应有「视频待导入」提醒: {:?}",
            confirmed.action_issues
        );
        assert!(
            confirmed.action_issues.iter().any(|s| s.contains("技能全过程演示视频")),
            "应提醒导入技能全过程视频: {:?}",
            confirmed.action_issues
        );

        // 删掉劈砍动作 → 校验报「缺少劈砍 / 攻击动作资产」
        remove_asset(&dir, "gen-action-hero-attack").unwrap();
        remove_asset(&dir, "gen-action-enemy-attack").unwrap();
        let no_slash = library_state(&dir).unwrap();
        assert!(
            no_slash.action_issues.iter().any(|s| s.contains("缺少「劈砍 / 攻击」动作资产")),
            "{:?}",
            no_slash.action_issues
        );
        // 删掉技能动作 → 报「缺少技能动作资产」
        remove_asset(&dir, "gen-action-skill").unwrap();
        let no_skill = library_state(&dir).unwrap();
        assert!(
            no_skill.action_issues.iter().any(|s| s.contains("缺少「技能」动作资产")),
            "{:?}",
            no_skill.action_issues
        );
        // 只剩特效序列（没有精灵图 / 骨骼角色动作）→ 也要报
        let only_fx = library_state(&dir).unwrap();
        assert!(
            only_fx.action_issues.iter().any(|s| s.contains("精灵图") || s.contains("骨骼")),
            "{:?}",
            only_fx.action_issues
        );

        // 手动登记动画资产：形态校验 + 动作名保存 + 手动劈砍动作补齐缺口
        let bad = save_asset(&dir, AssetInput {
            category: "animation".into(),
            name: "主角劈砍动作".into(),
            anim_type: "weird".into(),
            ..Default::default()
        });
        assert!(bad.unwrap_err().contains("不认识的动画形态"));
        let saved = save_asset(&dir, AssetInput {
            category: "animation".into(),
            name: "主角劈砍动作（手动帧）".into(),
            usage: "主角劈砍".into(),
            anim_type: "spritesheet".into(),
            actions: "attack, slash".into(),
            ..Default::default()
        })
        .unwrap();
        let manual = saved.assets.iter().find(|a| a.name.contains("手动帧")).unwrap();
        assert_eq!(manual.anim_type, "spritesheet");
        assert_eq!(manual.actions, "attack, slash");
        assert_eq!(manual.category_label, "动画");
        // 手动登记后仍需确认，确认后不再报劈砍缺口
        let manual_id = manual.id.clone();
        let confirmed2 = confirm_assets(&dir, Some(vec![manual_id]), true).unwrap();
        assert!(
            !confirmed2.action_issues.iter().any(|s| s.contains("缺少「劈砍 / 攻击」动作资产")),
            "{:?}",
            confirmed2.action_issues
        );
        // 设计稿把整张动画图铺满当技能底图 → 校验报错；单帧裁切不报
        assert!(ui.contains("严禁把整张精灵图"), "{}", ui);
        // gen-fx-slash 在前面的步骤被移除过，补登记并确认后再测
        let fx = save_asset(&dir, AssetInput {
            category: "animation".into(),
            name: "劈砍刀光 / 斩击特效".into(),
            usage: "劈砍刀光".into(),
            anim_type: "effect".into(),
            actions: "slash, hit".into(),
            ..Default::default()
        })
        .unwrap();
        let fx_asset = fx.assets.iter().find(|a| a.name.contains("刀光")).unwrap();
        let fx_id = fx_asset.id.clone();
        let fx_file = asset_file_name(&fx_asset.file);
        confirm_assets(&dir, Some(vec![fx_id]), true).unwrap();
        fs::create_dir_all(dir.join(".forge/ui/designs")).unwrap();
        let bad_ui = format!(
            "<!doctype html><html><head><style>:root{{--a:#111;--b:#222;--c:#333}}</style>.fxslash{{background:url(../../game-asset-previews/{}) 50% 50%/118% no-repeat}}</head><body><h1>裂空斩</h1><p>点击释放技能，击败敌人并结算。</p><img src=\"../../game-asset-previews/gen-ui-hud.png\" alt=\"HUD\"><img src=\"../../game-asset-previews/gen-ui-screens.png\" alt=\"开始界面\">{}</body></html>",
            fx_file,
            "真实玩法内容 ".repeat(60)
        );
        fs::write(dir.join(".forge/ui/designs/battle.html"), &bad_ui).unwrap();
        let design_issues = validate_ui_design_assets(&dir);
        assert!(
            design_issues.iter().any(|s| s.contains("整张铺满")),
            "整张精灵图铺满当技能底图应报错: {:?}",
            design_issues
        );
        // 单帧裁切（300% 网格取格）是合法用法
        let good_ui = bad_ui.replace("50% 50%/118%", "50% 50%/300%");
        fs::write(dir.join(".forge/ui/designs/battle.html"), &good_ui).unwrap();
        assert!(
            !validate_ui_design_assets(&dir).iter().any(|s| s.contains("整张铺满")),
            "{:?}",
            validate_ui_design_assets(&dir)
        );
        // 分类归一：动画 / 精灵图 / 骨骼 都归到 animation
        assert_eq!(parse_category("动画"), Some("animation"));
        assert_eq!(parse_category("精灵图"), Some("animation"));
        assert_eq!(parse_category("骨骼"), Some("animation"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn animation_demo_is_built_from_spritesheet_and_rebuilt_with_grid() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "demo-game");
        set_style(&dir, "editorial", None).unwrap();
        // 先把一张 2×3 的精灵图登记到主角劈砍动作上（覆盖自动生成的 SVG 占位）
        let sheet = dir.join(".forge/game-asset-previews/gen-action-hero-attack.png");
        fs::create_dir_all(sheet.parent().unwrap()).unwrap();
        // 288x192 的 2×3 网格：每格 96×96，背景 24,24,24，亮块
        let (w, h, cw, ch) = (288u32, 192u32, 96u32, 96u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i] = 24;
                px[i + 1] = 24;
                px[i + 2] = 24;
                px[i + 3] = 255;
            }
        }
        for r in 0..2u32 {
            for c in 0..3u32 {
                let cx = (c * cw + cw / 2) as usize;
                let cy = (r * ch + ch / 2) as usize;
                for y in cy.saturating_sub(24)..(cy + 24).min(h as usize) {
                    for x in cx.saturating_sub(20)..(cx + 20).min(w as usize) {
                        let i = ((y as u32 * w + x as u32) * 4) as usize;
                        px[i] = 200;
                        px[i + 1] = 220;
                        px[i + 2] = 255;
                        px[i + 3] = 255;
                    }
                }
            }
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            wr.write_image_data(&px).unwrap();
        }
        fs::write(&sheet, out).unwrap();

        // 先生成默认资产计划（让 gen-action-hero-attack 存在），再用真实精灵图覆盖
        generate_assets(&dir, Some(vec!["animation".into()]), None, None).unwrap();
        // 登记精灵图并保存：自动切帧生成演示动图（APNG）
        let saved = save_asset(
            &dir,
            AssetInput {
                id: "gen-action-hero-attack".into(),
                category: "animation".into(),
                name: "主角劈砍 / 攻击动作".into(),
                file: ".forge/game-asset-previews/gen-action-hero-attack.png".into(),
                anim_type: "spritesheet".into(),
                actions: "attack, slash".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let a = saved.assets.iter().find(|x| x.id == "gen-action-hero-attack").unwrap();
        assert_eq!(a.demo, ".forge/game-asset-previews/gen-action-hero-attack-demo.png");
        assert!(a.demo_exists);
        assert!(a.demo_frames >= 2, "应切出多帧: {}", a.demo_frames);
        assert!(a.demo_fps >= 2);
        assert!(a.demo_data_url.starts_with("data:image/png;base64,"), "演示动图应是 APNG data URL");
        assert!(!a.demo_data_url.starts_with("data:video/"));
        assert!(dir.join(&a.demo).is_file());
        assert!(sheet.is_file(), "源精灵图不应被改动 / 删除");

        // 手动指定网格与 fps 重切
        let rebuilt = rebuild_asset_demo(
            &dir,
            "gen-action-hero-attack",
            &DemoOptions { rows: Some(2), cols: Some(3), fps: Some(12) },
        )
        .unwrap();
        let b = rebuilt.assets.iter().find(|x| x.id == "gen-action-hero-attack").unwrap();
        assert_eq!(b.demo_frames, 6);
        assert_eq!(b.demo_fps, 12);
        assert_eq!(b.demo_rows, 2);
        assert_eq!(b.demo_cols, 3);

        // 非动画分类 / 视频形态拒绝生成演示动图
        let prop = save_asset(&dir, AssetInput {
            category: "prop".into(),
            name: "测试道具".into(),
            ..Default::default()
        })
        .unwrap();
        let prop_id = prop.assets.iter().find(|a| a.name == "测试道具").unwrap().id.clone();
        assert!(rebuild_asset_demo(&dir, &prop_id, &DemoOptions::default())
            .unwrap_err()
            .contains("只有「动画」类资产"));
        let fake_video = ".forge/game-asset-previews/gen-action-hero-attack-demo.mp4";
        fs::write(dir.join(fake_video), b"\x00\x00\x00\x18ftypmp42fake").unwrap();
        let v = create_video_asset(&dir, "技能演示视频", "skill, ult", fake_video).unwrap();
        let va = v.assets.iter().find(|x| x.name == "技能演示视频").unwrap();
        assert!(rebuild_asset_demo(&dir, &va.id, &DemoOptions::default())
            .unwrap_err()
            .contains("视频形态资产"));
        // 未知 id
        assert!(rebuild_asset_demo(&dir, "nope", &DemoOptions::default()).unwrap_err().contains("找不到"));

        // 确认后：动画资产的资产提示词与 UI 提示词带上演示动图
        confirm_assets(&dir, None, true).unwrap();
        let st = library_state(&dir).unwrap();
        assert!(st.asset_prompt.contains("演示动图"), "{}", st.asset_prompt);
        assert!(st.asset_prompt.contains("gen-action-hero-attack-demo.png"), "{}", st.asset_prompt);
        assert!(st.ui_prompt.contains("演示动图"), "{}", st.ui_prompt);
        assert!(st.ui_prompt.contains("gen-action-hero-attack-demo.png"), "{}", st.ui_prompt);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn video_animation_assets_import_bind_and_range_protocol() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "video-game");
        set_style(&dir, "editorial", None).unwrap();
        let gen = generate_assets(&dir, None, None, None).unwrap();
        // 默认动画计划包含「视频（全过程）」形态（劈砍 + 技能）
        let videos: Vec<_> = gen.assets.iter().filter(|a| a.anim_type == "video").collect();
        assert!(videos.len() >= 2, "默认计划应包含全过程视频形态资产: {}", videos.len());
        assert!(videos.iter().any(|a| a.name.contains("劈砍全过程")));
        assert!(videos.iter().any(|a| a.name.contains("技能全过程")));
        assert!(videos.iter().all(|a| a.is_video || a.anim_type == "video"));
        // 视频形态资产生成时用 SVG 占位预览（不调用图像模型），未导入视频前不报劈砍 / 技能缺口
        let confirmed = confirm_assets(&dir, None, true).unwrap();
        assert!(
            confirmed.action_issues.iter().any(|s| s.contains("还没导入视频文件")),
            "视频形态资产未导入视频应提醒: {:?}",
            confirmed.action_issues
        );
        assert!(!confirmed.action_issues.iter().any(|s| s.contains("缺少「技能」动作资产")));

        // 导入本机视频：复制到 .forge/game-asset-previews/<id>-demo.mp4（同名不覆盖），绑定到已有资产
        let src = root.join("demo-skill.mp4");
        fs::write(&src, b"\x00\x00\x00\x18ftypmp42fakevideo").unwrap();
        let rel = import_asset_video(&dir, Some("gen-action-skill"), &src.to_string_lossy()).unwrap();
        assert!(rel.starts_with(".forge/game-asset-previews/gen-action-skill-demo"), "{}", rel);
        assert!(dir.join(&rel).is_file());
        assert!(src.is_file(), "导入不应删除 / 移动源文件");
        let rel2 = import_asset_video(&dir, Some("gen-action-skill"), &src.to_string_lossy()).unwrap();
        assert_ne!(rel2, rel, "同名视频应另存，不覆盖");
        assert!(dir.join(&rel).is_file() && dir.join(&rel2).is_file());

        let bound = set_asset_video(&dir, "gen-action-skill", &rel).unwrap();
        let bound_asset = bound.assets.iter().find(|a| a.id == "gen-action-skill").unwrap();
        assert_eq!(bound_asset.video, rel);
        assert!(bound_asset.video_exists);
        assert!(bound_asset.video_data_url.starts_with("data:video/mp4;base64,"));
        assert!(bound_asset.video_url.contains("forgeasset://localhost/") || bound_asset.video_url.contains("http://forgeasset.localhost/"));
        assert!(bound_asset.is_video);
        // 绑定视频不改动原 file / 确认状态
        assert_eq!(bound_asset.file, confirmed.assets.iter().find(|a| a.id == "gen-action-skill").unwrap().file);
        assert!(bound_asset.confirmed);
        // 绑定后这个资产不再提示缺视频（其它视频占位资产仍提醒）
        assert!(
            !bound.action_issues.iter().any(|s| s.contains("还没导入视频文件") && s.contains("技能 / 大招动作")),
            "{:?}",
            bound.action_issues
        );

        // 新建视频资产（只登记视频本身）
        let created = create_video_asset(&dir, "手动导入的技能演示", "skill, ult", &rel2).unwrap();
        let va = created.assets.iter().find(|a| a.name == "手动导入的技能演示").unwrap();
        assert_eq!(va.category, "animation");
        assert_eq!(va.category_label, "动画");
        assert_eq!(va.anim_type, "video");
        assert!(va.video_data_url.starts_with("data:video/mp4;base64,"));

        // 错误场景：非视频扩展名 / 空文件 / 越界路径
        let bad = root.join("not-video.txt");
        fs::write(&bad, "x").unwrap();
        assert!(import_asset_video(&dir, None, &bad.to_string_lossy()).unwrap_err().contains("只能导入"));
        let empty = root.join("empty.mp4");
        fs::write(&empty, b"").unwrap();
        assert!(import_asset_video(&dir, None, &empty.to_string_lossy()).unwrap_err().contains("空文件"));
        assert!(set_asset_video(&dir, "gen-action-skill", "../secret.mp4").unwrap_err().contains("不合法"));
        assert!(set_asset_video(&dir, "gen-action-skill", "missing.mp4").unwrap_err().contains("不存在"));

        // 解绑只清 video 字段，不删文件
        let cleared = set_asset_video(&dir, "gen-action-skill", "").unwrap();
        assert!(cleared.assets.iter().find(|a| a.id == "gen-action-skill").unwrap().video.is_empty());
        assert!(dir.join(&rel).is_file());
        // 重新绑定并测协议 Range（206 分段）
        set_asset_video(&dir, "gen-action-skill", &rel).unwrap();
        let projects = vec![dir.to_string_lossy().to_string()];
        let q = format!("project={}", percent_encode(&dir.to_string_lossy()));
        let (st, mime, body, cr, ar) = asset_protocol_response_range(
            &projects,
            &format!("/{}", rel),
            Some(&q),
            Some("bytes=0-3"),
        );
        assert_eq!(st, 206);
        assert_eq!(mime, "video/mp4");
        assert_eq!(body, b"\x00\x00\x00\x18");
        assert!(cr.unwrap().starts_with("bytes 0-3/"));
        assert!(ar);
        let (st2, _, body2, cr2, _) = asset_protocol_response_range(
            &projects,
            &format!("/{}", rel),
            Some(&q),
            Some("bytes=-4"),
        );
        assert_eq!(st2, 206);
        assert_eq!(body2.len(), 4);
        assert!(cr2.unwrap().starts_with("bytes "));
        // 无 Range 时返回 200 全量 + Accept-Ranges
        let (st3, _, _, cr3, ar3) = asset_protocol_response_range(&projects, &format!("/{}", rel), Some(&q), None);
        assert_eq!(st3, 200);
        assert!(cr3.is_none() && ar3);
        // 非媒体文件不返回 Accept-Ranges
        fs::create_dir_all(dir.join(ASSET_PREVIEW_DIR_REL)).unwrap();
        fs::write(dir.join(ASSET_PREVIEW_DIR_REL).join("gen-ui-hud.png"), b"\x89PNGfake").unwrap();
        let (_, _, _, _, ar4) = asset_protocol_response_range(
            &projects,
            "/.forge/game-asset-previews/gen-ui-hud.png",
            Some(&q),
            Some("bytes=0-1"),
        );
        assert!(!ar4);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn asset_protocol_only_serves_registered_project_previews() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "proto-game");
        let other = make_game_dir(&root, "other-game");
        let preview_dir = dir.join(ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&preview_dir).unwrap();
        fs::write(preview_dir.join("hud.png"), b"\x89PNGfake").unwrap();
        fs::write(dir.join(".forge/project.json"), b"{}").unwrap();

        let projects = vec![dir.to_string_lossy().to_string()];
        let q = format!("project={}", percent_encode(&dir.to_string_lossy()));
        // 已登记项目的预览目录图片可读
        let (status, mime, body) = asset_protocol_response(
            &projects,
            "/.forge/game-asset-previews/hud.png",
            Some(&q),
        );
        assert_eq!(status, 200);
        assert_eq!(mime, "image/png");
        assert_eq!(body, b"\x89PNGfake");
        // 路径穿越 / 非预览目录 / 非图片 / 未登记项目一律 404
        let bad = [
            ("/.forge/game-asset-previews/..%2Fproject.json", q.as_str()),
            ("/.forge/project.json", q.as_str()),
            ("/prototype/index.html", q.as_str()),
            ("/.forge/game-asset-previews/hud.txt", q.as_str()),
            ("/.forge/game-asset-previews/hud.png", ""),
        ];
        for (path, query) in bad {
            let (st, _, _) = asset_protocol_response(&projects, path, Some(query));
            assert_eq!(st, 404, "{}?{} 不应被放行", path, query);
        }
        let other_q = format!("project={}", percent_encode(&other.to_string_lossy()));
        let (st, _, _) = asset_protocol_response(
            &projects,
            "/.forge/game-asset-previews/hud.png",
            Some(&other_q),
        );
        assert_eq!(st, 404, "未登记项目不能读");
        // 回字形 UTF-8 路径可正常解码
        assert_eq!(percent_decode(&percent_encode("中文 路径")), "中文 路径".as_bytes());
        // 与 Tauri convertFileSrc 同口径的 URL 形态
        let url = asset_protocol_url(&dir, ".forge/game-asset-previews/hud.png");
        if cfg!(windows) {
            assert!(url.starts_with("http://forgeasset.localhost/"), "{}", url);
        } else {
            assert!(url.starts_with("forgeasset://localhost/"), "{}", url);
        }
        let _ = fs::remove_dir_all(root);
    }


    #[test]
    fn identity_reference_is_passed_and_mismatch_is_rejected() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "identity-game");
        set_style(&dir, "editorial", None).unwrap();
        let previews = dir.join(ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&previews).unwrap();
        let write_png = |name: &str, w: u32, h: u32, draw: &dyn Fn(u32, u32) -> [u8; 4]| {
            let mut px = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let c = draw(x, y);
                    let i = ((y * w + x) * 4) as usize;
                    px[i..i + 4].copy_from_slice(&c);
                }
            }
            let mut bytes = Vec::new();
            {
                let mut enc = png::Encoder::new(&mut bytes, w, h);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                let mut wtr = enc.write_header().unwrap();
                wtr.write_image_data(&px).unwrap();
            }
            fs::write(previews.join(name), bytes).unwrap();
        };
        // 主角参考立绘（蓝披风 + 金边 + 浅色盔甲 + 棕腰带 + 肤色）
        write_png("gen-character-hero-raw.png", 128, 128, &|x, y| {
            let fx = x as f32 / 128.0;
            let fy = y as f32 / 128.0;
            if fx < 0.45 && fy < 0.5 { [30, 80, 200, 255] } else if fy < 0.3 { [230, 190, 60, 255] } else if fx > 0.7 { [245, 245, 250, 255] } else if fy > 0.8 { [60, 45, 35, 255] } else { [200, 160, 130, 255] }
        });
        // 4×2 精灵图辅助：每格不同姿态（移动暗带 + 亮块位置），配色由参数决定
        let sheet = |name: &str, palette: [[u8; 3]; 4]| {
            // 1024×1024（4 列 × 2 行，每格 256×512）满足分辨率质检；每格姿态不同（暗带 + 亮块位移）
            write_png(name, 1024, 1024, &|x, y| {
                let col = (x / 256) as u32;
                let row = (y / 512) as u32;
                let idx = row * 4 + col;
                let (lx, ly) = (x % 256, y % 512);
                if !(20..236).contains(&lx) || !(30..480).contains(&ly) {
                    return [0, 0, 0, 0];
                }
                let checker = ((lx / 8) + (ly / 8)) % 2 == 0;
                let base = if checker { palette[0] } else { palette[1] };
                let band_x = 24 + idx * 22;
                if lx >= band_x && lx < band_x + 16 {
                    let c = palette[3];
                    return [c[0], c[1], c[2], 255];
                }
                if ly >= 50 + (idx % 4) * 90 && ly < 50 + (idx % 4) * 90 + 56 && lx < 180 {
                    let c = palette[2];
                    return [c[0], c[1], c[2], 255];
                }
                [base[0], base[1], base[2], 255]
            });
        };
        // 同角色配色（蓝 / 浅灰 / 金 / 棕）与不同角色配色（红 / 绿 / 黄 / 紫）
        let matching = vec![[245u8, 245, 250], [30, 80, 200], [230, 190, 60], [60, 45, 35]];
        let other = vec![[220u8, 50, 40], [40, 200, 80], [250, 220, 30], [130, 40, 190]];
        let mk_bytes = |name: &str, pal: &Vec<[u8; 3]>| -> Vec<u8> {
            sheet(name, [pal[0], pal[1], pal[2], pal[3]]);
            fs::read(previews.join(name)).unwrap()
        };
        let match_bytes = mk_bytes("action-match.png", &matching);
        let other_bytes = mk_bytes("action-other.png", &other);

        // 1) 同角色：参考图随请求传入，提示带身份锁定，一致度过关
        let mut seen_ref = false;
        let mut seen_prompt = String::new();
        let outcome = generate_checked_asset(
            &dir,
            "gen-action-hero-attack",
            "主角劈砍 / 攻击动作",
            "animation",
            "主角挥砍动作",
            &library_state(&dir).unwrap().style.unwrap(),
            "spritesheet",
            "attack, slash",
            None,
            |prompt: &str, reference: Option<&[u8]>| {
                seen_prompt = prompt.to_string();
                seen_ref = reference.map(|b| b.len() > 200 && b.starts_with(&[0x89, b'P', b'N', b'G'])).unwrap_or(false);
                Ok(match_bytes.clone())
            },
            |_, _| None,
            |_, _| None,
        )
        .unwrap();
        assert!(seen_ref, "生成主角动作时必须把主角立绘作为 reference 传入图像模型");
        assert!(seen_prompt.contains("身份一致锁定") && seen_prompt.contains("gen-character-hero"), "{}", seen_prompt);
        assert!(outcome.passed, "{:?}", outcome.issues);
        assert_eq!(outcome.identity_ref, "gen-character-hero");
        assert!(outcome.identity_score >= crate::game_visual::IDENTITY_MIN_SIMILARITY, "{}", outcome.identity_score);

        // 2) 不同角色（红绿紫）：一致性质检拦截并打回重出，最多 4 次后仍标未通过
        let mut calls = 0usize;
        let bad = generate_checked_asset(
            &dir,
            "gen-action-hero-attack",
            "主角劈砍 / 攻击动作",
            "animation",
            "主角挥砍动作",
            &library_state(&dir).unwrap().style.unwrap(),
            "spritesheet",
            "attack, slash",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| {
                calls += 1;
                Ok(other_bytes.clone())
            },
            |_, _| None,
            |_, _| None,
        )
        .unwrap();
        assert_eq!(calls, MAX_VISUAL_ATTEMPTS as usize, "不一致应打回重出直到上限");
        assert!(!bad.passed, "{:?}", bad.issues);
        assert!(bad.identity_score < crate::game_visual::IDENTITY_MIN_SIMILARITY, "{}", bad.identity_score);
        assert!(bad.issues.iter().any(|s| s.contains("角色一致性不通过")), "{:?}", bad.issues);
        // 3) 参考图 URL / 能力判断
        assert!(supports_reference_image(&DoubaoConfig {
            api_key: String::new(),
            model: "doubao-seedream-4-0-250828".into(),
            base_url: "https://ark.cn-beijing.volces.com/api/v3".into(),
        }));
        assert!(!supports_reference_image(&DoubaoConfig {
            api_key: String::new(),
            model: "gpt-image-1".into(),
            base_url: "http://127.0.0.1:7863/v1".into(),
        }));
        let data = reference_data_url(&match_bytes).unwrap();
        assert!(data.starts_with("data:image/png;base64,"));

        // 4) 视觉判定「不是同一角色」：即使整身配色 / 头部相似度都过关也打回，并记录判定摘要
        let mut judge_calls = 0usize;
        let style_now = library_state(&dir).unwrap().style.unwrap();
        let judged_bad = generate_checked_asset(
            &dir,
            "gen-action-hero-attack",
            "主角劈砍 / 攻击动作",
            "animation",
            "主角挥砍动作",
            &style_now,
            "spritesheet",
            "attack, slash",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| Ok(match_bytes.clone()),
            |_, _| {
                judge_calls += 1;
                Some(IdentityVerdict {
                    same: false,
                    confidence: 0.9,
                    reason: "黑发变金发、画风不符".into(),
                })
            },
            |_, _| None,
        )
        .unwrap();
        assert_eq!(judge_calls, MAX_VISUAL_ATTEMPTS as usize, "视觉判定不一致应打回重出直到上限");
        assert!(!judged_bad.passed, "{:?}", judged_bad.issues);
        assert!(
            judged_bad.issues.iter().any(|s| s.contains("视觉质检判定") && s.contains("不是同一个角色")),
            "{:?}",
            judged_bad.issues
        );
        assert!(judged_bad.identity_judge.contains("不是同一角色"), "{}", judged_bad.identity_judge);

        // 5) 视觉判定「同角色」：放行并记录判定摘要
        let judged_ok = generate_checked_asset(
            &dir,
            "gen-action-hero-attack",
            "主角劈砍 / 攻击动作",
            "animation",
            "主角挥砍动作",
            &style_now,
            "spritesheet",
            "attack, slash",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| Ok(match_bytes.clone()),
            |_, _| {
                Some(IdentityVerdict {
                    same: true,
                    confidence: 0.97,
                    reason: "脸型发型盔甲一致".into(),
                })
            },
            |_, _| None,
        )
        .unwrap();
        assert!(judged_ok.passed, "{:?}", judged_ok.issues);
        assert!(judged_ok.identity_judge.contains("同角色") && judged_ok.identity_judge.contains("97%"), "{}", judged_ok.identity_judge);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn local_gateway_reference_uses_edits_endpoint_and_verdict_parser() {
        let local = DoubaoConfig {
            api_key: "k".into(),
            model: DEFAULT_LOCAL_IMAGE_MODEL.into(),
            base_url: DEFAULT_LOCAL_IMAGE_BASE_URL.into(),
        };
        assert_eq!(reference_mode(&local), ReferenceMode::EditEndpoint);
        assert_eq!(edit_model_for(&local), "cn:hunyuan-image-alpha-edit");
        let local_edit = DoubaoConfig {
            model: "cn:hunyuan-image-alpha-edit".into(),
            ..local.clone()
        };
        assert_eq!(reference_mode(&local_edit), ReferenceMode::EditEndpoint);
        assert_eq!(edit_model_for(&local_edit), "cn:hunyuan-image-alpha-edit");
        let ark = DoubaoConfig {
            api_key: "k".into(),
            model: DEFAULT_DOUBAO_MODEL.into(),
            base_url: DEFAULT_DOUBAO_BASE_URL.into(),
        };
        assert_eq!(reference_mode(&ark), ReferenceMode::Inline);
        let remote = DoubaoConfig {
            api_key: "k".into(),
            model: "gpt-image-1".into(),
            base_url: "https://api.example.com/v1".into(),
        };
        assert_eq!(reference_mode(&remote), ReferenceMode::None);
        // 视觉判定 JSON 解析：代码块 / 夹带解释 / 百分比置信度 / 非法返回
        let v = parse_identity_verdict("```json\n{\"same\": false, \"confidence\": 0.9, \"reason\": \"黑发变金发\"}\n```").unwrap();
        assert!(!v.same && (v.confidence - 0.9).abs() < 1e-4 && v.reason == "黑发变金发");
        assert!(v.summary().contains("不是同一角色") && v.summary().contains("90%"));
        let v2 = parse_identity_verdict("判断如下：{\"same\":true,\"confidence\":95,\"reason\":\"同一人\"}").unwrap();
        assert!(v2.same && (v2.confidence - 0.95).abs() < 1e-4);
        assert!(parse_identity_verdict("不是 JSON").is_none());
        assert!(parse_identity_verdict("{\"confidence\":0.5}").is_none());
        // 字符串布尔 / 百分比写法也容忍
        let v3 = parse_identity_verdict("{\"same\":\"false\",\"confidence\":\"88%\",\"reason\":\"画风不同\"}").unwrap();
        assert!(!v3.same && (v3.confidence - 0.88).abs() < 1e-4);
        // 画面质检 JSON 解析（网格 / 动作 / 是否含人物）
        let q = parse_action_qc("```json\n{\"rows\":\"2\",\"cols\":4,\"frames\":8,\"grid_ok\":\"true\",\"has_character\":true,\"action_ok\":false,\"reason\":\"受击没有后仰\"}\n```").unwrap();
        assert_eq!((q.rows, q.cols, q.frames), (2, 4, 8));
        assert!(q.grid_ok && q.has_character && !q.action_ok);
        assert!(q.reason.contains("后仰"));
        assert!(parse_action_qc("{\"rows\":2}").is_none());
    }

    #[test]
    fn action_qc_blocks_bad_grid_action_and_character_in_effect_then_rerolls() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "qc-game");
        set_style(&dir, "editorial", None).unwrap();
        let style = library_state(&dir).unwrap().style.unwrap();
        let good = good_sprite_sheet();

        // 1) 计划网格不符（计划 2×4=8 帧，视觉判定 2×3=6 帧）→ 打回重出直到上限
        let mut calls = 0usize;
        let bad_grid = generate_checked_asset(
            &dir,
            "gen-action-hero-attack",
            "主角劈砍 / 攻击动作",
            "animation",
            "挥砍动作",
            &style,
            "spritesheet",
            "attack, slash",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| {
                calls += 1;
                Ok(good.clone())
            },
            |_, _| None,
            |_, plan| {
                Some(ActionQcVerdict {
                    rows: 2,
                    cols: 3,
                    frames: 6,
                    grid_ok: false,
                    has_character: true,
                    action_ok: false,
                    reason: "实际 3 列 6 帧，命中帧缺失".into(),
                })
            },
        )
        .unwrap();
        assert_eq!(calls, MAX_VISUAL_ATTEMPTS as usize, "网格不符应打回重新抽卡");
        assert!(!bad_grid.passed);
        assert!(bad_grid.issues.iter().any(|s| s.contains("画面质检不通过：精灵图网格不符")), "{:?}", bad_grid.issues);
        assert!(bad_grid.action_judge.contains("网格不符"), "{}", bad_grid.action_judge);

        // 2) 动作节拍不达标（受击像格挡）→ 阻断并写入问题
        let bad_action = generate_checked_asset(
            &dir,
            "gen-action-enemy-hurt",
            "敌人受击动作",
            "animation",
            "敌人受击",
            &style,
            "spritesheet",
            "hurt",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| Ok(good.clone()),
            |_, _| None,
            |_, plan| {
                Some(ActionQcVerdict {
                    rows: plan.rows,
                    cols: plan.cols,
                    frames: plan.frames,
                    grid_ok: true,
                    has_character: true,
                    action_ok: false,
                    reason: "四帧都是举剑格挡，没有受击后仰".into(),
                })
            },
        )
        .unwrap();
        assert!(!bad_action.passed);
        assert!(bad_action.issues.iter().any(|s| s.contains("动作节拍不达标")), "{:?}", bad_action.issues);

        // 3) 特效帧混入人物角色 → 阻断；纯特效通过并记录 actionJudge
        let bad_fx = generate_checked_asset(
            &dir,
            "gen-fx-slash",
            "劈砍 / 技能特效",
            "animation",
            "刀光特效",
            &style,
            "effect",
            "slash, hit",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| Ok(good.clone()),
            |_, _| None,
            |_, plan| {
                Some(ActionQcVerdict {
                    rows: plan.rows,
                    cols: plan.cols,
                    frames: plan.frames,
                    grid_ok: true,
                    has_character: true,
                    action_ok: true,
                    reason: "每格都画了持剑角色".into(),
                })
            },
        )
        .unwrap();
        assert!(!bad_fx.passed);
        assert!(bad_fx.issues.iter().any(|s| s.contains("特效序列帧里出现了人物")), "{:?}", bad_fx.issues);

        let good_fx = generate_checked_asset(
            &dir,
            "gen-fx-slash",
            "劈砍 / 技能特效",
            "animation",
            "刀光特效",
            &style,
            "effect",
            "slash, hit",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| Ok(good.clone()),
            |_, _| None,
            |_, plan| {
                Some(ActionQcVerdict {
                    rows: plan.rows,
                    cols: plan.cols,
                    frames: plan.frames,
                    grid_ok: true,
                    has_character: false,
                    action_ok: true,
                    reason: "8 帧纯刀光阶段变化清楚".into(),
                })
            },
        )
        .unwrap();
        assert!(good_fx.passed, "{:?}", good_fx.issues);
        assert!(good_fx.action_judge.contains("网格符合") && good_fx.action_judge.contains("无人物"), "{}", good_fx.action_judge);

        // 4) 视觉质检不可用（None）→ 退回确定性计划网格校验：计划 2×4 vs 合成图 2×4 通过
        let fallback = generate_checked_asset(
            &dir,
            "gen-action-hero-attack",
            "主角劈砍 / 攻击动作",
            "animation",
            "挥砍动作",
            &style,
            "spritesheet",
            "attack, slash",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| Ok(good.clone()),
            |_, _| None,
            |_, _| None,
        )
        .unwrap();
        assert!(fallback.passed, "{:?}", fallback.issues);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn manual_character_cutout_and_ui_shadow_blend_validation() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "cutout-game");
        set_style(&dir, "editorial", None).unwrap();
        let previews = dir.join(ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&previews).unwrap();
        // 不透明白底角色图（手动登记）→ save_asset 自动另存 -cut.png 透明版本，不覆盖原图
        let mut png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png, 64, 64);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            let mut px = vec![255u8; 64 * 64 * 4];
            for y in 20..44 {
                for x in 20..44 {
                    let i = (y * 64 + x) * 4;
                    px[i] = 30;
                    px[i + 1] = 60;
                    px[i + 2] = 180;
                }
            }
            w.write_image_data(&px).unwrap();
        }
        let raw_rel = ".forge/game-asset-previews/manual-hero.png";
        fs::write(dir.join(raw_rel), &png).unwrap();
        let st = save_asset(
            &dir,
            AssetInput {
                category: "character".into(),
                name: "主角".into(),
                source: "manual".into(),
                file: raw_rel.into(),
                ..Default::default()
            },
        )
        .unwrap();
        let hero = st.assets.iter().find(|a| a.name == "主角").unwrap();
        assert!(hero.cutout.ends_with("-cut.png"), "手动素材应另存透明版本: {}", hero.cutout);
        assert_eq!(fs::read(dir.join(raw_rel)).unwrap(), png, "用户原图不能覆盖");
        assert!(
            crate::game_visual::image_is_opaque(&dir, &hero.cutout) == Some(false),
            "抠图版本应含透明通道"
        );
        let hero_id = hero.id.clone();
        let cut_name = hero.cutout.rsplit('/').next().unwrap_or("").to_string();
        assert!(!cut_name.is_empty(), "抠图文件名不能为空");
        confirm_assets(&dir, Some(vec![hero_id]), true).unwrap();

        // UI 设计稿校验：引用角色但无阴影 + 用 multiply 盖底 → 两条问题
        fs::create_dir_all(dir.join(".forge/ui/designs")).unwrap();
        let design_dir = dir.join(".forge/ui/designs");
        let base = "<!doctype html><html><body><h1>战斗</h1><p>点击开始进入关卡并战斗，收集金币后结算。</p>";
        let blend = format!(
            "{}{}{}",
            base,
            format!("<style>.sprite{{mix-blend-mode:multiply}}</style><img src=\"../../game-asset-previews/{}\" alt=\"主角\"></body></html>", cut_name),
            "真实玩法内容 ".repeat(40)
        );
        fs::write(design_dir.join("battle.html"), &blend).unwrap();
        // 找到已登记的库文件（包含这个手动角色）
        let lib_file = read_library_file(&dir).unwrap().unwrap();
        let issues = validate_ui_design_assets_with_file(&dir, &lib_file);
        assert!(issues.iter().any(|s| s.contains("脚底接触阴影")), "{:?}", issues);
        assert!(issues.iter().any(|s| s.contains("mix-blend-mode")), "{:?}", issues);
        // 补上阴影、去掉 multiply，并引用透明版本 → 通过
        let fixed = format!(
            "{}{}{}",
            base,
            format!("<style>.unit-shadow{{background:radial-gradient(ellipse at center, rgba(0,0,0,.35), transparent 72%)}}.sprite{{filter:drop-shadow(0 8px 14px rgba(0,0,0,.32))}}</style><span class=\"unit-shadow\"></span><img src=\"../../game-asset-previews/{}\" alt=\"主角\"></body></html>", cut_name),
            "真实玩法内容 ".repeat(40)
        );
        fs::write(design_dir.join("battle.html"), &fixed).unwrap();
        let issues2 = validate_ui_design_assets_with_file(&dir, &lib_file);
        assert!(issues2.is_empty(), "{:?}", issues2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn genre_tailored_asset_plan_for_runner_and_tower_defense() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "runner-game");
        fs::write(
            dir.join(".forge/project.json"),
            r#"{"name":"runner-game","kind":"minigame","frontend":"phaser","orientation":"landscape","description":"横版跑酷：躲避障碍吃金币"}"#,
        )
        .unwrap();
        set_style(&dir, "editorial", None).unwrap();
        let gen = generate_assets(&dir, None, None, None).unwrap();
        let anim_ids: Vec<&str> = gen.assets.iter().filter(|a| a.category == "animation").map(|a| a.id.as_str()).collect();
        for want in ["gen-action-run", "gen-action-jump", "gen-action-slide", "gen-action-dodge", "gen-action-hurt", "gen-fx-run-hit"] {
            assert!(anim_ids.contains(&want), "跑酷动作计划缺少 {}: {:?}", want, anim_ids);
        }
        assert!(!anim_ids.contains(&"gen-action-hero-attack") && !anim_ids.contains(&"gen-action-skill"), "{:?}", anim_ids);
        assert!(gen.asset_prompt.contains("按小游戏类型定制的动作清单") && gen.asset_prompt.contains("跑酷"), "{}", gen.asset_prompt);
        assert!(gen.asset_prompt.contains("滑铲"), "{}", gen.asset_prompt);
        // 跑酷没有劈砍 / 技能资产也不应报「缺少劈砍 / 技能动作资产」
        let confirmed = confirm_assets(&dir, None, true).unwrap();
        assert!(
            confirmed.action_issues.iter().all(|s| !s.contains("缺少「劈砍 / 攻击」动作资产") && !s.contains("缺少「技能」动作资产")),
            "跑酷不应要求攻击 / 技能动作: {:?}",
            confirmed.action_issues
        );
        // 塔防动作计划：敌人行进受击死亡 + 炮塔开火升级 + 爆炸特效
        let td = make_game_dir(&root, "td-game");
        fs::write(
            td.join(".forge/project.json"),
            r#"{"name":"td-game","kind":"minigame","frontend":"phaser","orientation":"landscape","description":"塔防：建炮塔守基地"}"#,
        )
        .unwrap();
        set_style(&td, "editorial", None).unwrap();
        let td_gen = generate_assets(&td, None, None, None).unwrap();
        let td_ids: Vec<&str> = td_gen.assets.iter().filter(|a| a.category == "animation").map(|a| a.id.as_str()).collect();
        for want in ["gen-action-enemy-walk", "gen-action-enemy-hurt", "gen-action-enemy-death", "gen-action-tower-fire", "gen-action-tower-upgrade", "gen-fx-tower-hit"] {
            assert!(td_ids.contains(&want), "塔防动作计划缺少 {}: {:?}", want, td_ids);
        }
        assert!(!td_ids.contains(&"gen-action-skill"), "{:?}", td_ids);
        assert!(td_gen.asset_prompt.contains("塔防") && td_gen.asset_prompt.contains("炮塔"), "{}", td_gen.asset_prompt);
        // 默认通用计划仍保留原有攻击 / 技能（不破坏横版动作默认）
        let plain = make_game_dir(&root, "plain-game");
        set_style(&plain, "editorial", None).unwrap();
        let plain_gen = generate_assets(&plain, None, None, None).unwrap();
        assert!(plain_gen.assets.iter().any(|a| a.id == "gen-action-hero-attack"));
        assert!(plain_gen.assets.iter().any(|a| a.id == "gen-action-skill"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn visual_quality_prompt_and_confirm_ready_skip_blocking() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "visual-game");
        set_style(&dir, "editorial", None).unwrap();
        let gen = generate_assets(&dir, None, None, None).unwrap();
        // 资产提示词带清晰度 / 去贴纸感 / 固定网格 / 同一角色 / 普通精英怪可见立绘
        for want in [
            "画面清晰度（硬性）",
            "角色与怪物立体感（去贴纸感",
            "4 列 × 2 行",
            "同一角色设计",
            "普通怪与精英怪都要有可见立绘",
            "2D / 2.5D 画面禁止套 3D 电影后处理",
        ] {
            assert!(gen.asset_prompt.contains(want), "资产提示词缺少 {}: {}", want, gen.asset_prompt);
        }
        // SVG 占位资产自动质检过、不阻断；老项目补跑由 library_state 负责
        let raw: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(dir.join(GAME_ASSET_LIBRARY_REL)).unwrap(),
        )
        .unwrap();
        assert!(raw["assets"].as_array().unwrap().iter().all(|a| a["visualChecked"] == true));
        assert!(gen.assets.iter().all(|a| !a.visual_blocking));

        // 生成后自动确认合格资产：SVG 占位全部合格 → 一次确认
        let confirmed = confirm_ready_assets(&dir).unwrap();
        assert_eq!(confirmed.unconfirmed, 0);
        assert_eq!(confirmed.confirmed, confirmed.total);
        let ui = confirmed.ui_prompt;
        assert!(ui.contains("画面清晰度与角色立体感（UI 设计稿硬性）"), "{}", ui);
        assert!(ui.contains("NoToneMapping") || ui.contains("不要把整身立绘缩进 44px"), "{}", ui);

        // 登记一张 128×128 低清 PNG 精灵图 → 自动质检阻断，confirm_ready 跳过它
        let png_path = dir.join(ASSET_PREVIEW_DIR_REL).join("low-sheet.png");
        fs::create_dir_all(png_path.parent().unwrap()).unwrap();
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 128, 128);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![30u8; 128 * 128 * 4]).unwrap();
        }
        fs::write(&png_path, &bytes).unwrap();
        save_asset(
            &dir,
            AssetInput {
                category: "animation".into(),
                name: "低清动作".into(),
                source: "manual".into(),
                usage: "测试低清精灵图".into(),
                file: ".forge/game-asset-previews/low-sheet.png".into(),
                anim_type: "spritesheet".into(),
                actions: "attack".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let mut st = library_state(&dir).unwrap();
        let low = st.assets.iter().find(|a| a.name == "低清动作").unwrap();
        assert!(low.visual_blocking, "{:?}", low.visual_issues);
        assert!(low.visual_issues.iter().any(|s| s.contains("分辨率偏低")), "{:?}", low.visual_issues);
        assert!(st.visual_issues.iter().any(|s| s.contains("低清动作")), "{:?}", st.visual_issues);
        assert!(st.flow.gate_message.contains("画面质检未通过"), "{}", st.flow.gate_message);
        // 取消全部确认后再自动确认：只确认合格资产，阻断资产保留待确认
        confirm_assets(&dir, None, false).unwrap();
        st = confirm_ready_assets(&dir).unwrap();
        assert_eq!(st.unconfirmed, 1, "{:?}", st.assets.iter().filter(|a| !a.confirmed).map(|a| (&a.name, &a.visual_blocking)).collect::<Vec<_>>());
        assert!(st.assets.iter().find(|a| a.name == "低清动作").unwrap().visual_blocking);
        let _ = fs::remove_dir_all(root);
    }

    fn png_bytes(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(rgba).unwrap();
        }
        bytes
    }

    fn good_sprite_sheet() -> Vec<u8> {
        let (w, h) = (1024u32, 1024u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        // 2 行 × 4 列，每格中央画高对比棋盘 + 随格号移动的暗带（模拟不同姿态，便于逐格差异质检）
        for row in 0..2u32 {
            for col in 0..4u32 {
                let idx = row * 4 + col;
                let x0 = col * 256 + 38;
                let y0 = row * 512 + 66;
                for y in y0..y0 + 380 {
                    for x in x0..x0 + 180 {
                        let checker = ((x / 4) + (y / 4)) % 2 == 0;
                        let v = if checker { 250u8 } else { 20u8 };
                        // 每格用一条不同位置的竖向暗带 + 不同高度的亮块制造姿态差异
                        let band_x = x0 + 12 + idx * 19;
                        let mut c = [v, v, 255u8, 255u8];
                        if x >= band_x && x < band_x + 14 {
                            c = [15, 15, 15, 255];
                        }
                        if y >= y0 + 30 + (idx % 4) * 60 && y < y0 + 30 + (idx % 4) * 60 + 34 && x < x0 + 120 {
                            c = [255, 230, 80, 255];
                        }
                        let i = ((y * w + x) * 4) as usize;
                        px[i] = c[0];
                        px[i + 1] = c[1];
                        px[i + 2] = c[2];
                        px[i + 3] = c[3];
                    }
                }
            }
        }
        png_bytes(w, h, &px)
    }

    #[test]
    fn generated_asset_is_rejected_and_regenerated_until_quality_passes() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "retry-game");
        set_style(&dir, "editorial", None).unwrap();
        let style = library_state(&dir).unwrap().style.unwrap();
        let bad = png_bytes(128, 128, &vec![40u8; 128 * 128 * 4]);
        let good = good_sprite_sheet();
        let mut prompts: Vec<String> = Vec::new();
        let mut calls = 0usize;
        let outcome = generate_checked_asset(
            &dir,
            "gen-action-retry",
            "主角劈砍 / 攻击动作",
            "animation",
            "劈砍动作",
            &style,
            "spritesheet",
            "attack, slash",
            None,
            |prompt: &str, _reference: Option<&[u8]>| {
                prompts.push(prompt.to_string());
                calls += 1;
                Ok(if calls == 1 { bad.clone() } else { good.clone() })
            },
            |_, _| None,
            |_, _| None,
        )
        .unwrap();
        assert_eq!(calls, 2, "第一版被质检打回，应自动重出第二次");
        assert_eq!(outcome.attempts, 2);
        assert!(outcome.passed, "{:?}", outcome.issues);
        assert!(prompts[1].contains("画面质检未通过"), "{}", prompts[1]);
        assert!(prompts[1].contains("分辨率偏低"), "{}", prompts[1]);
        let ins = crate::game_visual::inspect_asset_image(&dir, &outcome.rel, "animation", "spritesheet");
        assert!(!ins.blocking, "{:?}", ins.issues);
        assert_eq!((ins.grid_rows, ins.grid_cols), (2, 4), "{:?}", ins.issues);
        // 重出提示里的编号写进备注
        assert!(note_with_attempts("由豆包图像模型生成", &outcome).contains("打回重出 1 次后通过"));

        // 连续不合格：最多 MAX_VISUAL_ATTEMPTS 次，保留最后一版并标过错（不伪装通过）
        let mut calls2 = 0usize;
        let outcome2 = generate_checked_asset(
            &dir,
            "gen-action-still-bad",
            "主角劈砍 / 攻击动作",
            "animation",
            "劈砍动作",
            &style,
            "spritesheet",
            "attack, slash",
            None,
            |_prompt: &str, _reference: Option<&[u8]>| {
                calls2 += 1;
                Ok(bad.clone())
            },
            |_, _| None,
            |_, _| None,
        )
        .unwrap();
        assert_eq!(calls2 as u32, MAX_VISUAL_ATTEMPTS);
        assert!(!outcome2.passed);
        assert!(!outcome2.issues.is_empty());
        assert!(note_with_attempts("由豆包图像模型生成", &outcome2).contains("仍未通过"));
        let _ = fs::remove_dir_all(root);
    }




    #[test]
    fn forced_motion_ref_is_injected_into_generation_prompt() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "motion-prompt-game");
        set_style(&dir, "editorial", None).unwrap();
        let style = library_state(&dir).unwrap().style.unwrap();
        let good = good_sprite_sheet();
        let mut captured = String::new();
        let outcome = generate_checked_asset(
            &dir,
            "gen-action-hero-attack",
            "主角劈砍 / 攻击动作",
            "animation",
            "主角挥砍动作",
            &style,
            "spritesheet",
            "attack, slash",
            Some("attack_slash"),
            |prompt: &str, _reference: Option<&[u8]>| {
                captured = prompt.to_string();
                Ok(good.clone())
            },
            |_, _| None,
            |_, plan| {
                Some(ActionQcVerdict {
                    rows: plan.rows,
                    cols: plan.cols,
                    frames: plan.frames,
                    grid_ok: true,
                    has_character: true,
                    action_ok: true,
                    reason: "ok".into(),
                })
            },
        )
        .unwrap();
        assert!(outcome.passed, "{:?}", outcome.issues);
        assert!(
            captured.contains("用户指定") && captured.contains("挥砍 / 普攻") && captured.contains("必须按此骨架动作重画"),
            "{}",
            captured
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn asset_motion_ref_is_saved_switched_and_can_be_cleared() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "motion-ref-game");
        set_style(&dir, "editorial", None).unwrap();
        let previews = dir.join(ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&previews).unwrap();
        let mut file = read_library_file(&dir).unwrap().unwrap_or_default();
        file.assets.push(LibraryAsset {
            id: "gen-action-hero-attack".into(),
            category: "animation".into(),
            name: "主角攻击动作".into(),
            source: "generated".into(),
            usage: "攻击".into(),
            file: format!("{}/gen-action-hero-attack.svg", ASSET_PREVIEW_DIR_REL),
            anim_type: "spritesheet".into(),
            actions: "attack, slash".into(),
            motion_ref: String::new(),
            ..Default::default()
        });
        write_library_file(&dir, &mut file).unwrap();

        // 不认识的骨架运动 → 明确报错，不改资产
        let err = regenerate_asset_with_motion(&dir, "gen-action-hero-attack", None, Some("not-exist")).unwrap_err();
        assert!(err.contains("不认识的骨架运动"), "{}", err);

        // 指定图鉴骨架运动 → 记录 motionRef（并出现在资产视图）
        let saved = regenerate_asset_with_motion(&dir, "gen-action-hero-attack", None, Some("attack_slash")).unwrap();
        let a = saved.assets.iter().find(|a| a.id == "gen-action-hero-attack").unwrap();
        assert_eq!(a.motion_ref, "attack_slash");
        assert!(saved.assets.iter().any(|x| x.id == "gen-action-hero-attack" && x.motion_ref == "attack_slash"));

        // 不传 motion_id（普通重新生成）→ 沿用已保存的骨架运动
        let kept = regenerate_asset_with_doubao(&dir, "gen-action-hero-attack", None).unwrap();
        assert_eq!(kept.assets.iter().find(|a| a.id == "gen-action-hero-attack").unwrap().motion_ref, "attack_slash");

        // 切换为另一个骨架运动
        let switched = regenerate_asset_with_motion(&dir, "gen-action-hero-attack", None, Some("dash_strike")).unwrap();
        assert_eq!(switched.assets.iter().find(|a| a.id == "gen-action-hero-attack").unwrap().motion_ref, "dash_strike");

        // 清空 → AI 自生成 / 跟随项目图鉴
        let cleared = regenerate_asset_with_motion(&dir, "gen-action-hero-attack", None, Some("  ")).unwrap();
        assert_eq!(cleared.assets.iter().find(|a| a.id == "gen-action-hero-attack").unwrap().motion_ref, "");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn asset_generation_uses_saved_plan_instead_of_fixed_template() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "plan-game");
        set_style(&dir, "editorial", None).unwrap();
        let plan = crate::game_asset_plan::normalize_plan(
            crate::game_asset_plan::AssetPlan {
                source: "claude".into(),
                summary: "国风三消资产规划".into(),
                art_direction: "国风剪纸皮影，暖黄宣纸底 + 朱红 / 靛蓝 / 墨黑 + 烫金".into(),
                items: vec![
                    crate::game_asset_plan::AssetPlanItem {
                        category: "character".into(),
                        name: "少东家·阿栈".into(),
                        usage: "国风剪纸年轻掌柜，青衫小帽，打算盘，单一姿势全身立绘".into(),
                        ..Default::default()
                    },
                    crate::game_asset_plan::AssetPlanItem {
                        category: "character".into(),
                        name: "山贼喽啰".into(),
                        usage: "灰布头巾、褐色短打、缺口朴刀，普通怪立绘".into(),
                        ..Default::default()
                    },
                    crate::game_asset_plan::AssetPlanItem {
                        category: "animation".into(),
                        name: "少东家待机动作".into(),
                        usage: "少东家待机呼吸，2×2 4 帧循环".into(),
                        anim_type: "spritesheet".into(),
                        actions: "idle".into(),
                        ref_character: "少东家·阿栈".into(),
                        ..Default::default()
                    },
                    crate::game_asset_plan::AssetPlanItem {
                        category: "prop".into(),
                        name: "六色方块图集".into(),
                        usage: "6 种颜色方块各 1 个，圆角 60×60".into(),
                        ..Default::default()
                    },
                    crate::game_asset_plan::AssetPlanItem {
                        category: "ui".into(),
                        name: "对局 HUD".into(),
                        usage: "步数 / 分数 / 体力 / 金币 HUD 部件".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            "match",
        );
        crate::game_asset_plan::write_plan(&dir, &plan).unwrap();
        let st = generate_assets(&dir, None, None, None).unwrap();
        let names: Vec<&str> = st.assets.iter().map(|a| a.name.as_str()).collect();
        assert!(
            names.contains(&"少东家·阿栈")
                && names.contains(&"山贼喽啰")
                && names.contains(&"六色方块图集")
                && names.contains(&"对局 HUD"),
            "应按规划清单生成: {:?}",
            names
        );
        assert!(
            !names.contains(&"主角（玩家角色）") && !names.contains(&"敌人（关卡敌人）"),
            "不应再套固定模板资产: {:?}",
            names
        );
        assert_eq!(st.assets.len(), 5, "{:?}", names);
        let hero = st.assets.iter().find(|a| a.name == "少东家·阿栈").unwrap();
        let anim = st.assets.iter().find(|a| a.name == "少东家待机动作").unwrap();
        assert!(
            hero.usage.contains("国风剪纸皮影"),
            "非 UI 资产应带入规划的游戏画面美术风格: {}",
            hero.usage
        );
        assert!(
            anim.usage.contains(&format!("[ref:{}]", hero.id)),
            "动画应带角色身份引用标记: {}",
            anim.usage
        );
        assert!(hero.id.starts_with("plan-char-"), "计划生成的资产 id 应稳定可读: {}", hero.id);
        let hud = st.assets.iter().find(|a| a.name == "对局 HUD").unwrap();
        assert!(!hud.usage.contains("国风剪纸皮影"), "UI 资产不应带入游戏画面美术风格: {}", hud.usage);
        // 状态里返回资产规划，供界面展示归类摘要
        let state_plan = st.plan.as_ref().expect("状态应携带资产规划");
        assert_eq!(state_plan.genre, "match");
        assert!(crate::game_asset_plan::counts_summary(state_plan).contains("角色 2"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn builtin_game_art_style_presets_drive_asset_prompt_and_resist_override() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "game-art-preset");
        let st = set_style(&dir, "cuphead-rubberhose", None).unwrap();
        let style = st.style.clone().unwrap();
        assert_eq!(style.tokens.primary, "#C82834");
        assert_eq!(style.tokens.background, "#F4DFB0");
        assert!(style.prompt.contains("风格配方"), "{}", style.prompt);
        let prompt = doubao_prompt(&style, "主角立绘", "character", "单一角色全身立绘");
        assert!(prompt.contains("1930s rubber-hose cel animation"), "{}", prompt);
        assert!(prompt.contains("Squash & Stretch") && prompt.contains("#C82834"), "{}", prompt);
        for id in [
            "hollow-knight-gothic",
            "zelda-botw-cel",
            "minecraft-voxel",
            "stardew-cozy-pixel",
            "okami-sumi-e",
            "ori-luminous",
            "journey-minimal-light",
            "limbo-monochrome",
            "persona5-pop-comic",
        ] {
            let s = resolve_style(id, None).unwrap();
            assert!(!s.tokens.primary.is_empty() && s.prompt.contains("风格配方"), "{}", id);
            assert!(
                crate::design_presets::save_custom(&root, serde_json::json!({"id": id, "name": "x"})).is_err(),
                "内置游戏美术风格 {} 不允许被自定义覆盖",
                id
            );
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn single_image_usage_strips_atlas_spec_and_ui_design_crop_is_rejected() {
        let usage = "六色剪纸方块之一「红 · 茶盏」：朱红 #e74c3c 剪纸茶盏造型；单格 60×60 逻辑 px，源图 128×128（3 列 × 2 行图集中的 1 格，整图 384×256），宣纸纹理 + 墨黑描边";
        let cleaned = sanitize_single_asset_usage(usage, "prop");
        let body = cleaned.split("；只画 1 个").next().unwrap_or("");
        assert!(!body.contains("图集") && !body.contains("整图") && !body.contains("3 列"), "{}", cleaned);
        assert!(cleaned.contains("茶盏") && cleaned.contains("只画 1 个完整独立的方块"), "{}", cleaned);
        // 重复调用不叠加规则
        let again = sanitize_single_asset_usage(&cleaned, "prop");
        assert_eq!(cleaned.matches("只画 1 个完整").count(), 1);
        assert_eq!(again.matches("只画 1 个完整").count(), 1);

        let root = tmp_root();
        let dir = make_game_dir(&root, "crop-game");
        set_style(&dir, "editorial", None).unwrap();
        let style = resolve_style("editorial", None).unwrap();
        let prompt = doubao_prompt_with_actions(&dir, &style, "红色方块·茶盏", "prop", usage, "", "", None);
        assert!(!prompt.contains("3 列 × 2 行图集") && !prompt.contains("整图 384×256"), "{}", prompt);
        assert!(prompt.contains("只画 1 个完整独立的方块"), "{}", prompt);

        let mut file = read_library_file(&dir).unwrap().unwrap_or_default();
        file.assets.push(LibraryAsset {
            id: "block-red".into(),
            category: "prop".into(),
            name: "红色方块·茶盏".into(),
            source: "generated".into(),
            usage: "红色方块".into(),
            file: format!("{}/block-red.png", ASSET_PREVIEW_DIR_REL),
            confirmed: true,
            ..Default::default()
        });
        file.assets.push(LibraryAsset {
            id: "char-hero".into(),
            category: "character".into(),
            name: "主角".into(),
            source: "generated".into(),
            usage: "主角立绘".into(),
            file: format!("{}/char-hero.png", ASSET_PREVIEW_DIR_REL),
            confirmed: true,
            ..Default::default()
        });
        write_library_file(&dir, &mut file).unwrap();
        let designs = dir.join(".forge/ui/designs");
        fs::create_dir_all(&designs).unwrap();
        let bad = r#"<!doctype html><html><head><style>.bk{display:block;width:54px;height:54px;background-size:324% 324%;background-position:2.5% 2.5%}.bk.r{background-image:url(../../game-asset-previews/block-red.png)}</style></head><body><div class="bk r"></div></body></html>"#;
        fs::write(designs.join("bad.html"), bad).unwrap();
        let issues = validate_ui_design_assets(&dir);
        assert!(
            issues.iter().any(|s| s.contains("把单张非动画资产") && s.contains("background-size: 324%")),
            "单图被当图集裁切应被拦下: {:?}",
            issues
        );
        // 整张 contain 显示不应误报
        fs::remove_file(designs.join("bad.html")).unwrap();
        let good = r#"<!doctype html><html><head><style>.bk{display:block;width:54px;height:54px;background-size:contain;background-position:center;background-repeat:no-repeat}.bk.r{background-image:url(../../game-asset-previews/block-red.png)}</style></head><body><div class="bk r"></div></body></html>"#;
        fs::write(designs.join("good.html"), good).unwrap();
        let issues2 = validate_ui_design_assets(&dir);
        assert!(!issues2.iter().any(|s| s.contains("把单张非动画资产")), "{:?}", issues2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn template_asset_plan_is_marked_as_template_fallback() {
        let root = tmp_root();
        let dir = make_game_dir(&root, "template-plan-game");
        let plan = template_asset_plan(&dir).unwrap();
        assert_eq!(plan.source, "template");
        assert!(!plan.items.is_empty());
        assert!(plan.items.iter().any(|i| i.name.contains("主角")));
        let summary = crate::game_asset_plan::counts_summary(&plan);
        assert!(summary.contains("角色") && summary.contains("动画"), "{}", summary);
        let _ = fs::remove_dir_all(root);
    }

}
