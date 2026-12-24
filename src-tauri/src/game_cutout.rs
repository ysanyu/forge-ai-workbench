//! 生成美术资产自动透明抠图（纯 Rust，本机处理，不联网）。
//!
//! 为什么需要：豆包 / 本地图像代理生成的 PNG 都是**不透明底**（常见白底 / 浅灰底），
//! 直接放进 UI 设计稿或游戏代码会出现白 / 灰矩形贴图块，角色无法与场景融合；
//! 这里对角色 / 敌人 / 道具 / 动作 / 特效位图做「边框连通洪水填充 + 边缘羽化 + 去 AI 水印」，
//! 输出透明背景 PNG：
//! - 生成资产（`.forge/game-asset-previews/<id>.png`）：原图备份为 `<id>-raw.png`，
//!   再把透明版写回原路径（已有 UI / 代码引用立刻生效，不需要改文件名）；
//! - 手动登记 / 导入 / 非 PNG：不覆盖用户文件，另存 `<id>-cut.png` 并在资产登记表记 `cutout`。
//!
//! 只处理单色干净背景；背景过于复杂（边框颜色方差大 / 找不到统一底色）时跳过，不误伤原图。

use std::fs;
use std::path::Path;

use crate::game_anim_demo::{border_bg, decode_any, erase_watermark, ImageRgba};

/// 边框底色容差：与背景色差值 ≤ HARD 的像素视为背景（连通边框才清除）。
const HARD_TOL: i32 = 24;
/// 边缘羽化容差：背景相邻的过渡像素按差值给半透明 alpha。
const SOFT_TOL: i32 = 56;
/// 已经有超过该比例透明像素的图片视为已抠图，跳过。
const ALREADY_TRANSPARENT_PCT: f32 = 2.0;
/// 抠掉像素少于该比例视为没找到背景（非纯色底），不改动。
const MIN_REMOVED_PCT: f32 = 2.0;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutoutOutcome {
    /// 处理后的相对路径（跳过时为空）。
    pub output_rel: String,
    #[serde(default)]
    pub removed_pixels: usize,
    #[serde(default)]
    pub transparent_pct: f32,
    /// true = 已含透明通道 / 背景不统一，未改动任何文件。
    #[serde(default)]
    pub skipped: bool,
    pub note: String,
}

fn pixel_at(img: &ImageRgba, x: u32, y: u32) -> [u8; 4] {
    let x = x.min(img.w.saturating_sub(1));
    let y = y.min(img.h.saturating_sub(1));
    let i = ((y * img.w + x) * 4) as usize;
    if i + 3 < img.px.len() {
        [img.px[i], img.px[i + 1], img.px[i + 2], img.px[i + 3]]
    } else {
        [0, 0, 0, 255]
    }
}

fn channel_diff(a: [u8; 4], b: [u8; 4]) -> i32 {
    let dr = (a[0] as i32 - b[0] as i32).abs();
    let dg = (a[1] as i32 - b[1] as i32).abs();
    let db = (a[2] as i32 - b[2] as i32).abs();
    dr.max(dg).max(db)
}

fn encode_rgba_png(w: u32, h: u32, px: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc
            .write_header()
            .map_err(|e| format!("编码透明 PNG 头失败：{}", e))?;
        writer
            .write_image_data(px)
            .map_err(|e| format!("编码透明 PNG 数据失败：{}", e))?;
    }
    Ok(out)
}

/// 估算边框主背景色 + 边框背景占比（判断是否纯色干净底）。
fn estimate_background(img: &ImageRgba) -> ([u8; 4], f32) {
    let w = img.w.max(1);
    let h = img.h.max(1);
    let mut samples: Vec<[u8; 4]> = Vec::new();
    let step_x = (w / 64).max(1);
    let step_y = (h / 64).max(1);
    let inset = 2u32.min(w.saturating_sub(1)).min(h.saturating_sub(1));
    for x in (inset..w.saturating_sub(inset)).step_by(step_x as usize) {
        samples.push(pixel_at(img, x, inset));
        samples.push(pixel_at(img, x, h - 1 - inset));
    }
    for y in (inset..h.saturating_sub(inset)).step_by(step_y as usize) {
        samples.push(pixel_at(img, inset, y));
        samples.push(pixel_at(img, w - 1 - inset, y));
    }
    if samples.is_empty() {
        return ([255, 255, 255, 255], 0.0);
    }
    let mut r: Vec<u8> = samples.iter().map(|p| p[0]).collect();
    let mut g: Vec<u8> = samples.iter().map(|p| p[1]).collect();
    let mut b: Vec<u8> = samples.iter().map(|p| p[2]).collect();
    r.sort_unstable();
    g.sort_unstable();
    b.sort_unstable();
    let bg = [r[r.len() / 2], g[g.len() / 2], b[b.len() / 2], 255];
    let near = samples.iter().filter(|p| channel_diff(**p, bg) <= HARD_TOL).count();
    (bg, near as f32 / samples.len() as f32)
}

/// 把不透明纯色底位图抠成透明 PNG。返回 `(png_bytes, removed_pixels)`；
/// 非纯色底 / 已透明 / 抠除比例过小返回 None（表示不改）。
pub fn cutout_to_transparent(img: &ImageRgba) -> Option<(Vec<u8>, usize)> {
    let w = img.w as usize;
    let h = img.h as usize;
    if w < 8 || h < 8 || img.px.len() < w * h * 4 {
        return None;
    }
    let total = w * h;
    // 已经是透明图：跳过
    let mut already = 0usize;
    for p in img.px.chunks_exact(4) {
        if p[3] < 250 {
            already += 1;
        }
    }
    if already * 100 > (total as f32 * ALREADY_TRANSPARENT_PCT) as usize {
        return None;
    }
    let (bg, border_ratio) = estimate_background(img);
    // 边框至少一半以上是同一底色，才认为是纯色干净背景贴图
    if border_ratio < 0.5 {
        return None;
    }
    // 复制一份，去掉右下角 AI 水印（用背景色覆盖），避免水印被当成前景残块
    let mut px = img.px.clone();
    {
        let mut copy = ImageRgba {
            w: img.w,
            h: img.h,
            px: px.clone(),
        };
        erase_watermark(&mut copy, bg);
        px = copy.px;
    }
    let is_bg = |i: usize| -> i32 {
        let r = px[i * 4] as i32;
        let g = px[i * 4 + 1] as i32;
        let b = px[i * 4 + 2] as i32;
        (r - bg[0] as i32)
            .abs()
            .max((g - bg[1] as i32).abs())
            .max((b - bg[2] as i32).abs())
    };
    // 1) 边框种子 + 连通洪水填充（只清与边框连通的同色背景，不碰角色身体内部白色）
    let mut alpha = vec![255u8; total];
    let mut stack: Vec<usize> = Vec::with_capacity(total / 4);
    let mut visited = vec![false; total];
    let mut seed = |i: usize, stack: &mut Vec<usize>, visited: &mut Vec<bool>| {
        if !visited[i] && is_bg(i) <= HARD_TOL {
            visited[i] = true;
            stack.push(i);
        }
    };
    for x in 0..w {
        seed(x, &mut stack, &mut visited);
        seed((h - 1) * w + x, &mut stack, &mut visited);
    }
    for y in 0..h {
        seed(y * w, &mut stack, &mut visited);
        seed(y * w + w - 1, &mut stack, &mut visited);
    }
    let mut removed = 0usize;
    while let Some(i) = stack.pop() {
        if is_bg(i) <= HARD_TOL {
            alpha[i] = 0;
            removed += 1;
        }
        let x = i % w;
        let y = i / w;
        let mut try_push = |ni: usize| {
            if !visited[ni] && is_bg(ni) <= HARD_TOL {
                visited[ni] = true;
                stack.push(ni);
            }
        };
        if x > 0 {
            try_push(i - 1);
        }
        if x + 1 < w {
            try_push(i + 1);
        }
        if y > 0 {
            try_push(i - w);
        }
        if y + 1 < h {
            try_push(i + w);
        }
    }
    if removed * 100 < (total as f32 * MIN_REMOVED_PCT) as usize || removed >= total - 16 {
        return None;
    }
    // 1.5) 被角色包围的同色背景空洞（手臂 / 武器 / 披风之间残留的纯白块）：按连通块清掉与背景几乎同色且面积够大的区域。
    //      容差收紧到 POCKET_TOL（纯白底），小面积（眼睛高光 / 小花纹）保留。
    const POCKET_TOL: i32 = 8;
    const POCKET_MIN_PX: usize = 160;
    let mut pvis = vec![false; total];
    for i in 0..total {
        if pvis[i] || alpha[i] == 0 || is_bg(i) > POCKET_TOL {
            continue;
        }
        let mut comp: Vec<usize> = Vec::new();
        let mut st: Vec<usize> = vec![i];
        pvis[i] = true;
        while let Some(c) = st.pop() {
            comp.push(c);
            let x = c % w;
            let y = c / w;
            let mut push = |ni: usize| {
                if !pvis[ni] && alpha[ni] != 0 && is_bg(ni) <= POCKET_TOL {
                    pvis[ni] = true;
                    st.push(ni);
                }
            };
            if x > 0 {
                push(c - 1);
            }
            if x + 1 < w {
                push(c + 1);
            }
            if y > 0 {
                push(c - w);
            }
            if y + 1 < h {
                push(c + w);
            }
        }
        if comp.len() >= POCKET_MIN_PX {
            for c in comp {
                if alpha[c] != 0 {
                    alpha[c] = 0;
                    removed += 1;
                }
            }
        }
    }
    // 2) 边缘羽化：与已透明像素相邻的过渡像素按与背景差值给半透明，最多迭代 3 圈
    for _ in 0..3 {
        let mut changes: Vec<(usize, u8)> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if alpha[i] == 0 {
                    continue;
                }
                let touch = (x > 0 && alpha[i - 1] == 0)
                    || (x + 1 < w && alpha[i + 1] == 0)
                    || (y > 0 && alpha[i - w] == 0)
                    || (y + 1 < h && alpha[i + w] == 0);
                if !touch {
                    continue;
                }
                let d = is_bg(i);
                if d <= HARD_TOL {
                    // 可能是背景连通块边缘未入队（极少见）：直接透明
                    changes.push((i, 0));
                } else if d < SOFT_TOL {
                    let t = (d - HARD_TOL) as f32 / (SOFT_TOL - HARD_TOL) as f32;
                    let a = (60.0 + t * 195.0).clamp(0.0, 255.0).round() as u8;
                    if a < alpha[i] {
                        changes.push((i, a));
                    }
                }
            }
        }
        if changes.is_empty() {
            break;
        }
        for (i, a) in changes {
            alpha[i] = a;
            if a == 0 {
                removed += 1;
            }
        }
    }
    // 3) 写回 alpha（保留 RGB 原色，透明像素也保留底色 RGB 方便演示动图继续识别背景）
    for i in 0..total {
        px[i * 4 + 3] = alpha[i];
    }
    let bytes = encode_rgba_png(img.w, img.h, &px).ok()?;
    Some((bytes, removed))
}

fn is_bitmap(rel: &str) -> bool {
    matches!(
        Path::new(rel)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "png" | "jpg" | "jpeg" | "webp"
    )
}

/// 对某个资产位图做自动透明抠图。`generated_in_place`：
/// - true（生成资产，位于 `.forge/game-asset-previews/` 下的 PNG）：原图备份 `<id>-raw.png`，透明版写回原路径；
/// - false（手动 / 导入 / 非 PNG）：不覆盖用户文件，另存 `.forge/game-asset-previews/<id>-cut.png`。
pub fn cutout_asset_file(
    project_dir: &Path,
    id: &str,
    rel: &str,
    generated_in_place: bool,
) -> Result<CutoutOutcome, String> {
    let rel_clean = rel.trim().replace('\\', "/");
    if rel_clean.is_empty() || rel_clean.contains("..") || !is_bitmap(&rel_clean) {
        return Ok(CutoutOutcome {
            skipped: true,
            note: "非位图资产，跳过抠图".into(),
            ..Default::default()
        });
    }
    let src = project_dir.join(&rel_clean);
    if !src.is_file() {
        return Ok(CutoutOutcome {
            skipped: true,
            note: "图片文件不存在，跳过抠图".into(),
            ..Default::default()
        });
    }
    let img = match decode_any(&src) {
        Ok(i) => i,
        Err(e) => {
            return Ok(CutoutOutcome {
                skipped: true,
                note: format!("读取图片失败，跳过抠图：{}", e),
                ..Default::default()
            })
        }
    };
    let Some((cut_bytes, removed)) = cutout_to_transparent(&img) else {
        return Ok(CutoutOutcome {
            skipped: true,
            note: "已含透明通道或背景不是纯色干净底，未改动".into(),
            ..Default::default()
        });
    };
    let preview_dir = project_dir.join(crate::game_asset_library::ASSET_PREVIEW_DIR_REL);
    fs::create_dir_all(&preview_dir)
        .map_err(|e| format!("创建资产预览目录失败：{}", e))?;
    let safe: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let safe = safe.trim_matches('-').to_string();
    let safe = if safe.is_empty() { "asset".to_string() } else { safe };
    let total = (img.w as usize * img.h as usize).max(1);
    let pct = ((removed as f32 / total as f32) * 1000.0).round() / 10.0;
    if generated_in_place && rel_clean.to_ascii_lowercase().ends_with(".png") {
        // 原图备份（只落在资产预览目录，不删除不改源用户文件）
        let raw_rel = format!("{}/{}-raw.png", crate::game_asset_library::ASSET_PREVIEW_DIR_REL, safe);
        let raw_path = project_dir.join(&raw_rel);
        if let Ok(raw_png) = encode_rgba_png(img.w, img.h, &img.px) {
            let _ = fs::write(&raw_path, raw_png);
        }
        fs::write(&src, &cut_bytes).map_err(|e| format!("写入透明底资产失败：{}", e))?;
        Ok(CutoutOutcome {
            output_rel: rel_clean,
            removed_pixels: removed,
            transparent_pct: pct,
            skipped: false,
            note: format!(
                "已自动抠成透明底 PNG（去除 {}% 背景，已去水印）；原图备份 `{}`",
                pct, raw_rel
            ),
        })
    } else {
        let out_rel = format!(
            "{}/{}-cut.png",
            crate::game_asset_library::ASSET_PREVIEW_DIR_REL,
            safe
        );
        let out_path = project_dir.join(&out_rel);
        fs::write(&out_path, &cut_bytes).map_err(|e| format!("写入透明底资产失败：{}", e))?;
        Ok(CutoutOutcome {
            output_rel: out_rel,
            removed_pixels: removed,
            transparent_pct: pct,
            skipped: false,
            note: format!("已生成透明底抠图版本（去除 {}% 背景）", pct),
        })
    }
}

/// 找一下边框底色（测试 / 调试用）。
pub fn debug_border_bg(path: &Path) -> Option<[u8; 4]> {
    decode_any(path).ok().map(|i| border_bg(&i))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img_from(f: impl Fn(u32, u32) -> [u8; 4], w: u32, h: u32) -> ImageRgba {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                px.extend_from_slice(&f(x, y));
            }
        }
        ImageRgba { w, h, px }
    }

    fn decode_rgba(bytes: &[u8]) -> ImageRgba {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = dec.read_info().unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        ImageRgba {
            w: info.width,
            h: info.height,
            px: buf[..info.buffer_size()].to_vec(),
        }
    }


    #[test]
    fn removes_enclosed_white_pockets_but_keeps_small_highlights() {
        // 白底 + 蓝色身子（中间挖一个 24×24 白色空洞 = 手臂 / 武器之间的背景残留）
        let img = img_from(
            |x, y| {
                if (12..52).contains(&x) && (12..52).contains(&y) {
                    if (26..44).contains(&x) && (24..42).contains(&y) {
                        [255, 255, 255, 255]
                    } else if (18..22).contains(&x) && (18..22).contains(&y) {
                        [255, 255, 255, 255] // 4×4 眼睛高光（16 px）要保留
                    } else {
                        [30, 40, 190, 255]
                    }
                } else {
                    [255, 255, 255, 255]
                }
            },
            64,
            64,
        );
        let (bytes, _) = cutout_to_transparent(&img).expect("uniform bg should cut");
        let out = decode_rgba(&bytes);
        let alpha_at = |x: u32, y: u32| out.px[((y * out.w + x) * 4 + 3) as usize];
        assert_eq!(alpha_at(0, 0), 0, "外部白底应透明");
        assert_eq!(alpha_at(34, 32), 0, "被包围的 18×18 白色空洞应被清掉");
        assert!(alpha_at(20, 20) > 200, "4×4 白色高光应保留");
        assert_eq!(alpha_at(14, 14), 255, "蓝色主体应保留");
    }

    #[test]
    fn cuts_uniform_white_and_gray_background_but_keeps_subject() {
        for bg in [[252u8, 252, 252], [206, 206, 206]] {
            let img = img_from(
                |x, y| {
                    if (20..44).contains(&x) && (16..48).contains(&y) {
                        [30, 40, 190, 255]
                    } else {
                        [bg[0], bg[1], bg[2], 255]
                    }
                },
                64,
                64,
            );
            let (bytes, removed) = cutout_to_transparent(&img).expect("uniform bg should cut");
            let out = decode_rgba(&bytes);
            // 四角与外部背景透明
            let at = |x: u32, y: u32| {
                let i = ((y * out.w + x) * 4) as usize;
                [out.px[i], out.px[i + 1], out.px[i + 2], out.px[i + 3]]
            };
            assert_eq!(at(0, 0)[3], 0, "bg={:?}", bg);
            assert_eq!(at(63, 63)[3], 0);
            // 中间主体保持不透明与原色
            let mid = at(32, 32);
            assert_eq!(mid, [30, 40, 190, 255]);
            assert!(removed > 3000, "removed={}", removed);
        }
    }

    #[test]
    fn skips_already_transparent_non_uniform_and_tiny_changes() {
        // 已有透明通道
        let transparent = img_from(
            |x, _| if x < 32 { [10, 20, 30, 0] } else { [200, 40, 40, 255] },
            64,
            64,
        );
        assert!(cutout_to_transparent(&transparent).is_none());
        // 边框是花背景（非纯色）
        let noisy = img_from(
            |x, y| {
                let v = ((x * 37 + y * 91) % 256) as u8;
                [v, v.wrapping_mul(3), v.wrapping_add(90), 255]
            },
            64,
            64,
        );
        assert!(cutout_to_transparent(&noisy).is_none());
        // 纯色底但主体占满（几乎没背景可删）
        let full = img_from(|x, y| [(x % 200) as u8, (y % 200) as u8, 60, 255], 64, 64);
        assert!(cutout_to_transparent(&full).is_none());
    }

    #[test]
    fn cutout_asset_file_writes_in_place_with_raw_backup_and_cut_copy() {
        let root = std::env::temp_dir().join(format!("forge-cutout-test-{}", uuid::Uuid::new_v4()));
        let dir = root.join("game");
        let previews = dir.join(crate::game_asset_library::ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&previews).unwrap();
        let img = img_from(
            |x, y| {
                if (24..40).contains(&x) && (12..52).contains(&y) {
                    [200, 60, 30, 255]
                } else {
                    [250, 250, 250, 255]
                }
            },
            64,
            64,
        );
        let raw = encode_rgba_png(64, 64, &img.px).unwrap();
        let rel = ".forge/game-asset-previews/gen-character-hero.png";
        fs::write(dir.join(rel), &raw).unwrap();
        // 生成资产：原图备份 -raw.png，透明版写回原路径
        let out = cutout_asset_file(&dir, "gen-character-hero", rel, true).unwrap();
        assert!(!out.skipped, "{}", out.note);
        assert_eq!(out.output_rel, rel);
        assert!(previews.join("gen-character-hero-raw.png").is_file());
        let after = decode_rgba(&fs::read(dir.join(rel)).unwrap());
        assert_eq!(after.px[3], 0, "角落应透明");
        let mid = ((32 * 64 + 32) * 4) as usize;
        assert_eq!(after.px[mid + 3], 255, "主体应不透明");
        // 再跑一次应跳过（已透明）
        let again = cutout_asset_file(&dir, "gen-character-hero", rel, true).unwrap();
        assert!(again.skipped);
        // 手动 / 用户文件：不覆盖原图，另存 -cut.png
        let manual_rel = ".forge/game-asset-previews/user-hero.png";
        fs::write(dir.join(manual_rel), &raw).unwrap();
        let out2 = cutout_asset_file(&dir, "asset-user", manual_rel, false).unwrap();
        assert!(!out2.skipped);
        assert_eq!(out2.output_rel, ".forge/game-asset-previews/asset-user-cut.png");
        assert_eq!(fs::read(dir.join(manual_rel)).unwrap(), raw, "用户原图必须原样保留");
        let _ = fs::remove_dir_all(root);
    }
}
