//! 古风套装（汉服朝代套装库）。
//!
//! 资源：`src-tauri/resources/wardrobe-hanfu/`（manifest.json + covers/*.jpg + parts/*.jpg，
//! 17 套 · 6 朝代：汉制 3 / 魏晋 3 / 唐制 3 / 宋制 3 / 明制 3 / 清制 2）。
//! 参考用户素材 `new-chat-7/hanfu-assets`（套装总览.html / sets.json / parts.json）：
//! 每套 = 服装（封面整套参考图）+ 本朝代共用配套件（发型 / 头饰 / 鞋）。
//! **以套装形式选择**：前端选一套 → `wardrobe::hanfu_tryon_in` 用 模特 + 套装封面 + 配套件
//! 生成整身试穿（缓存 `tryon/r{rev}-hanset-{id}.png`），不单独搭配单品。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;

include!("wardrobe_hanfu_assets.rs");

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct HanfuPart {
    /// 发型 / 头饰 / 鞋
    #[serde(default)]
    pub slot: String,
    #[serde(default)]
    pub name: String,
    /// 相对 resources/wardrobe-hanfu/ 的文件名（如 parts/han-hair.jpg）
    #[serde(default)]
    pub file: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct HanfuSet {
    #[serde(default)]
    pub id: String,
    /// 朝代 slug，如 01-汉制
    #[serde(default)]
    pub dynasty: String,
    #[serde(default)]
    pub dynasty_title: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub source: String,
    /// 整套服装封面（相对 resources/wardrobe-hanfu/）
    #[serde(default)]
    pub cover: String,
    #[serde(default)]
    pub parts: Vec<HanfuPart>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct HanfuDynasty {
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub reps: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct HanfuManifest {
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub dynasties: Vec<HanfuDynasty>,
    #[serde(default)]
    pub sets: Vec<HanfuSet>,
}

/// 解析内置 manifest（只读一次）。
pub fn manifest() -> &'static HanfuManifest {
    static M: OnceLock<HanfuManifest> = OnceLock::new();
    M.get_or_init(|| {
        serde_json::from_str::<HanfuManifest>(include_str!("../resources/wardrobe-hanfu/manifest.json"))
            .unwrap_or_default()
    })
}

/// 给前端状态用的古风套装清单（只有元数据，不含图片 data URL）。
pub fn manifest_json() -> Value {
    let m = manifest();
    json!({
        "note": m.note,
        "dynasties": m.dynasties,
        "sets": m.sets,
    })
}

pub fn sets() -> &'static [HanfuSet] {
    &manifest().sets
}

pub fn find_set(id: &str) -> Option<&'static HanfuSet> {
    let key = id.trim();
    if key.is_empty() {
        return None;
    }
    sets().iter().find(|s| s.id == key)
}

/// 套装里去重后的配套件（清制的发型与头饰是同一张旗头图，只送一张参考图）。
pub fn unique_parts(set: &HanfuSet) -> Vec<&HanfuPart> {
    let mut seen: Vec<&str> = Vec::new();
    let mut out: Vec<&HanfuPart> = Vec::new();
    for p in &set.parts {
        let f = p.file.as_str();
        if f.is_empty() || seen.iter().any(|x| *x == f) {
            continue;
        }
        seen.push(f);
        out.push(p);
    }
    out
}

/// manifest 里登记过的素材（封面 / 配套件）才允许读取。
pub fn is_known_asset(rel: &str) -> bool {
    sets()
        .iter()
        .any(|s| s.cover == rel || s.parts.iter().any(|p| p.file == rel))
}

pub fn asset_bytes(rel: &str) -> Option<&'static [u8]> {
    let clean = rel.trim();
    if !is_known_asset(clean) {
        return None;
    }
    HANFU_ASSET_BYTES
        .iter()
        .find(|(p, _)| *p == clean)
        .map(|(_, b)| *b)
}

pub fn mime_of(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

/// 读一张古风套装素材（封面 / 配套件）为 data URL（桌面端用；H5 直接走 api/hanfu/<rel> 字节路由）。
pub fn asset_json(rel: &str) -> Result<Value, String> {
    let clean = rel.trim().trim_start_matches('/');
    if !is_known_asset(clean) {
        return Err("找不到这张古风套装素材：请刷新衣柜后重试。".to_string());
    }
    let bytes = asset_bytes(clean)
        .ok_or_else(|| "古风套装素材缺失：请重新安装 / 更新 Forge 后重试。".to_string())?;
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    let mime = mime_of(bytes);
    Ok(json!({
        "ok": true,
        "path": clean,
        "mime": mime,
        "dataUrl": format!("data:{};base64,{}", mime, B64.encode(bytes)),
    }))
}

fn part_instruction(slot: &str) -> &'static str {
    match slot.trim() {
        "发型" => "给模特换上参考图里的古风发髻发型（发色与造型按参考图），把模特原来的现代发型完全替换掉",
        "头饰" => "戴在发髻对应的位置（按参考图的造型与配色）",
        "鞋" => "穿在双脚上，左右脚各一只、鞋尖朝前，不要穿反",
        _ => "按参考图造型佩戴 / 穿在对应位置",
    }
}

/// 古风套装整身试穿提示词：第 1 张模特，第 2 张整套服装参考图，之后是配套件（去重后的顺序）。
pub fn tryon_prompt(set: &HanfuSet) -> String {
    let parts = unique_parts(set);
    let mut s = String::new();
    s.push_str(&format!(
        "参考图共 {} 张：第 1 张是正面站立的模特全身照；第 2 张是古风套装「{}」（{}）的整套服装参考图；",
        parts.len() + 2,
        set.title,
        set.dynasty_title
    ));
    for (i, p) in parts.iter().enumerate() {
        s.push_str(&format!("第 {} 张是配套{}「{}」{}", i + 3, p.slot, p.name, if i + 1 == parts.len() { "。\n" } else { "；" }));
    }
    s.push_str(&format!(
        "请基于第 1 张的模特完成真实 AI 试穿，生成一张模特穿着这套古风套装的全身照（整套换装，不是单品搭配）：\n- 整套服装「{}」：把第 2 张参考图里的整套古风服装完整穿在模特身上——整套同款同色、上下装 / 袍 / 裙 / 披帛成套一起穿（不要只穿其中一件），按参考图还原形制、层次、花纹、颜色与花纹方向；领口在上、衣摆裙摆朝下，不要穿反、不要上下颠倒；古风宽袖 / 长裙自然垂坠贴合身形。\n",
        set.title
    ));
    for p in &parts {
        s.push_str(&format!("- 配套{}「{}」：{}。\n", p.slot, p.name, part_instruction(&p.slot)));
    }
    s.push_str("模特原来的白色吊带背心和浅灰色短裤被这套古风服装完全替换（或遮住），不要露出来。\n");
    s.push_str("保持第 1 张模特的脸、表情、站姿、身材比例和浅灰色摄影棚背景与原图完全一致；只更换服装、发型与配饰。\n");
    s.push_str("只输出一张模特单人正面全身照，竖构图 2:3，头顶到脚底完整入镜、居中。不要拼接图，不要保留参考图边框，不要文字、不要水印、不要 logo。");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_has_17_sets_across_6_dynasties_and_all_assets_exist() {
        let m = manifest();
        assert_eq!(m.sets.len(), 17, "古风套装应为 17 套");
        assert_eq!(m.dynasties.len(), 6, "应有 6 个朝代分组");
        let mut seen_ids = Vec::new();
        for s in &m.sets {
            assert!(!s.id.is_empty() && !seen_ids.iter().any(|x| x == &s.id), "套装 id 重复：{}", s.id);
            seen_ids.push(s.id.clone());
            assert!(!s.title.is_empty() && !s.dynasty_title.is_empty(), "{}", s.id);
            assert!(asset_bytes(&s.cover).is_some(), "缺封面：{} {}", s.id, s.cover);
            assert!(!s.parts.is_empty(), "{} 缺配套件", s.id);
            for p in &s.parts {
                assert!(asset_bytes(&p.file).is_some(), "缺配套件图：{} {}", s.id, p.file);
            }
        }
        assert!(m.sets.iter().any(|s| s.id == "han1" && s.title.contains("马王堆")));
        assert!(m.sets.iter().any(|s| s.id == "qing2"), "清制应有 2 套");
        // 非清单内文件不允许读
        assert!(asset_bytes("covers/nope.jpg").is_none());
        assert!(asset_json("../manifest.json").is_err());
        assert!(asset_json("covers/han1.jpg").unwrap()["dataUrl"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn tryon_prompt_lists_whole_set_and_dedup_parts() {
        let set = find_set("han1").unwrap();
        let prompt = tryon_prompt(set);
        assert!(prompt.contains("整套服装「粉灰马王堆曲裾」") && prompt.contains("汉制（秦汉深衣）"), "{}", prompt);
        assert!(prompt.contains("配套发型「秦汉双环髻发包」") && prompt.contains("配套鞋"), "{}", prompt);
        assert!(prompt.contains("整套换装") && prompt.contains("不要只穿其中一件"), "{}", prompt);
        assert!(prompt.contains("参考图共 5 张"), "{}", prompt);

        // 清制：发型与头饰同为旗头同一张图 → 去重后只送一张
        let qing = find_set("qing1").unwrap();
        let up = unique_parts(qing);
        assert_eq!(up.len(), 2, "旗头去重后应为 发型 + 鞋 两张：{:?}", up);
        let qp = tryon_prompt(qing);
        assert!(qp.contains("参考图共 4 张"), "{}", qp);
    }
}
