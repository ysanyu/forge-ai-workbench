# Forge 零生图动画 · 引擎 API（写给 Claude 看）

这个作品目录里有两个纯代码动画引擎（Canvas 2D，零生图、零视频模型、零网络）：

- `engines/forge-papercraft.js` → 立体纸雕小世界（全局 `ForgePaper`，可互动探索）
- `engines/forge-craft.js` → 手作定格动画（全局 `ForgeCraft`，8 种程序化手工材质）

运行时 `engines/forge-anim-runtime.js`（全局 `ForgeAnim`）负责播放、逐帧自检、逐帧导出，
**你只需要写 `scene.js`（和 `storyboard.md`）**。`index.html`、`engines/`、`examples/`、`work.json` 由 Forge 管理，不要修改。

> 先读 `ENGINE_API.md`（本文件）和 `examples/` 下对应的示例，再动手写 `scene.js`。
> 写完必须跑 `node --check scene.js` 确认没有语法错误。

---

## 硬性规则（违反会自检失败）

1. **零生图 / 零视频模型**：不调用任何图像 / 视频生成能力，不引用网络图片、字体、CDN、外部脚本、`fetch`、`import`；画面全部由 Canvas 2D 代码绘制。
2. **只写 `scene.js` 和 `storyboard.md`**：不要改 `index.html`、`engines/`、`examples/`、`work.json`；不要创建其它脚本文件。
3. **`scene.js` 必须调用对应引擎的 `define`，且规格与作品一致**：
   - 立体纸雕：`ForgePaper.define({ ... })`
   - 手作定格：`ForgeCraft.define({ ... })`
   - `width` / `height` / `fps` / `duration` 必须等于下方「输出规格」里给的值（不能改画幅、时长、帧率）。
4. **确定性**：同一时间点 `t` 必须画出同一帧。不要在 `scene.js` 里用 `Math.random()`、`Date.now()`、`setTimeout`、`requestAnimationFrame` 或累积状态；随机感用固定 `seed`。
5. **必须真的动起来、不能空白**：画面要有清晰的运动变化（角色动作 / 镜头跟随 / 物件弹出 / 昼夜变化等）；背景、角色、道具、地景都要有，不能只有纯色底。
6. **适配画幅**：`width` / `height` 可能不是 16:9（竖屏 720×1280、方屏 960×960）；排版以相对比例为准，文字不要超出画面。
7. **字幕简短**：`captions` 每条 ≤ 18 个汉字（会自动换行，最多 3 行），一般 1–2 条即可；`title` ≤ 16 个汉字。
8. 完成后用中文汇报：标题、分镜要点、画面里有什么、故事怎么走。

---

## 一、立体纸雕引擎 `ForgePaper.define(spec)`

视角：摄像机在角色身后上方沿小路向前跟随；角色从左下往画面深处走，路两边的纸片道具
会像立体书一样「从纸面翻起来」，白天 / 黄昏 / 月夜按时间线平滑切换。

```js
ForgePaper.define({
  title: "小狐狸的秋日归途",          // 片头纸签标题
  width: 1280, height: 720, fps: 24, duration: 10,  // 必须与输出规格一致
  palette: "autumn",                  // autumn | spring | summer | winter | night
  paletteOverrides: {},               // 可选：覆盖任意色板字段（ground / groundNear / foliage / roofs / walls / water / road / ridge / particles 等）
  seed: 20261228,                     // 固定种子：小路弯曲、树冠形态、装饰位置都由它决定
  hero: { kind: "fox", start: 0.03, end: 0.93, scale: 1, color: "" },
  timeline: [                         // 光线时间线（秒）；不写默认：白天 → 约 56% 处黄昏 → 80% 处月夜
    { t: 0, time: "day" }, { t: 6.2, time: "dusk" }, { t: 8.3, time: "night" }
  ],
  weather: "auto",                    // auto | leaves | petals | snow | pollen | glow | none（auto 跟随 palette）
  river: { side: "left", offset: 210, width: 96 }, // 河流；false 关闭
  roads: true,                        // 沿小路的土路（默认开）
  fields: [                           // 可选：远处农田色块
    { z: 0.38, side: "right", offset: 285, w: 240, h: 190, color: "#dfbe6d", crop: "#d9a94c" }
  ],
  props: [ /* 见下表；不写 props 会用自动生成的一组示例场景 */ ],
  captions: [                         // 字幕（秒）：t 出现，until 消失；建议 1–2 条
    { t: 0.7, until: 3.1, text: "秋天的森林里，小狐狸踏上了回家的路" }
  ],
  showTitle: true,                    // 片头标题纸签（默认开）
});
```

### hero（主角）
- `kind`：`kid`（背带裤小孩，夜里会提小灯笼）| `fox`（小狐狸）| `rabbit` | `bear` | `cat` | `deer` | `bird`
- `start` / `end`：主角沿路的起点 / 终点位置（0–1，默认 0.03 与 0.93，`end` 不要超过 0.95）
- `scale`：0.5–2.2；`color`：覆盖主体颜色（如 `#d97a35`）

### props（道具）
每个 prop 放在路边：`z` 是沿路位置（0–1，用 0.05–0.98），`side`: `"left"` 或 `"right"`，
`offset` 是离小路中心的距离（16:9 世界单位，默认按类型给；一般 45–210，越大小路越远，太大可能出画），
`size` 是缩放（约 0.6–1.5），`variant`（可选整数）改变细节。
主角走近时道具自动「从纸面翻起」（弹出）；靠近路的道具（offset < 40）会挡路，别太近。
道具 z 越靠后（越大）越远；同一 z 左右各放一个能排成一排。

| type | 说明 / 可用参数 | 默认 offset |
|---|---|---|
| `tree` | 阔叶纸树（随机色系取自 palette.foliage） | 82 |
| `pine` | 松树（多层锯齿） | 92 |
| `bush` | 灌木丛 | 58 |
| `house` | 小屋：`roof`: `"red"`/`"orange"`/`"brown"`/`"gold"`/`"blue"`/`"purple"`；`walls`: `"wood"`/`"white"` 或省略（色板浅色）；夜晚窗户发光 | 135 |
| `tower` | 小塔楼（尖顶 + 长窗，夜晚发光） | 150 |
| `windmill` | 风车（叶片会旋转） | 185 |
| `fence` | 木栅栏（可几段连排） | 58 |
| `lamp` | 路灯（黄昏 / 月夜发光） | 44 |
| `rock` / `mushroom` / `flower` / `pumpkin` | 小石头 / 蘑菇 / 小花 / 南瓜 | 40–52 |
| `bridge` | 拱形木桥（横跨在河上，放在河那一侧） | 210 |
| `boat` | 帆船（`float: true` 随水起伏） | 210 |
| `haystack` / `sign` / `well` / `tent` / `snowman` | 草垛 / 路牌 / 水井 / 帐篷 / 雪人 | 46–98 |
| `campfire` | 篝火（火焰跳动 + 暖光） | 66 |
| `animal` | 小动物：`kind`: `"rabbit"`/`"deer"`/`"sheep"`/`"fox"`/`"bear"`/`"bird"` | 108 |

摆放建议：
- 房子 / 塔 / 风车放在 `offset` 120–190 的中远景，左右交替，形成 2–3 个地标；
- 树 / 松树沿路两侧错落（offset 70–150），前后错开 z；
- 路灯 / 栅栏 / 路牌贴近小路（offset 44–60）；
- `bridge` 与 `boat` 放在河那一侧（河默认在左：`side:"left"`, offset ≈ 210）；`bridge` 的 z 与 `boat` 错开；
- 每个 prop 独立弹出：z 相近（±0.02）会几乎同时弹出，形成一小组「一块一块翻起来」。

### 其它
- `timeline` 必须是递增时间；`time` 取 `day` / `dusk` / `night`，相邻时间点之间平滑过渡。
- 互动探索模式（预览里自动开启）：方向键 / A D 让主角沿路走，空格 / T / 点击画面切换 白天 / 黄昏 / 月夜。不要写额外交互代码。
- 大地图色板：`autumn`（暖秋）、`spring`（春花）、`summer`（绿夏）、`winter`（雪冬，自动下雪）、`night`（月夜开场）。

---

## 二、手作定格引擎 `ForgeCraft.define(spec)`

桌面定格小剧场：手持手工材质（黏土 / 纸艺 / 铁皮 / 羊毛毡…）做成的角色和道具站在布景里，
按 12 步/秒的定格节奏表演，自带轻微「手工抖动」（boil）。

```js
ForgeCraft.define({
  title: "黏土企鹅的煎蛋早晨",
  width: 1280, height: 720, fps: 24, duration: 8,  // 必须与输出规格一致
  material: "clay",                   // clay 黏土 | paper 纸艺 | tin 铁皮玩具 | felt 羊毛毡 | cardboard 硬纸壳 | puppet 木偶 | crochet 钩织 | patchwork 拼布
  palette: "warm",                    // warm | mint | candy | night | earthy
  backdrop: "kitchen",                // room | kitchen | sky | sea | forest | field | snow | night | space | stage | street
  seed: 20261228,
  actors: [                           // 角色（主角 0 号）：
    { kind: "penguin", x: 0.44, y: 0.82, size: 1.02, color: "", flip: false },
    { kind: "chick", x: 0.8, y: 0.83, size: 0.66 }
  ],
  props: [                            // 道具：
    { kind: "pan", x: 0.2, y: 0.84, size: 0.9 },
    { kind: "sparkle", x: 0.28, y: 0.3, size: 0.5 }
  ],
  events: [                           // 表演事件（时间秒）：
    { t: 0, actor: 0, action: "popIn", duration: 0.45 },
    { t: 0.6, actor: 0, action: "wave", duration: 1.1 },
    { t: 2.8, actor: 0, action: "jump", duration: 0.7 },
    { t: 4.6, actor: 0, action: "walkTo", duration: 1.2, toX: 0.58 },
    { t: 5.8, actor: 0, action: "happy", duration: 1.1 }
  ],
  captions: [{ t: 0.5, until: 2.7, text: "黏土小企鹅准备煎一个太阳蛋" }],
  showTitle: true,
  camera: { zoomFrom: 1.0, zoomTo: 1.045, drift: 0.012 }, // 可选，默认即可
});
```

### 角色 `actors`
- `kind`：`penguin` 企鹅 | `bear` 小熊 | `rabbit` 兔子 | `cat` 小猫 | `chick` 小鸡 | `dino` 小恐龙 | `frog` 青蛙 | `fox` 狐狸 | `kid` 小孩 | `octopus` 章鱼 | `bird` 小鸟
- `x`（0.05–0.95 横向位置）、`y`（脚底线，默认 0.8，值越大越靠前）、`size`（0.5–1.5 左右）、`color`（覆盖主体颜色，可选）
- 默认有呼吸起伏和眨眼；`events` 用角色下标 `actor` 指定谁表演。

### 动作 `events[].action`
- `popIn`（从 0 弹出，开场常用，duration ≈ 0.4–0.5）
- `jump`（跳一下）| `hop`（连跳两下）| `wave`（挥手）| `nod`（点头）| `wobble`（左右摇晃）| `spin`（原地转一圈）| `shake`（着急乱晃）| `happy`（开心蹦跳 + 小星星）| `sad`（低落 + 眼泪）| `sleep`（打盹 + zzz）| `look`（左右张望）
- `walkTo`：从当前 `x` 走到 `toX`（需带 `duration`；之后角色就停在新位置）
- 同一时刻每个角色只执行最近开始的一个动作；动作之间留时间空隙，别全部堆在一起。

### 道具 `props[].kind`
`sun` 太阳 | `moon` 月亮 | `cloud` 云 | `star` 星星 | `sparkle` 闪光 | `heart` 爱心 | `flower` 花 | `tree` 树 | `hill` 小山坡 | `ball` 球 | `pan` 煎锅（带煎蛋）| `pot` 锅 | `egg` 蛋 | `house` 小屋 | `boat` 帆船 | `snowpile` 雪堆 | `candle` 蜡烛 | `cake` 蛋糕
- `x` / `y` 是画面比例（0–1，y 越小越靠上）；`size` 0.4–1.5；`color` 可覆盖颜色。

### 背景 `backdrop`
`room` 温馨房间 | `kitchen` 厨房 | `sky` 天空草地 | `sea` 海边 | `forest` 森林 | `field` 田野 | `snow` 雪地（带飘雪）| `night` 夜空（星月）| `space` 太空 | `stage` 小舞台 | `street` 小街

### 节奏建议
- 开场 0–0.5s：角色 `popIn`；
- 中间每 1–1.5s 一个清晰动作，主角动作与配角动作错开（配角在主角动作后半拍响应）；
- 结尾：`happy` / `wave` 收尾，最后 0.8s 保持稳定画面方便看字幕。

---

## 三、`storyboard.md`（分镜脚本，必写）

用中文 Markdown 写一页简短分镜，供用户查看：

```md
# 《标题》

- 风格：立体纸雕 / 手作定格（材质）
- 画幅 / 时长 / 帧率：1280×720 · 10s · 24fps
- 一句话故事：……

## 分镜
| 时间 | 画面 | 动作 / 镜头 | 字幕 |
|---|---|---|---|
| 0–3s | …… | …… | …… |

## 配色与道具
- ……
```

---

## 四、自检清单（写完对照一遍）

- [ ] `node --check scene.js` 通过
- [ ] `width` / `height` / `fps` / `duration` 与输出规格完全一致
- [ ] 画面非空白：有背景、地面 / 布景、角色、至少 4–12 个道具
- [ ] 有明显动画变化：角色在走 / 跳 / 挥手，或镜头跟随 / 昼夜变化
- [ ] 字幕不超过 2 条、每条简短、在画面内
- [ ] 没有外部资源 / 网络 / 随机数 / 图像生成
