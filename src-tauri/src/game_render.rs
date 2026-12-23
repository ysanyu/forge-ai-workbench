//! 小游戏渲染 / 画质升级（AAA 渲染管线提示词 + 专项检查，全程本机、只读项目）。
//!
//! 来源：抖音「用 AI 做的游戏不好看？试试这段提示词」（深深聊玩法）里的通用提示词：
//! 把渲染管线升级到 AAA 标准——HDRI 图像光照、PBR 材质（法线 / 粗糙度贴图）、
//! 接触阴影、大气景深、物理准确的反射、电影级色调映射、微妙辉光、时间抗锯齿、
//! 基于速度的运动模糊与后处理，统一应用到场景每个物体，保留玩法并针对实时性能优化。
//!
//! 这里把它按引擎落地成可执行的渲染要求，注入到玩法设计卡 / 对话 / 原型 / 代码提示词，
//! 并作为小游戏专项检查「渲染与画质」的验收依据。

use std::path::Path;

/// 通用渲染升级提示词（与视频一致的原始要点 + 本地约束）。
pub const RENDER_UPGRADE_PROMPT: &str = "将整个渲染管线升级到 AAA 标准。实现基于 HDRI 的图像光照、带法线贴图和粗糙度贴图的基于物理的材质、逼真的接触阴影、大气景深、物理准确的反射、电影级色调映射、微妙的辉光、时间抗锯齿、基于速度的运动模糊，以及任何其他相关的后处理技术。将这些效果一致地应用到场景中的每一个物体上。保留游戏玩法，并针对实时性能进行优化。";

/// 专项检查定义（id, 名称, 期望, 验证建议）。
pub const RENDER_CHECK_DEF: (&str, &str, &str, &str) = (
    "renderQuality",
    "渲染与画质",
    "按锁定引擎落地 AAA 渲染管线：环境光照（HDRI 环境贴图 / 等效半球光）、PBR 材质（颜色 + 粗糙度 + 金属度，尽量带法线贴图）、明确投影与接触阴影、电影级色调映射（ACESFilmic）、克制的辉光 / 后处理与景深 / 雾等大气层次、抗锯齿；效果统一应用到场景每个物体，同时保留玩法并满足实时帧率（设备像素比封顶、复用几何体 / 材质）。",
    "逐项对照渲染清单检查画面：物体有没有投影 / 接触阴影、材质有没有高光与粗糙度差异、天空与环境有没有层次、关闭后处理帧率是否仍可接受（≥ 50 fps）。",
);

/// 专项检查定义（兼容函数调用写法）。
pub fn render_check_def() -> (&'static str, &'static str, &'static str, &'static str) {
    RENDER_CHECK_DEF
}

/// 按引擎给出渲染落地要点（three 为 3D 管线，其余 2D 引擎给出等效的 2D 画质层次）。
fn engine_render_notes(engine: &str) -> &'static str {
    match engine.trim() {
        "three" => "Three.js（3D）落地要点：\n- 渲染器：`WebGLRenderer({ antialias: true })`，`renderer.outputColorSpace = THREE.SRGBColorSpace`，`renderer.toneMapping = THREE.ACESFilmicToneMapping` + `toneMappingExposure`（约 1.0~1.2），`renderer.setPixelRatio(Math.min(devicePixelRatio, 2))`。\n- 环境光照（HDRI）：用 `PMREMGenerator` 生成环境贴图（如 `RoomEnvironment` 或加载本地 `.hdr/.exr` 经 `RGBELoader`），赋给 `scene.environment` 与背景；再配一盏主方向光 + 半球 / 补光。\n- PBR 材质：`MeshStandardMaterial` / `MeshPhysicalMaterial` 设 `color`、`roughness`、`metalness`，有贴图时带 `map`、`normalMap`、`roughnessMap`；地面与主角不要只用纯色。\n- 阴影：`renderer.shadowMap.enabled = true`，主光 `castShadow = true` 并收紧 `shadow.camera` 范围、`mapSize` 1024~2048，角色 / 道具 `castShadow`，地面 `receiveShadow`；可用贴地暗斑 / 简化 AO 补接触阴影。\n- 大气与后处理：`scene.fog` 或 `FogExp2` 做景深 / 空气感；需要辉光 / 景深 / 运动模糊时用 `EffectComposer` + `RenderPass` + `UnrealBloomPass`（克制强度）+ `OutputPass`，运动模糊可用 `AfterimagePass` 近似；后处理是可选项，低端设备可回退直接 `renderer.render`。\n- 性能：复用几何体与材质、静态物体 `matrixAutoUpdate = false`、粒子用 `Points` / 合并几何体，后处理链不超过 2~3 个 Pass。",
        _ => "2D 引擎（Phaser / PixiJS / 原生 Canvas）等效画质层次：\n- 光照与阴影：用叠加径向渐变 / 半透明椭圆做地面接触阴影与角色投影；光源改为暖 / 冷叠加层（`screen` / `lighter` 混合）。\n- 材质与反射：物体用渐变 + 高光条 + 描边区分粗糙度 / 金属感；水面 / 地面加反光带或镜像淡出。\n- 大气与后处理：远景降饱和 + 轻雾（半透明渐变层）做景深；得分 / 爆炸用克制的辉光（Additive 粒子）；整体加一层轻微 vignette / 色调统一层。\n- 性能：缓存纹理与 Graphics，粒子数量设上限，避免每帧重建对象；渲染分辨率封顶 `devicePixelRatio ≤ 2`。",
    }
}

/// 玩法设计卡里的「渲染与画质升级」Markdown 段落（自动注入）。
pub fn render_markdown_block(engine: &str) -> String {
    let (_, label, expected, hint) = render_check_def();
    format!(
        "## 8. 渲染与画质升级（AAA 管线，自动注入）\n### 通用提示词（可复制给 AI）\n{}\n### 落地要点（按当前引擎）\n{}\n### 专项检查：{}\n- 期望：{}\n- 验证：{}\n",
        RENDER_UPGRADE_PROMPT,
        engine_render_notes(engine),
        label,
        expected,
        hint
    )
}

/// 给对话 / 原型 / 代码提示词注入渲染与画质要求（仅小游戏；非小游戏返回空串）。
pub fn render_quality_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    let (_, label, _, _) = render_check_def();
    format!(
        "\n\n---\n【小游戏渲染与画质升级（专项检查「{label}」，仅本机）】\n{}\n{}\n硬性要求：改画面 / 加场景时按上面的管线逐项落地（光照、材质、阴影、色调映射、后处理、抗锯齿），统一应用到每个物体并保留玩法；同时控制开销（设备像素比封顶、复用几何体 / 材质、后处理可降级），不要为了画质牺牲可玩性和帧率；本地无 HDRI 文件时用引擎内置环境（如 Three.js RoomEnvironment）或程序生成环境贴图，不引用联网资源。\n",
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
        let three = make_game_dir(&root, "three");
        let block = render_quality_prompt_block(&three);
        assert!(block.contains("渲染与画质升级"), "{}", block);
        assert!(block.contains("ACESFilmicToneMapping"), "{}", block);
        assert!(block.contains("RoomEnvironment"), "{}", block);
        assert!(block.contains("shadowMap"), "{}", block);
        assert!(block.contains("UnrealBloomPass"), "{}", block);
        assert!(block.contains("保留玩法"), "{}", block);
        assert!(block.contains("不引用联网资源"), "{}", block);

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
        let (id, label, expected, hint) = render_check_def();
        assert_eq!(id, "renderQuality");
        assert_eq!(label, "渲染与画质");
        assert!(expected.contains("接触阴影") && hint.contains("帧率"));
        let _ = fs::remove_dir_all(root);
    }
}
