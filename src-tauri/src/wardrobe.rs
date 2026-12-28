//! 工具库 · 懒人电子衣柜（衣物照片自动拆解 + 分类归档 + 超现实拼贴立体模特即时试衣）。
//!
//! 思路来源：抖音 @NanXi《懒人电子衣柜制作教程答疑！！》——不用逐件平铺拍，直接把购物截图 / 穿搭照 /
//! 穿搭拼图丢进来，自动拆出多件单品、抠图、命名、分类、分颜色，挂进「我的衣柜」；再按天气 / 偏好自动搭配。
//!
//! 本模块负责后端（数据本机 `~/Documents/ForgeWardrobe/`，不删除用户原图、不外传）：
//! 1. 拆解：本机网关视觉模型（`cn:glm-5.3-flash` low / 失败回退 `cn:fast-model`）识别图里所有可穿戴单品
//!    （上衣 / 外套 / 连衣裙 / 裤子 / 半身裙 / 鞋子 / 包 / 配饰）并给出归一化 bbox；只走本机网关（127.0.0.1 / localhost），
//!    网关不可用时退回本地裁切（黑边 / 纯色背景检测）为「待分类」单品，不阻塞导入。
//! 2. 抠图归档：按 bbox 裁切 → 纯色底洪水填充抠图（`game_cutout::cutout_to_transparent` + 宽松兜底）→ 去透明边 →
//!    缩到 ≤512px 存 `items/<id>.png` + 160px 缩略图 `thumbs/<id>.png`；原图副本存 `sources/`。
//! 3. 衣柜元数据 `wardrobe.json`：单品（名称 / 分类 / 颜色 / 风格 / 调色板 / 来源 / 收藏）、偏好档案（城市 / 身材 /
//!    不穿颜色 / 喜欢风格）、搭配反馈记录（喜欢 / 不太喜欢 / 今天穿了，供自动搭配参考）。
//! 4. 试衣（上身）完全在**前端本地拼贴合成**（`src/wardrobe-art.js` 超现实艺术拼贴立体模特 Canvas），
//!    点击上衣 / 裤子 / 鞋子即时上身——**不调用生图 / 融合模型，无需等待**。

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const WORK_ROOT_FOLDER: &str = "ForgeWardrobe";
pub const WORK_MARKER: &str = "forge-wardrobe";
const META_REL: &str = "wardrobe.json";
const SOURCES_REL: &str = "sources";
const ITEMS_REL: &str = "items";
const THUMBS_REL: &str = "thumbs";
const TRASH_REL: &str = "trash";

/// 视觉拆解模型（本机网关）：glm-5.3-flash 低思考快（约 3~5 秒 / 张）且懂中文服饰；失败回退 fast-model。
const VISION_MODEL_FAST: &str = "cn:glm-5.3-flash";
const VISION_MODEL_FALLBACK: &str = "cn:fast-model";
const ITEM_MAX_EDGE: u32 = 512;
const THUMB_MAX_EDGE: u32 = 160;
const MAX_ITEMS_PER_PHOTO: usize = 8;
const MAX_OUTFITS: usize = 60;

pub const CATEGORIES: &[(&str, &str)] = &[
    ("top", "上衣"),
    ("outerwear", "外套"),
    ("dress", "连衣裙"),
    ("pants", "裤子"),
    ("skirt", "半身裙"),
    ("shoes", "鞋子"),
    ("bag", "包"),
    ("accessory", "配饰"),
    ("other", "其他"),
];

const VISION_PROMPT: &str = "你是电子衣柜的服装拆解助手。看这张图片（购物截图 / 商品图 / 模特穿搭照），找出图里真正可穿戴的衣物单品。\n\
规则：\n\
1. 忽略手机状态栏、黑边、品牌 logo、文字说明、价格按钮和重复的细节展示图；同一件衣服出现多次只保留最完整清晰的一处、只算一件。\n\
2. 成套展示的不同衣物（如外层上衣 + 内搭吊带、模特身上的连衣裙 + 包 + 项链）分别列出；被人穿着的衣服也要单独列出，并给出紧贴衣服本体的 bbox。\n\
3. bbox 必须是 0~1 的归一化小数 [左x, 上y, 宽w, 高h]（相对整张图），不是像素、也不是 0~1000；要尽量贴紧衣物本体，不要把人物皮肤、背景、文字算进去。\n\
4. category 只能是 top（上衣/衬衫/T恤/吊带/抹胸）、outerwear（外套/开衫/夹克/大衣）、dress（连衣裙）、pants（裤子）、skirt（半身裙）、shoes（鞋子）、bag（包）、accessory（项链/手链/耳环/帽子/围巾等配饰）、other 之一。\n\
5. 最多列出 8 件最重要的单品。\n\
只输出一个 JSON 对象，不要输出其它文字：\n\
{\"items\":[{\"name\":\"不超过12字 颜色+款式\",\"category\":\"top|outerwear|dress|pants|skirt|shoes|bag|accessory|other\",\"color\":\"主色中文（黑/白/灰/米/粉/红/蓝/绿/棕/黄/紫/银/金/花色等）\",\"style\":[\"风格词\"],\"bbox\":[x,y,w,h],\"note\":\"不超过20字说明\"}]}";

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
            updated_at: String::new(),
        }
    }
}

fn ensure_root(root: &Path) -> Result<(), String> {
    for rel in ["", SOURCES_REL, ITEMS_REL, THUMBS_REL, TRASH_REL] {
        let dir = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
        fs::create_dir_all(&dir).map_err(|e| format!("创建衣柜目录失败（{}）：{}；请检查目录权限。", dir.display(), e))?;
    }
    Ok(())
}

fn load_meta(root: &Path) -> Result<WardrobeMeta, String> {
    let path = root.join(META_REL);
    if !path.is_file() {
        return Ok(WardrobeMeta::default());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("读取衣柜数据失败（{}）：{}；请检查文件权限。", path.display(), e))?;
    let meta: WardrobeMeta = serde_json::from_str(&raw)
        .map_err(|e| format!("衣柜数据 wardrobe.json 格式损坏：{}；请从备份恢复或清空重试。", e))?;
    Ok(meta)
}

fn save_meta(root: &Path, meta: &mut WardrobeMeta) -> Result<(), String> {
    ensure_root(root)?;
    meta.version = 1;
    meta.marker = WORK_MARKER.to_string();
    meta.updated_at = now_str();
    let path = root.join(META_REL);
    let text = serde_json::to_string_pretty(meta).map_err(|e| format!("序列化衣柜数据失败：{}", e))?;
    fs::write(&path, text).map_err(|e| format!("写入衣柜数据失败（{}）：{}；请检查磁盘空间。", path.display(), e))
}

pub fn normalize_category(raw: &str) -> &'static str {
    let t = raw.trim().to_lowercase();
    match t.as_str() {
        "top" | "上衣" | "衬衫" | "t恤" | "吊带" | "抹胸" | "内搭" | "针织衫" | "卫衣" => return "top",
        "outerwear" | "外套" | "开衫" | "夹克" | "大衣" | "西装" | "风衣" | "披肩" => return "outerwear",
        "dress" | "连衣裙" | "长裙" | "礼服" => return "dress",
        "pants" | "裤子" | "裤" | "牛仔裤" | "阔腿裤" | "短裤" => return "pants",
        "skirt" | "半身裙" | "短裙" | "百褶裙" => return "skirt",
        "shoes" | "鞋" | "鞋子" | "运动鞋" | "靴子" | "高跟鞋" | "凉鞋" | "拖鞋" => return "shoes",
        "bag" | "包" | "包包" | "手提包" | "腋下包" | "背包" | "挎包" => return "bag",
        "accessory" | "配饰" | "首饰" | "项链" | "手链" | "耳环" | "帽子" | "围巾" | "手表" | "发饰" => return "accessory",
        _ => {}
    }
    for (id, label) in CATEGORIES {
        if t == *id || t == *label {
            return id;
        }
    }
    "other"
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

/// 衣柜专用抠图（色度感知洪水填充，专治「白/浅色衣物 + 米色商品图底」）：
/// 以边框 16 级量化众数为主背景色；背景判定同时要求「通道差小」且「红蓝色温差与背景接近」
/// （米色底 R-B 约 16，白色布料 R-B≈0 → 不会把白衣服当背景吃掉）；只从边框连通扩散，最后只保留主要前景连通块（丢掉说明文字 / logo）。
pub fn wardrobe_cutout(crop: &crate::game_anim_demo::ImageRgba) -> (crate::game_anim_demo::ImageRgba, bool) {
    let w = crop.w as usize;
    let h = crop.h as usize;
    if w < 8 || h < 8 || crop.px.len() < w * h * 4 {
        return (clone_img(crop), false);
    }
    // 边框 4px 主背景色
    let mut bins: std::collections::HashMap<u32, (usize, [u64; 3])> = std::collections::HashMap::new();
    let mut add = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        let (r, g, b) = (crop.px[i] as u64, crop.px[i + 1] as u64, crop.px[i + 2] as u64);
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
    let Some(best) = bins.values().max_by_key(|v| v.0) else {
        return (clone_img(crop), false);
    };
    let ratio = best.0 as f64 / total_border as f64;
    // 边框主色占比太低 → 复杂背景（模特照 / 实景），不做硬抠，保留矩形剪报
    if ratio < 0.25 {
        return (clone_img(crop), false);
    }
    let bg = [
        (best.1[0] as f64 / best.0 as f64).round() as i32,
        (best.1[1] as f64 / best.0 as f64).round() as i32,
        (best.1[2] as f64 / best.0 as f64).round() as i32,
    ];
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
        (d <= 16 && rdiff <= 8) || d <= 4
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
    if removed * 100 < total * 4 || removed * 100 > total * 95 {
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
        if d <= 40 && rdiff <= 14 {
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
        let category = normalize_category(it.get("category").and_then(|c| c.as_str()).unwrap_or("")).to_string();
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

fn vision_detect(cfg: &crate::game_asset_library::DoubaoConfig, data_url: &str) -> Option<Vec<DetectedItem>> {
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
                    return Some(items);
                }
            }
        }
    }
    None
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
    let preview = fs::read(root.join(&item.thumb))
        .ok()
        .map(|b| format!("data:image/png;base64,{}", B64.encode(b)))
        .unwrap_or_default();
    let mut v = serde_json::to_value(item).unwrap_or_else(|_| json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.insert("preview".to_string(), json!(preview));
        obj.insert("categoryLabel".to_string(), json!(category_label(&item.category)));
        obj.insert("colorHex".to_string(), json!(color_hex_for_name(&item.color)));
    }
    v
}

fn state_from_meta(root: &Path, meta: &WardrobeMeta) -> Value {
    let items: Vec<Value> = meta.items.iter().map(|it| item_summary(it, root)).collect();
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for it in &meta.items {
        *counts.entry(it.category.clone()).or_insert(0) += 1;
    }
    json!({
        "workRoot": root.to_string_lossy().to_string(),
        "items": items,
        "profile": meta.profile,
        "outfits": meta.outfits,
        "stats": { "total": meta.items.len(), "byCategory": counts },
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
    let Some(pos) = meta.items.iter().position(|i| i.id == id) else {
        return Err("找不到这件单品：它可能已被移出衣柜，请刷新后重试。".to_string());
    };
    let item = meta.items.remove(pos);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let trash_dir = root.join(TRASH_REL).join(format!("{}-{}", id, stamp));
    let _ = fs::create_dir_all(&trash_dir);
    for rel in [&item.file, &item.thumb] {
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
    save_meta(root, &mut meta)?;
    Ok(json!({ "ok": true, "removed": id, "total": meta.items.len() }))
}

/// 读取单件单品的透明 PNG（data URL，前端试衣拼贴用；结果由前端缓存）。
pub fn item_png_in(root: &Path, id: &str) -> Result<Value, String> {
    let meta = load_meta(root)?;
    let item = meta
        .items
        .iter()
        .find(|i| i.id == id.trim())
        .ok_or_else(|| "找不到这件单品：请刷新衣柜后重试。".to_string())?;
    let bytes = fs::read(root.join(&item.file))
        .map_err(|e| format!("读取单品图片失败（{}）：{}；请重新导入这张图片。", item.file, e))?;
    Ok(json!({
        "ok": true,
        "id": item.id,
        "dataUrl": format!("data:image/png;base64,{}", B64.encode(bytes)),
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

/// 导入一张图片：视觉拆解（失败回退本地裁切）→ 抠图归档到衣柜。
/// 只走本机网关识别（127.0.0.1），不上传外网；原图复制到 `sources/`，不改动用户原文件。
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
    if let Some(gcfg) = cfg.and_then(crate::game_asset_library::doubao_config_from) {
        if !gcfg.api_key.trim().is_empty() && is_local_gateway(&gcfg.base_url) {
            if let Some(url) = data_url_for_source(&src, &img) {
                if let Some(items) = vision_detect(&gcfg, &url) {
                    detected = items;
                    used_vision = true;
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

    let mut meta = load_meta(root)?;
    let mut added: Vec<Value> = Vec::new();
    let (band_y0, band_y1) = content_band(&img);
    for det in detected {
        let w = img.w as f64;
        let h = img.h as f64;
        let bx = det.bbox[0];
        let by = det.bbox[1];
        let bw = det.bbox[2];
        let bh = det.bbox[3];
        let mut x0 = (bx * w).floor() as i64;
        let mut y0 = ((by * h).floor() as i64).max(band_y0 as i64);
        let mut x1 = ((bx + bw) * w).ceil() as i64;
        let mut y1 = ((by + bh) * h).ceil() as i64;
        y1 = y1.min(band_y1 as i64);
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
        let crop = crop_rgba(&img, x0c, y0c, x1c.saturating_sub(x0c).max(1), y1c.saturating_sub(y0c).max(1));
        let (cut, was_cut) = wardrobe_cutout(&crop);
        let final_img = if was_cut { trim_alpha(&cut, 4) } else { cut };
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
            created_at: now_str(),
        };
        meta.items.insert(0, item);
        if let Some(last) = meta.items.first() {
            added.push(item_summary(last, root));
        }
    }
    save_meta(root, &mut meta)?;
    let total = meta.items.len();
    Ok(json!({
        "ok": true,
        "added": added,
        "addedCount": added.len(),
        "total": total,
        "vision": used_vision,
        "warnings": warnings,
        "source": src_rel,
        "message": if used_vision {
            format!("已从「{}」拆出 {} 件单品并归档", orig_name, added.len())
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
        assert_eq!(normalize_category("阔腿裤"), "pants");
        assert_eq!(normalize_category("半身裙"), "skirt");
        assert_eq!(normalize_category("运动鞋"), "shoes");
        assert_eq!(normalize_category("腋下包"), "bag");
        assert_eq!(normalize_category("项链"), "accessory");
        assert_eq!(normalize_category("未知分类"), "other");
        assert_eq!(category_label("shoes"), "鞋子");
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

        // 状态
        let st = state_in(&root).unwrap();
        assert_eq!(st["items"].as_array().unwrap().len(), 1);
        assert_eq!(st["stats"]["total"], 1);
        assert!(st["profile"]["avoidColors"].is_array());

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
}
