//! 小游戏方向物理规范与真实物理引擎落地核对（2D / 2.5D / 3D）。
//!
//! 解决两类常见问题（「炫酷打斗」试玩复盘）：
//! 1. 方向只靠「往左 / 往右」猜：角色移动不转过身、攻击 / 技能 / 弹道 / 击退 / 刀光方向与朝向脱节；
//! 2. 假物理：手写 `x += speed * dt` + `y -= 10` 的逐帧位移，没有重力 / 初速度 / 碰撞 / 冲量，
//!    跳跃不是抛物线、击退是瞬移、投射物走直线魔法数字。
//!
//! 这里把「真实物理引擎 + 朝向 / 移动轨迹 / 击退 / 弹道方向」做成三件事：
//! 1. 提示词（注入玩法设计卡 / 对话 / 原型 / 代码提示词）；
//! 2. 代码落地静态核对（并入 `game_action_code_check`）；
//! 3. 给 UI / 设计稿的验收说明。

use std::path::Path;

/// 核心物理与方向规范（所有小游戏通用）。
pub const PHYSICS_DIRECTION_PROMPT: &str = "\
【方向物理与真实物理引擎（硬性，2D / 2.5D / 3D 小游戏都要落地）】
1. 真实物理引擎（不许手写假物理）：必须接入成熟的物理引擎 / 引擎内置物理系统，由它负责重力、碰撞、速度积分与冲量，渲染层只同步 transform（位置 / 朝向 / 旋转）：
   - Phaser 3：`this.physics.add.sprite(...)`（Arcade Physics：`body.setGravityY(1800)`、`setVelocityX / setVelocity / setBounce / setDragX / setCollideWorldBounds(true)`）或 `this.matter.add`（Matter 物理）；禁止只写 `player.x += speed * dt` 自己算。
   - Three.js / PixiJS / LayaAir / 原生 Canvas 2D：在本地依赖里引入真实 2D 物理库 `matter-js`（`npm i matter-js`，`Engine.update(engine, dt)` + `Bodies.rectangle / setVelocity / applyForce`）或 `planck.js`（Box2D）；真 3D 场景用 `cannon-es` 或 `@dimforge/rapier3d-compat`（重力、RigidBody、碰撞体、冲量）。
   - Godot 4：使用内置 `CharacterBody2D` / `RigidBody2D` / `StaticBody2D`（`velocity`、`move_and_slide()`、`apply_impulse()`、重力 `ProjectSettings` / `get_gravity()`、`Area2D` 命中判定），不要手写坐标加减绕过物理。
   - 物理步进必须用固定时间步或 `dt` / `delta`（不依赖显示器帧率），帧率变化时速度一致。
2. 朝向（facing）单一来源：角色有唯一 `facing: 1 | -1`（朝右 = 1，朝左 = -1），移动输入 / 最近一次攻击方向更新它；渲染按 facing 水平翻转精灵（Three `mesh.scale.x = facing * w`、Canvas `ctx.scale(facing, 1)`、Phaser `setFlipX(facing < 0)`、Godot `scale.x = facing`、CSS `scaleX(-1)`）；阴影、血条、名字、UI 不跟着翻转。
3. 方向驱动判定与特效（不是只有角色翻面）：攻击 / 技能 / 弹道 / 刀光 / 受击击退都用同一个 facing / 方向向量：
   - 近战命中框在角色朝向一侧：`hitbox.x = x + facing * reach / 2`（或 `attackDir * range`），判定与刀光特效一起镜像；
   - 投射物速度向量：`vx = facing * speed`，需要抛射时受重力 `vy += g * dt`，命中按碰撞 / 距离判定；
   - 击退方向 = 攻击来源方向（远离攻击者）：`knockbackX = dir * force` 并随阻尼衰减，不写死往一个方向；
   - 技能位移 / 位移斩 / 翻滚 / 冲刺都有方向：按 facing 计算起终点或初速度。
4. 移动轨迹用物理量表达（不是瞬移 / 线性硬拉）：
   - 跳跃：给定重力 g（2D 横版约 1800~2600 px/s²）与起跳初速 `v0 = -sqrt(2 * g * jumpHeight)`，空中走抛物线；离开平台边缘同样受重力下落，落地 vy 归零 / 触发落地缓冲；
   - 水平移动：速度 + 加速度 / 减速度（或物理引擎 `setVelocityX` / `applyForce`），松键有阻尼，转身 / 起步 / 停止不生硬；
   - 击退 / 击飞：速度或冲量（`applyImpulse` / `velocity = dir * power`）+ 硬直时间 + 阻尼，不是瞬间位移；
   - 冲刺 / 翻滚 / 位移技能：明确位移曲线（起速 → 峰值 → 减速）与无敌帧，轨迹和落地判定按同一参数；
   - 投射物 / 弹道：速度向量 + 可选重力 + 碰撞 / 射程上限，命中点与特效生成点一致。
5. 设计卡 / 原型要写清：每个动作 / 技能的运动轨迹（起手位置 → 位移方向 / 距离 / 弧线 / 抛物线峰值 → 命中范围 → 收招）、朝向规则、击退方向与力度、重力 / 跳跃参数；原型里可先用关键帧演示轨迹，最终代码必须换成物理引擎驱动。
";

fn engine_physics_note(engine: &str) -> String {
    match engine.trim() {
        "phaser" => "Phaser 落地：用内置 Arcade Physics（this.physics.add.sprite / body.setGravityY / setVelocityX / setVelocity / setBounce / setDragX / setCollideWorldBounds）或 Matter（this.matter.add + Engine）；攻击框用 facing 镜像的 Rectangle / body，投射物用 physics group；不要绕过 physics body 直接改 sprite.x。".to_string(),
        "three" => "Three.js 落地：2D 横版用 matter-js / planck.js 管角色、敌人、地面与投射物（Engine.update(dt) 后把 body.position / angle 同步到 Mesh.position / rotation）；真 3D 场景用 cannon-es 或 @dimforge/rapier3d-compat（重力 + RigidBody + 碰撞体 + applyImpulse）；不要手写 x += speed 与 y -= 10 假物理。".to_string(),
        "pixi" => "PixiJS 落地：npm 安装 matter-js 或 planck.js，ticker 里 Engine.update(engine, dt) 再把 body 位置 / 旋转写到 Sprite；朝向用 sprite.scale.x = facing（或 scale.x 绝对值 × facing）。".to_string(),
        "godot" => "Godot 4 落地：主角 CharacterBody2D（velocity + move_and_slide()），敌人 / 投射物用 RigidBody2D 或 Area2D（apply_impulse / linear_velocity），重力用 ProjectSettings 默认或 get_gravity()；朝向用 scale.x = facing，命中框用 facing 一侧的 CollisionShape2D / Area2D 偏移。".to_string(),
        "laya" => "LayaAir 落地：引入 matter-js / planck.js 驱动物理世界并在每帧同步 sprite.x / y / scaleX；朝向 scaleX = facing。".to_string(),
        _ => "Canvas 2D 落地：引入 matter-js / planck.js（本地依赖），固定步进物理世界后把刚体 x / y 绘制到画布；朝向 ctx.scale(facing, 1)，命中框与弹道按 facing 计算。".to_string(),
    }
}

/// 给玩法设计卡 / 对话 / 原型 / 代码提示词注入方向物理规范（仅小游戏；非小游戏返回空串）。
pub fn physics_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    let engine = crate::generator::normalize_game_engine(&meta.frontend);
    format!(
        "\n\n---\n{}\n\n【本引擎物理落地（{}）】\n{}\n\n【方向物理验收（代码核对会逐项检查）】\n- physicsEngine：源码必须接入真实物理引擎 / 引擎内置物理（见上），不能只有手写 `x += speed * dt` 假位移；\n- facing：有单一 facing 朝向状态，并按朝向翻转角色渲染；\n- directionalHitbox：攻击 / 技能 / 弹道 / 击退按 facing 或方向向量计算，不是固定往右 / 永远向左；\n- trajectoryPhysics：跳跃 / 下落 / 击退 / 投射物用重力、初速度、冲量、阻尼等物理量 + dt 表达；\n- deltaTime：物理 / 运动积分乘 dt / delta（不按帧数硬算）。\n",
        PHYSICS_DIRECTION_PROMPT,
        crate::generator::game_engine_label(engine),
        engine_physics_note(engine),
    )
}

/// 单条物理 / 方向代码核对结果。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsCheck {
    pub id: String,
    pub label: String,
    pub ok: bool,
    pub detail: String,
    pub hint: String,
}

fn has_any(hay: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| hay.contains(k))
}

fn has_physics_engine(lower: &str, engine: &str) -> Option<&'static str> {
    let generic = [
        "matter-js",
        "matter.engine",
        "matter.engine",
        "matter.bodies",
        "matter.add",
        "matter.body",
        "matter.applyforce",
        "matter.setvelocity",
        "planck",
        "rapier",
        "cannon-es",
        "cannon.js",
        "new cannon.",
        "physics.add",
        "this.physics",
        "arcade physics",
        "rigidbody",
        "characterbody",
        "move_and_slide",
        "apply_impulse",
        "applyimpulse",
        "physics body",
        "physicsbody",
    ];
    if has_any(lower, &generic) {
        return Some("已接入物理引擎 / 引擎内置物理系统");
    }
    let _ = engine;
    None
}

/// 方向物理代码核对：物理引擎 / 朝向翻转 / 方向判定 / 轨迹物理量 / dt 步进。
pub fn physics_code_checks(code: &str, engine: &str) -> Vec<PhysicsCheck> {
    let lower = code.to_lowercase();

    // 1) 真实物理引擎
    let engine_hit = has_physics_engine(&lower, engine);
    let physics_ok = engine_hit.is_some();
    let physics_detail = match engine_hit {
        Some(msg) => format!("{}（{}）", msg, engine),
        None => "源码里没有发现真实物理引擎 / 引擎内置物理调用（只看到手写坐标位移）".to_string(),
    };

    // 2) 朝向 facing + 渲染翻转
    let has_facing = lower.contains("facing") || lower.contains("lookdir") || lower.contains("look_dir") || lower.contains("attackdir") || lower.contains("attack_dir");
    let has_flip = has_any(
        &lower,
        &[
            "flipx",
            "setflipx",
            "scale.x = -",
            "scale.x = facing",
            "scale.x = dir",
            "scalex = facing",
            "ctx.scale(",
            "ctx.scale(facing",
            "mesh.scale.x",
            "scale.x = math",
            "scale.x = attack",
            "flip =",
            "flip ?",
        ],
    );
    let facing_ok = has_facing && has_flip;
    let facing_detail = if facing_ok {
        "源码里有 facing / 方向状态，并按朝向翻转角色渲染".to_string()
    } else if !has_facing && !has_flip {
        "源码里没有朝向 facing 状态，也没有按朝向翻转角色 / 精灵的渲染逻辑".to_string()
    } else if !has_facing {
        "源码里有翻转渲染，但没有统一的 facing / 方向状态（攻击、弹道、击退方向容易各算各的）".to_string()
    } else {
        "源码里有 facing 状态，但没有把它用到角色 / 精灵翻转渲染（scaleX / flipX / ctx.scale）".to_string()
    };

    // 3) 方向驱动命中 / 弹道 / 击退
    let dir_token = has_any(&lower, &["facing", "dir *", "* dir", "dirx", "direction", "attackdir", "attack_dir", "lookdir", "knockdir"]);
    let target_token = has_any(
        &lower,
        &[
            "hitbox", "hit_box", "attackbox", "attack_box", "attackrange", "attack_range", "reach", "slashfx", "spawnslashfx",
            "projectile", "bullet", "arrow", "fireball", "knockback", "knock", "击退", "刀光", "弹道",
        ],
    );
    let directional_ok = dir_token && target_token;
    let directional_detail = if directional_ok {
        "攻击 / 技能 / 弹道 / 击退按 facing / 方向向量计算".to_string()
    } else if !target_token {
        "源码里没有找到攻击框 / 弹道 / 击退的命中判定逻辑".to_string()
    } else {
        "源码里有攻击框 / 弹道 / 击退，但没有按 facing / 方向向量计算（可能永远朝一个方向）".to_string()
    };

    // 4) 轨迹物理量：重力 / 初速度 / 冲量 / 阻尼
    let physics_terms = has_any(&lower, &["gravity", "setgravity", "applyforce", "applyforce", "apply_impulse", "applyimpulse", "impulse", "vx", "vy", "velocity", "linear_velocity", "jumpv", "jump_v", "v0", "acceleration", "accel"]);
    let motion_terms = has_any(&lower, &["jump", "跳跃", "fall", "下落", "knockback", "击退", "projectile", "bullet", "arrow", "弹道", "throw", "抛"]);
    let trajectory_ok = physics_terms && motion_terms;
    let trajectory_detail = if trajectory_ok {
        "跳跃 / 下落 / 击退 / 投射物使用重力、初速度、冲量、阻尼等物理量".to_string()
    } else if !motion_terms {
        "源码里没有跳跃 / 下落 / 击退 / 投射物等需要物理轨迹的运动".to_string()
    } else {
        "源码里有跳跃 / 击退 / 投射物，但没有重力 / 初速度 / 冲量等物理量（像逐帧位移硬拉或瞬移）".to_string()
    };

    // 5) dt 步进
    let dt_ok = has_any(&lower, &["deltatime", "deltatime", "delta_time", "const dt", "let dt", " dt", "dt =", "dt,", "dt)", "delta)", "delta:", "fixed_step", "physics_process(delta"]);
    let dt_detail = if dt_ok {
        "运动 / 物理步进使用 dt / delta（不按帧数硬算）".to_string()
    } else {
        "源码里没有看到 dt / delta 时间步进（按帧数硬算，帧率变化时速度会变）".to_string()
    };

    vec![
        PhysicsCheck {
            id: "physicsEngine".into(),
            label: "真实物理引擎".into(),
            ok: physics_ok,
            detail: physics_detail,
            hint: format!("按本引擎接入真实物理引擎（{}）；由物理世界管重力、碰撞、速度与冲量，渲染层只同步位置 / 朝向。", engine_physics_note(engine).chars().take(120).collect::<String>()),
        },
        PhysicsCheck {
            id: "facing".into(),
            label: "朝向 facing 与渲染翻转".into(),
            ok: facing_ok,
            detail: facing_detail,
            hint: "维护唯一 facing: 1 | -1，移动输入 / 最近攻击方向更新它；角色渲染按 facing 翻转（scale.x / flipX / ctx.scale），阴影 / 血条不翻转。".into(),
        },
        PhysicsCheck {
            id: "directionalHitbox".into(),
            label: "攻击 / 弹道 / 击退方向".into(),
            ok: directional_ok,
            detail: directional_detail,
            hint: "近战命中框、刀光特效、投射物速度、击退方向都用同一个 facing / 方向向量：x + facing * reach、vx = facing * speed、击退远离攻击者。".into(),
        },
        PhysicsCheck {
            id: "trajectoryPhysics".into(),
            label: "移动轨迹物理量".into(),
            ok: trajectory_ok,
            detail: trajectory_detail,
            hint: "跳跃 / 下落用重力 g + 起跳初速形成抛物线；击退 / 击飞用冲量或速度 + 阻尼；投射物用速度向量（可选重力）；不要瞬移或每帧固定加减。".into(),
        },
        PhysicsCheck {
            id: "deltaTime".into(),
            label: "dt 时间步进".into(),
            ok: dt_ok,
            detail: dt_detail,
            hint: "所有运动 / 物理积分乘 dt / delta（物理引擎用固定步长），保证不同帧率下速度一致。".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physics_prompt_mentions_real_engines_and_direction_rules() {
        let root = std::env::temp_dir().join(format!("forge-physics-prompt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join(".forge")).unwrap();
        std::fs::write(root.join(".forge/project.json"), r#"{"name":"p","kind":"minigame","frontend":"phaser"}"#).unwrap();
        let block = physics_prompt_block(&root);
        for want in ["真实物理引擎", "this.physics.add", "matter-js", "facing", "跳跃", "击退", "dt", "physicsEngine"] {
            assert!(block.contains(want), "缺少 {}：{}", want, block);
        }
        // 非小游戏不注入
        let pc = root.join("pc");
        std::fs::create_dir_all(pc.join(".forge")).unwrap();
        std::fs::write(pc.join(".forge/project.json"), r#"{"name":"pc","kind":"web","frontend":"three"}"#).unwrap();
        assert!(physics_prompt_block(&pc).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn physics_code_checks_flag_manual_movement_and_pass_real_physics() {
        let bad = "function update(dt){ player.x += 120 * dt; if (jump) player.y -= 10; if (attack) spawnSlashFx(player.x + 60, player.y); }";
        let bad_checks = physics_code_checks(bad, "three");
        let bad_map: std::collections::HashMap<_, _> = bad_checks.iter().map(|c| (c.id.as_str(), c.ok)).collect();
        assert_eq!(bad_map.get("physicsEngine"), Some(&false));
        assert_eq!(bad_map.get("facing"), Some(&false));
        assert_eq!(bad_map.get("directionalHitbox"), Some(&false));
        assert_eq!(bad_map.get("trajectoryPhysics"), Some(&false));

        let good = r#"
import Matter from 'matter-js';
const engine = Matter.Engine.create();
const gravity = 2200;
let facing = 1;
function update(dt) {
  const delta = dt / 1000;
  Matter.Engine.update(engine, dt);
  facing = input.left ? -1 : input.right ? 1 : facing;
  hero.scale.x = facing;
  if (jump && onGround) { vy = -Math.sqrt(2 * gravity * jumpHeight); onGround = false; }
  vy += gravity * delta;
  if (attack) { const hitbox = { x: hero.x + facing * reach, w: 70 }; spawnSlashFx(hero.x + facing * 60, hero.y, facing); }
  if (shot) { spawnProjectile({ vx: facing * 520, vy: 0 }); }
  // knockback: 受击方向远离攻击者
  victim.velocity.x = dir * knockbackPower;
}
"#;
        let good_checks = physics_code_checks(good, "three");
        for c in &good_checks {
            assert!(c.ok, "{} 应通过：{}", c.id, c.detail);
        }
    }
}
