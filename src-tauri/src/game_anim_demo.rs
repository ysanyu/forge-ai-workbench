//! 动画资产「全过程演示」动图：从精灵图 / 特效图自动切帧并装配为循环播放的 APNG（非视频）。
//!
//! 设计：
//! - 输入：资产库里已登记且存在的 PNG 精灵图 / 特效图（`.forge/game-asset-previews/*.png`）；
//!   非 PNG（jpg / webp）用本机 ffmpeg 解码成 PNG 再处理。
//! - 抹掉右下角 AI 水印区（低对比度小字），切出等尺寸帧，统一尺寸并做轻量降采样（最大边 ≤ 480），
//!   输出 `.forge/game-asset-previews/<id>-demo.png`（APNG：acTL 循环，逐帧 fcTL / fdAT）。
//! - 网格：先自动识别（行带 + 边界占用评分），用户可在资产详情手动指定 rows / cols / fps 重切。
//! - 只写 `.forge/game-asset-previews/` 下应用自己的 `-demo.png` 与缩略图，不删除、不改用户源文件。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_EDGE: u32 = 480;
const DEFAULT_FPS: u32 = 10;
const MIN_FPS: u32 = 2;
const MAX_FPS: u32 = 30;
const MAX_FRAMES: usize = 60;
const MAX_ROWS: u32 = 8;
const MAX_COLS: u32 = 12;

#[derive(Debug, Clone, Default)]
pub struct DemoResult {
    pub rel_path: String,
    pub frames: usize,
    pub fps: u32,
    pub rows: u32,
    pub cols: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Default)]
pub struct DemoOptions {
    pub rows: Option<u32>,
    pub cols: Option<u32>,
    pub fps: Option<u32>,
}

pub(crate) struct ImageRgba {
    pub(crate) w: u32,
    pub(crate) h: u32,
    /// RGBA8, row-major
    pub(crate) px: Vec<u8>,
}

fn decode_png(path: &Path) -> Result<ImageRgba, String> {
    let data = fs::read(path).map_err(|e| format!("读取图片失败：{}", e))?;
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("解析 PNG 失败：{}", e))?;
    let mut buf = vec![0u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("解码 PNG 帧失败：{}", e))?;
    let (w, h) = (info.width, info.height);
    let bytes = &buf[..info.buffer_size()];
    let color = info.color_type;
    let px = match color {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for c in bytes.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for c in bytes.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err("不支持的索引色 PNG（请转为 RGB/RGBA 后再切帧）".to_string());
        }
    };
    if px.len() != (w * h * 4) as usize {
        return Err("PNG 解码结果尺寸不匹配".to_string());
    }
    Ok(ImageRgba { w, h, px })
}

fn find_tool(name: &str) -> Option<PathBuf> {
    if let Ok(p) = which::which(name) {
        return Some(p);
    }
    crate::path_ext::candidate_paths(name).into_iter().next()
}

pub(crate) fn decode_any(path: &Path) -> Result<ImageRgba, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "png" {
        if let Ok(img) = decode_png(path) {
            return Ok(img);
        }
    }
    // 非 PNG / 解码失败：用本机 ffmpeg 转成 PNG 再读
    let ffmpeg = find_tool("ffmpeg").ok_or_else(|| {
        "精灵图不是 PNG，且本机没有 ffmpeg 可转换：请把精灵图导出为 PNG 后再生成演示动图".to_string()
    })?;
    let tmp = std::env::temp_dir().join(format!("forge-demo-decode-{}.png", uuid::Uuid::new_v4()));
    let out = Command::new(&ffmpeg)
        .args(["-y", "-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1"])
        .arg(&tmp)
        .output()
        .map_err(|e| format!("调用 ffmpeg 转换精灵图失败：{}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "精灵图无法解码（{}）；请确认文件是完整图片。",
            err.trim().chars().take(120).collect::<String>()
        ));
    }
    let img = decode_png(&tmp);
    let _ = fs::remove_file(&tmp);
    img
}

fn pixel(img: &ImageRgba, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * img.w + x) * 4) as usize;
    [img.px[i], img.px[i + 1], img.px[i + 2], img.px[i + 3]]
}

pub(crate) fn border_bg(img: &ImageRgba) -> [u8; 4] {
    // 取四边中点像素的众数近似：直接取四角与四边中点的中位数
    let pts = [
        pixel(img, 0, 0),
        pixel(img, img.w - 1, 0),
        pixel(img, 0, img.h - 1),
        pixel(img, img.w - 1, img.h - 1),
        pixel(img, img.w / 2, 0),
        pixel(img, img.w / 2, img.h - 1),
        pixel(img, 0, img.h / 2),
        pixel(img, img.w - 1, img.h / 2),
    ];
    let mut r: Vec<u8> = pts.iter().map(|p| p[0]).collect();
    let mut g: Vec<u8> = pts.iter().map(|p| p[1]).collect();
    let mut b: Vec<u8> = pts.iter().map(|p| p[2]).collect();
    r.sort_unstable();
    g.sort_unstable();
    b.sort_unstable();
    [r[r.len() / 2], g[g.len() / 2], b[b.len() / 2], 255]
}

/// 把右下角 AI 水印区（底部约 8% 高 × 右侧约 25% 宽）用背景色抹掉，避免水印进演示动图。
pub(crate) fn erase_watermark(img: &mut ImageRgba, bg: [u8; 4]) {
    let y0 = ((img.h as f64 * 0.92) as u32).min(img.h.saturating_sub(1));
    let x0 = ((img.w as f64 * 0.75) as u32).min(img.w.saturating_sub(1));
    for y in y0..img.h {
        for x in x0..img.w {
            let i = ((y * img.w + x) * 4) as usize;
            img.px[i] = bg[0];
            img.px[i + 1] = bg[1];
            img.px[i + 2] = bg[2];
            img.px[i + 3] = 255;
        }
    }
}

fn diff_from_bg(px: &[u8], bg: [u8; 4]) -> u32 {
    let d = (px[0] as i32 - bg[0] as i32).abs()
        + (px[1] as i32 - bg[1] as i32).abs()
        + (px[2] as i32 - bg[2] as i32).abs();
    d as u32
}

/// 按行投影切出行带（每带是一行动作帧）。返回 (y0, y1) 闭区间列表。
pub(crate) fn detect_row_bands(img: &ImageRgba, bg: [u8; 4]) -> Vec<(u32, u32)> {
    let w = img.w as usize;
    let h = img.h as usize;
    let mut rows = vec![0usize; h];
    for y in 0..h {
        let mut c = 0usize;
        for x in 0..w {
            if diff_from_bg(&pixel(img, x as u32, y as u32), bg) > 40 {
                c += 1;
            }
        }
        rows[y] = c;
    }
    let thr = ((w as f64) * 0.004).max(2.0) as usize;
    let min_len = ((h as f64) * 0.04).max(24.0) as usize;
    let gap = ((h as f64) * 0.015).max(6.0) as usize;
    let mut raw: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    for y in 0..h {
        if rows[y] > thr {
            if start.is_none() {
                start = Some(y);
            }
        } else if let Some(s) = start.take() {
            if y - s >= min_len {
                raw.push((s, y - 1));
            }
        }
    }
    if let Some(s) = start {
        if h - s >= min_len {
            raw.push((s, h - 1));
        }
    }
    // 同一行内被空隙断开的块合并
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (s, e) in raw {
        if let Some(last) = merged.last_mut() {
            if s.saturating_sub(last.1) <= gap {
                last.1 = e;
                continue;
            }
        }
        merged.push((s, e));
    }
    merged.into_iter().map(|(a, b)| (a as u32, b as u32)).collect()
}

/// 给定行带，按边界占用评分选列数（2..=10）；返回列分界 x 坐标（含 0 与 W）。
pub(crate) fn detect_col_splits(img: &ImageRgba, bg: [u8; 4], y0: u32, y1: u32) -> Vec<u32> {
    let w = img.w;
    let h = (y1 - y0 + 1) as usize;
    let mut col = vec![0f64; w as usize];
    for x in 0..w {
        let mut c = 0usize;
        for y in y0..=y1 {
            if diff_from_bg(&pixel(img, x, y), bg) > 40 {
                c += 1;
            }
        }
        col[x as usize] = c as f64;
    }
    let total: f64 = col.iter().sum();
    if total <= 0.0 || h == 0 {
        return vec![0, w];
    }
    let mean_overall = total / (w as f64);
    // 单元内有内容的列阈值：过低（纯背景）的列不算内容
    let content_thr = (mean_overall * 0.05).max(1.0);
    let mut best: Option<(f64, u32)> = None;
    for n in 2..=10u32 {
        let cell = (w as f64) / (n as f64);
        if cell < 40.0 {
            continue;
        }
        let strip = ((cell * 0.03).round() as usize).max(2);
        let mut bsum = 0f64;
        for i in 1..n {
            let x = ((w as f64) * (i as f64) / (n as f64)).round() as usize;
            let lo = x.saturating_sub(strip);
            let hi = (x + strip).min(w as usize);
            let seg = &col[lo..hi];
            bsum += seg.iter().sum::<f64>() / (seg.len().max(1) as f64);
        }
        let boundary_ratio = (bsum / ((n - 1) as f64)) / mean_overall.max(1e-6);
        // 单元内部空洞惩罚：真正的一格只有一帧，格子中间不应出现长段空列；
        // 若候选列数偏小（例如 4 列被并成 2 列），单元内部会出现明显空带 → 加罚，避免只选最小列数。
        let mut gap_sum = 0f64;
        for i in 0..n {
            let lo = ((w as f64) * (i as f64) / (n as f64)).round() as usize;
            let hi = ((w as f64) * ((i + 1) as f64) / (n as f64)).round() as usize;
            let seg = &col[lo.min(w as usize)..hi.min(w as usize)];
            let first = seg.iter().position(|&v| v > content_thr);
            let last = seg.iter().rposition(|&v| v > content_thr);
            let gap = match (first, last) {
                (Some(a), Some(b)) if b > a => {
                    seg[a..=b].iter().filter(|&&v| v <= content_thr).count() as f64
                        / (b - a + 1) as f64
                }
                _ => 1.0,
            };
            gap_sum += gap;
        }
        let gap_ratio = gap_sum / (n as f64);
        let ratio = boundary_ratio + gap_ratio * 0.45;
        let better = match best {
            None => true,
            Some((br, bn)) => ratio < br - 0.03 || ((ratio - br).abs() <= 0.03 && n > bn),
        };
        if better {
            best = Some((ratio, n));
        }
    }
    let n = best.map(|(_, n)| n).unwrap_or(1);
    (0..=n)
        .map(|i| ((w as f64) * (i as f64) / (n as f64)).round() as u32)
        .collect()
}

struct FrameCrop {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

fn crop_frame(img: &ImageRgba, bg: [u8; 4], c: &FrameCrop) -> (u32, u32, Vec<u8>) {
    let w = c.x1.saturating_sub(c.x0).max(1);
    let h = c.y1.saturating_sub(c.y0).max(1);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let p = pixel(img, (c.x0 + x).min(img.w - 1), (c.y0 + y).min(img.h - 1));
            // 抠掉与背景同色的底色（保留角色本体）
            let is_bg = diff_from_bg(&p, bg) <= 40;
            let i = ((y * w + x) * 4) as usize;
            if is_bg {
                out[i + 3] = 0;
            } else {
                out[i] = p[0];
                out[i + 1] = p[1];
                out[i + 2] = p[2];
                out[i + 3] = p[3];
            }
        }
    }
    (w, h, out)
}

/// 把多帧（可能尺寸不同）按最近邻合成到统一尺寸 `cell_w × cell_h` 的 RGBA 序列，并整体缩到最大边 ≤ MAX_EDGE。
fn normalize_frames(frames: Vec<(u32, u32, Vec<u8>)>) -> Result<(u32, u32, Vec<Vec<u8>>), String> {
    if frames.is_empty() {
        return Err("没有切出可用的帧".to_string());
    }
    let max_w = frames.iter().map(|f| f.0).max().unwrap_or(1).max(1);
    let max_h = frames.iter().map(|f| f.1).max().unwrap_or(1).max(1);
    let scale = {
        let m = max_w.max(max_h) as f64;
        if m > MAX_EDGE as f64 {
            MAX_EDGE as f64 / m
        } else {
            1.0
        }
    };
    let out_w = ((max_w as f64 * scale).round() as u32).max(1);
    let out_h = ((max_h as f64 * scale).round() as u32).max(1);
    let mut out_frames = Vec::with_capacity(frames.len());
    for (fw, fh, px) in &frames {
        let mut out = vec![0u8; (out_w * out_h * 4) as usize];
        for y in 0..out_h {
            let sy = ((y as f64 / scale).floor() as u32).min(fh.saturating_sub(1));
            for x in 0..out_w {
                let sx = ((x as f64 / scale).floor() as u32).min(fw.saturating_sub(1));
                let si = ((sy * fw + sx) * 4) as usize;
                let di = ((y * out_w + x) * 4) as usize;
                out[di..di + 4].copy_from_slice(&px[si..si + 4]);
            }
        }
        out_frames.push(out);
    }
    Ok((out_w, out_h, out_frames))
}

fn encode_apng(w: u32, h: u32, frames: &[Vec<u8>], fps: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_animated(frames.len() as u32, 0)
            .map_err(|e| format!("初始化 APNG 失败：{}", e))?;
        enc.set_frame_delay(1, fps.max(1) as u16)
            .map_err(|e| format!("设置帧率失败：{}", e))?;
        enc.set_dispose_op(png::DisposeOp::Background)
            .map_err(|e| format!("设置帧处置失败：{}", e))?;
        enc.set_blend_op(png::BlendOp::Source)
            .map_err(|e| format!("设置帧混合失败：{}", e))?;
        let mut writer = enc
            .write_header()
            .map_err(|e| format!("写入 APNG 头失败：{}", e))?;
        for frame in frames {
            writer
                .set_frame_delay(1, fps.max(1) as u16)
                .map_err(|e| format!("设置帧延时失败：{}", e))?;
            writer
                .write_image_data(frame)
                .map_err(|e| format!("写入 APNG 帧失败：{}", e))?;
        }
        writer
            .finish()
            .map_err(|e| format!("收尾 APNG 失败：{}", e))?;
    }
    Ok(out)
}

fn clamp_fps(raw: Option<u32>) -> u32 {
    raw.unwrap_or(DEFAULT_FPS).clamp(MIN_FPS, MAX_FPS)
}

/// 从精灵图切帧生成 APNG 演示动图，写到 `.forge/game-asset-previews/<id>-demo.png`。
/// `source_png` 是相对项目根目录的路径（仅接受 `.forge/game-asset-previews/` 或资产登记 `file` 路径）。
pub fn build_animation_demo(
    project_dir: &Path,
    asset_id: &str,
    source_rel: &str,
    opts: &DemoOptions,
) -> Result<DemoResult, String> {
    let clean = source_rel.trim().trim_start_matches("./").replace('\\', "/");
    if clean.is_empty() || clean.contains("..") || clean.starts_with('/') || clean.len() >= 2 && clean.as_bytes()[1] == b':' {
        return Err(format!("精灵图路径不合法：{}", source_rel));
    }
    let src = project_dir.join(&clean);
    if !src.is_file() {
        return Err(format!(
            "精灵图文件不存在：{}；请先生成 / 登记该资产的可切帧图片（PNG），再生成演示动图。",
            clean
        ));
    }
    let mut img = decode_any(&src)?;
    let bg = border_bg(&img);
    // 已经透明抠图的素材：水印已在抠图时去掉，不能再次抹右下角（否则会裁掉右下格的脚 / 姿态）
    let total_px = (img.w as usize * img.h as usize).max(1);
    let alpha_px = img.px.chunks_exact(4).filter(|p| p[3] < 250).count();
    if alpha_px * 100 <= total_px {
        erase_watermark(&mut img, bg);
    }

    let mut crops: Vec<FrameCrop> = Vec::new();
    let mut rows_used = 0u32;
    let mut cols_used = 0u32;

    let want_rows = opts.rows.map(|r| r.clamp(1, MAX_ROWS));
    let want_cols = opts.cols.map(|c| c.clamp(1, MAX_COLS));

    if want_rows.is_some() && want_cols.is_some() {
        // 手动网格：整张图按 rows × cols 等分
        let rows = want_rows.unwrap();
        let cols = want_cols.unwrap();
        for r in 0..rows {
            let y0 = ((img.h as f64) * (r as f64) / (rows as f64)).round() as u32;
            let y1 = ((img.h as f64) * ((r + 1) as f64) / (rows as f64)).round() as u32;
            for c in 0..cols {
                let x0 = ((img.w as f64) * (c as f64) / (cols as f64)).round() as u32;
                let x1 = ((img.w as f64) * ((c + 1) as f64) / (cols as f64)).round() as u32;
                crops.push(FrameCrop { x0, y0, x1, y1 });
            }
        }
        rows_used = rows;
        cols_used = cols;
    } else {
        let bands = detect_row_bands(&img, bg);
        let bands = if bands.is_empty() {
            vec![(0, img.h - 1)]
        } else {
            bands
        };
        let bands = if let Some(r) = want_rows {
            // 只取前 r 个行带，或把整图按 r 等分
            if bands.len() == r as usize {
                bands
            } else {
                (0..r)
                    .map(|i| {
                        (
                            ((img.h as f64) * (i as f64) / (r as f64)).round() as u32,
                            (((img.h as f64) * ((i + 1) as f64) / (r as f64)).round() as u32)
                                .saturating_sub(1),
                        )
                    })
                    .collect()
            }
        } else {
            bands
        };
        rows_used = bands.len() as u32;
        let mut cols_all: Vec<u32> = Vec::new();
        for (y0, y1) in &bands {
            let splits = if let Some(c) = want_cols {
                (0..=c)
                    .map(|i| ((img.w as f64) * (i as f64) / (c as f64)).round() as u32)
                    .collect::<Vec<u32>>()
            } else {
                detect_col_splits(&img, bg, *y0, *y1)
            };
            let c = (splits.len() as u32).saturating_sub(1);
            if c == 0 {
                continue;
            }
            cols_all.push(c);
            for i in 0..c as usize {
                crops.push(FrameCrop {
                    x0: splits[i],
                    y0: *y0,
                    x1: splits[i + 1],
                    y1: y1 + 1,
                });
            }
        }
        cols_used = cols_all.iter().copied().max().unwrap_or(0);
    }

    if crops.is_empty() {
        return Err("网格识别结果没有可用帧：请手动填写行数 × 列数后重试".to_string());
    }
    if crops.len() > MAX_FRAMES {
        crops.truncate(MAX_FRAMES);
    }
    let frames: Vec<(u32, u32, Vec<u8>)> = crops
        .iter()
        .map(|c| crop_frame(&img, bg, c))
        .collect();
    let (out_w, out_h, out_frames) = normalize_frames(frames)?;
    let fps = clamp_fps(opts.fps);
    let bytes = encode_apng(out_w, out_h, &out_frames, fps)?;
    let dir = project_dir.join(crate::game_asset_library::ASSET_PREVIEW_DIR_REL);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建资产预览目录失败：{}；请检查项目目录权限后重试。", e))?;
    let safe_id: String = asset_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let name = format!("{}-demo.png", safe_id.trim_matches('-'));
    let dest = dir.join(&name);
    fs::write(&dest, &bytes).map_err(|e| format!("写入演示动图失败：{}；请检查项目目录权限。", e))?;
    Ok(DemoResult {
        rel_path: format!("{}/{}", crate::game_asset_library::ASSET_PREVIEW_DIR_REL, name),
        frames: out_frames.len(),
        fps,
        rows: rows_used,
        cols: cols_used,
        width: out_w,
        height: out_h,
    })
}

/// 读取演示动图的基本信息（帧数 / 循环 / 尺寸），用于校验与展示。
pub fn apng_info(path: &Path) -> Option<(u32, u32, usize)> {
    let data = fs::read(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let w = reader.info().width;
    let h = reader.info().height;
    let frames = reader
        .info()
        .animation_control
        .map(|a| a.num_frames as usize)
        .unwrap_or(1);
    let _ = reader.next_frame(&mut vec![0u8; reader.output_buffer_size().unwrap_or(0)]);
    Some((w, h, frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_grid_png(path: &Path, rows: u32, cols: u32, cell: u32) {
        // 背景深色 + 每格一个亮块（位置随帧移动）
        let w = cols * cell;
        let h = rows * cell;
        let mut px = vec![40u8; (w * h * 4) as usize];
        for i in (0..px.len()).step_by(4) {
            px[i] = 24;
            px[i + 1] = 24;
            px[i + 2] = 24;
            px[i + 3] = 255;
        }
        let mut idx = 0;
        for r in 0..rows {
            for c in 0..cols {
                let cx = c * cell + cell / 2 + (idx as u32 % 3) * 4 - 4;
                let cy = r * cell + cell / 2;
                for y in cy.saturating_sub(cell / 4)..(cy + cell / 4).min(h) {
                    for x in cx.saturating_sub(cell / 5)..(cx + cell / 5).min(w) {
                        let p = ((y * w + x) * 4) as usize;
                        px[p] = 120 + (idx as u8 % 5) * 20;
                        px[p + 1] = 200;
                        px[p + 2] = 255;
                        px[p + 3] = 255;
                    }
                }
                idx += 1;
            }
        }
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&px).unwrap();
        }
        fs::write(path, out).unwrap();
    }

    fn tmp_project(name: &str, engine: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-demo-{}-{}",
            name,
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(dir.join(".forge/game-asset-previews")).unwrap();
        let meta = serde_json::json!({
            "name": name,
            "kind": "minigame",
            "frontend": engine,
            "orientation": "landscape",
            "description": "演示动图测试",
        });
        fs::write(dir.join(".forge/project.json"), meta.to_string()).unwrap();
        dir
    }

    #[test]
    fn builds_apng_from_grid_sheet_and_manual_override() {
        let dir = tmp_project("demo-game", "phaser");
        let sheet = dir.join(".forge/game-asset-previews/gen-action-hero-attack.png");
        make_grid_png(&sheet, 2, 3, 128);
        // 自动识别：2 行 × 3 列
        let res = build_animation_demo(
            &dir,
            "gen-action-hero-attack",
            ".forge/game-asset-previews/gen-action-hero-attack.png",
            &DemoOptions::default(),
        )
        .unwrap();
        assert_eq!(res.rel_path, ".forge/game-asset-previews/gen-action-hero-attack-demo.png");
        assert_eq!(res.frames, 6, "{:?}", res);
        assert_eq!(res.rows, 2);
        assert_eq!(res.cols, 3);
        assert_eq!(res.fps, DEFAULT_FPS);
        let out = dir.join(&res.rel_path);
        assert!(out.is_file());
        let (w, h, frames) = apng_info(&out).expect("应输出可读 APNG");
        assert_eq!(frames, 6);
        assert!(w > 0 && h > 0);
        assert!(w <= MAX_EDGE && h <= MAX_EDGE);

        // 手动覆盖网格与 fps
        let res2 = build_animation_demo(
            &dir,
            "gen-action-skill",
            ".forge/game-asset-previews/gen-action-hero-attack.png",
            &DemoOptions { rows: Some(1), cols: Some(2), fps: Some(14) },
        )
        .unwrap();
        assert_eq!(res2.frames, 2);
        assert_eq!(res2.rows, 1);
        assert_eq!(res2.cols, 2);
        assert_eq!(res2.fps, 14);
        let (_, _, f2) = apng_info(&dir.join(&res2.rel_path)).unwrap();
        assert_eq!(f2, 2);

        // 错误：路径越界 / 不存在 / 空图
        assert!(build_animation_demo(
            &dir,
            "x",
            "../evil.png",
            &DemoOptions::default()
        )
        .unwrap_err()
        .contains("不合法"));
        assert!(build_animation_demo(
            &dir,
            "x",
            ".forge/game-asset-previews/none.png",
            &DemoOptions::default()
        )
        .unwrap_err()
        .contains("不存在"));

        // 源图不被修改 / 删除
        assert!(sheet.is_file());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn apng_is_animated_with_loop() {
        // 2 帧小图：检查 APNG acTL 帧数与循环次数
        let dir = tmp_project("apng-loop", "canvas");
        let sheet = dir.join(".forge/game-asset-previews/sheet.png");
        make_grid_png(&sheet, 1, 2, 64);
        let res = build_animation_demo(
            &dir,
            "sheet",
            ".forge/game-asset-previews/sheet.png",
            &DemoOptions { fps: Some(12), ..Default::default() },
        )
        .unwrap();
        let data = fs::read(dir.join(&res.rel_path)).unwrap();
        let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
        let reader = decoder.read_info().unwrap();
        let actl = reader.info().animation_control.expect("应带 acTL 动画控制块");
        assert_eq!(actl.num_frames, 2);
        assert_eq!(actl.num_plays, 0, "应无限循环");
        let _ = fs::remove_dir_all(dir);
    }
}

