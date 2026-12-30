//! 工具库 · 懒人化妆（仿照懒人电子衣柜）：
//! - 系统默认化妆用品目录：底妆 / 眉妆 / 眼妆 / 腮红 / 修容高光 / 唇妆 / 卸妆工具 7 类 40+ 种常见化妆品；
//! - 每件化妆品「一键换颜色」（颜色覆盖只存本机 `~/Documents/ForgeWardrobe/makeup.json`，不改内置目录）；
//! - 选几样化妆品 → AI 以衣柜模特全身照为参考图生图（只改妆容，保持人物 / 服装 / 背景）→ 带妆全身照；
//!   默认显示脸部特写（前端裁切），放大可看全身；
//! - 带妆造可一键归档为衣柜模特（`wardrobe::model_import_png_in`，kind=makeup，进入模特库并可切回换装试穿）。

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const MAKEUP_REL: &str = "makeup";
const LOOKS_REL: &str = "makeup/looks";
const META_FILE: &str = "makeup.json";
const MAX_LOOKS: usize = 12;
const MAX_SELECTED: usize = 8;

/// 化妆品大类（顺序即界面顺序）。
pub const CATEGORIES: &[(&str, &str)] = &[
    ("base", "底妆"),
    ("brows", "眉妆"),
    ("eyes", "眼妆"),
    ("blush", "腮红"),
    ("contour", "修容高光"),
    ("lips", "唇妆"),
    ("tools", "卸妆 / 工具"),
];

pub fn category_label(id: &str) -> &'static str {
    CATEGORIES.iter().find(|(k, _)| *k == id).map(|(_, l)| *l).unwrap_or("其他")
}

pub struct CatalogItem {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub shape: &'static str,
    pub color: &'static str,
    pub hint: &'static str,
}

/// 系统默认化妆用品目录（常见市售化妆品）。`shape` 供前端画对应 SVG 图标，`color` 是默认主色，`hint` 写进妆容提示词。
pub const CATALOG: &[CatalogItem] = &[
    // ---- 底妆 ----
    CatalogItem { id: "mk-primer", name: "妆前乳 / 隔离", category: "base", shape: "tube", color: "#f3e3d3", hint: "妆前打底、平滑毛孔、让底妆更服帖" },
    CatalogItem { id: "mk-foundation", name: "粉底液", category: "base", shape: "bottle", color: "#e3bc9a", hint: "全脸均匀上粉底、均匀肤色、自然遮瑕" },
    CatalogItem { id: "mk-cushion", name: "气垫", category: "base", shape: "compact", color: "#e8c6aa", hint: "轻拍气垫粉底、妆感轻薄透亮" },
    CatalogItem { id: "mk-foundation-cream", name: "粉底霜", category: "base", shape: "jar", color: "#dcb090", hint: "粉底霜打底、遮瑕力更好、半哑光" },
    CatalogItem { id: "mk-concealer", name: "遮瑕", category: "base", shape: "tube", color: "#d9ad8f", hint: "局部遮盖黑眼圈、痘印与瑕疵" },
    CatalogItem { id: "mk-toneup", name: "素颜霜", category: "base", shape: "jar", color: "#f2dcc8", hint: "自然提亮肤色、清透素颜感" },
    CatalogItem { id: "mk-loose-powder", name: "散粉", category: "base", shape: "jar", color: "#f5eee4", hint: "定妆控油、柔焦毛孔" },
    CatalogItem { id: "mk-pressed-powder", name: "粉饼", category: "base", shape: "compact", color: "#ead8c0", hint: "粉饼按压定妆补妆、均匀哑光" },
    CatalogItem { id: "mk-setting-spray", name: "定妆喷雾", category: "base", shape: "spray", color: "#e8f0f5", hint: "定妆喷雾锁妆、妆面持久服帖" },
    // ---- 眉妆 ----
    CatalogItem { id: "mk-brow-pencil", name: "眉笔", category: "brows", shape: "pencil", color: "#4a3a33", hint: "勾画自然眉形、根根分明的毛流" },
    CatalogItem { id: "mk-brow-powder", name: "眉粉", category: "brows", shape: "palette", color: "#5b463c", hint: "眉粉填充眉毛空隙、柔和雾感" },
    CatalogItem { id: "mk-brow-mascara", name: "染眉膏", category: "brows", shape: "mascara", color: "#8b6b56", hint: "染眉膏把眉毛染成自然浅棕、减淡眉色" },
    CatalogItem { id: "mk-brow-gel", name: "眉胶", category: "brows", shape: "tube", color: "#4d3d35", hint: "眉胶梳理定型、眉毛立体持久" },
    // ---- 眼妆 ----
    CatalogItem { id: "mk-eyeshadow-palette", name: "眼影盘", category: "eyes", shape: "palette", color: "#b06a70", hint: "眼影盘叠涂晕染、有层次的眼妆" },
    CatalogItem { id: "mk-eyeshadow", name: "单色眼影", category: "eyes", shape: "pot", color: "#c98a8f", hint: "单色眼影铺色打底、晕染自然" },
    CatalogItem { id: "mk-eyeliner-pencil", name: "眼线笔", category: "eyes", shape: "pencil", color: "#1f1c24", hint: "眼线笔沿睫毛根部画细眼线、眼尾自然拉长" },
    CatalogItem { id: "mk-eyeliner-liquid", name: "眼线液", category: "eyes", shape: "liner", color: "#1f1c24", hint: "眼线液勾勒清晰眼线、线条利落" },
    CatalogItem { id: "mk-mascara", name: "睫毛膏", category: "eyes", shape: "mascara", color: "#2b2530", hint: "睫毛膏刷出卷翘纤长的睫毛" },
    CatalogItem { id: "mk-false-lashes", name: "假睫毛", category: "eyes", shape: "lashes", color: "#2a2228", hint: "佩戴自然款假睫毛、放大双眼" },
    CatalogItem { id: "mk-eyelid-tape", name: "双眼皮贴", category: "eyes", shape: "sticker", color: "#e6d6c4", hint: "双眼皮贴调整眼型、双眼皮更明显" },
    CatalogItem { id: "mk-aegyo-sal", name: "卧蚕笔", category: "eyes", shape: "pencil", color: "#e8d3bf", hint: "卧蚕笔提亮眼下卧蚕、眼睛更有神" },
    CatalogItem { id: "mk-eye-primer", name: "眼部打底", category: "eyes", shape: "tube", color: "#e7d1b8", hint: "眼部打底让眼影更显色持久" },
    // ---- 腮红 ----
    CatalogItem { id: "mk-blush", name: "腮红", category: "blush", shape: "compact", color: "#e8908c", hint: "腮红轻扫苹果肌、气色红润" },
    CatalogItem { id: "mk-blush-cream", name: "腮红膏", category: "blush", shape: "pot", color: "#e57979", hint: "腮红膏涂抹两颊、自然好气色" },
    CatalogItem { id: "mk-blush-liquid", name: "腮红液", category: "blush", shape: "bottle", color: "#ef8f8c", hint: "腮红液点涂晕开、透出红晕" },
    // ---- 修容高光 ----
    CatalogItem { id: "mk-contour", name: "修容粉", category: "contour", shape: "compact", color: "#9a6f55", hint: "修容粉收窄脸部轮廓、画出立体阴影" },
    CatalogItem { id: "mk-contour-stick", name: "修容棒", category: "contour", shape: "stick", color: "#a8795e", hint: "修容棒勾勒鼻影与下颌线" },
    CatalogItem { id: "mk-highlighter", name: "高光", category: "contour", shape: "compact", color: "#f1d9a8", hint: "高光提亮鼻梁、颧骨与眉骨" },
    CatalogItem { id: "mk-nose-shadow", name: "鼻影粉", category: "contour", shape: "palette", color: "#8d6a58", hint: "鼻影粉加深鼻梁两侧、鼻子更立体" },
    // ---- 唇妆 ----
    CatalogItem { id: "mk-lipstick", name: "口红", category: "lips", shape: "lipstick", color: "#c23b2c", hint: "唇部上色饱满、唇线清晰" },
    CatalogItem { id: "mk-lip-glaze", name: "唇釉", category: "lips", shape: "gloss", color: "#d24a5d", hint: "唇釉薄涂显色、水润亮泽" },
    CatalogItem { id: "mk-lip-mud", name: "唇泥", category: "lips", shape: "gloss", color: "#b4464e", hint: "唇泥丝绒雾面、显色度高的唇妆" },
    CatalogItem { id: "mk-lip-gloss", name: "唇蜜", category: "lips", shape: "gloss", color: "#e88a96", hint: "唇蜜透明亮泽、唇部水光饱满" },
    CatalogItem { id: "mk-lip-liner", name: "唇线笔", category: "lips", shape: "pencil", color: "#a24a4f", hint: "唇线笔勾画唇形、唇峰更清晰" },
    CatalogItem { id: "mk-lip-balm", name: "润唇膏", category: "lips", shape: "stick", color: "#edc7b6", hint: "润唇膏滋润唇部、淡化唇纹" },
    // ---- 卸妆 / 工具 ----
    CatalogItem { id: "mk-micellar", name: "卸妆水", category: "tools", shape: "bottle", color: "#e6f1f5", hint: "" },
    CatalogItem { id: "mk-cleansing-oil", name: "卸妆油", category: "tools", shape: "bottle", color: "#f3d98a", hint: "" },
    CatalogItem { id: "mk-cleansing-balm", name: "卸妆膏", category: "tools", shape: "jar", color: "#f0dfc8", hint: "" },
    CatalogItem { id: "mk-brush", name: "化妆刷", category: "tools", shape: "brush", color: "#8a5a3c", hint: "" },
    CatalogItem { id: "mk-sponge", name: "美妆蛋", category: "tools", shape: "sponge", color: "#f2b7a6", hint: "" },
    CatalogItem { id: "mk-lash-curler", name: "睫毛夹", category: "tools", shape: "tool", color: "#9aa0aa", hint: "" },
    CatalogItem { id: "mk-brow-razor", name: "修眉刀", category: "tools", shape: "tool", color: "#b7bcc5", hint: "" },
    CatalogItem { id: "mk-cotton-pad", name: "卸妆棉", category: "tools", shape: "pad", color: "#f7f1e8", hint: "" },
];

pub fn catalog_item(id: &str) -> Option<&'static CatalogItem> {
    CATALOG.iter().find(|c| c.id == id)
}

fn normalize_hex(raw: &str) -> Option<String> {
    let h = raw.trim().trim_start_matches('#');
    if h.len() == 3 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut out = String::from("#");
        for c in h.chars() { out.push(c); out.push(c); }
        return Some(out.to_ascii_lowercase());
    }
    if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("#{}", h.to_ascii_lowercase()));
    }
    None
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct MakeupLook {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub item_ids: Vec<String>,
    #[serde(default)]
    pub item_colors: HashMap<String, String>,
    #[serde(default)]
    pub base_model_id: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub archived_model_id: String,
}

/// 画布画笔上妆的笔画（归一化到模特原图 0~1 坐标，随 baseKey 绑定当前底图）。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct MakeupPainting {
    #[serde(default)]
    pub base_key: String,
    #[serde(default)]
    pub strokes: Vec<Value>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct MakeupMeta {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub colors: HashMap<String, String>,
    #[serde(default)]
    pub selected: Vec<String>,
    #[serde(default)]
    pub looks: Vec<MakeupLook>,
    #[serde(default)]
    pub current_look_id: String,
    #[serde(default)]
    pub painting: MakeupPainting,
    #[serde(default)]
    pub updated_at: String,
}

fn ensure_dirs(root: &Path) -> Result<(), String> {
    for rel in ["", MAKEUP_REL, LOOKS_REL] {
        let dir = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
        fs::create_dir_all(&dir).map_err(|e| format!("创建化妆目录失败（{}）：{}；请检查目录权限。", dir.display(), e))?;
    }
    Ok(())
}

fn load_meta(root: &Path) -> Result<MakeupMeta, String> {
    let path = root.join(META_FILE);
    if !path.is_file() {
        return Ok(MakeupMeta::default());
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("读取妆容数据失败（{}）：{}；请检查文件权限。", path.display(), e))?;
    let meta: MakeupMeta = serde_json::from_str(&raw).map_err(|e| format!("妆容数据 makeup.json 格式损坏：{}；请清空重试。", e))?;
    Ok(meta)
}

fn save_meta(root: &Path, meta: &mut MakeupMeta) -> Result<(), String> {
    ensure_dirs(root)?;
    meta.version = 1;
    meta.updated_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let text = serde_json::to_string_pretty(meta).map_err(|e| format!("序列化妆容数据失败：{}", e))?;
    fs::write(root.join(META_FILE), text).map_err(|e| format!("写入妆容数据失败：{}；请检查磁盘空间。", e))
}

fn look_summary(l: &MakeupLook) -> Value {
    json!({
        "exists": true,
        "id": l.id,
        "title": l.title,
        "description": l.description,
        "itemIds": l.item_ids,
        "itemColors": l.item_colors,
        "baseModelId": l.base_model_id,
        "createdAt": l.created_at,
        "width": l.width,
        "height": l.height,
        "archivedModelId": l.archived_model_id,
    })
}

/// 懒人化妆状态：系统默认化妆品（合并本机颜色覆盖 / 选中状态）+ 当前妆造 + 衣柜当前模特。
pub fn state_in(root: &Path) -> Result<Value, String> {
    ensure_dirs(root)?;
    let meta = load_meta(root)?;
    let items: Vec<Value> = CATALOG
        .iter()
        .map(|c| {
            let hex = meta.colors.get(c.id).and_then(|h| normalize_hex(h)).unwrap_or_else(|| c.color.to_string());
            json!({
                "id": c.id,
                "name": c.name,
                "category": c.category,
                "categoryLabel": category_label(c.category),
                "shape": c.shape,
                "colorHex": hex,
                "defaultColorHex": c.color,
                "hint": c.hint,
                "selected": meta.selected.iter().any(|x| x == c.id),
            })
        })
        .collect();
    let looks: Vec<Value> = meta
        .looks
        .iter()
        .rev()
        .filter(|l| !l.file.trim().is_empty() && root.join(&l.file).is_file())
        .map(look_summary)
        .collect();
    let current = meta
        .looks
        .iter()
        .find(|l| l.id == meta.current_look_id && !l.file.trim().is_empty() && root.join(&l.file).is_file())
        .map(look_summary);
    let model = crate::wardrobe::active_model_info(root).unwrap_or_else(|_| json!({ "exists": false }));
    Ok(json!({
        "ok": true,
        "workRoot": root.to_string_lossy().to_string(),
        "items": items,
        "categories": CATEGORIES.iter().map(|(id, label)| json!({"id": id, "label": label})).collect::<Vec<_>>(),
        "selectedIds": meta.selected,
        "looks": looks,
        "current": current,
        "model": model,
        "painting": {
            "baseKey": meta.painting.base_key,
            "strokes": meta.painting.strokes,
            "updatedAt": meta.painting.updated_at,
        },
        "updatedAt": meta.updated_at,
    }))
}

/// 一键换色：修改某件化妆品的颜色（只存本机 makeup.json 覆盖，不改内置目录）。
pub fn set_color_in(root: &Path, id: &str, color_hex: &str) -> Result<Value, String> {
    ensure_dirs(root)?;
    let id = id.trim();
    if catalog_item(id).is_none() {
        return Err(format!("找不到化妆品「{}」：请刷新化妆箱后重试。", id));
    }
    let hex = normalize_hex(color_hex).ok_or_else(|| "颜色格式不对：请用取色器选一个颜色（#RRGGBB）。".to_string())?;
    let mut meta = load_meta(root)?;
    meta.colors.insert(id.to_string(), hex);
    save_meta(root, &mut meta)?;
    state_in(root)
}

/// 选择 / 取消选择本次要用的化妆品（按传入 ids 覆盖，只保留目录里存在的，最多 8 件）。
pub fn set_selected_in(root: &Path, ids: &[String]) -> Result<Value, String> {
    ensure_dirs(root)?;
    let mut out: Vec<String> = Vec::new();
    for raw in ids {
        let id = raw.trim();
        if id.is_empty() || catalog_item(id).is_none() || out.iter().any(|x| x == id) {
            continue;
        }
        out.push(id.to_string());
        if out.len() >= MAX_SELECTED {
            break;
        }
    }
    let mut meta = load_meta(root)?;
    meta.selected = out;
    save_meta(root, &mut meta)?;
    state_in(root)
}

fn clamped(v: Option<&Value>, lo: f64, hi: f64, default: f64) -> f64 {
    match v.and_then(Value::as_f64) {
        Some(n) if n.is_finite() => n.clamp(lo, hi),
        _ => default,
    }
}

/// 清洗前端画笔笔画（只保留画布需要的字段，坐标 0~1，尺寸 / 透明度 / 混合模式都夹到合法范围）。
pub fn sanitize_strokes(raw: &Value) -> Vec<Value> {
    let arr = raw.as_array().cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for s in arr {
        if out.len() >= 400 {
            break;
        }
        let item_id: String = s.get("itemId").and_then(Value::as_str).unwrap_or("").trim().chars().take(48).collect();
        let color = match s.get("color").and_then(Value::as_str).and_then(normalize_hex) {
            Some(c) => c,
            None => continue,
        };
        let blend_raw = s.get("blend").and_then(Value::as_str).unwrap_or("multiply");
        let blend = match blend_raw {
            "source-over" | "multiply" | "screen" | "soft-light" | "overlay" => blend_raw,
            _ => "multiply",
        };
        let size = clamped(s.get("size"), 0.002, 0.25, 0.03);
        let opacity = clamped(s.get("opacity"), 0.02, 1.0, 0.5);
        let soft = clamped(s.get("soft"), 0.0, 1.0, 0.7);
        let mut pts: Vec<Value> = Vec::new();
        if let Some(pa) = s.get("points").and_then(Value::as_array) {
            for p in pa.iter().take(3000) {
                let xy = p.as_array();
                let x = clamped(xy.and_then(|a| a.first()), 0.0, 1.0, 0.0);
                let y = clamped(xy.and_then(|a| a.get(1)), 0.0, 1.0, 0.0);
                pts.push(json!([(x * 10000.0).round() / 10000.0, (y * 10000.0).round() / 10000.0]));
            }
        }
        if pts.is_empty() {
            continue;
        }
        let mut stroke = json!({
            "itemId": item_id,
            "color": color,
            "blend": blend,
            "size": size,
            "opacity": opacity,
            "soft": soft,
            "points": pts,
        });
        if s.get("erase").and_then(Value::as_bool) == Some(true) {
            stroke["erase"] = json!(true);
        }
        out.push(stroke);
    }
    out
}

/// 保存当前画笔笔画（跨桌面 / 手机共享；按 baseKey 绑定底图，底图换了旧笔画自动不用）。
pub fn set_painting_in(root: &Path, base_key: &str, strokes: &Value) -> Result<Value, String> {
    ensure_dirs(root)?;
    let mut meta = load_meta(root)?;
    meta.painting = MakeupPainting {
        base_key: clip(base_key.trim(), 120),
        strokes: sanitize_strokes(strokes),
        updated_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    };
    save_meta(root, &mut meta)?;
    state_in(root)
}

fn png_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if w == 0 || h == 0 { None } else { Some((w, h)) }
}

/// 保存画布手绘妆造（前端把「底图 + 笔画」合成全分辨率 PNG 发来）：
/// 存成新妆造 `makeup/looks/mk-*.png` 并设为当前；`archive=true` 同时归档为衣柜模特（kind=makeup）并设为当前模特。
/// 笔画已合成进成片，保存后清空 painting。
pub fn save_painting_in(
    root: &Path,
    data_url: &str,
    title: Option<&str>,
    item_ids: Option<&[String]>,
    archive: bool,
) -> Result<Value, String> {
    ensure_dirs(root)?;
    let raw = data_url.trim();
    let b64 = raw.split_once(',').map(|(_, b)| b).unwrap_or(raw).trim();
    let bytes = B64.decode(b64).map_err(|_| "手绘妆造图片数据无效：请重新涂抹后再归档。".to_string())?;
    if bytes.is_empty() || bytes.len() > 16 * 1024 * 1024 {
        return Err("手绘妆造图片为空或太大（超过 16MB）：请重试。".to_string());
    }
    let Some((w, h)) = png_dims(&bytes) else {
        return Err("手绘妆造图片不是有效的 PNG：请重新涂抹后再归档。".to_string());
    };
    let mut meta = load_meta(root)?;
    let model = crate::wardrobe::active_model_info(root).unwrap_or_else(|_| json!({ "exists": false }));
    let model_id = model.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let variant = model.get("variant").and_then(Value::as_str).unwrap_or("female").to_string();
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut look_id = format!("mk-{}", stamp);
    let mut seq = 1;
    while meta.looks.iter().any(|l| l.id == look_id) {
        seq += 1;
        look_id = format!("mk-{}-{}", stamp, seq);
    }
    let rel = format!("{}/{}.png", LOOKS_REL, look_id);
    fs::write(root.join(&rel), &bytes).map_err(|e| format!("保存手绘妆造成片失败（{}）：{}；请检查磁盘空间。", rel, e))?;
    let title_s = clip(title.unwrap_or("手绘妆造").trim(), 80);
    let title_s = if title_s.is_empty() { "手绘妆造".to_string() } else { title_s };
    let ids: Vec<String> = item_ids
        .unwrap_or(&[])
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(32)
        .collect();
    let look = MakeupLook {
        id: look_id.clone(),
        file: rel,
        title: title_s.clone(),
        description: title_s.clone(),
        item_ids: ids,
        item_colors: HashMap::new(),
        base_model_id: model_id,
        variant: variant.clone(),
        created_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        width: w,
        height: h,
        archived_model_id: String::new(),
    };
    meta.looks.push(look.clone());
    meta.current_look_id = look_id.clone();
    meta.painting = MakeupPainting::default();
    while meta.looks.len() > MAX_LOOKS {
        let old = meta.looks.remove(0);
        move_to_trash(root, &old.file);
        if meta.current_look_id == old.id {
            meta.current_look_id = meta.looks.last().map(|l| l.id.clone()).unwrap_or_default();
        }
    }
    save_meta(root, &mut meta)?;
    let mut out_model = Value::Null;
    let mut out_models = Value::Null;
    if archive {
        let desc = format!("妆造：{}", title_s.trim_start_matches("妆造："));
        let res = crate::wardrobe::model_import_png_in(root, &bytes, &variant, "makeup", &desc)?;
        if let Some(it) = meta.looks.iter_mut().find(|x| x.id == look_id) {
            it.archived_model_id = res["model"]["id"].as_str().unwrap_or("").to_string();
        }
        save_meta(root, &mut meta)?;
        out_model = res["model"].clone();
        out_models = res["models"].clone();
    }
    let saved = meta.looks.iter().find(|l| l.id == look_id).unwrap_or(&look);
    Ok(json!({
        "ok": true,
        "look": look_summary(saved),
        "model": out_model,
        "models": out_models,
    }))
}

/// 组装妆容提示词。
pub fn makeup_prompt(picked: &[(String, String, String, String)]) -> String {
    // picked: (category_label, name, color_hex, hint)
    let mut s = String::new();
    s.push_str("参考图第 1 张是模特全身照。请保持模特的脸型、发型、身材比例、姿势、原有服装与背景完全一致，只给模特化妆（不要改衣服、不要改背景、不要改变人物长相）：\n");
    for (i, (cat, name, hex, hint)) in picked.iter().enumerate() {
        let line = if hint.trim().is_empty() {
            format!("- {}：{}（颜色 {}）\n", cat, name, hex)
        } else {
            format!("- {}：{}（颜色 {}）——{}\n", cat, name, hex, hint)
        };
        s.push_str(&if i + 1 == picked.len() { line.trim_end() } else { line.as_str() });
        if i + 1 != picked.len() {
            s.push('\n');
        }
    }
    s.push_str("\n妆容要真实自然、贴合肤质与五官，颜色以指定色号为准，脸部清晰有细节。\n只输出一张模特正面全身照，竖构图 2:3，与参考图构图一致；不要文字、不要水印、不要 logo。");
    s
}

/// 生成妆造：用衣柜当前模特（没有就先生成默认女模特）全身照做参考图生图，只改妆容；结果存 makeup/looks/ 并设为当前妆造。
pub fn generate_in(root: &Path, cfg: Option<&crate::config::Config>) -> Result<Value, String> {
    ensure_dirs(root)?;
    let mut meta = load_meta(root)?;
    let mut picked: Vec<(String, String, String, String)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut item_ids: Vec<String> = Vec::new();
    let mut item_colors: HashMap<String, String> = HashMap::new();
    for id in &meta.selected {
        let Some(c) = catalog_item(id) else { continue };
        let hex = meta.colors.get(c.id).and_then(|h| normalize_hex(h)).unwrap_or_else(|| c.color.to_string());
        picked.push((category_label(c.category).to_string(), c.name.to_string(), hex.clone(), c.hint.to_string()));
        names.push(format!("{}（{}）", c.name, hex));
        item_ids.push(c.id.to_string());
        item_colors.insert(c.id.to_string(), hex);
    }
    if picked.is_empty() {
        return Err("先在化妆箱里选几样化妆品（比如粉底液、口红、眼影），再点「生成妆造」。".to_string());
    }
    let picked: Vec<(String, String, String, String)> = picked.into_iter().filter(|(_, _, _, h)| !h.trim().is_empty()).collect();
    if picked.is_empty() {
        return Err("所选的只有化妆工具 / 卸妆用品，不需要上妆：请再选粉底液、口红、眼影等彩妆再生成妆造。".to_string());
    }
    let (model_id, variant) = crate::wardrobe::ensure_model_for_makeup(root, cfg)?;
    let prompt = makeup_prompt(&picked);
    let (png, w, h) = crate::wardrobe::makeup_generate_image(root, cfg, Some(&model_id), &prompt)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut look_id = format!("mk-{}", stamp);
    let mut seq = 1;
    while meta.looks.iter().any(|l| l.id == look_id) {
        seq += 1;
        look_id = format!("mk-{}-{}", stamp, seq);
    }
    let rel = format!("{}/{}.png", LOOKS_REL, look_id);
    fs::write(root.join(&rel), &png).map_err(|e| format!("保存妆造图片失败（{}）：{}；请检查磁盘空间。", rel, e))?;
    let title = format!("妆造：{}", names.join(" + "));
    let look = MakeupLook {
        id: look_id.clone(),
        file: rel,
        title: clip(&title, 80),
        description: clip(&title, 200),
        item_ids,
        item_colors,
        base_model_id: model_id,
        variant,
        created_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        width: w,
        height: h,
        archived_model_id: String::new(),
    };
    meta.looks.push(look.clone());
    meta.current_look_id = look_id;
    // 超出上限：最旧的妆造图移到 trash/makeup/ 保留
    while meta.looks.len() > MAX_LOOKS {
        let old = meta.looks.remove(0);
        move_to_trash(root, &old.file);
        if meta.current_look_id == old.id {
            meta.current_look_id = meta.looks.last().map(|l| l.id.clone()).unwrap_or_default();
        }
    }
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "look": look_summary(&look),
        "dataUrl": format!("data:image/png;base64,{}", B64.encode(&png)),
    }))
}

fn clip(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max { t.to_string() } else { format!("{}…", t.chars().take(max.saturating_sub(1)).collect::<String>()) }
}

fn move_to_trash(root: &Path, rel: &str) {
    if rel.trim().is_empty() {
        return;
    }
    let src = root.join(rel);
    if !src.is_file() {
        return;
    }
    let dir = root.join("trash").join("makeup");
    let _ = fs::create_dir_all(&dir);
    if let Some(name) = src.file_name() {
        let _ = fs::rename(&src, dir.join(name));
    }
}

fn valid_look_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn find_look<'a>(meta: &'a MakeupMeta, look_id: Option<&str>) -> Option<&'a MakeupLook> {
    match look_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => meta.looks.iter().rev().find(|l| l.id == id),
        None => meta.looks.iter().rev().find(|l| l.id == meta.current_look_id),
    }
}

/// 读取（指定 / 当前）妆造全身照（data URL，桌面端显示用）。
pub fn look_png_in(root: &Path, look_id: Option<&str>) -> Result<Value, String> {
    let meta = load_meta(root)?;
    let Some(l) = find_look(&meta, look_id) else {
        return Err("还没有妆造成片：先选好化妆品点「生成妆造」即可。".to_string());
    };
    if l.file.trim().is_empty() || !root.join(&l.file).is_file() {
        return Err("妆造成片文件不见了：请重新点「生成妆造」。".to_string());
    }
    let bytes = fs::read(root.join(&l.file)).map_err(|e| format!("读取妆造成片失败：{}", e))?;
    Ok(json!({
        "ok": true,
        "id": l.id,
        "title": l.title,
        "width": l.width,
        "height": l.height,
        "dataUrl": format!("data:image/png;base64,{}", B64.encode(&bytes)),
    }))
}

/// 妆造成片文件路径（手机 H5 直接按文件返回 PNG）。
pub fn look_file_path(root: &Path, look_id: &str) -> Option<PathBuf> {
    let id = look_id.trim().trim_end_matches(".png");
    if !valid_look_id(id) {
        return None;
    }
    let meta = load_meta(root).ok()?;
    let l = meta.looks.iter().find(|l| l.id == id)?;
    let p = root.join(&l.file);
    if p.is_file() { Some(p) } else { None }
}

/// 把当前 / 指定妆造归档为衣柜模特（进入懒人电子衣柜「我的模特」，kind=makeup，并设为当前模特）。
pub fn archive_in(root: &Path, look_id: Option<&str>) -> Result<Value, String> {
    ensure_dirs(root)?;
    let mut meta = load_meta(root)?;
    let Some(l) = find_look(&meta, look_id).cloned() else {
        return Err("还没有可归档的妆造：先生成一次妆造，再点「归档为衣柜模特」。".to_string());
    };
    if l.file.trim().is_empty() || !root.join(&l.file).is_file() {
        return Err("妆造成片文件不见了：请重新生成妆造后再归档。".to_string());
    }
    let bytes = fs::read(root.join(&l.file)).map_err(|e| format!("读取妆造成片失败：{}", e))?;
    let desc = format!("妆造：{}", l.title.trim_start_matches("妆造："));
    let res = crate::wardrobe::model_import_png_in(root, &bytes, &l.variant, "makeup", &desc)?;
    let model_id = res["model"]["id"].as_str().unwrap_or("").to_string();
    if let Some(it) = meta.looks.iter_mut().find(|x| x.id == l.id) {
        it.archived_model_id = model_id.clone();
    }
    save_meta(root, &mut meta)?;
    Ok(json!({
        "ok": true,
        "lookId": l.id,
        "model": res["model"].clone(),
        "models": res["models"].clone(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-makeup-{}-{}", tag, uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn default_catalog_covers_common_makeup_categories() {
        assert!(CATALOG.len() >= 35, "系统默认化妆品应覆盖常见彩妆（当前 {} 件）", CATALOG.len());
        for (id, _) in CATEGORIES {
            assert!(CATALOG.iter().any(|c| c.category == *id), "缺少分类 {}", id);
        }
        for want in ["口红", "粉底液", "气垫", "遮瑕", "散粉", "眉笔", "眼影盘", "眼线笔", "睫毛膏", "腮红", "修容粉", "高光", "唇釉", "卸妆水", "化妆刷"] {
            assert!(CATALOG.iter().any(|c| c.name == want), "系统默认应包含 {}", want);
        }
        let mut ids: Vec<&str> = CATALOG.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "化妆品 id 不能重复");
        for c in CATALOG {
            assert!(normalize_hex(c.color).is_some(), "{} 默认颜色应为合法 HEX", c.name);
            assert!(!c.shape.is_empty());
        }
        let st = state_in(&tmp_root("catalog")).unwrap();
        assert_eq!(st["items"].as_array().unwrap().len(), CATALOG.len());
        assert_eq!(st["categories"].as_array().unwrap().len(), CATEGORIES.len());
    }

    #[test]
    fn color_override_and_selection_persist() {
        let root = tmp_root("color");
        let st = set_color_in(&root, "mk-lipstick", "#ff3366").unwrap();
        let it = st["items"].as_array().unwrap().iter().find(|x| x["id"] == "mk-lipstick").unwrap().clone();
        assert_eq!(it["colorHex"], "#ff3366");
        assert_eq!(it["defaultColorHex"], "#c23b2c");
        assert!(set_color_in(&root, "mk-nope", "#ffffff").is_err());
        assert!(set_color_in(&root, "mk-lipstick", "red").is_err());
        let st = set_selected_in(&root, &["mk-lipstick".into(), "mk-foundation".into(), "mk-lipstick".into(), "bogus".into()]).unwrap();
        assert_eq!(st["selectedIds"], json!(["mk-lipstick", "mk-foundation"]));
        // 重新读取仍保留
        let st2 = state_in(&root).unwrap();
        let lip = st2["items"].as_array().unwrap().iter().find(|x| x["id"] == "mk-lipstick").unwrap().clone();
        assert_eq!(lip["colorHex"], "#ff3366");
        assert_eq!(lip["selected"], true);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prompt_contains_items_colors_and_keep_identity_rules() {
        let p = makeup_prompt(&[
            ("底妆".into(), "粉底液".into(), "#e3bc9a".into(), "均匀肤色".into()),
            ("唇妆".into(), "口红".into(), "#c23b2c".into(), "唇部上色饱满".into()),
        ]);
        assert!(p.contains("粉底液") && p.contains("#e3bc9a") && p.contains("口红") && p.contains("#c23b2c"));
        assert!(p.contains("只给模特化妆") && p.contains("不要改衣服") && p.contains("全身照"));
        let _ = tmp_root("prompt");
    }

    #[test]
    fn generate_requires_selection_and_model() {
        let root = tmp_root("gen");
        // 没选化妆品 → 人话错误
        let e = generate_in(&root, None).unwrap_err();
        assert!(e.contains("选几样化妆品"), "{}", e);
        // 只选工具类 → 明确提示不需要上妆
        set_selected_in(&root, &["mk-brush".into(), "mk-cleansing-balm".into()]).unwrap();
        let e = generate_in(&root, None).unwrap_err();
        assert!(e.contains("工具") || e.contains("彩妆"), "{}", e);
        // 选了彩妆但没配生图通道 → 给人话错误（不崩）
        set_selected_in(&root, &["mk-lipstick".into()]).unwrap();
        let e = generate_in(&root, None).unwrap_err();
        assert!(e.contains("图像生成") || e.contains("生图"), "{}", e);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_requires_existing_look() {
        let root = tmp_root("archive");
        let e = archive_in(&root, None).unwrap_err();
        assert!(e.contains("还没有可归档的妆造"), "{}", e);
        let _ = fs::remove_dir_all(&root);
    }

    fn tiny_png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            let px = vec![200u8; (w * h * 4) as usize];
            wr.write_image_data(&px).unwrap();
        }
        out
    }

    #[test]
    fn painting_strokes_sanitize_and_persist() {
        let root = tmp_root("paint");
        let raw = json!([
            {
                "itemId": "mk-lipstick",
                "color": "#D24A5D",
                "blend": "multiply",
                "size": 0.028,
                "opacity": 0.68,
                "soft": 0.3,
                "points": [[0.4, 0.115], [0.42, 0.12], [1.5, -2.0]],
                "evil": "drop-me"
            },
            { "itemId": "mk-micellar", "color": "#e6f1f5", "erase": true, "blend": "hack", "size": 9.9, "opacity": 0.001, "soft": 5, "points": [[0.5, 0.5]] },
            { "itemId": "mk-lipstick", "color": "not-a-color", "points": [[0.1, 0.1]] },
            { "itemId": "mk-lipstick", "color": "#112233", "points": [] }
        ]);
        let st = set_painting_in(&root, " model:female-r1 ", &raw).unwrap();
        assert_eq!(st["painting"]["baseKey"], "model:female-r1");
        let strokes = st["painting"]["strokes"].as_array().unwrap();
        assert_eq!(strokes.len(), 2, "非法颜色 / 空笔画应被丢弃：{:?}", strokes);
        let s0 = &strokes[0];
        assert_eq!(s0["color"], "#d24a5d");
        assert_eq!(s0["itemId"], "mk-lipstick");
        assert!(s0.get("evil").is_none(), "只保留画笔需要的字段");
        let pts = s0["points"].as_array().unwrap();
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[2], json!([1.0, 0.0]), "越界坐标夹到 0~1");
        let s1 = &strokes[1];
        assert_eq!(s1["erase"], true);
        assert_eq!(s1["blend"], "multiply", "未知混合模式回退 multiply");
        assert_eq!(s1["size"], 0.25, "笔刷大小夹到上限");
        assert_eq!(s1["opacity"], 0.02, "浓淡夹到下限");
        // 重新读取仍保留
        let st2 = state_in(&root).unwrap();
        assert_eq!(st2["painting"]["baseKey"], "model:female-r1");
        assert_eq!(st2["painting"]["strokes"].as_array().unwrap().len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn save_painting_writes_look_and_clears_painting() {
        let root = tmp_root("savepaint");
        let png = tiny_png(64, 96);
        let data_url = format!("data:image/png;base64,{}", B64.encode(&png));
        // 空 / 非法数据 → 人话错误
        assert!(save_painting_in(&root, "", None, None, false).unwrap_err().contains("手绘妆造图片"));
        assert!(save_painting_in(&root, "data:image/png;base64,!!!", None, None, false).unwrap_err().contains("无效"));
        assert!(save_painting_in(&root, &format!("data:image/png;base64,{}", B64.encode(b"not a png at all, just text")), None, None, false)
            .unwrap_err()
            .contains("PNG"));
        set_painting_in(&root, "model:m1", &json!([{ "itemId": "mk-lipstick", "color": "#c23b2c", "points": [[0.4, 0.1], [0.5, 0.1]] }])).unwrap();
        let res = save_painting_in(&root, &data_url, Some("手绘妆造 · 口红"), Some(&["mk-lipstick".to_string()]), false).unwrap();
        assert_eq!(res["ok"], true, "{:?}", res);
        let look = &res["look"];
        assert_eq!(look["exists"], true);
        assert_eq!(look["title"], "手绘妆造 · 口红");
        assert_eq!(look["itemIds"], json!(["mk-lipstick"]));
        assert_eq!(look["width"], 64);
        assert_eq!(look["height"], 96);
        let id = look["id"].as_str().unwrap().to_string();
        let got = look_png_in(&root, Some(&id)).unwrap();
        assert!(got["dataUrl"].as_str().unwrap().starts_with("data:image/png;base64,"));
        let st = state_in(&root).unwrap();
        assert_eq!(st["current"]["id"], id.as_str());
        assert_eq!(st["painting"]["baseKey"], "", "保存后笔画已合成进成片并清空");
        assert_eq!(st["painting"]["strokes"].as_array().unwrap().len(), 0);
        // 归档为衣柜模特（kind=makeup）
        set_painting_in(&root, "look:x", &json!([{ "itemId": "mk-lipstick", "color": "#c23b2c", "points": [[0.4, 0.1]] }])).unwrap();
        let res2 = save_painting_in(&root, &data_url, Some("手绘妆造 · 口红"), Some(&["mk-lipstick".to_string()]), true).unwrap();
        assert_eq!(res2["ok"], true, "{:?}", res2);
        assert_eq!(res2["model"]["kind"], "makeup");
        assert_eq!(res2["model"]["exists"], true);
        assert!(res2["look"]["archivedModelId"].as_str().unwrap().starts_with("makeup-r"));
        assert!(res2["model"]["id"].as_str().unwrap().starts_with("makeup-r"));
        let st2 = state_in(&root).unwrap();
        assert_eq!(st2["model"]["id"], res2["model"]["id"], "归档后设为当前衣柜模特");
        assert_eq!(st2["current"]["archivedModelId"], res2["model"]["id"]);
        let _ = fs::remove_dir_all(&root);
    }
}
