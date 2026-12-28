//! 小游戏技能机制与英雄动作（技能 = 英雄动作关键帧 + 独立特效层 + 命中反馈，不是整张精灵图贴图）。
//!
//! 调研来源（find-skills 找的公开技能文档）：
//! - scenario-sprite-animation：精灵图要有明确网格（行列 / 帧数 / 固定格）、无文字水印、单帧可切，单动作一张表；
//! - game-character-sprites：固定帧尺寸、逐动作条带、动作单独生成与 QA；
//! - meowa game-assets（frame-animation / game-integration / vfx）：
//!   动作元数据（anchor / 关键帧 / 攻击距离 / 事件帧）、状态机（锁定 / 输入缓冲 / 取消窗口）、
//!   命中反馈（hitstop / 受击闪白 / 屏幕震动 / 命中火花 / 击退）、
//!   VFX 归属拆分（贴身的火花 / 发光可烘焙进角色帧；大面积冲击波 / 剑气 / 地面波用独立 VFX 精灵由代码控制位置 / 缩放 / 淡出）；
//! - twglhk skill-design / fx-craft：技能是「停止普攻、做一件标志性的事」，前摇 → 命中 → 收招分段，画面与音效同帧命中。

use std::path::{Path, PathBuf};

/// 技能机制通用说明（供提示词与设计卡复用）。
pub const SKILL_MECHANISM_PROMPT: &str = "技能不是一张铺满屏幕的贴图，而是「英雄动作关键帧 + 独立特效层 + 命中反馈」的组合：角色切到技能动作（精灵图逐帧或骨骼 clip，按时间轴分 前摇 → 命中 → 收招 三段，命中帧单独标出），命中瞬间在命中点生成独立特效并按 Forge【战斗打击感 6 层规范】在同一命中处理里依次触发：01 顿帧（hitstop）→ 02 震屏 → 03 受击闪白 → 04 击退 + 形变 → 05 粒子 + 跳字（伤害飘字）→ 06 分层音效，并锁定该帧触发伤害判定；技能期间锁定移动输入，收招后可衔接取消 / 连招。精灵图必须按固定网格（行列 × 帧）单帧裁切使用，严禁把整张精灵图放大当技能底图或全屏特效。";

/// 专项检查定义（id, 名称, 期望, 验证建议）。
pub const SKILL_CHECK_DEF: (&str, &str, &str, &str) = (
    "skillMechanism",
    "技能机制与英雄动作",
    "每个技能由英雄动作（精灵图逐帧或骨骼动画）按 前摇 → 命中 → 收招 分段驱动，命中帧触发独立特效层与伤害判定；精灵图按固定网格单帧裁切，整张精灵图不能当技能 / 特效底图；技能期间锁定输入、收招可衔接连招，命中帧有 hitstop / 闪烁 / 震动 / 飘字等反馈。",
    "逐帧检查技能演出：英雄是否实际播放技能动作（不是静图 / 整表拉伸）、命中帧是否与特效 / 伤害 / 音效同帧、特效是否独立分层（而非整张精灵图铺满）、技能结束后能否正常回到待机 / 连招。",
);

/// 玩法设计卡里的「技能机制与英雄动作」Markdown 段落（自动注入）。
pub fn skill_markdown_block(engine: &str) -> String {
    let (_, label, expected, hint) = SKILL_CHECK_DEF;
    let engine_note = match engine.trim() {
        "three" => "Three.js（3D）落地要点：角色用 GLB 动画（`AnimationMixer` + `clipAction`，按 `attack / slash / skill` clip 名前查找）或精灵图帧序列；技能分段用 `mixer` 的 `crossFadeTo` 或在 `update` 里按 clip 时间判断命中帧（`clip.duration * 0.35~0.5`），命中帧调用 `applySkillDamage()` 并生成独立特效（`Mesh`/`Sprite` + 代码粒子 + 短暂 `hitstop` + 相机震动）；大面积刀光 / 冲击波用独立特效模型或贴图由代码控制位置 / 缩放 / 淡出，不要把角色动作表贴满全屏。",
        _ => "2D 引擎（Phaser / PixiJS / 原生 Canvas）落地要点：角色用精灵图帧序列或骨骼（Spine / DragonBones / 代码骨骼）；技能分 前摇 → 命中 → 收招 三帧区间（`frames: attack 4-7` 等），命中帧回调里生成独立特效（Additive 精灵 / 粒子 / 刀光弧线 / 冲击波），加 `hitstop` 冻结 60~120ms、目标闪烁、相机震动、伤害飘字；角色精灵用 `setFrame` / 帧矩形从固定网格里取单帧，禁止用整张精灵图当背景或全屏特效。",
    };
    format!(
        "## 9. 技能机制与英雄动作（自动注入）\n{}\n### 落地要点（按当前引擎）\n{}\n### 专项检查：{}\n- 期望：{}\n- 验证：{}\n\n## 10. 角色 / 怪物动作姿态规范（自动注入）\n{}\n\n{}",
        SKILL_MECHANISM_PROMPT, engine_note, label, expected, hint, crate::game_pose::CHARACTER_ACTION_POSES_PROMPT,
        crate::combat_feel::design_card_block(engine)
    )
}

/// 给对话 / 原型 / 代码提示词注入技能机制要求（仅小游戏；非小游戏返回空串）。
pub fn skill_mechanism_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    let (_, label, _, _) = SKILL_CHECK_DEF;
    format!(
        "\n\n---\n【小游戏技能机制与英雄动作（专项检查「{label}」，仅本机）】\n{}\n{}\n硬性要求：技能 / 劈砍必须由英雄动作关键帧驱动（精灵图按固定网格逐帧取单帧，或骨骼 clip 播放），并按 前摇 → 命中 → 收招 分段；命中帧同帧触发伤害判定、独立特效层（刀光 / 冲击波 / 粒子）与音效，配 hitstop / 受击闪烁 / 屏幕震动 / 伤害飘字；不要用整张精灵图铺满当技能特效或背景，也不要用静态图代替动作；精灵图不能带文字 / 水印，格子要等宽等高、动作连续。\n原型 / 设计稿硬性要求：必须写清人物设定（主角与敌人的外观、体型、配色、武器）、每个英雄技能的运动轨迹（起手 → 位移方向 / 距离或弧线 / 弹道 → 命中判定范围与帧 → 收招，含大致坐标与时长）以及对应的特效提示词（形状、颜色、层数、时长、是否发光），并展示命中与受击反馈；原型与最终代码要共用同一套人物 / 技能 / 特效设定。\n{}\n{}\n\n{}\n{}",
        SKILL_MECHANISM_PROMPT,
        engine_note(engine),
        RUNTIME_CODE_REQUIREMENTS,
        crate::game_pose::CHARACTER_ACTION_POSES_PROMPT,
        crate::game_pose::genre_action_prompt_block(project_dir),
        label = label,
    )
}

fn engine_note(engine: &str) -> String {
    match engine.trim() {
        "three" => "Three.js 落地：GLB 动画 clip（attack / slash / skill）+ AnimationMixer，命中帧由 clip 时间换算，特效用独立 Mesh / Sprite / 粒子并叠加 hitstop 与相机震动；本地无 HDRI 或动画素材时用代码骨骼 / 帧序列兜底，不引用联网资源。".to_string(),
        _ => "2D 引擎落地：精灵图帧区间（如 attack 4-7）+ 命中帧回调 + 独立特效层（Additive 刀光 / 粒子 / 冲击波）+ hitstop / 闪烁 / 震动 / 飘字；禁用整张精灵图做全屏背景。".to_string(),
    }
}

/// 检查设计稿 / 原型里是否把已确认的精灵图 / 骨骼动画整张当技能或全屏特效底图。
/// 只做保守的静态扫描：命中「背景里引用了动画资产 + 尺寸铺满（cover / ≥ 90% / 100%）」才报。
/// 返回问题列表。
pub fn spritesheet_fullbleed_issues(html: &str, anim_file_names: &[String]) -> Vec<String> {
    let mut issues = Vec::new();
    if anim_file_names.is_empty() {
        return issues;
    }
    let lower = html.to_lowercase();
    for name in anim_file_names {
        let n = name.to_lowercase();
        if n.is_empty() || !lower.contains(&n) {
            continue;
        }
        // 逐个出现位置检查它是否处在「铺满」的 background 简写里
        let mut from = 0usize;
        let mut hit = false;
        while let Some(pos) = lower[from..].find(&n) {
            let abs = from + pos;
            from = abs + n.len();
            let line_start = lower[..abs].rfind(';').map(|i| i + 1).unwrap_or(0);
            // 截取 180 字节窗口时按字符边界收口，避免中文 alt / 注释把切片落在多字节字符中间崩溃
            let mut end = (abs + 180).min(lower.len());
            while end < lower.len() && !lower.is_char_boundary(end) {
                end += 1;
            }
            let snippet = &lower[line_start..end];
            let is_bg_url = snippet.contains("url(") || snippet.contains("background");
            if !is_bg_url {
                continue;
            }
            // background 简写里 "/" 后面的尺寸，或 background-size 单独声明
            let full = snippet.contains("/cover")
                || snippet.contains("/100%")
                || snippet.contains("/ 100%")
                || snippet.contains("background-size:cover")
                || snippet.contains("background-size: cover")
                || snippet.contains("background-size:100%")
                || snippet.contains("background-size: 100%")
                || snippet.contains("background-size:90%")
                || snippet.contains("background-size:con");
            if full {
                hit = true;
                break;
            }
            // 百分比尺寸：/NN% 中 90 <= NN <= 130 视为铺满（≈单张全图）；
            // 200% / 300% / 400% / 500% 是精灵图网格取单帧（background-size 放大取格），不算铺满
            for m in snippet.match_indices('/') {
                let rest = &snippet[m.0 + 1..];
                let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(v) = num.parse::<u32>() {
                    if (90..=130).contains(&v) {
                        hit = true;
                        break;
                    }
                }
            }
            if hit {
                break;
            }
        }
        if hit {
            issues.push(format!(
                "设计稿把动画资产「{}」整张铺满当技能 / 全屏特效底图：精灵图 / 骨骼图只能按固定网格单帧裁切给角色动作用（background-position / 帧矩形），技能特效要用独立特效层（刀光 / 冲击波 / 粒子 / 代码绘制），不能整张贴满画面。",
                name
            ));
        }
    }
    issues
}

/// 最终生成代码的硬性落地要求（注入对话 / 复刻 / 原型转代码）。
pub const RUNTIME_CODE_REQUIREMENTS: &str = r#"【最终代码必须体现动作与反馈（逐条做到，缺一不可）】
1. 技能释放（大招 / 主动技能）：英雄切到技能动作（从动画资产精灵图按固定网格逐帧播放，或骨骼 clip），按 前摇 → 命中 → 收招 分段；命中帧同时触发：技能特效层（独立刀光弧线 / 冲击波 / 粒子 / 径向光效，可叠加全屏闪白或震屏）、伤害判定、技能音效；技能期间锁定移动输入，收招后回到待机并可取消 / 连招。
2. 普攻 / 劈砍：英雄播放攻击动作帧（attack / slash 精灵图网格逐帧或骨骼 clip），命中帧在命中点生成刀光 / 斩击特效并播放命中音效，配 hitstop 与伤害飘字。
3. 怪物受击：怪物播放受击动作（hurt / 受击帧或骨骼 clip），叠加受击闪白（tint / 透明度闪一下）、受击火花特效与受击音效；被击杀时播放死亡动作与消散特效。
4. 音效：技能 / 攻击 / 命中 / 受击 / 死亡 / UI 点击都要有音效（优先用资产库已确认的音效文件，缺失时用 WebAudio 合成短音兜底，加载失败静音不报错）。
5. 命中反馈（战斗打击感 6 层规范 · 涉及战斗时全部落地，缺一层不算完成）：在同一个命中处理函数里按顺序触发——① 顿帧 hitstop（0.05~0.2s，普攻 0.1s，真实时间恢复、time_scale 复原，输入 / UI 不卡）；② 震屏（trauma 累加 clamp 1 + 按 dt 衰减 + trauma² 幅度，轻击微颤、重击猛震）；③ 受击闪白（受击者变白 0.1~0.12s，保留 alpha 轮廓，闪完恢复原色）；④ 击退 + 形变（沿命中方向 velocity = dir * 700 / 冲量 + 阻尼，scale 先压扁拉伸再弹性回弹）；⑤ 粒子 + 跳字（命中点一次性火花 + 冲击波 + 伤害数字，暴击更大更黄）与分数 / 怒气变化；⑥ 分层音效（低频重击 Thump + 中频碎裂 Crack + 高频风声 Swish 三层同时播，pitch 随机 0.9~1.1）。
6. 资源落地：把资产库已确认的动画 / 特效 / 界面 / 音效图片复制到游戏运行目录（如 frontend/public/assets/），源码里真实加载（TextureLoader / Image / Audio / 帧矩形），加载失败回退代码绘制占位，不能只在注释或代码里写名字而没有实际播放。
7. 画面清晰度：素材按原图 / 原分辨率加载（1024 源图显示 ≤ 420 CSS px），禁止先把立绘 / 帧缩到 ≤256px 离屏 canvas 再放大；Canvas / WebGL 按 devicePixelRatio 建画布（封顶 2），drawImage 用原图 + imageSmoothingQuality='high'，WebGL 贴图开 mipmap 与 anisotropy 4~8；CSS 不放大位图。
8. 2D 画面不套 3D 电影后处理：2D 立绘 / 精灵 / HUD 用原色直出（MeshBasicMaterial / Sprite / Canvas2D / Phaser Sprite），不要 HDRI / PBR 法线材质 / ACESFilmic 色调映射 / 全屏 UnrealBloomPass / 景深 / 雾；用 Three.js 画 2D 时 renderer.toneMapping = NoToneMapping、不开 EffectComposer；辉光只做命中帧短时小范围粒子。
9. 背景整张清晰：场景图按 16:9 单张等比 cover 铺满战斗区（可以有 1~2 层远景视差），不要拉伸成宽幅平面、不要 background-repeat / repeat-x 平铺、不要用 3D 柱子把同一张场景切成重复面板；背景适度压暗降饱和，保证角色与特效对比清楚。
10. 角色去贴纸感：角色 / 怪物 / 道具 / 特效用透明底 PNG 素材（资产 `file` 或 `cutout` 透明版本）按正常 alpha 直接叠加；禁止用 radial-gradient 遮罩 + AdditiveBlending / mix-blend-mode: screen / multiply 把带白 / 灰 / 黑底的整张立绘叠亮或硬盖；主角立绘 / 劈砍 / 技能帧必须是同一角色；每个普通怪与精英怪都要真实绘制可见立绘（不能只剩名字和血条）；脚底加半透明椭圆接触阴影并站在同一地面线；待机有轻微呼吸 / 浮动，动作状态切帧。
11. 精灵图切帧按资产库实测网格：读取每个动画资产的 demoRows × demoCols（测得的行列数，如 2×6 / 1×9）或 frameWidth / frameHeight 建立帧矩形，每个动作独立帧表；禁止所有动作硬编码 5×5 猜测，否则会错格 / 空帧 / 敌人立绘消失。
12. 透明底与环境融合：角色 / 怪物 / 道具 / 特效只加载透明底 PNG（不要整张带白 / 灰底的贴图进画面）；每个角色 / 怪物脚底加半透明椭圆接触阴影（落在同一地面线、z-index 在角色下方）+ 柔和投影（drop-shadow / 阴影节点），角色受光方向与环境一致，不能出现白色 / 灰色矩形块。
13. 动作状态机与姿态：角色 / 怪物至少具备 待机 idle / 移动 walk・run / 跳跃 jump / 攻击 attack・slash / 技能 skill・ult / 受击 hurt / 死亡 death / 闪避 dodge 中的核心状态（按玩法取舍：横版动作至少覆盖待机、移动、攻击、受击、死亡；其它类型按类型动作清单——射击 aim/shoot/reload、跑酷 run/jump/slide、塔防 enemy walk/hurt/death + tower fire/upgrade、消除 clear/spawn、经营 work/interact，不硬塞与玩法无关的动作）；按姿态规范切帧（待机小幅呼吸；走路接触→下沉→过渡→上升；奔跑前倾 + 腾空帧；攻击前摇 → 命中帧 → 收招；技能起手蓄力 → 释放 → 收招；受击后仰回弹；死亡倒下停留）；攻击 / 技能期间锁定移动输入、可缓冲下一输入 / 收招后可取消连招；命中 / 发射事件绑定命中帧（hitframe / eventframe），不按动画起始时间硬算；角色按脚底锚点定位、朝目标水平翻转围绕锚点。
14. 方向物理与真实物理引擎：接入真实物理引擎或引擎内置物理（Phaser Arcade/Matter、matter-js/planck.js/rapier/cannon-es、Godot CharacterBody2D/RigidBody2D 等）负责重力、碰撞、速度与冲量；维护唯一 facing 朝向并翻转角色渲染；攻击命中框 / 刀光 / 投射物速度 / 击退方向都按 facing 或方向向量计算；跳跃 / 下落 / 击退 / 弹道用重力、初速度、冲量、阻尼 + dt 表达，不手写假物理、不瞬移。
代码里必须出现：加载精灵图并按实测网格切帧（或骨骼 clip）播放英雄技能动作、独立特效层绘制、怪物受击动作切换、音效播放、hitstop / 闪白 / 震动反馈、角色脚底接触阴影与原图分辨率加载；不能只有静态站姿、纯 CSS 贴图或 3D 电影后处理洗糊的 2D 画面。"#;

/// 代码动作落地核对：逐项检查前端源码是否真实加载动画资产并在代码里体现技能动作 / 特效 / 受击 / 音效。
/// 只读本机项目源码，不联网、不改文件。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CodeActionCheck {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: String,
    pub hint: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CodeActionReport {
    pub ok: bool,
    pub checks: Vec<CodeActionCheck>,
    pub missing: Vec<String>,
    pub scanned_files: usize,
    pub summary: String,
    pub checked_at: String,
}

pub(crate) fn collect_code_text(project_dir: &Path) -> (String, usize) {
    let mut out = String::new();
    let mut files = 0usize;
    let roots = ["frontend/src", "src", "frontend/public/assets", "frontend"];
    let mut seen = std::collections::HashSet::new();
    let exts = ["ts", "tsx", "js", "jsx", "mjs", "vue", "svelte", "gd", "cs", "lua", "json"];
    fn walk(dir: &Path, depth: usize, exts: &[&str], seen: &mut std::collections::HashSet<PathBuf>, out: &mut String, files: &mut usize) {
        if depth > 4 || *files >= 120 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with('.') || name == "node_modules" || name == "dist" || name == "build" || name == "target" {
                continue;
            }
            if p.is_dir() {
                walk(&p, depth + 1, exts, seen, out, files);
                continue;
            }
            let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
            if !exts.contains(&ext.as_str()) {
                continue;
            }
            let canon = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if !seen.insert(canon) {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&p) {
                let clipped: String = text.chars().take(80_000).collect();
                out.push_str(&clipped);
                out.push('\n');
                *files += 1;
            }
        }
    }
    for r in roots {
        walk(&project_dir.join(r), 0, &exts, &mut seen, &mut out, &mut files);
    }
    (out, files)
}

fn code_mentions(text: &str, keys: &[&str]) -> bool {
    let lower = text.to_lowercase();
    keys.iter().any(|k| lower.contains(&k.to_lowercase()))
}

/// 扫描前端源码，核对技能动作 / 特效 / 受击 / 音效是否真正落到代码里。
pub fn code_action_report(project_dir: &Path) -> CodeActionReport {
    let (code, files) = collect_code_text(project_dir);
    let lower = code.to_lowercase();
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    let lib = crate::game_asset_library::library_state(project_dir).ok();
    let assets = lib.as_ref().map(|s| s.assets.clone()).unwrap_or_default();
    let anims: Vec<_> = assets.iter().filter(|a| a.category == "animation" && a.confirmed && !a.stale).collect();
    let audio_assets: Vec<_> = assets.iter().filter(|a| a.category == "audio" && a.confirmed && !a.stale).collect();

    // 1) 动画资产是否在源码里被真实引用（按文件主名或扩展名路径，允许被复制到 assets/ 下后改名）
    let anim_names: Vec<String> = anims
        .iter()
        .map(|a| {
            a.file
                .replace('\\', "/")
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .filter(|n| !n.is_empty())
        .collect();
    let mut missing_anim_names: Vec<String> = Vec::new();
    for a in &anims {
        let name = a.file.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
        let hit = lower.contains(&name.to_lowercase()) || lower.contains(&format!("{}.", stem.to_lowercase()));
        if !hit {
            missing_anim_names.push(name);
        }
    }
    let asset_ref_ok = anims.is_empty() || missing_anim_names.is_empty();
    let asset_ref_detail = if anims.is_empty() {
        "资产库里没有已确认的动画资产（可跳过；未确认动画时建议先到「资产」页确认动作资产）".to_string()
    } else if asset_ref_ok {
        format!("已确认的 {} 个动画资产都在前端源码里被引用了", anims.len())
    } else {
        format!("以下已确认动画资产没有出现在前端源码里：{}", missing_anim_names.join("、"))
    };

    // 2) 英雄技能 / 攻击动作：网格切帧 / 帧矩形 / mixin / AnimatedSprite / AnimationMixer / 骨骼
    let hero_action_keys: &[&str] = match engine {
        "three" => &["animatedmixer", "clipaction", "gltf", "animationclip", "mixer", "play('", "play(\"", "skill", "attack", "slash"],
        "pixi" => &["animatedsprite", "rectangle(", "texture(", "spritesheet", "setframe", "frame", "skill", "attack"],
        "godot" => &["animatedsprite2d", "spriteframes", "animationplayer", "play(", "frame", "anim"],
        "laya" => &["laya.animation", "animation", "play(", "frame", "loaded"],
        _ => &["anims.create", "playsprite", "spriteframes", "generateframenumbers", "spritesheet", "frame", "skill", "attack"],
    };
    let hero_action_ok = code_mentions(&code, &["skill", "ult", "大招", "技能"])
        && code_mentions(&code, hero_action_keys);
    let hero_action_detail = if hero_action_ok {
        "源码里有技能 / 攻击动作的播放逻辑（帧序列 / 切帧 / 动画播放 / 骨骼 clip）".to_string()
    } else {
        "源码里没有找到技能动作的播放逻辑：需要按精灵图网格逐帧（帧矩形 / AnimatedSprite / setFrame）或骨骼 clip / AnimationMixer 播放英雄技能 / 攻击动作".to_string()
    };

    // 3) 技能 / 攻击特效层
    let fx_ok = code_mentions(&code, &["fx", "effect", "特效", "slash", "trail", "particle", "粒子", "flash", "slashfx", "bloom", "shockwave", "impact"]);
    let fx_detail = if fx_ok {
        "源码里有技能 / 命中特效逻辑（独立特效层：刀光 / 粒子 / 冲击波 / 闪白等）".to_string()
    } else {
        "源码里没有找到独立特效层：命中帧应在命中点生成刀光弧线 / 冲击波 / 粒子 / 闪白等特效".to_string()
    };

    // 4) 怪物受击动作 / 特效
    let hurt_keys = &["hurt", "hit", "受击", "damage", "hitflash", "flash", "knockback", "受击动作", "stun"];
    let hurt_ok = code_mentions(&code, hurt_keys);
    let hurt_detail = if hurt_ok {
        "源码里有怪物受击处理（受击动作 / 闪白 / 击退 / 扣血）".to_string()
    } else {
        "源码里没有找到受击反馈：怪物被命中时要播放受击动作帧并叠加闪白 / 火花 / 击退".to_string()
    };

    // 5) 音效
    let sound_ok = code_mentions(&code, &["audio", "sound", "sfx", "new audiocontext", "oscillator", "playsound", "playsfx", "音效", ".mp3", ".ogg", ".wav"])
        || audio_assets.iter().any(|a| {
            let n = a.file.rsplit('/').next().unwrap_or("").to_lowercase();
            !n.is_empty() && lower.contains(&n)
        });
    let sound_detail = if sound_ok {
        "源码里有音效播放逻辑（资产库音效文件或 WebAudio 合成兜底）".to_string()
    } else {
        "源码里没有找到音效播放：技能 / 攻击命中 / 受击 / 死亡 / 界面点击都需要音效（资产库音效或 WebAudio 合成）".to_string()
    };

    // 6) 命中反馈（hitstop / 震屏 / 飘字）
    let feedback_ok = code_mentions(&code, &["hitstop", "hit_stop", "freeze", "shake", "震动", "震屏", "floating", "popup", "damage", "飘字", "flash"]);
    let feedback_detail = if feedback_ok {
        "源码里有命中反馈（hitstop / 震屏 / 受击闪白 / 伤害飘字 等）".to_string()
    } else {
        "源码里没有找到命中反馈：命中帧需要 hitstop、受击闪烁、屏幕震动或伤害飘字".to_string()
    };

    let mut checks = vec![
        CodeActionCheck {
            id: "assetRef".into(),
            label: "动画资产已接入源码".into(),
            ok: asset_ref_ok,
            detail: asset_ref_detail.clone(),
            hint: "把已确认的动画资产复制到运行目录（如 frontend/public/assets/），并在源码里真实加载；不要只在注释里写资产名。".into(),
        },
        CodeActionCheck {
            id: "heroAction".into(),
            label: "英雄技能 / 攻击动作".into(),
            ok: hero_action_ok,
            detail: hero_action_detail.clone(),
            hint: "技能释放时按精灵图网格逐帧（帧矩形 / AnimatedSprite / setFrame）或骨骼 clip / AnimationMixer 播放英雄技能动作，不能静态站姿。".into(),
        },
        CodeActionCheck {
            id: "skillFx".into(),
            label: "技能 / 命中特效层".into(),
            ok: fx_ok,
            detail: fx_detail.clone(),
            hint: "命中帧在命中点生成独立特效层：刀光弧线 / 冲击波 / 粒子 / 闪白，不要整张精灵图铺满。".into(),
        },
        CodeActionCheck {
            id: "monsterHurt".into(),
            label: "怪物受击动作与特效".into(),
            ok: hurt_ok,
            detail: hurt_detail.clone(),
            hint: "怪物被命中时播放受击动作帧并叠加闪白 / 火花 / 击退。".into(),
        },
        CodeActionCheck {
            id: "sfx".into(),
            label: "音效".into(),
            ok: sound_ok,
            detail: sound_detail.clone(),
            hint: "技能 / 攻击命中 / 受击 / 死亡 / 界面点击都要有音效（优先资产库音效文件，缺失用 WebAudio 合成短音兜底）。".into(),
        },
        CodeActionCheck {
            id: "hitFeedback".into(),
            label: "命中反馈".into(),
            ok: feedback_ok,
            detail: feedback_detail.clone(),
            hint: "命中帧触发 hitstop（60~120ms）、受击闪烁、屏幕震动与伤害飘字。".into(),
        },
    ];
    // 7~12) 画面清晰度与去贴纸感（2D 不套 3D 后处理、原图分辨率、背景不拉伸不重复、角色不融边、贴地阴影、按实测网格切帧）
    let mut grids: Vec<(u32, u32)> = Vec::new();
    let mut opaque_assets: Vec<String> = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(project_dir.join(crate::game_asset_library::GAME_ASSET_LIBRARY_REL)) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(list) = v.get("assets").and_then(|a| a.as_array()) {
                for a in list {
                    let cat = a.get("category").and_then(|x| x.as_str()).unwrap_or("");
                    let at = a.get("animType").and_then(|x| x.as_str()).unwrap_or("");
                    let rows = a.get("demoRows").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    let cols = a.get("demoCols").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    if cat == "animation" && at != "video" && rows > 0 && cols > 0 {
                        grids.push((rows, cols));
                    }
                    let confirmed = a.get("confirmed").and_then(|x| x.as_bool()).unwrap_or(false);
                    let stale = a.get("stale").and_then(|x| x.as_bool()).unwrap_or(false);
                    if confirmed && !stale && matches!(cat, "character" | "animation") && at != "video" {
                        let cut = a.get("cutout").and_then(|x| x.as_str()).unwrap_or("");
                        let file = a.get("file").and_then(|x| x.as_str()).unwrap_or("");
                        let effective = if !cut.trim().is_empty() { cut } else { file };
                        if crate::game_visual::image_is_opaque(project_dir, effective) == Some(true) {
                            opaque_assets.push(a.get("name").and_then(|x| x.as_str()).unwrap_or(effective).to_string());
                        }
                    }
                }
            }
        }
    }
    let mode = crate::game_visual::visual_mode(project_dir);
    for vc in crate::game_visual::visual_code_checks(&code, mode, &grids) {
        checks.push(CodeActionCheck {
            id: vc.id,
            label: vc.label,
            ok: vc.ok,
            detail: vc.detail,
            hint: vc.hint,
        });
    }
    // 方向物理与真实物理引擎（物理引擎 / facing 翻转 / 方向判定 / 轨迹物理量 / dt 步进）
    for pc in crate::game_physics::physics_code_checks(&code, engine) {
        checks.push(CodeActionCheck {
            id: pc.id,
            label: pc.label,
            ok: pc.ok,
            detail: pc.detail,
            hint: pc.hint,
        });
    }
    // 13) 角色 / 动作素材透明底（没有透明通道会露出白 / 灰贴图块）
    let transparent_ok = opaque_assets.is_empty();
    checks.push(CodeActionCheck {
        id: "transparentAssets".into(),
        label: "角色素材透明底抠图".into(),
        ok: transparent_ok,
        detail: if transparent_ok {
            "已确认的角色 / 动作素材都是透明底 PNG（或没有可检查的位图）".to_string()
        } else {
            format!(
                "这些角色 / 动作素材没有透明通道（不透明底）：{}；贴进画面会露白 / 灰矩形块，运行「透明底抠图」或重生成",
                opaque_assets.join("、")
            )
        },
        hint: "到「资产」页点「透明底抠图」（或重新生成），角色 / 怪物 / 道具 / 特效统一用透明 PNG；代码里按正常 alpha 叠加并加脚底接触阴影 + 柔和投影。".into(),
    });
    // 14) 角色 / 怪物动作状态机与姿态
    let state_groups: [(&str, &[&str]); 9] = [
        ("idle", &["idle", "待机"]),
        ("move", &["walk", "run", "move", "行走", "奔跑", "移动"]),
        ("jump", &["jump", "跳跃", "起跳"]),
        ("attack", &["attack", "slash", "劈砍", "普攻", "挥砍"]),
        ("skill", &["skill", "ult", "大招", "技能"]),
        ("hurt", &["hurt", "受击", "hitstun", "damage"]),
        ("death", &["dead", "death", "死亡", "倒下"]),
        ("dodge", &["dodge", "闪避", "冲刺", "dash"]),
        ("block", &["block", "格挡", "防御"]),
    ];
    let states_found: Vec<&str> = state_groups
        .iter()
        .filter(|(_, keys)| keys.iter().any(|k| lower.contains(k)))
        .map(|(name, _)| *name)
        .collect();
    let event_bound = code_mentions(
        &code,
        &[
            "hitframe", "hit_frame", "hit delay", "hit_delay", "hitdelay", "eventframe", "event_frame",
            "impactframe", "impact_frame", "onhit", "on hit", "attackframe", "frameindex", "frame_index",
            "命中帧", "事件帧",
        ],
    );
    let genre = crate::game_pose::project_genre(project_dir);
    let battle_like = crate::game_pose::genre_requires_battle_actions(genre);
    let min_states = if battle_like { 4 } else { 2 };
    let pose_ok = if battle_like {
        states_found.len() >= min_states && event_bound
    } else {
        states_found.len() >= min_states
    };
    checks.push(CodeActionCheck {
        id: "actionPoses".into(),
        label: "角色动作状态机与姿态".into(),
        ok: pose_ok,
        detail: if pose_ok {
            format!(
                "源码里有动作状态（{}）{}（类型 {}）",
                states_found.join(" / "),
                if battle_like { "与命中 / 事件帧绑定" } else { "，按类型动作清单落地" },
                genre
            )
        } else if states_found.len() < min_states {
            format!(
                "源码里只找到 {} 个动作状态（{}）：{} 至少覆盖 {} 个核心动作状态并按姿态规范切帧",
                states_found.len(),
                if states_found.is_empty() { "无".to_string() } else { states_found.join(" / ") },
                genre,
                min_states
            )
        } else {
            "源码里没有把命中 / 发射事件绑定到命中帧（hitframe / eventframe / hitDelay 等），按动画起始时间硬算会与动作不同步".to_string()
        },
        hint: "按姿态规范实现状态机：待机呼吸 / 走路交替 / 奔跑前倾腾空 / 跳跃起落 / 攻击前摇→命中→收招 / 技能蓄力→释放→收招 / 受击后仰回弹 / 死亡倒下停留；攻击与技能锁定输入并绑定命中帧事件；角色按脚底锚点定位。".into(),
    });
    // 15) 战斗打击感 6 层规范（涉及战斗的项目逐层核对；非战斗项目不追加）
    let combat_mode = crate::combat_feel::is_combat_project(project_dir) || crate::combat_feel::is_combat_text(&code);
    if combat_mode {
        for cc in crate::combat_feel::code_checks(&code, engine) {
            checks.push(CodeActionCheck {
                id: cc.id,
                label: cc.label,
                ok: cc.ok,
                detail: cc.detail,
                hint: cc.hint,
            });
        }
    }
    let missing: Vec<String> = checks.iter().filter(|c| !c.ok).map(|c| c.label.clone()).collect();
    let ok = missing.is_empty();
    let summary = if files == 0 {
        "还没有找到前端源码文件（frontend/src 或 src 下为空）：先完成一轮对话 / 复刻生成代码后再核对".to_string()
    } else if ok {
        format!(
            "代码落地核对通过（扫描 {} 个文件）：动画资产已接入，技能 / 攻击动作、独立特效、怪物受击、音效与命中反馈都已体现，画面清晰度与角色贴地感也通过检查{}",
            files,
            if combat_mode { "；战斗打击感 6 层规范（顿帧 / 震屏 / 受击闪白 / 击退 + 形变 / 粒子 + 跳字 / 分层音效）全部通过" } else { "" }
        )
    } else {
        format!("代码落地核对发现 {} 项缺失（{}）：请按建议补齐并重新核对", missing.len(), missing.join(" / "))
    };
    CodeActionReport {
        ok,
        checks,
        missing,
        scanned_files: files,
        summary,
        checked_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_game_dir(root: &Path, engine: &str) -> std::path::PathBuf {
        let dir = root.join(format!("skill-{}", engine));
        fs::create_dir_all(dir.join(".forge")).unwrap();
        let meta = serde_json::json!({
            "name": "技能测试",
            "kind": "minigame",
            "frontend": engine,
            "orientation": "landscape",
            "description": "技能机制测试",
        });
        fs::write(
            dir.join(".forge/project.json"),
            serde_json::to_string_pretty(&meta).unwrap(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn skill_prompt_is_minigame_only_and_forbids_sheet_as_vfx() {
        let root = std::env::temp_dir().join(format!("forge-skill-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let three = make_game_dir(&root, "three");
        let block = skill_mechanism_prompt_block(&three);
        assert!(block.contains("技能机制与英雄动作"), "{}", block);
        assert!(block.contains("前摇 → 命中 → 收招"), "{}", block);
        assert!(block.contains("不要用整张精灵图铺满"), "{}", block);
        assert!(block.contains("AnimationMixer"), "{}", block);
        let phaser = make_game_dir(&root, "phaser");
        let block2 = skill_mechanism_prompt_block(&phaser);
        assert!(block2.contains("frame") || block2.contains("帧区间"), "{}", block2);

        let pc = root.join("pc-app");
        fs::create_dir_all(pc.join(".forge")).unwrap();
        fs::write(pc.join(".forge/project.json"), r#"{"name":"pc","kind":"pc"}"#).unwrap();
        assert!(skill_mechanism_prompt_block(&pc).is_empty());

        let md = skill_markdown_block("three");
        assert!(md.contains("## 9. 技能机制与英雄动作"), "{}", md);
        assert!(md.contains("hitstop"), "{}", md);
        let (id, label, expected, hint) = SKILL_CHECK_DEF;
        assert_eq!(id, "skillMechanism");
        assert_eq!(label, "技能机制与英雄动作");
        assert!(expected.contains("前摇") && hint.contains("命中帧"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn code_action_report_flags_missing_and_passes_complete_code() {
        let root = std::env::temp_dir().join(format!("forge-codeact-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("frontend/src")).unwrap();
        fs::create_dir_all(root.join(".forge")).unwrap();
        fs::write(
            root.join(".forge/project.json"),
            r#"{"name":"act","kind":"minigame","frontend":"phaser","orientation":"landscape","description":"动作核对"}"#,
        )
        .unwrap();
        // 资产库：1 个已确认动画 + 1 个已确认音效
        let assets = serde_json::json!([
            {"file":".forge/game-asset-previews/gen-action-skill.png","name":"技能 / 大招动作","category":"animation","animType":"spritesheet","actions":"skill, ult","confirmed":true},
            {"file":".forge/game-asset-previews/gen-action-enemy-attack.png","name":"敌人攻击 / 受击动作","category":"animation","animType":"spritesheet","actions":"attack, hurt","confirmed":true},
            {"file":".forge/game-asset-previews/gen-fx-slash.png","name":"劈砍刀光","category":"animation","animType":"effect","actions":"slash, hit","confirmed":true},
            {"file":".forge/game-asset-previews/gen-audio-sfx.mp3","name":"音效","category":"audio","confirmed":true}
        ]);
        fs::write(
            root.join(".forge/game-asset-library.json"),
            serde_json::json!({"version":1,"style":null,"assets":assets}).to_string(),
        )
        .unwrap();

        // 1) 只有静态站姿 + 没用资产：核对报缺失
        fs::write(
            root.join("frontend/src/main.ts"),
            "const player = { x: 0, y: 0 };\nfunction update() { player.x += 1; }\n",
        )
        .unwrap();
        let r1 = code_action_report(&root);
        assert!(!r1.ok, "{:?}", r1);
        assert!(r1.missing.iter().any(|m| m.contains("动画资产已接入源码")), "{:?}", r1.missing);
        assert!(r1.missing.iter().any(|m| m.contains("英雄技能 / 攻击动作")), "{:?}", r1.missing);
        assert!(r1.missing.iter().any(|m| m.contains("怪物受击")), "{:?}", r1.missing);
        assert!(r1.missing.iter().any(|m| m.contains("音效")), "{:?}", r1.missing);
        assert!(r1.scanned_files >= 1);

        // 2) 完整实现：技能动作帧 + 特效 + 受击动作 + 音效 + hitstop
        fs::write(
            root.join("frontend/src/main.ts"),
            r#"
const SFX = 'assets/gen-audio-sfx.mp3'; const SKILL_SHEET = 'assets/gen-action-skill.png';
const FX_SLASH = 'assets/gen-fx-slash.png'; const ENEMY_HURT = 'assets/gen-action-enemy-attack.png';
const audio = new Audio(SFX);
import Matter from 'matter-js';
const physicsEngine = Matter.Engine.create();
const gravity = 2200;
let facing = 1;
function physicsStep(dt) { const delta = dt / 1000; Matter.Engine.update(physicsEngine, dt); vy += gravity * delta; facing = input.left ? -1 : input.right ? 1 : facing; hero.scale.x = facing; }
function playSkill() {
  playSkillFrame(SKILL_SHEET, 3);          // 英雄技能动作帧（网格单帧）
  spawnSkillFx(FX_SLASH, hero.x + facing * 60); // 独立技能特效层（按 facing 镜像）
  hitstop(90); cameraShake(8);
  spawnHitParticles(hero.x + facing * 60, 18); // 一次性火花粒子 + 冲击波
  for (const e of enemiesInRange(hero.x + facing * 120)) { e.playFrame(ENEMY_HURT); e.flash(); e.knockback(facing * 240); e.scale.set(1.4, 0.6); e.hp -= 40; showFloatingText('-40'); }
  audio.play();                            // 技能音效
}
const hitLayers = { thump: 'low', crack: 'mid', swish: 'high' }; // 低频重击 + 中频碎裂 + 高频风声
function playHitSfx() { for (const k of ['thump', 'crack', 'swish']) { const p = sfx[k]; p.playbackRate = 0.9 + Math.random() * 0.2; p.play(); } }
function jump() { vy = -Math.sqrt(2 * gravity * 120); } // jump 抛物线
function onEnemyHurt(e, dir) { e.hurt = true; e.flash(); e.velocity.x = dir * 220; playSfx('hurt'); } // knockback 方向
function drawShadow(ctx, x, y) { ctx.ellipse(x, y + 96, 48, 9, 0, 0, Math.PI * 2); } // contact shadow
const states = ['idle', 'walk', 'run', 'jump', 'attack', 'slash', 'skill', 'ult', 'hurt', 'dead', 'dodge'];
const HIT_FRAME = 3; // hitframe event binding
"#,
        )
        .unwrap();
        let r2 = code_action_report(&root);
        assert!(r2.ok, "完整实现应全部通过: {:?}", r2.missing);
        assert!(r2.checks.iter().all(|c| c.ok), "{:?}", r2.checks);
    }

    #[test]
    fn runtime_requirements_are_injected_into_skill_prompt_block() {
        let root = std::env::temp_dir().join(format!("forge-skillreq-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join(".forge")).unwrap();
        fs::write(
            root.join(".forge/project.json"),
            r#"{"name":"req","kind":"minigame","frontend":"phaser","orientation":"landscape"}"#,
        )
        .unwrap();
        let block = skill_mechanism_prompt_block(&root);
        for want in ["最终代码必须体现动作与反馈", "技能释放", "怪物受击", "音效", "hitstop", "不能只有静态站姿"] {
            assert!(block.contains(want), "提示词缺少「{}」: {}", want, block);
        }
        assert!(RUNTIME_CODE_REQUIREMENTS.contains("怪物受击"));
        assert!(RUNTIME_CODE_REQUIREMENTS.contains("独立特效"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn fullbleed_spritesheet_usage_is_flagged_but_frame_crop_is_not() {
        let names = vec!["gen-action-skill.png".to_string(), "gen-fx-slash.png".to_string()];
        // 整张铺满（复现炫酷打斗设计稿 .radial 的写法）→ 报错
        let bad = ".ultfx .radial{background:url(../../game-asset-previews/gen-action-skill.png) 50% 50%/118% no-repeat}";
        let issues = spritesheet_fullbleed_issues(bad, &names);
        assert_eq!(issues.len(), 1, "{:?}", issues);
        assert!(issues[0].contains("整张铺满"), "{:?}", issues);
        // cover 也报
        assert_eq!(
            spritesheet_fullbleed_issues(
                ".fx{background:url(gen-fx-slash.png) center/cover no-repeat}",
                &names
            )
            .len(),
            1
        );
        // 单帧裁切（300% 网格取帧）不报；整张图用于普通 <img> 角色展示也不报
        let good = ".hero-ent.ult{background:url(../../game-asset-previews/gen-action-skill.png) 50% 50%/300% no-repeat}";
        assert!(spritesheet_fullbleed_issues(good, &names).is_empty());
        let img = "<img src=\"../../game-asset-previews/gen-action-skill.png\" alt=\"技能动作\">";
        assert!(spritesheet_fullbleed_issues(img, &names).is_empty());
        // 未引用动画资产不报
        assert!(spritesheet_fullbleed_issues(".x{background:url(gen-scene-main.png) center/cover}", &names).is_empty());
    }
}
