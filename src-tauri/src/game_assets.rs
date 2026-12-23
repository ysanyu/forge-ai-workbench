//! 小游戏素材 / 动画资产：素材清单、导入复制、校验与提示词注入。
//!
//! 素材本体留在项目自己的资源目录（Web 引擎 `frontend/public/assets/`，
//! Godot / LayaAir `frontend/assets/`），元数据与动画约定记在
//! `.forge/game-assets.json`（随 `.forge/` 被 git 忽略）。
//! 导入只复制用户选中的本机文件：绝不覆盖同名但内容不同的文件，也绝不删除任何文件。

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::generator::{
    ensure_forge_ignored, normalize_game_engine, normalize_kind, read_meta, KIND_MINIGAME,
};

pub const GAME_ASSETS_MANIFEST_REL: &str = ".forge/game-assets.json";
const MAX_SCAN_FILES: usize = 300;
const MAX_SCAN_DEPTH: usize = 4;
const MAX_IMPORT_FILES: usize = 40;
const MAX_IMPORT_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_IMPORT_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
const LARGE_FILE_WARN_BYTES: u64 = 20 * 1024 * 1024;
const TOTAL_SIZE_WARN_BYTES: u64 = 100 * 1024 * 1024;

const ALLOWED_IMPORT_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "svg", "json", "atlas", "skel", "glb", "gltf", "bin",
    "mp3", "ogg", "wav", "m4a", "flac", "aac", "fnt", "ttf", "otf", "woff", "woff2", "csv", "txt",
    // 动画 / 技能全过程演示视频（本地参考素材，游戏代码里可不直接加载）
    "mp4", "webm", "mov", "m4v",
];

const ASSET_KIND_VALUES: &[&str] = &[
    "spritesheet",
    "skeleton",
    "image",
    "model",
    "audio",
    "video",
    "font",
    "json",
    "other",
];

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetMetaEntry {
    #[serde(default)]
    pub file: String,
    /// 留空表示按扩展名自动识别；可覆盖为 spritesheet / skeleton 等
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub animation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(default)]
    pub note: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
struct AssetManifest {
    #[serde(default = "manifest_version")]
    version: u32,
    #[serde(default)]
    assets: Vec<AssetMetaEntry>,
}

fn manifest_version() -> u32 {
    1
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GameAssetFile {
    pub file: String,
    pub name: String,
    /// 实际生效的类型（元数据覆盖或按扩展名推断）
    pub kind: String,
    pub kind_label: String,
    /// 按扩展名推断的类型（未受元数据影响）
    pub auto_kind: String,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub role: String,
    pub animation: String,
    pub frame_width: Option<u32>,
    pub frame_height: Option<u32>,
    pub fps: Option<f64>,
    pub note: String,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GameAssetsState {
    pub engine: String,
    pub engine_label: String,
    pub asset_dir: String,
    pub runtime_prefix: String,
    pub files: Vec<GameAssetFile>,
    pub total_bytes: u64,
    pub issues: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GameAssetsImportResult {
    pub state: GameAssetsState,
    pub imported: Vec<String>,
    pub notes: Vec<String>,
}

pub fn engine_display_name(engine: &str) -> &'static str {
    match normalize_game_engine(engine) {
        "pixi" => "PixiJS",
        "three" => "Three.js",
        "canvas" => "原生 Canvas",
        "godot" => "Godot 4",
        "laya" => "LayaAir 3",
        _ => "Phaser 3",
    }
}

/// 返回（素材绝对目录，相对项目路径，运行时引用前缀）。
pub fn asset_root(project_dir: &Path, engine: &str) -> (PathBuf, String, String) {
    match normalize_game_engine(engine) {
        "godot" => (
            project_dir.join("frontend/assets"),
            "frontend/assets".to_string(),
            "res://assets/".to_string(),
        ),
        "laya" => (
            project_dir.join("frontend/assets"),
            "frontend/assets".to_string(),
            "assets/".to_string(),
        ),
        _ => (
            project_dir.join("frontend/public/assets"),
            "frontend/public/assets".to_string(),
            "assets/".to_string(),
        ),
    }
}

pub fn kind_from_ext(ext: &str) -> &'static str {
    match ext.to_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" => "image",
        "atlas" | "skel" => "skeleton",
        "json" => "json",
        "glb" | "gltf" => "model",
        "mp3" | "ogg" | "wav" | "m4a" | "flac" | "aac" => "audio",
        "mp4" | "webm" | "mov" | "m4v" => "video",
        "fnt" | "ttf" | "otf" | "woff" | "woff2" => "font",
        _ => "other",
    }
}

pub fn asset_kind_label(kind: &str) -> &'static str {
    match kind {
        "spritesheet" => "精灵图",
        "skeleton" => "骨骼 / 图集",
        "image" => "图片",
        "model" => "3D 模型",
        "audio" => "音频",
        "video" => "视频（全过程）",
        "font" => "字体",
        "json" => "JSON",
        _ => "其他",
    }
}

fn file_ext(rel: &str) -> String {
    rel.rsplit('/')
        .next()
        .unwrap_or(rel)
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default()
}

fn skip_internal(rel: &str, engine: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if name.starts_with('.') || name.eq_ignore_ascii_case("thumbs.db") {
        return true;
    }
    let lower = name.to_lowercase();
    if lower.ends_with(".import") || lower.ends_with(".uid") || lower.ends_with(".meta") {
        return true;
    }
    // LayaAir 3 的工程场景文件不是素材
    engine == "laya" && rel == "Scene.ls"
}

fn collect_files(
    root: &Path,
    dir: &Path,
    depth: usize,
    engine: &str,
    out: &mut Vec<(String, PathBuf, u64)>,
) {
    if depth > MAX_SCAN_DEPTH || out.len() >= MAX_SCAN_FILES {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for ent in entries {
        if out.len() >= MAX_SCAN_FILES {
            break;
        }
        let p = ent.path();
        let Ok(md) = fs::symlink_metadata(&p) else {
            continue;
        };
        // 不跟随符号链接，避免把工程外任意文件卷进素材清单
        if md.file_type().is_symlink() {
            continue;
        }
        if md.is_dir() {
            collect_files(root, &p, depth + 1, engine, out);
        } else if md.is_file() {
            let Ok(rel) = p.strip_prefix(root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if rel.is_empty() || skip_internal(&rel, engine) {
                continue;
            }
            out.push((rel, p, md.len()));
        }
    }
}

fn parse_manifest(project_dir: &Path, warnings: &mut Vec<String>) -> AssetManifest {
    let path = project_dir.join(GAME_ASSETS_MANIFEST_REL);
    let raw = fs::read_to_string(&path).unwrap_or_default();
    if raw.trim().is_empty() {
        return AssetManifest::default();
    }
    match serde_json::from_str::<AssetManifest>(&raw) {
        Ok(m) => m,
        Err(_) => {
            warnings.push(
                "素材清单 .forge/game-assets.json 无法解析，已按空清单处理；保存任意素材信息会重建清单"
                    .to_string(),
            );
            AssetManifest::default()
        }
    }
}

fn load_manifest(project_dir: &Path) -> AssetManifest {
    let mut ignore = Vec::new();
    parse_manifest(project_dir, &mut ignore)
}

fn save_manifest(project_dir: &Path, manifest: &AssetManifest) -> Result<(), String> {
    ensure_forge_ignored(project_dir);
    fs::create_dir_all(project_dir.join(".forge"))
        .map_err(|e| format!("创建 .forge 目录失败: {}", e))?;
    let text = serde_json::to_string_pretty(manifest)
        .map_err(|e| format!("序列化素材清单失败: {}", e))?;
    fs::write(
        project_dir.join(GAME_ASSETS_MANIFEST_REL),
        format!("{}\n", text),
    )
    .map_err(|e| format!("保存素材清单失败: {}", e))
}

fn normalize_meta_kind(kind: &str) -> Option<&'static str> {
    let k = kind.trim();
    if k.is_empty() {
        return None;
    }
    ASSET_KIND_VALUES.iter().copied().find(|v| *v == k)
}

fn u24_le(b: &[u8]) -> u32 {
    b[0] as u32 | ((b[1] as u32) << 8) | ((b[2] as u32) << 16)
}

fn png_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 24 || !b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
    let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
    (w > 0 && h > 0).then_some((w, h))
}

fn jpeg_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 1 < b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let mut marker = b[i + 1];
        while marker == 0xFF && i + 2 < b.len() {
            i += 1;
            marker = b[i + 1];
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            i += 2;
            continue;
        }
        if marker == 0xD9 || marker == 0xDA || i + 4 > b.len() {
            break;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if len < 2 {
            break;
        }
        let is_sof = (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker);
        if is_sof && i + 9 <= b.len() {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        i += 2 + len;
    }
    None
}

fn webp_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 30 || &b[0..4] != b"RIFF" || &b[8..12] != b"WEBP" {
        return None;
    }
    match &b[12..16] {
        b"VP8X" => {
            let w = 1 + u24_le(&b[24..27]);
            let h = 1 + u24_le(&b[27..30]);
            (w > 0 && h > 0).then_some((w, h))
        }
        b"VP8 " => {
            let w = (u16::from_le_bytes([b[26], b[27]]) & 0x3FFF) as u32;
            let h = (u16::from_le_bytes([b[28], b[29]]) & 0x3FFF) as u32;
            (w > 0 && h > 0).then_some((w, h))
        }
        b"VP8L" => {
            if b.len() < 25 || b[20] != 0x2F {
                return None;
            }
            let b0 = b[21] as u32;
            let b1 = b[22] as u32;
            let b2 = b[23] as u32;
            let b3 = b[24] as u32;
            let w = 1 + ((b1 & 0x3F) << 8 | b0);
            let h = 1 + ((b3 & 0x0F) << 10 | b2 << 2 | ((b1 & 0xC0) >> 6));
            (w > 0 && h > 0).then_some((w, h))
        }
        _ => None,
    }
}

fn image_dimensions(path: &Path, ext: &str) -> Option<(u32, u32)> {
    let size = fs::metadata(path).ok()?.len();
    // 只看头部信息，避免把超大图片整份读进内存
    let read_cap = size.min(32 * 1024 * 1024) as usize;
    let mut buf = vec![0u8; read_cap];
    let mut f = fs::File::open(path).ok()?;
    let mut read = 0usize;
    while read < read_cap {
        match f.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => return None,
        }
    }
    let b = &buf[..read];
    match ext {
        "png" => png_dims(b),
        "jpg" | "jpeg" => jpeg_dims(b),
        "gif" => {
            if b.len() >= 10 && b.starts_with(b"GIF") {
                let w = u16::from_le_bytes([b[6], b[7]]) as u32;
                let h = u16::from_le_bytes([b[8], b[9]]) as u32;
                (w > 0 && h > 0).then_some((w, h))
            } else {
                None
            }
        }
        "webp" => webp_dims(b),
        _ => None,
    }
}

fn validate_json_file(path: &Path, rel: &str, is_gltf: bool) -> Vec<String> {
    let mut issues = Vec::new();
    let raw = match fs::read_to_string(path) {
        Ok(v) => v,
        Err(e) => {
            issues.push(format!("读取 {} 失败: {}", rel, e));
            return issues;
        }
    };
    let value = match serde_json::from_str::<serde_json::Value>(&raw) {
        Ok(v) => v,
        Err(e) => {
            issues.push(format!(
                "{} JSON 语法错误（第 {} 行第 {} 列）: {}",
                rel,
                e.line(),
                e.column(),
                e
            ));
            return issues;
        }
    };
    if is_gltf {
        let mut check_uri = |uri: &str, what: &str| {
            let uri = uri.trim();
            if uri.is_empty() || uri.starts_with("data:") {
                return;
            }
            if uri.starts_with("http://") || uri.starts_with("https://") {
                issues.push(format!(
                    "{} 引用了联网资源（{}），请改为本地内嵌 .glb",
                    rel, what
                ));
                return;
            }
            if uri.contains("..") || uri.starts_with('/') {
                issues.push(format!("{} 的 {} 路径不合法: {}", rel, what, uri));
                return;
            }
            let parent = path.parent().unwrap_or(Path::new("."));
            if !parent.join(uri).is_file() {
                issues.push(format!("{} 引用的本地文件不存在: {}", rel, uri));
            }
        };
        if let Some(arr) = value.get("buffers").and_then(|v| v.as_array()) {
            for buf in arr {
                if let Some(uri) = buf.get("uri").and_then(|v| v.as_str()) {
                    check_uri(uri, "buffers.uri");
                }
            }
        }
        if let Some(arr) = value.get("images").and_then(|v| v.as_array()) {
            for img in arr {
                if let Some(uri) = img.get("uri").and_then(|v| v.as_str()) {
                    check_uri(uri, "images.uri");
                }
            }
        }
    }
    issues
}

fn validate_glb_file(path: &Path, rel: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let mut head = [0u8; 12];
    match fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)) {
        Ok(()) => {}
        Err(_) => {
            issues.push(format!("{} 读取失败（不是有效的 GLB 模型）", rel));
            return issues;
        }
    }
    if &head[0..4] != b"glTF" {
        issues.push(format!("{} 不是有效的 GLB 模型（缺少 glTF 文件头）", rel));
        return issues;
    }
    let version = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    if version != 2 {
        issues.push(format!(
            "{} 是 glTF {}，请导出 glTF 2.0 的 .glb",
            rel, version
        ));
    }
    issues
}

fn validate_atlas_file(path: &Path, rel: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let raw = match fs::read_to_string(path) {
        Ok(v) => v,
        Err(_) => return issues,
    };
    let parent = path.parent().unwrap_or(Path::new("."));
    for line in raw.lines().take(4000) {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        // 图集页面图片名是独占一行、不带冒号/空白的文件名
        if t.contains(' ') || t.contains('\t') || t.contains(':') {
            continue;
        }
        let lower = t.to_lowercase();
        if !(lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".webp"))
        {
            continue;
        }
        if t.contains("..") || t.starts_with('/') || t.starts_with('\\') {
            issues.push(format!("{} 引用的图片路径不合法: {}", rel, t));
            continue;
        }
        if !parent.join(t).is_file() {
            issues.push(format!("{} 引用的图集页面图片不存在: {}", rel, t));
        }
    }
    issues
}

pub fn game_assets_state(project_dir: &Path) -> Result<GameAssetsState, String> {
    let meta = read_meta(project_dir).unwrap_or_default();
    if normalize_kind(&meta.kind) != KIND_MINIGAME {
        return Err("素材 / 动画管理仅用于小游戏项目".to_string());
    }
    let engine = normalize_game_engine(&meta.frontend).to_string();
    let (root, asset_dir, runtime_prefix) = asset_root(project_dir, &engine);

    let mut warnings: Vec<String> = Vec::new();
    let manifest = parse_manifest(project_dir, &mut warnings);
    let map: BTreeMap<String, AssetMetaEntry> = manifest
        .assets
        .into_iter()
        .map(|e| (e.file.clone(), e))
        .collect();

    let mut collected: Vec<(String, PathBuf, u64)> = Vec::new();
    if root.is_dir() {
        collect_files(&root, &root, 0, &engine, &mut collected);
    }

    let mut files = Vec::new();
    let mut issues: Vec<String> = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for (rel, abs, size) in collected {
        seen.insert(rel.clone());
        total_bytes = total_bytes.saturating_add(size);
        let name = rel.rsplit('/').next().unwrap_or(&rel).to_string();
        let ext = file_ext(&rel);
        let auto_kind = kind_from_ext(&ext).to_string();
        let entry = map.get(&rel).cloned().unwrap_or_else(|| AssetMetaEntry {
            file: rel.clone(),
            ..Default::default()
        });
        let mut effective_kind = if entry.kind.trim().is_empty() {
            auto_kind.clone()
        } else {
            match normalize_meta_kind(&entry.kind) {
                Some(k) => k.to_string(),
                None => {
                    warnings.push(format!(
                        "{} 的素材类型「{}」未知，已按扩展名识别",
                        rel, entry.kind
                    ));
                    auto_kind.clone()
                }
            }
        };
        // 图片填了帧宽 / 帧高且未明确指定类型时，自动按精灵图校验
        if effective_kind == auto_kind
            && auto_kind == "image"
            && entry.kind.trim().is_empty()
            && (entry.frame_width.is_some() || entry.frame_height.is_some())
        {
            effective_kind = "spritesheet".to_string();
        }

        if size > LARGE_FILE_WARN_BYTES {
            warnings.push(format!(
                "{} 超过 20 MB（{:.1} MB），注意首屏加载体积",
                rel,
                size as f64 / 1024.0 / 1024.0
            ));
        }

        let mut width = None;
        let mut height = None;
        if auto_kind == "image" && ext != "svg" {
            if let Some((w, h)) = image_dimensions(&abs, &ext) {
                width = Some(w);
                height = Some(h);
            } else {
                warnings.push(format!(
                    "{} 无法读取图片尺寸（支持 PNG / JPEG / WebP / GIF）",
                    rel
                ));
            }
        }

        match (entry.frame_width, entry.frame_height) {
            (Some(_), None) | (None, Some(_)) => {
                issues.push(format!(
                    "{} 只填了帧宽 / 帧高中的一个，请同时填写或都留空",
                    rel
                ));
            }
            (Some(0), _) | (_, Some(0)) => {
                issues.push(format!("{} 的帧宽 / 帧高必须大于 0", rel));
            }
            _ => {}
        }
        if let Some(fps) = entry.fps {
            if !fps.is_finite() || fps <= 0.0 || fps > 240.0 {
                issues.push(format!("{} 的帧率应在 0.1 ~ 240 fps 之间", rel));
            }
        }
        if effective_kind == "spritesheet" {
            if auto_kind != "image" {
                issues.push(format!("{} 标记为精灵图，但不是图片文件", rel));
            } else if entry.frame_width.is_none() || entry.frame_height.is_none() {
                warnings.push(format!(
                    "{} 是精灵图但没填帧宽 / 帧高，无法做帧网格校验（可在右侧补全）",
                    rel
                ));
            } else if let (Some(fw), Some(fh), Some(w), Some(h)) =
                (entry.frame_width, entry.frame_height, width, height)
            {
                if fw > 0 && fh > 0 {
                    if w % fw != 0 || h % fh != 0 {
                        issues.push(format!(
                            "{} 图片尺寸 {}×{} 不能被帧宽×帧高 {}×{} 整除",
                            rel, w, h, fw, fh
                        ));
                    } else {
                        let count = (w / fw) * (h / fh);
                        if count > 4096 {
                            warnings.push(format!(
                                "{} 按帧网格可切出 {} 帧，帧数偏多，确认帧宽 / 帧高是否填对",
                                rel, count
                            ));
                        }
                    }
                }
            }
        }

        match ext.as_str() {
            "json" => issues.extend(validate_json_file(&abs, &rel, false)),
            "gltf" => issues.extend(validate_json_file(&abs, &rel, true)),
            "glb" => issues.extend(validate_glb_file(&abs, &rel)),
            "atlas" => issues.extend(validate_atlas_file(&abs, &rel)),
            _ => {}
        }

        files.push(GameAssetFile {
            file: rel.clone(),
            name,
            kind_label: asset_kind_label(&effective_kind).to_string(),
            kind: effective_kind,
            auto_kind,
            size,
            width,
            height,
            role: entry.role,
            animation: entry.animation,
            frame_width: entry.frame_width,
            frame_height: entry.frame_height,
            fps: entry.fps,
            note: entry.note,
        });
    }

    for file in map.keys() {
        if !seen.contains(file) {
            issues.push(format!("素材清单中的文件不存在: {}", file));
        }
    }
    if total_bytes > TOTAL_SIZE_WARN_BYTES {
        warnings.push(format!(
            "素材总量 {:.1} MB，超过 100 MB，考虑压缩或拆分按需加载",
            total_bytes as f64 / 1024.0 / 1024.0
        ));
    }

    Ok(GameAssetsState {
        engine_label: engine_display_name(&engine).to_string(),
        engine,
        asset_dir,
        runtime_prefix,
        files,
        total_bytes,
        issues,
        warnings,
    })
}

fn clean_text(raw: &str, max_chars: usize, label: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.chars().count() > max_chars {
        return Err(format!(
            "{}太长了（最多 {} 字），请精简后再保存",
            label, max_chars
        ));
    }
    Ok(trimmed.to_string())
}

pub fn save_asset_meta(
    project_dir: &Path,
    file: &str,
    mut meta: AssetMetaEntry,
) -> Result<GameAssetsState, String> {
    let current = game_assets_state(project_dir)?;
    if !current.files.iter().any(|f| f.file == file) {
        return Err(format!(
            "素材不存在: {}（请刷新素材列表后再试）",
            file
        ));
    }
    meta.file = file.to_string();
    meta.kind = meta.kind.trim().to_string();
    if !meta.kind.is_empty() && normalize_meta_kind(&meta.kind).is_none() {
        return Err(format!("不支持的素材类型: {}", meta.kind));
    }
    meta.role = clean_text(&meta.role, 120, "角色 / 用途")?;
    meta.animation = clean_text(&meta.animation, 240, "动作 / 裁剪名")?;
    meta.note = clean_text(&meta.note, 500, "说明")?;
    if meta.frame_width.is_some() != meta.frame_height.is_some() {
        return Err("帧宽和帧高要同时填写（或都留空）".to_string());
    }
    if let Some(fw) = meta.frame_width {
        if fw == 0 || fw > 8192 {
            return Err("帧宽必须在 1 ~ 8192 之间".to_string());
        }
    }
    if let Some(fh) = meta.frame_height {
        if fh == 0 || fh > 8192 {
            return Err("帧高必须在 1 ~ 8192 之间".to_string());
        }
    }
    if let Some(fps) = meta.fps {
        if !fps.is_finite() || fps <= 0.0 || fps > 240.0 {
            return Err("帧率应在 0.1 ~ 240 fps 之间".to_string());
        }
    }

    let mut manifest = load_manifest(project_dir);
    manifest.version = 1;
    manifest.assets.retain(|e| e.file != file);
    let is_empty = meta.kind.is_empty()
        && meta.role.is_empty()
        && meta.animation.is_empty()
        && meta.frame_width.is_none()
        && meta.frame_height.is_none()
        && meta.fps.is_none()
        && meta.note.is_empty();
    if !is_empty {
        manifest.assets.push(meta);
    }
    manifest.assets.sort_by(|a, b| a.file.cmp(&b.file));
    save_manifest(project_dir, &manifest)?;
    game_assets_state(project_dir)
}

fn unique_dest(root: &Path, name: &str) -> Result<(PathBuf, String, bool), String> {
    let direct = root.join(name);
    if !direct.exists() {
        return Ok((direct, name.to_string(), false));
    }
    // 同名不同内容：不动已有文件，派生 name-2.ext
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), Some(e.to_string())),
        _ => (name.to_string(), None),
    };
    for i in 2..=999u32 {
        let candidate = match &ext {
            Some(e) => format!("{}-{}.{}", stem, i, e),
            None => format!("{}-{}", stem, i),
        };
        let p = root.join(&candidate);
        if !p.exists() {
            return Ok((p, candidate, true));
        }
    }
    Err(format!(
        "同名素材太多，无法为 {} 生成新文件名，请先整理目录",
        name
    ))
}

pub fn game_assets_import(
    project_dir: &Path,
    paths: &[String],
) -> Result<GameAssetsImportResult, String> {
    let meta = read_meta(project_dir).unwrap_or_default();
    if normalize_kind(&meta.kind) != KIND_MINIGAME {
        return Err("素材 / 动画管理仅用于小游戏项目".to_string());
    }
    if paths.is_empty() {
        return Err("请选择要导入的素材文件".to_string());
    }
    if paths.len() > MAX_IMPORT_FILES {
        return Err(format!(
            "一次最多导入 {} 个素材文件，请分批导入",
            MAX_IMPORT_FILES
        ));
    }
    let engine = normalize_game_engine(&meta.frontend).to_string();
    let (root, _, _) = asset_root(project_dir, &engine);

    let mut staged: Vec<(PathBuf, String)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    for raw in paths {
        let src = PathBuf::from(raw.trim());
        let md = fs::metadata(&src).map_err(|_| format!("找不到素材文件: {}", src.display()))?;
        if !md.is_file() {
            notes.push(format!("已跳过非文件: {}", src.display()));
            continue;
        }
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if name.is_empty() || name.starts_with('.') {
            notes.push(format!("已跳过不支持的文件名: {}", src.display()));
            continue;
        }
        let ext = src
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !ALLOWED_IMPORT_EXTS.contains(&ext.as_str()) {
            return Err(format!(
                "不支持导入 .{} 文件（{}）：请选择图片 / JSON / 图集 / 骨骼 / GLB / 音频 / 字体等素材",
                if ext.is_empty() { "?" } else { ext.as_str() },
                name
            ));
        }
        if md.len() == 0 {
            notes.push(format!("已跳过空文件: {}", name));
            continue;
        }
        if md.len() > MAX_IMPORT_FILE_BYTES {
            return Err(format!(
                "素材 {} 太大（{:.1} MB），单个文件最多 50 MB，请压缩后再导入",
                name,
                md.len() as f64 / 1024.0 / 1024.0
            ));
        }
        total = total.saturating_add(md.len());
        if total > MAX_IMPORT_TOTAL_BYTES {
            return Err("一次导入的素材总大小不能超过 200 MB，请分批导入".to_string());
        }
        staged.push((src, name));
    }
    if staged.is_empty() {
        return Err("没有可导入的素材文件（所选文件为空或文件名不受支持）".to_string());
    }
    fs::create_dir_all(&root).map_err(|e| format!("创建素材目录失败: {}", e))?;

    let mut imported: Vec<String> = Vec::new();
    for (src, name) in staged {
        let direct = root.join(&name);
        let same_content = direct.is_file()
            && fs::metadata(&direct).map(|m| m.len()).ok()
                == fs::metadata(&src).map(|m| m.len()).ok()
            && match (fs::read(&src), fs::read(&direct)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            };
        if same_content {
            notes.push(format!("{} 已存在且内容相同，跳过复制", name));
            imported.push(name);
            continue;
        }
        let (dest, final_name, renamed) = unique_dest(&root, &name)?;
        fs::copy(&src, &dest).map_err(|e| format!("复制素材 {} 失败: {}", name, e))?;
        if renamed {
            notes.push(format!(
                "{} 已存在且内容不同，新素材保存为 {}",
                name, final_name
            ));
        }
        imported.push(final_name);
    }
    let state = game_assets_state(project_dir)?;
    Ok(GameAssetsImportResult {
        state,
        imported,
        notes,
    })
}

fn engine_loading_guide(engine: &str) -> &'static str {
    match normalize_game_engine(engine) {
        "pixi" => {
            "PixiJS 加载规则：图片 / 精灵图用 `PIXI.Assets.load`（图集用 `.json` + 图片），精灵图按清单的 `frameWidth/frameHeight` 切帧或使用图集帧名；`PIXI.AnimatedSprite` 按 fps 与循环规则播放动作。`Assets.load` 用 `try/catch` 包住，失败 / 纹理缺失时改用 `PIXI.Graphics` 占位并保持状态机。Spine / DragonBones 需要对应运行时包，缺运行时用逐帧或代码骨骼替身。\n"
        }
        "three" => {
            "Three.js 加载规则：3D 模型用 `GLTFLoader().load('assets/<file>.glb')`，用 `AnimationMixer` 播放清单里列出的 clip 名（`gltf.animations` 里按名查找，找不到就保持占位）；贴图 / 精灵用 `TextureLoader`。加载失败（error 回调 / reject）时回退 `Mesh` 几何体（CapsuleGeometry / BoxGeometry / SphereGeometry）与纯色材质，保持移动 / 攻击 / 受击状态机。\n"
        }
        "canvas" => {
            "原生 Canvas 规则：用 `new Image()` 加载 `assets/<file>`，`onload` 后按 `frameWidth/frameHeight` 计算 `sx/sy/sw/sh` 绘制当前帧，`onerror` 标记缺失并绘制代码占位（矩形 / 圆 / 渐变）；帧动画用时间累加帧索引并按 fps 取整、循环规则按动作配置。遇到 3D GLB 骨骼时以代码绘制造型占位为主，不引入无法加载的外部运行时。\n"
        }
        "godot" => {
            "Godot 4 规则：素材放 `res://assets/<file>`；加载前先 `ResourceLoader.exists(path)` 再 `load()`（`preload` 只用于确定存在的文件）；2D 帧动画用 `Sprite2D` + `SpriteFrames` 或 `AnimatedSprite2D`（按帧宽高切帧），骨骼 / 3D 用 `Skeleton2D` / 导入 GLB 后走 `AnimationPlayer` / `AnimationTree` 并播放清单里写的动画名。素材缺失时用 `_draw()` 绘制几何占位，不要让 `load()` 报错中断运行。\n"
        }
        "laya" => {
            "LayaAir 3 规则：素材放 `assets/<file>`；用 `Laya.loader.load(urls, ...)` 异步加载并检查加载结果 / `Laya.loader.getRes(url)` 是否存在再创建纹理或动画；精灵图 / 帧动画用引擎动画或 `Graphics` 按帧矩形绘制，Spine / DragonBones 只在引擎已带运行时且素材齐全时使用。加载失败（结果为空 / error 回调）用 `Laya.Sprite` 图形占位。\n"
        }
        _ => {
            "Phaser 3 规则：`preload` 里 `this.load.spritesheet(key, 'assets/<file>', { frameWidth, frameHeight })`、`this.load.atlas(key, 'assets/<json>', 'assets/<png>')` 或 `this.load.image`；`create` 里用 `this.anims.create({ key, frames: this.anims.generateFrameNumbers(key, { start, end }), frameRate, repeat })`，播放 `sprite.play('run')`。加载失败或 `!this.textures.exists(key)` 时用 `Graphics` 绘制造型占位并保持状态机。Spine / DragonBones 需对应运行时与加载器，缺运行时时用逐帧或代码骨骼替身。\n"
        }
    }
}

/// 给对话 / 原型 / UI / 验收提示词注入小游戏素材清单与引擎加载 / 占位规则。
/// 非小游戏项目返回空串。
pub fn game_assets_prompt_block(project_dir: &Path) -> String {
    let Ok(state) = game_assets_state(project_dir) else {
        return String::new();
    };
    let mut out = String::from("\n\n---\n【小游戏素材 / 动画加载与占位回退】\n");
    out.push_str(&format!(
        "素材目录：`{}`（运行时引用前缀 `{}`）；只能使用本地素材，禁止引用联网 / CDN 资源。素材清单保存在 `.forge/game-assets.json`。\n",
        state.asset_dir, state.runtime_prefix
    ));
    if state.files.is_empty() {
        out.push_str(
            "当前还没有导入素材文件。角色 / 场景先使用代码绘制的占位图形（矩形 / 圆 / 渐变 / 程序图形），但角色动作状态机（idle / run / jump / attack / hurt / death 等）必须完整可用；用户后续在 Forge 顶栏「素材/动画」面板导入本机素材并登记角色 / 动作 / 帧规格后，按清单切换为真实素材，缺失时仍回退占位。\n",
        );
    } else {
        out.push_str(&format!("当前素材清单（共 {} 个）：\n", state.files.len()));
        for f in &state.files {
            if out.chars().count() > 3600 {
                out.push_str("- …（其余素材见 `.forge/game-assets.json`）\n");
                break;
            }
            let mut parts: Vec<String> = Vec::new();
            if let (Some(w), Some(h)) = (f.width, f.height) {
                parts.push(format!("{}×{}", w, h));
            }
            parts.push(format!("{:.1} KB", f.size as f64 / 1024.0));
            if !f.role.is_empty() {
                parts.push(format!("角色/用途: {}", f.role));
            }
            if !f.animation.is_empty() {
                parts.push(format!("动作/裁剪名: {}", f.animation));
            }
            match (f.frame_width, f.frame_height) {
                (Some(fw), Some(fh)) => {
                    let mut s = format!("帧 {}×{}", fw, fh);
                    if let Some(fps) = f.fps {
                        s.push_str(&format!(" @ {:.1}fps", fps));
                    }
                    parts.push(s);
                }
                _ => {
                    if let Some(fps) = f.fps {
                        parts.push(format!("{:.1}fps", fps));
                    }
                }
            }
            if !f.note.is_empty() {
                parts.push(format!("说明: {}", f.note));
            }
            out.push_str(&format!(
                "- `{}` [{}]（{}）\n",
                f.file,
                f.kind_label,
                parts.join(" · ")
            ));
        }
    }
    if !state.issues.is_empty() {
        out.push_str(
            "素材校验发现问题（生成代码时不要假设这些素材一定加载成功，保留占位回退，并提醒用户在「素材/动画」面板修正）：\n",
        );
        for issue in state.issues.iter().take(8) {
            out.push_str(&format!("- {}\n", issue));
        }
    }
    out.push_str(engine_loading_guide(&state.engine));
    out.push_str(
        "通用要求：加载任何素材前先确认文件存在 / 加载成功，任何失败（onerror / catch / 资源不存在）都必须回退到代码绘制占位，禁止白屏或控制台报错；加载成功则按清单里的角色、动作、帧尺寸、裁剪名切换动画。新增素材或动作约定时同步更新玩法设计卡「角色与动作」。\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generator::{generate, GenerateOptions};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(1);

    fn tmp_root() -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "forge-game-assets-test-{}-{}",
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn game_opts(root: &Path, engine: &str) -> GenerateOptions {
        GenerateOptions {
            name: "动作游戏".into(),
            dir: root.to_string_lossy().to_string(),
            kind: KIND_MINIGAME.into(),
            frontend: engine.into(),
            backend: "none".into(),
            ui: "none".into(),
            description: "横版动作闯关".into(),
            orientation: "landscape".into(),
            ..Default::default()
        }
    }

    fn write_png(path: &Path, w: u32, h: u32) {
        let mut bytes = vec![0u8; 33];
        bytes[0..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        bytes[8..12].copy_from_slice(&13u32.to_be_bytes());
        bytes[12..16].copy_from_slice(b"IHDR");
        bytes[16..20].copy_from_slice(&w.to_be_bytes());
        bytes[20..24].copy_from_slice(&h.to_be_bytes());
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn rejects_non_minigame_and_handles_empty_state() {
        let root = tmp_root();
        let pc = GenerateOptions {
            name: "pc-app".into(),
            dir: root.to_string_lossy().to_string(),
            kind: "pc".into(),
            frontend: "react".into(),
            ui: "tailwind".into(),
            backend: "none".into(),
            ..Default::default()
        };
        generate(&pc, "").unwrap();
        let pc_dir = root.join("pc-app");
        assert!(game_assets_state(&pc_dir).unwrap_err().contains("仅用于小游戏"));
        assert!(game_assets_import(&pc_dir, &[]).unwrap_err().contains("仅用于小游戏"));
        assert!(game_assets_prompt_block(&pc_dir).is_empty());

        let o = game_opts(&root, "phaser");
        generate(&o, "").unwrap();
        let game = root.join("动作游戏");
        let st = game_assets_state(&game).unwrap();
        assert_eq!(st.asset_dir, "frontend/public/assets");
        assert_eq!(st.runtime_prefix, "assets/");
        assert_eq!(st.engine_label, "Phaser 3");
        assert!(st.files.is_empty() && st.issues.is_empty());
        let prompt = game_assets_prompt_block(&game);
        assert!(prompt.contains("还没有导入素材") && prompt.contains("Phaser 3 规则"), "{}", prompt);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn imports_validates_and_saves_metadata() {
        let root = tmp_root();
        let o = game_opts(&root, "phaser");
        generate(&o, "").unwrap();
        let dir = root.join("动作游戏");
        let src_dir = root.join("src-assets");
        fs::create_dir_all(&src_dir).unwrap();
        write_png(&src_dir.join("hero.png"), 96, 48);

        let result = game_assets_import(
            &dir,
            &[src_dir.join("hero.png").to_string_lossy().to_string()],
        )
        .unwrap();
        assert_eq!(result.imported, vec!["hero.png".to_string()]);
        let asset_file = dir.join("frontend/public/assets/hero.png");
        assert!(asset_file.is_file(), "导入应复制到项目素材目录");

        // 同名同内容不重复建文件
        let again = game_assets_import(
            &dir,
            &[src_dir.join("hero.png").to_string_lossy().to_string()],
        )
        .unwrap();
        assert_eq!(again.imported, vec!["hero.png".to_string()]);
        assert!(again.notes.iter().any(|n| n.contains("内容相同")));

        // 保存精灵图元数据：96×48，帧 48×24 → 2×2 帧
        let meta = AssetMetaEntry {
            kind: "spritesheet".into(),
            role: "player".into(),
            animation: "idle:0-1;run:2-3".into(),
            frame_width: Some(48),
            frame_height: Some(24),
            fps: Some(12.0),
            note: "主角".into(),
            ..Default::default()
        };
        let st = save_asset_meta(&dir, "hero.png", meta.clone()).unwrap();
        let f = &st.files[0];
        assert_eq!(f.kind, "spritesheet");
        assert_eq!(f.width, Some(96));
        assert_eq!(f.height, Some(48));
        assert_eq!(f.role, "player");
        assert!(st.issues.is_empty(), "{:?}", st.issues);
        assert!(dir.join(GAME_ASSETS_MANIFEST_REL).is_file());

        // 帧宽不整除 → 校验报错
        let mut bad = meta.clone();
        bad.frame_width = Some(50);
        let st = save_asset_meta(&dir, "hero.png", bad).unwrap();
        assert!(st.issues.iter().any(|i| i.contains("整除")), "{:?}", st.issues);

        // 只填帧宽 → 拒绝
        let mut half = meta.clone();
        half.frame_height = None;
        assert!(save_asset_meta(&dir, "hero.png", half)
            .unwrap_err()
            .contains("同时填写"));
        // 未知类型 → 拒绝
        let mut unknown = meta.clone();
        unknown.kind = "alien".into();
        assert!(save_asset_meta(&dir, "hero.png", unknown)
            .unwrap_err()
            .contains("不支持"));
        // 空元数据 = 清掉清单条目
        let cleared = save_asset_meta(&dir, "hero.png", AssetMetaEntry::default()).unwrap();
        assert!(cleared.files[0].role.is_empty());
        assert!(!load_manifest(&dir).assets.iter().any(|e| e.file == "hero.png"));

        // 提示词带素材清单与精灵图规格
        save_asset_meta(&dir, "hero.png", meta).unwrap();
        let prompt = game_assets_prompt_block(&dir);
        assert!(
            prompt.contains("hero.png")
                && prompt.contains("精灵图")
                && prompt.contains("帧 48×24 @ 12.0fps"),
            "{}",
            prompt
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn import_never_overwrites_and_rejects_bad_files() {
        let root = tmp_root();
        let o = game_opts(&root, "godot");
        generate(&o, "").unwrap();
        let dir = root.join("动作游戏");
        let src = root.join("src");
        fs::create_dir_all(&src).unwrap();
        write_png(&src.join("hero.png"), 32, 32);
        let r = game_assets_import(&dir, &[src.join("hero.png").to_string_lossy().to_string()])
            .unwrap();
        assert_eq!(r.imported, vec!["hero.png".to_string()]);
        assert_eq!(r.state.asset_dir, "frontend/assets");
        assert_eq!(r.state.runtime_prefix, "res://assets/");
        let original = fs::read(dir.join("frontend/assets/hero.png")).unwrap();

        // 同名不同内容 → 保留原文件，派生 hero-2.png
        write_png(&src.join("hero.png"), 64, 32);
        let changed = fs::read(src.join("hero.png")).unwrap();
        assert_ne!(original, changed);
        let r2 =
            game_assets_import(&dir, &[src.join("hero.png").to_string_lossy().to_string()])
                .unwrap();
        assert_eq!(r2.imported, vec!["hero-2.png".to_string()]);
        assert_eq!(
            fs::read(dir.join("frontend/assets/hero.png")).unwrap(),
            original,
            "原文件绝不能被覆盖"
        );
        assert!(r2.notes.iter().any(|n| n.contains("hero-2.png")));

        // 不支持的扩展名 → 明确报错
        fs::write(src.join("evil.exe"), b"MZ").unwrap();
        let err = game_assets_import(&dir, &[src.join("evil.exe").to_string_lossy().to_string()])
            .unwrap_err();
        assert!(err.contains("不支持导入"), "{}", err);
        assert!(!dir.join("frontend/assets/evil.exe").exists());

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn validates_atlas_glb_gltf_and_manifest_missing() {
        let root = tmp_root();
        let o = game_opts(&root, "laya");
        generate(&o, "").unwrap();
        let dir = root.join("动作游戏");
        let assets = dir.join("frontend/assets");
        fs::create_dir_all(&assets).unwrap();
        fs::write(
            assets.join("hero.atlas"),
            "hero.png\nsize: 64,64\nidle\nbounds: 0,0,32,32\n",
        )
        .unwrap();
        fs::write(assets.join("bad.glb"), b"not-a-glb-file").unwrap();
        fs::write(
            assets.join("remote.gltf"),
            r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"https://example.com/a.bin"}]}"#,
        )
        .unwrap();
        fs::write(assets.join("broken.json"), "{bad json").unwrap();
        // LayaAir 工程场景文件不算素材
        fs::create_dir_all(assets.join("..")).unwrap();
        fs::write(dir.join("frontend/assets/Scene.ls"), "{}").unwrap();

        let st = game_assets_state(&dir).unwrap();
        assert!(st.files.iter().any(|f| f.file == "hero.atlas"), "{:?}", st.files);
        assert!(!st.files.iter().any(|f| f.file.ends_with(".ls")), "Scene.ls 不应算素材");
        assert!(st.issues.iter().any(|i| i.contains("图集页面图片不存在")), "{:?}", st.issues);
        assert!(st.issues.iter().any(|i| i.contains("不是有效的 GLB")), "{:?}", st.issues);
        assert!(st.issues.iter().any(|i| i.contains("联网资源")), "{:?}", st.issues);
        assert!(st.issues.iter().any(|i| i.contains("JSON 语法错误")), "{:?}", st.issues);
        assert_eq!(st.asset_dir, "frontend/assets");

        // 补上图集图片后对应问题消失
        write_png(&assets.join("hero.png"), 64, 64);
        let st2 = game_assets_state(&dir).unwrap();
        assert!(!st2.issues.iter().any(|i| i.contains("图集页面图片不存在")));

        // 清单里有文件但磁盘被删 → 校验报错
        save_asset_meta(
            &dir,
            "hero.png",
            AssetMetaEntry {
                role: "player".into(),
                ..Default::default()
            },
        )
        .unwrap();
        fs::remove_file(assets.join("hero.png")).unwrap();
        let st3 = game_assets_state(&dir).unwrap();
        assert!(st3.issues.iter().any(|i| i.contains("清单中的文件不存在: hero.png")), "{:?}", st3.issues);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn design_template_has_actor_section_and_prompt_is_injected_only_for_minigame() {
        let root = tmp_root();
        let o = game_opts(&root, "godot");
        generate(&o, "").unwrap();
        let dir = root.join("动作游戏");
        let design = crate::generator::game_design_state(&dir).unwrap().content;
        assert!(design.contains("角色与动作"), "{}", design);
        assert!(design.contains("精灵图规格") && design.contains("骨骼 / 模型规格"), "{}", design);
        assert!(design.contains("素材缺失兜底") && design.contains("frontend/assets/"), "{}", design);
        assert!(design.contains("## 7. 验收清单"), "{}", design);
        let prompt = crate::generator::game_design_prompt_block(&dir);
        assert!(prompt.contains("玩法设计卡") && prompt.contains("素材 / 动画加载与占位回退"), "{}", prompt);
        assert!(prompt.contains("Godot 4 规则"), "{}", prompt);

        let pc_root = tmp_root();
        let pc = GenerateOptions {
            name: "pc-app".into(),
            dir: pc_root.to_string_lossy().to_string(),
            kind: "pc".into(),
            frontend: "react".into(),
            ui: "tailwind".into(),
            backend: "none".into(),
            ..Default::default()
        };
        generate(&pc, "").unwrap();
        assert!(game_assets_prompt_block(&pc_root.join("pc-app")).is_empty());
        assert!(!crate::generator::game_design_prompt_block(&pc_root.join("pc-app")).contains("素材 / 动画"));

        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(pc_root).unwrap();
    }
}
