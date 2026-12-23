//! 小游戏渲染 / 画质升级（按画面形态分流：2D 清晰度规范 vs 3D AAA 管线；全程本机、只读项目）。
//!
//! 来源：抖音「用 AI 做的游戏不好看？试试这段提示词」（深深聊玩法）里的通用提示词：
//! 把渲染管线升级到 AAA 标准——HDRI 图像光照、PBR 材质（法线 / 粗糙度贴图）、
//! 接触阴影、大气景深、物理准确的反射、电影级色调映射、微妙辉光、时间抗锯齿、
//! 基于速度的运动模糊与后处理，统一应用到场景每个物体，保留玩法并针对实时性能优化。
//!
//! 2026-12-24 录屏复盘补充：这套 3D AAA 管线**不能直接套在 2D 立绘 / 精灵图小游戏上**——
//! PBR + ACESFilmic + Bloom + 雾会把 2D 素材洗糊、边缘发光，看起来像贴在 3D 场景上的纸片。
//! 因此：
//! - 真 3D 模型游戏（Three.js 且登记了 .glb / gltf 模型）→ 继续走 AAA 3D 管线；
//! - 2D / 2.5D 立绘与精灵图画面（其余所有情况，含用 Three.js 画 2D 横版）→ 走
//!   `game_visual` 的清晰度与去贴纸感规范（原图清晰加载、不套电影后处理、角色抠图贴地）。

use std::path::Path;

/// 通用渲染升级提示词（与视频一致的原始要点 + 本地约束；仅 3D 模型画面使用）。
pub const RENDER_UPGRADE_PROMPT: &str = "将整个渲染管线升级到 AAA 标准。实现基于 HDRI 的图像光照、带法线贴图和粗糙度贴图的基于物理的材质、逼真的接触阴影、大气景深、物理准确的反射、电影级色调映射、微妙的辉光、时间抗锯齿、基于速度的运动模糊，以及任何其他相关的后处理技术。将这些效果一致地应用到场景中的每一个物体上。保留游戏玩法，并针对实时性能进行优化。";

/// 专项检查定义（id, 名称, 期望, 验证建议）。
pub const RENDER_CHECK_DEF: (&str, &str, &str, &str) = (
    "renderQuality",
    "渲染与画质",
    "画面清晰、角色不像贴纸：2D / 2.5D 立绘与精灵画面按原图原分辨率清晰加载（不要先缩到 ≤256px 再放大，不硬套 3D PBR / ACESFilmic / Bloom / 景深），角色 / 怪物用抠图后的干净素材 + 脚底接触阴影 + 状态帧动画（同一角色、普通 / 精英怪都有可见立绘），背景单张等比铺满不拉伸不重复，HUD 图标 / 头像清晰；真 3D 模型画面才走 HDRI / PBR / 接触阴影 / 电影级色调映射 / 克制后处理，同一帧率 ≥ 50 fps。",
    "在 2× 屏下逐屏截图看边缘和文字是否发糊、角色边缘是否被光晕融掉、有没有整块暗底贴纸感、普通怪有没有立绘、背景有没有重复面板或拉伸；核对精灵图切帧是否按资产库实测网格（demoRows × demoCols），命中帧特效是否短时锐利；真 3D 画面再看投影 / 材质 / 后处理与帧率。",
);

/// 专项检查定义（兼容函数调用写法）。
pub fn render_check_def() -> (&'static str, &'static str, &'static str, &'static str) {
    RENDER_CHECK_DEF
}

/// 3D 模型画面的落地要点。
fn engine_render_notes_3d() -> &'static str {
    "Three.js（3D 模型）落地要点：\n- 渲染器：`WebGLRenderer({ antialias: true })`，`renderer.outputColorSpace = THREE.SRGBColorSpace`，`renderer.toneMapping = THREE.ACESFilmicToneMapping` + `toneMappingExposure`（约 1.0~1.2），`renderer.setPixelRatio(Math.min(devicePixelRatio, 2))`。\n- 环境光照（HDRI）：用 `PMREMGenerator` 生成环境贴图（如 `RoomEnvironment` 或加载本地 `.hdr/.exr` 经 `RGBELoader`），赋给 `scene.environment` 与背景；再配一盏主方向光 + 半球 / 补光。\n- PBR 材质：`MeshStandardMaterial` / `MeshPhysicalMaterial` 设 `color`、`roughness`、`metalness`，有贴图时带 `map`、`normalMap`、`roughnessMap`；只用在 3D 模型上。\n- 阴影：`renderer.shadowMap.enabled = true`，主光 `castShadow = true` 并收紧 `shadow.camera` 范围、`mapSize` 1024~2048，角色 / 道具 `castShadow`，地面 `receiveShadow`；可用贴地暗斑 / 简化 AO 补接触阴影。\n- 大气与后处理：`scene.fog` 或 `FogExp2` 做空气感；需要辉光 / 景深时用 `EffectComposer` + `RenderPass` + `UnrealBloomPass`（克制强度）+ `OutputPass`；后处理是可选项，低端设备可回退直接 `renderer.render`。\n- 2D 贴图 / HUD / 精灵（如果有）仍用 `MeshBasicMaterial` / Sprite / DOM 原色直出：不进 Bloom、不吃 ACES 色调映射、不加景深；贴图用原分辨率，UI 不模糊。\n- 性能：复用几何体与材质、静态物体 `matrixAutoUpdate = false`、粒子用 `Points` / 合并几何体，后处理链不超过 2~3 个 Pass。"
}

/// 按引擎 / 画面形态给出渲染落地要点（2D 走清晰度规范，3D 走 AAA 管线）。
fn engine_render_notes(engine: &str) -> &'static str {
    let _ = engine;
    engine_render_notes_3d()
}

/// 玩法设计卡里的「渲染与画质升级」Markdown 段落（自动注入）。
pub fn render_markdown_block(engine: &str) -> String {
    let (_, label, expected, hint) = render_check_def();
    let mode_note = if engine.trim() == "three" {
        "画面形态先选对：用立绘 / 精灵图做 2D / 2.5D 横版（默认）→ 走下方「2D 清晰度与去贴纸感」，不要给 2D 素材套 HDRI / PBR / ACESFilmic / Bloom / 景深；只有登记了 3D 模型（.glb / gltf）才走 AAA 3D 管线。\n"
    } else {
        "2D 画面：走下方「2D 清晰度与去贴纸感」规范；不要把 2D 素材当 3D 材质处理。\n"
    };
    format!(
        "## 8. 渲染与画质升级（自动注入）\n### 画面形态分流\n{}### 2D / 2.5D 清晰度与去贴纸感（立绘 / 精灵画面必读）\n{}\n{}\n### 3D 模型管线（仅真 3D 模型使用）\n{}\n### 专项检查：{}\n- 期望：{}\n- 验证：{}\n",
        mode_note,
        crate::game_visual::VISUAL_CLARITY_PROMPT,
        crate::game_visual::CHARACTER_DEPTH_PROMPT,
        RENDER_UPGRADE_PROMPT,
        label,
        expected,
        hint
    )
}

/// 给对话 / 原型 / 代码提示词注入渲染与画质要求（仅小游戏；非小游戏返回空串）。
/// 2D / 2.5D 画面注入清晰度与去贴纸感规范；真 3D 模型才注入 AAA 管线。
pub fn render_quality_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    let (_, label, _, _) = render_check_def();
    let mode = crate::game_visual::visual_mode(project_dir);
    if mode == "2d" {
        return format!(
            "\n\n---\n【小游戏渲染与画质（专项检查「{label}」，仅本机；画面形态：{}）】\n{}\n{}\n{}\n硬性要求：保持画面清晰、角色不像贴纸——素材按原图原分辨率加载（1024 源图显示 ≤ 60%，不要先缩进 ≤256px 缓存再放大），2D 画面不套 3D 电影后处理（无 PBR / ACESFilmic / Bloom / 景深 / 雾），角色抠图透明底 + 接触阴影 + 状态帧动画，背景单张等比 cover 不拉伸不重复，HUD 图标 / 头像清晰；同时保留玩法并满足实时帧率（设备像素比封顶、复用几何体 / 材质），不引用联网资源。\n",
            crate::game_visual::visual_mode_label(mode),
            crate::game_visual::VISUAL_CLARITY_PROMPT,
            crate::game_visual::CHARACTER_DEPTH_PROMPT,
            crate::game_visual::engine_visual_notes("2d", engine),
            label = label,
        );
    }
    format!(
        "\n\n---\n【小游戏渲染与画质升级（专项检查「{label}」，仅本机；画面形态：{}）】\n{}\n{}\n硬性要求：改画面 / 加场景时按上面的 3D 管线逐项落地（光照、材质、阴影、色调映射、克制后处理、抗锯齿），统一应用到每个 3D 模型并保留玩法；2D 贴图 / HUD 仍原色直出；同时控制开销（设备像素比封顶、复用几何体 / 材质、后处理可降级），不要为了画质牺牲可玩性和帧率；本地无 HDRI 文件时用引擎内置环境（如 Three.js RoomEnvironment）或程序生成环境贴图，不引用联网资源。\n",
        crate::game_visual::visual_mode_label(mode),
        RENDER_UPGRADE_PROMPT,
        engine_render_notes(engine),
        label = label,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_game_dir(root: &Path, engine: &str) -> std::path::PathBuf {
        let dir = root.join(format!("render-{}", engine));
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = serde_json::json!({
            "name": "画质测试",
            "kind": "minigame",
            "frontend": engine,
            "orientation": "landscape",
            "description": "3D 画质升级测试",
        });
        fs::write(
            dir.join(".forge/project.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn prompt_block_is_minigame_only_and_engine_specific() {
        let root = std::env::temp_dir().join(format!("forge-render-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        // Three.js 无 3D 模型 → 按 2D / 2.5D 画面走清晰度规范，不套 3D 电影后处理
        let three = make_game_dir(&root, "three");
        let block = render_quality_prompt_block(&three);
        assert!(block.contains("渲染与画质"), "{}", block);
        assert!(block.contains("画面清晰"), "{}", block);
        assert!(block.contains("去贴纸感"), "{}", block);
        assert!(block.contains("NoToneMapping"), "{}", block);
        assert!(block.contains("不要先缩进"), "{}", block);
        assert!(block.contains("保留玩法"), "{}", block);
        assert!(block.contains("不引用联网资源"), "{}", block);
        let base = block.split("硬性要求").next().unwrap_or("");
        assert!(!base.contains("将整个渲染管线升级到 AAA 标准"), "2D 模式不应注入 3D AAA 管线: {}", base);
        assert!(base.contains("禁止套 3D 电影后处理"), "{}", base);

        // Three.js 登记了 3D 模型 → 走 AAA 3D 管线
        fs::write(
            three.join(crate::game_assets::GAME_ASSETS_MANIFEST_REL),
            r#"{"entries":[{"file":"assets/hero.glb","kind":"model"}]}"#,
        )
        .unwrap();
        let block3d = render_quality_prompt_block(&three);
        assert!(block3d.contains("ACESFilmicToneMapping"), "{}", block3d);
        assert!(block3d.contains("RoomEnvironment"), "{}", block3d);
        assert!(block3d.contains("shadowMap"), "{}", block3d);
        assert!(block3d.contains("UnrealBloomPass"), "{}", block3d);
        assert!(block3d.contains("2D 贴图 / HUD / 精灵"), "{}", block3d);

        let phaser = make_game_dir(&root, "phaser");
        let block2 = render_quality_prompt_block(&phaser);
        assert!(block2.contains("2D 引擎"), "{}", block2);
        assert!(block2.contains("接触阴影"), "{}", block2);
        assert!(!block2.contains("ACESFilmicToneMapping"), "{}", block2);

        // 非小游戏不注入
        let pc = root.join("pc-app");
        fs::create_dir_all(pc.join(".forge")).unwrap();
        fs::write(pc.join(".forge/project.json"), r#"{"name":"pc","kind":"pc"}"#).unwrap();
        assert!(render_quality_prompt_block(&pc).is_empty());

        let md = render_markdown_block("three");
        assert!(md.contains("## 8. 渲染与画质升级"), "{}", md);
        assert!(md.contains("HDRI"), "{}", md);
        assert!(md.contains("去贴纸感"), "{}", md);
        let (id, label, expected, hint) = render_check_def();
        assert_eq!(id, "renderQuality");
        assert_eq!(label, "渲染与画质");
        assert!(expected.contains("接触阴影") && hint.contains("帧率"));
        assert!(expected.contains("清晰") && expected.contains("贴纸"), "{}", expected);
        let _ = fs::remove_dir_all(root);
    }
}
