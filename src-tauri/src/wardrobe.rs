//! 工具库 · 懒人电子衣柜（衣物照片自动拆解 + 分类归档 + AI 生图全身模特 + AI 试穿）。
//!
//! 思路来源：抖音 @NanXi《懒人电子衣柜制作教程答疑！！》——不用逐件平铺拍，直接把购物截图 / 穿搭照 /
//! 穿搭拼图丢进来，自动拆出多件单品、抠图、命名、分类、分颜色，挂进「我的衣柜」；再按天气 / 偏好自动搭配。
//! 试衣参考抖音 @阿海说AI 介绍的 OOTDiffusion 思路（一个人 + 一件衣服 = 这个人穿这件衣服）做了落地：
//!
//! 本模块负责后端（数据本机 `~/Documents/ForgeWardrobe/`，不删除用户原图、不外传）：
//! 1. 拆解：本机网关视觉模型（`cn:glm-5.3-flash` low / 失败回退 `cn:fast-model`）识别图里所有可穿戴单品
//!    （上衣 / 外套 / 连衣裙 / 裤子 / 半身裙 / 长裙 / 鞋子 / 包 / 配饰）并给出归一化 bbox；只走本机网关
//!    （127.0.0.1 / localhost），网关不可用时退回本地裁切（黑边 / 纯色背景检测）为「待分类」单品，不阻塞导入。
//! 2. 抠图归档：按 bbox 裁切 → 纯色底洪水填充抠图（`game_cutout::cutout_to_transparent` + 宽松兜底）→ 去透明边 →
//!    缩到 ≤512px 存 `items/<id>.png` + 160px 缩略图 `thumbs/<id>.png`；原图副本存 `sources/`。
//!    模特穿搭照 / 复杂实景背景（边框颜色不统一，或视觉模型判定 scene=model）里，逐件再走本机生图通道
//!    （`/v1/images/edits` `cn:hunyuan-image-alpha-edit`）把模特身上的衣服提取成纯白底平铺单品图再抠透明底
//!    （并发 ≤3 张，失败回退原图矩形裁切）；纯色底商品图 / 购物截图仍直接确定性抠图，不调用生图。
//! 3. 衣柜元数据 `wardrobe.json`：单品（名称 / 分类 / 颜色 / 风格 / 调色板 / 来源 / 收藏）、偏好档案（城市 / 身材 /
//!    不穿颜色 / 喜欢风格）、搭配反馈记录（喜欢 / 不太喜欢 / 今天穿了，供自动搭配参考）。
//! 4. 专属模特：调用应用「图像生成」通道（豆包 Seedream / 本机网关混元 `cn:hunyuan-image-alpha`）生成一张
//!    真实摄影棚全身照（正面站姿、浅灰背景、白色打底），存 `model/<variant>-r<rev>.png`；用完即缓存，换模特 rev+1。
//! 5. AI 试穿：把「模特全身照 + 所选单品图」作为多张参考图一起发给图生图（本机网关 `/v1/images/edits`
//!    `cn:hunyuan-image-alpha-edit`，豆包走 `/v1/images/generations` 的 `image` 数组），在提示词里逐件写清穿法
//!    （抹胸上缘在腋下、裤子腰线、开衫敞开套外面、项链在锁骨…），生成模特真实穿上这套衣服的全身照；
//!    结果按（模特版本 + 单品组合）缓存到 `tryon/<key>.png`，同一套再点秒出；生图结果右下角水印统一抹平。

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

include!("wardrobe_default_assets.rs");

pub const WORK_ROOT_FOLDER: &str = "ForgeWardrobe";
pub const WORK_MARKER: &str = "forge-wardrobe";
const META_REL: &str = "wardrobe.json";
const SOURCES_REL: &str = "sources";
const ITEMS_REL: &str = "items";
const THUMBS_REL: &str = "thumbs";
const TRASH_REL: &str = "trash";
const MODEL_REL: &str = "model";
const TRYON_REL: &str = "tryon";
const FAVORITES_REL: &str = "favorites";
const RECOLORED_REL: &str = "recolored";
/// 试穿结果缓存最多保留多少套（应用生成的缓存，超出的旧缓存文件会被清理）。
const MAX_TRYONS: usize = 24;
/// 生图通道每次返回的图片长边至少这么大，否则视为异常返回。
const MIN_GEN_EDGE: u32 = 256;

/// 视觉拆解模型（本机网关）：glm-5.3-flash 低思考快（约 3~5 秒 / 张）且懂中文服饰；失败回退 fast-model。
const VISION_MODEL_FAST: &str = "cn:glm-5.3-flash";
const VISION_MODEL_FALLBACK: &str = "cn:fast-model";
const ITEM_MAX_EDGE: u32 = 512;
const THUMB_MAX_EDGE: u32 = 160;
const MAX_ITEMS_PER_PHOTO: usize = 8;
const MAX_OUTFITS: usize = 60;
/// 模特穿搭照 AI 提取单品的最大并发数（本机网关实测可并行 2~3 路）。
const EXTRACT_CONCURRENCY: usize = 3;

pub const CATEGORIES: &[(&str, &str)] = &[
    ("top", "上衣"),
    ("outerwear", "外套"),
    ("dress", "连衣裙"),
    ("pants", "裤子"),
    ("skirt", "半身裙"),
    ("maxi", "长裙"),
    ("shoes", "鞋子"),
    ("bag", "包"),
    ("accessory", "配饰"),
    ("other", "其他"),
];

const VISION_PROMPT: &str = "你是电子衣柜的服装拆解助手。看这张图片（购物截图 / 商品平铺图 / 模特穿搭照 / 对镜自拍 / 街拍），找出图里所有可穿戴的衣物单品并分类。\n\
规则：\n\
1. 忽略手机、手、人物脸部、状态栏、黑边、品牌 logo、文字说明、价格按钮和重复的细节展示图；同一件衣服出现多次只保留最完整清晰的一处、只算一件。\n\
2. 模特身上穿着的衣物要逐件拆开列出：上衣、外套、连衣裙、裤子、半身裙、长裙、鞋子、包、配饰（一条穿搭里可以同时有 上衣 + 裤子 / 半身裙 / 长裙 + 鞋子 + 包 + 配饰）；脚上的鞋子不能漏（哪怕被裤脚 / 裙摆挡住一点，或是毛绒拖鞋 / 一脚蹬）；不要把整套穿搭当成一件。\n\
3. 分类：上衣 / 衬衫 / T恤 / 吊带 / 抹胸 / 针织衫 / 卫衣 → top；外套 / 开衫 / 夹克 / 大衣 / 西装 / 风衣 → outerwear；连衣裙（上身和裙摆连成一件、没有上下分开）→ dress；长裤 / 短裤 / 牛仔裤 / 阔腿裤 → pants；短裙 / 半身裙 / 百褶裙 / A字裙 / 包臀裙 → skirt；长裙 / 半身长裙 / 及踝长裙 / 拖地长裙（从腰部到脚踝、上衣是分开的另一件）→ maxi；运动鞋 / 靴子 / 高跟鞋 / 凉鞋 / 拖鞋 / 毛毛鞋 / 乐福鞋 → shoes；手提包 / 腋下包 / 背包 / 挎包 → bag；项链 / 手链 / 耳环 / 帽子 / 围巾 / 眼镜 / 手表 → accessory；其余 → other。长裙与连衣裙拿不准时，看上衣是否分开、腰部是否有分界：分开的就归 maxi。\n\
4. bbox 必须是 0~1 的归一化小数 [左x, 上y, 宽w, 高h]（相对整张图），不是像素、也不是 0~1000；紧贴这件衣物在模特身上的可见轮廓（含袖子 / 裙摆 / 鞋），不要把人物皮肤、头发、背景、文字算进去；被挡住一部分的按可见部分框。\n\
5. 最多列出 8 件最重要的单品；name 用「颜色+款式」（如 蓝灰色系带长袖上衣 / 米白色高腰长裙 / 白色毛毛乐福鞋）。\n\
只输出一个 JSON 对象，不要输出其它文字：\n\
{\"scene\":\"model|product|collage|screenshot\",\"items\":[{\"name\":\"不超过12字 颜色+款式\",\"category\":\"top|outerwear|dress|pants|skirt|maxi|shoes|bag|accessory|other\",\"color\":\"主色中文（黑/白/灰/米/粉/红/蓝/绿/棕/黄/紫/银/金/花色等）\",\"style\":[\"风格词\"],\"bbox\":[x,y,w,h],\"note\":\"不超过20字说明\"}]}\n\
scene：真人模特穿着 / 对镜自拍 / 街拍 = model；单件商品图 / 平铺图 = product；多件商品拼图 = collage；购物 App 截图 = screenshot。";

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub fn default_work_root() -> String {
    match home_dir() {
        Some(h) => h.join("Documents").join(WORK_ROOT_FOLDER).to_string_lossy().to_string(),
        None => std::env::temp_dir().join(WORK_ROOT_FOLDER).to_string_lossy().to_string(),
    }
}

fn now_str() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

fn clip_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    format!("{}…", t.chars().take(max).collect::<String>())
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn safe_stem(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if out.chars().last().map(|c| c != '-').unwrap_or(false) {
            out.push('-');
        }
        if out.chars().count() >= 32 {
            break;
        }
    }
    let t = out.trim_matches('-').to_string();
    if t.is_empty() { "item".to_string() } else { t }
}

// ---------------------------------------------------------------------------
// 数据结构
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct WardrobeItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub style: Vec<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub source_name: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub thumb: String,
    #[serde(default)]
    pub bbox: Vec<f64>,
    #[serde(default)]
    pub palette: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub auto: bool,
    /// 是否已成功抠成透明底（false = 复杂背景保留原图矩形，拼贴时按杂志剪报处理）
    #[serde(default)]
    pub cutout: bool,
    /// 是否由 AI 从模特穿搭照 / 复杂背景里提取成干净的白底平铺单品图
    #[serde(default)]
    pub extracted: bool,
    /// user（AI 解析导入）/ default（系统默认衣物）
    #[serde(default)]
    pub origin: String,
    /// 季节分组：春夏 / 春秋 / 秋冬 / 四季
    #[serde(default)]
    pub season: String,
    /// 用户手动调整过的主色 HEX（空 = 用 color 推导）
    #[serde(default)]
    pub color_hex: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WardrobeProfile {
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub avoid_colors: Vec<String>,
    #[serde(default)]
    pub styles: Vec<String>,
}

impl Default for WardrobeProfile {
    fn default() -> Self {
        WardrobeProfile {
            city: String::new(),
            body: String::new(),
            avoid_colors: Vec::new(),
            styles: Vec::new(),
        }
    }
}

/// 模特库条目（AI 生成的专属模特或用户上传的照片）。`revision` 全局递增且唯一，用来区分试穿缓存。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct WardrobeModel {
    /// 模特库里稳定的 id（默认取文件名去掉扩展名，如 `female-r1` / `upload-r3`）
    #[serde(default)]
    pub id: String,
    /// generated（AI 生成）/ uploaded（用户上传照片）
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub revision: u32,
    /// female / male / uploaded
    #[serde(default)]
    pub variant: String,
    /// 相对衣柜根目录的文件路径，例如 `model/female-r1.png`
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub prompt: String,
    /// 生成时填写的形象特征描述 / 上传原文件名
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

/// 「我的喜欢」里收藏的一张 AI 试穿成片（点喜欢时从 tryon/ 复制到 favorites/ 持久保存，不随试穿缓存淘汰丢失）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct WardrobeFavorite {
    /// 对应试穿缓存键（唯一）
    #[serde(default)]
    pub key: String,
    /// 相对衣柜根目录的文件路径，例如 `favorites/r3-top-pants.png`
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub item_ids: Vec<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub model_id: String,
    #[serde(default)]
    pub revision: u32,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub created_at: String,
}

/// 一套 AI 试穿结果（按 模特版本 + 单品组合 缓存）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct WardrobeTryon {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub item_ids: Vec<String>,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WardrobeMeta {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub marker: String,
    #[serde(default)]
    pub profile: WardrobeProfile,
    #[serde(default)]
    pub items: Vec<WardrobeItem>,
    #[serde(default)]
    pub outfits: Vec<Value>,
    #[serde(default)]
    pub model: WardrobeModel,
    /// 模特库（AI 生成的 + 用户上传的）；`model` 始终指向当前使用的那一条。
    #[serde(default)]
    pub models: Vec<WardrobeModel>,
    #[serde(default)]
    pub tryons: Vec<WardrobeTryon>,
    /// 我的喜欢：收藏的 AI 试穿成片
    #[serde(default)]
    pub favorites: Vec<WardrobeFavorite>,
    /// 系统默认衣物的主色覆盖（id → #rrggbb）
    #[serde(default)]
    pub default_colors: HashMap<String, String>,
    #[serde(default)]
    pub updated_at: String,
}

impl Default for WardrobeMeta {
    fn default() -> Self {
        WardrobeMeta {
            version: 1,
            marker: WORK_MARKER.to_string(),
            profile: WardrobeProfile::default(),
            items: Vec::new(),
            outfits: Vec::new(),
            model: WardrobeModel::default(),
            models: Vec::new(),
            tryons: Vec::new(),
            favorites: Vec::new(),
            default_colors: HashMap::new(),
            updated_at: String::new(),
        }
    }
}

fn ensure_root(root: &Path) -> Result<(), String> {
    for rel in ["", SOURCES_REL, ITEMS_REL, THUMBS_REL, TRASH_REL, MODEL_REL, TRYON_REL, FAVORITES_REL, RECOLORED_REL] {
        let dir = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
        fs::create_dir_all(&dir).map_err(|e| format!("创建衣柜目录失败（{}）：{}；请检查目录权限。", dir.display(), e))?;
    }
    Ok(())
}

fn model_default_id(m: &WardrobeModel) -> String {
    let stem = Path::new(m.file.trim())
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if !stem.is_empty() {
        return stem;
    }
    if m.revision > 0 {
        return format!("m-r{}", m.revision);
    }
    String::new()
}

fn normalize_model_entry(m: &mut WardrobeModel) {
    if m.id.trim().is_empty() {
        m.id = model_default_id(m);
    }
    if m.kind.trim().is_empty() {
        m.kind = "generated".to_string();
    }
    if m.variant.trim().is_empty() {
        m.variant = if m.kind == "uploaded" { "uploaded".to_string() } else { "female".to_string() };
    }
    m.description = clip_chars(m.description.trim(), 200);
}

/// 旧版本只有单个 `model` 字段：加载时迁移进 `models` 模特库，并保证 `model` 始终指向库里存在的一条。
fn sync_model_library(meta: &mut WardrobeMeta) {
    for m in meta.models.iter_mut() {
        normalize_model_entry(m);
    }
    let active_file = meta.model.file.trim().to_string();
    if !active_file.is_empty() && !meta.models.iter().any(|m| m.file.trim() == active_file) {
        let mut m = meta.model.clone();
        normalize_model_entry(&mut m);
        if m.id.is_empty() || meta.models.iter().any(|x| x.id == m.id) {
            m.id = format!("m-r{}", m.revision.max(meta.models.iter().map(|x| x.revision).max().unwrap_or(0) + 1));
        }
        meta.models.push(m);
    }
    if let Some(pos) = meta.models.iter().position(|m| !active_file.is_empty() && m.file.trim() == active_file) {
        meta.model = meta.models[pos].clone();
    } else if !meta.model.file.trim().is_empty() {
        normalize_model_entry(&mut meta.model);
    } else if let Some(last) = meta.models.iter().rev().find(|m| !m.file.trim().is_empty()).cloned() {
        meta.model = last;
    }
}

/// 下一个可用 revision：所有模特里最大 revision + 1（保证试穿缓存键不会串）。
fn next_model_revision(meta: &WardrobeMeta) -> u32 {
    let mut max_rev = meta.model.revision;
    for m in &meta.models {
        max_rev = max_rev.max(m.revision);
    }
    max_rev + 1
}

fn load_meta(root: &Path) -> Result<WardrobeMeta, String> {
    let path = root.join(META_REL);
    if !path.is_file() {
        return Ok(WardrobeMeta::default());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("读取衣柜数据失败（{}）：{}；请检查文件权限。", path.display(), e))?;
    let mut meta: WardrobeMeta = serde_json::from_str(&raw)
        .map_err(|e| format!("衣柜数据 wardrobe.json 格式损坏：{}；请从备份恢复或清空重试。", e))?;
    sync_model_library(&mut meta);
    Ok(meta)
}

fn save_meta(root: &Path, meta: &mut WardrobeMeta) -> Result<(), String> {
    ensure_root(root)?;
    sync_model_library(meta);
    meta.version = 1;
    meta.marker = WORK_MARKER.to_string();
    meta.updated_at = now_str();
    let path = root.join(META_REL);
    let text = serde_json::to_string_pretty(meta).map_err(|e| format!("序列化衣柜数据失败：{}", e))?;
    fs::write(&path, text).map_err(|e| format!("写入衣柜数据失败（{}）：{}；请检查磁盘空间。", path.display(), e))
}

/// 季节分组（系统默认衣物在 manifest 里已标好；用户导入的按品类 / 名称粗分）：春夏 / 春秋 / 秋冬 / 四季。
pub fn infer_season(category: &str, name: &str, style: &[String]) -> &'static str {
    let text = format!("{} {} {} {}", category, name, style.join(" "), name);
    let has = |kw: &[&str]| kw.iter().any(|k| text.contains(k));
    if has(&["衬衫", "马甲", "风衣", "西装", "开衫", "牛仔外套", "百褶", "包臀", "西裤", "阔腿", "丝巾", "高跟", "春秋"]) {
        return "春秋";
    }
    if has(&["卫衣", "毛衣", "针织衫", "羽绒", "棉服", "大衣", "围巾", "短靴", "靴", "冬"]) {
        return "秋冬";
    }
    if has(&["抹胸", "吊带", "短袖", "T恤", "雪纺", "短裤", "凉鞋", "一字肩", "碎花", "墨镜", "帽子", "A字", "夏"]) {
        return "春夏";
    }
    "四季"
}

static DEFAULT_ITEMS: std::sync::OnceLock<Vec<WardrobeItem>> = std::sync::OnceLock::new();

/// 内置「系统默认」衣物（真实商品实拍 / 平铺图，117 件；资源目录 resources/wardrobe-default/）。
pub fn default_items() -> &'static [WardrobeItem] {
    DEFAULT_ITEMS.get_or_init(|| {
        let v: Value = serde_json::from_str(include_str!("../resources/wardrobe-default/manifest.json")).unwrap_or(Value::Null);
        let mut out = Vec::new();
        for it in v.get("items").and_then(Value::as_array).cloned().unwrap_or_default() {
            let s = |k: &str| it.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let cat = normalize_category(&s("category")).to_string();
            let style: Vec<String> = it
                .get("style")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let season = {
                let ss = s("season");
                if ss.is_empty() { infer_season(&cat, &s("name"), &style).to_string() } else { ss }
            };
            out.push(WardrobeItem {
                id: s("id"),
                name: s("name"),
                category: cat,
                color: s("color"),
                style,
                note: s("note"),
                source: format!("default/{}", s("file")),
                source_name: s("sub"),
                file: s("file"),
                thumb: s("thumb"),
                auto: true,
                origin: "default".to_string(),
                season,
                ..Default::default()
            });
        }
        out
    })
}

fn asset_bytes(rel: &str) -> Option<&'static [u8]> {
    DEFAULT_ASSET_BYTES.iter().find(|(p, _)| *p == rel).map(|(_, b)| *b)
}

fn is_default_item(item: &WardrobeItem) -> bool {
    item.origin.trim() == "default"
}

fn mime_for_bytes(b: &[u8]) -> &'static str {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if b.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

fn normalize_hex_color(raw: &str) -> Option<String> {
    let h = raw.trim().trim_start_matches('#');
    if h.len() == 3 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut out = String::from("#");
        for c in h.chars() {
            out.push(c);
            out.push(c);
        }
        return Some(out.to_ascii_lowercase());
    }
    if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("#{}", h.to_ascii_lowercase()));
    }
    None
}

/// 系统默认衣物 + 用户调过的主色覆盖。
fn defaults_with_overrides(meta: &WardrobeMeta) -> Vec<WardrobeItem> {
    let mut list: Vec<WardrobeItem> = default_items().to_vec();
    if !meta.default_colors.is_empty() {
        for it in list.iter_mut() {
            if let Some(hex) = meta.default_colors.get(&it.id).and_then(|h| normalize_hex_color(h)) {
                if let Some((r, g, b)) = hex_to_rgb(&hex) {
                    it.color = color_name_from_rgb(r, g, b).to_string();
                }
                it.color_hex = hex;
            }
        }
    }
    list
}

/// 全部可试穿 / 可选单品：用户导入的 + 系统默认的（都带 origin / season）。
pub fn all_items_with_defaults(meta: &WardrobeMeta) -> Vec<WardrobeItem> {
    let mut out: Vec<WardrobeItem> = meta.items.clone();
    for it in out.iter_mut() {
        if it.origin.trim().is_empty() {
            it.origin = "user".to_string();
        }
    }
    out.extend(defaults_with_overrides(meta));
    out
}

pub fn normalize_category(raw: &str) -> &'static str {
    let t = raw.trim().to_lowercase();
    match t.as_str() {
        "top" | "上衣" | "衬衫" | "t恤" | "吊带" | "抹胸" | "内搭" | "针织衫" | "卫衣" | "背心" | "吊带背心" | "打底衫" | "毛衣" => return "top",
        "outerwear" | "外套" | "开衫" | "夹克" | "大衣" | "西装" | "风衣" | "披肩" | "羽绒服" | "马甲" => return "outerwear",
        "dress" | "连衣裙" | "长款连衣裙" | "吊带连衣裙" | "吊带长裙" | "衬衫裙" | "礼服" | "礼服裙" | "连体裙" => return "dress",
        "pants" | "裤子" | "裤" | "牛仔裤" | "阔腿裤" | "短裤" | "长裤" | "工装裤" | "直筒裤" => return "pants",
        "maxi" | "maxiskirt" | "maxi_skirt" | "maxi skirt" | "longskirt" | "long_skirt" | "长裙" | "半身长裙" | "长半身裙" | "长款半身裙" | "及踝裙" | "及踝长裙" | "拖地长裙" | "高腰长裙" => return "maxi",
        "skirt" | "半身裙" | "裙子" | "短裙" | "百褶裙" | "百褶短裙" | "a字裙" | "伞裙" | "包臀裙" | "鱼尾裙" | "牛仔裙" | "马面裙" | "半裙" | "半身短裙" | "蛋糕裙" | "工装裙" => return "skirt",
        "shoes" | "鞋" | "鞋子" | "运动鞋" | "靴子" | "高跟鞋" | "凉鞋" | "拖鞋" | "毛毛鞋" | "乐福鞋" | "单鞋" | "板鞋" | "帆布鞋" | "短靴" | "长靴" | "穆勒鞋" | "洞洞鞋" => return "shoes",
        "bag" | "包" | "包包" | "手提包" | "腋下包" | "背包" | "挎包" | "双肩包" | "斜挎包" | "单肩包" | "手拿包" | "水桶包" => return "bag",
        "accessory" | "配饰" | "首饰" | "项链" | "手链" | "耳环" | "耳钉" | "帽子" | "围巾" | "丝巾" | "手表" | "发饰" | "眼镜" | "墨镜" | "戒指" => return "accessory",
        _ => {}
    }
    for (id, label) in CATEGORIES {
        if t == *id || t == *label {
            return id;
        }
    }
    "other"
}

/// 从名称 / 备注里的关键词推断分类（视觉模型 category 给得含糊或漏填时兜底）。
fn infer_category_from_text(text: &str) -> Option<&'static str> {
    let t = text.to_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| t.contains(k));
    if has(&["连衣裙", "连体裙", "吊带裙", "吊带长裙", "衬衫裙", "礼服"]) {
        if has(&["半身"]) && !has(&["连衣裙"]) {
            return Some("maxi");
        }
        return Some("dress");
    }
    if has(&["长裙", "半身长裙", "长款半身裙", "及踝裙", "及踝长裙", "拖地长裙", "高腰长裙"]) {
        return Some("maxi");
    }
    if has(&["半身裙", "短裙", "百褶裙", "a字裙", "伞裙", "包臀裙", "鱼尾裙", "牛仔裙", "马面裙", "半裙", "裙子"]) {
        return Some("skirt");
    }
    if has(&["裤"]) {
        return Some("pants");
    }
    if has(&["高跟鞋", "运动鞋", "帆布鞋", "板鞋", "靴", "凉鞋", "拖鞋", "乐福鞋", "毛毛鞋", "穆勒鞋", "单鞋", "洞洞鞋", "鞋子"]) {
        return Some("shoes");
    }
    if has(&["项链", "手链", "手镯", "耳环", "耳钉", "帽子", "帽", "围巾", "丝巾", "手表", "发饰", "眼镜", "墨镜", "戒指", "配饰", "首饰"]) {
        return Some("accessory");
    }
    if has(&["双肩包", "背包", "腋下包", "手提包", "挎包", "手拿包", "水桶包", "包包", "包"]) {
        return Some("bag");
    }
    if has(&["外套", "开衫", "夹克", "大衣", "西装", "风衣", "羽绒服", "马甲"]) {
        return Some("outerwear");
    }
    if has(&["上衣", "衬衫", "t恤", "吊带", "抹胸", "背心", "针织", "卫衣", "毛衣", "打底"]) {
        return Some("top");
    }
    None
}

/// 按名称 / 备注细化分类：半身长裙归「长裙」而不是连衣裙；标错的长裙 / 连衣裙互相纠正。
fn refine_category(cat: &str, text: &str) -> Option<&'static str> {
    let t = text.to_lowercase();
    let has = |k: &str| t.contains(k);
    match cat {
        "skirt" if has("长裙") || has("及踝") || has("拖地") || has("过膝") || has("及地") || has("长款") => Some("maxi"),
        "dress" if (has("半身") || has("半裙")) && !has("连衣裙") => Some("maxi"),
        "maxi" if has("连衣裙") && !has("半身") => Some("dress"),
        "pants" if has("裙") && !has("裤") => Some(if has("长裙") { "maxi" } else { "skirt" }),
        _ => None,
    }
}

pub fn category_label(id: &str) -> &'static str {
    CATEGORIES.iter().find(|(c, _)| *c == id).map(|(_, l)| *l).unwrap_or("其他")
}

fn color_hex_for_name(name: &str) -> &'static str {
    let n = name.trim();
    if n.contains("黑") { "#2b2b33" }
    else if n.contains("白") || n.contains("米白") { "#f4f0e6" }
    else if n.contains("米") || n.contains("杏") || n.contains("卡其") || n.contains("驼") { "#e6d3b3" }
    else if n.contains("灰") { "#9a9aa5" }
    else if n.contains("银") { "#c8ccd6" }
    else if n.contains("金") { "#d9b45a" }
    else if n.contains("藏青") || n.contains("藏蓝") { "#26355c" }
    else if n.contains("牛仔") { "#6f93b8" }
    else if n.contains("蓝") { "#3d6fb8" }
    else if n.contains("粉") { "#f2a7b8" }
    else if n.contains("红") { "#d8394a" }
    else if n.contains("橙") || n.contains("橘") { "#e88a3a" }
    else if n.contains("黄") { "#eab93c" }
    else if n.contains("绿") || n.contains("军绿") || n.contains("橄榄") { "#5d8a5a" }
    else if n.contains("棕") || n.contains("咖啡") || n.contains("焦糖") { "#8a5a3c" }
    else if n.contains("紫") || n.contains("丁香") { "#9a7fc8" }
    else if n.contains("花") { "#e9c8b8" }
    else { "#b9a89a" }
}

/// 从 RGB 粗估中文主色名（本地兜底用）。
pub fn color_name_from_rgb(r: u8, g: u8, b: u8) -> &'static str {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) / 2.0;
    let d = max - min;
    let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-4) };
    if l < 0.16 {
        return "黑";
    }
    if s < 0.12 {
        if l > 0.86 { return "白"; }
        if l > 0.62 { return "灰"; }
        if l > 0.4 { return "灰"; }
        return "黑";
    }
    let mut h = if max == rf {
        60.0 * (((gf - bf) / d) % 6.0)
    } else if max == gf {
        60.0 * ((bf - rf) / d + 2.0)
    } else {
        60.0 * ((rf - gf) / d + 4.0)
    };
    if h < 0.0 { h += 360.0; }
    // 低饱和的暖色：米 / 棕
    if s < 0.3 && l > 0.62 && h >= 20.0 && h <= 60.0 {
        return "米";
    }
    if l < 0.36 && h >= 15.0 && h <= 50.0 {
        return "棕";
    }
    match h {
        h if h < 15.0 || h >= 335.0 => if l > 0.68 && s < 0.62 { "粉" } else { "红" },
        h if h < 40.0 => if l > 0.72 { "米" } else { "橙" },
        h if h < 68.0 => if s < 0.45 && l < 0.55 { "棕" } else { "黄" },
        h if h < 165.0 => "绿",
        h if h < 200.0 => "青",
        h if h < 255.0 => if l > 0.72 && s < 0.45 { "浅蓝" } else { "蓝" },
        h if h < 295.0 => "紫",
        _ => if l > 0.68 { "粉" } else { "红" },
    }
}

// ---------------------------------------------------------------------------
// 图片基础运算（裁切 / 缩放 / PNG 编解码 / 抠图 / 调色板）
// ---------------------------------------------------------------------------

fn decode_png_rgba(bytes: &[u8]) -> Result<crate::game_anim_demo::ImageRgba, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| format!("解析 PNG 失败：{}", e))?;
    let mut buf = vec![0u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("解码 PNG 失败：{}", e))?;
    let (w, h) = (info.width, info.height);
    let data = &buf[..info.buffer_size()];
    let px = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for c in data.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for c in data.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for &g in data {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return Err("不支持的 PNG 颜色类型".to_string()),
    };
    if px.len() != (w * h * 4) as usize {
        return Err("PNG 解码尺寸不匹配".to_string());
    }
    Ok(crate::game_anim_demo::ImageRgba { w, h, px })
}

fn encode_png_rgba(img: &crate::game_anim_demo::ImageRgba) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.w.max(1), img.h.max(1));
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| format!("编码 PNG 头失败：{}", e))?;
        w.write_image_data(&img.px).map_err(|e| format!("编码 PNG 数据失败：{}", e))?;
    }
    Ok(out)
}

fn clone_img(img: &crate::game_anim_demo::ImageRgba) -> crate::game_anim_demo::ImageRgba {
    crate::game_anim_demo::ImageRgba { w: img.w, h: img.h, px: img.px.clone() }
}

fn crop_rgba(img: &crate::game_anim_demo::ImageRgba, x: u32, y: u32, w: u32, h: u32) -> crate::game_anim_demo::ImageRgba {
    let x = x.min(img.w.saturating_sub(1));
    let y = y.min(img.h.saturating_sub(1));
    let w = w.max(1).min(img.w - x);
    let h = h.max(1).min(img.h - y);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (((y + row) * img.w + x) * 4) as usize;
        px.extend_from_slice(&img.px[start..start + (w * 4) as usize]);
    }
    crate::game_anim_demo::ImageRgba { w, h, px }
}

/// 盒式降采样（面积平均）缩放到目标尺寸；放大用双线性。
fn resize_rgba(img: &crate::game_anim_demo::ImageRgba, nw: u32, nh: u32) -> crate::game_anim_demo::ImageRgba {
    let nw = nw.max(1);
    let nh = nh.max(1);
    if nw == img.w && nh == img.h {
        return clone_img(img);
    }
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    let sx = img.w as f64 / nw as f64;
    let sy = img.h as f64 / nh as f64;
    if sx >= 1.0 && sy >= 1.0 {
        for oy in 0..nh {
            let y0 = (oy as f64 * sy).floor() as u32;
            let y1 = (((oy + 1) as f64 * sy).ceil() as u32).min(img.h).max(y0 + 1);
            for ox in 0..nw {
                let x0 = (ox as f64 * sx).floor() as u32;
                let x1 = (((ox + 1) as f64 * sx).ceil() as u32).min(img.w).max(x0 + 1);
                let mut acc = [0f64; 4];
                let mut wsum = 0f64;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = ((y * img.w + x) * 4) as usize;
                        let a = img.px[i + 3] as f64 / 255.0;
                        acc[0] += img.px[i] as f64 * a;
                        acc[1] += img.px[i + 1] as f64 * a;
                        acc[2] += img.px[i + 2] as f64 * a;
                        acc[3] += a;
                        wsum += 1.0;
                    }
                }
                let o = ((oy * nw + ox) * 4) as usize;
                if wsum > 0.0 && acc[3] > 0.0 {
                    out[o] = (acc[0] / acc[3]).round().clamp(0.0, 255.0) as u8;
                    out[o + 1] = (acc[1] / acc[3]).round().clamp(0.0, 255.0) as u8;
                    out[o + 2] = (acc[2] / acc[3]).round().clamp(0.0, 255.0) as u8;
                    out[o + 3] = ((acc[3] / wsum) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    } else {
        for oy in 0..nh {
            let fy = ((oy as f64 + 0.5) * sy - 0.5).clamp(0.0, (img.h - 1) as f64);
            let y0 = fy.floor() as u32;
            let y1 = (y0 + 1).min(img.h - 1);
            let wy = fy - y0 as f64;
            for ox in 0..nw {
                let fx = ((ox as f64 + 0.5) * sx - 0.5).clamp(0.0, (img.w - 1) as f64);
                let x0 = fx.floor() as u32;
                let x1 = (x0 + 1).min(img.w - 1);
                let wx = fx - x0 as f64;
                let o = ((oy * nw + ox) * 4) as usize;
                let idx = |x: u32, y: u32| ((y * img.w + x) * 4) as usize;
                let (i00, i10, i01, i11) = (idx(x0, y0), idx(x1, y0), idx(x0, y1), idx(x1, y1));
                for c in 0..4 {
                    let v00 = img.px[i00 + c] as f64;
                    let v10 = img.px[i10 + c] as f64;
                    let v01 = img.px[i01 + c] as f64;
                    let v11 = img.px[i11 + c] as f64;
                    let v = v00 * (1.0 - wx) * (1.0 - wy) + v10 * wx * (1.0 - wy) + v01 * (1.0 - wx) * wy + v11 * wx * wy;
                    out[o + c] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    crate::game_anim_demo::ImageRgba { w: nw, h: nh, px: out }
}

fn fit_within(img: &crate::game_anim_demo::ImageRgba, max_edge: u32) -> crate::game_anim_demo::ImageRgba {
    let m = img.w.max(img.h);
    if m <= max_edge || m == 0 {
        return clone_img(img);
    }
    let scale = max_edge as f64 / m as f64;
    resize_rgba(img, ((img.w as f64 * scale).round() as u32).max(1), ((img.h as f64 * scale).round() as u32).max(1))
}

/// 识别手机截图上下黑边：返回（亮度 > 46 的）最长连续内容带 [y0, y1)。
pub fn content_band(img: &crate::game_anim_demo::ImageRgba) -> (u32, u32) {
    let w = img.w as usize;
    let h = img.h as usize;
    if w < 8 || h < 8 || img.px.len() < w * h * 4 {
        return (0, img.h);
    }
    let step = (w / 48).max(1);
    let mut best = (0usize, 0usize);
    let mut start: Option<usize> = None;
    for y in 0..h {
        let mut sum = 0f64;
        let mut n = 0usize;
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            sum += 0.2126 * img.px[i] as f64 + 0.7152 * img.px[i + 1] as f64 + 0.0722 * img.px[i + 2] as f64;
            n += 1;
        }
        let bright = sum / n.max(1) as f64 > 46.0;
        if bright && start.is_none() {
            start = Some(y);
        }
        if (!bright || y + 1 == h) && start.is_some() {
            let s0 = start.unwrap();
            let e = if bright { y + 1 } else { y };
            if e - s0 > best.1 - best.0 {
                best = (s0, e);
            }
            start = None;
        }
    }
    if best.1.saturating_sub(best.0) * 5 > h {
        (best.0 as u32, best.1 as u32)
    } else {
        (0, img.h)
    }
}

/// 只保留主要前景连通块（去掉游离的文字 / logo / 杂点），避免白底商品图上的说明文字被带进单品。
fn keep_main_components(img: &crate::game_anim_demo::ImageRgba) -> crate::game_anim_demo::ImageRgba {
    let w = img.w as usize;
    let h = img.h as usize;
    let n = w * h;
    if n == 0 || img.px.len() < n * 4 {
        return clone_img(img);
    }
    let mut comp = vec![0u32; n];
    let mut cur = 0u32;
    let mut sizes: Vec<usize> = vec![0];
    let mut stack: Vec<usize> = Vec::new();
    for start in 0..n {
        if comp[start] != 0 || img.px[start * 4 + 3] <= 60 {
            continue;
        }
        cur += 1;
        let mut size = 0usize;
        comp[start] = cur;
        stack.push(start);
        while let Some(idx) = stack.pop() {
            size += 1;
            let x = idx % w;
            let y = idx / w;
            let mut push = |nx: usize, ny: usize, stack: &mut Vec<usize>, comp: &mut Vec<u32>| {
                let ni = ny * w + nx;
                if comp[ni] == 0 && img.px[ni * 4 + 3] > 60 {
                    comp[ni] = cur;
                    stack.push(ni);
                }
            };
            if x > 0 { push(x - 1, y, &mut stack, &mut comp); }
            if x + 1 < w { push(x + 1, y, &mut stack, &mut comp); }
            if y > 0 { push(x, y - 1, &mut stack, &mut comp); }
            if y + 1 < h { push(x, y + 1, &mut stack, &mut comp); }
        }
        sizes.push(size);
    }
    let biggest = sizes.iter().copied().max().unwrap_or(0);
    if biggest == 0 {
        return clone_img(img);
    }
    let min_keep = ((biggest as f64) * 0.06).max(140.0) as usize;
    let mut out = clone_img(img);
    for idx in 0..n {
        let c = comp[idx] as usize;
        if c > 0 && sizes.get(c).copied().unwrap_or(0) < min_keep {
            out.px[idx * 4 + 3] = 0;
        }
    }
    out
}

/// 边框 4px 的众数颜色（16 级量化）与占比：用于估计纯色底主背景色，也用于判断整张图是商品图还是实景 / 模特照。
fn border_background(img: &crate::game_anim_demo::ImageRgba) -> Option<(f64, [i32; 3])> {
    let w = img.w as usize;
    let h = img.h as usize;
    if w < 8 || h < 8 || img.px.len() < w * h * 4 {
        return None;
    }
    let mut bins: std::collections::HashMap<u32, (usize, [u64; 3])> = std::collections::HashMap::new();
    let mut add = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        let (r, g, b) = (img.px[i] as u64, img.px[i + 1] as u64, img.px[i + 2] as u64);
        let key = ((r / 24) << 8 | (g / 24) << 4 | (b / 24)) as u32;
        let e = bins.entry(key).or_insert((0, [0, 0, 0]));
        e.0 += 1;
        e.1[0] += r;
        e.1[1] += g;
        e.1[2] += b;
    };
    for y in 0..h {
        for x in 0..w {
            if x < 4 || y < 4 || x + 4 >= w || y + 4 >= h {
                add(x, y);
            }
        }
    }
    let total_border = bins.values().map(|v| v.0).sum::<usize>().max(1);
    let best = bins.values().max_by_key(|v| v.0)?;
    let ratio = best.0 as f64 / total_border as f64;
    let bg = [
        (best.1[0] as f64 / best.0 as f64).round() as i32,
        (best.1[1] as f64 / best.0 as f64).round() as i32,
        (best.1[2] as f64 / best.0 as f64).round() as i32,
    ];
    Some((ratio, bg))
}

/// 是否像实景 / 模特穿搭照（不是干净纯色底的商品图）：边框颜色不统一，且不是已透明的抠图素材。
pub fn photo_is_scene_like(img: &crate::game_anim_demo::ImageRgba) -> bool {
    let w = img.w as usize;
    let h = img.h as usize;
    if w < 8 || h < 8 || img.px.len() < w * h * 4 {
        return false;
    }
    let mut border_total = 0usize;
    let mut transparent = 0usize;
    for y in 0..h {
        for x in 0..w {
            if x < 4 || y < 4 || x + 4 >= w || y + 4 >= h {
                border_total += 1;
                if img.px[(y * w + x) * 4 + 3] < 16 {
                    transparent += 1;
                }
            }
        }
    }
    if border_total > 0 && transparent * 100 >= border_total * 30 {
        return false;
    }
    match border_background(img) {
        Some((ratio, _)) => ratio < 0.25,
        None => false,
    }
}

/// 衣柜专用抠图（色度感知洪水填充，专治「白/浅色衣物 + 米色商品图底」）：
/// 以边框 16 级量化众数为主背景色；背景判定同时要求「通道差小」且「红蓝色温差与背景接近」
/// （米色底 R-B 约 16，白色布料 R-B≈0 → 不会把白衣服当背景吃掉）；只从边框连通扩散，最后只保留主要前景连通块（丢掉说明文字 / logo）。
pub fn wardrobe_cutout(crop: &crate::game_anim_demo::ImageRgba) -> (crate::game_anim_demo::ImageRgba, bool) {
    cutout_impl(crop, false)
}

/// 白底平铺单品（AI 提取出的干净商品图）抠图：允许项链这类只占画面 1~4% 的细小配饰。
fn flatlay_cutout(crop: &crate::game_anim_demo::ImageRgba) -> Option<crate::game_anim_demo::ImageRgba> {
    let (cut, was) = cutout_impl(crop, true);
    if !was {
        return None;
    }
    Some(trim_alpha(&cut, 6))
}

fn cutout_impl(crop: &crate::game_anim_demo::ImageRgba, allow_sparse: bool) -> (crate::game_anim_demo::ImageRgba, bool) {
    let w = crop.w as usize;
    let h = crop.h as usize;
    if w < 8 || h < 8 || crop.px.len() < w * h * 4 {
        return (clone_img(crop), false);
    }
    let Some((ratio, bg)) = border_background(crop) else {
        return (clone_img(crop), false);
    };
    // 边框主色占比太低 → 复杂背景（模特照 / 实景），不做硬抠，保留矩形剪报
    if ratio < 0.25 {
        return (clone_img(crop), false);
    }
    let bg_rb = bg[0] - bg[2];
    let total = w * h;
    let mut px = crop.px.clone();
    let src_px = &crop.px;
    // 纹理度：与 ±5px 邻域的通道差最大值（背景纸面平滑、碎花 / 图案布面不平滑；避免碎花浅底被当背景漏抠）
    let win = 5usize;
    let mut tex = vec![0i32; total];
    for y in 0..h {
        let yu = y.saturating_sub(win);
        let yd = (y + win).min(h - 1);
        for x in 0..w {
            let xl = x.saturating_sub(win);
            let xr = (x + win).min(w - 1);
            let i = (y * w + x) * 4;
            let (r, g, b) = (src_px[i] as i32, src_px[i + 1] as i32, src_px[i + 2] as i32);
            let mut m = 0i32;
            for ni in [((y * w + xl) * 4), ((y * w + xr) * 4), ((yu * w + x) * 4), ((yd * w + x) * 4)] {
                let dd = (src_px[ni] as i32 - r).abs().max((src_px[ni + 1] as i32 - g).abs()).max((src_px[ni + 2] as i32 - b).abs());
                if dd > m { m = dd; }
            }
            tex[y * w + x] = m;
        }
    }
    let is_color_bg = |i: usize| -> bool {
        let r = src_px[i * 4] as i32;
        let g = src_px[i * 4 + 1] as i32;
        let b = src_px[i * 4 + 2] as i32;
        let d = (r - bg[0]).abs().max((g - bg[1]).abs()).max((b - bg[2]).abs());
        let rdiff = ((r - b) - bg_rb).abs();
        // 白底平铺单品图（AI 提取结果）额外把贴近白底的「平滑浅灰投影」当背景，避免留下一圈灰边；
        // 必须加纹理护栏（tex 小 = 平滑背景），否则白色毛绒衣物贴边的亮毛会被一起吃掉。
        (d <= 16 && rdiff <= 8) || d <= 4 || (allow_sparse && d <= 48 && rdiff <= 10 && tex[i] <= 16)
    };
    // 第一遍：按颜色从边框洪水填充（会留下紧贴衣物边缘的 5px 背景环 → 干净无毛边）
    let flood_from_border = |guarded: bool| -> (Vec<bool>, usize, usize) {
        let mut vis = vec![false; total];
        let mut st: Vec<usize> = Vec::new();
        for x in 0..w {
            for y in [0usize, h - 1] {
                let idx = y * w + x;
                if is_color_bg(idx) && (!guarded || tex[idx] <= 26) {
                    st.push(idx);
                }
            }
        }
        for y in 0..h {
            for x in [0usize, w - 1] {
                let idx = y * w + x;
                if is_color_bg(idx) && (!guarded || tex[idx] <= 26) {
                    st.push(idx);
                }
            }
        }
        let mut cnt = 0usize;
        let mut tex_cnt = 0usize;
        while let Some(idx) = st.pop() {
            if vis[idx] || !is_color_bg(idx) || (guarded && tex[idx] > 26) {
                continue;
            }
            vis[idx] = true;
            cnt += 1;
            if tex[idx] > 26 { tex_cnt += 1; }
            let x = idx % w;
            let y = idx / w;
            if x > 0 { st.push(idx - 1); }
            if x + 1 < w { st.push(idx + 1); }
            if y > 0 { st.push(idx - w); }
            if y + 1 < h { st.push(idx + w); }
        }
        (vis, cnt, tex_cnt)
    };
    // 先按颜色全量填充；若填充区域里「高纹理像素」占比过高（>16%），说明吃进了碎花 / 图案布面（漏抠），
    // 改走带纹理护栏的填充（宁留细边也不吃衣服）；否则用干净的第一遍结果（无背景毛边）。
    let (mut vis, mut removed, tex_cnt) = flood_from_border(false);
    let leak = removed > 0 && (tex_cnt as f64 / removed as f64) > 0.16;
    if leak {
        let (v2, c2, _t2) = flood_from_border(true);
        vis = v2;
        removed = c2;
    }
    let too_much_removed = if allow_sparse {
        total.saturating_sub(removed) < 1200
    } else {
        removed * 100 > total * 95
    };
    if removed * 100 < total * 4 || too_much_removed {
        return (clone_img(crop), false);
    }
    for idx in 0..total {
        if vis[idx] {
            px[idx * 4 + 3] = 0;
        }
    }
    // 边缘羽化（与背景相邻的前景按色差给半透明）
    let mut feather: Vec<(usize, u8)> = Vec::new();
    for idx in 0..total {
        if vis[idx] {
            continue;
        }
        let x = idx % w;
        let y = idx / w;
        let near = (x > 0 && vis[idx - 1])
            || (x + 1 < w && vis[idx + 1])
            || (y > 0 && vis[idx - w])
            || (y + 1 < h && vis[idx + w]);
        if !near {
            continue;
        }
        let r = px[idx * 4] as i32;
        let g = px[idx * 4 + 1] as i32;
        let b = px[idx * 4 + 2] as i32;
        let d = (r - bg[0]).abs().max((g - bg[1]).abs()).max((b - bg[2]).abs());
        let rdiff = ((r - b) - bg_rb).abs();
        if (d <= 40 || (allow_sparse && d <= 52)) && rdiff <= 14 {
            let k = ((d as f32 - 16.0) / 24.0).clamp(0.0, 1.0);
            let a = ((k * 255.0) as u8).max(60);
            feather.push((idx, a));
        }
    }
    for (idx, a) in feather {
        px[idx * 4 + 3] = px[idx * 4 + 3].min(a);
    }
    let cut = crate::game_anim_demo::ImageRgba { w: crop.w, h: crop.h, px };
    let kept = keep_main_components(&cut);
    (kept, true)
}

fn trim_alpha(img: &crate::game_anim_demo::ImageRgba, pad: u32) -> crate::game_anim_demo::ImageRgba {
    let w = img.w;
    let h = img.h;
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            let a = img.px[((y * w + x) * 4 + 3) as usize];
            if a > 18 {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !any {
        return clone_img(img);
    }
    min_x = min_x.saturating_sub(pad);
    min_y = min_y.saturating_sub(pad);
    max_x = (max_x + pad).min(w - 1);
    max_y = (max_y + pad).min(h - 1);
    crop_rgba(img, min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)
}

/// 主色板（最多 n 个，十六进制）；只统计不透明像素。
fn dominant_palette(img: &crate::game_anim_demo::ImageRgba, n: usize) -> Vec<String> {
    let mut bins: std::collections::HashMap<u32, (usize, [u64; 3])> = std::collections::HashMap::new();
    let total = (img.w * img.h) as usize;
    let step = if total > 60_000 { 2 } else { 1 };
    for y in (0..img.h).step_by(step) {
        for x in (0..img.w).step_by(step) {
            let i = ((y * img.w + x) * 4) as usize;
            if i + 3 >= img.px.len() || img.px[i + 3] < 128 {
                continue;
            }
            let (r, g, b) = (img.px[i] as u64, img.px[i + 1] as u64, img.px[i + 2] as u64);
            let key = ((r / 40) << 8 | (g / 40) << 4 | (b / 40)) as u32;
            let e = bins.entry(key).or_insert((0, [0, 0, 0]));
            e.0 += 1;
            e.1[0] += r;
            e.1[1] += g;
            e.1[2] += b;
        }
    }
    let mut list: Vec<(usize, [u64; 3])> = bins.into_values().collect();
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list.into_iter()
        .take(n)
        .map(|(cnt, sum)| {
            let r = (sum[0] / cnt.max(1) as u64) as u8;
            let g = (sum[1] / cnt.max(1) as u64) as u8;
            let b = (sum[2] / cnt.max(1) as u64) as u8;
            format!("#{:02x}{:02x}{:02x}", r, g, b)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 视觉拆解（本机网关）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct DetectedItem {
    pub name: String,
    pub category: String,
    pub color: String,
    pub style: Vec<String>,
    pub note: String,
    pub bbox: [f64; 4],
}

fn is_local_gateway(base_url: &str) -> bool {
    let l = base_url.to_ascii_lowercase();
    l.contains("127.0.0.1") || l.contains("localhost") || l.contains("0.0.0.0")
}

pub fn vision_available(cfg: Option<&crate::config::Config>) -> bool {
    match cfg.and_then(crate::game_asset_library::doubao_config_from) {
        Some(c) => !c.api_key.trim().is_empty() && is_local_gateway(&c.base_url),
        None => false,
    }
}

pub fn vision_status(cfg: Option<&crate::config::Config>) -> Value {
    let ok = vision_available(cfg);
    json!({
        "available": ok,
        "model": VISION_MODEL_FAST,
        "note": if ok {
            "本机网关视觉拆解已就绪（照片会自动拆出多件单品并分类抠图；只走本机 127.0.0.1，不上传外网）"
        } else {
            "没有检测到本机视觉网关：导入时退回本地裁切（同一张图只裁 1 件并标为「其他」，可手动改分类）"
        }
    })
}

fn data_url_for_source(path: &Path, img: &crate::game_anim_demo::ImageRgba) -> Option<String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "",
    };
    if !mime.is_empty() {
        if let Ok(bytes) = fs::read(path) {
            if bytes.len() <= 2_500_000 {
                return Some(format!("data:{};base64,{}", mime, B64.encode(bytes)));
            }
        }
    }
    let small = fit_within(img, 1024);
    encode_png_rgba(&small).ok().map(|b| format!("data:image/png;base64,{}", B64.encode(b)))
}

fn gateway_chat(cfg: &crate::game_asset_library::DoubaoConfig, model: &str, effort: Option<&str>, max_tokens: u32, data_url: &str) -> Option<String> {
    let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(120)).build().ok()?;
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let mut payload = json!({
        "model": model,
        "temperature": 0,
        "max_tokens": max_tokens,
        "messages": [{"role": "user", "content": [
            {"type": "text", "text": VISION_PROMPT},
            {"type": "image_url", "image_url": {"url": data_url}}
        ]}]
    });
    if let Some(e) = effort {
        payload["reasoning_effort"] = json!(e);
    }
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
    let v: Value = serde_json::from_str(&text).ok()?;
    let c = v.pointer("/choices/0/message/content").and_then(|x| x.as_str()).unwrap_or("");
    if c.trim().is_empty() {
        None
    } else {
        Some(c.to_string())
    }
}

/// 从模型输出里抽 JSON 对象（兼容 ```json 围栏与前后解释文字）。
pub fn pick_json_object(raw: &str) -> Option<Value> {
    let t = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        if v.is_object() {
            return Some(v);
        }
    }
    let start = t.find('{')?;
    let end = t.rfind('}')?;
    if end <= start {
        return None;
    }
    let slice = &t[start..=end];
    if let Ok(v) = serde_json::from_str::<Value>(slice) {
        if v.is_object() {
            return Some(v);
        }
    }
    // 去除 ``` 围栏再试
    let cleaned: String = t.chars().filter(|c| *c != '`').collect();
    let s2 = cleaned.find('{')?;
    let e2 = cleaned.rfind('}')?;
    if e2 <= s2 {
        return None;
    }
    serde_json::from_str::<Value>(&cleaned[s2..=e2]).ok().filter(|v| v.is_object())
}

fn clip_json_str(v: Option<&Value>, max: usize) -> String {
    match v {
        Some(Value::String(s)) => clip_chars(&normalize_ws(s), max),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// 归一化 bbox：兼容 0~1 小数与 0~1000 整数；保证在画面内且宽高有效。
pub fn normalize_bbox(raw: &[f64]) -> Option<[f64; 4]> {
    if raw.len() != 4 || raw.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let (mut x, mut y, mut w, mut h) = (raw[0], raw[1], raw[2], raw[3]);
    let max_abs = raw.iter().fold(0f64, |a, b| a.max(b.abs()));
    if max_abs > 1.5 {
        x /= 1000.0;
        y /= 1000.0;
        w /= 1000.0;
        h /= 1000.0;
    }
    if max_abs > 1.5 && w <= 0.02 && h <= 0.02 {
        // 可能是像素坐标（例如 1320×2120）：按常见截图宽度猜测后归一化不靠谱，直接判无效
        return None;
    }
    if w < 0.0 || h < 0.0 {
        return None;
    }
    let (x0, y0) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    if x0 >= 0.995 || y0 >= 0.995 {
        return None;
    }
    let x1 = (x0 + w).clamp(0.0, 1.0);
    let y1 = (y0 + h).clamp(0.0, 1.0);
    let (w2, h2) = (x1 - x0, y1 - y0);
    if w2 < 0.025 || h2 < 0.012 {
        return None;
    }
    Some([x0, y0, w2, h2])
}

fn bbox_iou(a: [f64; 4], b: [f64; 4]) -> f64 {
    let ax2 = a[0] + a[2];
    let ay2 = a[1] + a[3];
    let bx2 = b[0] + b[2];
    let by2 = b[1] + b[3];
    let ix = (ax2.min(bx2) - a[0].max(b[0])).max(0.0);
    let iy = (ay2.min(by2) - a[1].max(b[1])).max(0.0);
    let inter = ix * iy;
    let union = a[2] * a[3] + b[2] * b[3] - inter;
    if union <= 1e-9 { 0.0 } else { inter / union }
}

/// 解析视觉模型的 items JSON 并做去重 / 清洗。
pub fn parse_detected_items(v: &Value) -> Vec<DetectedItem> {
    let arr = v.get("items").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let mut out: Vec<DetectedItem> = Vec::new();
    for it in arr {
        let raw_bbox: Vec<f64> = it
            .get("bbox")
            .and_then(|b| b.as_array())
            .map(|a| a.iter().filter_map(|n| n.as_f64()).collect())
            .unwrap_or_default();
        let Some(bbox) = normalize_bbox(&raw_bbox) else { continue };
        let mut category = normalize_category(it.get("category").and_then(|c| c.as_str()).unwrap_or("")).to_string();
        let name = {
            let n = clip_json_str(it.get("name"), 22);
            if n.is_empty() { format!("{}单品", category_label(&category)) } else { n }
        };
        let color = {
            let c = clip_json_str(it.get("color"), 10);
            if c.is_empty() { "未知".to_string() } else { c }
        };
        let style: Vec<String> = it
            .get("style")
            .and_then(|s| s.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).map(|x| clip_chars(x, 8)).filter(|x| !x.is_empty()).take(4).collect())
            .unwrap_or_default();
        let note = clip_json_str(it.get("note"), 36);
        // 用名称 / 备注进一步校准分类：标成半身裙的长裙归「长裙」，标成连衣裙的半身长裙也归「长裙」
        let hay = format!("{} {}", name, note);
        let fixed = if category == "other" {
            infer_category_from_text(&hay).map(str::to_string)
        } else {
            refine_category(&category, &hay).map(str::to_string)
        };
        if let Some(c) = fixed {
            category = c;
        }
        // 去重：同分类且高度重叠 → 保留面积更大的
        if let Some(existing) = out.iter_mut().find(|e| e.category == category && bbox_iou(e.bbox, bbox) > 0.55) {
            let area_new = bbox[2] * bbox[3];
            let area_old = existing.bbox[2] * existing.bbox[3];
            if area_new > area_old {
                *existing = DetectedItem { name, category, color, style, note, bbox };
            }
            continue;
        }
        if out.len() >= MAX_ITEMS_PER_PHOTO {
            break;
        }
        out.push(DetectedItem { name, category, color, style, note, bbox });
    }
    out
}

fn vision_detect(cfg: &crate::game_asset_library::DoubaoConfig, data_url: &str) -> Option<(Vec<DetectedItem>, bool)> {
    // 1) 快模型低思考；2) 回退 fast-model 高 token
    let attempts: [(&str, Option<&str>, u32); 2] = [
        (VISION_MODEL_FAST, Some("low"), 4000),
        (VISION_MODEL_FALLBACK, None, 16000),
    ];
    for (model, effort, max_tokens) in attempts {
        if let Some(text) = gateway_chat(cfg, model, effort, max_tokens, data_url) {
            if let Some(v) = pick_json_object(&text) {
                let items = parse_detected_items(&v);
                if !items.is_empty() {
                    return Some((items, scene_is_model_like(&v)));
                }
            }
        }
    }
    None
}

/// 视觉结果里的 scene 是否表示「真人模特穿着 / 对镜自拍 / 街拍」（这类照片要逐件 AI 提取衣服）。
pub fn scene_is_model_like(v: &Value) -> bool {
    let s = v.get("scene").and_then(|x| x.as_str()).unwrap_or("").trim().to_lowercase();
    if s.is_empty() {
        return false;
    }
    s.contains("model") || s.contains("wear") || s.contains("person") || s.contains("outfit")
        || s.contains("模特") || s.contains("穿搭") || s.contains("上身") || s.contains("自拍") || s.contains("街拍")
}

/// AI 提取单品的提示词：把模特身上 / 复杂背景里的那件衣服单独提取成纯白底平铺商品图。
pub fn garment_extract_prompt(det: &DetectedItem) -> String {
    let raw_cat = det.category.as_str();
    let cat = if raw_cat == "skirt" || raw_cat == "maxi" {
        let hay = format!("{} {}", det.name, det.note);
        match refine_category(raw_cat, &hay) {
            Some(c) => c,
            None => normalize_category(raw_cat),
        }
    } else {
        normalize_category(raw_cat)
    };
    let noun = match cat {
        "top" => "上衣",
        "outerwear" => "外套",
        "dress" => "连衣裙",
        "pants" => "裤子",
        "skirt" => "半身裙",
        "maxi" => "半身长裙（长裙）",
        "shoes" => "鞋子",
        "bag" => "包",
        "accessory" => "配饰",
        _ => "单品",
    };
    let name = det.name.trim();
    let label = if name.is_empty() { format!("这件{}", noun) } else { format!("「{}」这件{}", name, noun) };
    let kind_hint = match cat {
        "top" | "outerwear" | "dress" => "只保留这一件衣服，不要保留人物身体、皮肤、头发、手或其他衣物。",
        "pants" => "只保留这一条裤子（两条裤腿完整），不要保留人物、上衣、鞋子或其他衣物。",
        "skirt" => "这是半身裙（从腰部到裙摆的半身裙，不是连衣裙）：只保留这一条裙子，不要生成上半身或上衣，不要保留人物、鞋子或其他衣物。",
        "maxi" => "这是半身长裙（从腰部到脚踝的半身长裙，不是连衣裙）：只保留这一条长裙，不要生成上半身、上衣或连衣裙，不要保留人物、鞋子或其他衣物。",
        "shoes" => "只保留这一双鞋（左右两只都完整保留），不要保留人物的脚、袜子、腿或其他衣物。",
        "bag" => "只保留这个包，不要保留人物、衣服和背景。",
        "accessory" => "只保留这一件配饰，不要保留人物、衣服和背景。",
        _ => "只保留这一件单品，不要保留人物、其他衣物和背景。",
    };
    format!(
        "请从这张穿搭照片里，把模特身上 / 画面里的{label}单独提取出来：{kind_hint}\
把这一件单品完整、端正地平铺放在纯白色背景（#FFFFFF）正中央，正面平拍电商商品图，单品的颜色、材质、花纹、领型、袖子、腰带、扣子、版型和细节与原图完全一致，边缘清晰完整、四周留出白色边距不要贴边裁切。\
画面里只能有这一件单品，不要人物、不要模特、不要其他衣物、不要房间或街景背景、不要拼接图、不要文字、不要水印、不要 logo。"
    )
}

/// 本地兜底：跳过手机截图黑边，估计纯色背景，框出主体作为「待分类」单品。
pub fn heuristic_bbox(img: &crate::game_anim_demo::ImageRgba) -> Option<[f64; 4]> {
    let w = img.w as usize;
    let h = img.h as usize;
    if w < 16 || h < 16 || img.px.len() < w * h * 4 {
        return None;
    }
    let row_lum = |y: usize| -> f64 {
        let mut s = 0f64;
        let step = (w / 48).max(1);
        let mut n = 0usize;
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            s += 0.2126 * img.px[i] as f64 + 0.7152 * img.px[i + 1] as f64 + 0.0722 * img.px[i + 2] as f64;
            n += 1;
        }
        s / n.max(1) as f64
    };
    // 找最长的亮内容带（跳过黑色状态栏 / 底部黑边）
    let mut best = (0usize, 0usize);
    let mut start: Option<usize> = None;
    for y in 0..h {
        let bright = row_lum(y) > 46.0;
        if bright && start.is_none() {
            start = Some(y);
        }
        if (!bright || y + 1 == h) && start.is_some() {
            let s = start.unwrap();
            let e = if bright { y + 1 } else { y };
            if e - s > best.1 - best.0 {
                best = (s, e);
            }
            start = None;
        }
    }
    let (y0, y1) = if best.1.saturating_sub(best.0) * 5 > h {
        best
    } else {
        (0, h)
    };
    if y1 <= y0 + 8 {
        return None;
    }
    // 估计内容区域四角 / 边框背景色（中位数）
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    let mut push = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        rs.push(img.px[i]);
        gs.push(img.px[i + 1]);
        bs.push(img.px[i + 2]);
    };
    let dx = (w / 20).max(1);
    for k in 0..20 {
        let x = (k * dx).min(w - 1);
        push(x, y0 + 2);
        push(x, y1 - 3);
    }
    let dy = ((y1 - y0) / 20).max(1);
    for k in 0..20 {
        let y = (y0 + k * dy).min(y1 - 1);
        push(2, y);
        push(w - 3, y);
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let bg = [rs[rs.len() / 2], gs[gs.len() / 2], bs[bs.len() / 2]];
    let mut min_x = w;
    let mut max_x = 0usize;
    let mut min_y = y1;
    let mut max_y = y0;
    let step = ((w * (y1 - y0)) / 60_000).max(1).min(6);
    let mut any = false;
    for y in (y0..y1).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            let d = (img.px[i] as i32 - bg[0] as i32).abs().max((img.px[i + 1] as i32 - bg[1] as i32).abs()).max((img.px[i + 2] as i32 - bg[2] as i32).abs());
            if d > 38 {
                any = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if !any {
        return None;
    }
    let pad = ((max_x - min_x).max(max_y - min_y) as f64 * 0.02).ceil() as usize + 4;
    let bx0 = min_x.saturating_sub(pad).max(0);
    let by0 = min_y.saturating_sub(pad).max(y0);
    let bx1 = (max_x + pad).min(w - 1);
    let by1 = (max_y + pad).min(y1 - 1);
    let area = ((bx1 - bx0) * (by1 - by0)) as f64 / (w * h) as f64;
    if area < 0.012 || area > 0.9 || bx1 <= bx0 + 8 || by1 <= by0 + 8 {
        return None;
    }
    Some([bx0 as f64 / w as f64, by0 as f64 / h as f64, (bx1 - bx0) as f64 / w as f64, (by1 - by0) as f64 / h as f64])
}

// ---------------------------------------------------------------------------
// 归档 / 状态 / 偏好 / 反馈
// ---------------------------------------------------------------------------

fn item_summary(item: &WardrobeItem, root: &Path) -> Value {
    // 系统默认衣物 117 张图不进状态（避免每次状态请求都塞几 MB 缩略图）：前端按需走 /api/thumb 或命令加载
    let preview = if is_default_item(item) {
        String::new()
    } else {
        recolored_thumb_bytes(root, &item.id)
            .or_else(|| fs::read(root.join(&item.thumb)).ok())
            .map(|b| format!("data:image/png;base64,{}", B64.encode(b)))
            .unwrap_or_default()
    };
    let mut v = serde_json::to_value(item).unwrap_or_else(|_| json!({}));
    if let Some(obj) = v.as_object_mut() {
        let color_hex = if !item.color_hex.trim().is_empty() {
            item.color_hex.trim().to_string()
        } else {
            color_hex_for_name(&item.color).to_string()
        };
        let season = if item.season.trim().is_empty() {
            infer_season(&item.category, &item.name, &item.style).to_string()
        } else {
            item.season.clone()
        };
        let origin = if item.origin.trim().is_empty() { "user".to_string() } else { item.origin.clone() };
        obj.insert("preview".to_string(), json!(preview));
        obj.insert("categoryLabel".to_string(), json!(category_label(&item.category)));
        obj.insert("colorHex".to_string(), json!(color_hex));
        obj.insert("season".to_string(), json!(season));
        obj.insert("origin".to_string(), json!(origin));
    }
    v
}

fn model_summary(root: &Path, m: &WardrobeModel) -> Value {
    let exists = !m.file.trim().is_empty() && root.join(&m.file).is_file();
    json!({
        "exists": exists,
        "id": m.id,
        "kind": if m.kind.trim().is_empty() { "generated" } else { m.kind.as_str() },
        "description": m.description,
        "revision": m.revision,
        "variant": if m.variant.trim().is_empty() { "female" } else { m.variant.as_str() },
        "createdAt": m.created_at,
        "width": m.width,
        "height": m.height,
    })
}

fn favorite_summary(root: &Path, f: &WardrobeFavorite) -> Value {
    let exists = !f.file.trim().is_empty() && root.join(&f.file).is_file();
    json!({
        "key": f.key,
        "title": f.title,
        "itemIds": f.item_ids,
        "pinned": f.pinned,
        "revision": f.revision,
        "modelId": f.model_id,
        "createdAt": f.created_at,
        "exists": exists,
    })
}

/// 「我的喜欢」列表：置顶在前，其余按收藏时间倒序。
fn favorites_summary(root: &Path, meta: &WardrobeMeta) -> Vec<Value> {
    let mut list: Vec<&WardrobeFavorite> = meta.favorites.iter().filter(|f| !f.key.trim().is_empty()).collect();
    list.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.created_at.cmp(&a.created_at)));
    list.into_iter().map(|f| favorite_summary(root, f)).collect()
}

/// 模特库列表（最新在前；`active` 标记当前使用的模特）。
fn models_summary(root: &Path, meta: &WardrobeMeta) -> Vec<Value> {
    let active_file = meta.model.file.trim();
    let mut list: Vec<&WardrobeModel> = meta.models.iter().filter(|m| !m.file.trim().is_empty()).collect();
    list.sort_by(|a, b| b.revision.cmp(&a.revision).then_with(|| a.id.cmp(&b.id)));
    list.into_iter()
        .map(|m| {
            let mut v = model_summary(root, m);
            if let Some(o) = v.as_object_mut() {
                o.insert("active".to_string(), json!(!active_file.is_empty() && m.file.trim() == active_file));
            }
            v
        })
        .collect()
}

fn state_from_meta(root: &Path, meta: &WardrobeMeta) -> Value {
    let all = all_items_with_defaults(meta);
    let items: Vec<Value> = all.iter().map(|it| item_summary(it, root)).collect();
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for it in &all {
        *counts.entry(if it.category.is_empty() { "other".to_string() } else { it.category.clone() }).or_insert(0) += 1;
    }
    let tryons: Vec<Value> = meta
        .tryons
        .iter()
        .filter(|t| !t.file.trim().is_empty() && root.join(&t.file).is_file())
        .map(|t| json!({
            "key": t.key,
            "itemIds": t.item_ids,
            "title": t.title,
            "createdAt": t.created_at,
        }))
        .collect();
    json!({
        "workRoot": root.to_string_lossy().to_string(),
        "items": items,
        "profile": meta.profile,
        "outfits": meta.outfits,
        "model": model_summary(root, &meta.model),
        "models": models_summary(root, meta),
        "tryons": tryons,
        "favorites": favorites_summary(root, meta),
        "hanfu": crate::wardrobe_hanfu::manifest_json(),
        "stats": { "total": all.len(), "byCategory": counts },
        "updatedAt": meta.updated_at,
    })
}

/// 衣柜状态（含单品缩略图 data URL、偏好、搭配反馈）。
pub fn state_in(root: &Path) -> Result<Value, String> {
    ensure_root(root)?;
    let meta = load_meta(root)?;
    Ok(state_from_meta(root, &meta))
}

pub fn normalize_tags(v: Option<&Value>, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let push_one = |raw: &str, out: &mut Vec<String>| {
        for part in raw.split(|c| c == ',' || c == '，' || c == '、' || c == ';' || c == '；' || c == ',' || c == '/' || c == '|') {
            let t = clip_chars(&normalize_ws(part), 10);
            if !t.is_empty() && !out.contains(&t) && out.len() < max {
                out.push(t);
            }
        }
    };
    match v {
        Some(Value::Array(a)) => {
            for x in a {
                if let Some(s) = x.as_str() {
                    push_one(s, &mut out);
                }
            }
        }
        Some(Value::String(s)) => push_one(s, &mut out),
        _ => {}
    }
    out
}

pub fn normalize_profile(v: &Value) -> WardrobeProfile {
    WardrobeProfile {
        city: clip_json_str(v.get("city"), 16),
        body: clip_json_str(v.get("body"), 60),
        avoid_colors: normalize_tags(v.get("avoidColors"), 10),
        styles: normalize_tags(v.get("styles"), 10),
    }
}

pub fn save_profile_in(root: &Path, profile: &Value) -> Result<Value, String> {
    ensure_root(root)?;
    let mut meta = load_meta(root)?;
    meta.profile = normalize_profile(profile);
    save_meta(root, &mut meta)?;
    Ok(state_from_meta(root, &meta))
}

/// 记录搭配反馈（like 喜欢 / dislike 不太喜欢 / worn 今天穿了），供自动搭配参考。
pub fn record_outfit_in(root: &Path, outfit: &Value, kind: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let kind = match kind.trim() {
        "dislike" => "dislike",
        "worn" => "worn",
        "like" => "like",
        _ => return Err("反馈类型只能是 like（喜欢）/ dislike（不太喜欢）/ worn（今天穿了）。".to_string()),
    };
    let title = clip_json_str(outfit.get("title"), 60);
    let reason = clip_json_str(outfit.get("reason"), 240);
    let mut item_ids: Vec<String> = Vec::new();
    if let Some(arr) = outfit.get("itemIds").and_then(|v| v.as_array()) {
        for x in arr {
            if let Some(s) = x.as_str() {
                if !s.trim().is_empty() && item_ids.len() < 8 {
                    item_ids.push(s.trim().to_string());
                }
            }
        }
    }
    let mut meta = load_meta(root)?;
    meta.outfits.push(json!({
        "at": now_str(),
        "kind": kind,
        "title": title,
        "reason": reason,
        "itemIds": item_ids,
    }));
    if meta.outfits.len() > MAX_OUTFITS {
        let drop = meta.outfits.len() - MAX_OUTFITS;
        meta.outfits.drain(0..drop);
    }
    save_meta(root, &mut meta)?;
    Ok(json!({ "ok": true, "kind": kind, "count": meta.outfits.len() }))
}

pub fn update_item_in(root: &Path, id: &str, patch: &Value) -> Result<Value, String> {
    ensure_root(root)?;
    let mut meta = load_meta(root)?;
    let id = id.trim();
    if default_items().iter().any(|i| i.id == id) {
        return Err("系统默认衣物是内置素材：不能改分类 / 名称 / 收藏或移出，只能在图片下方调整主色。".to_string());
    }
    let Some(item) = meta.items.iter_mut().find(|i| i.id == id) else {
        return Err("找不到这件单品：它可能已被移出衣柜，请刷新衣柜后重试。".to_string());
    };
    if let Some(name) = patch.get("name").and_then(|x| x.as_str()) {
        let n = clip_chars(&normalize_ws(name), 24);
        if !n.is_empty() {
            item.name = n;
        }
    }
    if let Some(cat) = patch.get("category").and_then(|x| x.as_str()) {
        item.category = normalize_category(cat).to_string();
    }
    if let Some(color) = patch.get("color").and_then(|x| x.as_str()) {
        let c = clip_chars(&normalize_ws(color), 10);
        if !c.is_empty() {
            item.color = c;
        }
    }
    if let Some(fav) = patch.get("favorite").and_then(|x| x.as_bool()) {
        item.favorite = fav;
    }
    let out_item = item.clone();
    save_meta(root, &mut meta)?;
    Ok(json!({ "ok": true, "item": item_summary(&out_item, root) }))
}

/// 移出衣柜：只把本工具生成的单品透明 PNG / 缩略图移到 `trash/`（原图副本 sources/ 保留，不删除用户文件）。
pub fn remove_item_in(root: &Path, id: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let mut meta = load_meta(root)?;
    let id = id.trim();
    if default_items().iter().any(|i| i.id == id) {
        return Err("系统默认衣物是内置素材，不能移出衣柜（只可调整主色）。".to_string());
    }
    let Some(pos) = meta.items.iter().position(|i| i.id == id) else {
        return Err("找不到这件单品：它可能已被移出衣柜，请刷新后重试。".to_string());
    };
    let item = meta.items.remove(pos);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let trash_dir = root.join(TRASH_REL).join(format!("{}-{}", id, stamp));
    let _ = fs::create_dir_all(&trash_dir);
    let recolor_full = recolor_file_rel(&item.id);
    let recolor_thumb = recolor_thumb_rel(&item.id);
    for rel in [&item.file, &item.thumb, &recolor_full, &recolor_thumb] {
        if rel.trim().is_empty() {
            continue;
        }
        let src = root.join(rel);
        if src.is_file() {
            if let Some(name) = src.file_name() {
                let _ = fs::rename(&src, trash_dir.join(name));
            }
        }
    }
    // 含这件单品的 AI 试穿缓存（应用生成的缓存图）一并失效清理
    let mut evicted: Vec<String> = Vec::new();
    meta.tryons.retain(|t| {
        let hit = t.item_ids.iter().any(|x| x == id);
        if hit {
            evicted.push(t.file.clone());
        }
        !hit
    });
    for rel in evicted {
        if !rel.trim().is_empty() {
            let p = root.join(&rel);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
    }
    save_meta(root, &mut meta)?;
    Ok(json!({ "ok": true, "removed": id, "total": meta.items.len() }))
}

/// 读取单件单品的透明 PNG（data URL，前端试衣拼贴用；结果由前端缓存）。
fn find_any_item(root: &Path, id: &str) -> Result<(WardrobeMeta, WardrobeItem), String> {
    let meta = load_meta(root)?;
    let want = id.trim();
    if let Some(it) = meta.items.iter().find(|i| i.id == want).cloned() {
        return Ok((meta, it));
    }
    if let Some(it) = defaults_with_overrides(&meta).into_iter().find(|i| i.id == want) {
        return Ok((meta, it));
    }
    Err("找不到这件单品：请刷新衣柜后重试。".to_string())
}

pub fn item_png_in(root: &Path, id: &str) -> Result<Value, String> {
    let (_meta, item) = find_any_item(root, id)?;
    let bytes: Vec<u8> = if let Some(b) = recolored_image_bytes(root, &item.id) {
        b
    } else if is_default_item(&item) {
        asset_bytes(&item.file).ok_or_else(|| format!("系统默认衣物「{}」的资源缺失：请重新安装 / 更新 Forge。", item.name))?.to_vec()
    } else {
        fs::read(root.join(&item.file))
            .map_err(|e| format!("读取单品图片失败（{}）：{}；请重新导入这张图片。", item.file, e))?
    };
    let mime = mime_for_bytes(&bytes);
    Ok(json!({
        "ok": true,
        "id": item.id,
        "mime": mime,
        "dataUrl": format!("data:{};base64,{}", mime, B64.encode(&bytes)),
    }))
}

/// 单品缩略图字节（系统默认读内置缩略图；用户生成为 thumbs/<id>.png）→ (bytes, mime)。
pub fn item_thumb_bytes(root: &Path, id: &str) -> Result<(Vec<u8>, &'static str), String> {
    let (_meta, item) = find_any_item(root, id)?;
    if let Some(b) = recolored_thumb_bytes(root, &item.id) {
        return Ok((b, "image/png"));
    }
    if is_default_item(&item) {
        let b = asset_bytes(&item.thumb).ok_or_else(|| format!("系统默认衣物「{}」的缩略图缺失。", item.name))?;
        return Ok((b.to_vec(), mime_for_bytes(b)));
    }
    let b = fs::read(root.join(&item.thumb))
        .map_err(|e| format!("读取单品缩略图失败（{}）：{}；请重新导入这张图片。", item.thumb, e))?;
    let m = mime_for_bytes(&b);
    Ok((b, m))
}

/// 单品缩略图 data URL（桌面端懒加载缩略图用）。
pub fn item_thumb_json(root: &Path, id: &str) -> Result<Value, String> {
    let (bytes, mime) = item_thumb_bytes(root, id)?;
    Ok(json!({
        "ok": true,
        "id": id.trim(),
        "mime": mime,
        "dataUrl": format!("data:{};base64,{}", mime, B64.encode(bytes)),
    }))
}

/// 单品大图字节（点击放大 / 详情预览用，jpg / png / webp）→ (bytes, mime)。
pub fn item_image_bytes(root: &Path, id: &str) -> Result<(Vec<u8>, &'static str), String> {
    let (_meta, item) = find_any_item(root, id)?;
    if let Some(b) = recolored_image_bytes(root, &item.id) {
        return Ok((b, "image/png"));
    }
    if is_default_item(&item) {
        let b = asset_bytes(&item.file).ok_or_else(|| format!("系统默认衣物「{}」的图片缺失。", item.name))?;
        return Ok((b.to_vec(), mime_for_bytes(b)));
    }
    let b = fs::read(root.join(&item.file))
        .map_err(|e| format!("读取单品图片失败（{}）：{}；请重新导入这张图片。", item.file, e))?;
    let m = mime_for_bytes(&b);
    Ok((b, m))
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-4);
    let mut h = if max == rf {
        60.0 * (((gf - bf) / d) % 6.0)
    } else if max == gf {
        60.0 * ((bf - rf) / d + 2.0)
    } else {
        60.0 * ((rf - gf) / d + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }
    (h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let hh = (((h % 360.0) + 360.0) % 360.0) / 60.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((hh % 2.0) - 1.0).abs());
    let (r1, g1, b1) = match hh as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    (to(r1), to(g1), to(b1))
}

fn border_median_rgb(img: &crate::game_anim_demo::ImageRgba) -> (i32, i32, i32) {
    let w = img.w as usize;
    let h = img.h as usize;
    let mut rs: Vec<u8> = Vec::new();
    let mut gs: Vec<u8> = Vec::new();
    let mut bs: Vec<u8> = Vec::new();
    let step_x = (w / 96).max(1);
    let step_y = (h / 96).max(1);
    let mut push = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        rs.push(img.px[i]);
        gs.push(img.px[i + 1]);
        bs.push(img.px[i + 2]);
    };
    for x in (0..w).step_by(step_x) {
        push(x, 0);
        push(x, h - 1);
    }
    for y in (0..h).step_by(step_y) {
        push(0, y);
        push(w - 1, y);
    }
    let med = |v: &mut Vec<u8>| -> i32 {
        v.sort_unstable();
        if v.is_empty() { 255 } else { v[v.len() / 2] as i32 }
    };
    (med(&mut rs), med(&mut gs), med(&mut bs))
}

/// 从图像边框按「接近背景色」洪水填充，返回 `!背景`（前景衣物）蒙版。
fn flood_foreground_mask(img: &crate::game_anim_demo::ImageRgba, bg: (i32, i32, i32), tol: i32) -> Vec<bool> {
    let w = img.w as usize;
    let h = img.h as usize;
    let total = w * h;
    let mut visited = vec![false; total];
    let bgish = |idx: usize| -> bool {
        let i = idx * 4;
        (img.px[i] as i32 - bg.0).abs().max((img.px[i + 1] as i32 - bg.1).abs()).max((img.px[i + 2] as i32 - bg.2).abs()) <= tol
    };
    let mut stack: Vec<usize> = Vec::new();
    for x in 0..w {
        stack.push(x);
        stack.push((h - 1) * w + x);
    }
    for y in 1..h.saturating_sub(1) {
        stack.push(y * w);
        stack.push(y * w + w - 1);
    }
    while let Some(idx) = stack.pop() {
        if visited[idx] || !bgish(idx) {
            continue;
        }
        visited[idx] = true;
        let x = idx % w;
        let y = idx / w;
        if x > 0 { stack.push(idx - 1); }
        if x + 1 < w { stack.push(idx + 1); }
        if y > 0 { stack.push(idx - w); }
        if y + 1 < h { stack.push(idx + w); }
    }
    (0..total).map(|i| !visited[i]).collect()
}

/// 前景（衣物）蒙版：已有透明的图（用户导入抠图 / AI 提取白底图）用 alpha；不透明商品图从边框洪水填充去掉纯色背景。
fn garment_mask(img: &crate::game_anim_demo::ImageRgba) -> Vec<bool> {
    let total = (img.w * img.h) as usize;
    let mut has_alpha = false;
    for i in 0..total {
        if img.px[i * 4 + 3] < 250 {
            has_alpha = true;
            break;
        }
    }
    if has_alpha {
        return (0..total).map(|i| img.px[i * 4 + 3] > 24).collect();
    }
    let bg = border_median_rgb(img);
    let mut best: Vec<bool> = Vec::new();
    let mut best_score = f32::MAX;
    for tol in [14i32, 20, 10, 28] {
        let m = flood_foreground_mask(img, bg, tol);
        let frac = m.iter().filter(|b| **b).count() as f32 / total.max(1) as f32;
        if (0.02..=0.92).contains(&frac) {
            return m;
        }
        // 不在合理区间时记下离合理区间最近的，最后兜底用
        let score = if frac < 0.02 { 0.02 - frac } else { frac - 0.92 };
        if score < best_score {
            best_score = score;
            best = m;
        }
    }
    best
}

/// 很亮且几乎无彩度（背景白 / 浅灰投影 / 吊牌 / 白印花）：颜色偏深或偏彩的衣物改色时跳过，避免把背景阴影染色。
fn is_light_neutral_pixel(rgb: &[u8]) -> bool {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let l = (mx + mn) / 2.0;
    l > 0.72 && (mx - mn) < 0.14
}

/// 立即给衣服改色：保留原图明暗细节，把前景衣物像素改到目标主色（HSL 目标色相 / 饱和度 + 原图亮度细节），背景不动。
/// 原图主色偏深 / 偏彩时，前景里的高亮中性色（白底投影、吊牌、白色印花等）保留原色不染，只改主色。
pub fn recolor_garment(
    img: &crate::game_anim_demo::ImageRgba,
    color_hex: &str,
) -> Result<crate::game_anim_demo::ImageRgba, String> {
    let (tr, tg, tb) = hex_to_rgb(color_hex).ok_or_else(|| "颜色格式不对：请用取色器重新选一个颜色。".to_string())?;
    let (th, ts, tl) = rgb_to_hsl(tr, tg, tb);
    let total = (img.w * img.h) as usize;
    if img.px.len() < total * 4 || total == 0 {
        return Err("这件单品的图片无法改色（图片数据异常）：请重新导入这张图片。".to_string());
    }
    let mask = garment_mask(img);
    let px = |i: usize, c: usize| img.px[i * 4 + c] as f32 / 255.0;
    let luma = |i: usize| -> f32 { 0.2126 * px(i, 0) + 0.7152 * px(i, 1) + 0.0722 * px(i, 2) };
    let mut mask_lumas: Vec<f32> = Vec::new();
    for (i, keep) in mask.iter().enumerate() {
        if *keep && img.px[i * 4 + 3] > 0 {
            mask_lumas.push(luma(i));
        }
    }
    if mask_lumas.len() < 16 {
        return Err("没有识别到可改色的衣物区域：请换一张背景干净的单品图再试。".to_string());
    }
    mask_lumas.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = mask_lumas[mask_lumas.len() / 2];
    // 原图是深色 / 彩色主色时，浅色中性像素（背景投影 / 吊牌 / 白印花）不染
    let skip_light_neutral = median < 0.7;
    let mut ys: Vec<f32> = Vec::with_capacity(mask_lumas.len());
    for (i, keep) in mask.iter().enumerate() {
        if !*keep || img.px[i * 4 + 3] == 0 {
            continue;
        }
        if skip_light_neutral && is_light_neutral_pixel(&img.px[i * 4..i * 4 + 3]) {
            continue;
        }
        ys.push(luma(i));
    }
    if ys.len() < 16 {
        return Err("没有识别到可改色的衣物区域：请换一张背景干净的单品图再试。".to_string());
    }
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p_lo = ys[ys.len() * 10 / 100];
    let p_hi = ys[ys.len() * 90 / 100];
    let p_mid = (p_lo + p_hi) / 2.0;
    // 明暗跨度设下限：低对比原图（白 T 恤等）不把 JPEG 噪点放大成满身纹理；均匀色块 t=0.5 落在目标色上
    let range = (p_hi - p_lo).max(0.24);
    // 白 / 黑 / 灰目标对比稍强；彩色目标取适中明暗跨度，中位亮度落在目标色上
    let span = if tl < 0.3 || tl > 0.78 { 0.5 } else { 0.42 };
    let mut out = clone_img(img);
    for (i, keep) in mask.iter().enumerate() {
        if !*keep || img.px[i * 4 + 3] == 0 {
            continue;
        }
        if skip_light_neutral && is_light_neutral_pixel(&img.px[i * 4..i * 4 + 3]) {
            continue;
        }
        let y = luma(i);
        let t = (0.5 + (y - p_mid) / range).clamp(0.0, 1.0);
        let l = (tl + (t - 0.5) * span).clamp(0.03, 0.97);
        let (r, g, b) = hsl_to_rgb(th, ts, l);
        let o = i * 4;
        out.px[o] = r;
        out.px[o + 1] = g;
        out.px[o + 2] = b;
    }
    Ok(out)
}

fn recolor_file_rel(id: &str) -> String {
    format!("{}/{}.png", RECOLORED_REL, id)
}

fn recolor_thumb_rel(id: &str) -> String {
    format!("{}/thumbs/{}.png", RECOLORED_REL, id)
}

fn recolored_image_bytes(root: &Path, id: &str) -> Option<Vec<u8>> {
    let p = root.join(recolor_file_rel(id));
    if p.is_file() { fs::read(&p).ok() } else { None }
}

fn recolored_thumb_bytes(root: &Path, id: &str) -> Option<Vec<u8>> {
    let p = root.join(recolor_thumb_rel(id));
    if p.is_file() { fs::read(&p).ok() } else { None }
}

fn write_recolor_files(root: &Path, id: &str, img: &crate::game_anim_demo::ImageRgba) -> Result<(), String> {
    let full_rel = recolor_file_rel(id);
    let thumb_rel = recolor_thumb_rel(id);
    let thumb_path = root.join(&thumb_rel);
    if let Some(dir) = thumb_path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("创建改色缓存目录失败（{}）：{}；请检查磁盘空间。", dir.display(), e))?;
    }
    let png = encode_png_rgba(img)?;
    fs::write(root.join(&full_rel), &png).map_err(|e| format!("保存改色图片失败（{}）：{}；请检查磁盘空间。", full_rel, e))?;
    let thumb = fit_within(img, 420);
    let tpng = encode_png_rgba(&thumb)?;
    fs::write(&thumb_path, &tpng).map_err(|e| format!("保存改色缩略图失败（{}）：{}；请检查磁盘空间。", thumb_rel, e))?;
    Ok(())
}

/// 调整单品主色并**立即改色图片**（只改主色，不改背景）：
/// 系统默认衣物写 default_colors 覆盖；用户导入衣物写 item.color / color_hex；改色图存 recolored/<id>.png（+ 缩略图），
/// 并清理含这件单品的 AI 试穿缓存（下次试穿按新颜色重新生成）。
pub fn set_item_color_in(root: &Path, id: &str, color_hex: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let some_hex = normalize_hex_color(color_hex).ok_or_else(|| "颜色格式不对：请用 #RRGGBB（例如 #c23b2c）或取色器选一个颜色。".to_string())?;
    let (r, g, b) = hex_to_rgb(&some_hex).ok_or_else(|| "颜色格式不对：请用取色器重新选一个颜色。".to_string())?;
    let color_name = color_name_from_rgb(r, g, b).to_string();
    let id = id.trim();
    let mut meta = load_meta(root)?;
    let target: Option<WardrobeItem> = meta
        .items
        .iter()
        .find(|i| i.id == id)
        .cloned()
        .or_else(|| defaults_with_overrides(&meta).into_iter().find(|i| i.id == id));
    let Some(item) = target else {
        return Err("找不到这件单品：请刷新衣柜后重试。".to_string());
    };
    let is_def = is_default_item(&item);
    // 从原图（默认内置字节 / 用户 items/<file>）解码再改色：重复调色不会越改越糊
    let orig_bytes: Vec<u8> = if is_def {
        asset_bytes(&item.file)
            .ok_or_else(|| format!("系统默认衣物「{}」的图片缺失：请重新安装 / 更新 Forge。", item.name))?
            .to_vec()
    } else {
        fs::read(root.join(&item.file))
            .map_err(|e| format!("读取单品图片失败（{}）：{}；请重新导入这张图片。", item.file, e))?
    };
    let orig_img = decode_user_image(&orig_bytes)?;
    let recolored = recolor_garment(&orig_img, &some_hex)?;
    write_recolor_files(root, id, &recolored)?;
    if is_def {
        meta.default_colors.insert(id.to_string(), some_hex.clone());
    } else if let Some(it) = meta.items.iter_mut().find(|i| i.id == id) {
        it.color = color_name;
        it.color_hex = some_hex.clone();
    }
    // 改色后旧的 AI 试穿成片不再对：含这件单品的缓存全部失效清理
    let mut evicted: Vec<String> = Vec::new();
    meta.tryons.retain(|t| {
        let hit = t.item_ids.iter().any(|x| x == id);
        if hit {
            evicted.push(t.file.clone());
        }
        !hit
    });
    for rel in evicted {
        if !rel.trim().is_empty() {
            let p = root.join(&rel);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
    }
    save_meta(root, &mut meta)?;
    let out = if is_def {
        defaults_with_overrides(&meta).into_iter().find(|i| i.id == id)
    } else {
        meta.items.iter().find(|i| i.id == id).cloned()
    };
    Ok(json!({
        "ok": true,
        "origin": if is_def { "default" } else { "user" },
        "recolored": true,
        "item": out.map(|i| item_summary(&i, root)),
    }))
}

// ---------------------------------------------------------------------------
// 导入一张照片（拆解 → 抠图 → 归档）
// ---------------------------------------------------------------------------

fn make_id() -> String {
    format!("w-{}", &uuid::Uuid::new_v4().simple().to_string()[..10])
}

fn save_item_files(root: &Path, id: &str, img: &crate::game_anim_demo::ImageRgba) -> Result<(String, String, Vec<String>), String> {
    let main = fit_within(img, ITEM_MAX_EDGE);
    let file_rel = format!("{}/{}.png", ITEMS_REL, id);
    let thumb_rel = format!("{}/{}.png", THUMBS_REL, id);
    let png = encode_png_rgba(&main)?;
    fs::write(root.join(&file_rel), &png)
        .map_err(|e| format!("保存单品透明图失败（{}）：{}；请检查磁盘空间。", file_rel, e))?;
    let thumb = fit_within(&main, THUMB_MAX_EDGE);
    let tpng = encode_png_rgba(&thumb)?;
    fs::write(root.join(&thumb_rel), &tpng)
        .map_err(|e| format!("保存单品缩略图失败（{}）：{}；请检查磁盘空间。", thumb_rel, e))?;
    let palette = dominant_palette(&main, 3);
    Ok((file_rel, thumb_rel, palette))
}

/// 按视觉 bbox 计算裁切范围（含最小边长 / 安全外扩 / 手机截图黑边收口），返回 (x, y, w, h)。
fn crop_bounds_for_det(det: &DetectedItem, img: &crate::game_anim_demo::ImageRgba, band_y0: u32, band_y1: u32) -> (u32, u32, u32, u32) {
    let w = img.w as f64;
    let h = img.h as f64;
    let bx = det.bbox[0];
    let by = det.bbox[1];
    let bw = det.bbox[2];
    let bh = det.bbox[3];
    let mut x0 = (bx * w).floor() as i64;
    let mut y0 = ((by * h).floor() as i64).max(band_y0 as i64);
    let mut x1 = ((bx + bw) * w).ceil() as i64;
    let mut y1 = (((by + bh) * h).ceil() as i64).min(band_y1 as i64);
    // 至少 56px 边长（避免项链 / 耳环这类小配饰裁出来只有几十像素）
    let min_side = 56i64;
    if x1 - x0 < min_side {
        let cx = (x0 + x1) / 2;
        x0 = cx - min_side / 2;
        x1 = x0 + min_side;
    }
    if y1 - y0 < min_side {
        let cy = (y0 + y1) / 2;
        y0 = cy - min_side / 2;
        y1 = y0 + min_side;
    }
    // 2% 安全外扩
    let pad_x = (((x1 - x0) as f64) * 0.02).ceil() as i64 + 2;
    let pad_y = (((y1 - y0) as f64) * 0.02).ceil() as i64 + 2;
    x0 -= pad_x;
    y0 -= pad_y;
    x1 += pad_x;
    y1 += pad_y;
    let x0c = x0.clamp(0, img.w as i64 - 1) as u32;
    let y0c = y0.clamp(0, img.h as i64 - 1) as u32;
    let x1c = x1.clamp(1, img.w as i64) as u32;
    let y1c = y1.clamp(1, img.h as i64) as u32;
    (x0c, y0c, x1c.saturating_sub(x0c).max(1), y1c.saturating_sub(y0c).max(1))
}

/// 用本机生图通道把裁出来的衣物区域提取成干净的白底平铺单品图，再抠成透明底。
/// 失败返回原因，由调用方回退原图裁切（不阻塞导入）。
fn extract_garment_ai(
    gcfg: &crate::game_asset_library::DoubaoConfig,
    crop: &crate::game_anim_demo::ImageRgba,
    det: &DetectedItem,
) -> Result<crate::game_anim_demo::ImageRgba, String> {
    let src = fit_within(crop, 1024);
    let png = encode_png_rgba(&src)?;
    let data_url = format!("data:image/png;base64,{}", B64.encode(&png));
    let prompt = garment_extract_prompt(det);
    let bytes = image_api_call(gcfg, &prompt, &[data_url], "1024x1024")?;
    let mut out = decode_image_bytes(&bytes)?;
    clean_watermark(&mut out);
    // 注意：项链等细小配饰在整张 1024 白底图里像素很少，不能用 image_looks_blank（整图方差）判空；
    // 改由白底抠图判断——纯白空白图会因抠掉 >99.9% 像素、剩余不足 1200px 而失败。
    let cut = flatlay_cutout(&out).ok_or_else(|| "AI 提取结果无法去掉白底".to_string())?;
    if cut.w < 48 || cut.h < 48 {
        return Err("AI 提取结果过小".to_string());
    }
    Ok(cut)
}

/// 模特穿搭照 / 复杂背景的单品并发提取（最多 3 路）；结果顺序与传入一致。
fn extract_garments_parallel(
    gcfg: &crate::game_asset_library::DoubaoConfig,
    crops: &[crate::game_anim_demo::ImageRgba],
    dets: &[DetectedItem],
) -> Vec<Result<crate::game_anim_demo::ImageRgba, String>> {
    let n = crops.len().min(dets.len());
    if n == 0 {
        return Vec::new();
    }
    let collected: std::sync::Mutex<Vec<(usize, Result<crate::game_anim_demo::ImageRgba, String>)>> = std::sync::Mutex::new(Vec::new());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..n.min(EXTRACT_CONCURRENCY) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if i >= n {
                    break;
                }
                let r = extract_garment_ai(gcfg, &crops[i], &dets[i]);
                if let Ok(mut guard) = collected.lock() {
                    guard.push((i, r));
                }
            });
        }
    });
    let list = collected.into_inner().unwrap_or_default();
    let mut out: Vec<Option<Result<crate::game_anim_demo::ImageRgba, String>>> = (0..n).map(|_| None).collect();
    for (i, r) in list {
        out[i] = Some(r);
    }
    out.into_iter().map(|o| o.unwrap_or_else(|| Err("AI 提取被中断".to_string()))).collect()
}

/// 导入一张图片：视觉拆解（失败回退本地裁切）→ 抠图归档到衣柜。
/// 模特穿搭照 / 实景复杂背景：逐件用本机生图通道 AI 提取成白底平铺单品图再抠透明底（失败回退原图裁切）。
/// 只走本机网关识别与提取（127.0.0.1），不上传外网；原图复制到 `sources/`，不改动用户原文件。
pub fn import_photo_in(root: &Path, cfg: Option<&crate::config::Config>, src_path: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let src = PathBuf::from(src_path.trim());
    if src_path.trim().is_empty() || !src.is_file() {
        return Err(format!("图片不存在或无法读取：{}；请确认文件还在后重新选择。", src_path));
    }
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
        return Err(format!("不支持的图片格式「{}」：请选择 jpg / png / webp 图片。", ext));
    }
    let img = crate::game_anim_demo::decode_any(&src)
        .map_err(|e| format!("图片解码失败（{}）：{}；请确认图片完整后重试。", src.file_name().and_then(|n| n.to_str()).unwrap_or(src_path), e))?;
    // 原图副本存 sources/（重名自动加序号，不覆盖）
    let orig_name = src.file_name().and_then(|n| n.to_str()).unwrap_or("photo").to_string();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let stem = safe_stem(Path::new(&orig_name).file_stem().and_then(|s| s.to_str()).unwrap_or("photo"));
    let mut src_rel = format!("{}/{}-{}.{}", SOURCES_REL, stamp, stem, ext);
    let mut bump = 2;
    while root.join(&src_rel).exists() {
        src_rel = format!("{}/{}-{}-{}.{}", SOURCES_REL, stamp, stem, bump, ext);
        bump += 1;
    }
    if let Some(parent) = root.join(&src_rel).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::copy(&src, root.join(&src_rel));

    // 拆解：优先本机网关视觉模型；不可用 / 无结果 → 本地裁切兜底
    let mut warnings: Vec<String> = Vec::new();
    let mut detected: Vec<DetectedItem> = Vec::new();
    let mut used_vision = false;
    let mut vision_scene_model = false;
    if let Some(gcfg) = cfg.and_then(crate::game_asset_library::doubao_config_from) {
        if !gcfg.api_key.trim().is_empty() && is_local_gateway(&gcfg.base_url) {
            if let Some(url) = data_url_for_source(&src, &img) {
                if let Some((items, scene_model)) = vision_detect(&gcfg, &url) {
                    detected = items;
                    used_vision = true;
                    vision_scene_model = scene_model;
                }
            }
        }
    }
    if detected.is_empty() {
        warnings.push("本机视觉拆解不可用或没有识别到明确单品，已按画面主体裁切为「其他」分类，可手动改分类。".to_string());
        let bbox = heuristic_bbox(&img).unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let raw_name = Path::new(&orig_name).file_stem().and_then(|s| s.to_str()).unwrap_or("衣物");
        let short = if raw_name.len() > 10 && raw_name.chars().all(|c| c.is_ascii_hexdigit() || c == '-' || c == '_') {
            "待命名单品".to_string()
        } else {
            clip_chars(&normalize_ws(raw_name), 10)
        };
        detected.push(DetectedItem {
            name: short,
            category: "other".to_string(),
            color: "待识别".to_string(),
            style: Vec::new(),
            note: String::new(),
            bbox,
        });
    }

    // 按 bbox 裁出每件单品区域（模特穿搭照还会逐件 AI 提取成白底平铺图）
    let (band_y0, band_y1) = content_band(&img);
    let bounds: Vec<(u32, u32, u32, u32)> = detected.iter().map(|d| crop_bounds_for_det(d, &img, band_y0, band_y1)).collect();
    let crops: Vec<crate::game_anim_demo::ImageRgba> = bounds
        .iter()
        .map(|&(x, y, w, h)| crop_rgba(&img, x, y, w, h))
        .collect();
    let scene_like = used_vision && (vision_scene_model || photo_is_scene_like(&img));
    let extract_cfg = if scene_like {
        cfg.and_then(crate::game_asset_library::doubao_config_from)
            .filter(|c| !c.api_key.trim().is_empty() && is_local_gateway(&c.base_url))
    } else {
        None
    };
    let ai_results: Vec<Option<crate::game_anim_demo::ImageRgba>> = if let Some(gcfg) = &extract_cfg {
        extract_garments_parallel(gcfg, &crops, &detected)
            .into_iter()
            .map(|r| r.ok())
            .collect()
    } else {
        (0..crops.len()).map(|_| None).collect()
    };
    let ai_failed_total = if extract_cfg.is_some() {
        ai_results.iter().filter(|x| x.is_none()).count()
    } else {
        0
    };

    let mut meta = load_meta(root)?;
    let mut added: Vec<Value> = Vec::new();
    let mut ai_extracted = 0usize;
    for (idx, det) in detected.into_iter().enumerate() {
        let (final_img, was_cut, extracted) = if let Some(ai_img) = ai_results.get(idx).and_then(|x| x.as_ref()) {
            ai_extracted += 1;
            (clone_img(ai_img), true, true)
        } else {
            let crop = crops
                .get(idx)
                .map(clone_img)
                .unwrap_or_else(|| crop_rgba(&img, 0, 0, img.w, img.h));
            let (cut, was_cut) = wardrobe_cutout(&crop);
            let final_img = if was_cut { trim_alpha(&cut, 4) } else { cut };
            (final_img, was_cut, false)
        };
        let id = make_id();
        let (file_rel, thumb_rel, palette) = save_item_files(root, &id, &final_img)?;
        let mut color = det.color.clone();
        if color == "待识别" || color == "未知" || color.is_empty() {
            // 用主色像素近似推断
            if let Some(top) = dominant_palette(&final_img, 1).first() {
                if let Some(rgb) = hex_to_rgb(top) {
                    color = color_name_from_rgb(rgb.0, rgb.1, rgb.2).to_string();
                }
            }
        }
        let item = WardrobeItem {
            id: id.clone(),
            name: det.name.clone(),
            category: det.category.clone(),
            color,
            style: det.style.clone(),
            note: det.note.clone(),
            source: src_rel.clone(),
            source_name: orig_name.clone(),
            file: file_rel,
            thumb: thumb_rel,
            bbox: det.bbox.to_vec(),
            palette,
            favorite: false,
            auto: used_vision,
            cutout: was_cut,
            extracted,
            origin: "user".to_string(),
            season: infer_season(&det.category, &det.name, &det.style).to_string(),
            color_hex: String::new(),
            created_at: now_str(),
        };
        meta.items.insert(0, item);
        if let Some(last) = meta.items.first() {
            added.push(item_summary(last, root));
        }
    }
    if ai_failed_total > 0 {
        warnings.push(format!(
            "有 {} 件单品 AI 提取失败或超时，已保留原图裁切区域；可重新导入这张照片重试。",
            ai_failed_total
        ));
    }
    save_meta(root, &mut meta)?;
    let total = meta.items.len();
    let mut cat_parts: Vec<String> = Vec::new();
    if used_vision {
        for (cid, label) in CATEGORIES {
            let n = added
                .iter()
                .filter(|it| it.get("category").and_then(|c| c.as_str()) == Some(*cid))
                .count();
            if n > 0 {
                cat_parts.push(format!("{} {}", label, n));
            }
        }
    }
    let cat_summary = if cat_parts.is_empty() { String::new() } else { format!("（{}）", cat_parts.join(" / ")) };
    let extract_note = if ai_extracted > 0 {
        format!("，已逐件 AI 提取衣服 {}", ai_extracted)
    } else {
        String::new()
    };
    Ok(json!({
        "ok": true,
        "added": added,
        "addedCount": added.len(),
        "total": total,
        "vision": used_vision,
        "aiExtracted": ai_extracted,
        "warnings": warnings,
        "source": src_rel,
        "message": if used_vision {
            format!("已从「{}」拆出 {} 件单品{}并归档{}", orig_name, added.len(), cat_summary, extract_note)
        } else {
            format!("已归档「{}」为 1 件待分类单品（可手动改分类）", orig_name)
        },
    }))
}

fn hex_to_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some((r, g, b))
}

// ---------------------------------------------------------------------------
// 专属模特（AI 生图）+ AI 试穿（模特 + 单品多图参考 → 图生图）
// ---------------------------------------------------------------------------

/// 生图通道配置：豆包 Seedream / 本机网关（混元）。未配置时返回说人话的错误。
fn image_gen_config(cfg: Option<&crate::config::Config>) -> Result<crate::game_asset_library::DoubaoConfig, String> {
    cfg.and_then(crate::game_asset_library::doubao_config_from)
        .filter(|c| !c.api_key.trim().is_empty())
        .ok_or_else(|| "还没有配置生图通道：请到「设置 → 图像生成」配置豆包或本机网关（混元）后重试。".to_string())
}

/// 生图通道是否走本机网关（混元）：编辑走 `/v1/images/edits` + `-edit` 模型。
fn provider_is_local(cfg: &crate::game_asset_library::DoubaoConfig) -> bool {
    is_local_gateway(&cfg.base_url)
}

/// 本地网关图生图模型：默认 `cn:hunyuan-image-alpha` → `cn:hunyuan-image-alpha-edit`。
fn edit_model_for(cfg: &crate::game_asset_library::DoubaoConfig) -> String {
    if !provider_is_local(cfg) {
        return cfg.model.clone();
    }
    let m = cfg.model.trim();
    if m.to_ascii_lowercase().contains("edit") {
        m.to_string()
    } else {
        format!("{}-edit", m)
    }
}

/// 竖构图 2:3 全身照的请求尺寸（本地网关实测 1024×1536；豆包 Seedream 4 用 1664×2496）。
fn image_size_for(cfg: &crate::game_asset_library::DoubaoConfig) -> &'static str {
    if provider_is_local(cfg) { "1024x1536" } else { "1664x2496" }
}

/// 图像生成通道状态（只回是否可用 / 通道名 / 模型名，不回 Key）。
pub fn image_gen_status(cfg: Option<&crate::config::Config>) -> Value {
    match cfg.and_then(crate::game_asset_library::doubao_config_from) {
        Some(c) if !c.api_key.trim().is_empty() => {
            let local = provider_is_local(&c);
            json!({
                "available": true,
                "provider": if local { "local" } else { "doubao" },
                "providerLabel": if local { "本机网关 · 混元生图" } else { "豆包 Seedream 生图" },
                "model": if local { format!("{} / {}", c.model, edit_model_for(&c)) } else { c.model.clone() },
                "note": if local {
                    "专属模特（文生图）与 AI 试穿（图生图）走本机网关混元生图，只走本机 127.0.0.1，不上传外网"
                } else {
                    "专属模特（文生图）与 AI 试穿（图生图）走豆包 Seedream 生图"
                }
            })
        }
        _ => json!({
            "available": false,
            "provider": "",
            "providerLabel": "",
            "model": "",
            "note": "还没有配置生图通道：请到「设置 → 图像生成」配置豆包或本机网关（混元），配置后即可生成专属模特与 AI 试穿",
        }),
    }
}

pub fn normalize_model_variant(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "male" | "man" | "男" | "男模" | "男模特" => "male",
        _ => "female",
    }
}

/// 专属模特全身照的文生图提示词：正面站姿、浅灰影棚背景、简洁打底、全身完整入镜、留出脚下空白。
pub fn model_prompt(variant: &str) -> String {
    model_prompt_with(variant, "")
}

/// 同上；`description` 是用户填写的形象特征（身高 / 发型 / 肤色 / 体型 / 年龄 / 眼镜等），会并进提示词。
pub fn model_prompt_with(variant: &str, description: &str) -> String {
    let male = normalize_model_variant(variant) == "male";
    let (base_who, hair, top) = if male {
        ("26 岁左右的年轻中国男性模特", "黑色短发", "简约的白色修身圆领短袖 T 恤")
    } else {
        ("24 岁左右的年轻中国女性模特", "棕黑色长卷发带刘海", "简约的白色修身吊带背心")
    };
    let ta = if male { "他" } else { "她" };
    let desc = clip_chars(description.trim(), 200);
    let look = if desc.is_empty() {
        if male {
            format!("{hair}，身材匀称修长")
        } else {
            // 女模特默认形象（第 2 版）：童颜巨乳、丸子头、白幼瘦
            "童颜巨乳，丸子头，白幼瘦".to_string()
        }
    } else {
        format!("形象特征：{desc}（发型、年龄、肤色、体型、配饰等以形象特征为准，没提到的保持自然）")
    };
    format!(
        "一张真实摄影棚全身人像照片：一位{base_who}，{look}。\
{ta}正面站立面向镜头、自然微笑，穿着{top}和浅灰色高腰短裤，赤脚。双臂自然垂在身体两侧并稍微离开身体，双腿并拢站直。\
纯浅灰色摄影棚背景（干净无缝的浅灰渐变），柔和均匀的棚拍灯光。\
竖构图 2:3：人物正面全身居中、略偏上，头顶上方留约 6% 空白，脚底下方留出约 10% 空白，从头顶到脚底完整入镜。\
真实照片质感，高清，85mm 人像镜头。画面里只有{ta}一个人，不要文字、不要水印、不要 logo、不要裁切。"
    )
}

/// 把生成图片的字节转成内联 data URL（PNG / JPEG / WebP）。
fn data_url_bytes(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    Some(format!("data:{};base64,{}", mime, B64.encode(bytes)))
}

fn data_url_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("读取图片失败（{}）：{}；请确认文件还在。", path.display(), e))?;
    data_url_bytes(&bytes).ok_or_else(|| format!("图片格式不支持（{}）：请重新导入这张图片。", path.display()))
}

/// 调用图像生成通道：
/// - 文生图（无参考图）：`/v1/images/generations`；
/// - 本机网关图生图：`/v1/images/edits` + `-edit` 模型，多张参考图放进 `image` 数组；
/// - 豆包 Seedream 4：`/v1/images/generations` 的 `image` 数组（多图参考）。
fn image_api_call(
    cfg: &crate::game_asset_library::DoubaoConfig,
    prompt: &str,
    images: &[String],
    size: &str,
) -> Result<Vec<u8>, String> {
    let local = provider_is_local(cfg);
    let (endpoint, model) = if images.is_empty() {
        ("/images/generations", cfg.model.clone())
    } else if local {
        ("/images/edits", edit_model_for(cfg))
    } else {
        ("/images/generations", cfg.model.clone())
    };
    let url = format!("{}{}", cfg.base_url.trim_end_matches('/'), endpoint);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| format!("初始化生图请求失败：{}；请重试。", e))?;
    let mut payload = json!({
        "model": model,
        "prompt": prompt,
        "size": size,
        "response_format": "url",
        "watermark": false,
    });
    if !images.is_empty() {
        // 多图参考（模特 + 每件单品各一张）：网关与 Seedream 4 都接受 image 数组
        payload["image"] = if images.len() == 1 { json!(images[0]) } else { json!(images) };
    }
    let resp = client
        .post(&url)
        .header(reqwest::header::AUTHORIZATION, format!("Bearer {}", cfg.api_key))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&payload)
        .send()
        .map_err(|e| format!("请求生图服务失败：{}；请检查本机网络与生图网关是否在运行后重试。", e))?;
    let status = resp.status();
    let text = resp.text().map_err(|e| format!("读取生图返回失败：{}", e))?;
    if !status.is_success() {
        let brief: String = text.trim().chars().take(260).collect();
        let code = status.as_u16();
        return Err(match code {
            401 | 403 => format!("生图鉴权失败（HTTP {}）：请到「设置 → 图像生成」检查 API Key 后重试。", code),
            400 => format!("生图请求被拒绝（HTTP 400）：{}；请检查「设置 → 图像生成」的通道 / 模型配置。", brief),
            429 => "生图额度不足或请求太频繁（HTTP 429）：稍等片刻再试，或到「设置 → 图像生成」检查额度。".to_string(),
            _ => format!("生图服务返回错误（HTTP {}）：{}", code, brief),
        });
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| format!("生图返回不是合法 JSON：{}；请重试。", e))?;
    let item = v
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| "生图服务没有返回图片：请检查「设置 → 图像生成」的模型是否支持图像生成后重试。".to_string())?;
    if let Some(b64) = item.get("b64_json").and_then(|x| x.as_str()).filter(|s| !s.trim().is_empty()) {
        let bytes = B64.decode(b64.trim()).map_err(|e| format!("解码生图结果失败：{}", e))?;
        if bytes.len() > 1000 {
            return Ok(bytes);
        }
        return Err("生图返回的图片数据过短：请重试。".to_string());
    }
    let img_url = item
        .get("url")
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "生图返回里没有图片 URL 或 b64_json：请重试。".to_string())?;
    let img_resp = client
        .get(img_url)
        .send()
        .map_err(|e| format!("下载生成图片失败：{}；请重试。", e))?;
    if !img_resp.status().is_success() {
        return Err(format!("下载生成图片失败（HTTP {}）：请重试。", img_resp.status().as_u16()));
    }
    let bytes = img_resp.bytes().map(|b| b.to_vec()).map_err(|e| format!("读取生成图片失败：{}", e))?;
    if bytes.len() < 1000 {
        return Err("生成图片内容为空或过短：请重试。".to_string());
    }
    Ok(bytes)
}

/// 解码生图返回的图片字节（PNG 直接解；JPEG / WebP 借本机 ffmpeg 转一次 PNG）。
fn decode_image_bytes(bytes: &[u8]) -> Result<crate::game_anim_demo::ImageRgba, String> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return decode_png_rgba(bytes);
    }
    let ext = if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        return Err("生图返回的不是可识别的图片（PNG / JPEG / WebP）：请重试。".to_string());
    };
    let tmp = std::env::temp_dir().join(format!("forge-wardrobe-gen-{}.{}", uuid::Uuid::new_v4(), ext));
    fs::write(&tmp, bytes).map_err(|e| format!("写入临时图片失败：{}", e))?;
    let out = crate::game_anim_demo::decode_any(&tmp);
    let _ = fs::remove_file(&tmp);
    out.map_err(|e| format!("解码生成图片失败（{}）：请重试。", e))
}

/// 解码用户上传的照片（jpg / png / webp），错误信息按「用户照片」说人话。
fn decode_user_image(bytes: &[u8]) -> Result<crate::game_anim_demo::ImageRgba, String> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return decode_png_rgba(bytes).map_err(|e| format!("这张 PNG 图片无法解码（{}）：请换一张清晰的全身照再试。", e));
    }
    let ext = if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        return Err("只支持 jpg / png / webp 图片：请换一张正面全身照再试。".to_string());
    };
    let tmp = std::env::temp_dir().join(format!("forge-wardrobe-model-{}.{}", uuid::Uuid::new_v4(), ext));
    fs::write(&tmp, bytes).map_err(|e| format!("写入临时图片失败：{}", e))?;
    let out = crate::game_anim_demo::decode_any(&tmp);
    let _ = fs::remove_file(&tmp);
    out.map_err(|e| format!("这张照片无法解码（{}）：请换一张清晰的 jpg / png / webp 全身照再试。", e))
}

/// 生成结果是不是空白 / 纯色 / 过小（不把空白当成功）。
pub fn image_looks_blank(img: &crate::game_anim_demo::ImageRgba) -> bool {
    let w = img.w as usize;
    let h = img.h as usize;
    if img.w < MIN_GEN_EDGE || img.h < MIN_GEN_EDGE || img.px.len() < w * h * 4 {
        return true;
    }
    let total = w * h;
    let step = (total / 2000).max(1);
    let mut n = 0f64;
    let mut sum = 0f64;
    let mut sum2 = 0f64;
    let mut idx = 0usize;
    while idx < total {
        let i = idx * 4;
        let lum = 0.2126 * img.px[i] as f64 + 0.7152 * img.px[i + 1] as f64 + 0.0722 * img.px[i + 2] as f64;
        sum += lum;
        sum2 += lum * lum;
        n += 1.0;
        idx += step;
    }
    if n < 8.0 {
        return true;
    }
    let mean = sum / n;
    let var = (sum2 / n - mean * mean).max(0.0);
    var < 12.0 * 12.0
}

/// 抹平生图结果右下角的「AI生成 WORKBUDDY」水印：用同一行左侧的纯背景色铺平 + 左 / 上边缘羽化。
/// 只动最右下角 19% × 5.2% 的区域（全身照里是纯背景地面，碰不到人物），不裁剪、不改构图。
pub fn clean_watermark(img: &mut crate::game_anim_demo::ImageRgba) {
    let w = img.w as usize;
    let h = img.h as usize;
    if w < 64 || h < 64 || img.px.len() < w * h * 4 {
        return;
    }
    let box_w = ((w as f64 * 0.19).round() as usize).max(8).min(w);
    let box_h = ((h as f64 * 0.052).round() as usize).max(6).min(h);
    let x0 = w - box_w;
    let y0 = h - box_h;
    let sample_start = x0.saturating_sub(10);
    let sample_end = x0.saturating_sub(4).max(sample_start + 1).min(w);
    let feather_x = 10usize.min(box_w);
    let feather_y = 8usize.min(box_h);
    let orig = img.px.clone();
    let mut row_colors: Vec<[f64; 3]> = Vec::with_capacity(box_h);
    for y in y0..h {
        let mut acc = [0f64; 3];
        let mut n = 0f64;
        for x in sample_start..sample_end {
            let i = (y * w + x) * 4;
            acc[0] += orig[i] as f64;
            acc[1] += orig[i + 1] as f64;
            acc[2] += orig[i + 2] as f64;
            n += 1.0;
        }
        let c = if n > 0.0 { [acc[0] / n, acc[1] / n, acc[2] / n] } else { [235.0, 235.0, 235.0] };
        row_colors.push(c);
        for x in x0..w {
            let i = (y * w + x) * 4;
            img.px[i] = c[0].round().clamp(0.0, 255.0) as u8;
            img.px[i + 1] = c[1].round().clamp(0.0, 255.0) as u8;
            img.px[i + 2] = c[2].round().clamp(0.0, 255.0) as u8;
            img.px[i + 3] = 255;
        }
    }
    // 左边缘：从原像素渐变到填充色
    for y in y0..h {
        let c = row_colors[y - y0];
        for k in 0..feather_x {
            let t = (k + 1) as f64 / (feather_x + 1) as f64;
            let i = (y * w + x0 + k) * 4;
            for ch in 0..3 {
                let o = orig[i + ch] as f64;
                img.px[i + ch] = (o * (1.0 - t) + c[ch] * t).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    // 上边缘：从原像素渐变到填充
    for k in 0..feather_y {
        let y = y0 + k;
        let t = (k + 1) as f64 / (feather_y + 1) as f64;
        for x in x0..w {
            let i = (y * w + x) * 4;
            for ch in 0..3 {
                let o = orig[i + ch] as f64;
                img.px[i + ch] = (o * (1.0 - t) + img.px[i + ch] as f64 * t).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// 试穿参考图 / 提示词里单品的排列顺序：内搭 → 外套 → 下装 → 鞋 → 包 → 配饰。
fn slot_order(cat: &str) -> u8 {
    match normalize_category(cat) {
        "top" | "dress" => 0,
        "outerwear" => 1,
        "pants" | "skirt" | "maxi" => 2,
        "shoes" => 3,
        "bag" => 4,
        "accessory" => 5,
        _ => 9,
    }
}

/// 每类单品怎么穿（写进试穿提示词，解决「抹胸分不清方向 / 裤子穿反 / 开衫不会叠穿」等问题）。
pub fn wearing_instruction(item: &WardrobeItem) -> String {
    let hay = format!("{} {} {}", item.name, item.note, item.style.join(" ")).to_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| hay.contains(k));
    match normalize_category(&item.category) {
        "top" => {
            if has(&["抹胸", "无肩带", "裹胸", "tube"]) {
                "无肩带抹胸，正确穿在胸部：上缘在腋下水平线附近、下缘在腰线上方，左右与图案方向正确、不要上下颠倒，贴合胸部与身体曲线，自然露出肩膀和手臂".to_string()
            } else if has(&["挂脖", "系带挂脖", "halter"]) {
                "挂脖式穿法：系带挂在颈后、领口在上，衣身贴合上身，不要穿反或上下颠倒".to_string()
            } else if has(&["吊带", "背心", "吊带背心"]) {
                "吊带穿在肩上，领口在上、衣摆朝下，贴合上身，不要穿反或上下颠倒".to_string()
            } else if has(&["长袖", "袖", "开衫", "衬衫", "外套"]) {
                "穿在上半身：领口在上、衣摆朝下，两条袖子分别穿在左右手臂上，贴合身体，不要穿反或上下颠倒".to_string()
            } else {
                "穿在上半身：领口在上、衣摆朝下，方向正确、贴合身体，不要穿反或上下颠倒".to_string()
            }
        }
        "outerwear" => {
            "穿在上衣外面（有内搭时前襟自然敞开、露出里面的内搭上衣；没有内搭时直接穿），两条袖子穿在手臂上，贴合身体".to_string()
        }
        "dress" => {
            "整件穿在身上、取代原来的上衣和短裤；领口 / 一字肩在上，裙摆自然垂下到参考图对应的长度，贴合身体曲线，不要穿反".to_string()
        }
        "pants" => {
            if has(&["短裤", "热裤"]) {
                "穿在腰部以下：裤腰在自然腰线处，两个裤腿朝下到大腿中部，门襟与口袋在正面外侧、不要穿反".to_string()
            } else {
                "穿在腰部以下：裤腰在自然腰线处，两条裤腿朝下、裤脚垂到脚踝附近（长裤），门襟、纽扣与口袋在正面外侧、不要穿反".to_string()
            }
        }
        "maxi" => "这条是半身长裙（长裙，不是连衣裙）：穿在腰部以下，裙腰在自然腰线处（上衣下摆自然盖住或塞进裙腰），裙摆自然垂到脚踝附近或脚面；上衣另穿在上半身，不要把长裙当连衣裙套在肩上、不要穿反".to_string(),
        "skirt" => "这条是半身裙（不是连衣裙）：穿在腰部以下，裙腰在自然腰线处，裙摆自然垂下，正面朝外、不要穿反".to_string(),
        "shoes" => "穿在双脚上，左右脚各一只、鞋尖朝前、不要穿反".to_string(),
        "bag" => {
            if has(&["腋下"]) {
                "挎在一侧肩膀上：肩带搭在肩上，包身自然垂在腋下腰侧".to_string()
            } else if has(&["斜挎", "crossbody"]) {
                "斜挎在身上：肩带从肩斜过胸前，包身在另一侧腰胯处".to_string()
            } else if has(&["双肩", "背包"]) {
                "双肩背在背上，两条肩带搭在双肩".to_string()
            } else if has(&["手提", "手拿", "拎"]) {
                "用手拎着或拿在身侧，包身自然垂下".to_string()
            } else {
                "挎在一侧肩膀上或拎在手里，包身自然垂在身侧，肩带搭在肩上".to_string()
            }
        }
        "accessory" => {
            if has(&["项链", "锁骨链", "吊坠", "choker", "necklace"]) {
                "项链戴在脖子上、锁骨位置，吊坠自然垂下".to_string()
            } else if has(&["耳环", "耳钉", "耳夹", "耳坠", "earring"]) {
                "戴在耳垂上".to_string()
            } else if has(&["手链", "手镯", "手表", "腕", "bracelet", "watch"]) {
                "戴在手腕上".to_string()
            } else if has(&["戒指", "ring"]) {
                "戴在手指上".to_string()
            } else if has(&["帽子", "帽", "hat"]) {
                "戴在头上".to_string()
            } else if has(&["围巾", "丝巾", "围脖"]) {
                "围在脖子上，自然垂下".to_string()
            } else if has(&["眼镜", "墨镜"]) {
                "戴在眼睛上".to_string()
            } else {
                "自然佩戴在身体合适的位置（项链在锁骨、手链在手腕、耳环在耳垂、帽子在头上）".to_string()
            }
        }
        _ => "造型搭配在身体合适的位置".to_string(),
    }
}

fn item_brief(item: &WardrobeItem) -> String {
    let mut out = format!("（{}", category_label(&item.category));
    let color = item.color.trim();
    if !color.is_empty() && color != "未知" && color != "待识别" {
        out.push_str(&format!("，颜色：{}", color));
    }
    let note = normalize_ws(&item.note);
    if !note.is_empty() {
        out.push_str(&format!("，款式细节：{}", clip_chars(&note, 40)));
    }
    out.push('）');
    out
}

/// 试穿提示词：逐张说明参考图、逐件写清穿法、保留模特身份与构图、替换打底衣物。
pub fn tryon_prompt(picked: &[&WardrobeItem], model_variant: &str) -> String {
    let n = picked.len();
    let uploaded = model_variant.trim() == "uploaded";
    let male = normalize_model_variant(model_variant) == "male";
    let base_top = if male { "白色短袖 T 恤" } else { "白色吊带背心" };
    let mut s = String::new();
    s.push_str(&format!("参考图共 {} 张：第 1 张是正面站立的模特全身照；", n + 1));
    for (i, it) in picked.iter().enumerate() {
        s.push_str(&format!("第 {} 张是「{}」{}", i + 2, it.name, item_brief(it)));
        s.push_str(if i + 1 == n { "。\n" } else { "；" });
    }
    s.push_str("请基于第 1 张的模特完成真实 AI 试穿，生成一张模特穿着这些单品的全身照：\n");
    for it in picked.iter() {
        s.push_str(&format!("- {}：「{}」——{}；\n", category_label(&it.category), it.name, wearing_instruction(it)));
    }
    s.push_str("衣服要真正穿在模特身上、贴合身体轮廓并带自然的褶皱与光影，不要像贴图一样浮在身上；保留每件单品原有的颜色、花纹、图案方向与款式细节。\n");
    let replace_top = picked.iter().any(|it| matches!(normalize_category(&it.category), "top" | "dress"));
    let replace_bottom = picked.iter().any(|it| matches!(normalize_category(&it.category), "pants" | "skirt" | "maxi" | "dress"));
    if uploaded {
        // 用户上传的照片：不知道原来穿什么，用通用说法（选中上衣 / 下装就替换原衣物，没选中就保留）
        if replace_top {
            s.push_str("模特照片里原来穿的上衣被新穿的上衣完全替换（或遮住），不要露出来；");
        }
        if replace_bottom {
            s.push_str("模特照片里原来穿的下装被新穿的下装完全替换（或遮住），不要露出来；");
        }
        if !replace_top && !replace_bottom {
            s.push_str("模特照片里原来的衣物保持原样，只把选中的单品戴 / 穿到模特身上；");
        }
        s.push_str("保持第 1 张模特（用户上传照片）的真实相貌、发型、表情、站姿、身材比例与背景和原图完全一致，不要改变人物长相。\n");
    } else {
        if replace_top {
            s.push_str(&format!("模特原来的{}被新穿的上衣完全替换（或遮住），不要露出来；", base_top));
        }
        if replace_bottom {
            s.push_str("模特原来的浅灰色短裤被新穿的下装完全替换（或遮住），不要露出来；");
        }
        if !replace_top && !replace_bottom {
            s.push_str(&format!("模特原来的{}和浅灰色短裤保留不变，只加上面选中的单品；", base_top));
        }
        s.push_str("保持第 1 张模特的脸、发型、表情、站姿、身材比例、赤脚和浅灰色摄影棚背景与原图完全一致。\n");
    }
    s.push_str("只输出一张模特单人正面全身照，竖构图 2:3，头顶到脚底完整入镜、居中。不要拼接图，不要保留参考图边框，不要文字、不要水印、不要 logo。");
    s
}

/// 试穿缓存键：`{模特版本}-{单品 id 按槽位顺序用 - 连接}`（只含字母数字与短横线，可安全做文件名）。
pub fn tryon_key(revision: u32, ids: &[String]) -> String {
    let clean: Vec<String> = ids
        .iter()
        .map(|s| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect::<String>())
        .filter(|s| !s.is_empty())
        .collect();
    format!("r{}-{}", revision, clean.join("-"))
}

fn tryon_title(picked: &[&WardrobeItem]) -> String {
    clip_chars(&picked.iter().map(|it| it.name.as_str()).collect::<Vec<_>>().join(" + "), 60)
}

/// 生成一张新的专属模特全身照（豆包 / 混元文生图）→ 抹平水印 → 存 `model/<variant>-r<rev>.png`，加入模特库并设为当前模特。
/// 旧模特保留在模特库里（可随时切换回来）；每个模特 revision 唯一，试穿缓存互不串。
pub fn model_generate_in(
    root: &Path,
    cfg: Option<&crate::config::Config>,
    variant: &str,
    description: &str,
) -> Result<Value, String> {
    let gcfg = image_gen_config(cfg)?;
    ensure_root(root)?;
    let variant = normalize_model_variant(variant);
    let desc = clip_chars(description.trim(), 200);
    let prompt = model_prompt_with(variant, &desc);
    let size = image_size_for(&gcfg);
    let bytes = image_api_call(&gcfg, &prompt, &[], size)?;
    let mut img = decode_image_bytes(&bytes)?;
    if image_looks_blank(&img) {
        return Err("生成的模特图片是空白 / 异常（可能是生图服务返回了占位图）：已放弃保存，请重试。".to_string());
    }
    clean_watermark(&mut img);
    let mut meta = load_meta(root)?;
    let rev = next_model_revision(&meta);
    let rel = format!("{}/{}-r{}.png", MODEL_REL, variant, rev);
    let png = encode_png_rgba(&img)?;
    fs::write(root.join(&rel), &png)
        .map_err(|e| format!("保存模特照片失败（{}）：{}；请检查磁盘空间。", rel, e))?;
    let entry = WardrobeModel {
        id: format!("{}-r{}", variant, rev),
        kind: "generated".to_string(),
        revision: rev,
        variant: variant.to_string(),
        file: rel,
        prompt,
        description: desc,
        created_at: now_str(),
        width: img.w,
        height: img.h,
    };
    meta.models.push(entry.clone());
    meta.model = entry;
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "model": model_summary(root, &meta.model),
        "models": models_summary(root, &meta),
        "dataUrl": format!("data:image/png;base64,{}", B64.encode(&png)),
    }))
}

/// 上传用户自己的照片当模特：解码 → 校验不是空白 / 太小 → 长边超过 1536 等比缩小 → 存 `model/upload-r<rev>.png`，
/// 加入模特库并设为当前模特。不改动、不删除用户原始照片（只把处理后的副本存进衣柜 model/）。
pub fn model_upload_in(root: &Path, src_path: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let path = Path::new(src_path);
    if !path.is_file() {
        return Err("找不到要上传的模特照片文件：请重新选择一张正面全身照。".to_string());
    }
    let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return Err("这张图片是空文件：请重新选择一张正面全身照。".to_string());
    }
    if len > 30 * 1024 * 1024 {
        return Err("照片太大了（超过 30 MB）：请选一张小一些的全身照再上传。".to_string());
    }
    let bytes = fs::read(path).map_err(|e| format!("读取照片失败（{}）：{}；请检查文件权限。", src_path, e))?;
    let mut img = decode_user_image(&bytes)?;
    if image_looks_blank(&img) {
        return Err("这张照片看起来是空白或太小（需要至少 256×256 的清晰照片）：请换一张正面全身照。".to_string());
    }
    let long = img.w.max(img.h);
    if long > 1536 {
        let scale = 1536.0 / long as f64;
        let nw = ((img.w as f64 * scale).round() as u32).max(1);
        let nh = ((img.h as f64 * scale).round() as u32).max(1);
        img = resize_rgba(&img, nw, nh);
    }
    let mut meta = load_meta(root)?;
    let rev = next_model_revision(&meta);
    let rel = format!("{}/upload-r{}.png", MODEL_REL, rev);
    let png = encode_png_rgba(&img)?;
    fs::write(root.join(&rel), &png)
        .map_err(|e| format!("保存模特照片失败（{}）：{}；请检查磁盘空间。", rel, e))?;
    let orig_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("我的照片").to_string();
    let entry = WardrobeModel {
        id: format!("upload-r{}", rev),
        kind: "uploaded".to_string(),
        revision: rev,
        variant: "uploaded".to_string(),
        file: rel,
        prompt: String::new(),
        description: clip_chars(&orig_name, 80),
        created_at: now_str(),
        width: img.w,
        height: img.h,
    };
    meta.models.push(entry.clone());
    meta.model = entry;
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "model": model_summary(root, &meta.model),
        "models": models_summary(root, &meta),
        "dataUrl": format!("data:image/png;base64,{}", B64.encode(&png)),
    }))
}

/// 切换当前使用的模特（从模特库里选一个）：改 `meta.model` 并保存；试穿缓存按各自 revision 区分，切回旧模特仍可命中。
pub fn model_select_in(root: &Path, id: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let mut meta = load_meta(root)?;
    let want = id.trim();
    if want.is_empty() {
        return Err("请选择要切换的模特。".to_string());
    }
    let Some(entry) = meta.models.iter().find(|m| m.id == want).cloned() else {
        return Err(format!("找不到这个模特（{}）：可能已不存在，请刷新衣柜后重试。", want));
    };
    if entry.file.trim().is_empty() || !root.join(&entry.file).is_file() {
        return Err("这个模特的照片文件不见了：请重新生成或重新上传一张。".to_string());
    }
    let unchanged = meta.model.id == entry.id || meta.model.file.trim() == entry.file.trim();
    if !unchanged {
        meta.model = entry;
        save_meta(root, &mut meta)?;
    }
    Ok(json!({
        "ok": true,
        "unchanged": unchanged,
        "model": model_summary(root, &meta.model),
        "models": models_summary(root, &meta),
    }))
}

fn valid_media_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 80 && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn revision_from_tryon_key(key: &str) -> u32 {
    key.strip_prefix('r')
        .and_then(|rest| rest.split('-').next())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0)
}

/// 「我的喜欢」：喜欢当前这套 AI 试穿成片 → 把 tryon/<key>.png 复制到 favorites/<key>.png 持久保存（同一 key 已喜欢过不重复）。
pub fn favorite_add_in(root: &Path, key: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let k = key.trim();
    if !valid_media_key(k) {
        return Err("试穿成片标识不对：请重新试穿后再点喜欢。".to_string());
    }
    let mut meta = load_meta(root)?;
    if let Some(existing) = meta.favorites.iter().find(|f| f.key == k).cloned() {
        return Ok(json!({
            "ok": true,
            "already": true,
            "favorite": favorite_summary(root, &existing),
            "favorites": favorites_summary(root, &meta),
        }));
    }
    let Some(t) = meta.tryons.iter().find(|t| t.key == k).cloned() else {
        return Err("这套试穿成片还没生成好或已失效：请先重新试穿，再点喜欢。".to_string());
    };
    let src = root.join(&t.file);
    if !src.is_file() {
        return Err("这套试穿成片的文件不见了：请重新试穿，再点喜欢。".to_string());
    }
    let rel = format!("{}/{}.png", FAVORITES_REL, k);
    let dst = root.join(&rel);
    fs::copy(&src, &dst).map_err(|e| format!("保存喜欢的成片失败（{}）：{}；请检查磁盘空间。", rel, e))?;
    let fav = WardrobeFavorite {
        key: k.to_string(),
        file: rel,
        item_ids: t.item_ids.clone(),
        title: t.title.clone(),
        model_id: meta.model.id.clone(),
        revision: revision_from_tryon_key(k),
        pinned: false,
        created_at: now_str(),
    };
    meta.favorites.push(fav.clone());
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "already": false,
        "favorite": favorite_summary(root, &fav),
        "favorites": favorites_summary(root, &meta),
    }))
}

/// 「我的喜欢」：置顶 / 取消置顶一条喜欢的成片。
pub fn favorite_pin_in(root: &Path, key: &str, pinned: bool) -> Result<Value, String> {
    ensure_root(root)?;
    let k = key.trim();
    let mut meta = load_meta(root)?;
    let Some(f) = meta.favorites.iter_mut().find(|f| f.key == k) else {
        return Err("这条喜欢不存在（可能已取消收藏）：请刷新「我的喜欢」后重试。".to_string());
    };
    f.pinned = pinned;
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "key": k,
        "pinned": pinned,
        "favorites": favorites_summary(root, &meta),
    }))
}

/// 「我的喜欢」：取消收藏（应用生成的收藏图移到 trash/favorites/ 保留，不直接删除）。
pub fn favorite_remove_in(root: &Path, key: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let k = key.trim();
    if !valid_media_key(k) {
        return Err("这条喜欢的标识不对：请刷新「我的喜欢」后重试。".to_string());
    }
    let mut meta = load_meta(root)?;
    let before = meta.favorites.len();
    meta.favorites.retain(|f| f.key != k);
    if meta.favorites.len() == before {
        return Ok(json!({
            "ok": true,
            "removed": false,
            "favorites": favorites_summary(root, &meta),
        }));
    }
    let src = root.join(FAVORITES_REL).join(format!("{}.png", k));
    if src.is_file() {
        let dir = root.join(TRASH_REL).join("favorites");
        let _ = fs::create_dir_all(&dir);
        let _ = fs::rename(&src, dir.join(format!("{}.png", k)));
    }
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "removed": true,
        "favorites": favorites_summary(root, &meta),
    }))
}

/// 某条喜欢的成片文件路径（key 白名单校验，防路径穿越）。
pub fn favorite_file_path(root: &Path, key: &str) -> Option<PathBuf> {
    let k = key.trim();
    if !valid_media_key(k) {
        return None;
    }
    let meta = load_meta(root).ok()?;
    meta.favorites.iter().find(|f| f.key == k)?;
    let p = root.join(FAVORITES_REL).join(format!("{}.png", k));
    if p.is_file() { Some(p) } else { None }
}

/// 从模特库删除一个模特：模特图移到 `trash/model/` 保留（不直接删；用户上传的原始照片本来就不在衣柜里动）；
/// 删的是当前模特则自动切到剩余最新的模特（没有则清空，让用户重新生成 / 上传）；同时清理该模特 revision 的 AI 试穿缓存。
pub fn model_remove_in(root: &Path, id: &str) -> Result<Value, String> {
    ensure_root(root)?;
    let mut meta = load_meta(root)?;
    let want = id.trim();
    if want.is_empty() {
        return Err("请选择要删除的模特。".to_string());
    }
    let Some(pos) = meta.models.iter().position(|m| m.id == want) else {
        return Err(format!("找不到这个模特（{}）：可能已删除，请刷新衣柜后重试。", want));
    };
    let removed = meta.models.remove(pos);
    if !removed.file.trim().is_empty() {
        let src = root.join(&removed.file);
        if src.is_file() {
            let dir = root.join(TRASH_REL).join("model");
            let _ = fs::create_dir_all(&dir);
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
            if let Some(name) = src.file_name() {
                let _ = fs::rename(&src, dir.join(format!("{}-{}", stamp, name.to_string_lossy())));
            }
        }
    }
    let was_active = meta.model.id == removed.id || meta.model.file.trim() == removed.file.trim();
    if was_active {
        meta.model = meta
            .models
            .iter()
            .filter(|m| !m.file.trim().is_empty() && root.join(&m.file).is_file())
            .max_by_key(|m| m.revision)
            .cloned()
            .unwrap_or_default();
    }
    let prefix = format!("r{}-", removed.revision);
    let mut evicted: Vec<String> = Vec::new();
    meta.tryons.retain(|t| {
        let hit = t.key.starts_with(&prefix);
        if hit {
            evicted.push(t.file.clone());
        }
        !hit
    });
    for rel in evicted {
        if !rel.trim().is_empty() {
            let p = root.join(&rel);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
    }
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "removed": removed.id,
        "model": model_summary(root, &meta.model),
        "models": models_summary(root, &meta),
    }))
}

/// 当前衣柜模特摘要（懒人化妆等其它工具读取用）。
pub fn active_model_info(root: &Path) -> Result<Value, String> {
    let meta = load_meta(root)?;
    Ok(model_summary(root, &meta.model))
}

/// 懒人化妆：确保有可用的衣柜模特（没有就生成默认女模特），返回 (modelId, variant)。
pub fn ensure_model_for_makeup(root: &Path, cfg: Option<&crate::config::Config>) -> Result<(String, String), String> {
    ensure_root(root)?;
    let meta = load_meta(root)?;
    if !meta.model.file.trim().is_empty() && root.join(&meta.model.file).is_file() {
        let variant = if meta.model.variant.trim().is_empty() { "female".to_string() } else { meta.model.variant.clone() };
        return Ok((meta.model.id.clone(), variant));
    }
    model_generate_in(root, cfg, "female", "")?;
    let meta = load_meta(root)?;
    let variant = if meta.model.variant.trim().is_empty() { "female".to_string() } else { meta.model.variant.clone() };
    Ok((meta.model.id.clone(), variant))
}

/// 懒人化妆图生图：以当前 / 指定模特全身照为参考图 + 妆容提示词，生成带妆全身照（PNG 字节 + 宽高）。
pub fn makeup_generate_image(
    root: &Path,
    cfg: Option<&crate::config::Config>,
    model_id: Option<&str>,
    prompt: &str,
) -> Result<(Vec<u8>, u32, u32), String> {
    let gcfg = image_gen_config(cfg)?;
    let meta = load_meta(root)?;
    let target = match model_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(mid) => meta
            .models
            .iter()
            .find(|m| m.id == mid)
            .cloned()
            .ok_or_else(|| "找不到基础模特：请到懒人电子衣柜刷新后重试。".to_string())?,
        None => meta.model.clone(),
    };
    if target.file.trim().is_empty() || !root.join(&target.file).is_file() {
        return Err("还没有模特照片：请先生成或上传一个模特。".to_string());
    }
    let data = data_url_file(&root.join(&target.file))?;
    let size = image_size_for(&gcfg);
    let bytes = image_api_call(&gcfg, prompt, &[data], size)?;
    let mut img = decode_image_bytes(&bytes)?;
    if image_looks_blank(&img) {
        return Err("生成的妆造图片是空白 / 异常：已放弃保存，请重试。".to_string());
    }
    clean_watermark(&mut img);
    let png = encode_png_rgba(&img)?;
    Ok((png, img.w, img.h))
}

/// 把一张 PNG（懒人化妆生成的带妆模特全身照）归档进衣柜模特库（kind: makeup），并设为当前模特。
pub fn model_import_png_in(
    root: &Path,
    png_bytes: &[u8],
    variant: &str,
    kind: &str,
    description: &str,
) -> Result<Value, String> {
    ensure_root(root)?;
    let img = decode_png_rgba(png_bytes).map_err(|e| format!("归档为衣柜模特失败：图片数据异常（{}）。", e))?;
    let mut meta = load_meta(root)?;
    let rev = next_model_revision(&meta);
    let kind_norm = if kind.trim().is_empty() { "generated" } else { kind.trim() };
    let prefix = if kind_norm == "uploaded" { "upload" } else if kind_norm == "makeup" { "makeup" } else { normalize_model_variant(variant) };
    let variant_s = if variant.trim() == "uploaded" { "uploaded".to_string() } else { normalize_model_variant(variant).to_string() };
    let rel = format!("{}/{}-r{}.png", MODEL_REL, prefix, rev);
    fs::write(root.join(&rel), png_bytes).map_err(|e| format!("保存归档模特失败（{}）：{}；请检查磁盘空间。", rel, e))?;
    let entry = WardrobeModel {
        id: format!("{}-r{}", prefix, rev),
        kind: kind_norm.to_string(),
        revision: rev,
        variant: variant_s,
        file: rel,
        prompt: String::new(),
        description: clip_chars(description.trim(), 200),
        created_at: now_str(),
        width: img.w,
        height: img.h,
    };
    meta.models.push(entry.clone());
    meta.model = entry;
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "model": model_summary(root, &meta.model),
        "models": models_summary(root, &meta),
    }))
}

/// 读取指定（`id` 为空时取当前）模特的照片（data URL，画布 / 缩略图显示用）。
pub fn model_png_in(root: &Path, id: Option<&str>) -> Result<Value, String> {
    let meta = load_meta(root)?;
    let want = id.map(str::trim).filter(|s| !s.is_empty());
    let target = match want {
        Some(mid) => meta
            .models
            .iter()
            .find(|m| m.id == mid)
            .ok_or_else(|| format!("找不到这个模特（{}）：请刷新衣柜后重试。", mid))?,
        None => &meta.model,
    };
    if target.file.trim().is_empty() || !root.join(&target.file).is_file() {
        return Err(if want.is_some() {
            "这个模特的照片文件不见了：请重新生成或重新上传一张。".to_string()
        } else {
            "还没有模特照片：生成专属模特或上传一张正面全身照（约 10~20 秒）即可。".to_string()
        });
    }
    let bytes = fs::read(root.join(&target.file))
        .map_err(|e| format!("读取模特照片失败（{}）：{}；请重新生成或上传模特。", target.file, e))?;
    let data = data_url_bytes(&bytes).ok_or_else(|| "模特照片文件损坏：请重新生成或上传一张。".to_string())?;
    Ok(json!({
        "ok": true,
        "id": target.id,
        "revision": target.revision,
        "variant": target.variant,
        "kind": target.kind,
        "description": target.description,
        "dataUrl": data,
    }))
}

/// 指定（`id` 为空时取当前）模特照片文件路径（存在时；手机 H5 直接按文件返回 PNG，不走 data URL）。
pub fn model_file_path(root: &Path, id: Option<&str>) -> Option<PathBuf> {
    let meta = load_meta(root).ok()?;
    let want = id.map(str::trim).filter(|s| !s.is_empty());
    let target = match want {
        Some(mid) => meta.models.iter().find(|m| m.id == mid)?,
        None => &meta.model,
    };
    if target.file.trim().is_empty() {
        return None;
    }
    let p = root.join(&target.file);
    if p.is_file() { Some(p) } else { None }
}

/// 某套组合的 AI 试穿成片文件路径（key 只允许字母数字 / 短横线 / 下划线，防路径穿越）。
pub fn tryon_file_path(root: &Path, key: &str) -> Option<PathBuf> {
    if key.is_empty() || key.len() > 80 || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let p = root.join(TRYON_REL).join(format!("{}.png", key));
    if p.is_file() { Some(p) } else { None }
}

/// AI 试穿：把模特全身照 + 每件所选单品作为多张参考图发给图生图，生成模特真实穿上这套衣服的全身照。
/// 同一（模特版本 + 单品组合）命中缓存直接返回（`cached: true`，秒出）；`force = true` 强制重新生成。
pub fn tryon_in(
    root: &Path,
    cfg: Option<&crate::config::Config>,
    item_ids: &[String],
    force: bool,
) -> Result<Value, String> {
    let gcfg = image_gen_config(cfg)?;
    ensure_root(root)?;
    let mut meta = load_meta(root)?;
    if meta.model.file.trim().is_empty() || !root.join(&meta.model.file).is_file() {
        return Err("还没有模特照片：请先生成专属模特或上传一张正面全身照，再试穿。".to_string());
    }
    let pool = all_items_with_defaults(&meta);
    let mut picked: Vec<WardrobeItem> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for raw in item_ids {
        let id = raw.trim();
        if id.is_empty() || seen.iter().any(|x| x == id) {
            continue;
        }
        seen.push(id.to_string());
        let Some(it) = pool.iter().find(|x| x.id == id) else {
            return Err(format!("找不到单品「{}」：它可能已被移出衣柜，请刷新衣柜后重试。", id));
        };
        if normalize_category(&it.category) == "other" {
            return Err(format!("「{}」还是「其他」分类：先在卡片下方改成 上衣 / 裤子 / 鞋子 等再试穿。", it.name));
        }
        picked.push(it.clone());
    }
    if picked.is_empty() {
        return Err("先选几件单品（或点「自动搭配」），再让 AI 试穿。".to_string());
    }
    if picked.len() > 8 {
        return Err("一次最多试穿 8 件单品：请少选几件再试。".to_string());
    }
    picked.sort_by(|a, b| {
        slot_order(&a.category)
            .cmp(&slot_order(&b.category))
            .then_with(|| a.id.cmp(&b.id))
    });
    let ids: Vec<String> = picked.iter().map(|it| it.id.clone()).collect();
    let rev = meta.model.revision;
    let key = tryon_key(rev, &ids);
    let rel = format!("{}/{}.png", TRYON_REL, key);
    let title = tryon_title(&picked.iter().collect::<Vec<_>>());
    let json_url = |png: &[u8]| format!("data:image/png;base64,{}", B64.encode(png));
    // 1) 命中缓存：秒出，不调用生图
    if !force && root.join(&rel).is_file() {
        if let Ok(bytes) = fs::read(root.join(&rel)) {
            if !meta.tryons.iter().any(|t| t.key == key) {
                meta.tryons.push(WardrobeTryon {
                    key: key.clone(),
                    item_ids: ids.clone(),
                    file: rel.clone(),
                    title: title.clone(),
                    created_at: now_str(),
                });
                let _ = save_meta(root, &mut meta);
            }
            return Ok(json!({
                "ok": true,
                "cached": true,
                "key": key,
                "itemIds": ids,
                "title": title,
                "revision": rev,
                "dataUrl": json_url(&bytes),
            }));
        }
    }
    // 2) 调图生图：第 1 张模特 + 后面每件单品各一张参考图
    let mut images: Vec<String> = Vec::with_capacity(1 + picked.len());
    images.push(data_url_file(&root.join(&meta.model.file))?);
    for it in &picked {
        if let Some(b) = recolored_image_bytes(root, &it.id) {
            images.push(format!("data:image/png;base64,{}", B64.encode(b)));
            continue;
        }
        if is_default_item(it) {
            let bytes = asset_bytes(&it.file)
                .ok_or_else(|| format!("系统默认衣物「{}」的资源缺失：请重新安装 / 更新 Forge 后重试。", it.name))?;
            images.push(
                data_url_bytes(bytes)
                    .ok_or_else(|| format!("系统默认衣物「{}」的图片无法识别：请重新安装 / 更新 Forge。", it.name))?,
            );
            continue;
        }
        let p = root.join(&it.file);
        if !p.is_file() {
            return Err(format!("单品「{}」的图片文件不见了（{}）：请重新导入这张图片后重试。", it.name, it.file));
        }
        images.push(data_url_file(&p)?);
    }
    let refs: Vec<&WardrobeItem> = picked.iter().collect();
    let prompt = tryon_prompt(&refs, &meta.model.variant);
    let size = image_size_for(&gcfg);
    let t0 = std::time::Instant::now();
    let bytes = image_api_call(&gcfg, &prompt, &images, size)?;
    let mut img = decode_image_bytes(&bytes)?;
    if image_looks_blank(&img) {
        return Err("AI 试穿返回的图片是空白 / 异常：请重试，或换一套单品再试。".to_string());
    }
    clean_watermark(&mut img);
    let png = encode_png_rgba(&img)?;
    fs::write(root.join(&rel), &png)
        .map_err(|e| format!("保存 AI 试穿结果失败（{}）：{}；请检查磁盘空间。", rel, e))?;
    meta.tryons.retain(|t| t.key != key);
    meta.tryons.push(WardrobeTryon {
        key: key.clone(),
        item_ids: ids.clone(),
        file: rel.clone(),
        title: title.clone(),
        created_at: now_str(),
    });
    // 超过上限：清理最旧的试穿缓存（应用生成的缓存文件，不是用户文件）
    while meta.tryons.len() > MAX_TRYONS {
        let old = meta.tryons.remove(0);
        if !old.file.trim().is_empty() {
            let p = root.join(&old.file);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
    }
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "cached": false,
        "key": key,
        "itemIds": ids,
        "title": title,
        "revision": rev,
        "tookMs": t0.elapsed().as_millis() as u64,
        "dataUrl": json_url(&png),
    }))
}

/// 古风套装整身 AI 试穿（以套装形式选择，不单独搭配）：
/// 参考图 = 模特全身照 + 套装封面（整套服装）+ 朝代共用配套件（发型 / 头饰 / 鞋，按文件去重）。
/// 缓存键 `r{rev}-hanset-{setId}`，与单品试穿共用 `tryon/` 缓存与「我的喜欢」。
pub fn hanfu_tryon_in(
    root: &Path,
    cfg: Option<&crate::config::Config>,
    set_id: &str,
    force: bool,
) -> Result<Value, String> {
    let set = crate::wardrobe_hanfu::find_set(set_id)
        .ok_or_else(|| format!("找不到古风套装「{}」：请刷新衣柜后重试。", set_id.trim()))?;
    let gcfg = image_gen_config(cfg)?;
    ensure_root(root)?;
    let mut meta = load_meta(root)?;
    if meta.model.file.trim().is_empty() || !root.join(&meta.model.file).is_file() {
        return Err("还没有模特照片：请先生成专属模特或上传一张正面全身照，再试穿。".to_string());
    }
    let rev = meta.model.revision;
    let ids = vec![format!("hanset-{}", set.id)];
    let key = tryon_key(rev, &ids);
    let rel = format!("{}/{}.png", TRYON_REL, key);
    let title = format!("古风套装 · {} · {}", set.dynasty_title, set.title);
    let json_url = |png: &[u8]| format!("data:image/png;base64,{}", B64.encode(png));
    // 1) 命中缓存：秒出，不调用生图
    if !force && root.join(&rel).is_file() {
        if let Ok(bytes) = fs::read(root.join(&rel)) {
            if !meta.tryons.iter().any(|t| t.key == key) {
                meta.tryons.push(WardrobeTryon {
                    key: key.clone(),
                    item_ids: ids.clone(),
                    file: rel.clone(),
                    title: title.clone(),
                    created_at: now_str(),
                });
                let _ = save_meta(root, &mut meta);
            }
            return Ok(json!({
                "ok": true,
                "cached": true,
                "key": key,
                "itemIds": ids,
                "title": title,
                "revision": rev,
                "setId": set.id,
                "dataUrl": json_url(&bytes),
            }));
        }
    }
    // 2) 组装参考图：第 1 张模特 + 第 2 张套装封面（整套服装）+ 之后每张配套件
    let mut images: Vec<String> = Vec::new();
    images.push(data_url_file(&root.join(&meta.model.file))?);
    let cover = crate::wardrobe_hanfu::asset_bytes(&set.cover)
        .ok_or_else(|| format!("古风套装「{}」的封面图缺失：请重新安装 / 更新 Forge 后重试。", set.title))?;
    images.push(
        data_url_bytes(cover)
            .ok_or_else(|| "古风套装封面图无法识别：请重新安装 / 更新 Forge 后重试。".to_string())?,
    );
    for p in crate::wardrobe_hanfu::unique_parts(set) {
        let b = crate::wardrobe_hanfu::asset_bytes(&p.file)
            .ok_or_else(|| format!("古风套装配套件「{}」缺失：请重新安装 / 更新 Forge 后重试。", p.name))?;
        images.push(
            data_url_bytes(b)
                .ok_or_else(|| format!("古风套装配套件「{}」无法识别：请重新安装 / 更新 Forge 后重试。", p.name))?,
        );
    }
    let prompt = crate::wardrobe_hanfu::tryon_prompt(set);
    let size = image_size_for(&gcfg);
    let t0 = std::time::Instant::now();
    let bytes = image_api_call(&gcfg, &prompt, &images, size)?;
    let mut img = decode_image_bytes(&bytes)?;
    if image_looks_blank(&img) {
        return Err("AI 试穿返回的图片是空白 / 异常：请重试，或换一套古风套装再试。".to_string());
    }
    clean_watermark(&mut img);
    let png = encode_png_rgba(&img)?;
    fs::write(root.join(&rel), &png)
        .map_err(|e| format!("保存 AI 试穿结果失败（{}）：{}；请检查磁盘空间。", rel, e))?;
    meta.tryons.retain(|t| t.key != key);
    meta.tryons.push(WardrobeTryon {
        key: key.clone(),
        item_ids: ids.clone(),
        file: rel.clone(),
        title: title.clone(),
        created_at: now_str(),
    });
    while meta.tryons.len() > MAX_TRYONS {
        let old = meta.tryons.remove(0);
        if !old.file.trim().is_empty() {
            let p = root.join(&old.file);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
    }
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "cached": false,
        "key": key,
        "itemIds": ids,
        "title": title,
        "revision": rev,
        "setId": set.id,
        "tookMs": t0.elapsed().as_millis() as u64,
        "dataUrl": json_url(&png),
    }))
}

// ---------------------------------------------------------------------------
// 单测
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-wardrobe-{}-{}", tag, uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn categories_and_colors_are_normalized() {
        assert_eq!(normalize_category("TOP"), "top");
        assert_eq!(normalize_category("吊带"), "top");
        assert_eq!(normalize_category("开衫"), "outerwear");
        assert_eq!(normalize_category("连衣裙"), "dress");
        assert_eq!(normalize_category("长款连衣裙"), "dress");
        assert_eq!(normalize_category("阔腿裤"), "pants");
        assert_eq!(normalize_category("半身裙"), "skirt");
        assert_eq!(normalize_category("短裙"), "skirt");
        assert_eq!(normalize_category("A字裙"), "skirt");
        assert_eq!(normalize_category("长裙"), "maxi");
        assert_eq!(normalize_category("半身长裙"), "maxi");
        assert_eq!(normalize_category("及踝长裙"), "maxi");
        assert_eq!(normalize_category("运动鞋"), "shoes");
        assert_eq!(normalize_category("乐福鞋"), "shoes");
        assert_eq!(normalize_category("腋下包"), "bag");
        assert_eq!(normalize_category("项链"), "accessory");
        assert_eq!(normalize_category("未知分类"), "other");
        assert_eq!(category_label("shoes"), "鞋子");
        assert_eq!(category_label("maxi"), "长裙");
        assert_eq!(color_hex_for_name("藏青色"), "#26355c");
        assert_eq!(color_hex_for_name("红色"), "#d8394a");
        assert_eq!(color_name_from_rgb(240, 240, 240), "白");
        assert_eq!(color_name_from_rgb(20, 20, 22), "黑");
        assert_eq!(color_name_from_rgb(200, 30, 40), "红");
        assert_eq!(color_name_from_rgb(40, 60, 140), "蓝");
        assert_eq!(color_name_from_rgb(120, 80, 50), "棕");
    }

    #[test]
    fn bbox_normalization_handles_0_1_and_0_1000_and_garbage() {
        assert_eq!(normalize_bbox(&[0.25, 0.3, 0.4, 0.5]), Some([0.25, 0.3, 0.4, 0.5]));
        let b = normalize_bbox(&[335.0, 415.0, 345.0, 225.0]).unwrap();
        assert!((b[0] - 0.335).abs() < 1e-6 && (b[2] - 0.345).abs() < 1e-6, "{:?}", b);
        // 超出边界的被裁到画面内
        let c = normalize_bbox(&[0.8, 0.8, 0.4, 0.4]).unwrap();
        assert!((c[0] + c[2] - 1.0).abs() < 1e-6 && (c[1] + c[3] - 1.0).abs() < 1e-6);
        assert!(normalize_bbox(&[0.1, 0.1, 0.001, 0.001]).is_none());
        assert!(normalize_bbox(&[0.1, 0.2, 0.3]).is_none());
        // 模型偶发用 0~1000 坐标（如 335,415,345,225）→ 除 1000 后按画面边界裁剪
        let d = normalize_bbox(&[320.0, 400.0, 210.0, 300.0]).unwrap();
        assert!((d[0] - 0.32).abs() < 1e-6 && (d[2] - 0.21).abs() < 1e-6 && (d[3] - 0.3).abs() < 1e-6, "{:?}", d);
    }

    #[test]
    fn parse_detected_items_dedupes_and_sanitizes() {
        let v = json!({"items":[
            {"name":"白色衬衫","category":"上衣","color":"白色","style":["通勤","复古","简约","气质","多余"],"bbox":[0.3,0.3,0.3,0.3],"note":"细节"},
            {"name":"白色衬衫副本","category":"top","color":"白","style":[],"bbox":[0.31,0.31,0.29,0.29],"note":""},
            {"name":"黑色阔腿裤","category":"pants","color":"黑色","style":["工装"],"bbox":[0.2,0.5,0.4,0.4],"note":"高腰"},
            {"name":"坏框","category":"top","color":"红","bbox":[0.1,0.1,0.0001,0.0001]},
            {"name":"没有框","category":"shoes","color":"黑"}
        ]});
        let items = parse_detected_items(&v);
        assert_eq!(items.len(), 2, "{:?}", items.iter().map(|i| i.name.clone()).collect::<Vec<_>>());
        assert_eq!(items[0].category, "top");
        assert!(items[0].style.len() <= 4);
        assert_eq!(items[1].category, "pants");
        // 重叠时保留面积更大的（第二个框略小 → 保留第一个）
        assert_eq!(items[0].name, "白色衬衫");
    }

    #[test]
    fn parse_detected_items_classifies_long_skirt_and_refines_names() {
        let v = json!({"scene":"model","items":[
            {"name":"米白色高腰A字长裙","category":"skirt","color":"米","bbox":[0.1,0.2,0.3,0.4]},
            {"name":"碎花半身长裙","category":"dress","color":"花","bbox":[0.5,0.2,0.3,0.4]},
            {"name":"黑色高腰长裙","category":"长裙","color":"黑","bbox":[0.1,0.65,0.3,0.3]},
            {"name":"白色吊带连衣裙","category":"dress","color":"白","bbox":[0.5,0.65,0.3,0.3]},
            {"name":"蓝色牛仔裤","category":"other","color":"蓝","bbox":[0.2,0.1,0.2,0.2]},
            {"name":"白色毛毛乐福鞋","category":"鞋子","color":"白","bbox":[0.7,0.1,0.2,0.12]}
        ]});
        assert!(scene_is_model_like(&v), "scene=model 应判为模特穿搭照");
        let items = parse_detected_items(&v);
        let cat = |name: &str| items.iter().find(|i| i.name == name).map(|i| i.category.clone());
        assert_eq!(cat("米白色高腰A字长裙").as_deref(), Some("maxi"), "标成半身裙的长裙应归长裙");
        assert_eq!(cat("碎花半身长裙").as_deref(), Some("maxi"), "标成连衣裙的半身长裙应纠正为长裙");
        assert_eq!(cat("黑色高腰长裙").as_deref(), Some("maxi"), "长裙分类词应归一成 maxi");
        assert_eq!(cat("白色吊带连衣裙").as_deref(), Some("dress"));
        assert_eq!(cat("蓝色牛仔裤").as_deref(), Some("pants"), "category 含糊时按名称兜底");
        assert_eq!(cat("白色毛毛乐福鞋").as_deref(), Some("shoes"));
        assert!(scene_is_model_like(&json!({"scene":"product"})) == false);
        assert!(scene_is_model_like(&json!({})) == false);
    }

    #[test]
    fn garment_extract_prompt_is_category_specific_and_white_bg() {
        let mk = |name: &str, cat: &str| DetectedItem {
            name: name.into(), category: cat.into(), color: "蓝".into(), style: vec![], note: String::new(), bbox: [0.0, 0.0, 1.0, 1.0],
        };
        let top = garment_extract_prompt(&mk("雾霾蓝V领系带长袖上衣", "top"));
        assert!(top.contains("雾霾蓝V领系带长袖上衣") && top.contains("纯白色背景"));
        assert!(top.contains("不要人物") && top.contains("不要拼接图") && top.contains("不要水印"), "{}", top);
        let skirt = garment_extract_prompt(&mk("黑色百褶短裙", "skirt"));
        assert!(skirt.contains("半身裙") && skirt.contains("不是连衣裙") && skirt.contains("不要生成上半身"), "{}", skirt);
        // 名称里带「长裙」的即使分类标成 skirt 也按半身长裙提取
        let maxi = garment_extract_prompt(&mk("米白色高腰A字长裙", "skirt"));
        assert!(maxi.contains("半身长裙（长裙）") && maxi.contains("不要生成上半身、上衣或连衣裙"), "{}", maxi);
        let shoes = garment_extract_prompt(&mk("白色毛毛乐福鞋", "shoes"));
        assert!(shoes.contains("白色毛毛乐福鞋") && shoes.contains("一双鞋"), "{}", shoes);
    }

    #[test]
    fn photo_scene_detection_and_flatlay_cutout() {
        let mk_img = |w: u32, h: u32, mut f: Box<dyn FnMut(u32, u32) -> [u8; 4]>| {
            let mut px = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    px.extend_from_slice(&f(x, y));
                }
            }
            crate::game_anim_demo::ImageRgba { w, h, px }
        };
        // 纯色底商品图：边框主色占比高 → 不是实景
        let solid = mk_img(80, 80, Box::new(|_, _| [240, 238, 230, 255]));
        assert!(!photo_is_scene_like(&solid));
        // 边框颜色五花八门 → 实景 / 模特照
        let palette = [[220u8, 60, 40], [40, 80, 200], [40, 170, 70], [230, 210, 60], [20, 20, 20], [245, 245, 245]];
        let scene = mk_img(120, 120, Box::new(move |x, y| {
            if x < 4 || y < 4 || x >= 116 || y >= 116 {
                let c = palette[((x + y) % 6) as usize];
                [c[0], c[1], c[2], 255]
            } else {
                [200, 200, 200, 255]
            }
        }));
        assert!(photo_is_scene_like(&scene), "杂色边框应判为实景 / 模特照");
        // 已经透明底的 PNG 素材不算实景
        let transparent = mk_img(60, 60, Box::new(|x, y| {
            if (20..40).contains(&x) && (20..40).contains(&y) { [50, 90, 140, 255] } else { [0, 0, 0, 0] }
        }));
        assert!(!photo_is_scene_like(&transparent));

        // 白底平铺 AI 提取图：柔和浅灰投影（渐变）能被抠掉（普通抠图会留下灰边），衣物本体保留
        let white_flat = mk_img(200, 200, Box::new(|x, y| {
            let garment = (60..140).contains(&x) && (50..150).contains(&y);
            if garment {
                return [70, 110, 140, 255];
            }
            let dx = if x < 60 { 60 - x } else if x >= 140 { x - 139 } else { 0 };
            let dy = if y < 50 { 50 - y } else if y >= 150 { y - 149 } else { 0 };
            let dist = ((dx * dx + dy * dy) as f64).sqrt();
            if dist < 34.0 {
                // 柔和投影：贴衣物处最深（RGB 225），向外平滑渐变回纯白
                let t = (1.0 - dist / 34.0) as f32;
                let v = (255.0 - 30.0 * t).round().clamp(0.0, 255.0) as u8;
                [v, v, v, 255]
            } else {
                [255, 255, 255, 255]
            }
        }));
        let (normal, _) = wardrobe_cutout(&white_flat);
        // (52,100) 在衣物左侧 8px 的柔和投影里：普通抠图会留下不透明的灰边
        assert!(normal.px[((100 * 200) + 52) * 4 + 3] > 0, "普通抠图会保留浅灰投影（预期行为，供对比）");
        let (flat, was) = cutout_impl(&white_flat, true);
        assert!(was);
        assert_eq!(flat.px[((100 * 200) + 52) * 4 + 3], 0, "平铺抠图应把浅灰投影抠成透明");
        // 贴衣物 5px 的投影会被羽化成半透明过渡带（不再是硬灰边）
        assert!(flat.px[((100 * 200) + 55) * 4 + 3] < 200, "贴边投影应羽化成半透明");
        assert_eq!(flat.px[((100 * 200) + 100) * 4 + 3], 255, "衣物本体必须保留");
        assert!(flatlay_cutout(&white_flat).is_some());

        // 细小配饰（项链）：只占画面 ~1.5%，普通抠图因 >95% 背景被拒，平铺抠图仍能抠出
        let mut sparse = mk_img(256, 256, Box::new(|_, _| [255, 255, 255, 255]));
        for i in 20..236usize {
            for d in 0..8usize {
                let idx = (((i.min(255) * 256) + (i.min(255) + d).min(255)) * 4) as usize;
                sparse.px[idx] = 120;
                sparse.px[idx + 1] = 125;
                sparse.px[idx + 2] = 135;
            }
        }
        assert!(!wardrobe_cutout(&sparse).1, "普通抠图会拒绝 >95% 背景的稀疏单品");
        let out = flatlay_cutout(&sparse).expect("平铺抠图应支持细小配饰");
        assert!(out.w >= 150 && out.h >= 150 && out.w <= 256 && out.h <= 256, "{}x{}", out.w, out.h);
        assert_eq!(out.px[3], 0, "裁剪后的四角应为透明");
        // 纯白空白图不能当成功
        let blank = mk_img(256, 256, Box::new(|_, _| [255, 255, 255, 255]));
        assert!(flatlay_cutout(&blank).is_none(), "纯白空白图必须被拒");
    }

    #[test]
    fn pick_json_object_handles_fences_and_noise() {
        let v = pick_json_object("```json\n{\"items\":[{\"name\":\"红开衫\"}]}\n```").unwrap();
        assert_eq!(v["items"][0]["name"], "红开衫");
        let v2 = pick_json_object("好的，结果如下：{\"items\":[]} 完毕").unwrap();
        assert_eq!(v2["items"].as_array().unwrap().len(), 0);
        assert!(pick_json_object("no json here").is_none());
    }

    #[test]
    fn image_helpers_cutout_trim_resize_and_palette() {
        // 造一张 120×120 纯白底 + 中间红色矩形的 PNG
        let (w, h) = (120u32, 120u32);
        let mut px = vec![250u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i] = 250; px[i + 1] = 248; px[i + 2] = 242; px[i + 3] = 255;
                if (30..90).contains(&x) && (25..95).contains(&y) {
                    px[i] = 210; px[i + 1] = 40; px[i + 2] = 50;
                }
            }
        }
        let img = crate::game_anim_demo::ImageRgba { w, h, px };
        let (cut, was) = wardrobe_cutout(&img);
        assert!(was);
        let trimmed = trim_alpha(&cut, 2);
        assert!(trimmed.w <= 70 && trimmed.h <= 80, "{}x{}", trimmed.w, trimmed.h);
        let corner_alpha = cut.px[3];
        assert_eq!(corner_alpha, 0, "纯色底四角应透明");
        let small = fit_within(&cut, 48);
        assert!(small.w.max(small.h) <= 48);
        let pal = dominant_palette(&cut, 2);
        assert!(pal.len() >= 1 && pal[0].starts_with('#'), "{:?}", pal);
        const _: fn(&[f64]) -> Option<[f64; 4]> = normalize_bbox;
    }

    #[test]
    fn heuristic_bbox_skips_black_bars_of_phone_screenshot() {
        // 模拟 1320×2120 截图：上下黑条 + 中间米色底 + 中央深色衣服块
        let (w, h) = (200u32, 320u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let (r, g, b) = if y < 52 || y >= 268 { (8, 8, 10) } else { (238, 232, 220) };
                px[i] = r; px[i + 1] = g; px[i + 2] = b; px[i + 3] = 255;
                if (78..122).contains(&x) && (110..210).contains(&y) {
                    px[i] = 40; px[i + 1] = 50; px[i + 2] = 110;
                }
            }
        }
        let img = crate::game_anim_demo::ImageRgba { w, h, px };
        let b = heuristic_bbox(&img).expect("应框出主体");
        assert!(b[1] > 0.14, "顶部黑条不应在框内: {:?}", b);
        assert!(b[1] + b[3] < 0.85, "底部黑条不应在框内: {:?}", b);
        assert!(b[0] > 0.25 && b[2] < 0.4, "{:?}", b);
    }

    #[test]
    fn import_fallback_heuristic_archives_item_and_crud_works() {
        let root = tmp_root("crud");
        // 生成一张模拟购物截图（上下黑边 + 米色底 + 红色衣物）写入临时文件
        let (w, h) = (220u32, 360u32);
        let mut px = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let (r, g, b) = if y < 60 || y >= 300 { (6, 6, 8) } else { (240, 234, 222) };
                px[i] = r; px[i + 1] = g; px[i + 2] = b; px[i + 3] = 255;
                if (70..150).contains(&x) && (110..250).contains(&y) {
                    px[i] = 205; px[i + 1] = 42; px[i + 2] = 53;
                }
            }
        }
        let img = crate::game_anim_demo::ImageRgba { w, h, px };
        let src_path = root.join("test-shot.png");
        fs::write(&src_path, encode_png_rgba(&img).unwrap()).unwrap();
        // cfg=None → 本地兜底（不调网关）
        let res = import_photo_in(&root, None, src_path.to_str().unwrap()).unwrap();
        assert_eq!(res["ok"], true);
        assert_eq!(res["vision"], false);
        assert_eq!(res["addedCount"], 1);
        let added = &res["added"][0];
        let id = added["id"].as_str().unwrap().to_string();
        assert_eq!(added["category"], "other");
        assert!(added["preview"].as_str().unwrap().starts_with("data:image/png;base64,"));
        assert!(root.join(added["file"].as_str().unwrap()).is_file());
        assert!(root.join(added["source"].as_str().unwrap()).is_file(), "原图副本应存 sources/");

        // 状态：用户导入 1 件 + 内置系统默认 117 件（origin=default）
        let st = state_in(&root).unwrap();
        let all_items = st["items"].as_array().unwrap();
        let user_items: Vec<&Value> = all_items.iter().filter(|x| x["origin"] != "default").collect();
        let def_items: Vec<&Value> = all_items.iter().filter(|x| x["origin"] == "default").collect();
        assert_eq!(user_items.len(), 1);
        assert_eq!(def_items.len(), 117, "系统默认衣物应为 117 件");
        assert_eq!(st["stats"]["total"], 118);
        assert!(st["profile"]["avoidColors"].is_array());
        assert_eq!(user_items[0]["season"].as_str().is_some(), true, "单品应带季节分组");

        // 修改分类 / 名称 / 收藏
        let upd = update_item_in(&root, &id, &json!({"category":"pants","name":"红色工装裤","favorite":true})).unwrap();
        assert_eq!(upd["item"]["category"], "pants");
        assert_eq!(upd["item"]["categoryLabel"], "裤子");
        assert_eq!(upd["item"]["name"], "红色工装裤");
        assert_eq!(upd["item"]["favorite"], true);

        // 单件透明 PNG
        let png = item_png_in(&root, &id).unwrap();
        assert!(png["dataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"));

        // 偏好保存（字符串逗号分隔也能归一成数组）
        let saved = save_profile_in(&root, &json!({"city":"广州","body":"肩膀宽","avoidColors":"荧光绿, 橙色","styles":["复古","通勤","复古"]})).unwrap();
        let prof = &saved["profile"];
        assert_eq!(prof["city"], "广州");
        assert_eq!(prof["avoidColors"], json!(["荧光绿", "橙色"]));
        assert_eq!(prof["styles"], json!(["复古", "通勤"]));

        // 搭配反馈
        let fb = record_outfit_in(&root, &json!({"title":"红色工装裤 + 白T","reason":"测试","itemIds":[id]}), "like").unwrap();
        assert_eq!(fb["kind"], "like");
        let fb_bad = record_outfit_in(&root, &json!({}), "nope");
        assert!(fb_bad.is_err());
        let st2 = state_in(&root).unwrap();
        assert_eq!(st2["outfits"].as_array().unwrap().len(), 1);

        // 移出衣柜：移到 trash/，sources/ 原图仍在
        let rm = remove_item_in(&root, &id).unwrap();
        assert_eq!(rm["total"], 0);
        assert!(root.join("sources").read_dir().unwrap().next().is_some(), "原图副本应保留");
        assert!(!root.join(THUMBS_REL).join(format!("{}.png", id)).exists());
        assert!(remove_item_in(&root, &id).is_err());
        assert!(update_item_in(&root, &id, &json!({"name":"x"})).is_err());

        // 拒绝不存在的文件 / 不支持的格式
        assert!(import_photo_in(&root, None, "/no/such/file.jpg").is_err());
        let txt = root.join("a.txt");
        fs::write(&txt, b"x").unwrap();
        assert!(import_photo_in(&root, None, txt.to_str().unwrap()).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "live：真实调用本机视觉网关拆解 /Users/ysanyu/Desktop/img 测试图片并归档到默认衣柜（手动运行 cargo test --lib wardrobe::tests::live_import -- --ignored --nocapture）"]
    fn live_import_user_test_images() {
        let root = PathBuf::from(default_work_root());
        let cfg_path = home_dir()
            .map(|h| h.join("Library/Application Support/com.forge.workbench/forge-config.json"))
            .unwrap();
        let cfg: crate::config::Config = fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let dir = PathBuf::from("/Users/ysanyu/Desktop/img");
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| matches!(p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp"))
            .collect();
        files.sort();
        for f in files {
            let t = std::time::Instant::now();
            match import_photo_in(&root, Some(&cfg), f.to_str().unwrap()) {
                Ok(v) => {
                    eprintln!("✓ {} ({:.1}s) → {} 件（vision={}）：", f.file_name().unwrap().to_string_lossy(), t.elapsed().as_secs_f32(), v["addedCount"], v["vision"]);
                    for it in v["added"].as_array().cloned().unwrap_or_default() {
                        eprintln!("   - {} [{}] 颜色={} 文件={}", it["name"], it["category"], it["color"], it["file"]);
                    }
                }
                Err(e) => eprintln!("✗ {}：{}", f.file_name().unwrap().to_string_lossy(), e),
            }
        }
        let st = state_in(&root).unwrap();
        eprintln!("TOTAL ITEMS = {}", st["stats"]["total"]);
        eprintln!("WORK_ROOT = {}", root.display());
        assert!(st["stats"]["total"].as_u64().unwrap_or(0) >= 1, "应至少归档 1 件单品");
    }

    #[test]
    fn vision_status_reports_local_gateway_only() {
        let mut cfg = crate::config::Config::default();
        assert_eq!(vision_status(Some(&cfg))["available"], false);
        cfg.image_provider = Some("local".into());
        cfg.local_image_api_key = Some("k".into());
        cfg.local_image_base_url = Some("http://127.0.0.1:7863/v1".into());
        assert_eq!(vision_status(Some(&cfg))["available"], true);
        // 非本机地址绝不发图
        cfg.local_image_base_url = Some("https://ark.cn-beijing.volces.com/api/v3".into());
        // doubao_config_from 会把本地通道的 ark 地址回退到 127.0.0.1
        assert_eq!(vision_status(Some(&cfg))["available"], true);
    }

    #[test]
    fn image_gen_status_reports_provider_without_key() {
        let mut cfg = crate::config::Config::default();
        let st = image_gen_status(Some(&cfg));
        assert_eq!(st["available"], false);
        assert!(st["note"].as_str().unwrap().contains("图像生成"), "未配置时提示去设置 → 图像生成");
        cfg.image_provider = Some("local".into());
        cfg.local_image_api_key = Some("k".into());
        cfg.local_image_base_url = Some("http://127.0.0.1:7863/v1".into());
        let st = image_gen_status(Some(&cfg));
        assert_eq!(st["available"], true);
        assert_eq!(st["provider"], "local");
        assert!(st["model"].as_str().unwrap().contains("hunyuan-image-alpha-edit"), "本地网关应使用 -edit 模型试穿");
        assert!(!st.to_string().contains("\"k\""), "状态里不能回传 Key");
    }

    #[test]
    fn model_prompt_and_tryon_prompt_cover_fit_and_orientation() {
        let p = model_prompt("female");
        assert!(p.contains("全身") && p.contains("浅灰") && p.contains("正面站立"), "模特提示词要写清全身 / 正面 / 影棚背景");
        assert!(p.contains("童颜巨乳") && p.contains("丸子头") && p.contains("白幼瘦"), "女模特默认形象应为 童颜巨乳 / 丸子头 / 白幼瘦: {}", p);
        assert!(model_prompt("male").contains("男性") && !model_prompt("male").contains("丸子头"));
        let top = WardrobeItem {
            id: "t1".into(),
            name: "碎花抹胸上衣".into(),
            category: "top".into(),
            color: "花色".into(),
            note: "米底碎花无肩带抹胸".into(),
            ..Default::default()
        };
        let pants = WardrobeItem {
            id: "p1".into(),
            name: "深蓝工装阔腿裤".into(),
            category: "pants".into(),
            color: "蓝".into(),
            note: "高腰工装口袋阔腿长裤".into(),
            ..Default::default()
        };
        let cardigan = WardrobeItem {
            id: "o1".into(),
            name: "红色长袖短款开衫".into(),
            category: "outerwear".into(),
            color: "红".into(),
            note: "长袖开衫".into(),
            ..Default::default()
        };
        let refs = vec![&top, &pants, &cardigan];
        let prompt = tryon_prompt(&refs, "female");
        assert!(prompt.contains("参考图共 4 张") && prompt.contains("第 1 张是正面站立的模特"), "{}", prompt);
        assert!(prompt.contains("第 2 张是「碎花抹胸上衣」") && prompt.contains("第 3 张是「深蓝工装阔腿裤」"), "{}", prompt);
        assert!(prompt.contains("上缘在腋下水平线附近") && prompt.contains("不要上下颠倒"), "抹胸要写清穿在胸部且方向正确: {}", prompt);
        assert!(prompt.contains("前襟自然敞开"), "开衫要写清叠穿敞开: {}", prompt);
        assert!(prompt.contains("裤腰在自然腰线") && prompt.contains("裤脚垂到脚踝"), "{}", prompt);
        assert!(prompt.contains("白色吊带背心") && prompt.contains("浅灰色短裤") && prompt.contains("完全替换"), "{}", prompt);
        assert!(prompt.contains("不要拼接图") && prompt.contains("不要水印"), "必须要求单人全身照而不是拼接图: {}", prompt);
        // 只选配饰：保留打底衣物
        let bag = WardrobeItem { id: "b1".into(), name: "银色串珠腋下包".into(), category: "bag".into(), note: "单肩挎在右侧腋下".into(), ..Default::default() };
        let neck = WardrobeItem { id: "a1".into(), name: "银色细链项链".into(), category: "accessory".into(), note: "锁骨处细项链".into(), ..Default::default() };
        let only_acc = tryon_prompt(&[&bag, &neck], "female");
        assert!(only_acc.contains("保留不变"), "只选配饰时应保留原来的打底衣物: {}", only_acc);
        assert!(only_acc.contains("腋下腰侧") && only_acc.contains("锁骨位置"), "{}", only_acc);
        // 男模的打底描述
        let male_prompt = tryon_prompt(&[&top], "male");
        assert!(male_prompt.contains("白色短袖 T 恤"), "{}", male_prompt);
        // 长裙（半身长裙）不是连衣裙：穿在腰部以下、与上衣分开搭配；算下装替换
        assert_eq!(slot_order("maxi"), 2, "长裙按「下装」排在试穿提示词里");
        let maxi = WardrobeItem {
            id: "m1".into(),
            name: "米白色高腰长裙".into(),
            category: "maxi".into(),
            color: "米".into(),
            note: "垂坠及踝半身长裙".into(),
            ..Default::default()
        };
        let wi = wearing_instruction(&maxi);
        assert!(wi.contains("半身长裙") && wi.contains("不是连衣裙") && wi.contains("不要把长裙当连衣裙"), "{}", wi);
        let long_prompt = tryon_prompt(&[&top, &maxi], "female");
        assert!(long_prompt.contains("米白色高腰长裙") && long_prompt.contains("长裙（长裙，不是连衣裙）"), "{}", long_prompt);
        assert!(long_prompt.contains("浅灰色短裤被新穿的下装完全替换"), "长裙属于下装，要替换打底短裤: {}", long_prompt);
    }

    #[test]
    fn tryon_key_is_stable_and_filename_safe() {
        let a = vec!["w-abc123".to_string(), "w-def456".to_string()];
        let k = tryon_key(3, &a);
        assert_eq!(k, "r3-w-abc123-w-def456");
        assert!(k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_ne!(tryon_key(3, &a), tryon_key(4, &a), "换模特后缓存键必须变化");
        let weird = vec!["../etc/passwd".to_string()];
        assert!(!tryon_key(1, &weird).contains('/'), "缓存键不能含路径分隔符");
    }

    #[test]
    fn clean_watermark_removes_bottom_right_text_and_keeps_subject() {
        // 模拟 400×600 浅灰背景 + 中间深色人形 + 右下角白色水印
        let (w, h) = (400u32, 600u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i] = 200; px[i + 1] = 200; px[i + 2] = 200; px[i + 3] = 255;
                if (150..250).contains(&x) && (60..520).contains(&y) {
                    px[i] = 60; px[i + 1] = 40; px[i + 2] = 30;
                }
                // 右下角水印（约 95% 高度以下、85% 宽度以右）
                if y >= (h as f64 * 0.96) as u32 && x >= (w as f64 * 0.85) as u32 {
                    px[i] = 255; px[i + 1] = 255; px[i + 2] = 255;
                }
            }
        }
        let mut img = crate::game_anim_demo::ImageRgba { w, h, px };
        clean_watermark(&mut img);
        let at = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            [img.px[i], img.px[i + 1], img.px[i + 2]]
        };
        let corner = at(w - 5, h - 5);
        assert!((corner[0] as i32 - 200).abs() <= 6 && (corner[1] as i32 - 200).abs() <= 6, "水印区应被背景色铺平: {:?}", corner);
        // 人物底部（脚）不受影响
        assert_eq!(at(200, 510), [60, 40, 30]);
        assert_eq!(at(200, 300), [60, 40, 30]);
    }

    #[test]
    fn blank_generation_is_rejected() {
        let (w, h) = (300u32, 400u32);
        let flat = crate::game_anim_demo::ImageRgba { w, h, px: vec![230u8; (w * h * 4) as usize] };
        assert!(image_looks_blank(&flat), "纯色应判为空白");
        let tiny = crate::game_anim_demo::ImageRgba { w: 64, h: 64, px: vec![0u8; 64 * 64 * 4] };
        assert!(image_looks_blank(&tiny), "过小应判为空白");
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = if (120..180).contains(&x) && (80..320).contains(&y) { 40u8 } else { 220u8 };
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let real = crate::game_anim_demo::ImageRgba { w, h, px };
        assert!(!image_looks_blank(&real), "有主体的图不应判为空白");
    }

    fn temp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-wardrobe-{}-{}", tag, uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample_png(w: u32, h: u32) -> Vec<u8> {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = if x > w / 4 && x < w * 3 / 4 && y > h / 6 && y < h * 5 / 6 { 50u8 } else { 225u8 };
                px.extend_from_slice(&[v, (v as u16 / 2) as u8, 180u8, 255]);
            }
        }
        encode_png_rgba(&crate::game_anim_demo::ImageRgba { w, h, px }).unwrap()
    }

    #[test]
    fn default_wardrobe_assets_are_bundled_with_seasons() {
        let items = default_items();
        assert_eq!(items.len(), 117, "系统默认衣物应为 117 件");
        let mut cats = std::collections::BTreeSet::new();
        let mut seasons = std::collections::BTreeSet::new();
        for it in items {
            assert!(!it.id.trim().is_empty() && it.id.starts_with("d-"), "id 应稳定生成：{}", it.id);
            assert!(!it.name.trim().is_empty());
            assert!(!it.color.trim().is_empty(), "{} 应带主色", it.name);
            assert!(asset_bytes(&it.file).is_some(), "缺少原图资源：{}", it.file);
            assert!(asset_bytes(&it.thumb).is_some(), "缺少缩略图资源：{}", it.thumb);
            assert!(matches!(it.category.as_str(), "top" | "outerwear" | "dress" | "pants" | "skirt" | "shoes" | "bag" | "accessory"));
            cats.insert(it.category.clone());
            seasons.insert(it.season.clone());
            assert!(matches!(it.season.as_str(), "春夏" | "春秋" | "秋冬" | "四季"));
        }
        assert_eq!(cats.len(), 8, "应覆盖 8 个分类");
        assert_eq!(seasons.len(), 4, "应覆盖 4 个季节分组");
        assert!(items.iter().filter(|i| i.season == "春夏").count() > 20);
        assert!(items.iter().filter(|i| i.season == "秋冬").count() >= 5);
    }

    #[test]
    fn default_item_color_override_and_protection_work() {
        let root = temp_root("color");
        let def_id = default_items()[0].id.clone();
        let def_name = default_items()[0].name.clone();
        // 默认衣物可调主色（只改主色）
        let r = set_item_color_in(&root, &def_id, "#123456").unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["origin"], "default");
        assert_eq!(r["recolored"], true);
        assert_eq!(r["item"]["colorHex"], "#123456");
        assert!(root.join(recolor_file_rel(&def_id)).is_file(), "改色后应生成 recolored/<id>.png");
        let (tbytes, tmime) = item_thumb_bytes(&root, &def_id).unwrap();
        assert_eq!(tmime, "image/png");
        assert!(tbytes.starts_with(&[0x89, b'P', b'N', b'G']), "改色后缩略图应换成重绘 PNG");
        let st = state_in(&root).unwrap();
        // 状态里前 117 件为默认衣物（没有用户衣物时）
        let it = st["items"].as_array().unwrap().iter().find(|x| x["id"] == def_id.as_str()).unwrap().clone();
        assert_eq!(it["colorHex"], "#123456");
        assert_eq!(it["preview"], "", "默认衣物不进状态预览");
        // 下次加载仍保持覆盖
        let meta = load_meta(&root).unwrap();
        assert_eq!(meta.default_colors.get(&def_id).map(String::as_str), Some("#123456"));
        // 非法颜色 / 不存在的单品
        assert!(set_item_color_in(&root, &def_id, "red").is_err());
        assert!(set_item_color_in(&root, "nope", "#ffffff").is_err());
        // 默认衣物不能改分类 / 移出
        assert!(update_item_in(&root, &def_id, &json!({"category": "pants"})).unwrap_err().contains("系统默认"));
        assert!(remove_item_in(&root, &def_id).is_err());
        // 用户衣物也能调主色（写回 item.color / color_hex）
        let src = root.join("src.png");
        fs::write(&src, sample_png(300, 400)).unwrap();
        let imp = import_photo_in(&root, None, src.to_str().unwrap()).unwrap();
        let uid = imp["added"][0]["id"].as_str().unwrap().to_string();
        let r2 = set_item_color_in(&root, &uid, "#cc3366").unwrap();
        assert_eq!(r2["origin"], "user");
        assert_eq!(r2["item"]["colorHex"], "#cc3366");
        assert!(r2["item"]["color"].as_str().unwrap().contains("红") || r2["item"]["color"].as_str().unwrap().contains("粉"));
        let _ = def_name;
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn recolor_garment_changes_main_color_and_keeps_background() {
        // 透明底 PNG：只改 alpha>0 的衣物像素
        let (w, h) = (60u32, 80u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 10..70 {
            for x in 10..50 {
                let i = ((y * w + x) * 4) as usize;
                let shade = 60 + ((x + y) % 20) as u8 * 3;
                px[i] = shade;
                px[i + 1] = shade + 10;
                px[i + 2] = 200;
                px[i + 3] = 255;
            }
        }
        let img = crate::game_anim_demo::ImageRgba { w, h, px };
        let out = recolor_garment(&img, "#e6c229").unwrap();
        assert_eq!(out.px[3], 0, "透明背景保持透明");
        let ci = ((40 * w + 30) * 4) as usize;
        assert!(out.px[ci] > 120 && out.px[ci + 1] > 90 && out.px[ci + 2] < 120, "衣物应变为黄色系: {:?}", &out.px[ci..ci + 3]);
        assert_eq!(out.px[ci + 3], 255, "alpha 保留");

        // 不透明白底图：背景保持白色，衣物区域改色
        let (w, h) = (120u32, 140u32);
        let mut px = vec![255u8; (w * h * 4) as usize];
        for a in px.chunks_exact_mut(4) {
            a[3] = 255;
        }
        for y in 30..110 {
            for x in 30..90 {
                let i = ((y * w + x) * 4) as usize;
                px[i] = 225;
                px[i + 1] = 225;
                px[i + 2] = 225;
            }
        }
        let img = crate::game_anim_demo::ImageRgba { w, h, px };
        let out = recolor_garment(&img, "#c23b2c").unwrap();
        let bg = ((2 * w + 2) * 4) as usize;
        assert_eq!(&out.px[bg..bg + 3], &[255, 255, 255], "背景应保持白色");
        let fg = ((70 * w + 60) * 4) as usize;
        assert!(out.px[fg] > 120 && out.px[fg] > out.px[fg + 1] + 60 && out.px[fg] > out.px[fg + 2] + 60, "衣物应染成红色: {:?}", &out.px[fg..fg + 3]);
        // 空图 / 非法颜色报错
        let empty = crate::game_anim_demo::ImageRgba { w: 4, h: 4, px: vec![0u8; 64] };
        assert!(recolor_garment(&empty, "#c23b2c").is_err());
        assert!(recolor_garment(&img, "red").is_err());
    }

    #[test]
    fn recolor_item_updates_png_thumb_and_evicts_tryons() {
        let root = temp_root("recolor-item");
        ensure_root(&root).unwrap();
        fs::create_dir_all(root.join(ITEMS_REL)).unwrap();
        fs::create_dir_all(root.join(THUMBS_REL)).unwrap();
        fs::create_dir_all(root.join(TRYON_REL)).unwrap();
        // 透明底红色矩形单品原图 + 缩略图
        let (w, h) = (80u32, 100u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 10..90 {
            for x in 10..70 {
                let i = ((y * w + x) * 4) as usize;
                px[i] = 210;
                px[i + 1] = 50;
                px[i + 2] = 60;
                px[i + 3] = 255;
            }
        }
        let orig_png = encode_png_rgba(&crate::game_anim_demo::ImageRgba { w, h, px }).unwrap();
        fs::write(root.join("items/w-r1.png"), &orig_png).unwrap();
        fs::write(root.join("thumbs/w-r1.png"), &orig_png).unwrap();
        fs::write(root.join("tryon/r1-w-r1.png"), &orig_png).unwrap();
        let meta_json = json!({
            "version": 1, "marker": WORK_MARKER,
            "items": [{"id": "w-r1", "name": "红色T恤", "category": "top", "color": "红色", "file": "items/w-r1.png", "thumb": "thumbs/w-r1.png", "origin": "user"}],
            "tryons": [{"key": "r1-w-r1", "itemIds": ["w-r1"], "file": "tryon/r1-w-r1.png", "title": "红色T恤", "createdAt": "2026-12-29 23:00:00"}]
        });
        fs::write(root.join(META_REL), meta_json.to_string()).unwrap();
        let r = set_item_color_in(&root, "w-r1", "#1e88e5").unwrap();
        assert_eq!(r["recolored"], true);
        assert_eq!(r["item"]["colorHex"], "#1e88e5");
        assert!(root.join("recolored/w-r1.png").is_file() && root.join("recolored/thumbs/w-r1.png").is_file());
        let (bytes, mime) = item_image_bytes(&root, "w-r1").unwrap();
        assert_eq!(mime, "image/png");
        assert_ne!(bytes, orig_png, "改色后大图应是重绘后的 PNG");
        let out_img = decode_png_rgba(&bytes).unwrap();
        let ci = ((50 * w + 40) * 4) as usize;
        assert!(out_img.px[ci + 2] > out_img.px[ci], "衣物应变蓝调: {:?}", &out_img.px[ci..ci + 3]);
        let (tbytes, _) = item_thumb_bytes(&root, "w-r1").unwrap();
        assert_ne!(tbytes, orig_png, "缩略图也应换新");
        // 含该单品的试穿缓存失效并删除文件
        let meta = load_meta(&root).unwrap();
        assert!(meta.tryons.is_empty(), "改色后含该单品的试穿缓存应清空");
        assert!(!root.join("tryon/r1-w-r1.png").exists());
        // 状态里该单品缩略图预览为改色后的（data URL）
        let st = state_in(&root).unwrap();
        let it = st["items"].as_array().unwrap().iter().find(|x| x["id"] == "w-r1").unwrap();
        assert_eq!(it["colorHex"], "#1e88e5");
        assert!(it["preview"].as_str().unwrap().starts_with("data:image/png;base64,"));
        // 再次改色仍从原图重绘（结果变化），原图文件不动
        let r2 = set_item_color_in(&root, "w-r1", "#2e7d32").unwrap();
        assert_eq!(r2["item"]["colorHex"], "#2e7d32");
        let (bytes2, _) = item_image_bytes(&root, "w-r1").unwrap();
        assert_ne!(bytes2, bytes);
        assert_eq!(fs::read(root.join("items/w-r1.png")).unwrap(), orig_png, "用户单品原图文件保持原样");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn model_library_generates_with_description_uploads_and_switches() {
        // 形象特征会进提示词
        let p = model_prompt_with("female", "身高 172cm、黑色长直发、戴眼镜");
        assert!(p.contains("黑色长直发") && p.contains("戴眼镜"), "形象特征应进入模特提示词");
        // 上传的模特用通用试穿文案
        let top = WardrobeItem { id: "t1".into(), name: "白色T恤".into(), category: "top".into(), ..Default::default() };
        let up_prompt = tryon_prompt(&[&top], "uploaded");
        assert!(up_prompt.contains("用户上传照片") && up_prompt.contains("真实相貌"), "{}", up_prompt);

        let root = temp_root("models");
        let img_a = root.join("me-a.png");
        let img_b = root.join("me-b.jpg"); // 故意用 .jpg 扩展名但写 PNG 内容：按文件魔数解码
        fs::write(&img_a, sample_png(320, 460)).unwrap();
        fs::write(&img_b, sample_png(300, 420)).unwrap();
        let r1 = model_upload_in(&root, img_a.to_str().unwrap()).unwrap();
        assert_eq!(r1["model"]["kind"], "uploaded");
        assert_eq!(r1["model"]["description"], "me-a.png");
        assert_eq!(r1["models"].as_array().unwrap().len(), 1);
        let id1 = r1["model"]["id"].as_str().unwrap().to_string();
        let rev1 = r1["model"]["revision"].as_u64().unwrap();
        let r2 = model_upload_in(&root, img_b.to_str().unwrap()).unwrap();
        let id2 = r2["model"]["id"].as_str().unwrap().to_string();
        let rev2 = r2["model"]["revision"].as_u64().unwrap();
        assert!(rev2 > rev1, "每次上传 / 生成分配新的唯一 revision");
        assert_eq!(r2["models"].as_array().unwrap().len(), 2);
        assert_ne!(id1, id2);
        assert!(r2["dataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"));
        // 原图没有被动过
        assert!(img_a.is_file() && img_b.is_file(), "上传不应移动 / 删除用户原始照片");
        // 切换回第一个
        let sel = model_select_in(&root, &id1).unwrap();
        assert_eq!(sel["unchanged"], false);
        assert_eq!(sel["model"]["id"], id1.as_str());
        let active_flags: Vec<(String, bool)> = sel["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m["id"].as_str().unwrap().to_string(), m["active"].as_bool().unwrap()))
            .collect();
        assert!(active_flags.iter().any(|(id, a)| id == &id1 && *a));
        assert!(active_flags.iter().any(|(id, a)| id == &id2 && !*a));
        // 旧模特文件保留，可切回
        let sel2 = model_select_in(&root, &id2).unwrap();
        assert_eq!(sel2["model"]["id"], id2.as_str());
        assert!(root.join(format!("{}/upload-r{}.png", MODEL_REL, rev1)).is_file());
        // 读指定模特图 + 默认取当前
        let png1 = model_png_in(&root, Some(&id1)).unwrap();
        assert_eq!(png1["id"], id1.as_str());
        assert!(png1["dataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"));
        let cur = model_png_in(&root, None).unwrap();
        assert_eq!(cur["id"], id2.as_str());
        assert!(model_select_in(&root, "nope").is_err());
        // 衣柜状态里带 models 列表
        let st = state_in(&root).unwrap();
        assert_eq!(st["models"].as_array().unwrap().len(), 2);
        assert_eq!(st["model"]["id"], id2.as_str());
        // 删除当前模特 → 自动切到剩余最新的模特；模特图移到 trash/model/ 保留
        let rm = model_remove_in(&root, &id2).unwrap();
        assert_eq!(rm["removed"], id2.as_str());
        assert_eq!(rm["model"]["id"], id1.as_str(), "删除当前模特应自动切到剩余模特");
        assert_eq!(rm["models"].as_array().unwrap().len(), 1);
        assert!(!root.join(format!("{}/upload-r{}.png", MODEL_REL, rev2)).exists());
        assert!(root.join("trash/model").read_dir().map(|mut d| d.next().is_some()).unwrap_or(false), "删除的模特图应移到 trash/model 保留");
        assert!(img_b.is_file(), "删除模特不能动用户原始照片");
        let rm2 = model_remove_in(&root, &id1).unwrap();
        assert_eq!(rm2["model"]["exists"], false, "删除最后一个模特后当前模特应为空");
        assert_eq!(rm2["models"].as_array().unwrap().len(), 0);
        assert!(model_remove_in(&root, "nope").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_single_model_is_migrated_into_library() {
        let root = temp_root("legacy-model");
        ensure_root(&root).unwrap();
        fs::write(root.join("model/female-r1.png"), sample_png(300, 450)).unwrap();
        let legacy = json!({
            "version": 1, "marker": WORK_MARKER,
            "model": {"revision": 1, "variant": "female", "file": "model/female-r1.png", "createdAt": "2026-12-29 10:00:00", "width": 300, "height": 450}
        });
        fs::write(root.join(META_REL), legacy.to_string()).unwrap();
        let st = state_in(&root).unwrap();
        let models = st["models"].as_array().unwrap();
        assert_eq!(models.len(), 1, "旧单模数据应迁移进模特库");
        assert_eq!(models[0]["id"], "female-r1");
        assert_eq!(models[0]["kind"], "generated");
        assert_eq!(models[0]["active"], true);
        assert_eq!(st["model"]["id"], "female-r1");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn favorites_add_pin_remove_and_dedupe() {
        let root = temp_root("fav");
        ensure_root(&root).unwrap();
        fs::write(root.join("tryon/r2-t1-p1.png"), sample_png(200, 300)).unwrap();
        let meta_json = json!({
            "version": 1, "marker": WORK_MARKER,
            "tryons": [{"key": "r2-t1-p1", "itemIds": ["t1", "p1"], "file": "tryon/r2-t1-p1.png", "title": "白色T恤 + 黑色西裤", "createdAt": "2026-12-29 22:00:00"}]
        });
        fs::write(root.join(META_REL), meta_json.to_string()).unwrap();
        // 缺 key / 不存在的成片
        assert!(favorite_add_in(&root, "").is_err());
        assert!(favorite_add_in(&root, "r9-nope").is_err());
        let r = favorite_add_in(&root, "r2-t1-p1").unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["already"], false);
        assert_eq!(r["favorite"]["revision"], 2, "revision 从 tryon key 解析");
        assert!(root.join("favorites/r2-t1-p1.png").is_file());
        assert!(favorite_file_path(&root, "r2-t1-p1").is_some());
        // 重复喜欢不重复添加
        let r2 = favorite_add_in(&root, "r2-t1-p1").unwrap();
        assert_eq!(r2["already"], true);
        assert_eq!(r2["favorites"].as_array().unwrap().len(), 1);
        // 再加一条并置顶 → 排序置顶在前
        fs::write(root.join("tryon/r2-t2.png"), sample_png(200, 300)).unwrap();
        let mut meta = load_meta(&root).unwrap();
        meta.tryons.push(WardrobeTryon { key: "r2-t2".into(), item_ids: vec!["t2".into()], file: "tryon/r2-t2.png".into(), title: "白色衬衫".into(), created_at: "2026-12-29 22:05:00".into() });
        save_meta(&root, &mut meta).unwrap();
        favorite_add_in(&root, "r2-t2").unwrap();
        let pinned = favorite_pin_in(&root, "r2-t1-p1", true).unwrap();
        assert_eq!(pinned["favorites"][0]["key"], "r2-t1-p1");
        assert_eq!(pinned["favorites"][0]["pinned"], true);
        assert!(favorite_pin_in(&root, "nope", true).is_err());
        // 取消收藏 → 收藏图移到 trash/favorites 保留
        let rm = favorite_remove_in(&root, "r2-t1-p1").unwrap();
        assert_eq!(rm["removed"], true);
        assert_eq!(rm["favorites"].as_array().unwrap().len(), 1);
        assert!(!root.join("favorites/r2-t1-p1.png").exists());
        assert!(root.join("trash/favorites/r2-t1-p1.png").is_file());
        assert!(favorite_file_path(&root, "r2-t1-p1").is_none());
        assert!(favorite_remove_in(&root, "../x").is_err(), "非法 key 拒绝（防路径穿越）");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "live：真实调用本机生图网关生成专属模特 + 用测试衣柜的抹胸 / 裤子 / 开衫做一次 AI 试穿（手动运行 cargo test --lib wardrobe::tests::live_model_and_tryon -- --ignored --nocapture）"]
    fn live_model_and_tryon_for_real_wardrobe() {
        let root = PathBuf::from(default_work_root());
        let cfg_path = home_dir()
            .map(|h| h.join("Library/Application Support/com.forge.workbench/forge-config.json"))
            .unwrap();
        let cfg: crate::config::Config = fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let m = model_generate_in(&root, Some(&cfg), "female", "").expect("生成模特");
        eprintln!("MODEL rev={} size={}x{} file={}", m["model"]["revision"], m["model"]["width"], m["model"]["height"], m["model"]["file"]);
        let st = state_in(&root).unwrap();
        let items = st["items"].as_array().cloned().unwrap_or_default();
        let pick = |name: &str| {
            items
                .iter()
                .find(|it| it["name"].as_str().unwrap_or("").contains(name))
                .and_then(|it| it["id"].as_str().map(str::to_string))
        };
        let mut ids: Vec<String> = Vec::new();
        for part in ["抹胸", "阔腿裤", "开衫"] {
            if let Some(id) = pick(part) {
                ids.push(id);
            }
        }
        eprintln!("TRYON items = {:?}", ids);
        let r = tryon_in(&root, Some(&cfg), &ids, false).expect("AI 试穿");
        eprintln!("TRYON ok cached={} key={} title={} took={}ms", r["cached"], r["key"], r["title"], r["tookMs"]);
        // 第二次同组合应命中缓存
        let r2 = tryon_in(&root, Some(&cfg), &ids, false).expect("AI 试穿缓存");
        assert_eq!(r2["cached"], true, "同一组合第二次应命中缓存");
        assert!(r["dataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"));
    }

    #[test]
    #[ignore = "live：模特穿搭照拆解——WD_TEST_PHOTO=<模特穿搭照> WD_TEST_ROOT=<临时衣柜> cargo test --lib wardrobe::tests::live_import_model_outfit_photo -- --ignored --nocapture"]
    fn live_import_model_outfit_photo() {
        let Ok(photo) = std::env::var("WD_TEST_PHOTO") else {
            eprintln!("跳过：请设置 WD_TEST_PHOTO 指向一张模特穿搭照（如对镜自拍 / 街拍）");
            return;
        };
        let root = PathBuf::from(
            std::env::var("WD_TEST_ROOT")
                .unwrap_or_else(|_| std::env::temp_dir().join("forge-wardrobe-live-model").to_string_lossy().to_string()),
        );
        let _ = fs::remove_dir_all(&root);
        let cfg_path = home_dir()
            .map(|h| h.join("Library/Application Support/com.forge.workbench/forge-config.json"))
            .unwrap();
        let cfg: crate::config::Config = fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let res = import_photo_in(&root, Some(&cfg), &photo).unwrap();
        eprintln!("message = {}", res["message"]);
        let added = res["added"].as_array().cloned().unwrap_or_default();
        let cats: Vec<String> = added.iter().map(|it| it["category"].as_str().unwrap_or("").to_string()).collect();
        eprintln!("categories = {:?}, aiExtracted = {}", cats, res["aiExtracted"]);
        for it in &added {
            eprintln!(
                "  - {} [{}] 颜色={} extracted={} cutout={}",
                it["name"], it["category"], it["color"], it["extracted"], it["cutout"]
            );
        }
        assert!(added.len() >= 3, "模特穿搭照至少应拆出 上衣 + 下装 + 鞋子：{}", res["message"]);
        assert!(cats.iter().any(|c| matches!(c.as_str(), "top" | "outerwear" | "dress")), "应拆出上衣类：{:?}", cats);
        assert!(cats.iter().any(|c| matches!(c.as_str(), "pants" | "skirt" | "maxi")), "应拆出裤子 / 裙子 / 长裙：{:?}", cats);
        assert!(cats.iter().any(|c| c == "shoes"), "应拆出鞋子：{:?}", cats);
        assert!(res["aiExtracted"].as_u64().unwrap_or(0) >= 1, "模特穿搭照应逐件 AI 提取成白底单品图：{}", res["message"]);
    }
}
