# 战斗打击感 6 层规范（Forge 强制规范）

> 来源：抖音 @还没醒er《Godot 打击感怎么做？把这一刀拆成 6 层》（视频逐帧拆解：00 没有打击感 → 01 顿帧 → 02 震屏 → 03 受击闪白 → 04 击退 + 形变 → 05 粒子 + 跳字 → 06 分层音效 → 全部叠加）。Forge 把它固化为**所有涉及战斗的项目与工具的统一规范**。
>
> **适用范围**：任何涉及战斗的项目或工具——小游戏（Phaser / Three.js / PixiJS / LayaAir / Godot 4 / Talos / 原生 Canvas）、抖音兴趣卡小游戏、抖音造世界作品，以及它们的玩法设计卡、对话、原型、UI 设计稿、代码生成、代码修复、代码核对与验收。**只要玩法里存在「攻击 / 受击 / 敌人 / 怪物 / 伤害 / 血量 / 命中 / 击杀 / 战斗 / 打怪 / 射击 / 劈砍 / 技能伤害」中的任意一项，就必须按本规范 6 层全部实现——缺一层不算完成。**
>
> 代码强制入口：`src-tauri/src/combat_feel.rs`（提示词注入 + 战斗识别 + 6 层代码核对）。文档与代码注入共用本文件。

---

## 0. 一句话规范

**一次命中 = 在同一个命中处理函数（`_on_hurtbox_hit` / `take_hit` / `onHit`）里按顺序触发 6 层反馈：**
**01 顿帧 → 02 震屏 → 03 受击闪白 → 04 击退 + 形变 → 05 粒子 + 跳字 → 06 分层音效。**

反例（没有打击感，像砍空气）：

```gdscript
func _on_hurtbox_hit(dir: Vector2, dmg: int) -> void:
    hp -= dmg
    # ……然后就没有然后了
```

正例（6 层效果 = 6 行调用，全部叠加）：

```gdscript
func _on_hurtbox_hit(dir: Vector2, dmg: int) -> void:
    hit_stop(0.1)                         # 01 顿帧
    camera.shake(0.6)                     # 02 震屏
    flash_hit(0.12)                       # 03 受击闪白
    take_hit(dir)                         # 04 击退 + 形变（velocity = dir * 700；scale = (1.4, 0.6) → 弹回）
    spawn_hit_fx(hit_pos, dmg)            # 05 粒子 + 跳字
    play_hit_sfx()                        # 06 分层音效
```

---

## 1. 六层逐项规范

### 01 顿帧（Hit Stop / 命中停顿）
- **目标**：命中瞬间整个游戏「停住」一下——短到看不清，但手一定感觉得到。视频参考：**0.1 秒**。
- **触发时机**：命中帧（攻击判定生效、扣血之前或同一帧）；命中即触发，一次命中一次顿帧。
- **推荐参数**：轻击 `0.04~0.06s`；普攻 `0.08~0.1s`；重击 `0.12~0.15s`；暴击 / 大招 `0.16~0.22s`（≤ 0.25s，否则像卡死）。
- **实现要求**：
  - 冻结游戏世界的时间推进（Godot：`Engine.time_scale = 0.0`；Web / JS：`timeScale = 0` 并让实体更新 `dt *= timeScale`），**用不受时间缩放影响的真实时间 / 独立定时器恢复**（Godot：`get_tree().create_timer(duration, true, false, true)`，第 4 个参数 `ignore_time_scale = true`；JS：`setTimeout` 或 `performance.now()` 累积真实时间）。
  - 顿帧期间 **UI / 输入 / 音频不能卡死**；恢复后 `time_scale` 必须回到 `1.0`（可重入计数，连续命中不叠加成永久冻结）。
  - 不能全局暂停整个引擎循环导致渲染停帧（视频里顿帧期间画面仍在正常渲染、只是游戏时间停住）。
- **Godot 4 参考**：
  ```gdscript
  # hit_stop.gd —— 命中时调用：让整个世界停一下
  func hit_stop(duration: float = 0.1) -> void:
      Engine.time_scale = 0.0
      await get_tree().create_timer(duration, true, false, true).timeout  # 真实时间，忽略 time_scale
      Engine.time_scale = 1.0
  ```
- **验收**：命中有顿帧调用；恢复计时不受 time_scale 影响；`time_scale` 会还原；输入 / UI 仍响应。

### 02 震屏（Screen Shake）
- **目标**：镜头跟着一起疼——轻击微颤、重击猛震。
- **触发时机**：命中帧与顿帧同帧触发（顿帧恢复后画面第一次抖动感最强）。
- **推荐参数**：`trauma` 每次命中累加（如 `shake(0.6)` 用于普攻、`0.3` 轻击、`0.8~1.0` 重击 / 大招），`minf(trauma + amount, 1.0)` 封顶；按 `trauma = maxf(trauma - delta * 1.5, 0.0)` 衰减；偏移幅度用 **平方曲线 `s = trauma * trauma`**（轻击微颤、重击猛震）；偏移 = `Vector2(randf() - 0.5, randf() - 0.5) * 60.0 * s`（±30px 上限）。
- **实现要求**：
  - 相机偏移**叠加**在相机基准位置 / 目标位置上（不要在基准位置上直接改坐标丢失跟随），衰减完回正。
  - 允许连续多次命中累加 `trauma`（不闪跳）；`trauma` 必须 clamp 到 `[0, 1]`。
  - 只抖相机 / 世界层，不抖 UI 与文字（HUD 保持稳定）。
- **Godot 4 参考**：
  ```gdscript
  # camera_shake.gd
  extends Camera2D
  var trauma := 0.0
  func shake(amount := 0.5) -> void:
      trauma = minf(trauma + amount, 1.0)
  func _process(delta: float) -> void:
      trauma = maxf(trauma - delta * 1.5, 0.0)
      var s := trauma * trauma
      offset = Vector2(randf() - 0.5, randf() - 0.5) * 60.0 * s
  ```
- **Web 等价**：维护 `trauma`（`shake(amount)` 累加、每帧 `trauma = max(0, trauma - dt * 1.5)`），渲染时对世界容器 / 相机叠加 `(rand()-0.5) * 60 * trauma²` 的像素偏移（Three：`camera.position` 在基准位置上加偏移；Phaser：`this.cameras.main.setScroll(baseX + ox, baseY + oy)`；Canvas：`ctx.translate(ox, oy)` 后再画世界）。
- **验收**：有 trauma 累加 / 衰减 / 平方曲线 / 随机偏移；连续命中可叠加；HUD 不抖；结束回正。

### 03 受击闪白（Hit Flash）
- **目标**：被打中的那一帧，**受击者整个变白**——只亮 0.1 秒，却是最清楚的「打中了」。
- **触发时机**：命中帧（受击者进入受击状态的同一帧；Miss / 格挡 / 无敌不闪白）。
- **推荐参数**：`flash` 从 `1.0` 起，`0.1~0.12s`（普攻）/ `0.15s`（重击）内 tween 到 `0.0`；只闪受击者本体，**保留 alpha 轮廓**（不要刷成不透明矩形）；不长期改掉材质原色（闪完恢复）。
- **Godot 4 参考**：
  ```glsl
  // hit_flash.gdshader
  shader_type canvas_item;
  uniform float flash : hint_range(0.0, 1.0);
  void fragment() {
      vec4 c = texture(TEXTURE, UV);
      COLOR = vec4(mix(c.rgb, vec3(1.0), flash), c.a);  // 保留 alpha 轮廓
  }
  ```
  ```gdscript
  # enemy.gd —— 受击闪白：只亮 0.12 秒
  create_tween().tween_property(material, "shader_parameter/flash", 0.0, 0.12).from(1.0)
  ```
- **Web 等价**：Canvas 2D 用 `globalCompositeOperation = "source-atop"` 在受击精灵上叠一层白色（按 `flash` 透明度）后恢复；Phaser 用 `setTintFill(0xffffff)` 后延时 `clearTint()`（或用 Flash 特效 / 白色 tint 插值）；Pixi 用 `ColorMatrixFilter` 或 `tint = 0xffffff` + 透明度；Three.js 用材质 emissive / 自定义 shader `mix(color.rgb, vec3(1.0), flash)`（同样保留 alpha）；在 0.1~0.12s 内把 `flash` 从 1 降到 0。可叠加白色轮廓描边但不要遮住整个角色 > 0.2s。
- **验收**：受击者命中帧整只闪白、约 0.1 秒内回落、保留透明轮廓、闪完恢复原色、可连续触发。

### 04 击退 + 形变（Knockback & Squash）
- **目标**：力量必须有去处——先被压扁、再弹回；挨打的东西要「挨得动」。
- **触发时机**：命中帧与扣血同帧；方向 = 命中方向 `dir`（攻击者 → 受击者，远离攻击者）。
- **推荐参数**：
  - 击退：`velocity = dir * 700.0`（普攻 600~700；轻击 350~450；重击 900~1200），带阻尼 / 摩擦衰减（如 `velocity *= exp(-8 * dt)` 或物理引擎 `linearDamping`），**不得瞬移坐标**。
  - 形变（squash & stretch）：受击瞬间 `scale = Vector2(1.4, 0.6)`（沿击退方向拉伸 1.3~1.5、垂直压扁 0.55~0.7），随后用 Tween **弹性 / 回弹** 回 `(1, 1)`（`0.25~0.35s`，`TRANS_BACK` / `TRANS_ELASTIC`，`EASE_OUT`）。
- **实现要求**：
  - 击退方向由命中来源 / 攻击方向 `dir` 决定（与 facing 方向规范一致），不是写死往右。
  - 受击方被击退时撞墙 / 边界要停下（物理碰撞或 clamp），不飞出屏幕。
  - 死亡若用同一 `take_hit`：保留击飞手感，但要处理死亡动画中不再索敌 / 不重复受击（无敌帧）。
  - 重击加强：更高速 + 更夸张压缩 + 更长硬直 / 击飞弧线（受重力影响）。
- **Godot 4 参考**：
  ```gdscript
  # enemy.gd —— 击退 + 形变
  func take_hit(dir: Vector2) -> void:
      velocity = dir * 700.0                 # 击退：沿命中方向给速度
      scale = Vector2(1.4, 0.6)              # 先压扁（沿水平方向拉长、垂直压扁）
      var tw := create_tween()
      tw.tween_property(self, "scale", Vector2.ONE, 0.28).set_trans(Tween.TRANS_BACK).set_ease(Tween.EASE_OUT)
  ```
- **Web 等价**：受击时 `vx = dir.x * 700`（matter / planck / Phaser body `setVelocityX` 或 `applyImpulse`），每帧阻尼衰减；`sprite.scale.set(1.4, 0.6)`（或 `scaleX/scaleY`）然后 tween / 缓动 0.28s 回 `(1, 1)`（Three：`mesh.scale.set(...)`；Canvas：`ctx.scale(1.4 * sx, 0.6 * sy)` 插值）。
- **验收**：沿命中方向击退（不是瞬移、不是写死方向）；受击瞬间压扁再回弹；重击更强；连续受击不叠加形变到失控。

### 05 粒子 + 跳字（Particles & Numbers）
- **目标**：把能量炸出来——**火花 + 冲击波 + 伤害数字**，眼睛才有落点。
- **触发时机**：命中帧、在命中点（hit_pos）生成，与顿帧 / 闪白同帧。
- **推荐参数**：
  - 火花粒子：一次性 `one_shot`（`emitting = true`，`one_shot = true`），在命中点爆发 12~30 粒，短寿命 `0.25~0.45s`，颜色取武器 / 克制色（默认暖橙 + 白），带重力或径向扩散，粒子上限避免刷屏（`amount` 不要 > 60 / 次）。
  - 冲击波环：命中点扩散一个快速放大 + 淡出的白 / 黄色圆环（`0.15~0.25s`），重击更大。
  - 伤害数字：命中点上方弹出（如 `pos + Vector2(0, -80)`），`str(dmg)`；暴击 / 弱点显示 **CRITICAL** 更大更黄（如字号 ×1.4、金色）；向上飘 + 淡出 `0.6~0.9s` 后自动销毁（对象池 / 队列，别泄漏节点）。
- **Godot 4 参考**：
  ```gdscript
  # hit_fx.gd
  @export var sparks: PackedScene      # GPUParticles2D（one_shot）
  @export var dmg_label: PackedScene   # 伤害数字（Label / 精灵字）
  func spawn_hit_fx(pos: Vector2, dmg: int) -> void:
      var fx := sparks.instantiate()
      fx.global_position = pos
      fx.emitting = true               # one_shot
      add_sibling(fx)
      var num := dmg_label.instantiate()
      num.text = str(dmg)
      num.global_position = pos + Vector2(0, -80)
      add_sibling(num)
  ```
- **Web 等价**：Canvas 2D 用代码粒子数组（位置 / 寿命 / 速度 / 颜色）在命中点 `spawnBurst(pos, 18)` + 一个扩散圆环（半径与透明度按时间插值）+ 伤害数字对象（`y` 上飘、`alpha` 淡出）；Phaser 用 `this.add.particles(x, y, texture, { speed, lifespan, quantity, emitting: false }).explode(18)` + `this.add.text(...)` tween 上飘淡出；Three 用 `THREE.Points` / 小 Sprite 粒子 + HTML 浮字或 Sprite 数字。
- **验收**：命中点出现一次性火花 + 冲击波 / 闪光；伤害数字从命中点上方弹出并消失；暴击区分样式；无粒子 / 数字堆积泄漏。

### 06 分层音效（Layered SFX）
- **目标**：打击感**一半在耳朵里**——**低频重击 + 中频碎裂 + 高频风声**，三层叠成一声。
- **触发时机**：命中帧与画面反馈同时（同一帧，延迟越短越像打中）。
- **推荐参数**：
  - 三层同时播：**低频重击**（`thump`，重、闷、50~120Hz 感）、**中频碎裂**（`crack`，清脆裂开）、**高频风声**（`swish`，快速划过 `hp` 扫频 / 风噪）；三层同时触发叠成一个短促重击声。
  - 每层每次随机音高 `pitch_scale = randf_range(0.9, 1.1)`（Web：`playbackRate.value` / `detune`），避免连打机械重复；音量按档位分层（轻击可略低高频、重击加低频）。
  - 用**可叠放的音源**（多个 AudioStreamPlayer / WebAudio 每次新建节点或播放器池），连续命中不能互相打断；受击 / 击杀 / 暴击可叠加额外层。
- **Godot 4 参考**：
  ```gdscript
  # hit_sfx.gd
  @onready var thump: AudioStreamPlayer2D = $Thump  # 低频
  @onready var crack: AudioStreamPlayer2D = $Crack  # 中频
  @onready var swish: AudioStreamPlayer2D = $Swish  # 高频
  func play_hit() -> void:
      for p in [thump, crack, swish]:
          p.pitch_scale = randf_range(0.9, 1.1)     # 每次略不同
          p.play()
  ```
- **Web 等价**：WebAudio 三层：Oscillator（正弦 80~140Hz，快速指数衰减）作低频 thump；带通 / 高通噪声音爆（`0.03~0.08s` 指数衰减）作中频 crack；高通噪声 + 快扫频 / 短白噪作高频 swish；每层 `detune` / 回放速率随机 ±10%，`gain` 包络同时起音；或用资产库 3 个独立音效（低频 / 碎裂 / 风声）分别用 3 个 `Audio` / `Phaser.Sound` 同时 `play()` 并随机 `rate = 0.9~1.1`（不可只放一个单声道「打击.wav」）。
- **验收**：每一下命中同时播放低 / 中 / 高至少三层；每次音高有随机变化；连打不吞音、不打断；静音 / 缺失时静默降级不报错。

---

## 2. 分级参数建议（轻 / 重有层次）

| 档位 | 顿帧 hitstop | 震屏 trauma | 闪白 | 击退速度 | 形变 scale | 粒子 | 分层音效 |
|---|---|---|---|---|---|---|---|
| 轻击 | 0.04–0.06s | 0.25–0.35 | 0.08–0.1s | 350–450 | (1.15, 0.88) | 10–14 粒 | 三层，高频为主 |
| 普攻 | 0.08–0.1s | 0.45–0.6 | 0.1–0.12s | 600–700 | (1.4, 0.6) | 16–24 粒 | 三层均衡 |
| 重击 | 0.12–0.15s | 0.7–0.8 | 0.12–0.15s | 900–1100 | (1.5, 0.55) | 24–36 粒 + 冲击波 | 三层偏重低频 |
| 暴击 / 大招 | 0.16–0.22s | 0.9–1.0 | 0.15–0.2s + 全屏短闪 | 1200+ / 击飞 | (1.6, 0.5) | 36–48 粒 + 大冲击波 | 最重 + 延长低频 |

> 数值按玩法手感微调，但 6 层缺一不可，且每层参数必须写进玩法设计卡 / 数值卡（便于核对与调整）。

---

## 3. 引擎落地速查

| 引擎 | 01 顿帧 | 02 震屏 | 03 闪白 | 04 击退 + 形变 | 05 粒子 + 跳字 | 06 分层音效 |
|---|---|---|---|---|---|---|
| Godot 4 | `Engine.time_scale = 0` + 忽略缩放的 timer 恢复 | `Camera2D.offset` + trauma² | `canvas_item` shader `mix(rgb, 1, flash)` + tween | `velocity = dir * 700` + `scale` tween 弹回 | `GPUParticles2D`(one_shot) + 数字 Label | 3×`AudioStreamPlayer2D` + `pitch_scale` 随机 |
| Phaser 3 | 自定义 `timeScale` 乘到 `delta` / 暂停物理，`setTimeout` 恢复 | `this.cameras.main.setScroll(base + offset)` + trauma² | `setTintFill(0xffffff)` / Flash 后恢复 | physics body `setVelocity`/`applyImpulse` + `setScale` tween | `this.add.particles(...).explode()` + `add.text` tween | 3 个 Sound 同时 `play()` + `rate` 随机 |
| Three.js / PixiJS / Canvas | 全局 `timeScale` 冻结实体 dt，真实时间计时恢复 | 相机 / 世界容器偏移 + trauma² | 材质 / Sprite 闪白（保 alpha）或 shader mix | matter/planck 冲量 / 速度 + 阻尼 + scale 缓动 | Points / 代码粒子 + 浮字 + 冲击波 | WebAudio 三层（低频振荡 + 噪声裂 + 风声）或 3 音效叠加 |
| 造世界 / 其他小游戏引擎 | 按引擎能力做等价的时间冻结（不卡输入） | 相机偏移 + trauma² | 受击方变白 0.1s（保留轮廓） | 击退速度 + 压扁回弹 | 一次性粒子 + 伤害数字 | 三层音效叠加 + 音高随机 |

---

## 4. 代码强制度量（Forge 代码核对）

- 战斗识别：`combat_feel::is_combat_project(project_dir)`（项目描述 / 正式玩法设计卡 / 原型 / 源码里出现 攻击、战斗、敌人、怪物、伤害、受击、血量、命中、劈砍、射击、击杀、暴击、击退、Boss… 任一）；或 `is_combat_text(用户需求)` 为真。
- 小游戏代码动作核对（`game_action_code_check`）在战斗项目中自动追加 6 项（缺一项即未通过，并出现在回填修复提示词里）：
  1. `combatHitStop` 打击感 01 顿帧（Hit Stop）
  2. `combatShake` 打击感 02 震屏（Screen Shake）
  3. `combatFlash` 打击感 03 受击闪白（Hit Flash）
  4. `combatKnockback` 打击感 04 击退 + 形变（Knockback & Squash）
  5. `combatParticles` 打击感 05 粒子 + 跳字（Particles & Numbers）
  6. `combatSfx` 打击感 06 分层音效（Layered SFX）
- 提示词注入（全项目 / 全工具）：小游戏 `game_design_prompt_block`、对话 / 原型 / UI / 代码提示词、一条龙设计卡、文档提炼、兴趣卡聊天、造世界聊天，检测到战斗内容都会自动注入本规范全文或要求；非战斗项目不受影响。

## 5. 验收清单（每次交付前逐项打勾）

- [ ] 命中处理函数里 6 层齐活：顿帧 → 震屏 → 闪白 → 击退 + 形变 → 粒子 + 跳字 → 分层音效
- [ ] 顿帧 0.05~0.2s，真实时间恢复，输入 / UI / 音频不被卡住，`time_scale` 恢复为 1
- [ ] 震屏 trauma 累加（clamp 1）+ 衰减 + trauma² 幅度，HUD 不抖，结束回正
- [ ] 受击闪白约 0.1~0.12s 回落，保留 alpha 轮廓，闪完恢复原色
- [ ] 击退沿命中方向（不是瞬移 / 不是写死向右），带阻尼；受击瞬间压扁拉伸并弹回
- [ ] 命中点一次性火花 + 冲击波 + 伤害数字（暴击更大更黄），自动销毁不泄漏
- [ ] 分层音效三层（低频重击 / 中频碎裂 / 高频风声）同时播、每次音高随机、连打不吞音
- [ ] 轻 / 重 / 暴击分层参数写进设计卡 / 数值卡；非战斗项目不强行套用
