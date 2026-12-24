//! 小游戏画面清晰度与角色立体感（去贴纸感）规范 + 自动核对。
//!
//! 来源：2026-12-24 录屏复盘（`测试/炫酷打斗`）——
//! - 2D 立绘 / 精灵图被当成 3D 素材喂给 AAA 管线（HDRI / PBR / ACESFilmic / Bloom），边缘泛光发糊；
//! - 1024 原图先缩进 256px canvas 再放大到 180~460 CSS px（2× 屏再翻倍），必然发虚；
//! - 角色立绘带黑底 + 径向遮罩 + screen / additive 叠加 → 像贴纸；普通怪只剩血条没有立绘；
//! - 精灵图网格无约定，代码硬猜 5×5 → 错格 / 空帧；
//! - 方形场景图拉成宽幅平面、柱体把背景切成重复面板；HUD 头像从整身立绘挤 44px 圆。
//!
//! 这里把「清晰度 / 去贴纸感 / 网格对齐」做成三件事：
//! 1. 提示词（注入资产、UI、设计卡、对话与代码）；
//! 2. 生成后自动图像质检（分辨率 / 清晰度 / 透明底 / 实测精灵图网格）；
//! 3. 代码落地静态核对（并入 `game_action_code_check`）。

use serde::{Deserialize, Serialize};
use std::path::Path;

/// 画面清晰度规范（资产 / UI / 代码共用）。
pub const VISUAL_CLARITY_PROMPT: &str = "\
【画面清晰度（硬性）】
1. 源图直接按原分辨率加载：1024×1024 立绘 / 精灵图在屏幕上的显示尺寸不超过源图的 60%（一般 180~420 CSS px），禁止先缩进 ≤256px 的离屏 canvas 再放大；Canvas / WebGL 渲染按 devicePixelRatio 建画布（封顶 2），drawImage 用原图并设 imageSmoothingQuality='high'，WebGL 贴图开 mipmap（minFilter=LinearMipmapLinearFilter）与 anisotropy 4~8；CSS 不要用 transform: scale() 放大位图。
2. 2D / 2.5D 画面禁止套 3D 电影后处理：不要 HDRI / PBR 法线材质 / ACESFilmic 色调映射 / 全屏 UnrealBloomPass / 景深 / 运动模糊——这些会把 2D 立绘和文字洗糊。用 Three.js 做 2D 横版时：正交相机 + Sprite / 平面 + MeshBasicMaterial 原色直出，renderer.toneMapping = NoToneMapping，不开 Bloom / composer；更推荐 Phaser / PixiJS / Canvas 2D 直接绘制。只有真正的 3D 模型游戏才走 PBR 管线，且 2D 贴图 / UI 不套 PBR。
3. 背景单张清晰、不变形不重复：1024 方形场景图按 16:9 横版构图生成（或等比 cover 裁切铺满战斗区），不得拉伸成宽幅平面（比例 > 2:1）、不得 background-repeat: repeat / repeat-x 平铺整张 AI 图、不得用柱体 / 分块把同一张图切成重复面板；远景视差最多 1~2 层，背景适度压暗、降饱和，保证角色和特效对比清楚。
4. 光效克制：刀光 / 命中特效只做短时（80~250ms）、小范围、锐利的形状 + 少量粒子；不要大面积 radial-gradient + blur + screen 常驻发光球，不要给角色整圈加 blur / drop-shadow 发光（边缘一糊就成贴纸）。
5. HUD 清晰：头像用头肩特写裁切（object-position 对准脸，或单独生成头像图标），不要把整身立绘塞进 40px 小圆；HUD 图标优先用内联 SVG / 字体图标，从拼图资产裁部件时确认单格 ≥ 128px；HUD 小元素上不叠 blur / 大发光，文字与底板保持足够对比度，不遮挡战斗区。";

/// 角色 / 怪物立体感（去贴纸感）规范。
pub const CHARACTER_DEPTH_PROMPT: &str = "\
【角色与怪物立体感（去贴纸感，硬性）】
1. 角色素材必须透明底：立绘 / 动作精灵图 / 怪物 / 道具 / 特效统一使用**透明背景 PNG**（Forge 生成后会自动抠图；纯白或单一纯色干净背景，无渐变、无烟雾、无暗角、无光晕外溢），直接按正常 alpha 叠到场景上。禁止把带白 / 灰 / 黑底的整张图贴进界面或代码（会露出矩形贴图块）：不要用 radial-gradient 遮罩 + AdditiveBlending / mix-blend-mode: screen / multiply 去硬盖不透明底；手动素材也要先抠图再用 `cutout` 透明版本。
2. 同一角色一套素材：主角立绘、劈砍 / 攻击精灵图、技能精灵图必须是同一个角色（同发型、同配色、同盔甲 / 服装、同比例），不能立绘是蓝甲剑士、动作帧换成另一个重甲骑士；每个敌人的攻击 / 受击精灵图也必须是该敌人的形象。
3. 普通怪与精英怪都要有可见立绘：每个刷出的敌人必须真实绘制立绘（普通怪用敌人立绘，精英怪可用同立绘放大 + 色调 / 光环区分）；不允许普通怪只剩名字和血条，也不允许把 Boss 图缩小冒充普通怪。
4. 接触阴影、投影与环境融合：角色 / 怪物脚底必须有半透明椭圆接触阴影（radial-gradient ellipse，紧贴脚底、z-index 在角色下方、落在同一地面线 / 地板高度），并可叠加柔和投影（如 `filter: drop-shadow(0 8px 14px rgba(0,0,0,.35))` 或 Godot CanvasItem shader / Sprite2D 下方影子节点）；角色受光方向、色温与场景一致，必要时叠 5~12% 环境色统一；阴影不能被不透明贴图块挡住；受击闪白、击退、粒子都围绕角色本体，不要漂浮。
5. 有状态动画：待机有轻微呼吸 / 浮动（2~4 帧或正弦摆动），移动 / 攻击 / 技能 / 受击都要切帧或骨骼 clip 播放；不允许只有一张静态站姿图充当全部动作。命中帧同时触发闪白、受击帧、独立锐利特效与飘字。
6. 网格按资产库实测值：精灵图按固定网格排帧（约定 4 列 × 2 行 = 8 帧、每格等大、单格一个完整动作帧、不跨格不空帧）；代码切帧必须读资产库记录的实测网格（demoRows × demoCols）或使用 frameWidth / frameHeight，禁止所有动作硬编码 5×5 猜测。";

/// 画面形态：2d（含 2.5D 精灵 / 立绘画面）或 3d（真 3D 模型游戏）。
pub fn visual_mode(project_dir: &Path) -> &'static str {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    if engine != "three" {
        return "2d";
    }
    // Three.js 只有登记了 3D 模型（.glb / .gltf / kind=model）才按 3D 处理；
    // 用 Three.js 画 2D 横版立绘 / 精灵图的项目一律按 2D 清晰度规范，避免被 AAA 3D 管线洗糊。
    let manifest = project_dir.join(crate::game_assets::GAME_ASSETS_MANIFEST_REL);
    if let Ok(raw) = std::fs::read_to_string(&manifest) {
        let lower = raw.to_lowercase();
        if lower.contains(".glb") || lower.contains(".gltf") || lower.contains("\"model\"") {
            return "3d";
        }
    }
    let lib = project_dir.join(crate::game_asset_library::GAME_ASSET_LIBRARY_REL);
    if let Ok(raw) = std::fs::read_to_string(&lib) {
        let lower = raw.to_lowercase();
        if lower.contains(".glb") || lower.contains(".gltf") {
            return "3d";
        }
    }
    "2d"
}

pub fn visual_mode_label(mode: &str) -> &'static str {
    if mode == "3d" {
        "3D 模型画面"
    } else {
        "2D / 2.5D 立绘与精灵画面"
    }
}

/// 按画面形态 + 引擎给出可执行落地要点。
pub fn engine_visual_notes(mode: &str, engine: &str) -> &'static str {
    if mode == "3d" {
        return "3D 画面落地要点：只有 3D 模型使用 PBR 材质 / 环境光照 / 阴影与克制后处理；2D 立绘、精灵图、HUD 贴图仍按原色直出（MeshBasicMaterial / Sprite / DOM），不进泛光与色调映射管线；贴图按原分辨率加载，蓝本地面 / 墙体用几何体与程序材质，不要把 AI 场景图拉成 3D 背景板。";
    }
    match engine.trim() {
        "three" => "Three.js 做 2D / 2.5D 画面落地要点：\n- 正交相机（OrthographicCamera）直接用屏幕坐标；角色 / 敌人 / 场景都用 Sprite 或 Plane + MeshBasicMaterial（map 为原图，color 0xffffff），renderer.toneMapping = THREE.NoToneMapping，不开 EffectComposer / UnrealBloomPass / 雾；\n- 去掉 MeshStandardMaterial / normalMap / roughnessMap / PMREMGenerator / RoomEnvironment 用在 2D 素材上；需要质感用代码绘制多层（远景压暗 + 中景 + 地面 + 前景）；\n- 贴图直接用原图 Texture（1024 → 显示 ≤ 420 CSS px），不要 frameFromImage 缩到 256px canvas；CanvasTexture 先按 DPR 2× 画好，tex.minFilter = LinearMipmapLinearFilter、tex.anisotropy = 8；\n- 精灵图切帧按资产库实测网格（demoRows × demoCols）建立帧矩形，每动作独立帧表；\n- 角色材质透明底（alphaTest 0.05~0.15 或透明混合），不要 AdditiveBlending / emissive / bloom 把整张带底立绘叠亮；脚底画椭圆接触阴影（MeshBasicMaterial 径向渐变或代码 Canvas），阴影与角色同一地面 y；\n- 背景单张 cover：把 16:9 场景图按视口等比铺满（等比放大裁切），不要 PlaneGeometry 宽高比 > 2 拉伸方形图，也不要 repeat / 柱体切分。",
        "pixi" => "PixiJS（2D）落地要点：\n- Sprite.from(原图) 直接按原分辨率缩放（≤ 源图 60%），hints / resolution = devicePixelRatio（≤2）；\n- 不用 blur / ColorMatrix / Bloom 滤镜叠角色；角色透明底 + 脚底椭圆接触阴影（Graphics）；\n- 精灵图用 Texture 帧矩形按资产库实测网格切帧，每个动作一张帧表；\n- 场景图单张 cover 等比铺满，不 repeat、不非等比缩放；HUD 用独立 SVG 图标与头肩裁切头像。",
        "godot" => "Godot（2D）落地要点：\n- 用 Sprite2D + AnimatedSprite2D / AnimationPlayer，纹理过滤保持线性 + mipmap，缩放不超过源图 60%；\n- 2D 不要挂 WorldEnvironment / 3D 后处理；角色透明底 + 脚底阴影（Sprite2D 椭圆或 Polygon2D）；\n- 精灵图按资产库实测网格配置 hframes / vframes；背景单张等比 cover（TextureRect expand mode + keep aspect covered），不要平铺重复。",
        "laya" => "LayaAir（2D）落地要点：\n- 用 Sprite + Animation / Graphics 原分辨率加载，scale 不超过源图 60%；\n- 角色透明底 + 脚底椭圆阴影；精灵图按实测网格切帧；背景单张等比铺满不重复；HUD 用独立图标资源。",
        _ => "2D 引擎（Phaser / Canvas 2D）落地要点：\n- Canvas 按 devicePixelRatio（封顶 2）设置 backing 尺寸，ctx.imageSmoothingQuality = 'high'，drawImage 用原图原分辨率（≤ 源图 60% 缩放）；\n- 角色透明底裁切（透明 PNG 或运行时按纯色背景 key 抠图），脚底椭圆接触阴影，站在同一地面基线；\n- 精灵图按资产库实测网格切帧（Grid / frame 配置），每动作独立帧表，不硬猜 5×5；\n- 背景用单张 cover 等比铺满，不 stretch、不 repeat-x；特效短时小范围、锐利；HUD 图标用内联 SVG / 头肩头像。",
    }
}

/// 给对话 / 原型 / 代码提示词注入画面清晰度与角色立体感规范（仅小游戏；非小游戏返回空串）。
pub fn visual_quality_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let mode = visual_mode(project_dir);
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    format!(
        "\n\n---\n【小游戏画面清晰度与角色立体感（专项检查「渲染与画质」，仅本机；当前画面形态：{}）】\n{}\n{}\n{}\n",
        visual_mode_label(mode),
        VISUAL_CLARITY_PROMPT,
        CHARACTER_DEPTH_PROMPT,
        engine_visual_notes(mode, engine),
    )
}

/* ------------------------------------------------------------------ */
/* 资产图片自动质检                                                     */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VisualInspection {
    pub width: u32,
    pub height: u32,
    /// 拉普拉斯方差清晰度评分（512 采样，越大越锐利）。
    pub sharpness: u32,
    pub opaque: bool,
    pub grid_rows: u32,
    pub grid_cols: u32,
    pub grid_frames: u32,
    /// 提醒（不必阻断确认）。
    pub issues: Vec<String>,
    /// 阻断项（分辨率过低 / 过糊 / 没有可用帧），自动确认时会跳过。
    pub blocking: bool,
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

fn sharpness_score(img: &crate::game_anim_demo::ImageRgba) -> u32 {
    let w = img.w as usize;
    let h = img.h as usize;
    if w < 8 || h < 8 {
        return 0;
    }
    let step = ((w.max(h) / 512).max(1)) as usize;
    let gw = w / step;
    let gh = h / step;
    if gw < 4 || gh < 4 {
        return 0;
    }
    let mut gray = vec![0f64; gw * gh];
    for y in 0..gh {
        for x in 0..gw {
            let i = ((y * step * w + x * step) * 4) as usize;
            let r = img.px[i] as f64;
            let g = img.px[i + 1] as f64;
            let b = img.px[i + 2] as f64;
            gray[y * gw + x] = 0.299 * r + 0.587 * g + 0.114 * b;
        }
    }
    let mut sum = 0f64;
    let mut sum_sq = 0f64;
    let mut n = 0usize;
    for y in 1..gh - 1 {
        for x in 1..gw - 1 {
            let i = y * gw + x;
            let l = 4.0 * gray[i] - gray[i - 1] - gray[i + 1] - gray[i - gw] - gray[i + gw];
            sum += l;
            sum_sq += l * l;
            n += 1;
        }
    }
    if n == 0 {
        return 0;
    }
    let mean = sum / n as f64;
    let var = sum_sq / n as f64 - mean * mean;
    var.max(0.0).round() as u32
}

/// 自动识别精灵图网格（行 × 列 = 帧数），只读原图、不改文件。
pub fn detect_sprite_grid(img: &crate::game_anim_demo::ImageRgba) -> (u32, u32, u32) {
    let bg = crate::game_anim_demo::border_bg(img);
    let mut copy = crate::game_anim_demo::ImageRgba {
        w: img.w,
        h: img.h,
        px: img.px.clone(),
    };
    crate::game_anim_demo::erase_watermark(&mut copy, bg);
    let bands = crate::game_anim_demo::detect_row_bands(&copy, bg);
    if bands.is_empty() {
        return (1, 1, 1);
    }
    let rows = bands.len() as u32;
    let mut cols_max = 1u32;
    let mut frames = 0u32;
    for (y0, y1) in &bands {
        let splits = crate::game_anim_demo::detect_col_splits(&copy, bg, *y0, *y1);
        let cols = (splits.len() as u32).saturating_sub(1).max(1);
        cols_max = cols_max.max(cols);
        frames += cols;
    }
    (rows, cols_max, frames.max(1))
}

/// 位图是否完全不透明（没有可用 alpha 通道 / 透明像素不到 1%）。
pub fn image_is_opaque(project_dir: &Path, rel: &str) -> Option<bool> {
    if !is_bitmap(rel) {
        return None;
    }
    let path = project_dir.join(rel);
    if !path.is_file() {
        return None;
    }
    let img = crate::game_anim_demo::decode_any(&path).ok()?;
    let total = (img.w as usize * img.h as usize).max(1);
    let transparent = img.px.chunks_exact(4).filter(|p| p[3] < 24).count();
    Some(transparent * 100 < total)
}

/// 角色一致性（动作素材 vs 身份参考立绘）配色余弦相似度下限。
/// 实测：同一角色不同动作素材约 0.7~0.9；被重新设计成另一角色（主角蓝披风 vs 暗色剑士、
/// 机器人 vs 人类）约 0.2~0.5 → 0.52 可拦住「不是同一个人」。
pub const IDENTITY_MIN_SIMILARITY: f32 = 0.52;

fn rgb_to_hsv_bin(r: u8, g: u8, b: u8) -> Option<(usize, usize, usize)> {
    let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let v = max;
    let s = if max <= 0.0 { 0.0 } else { (max - min) / max };
    // 跳过白 / 浅灰背景与纯黑描边，只看角色本体配色
    if v > 0.94 && s < 0.06 {
        return None;
    }
    if v < 0.06 && s < 0.05 {
        return None;
    }
    let d = max - min;
    let h = if d <= 0.00001 {
        0.0
    } else if (max - rf).abs() < 1e-6 {
        ((gf - bf) / d).rem_euclid(6.0)
    } else if (max - gf).abs() < 1e-6 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    } / 6.0;
    let hb = ((h.rem_euclid(1.0)) * 12.0).floor() as usize % 12;
    let vb = ((v * 3.0).floor() as usize).min(2);
    let sb = if s < 0.25 { 0 } else { 1 };
    Some((hb, vb, sb))
}

/// 计算角色本体配色直方图签名（12 色相 × 3 明度 × 2 饱和度 = 72 维，L2 归一化）。
pub fn palette_signature(project_dir: &Path, rel: &str) -> Option<Vec<f32>> {
    if !is_bitmap(rel) {
        return None;
    }
    let path = project_dir.join(rel);
    if !path.is_file() {
        return None;
    }
    let img = crate::game_anim_demo::decode_any(&path).ok()?;
    let w = img.w as usize;
    let h = img.h as usize;
    if w < 8 || h < 8 {
        return None;
    }
    let step = (w.max(h) / 128).max(1);
    let mut hist = vec![0f32; 12 * 3 * 2];
    let mut kept = 0usize;
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = (y * w + x) * 4;
            if img.px[i + 3] < 24 {
                continue;
            }
            if let Some((hb, vb, sb)) = rgb_to_hsv_bin(img.px[i], img.px[i + 1], img.px[i + 2]) {
                hist[(hb * 3 + vb) * 2 + sb] += 1.0;
                kept += 1;
            }
        }
    }
    if kept < 30 {
        return None;
    }
    let norm = hist.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm <= 0.0 {
        return None;
    }
    for v in hist.iter_mut() {
        *v /= norm;
    }
    Some(hist)
}

/// 两张素材的角色配色余弦相似度（0~1；加载失败返回 None）。
pub fn palette_similarity(project_dir: &Path, rel_a: &str, rel_b: &str) -> Option<f32> {
    let a = palette_signature(project_dir, rel_a)?;
    let b = palette_signature(project_dir, rel_b)?;
    Some(a.iter().zip(b.iter()).map(|(x, y)| x * y).sum::<f32>().clamp(0.0, 1.0))
}

/// 角色一致性（动作素材 vs 身份参考立绘）头部 / 发型 / 头盔区域配色余弦相似度下限。
/// 整身配色会被「同色系不同角色」骗过（蓝甲金发骑士 vs 蓝甲黑发骑士整身配色 ≈ 0.7~0.8），
/// 头部区域（发色 / 头饰 / 头盔 / 脸）才有区分力：同角色实测 0.8~0.95，异角色 0.15~0.66。
pub const IDENTITY_HEAD_MIN_SIMILARITY: f32 = 0.70;
/// 头部区域取角色包围盒顶部多少比例（头顶到脸部 / 肩部上沿）。
const HEAD_BAND_FRAC: f32 = 0.28;

fn img_pixel(img: &crate::game_anim_demo::ImageRgba, x: usize, y: usize) -> [u8; 4] {
    let i = (y * img.w as usize + x) * 4;
    [img.px[i], img.px[i + 1], img.px[i + 2], img.px[i + 3]]
}

/// 四边 / 四角是否基本透明（抠图后的透明 PNG 用 alpha 判背景，白底原图用边框色判背景）。
fn image_has_transparent_bg(img: &crate::game_anim_demo::ImageRgba) -> bool {
    let w = img.w as usize;
    let h = img.h as usize;
    if w == 0 || h == 0 {
        return false;
    }
    let pts = [
        (0, 0),
        (w - 1, 0),
        (0, h - 1),
        (w - 1, h - 1),
        (w / 2, 0),
        (w / 2, h - 1),
        (0, h / 2),
        (w - 1, h / 2),
    ];
    let clear = pts.iter().filter(|(x, y)| img_pixel(img, *x, *y)[3] < 24).count();
    clear >= pts.len() - 2
}

fn is_bg_px(p: [u8; 4], transparent_bg: bool, bg: [u8; 4]) -> bool {
    if p[3] < 24 {
        return true;
    }
    if transparent_bg {
        return false;
    }
    let d = (p[0] as i32 - bg[0] as i32).abs()
        + (p[1] as i32 - bg[1] as i32).abs()
        + (p[2] as i32 - bg[2] as i32).abs();
    d <= 40
}

/// 区域内非背景像素的包围盒（x0, y0, x1, y1，右 / 下开区间）。
fn content_bbox(
    img: &crate::game_anim_demo::ImageRgba,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    transparent_bg: bool,
    bg: [u8; 4],
) -> Option<(usize, usize, usize, usize)> {
    let (mut minx, mut miny, mut maxx, mut maxy) = (usize::MAX, usize::MAX, 0usize, 0usize);
    let mut found = false;
    let step = 2usize;
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            if !is_bg_px(img_pixel(img, x, y), transparent_bg, bg) {
                found = true;
                if x < minx {
                    minx = x;
                }
                if x + 1 > maxx {
                    maxx = x + 1;
                }
                if y < miny {
                    miny = y;
                }
                if y + 1 > maxy {
                    maxy = y + 1;
                }
            }
            x += step;
        }
        y += step;
    }
    if !found {
        None
    } else {
        Some((minx, miny, maxx.min(x1), maxy.min(y1)))
    }
}

/// 矩形区域内非背景像素的配色直方图（与 palette_signature 同一 72 维分箱与归一化）。
fn rect_palette_signature(
    img: &crate::game_anim_demo::ImageRgba,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    transparent_bg: bool,
    bg: [u8; 4],
) -> Option<Vec<f32>> {
    let rw = x1.saturating_sub(x0);
    let rh = y1.saturating_sub(y0);
    if rw < 4 || rh < 2 {
        return None;
    }
    let step = (rw.max(rh) / 128).max(1);
    let mut hist = vec![0f32; 12 * 3 * 2];
    let mut kept = 0usize;
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let p = img_pixel(img, x, y);
            if !is_bg_px(p, transparent_bg, bg) {
                if let Some((hb, vb, sb)) = rgb_to_hsv_bin(p[0], p[1], p[2]) {
                    hist[(hb * 3 + vb) * 2 + sb] += 1.0;
                    kept += 1;
                }
            }
            x += step;
        }
        y += step;
    }
    if kept < 16 {
        return None;
    }
    let norm = hist.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm <= 0.0 {
        return None;
    }
    for v in hist.iter_mut() {
        *v /= norm;
    }
    Some(hist)
}

/// 区域内角色「头部带」（非背景包围盒顶部 28%：头发 / 头饰 / 头盔 / 脸）的配色签名。
fn head_band_signature(
    img: &crate::game_anim_demo::ImageRgba,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    transparent_bg: bool,
    bg: [u8; 4],
) -> Option<Vec<f32>> {
    let (bx0, by0, bx1, by1) = content_bbox(img, x0, y0, x1, y1, transparent_bg, bg)?;
    let bh = by1.saturating_sub(by0);
    if bh < 4 || bx1.saturating_sub(bx0) < 4 {
        return None;
    }
    let head_h = (((bh as f32) * HEAD_BAND_FRAC).ceil() as usize).max(1);
    let hy1 = (by0 + head_h).min(by1);
    rect_palette_signature(img, bx0, by0, bx1, hy1, transparent_bg, bg)
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum::<f32>().clamp(0.0, 1.0)
}

/// 动作精灵图每一格与身份参考立绘的「头部 / 发型 / 头盔」区域相似度中位数（0~1）。
/// 取逐格中位数，避免个别被刀光 / 特效盖住的格子拉低整体判断；不适用返回 None。
pub fn head_similarity(project_dir: &Path, ref_rel: &str, action_rel: &str, rows: u32, cols: u32) -> Option<f32> {
    if !is_bitmap(ref_rel) || !is_bitmap(action_rel) {
        return None;
    }
    let ref_path = project_dir.join(ref_rel);
    let act_path = project_dir.join(action_rel);
    if !ref_path.is_file() || !act_path.is_file() {
        return None;
    }
    let ref_img = crate::game_anim_demo::decode_any(&ref_path).ok()?;
    let act_img = crate::game_anim_demo::decode_any(&act_path).ok()?;
    if ref_img.w < 8 || ref_img.h < 8 || act_img.w < 8 || act_img.h < 8 {
        return None;
    }
    let ref_tbg = image_has_transparent_bg(&ref_img);
    let ref_bg = crate::game_anim_demo::border_bg(&ref_img);
    let ref_sig = head_band_signature(
        &ref_img,
        0,
        0,
        ref_img.w as usize,
        ref_img.h as usize,
        ref_tbg,
        ref_bg,
    )?;
    let act_tbg = image_has_transparent_bg(&act_img);
    let act_bg = crate::game_anim_demo::border_bg(&act_img);
    let rows = rows.max(1) as usize;
    let cols = cols.max(1) as usize;
    let w = act_img.w as usize;
    let h = act_img.h as usize;
    let mut scores: Vec<f32> = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let x0 = w * c / cols;
            let x1 = w * (c + 1) / cols;
            let y0 = h * r / rows;
            let y1 = h * (r + 1) / rows;
            if let Some(sig) = head_band_signature(&act_img, x0, y0, x1, y1, act_tbg, act_bg) {
                scores.push(cosine(&ref_sig, &sig));
            }
        }
    }
    if scores.is_empty() {
        return None;
    }
    scores.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = scores.len();
    let median = if n % 2 == 1 {
        scores[n / 2]
    } else {
        (scores[n / 2 - 1] + scores[n / 2]) / 2.0
    };
    Some(median.clamp(0.0, 1.0))
}

/// 逐格检查精灵图（按帧计划网格 rows × cols）：
/// - 空格：某一格几乎没有内容（说明没按计划画满 / 只画了部分帧 / 被标题或空白占位）；
/// - 重复：整张图明显不同的姿态太少（没有体现待机呼吸 / 走路换脚 / 前摇 → 命中 → 收招）。
pub fn sprite_sheet_cell_issues(project_dir: &Path, rel: &str, rows: u32, cols: u32) -> Vec<String> {
    sprite_sheet_cell_issues_opt(project_dir, rel, rows, cols, false)
}

/// 同 `sprite_sheet_cell_issues`；`allow_static = true`（待机 idle）时允许各格姿态接近静止，只查空格。
pub fn sprite_sheet_cell_issues_opt(
    project_dir: &Path,
    rel: &str,
    rows: u32,
    cols: u32,
    allow_static: bool,
) -> Vec<String> {
    let mut issues = Vec::new();
    if !is_bitmap(rel) {
        return issues;
    }
    let path = project_dir.join(rel);
    if !path.is_file() {
        return issues;
    }
    let Ok(img) = crate::game_anim_demo::decode_any(&path) else {
        return issues;
    };
    let rows = rows.max(1);
    let cols = cols.max(1);
    let frames = rows * cols;
    if frames < 2 || img.w < cols * 8 || img.h < rows * 8 {
        return issues;
    }
    let w = img.w as usize;
    let h = img.h as usize;
    let total_px = (w * h).max(1);
    let alpha_px = img.px.chunks_exact(4).filter(|p| p[3] < 250).count();
    let transparent = alpha_px * 100 > total_px;
    let bg = crate::game_anim_demo::border_bg(&img);
    // 每个格子的 16×16 亮度 / 内容强度签名（既能看出有没有画，也能看出姿态是否真的不同）
    let mut masks: Vec<Vec<f32>> = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let x0 = (w * c as usize) / cols as usize;
            let x1 = (w * (c as usize + 1)) / cols as usize;
            let y0 = (h * r as usize) / rows as usize;
            let y1 = (h * (r as usize + 1)) / rows as usize;
            let cw = x1.saturating_sub(x0);
            let ch = y1.saturating_sub(y0);
            let idx = r * cols + c + 1;
            if cw < 4 || ch < 4 {
                issues.push(format!("第 {} 格尺寸过小：无法按 {} 列 × {} 行排帧", idx, cols, rows));
                continue;
            }
            let sx = (cw / 48).max(1);
            let sy = (ch / 48).max(1);
            let mut sig_sum = vec![0f32; 16 * 16];
            let mut sig_cnt = vec![0f32; 16 * 16];
            let mut occupied = 0usize;
            let mut samples = 0usize;
            for y in (y0..y1).step_by(sy) {
                for x in (x0..x1).step_by(sx) {
                    let i = (y * w + x) * 4;
                    let r_c = img.px[i] as f32;
                    let g_c = img.px[i + 1] as f32;
                    let b_c = img.px[i + 2] as f32;
                    let diff = (0..3)
                        .map(|k| (img.px[i + k] as i32 - bg[k] as i32).abs())
                        .max()
                        .unwrap_or(0);
                    let is_content = if transparent { img.px[i + 3] >= 24 } else { diff > 40 };
                    samples += 1;
                    let gx = (((x - x0) * 16) / cw).min(15);
                    let gy = (((y - y0) * 16) / ch).min(15);
                    let bin = gy * 16 + gx;
                    sig_cnt[bin] += 1.0;
                    if is_content {
                        occupied += 1;
                        // 透明图用 RGB 亮度；不透明图用与背景色差，都能反映姿态轮廓和内部色块变化
                        let value = if transparent {
                            0.299 * r_c + 0.587 * g_c + 0.114 * b_c
                        } else {
                            diff as f32
                        };
                        sig_sum[bin] += value;
                    }
                }
            }
            let occ = occupied as f64 / samples.max(1) as f64;
            let sig: Vec<f32> = (0..256)
                .map(|b| if sig_cnt[b] > 0.0 { sig_sum[b] / sig_cnt[b] } else { 0.0 })
                .collect();
            masks.push(sig);
            if occ < 0.01 {
                issues.push(format!(
                    "第 {} 行第 {} 列（第 {} 格）是空的：帧计划要求每格画一个完整姿态，不能留空 / 纯背景 / 被标题或设定板占位",
                    r + 1,
                    c + 1,
                    idx
                ));
            }
        }
    }
    if !allow_static && masks.len() == frames as usize {
        let mut reps: Vec<&Vec<f32>> = Vec::new();
        let mut dup_count = 0usize;
        for m in &masks {
            let is_dup = reps.iter().any(|r| {
                let sum: f32 = r.iter().zip(m.iter()).map(|(a, b)| (a - b).abs()).sum();
                (sum / 256.0) < 6.0
            });
            if is_dup {
                dup_count += 1;
            } else {
                reps.push(m);
            }
        }
        let min_distinct = (frames / 3).max(2) as usize;
        if reps.len() < min_distinct {
            issues.push(format!(
                "整张图只有 {} 种不同姿态（共 {} 格，其中 {} 格与前面几乎相同）：看不出动作节拍变化（待机呼吸 / 走路换脚 / 奔跑腾空 / 前摇 → 命中 → 收招）；请按帧计划逐格画不同姿态（静止保持格除外），不要重复同一姿势",
                reps.len(),
                frames,
                dup_count
            ));
        }
    }
    issues
}

/// 对生成的位图做一次只读自动质检（分辨率 / 清晰度 / 透明底 / 精灵图网格）。
/// 通用检查（不知道计划网格）：精灵图网格默认按 4 列 × 2 行提示，仅作参考提醒。
pub fn inspect_asset_image(
    project_dir: &Path,
    rel: &str,
    category: &str,
    anim_type: &str,
) -> VisualInspection {
    inspect_asset_image_with_plan(project_dir, rel, category, anim_type, None)
}

/// 同 `inspect_asset_image`，但按 PosePlan 的计划网格校验精灵图排布
/// （`plan_grid = Some((rows, cols))`：实测网格与计划不符时给出明确问题）。
pub fn inspect_asset_image_with_plan(
    project_dir: &Path,
    rel: &str,
    category: &str,
    anim_type: &str,
    plan_grid: Option<(u32, u32)>,
) -> VisualInspection {
    let mut out = VisualInspection::default();
    if !is_bitmap(rel) {
        return out;
    }
    let path = project_dir.join(rel);
    if !path.is_file() {
        return out;
    }
    let img = match crate::game_anim_demo::decode_any(&path) {
        Ok(i) => i,
        Err(_) => return out,
    };
    out.width = img.w;
    out.height = img.h;
    out.sharpness = sharpness_score(&img);
    let total = (img.w as usize * img.h as usize).max(1);
    let mut transparent = 0usize;
    for px in img.px.chunks_exact(4) {
        if px[3] < 24 {
            transparent += 1;
        }
    }
    out.opaque = transparent * 100 < total;

    let cat = crate::game_asset_library::parse_category(category).unwrap_or("prop");
    let is_anim = cat == "animation";
    let is_sheet = is_anim && matches!(anim_type, "spritesheet" | "effect") && !rel.to_ascii_lowercase().ends_with("-demo.png");

    if out.width.min(out.height) < 768 {
        out.issues.push(format!(
            "分辨率偏低（{}×{}）：至少 1024×1024，放大到战斗画面会发虚，建议重生成",
            out.width, out.height
        ));
        out.blocking = true;
    }
    if out.sharpness < 120 {
        out.issues.push(format!(
            "画面整体偏糊（清晰度评分 {}，低于 120）：提示词避免景深 / 柔焦 / 强泛光，主体边缘要锐利；建议重生成",
            out.sharpness
        ));
        out.blocking = true;
    }
    if is_sheet {
        let (rows, cols, frames) = detect_sprite_grid(&img);
        out.grid_rows = rows;
        out.grid_cols = cols;
        out.grid_frames = frames;
        if frames <= 1 {
            out.issues.push(
                "没有识别出多个动作帧（实测 1×1）：精灵图必须按动作姿态计划的固定网格排帧（每格一个完整动作帧、背景统一纯色），请重生成或手动指定网格"
                    .to_string(),
            );
            out.blocking = true;
        } else if let Some((pr, pc)) = plan_grid {
            if (rows, cols) != (pr, pc) {
                out.issues.push(format!(
                    "精灵图实测网格为 {} 行 × {} 列（共 {} 帧），与动作姿态计划要求的 {} 行 × {} 列（共 {} 帧）不一致：必须严格按计划网格逐格画满（不能多画 / 少画 / 合并帧 / 并排两人）",
                    rows, cols, frames, pr, pc, pr * pc
                ));
            }
        } else if (rows, cols) != (2, 4) {
            out.issues.push(format!(
                "精灵图实测网格为 {} 行 × {} 列（共 {} 帧），与默认约定 4 列 × 2 行不一致：演示动图与代码切帧会按实测网格记录（{}×{}），如需标准网格请重生成；代码禁止再硬猜 5×5",
                rows, cols, frames, rows, cols
            ));
        }
    }
    if out.opaque && matches!(cat, "character" | "animation" | "prop") && anim_type != "video" {
        out.issues.push(
            "图片没有透明通道（整张不透明底）：直接用会像贴纸；提示词请要求透明底或纯色干净背景（无烟雾 / 无渐变），代码里先抠图再叠加，不要用径向遮罩 + screen 融边"
                .to_string(),
        );
    }
    out
}

/// 逐格检查精灵图内容是否贴到格子边缘（按网格切帧时会被裁掉：武器 / 披风 / 刀光 / 特效不完整）。
/// 返回问题文案（空 = 各格内容都在安全区内）。
pub fn sprite_sheet_edge_issues(project_dir: &Path, rel: &str, rows: u32, cols: u32) -> Vec<String> {
    if !is_bitmap(rel) {
        return Vec::new();
    }
    let path = project_dir.join(rel);
    if !path.is_file() {
        return Vec::new();
    }
    let Ok(img) = crate::game_anim_demo::decode_any(&path) else {
        return Vec::new();
    };
    let rows = rows.max(1) as usize;
    let cols = cols.max(1) as usize;
    let w = img.w as usize;
    let h = img.h as usize;
    if w < cols * 8 || h < rows * 8 {
        return Vec::new();
    }
    let tbg = image_has_transparent_bg(&img);
    let bg = crate::game_anim_demo::border_bg(&img);
    let ring = 3usize;
    // 贴边内容占该格内容的比例阈值：轻微 1~2px 的披风 / 刀尖擦边（<0.9%）不算裁切，
    // 人物 / 武器 / 刀光真的被格边切开（实测 1.2%~3.1%）才判被裁切。
    let min_ratio = 0.009f32;
    let mut hit_cells: Vec<String> = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let x0 = w * c / cols;
            let x1 = w * (c + 1) / cols;
            let y0 = h * r / rows;
            let y1 = h * (r + 1) / rows;
            if x1.saturating_sub(x0) < ring * 2 + 2 || y1.saturating_sub(y0) < ring * 2 + 2 {
                continue;
            }
            let mut total = 0usize;
            let mut left = 0usize;
            let mut right = 0usize;
            let mut top = 0usize;
            let mut bottom = 0usize;
            for y in y0..y1 {
                for x in x0..x1 {
                    if is_bg_px(img_pixel(&img, x, y), tbg, bg) {
                        continue;
                    }
                    total += 1;
                    let in_l = x < x0 + ring;
                    let in_r = x >= x1 - ring;
                    let in_t = y < y0 + ring;
                    let in_b = y >= y1 - ring;
                    if in_l {
                        left += 1;
                    }
                    if in_r {
                        right += 1;
                    }
                    if in_t {
                        top += 1;
                    }
                    if in_b {
                        bottom += 1;
                    }
                }
            }
            if total < 80 {
                continue;
            }
            let ring_total = left + right + top + bottom;
            if (ring_total as f32) / (total as f32) < min_ratio {
                continue;
            }
            let side_min = ((total as f32) * 0.003).max(6.0) as usize;
            let mut sides: Vec<&str> = Vec::new();
            if left >= side_min {
                sides.push("左");
            }
            if right >= side_min {
                sides.push("右");
            }
            if top >= side_min {
                sides.push("上");
            }
            if bottom >= side_min {
                sides.push("下");
            }
            if sides.is_empty() {
                sides.push("边缘");
            }
            hit_cells.push(format!("第 {} 格（{}）", r * cols + c + 1, sides.join("/")));
        }
    }
    if hit_cells.is_empty() {
        Vec::new()
    } else {
        let shown: Vec<String> = hit_cells.iter().take(8).cloned().collect();
        vec![format!(
            "画面质检不通过：精灵图有 {} 个格子内容贴到格边缘（{}）：按网格切帧时角色 / 武器 / 披风 / 刀光 / 特效会被切掉、人物不完整；每格内容必须居中并完整落在格内，四周至少留 8% 纯背景安全空白，不贴边、不跨格、不画网格线",
            hit_cells.len(),
            shown.join("、")
        )]
    }
}

/// 计划网格不符的阻断问题（用自动识别实测网格对比 PosePlan；视觉判定不可用时的确定性质检）。
pub fn plan_grid_issue(project_dir: &Path, rel: &str, plan_rows: u32, plan_cols: u32) -> Option<String> {
    if !is_bitmap(rel) {
        return None;
    }
    let path = project_dir.join(rel);
    if !path.is_file() {
        return None;
    }
    let img = crate::game_anim_demo::decode_any(&path).ok()?;
    let (rows, cols, frames) = detect_sprite_grid(&img);
    if frames <= 1 {
        return Some(format!(
            "画面质检不通过：没有识别出多个动作帧（实测 1×1）——必须严格按动作姿态计划画成 {} 列 × {} 行（共 {} 帧），每格一个完整帧",
            plan_cols, plan_rows, plan_rows * plan_cols
        ));
    }
    if rows != plan_rows || cols != plan_cols {
        return Some(format!(
            "画面质检不通过：精灵图实测网格为 {} 行 × {} 列（共 {} 帧），与动作姿态计划要求的 {} 行 × {} 列（共 {} 帧）不一致——必须严格按计划网格逐格画满，不能多画 / 少画 / 合并帧 / 并排两人；请按计划重新出图",
            rows, cols, frames, plan_rows, plan_cols, plan_rows * plan_cols
        ));
    }
    None
}

/* ------------------------------------------------------------------ */
/* 代码落地静态核对（并入 game_action_code_check）                       */
/* ------------------------------------------------------------------ */

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VisualCheck {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: String,
    pub hint: String,
}

fn line_ctx(lines: &[&str], idx: usize) -> String {
    let start = idx.saturating_sub(2);
    lines[start..=idx].join(" ").to_lowercase()
}

fn has_any(hay: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| hay.contains(k))
}

/// 向下取字符边界（不依赖未稳定 API）。
fn floor_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// 向上取字符边界。
fn ceil_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn small_texture_cache(lower: &str) -> bool {
    for key in [
        "size: 256",
        "size: 192",
        "size: 128",
        "size: 160",
        "size=256",
        "size=192",
        "size=128",
        "size = 256",
        "size = 192",
        "size = 128",
        "makecanvas(256",
        "makecanvas(192",
        "makecanvas(128",
    ] {
        let mut from = 0usize;
        while let Some(pos) = lower[from..].find(key) {
            let abs = from + pos;
            from = abs + key.len();
            let lo = floor_boundary(&lower, abs.saturating_sub(160));
            let hi = ceil_boundary(&lower, (abs + key.len() + 160).min(lower.len()));
            let win = &lower[lo..hi];
            if has_any(win, &["frame", "luma", "radial", "hero", "enemy", "character", "portrait"]) {
                return true;
            }
        }
    }
    false
}

fn background_stretch_or_repeat(lower: &str, lines: &[&str]) -> Option<String> {
    for (i, line) in lines.iter().enumerate() {
        let l = line.to_lowercase();
        let ctx = line_ctx(lines, i);
        let is_asset = has_any(&ctx, &[".png", ".jpg", ".jpeg", ".webp", "gen-scene", "scene-", "background"]);
        if is_asset
            && (l.contains("repeat-x")
                || l.contains("repeat-y")
                || (l.contains("background-repeat") && l.contains("repeat") && !l.contains("no-repeat")))
        {
            return Some(format!("背景图被平铺重复：`{}`", line.trim().chars().take(100).collect::<String>()));
        }
        if is_asset
            && (l.contains("background-size: 100% 100%")
                || l.contains("background-size:100% 100%")
                || l.contains("object-fit: fill")
                || l.contains("object-fit:fill"))

        {
            return Some(format!("背景 / 图片被非等比拉伸：`{}`", line.trim().chars().take(100).collect::<String>()));
        }
    }
    // Three.js 宽幅平面硬套方形场景图：PlaneGeometry(w, h) 宽高比 ≥ 2.2 且附近提到 scene / bg map
    let mut from = 0usize;
    while let Some(pos) = lower[from..].find("planegeometry(") {
        let abs = from + pos;
        from = abs + 14;
        let rest = &lower[abs + 14..];
        let nums: Vec<f64> = rest
            .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',' || c == ' '))
            .take(1)
            .next()
            .unwrap_or("")
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        if nums.len() >= 2 && nums[1] > 0.0 && nums[0] / nums[1] >= 2.2 {
            let lo = floor_boundary(&lower, abs.saturating_sub(300));
            let hi = ceil_boundary(&lower, (abs + 300).min(lower.len()));
            let win = &lower[lo..hi];
            if has_any(win, &["scenemain", "gen-scene", "bgmat", "bgplane", "background"]) {
                return Some(format!(
                    "把方形场景图拉伸成 {}×{} 的宽幅平面（比例变形会发虚）；应按等比 cover 铺满",
                    nums[0], nums[1]
                ));
            }
        }
    }
    None
}

fn character_cutout_issues(lower: &str, lines: &[&str]) -> Vec<String> {
    let mut hits: Vec<String> = Vec::new();
    let targets = ["hero", "player", "character", "enemy", "elite", ".spr", "actor", "monster"];
    for (i, line) in lines.iter().enumerate() {
        let l = line.to_lowercase();
        let ctx = line_ctx(lines, i);
        if !has_any(&ctx, &targets) {
            continue;
        }
        if (l.contains("mask-image") || l.contains("mask-image")) && l.contains("radial-gradient") {
            hits.push(format!("角色层用径向渐变遮罩融边（`{}`）", line.trim().chars().take(90).collect::<String>()));
        }
        if l.contains("mix-blend-mode") && (l.contains("screen") || l.contains("multiply")) {
            hits.push(format!("角色层用 mix-blend-mode: {} 硬盖底色 / 叠加（`{}`）", if l.contains("multiply") { "multiply" } else { "screen" }, line.trim().chars().take(90).collect::<String>()));
        }
    }
    // Three.js：主角 / 敌人材质用 AdditiveBlending 或把整张立绘当 emissive
    for key in ["heroactionmat", "heroidlemat", "enemymat", "sprite"] {
        let mut from = 0usize;
        while let Some(pos) = lower[from..].find(key) {
            let abs = from + pos;
            from = abs + key.len();
            let stmt_end = lower[abs..(abs + 420).min(lower.len())]
                .find(';')
                .map(|i| abs + i)
                .unwrap_or((abs + 420).min(lower.len()));
            let lo = floor_boundary(&lower, abs.saturating_sub(40));
            let hi = ceil_boundary(&lower, stmt_end);
            let win = &lower[lo..hi];
            if win.contains("additiveblending") {
                hits.push(format!("{} 使用 AdditiveBlending 叠加整张立绘（带底立绘会连底一起发亮糊边）", key));
                break;
            }
        }
    }
    hits.sort();
    hits.dedup();
    hits
}

fn has_contact_shadow(lower: &str, lines: &[&str]) -> bool {
    if has_any(
        lower,
        &[
            "contactshadow",
            "contact-shadow",
            "contact shadow",
            "groundshadow",
            "ground-shadow",
            "shadow-blob",
            "shadowblob",
            "shadowel",
            "shadow-el",
            "脚底阴影",
            "接触阴影",
            "接地阴影",
            "class=\"shadow\"",
            "class='shadow'",
        ],
    ) {
        return true;
    }
    for (i, line) in lines.iter().enumerate() {
        let l = line.to_lowercase();
        if l.contains("ellipse") && (l.contains("shadow") || line_ctx(lines, i).contains("shadow")) {
            return true;
        }
        if l.contains("context2d") && line_ctx(lines, i).contains("shadow") {
            return true;
        }
    }
    false
}

/// 从代码里找 `cellRect(a, b` 形式的固定网格。
fn cellrect_pairs(lower: &str) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(pos) = lower[from..].find("cellrect(") {
        let abs = from + pos;
        from = abs + 9;
        let rest = &lower[abs + 9..];
        let head: String = rest.chars().take(24).collect();
        let nums: Vec<u32> = head
            .split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<u32>().ok())
            .collect();
        if nums.len() >= 2 && nums[0] <= 24 && nums[1] <= 24 {
            out.push((nums[0], nums[1]));
        }
    }
    out
}

fn sprite_grid_issue(lower: &str, asset_grids: &[(u32, u32)]) -> Option<String> {
    let pairs = cellrect_pairs(lower);
    if pairs.is_empty() || asset_grids.is_empty() {
        return None;
    }
    let mut uniq: Vec<(u32, u32)> = pairs.clone();
    uniq.sort();
    uniq.dedup();
    let mut distinct_assets: Vec<(u32, u32)> = asset_grids.to_vec();
    distinct_assets.sort();
    distinct_assets.dedup();
    // 资产库里有多种实测网格，但代码所有动作共用同一组硬编码网格 → 必然有动作错格
    if distinct_assets.len() > 1 && uniq.len() == 1 {
        let (a, b) = uniq[0];
        let covers_all = distinct_assets
            .iter()
            .all(|(r, c)| (a == *r && b == *c) || (a == *c && b == *r));
        if !covers_all {
            return Some(grid_mismatch_message(&uniq, &distinct_assets));
        }
    }
    let all_match = uniq.iter().all(|(a, b)| {
        distinct_assets
            .iter()
            .any(|(r, c)| (*a == *r && *b == *c) || (*a == *c && *b == *r))
    });
    if all_match {
        return None;
    }
    Some(grid_mismatch_message(&uniq, &distinct_assets))
}

fn grid_mismatch_message(used_pairs: &[(u32, u32)], asset_grids: &[(u32, u32)]) -> String {
    let wanted = asset_grids
        .iter()
        .map(|(r, c)| format!("{}×{}", r, c))
        .collect::<Vec<_>>()
        .join("、");
    let used = used_pairs
        .iter()
        .map(|(a, b)| format!("{}×{}", a, b))
        .collect::<Vec<_>>()
        .join("、");
    format!(
        "代码按固定网格 {} 切帧，但资产库实测网格是 {}；请按每个资产实测的 demoRows × demoCols（或 frameWidth / frameHeight）切帧，否则会错格 / 空帧 / 敌人消失",
        used, wanted
    )
}

/// 对最终代码做「画面清晰度与去贴纸感」静态核对。
pub fn visual_code_checks(code: &str, mode: &str, asset_grids: &[(u32, u32)]) -> Vec<VisualCheck> {
    let lower = code.to_lowercase();
    let lines: Vec<&str> = lower.lines().collect();

    // 1) 素材按原分辨率清晰显示
    let small_cache = small_texture_cache(&lower);
    let hud_avatar_squeeze = lines.iter().any(|line| {
        let l = line.to_lowercase();
        has_any(&l, &["ava", "avatar", "portrait", "hud-avatar", "hero-avatar"])
            && (l.contains("width: 200%")
                || l.contains("width: 220%")
                || l.contains("width: 240%")
                || l.contains("width:200%")
                || l.contains("width: 250%")
                || l.contains("scale("))
    });
    let crisp_ok = !small_cache && !hud_avatar_squeeze;
    let crisp_detail = if crisp_ok {
        "未发现把立绘 / 精灵图先缩到 ≤256px 缓存再放大的写法，也没有把整身立绘塞进小头像".to_string()
    } else if small_cache {
        "代码把 1024 立绘 / 像素帧先画进 ≤256px 的离屏 canvas 再放大显示（2× 屏会放大 3~4 倍，必然发糊）".to_string()
    } else {
        "HUD 头像直接把整身立绘放大裁切塞进 44px 小圆（五官必然糊）；应改用头肩特写裁切或独立头像图标".to_string()
    };

    // 2) 2D 画面不套 3D 电影后处理
    let post_hits: Vec<&str> = [
        "unrealbloompass",
        "acesfilmictonemapping",
        "pmremgenerator",
        "roomenvironment",
        "bokehpass",
        "gaussianblurpass",
    ]
    .iter()
    .copied()
    .filter(|k| lower.contains(k))
    .collect();
    let post_ok = mode != "2d" || post_hits.is_empty();
    let post_detail = if mode == "2d" {
        if post_ok {
            "2D 画面未使用 3D 电影后处理（无 Bloom / ACESFilmic / HDRI / 景深）".to_string()
        } else {
            format!(
                "2D 立绘 / 精灵画面套了 3D 电影后处理：{}（会把角色和场景洗糊、边缘发光）",
                post_hits.join(" / ")
            )
        }
    } else {
        "3D 模型画面：允许 PBR 与克制后处理（2D 贴图 / HUD 仍应原色直出）".to_string()
    };

    // 3) 背景不拉伸不重复
    let bg_issue = background_stretch_or_repeat(&lower, &lines);
    let bg_detail = bg_issue.clone().unwrap_or_else(|| "背景按单张等比铺满，未发现平铺重复 / 强制拉伸".to_string());

    // 4) 角色立绘不融边
    let cut_hits = character_cutout_issues(&lower, &lines);
    let cut_ok = cut_hits.is_empty();
    let cut_detail = if cut_ok {
        "角色 / 怪物立绘未使用径向遮罩 / screen 叠加融边".to_string()
    } else {
        cut_hits.join("；")
    };

    // 5) 角色贴地有接触阴影
    let grounded = has_contact_shadow(&lower, &lines);
    let ground_detail = if grounded {
        "源码里有角色 / 怪物的脚底接触阴影或椭圆投影".to_string()
    } else {
        "源码里没有脚底接触阴影 / 椭圆投影：角色容易像浮在背景上的贴纸".to_string()
    };

    // 6) 精灵图按资产库实测网格切帧
    let grid_issue = sprite_grid_issue(&lower, asset_grids);
    let grid_detail = grid_issue.clone().unwrap_or_else(|| {
        if asset_grids.is_empty() {
            "资产库尚未记录精灵图实测网格（生成 / 重建演示动图后会自动记录）".to_string()
        } else {
            "未发现与资产库实测网格冲突的硬编码切帧".to_string()
        }
    });

    vec![
        VisualCheck {
            id: "crispTexture".into(),
            label: "素材清晰度（原图加载）".into(),
            ok: crisp_ok,
            detail: crisp_detail,
            hint: "直接用原图 / 原分辨率加载（1024 源图显示 ≤ 420 CSS px）；不要先缩进 ≤256px canvas 再放大；Canvas / WebGL 按 DPR 建画布，imageSmoothingQuality='high'、anisotropy 4~8；HUD 头像用头肩特写裁切或独立图标，不要整身塞进 44px 圆。".into(),
        },
        VisualCheck {
            id: "noCinematicPost".into(),
            label: "2D 画面不套 3D 后处理".into(),
            ok: post_ok,
            detail: post_detail,
            hint: "2D 立绘 / 精灵用原色直出（MeshBasicMaterial / Sprite / Canvas2D / Phaser Sprite），关闭 toneMapping 与 Bloom / 景深 / 雾；只有真 3D 模型才走 PBR 管线。".into(),
        },
        VisualCheck {
            id: "backgroundCrisp".into(),
            label: "背景不变形不重复".into(),
            ok: bg_issue.is_none(),
            detail: bg_detail,
            hint: "场景图用单张 16:9 等比 cover 铺满战斗区，不拉伸成宽幅平面、不 repeat / repeat-x 平铺、不用柱体把同一张图切成重复面板；远景视差最多 1~2 层。".into(),
        },
        VisualCheck {
            id: "characterCutout".into(),
            label: "角色立绘不融边".into(),
            ok: cut_ok,
            detail: cut_detail,
            hint: "角色 / 怪物 / 道具用透明底 PNG（自动抠图版本）按正常 alpha 叠加，去掉 radial-gradient 遮罩、mix-blend-mode: screen / multiply 与 AdditiveBlending；不要给角色整圈叠发光（边缘一糊就成贴纸）；脚底配接触阴影 + 柔和投影融入环境。".into(),
        },
        VisualCheck {
            id: "characterGrounded".into(),
            label: "角色贴地与层次".into(),
            ok: grounded,
            detail: ground_detail,
            hint: "每个角色 / 怪物脚底加半透明椭圆接触阴影，锚点落在同一地面线；角色与背景做明度分离（背景压暗或角色加描边），受击 / 击退围绕角色本体。".into(),
        },
        VisualCheck {
            id: "spriteGrid".into(),
            label: "精灵图按实测网格切帧".into(),
            ok: grid_issue.is_none(),
            detail: grid_detail,
            hint: "读取资产库记录的实测网格（demoRows × demoCols，或 frameWidth / frameHeight）建立帧矩形，每个动作独立帧表；禁止所有动作硬编码 5×5 猜测，否则会错格 / 空帧 / 敌人立绘消失。".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;



    fn game_dir(root: &Path, name: &str, engine: &str) -> std::path::PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(dir.join(".forge")).unwrap();
        fs::write(
            dir.join(".forge/project.json"),
            serde_json::json!({
                "name": name,
                "kind": "minigame",
                "frontend": engine,
                "orientation": "landscape",
                "description": "清晰度测试",
            })
            .to_string(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn two_d_mode_detection_and_prompt_block() {
        let root = std::env::temp_dir().join(format!("forge-visual-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        // 非 three 引擎 → 2d
        let phaser = game_dir(&root, "phaser", "phaser");
        assert_eq!(visual_mode(&phaser), "2d");
        // three 无 3D 模型资产 → 2d（用 Three 画 2D 横版）
        let three2d = game_dir(&root, "three2d", "three");
        assert_eq!(visual_mode(&three2d), "2d");
        let block = visual_quality_prompt_block(&three2d);
        assert!(block.contains("画面清晰度"), "{}", block);
        assert!(block.contains("NoToneMapping"), "{}", block);
        assert!(block.contains("去贴纸感"), "{}", block);
        assert!(block.contains("4 列 × 2 行"), "{}", block);
        // three 登记了 .glb 模型 → 3d
        let three3d = game_dir(&root, "three3d", "three");
        fs::write(
            three3d.join(crate::game_assets::GAME_ASSETS_MANIFEST_REL),
            r#"{"entries":[{"file":"assets/hero.glb","kind":"model"}]}"#,
        )
        .unwrap();
        assert_eq!(visual_mode(&three3d), "3d");
        // 非小游戏不注入
        let pc = root.join("pc");
        fs::create_dir_all(pc.join(".forge")).unwrap();
        fs::write(pc.join(".forge/project.json"), r#"{"name":"pc","kind":"pc"}"#).unwrap();
        assert!(visual_quality_prompt_block(&pc).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn visual_code_checks_flag_blurry_sticker_patterns_and_pass_clean_code() {
        let bad = r#"
const heroActionMat = new THREE.MeshBasicMaterial({ blending: THREE.AdditiveBlending });
const tex = frameFromImage(img, rect, { mode: 'luma', size: 256, pad: 0.98 });
const composer = new EffectComposer(renderer);
composer.addPass(new UnrealBloomPass(new THREE.Vector2(960, 372), 0.42, 0.55, 0.82));
renderer.toneMapping = THREE.ACESFilmicToneMapping;
const bgPlane = new THREE.Mesh(new THREE.PlaneGeometry(1150, 446), bgMat);
function cellRect(cols, rows, col, row) {}
const frames = [cellRect(5, 5, 0, 0), cellRect(5, 5, 1, 0)];
"#;
        let css = r#"
.page-battle .hero-fig { -webkit-mask-image: radial-gradient(ellipse 52% 50% at 50% 48%, #000 58%, transparent 100%); mask-image: radial-gradient(ellipse 52% 50% at 50% 48%, #000 58%, transparent 100%); }
.page-battle .ava img { width: 240%; height: auto; }
.page-battle .scene-bg { background: url(/assets/gen-scene-main.png) repeat-x; }
"#;
        let code = format!("{}\n{}", bad, css);
        let checks = visual_code_checks(&code, "2d", &[(2, 6), (1, 9), (5, 5)]);
        let get = |id: &str| checks.iter().find(|c| c.id == id).unwrap();
        assert!(!get("crispTexture").ok, "{:?}", get("crispTexture"));
        assert!(!get("noCinematicPost").ok);
        assert!(!get("backgroundCrisp").ok);
        assert!(!get("characterCutout").ok);
        assert!(!get("characterGrounded").ok);
        assert!(!get("spriteGrid").ok, "{:?}", get("spriteGrid"));

        let good = r#"
// Phaser 2D sprite renderer, original resolution textures
const hero = this.add.sprite(x, y, 'hero'); hero.setScale(0.32);
this.add.ellipse(x, y + 96, 96, 18, 0x000000, 0.45); // contact shadow
const fx = this.add.sprite(x, y, 'fxSlash'); fx.setBlendMode(Phaser.BlendModes.ADD);
function frameOf(asset) { return { cols: asset.demoCols, rows: asset.demoRows }; }
"#;
        let good_checks = visual_code_checks(good, "2d", &[(2, 4)]);
        for c in &good_checks {
            assert!(c.ok, "{} 不应报错：{}", c.id, c.detail);
        }
        // 3D 模式不检查 2D 后处理禁令
        let three = "renderer.toneMapping = THREE.ACESFilmicToneMapping; composer.addPass(new UnrealBloomPass());";
        let c3 = visual_code_checks(three, "3d", &[]);
        assert!(c3.iter().find(|c| c.id == "noCinematicPost").unwrap().ok);
    }

    #[test]
    fn palette_similarity_separates_same_character_from_different() {
        let root = std::env::temp_dir().join(format!("forge-identity-test-{}", uuid::Uuid::new_v4()));
        let previews = root.join(crate::game_asset_library::ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&previews).unwrap();
        let encode = |name: &str, w: u32, h: u32, draw: &dyn Fn(u32, u32) -> [u8; 4]| {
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
        let hero_palette = |x: u32, y: u32, w: u32, h: u32| {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            if fx < 0.45 && fy < 0.5 {
                [30, 80, 200, 255]
            } else if fy < 0.3 {
                [230, 190, 60, 255]
            } else if fx > 0.7 {
                [245, 245, 250, 255]
            } else if fy > 0.8 {
                [60, 45, 35, 255]
            } else {
                [200, 160, 130, 255]
            }
        };
        // 参考立绘 + 同角色动作（配色相同、分布略变）
        encode("ref.png", 128, 128, &|x, y| hero_palette(x, y, 128, 128));
        encode("same.png", 128, 128, &|x, y| {
            let c = hero_palette(127 - x, (y + 20) % 128, 128, 128);
            c
        });
        // 不同角色（红 / 绿 / 紫配色）
        encode("other.png", 128, 128, &|x, y| {
            let fx = x as f32 / 128.0;
            let fy = y as f32 / 128.0;
            if fx < 0.4 { [220, 50, 40, 255] } else if fy < 0.5 { [40, 200, 80, 255] } else { [130, 40, 190, 255] }
        });
        let same = palette_similarity(&root, ".forge/game-asset-previews/ref.png", ".forge/game-asset-previews/same.png").unwrap();
        let other = palette_similarity(&root, ".forge/game-asset-previews/ref.png", ".forge/game-asset-previews/other.png").unwrap();
        assert!(same > IDENTITY_MIN_SIMILARITY, "same={same}");
        assert!(same > 0.9, "same={same}");
        assert!(other < IDENTITY_MIN_SIMILARITY, "other={other}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn sprite_sheet_cell_issues_flag_empty_and_identical_cells() {
        let root = std::env::temp_dir().join(format!("forge-cells-test-{}", uuid::Uuid::new_v4()));
        let previews = root.join(crate::game_asset_library::ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&previews).unwrap();
        let encode = |name: &str, draw: &dyn Fn(u32, u32) -> [u8; 4]| {
            let (w, h) = (64u32, 64u32);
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
        // 2×2 四格完全相同的块（每格中央同位置同形状）→ 重复姿态
        let same = encode("same.png", &|x, y| {
            let (px, py) = (x % 32, y % 32);
            if (8..24).contains(&px) && (8..24).contains(&py) { [220, 60, 40, 255] } else { [0, 0, 0, 0] }
        });
        let _ = same;
        let issues = sprite_sheet_cell_issues(&root, ".forge/game-asset-previews/same.png", 2, 2);
        assert!(issues.iter().any(|s| s.contains("不同姿态")), "{:?}", issues);
        // 左上格放亮块、右下格空着 + 其余格亮块不同位置 → 空格被报出来
        encode("empty.png", &|x, y| {
            let c = (x / 32) + (y / 32) * 2; // 0..3 cell
            if c == 1 {
                return [0, 0, 0, 0];
            }
            let (px, py) = (x % 32, y % 32);
            let band = (c as u32) * 4 + 4;
            if (band..band + 5).contains(&px) && (6..26).contains(&py) {
                [250, 240, 80, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let issues2 = sprite_sheet_cell_issues(&root, ".forge/game-asset-previews/empty.png", 2, 2);
        assert!(issues2.iter().any(|s| s.contains("是空的")), "{:?}", issues2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn inspect_asset_image_reports_resolution_sharpness_and_grid() {
        let root = std::env::temp_dir().join(format!("forge-visual-img-{}", uuid::Uuid::new_v4()));
        let previews = root.join(crate::game_asset_library::ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&previews).unwrap();
        // 低分辨率纯色图 → 分辨率偏低 + 过糊
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 128, 128);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![40u8; 128 * 128 * 4]).unwrap();
        }
        fs::write(previews.join("low.png"), &bytes).unwrap();
        let r = inspect_asset_image(&root, ".forge/game-asset-previews/low.png", "character", "");
        assert_eq!((r.width, r.height), (128, 128));
        assert!(r.opaque);
        assert!(r.blocking);
        assert!(r.issues.iter().any(|s| s.contains("分辨率偏低")), "{:?}", r.issues);
        assert!(r.issues.iter().any(|s| s.contains("画面整体偏糊")), "{:?}", r.issues);
        assert!(r.issues.iter().any(|s| s.contains("透明通道")), "{:?}", r.issues);
        // 非位图（SVG）跳过
        let svg = inspect_asset_image(&root, ".forge/game-asset-previews/x.svg", "character", "");
        assert!(svg.issues.is_empty());
        let _ = fs::remove_dir_all(root);
    }


    #[test]
    fn head_similarity_catches_same_color_different_character() {
        let root = std::env::temp_dir().join(format!("forge-head-identity-{}", uuid::Uuid::new_v4()));
        let previews = root.join(crate::game_asset_library::ASSET_PREVIEW_DIR_REL);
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
        // 立绘：透明底，深色头发 + 肤色脸 + 蓝色盔甲身体
        write_png("gen-character-hero-raw.png", 128, 128, &|x, y| {
            if !(30..98).contains(&x) || !(10..120).contains(&y) {
                return [0, 0, 0, 0];
            }
            if y < 42 {
                if (52..76).contains(&x) && (24..42).contains(&y) {
                    [225, 180, 150, 255]
                } else {
                    [50, 35, 25, 255]
                }
            } else {
                [30, 70, 170, 255]
            }
        });
        // 4×2 精灵图：蓝色盔甲身体与立绘一样，只有头发颜色不同（金发 = 同色系不同角色）
        let sheet = |name: &str, hair: [u8; 3]| {
            write_png(name, 1024, 1024, &|x, y| {
                let (lx, ly) = (x % 256, y % 512);
                if !(60..196).contains(&lx) || !(40..470).contains(&ly) {
                    return [0, 0, 0, 0];
                }
                // 每格不同姿态（手臂位置随格变化）
                let idx = (x / 256) + (y / 512) * 4;
                if ly < 160 {
                    if (86..132).contains(&lx) && ly >= 96 {
                        [225, 180, 150, 255]
                    } else {
                        [hair[0], hair[1], hair[2], 255]
                    }
                } else if (idx % 4) as u32 * 8 + 70 < lx && lx < (idx % 4) as u32 * 8 + 96 {
                    [60, 90, 190, 255]
                } else {
                    [30, 70, 170, 255]
                }
            });
        };
        sheet("action-same-hair.png", [50, 35, 25]);
        sheet("action-blond-hair.png", [235, 205, 45]);
        let ref_rel = ".forge/game-asset-previews/gen-character-hero-raw.png";
        let same_rel = ".forge/game-asset-previews/action-same-hair.png";
        let blond_rel = ".forge/game-asset-previews/action-blond-hair.png";
        let same_head = head_similarity(&root, ref_rel, same_rel, 2, 4).unwrap();
        let blond_head = head_similarity(&root, ref_rel, blond_rel, 2, 4).unwrap();
        assert!(same_head > IDENTITY_HEAD_MIN_SIMILARITY, "same={same_head}");
        assert!(blond_head < IDENTITY_HEAD_MIN_SIMILARITY, "blond={blond_head}");
        // 整身配色两边都接近（蓝色盔甲占主体）——证明只看配色会放行，必须靠头部区域拦下
        let blond_palette = palette_similarity(&root, ref_rel, blond_rel).unwrap();
        assert!(blond_palette > IDENTITY_MIN_SIMILARITY, "blond_palette={blond_palette}");
        let _ = fs::remove_dir_all(root);
    }


    #[test]
    fn sprite_sheet_edge_issues_flag_clipped_cells_but_pass_centered_frames() {
        let root = std::env::temp_dir().join(format!("forge-edge-test-{}", uuid::Uuid::new_v4()));
        let previews = root.join(crate::game_asset_library::ASSET_PREVIEW_DIR_REL);
        fs::create_dir_all(&previews).unwrap();
        let write_png = |name: &str, draw: &dyn Fn(u32, u32) -> [u8; 4]| {
            let (w, h) = (128u32, 128u32);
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
        // 2×2 网格（每格 64×64）：居中留白 → 通过；贴满格边 → 判被裁切
        write_png("centered.png", &|x, y| {
            let (lx, ly) = (x % 64, y % 64);
            if (12..52).contains(&lx) && (8..56).contains(&ly) { [40, 70, 160, 255] } else { [0, 0, 0, 0] }
        });
        write_png("clipped.png", &|x, y| {
            let (lx, ly) = (x % 64, y % 64);
            if (0..64).contains(&lx) && (6..58).contains(&ly) { [40, 70, 160, 255] } else { [0, 0, 0, 0] }
        });
        let ok_rel = ".forge/game-asset-previews/centered.png";
        let bad_rel = ".forge/game-asset-previews/clipped.png";
        assert!(sprite_sheet_edge_issues(&root, ok_rel, 2, 2).is_empty());
        let issues = sprite_sheet_edge_issues(&root, bad_rel, 2, 2);
        assert!(!issues.is_empty());
        assert!(issues[0].contains("贴到格边缘") && issues[0].contains("安全空白"), "{}", issues[0]);
        let _ = fs::remove_dir_all(root);
    }
}
