# 更新日志

本项目的版本号遵循[语义化版本](https://semver.org/lang/zh-CN/)（`主.次.修订`），
格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)。
版本号由 `package.json` / `src-tauri/tauri.conf.json` / `src-tauri/Cargo.toml` 三处共同持有，
统一用 `npm run ver` 修改，不要手改其中任意一处。

## [2.33.205] - 2026-12-31

### 新增
- **懒人换装新增「古风套装」tab：以套装形式选择，不单独搭配**（参考 `~/Doubao/chats/2026-12-31/new-chat-7/hanfu-assets` 套装总览）
  - **资源**：新增 `src-tauri/resources/wardrobe-hanfu/`（`manifest.json` + 17 张封面 `covers/<id>.jpg` + 17 张配套件 `parts/<朝代>-hair|headdress|shoes.jpg`，共 1.3 MB，封面 720px / 配套件 480px 压缩）；`src-tauri/src/wardrobe_hanfu_assets.rs` 字节表内嵌。17 套 · 6 朝代：汉制 3（曲裾深衣）/ 魏晋 3 / 唐制 3 / 宋制 3 / 明制 3 / 清制 2；每套 = 整套服装封面 + 本朝代共用配套件（发型 / 头饰 / 鞋；清制发型与头饰同为旗头同一张图，已去重）。
  - **后端**：新增 `src-tauri/src/wardrobe_hanfu.rs`（`HanfuManifest` / `HanfuSet` / `HanfuPart`、`manifest()` / `manifest_json()` / `find_set()` / `unique_parts()` / `is_known_asset()` / `asset_bytes()` / `asset_json()` / `tryon_prompt()`——整套换装提示词「整套同款同色、不要只穿其中一件、领口在上、发型 / 头饰 / 鞋按参考图」）；`wardrobe.rs` 的 `state_from_meta` 增加 `hanfu` 清单 + `hanfu_tryon_in`（模特 + 套装封面 + 去重配套件 → 图生图；缓存键 `r{rev}-hanset-{setId}`，写入 `tryons` 参与淘汰，可收藏进「我的喜欢」）；2 个命令 `wardrobe_hanfu_asset(path)` / `wardrobe_hanfu_tryon(setId, force)`（共 **561**）；H5 路由 `GET api/hanfu/<rel>`（白名单）与 `POST api/hanfu/tryon`。
  - **桌面**：我的衣柜 tab 加「古风套装」（`data-tab="hanfu"`）→ 左侧朝代 chips（全部 / 汉制 / 魏晋 / 唐制 / 宋制 / 明制 / 清制）→ 右侧按朝代分组（一排两个）套装卡（封面懒加载 `wardrobe_hanfu_asset` + 标题 + 朝代 + 配套件胶囊 + 「整套试穿」）；点整套试穿 = `hanfuSetId = id` 并清空单品选择（不单独搭配）→ `wdRunHanfuTryon` → `wardrobe_hanfu_tryon`（本地缓存 `h{rev}:{setId}`，成片显示在试衣间）；点单品 / 自动搭配 / 清空 / 取槽位 会清掉套装选择；穿搭面板在套装模式下显示「整套」+ 配套件胶囊与整套说明；点封面放大 lightbox。
  - **手机 H5**：我的衣柜三 tab（系统默认 / 用户生成 / 古风套装）+ 朝代 chips + 套装卡（`api/hanfu/<cover>`）+ 「整套试穿」→ `POST api/hanfu/tryon` → `applyTryon`（爱心 / 我的喜欢复用 serverKey）；试衣间在套装模式下显示「整套」+ 配套件。
  - **测试**：Rust `wardrobe_hanfu` 2 条（17 套 / 6 朝代 / 素材齐全 + 白名单 + 提示词整套与清制去重）；`wardrobe_h5` 补 state 含 hanfu 17 套 / `api/hanfu/covers/han1.jpg` 200 JPEG / 非白名单 404 / `api/hanfu/tryon` 错 id 与缺配置；`tests/wardrobe.test.js` 补古风套装状态归一 / `hanfuTryonKey` / 资源与源码守卫；Rust 全量 **1064 passed / 13 ignored**；JS `wardrobe` / `interest-card` / `game-ux` / `ui-discipline` / `entry-import` 通过；`npm run build` 通过。
- **铁律 28：模特图不入 git（除初始模特）**：`~/Documents/ForgeWardrobe/model/` 的 AI 生成（`female-r*.png` / `male-r*.png`）/ 上传（`upload-r*.png`）/ 归档（`makeup-r*.png`）模特图绝不提交 git、不打包进资源；唯一例外是「初始模特」（应用内置、代码明确引用的一份固定资源，如 `src-tauri/resources/wardrobe-model/initial.*`）；`.gitignore` 加 `**/model/female-r*.png` 等规则 + `!src-tauri/resources/wardrobe-model/initial-*` 放行；CLAUDE.md §1 铁律 28。

## [2.33.204] - 2026-12-31

### 新增
- **兴趣卡卡面即玩法（全屏沉浸式，打开就玩）**：用户指出录屏里别人的兴趣卡整屏都是可玩区域，而且「不引导打开兴趣卡」→ 兴趣卡规范补充 `interest_card_rules.rs` 新增第九节「九、卡面即玩法（全屏沉浸式，打开就玩）」：① 卡面（OpenCard）= 玩法主屏幕，9:16 整屏沉浸式铺满，一打开第一屏就出现可操作的核心玩法（点按 / 长按 / 拖动）；② 不做「海报 + CTA」结构：不要「点击打开兴趣卡」「进图捡货」「开始游戏」这类跳转按钮，不做「封面海报 → 点击 → 才进入玩法」的二次跳转，首屏不放需要点掉才开始玩的遮罩 / 片头（规则一句话写进画面）；③ 落地页只承接完整流程 / 结果 / 复盘，核心玩法与即时反馈必须在卡面完成；卡面与落地页同一画风同一色板；④ 卡面按手机竖屏打满并避开宿主遮挡（HUD 贴四角不挡主体，重要元素避开最顶 / 最底宿主栏）；⑤ 对照《把内耗弹出地球》整屏可玩、无「点击打开」按钮。
  - 兴趣卡玩法设计卡模板 `DEFAULT_DESIGN_MD` 的「核心玩法与交互」补「卡面 = 全屏沉浸式可玩区域，不要『海报 + 点击打开』引导」，验收要点加「卡面即玩法：全屏沉浸式，打开第一屏即可操作，不靠『点击打开 / 开始游戏』跳转」。
  - 兴趣卡验收清单 `default_checklist` 补第 11 项 `cardplay`。
  - 测试：Rust 1062 passed / 13 ignored（`interest_card_rules` / `interest_card_studio` / `interest_card` 通过；`interest_card.rs` 风格截断断言改为按 4000 字截断判断，不再依赖总长）；`tests/game-ux.test.js` 第 6 节；JS `game-ux` / `interest-card` / `ui-discipline` / `game-special` 通过。

## [2.33.203] - 2026-12-31

### 修复
- **选了画风却没按画风做：落地页是 Canvas 几何拼的「贴片假人」+ 默认圆角卡片 HUD（兴趣卡 / 小游戏同样）**
  - 现场：兴趣卡工程 `残阳撤退` 选了画风志「欧式手绘电影 · European Painterly Animation」，DESIGN.md 也写了画风配方与四色板，但素材清单把「角色 / 道具 / 地面 / 图标 / HUD / 大地图」写成「程序化绘制」，全部是 `src/lib/raid/art.js` 里 Canvas 几何图形拼的小人 + 通用深色圆角卡片，只有主视觉 / 背景 / 图标 3 张是生图；贴片假人、看不出画风。
  - 根因：画风只写在 DESIGN.md 当参考，提示词没禁止「程序化绘制 / 贴片假人 / 默认 UI」，也没把 UI 与所有资产绑到画风色板与质感上；小游戏的资产生图 / UI 设计稿提示词同样缺这层硬约束。
  - 修复：新增 `src-tauri/src/style_guard.rs`（`STYLE_GUARD_BLOCK`，标题 `【画风硬约束（选了画风 = 硬门禁，不是参考）】`）：① 同一画风贯穿整张卡 / 整个游戏（角色 / 敌人 / 场景 / 道具 / HUD / 按钮 / 图标 / 面板；UI 轮廓线、面板形态、字体气质都从画风配方提炼并写进 DESIGN.md 视觉方向）；② 禁止「贴片假人」（几何拼的小人 / 火柴人 / 简单色块剪影 / emoji / 通用图标；角色与场景必须按画风生图 → 抠透明底 → transfer-file 后在界面真实引用）；③ 禁止「默认 UI」（通用深色圆角卡片 + 纯色按钮 + 系统字体糊弄 HUD / 面板 / 弹窗）；④ 素材计划不得用「程序化绘制」整包跳过生图（只有粒子 / 光效 / 过渡动画可用代码绘制且颜色来自色板）；⑤ 色板锁定（只用画风 HEX 及压暗 / 混色）；⑥ 交付前对照画风参考图做画风自检。
  - 注入：`interest_card.rs::build_chat_prompt` 的【资产风格】段（选了资产风格才有）＋ `game_asset_library.rs::style_prompt_block`（小游戏资产生图提示词 + UI 设计稿提示词；`asset_prompt` / `ui_prompt` 都带上）；`interest_card_rules.rs` 第一节加「选了画风 / 资产风格时按【画风硬约束】执行」；兴趣卡验收清单 `default_checklist` 补第 10 项 `style`（画风一致：角色 / 场景 / HUD / 图标按所选画风生图落地，无贴片假人 / emoji / 默认卡片 UI）。
  - 测试：Rust `cargo test --lib` **1062 passed / 13 ignored**（+`style_guard` 2 条：规范要点 + 仅选了资产风格才注入 / 位置在资产风格段内；`game_asset_library` 断言 `ui_prompt` 与 `asset_prompt` 都含画风硬约束）；`tests/game-ux.test.js` 补第 5 节守卫；JS `interest-card` / `ui-discipline` 通过。
- 

## [2.33.202] - 2026-12-31

### 新增
- **兴趣卡规范补充：游戏感（把兴趣卡做成「像游戏」）**——参考录屏《把内耗弹出地球》/《叠球弹飞》（真知狸，99.6s 全屏沉浸式个人页作品，逐帧 + 音频分析）提炼可复用套路写进 `interest_card_rules.rs` 第八节：
  - 情绪钩子（情绪对象 + 夸张动作，标题「把 X 弹出地球」，失败「X 又回来了」随次数递进，结算「X 扔出地球了，你可别去捡」）
  - 一句话规则 + 单手操作（只做一个动作；时机判定 正中 / 早了 / 晚了 + 连击倍率 x3 → x7 → x31 → x127 → …；失败给「晚了 0.14 秒」差一点）
  - 现实刻度台阶（3 层楼高 → 最高楼 828 米 → 华山 → 客机 10 公里 → 太空 100 公里 → 空间站 400 公里 → 看见整个地球 → 月球 38.4 万公里 → 每秒 36 公里飞过月亮）
  - 每级换背景（夜晚街道 → 城市高楼 → 云海日落 → 客机巡航 → 太空 → 地球全景 → 月球 / 深空；镜头拉升 + 速度线）
  - 三层反馈（视觉爆闪 / 环形冲击波 / 粒子 + 连击升调音效 + `tt.vibrateShort` 轻震）
  - 金句文案 / 结算即分享图 / UI 极简（超大数字 + 参照物小字、吊牌标签、一个主按钮、左侧彩色进度点）/ 视觉质感（真实材质球体 + 写实背景，不用 emoji）
  - 兴趣卡验收清单 `default_checklist` 补第 9 项 `gamefeel`（一键核心动作 + 即时反馈 + 进度台阶）；`tests/game-ux.test.js` 同步守卫。
- **测试**：Rust `cargo test --lib` 1060 passed / 13 ignored（`interest_card_rules` 2 条覆盖新增要点；`interest_card_studio` 7 条通过）；JS `tests/game-ux.test.js` / `tests/interest-card.test.js` 通过。

## [2.33.201] - 2026-12-31

### 新增
- **小游戏交互体验 4 条写进规范（借鉴「游戏创作十大神级 Skill」的 game-feel / game-ui-ux / threejs-game-ui-designer / game-playtest）**
  - 新增 `src-tauri/src/game_ux.rs`：① **事件分级反馈**（战斗命中走 6 层规范；跳跃 / 拾取 / 升级 / 开箱 / 按钮等按重 / 中 / 轻分级给音效 + 粒子 + 短顿帧 / 缓动，并同步刷 HUD）；② **键盘 / 手柄导航 + HUD 状态更新**（方向键 / WASD + Enter / 空格 + Esc / P、焦点可见、`navigator.getGamepads` 手柄、触控 ≥44×44 + 安全区、HUD 实时刷新）；③ **Three.js HUD / 浮层规范**（独立 DOM 叠 canvas、不挡关键玩法区、文字不溢出 `text-overflow: ellipsis`、触控 ≥44、模态浮层暂停 canvas 输入、不每帧重建 DOM；仅 three 引擎注入）；④ **试玩验证**（实际启动 → 操作 2 轮 → 失败 → 重开 → 检查场景切换 / HUD / 390×844 移动端 → 问题 + 复现步骤写 `.forge/evidence/playtest.md`）。
  - 注入：`generator::game_design_prompt_block`（小游戏对话 / 原型 / UI / 代码 / 一条龙，Three 引擎才带 3D HUD）+ `game_asset_library::build_ui_prompt`（UI 设计稿：键盘手柄导航 + Three HUD）。
  - `game_special` 产物证据 3 类 → **4 类**：新增「试玩记录与复现步骤」（`playtest`，自动扫描 `.forge/evidence/` 等目录里文件名 / 内容含 playtest / 试玩 / 复现 / repro 的文件；`fail_prompt` 回填要求补写 `.forge/evidence/playtest.md`）；界面 / 冒烟文案同步 4 类证据。
- **抖音兴趣卡规范 / 技能补充（官方 interest-card-cli 0.1.25 → 0.1.27 + 社区实战）**
  - 本机 CLI 升级到 0.1.27（9 个官方技能：generate / design / capability / llm / browser / optimize / game-perf / game-remix / cli）。
  - 新增 `src-tauri/src/interest_card_rules.rs`（`INTEREST_CARD_RULES`）注入 `interest_card::build_chat_prompt`：作品形态（新建默认个人页作品、DESIGN.md 视觉方向、去 AI 味实体材质、首版不交 emoji 占位稿）；界面（不自绘返回键、导航栏文字色、防胶囊挤压、禁任意字号、OpenCard `flex: 1 1 0` / 唯一 FMP / 不嵌套 `.widget-body` / Button ≤6 字、禁 web-view / iframe）；音效（`BgmConfig { auto_play:true, landing_behavior:"pause", bgm_ducking_volume:0.2 }` 新建显式写、存量卡不要求不补，短音效预缓存 + 轻震 + 开关，SAR 游戏音频走引擎）；资源与接口（素材只走 `transfer-file` 转存、串行 ≥1.25s、429 暂停 / 最多恢复一次；只调本工程 server 与平台 SDK；不改 `scripts/` 校验脚本）；交付四件套与文案红线（标题 1–20、描述 1–120、禁感叹号 / 极限词 / 联系方式 / 导流 / emoji；图标 200×200 不放小字；封面 1080×1920 安全区 y=240~1680、发布后锁定）；实战踩坑（`canvas.toDataURL` + `tt.getFileSystemManager().writeFile`、不用 `canvasToTempFilePath`、`typeof tt !== 'undefined'`、`clientX/clientY`、提交锁、`pageScrollTo(0)`、fixed 提示条、Tailwind 渐变）；技能路由（optimize / game-perf / game-remix / llm / browser）与措辞（对创作者只说「兴趣卡 / 兴趣卡落地页」）。
  - 兴趣卡验收清单 `default_checklist` 补 2 项：文案 / 标题 / 图标 / 封面合规、optimize + game-perf 性能复核（共 8 项）。

### 测试
- Rust `cargo test --lib` **1060 passed / 13 ignored**（+`game_ux` 3 条：四条规范 + Three 只给 three 引擎 + 注入 game_design_prompt_block；+`interest_card_rules` 2 条；`game_special` 更新 4 类证据 + 新增 `playtest_evidence_is_detected_from_evidence_dir`；`game_asset_library` 断言小游戏 UI 提示词含键盘 / 手柄导航 + HUD 规范）。
- JS：新增 `tests/game-ux.test.js`（game_ux / 注入点 / 4 类证据 / 兴趣卡规范补充守卫）；`tests/interest-card.test.js` 同步；`ui-discipline` / `game-special` / `entry-import` / `need-first` 通过；`scripts/ui_smoke.py` game_special 桩补第 4 类证据（断言 4 类、4 项文字），文案同步「4 类产物证据」。

## [2.33.200] - 2026-12-31

### 新增
- **后续项目铁律：界面信息克制（UI 要求）写进原型 / UI / 兴趣卡 / 造世界 / 小游戏 UI 提示词**：用户定下后续项目的 UI 铁律——减少多余的辅助文字，把注意力放回布局和交互设计上；减少重复说明（按钮和功能已经表达清楚的内容不必反复解释）；让布局承担信息传达（通过图标、层级和交互引导用户）；把界面空间留给核心功能，提升整体视觉和使用体验。
  - 新增 `src-tauri/src/ui_rule.rs`（`UI_RESTRAINT_RULE` / `block()`，统一标题 `【界面信息克制（项目硬性 UI 规范）】`；正文含四条原文 + 落地要求：不堆大段说明 / 副标题 / 功能介绍，必须说明的收进图标提示或帮助弹窗，空状态 / 工具栏优先图标 + 极短文案），规范只写一份。
  - 注入所有生成界面的提示词：原型（`prototype.rs::need_first_lead()` → 全部原型 build_* 提示词，含首版骨架 / 一句话原型 / 补全 / 复刻成代码 / 可视化修改 / 分页任务）；UI 设计 / 复刻 / 单页修改 / 改页（`ui_design.rs::design_quality_guide()`，5 处）；兴趣卡 Claude 协作（`interest_card.rs::build_chat_prompt`）；抖音造世界（`world_creator.rs::build_chat_prompt`）；小游戏 UI 设计稿（`game_asset_library.rs::build_ui_prompt`）。
  - 测试：Rust 新增 `ui_rule` 4 条单测（四条原文要点 / 原型提示词 / UI 设计 guide / 兴趣卡 + 造世界提示词）+ 小游戏 UI 提示词断言；`tests/ui-discipline.test.js` 第 11 节守卫。

### 调研（未新增工具）
- **find-skills 调研「兴趣卡解析」**：按用户给的测试口令（抖音「阅读文章」分享口令，标题《把 2026 弹出地球，你要叠几颗？》）在 skills.sh / GitHub 搜索「兴趣卡解析」→ 只有「做兴趣卡」类（`monster-echo/douyin-interest-card-studio`、`cdlufei/xqk`）与抖音链接 / 图文解析类（`zzybrim/douyin-obsidian`、`lgldlk/social-content-parser`、`ltppp/douyin-ingest`、`skills.volces.com` 的 douyin-video-parse 等），没有能解析「阅读文章」分享口令的 skill；现有解析器都要求分享文案里有 http 链接或 15~25 位数字作品 ID（`api.bugpk.com` 返回 `no valid HTTP share URL found`），测试口令没有链接、12 位令牌不是作品 ID，抖音 Web 搜索需登录且无结果、so.douyin 手机搜索为空、常见分享 URL 形态也拿不到内容 → 这类口令由抖音 App 内部解析，公网无入口；不硬造「空白解析」工具。

## [2.33.199] - 2026-12-30

### 修复
- **兴趣卡资产风格图鉴只有预制预设**：反馈「兴趣卡怎么只有预设的AI 美术风格预设图鉴」——兴趣卡「资产风格 / 美术资产风格」下拉打开的图鉴此前只列预制 · Forge 预设（3 设计规范 + 10 游戏美术风格），没有工具库「画风志 Frame Atlas」的 32 种画风。
  - **图鉴补全**：`src/frame-atlas.js` 新增 `ATLAS_STYLE_PREFIX`（`atlas:101`）/ `findAtlasCard` / `atlasStylePromptText`（拼「【画风志 Frame Atlas：名称 · 英文】（分类）」+ 画面要点 / 关键词 / 色彩倾向 / 通用风格词 / 负面提示词风格配方）/ `atlasPickerCard` / `artStylePickerCards`；兴趣卡 `#icStyle`、`#icAssetStyle` 改 `data-preset-picker="art"` + `artStyleOptionsHtml`（预制预设 optgroup + 「画风志 Frame Atlas（32 种画风）」optgroup）；图鉴弹窗 `scope="art"` 标题「AI 美术风格图鉴（预制 + 画风志 Frame Atlas）」，新增来源 tab（全部 / 预制 · Forge 预设 / Frame Atlas 包）+ 搜索（名称 / 关键词 / 场景），卡片带 Frame Atlas 来源角标与色板，底部注明原作署名（lhlGitHub/frame-atlas · Hailey）；其它选择器（小游戏资产 / 原型 / UI）范围不变。
  - **风格生效**：选中画风志画风后，Claude 协作经 `assetStylePromptFor` 注入 Frame Atlas 风格配方（`interest_card_chat` 的 style 段）；素材生图把解析好的 `stylePrompt` 传给 `interest_card_assets_generate`（新增 `style_prompt` 参数），Rust `interest_card_studio::assets_generate` 用 `style_text_for`：优先内置 / 自定义设计预设，解析不到（如 `atlas:101`）回退 `style_prompt`；展示效果资产区标题能显示画风志画风名称。
  - **测试**：Rust 新增 `style_text_prefers_builtin_preset_then_falls_back_to_style_prompt`（内置预设优先 / 画风志回退 / 空值），全量 **1050 passed / 13 ignored**；`tests/frame-atlas.test.js` 补画风志提示词 / 弹窗卡片 / 合并列表断言，`tests/interest-card.test.js` 同步；`scripts/ui_smoke.py` 兴趣卡段补图鉴含 32 种画风 / 来源 tab / 搜索「黏土」/ 选 `atlas:101` 后 chat style 含画风志配方 / 素材生图 `presetId=atlas:101` + `stylePrompt`，`/tmp/ic_smoke.py` 节选 Playwright 通过；截图复核图鉴弹窗。

## [2.33.198] - 2026-12-30

### 新增
- **懒人化妆：写实化妆品立绘 + 上半身预览 + 画笔实时上妆（桌面 + 手机 H5）**
  - **写实立绘**：`src/makeup-art.js` 升级第 2 版（`MAKEUP_ART_VERSION = 2`）：19 种品类的写实包装 SVG（金属 / 玻璃 / 哑光 / 珠光渐变、高光、标签、落地阴影），主色驱动膏体 / 液体 / 粉体颜色，一键换色立即可见；每个 SVG 用递增前缀生成唯一渐变 id，避免同页多个 `<defs>` 冲突。
  - **只展示上半身，放大才看全身**：妆造预览改为 3:2 画布（`#muCanvas`，桌面与 H5 一致），按原图比例裁顶部（2:3 全身照取头顶到腰腹约 4/9，`upperCropForSize`）；「放大看全身」把底图 + 全部笔画合成为全分辨率 PNG 后在 lightbox 展示。
  - **画笔实时上妆（自研 Canvas，两端口径一致）**：新增 `src/makeup-brush.js`（无顶层 import，桌面 / H5 共用）：按品类 / 单品给笔刷预设（粉底 soft-light 大软笔、腮红 multiply 超大柔边、口红 multiply 小柔边、眼线 / 睫毛膏细硬边、高光 screen 提亮；卸妆水 / 卸妆油 / 卸妆膏 / 卸妆棉当橡皮擦擦回原图；化妆刷等工具不能上色）；pointer / touch 直接在模特脸上按住拖动实时出妆（multiply / screen / soft-light / overlay 叠加、软边径向渐变、沿笔画插值压笔），可调「大小」「浓淡」、撤销上一笔、「卸妆」清空全部笔画；点化妆箱卡片即切换当前画笔（带「画笔 / 橡皮擦」角标），「选用」仍同时把商品加入 AI 生成选品。
  - **笔画持久化 + 保存 / 归档**：`makeup.json` 新增 `painting { baseKey, strokes, updatedAt }`（坐标归一化到原图 0~1，按 `baseKey` 绑定底图：`model:<id>` / `look:<id>`，桌面与手机共享）；`makeup_set_painting` / `POST api/makeup/painting` 防抖自动保存；新命令 `makeup_save_painting` / `POST api/makeup/save_painting` 接收前端合成的全分辨率 PNG：存为新妆造 `makeup/looks/mk-*.png` 并设为当前，`archive=true` 同时 `model_import_png_in(kind=makeup)` 归档为衣柜模特并设为当前模特；保存后清空笔画。原有「AI 生成妆造」保留为次要按钮（按所选化妆品生图，不含手绘笔画）。
  - **没有模特也能开局**：无基础模特时预览区给「生成基础模特」按钮（`wardrobe_model_generate` / `POST api/model/generate`），生成后即可直接画笔上妆。
  - **后端**：`makeup.rs` 新增 `MakeupPainting` / `sanitize_strokes`（只留画笔字段、坐标夹 0~1、大小 / 浓淡夹合法范围、未知混合模式回退 multiply、保留 `erase` 标记）/ `set_painting_in` / `save_painting_in`（16MB 上限 + PNG 头校验 + 成片滚动淘汰 ≤12）/ `png_dims`；2 个 async 命令（共 **559**）；H5 新增静态 `makeup-brush.js` 与 `api/makeup/painting` / `api/makeup/save_painting` 路由。
- **find-skills 调研记录**：按用户提示用 `npx skills find` 搜 makeup / beauty / face landmarks / photo retouch：现成 skill（Meitu meitu-beauty、YouCam beauty-advisor、ByteDance 美颜等）都依赖云端 API / 上传照片，不符合「Key 不出本机」，其余为低安装量提示词类 → 实时上妆自研 Canvas 画笔（离线、即时、两端口径一致）。

### 修复
- **懒人化妆真实状态缺 `exists`**：`look_summary` 未输出 `exists` 字段，桌面 / H5 判断「当前妆造是否存在」时会误判（之前只有冒烟桩带 `exists:true` 掩盖了）；补 `exists: true` 并加 Rust 单测覆盖当前妆造 / 手绘保存 / 归档。

### 测试
- Rust `cargo test --lib` **1049 passed / 13 ignored**（makeup +2 单测：笔画清洗 / 持久化 / 擦除标记；手绘保存写 look / 清空 painting / 归档 kind=makeup；H5 HTTP 补 painting / save_painting / look PNG / 静态 `makeup-brush.js` 与内嵌断言）。
- JS：`tests/wardrobe.test.js` 补写实立绘 v2 / 渐变 id 唯一 / 笔刷预设 / 上半身裁切 / 指针映射 / 橡皮擦测试；`tests/ui-discipline.test.js`、`tests/entry-import.test.js` 同步；9 个 JS 测试全部通过。
- `scripts/ui_smoke.py` 补 `makeup_set_painting` / `makeup_save_painting` 桩与化妆全流程（写实 SVG + 3:2 上半身画布 + 点卡片切画笔 + 鼠标涂抹 → 笔画自动保存 → 画布像素验证 → 撤销 → 保存手绘妆造 → 放大看全身合成 PNG → 归档为衣柜模特 → AI 生成 / 归档），`/tmp/wd_smoke.py` 节选 Playwright 通过；H5 手机视口（390×844）实测：上半身画布 3:2 / 点卡片切画笔 / 涂抹笔画保存 / 保存手绘 PNG / 灯箱全身合成图 / 归档 archive=true，0 报错。

## [2.33.197] - 2026-12-30

### 修复
- **别人下载的线上版本仍包含「任务中心」**：此前本机 `local_update.sh` 与 GitHub Actions 线上发布用同一份前端源码，侧栏 `#taskCenterBtn` 无条件渲染；「本地内容不提交线上」的 `.gitignore` 规则只忽略任务中心生成的数据文件（todos / 日志 / 诊断），并没有隐藏任务中心界面，所以 v2.33.196 及更早的线上安装包都会显示任务中心。
  - **修复**：`vite.config.js` 注入构建标志 `__FORGE_PUBLIC_BUILD__`（`FORGE_PUBLIC_BUILD=1`）；`.github/workflows/release.yml` 构建 job 设置 `FORGE_PUBLIC_BUILD: "1"`；`src/main.js` 在公开构建里：侧栏不渲染 `#taskCenterBtn`、`renderApp` 路由拦截 `tasks` / `tool-jobs` 回到工具库（工具库 13 个工具照常）、`openTaskCenter()` 直接回工具库；本机 `local_update.sh` / `npx tauri dev` / `npm run build` 冒烟与测试不带该变量，仍保留任务中心用于自升级。
  - **验证**：`FORGE_PUBLIC_BUILD=1 npm run build` 后浏览器实测侧栏无「任务中心」按钮（保留 WorkBuddy 面板 / 工具库 13 个工具、0 报错），普通 `npm run build` 恢复显示；`tests/ui-discipline.test.js` 新增第 10 节守卫（vite 注入 / workflow 环境变量 / 侧栏条件渲染 / 路由 & `openTaskCenter` 拦截）。旧版本安装包与已下载用户需更新到 v2.33.197 后才会隐藏任务中心。

## [2.33.196] - 2026-12-29

### 新增
- **新工具「懒人化妆」（仿照懒人电子衣柜）**：桌面工具库第 13 个入口 + 手机 H5「妆造」页，和换装共用同一份衣柜数据与生图通道。
  - **系统默认化妆用品目录（43 件 / 7 类）**：底妆（妆前乳、粉底液、气垫、粉底霜、遮瑕、素颜霜、散粉、粉饼、定妆喷雾）、眉妆（眉笔、眉粉、染眉膏、眉胶）、眼妆（眼影盘、单色眼影、眼线笔、眼线液、睫毛膏、假睫毛、双眼皮贴、卧蚕笔、眼部打底）、腮红（腮红、腮红膏、腮红液）、修容高光（修容粉、修容棒、高光、鼻影粉）、唇妆（口红、唇釉、唇泥、唇蜜、唇线笔、润唇膏）、卸妆 / 工具（卸妆水、卸妆油、卸妆膏、化妆刷、美妆蛋、睫毛夹、修眉刀、卸妆棉）；`src/makeup-art.js` 给每种品类画 SVG 线条插画（桌面 / 手机共用）。
  - **一键换色**：每件化妆品下方取色器改主色（只存本机 `~/Documents/ForgeWardrobe/makeup.json` 的 `colors` 覆盖，不改内置目录）；插画与妆容提示词立即用新颜色。
  - **AI 妆造**：选几样化妆品（最多 8 件）→「生成妆造」→ 以衣柜当前模特全身照为参考图生图（没有模特就先生成默认女模特），提示词要求「只给模特化妆，保持脸型 / 发型 / 身材 / 姿势 / 原有服装与背景一致」，逐件写入品类、颜色 HEX 与妆效（如口红「唇部上色饱满、唇线清晰」），约 15~30 秒；成片存 `makeup/looks/mk-*.png`（最多 12 张，超出移 `trash/makeup/`）。
  - **默认脸部特写半身照，放大看全身**：妆造预览用 `object-fit: cover; object-position: 50% 8%`（4:5 画框）默认展示脸部特写；点图片（或「放大看全身」）弹全屏 lightbox 查看完整全身照。
  - **带妆造归档为衣柜模特**：「归档为衣柜模特」→ `wardrobe::model_import_png_in` 把带妆全身照存进 `model/makeup-r<rev>.png`（`kind: makeup`），加入懒人电子衣柜「我的模特」并设为当前模特；切回换装即可用带妆模特试穿，可在「我的模特」里切换 / 删除。
  - **后端**：新增 `src-tauri/src/makeup.rs`（`CATALOG` 43 件 / `state_in` / `set_color_in` / `set_selected_in` / `makeup_prompt` / `generate_in` / `look_png_in` / `look_file_path` / `archive_in` + 5 单测）；`wardrobe.rs` 新增 `active_model_info` / `ensure_model_for_makeup` / `makeup_generate_image` / `model_import_png_in`；6 个 async 命令 `makeup_state` / `makeup_set_color` / `makeup_set_selected` / `makeup_generate` / `makeup_look_png` / `makeup_archive`（共 **557** 个命令）；H5 接口 `api/makeup/state|color|select|generate|archive`、`api/makeup/look/<id>.png`、静态 `makeup-art.js`。
- **手机 H5 默认进入选择页（妆造 / 换装）**：打开手机访问地址先显示选择页（两张卡片：妆造 · 懒人化妆 / 换装 · 懒人电子衣柜），点选后进入对应工具，并可随时「返回选择」；两个工具共用同一口令地址、同一份 `~/Documents/ForgeWardrobe/` 与电脑端 AI 能力（Key 不出本机）。
- **懒人电子衣柜画布去掉默认边框、高度占满**：`wardrobe-art.js` 重写为全幅展示（`WARDROBE_ART 720×1080` 2:3，`PHOTO_INNER = 整张画布`，无相框 / 纸边 / 胶带 / 底部说明条），`fitCanvas` 按展示区可用高度撑满（宽度不够再按宽收缩）；`#wdCanvas` 1440×2160，舞台去边框与阴影，模特 / 试穿成片直接铺满右侧展示区；点图片仍可放大看大图。
- **工具库列表加高，描述不再被截断**：`.toolbox-card` 由正方形 `aspect-ratio:1/1` 改为 `min-height:232px`，`.toolbox-desc` 由 3 行 49.5px 改为 4 行 66px（`-webkit-line-clamp:4`），保持 `grid-auto-rows:1fr` 等高；工具库入口 12 → **13** 个（新增「懒人化妆」）。

### 修复
- **女模特默认形象描述太露骨**：`model_prompt_with` 女性默认形象由「童颜巨乳，丸子头，白幼瘦」改为「清纯娃娃脸，丸子头，皮肤白皙，身材纤细」（已存在本机衣柜女模特旧描述 / 提示词同步替换）。

### 测试
- Rust：`makeup` 5 条单测（默认目录 43 件 + 7 类 + 常见品名 / 换色与选品本机持久化 / 提示词含品名颜色与只改妆容规则 / 未选品与只选工具与无生图通道给人话错 / 归档需先有妆造）；`wardrobe_h5` 补选择页 HTML、`makeup-art.js`、`api/makeup/*` 状态 / 换色 / 选品 / 无生图通道报错 / 无妆造归档报错 / look 404；全量 `cargo test --lib` **1047 passed / 13 ignored**。
- JS / 冒烟：`tests/wardrobe.test.js` 补化妆品 SVG 插画 / 化妆页命令注册 / H5 选择页与化妆接口守卫；`tests/ui-discipline.test.js` 补懒人化妆页与全幅画布 / 4 行描述守卫；工具数 13 同步到各测试；`scripts/ui_smoke.py` 新增 `makeup_*` 桩与懒人化妆冒烟（分类 / SVG / 选 2 件 / 换色 / 生成妆造 / 归档为衣柜模特），`/tmp/wd_smoke.py` 节选通过；真实 H5 服务 + 手机视口实测：默认选择页（2 卡片）→ 妆造页 43 件化妆品 / 8 个分类 / SVG / 取色器 / 基础模特图 → 选 2 件 + 口红换色 → 返回选择 → 换装 117 件，页面 0 报错。

## [2.33.195] - 2026-12-29

### 新增
- **电子衣柜：选主色立即给衣服改色 + AI 试穿按新颜色生成（桌面 + 手机 H5）**
  - `set_item_color_in` / `wardrobe_set_item_color` / `POST api/item/color` 不再只改主色名：从原图（系统默认衣物内置字节 / 用户衣物 `items/<id>.png`）解码 → 识别衣物前景（透明 PNG 用 alpha；白底实拍图从边框按背景色洪水填充去背景）→ 用目标主色做 HSL 改色并保留原图明暗纹理（中位亮度落在目标色上；深色 / 彩色衣物改色时保留浅色中性细节：白底投影、吊牌、白印花不染色）→ 存 `recolored/<id>.png` + `recolored/thumbs/<id>.png` 覆盖图；缩略图 / 大图 / 试穿参考图全部改用改色后的图。
  - **试穿按新颜色**：改色后清理含该单品的 AI 试穿缓存（后端删除缓存文件，前端清空本地 `tryonCache` 并按当前选择自动重新试穿）；`item_brief` 把新主色名写进试穿提示词；桌面 / H5 卡片缩略图立即刷新（H5 `api/thumb/<id>?v=<colorHex>` 防缓存）。
  - **自动搭配参考当前季节**：`currentSeasonBucket()` 按月份判春夏（3–8 月）/ 秋冬（9–2 月）；`seasonFit()`：应季 3 / 四季·未标注 2 / 春秋过渡 1 / 反季 0；各品类优先应季 + 四季 + 春秋，某类全是反季单品时自动退回不硬拦；搭配理由加「按当前季节（冬/秋季 · 秋冬）优先挑应季单品」。
- **电子衣柜：模特允许删除（桌面 + 手机 H5）**：`model_remove_in` / `wardrobe_model_remove` / `POST api/model/remove`——从模特库移除一个模特，模特图移到 `trash/model/` 保留（不直接删；上传的原始照片本来就在衣柜外，不受影响）；删除当前模特自动切到剩余最新的模特（没有则清空）；清理该模特 revision 的 AI 试穿缓存；桌面「我的模特」列表与 H5 偏好页每行都有「删除」按钮（二次确认，默认取消）。
- **女模特默认形象描述更新**：`model_prompt_with` 女性默认形象改为「童颜巨乳，丸子头，白幼瘦」（未填写形象特征时生效；男性默认不变）。

### 修复
- **手机 H5 点成片爱心报错「喜欢失败：试穿成片标识不对：请重新试穿后再点喜欢。」**：H5 本地缓存键是 `r{rev}:{ids 逗号}`，点喜欢把这个本地键传给后端 `favorite_add`，而后端 tryon key 是 `r{rev}-{ids 连字符}` → 被 key 白名单拒绝。现在 H5 记录后端返回的 `res.key`（`S.tryonServerKey` / `tryonServerKeys`），点爱心 / 取消喜欢改用后端 key；本地缓存命中时也从映射取后端 key。
- **H5 衣柜卡片缩略图缓存参数修正**：`colorHex` 变量声明顺序提前（改色防缓存参数 `?v=` 用到），避免新改色流程里出现引用错误。

### 测试
- Rust：`wardrobe` 新增 `recolor_garment_changes_main_color_and_keeps_background` / `recolor_item_updates_png_thumb_and_evicts_tryons` 2 条单测，扩展默认衣物调主色（生成 `recolored/` PNG 覆盖图 + 缩略图）、模特上传 / 切换 / 删除（删除当前模特自动切换、移 `trash/model/`、用户原图不动）、女模特默认描述断言；`wardrobe_h5` 补改色后 `/api/thumb` 为 PNG、模特上传 + 删除接口；`workbuddy_panel` 积分 mock 日期改为动态（跨天不失败）；全量 `cargo test --lib` **1042 passed / 13 ignored**。
- JS / 冒烟：`tests/wardrobe.test.js` 新增 `currentSeasonBucket` / `seasonFit` / 夏季与冬季自动搭配优先应季 / 全反季兜底断言 + 改色 / 删除模特 / 喜欢 key 守卫；`tests/ui-discipline.test.js` 同步；`scripts/ui_smoke.py` 桩补 `wardrobe_model_remove`、改色返回 `recolored`、自动搭配跨 tab 计数、删除模特二次确认流程，`/tmp/wd_smoke.py` 节选通过；真实 H5 服务 + 手机视口实测：缓存试穿成片 → 点爱心成功收藏（不再报标识不对）→ 我的喜欢 1 张 → 置顶 → 取消收藏清空，页面 0 报错。

## [2.33.194] - 2026-12-29

### 新增
- **懒人电子衣柜 · 模特库（AI 生成可描述形象特征 / 上传自己的照片当模特 / 切换模特；桌面 + 手机 H5）**
  - **后端 `wardrobe.rs`**：`WardrobeModel` 新增 `id / kind(generated|uploaded) / description`，`WardrobeMeta` 新增 `models` 模特库（旧单模数据自动迁移进库，id 取文件名）；`model_prompt_with(variant, description)` 把用户填的形象特征（身高 / 发型 / 眼镜 / 体型等）并进生图提示词；`model_generate_in(..., description)` 生成的新模特加入模特库并设为当前（旧模特保留在库里可随时切回，不再删旧文件 / 清旧缓存）；新增 `model_upload_in`（用户照片 → jpg/png/webp 解码 → 非空白 / 最小尺寸校验 → 长边 >1536 等比缩小 → 存 `model/upload-r<rev>.png`，原图不动）、`model_select_in(id)` 切换当前模特（每个模特 revision 唯一，试穿缓存互不串）、`model_png_in(id)` / `model_file_path(id)`；`tryon_prompt` 对 `uploaded` 模特用通用替换 / 保留文案（用户上传照片）；状态返回 `models` 列表与 `model.id/kind/description`。
  - **桌面**：工具设置「我的模特」卡片——模特类型 + **形象特征**输入（`#wdModelDesc`）+「生成新模特」+「上传照片当模特」（本机选图，原图不改动）+ 我的模特库列表（缩略图 / 类型 / 形象特征 / 当前使用 / 「用这个」切换）。
  - **手机 H5**：偏好页同样支持形象特征输入、生成新模特、上传手机相册照片当模特（`POST api/model/upload?name=`）、我的模特库列表与切换（`POST api/model/select`、`GET api/model?id=`）。
  - **新命令**：`wardrobe_model_upload` / `wardrobe_model_select` / `wardrobe_item_thumb` / `wardrobe_set_item_color` / `wardrobe_favorite_add` / `wardrobe_favorite_pin` / `wardrobe_favorite_remove`（共 **550** 个命令）。
- **我的衣柜 · 系统默认 117 件内置衣物 + 用户生成 tab（桌面 + 手机 H5）**
  - **内置资源 `src-tauri/resources/wardrobe-default/`**：从用户提供的 `new-chat/wardrobe-assets` 导入 117 张真实商品实拍 / 平铺图（8 分类：上衣 25 / 外套 11 / 连衣裙 15 / 裤子 14 / 半身裙 11 / 鞋子 14 / 包 12 / 配饰 15），生成 `manifest.json`（id / 名称 / 分类 / 细分品类 / 季节 / 主色 / 原图 / 缩略图）与 420px 缩略图，`wardrobe_default_assets.rs` 用 `include_bytes!` 内嵌（`default_items()` 加载）。本机旧衣柜 17 件衣物已按用户要求清空（应用产物移到 `trash/replaced-default-*`，`sources/` 原图副本保留）。
  - **我的衣柜改版**：顶部 tab「系统默认 / 用户生成（AI 解析）」；**左侧**全部分类（全部 + 8 类带数量）；**右侧**按**季节**做一级标题（春夏 / 春秋 / 秋冬 / 四季），季节下面**一排两个**卡片；卡片图片懒加载缩略图（`GET api/thumb/<id>` / `wardrobe_item_thumb`），**点图片放大**（lightbox，`GET api/item-image/<id>` / `wardrobe_item_png`），**图片底下可调主色**（取色器 `item/color` / `wardrobe_set_item_color`：只改主色不改图；系统默认衣物写本机 `default_colors` 覆盖，用户衣物写回单品）；系统默认衣物不能改分类 / 移出（只可调主色），用户生成保留改分类 / 收藏 / 移出 / 「选去试穿」。
  - 状态 `items` 合并为「用户衣物 + 系统默认 117 件」（带 `origin / season / colorHex`）；默认衣物预览不塞进状态（117 张按需走缩略图接口 / 命令）。
- **手机 H5 · 我的喜欢（收藏试穿成片）**
  - 试衣间成片**右上角爱心**（默认空心；每次新生成 / 重新试穿恢复空心），点爱心收藏 / 取消收藏（`api/favorite/add|remove`，同 key 不重复）；底部反馈行去掉「喜欢」（保留 不太喜欢 / 今天穿了）。
  - 底部导航新增**「我的喜欢」tab**（`paneLikes`）：**一行两个**卡片展示喜欢的成片与标题，**点图片放大**；卡片**底部**「置顶 / 取消置顶」「取消收藏」；置顶在前、其余按时间倒序；喜欢时把成片复制到 `favorites/<key>.png` 持久保存（不随试穿缓存淘汰丢），取消收藏移到 `trash/favorites/` 保留；状态返回 `favorites`。
- **模特图 / 单品图 / 试穿图点击放大（桌面 + 手机 H5）**：桌面点试衣间 canvas 弹出大图 lightbox（Esc / 点空白关闭），点单品图放大；手机 H5 点试衣间成片 / 衣柜单品图 / 我的喜欢 / 我的模特缩略图全屏预览。

### 修复
- **移动端 AI 试穿 loading 结束后半天才换装**：`renderTryPane` 的 `loading` 改为 `S.modelLoading || S.tryonStatus === "loading" || (S.tryonStatus === "ok" && !!S.tryonUrl && !S.tryonImgReady)`——接口返回后继续显示 loading，直到新试穿成片真正加载完成（`img.onload` → `tryonImgReady`）才撤掉 loading 并换装。

### 测试
- Rust：`wardrobe` 新增 5 条单测（系统默认 117 件资源与季节 / 调主色覆盖与默认衣物保护 / 模特库生成描述 + 上传 + 切换与模型库迁移 / 旧单模迁移 / 我的喜欢增删置顶去重与路径校验），`wardrobe_h5` 补默认衣物接口 / 调主色 / 喜欢接口 HTTP 断言；全量 `cargo test --lib` **1040 passed / 13 ignored**。
- JS / 冒烟：`tests/wardrobe.test.js` / `tests/ui-discipline.test.js` 同步；`scripts/ui_smoke.py` 电子衣柜段扩展（系统默认 tab / 季节分组 / 一排两个 / 缩略图懒加载 / 点图放大 / 调主色 / 切用户生成 / 桌面 canvas 放大 / 形象特征生成 / 上传照片当模特 / 切换模特），专项 Playwright 通过；真实 H5 服务（`live_h5_server`）+ 手机视口实测：衣柜 117 件、系统默认 117 / 用户生成 0、4 个季节标题、左侧 8 分类、缩略图加载、点图放大、我的喜欢空态、我的模特库正常。

## [2.33.193] - 2026-12-29

### 修复
- **cpolar 外网地址带反斜杠（`http://xxx.cpolar.top\/t/...` 打不开）**：cpolar 开启 `-log=stdout` 后会先打印 JSON 调试日志（logrus 转义成 `\"Url\":\"http://1be72787.r2.cpolar.top\"`），`extract_public_url` 的结束符没有反斜杠，把 `\"` 里的 `\` 吃进了公网地址 → 拼 `/t/<口令>/` 后变成 `http://xxx.cpolar.top\/t/...`；且先命中 JSON 里的 http 地址而不是后面 `Tunnel established at https://...` 的 https。
  - **Rust `wardrobe_tunnel.rs`**：`extract_public_url` 先把 `\/` 还原成 `/`、把 `\` 当分隔符并 trim、同一行优先 https；忽略 cpolar 服务器域名 `cpolard.*`；`public_url_from_tunnels_json` 优先 https 并清理转义；`build_public_url` 防御性清理尾部反斜杠 / 空白并拒绝仍带反斜杠的地址；cpolar 收到 http 地址时最多等 1.2 秒看有没有 https 再定（最终给出 `https://xxx.r2.cpolar.top/t/<口令>/`）。
  - **测试**：Rust `wardrobe_tunnel` 单测补 cpolar 真实日志样例（转义引号 / JSON 转义斜杠 / 行内 https 优先 / `cpolard` 噪声排除 / `build_public_url` 清理反斜杠），全量 `cargo test --lib` **1035 passed / 13 ignored**。

### 新增
- 

## [2.33.192] - 2026-12-29

### 新增
- **懒人电子衣柜 · 手机访问弹窗内置 cpolar 内网穿透**：手机访问地址弹窗（`showWdH5Modal`）里直接填 cpolar authtoken →「获取外网地址」/「关闭外网访问」，在外用 4G / 5G 或任意 Wi-Fi 也能打开衣柜。
  - **弹窗内操作**：新增「外网访问 · cpolar 内网穿透」区块（`#wdH5ModalTunnelBox`）——`cpolar authtoken` 密文输入框（`#wdH5ModalTunnelToken`，不填 / 已保存令牌前「获取外网地址」按钮禁用）；填写令牌后点「获取外网地址」（`#wdH5ModalTunnelStart`）→ 固定以 `provider=cpolar` 调 `wardrobe_tunnel_set_config`（`command/publicUrl` 清空用默认 `cpolar http {port} -authtoken={token} -log=stdout`）→ `wardrobe_tunnel_start`；运行中显示公网地址（已拼 `/t/<口令>/`）+ 复制外网地址 + 「关闭外网访问」（`#wdH5ModalTunnelStop`）；状态变化原地重绘（`wdH5ModalTunnelPaint`，编辑时不打断输入）；失败在弹窗内显示原因（不假装成功）；`#wdH5Strip` 常驻地址条继续显示外网地址可复制。
  - **令牌不泄露 git**：令牌只保存在本机 `~/Library/Application Support/com.forge.workbench/forge-config.json`（0600）的 `wardrobeTunnelToken` 字段；不在源码 / 测试 / 日志里硬编码或回显（已保存后输入框留空只显示「已保存令牌」占位，日志脱敏 `***`）。
  - **工具设置去掉内网穿透**：删除工具设置里的 `#wdTunnelCard` 卡片与穿透服务选择 / 命令 / 公网地址输入（`#wdTunnelProvider` 等），只保留「手机 H5 访问」卡片；手机 H5 卡片说明改为提示到手机访问弹窗里填 cpolar 令牌。
  - **Rust `wardrobe_tunnel.rs`**：cpolar 等待时间 75 秒（首次启动先等守护 / 子进程就绪，实测约 20~40 秒才输出地址）；新增 cpolar 本机查看接口 `GET http://127.0.0.1:4040/api/tunnels` 兜底解析公网地址（`public_url_from_tunnels_json`，仅 cpolar 且 `.no_proxy()`）；等待期间手机访问被关闭则中止并收掉子进程；报错文案改为指向手机访问弹窗的 cpolar 流程。
  - **测试**：Rust `wardrobe_tunnel` 新增 1 条单测（`public_url_from_tunnels_json`），全量 `cargo test --lib` **1035 passed / 13 ignored**；`tests/wardrobe.test.js` / `tests/ui-discipline.test.js` 守卫改为弹窗内 cpolar 与工具设置无内网穿透卡片；`scripts/ui_smoke.py` 电子衣柜段改为：设置里无穿透卡片 → 弹窗令牌为空时按钮禁用 → 填令牌获取外网地址（`provider=cpolar`、地址进弹窗与地址条、复制）→ 关闭弹窗后地址条可复制 → 再开弹窗点「关闭外网访问」（H5 仍开着、不回显令牌、留空可再获取）→ 识别不到地址弹窗内报错。

### 修复
- 

## [2.33.191] - 2026-12-29

### 新增
- **WorkBuddy 管理面板新增「积分总览」**：面板首屏展示**总积分 / 今日领取积分 / 今日消耗积分**，随面板状态每 5 秒自动刷新。
  - **Rust `src-tauri/src/workbuddy_panel.rs`**：`workbuddy_panel_status` 新增 `credits` 汇总（只含汇总数字，不带账号 UID / 昵称）——**总积分** = 各账号当前 `credits` 合计（附累计 `credits_total` 合计）；**今日领取 / 今日消耗** = `GET /panel/api/balance_history?days=1` 各账号今日 `daily.gained` / `daily.consumed` 合计，失败自动回退 `GET /panel/api/credit_history?limit=1000` 按 `delta` 正负汇总；新增 `empty_credits` / `sum_account_credits` / `summarize_balance_history` / `summarize_credit_history`。
  - **前端**：`src/workbuddy-panel.js` 新增 `formatWbCount` / `wbCreditsView`；`src/main.js` 面板首屏渲染 `#wbCreditsCard`「积分总览」三块（总积分、今日领取积分 +N 绿色、今日消耗积分橙色，含今日日期、账号数 / 累计获得与数据来源说明；网关未运行或读取失败显示「—」与原因）；`src/icons.js` 新增 `coins` 线条图标；`src/styles.css` 新增 `.wb-credit*` 样式。
  - **测试**：Rust `workbuddy_panel` 新增 2 条单测（今日只统计当日、`balance_history` 失败回退 `credit_history`）；全量 `cargo test --lib` **1034 passed / 13 ignored**；`tests/workbuddy-panel.test.js`、`tests/ui-discipline.test.js` 第 9 节、`scripts/ui_smoke.py` 补积分总览断言（桩初始 1,404 / +335 / 405，删除账号后总积分刷新为 1,634）。

### 修复
- 

## [2.33.190] - 2026-12-29

### 新增
- **侧栏「WorkBuddy 管理面板」（任务中心上方）**：在 Forge 内查看本机 WorkBuddy2API（wb2api）网关目录与 `127.0.0.1:7863` 服务，提供进程可视化、账号增删（删除二次确认）与自动成长计划（旅行 / 活跃地图兑换奖励 / 自动完成成长计划任务）。
  - **新增模块 `src-tauri/src/workbuddy_panel.rs` + 9 个 async 命令**（`workbuddy_panel_status` / `workbuddy_panel_badge` / `workbuddy_panel_login_start` / `workbuddy_panel_login_poll` / `workbuddy_panel_add_apikey` / `workbuddy_panel_account_action` / `workbuddy_panel_account_remove` / `workbuddy_panel_set_schedule` / `workbuddy_panel_run_task`，共 543 个命令）：自动发现本机面板目录（`~/WorkBuddy/*/workbuddy2api-panel`，可用本机 `forge-config.json` 的 `workbuddyPanelDir` 覆盖）并读取其 `config.json` 的监听端口；只访问 `127.0.0.1:<port>`（`.no_proxy()` + 不跟随重定向），**不上传任何账号信息**。
  - **进程可视化**：展示 wb2api 进程 PID / 父进程 / 运行时长 / CPU / 内存 / 启动时间 / 进程命令 / launchd 状态、监听端口与 `/healthz` 健康度、账号池（健康 / 冷却 / 暂停 / 禁用 / 处理中 / 粘性会话）、近期请求指标、面板目录 / 配置文件 / auths 凭证数 / 日志文件大小 / 今日排程执行记录；每 5 秒自动刷新。
  - **账号池管理**：添加账号支持 OAuth 设备授权（国内版 CN / 国际版 Global：授权链接复制 / 在浏览器打开 / 3 秒轮询结果）与 API Key 账号；删除账号必须两次确认（第 1 步「继续」→ 第 2 步「再次确认：永久移除」，默认焦点在取消 / 返回，Rust 侧同样要求 `confirmed=true`）；单账号可签到 / 暂停选号 / 恢复选号。
  - **自动成长计划**：四项排程开关——成长计划旅行（猫猫旅行）/ 每日活跃上报 / 自动签到 · 活跃地图兑换奖励（连登 7/14/28 天档位自动兑换 + 抽奖次数自动抽完）/ 自动完成成长计划任务（扫待办 → 接受 → 执行 → 自动领奖）；支持每日时段、成长并发数（1–3）、「一键开启自动成长计划」、立即执行（单项 / 全部）、今日排程执行记录、成长任务队列进度、后台任务摘要与任务频道运行日志。保存时按面板同一字段清单重建配置请求体（不含 api_key），只改排程字段。
  - **隐私边界**：面板 `api_key` 只在 Rust 侧从本机 `config.json` 读取并用于本机 Panel API；不写日志、不下发前端、不进状态输出 / 错误信息；状态 JSON 只白名单挑选字段（不含 `token_usage` / `model_costs` / 凭证）；前端不直接读取面板配置；测试与冒烟只用假账号数据。
  - **前端**：`src/main.js` 侧栏底部「任务中心」上方新增 `#workbuddyPanelBtn`（`gauge` 线条图标 + 运行状态徽标）、`mountWorkbuddyPanelPage` 页面（紧凑页头 + 「使用方式」提示 + 独立滚动区 `#wbScroll`、添加账号 / 删除二次确认弹窗）；新增纯逻辑模块 `src/workbuddy-panel.js`；`src/icons.js` 新增 `gauge` / `activity` 线条图标；`src/styles.css` 新增 `.wb-*` 样式（按钮 / 输入框 / 下拉框统一 30px 高度）；`tool:wb:run` / `tool:wb:login` 登记进右下角后台浮窗。
  - **测试**：Rust `workbuddy_panel` 9 条单测（mock 面板：状态脱敏 / 登录添加 / 删除必须 confirmed / 排程 patch 校验与配置重建 / 任务触发；+1 条 `#[ignore]` live 本机验证）；全量 `cargo test --lib` **1032 passed / 13 ignored**；新增 `tests/workbuddy-panel.test.js`、`tests/ui-discipline.test.js` 第 9 节、`tests/entry-import.test.js` 模块顺序；`scripts/ui_smoke.py` 新增 WorkBuddy 面板桩与全流程断言（入口在任务中心上方 / 进程可视化 / 自动成长计划开关·时段·并发·立即执行 / OAuth 添加账号轮询 / API Key 不回显 / 删除账号两步确认与默认焦点在取消），专项 Playwright 冒烟通过。

### 修复
- 

## [2.33.189] - 2026-12-29

### 新增
- **懒人电子衣柜：外网访问（内网穿透）直接在 Forge 工具内开启 / 关闭**：不在同一 Wi-Fi 时，手机用 4G / 5G 或别的 Wi-Fi 也能打开衣柜 H5（AI 拆解 / 生图 / 试穿仍在本机跑，Key 不出本机）。
  - **新增模块 `src-tauri/src/wardrobe_tunnel.rs` + 4 个 async 命令**（`wardrobe_tunnel_status` / `wardrobe_tunnel_set_config` / `wardrobe_tunnel_start` / `wardrobe_tunnel_stop`，共 534 个命令）：在 Forge 内启动 / 停止本机内网穿透子进程，从输出识别公网地址（`extract_public_url`：cloudflared `*.trycloudflare.com`、natapp `Forwarding http://xxx.natappfree.cc -> http://127.0.0.1:…`、cpolar `Tunnel established at …`，跳过 localhost / 内网 IP / 官网域名），自动拼上 H5 随机口令路径 `/t/<h5token>/`（`build_public_url`，已带过不重复拼）；支持手动填公网地址兜底；未识别到地址 / 进程启动即退出 / 需要令牌没填都给说人话的错误 + 日志尾部（已脱敏）。
  - **支持的穿透服务（命令模板可改，`{port}` / `{token}` 占位）**：`cloudflared`（Cloudflare Quick Tunnel，免账号）、`natapp`（`natapp -authtoken={token}`）、`cpolar`（`cpolar http {port} -authtoken={token} -log=stdout`）、`custom`（自定义命令：`frpc -c …` / 花生壳 / 反向 SSH 等任何本机已安装工具）；子进程用独立进程组（Unix `process_group(0)`），`kill -TERM/-KILL` 整组收掉；子进程 `PATH` 固定补 `/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:~/.local/bin`（GUI 启动 PATH 不完整，也避免其它调用改写 PATH 找不到基础命令）。
  - **安全 / 联动**：令牌 / 命令 / 公网地址存本机 `forge-config.json`（0600）新增字段 `wardrobeTunnelProvider/Token/Command/PublicUrl`；状态与界面只回是否已配置（`tokenConfigured`）与脱敏后的命令 / 日志，不回令牌原文；`wardrobe_h5::stop_now` 与 Forge 退出（`RunEvent::Exit`）联动停止 H5 服务与外网穿透，不留后台进程。
  - **工具页 UI（`src/main.js` / `src/styles.css`）**：工具设置新增「外网访问 · 内网穿透」卡片——穿透服务下拉（不使用 / cloudflared / natapp / cpolar / 自定义命令）、令牌输入（保存后留空不修改、不回显）、穿透命令（自动带出默认模板，可改）、公网地址（可留空自动识别）；「开启外网访问 / 关闭外网访问」按钮在 Forge 内直接启停；开启成功后公网地址显示在卡片、「手机访问」弹窗和页面顶部常驻地址条（`#wdTunnelStripUrl`，点击即复制 / 复制外网地址按钮），弹窗里同时保留局域网地址与外网地址；失败在卡片里显示原因与脱敏日志（`<details>`）。`wardrobe_h5_start` / `stop` 后自动同步外网状态。
  - **测试**：Rust `wardrobe_tunnel` 5 条单测（服务归一与默认命令 / 模板替换与令牌必填 / 各类穿透日志公网地址识别与噪声过滤 / 公网地址拼 `/t/<token>/` 幂等 / 假命令真实启停：状态 running → 公网地址 → stop → 非运行；令牌缺失、进程立即退出、手动公网地址兜底）；全量 `cargo test --lib` **1023 passed / 12 ignored**；`tests/wardrobe.test.js` / `tests/ui-discipline.test.js` 补 4 个命令、配置字段、`wardrobe_h5_stop` 联动、外网卡片 / 地址条 / 弹窗公网地址守卫；`scripts/ui_smoke.py` 新增 4 个桩与全流程断言（设置卡片选 natapp → 填令牌 → 在 Forge 内开启 → 卡片 / 地址条 / 手机访问弹窗显示并复制公网地址 → 保存后不回显令牌 → 关闭外网访问（H5 仍开着、地址条不再显示外网）→ 识别不到地址时明确报错不假装成功），Playwright 衣柜冒烟节选通过。

### 修复
- 手机 H5 页面在部分场景下点击「手机访问」后工具设置未自动同步外网状态的问题（进入页面 / 启停 H5 后同步 `wardrobe_tunnel_status`）。

## [2.33.188] - 2026-12-29

### 修复
- **修复手机 H5 打开整页空白**：v2.33.187 改空状态文案时把 `h5.js` 里 `renderTryPane` 外层模板字符串的结束反引号弄丢（`</div>`};`），导致 `h5.js` 整文件语法错误（`Unexpected identifier 'type'`），手机浏览器（含微信内置浏览器）模块根本不执行 → 页面只剩标题栏 + 底部导航 + 「衣柜 0 件」，主区域空白。已恢复反引号；用真实 H5 服务 + Playwright iPhone 13 视口复测：无报错、衣柜 8 件正常显示、试衣间 / 我的衣柜 / 偏好可切换。新增 `node --check` 语法守卫（`h5.js` / `wardrobe.js`）防止回归。
- **手机 H5 与电子衣柜去掉 emoji / 符号字形图标**：`👗`、`✨`、`★`、`↻`、`✗` 与底部导航 `◎ ▦ ☺`（iOS 会把 `☺` 渲染成 😊 表情）全部换成统一线条 SVG 图标（H5 `ICON_PATHS` + `ico()`；底部导航改内联 SVG 衣架 / 衣柜 / 人物；`＋` 改 `+`；桌面收藏 ★ 也换 Lucide `star` 图标）；测试加 H5 不含 emoji / 符号字形断言。

### 新增
- `src/icons.js` 新增 `star` 线条图标（桌面电子衣柜收藏按钮 / 卡片角标使用）。

## [2.33.187] - 2026-12-29

### 新增
- **懒人电子衣柜：上传模特穿搭照能真正拆解并分类衣服（上衣 / 裤子 / 半身裙 / 长裙 / 鞋子 / 包 / 配饰）**：对镜自拍 / 模特穿搭照 / 街拍里穿在身上的衣物逐件提取成干净的白底平铺单品图再抠透明底，并正确归到「上衣 / 长裙 / 鞋子」等分类。
  - **视觉拆解提示词升级（`wardrobe.rs::VISION_PROMPT`）**：明确支持模特穿搭照 / 对镜自拍 / 街拍，要求把穿在模特身上的上衣、裤子 / 半身裙 / 长裙、鞋子（含毛绒拖鞋 / 一脚蹬）、包、配饰逐件拆开并给出紧贴衣物轮廓的 bbox，脚上的鞋子不许漏；新增顶层 `scene`（model / product / collage / screenshot）用于判断是否模特穿着照。
  - **新增「长裙」分类（`maxi`，id `maxi` / 标签「长裙」）**：`normalize_category` 把 长裙 / 半身长裙 / 及踝长裙 / 拖地长裙归 `maxi`，不再误归连衣裙；短裙 / 半身裙 / 百褶裙 / A字裙归 `skirt`；`parse_detected_items` 按名称 / 备注校准（标成半身裙的长裙 → maxi、标成连衣裙的半身长裙 → maxi、category 含糊时按名称兜底）；`maxi` 接入下装槽位、自动搭配、AI 试穿顺序（slot_order=2）、替换打底短裤与穿法提示词（「半身长裙，不是连衣裙」）；桌面 / 手机 H5 分类 chips、卡片分类下拉、统计下装数同步；提示文案补「长裙」。
  - **模特穿搭照 / 复杂实景背景：逐件 AI 提取衣服（`extract_garment_ai` / `extract_garments_parallel`）**：`vision_detect` 返回 `scene=model`，或 `photo_is_scene_like`（边框主色占比 < 0.25 且不是透明底素材）判定为模特 / 实景照片时，按每件单品的裁片调用本机生图通道 `/v1/images/edits` + `cn:hunyuan-image-alpha-edit`（`garment_extract_prompt` 按品类写清只保留上衣 / 裤子 / 半身裙 / 半身长裙 / 一双鞋 / 包 / 配饰，平铺纯白底商品图）→ 最多 3 路并发（`EXTRACT_CONCURRENCY=3`，实测 5 件约 35~45 秒）→ `clean_watermark` → `flatlay_cutout` 白底抠透明，失败回退原图裁切并在 `warnings` 提示，不阻塞导入。
  - **白底平铺抠图 `flatlay_cutout`**：在 `cutout_impl(allow_sparse)` 中把贴白底的「平滑浅灰投影」按纹理护栏抠掉（避免白毛绒鞋被吃边 / 白包留灰底），允许项链这类只占画面 1~4% 的细小配饰（普通 `wardrobe_cutout` 仍保留 >95% 背景拒绝规则）；AI 提取结果不再用整图方差的 `image_looks_blank` 判空（项链等稀疏单品会误判），改由白底抠图结果（剩余像素 ≥1200 且裁剪 ≥48×48，纯白图必然失败）判定。
  - **导入结果更清楚**：单品记录新增 `extracted`（AI 提取）；返回 `aiExtracted`；`message` 带分类统计与提取说明（如 `已从「1.png」拆出 5 件单品（上衣 1 / 长裙 1 / 鞋子 1 / 包 1 / 配饰 1）并归档，已逐件 AI 提取衣服 5`）；导入进度与工具页 / 手机 H5 文案说明「模特穿搭照会逐件 AI 提取衣服，约 10~25 秒」。
  - **实测**：对镜自拍（蓝灰系带 V 领上衣 + 米白长裙 + 白色毛毛鞋 + 羊羔毛包 + 项链）拆出 5 件，分类 `top / maxi / shoes / bag / accessory`，5 件全部 AI 提取成干净透明底平铺单品图（`cargo test --lib wardrobe::tests::live_import_model_outfit_photo -- --ignored`，约 46 秒）。
- **手机 H5 访问地址常驻可复制（不再只是 toast 一闪而过）**：开启手机访问后地址会一直留在界面上。
  - **常驻地址弹窗 `showWdH5Modal`**：顶部「手机访问」开启成功自动弹出；大号地址可点一下全选 / 长按复制，「复制链接」按钮复制并显示「已复制到剪贴板」；说明同一 Wi-Fi、电脑保持 Forge 开着、首次防火墙点允许；「先收着，继续开着」关闭弹窗（**不停止服务**）、「停止手机访问」明确停止。
  - **页面上方常驻地址条 `#wdH5Strip`**：开启期间一直在衣柜页顶部显示地址 + 复制链接 + 查看方式 + 停止；点地址本身也能复制；离开页面 / 重新进入（`wardrobe_h5_status` 仍 running）自动恢复。
  - **顶部「手机访问」按钮语义修正**：未开启 → 开启并弹出地址窗；已开启（`手机访问 · 已开`）→ 只打开地址弹窗，不再误点一下就把服务关掉；设置卡片保留「开启手机访问 / 关闭手机访问 / 复制链接」。
  - **测试**：Rust `wardrobe` 新增 3 条单测（长裙 / 连衣裙分类校准与 `scene` 识别、AI 提取提示词按品类、实景检测 + 白底平铺抠图含柔和投影 / 稀疏项链 / 纯白拒绝）+ 1 条 `#[ignore]` live（模特穿搭照拆解），全量 `cargo test --lib` **1018 passed / 12 ignored**；`tests/wardrobe.test.js` / `tests/ui-discipline.test.js` / `tests/entry-import.test.js` 补分类、长裙、AI 提取与手机地址常驻守卫；`scripts/ui_smoke.py` 电子衣柜全流程断言（Playwright 节选通过）：已开启点顶部「手机访问」弹出常驻地址窗且不停止服务 → 复制提示 → 关闭弹窗保留地址条 → 设置卡片关闭 → 顶部开启自动弹窗 → 弹窗内停止。

### 修复
- 懒人电子衣柜：开启手机访问后地址只出现在 3 秒 toast 里、来不及复制的问题（改为常驻地址弹窗 + 页面地址条）。
- 懒人电子衣柜：顶部「手机访问」按钮在已开启时点击会直接关闭服务的问题（改为打开地址窗；停止服务需明确点「关闭 / 停止手机访问」）。
- 懒人电子衣柜：模特穿搭照在复杂背景下只得到包含人物 / 房间背景的矩形裁片、并未真正拆出衣服的问题（逐件 AI 提取成白底平铺单品图再抠透明底，失败回退原图裁切）。

## [2.33.186] - 2026-12-29

### 新增
- **懒人电子衣柜手机版：同一 Wi-Fi 手机 H5 访问（手机只做界面，AI 仍在电脑上跑）**：能做——手机只是界面，照片拆解、专属模特生图、AI 试穿继续由电脑上的 Forge 调本机网关混元 / 豆包完成，Key 不出本机；衣柜数据与电脑共用 `~/Documents/ForgeWardrobe/`。
  - **Forge 内置轻量 HTTP 服务（`src-tauri/src/wardrobe_h5.rs` + 3 个命令 `wardrobe_h5_start` / `wardrobe_h5_status` / `wardrobe_h5_stop`，共 530 命令）**：手写 HTTP/1.1（无新增依赖），只绑 `0.0.0.0` + 随机 10 位口令路径 `/t/<token>/`（无口令 403），默认端口 18765（被占顺延 12 个）；内嵌 `resources/wardrobe-h5/{index.html,h5.css,h5.js}` 并直接复用桌面纯逻辑 `src/wardrobe.js`（分类 / 槽位 / 自动搭配 / 试穿选品顺序 / 本地缓存键）；API 全部走 `wardrobe.rs` 同一套逻辑：`api/state`、`api/import?name=`（原文 POST 图片字节 → 临时文件 → 视觉拆解归档 → 用完即删）、`api/model`、`api/model/generate`、`api/tryon`（回 `imageUrl: api/tryon/<key>.png`，不回 2MB base64）、`api/tryon/<key>.png`（key 白名单防路径穿越）、`api/item/update|remove`、`api/profile`、`api/outfit`；修复 macOS accept 继承监听 socket 非阻塞标志导致大图写到 ~327KB 被截断（`ERR_CONTENT_LENGTH_MISMATCH`）的问题（`handle_connection` 显式 `set_nonblocking(false)`）。
  - **手机 H5 页面**（暖纸拼贴风，底部三 tab）：**试衣间** = AI 试穿成片 / 专属模特大图 + 加载遮罩 + 状态条 + AI 试穿 / 重新试穿 / 自动搭配 / 换一套 / 清空 + 槽位 chips + 喜欢 / 不太喜欢 / 今天穿了；**我的衣柜** = ＋添加照片（`input type=file accept=image/* multiple`，手机相册 / 拍照）+ 搜索 + 分类 chips + 2 列卡片（缩略图 / 分类下拉 / ★ 收藏 / 移出确认）；**偏好** = 专属模特（女 / 男模特 + 重新生成二次确认）+ 偏好档案（城市 / 身材 / 不穿颜色 / 喜欢的风格）+ 关于手机版；选中单品 650ms 防抖自动 AI 试穿、同一组合本地缓存秒出；连不上电脑时给出「同一 Wi-Fi / Forge 开着」提示。
  - **桌面工具页**：头部新增「手机访问」按钮 + 工具设置新增「手机 H5 访问」卡片（开启 / 关闭、显示带口令的手机地址、复制链接、本机自测地址、同一 Wi-Fi 与系统「允许传入连接」提示）；使用方式提示补手机 H5 用法。
  - **验证**：Rust `wardrobe_h5` 4 条单测（URL 编码 / 口令路径与地址 / 内嵌资源复用 wardrobe.js / 真实 HTTP 往返：403、302、静态页、state、无生图通道人话错误、原文 POST 上传 PNG 归档 sources、改分类收藏、偏好 / 反馈、非法扩展名、移出后 sources 保留、停服后端口关闭）+ 1 条 `#[ignore]` live（真实衣柜起服务 120 秒）；Playwright 手机视口（390×844）实测真实衣柜：8 件单品、模特图 1024×1536、选「碎花抹胸上衣 + 红色长袖短款开衫 + 深蓝工装阔腿裤」命中磁盘缓存秒出 AI 试穿成片、偏好页、错口令 403；`cargo test --lib` 1015 passed / 11 ignored；`tests/wardrobe.test.js` 补 H5 命令 / 资源 / 冒烟守卫；`scripts/ui_smoke.py` 新增 `wardrobe_h5_start/status/stop` 桩与开启 → 显示地址 → 复制链接 → 关闭断言；铁律 22 加 ⑦、坑点加坑40。

## [2.33.185] - 2026-12-29

### 新增
- **懒人电子衣柜试衣重做：AI 生图专属模特全身照 + AI 真实试穿（贴合身体、方向正确）**：参考抖音「阿海说AI」介绍的 OOTDiffusion 思路（一个人 + 一件衣服 = 这个人穿这件衣服），把原来的「超现实拼贴纸娃娃模特 / 本地贴图」换成真正的 AI 生图模特 + AI 图生图试穿。
  - **专属模特（AI 生图全身照）**：进入工具自动调用「设置 → 图像生成」的通道（豆包 Seedream 或本机网关混元 `cn:hunyuan-image-alpha`）生成一张真实摄影棚全身照（正面站立、浅灰无缝背景、白色打底背心 / T 恤 + 浅灰短裤、赤脚、全身完整入镜；1024×1536 / 1664×2496），自动抹平右下角「AI生成 WORKBUDDY」水印，存 `~/Documents/ForgeWardrobe/model/<variant>-r<rev>.png`；工具设置新增「专属模特」区块（女 / 男模特 + 生成 / 重新生成，已有模特时二次确认，旧照片移到 `trash/model/` 保留不删）；换模特 rev+1，旧 AI 试穿缓存自动失效。
  - **AI 真实试穿（多图参考图生图）**：新增 `wardrobe_model_generate` / `wardrobe_model_png` / `wardrobe_tryon` 3 个 async 命令（共 527 个命令）与 `image_gen_status`；把「模特全身照 + 每件所选单品图」作为 `image` 数组一起发给图生图（本机网关 `/v1/images/edits` + `cn:hunyuan-image-alpha-edit`；豆包走 `/v1/images/generations` 的 `image` 数组），提示词逐件写清穿法——**抹胸 / 无肩带：穿在胸部、上缘在腋下水平线、下缘在腰线上方、不要上下颠倒**；挂脖系颈后、长袖穿在手臂上、**开衫穿在上衣外面前襟自然敞开**、**裤子裤腰在自然腰线、裤脚到脚踝、门襟口袋在正面**、包（腋下 / 斜挎 / 双肩 / 手提）、配饰（项链锁骨 / 耳环 / 手链 / 戒指 / 帽子）；按所选自动写「原打底衣物被完全替换、不要露出」或「只加配饰、打底保留不变」；保持模特的脸 / 发型 / 表情 / 站姿 / 身材比例 / 背景一致，只输出单人正面全身照 2:3，不要拼接图 / 边框 / 文字 / 水印；返回图先过空白检测（拒绝空白 / 纯色 / 过小）再抹水印。
  - **按组合缓存秒出**：试穿结果按（模特版本 + 按槽位排序的单品 id）缓存到 `tryon/<key>.png`（`wardrobe.json` `tryons[]` 最多 24 条，超出清最旧缓存；删单品 / 换模特一并失效）；前端另有本地 `tryonCache`，同一组合再点直接秒出不再调用生图；「重新试穿」可强制重抽。
  - **工具页重做**：`src/wardrobe-art.js` 改为「纸感拼贴相框展示 AI 模特 / 试穿成片」（内框 544×814≈2:3，`fitPhotoRect` cover 铺满不裁头脚，加载中显示进度浮层与旋转指示），不再手绘骨架 / 关节钉 / 落位贴图；`mountWardrobePage` 进页自动确保专属模特，点选单品 / 自动搭配后 650ms 防抖自动 AI 试穿，穿搭面板新增试穿状态条（试穿中 / 完成含用时与缓存提示 / 失败原因 + 重试）与主按钮「AI 试穿 / 重新试穿」；`tool:wd:model` / `tool:wd:tryon` 登记进右下角后台浮窗（离页后台生成，点回继续看）；使用方式提示 / 工具设置 / 工具箱卡片文案同步改为 AI 生图模特 + AI 真实试穿。
  - **实测**：真实调用本机网关生成专属模特全身照并试穿「碎花抹胸上衣 + 红色长袖短款开衫 + 深蓝工装阔腿裤」（24.7s）与「白色星星印花长袖上衣 + 红开衫 + 深蓝工装阔腿裤」「白色一字肩网纱连衣裙 + 银色细链项链 + 银色串珠腋下包」等组合，衣服贴合身体、方向正确、模特身份与背景一致。
  - **测试**：Rust `wardrobe` 新增 5 条单测（生图通道状态不回传 Key / 提示词含抹胸方向与叠穿穿法 / 试穿缓存键安全且随模特版本变化 / 水印抹平不动人物 / 空白图拒绝）+ 1 条 `#[ignore]` live；全量 `cargo test --lib` 1011 passed / 10 ignored；`tests/wardrobe.test.js`、`tests/ui-discipline.test.js` 第 8 节改为守卫「AI 生图模特 + AI 试穿」；`scripts/ui_smoke.py` 新增 `wardrobe_model_generate` / `wardrobe_model_png` / `wardrobe_tryon` 桩与全流程断言（自动生成模特 → 选 3 件按序试穿 → 画布换成成片 → 清空重选同组合命中缓存不重复生图 → 延迟试穿进浮窗点回 → 空白失败报错 + 重试 → 改男模重新生成二次确认）；铁律 22 改写、坑点加坑39。

### 修复
- 试衣画布大照片每帧重绘导致主线程占用偏高：漂浮装饰重绘间隔 33ms → 60ms；试衣间相框内框按 2:3 设计，全身照不再裁到头顶与脚。

## [2.33.184] - 2026-12-28

### 新增
- **工具箱新增「懒人电子衣柜」工具（第 12 个功能入口）**：解析抖音「NanXi」《懒人电子衣柜制作教程答疑！！》视频（91s：把以前的穿搭照 / 买衣服截图 / 网上穿搭拼图丢给穿搭助手，自动拆出 54 件单品并抠图 / 命名 / 分类 / 分颜色；我的衣柜 / 今天 / 搭配图鉴 / 穿搭灵感 / 自己搭 / 出差清单；搭配卡「为什么这么搭 / 还可以加 / 用到的单品」+ 今天穿了 / 喜欢 / 不太喜欢 / 换一套；「它认识你了」偏好档案），做成 Forge 新工具——**照片自动拆解多件单品归档 + 超现实艺术拼贴立体模特即时试衣（不生图、无需等待）+ 本地自动搭配**。
  - **超现实艺术拼贴立体模特（即时上身，不生图）**：`src/wardrobe-art.js` 纯 Canvas 2D 绘制 720×920——撕纸边缘、半调网点、剪报眼睛与拱窗、透视棋盘格舞台 + 圆柱展台、古典人台 + 纸片关节点 + 卷尺 / 拼贴五官、漂浮纸星与蝴蝶 + 指针视差；点选衣柜里的上衣 / 外套 / 连衣裙 / 下装 / 鞋子 / 包 / 配饰即本地 `drawImage` 拼贴上身（`SLOT_BOXES` 落位盒 contain 保比例；非抠图素材按「杂志剪报」奶白纸边 + 胶带贴纸处理；连衣裙与下装互斥），**试衣全程不调用任何生图 / 融合模型**，即点即穿。
  - **照片自动拆解 / 分类 / 归档**：`src-tauri/src/wardrobe.rs` + 7 个 async 命令（`wardrobe_state` / `wardrobe_import_photo` / `wardrobe_item_png` / `wardrobe_update_item` / `wardrobe_remove_item` / `wardrobe_save_profile` / `wardrobe_record_outfit`）；数据 `~/Documents/ForgeWardrobe/`（`wardrobe.json`、`sources/` 原图副本、`items/` 透明 PNG、`thumbs/` 缩略图、`trash/`）；视觉拆解只走本机网关（`127.0.0.1:7863`，`cn:glm-5.3-flash` 低推理优先、`cn:fast-model` 兜底；bbox 兼容 0~1 与 0~1000、同分类 IoU>0.55 去重、每张最多 8 件），视觉不可用回退本地 `heuristic_bbox` 裁切并归「其他」（可手动改分类后上身）；`wardrobe_cutout` 色度感知 + 纹理守卫洪泛抠图 + `content_band` 去手机截图黑边 + `keep_main_components` 去文字水印 + 羽化 + 主色板；移出衣柜只把应用生成的抠图 / 缩略图移到 `trash/`，原图副本留在 `sources/`，**绝不删除用户原图**。
  - **本地自动搭配 + 偏好反馈（无网络 / 无模型）**：`src/wardrobe.js` 的 `autoMatchOutfit` 综合颜色家族协调（基础色 / 同色系 / 冷暖撞色）+ 偏好档案（不穿颜色 / 喜欢风格 / 身材特点版型）+ 喜欢 / 不太喜欢 / 最近穿过 / 上一套反馈 + 收藏 + seed；缺某类单品不阻塞并明确提示；逐条中文搭配理由；「换一套」即时换组；「它认识你了」偏好（城市 / 身材 / 不穿颜色 / 喜欢风格）+ 喜欢 / 不太喜欢 / 今天穿了记录。
  - **工具页**：`mountWardrobePage`（工具箱卡片「懒人电子衣柜」`#toolboxWardrobe`，侧栏 12 个工具；紧凑标题 + 「使用方式」提示；工具设置默认收起；2:3 分栏：左我的衣柜〔搜索 / 分类 chips / 导入进度 / 2 列单品卡 + 分类下拉 + ★收藏 + 移出〕+ 右试衣间画布与可滚动穿搭面板〔自动搭配 / 换一套 / 清空 / 槽位 × / 喜欢 / 不太喜欢 / 今天穿了〕；添加图片自动拆解，离页进入右下角后台浮窗 `tool:wd:import`，点回继续）。
  - **实测归档**：用 `/Users/ysanyu/Desktop/img` 5 张测试图实跑本机视觉拆解 + 抠图归档到默认衣柜 8 件单品（深蓝工装阔腿裤 / 碎花抹胸上衣 / 银色细链项链 / 银色串珠腋下包 / 白色一字肩网纱连衣裙 / 白色星星印花长袖上衣 / 黑色波点系带挂脖吊带 / 红色长袖短款开衫）并核对抠图。
  - **测试**：Rust `wardrobe` 8 条单测 + 1 条 `#[ignore]` live；新增 `tests/wardrobe.test.js`（含「试衣不得调用生图」源码守卫）；`tests/ui-discipline.test.js` 第 8 节；`tests/entry-import.test.js` 模块顺序；`frame-atlas` / `interest-card` / `world-creator` / `zero-anim` 与冒烟工具数 11 → 12；`scripts/ui_smoke.py` 补 7 个 `wardrobe_*` 桩与电子衣柜全流程断言（画布非空白 / 选上衣裤子鞋子 3 槽上身 / 自动搭配与换一套 / 喜欢与今天穿了 / 筛选搜索 / 改分类 / 收藏 / 偏好保存 / 添加图片进浮窗点回完成 / 移出取消与确认）；铁律新增 22、坑点加坑38。

### 修复
- 后台浮窗在拆解任务不足 1 秒就完成时可能漏显：拆解开始 / 结束与 `backToToolbox()` 时显式刷新后台浮窗；穿搭面板在小窗口下超出被裁改为独立可滚动（`#wdComposePane`）。

## [2.33.183] - 2026-12-28

### 新增
- **新增「战斗打击感 6 层规范」（Forge 强制规范）**：解析抖音「还没醒er」《Godot 打击感怎么做？把这一刀拆成 6 层》视频（逐帧读幻灯片：00 基线只有 `hp -= dmg` 像砍空气 → 01 顿帧 Hit Stop → 02 震屏 Screen Shake `trauma²` → 03 受击闪白 Hit Flash → 04 击退 + 形变 Knockback & Squash → 05 粒子 + 跳字 Particles & Numbers → 06 分层音效 Layered SFX → 6 层效果 = 6 行调用），固化为**所有涉及战斗的项目与工具的统一规范**——战斗命中必须在同一个命中处理函数里按顺序触发 6 层：**01 顿帧**（0.05~0.2s，普攻 0.1s，`Engine.time_scale = 0` / Web timeScale 冻结 + 真实时间恢复，UI / 输入不卡）→ **02 震屏**（trauma 累加 clamp 1、`delta * 1.5` 衰减、`trauma²` 幅度、随机 ±30px 偏移叠加在相机基准位置）→ **03 受击闪白**（受击者变白 0.1~0.12s，`mix(c.rgb, vec3(1.0), flash)` 保留 alpha 轮廓，闪完恢复原色）→ **04 击退 + 形变**（沿命中方向 `velocity = dir * 700` / 冲量 + 阻尼、`scale = Vector2(1.4, 0.6)` 压扁后 BACK/ELASTIC tween 弹回）→ **05 粒子 + 跳字**（命中点一次性 one_shot 火花 + 冲击波环 + 伤害数字 `pos + (0, -80)` 上飘淡出，暴击 CRITICAL 更大更黄）→ **06 分层音效**（低频重击 Thump + 中频碎裂 Crack + 高频风声 Swish 三层同时播，`pitch_scale` 每次随机 0.9~1.1，连打不吞音）；含轻 / 普攻 / 重击 / 暴击·大招分级参数表、Godot 4 参考代码与 Phaser / Three / Pixi / Laya / Canvas / 造世界引擎落地速查、验收清单；**缺一层不算完成**，非战斗项目不强行套用。
  - **规范文档**：新增 `docs/combat-feel-6-layers.md`（规范全文）。
  - **Rust 模块 `src-tauri/src/combat_feel.rs`**：`include_str!` 内嵌规范全文（文档 / 提示词同源）；6 层定义 `COMBAT_LAYERS` + `COMBAT_FEEL_SHORT_RULE`；提示词 `prompt_block_for_engine` / `prompt_block_if_combat` / `combat_feel_prompt_block` / `design_card_block`（按引擎给 Godot / Phaser / Three / Pixi / Laya / Talos / Canvas 落地要点与 6 个核对项）；战斗识别 `is_combat_text`（中文子串 + 英文单词边界，避免 shop/ship 误判 hp）与 `is_combat_project`（项目描述 + 正式玩法设计卡剔除模板行与第 9/10/11 节自动注入文案 + 原型 + 前端源码；消消乐 / 跑酷等非战斗小游戏不被默认设计卡里的通用「攻击 / 敌人」字样误判）；代码核对 `code_checks` 6 项（`combatHitStop` 打击感 01 顿帧 / `combatShake` 02 震屏 / `combatFlash` 03 受击闪白 / `combatKnockback` 04 击退 + 形变 / `combatParticles` 05 粒子 + 跳字 / `combatSfx` 06 分层音效（三层中至少两层 + 音高随机）），逐层给出缺失原因与修复建议。
  - **全项目 / 全工具注入与核对**：`generator::game_design_prompt_block` 追加 `combat_feel_prompt_block`（覆盖小游戏对话 / 原型 / UI / 代码 / 一条龙代码修复等提示词）；`game_skill::skill_markdown_block` 追加 `design_card_block`（新小游戏设计卡模板常驻「## 11. 战斗打击感 6 层规范」，玩法页可见）；`game_skill::RUNTIME_CODE_REQUIREMENTS` 命中反馈条升级为 6 层规范；`game_skill::code_action_report`（`game_action_code_check`）在战斗项目中自动追加 6 项打击感核对（缺项进入 `missing` 并随回填修复提示词打回 Claude），非战斗项目不追加；`commands.rs` 小游戏对话提示词按本次用户消息判断战斗并注入，文档提炼 `distill_game_prompt` 与一条龙设计卡提示词也注入；`interest_card::build_chat_prompt`（需求 + 兴趣卡设计卡 / DESIGN.md / 数值卡判定战斗）与 `world_creator::build_chat_prompt`（需求判定战斗）同样注入 6 层规范。
  - **测试**：Rust `combat_feel` 8 条（规范文档与 6 层、战斗文本识别、Godot / Web 提示词、完整 6 层代码通过、视频基线 `hp -= dmg` 6 项全缺、漏形变 / 单层音效精确报缺、模板不误判 / 设计卡 / 原型 / 源码识别战斗、`code_action_report` 仅战斗项目追加 6 项且补齐后全过、小游戏 / 兴趣卡 / 造世界提示词注入与否）；新增 `tests/combat-feel.test.js`；`game_skill` 完整代码测试夹具补齐 6 层；`scripts/ui_smoke.py` 代码核对桩与断言同步追加 6 个打击感标签（共 20 项）。

### 修复
- 

## [2.33.182] - 2026-12-28

### 新增
- **工具库新增「零生图动画」工具（11 个功能入口）：一句话生成纯代码动画并导出 MP4，全程不生图、不用视频模型**：解析抖音「三万AIGC」《两个超绝 Skill，低成本做小动画》里两个 Skill 的思路（papercraft 纯代码 3D 立体纸雕「零生图直出、可交互纸片小世界」；lemo-anime「8 种手工材质定格动画」），做成 Forge 的两个**无生图**风格——两套引擎、运行时与 Claude 提示词都在本机，不调用任何生图 / 视频 API，不联网。
  - **立体纸雕引擎 `ForgePaper`（`src-tauri/resources/zero-anim/forge-papercraft.js`）**：纯 Canvas 2D 伪 3D 纸雕小世界——透视地面 / 起伏小路 / 河与木桥 / 农田 / 远山纸层 / 白云飞鸟 / 纸纹颗粒与暗角；角色沿路行走（7 种主角：小孩 / 狐狸 / 兔子 / 小熊 / 小猫 / 小鹿 / 小鸟）；路边 20+ 种纸片道具（小屋 / 塔楼 / 风车 / 阔叶树 / 松树 / 栅栏 / 路灯 / 木桥 / 帆船 / 篝火 / 帐篷 / 水井 / 雪人 / 小动物……）在主角走近时「从纸面翻起」（弹出 + 回弹 + 平铺垫片过渡）；白天 → 黄昏 → 月夜平滑切换（窗灯 / 路灯 / 篝火发光、星星月亮、萤火虫、昼夜色板）；字幕纸签与标题；**互动探索**：方向键 / A D 让角色沿路走，空格 / T / 点击画面切换昼夜。
  - **手作定格引擎 `ForgeCraft`（`src-tauri/resources/zero-anim/forge-craft.js`）**：纯 Canvas 2D 程序化 8 种手工材质（黏土 / 纸艺 / 铁皮玩具 / 羊毛毡 / 硬纸壳 / 木偶 / 钩织 / 拼布，各有专属纹理与描边：指纹压痕 / 纸纤维 / 铆钉高光 / 毛毡点阵 / 瓦楞条纹 / 木纹 / 针脚 / 拼布缝线）；11 种角色（企鹅 / 小熊 / 兔子 / 小猫 / 小鸡 / 小恐龙 / 青蛙 / 狐狸 / 小孩 / 章鱼 / 小鸟）+ 18 种道具 + 11 种布景（房间 / 厨房 / 天空 / 海边 / 森林 / 田野 / 雪地 / 夜空 / 太空 / 舞台 / 小街）；12 步/秒定格表演（`popIn` / `jump` / `hop` / `wave` / `nod` / `wobble` / `spin` / `shake` / `happy` / `sad` / `sleep` / `walkTo` / `look`）+ 手工抖动 boil + 定格步进相机推近。
  - **运行时 `forge-anim-runtime.js`**：预览播放 / 暂停 / 拖动进度 / 互动模式切换；**确定性逐帧自检 probe**（等距 6 帧缩略采样：亮度标准差 / 颜色数判空白、帧差判运动、尺寸 / 时长 / 帧率核对）；**逐帧导出**（按 8 帧一批 `toDataURL` → postMessage 给父页 → Rust 落盘 → ack 流控）；错误上报；严格 CSP 注入（`default-src 'none'`、禁 `connect-src` / 外链脚本 / 图片字体仅 data:）。
  - **后端 `src-tauri/src/zero_anim.rs` + 7 个 `async + spawn_blocking` 命令**（`zero_anim_state` / `_create` / `_read` / `_chat` / `_save_check` / `_write_frames` / `_encode_video`）：作品存 `~/Documents/ForgeZeroAnim/<id>/`（`work.json` 元数据、`scene.js` + `storyboard.md`、`engines/` + `examples/` + `ENGINE_API.md` + `index.html` 供 Claude 阅读、`exports/` 导出 MP4）；`zero_anim_read` 内联运行时 + 两套引擎 + `scene.js`（`</script` 转义）+ CSP 返回组装 HTML；静态检查（风格对应 define / 禁外链 / 禁 `Math.random`、`Date.now`、`new Date`、`performance.now` 等非确定源 / 禁 TODO 占位 / 大小上限）；Claude 提示词强制「零生图、只写 scene.js + storyboard.md、规格一致、`node --check scene.js`」并附 `ENGINE_API.md` + 示例（预授权 `Bash(node:*)`）；`zero_anim_write_frames` 校验 base64 / JPEG·PNG 魔数 / 大小并顺序落盘到临时帧目录；`zero_anim_encode_video` 调本机 `ffmpeg`（libx264 / yuv420p / faststart）→ `ffprobe` 校验尺寸 / 时长（`judge_video_meta`）→ 清理本工具自己的临时帧目录 → 写导出记录（保留最近 10 条）；作品目录越界拒绝（`resolve_work_dir`）；所有帧 / 临时文件只写本应用临时目录，不删任何用户文件。
  - **工具页 `mountZeroAnimPage`（工具箱卡片「零生图动画」，工具库 10 → 11）**：紧凑标题栏 + 「使用方式」tip（`.vt-tip-pop` 可滚动）；「工具设置」默认收起（Claude / ffmpeg / ffprobe 环境检查 + 工作目录 + 零生图说明）；**2:3 左右分栏**——左「作品记录」（状态徽标 自检通过 / 自检未通过 / 待自检 / 未生成 + 上次导出 + 打开目录）+ 底部「新建动画」；右上「展示效果」（`成片预览` / `分镜脚本` / `生成过程` 页签；预览 iframe `sandbox="allow-scripts"` + `data:text/html` URL + 无 `allow-same-origin`；播放 / 暂停 / 进度条、互动探索 / 返回成片、导出 MP4、作品目录；自检结果 + 原因清单 + 6 帧采样缩略图 + 「重新自检」；导出进度 / 成功（打开视频 / 在访达中显示）/ 失败重试；旧导出快捷打开）；右下「Claude 输入」（新建可选 立体纸雕 / 手作定格 + 材质 + 画幅 16:9 / 9:16 / 1:1 + 时长 6/8/10/12/15s + 帧率 24/30fps，示例灵感一键填入；修改时锁定规格；发送即清空；「查看思考过程」`data-think-open="za"` 走统一弹窗，页面内不展示思考）。
  - **自检把关 + 自动修复**：前端 `probeVerdict`（`src/zero-anim.js`）判 空白 / 静止 / 报错 / 尺寸·时长·帧率不一致；未通过时自动以 `mode=repair` 让 Claude 修 `scene.js`（最多 2 轮），仍失败明确列出原因并禁用导出（**绝不把空白 / 静止画面当成功**）；自检结果持久化到 `work.json`；导出前强制要求自检通过 + ffmpeg 就绪。
  - **后台浮窗与重挂载**：`bgToolTasks` 新增 `tool:za:chat`（Claude 生成 / 自动修复）、`tool:za:probe`（自检）、`tool:za:export`（逐帧导出 / 编码）；生成 / 自检 / 导出中途离开工具页会收进右下角浮窗，点回来继续（后台完成时自动打开预览并自检；离页导致导出中断给出明确提示）。
  - **测试**：Rust `zero_anim` 16 条单测（规格 / 命名 / 静态检查 / HTML 组装与转义 / 提示词 / 分镜标题 / 作品读写与路径越界 / 帧校验与写入 / ffprobe 判定 / 导出命名 / 真实 ffmpeg 编码校验 + 2 条 `#[ignore]` live Claude 生成验证）；新增 `tests/zero-anim.test.js`（枚举 / 归一 / 自检判定 / 修复请求 / 导出摘要 / 命令与样式守卫）；`tests/entry-import.test.js` 同步 `zero-anim` 模块顺序；`tests/ui-discipline.test.js` 增补零生图动画纪律断言；`tests/frame-atlas.test.js` / `tests/interest-card.test.js` / `tests/world-creator.test.js` 同步 11 个工具；`scripts/ui_smoke.py` 增补零生图动画全流程（真实引擎 iframe 预览 → 自检通过 → 播放 / 拖动 / 互动探索 → 分镜 / 生成过程 / 思考弹窗 → 真实逐帧导出 48 帧 + 编码桩 + 打开视频 → 新建手作定格竖屏 → 后台浮窗 → 空白画面自动修复 1 轮通过 → 修复上限 2 轮仍失败禁止导出）。

### 修复
- 

## [2.33.181] - 2026-12-27

### 新增
- **工具页标题栏统一紧凑 + 详细说明收进「使用方式」**：所有工具页头只保留「返回工具库 + 图标标题 + 使用方式（info）提示」，去掉多行长副标题（抖音兴趣卡 / 抖音造世界 / 画风志 / 骨架运动图鉴 / 磁盘空间 / UP 主作品解析 / 技能·工具嗅探）；使用方式弹层 `.vt-tip-pop` 加 `max-height: min(70vh,540px)` 支持长说明滚动；外观与短视频解析导出一致。
- **工具箱卡片等高**：`.toolbox-grid` 行高一致（`grid-auto-rows:1fr`）、`.toolbox-card` 保持方形并 `overflow:hidden`、`.toolbox-desc` 固定三行高度 + 三行截断（`height:49.5px; -webkit-line-clamp:3`），不再有的高有的低；缩短「抖音造世界」卡片描述避免截断。
- **所有工具工作时退出工作区 → 进右下角后台浮窗**：`bgToolTasks()` 新增 抖音兴趣卡（安装 / 列表 / 拉取 / 等待授权登录 / 读素材计划 / 生图 / verify / 截屏 / Claude 协作）、抖音造世界（技能安装 / Claude 协作）、磁盘空间（扫描 / 清理）以及角色质量检查 / 动画闸门 / 动捕体检 / 动作修正闸门 / 导入前闸门；修复兴趣卡 / 造世界被点浮窗重新挂载后旧流式回调打不到新 DOM 的问题（`activeChatOut` / `activeAll` 桥接到当前挂载重绘），点回浮窗可继续看协作进度与结果；冒烟补兴趣卡协作中退出→浮窗→点回全流程断言。
- **Claude 对话框统一纪律**：
  - **发送即清空**：抖音兴趣卡、抖音造世界、UI 单页修改、短视频解析、Blender 3D、Sculta、UP 主解析、技能嗅探的输入框在提交时立即清空（项目对话 / 原型修改原有行为保持）。
  - **思考过程统一弹窗**：新增 `openThinkingModal` / `updateThinkModal`（200ms 刷新、自动贴底、复制、Esc 关闭）与统一按钮「查看思考过程」（`data-think-open=chat|proto|ui|ic|wc|tapdfix|codereview`），放在各 Claude 输入框上方 / 面板头部；页面内不再展示思考过程——移除对话消息 `.think` 块、原型 / UI 进度面板思考区（过程浮窗窄条改名「运行过程」）、兴趣卡 / 造世界展示区思考块、TAPD 修复控制台与代码审查面板的思考块。
- **兴趣卡严格按资产风格生成 + 输入上方固定高度资产区 + 默认开启音效**：
  - 提示词硬性约束：`interest_card.rs::build_chat_prompt` 的资产风格段升级为「必须严格按这份资产风格预设生成」（配色 / 造型 / 材质 / 笔触 / 光影 / 字体 / 圆角一致，不得混入其它风格，优先使用美术资产页确认的素材）；`interest_card_studio.rs::asset_prompt` 同样强制「必须严格遵循的资产风格预设」；新增默认开启音效纪律（BGM `BgmConfig.auto_play=true` + 交互音效，除非需求明确关闭）。
  - 新增命令 `interest_card_design_assets`（`interest_card_studio::design_assets`：只读扫描工程 `design-src/` 图片，返回缩略 data URL，不写盘不删文件）；兴趣卡协作页「展示效果」顶部新增 `#icEffectAssets` 资产区（固定高度 112px、超出滚动）：合并展示 `.forge/interest-card-assets` 已生成素材与 `design-src` 工程素材，并在切回协作页 / 生图 / 协作完成后自动刷新；美术资产页提示同步强调「严格按所选资产风格生成」。
- **测试**：新增 `tests/ui-discipline.test.js`（统一纪律静态守卫）；`tests/interest-card.test.js` / `tests/world-creator.test.js` 更新为弹窗思考过程 + 输入清空 + 资产区 + 严格风格 / 默认音效；`scripts/ui_smoke.py` 同步（思考过程弹窗、资产区、输入清空、浮窗、页面内无思考过程、`interest_card_design_assets` 桩）；Rust 新增 `design_assets_scans_design_src_images_and_asset_prompt_is_strict` 单测，`cargo test --lib` **976 passed / 0 failed / 6 ignored**。

### 修复
- **兴趣卡「旷野哥布林」审核打回复检**：先 `interest-card-cli push` 拉取沙箱侧用户最新改动（结算录像 / 分享、`capture.ts`、`landing_behavior: continue` 等）并提交本地：修复 `capture.ts` 的 `stopCapture` 超时后未释放 `recorder` 引用导致后续无法再开录的 bug；卡面顶栏「最高」文字对比度由 tertiary 提到 secondary、11px 小字（连斩 / 点按提示 / 结算统计标签）统一提到 12px 并提高结算统计标签对比度；落地页「保存视频」无录像时文案区分结算后 / 真机并给 `stopCapture` 补 catch；`interest-card-cli verify --json` 通过（exitCode 0 / All validations passed），卡面（face）与落地页（full）截图复核无乱码 / 占位符 / 溢出裁切 / 文字堆叠；已 `push` 到沙箱（commit `38a10e8`）。

## [2.33.180] - 2026-12-27

### 新增
- **工具库新增「画风志 Frame Atlas」工具（32 种画风 AI 技能包 + 预制 Forge 风格参考样图）**：把公开仓库 `lhlGitHub/frame-atlas`（画风志 · Frame Atlas，策划整理 Hailey；两辑 32 种画风 / 33 张参考图 / 33 段画面复现 + 32 条动态建议 + 19 条负面词，保留原作者署名与来源链接）内置进 Forge，并同步安装到本机 `~/Documents/ForgeInspiration/frame-atlas/` 与 Claude 技能 `~/.claude/skills/frame-atlas/`：
  - 新增纯逻辑模块 `src/frame-atlas.js`（32 种画风数据 + 提示词分组 `atlasPromptTabs` / 用法 `atlasUsageSteps` / 来源分类筛选 `filterArtStyleCards` / 预设卡片归一 `normalizePresetCard` / 图鉴数据 `presetsForPicker`）+ `tests/frame-atlas.test.js`；参考图缩略（768×432 webp）与大图（1280w webp）放在 `public/frame-atlas/atlas/`。
  - 工具页 `mountFrameAtlasPage`（工具箱卡片「画风志 Frame Atlas」，工具库 9 → **10 个工具**）：顶部「全部 / 预制 · Forge 预设 / Frame Atlas 包」来源分类 + 关键词搜索 + 辑数 / 媒介筛选 + 「随机看一个」；卡片网格与工具箱同密度（`minmax(168px, 1fr)`，1360 窗口下同为一排 5 张）、等高、上图下文（参考图 + 名称 + 关键词 + 描述 + 色板，双图画风带「双图」角标）；点击卡片打开详情弹窗：大图（双图可切换参考图并对应不同画面复现词）、色板（点色号复制）、美术拆解 / 标签、用法（换题材 / 研究原图 / 做短片 / 用于 Forge）与提示词页签（通用风格词 / 画面复现 / 动态建议 / 视频动态 / 负面提示词，一键复制）；上一种 / 下一种、Esc 关闭、方向键切换。
  - **预制（Forge 预设）分类**：13 个已有美术风格预设（10 个游戏美术风格 + 3 个设计规范）按预设描述用本机图像网关生成参考样图（1280×720 webp + 768×432 缩略图，存 `public/frame-atlas/presets/`），在工具页「预制 · Forge 预设」分类独立展示（参考样图 + 预设描述 + 色板 + 视觉拆解 / 适合品类 + 风格配方提示词）；自定义预设以占位卡展示。
- **所有 AI 美术风格预设弹窗显示参考图与描述**：新增「预设图鉴」弹窗（`openPresetPicker` / `presetPickerCardHtml`）——资产页 `#alPreset`、兴趣卡 `#icStyle` / `#icAssetStyle`、原型 `#protoPresetSel`、UI `#uiPresetSel` 点击（或键盘 Enter / 空格 / ↓）打开图鉴：卡片显示参考样图 + 名称 + 分类徽标 + 描述 + 色板，当前项高亮，点卡片即选用并回写下拉值、触发原 `change` 逻辑（兴趣卡资产风格 / 设计规范切换 / 资产页应用风格均照旧）；兴趣卡两个带默认项的下拉提供「跟随兴趣卡技能 / 不指定风格」空选项卡片；设计规范预设图鉴只列设计规范（不混入游戏美术风格）；底部可直达「画风志」工具。原有原生 `select` 保留（Playwright `select_option` 与既有逻辑兼容）。
- `scripts/ui_smoke.py` 同步：桩数据补充预设提示词 / palette、`10 个工具` 断言、预设图鉴弹窗断言（参考图 / 描述 / 可滚动 / 点选回写 / 设计规范不混入游戏美术）、画风志工具全流程断言（等高同密度网格 / 三类来源分类 / 搜索 / 媒介筛选 / 详情与复制提示词 / 202 双图切换 / 预制预设详情）；`tests/entry-import.test.js` 同步 `frame-atlas` 模块顺序，`tests/interest-card.test.js` / `tests/world-creator.test.js` 同步 10 个工具。

### 修复
- 

## [2.33.179] - 2026-12-27

### 新增
- **兴趣卡工作台：把「小游戏那一套」搬过来（美术资产库 / 质检·验收 / 玩法设计卡·数值卡）**：抖音兴趣卡工具页新增 4 个页签——**协作**（现有）/ **美术资产** / **质检 / 验收** / **玩法设计卡 · 数值卡**；后三个页签针对当前选中的卡片工程，未选工程时给出「去协作页签选作品」入口；所有 Forge 数据只写 `<卡片工程>/.forge/`（自动补进工程 `.gitignore`，避免被 `interest-card-cli push` 同步、不删用户文件）：
  - **美术资产库（素材库）**：`interest_card_assets_*` 系列命令 + `.forge/interest-card-assets.json` + `.forge/interest-card-assets/`。**从 DESIGN.md 的「素材计划」表解析素材清单**（`parse_design_asset_table`：ID / 用途 / 比例 / 透明底 / 分类猜测，与已有记录合并保留已生成状态，可重复读取）；**生图**走小游戏同款通道（`doubao_config_from` 豆包 / 本地代理网关 + `game_asset_library::doubao_generate_image`）+ 选中的资产风格预设（`design_presets::preset_prompt_with`）→ **透明底自动抠图**（`game_cutout::cutout_to_transparent`，非纯色底保留原图并提示）→ 质检记录（尺寸 / 透明底 / 是否纯色底）；逐张生成即时落盘 + `Channel` 进度提示（正在生成 1/N…）、单张失败不影响其它；界面显示缩略图（保留透明的 data URL 预览）/ 分类 / 比例 / 状态 / 检查项与问题，可单张生成 · 重新生成 · 生成全部待生成 · 确认 / 取消确认 · 移除记录 · 手动添加（名称 / 用途 / 分类 / 比例 / 透明底）· 风格下拉（与协作页签资产风格共用）；确认素材通过提示词块告诉 Claude「确认文件在 `.forge/interest-card-assets/…`，写进卡片要用 `interest-card-cli transfer-file` 上传」。
  - **质检 / 验收**：`interest_card_qc_*` 命令 + `.forge/interest-card-qc.json`。**运行 verify**（`interest-card-cli verify --json`，解析 ok / summary / issues 并保存原始输出，通过自动勾选清单 verify 项、不通过取消勾选）；**截取卡面截图**（`interest-card-cli browser open --shot card --json`，从回执收集截图文件并返回缩略预览）；**验收清单** 默认 6 项（verify 通过 / 看过卡面截图无遮挡溢出错位 / 素材已 transfer-file 上传并用 https 引用 / 核心交互可完成一局 / 文字完整可见按钮可点 / 真机预览确认），勾选自动保存；**「把未通过项回填到 Claude 输入框」** 自动切回协作页签并填入修复提示。
  - **玩法设计卡 · 数值卡**：`interest_card_design_*` / `interest_card_balance_*` 命令 + `.forge/interest-card-design.md` / `.forge/interest-card-balance.json`。玩法设计卡 Markdown 编辑（默认模板 / **从 DESIGN.md 摘一版**：核心玩法与交互、视觉方向、素材计划），保存非空 ≤20000 字；数值卡 5 个分组（核心规则 / 计分 / 难度 / 奖励与反馈 / 其他）、默认 6 条模板参数（通关目标分 / 步数·时长上限 / 基础分 / 连击系数 / 难度递增 / 通关奖励）、表格内联编辑（增删行）、**保存前校验**（空 key / 重复 key / 空名称 / 非数字 / 上下限倒置 / 越界，error 时拒绝写盘并列出问题与修复建议）；**三块设定都会注入 Claude 协作提示词**（`interest_card_studio::prompt_block`：玩法设计卡 + 已校验数值卡 + 素材库清单（状态/文件/用途/透明底）+ 未完成验收项；仅当选中已有卡片工程时注入）。
  - Rust 新增 `src-tauri/src/interest_card_studio.rs`（15 个 `async + spawn_blocking` 命令）+ 5 条单测（设计卡读写 / 从 DESIGN.md 摘录、数值卡校验与保存、素材计划表解析、素材增删确认、验收清单与提示词块）；`cargo test --lib` **975 passed / 0 failed / 6 ignored**；前端新增工作台页签与三块面板（`.ic-tab*` / `.ic-asset-*` / `.ic-qc-*` / `.ic-design-*` / `.ic-bal-*` 样式），`scripts/ui_smoke.py` 补 15 个桩 + 三页签断言（素材计划→选风格生成→确认→手动添加；verify→截图→勾选保存→回填；设计卡摘录保存→数值卡空 key 拦截→修正保存）；`tests/interest-card.test.js` 补源码守卫；`npm run build`、JS 测试、Playwright 工作台全流程与旧流程回归通过。

### 修复
- 

## [2.33.178] - 2026-12-27

### 新增
- **工具库新增「抖音造世界」工具（造世界编辑器 / douyin-world CLI）**：按官方《安装造世界编辑器》说明完成本机安装（造世界编辑器 1.0.105 → `/Applications/造世界编辑器.app`，自带 `douyin-world` CLI + `~/.local/bin/douyin-world` 软链；`doctor --json` 通过；`setup skill install --for claude` 已为 Claude 接入 `douyin-game-creator` 技能），并在工具箱新增第 9 个工具入口：
  - 新增 `src-tauri/src/world_creator.rs` + 5 个 `async + spawn_blocking` 命令：`world_creator_state`（只读汇总 CLI 路径/版本、`doctor --json` 检查项 [`ok` 三态 true / "warn" / false]、Claude Skill 状态 [`setup skill status --json` 的 claude 项]、`instance list`、`project list`）、`world_creator_skill_install`（`setup skill install --for claude`，180s 超时，失败提示授权窗口 / 终端命令）、`world_creator_guide`（`guide <topic> --json`，主题白名单）、`world_creator_help`（`--help` + 版本）、`world_creator_chat`（Claude CLI 按造世界技能协作：`Bash(douyin-world:*)` 预授权；`mode=new` 在 `~/Documents/ForgeWorlds` 新建 / `mode=edit` 修改选中项目目录；提示词要求先读 `douyin-game-creator/SKILL.md` 与 `guide workflow`、**非交互场景没有 question 工具 → 场景生成模式（高品质/标准）与星光消耗确认必须在回复里用文字列出并停下等用户确认**；不读密码/验证码/Cookie/令牌、不删用户文件、报错说原因与下一步）。
  - 新增纯逻辑模块 `src/world-creator.js`（doctor 三态归一汇总 / Skill 状态与 `skillReady` / 项目归一兼容 `projectPath`·`projectRoot`·`name`·`projectName` / 状态与指南归一）+ `tests/world-creator.test.js`（含源码守卫）。
  - 工具页 `mountWorldCreatorPage`（工具箱卡片「抖音造世界」，工具库 9 个入口）：布局与抖音兴趣卡一致——顶部「工具设置」默认收起（摘要：环境就绪 / Skill 已接入 / 项目数），展开后可看 环境检查（doctor 检查项 + 未安装时给出官方安装命令复制 + 官方安装说明链接）、接入 Claude Skill（安装/修复按钮 + 输出日志）、登录造世界编辑器（打开编辑器按钮 + 抖音扫码登录提示，不发送密码/验证码/Cookie/令牌）、工作流指南（选主题读 `guide` Markdown）；主区分栏 2:3——左「我的项目」+ 底部「＋ 新建世界 / 游戏」（默认新建），右侧上方「展示效果」（思考过程固定 110px 小高度内部滚动并自动滚到最新 + 工具调用 + 回复回执）、下方「Claude 输入」；点左侧项目切修改模式（右侧显示「修改项目：名称 · 目录」）；顶部造世界版本 chip、CLI 帮助弹窗、官方安装说明入口。
  - 工具箱新增「抖音造世界」卡片，侧栏工具库角标更新为「9 个工具」；`scripts/ui_smoke.py` 补桩（`world_creator_*`）与断言（工具库 9 个入口 + 造世界页：设置默认收起 / 2:3 分栏 / 默认新建 / Skill 安装 / 打开编辑器 / 读指南 / 选项目修改 / 思考小高度滚动 / 新建与修改协作）；`tests/entry-import.test.js` 同步模块顺序；`README.md` 补工具说明。
  - Rust 新增 `world_creator` 6 条单测（pick_json 噪声输出 / doctor 三态 / Skill linked 与 missing / 项目数组解析 / 指南主题白名单 / chat 提示词含确认规则与安全约束）；`cargo test --lib` **970 passed / 0 failed / 6 ignored**；`npm run build`、`node tests/world-creator.test.js`、`node tests/interest-card.test.js`、`node tests/entry-import.test.js`、Playwright 造世界全流程交互检查通过。

### 修复
- 

## [2.33.177] - 2026-12-26

### 新增
- **抖音兴趣卡工具页改版**：环境检查 / 第 1-3 步收进「工具设置」默认收起；第 4+5 步按 2:3 左右分栏，交互改为「默认新建 + 点左侧历史修改」：
  - **工具设置（默认收起）**：顶部折叠条显示摘要（环境 x/y · 已安装 / 未安装 · 已登录 / 未登录 · 技能已读取 / 未读取）与「展开 / 收起」；展开后是环境检查 + 第 1 步安装 CLI 与配套技能 + 第 2 步登录授权 + 第 3 步读取技能（流程与之前一致，错误 / 命令原样给出、扫码只在明确要求时）；展开区自身可滚动（`max-height: min(56vh, 600px)`），不挤掉下方分栏。
  - **左右 2:3 分栏**：左栏上方「作品记录」（`list --json` 最近更新最多 10 张、关键词搜索 / 刷新 / 复制 Markdown 列表 / 本地工程列表），下方「＋ 新建兴趣卡」按钮；右栏上方「展示效果」，下方「Claude 输入」。
  - **默认新建 / 选历史即修改**：进入工具默认是新建模式（左栏底部「新建兴趣卡」高亮，右侧「新建」徽标 + 新建位置提示）；点左侧作品记录里的历史卡 → 已拉取直接用本地工程、未拉取自动 `pull` 到本地 → 切到修改模式（右侧显示「修改 · 历史作品名 · 工程目录」）；本地工程列表点击同样切修改。
  - **展示效果**：思考过程固定小高度（`pre max-height: 110px` 独立滚动、每次更新自动 `scrollTop = scrollHeight` 滚到最新，可折叠），另有工具调用 chips、Claude 回复（Markdown）、完成回执；整个效果区独立滚动。
  - **Claude 输入可配「资产风格」**：下拉列出设计规范预设 + 10 个游戏美术风格预设（默认「跟随兴趣卡技能」），选择后记住（localStorage）；提交时取对应预设提示词随 `interest_card_chat` 新的 `style` 参数传给后端，`build_chat_prompt` 在【用户需求】前注入【资产风格】段（截断 4000 字，与技能规范冲突时以技能为准）；输入区不再有模式切换（由左侧选择决定），提示文案随新建 / 修改变化。
  - 提示行 / 空态改为块级流式排版（修 `.ic-hint` 内行内 `code` 被 flex 拆成竖列）。
- Rust 新增 `build_chat_prompt` 风格注入断言（未选风格不出现风格段 / 选中注入且位于需求前 / 过长截断）；`cargo test --lib` **964 passed / 0 failed / 6 ignored**；`npm run build`、`node tests/interest-card.test.js`、`node tests/entry-import.test.js`、Playwright 改版交互检查（默认收起设置 → 展开完成 1-3 步 → 收起 → 读列表 → 点历史自动拉取并进入修改 → 选资产风格协作 → 思考过程小高度自滚到底 → 新建模式协作）通过；`scripts/ui_smoke.py` 同步断言（2:3 分栏比例、设置折叠、默认新建、选历史修改、风格参数、思考高度与滚动）。

### 修复
- 

## [2.33.176] - 2026-12-26

### 新增
- **工具库新增「抖音兴趣卡」工具（interest-card-cli）**：按官方《抖音兴趣卡 CLI 安装指南》（`…installation-guide.md?c=zhendi`）走完 6 步，工具库共 **8 个功能入口**：
  - **环境检查**：Node.js ≥ 22 / npm / npm 官方源连通性 / `interest-card-cli` / 技能入口 / Claude CLI，每项展示状态、详情与下一步，可「重新检查」。
  - **第 1 步 安装 CLI 和配套技能**：`npx -y --registry https://registry.npmjs.org/ --@open-dy:registry=https://registry.npmjs.org/ @open-dy/interest-card-cli@beta install --skip-login --json --channel zhendi`（渠道码自动取自指南链接 `?c=`；`--registry` 与 `--@open-dy:registry` 都不省）；实时回显日志；`ok:false` 且带 `error.details.installCommand` 时**原样展示原始安装命令 + 复制按钮**让用户终端执行；成功后回显版本 / CLI 路径 / 装了技能的 Agent / `data.entrySkill`。
  - **第 2 步 登录抖音创作者中心**：`interest-card-cli login --json` —— `awaiting_authorization` **原样展示 `userMessage` + 授权链接 + 过期时间**，后台自动跑 `login --wait --link-sent --json` 等待确认并自动继续；`previousAttempt` 给出原因与新链接提示；只有用户明确要扫码才走 `--qr`（展示二维码图片 +「我已扫码确认，重新检查登录」）；已登录直接通过（与旧 CLI 登录态共用）；错误码 / 原因 / 下一步齐全；不读取、拼接或要求用户提供 Cookie。
  - **第 3 步 读取兴趣卡技能**：读取 `data.entrySkill` 并渲染 SKILL.md 正文 + 同目录文件列表（不需要重启）。
  - **第 4 步 列出 / 拉取兴趣卡**：`list --json` 按最近更新排序，最多展示 10 张（名称可点打开创作者中心、显示更新时间，行格式同指南 `1. [name](url)（updatedAtText）`，支持复制单行 / 复制 Markdown 列表）；支持关键词搜索与刷新；空列表提示可直接新建或去创作者中心；`pull <id> ./<目录> --json` 拉取到 `~/Documents/ForgeInterestCards`（重名自动换名、绝不覆盖），拉取后自动设为协作工程；本地工程列表可切换 / 打开目录。
  - **第 5 步 AI 协作**：修改已拉取工程 / 新建一张兴趣卡两种模式；把需求交给本机 Claude CLI 按兴趣卡技能生成 · 修改 · 发布，流式展示思考 / 工具调用 / 正文 / 完成回执；发布属对外动作，只有用户明确写「发布」才执行；完成后刷新本地工程与环境。
  - 顶部：渠道码 chip、CLI 帮助弹窗（`interest-card-cli --help` 与版本）、官方安装指南入口；工具页采用统一 `vt-page-head` + `vt-page-body.vt-stack` + 独立滚动区 + 返回工具库；新增 `src/interest-card.js` 纯逻辑模块（状态 / 登录 / 安装 / 列表归一 + `loginGuide` 等）与 `tests/interest-card.test.js`；Rust `interest_card.rs` + 9 个命令（`interest_card_state` / `_install` / `_login_start` / `_login_wait` / `_skill` / `_list` / `_pull` / `_help` / `_chat`）全部 `async + spawn_blocking`，状态只存本机应用数据目录（不存任何令牌）。
  - `scripts/ui_smoke.py` 同步桩与断言（工具库 8 个入口 + 兴趣卡全流程：帮助弹窗 → 安装失败给出原始命令 → 安装成功 → 登录授权等待 → 扫码 → 读技能 → 列表搜索 → 拉取 → AI 协作修改/新建）；`cargo test --lib` **964 passed / 0 failed / 6 ignored**；`npm run build`、`node tests/interest-card.test.js`、`node tests/entry-import.test.js`、Playwright 交互检查通过。
- 工具箱新增「抖音兴趣卡」卡片；侧栏工具库角标更新为「8 个工具」；README 补充工具说明。

### 修复
- 

## [2.33.175] - 2026-12-26

### 新增
- **代码页「一键部署」（WorkBuddy 云服务 CloudStudio）**：
  - 新增 `src-tauri/src/cloud_deploy.rs`：复用 WorkBuddy 内置 `cloudstudio-deploy` 技能同款协议——识别 / 自动构建静态站点（`dist` / `build` / `out` 等白名单，`frontend` 等子目录也扫描；有 `package.json` 的 build 脚本时自动安装依赖并构建，纯静态站点用根目录 `index.html`）→ tar.gz 打包 → PaaS 控制面创建工作空间 / 取 session token → 数据面等待沙箱就绪 → 上传内置静态文件服务 `_serve.js` + 部署包并解压 → 写自启动配置并启动静态服务 → 取分享链接并校验可访问；有上次的工作空间时复用它更新站点，失败回退新建。
  - 新增 3 个命令：`workbuddy_deploy`（`async + spawn_blocking`，日志只记结果不回显 Key）、`workbuddy_deploy_state`（是否已配置 Key / 环境 / 上次部署记录）、`workbuddy_deploy_set_config`（Key 只写本机 0600 `forge-config.json`，可清空，界面只回是否已配置）；部署记录落 `<项目>/.forge/deploy.json`（`shareLink` / `dataPlane` / `spaceKey` / `verified` / 目录 / 时间）。
  - 代码 tab 顶部新增「一键部署」按钮：未部署显示「一键部署」，部署中显示转圈，**成功后按钮切换为部署地址（绿色），点击直接打开**；旁边出现「重新部署」把最新代码重新构建并更新到云端。设置页新增「云服务部署（WorkBuddy CloudStudio）」区块（API Key / 外部 · 内网 IOA 环境 / 清除 Key），默认只读回是否已配置；未配置 Key 时点部署会提示去设置里填写。
  - 失败报错说清原因与下一步（缺 Key / 找不到可部署静态站点 / 依赖安装或构建失败 / 鉴权失败 / 网络与代理 / 沙箱未就绪）。
- Rust 单测新增 `cloud_deploy` 6 条（含本地 mock 云服务完整协议：首次新建工作空间 → 记录落盘 → 再次部署复用工作空间 → 错误 Key 鉴权提示）；`cargo test --lib` **964 passed / 0 failed / 6 ignored**；`npm run build`、`node tests/entry-import.test.js`、Playwright 代码页一键部署交互检查通过；`scripts/ui_smoke.py` 同步补桩与断言。

### 修复
- 

## [2.33.174] - 2026-12-26

### 修复
- **消消乐棋子错切 / 多份拼图根因修复（单图资产 vs 图集规格不一致）**：
  - 根因：设计卡写「方块图集 3 列 × 2 行 = 6 帧（整图 384×256）」；资产规划却把 6 色方块拆成 6 个独立 `prop`（`block-red` 等），usage 里又照抄「3 列 × 2 行图集中的 1 格 / 整图 384×256」→ 生图模型把每个方块画成多份复制 / 网格拼图（红碗 3×3、玉佩 3×2…）；UI 生成又把每个 `block-*.png` 当 3×2 图集，写 `.bk{background-size:324% 324%; background-position:2.5% 2.5%}` 只裁左上角一小块 → 棋盘每格都是碗 / 玉佩 / 毛笔的局部放大碎片（30 个对局页都有 `.bk` 这条错误规则）。UI 校验只查占位符 / 引用 / 铺满 / 阴影，没查「单图被当图集裁切」，所以坏了也放行（只拦下 2 个特效页整张铺满）。
  - 资产规划提示词：方块 / 棋盘元素明确二选一且必须自洽——方案 A 逐色 1 条单张独立方块图（usage 禁止抄「3 列 × 2 行图集 / 整图 384×256 / 第 N 格」）；方案 B 合并 1 条图集（写清 6 格顺序）且不能再列单色条目。
  - 生图前 `sanitize_single_asset_usage`：非动画单图资产（角色 / 场景 / 道具）自动剔除用途里的图集规格子句并追加「只画 1 个完整主体（单个方块 / 道具），禁止多个副本 / 多格图集 / 重复排列 / 网格线」；`doubao_prompt_with_actions` 对旧资产重新生成同样生效；道具类 category_hint 强化单主体要求。
  - UI / 资产提示词新增 `SINGLE_ASSET_USAGE_RULES`：非动画资产每个文件是一张完整单图，直接 `<img>` 或 `background-size: contain / cover` 整张显示，禁止对单个文件用 `background-size: 200%+` / 负 `background-position` 当图集裁切；只有 anim_type=spritesheet / skeleton 的动画资产才按 demoRows × demoCols 切帧；设计卡里的图集规格与资产库文件冲突时以资产库实际文件为准。
  - UI 校验新增 `single_image_crop_issues_for_html`：解析 `<style>` 规则，对已确认角色 / 场景 / 道具文件出现在 `background-image` 且继承 / 自身规则 `background-size > 150%` 时判「把单张非动画资产当图集裁切」并阻断（整张 contain / cover 不误报）。
  - **原型 / UI 页面清单去噪**：`ui_design` 原型转 UI 只列玩家真正会看到的界面 / 业务状态，原型里为说明而写的敌人图鉴 / 技能弧线 / 特效提示词 / 颜色 / 时长等设定资料页不再当 UI 页面；一条龙第 2 步 brief 同步要求设定写进玩法设计卡 / 原型说明，不要单独做成原型页面（避免再次膨胀成 66 页）。
- 备注：本次只修流程与门禁；「方块斗恶龙」旧产物需按新规则重做——先重新生成 6 色方块资产（单图、不写图集规格）再重新生成对局类 UI 设计稿。

### 测试
- Rust 新增 `game_asset_library::tests::single_image_usage_strips_atlas_spec_and_ui_design_crop_is_rejected`（图集规格剔除 + 单主体约束 + 生图提示词不含图集规格 + `background-size:324%` 单图裁切被拦 + contain 不误报）；`cargo test --lib` **949 passed / 0 failed / 6 ignored**；`tests/asset-plan.test.js`、`tests/need-first.test.js`、`tests/game-art-presets.test.js`、`tests/game-platform.test.js`、`tests/entry-import.test.js`、`npm run build` 通过。


## [2.33.173] - 2026-12-26

### 新增
- **每个 tab 功能运行前先问「我需要什么？」（先归类 / 列清单再产出）**：
  - 新增 `src-tauri/src/need_first.rs`：`lead(tab, required)` 放在提示词开头（第一句话先回答「我需要什么？」并列出清单），`block(tab, required)` 追加在通用提示词末尾约束每次产出前先问需要什么、完成后逐项核对。
  - **资产 tab**：`build_plan_prompt` 第一句改为「我需要什么？请先回答：我需要出具哪些资产？」并保留原型 + 设计卡 + 上传文档依据、角色 / Boss / 方块 / 动作搭配要求；资产页提示与说明同步展示「运行前先问：我需要什么？」。
  - **原型 tab**：7 个原型提示词（导入 / 修补 / 复刻 / 修改 / 一句话 brief / 快速骨架 / 逐页任务）全部以 `need_first_lead()` 开头，先列清本次原型需要的页面 / 区块 / 交互状态 / 数据 / 素材与资产需求（小游戏还要出具 `#forge-asset-manifest`）。
  - **UI tab**：「原型转 UI」提示词以 need_first 开头（先列页面 / 业务状态 / 弹窗 / HUD / 已确认资产与缺失项）；设计稿生成 / 复刻 / 修改由 `game_design_prompt_block` / `product_spec_prompt_block` 覆盖。
  - **玩法 / 数值 tab**：一条龙第 1 步自查玩法与数值以 need_first 开头（先列设计卡要素与数值卡参数类别 / 成长公式）。
  - **代码 tab**：一条龙代码修复与 `game_action_code_fix_prompt` 缺失项回填提示词以 need_first 开头（先列模块 / 资源 / 动作状态机 / 物理 / 特效 / 音效 / 平台适配）。
  - **对话 / 通用**：`generator::game_design_prompt_block`（小游戏）与 `product_spec_prompt_block`（非小游戏）统一追加 need_first 约束块，对话 / 原型 / UI / 代码提示词都带上「运行前先问：我需要什么？」。
  - 备注：「方块斗恶龙」资产不需要重出原型：资产归类直接读取现有 `prototype/index.html` 可见文字 + 设计卡 + 上传文档，原型 `#forge-asset-manifest` 缺失也会分析原型；在资产页点「重新归类资产」→ 选 AI 美术风格预设 → 生成即可，若要补齐 manifest 再单独重跑原型步骤。

### 修复
- 资产归类提示词第一句明确提问「我需要出具哪些资产？」，避免 Claude 跳过归类直接套模板。

### 测试
- Rust 新增 `need_first::tests::lead_and_block_ask_what_do_i_need_first`；`cargo test --lib` **948 passed / 0 failed / 6 ignored**；新增 `tests/need-first.test.js`，`tests/asset-plan.test.js`、`tests/game-art-presets.test.js`、`tests/entry-import.test.js`、`npm run build` 通过。


## [2.33.172] - 2026-12-26

### 新增
- **10 种游戏美术风格固定为内置 AI 美术风格预设**（解析抖音图文作品 RankFlow《用 AI 做游戏，别只说做成茶杯头那样》`v.douyin.com/n_jIz0qkJJg/`，10 张风格卡 → 色板 / 视觉拆解 / 中英文提示词 / 适用品类）：
  - 写入内置 `src/design-presets.json`（`category: "game-art"`，随应用打包、固定不可被自定义预设覆盖），包含：
    1. 橡皮管老动画（茶杯头）`cuphead-rubberhose` — 1930s Rubber-Hose Cel（#C82834 / #2E5B9A / #F4DFB0 / #1D1B1A）
    2. 手绘暗黑哥特（空洞骑士）`hollow-knight-gothic` — Hand-Drawn Gothic Ink（#E4EAF0 / #5B7F9E / #1F344D / #DF7E2E）
    3. 卡通渲染（塞尔达传说：旷野之息）`zelda-botw-cel` — Cel-Shaded Open World（#7DA65D / #377BB5 / #C69D48 / #DDE8D0）
    4. 方块体素（我的世界）`minecraft-voxel` — 16×16 Voxel Sandbox（#5D9B3A / #8B5A2B / #7444C4 / #E57A28）
    5. 田园像素（星露谷物语）`stardew-cozy-pixel` — 16-Bit Cozy Pixel（#E8AD32 / #4D8E34 / #9E3E22 / #2A4E85）
    6. 水墨写意（大神）`okami-sumi-e` — Sumi-e & Ukiyo-e（#2E9BE6 / #C43628 / #E5DCC7 / #1C1915）
    7. 发光手绘（奥日与黑暗森林）`ori-luminous` — Luminous Hand-Painted（#CBF5EE / #2FA9B3 / #1B5D55 / #F0B85A）
    8. 极简光影（风之旅人）`journey-minimal-light` — Minimalist Light（#D8A267 / #BF6736 / #9E2B25 / #F3E4CE）
    9. 黑白剪影（地狱边境）`limbo-monochrome` — Monochrome Silhouette（#E4E4E4 / #969696 / #4A4A4A / #090909）
    10. 波普漫画（女神异闻录 5）`persona5-pop-comic` — Pop Comic Collage（#E21836 / #EE96A4 / #FAF7F2 / #0C0708）
  - 每个预设带完整 `palette`（4 色名称 / 英文名 / 色值）、`breakdown`（3 条视觉拆解）、`bestFor`、`referenceWork`、语义色 / 字体字号 / 间距 / 圆角阴影 / 动效令牌，以及 `prompt` 内的「风格配方」（中文配方 + English prompt + 色板 + 视觉拆解 + 适用品类）。
  - 资产生图提示词新增 `style_recipe_excerpt`：识别 `【风格配方` 段并完整带出（上限 1100 字，不再被 260 字截断），让 AI 资产生成真正按配方（线条 / 配色 / 质感 / 英文关键词）出图；资产页「AI 美术风格预设」下拉将 `game-art` 预设归入「游戏美术风格（AI 生图预设）」分组，原型 / UI 的设计规范下拉只保留原设计预设，不混入游戏美术风格。

### 修复
- 内置预设不可被自定义预设覆盖（10 个游戏美术风格同样受内置保护，重复 id 保存会明确报错）。

### 测试
- Rust 新增 `design_presets::tests::builtin_game_art_presets_are_fixed_styles`（10 个预设 / 四色色板 / 中英文配方 / 令牌）、`game_asset_library::tests::builtin_game_art_style_presets_drive_asset_prompt_and_resist_override`（资产提示词带完整风格配方 + 不可覆盖）；`cargo test --lib` **947 passed / 0 failed / 6 ignored**；新增 `tests/game-art-presets.test.js`，`tests/asset-plan.test.js`、`tests/game-platform.test.js`、`tests/entry-import.test.js`、`tests/game-asset-library.test.js`、`npm run build` 通过；Playwright 实测资产页 AI 美术风格预设分组展示、设计预设下拉不含 game-art。


## [2.33.171] - 2026-12-26

### 新增
- **小游戏资产生成前先归类（AI 资产规划）**：
  - 新增 `src-tauri/src/game_asset_plan.rs`：资产生成前先让 Claude 读取 **`prototype/index.html`（原型）** + `.forge/game-design.md` + `.forge/brief-docs/` 上传文档，按原型与设计卡 / 文档真实内容归类「需要生成哪些资产」，输出项目专属计划 `.forge/game-asset-plan.json`（分类角色 / 场景 / 道具 / 界面 / 动画 / 音效、具体名称、外观与用途描述、动画形态 / 动作名、参考角色、`artDirection` 游戏画面美术风格）；带条数上限（角色 12 / 场景 3 / 道具 10 / 界面 4 / 动画 18 / 音效 2，总计 44）与去重 / 归一 / 角色先于动画排序；Claude 不可用或解析失败时回退类型默认模板并标注 `source=template`。
  - **原型必须出具资产需求清单**：小游戏原型生成提示词（`prototype.rs` 的 brief / skeleton / page task 与 `prototype_edit_blocking`）要求 `prototype/index.html` 末尾输出 `<script type="application/json" id="forge-asset-manifest">`（角色 / 敌人 / 精英 / Boss / 不同颜色或类型的方块 / 道具 / 场景 / HUD / 特效 + 每个角色需要搭配的动作）；一条龙第 2 步原型质检校验清单存在且 ≥3 条，缺失会打回补齐；资产归类提示词优先解析并逐项覆盖该清单，同时读取原型可见文字摘录与 `.forge/prototype/tags.json` / `clues.json`。
  - **角色 / 方块自动搭配动作**：规划里角色、方块、道具条目的 `actions`（`idle` 站立 / `walk` 行走 / `run` 奔跑 / `attack` 攻击 / `skill` 技能 / `hurt` 受击 / `death` 死亡 / `clear` 消除爆闪 / `spawn` 掉落出现等，支持中文别名归一）会自动展开成独立的 4×2 8 帧动作精灵图资产（`refCharacter` 绑定角色立绘）；纯特效写 `animation + effect`；规划提示词附带本类型动作搭配参考与各动作 PosePlan 网格 / fps / 命中帧；要求英雄 / Boss / 精英 / 普通怪 / 不同颜色或类型的方块（逐色 1 条或图集写清 6 色）全部列出，不得用「主角（玩家角色）」「可收集道具」这类泛称省略。
  - `generate_assets_with_doubao` 优先按保存的资产规划生成（动态 id / 名称 / 用途），不再直接套固定模板；`drafts_from_plan` 将规划里的游戏画面美术风格并入非 UI 资产的用途描述（UI / HUD 仍遵守设计预设令牌）；动画资产通过 `；参考角色：[ref:<角色资产 id>]` 精确绑定对应角色立绘做身份一致性参考（`identity_reference_for` 新增显式引用解析 + 公共候选读取，内部标记不进生图提示词）。
  - 一条龙 3/5 资产步骤改为「先归类再生成」：调用 `asset_plan_blocking` 生成 / 落盘规划（通道提示「资产归类完成：N 项…」），失败时回退类型模板并明确提示；步骤详情带上资产归类摘要。
  - 资产页新增「资产规划」chip（展示归类项数与分类计数，title 含摘要 / 美术风格）与「资产归类 / 重新归类资产」按钮；还没有规划时点「生成美术资产」会先自动归类再按计划生成；新增 `asset_library_plan` 命令（`async + spawn_blocking`），`AssetLibraryState` 返回 `plan`。
  - `src/game-asset-library.js` 新增 `normalizeAssetPlan` / `assetPlanSummaryText` 并在状态归一化保留 `plan`。

### 修复
- **小游戏类型识别误判（方块斗恶龙资产全成固定模板的根因之一）**：`game_special` 新增 `detect_genre_weighted`，按各类型关键词出现次数加权取最高（并列按原顺序），`project_genre` / 专项检查默认类型 / 设计卡类型段统一改用加权识别；修复设计卡只提一句「挂机 / 离线收益列二期」就被判成放置（idle）导致动作资产套用放置模板的问题（方块斗恶龙实测：加权前 idle 22 次命中先胜，加权后 match 84 次胜出）。
- 资产规划里的 `[ref:...]` 参考角色标记不进入生图提示词文本；未显式指定参考角色时仍保留原有主角 / 敌人立绘启发式兜底。

### 测试
- Rust 新增 `game_asset_plan` 4 条（解析 / 归一 / 参考角色绑定与排序、归类提示词、磁盘往返、原型资产清单 + 角色 / 方块动作自动展开）、`game_asset_library` 2 条（按保存规划生成而不是固定模板 / 模板兜底标注）、`game_special` 1 条（加权类型识别）、`game_pose` 扩充方块斗恶龙式误判用例；`cargo test --lib` **945 passed / 0 failed / 6 ignored**；新增 `tests/asset-plan.test.js`，`tests/game-asset-library.test.js`、`tests/entry-import.test.js`、`tests/game-platform.test.js`、`npm run build` 通过；UI 冒烟已补 `asset_library_plan` 桩与「生成前先归类」断言，并用 Playwright 实测资产页自动归类 → 生成流程通过。


## [2.33.170] - 2026-12-25

### 新增
- **小游戏项目「发布平台」多选（Web / 微信 / 抖音 / 支付宝 / 快手 / 其他）+ 多端同时编译策略**：
  - 新建 / 导入小游戏弹窗新增「发布平台（可多选）」：Web（浏览器 H5）、微信小游戏、抖音小游戏、支付宝小游戏、快手小游戏、其他平台（可自填名称，如 QQ 小游戏 / TapTap）；默认只选 Web，兼容老项目；导入时回显已有平台。
  - 新增 `src-tauri/src/game_platform.rs`：平台别名归一 / 去重 / 默认 Web；`ProjectMeta` / `GenerateOptions` 新增 `platforms` / `platformStrategy` 落盘；玩法设计卡与 README 自动写入「发布平台」与「多端发布与编译策略」，设计卡页 / 项目列表 / 顶栏展示平台摘要与编译策略。
  - 勾选多个平台时，创建项目第一步的架构规划（`plan_architecture` / `architect`）新增 `platformStrategy` 输出：要求 AI 先思考并确定「同一份代码同时编译多端」的方案（共享核心层 + 平台适配层 + 多目标构建 + 各平台构建命令与产物目录），兼容锁定引擎（LayaAir 官方多端发布 / Godot 4 导出 preset / Phaser・Pixi・Three・Canvas 的 Vite 多目标构建）；Claude 未给方案时按引擎默认策略兜底。
  - 后续对话 / 原型 / UI / 代码 / 一条龙提示词统一注入平台硬约束：多平台禁止按平台复制多套玩法或只实现其中一个平台，小游戏产物须含 `game.js` / `game.json` / `project.config.json`（支付宝 `mini.project.json`）与 `wx.*` / `tt.*` / `my.*` / `ks.*` 适配；每个平台都能独立启动完整可玩循环。
- **所有项目类型「原型骨架」支持上传文档（md / txt / Word 等）+ 文档提炼成玩法 / 数值 / 详细原型**：
  - 新建项目弹窗「原型骨架」新增「上传文档」入口（PC / 移动端 / 小程序 / uni-app / 小游戏通用）：支持多选 `.md` / `.markdown` / `.txt` / `.docx` / `.doc` / `.rtf` / `.odt` / `.json` / `.csv` / `.html` 等，载入后显示文件名 / 字数，可预览（可滚动）与移除；可与手写一句话同时使用。
  - 新增 `src-tauri/src/brief_docs.rs` 与命令 `read_brief_document`（async + spawn_blocking，只读本机文件，≤8MB / ≤30000 字）：txt/md 支持 UTF-8 / UTF-16；docx / odt 解析 zip 内 `word/document.xml` / `content.xml` 提取段落；doc 旧格式保守抽取（失败提示另存为 .docx / .txt）；rtf 剥离控制字；失败信息说清原因与下一步。
  - 文档内容随创建流程归档到项目 `.forge/brief-docs/`（只写 `.forge/`，不改动用户原文件）；规划提示词（`plan_prompt_block`）要求先从文档提炼玩法设定 / 规则 / 关卡 / 角色技能 / 数值，生成更详细的页面、blocks、interactions 与 notes；无 Claude 时按文档关键词兜底，只有文档没有一句话也能正常规划。
  - 新增命令 `distill_project_docs`：创建后自动调用 Claude 把文档提炼进 `.forge/game-design.md`（玩法设计卡）+ `.forge/game-balance.json`（数值卡，校验通过并落盘非模板）或 `.forge/product-spec.md`（需求 / 验收卡，非小游戏）；最多 2 轮打回重写；提炼完成后首版原型骨架逐页生成会带着设计卡 / 数值卡 / 文档摘录继续细化；一条龙第 1 步同样读取文档要求（支持仅上传文档启动）。
  - 小游戏 / 需求验收提示词（对话、原型、页面任务、UI、复刻、一条龙）统一注入上传文档提炼要求，避免只把文档当一句话描述或遗漏数值；README 记录 `.forge/brief-docs/`；`tests/game-platform.test.js` 与 UI 冒烟桩覆盖。

### 修复
- 小游戏进入设计卡 / 数值卡页时平台、方向、引擎信息与顶栏 / 项目列表保持一致（老项目无 `platforms` 时按 Web 展示）。

### 测试
- Rust 新增 `game_platform` 3 条、`architect` 2 条（多端平台策略 + 文档提炼）、`generator` 1 条（平台 / 多策略落盘与设计卡 / README / 提示词）、`brief_docs` 3 条（md/txt / docx/rtf / 归档与提示词）；`cargo test --lib` **938 passed / 0 failed / 6 ignored**；`node tests/game-platform.test.js`、`tests/entry-import.test.js`、`tests/game-asset-library.test.js`、`tests/game-special.test.js`、`tests/acceptance-report.test.js`、`tests/state-placeholder.test.js`、`npm run build` 通过；`scripts/ui_smoke.py` 已补平台 / 文档桩与断言（整脚本仍受历史陈旧断言阻塞：取消任务确认处）。


## [2.33.169] - 2026-12-25

### 新增
- **骨架运动库接入资产生成（AI 自生成 / 运动库二选一）**：
  - `LibraryAsset / View` 新增 `motionRef`（该资产绑定的骨架运动 id；空 = AI 自生成 / 跟随项目图鉴默认参考）；
  - 生成 / 重生成提示词：资产指定了 `motionRef` 时注入「用户指定骨架运动，必须按此骨架动作重画」强参考（`motion_atlas::motion_ref_prompt`），否则沿用项目级已选参考（`.forge/motion-refs.json`）或纯 AI 自生成；
  - 新命令 `asset_library_regenerate_with_motion`（`regenerate_asset_with_motion`）：按用户所选骨架运动重新生成单个资产（`motion_id` 空串 = 切回 AI 自生成并清空绑定；`None` = 沿用已保存骨架运动；未知 id 明确报错）；仍走完整生成期质检（网格 / 动作节拍 / 身份一致性 / 格边裁切），不过关自动重新抽卡；
  - 批量「按当前风格全部重生成」保留各资产已选的 `motionRef`；
  - 资产页动画资产详情新增「骨架运动参考（运动库）」区块：下拉列出图鉴 21 个动作（按基础移动 / 战斗动作 / 技能施法 / 受击状态分组，显示帧数 / fps / 循环）+「按所选骨架运动重新生成」按钮，并显示当前绑定的骨架运动；详情元信息同步显示「骨架运动 xxx」；
  - 图鉴新增 `exists` / `motion_name` / `motion_ref_prompt`（强制参考提示词）。

### 修复
- 实测：对「炫酷打斗」`gen-action-hero-attack` 指定骨架运动 `attack_slash` 重新生成，一次流程通过（8 帧 2×4，守备 → 蓄力举剑 → 挥砍 → 跟随 → 命中突刺 → 收招 → 回守备），`motionRef=attack_slash` 已回写，身份判定同角色 99%，已同步游戏 `frontend/public/assets/`。

### 测试
- Rust 新增 `motion_ref_prompt_by_id_is_forced_reference_and_unknown_is_none`、`forced_motion_ref_is_injected_into_generation_prompt`、`asset_motion_ref_is_saved_switched_and_can_be_cleared`；`cargo test --lib` 929 passed / 0 failed / 6 ignored；`tests/game-asset-library.test.js`、`npm run build` 通过。

## [2.33.168] - 2026-12-25

### 新增
- **方向物理与真实物理引擎（find-skills 调研 + 代码核对）**：新增 `src-tauri/src/game_physics.rs`，把「真实物理引擎 + 朝向 facing + 移动轨迹 / 击退 / 弹道 / 重力」写进玩法设计卡 / 对话 / 原型 / 代码提示词，并接入 `game_action_code_check` 五项核对：
  - `physicsEngine` 真实物理引擎：Phaser `this.physics.add`（Arcade / Matter）、Three / Pixi / Laya / Canvas 接入 `matter-js` / `planck.js`（3D 用 `cannon-es` / `rapier`）、Godot `CharacterBody2D` / `RigidBody2D`；禁止手写 `x += speed * dt` 假物理；
  - `facing` 单一朝向状态 + 角色渲染翻转（`scale.x = facing` / `setFlipX` / `ctx.scale`），阴影 / 血条不翻转；
  - `directionalHitbox` 攻击命中框 / 刀光 / 投射物速度 / 击退方向都按 facing 或方向向量计算；
  - `trajectoryPhysics` 跳跃 / 下落用重力 g + 起跳初速形成抛物线，击退 / 击飞用冲量或速度 + 阻尼，投射物用速度向量；
  - `deltaTime` 运动 / 物理步进乘 `dt` / `delta`（固定步长或时间步，不按帧数硬算）。
  - 各引擎给出具体落地写法（Phaser / Three / Pixi / Godot / Laya / Canvas）；`RUNTIME_CODE_REQUIREMENTS` 增补第 14 条「方向物理与真实物理引擎」。
- **工具箱「骨架运动图鉴」（火柴人骨骼动作参考）**：新增 `src-tauri/src/motion_atlas.rs` 与命令 `motion_atlas_list` / `motion_atlas_state` / `motion_atlas_set_refs`；工具箱首页新增「骨架运动图鉴」功能卡片（8 个功能入口之一）与独立页面：
  - 21 个动作（基础移动 idle / walk / run / jump / fall / land / crouch / dodge_roll；战斗 attack_slash / attack_heavy / attack_thrust / attack_spin / block；技能 cast_charge / skill_release / dash_strike / shoot；状态 hurt / knockdown / death / victory），每个动作有关键姿态拆解、fps、循环 / 单次、适用 Forge 动作、来源参考；
  - 15 关节火柴人骨架（OpenPose / COCO-18 简化）+ 前向运动学解算关键帧关节坐标；页面 Canvas 实时播放（可暂停 / 单帧步进 / 0.25×~2× 速度 / 显示重心轨迹与面朝右提示）；
  - 「复制动作提示词」与「用于本项目英雄动作」：选中的骨架运动写入项目 `.forge/motion-refs.json`（最多 6 个），生成英雄动作 / 技能精灵图时自动把骨架运动参考（关键姿态顺序 + 重心移动）拼进生图提示词；
  - 参考体系标注：OpenPose / DWPose 关键点、Mixamo 动作库、CMU MoCap / AMASS / HumanML3D、Spine / DragonBones / Godot Skeleton2D、动画十二法则，以及 find-skills 查到的社区技能（awesome-copilot@game-engine、claude-skills@game-developer、build-rigged-game-assets、blender-animation、meowa-skills@game-assets）。
- **精灵图格边裁切质检**：`game_visual::sprite_sheet_edge_issues` 逐格统计外圈 3px 内的内容占比（≥0.9% 判被裁切），拦截「角色 / 武器 / 披风 / 刀光越出格子被网格切掉」；生成 / 重生成 / 补跑均阻断并打回重新抽卡；提示词要求每格居中、四周至少 8% 纯背景安全边距、不贴格边、不画网格线 / 分隔线、统一面朝右、帧间重心不漂移；生成重抽提示同步强化。
- **抠图清理被包围的白色背景空洞**：`game_cutout` 在边框洪水填充后新增「被角色包围、与背景几乎同色（容差 8）且面积 ≥160px 的连通块」清理（手臂 / 武器 / 披风之间残留的纯白块），保留小面积白色高光；`cutout_all_assets` 对已透明但保留 `-raw.png` 的生成资产用新规则从原图重抠。
- **炫酷打斗试玩 / 技能动图连贯性修复**：试玩定位到技能 / 普攻 / 特效精灵图内容贴格边被 4×2 切帧裁切（人物不完整）与抠图残留白块；用新流程重生成 `hero-skill` / `fx-slash`（保留通过边距质检的 `hero-idle` / `hero-attack` / `enemy-hurt` / `enemy-death`）、`cutout_all_assets` 清理全部角色 / 动作素材白块并同步 `frontend/public/assets/`；重玩确认人物完整、白块消失、8 帧动作连贯（蓄力 → 挥砍 → 命中光爆 → 收招）。

### 修复
- 生成 / 补跑画面质检新增格边裁切阻断；`game_pose` 姿态规范补充「安全边距 / 不画网格线 / 统一面朝右 / 重心不漂移」；`doubao_prompt_with_actions` 注入已选骨架运动参考。
- 修正 `tests/acceptance-report.test.js` 里 BigInt 哈希写法（0xcbf… 需 BigInt 字面量）与工具箱入口数量断言（7 个功能入口）。

### 测试
- Rust 新增 `game_physics` 2 条（提示词覆盖真实物理引擎 / 方向规则；假物理被拦、真实物理通过）、`motion_atlas` 2 条（21 动作关节全部在画面内且头在髋上 / 脚在髋下、项目参考读写与过滤）、`sprite_sheet_edge_issues` 1 条、`removes_enclosed_white_pockets_but_keeps_small_highlights` 1 条；`cargo test --lib` 926 passed / 0 failed / 6 ignored；`tests/game-asset-library.test.js`、`tests/acceptance-report.test.js`、`tests/entry-import.test.js`、`npm run build` 通过。

## [2.33.167] - 2026-12-24

### 新增
- **全局设置新增「图像生成（生图）」配置**：设置弹窗里直接选择生成通道（豆包 API / 火山方舟 Seedream 或本地代理网关）、填 API Key、模型名、本地网关 Base URL；打开即读取当前生图配置状态（已配置 / 未配置 · 通道 · 模型），改动后随「保存」写入本机 0600 配置，资产页缓存的生图状态同步失效；未改动不写回。已配置时 Key 留空保持不变，另有「清除 Key」按钮；提示说明本地网关动作参考图自动走 `-edit` 图生图模型、Seedream 4 走 `image` 字段。

### 修复
- 之前生图设置（通道 / Key / 模型 / Base URL）只在项目「资产」页的「豆包生图设置」弹窗里，全局「设置」找不到入口；现在设置页可直接配置，「资产」页按钮仍可单独修改。

### 测试
- `tests/game-asset-library.test.js` 补设置页生图配置守卫；`tests/entry-import.test.js` / `tests/state-placeholder.test.js`、`npm run build` 通过。

## [2.33.166] - 2026-12-24

### 新增
- **每次生成必过画面质检（不过关打回重新抽卡）**：资产生成 / 重新生成 / 一条龙每张图生成后统一过质检——分辨率、清晰度、透明底、逐格空格 / 重复姿态、**姿态计划网格**、**视觉画面质检**、角色一致性；任何一项不过关就把失败原因拼进提示词打回重出（最多 4 次），仍不过关明确标阻断，不伪装通过。
- **视觉画面质检（本地网关多模态模型）**：`vision_action_qc` 把生成的动作 / 特效精灵图发给 `/v1/chat/completions`（`cn:fast-model`），判定实际行列 / 帧数是否符合 PosePlan 网格、动作节拍是否清楚（受击后仰硬直 / 技能蓄力释放大特效 / 死亡倒下静止 / 攻击起手命中收招 / 待机呼吸）、特效帧有没有混入人物角色；结论摘要存 `actionJudge` 并在资产详情显示。
- **姿态计划网格成为硬门槛**：`inspect_asset_image_with_plan` / `plan_grid_issue` 按 PosePlan 列 × 行校验（替换写死的「约定 4 列 × 2 行」）；视觉判定不可用时退回确定性网格校验。`VISUAL_RULE_VERSION = 4` 老项目读取状态自动补跑。
- **生图提示词对齐**：动作精灵图提示词不再写死「固定 4 列 × 2 行 = 8 帧」，统一按「动作姿态计划」的列 × 行排满；特效序列帧新增硬性要求「只画刀光 / 冲击波 / 粒子，禁止出现人物角色」；待机呼吸计划写明可见的抬肩 / 下沉幅度。

### 修复
- **「质检做进资产」实测暴露的问题**：
  - 待机实际画成 2×4=8 帧（计划 2×2=4 帧）却通过、演示动图每帧出现两个角色 → 网格不符现在直接打回重新抽卡；
  - 特效 `gen-fx-slash` 画成 4×4=16 帧持剑角色挥砍图 → 现在按纯特效提示重生成，网格不符 + 含人物双重拦截；
  - 敌人受击像格挡、死亡后段几乎重复 → 视觉动作节拍质检拦下并重抽，重生成后分别通过「冲击 / 后仰 / 回弹」与「失衡屈膝 → 倒地静止」；
  - 视觉判定 JSON 解析容错（字符串布尔 / 百分比置信度 / 代码块）；推理模型偶发空 content 自动重试 1 次，`max_tokens` 提高到 4096（修复技能资产 `identityJudge` 偶尔为空）；
  - 待机允许接近静止的细微呼吸帧（避免无限重抽），其余动作仍要求明确节拍。
- 已用新流程重生成「炫酷打斗」全部 6 个动画资产：全部阻断项清零（idle 2×2 4 帧、attack 2×4 8 帧、skill 2×4 8 帧、enemy-hurt 2×2 4 帧、enemy-death 2×4 8 帧、fx-slash 2×4 8 帧纯特效），视觉判定全部同角色（96%~99%）、逐条记录 `actionJudge`。

### 测试
- Rust 新增 `action_qc_blocks_bad_grid_action_and_character_in_effect_then_rerolls`（网格不符 / 动作节拍不达标 / 特效含人物均阻断并重抽至上限、纯特效通过并记录 `actionJudge`、视觉不可用退回确定性网格校验）并扩充解析用例；`cargo test --lib` 920 passed / 0 failed / 6 ignored；`tests/game-asset-library.test.js`、`npm run build` 通过。

## [2.33.165] - 2026-12-24

### 新增
- **本地网关图生图参考（角色动作一致性真正生效）**：本地代理网关（wb2api）有 `/v1/images/edits` + `<model>-edit` 图生图能力（默认 `cn:hunyuan-image-alpha` → `cn:hunyuan-image-alpha-edit`）；主角 / 敌人动作生成时自动把主立绘 `-raw` 原图作为 `image` data URL 传给图生图模型（只改姿态不重设计角色），不再只靠文字提示词。Seedream 4 通道继续走 `/images/generations` 的 `image` 字段；图生图不可用（400 / 404 / 405 / 415 / 422）自动退回纯文生图，不影响其它网关。
- **视觉一致性质检（本地网关多模态模型）**：动作生成 / 老资产补跑时把参考立绘与动作精灵图缩到 512 并合白底，调用本地网关 `/v1/chat/completions`（`cn:fast-model`）判定「是不是同一个角色」并输出 JSON（same / confidence / reason）；判定不是同一角色 → 写阻断项并打回重出（最多 4 次），资产记录 `identityJudge` 摘要（如「视觉判定 同角色（98%）：无头盔黑短发硬朗脸、蓝黑分层甲…」）。非本地网关 / 判定失败自动退回确定性质检。
- **头部 / 发型 / 头盔区域相似度质检**：`game_visual::head_similarity` 取角色包围盒顶部 28% 区域配色直方图、精灵图逐格取中位数（`IDENTITY_HEAD_MIN_SIMILARITY = 0.70`），拦截「整身配色相近但脸 / 头发 / 画风不同」的同色系异角色；资产记录 `identityHeadScore`，资产详情显示「配色一致度 / 头部相似度 / 视觉判定」。
- 身份锁定提示词加强：明确参考图已随请求附带为底图 / 身份来源，禁止换画风、加参考图没有的头盔 / 王冠、丢参考图的盾牌等标志性装备。

### 修复
- **「炫酷打斗」英雄和动作依旧是两个人**：
  - 根因 1：本机 `imageProvider=local`（本地网关 `cn:hunyuan-image-alpha`），上一版 `supports_reference_image` 只认 Ark / Seedream 4，参考立绘从未传给图像模型；网关日志证实 17 张全是纯文生图。现走 `/images/edits` 图生图。
  - 根因 2：整身 HSV 配色直方图被同色系盔甲骗过（黑发写实骑士 vs 金发动漫骑士 79%、恶魔立绘 vs 骷髅枪兵 81% 都放行）；新增头部区域相似度 + 视觉判定双门槛。
  - `VISUAL_RULE_VERSION = 3`：老项目首次读取资产库状态自动补跑新一致性质检（`library_state_with_doubao` 带入图像配置；`asset_library_state` / 一条龙已接入）。
  - 已用新流程重新生成「炫酷打斗」全部 5 个角色动作（主角待机 / 普攻 / 技能、敌人受击 / 死亡），视觉判定全部「同角色 96%~99%」，配色 / 头部相似度 0.92~0.98（技能 0.84 / 0.53，视觉判定同角色 97%）。
  - 设置页本地网关模型提示补充说明：角色 / 敌人动作自动用 `-edit` 图生图模型。

### 测试
- Rust 新增 `head_similarity_catches_same_color_different_character`（同蓝色盔甲、不同发色：整身配色仍 > 0.52 但头部相似度 < 0.70）、`local_gateway_reference_uses_edits_endpoint_and_verdict_parser`（参考模式 / `-edit` 推导 / 视觉判定 JSON 解析）并扩充 `identity_reference_is_passed_and_mismatch_is_rejected`（视觉判定「不是同一角色」即使配色过关也打回、同角色放行并记录摘要）；`cargo test --lib` 919 passed / 0 failed / 6 ignored；`tests/game-asset-library.test.js`、`npm run build` 通过。

## [2.33.164] - 2026-12-24

### 新增
-

### 修复
-

## [2.33.164] - 2026-12-24

### 修复
- **角色 / 动作资产一致性真正落地（参考图 + 一致性质检）**：
  - find-skills 调研（2dimg2motion identity lock / baseline 参考、meowa approved master、layer 同一角色同帧身份）——提示词不是身份来源，必须把主立绘作为视觉参考传给图像模型。
  - **参考图生图**：`doubao_generate_image` 支持 Seedream 4.0 `image` 参考图（data URL），`supports_reference_image` 识别 Seedream 4 / Ark；通道不认 `image`（400）自动退回纯文本重试。
  - **动作自动绑定主立绘**：`identity_reference_for` 主角动作 / 技能 → `gen-character-hero`，敌人 / 怪物动作 → `gen-character-enemy`（优先 `-raw` 原图）；生成提示追加身份锁定块（参考图是唯一身份来源，只改姿态不换发型 / 服装 / 配色 / 武器，禁止「同系列另一角色」）；主角 / 敌人立绘提示词收紧为单一角色单一姿势，明确作为全部动作的唯一身份参考图。
  - **配色一致性质检**：新增 `palette_signature` / `palette_similarity`（角色本体 HSV 直方图余弦），`IDENTITY_MIN_SIMILARITY = 0.52`；低于阈值写阻断项并拼失败原因打回重出（最多 4 次），仍不过关标阻断不伪装通过。
  - **记录 / 展示 / 联动**：`LibraryAsset / View` 新增 `identityRef` / `identityScore`，资产详情显示身份参考与一致度；`visual_version = 2` 老项目首次读取自动补跑并回写；重新生成主角 / 敌人主立绘后同侧动作资产自动标记待重生成并备注原因。
  - 已对「地下城与勇士」现资产补跑质检：主角待机 24%、主角自动攻击 39%、敌人受击 24%、敌人死亡 27% 被判阻断并回写资产库；重新生成这些动作时将以主立绘为参考图重出。

### 测试
- Rust 新增 `palette_similarity_separates_same_character_from_different`、`identity_reference_is_passed_and_mismatch_is_rejected`；`cargo test --lib` 917 passed / 0 failed / 6 ignored；前端 `tests/game-asset-library.test.js`、`npm run build` 通过。

## [2.33.163] - 2026-12-24

### 新增
-

### 修复
-

## [2.33.163] - 2026-12-24

### 修复
- **Godot 4 检测扩展 + 可配置路径**：`terminal::godot_binary` 支持用户配置路径（`.app` / 解压目录 / 可执行文件，支持 `~/`）与环境变量 `GODOT_PATH` / `GODOT4_PATH` / `GODOT_BIN` / `GODOT4`；PATH 同时查 `godot4` / `godot` / `Godot`；自动扫描 `/Applications`、`~/Applications`、`~/Downloads`、`~/Desktop`、Homebrew Caskroom（`godot` / `godot-mono`）、Windows Godot / Scoop 目录，支持版本化 `Godot*.app` 与解压后的可执行文件，并用 `--version` 校验主版本为 4（排除 Godot 3）；新增 `detect_godot_4` 与 `run_plan_with(project, key, godot_path)`。
- **设置页新增 Godot 4 路径**：`config.rs` 新增 `godot_path`（只存本机配置）；设置 → 开发者工具新增输入框与「自动检测」；`bootstrap` / `detect_developer_tools` 返回 `godotPath`，`update_settings` 保存，`terminal_run_plan` 优先使用配置路径。
- **缺引擎提示可操作化**：说明需下载官方 Godot 4（按平台给下载链接与 macOS 解压到 /Applications / Windows 加 PATH 步骤），并提示可在 Forge 设置填 Godot.app / 可执行文件路径或设 `GODOT_PATH`。

### 测试
- Rust 新增 `godot_configured_path_is_detected_and_used_for_run_plan`（假 Godot 4.3 脚本：配置路径 / 目录解析 / 版本校验 / 启动计划）；`cargo test --lib` 915 passed / 0 failed / 6 ignored；前端 `npm run build` 通过。

## [2.33.162] - 2026-12-24

### 新增
-

### 修复
-

## [2.33.162] - 2026-12-24

### 新增
- **PosePlan 通用化 + 按小游戏类型定制动作**：
  - `game_pose` 扩展动作计划库：滑铲 / 下蹲 slide、瞄准 aim、射击 shoot（4×2 8 帧，命中第 3 格）、换弹 reload、施法 cast（命中第 5 格）、交互 / 采集 interact、工作 / 生产 work（循环）、消除 / 清除 clear（命中第 3 格）、按压 / 点击 squash、炮塔开火 fire（命中第 3 格）、建造 / 升级 upgrade、敌人射击 + 受击（4×3 12 帧）；`plan_for_actions` 按动作 / 名称 / 用途自动匹配，任何动作名都能落到明确逐格帧计划。
  - 新增 `project_genre` 类型识别（读项目名 / 描述 / 玩法设计卡；泛称「小游戏」不误判为休闲）与 11 类 `GenreActionProfile`（核心动作 / 可选动作 / 不需要硬做 / 落地提示）：跑酷、射击、塔防、消除、解谜、模拟经营、放置、冒险 RPG、平台跳跃、休闲、通用；`genre_action_prompt_block` 注入资产 / UI / 技能 / 代码提示词。
  - 动作资产清单按类型定制（`plan_assets_for` / `genre_animation_drafts`）：跑酷 run / jump / slide / dodge / hurt + 撞击特效；射击 aim / shoot / reload / run / dodge / hurt / death + 敌人射击受击 + 子弹命中特效；塔防 敌人 walk / hurt / death + 塔 fire / upgrade + 炮击特效；消除 元素 idle / clear / spawn + 连击特效；解谜 idle / interact / 机关 clear + 特效；模拟经营 idle / walk / work / interact / 升级 + 产出特效；放置 idle / attack / skill + 敌人 hurt / death + 技能特效；默认 / 平台跳跃 / RPG / 休闲沿用原完整战斗动作表。
  - `action_asset_issues` 与代码核对 `actionPoses` 按类型放宽：非战斗类型不再强制要求劈砍 / 技能动作；`RUNTIME_CODE_REQUIREMENTS` 补充各类型动作建议。

### 测试
- Rust 新增 `extra_action_plans_and_genre_profiles_are_tailored`、`genre_tailored_asset_plan_for_runner_and_tower_defense`；`cargo test --lib` 914 passed / 0 failed / 6 ignored；前端 `tests/game-asset-library.test.js` 补类型定制守卫。

## [2.33.161] - 2026-12-24

### 新增
-

### 修复
-

## [2.33.161] - 2026-12-24

### 修复 / 变更
- **姿态规范与真实动画帧对齐（逐格帧计划 PosePlan）**：`game_pose` 不再使用相加超过精灵图格数的帧区间，改为每个动作精确到每一格：待机 2×2 = 4 帧循环、走路 / 奔跑 2×4 = 8 帧循环、跳跃 2×4 = 8 帧、普攻 2×4 = 8 帧（命中帧第 5 格：守备 / 前摇蓄力 / 前摇峰值 / 加速挥出 / 命中帧 / 命中停顿 / 收招 / 回守备）、技能 2×4 = 8 帧（命中帧第 5 格）、受击 2×2 = 4 帧、死亡 2×4 = 8 帧、特效序列 2×4 = 8 帧、敌人攻击 + 受击 3×4 = 12 帧（前 8 帧攻击 + 后 4 帧受击）、闪避 / 格挡 2×2、出生 2×4、胜利 2×2；`plan_for_actions` / `plan_prompt` 把每一格画面（按行编号、标出【命中帧】）写进生图提示词，全量规范与逐格计划保持一致。
- **演示动图按帧计划切帧**：资产首次生成与重新生成时，动画 / 特效演示动图直接按 PosePlan 的列 × 行与 fps 切帧，不再依赖自动检测（修复 4×2 精灵图被误判成 4×6 / 2×8 等导致演示错格、空白、看起来动作很少的问题）；重新切帧时已透明抠图的素材不再重复抹右下角水印（避免裁掉右下格脚部）。
- **精灵图逐格质检**：新增 `game_visual::sprite_sheet_cell_issues`（16×16 亮度 / 内容签名）——检查每个计划格是否有完整姿态、以及明显不同姿态数量是否足够；发现空单元格 / 多格几乎相同即判阻断，拼上原因自动打回图像模型重出（最多 4 次）。
- 资产 / UI 提示词补充帧计划摘要（列 × 行 = 帧、fps、循环 / 单次、命中帧第几格、逐格画面），代码按实测网格与命中帧实现。

### 测试
- Rust 新增 `sprite_sheet_cell_issues_flag_empty_and_identical_cells`，更新 `generated_asset_is_rejected_and_regenerated_until_quality_passes`（8 格不同姿态合成精灵图）与 `game_pose` 逐格计划测试；`cargo test --lib` 912 passed / 0 failed / 6 ignored；`tests/game-asset-library.test.js` 同步。

## [2.33.160] - 2026-12-23

### 新增
-

### 修复
-

## [2.33.160] - 2026-12-24

### 新增
- **美术资产自动透明抠图（去白 / 灰底贴图块）**：新增 `src-tauri/src/game_cutout.rs`（纯 Rust `png`，不新增依赖）——边框底色估计 + 连通洪水填充抠背景 + 边缘羽化 + 去右下角 AI 水印，自动跳过已透明 / 非纯色底 / 灰度复杂图。角色 / 怪物 / 道具 / 动作 / 特效位图在生成、重生成、手动登记时**自动抠成透明 PNG**：生成资产原地透明化（原图备份 `<id>-raw.png`），手动 / 导入用户素材另存 `<id>-cut.png` 不覆盖原图；新增命令 `asset_library_cutout_all` 与资产页「透明底抠图」按钮处理老项目。
- **角色 / 怪物影子与环境融合**：资产 `cutout` 字段与提示词（资产 / UI / 代码 / 设计卡）统一要求透明底 PNG 正常 alpha 叠加、禁止 `mix-blend-mode: multiply / screen` 盖白底、每角色 / 怪物脚底加半透明椭圆接触阴影 + 柔和投影（drop-shadow / 阴影节点）与环境色统一；UI 设计稿校验新增「不透明底引用」「角色缺少阴影 / 投影」「用 multiply / screen 盖底」三类拦截；代码核对新增 `transparentAssets` / `actionPoses` 两项（共 14 项）。
- **角色 / 怪物动作姿态规范（find-skills 调研）**：新增 `src-tauri/src/game_pose.rs`（`CHARACTER_ACTION_POSES_PROMPT` / `pose_spec_for_actions`）——通用锁定（身份 / 单一朝向 / 固定 4×2 网格 / 脚底基线锚点 / 武器手与道具归属 / 纯色底）与 待机 / 走路 / 奔跑 / 跳跃 / 普攻劈砍（前摇 → 加速 → 命中帧 → 停顿跟随 → 收招）/ 技能大招（蓄力 → 释放 → 命中保持 → 收招）/ 受击 / 死亡 + 闪避 / 格挡 / 出生 / 胜利，以及非人怪 / 四足 / 飞行 / Boss / NPC 要点；生图提示词按资产 `actions` 自动追加对应姿态节拍；注入技能机制提示词、设计卡第 10 节、验收项与 `RUNTIME_CODE_REQUIREMENTS`（状态机 / 输入锁定 / 命中帧事件 / 锚点镜像）。
- **角色生图提示词收紧**：单一角色、单一姿势全身立绘（禁止多姿势 / 多角度 / 设定集）；动画精灵图固定 4×2 网格 + 纯白 / 纯色干净底（自动抠图）。
- **已处理现有「地下城与勇士」项目**：对其角色（2×2 姿势）/ 敌人（3×2）/ 动作 / 特效 / 道具 PNG 执行透明底抠图（`-raw.png` 备份保留），UI 设计稿引用同路径立刻去掉白 / 灰矩形块，原 `.unit-shadow` 接触阴影正常显现；其它老项目可在资产页点「透明底抠图」。

### 测试
- Rust 新增 `game_cutout` 3 条（白 / 灰底抠图、已透明 / 花背景跳过、原地与另存不覆盖原图）、`game_pose` 1 条、`manual_character_cutout_and_ui_shadow_blend_validation`；`cargo test --lib` 910 passed / 0 failed / 6 ignored；前端 `tests/game-asset-library.test.js`、`scripts/ui_smoke.py` 同步（透明底抠图命令桩 / 14 项代码核对 / 姿态规范守卫）。

## [2.33.159] - 2026-12-23

### 新增
-

### 修复
-

## [2.33.159] - 2026-12-24

### 新增
- **小游戏「一条龙全自动生成」**：新建项目弹窗（小游戏）新增「⚡ 一条龙全自动生成」按钮与进度浮层（5 步状态 + 实时日志，可后台运行）。命令 `minigame_onestop_run`（`async + spawn_blocking`）全自动跑完整流程并逐项质检：① Claude 自查玩法并补全 `.forge/game-design.md` + `.forge/game-balance.json`（不过关按失败原因打回重写 ≤3 轮）；② 生成可点击玩法原型 + 原型质检（空白 / 占位 / 页面 / 内容核对，缺失打回补齐）；③ 按默认 / 指定风格生成全部美术资产，画面质检阻断项**逐个资产单独重出**（≤3 轮），全部通过后自动确认并校验风格一致性；④ 生成 UI / HUD 设计稿，`validate_ui_pages` 纳入自动修复循环，不过关打回重绘；⑤ 生成源码后跑 12 项代码质检，缺失项自动拼修复提示词打回 Claude 修复，全程无需用户跟进。
- **画面清晰度与去贴纸感规范（`game_visual`）**：新增 `VISUAL_CLARITY_PROMPT` / `CHARACTER_DEPTH_PROMPT` 与 `visual_quality_prompt_block`——素材按原图原分辨率加载（不先缩到 ≤256px canvas 再放大）、2D / 2.5D 不套 HDRI / PBR / ACESFilmic / Bloom / 景深、背景单张 16:9 等比 cover 不拉伸不重复、角色透明底抠图 + 同一角色一套素材 + 普通 / 精英怪都要可见立绘 + 脚底接触阴影 + 状态帧、HUD 头肩头像 / 独立图标；`game_render` 按画面形态自动分流（Three.js 仅登记 `.glb` 才走 3D AAA 管线，其余走 2D 清晰度规范）；专项检查「渲染与画质」期望 / 验证同步更新。
- **生成后自动质检打回重出**：`generate_checked_asset` 在图像模型出图后立即跑 `inspect_asset_image`（分辨率 / 拉普拉斯清晰度 / 透明通道 / 精灵图实测网格），不过关把失败原因拼进提示词打回重出（最多 4 次），仍不过关保留并标记阻断项；`LibraryAsset` 新增 `visualIssues / visualBlocking / visualChecked` 并自动回写，老项目首次读取自动补跑；`confirm_ready_assets` + 命令 `asset_library_confirm_ready` 支持「自动确认合格资产」（跳过阻断项），资产页新增按钮与画面质检提醒。
- **代码清晰度核对并入专项页**：`code_action_report` 从 6 项扩为 12 项（新增素材清晰度 / 2D 不套 3D 后处理 / 背景不变形不重复 / 角色立绘不融边 / 角色贴地与层次 / 精灵图按实测网格切帧），缺失项回填提示词同步覆盖；资产 / UI / 代码提示词写入实测网格（`demoRows × demoCols`）并禁止硬编码 5×5 猜测。
- **原型与设计卡补人物 / 技能轨迹 / 特效提示词**：`skill_mechanism_prompt_block`、`game_design_template`、验收清单要求写清人物设定（主角 / 敌人）、每个英雄技能的运动轨迹（起手 → 位移 / 弧线 / 弹道 → 命中判定 → 收招）及对应特效提示词（形状 / 颜色 / 层数 / 时长 / 是否发光），原型与最终代码共用同一套设定。
- **资产 / UI 生成质检强化**：UI 设计稿自动修复轮次 `MAX_REPAIR_ROUNDS` 1 → 3，并把 `validate_ui_pages` 纳入同一自动修复循环；`game_anim_demo::detect_col_splits` 增加单元内部空洞惩罚（成组并帧时优先识别真实帧数）；`doubao_prompt` 明确固定 4 列 × 2 行网格、同角色设计、纯色底与无景深幽灵泛光要求。

### 测试
- Rust 新增 `game_visual` 3 条、`generated_asset_is_rejected_and_regenerated_until_quality_passes`、`visual_quality_prompt_and_confirm_ready_skip_blocking`、`onestop_design_balance_issues_flag_template_and_pass_filled`，更新 `game_render` 测试；`cargo test --lib` 905 passed / 0 failed / 6 ignored；前端 `tests/game-asset-library.test.js`、`scripts/ui_smoke.py` 同步（代码核对 12 项 / 自动确认合格 / 一条龙命令桩）。

## [2.33.158] - 2026-12-24

### 新增
- **UI 设计稿强制引用动画资产**：已确认的非视频动画资产（精灵图 / 骨骼 / 特效序列）必须至少被一页设计稿引用，缺失会写入 `uiIssues` 并阻断 `uiDone`（不再允许攻击 / 技能 / 受击 / 技能特效状态只画静态站姿或纯 CSS 手绘而不用动作库）；UI 提示词同步写明「每个已确认动画资产都必须在设计稿里真实出现」。
- **最终代码动作落地硬要求**：`game_skill` 新增 `RUNTIME_CODE_REQUIREMENTS`，随技能机制提示词注入对话 / 复刻 / 原型生成代码：技能释放 = 英雄技能动作（网格逐帧 / 骨骼 clip）+ 独立技能特效 + 音效；普攻劈砍 = 攻击动作 + 刀光 + 命中音效；怪物受击 = 受击动作 + 闪白 / 火花 / 击退 + 受击音效；命中帧同帧触发伤害、hitstop、震屏、飘字；动画 / 音效资产复制到运行目录真实加载，不能只在注释里写名字。
- **代码动作落地核对工作台（专项页）**：新增 `game_skill::code_action_report`（只读扫描前端源码）与命令 `game_action_code_check` / `game_action_code_fix_prompt`（`async + spawn_blocking`）；逐项核对 6 项——动画资产已接入源码、英雄技能 / 攻击动作、技能 / 命中特效层、怪物受击动作与特效、音效、命中反馈；专项页右侧新增「代码动作落地核对」区块（通过 / 缺失 + 修复建议 + 重新核对 + 缺失项一键回填对话输入框）。

### 修复
- `game_skill::spritesheet_fullbleed_issues` 截取 180 字节窗口时按字符边界收口，修复中文 alt / 注释导致的 UTF-8 切片 panic；已存在的整张精灵图铺满检测保持不变。

### 测试
- Rust 新增 `code_action_report_flags_missing_and_passes_complete_code` 与 `runtime_requirements_are_injected_into_skill_prompt_block` 单测，更新设计稿夹具补动画资产引用；`cargo test --lib` 899 passed / 0 failed / 6 ignored；前端 `tests/game-asset-library.test.js`、`scripts/ui_smoke.py`（代码动作核对 6 项 / 缺失项回填 / 命令桩）同步；Playwright 实测专项页 6 项核对、缺 1 项提示与回填提示词正常，无页面错误。

## [2.33.157] - 2026-12-23

### 新增
- **动画资产「全过程演示」改为从精灵图自动切帧生成循环动图（APNG，不是手工导入视频）**：新增 `src-tauri/src/game_anim_demo.rs`（纯 Rust `png` 0.18，不新增外部依赖）——把精灵图 / 特效图按网格切帧（自动识别行带 + 边界占用评分选列；可手动指定行 × 列与 fps），抹掉右下角 AI 水印、抠掉统一背景色、统一帧尺寸并降采样到最大边 ≤ 480，输出 `.forge/game-asset-previews/<id>-demo.png`（无限循环 APNG：acTL + 逐帧 fcTL / fdAT）。生成资产 / 单资产重生成 / 保存动画资产时自动生成演示动图；新增 `asset_library_build_demo` 命令（`async + spawn_blocking`）与资产详情「全过程演示动图」区块（自动播放的 APNG、帧数 / fps / 网格 / 循环信息、行 / 列 / fps 输入与「重新生成演示动图」、点击放大播放）。
- **资产详情与灯箱**：演示动图可点击放大（图片灯箱，支持缩放）；列表缩略图带播放角标；提示词（资产 / UI / 对话）写入演示动图路径与帧数；「全过程演示视频」保留为可选补充（手工导入 mp4 / webm / mov），不再是必需项；Rust 侧对「有位图精灵图但还没生成演示动图」给出提醒（SVG 占位不催促）。

### 测试
- Rust 新增 `game_anim_demo` 2 条单测（自动 2×3 网格切帧 APNG、手动覆盖网格 / fps、错误路径；APNG acTL 循环）与 `animation_demo_is_built_from_spritesheet_and_rebuilt_with_grid`（保存精灵图自动生成演示动图、手动网格重切 2×3 / 12 fps、非动画 / 视频形态拒绝、提示词带演示动图），全量 `cargo test --lib` 897 passed / 0 failed / 6 ignored；前端 `tests/game-asset-library.test.js` 补演示动图字段 / 样式 / 命令守卫；`scripts/ui_smoke.py` 同步演示动图区块、网格重切与灯箱断言；另在真实项目「炫酷打斗」精灵图上验证自动识别（主角劈砍 1×9 / 技能 2×5 / 刀光特效 1×10 / 敌人攻击 4×5）可切出循环 APNG。

## [2.33.156] - 2026-12-23

### 新增
- **动画资产支持「视频（全过程）」**：`animation` 资产新增第 4 种形态 `video`「视频（全过程）」——用 mp4 / webm / mov / m4v 记录技能从起手 → 蓄力 → 释放（挥砍 / 斩击）→ 命中特效 → 收招结束的完整演示；默认资产计划新增「主角劈砍全过程演示视频」「技能全过程演示视频」两项；资产详情新增「全过程演示视频」区块（内联 `<video controls loop muted playsinline>` 循环播放）、「导入全过程视频 / 替换全过程视频」与「解除绑定」按钮；新增命令 `asset_library_import_video` / `asset_library_set_video`（`async + spawn_blocking`），本机视频复制到 `.forge/game-asset-previews/<id>-demo.<ext>`，同名自动另存，绝不覆盖或删除源文件；视频形态资产生成时不走图像模型，用 SVG 占位缩略图，未导入视频会在动作提醒里明确提示。
- **资产页图片 / 视频可放大查看**：所有缩略图（列表 + 详情）可点击打开统一灯箱（`.al-lightbox`）——图片支持按自然尺寸适应窗口、按钮 / Ctrl·⌘+滚轮 / Ctrl·⌘ `+` `-` `0` 缩放（最高 4×）、放大后可滚动查看细节；视频在灯箱中放大播放（保留原生播放控件、循环），Esc / 点遮罩 / 关闭按钮退出；视频超过 24 MB 改走本地资源协议，`forgeasset://` 增加 `Range` 206 分段响应（`Accept-Ranges` / `Content-Range`）支持拖动进度与流式播放。
- **素材/动画面板支持视频**：`game_assets` 允许导入 `.mp4/.webm/.mov/.m4v` 并识别为「视频（全过程）」类型；资产 / UI / 对话提示词补充视频资产路径与用法（先按视频核对 起手 → 命中 → 收招 节奏与命中帧，再落到固定网格单帧 / 骨骼 clip + 独立特效层；视频只作参考，不能整张视频帧当技能底图）。

### 测试
- Rust 新增 `video_animation_assets_import_bind_and_range_protocol` 单测（默认视频资产、导入复制不覆盖、绑定 / 解绑不动原文件与确认状态、新建视频资产、错误路径、协议 Range 206 / 后缀范围 / Accept-Ranges），`cargo test --lib` 894 passed / 0 failed / 6 ignored；前端 `tests/game-asset-library.test.js` 补视频形态 / 灯箱样式 / 命令源码守卫；`scripts/ui_smoke.py` 桩与断言同步 17 个默认资产、视频缩略图角标、视频灯箱、图片灯箱缩放与导入视频流程，并修复资产桩此前就地改副本导致状态不落共享对象的问题。

## [2.33.155] - 2026-12-23

### 新增
- **小游戏技能机制与英雄动作（专项检查「技能机制与英雄动作」）**：新增 `src-tauri/src/game_skill.rs`——把技能定义为「英雄动作关键帧（精灵图固定网格单帧 / 骨骼 clip，分 前摇 → 命中 → 收招）+ 独立特效层（刀光弧线 / 冲击波 / 粒子）+ 命中反馈（hitstop / 受击闪烁 / 屏幕震动 / 伤害飘字）」，按 Three.js / 2D 引擎给出落地要点；注入玩法设计卡第 9 节与对话 / 原型 / 代码提示词；`game_special` 专项检查新增 `skillMechanism`（7 项），流程条、回填提示词、质检中心与结论文案同步。
- **禁止把整张精灵图铺满当技能 / 全屏特效贴图**：`game_asset_library` 校验设计稿里已确认动画资产的用法——`background` 引用动画图且尺寸铺满（`cover` / `100%` / `90%~130%`）时报错（整张图只能作为固定网格单帧裁切的来源）；单帧裁切（`300%` 网格取格等）与普通 `<img>` 展示不报；UI / 资产 / 对话提示词同步写明禁用整张精灵图铺满与单帧裁切方法。
- **验收清单新增「技能机制」分类**：`checklist.rs` 与 `src/acceptance-checklist.js` 新增 `skill` 分类与默认项「技能按英雄动作分段驱动并在命中帧触发独立特效」（小游戏默认验收 7 → 8 项），别名支持 技能机制 / 前摇 / hitstop / 命中帧。

### 调研
- 通过 find-skills 查找并阅读了公开技能文档：scenario-sprite-animation（精灵图网格 / 帧数 / 无文字水印 / 切片前检查）、game-character-sprites（固定帧尺寸、逐动作条带）、meowa game-assets + vfx（帧动画元数据 anchor / 关键帧 / 攻击距离、状态机输入锁定与取消窗口、hitstop / 闪烁 / 震动 / 火花、VFX 归属拆分：贴身发光可烘焙、大范围冲击波独立精灵由代码控制）、twglhk skill-design + fx-craft + char-anim（技能前摇 → 命中 → 收招分段、动作拟人表演与节奏）。

### 测试
- Rust 新增 `game_skill` 2 条单测（提示词按引擎落地且仅小游戏注入、整张精灵图铺满检测与单帧裁切不误报），`game_asset_library` 补设计稿整张铺满检测回归；`cargo test --lib` 893 passed / 0 failed / 6 ignored。前端 `tests/game-special.test.js`、`tests/acceptance-checklist.test.js`、`scripts/ui_smoke.py` 同步 7 项专项检查与 8 项小游戏默认验收。

## [2.33.154] - 2026-12-23

### 新增
- **右侧原型 / UI 预览支持缩放**：原型 `#protoFrame` 与 UI 设计稿 `.ui-stage-frame` 外包一层可滚动缩放视口（`.pz-viewport > .pz-stage`），iframe 用 `transform: scale()` 等比缩放、舞台同步撑出滚动条；右下角新增悬浮缩放条（缩小 / 适应 / 放大 + 当前百分比），支持 Ctrl / ⌘ + 滚轮、Ctrl / ⌘ + `+`/`-`/`0` 快捷键、双击空白处恢复适应；原型标签层随舞台一起缩放，坐标保持对齐；视口尺寸变化（收起线索目录 / 切页 / 窗口缩放）自动重新适配。UI 设计稿「适应」以视口为基准，放大后滚动看细节。
- **小游戏「动画」资产分类：技能精灵图 / 骨骼动画与劈砍动作**：资产库新增第 6 个分类「动画」（`animation`），资产登记动画形态（精灵图逐帧 / 骨骼骨架动画 / 特效序列）与动作名（如 `attack, slash, skill, ult`）；默认资产计划新增「主角劈砍 / 攻击动作（精灵图）」「技能 / 大招动作（骨骼）」「劈砍刀光 / 斩击特效（特效序列）」「敌人攻击 / 受击动作（精灵图）」；资产提示词、UI 提示词、对话约定与玩法设计卡同步要求「技能需要有精灵图或骨骼动画、劈砍 / 攻击要有对应动作资产并与刀光 / 命中特效同步，不能只有静态站姿」。
- **动作资产缺口校验**：新增 `game_asset_library::action_asset_issues`——已有已确认角色资产但缺少劈砍 / 攻击动作、缺少技能动作、动画资产未标注形态、只有特效序列没有角色动作（精灵图 / 骨骼）时，在资产页明确提醒并写入流程门槛提示；资产详情对动画类显示形态 / 动作名表单，列表与详情元信息展示形态与动作名。
- **验收清单新增「动作与技能」专项**：`checklist.rs` 与 `src/acceptance-checklist.js` 新增 `animation` 分类与默认项「技能与劈砍动作用精灵图或骨骼动画实现」（小游戏默认验收 6 → 7 项），分类别名支持 动作 / 精灵图 / 骨骼 / 劈砍 等写法。

### 测试
- Rust 新增 `animation_assets_and_action_gaps_are_tracked` 单测（默认动画资产、提示词列出形态 / 动作、删掉劈砍 / 技能动作后报缺口、手动登记形态校验与补齐）；`cargo test --lib` 全量通过。前端 `tests/game-asset-library.test.js`、`tests/acceptance-checklist.test.js`、`scripts/ui_smoke.py` 桩与断言同步动画分类、动作提示词与 7 项默认验收。

## [2.33.153] - 2026-12-23

### 新增
- **小游戏渲染与画质升级（AAA 渲染管线）**：新增 `src-tauri/src/game_render.rs`，把「升级到 AAA 渲染管线」提示词（HDRI 图像光照、PBR 法线 / 粗糙度贴图、接触阴影、大气景深、物理反射、电影级色调映射、微妙辉光、时间抗锯齿、速度运动模糊，统一应用并保留玩法 / 实时性能）按引擎落地：Three.js 给出 ACESFilmic 色调映射、PMREM 环境贴图（RoomEnvironment，离线）、shadowMap 投影与接触阴影、后处理（UnrealBloomPass 等可选降级）、几何体 / 材质复用；2D 引擎给出等效画质层次（叠加光照、贴地阴影、远景雾层、克制的辉光、vignette）。新建小游戏玩法设计卡自动写入第 8 节「渲染与画质升级」；对话 / 原型 / 代码提示词经 `game_design_prompt_block` 自动注入。
- **小游戏专项检查新增第 6 项「渲染与画质」**：`game_special::CHECK_DEFS` 增加 `renderQuality`（期望 / 验证建议 / 回填提示词 / 流程条 / 质检中心 / 结论文案全部同步为 6 项）；Three.js 起手模板默认启用 ACES 色调映射、环境贴图、阴影与贴地接触阴影、PBR 粗糙度 / 金属度，保证新建项目起手就有画质管线。
- **验收清单新增「渲染与画质」专项**：`checklist.rs`（Rust）与 `src/acceptance-checklist.js`（前端）新增 `render` 分类与默认检查项「渲染管线与画质达到 AAA 标准」，小游戏默认检查项由 5 项增至 6 项。

### 文档
- 新增 `docs/video-report-2026-12-23-ai-game-render-prompt.md`：抖音视频《用 AI 做的游戏不好看？试试这段提示词》拆解报告（视频讲了什么 / 内容脉络 / 技术点与手法 / 可复用结构 / 速记与行动清单 / 对 Forge 小游戏类型的启发与落点）。

## [2.33.152] - 2026-12-23

### 修复
- **小屏幕下项目页签栏展示不下被裁切**：窗口较窄或小游戏项目 13 个页签时，`.topbar .tabs` 既不收缩也不滚动，后面的「验收清单 / 检查点 / 代码 / 缺陷 / 日志 / Hooks 配方」被顶栏 `overflow:hidden` 裁掉无法点击。现在页签栏允许收缩到剩余宽度并横向滚动（隐藏滚动条、可滚动时左右边缘渐隐提示），页签本身不压缩；支持滚轮竖向滚动转横向、鼠标按住拖拽横向滚动（拖拽后不误切页签），切换 / 重绘后当前页签自动滚入可视区，窗口缩放时实时更新滚动状态。窄屏仍保留图标模式。

## [2.33.151] - 2026-12-23

### 修复
- **小游戏界面 / HUD 类资产没进 UI 设计稿**：UI 提示词只列已确认资产路径、没有「界面 / HUD 类资产必须用进设计稿」的约束，且 `build_design_prompt` 的「本地图片路径不要写进设计稿」和资产库提示词互相矛盾，导致 HUD / 开始结算界面资产在 18 页设计稿里一次都没被引用。现在 `build_ui_prompt` 单独列出界面 / HUD 类已确认资产并强制要求用于 HUD 与开始 / 结算界面；`ui_design` 提示词注明小游戏已确认资产必须原样引用；前端 UI 提示词预览兜底同步。生成后的 `validate_ui_pages` / `design_issues` / 资产库校验会检查界面 / HUD 类已确认资产至少被一页设计稿引用，缺失时由自检修复轮补写、仍缺失则明确报错（不再当成功交付）。
- **设计稿 / 原型预览里资产图片裂图**：预览走 `data:text/html` iframe，没有可解析的 base，`../../game-asset-previews/xxx.png` 相对路径全部加载失败。新增本地资源协议 `forgeasset`（只放行已登记项目 `.forge/game-asset-previews/` 下的图片，拒绝项目外路径、`..`、非预览目录与未登记项目）；`ui_page_design` 与 `read_prototype_html` 读取时把资产相对路径改写成本地资源地址，离线预览也能显示且不改磁盘上的设计稿。
- **界面类资产生图是整张拼图 / 带水印**：界面类 `doubao_prompt` 改为要求独立部件排布、彼此留空隙便于裁切，并明确不要文字 / 数字 / 水印 / 整页截图；非界面类资产保持原提示词。小游戏对话约定与玩法设计卡模板改为「优先使用已确认美术资产（含 HUD 与开始 / 结算界面），缺失再回退代码图形占位」。

### 测试
- Rust 新增 2 条单测（界面 / HUD 提示词与设计稿引用校验、本地资源协议只放行登记项目预览目录），全量 `cargo test --lib` 889 passed / 0 failed / 6 ignored；前端 `tests/game-asset-library.test.js` 补提示词兜底与服务端 / 协议源码守卫；`scripts/ui_smoke.py` 补界面 / HUD 资产提示词断言。

## [2.33.150] - 2026-12-22

### 修复
- **美术资产库左侧分类被压扁**：`.al-groups` / `.al-group` 在 flex 列容器里参与收缩，多个分类只露出一条标题、资产项被裁掉；现在左右滚动区子项 `flex-shrink:0`，分组保持完整高度，左侧独立滚动可看到每个资产。
- **确认全部资产与下一步入口不明显**：资产工具栏新增「确认全部资产」与「生成 UI 设计稿」按钮；确认全部后按钮状态实时切换，生成 UI 按钮在门槛满足时可直接点击，不必滚到右侧底部找入口。右侧「下一步：生成 UI 设计稿」区域与门槛提示保持不变。

## [2.33.149] - 2026-12-22

### 修复
- **本地图像代理通道 401**：切换为本地网关时，Base URL / 模型可能沿用了火山方舟地址与豆包模型，导致本地 Key 被发往火山方舟返回 401 `The API key format is incorrect`。现在前端切换通道会重置对应默认值（本地默认 `http://127.0.0.1:7863/v1` + `cn:hunyuan-image-alpha`），保存与读取状态都做规范化；后端 `doubao_config_from` / `doubao_status` 增加防串通道自愈，本地通道遇到 `volces.com` / `ark.cn` 地址或 `doubao-*` 模型时自动回退本地默认，绝不把本地 Key 发到外部域名。
- 错误前缀由「豆包资产」改为通用的「资产」，新增单测覆盖本地通道误填方舟地址 / 模型的自愈行为。

## [2.33.148] - 2026-12-22

### 新增
- **美术资产图像生成支持本地代理网关**：资产页「豆包生图设置」升级为「图像生成设置（豆包 / 本地代理）」，可选豆包 API（火山方舟 Seedream）或本地 OpenAI 兼容代理网关（默认 `http://127.0.0.1:7863/v1`，默认模型 `cn:hunyuan-image-alpha`），本机已有 WorkBuddy2API 等代理时无需外部 Key 通路即可生成真实图片；本地地址 / 模型 / API Key 只写本机 `forge-config.json`（0600），不进仓库、不回显、不写日志。
- **生成通道配置命令扩展**：`asset_library_set_doubao` 支持 `provider`（`doubao` / `local`）与 `baseUrl`；状态返回 provider / model / baseUrl / defaultBaseUrl，前端状态芯片显示当前通道，未配置时继续引导配置而非生成 SVG 占位图。

## [2.33.147] - 2026-12-22

### 新增
- **小游戏美术资产接入豆包图像生成**：新增「豆包生图设置」弹窗（火山方舟 API Key + 图像模型名，默认 `doubao-seedream-4-0-250828`）；Key 只存本机 `forge-config.json`（0600），界面、日志与状态均不回显原文。配置后「用豆包生成美术资产 / 按当前风格全部重生成 / 单资产重新生成」会调用火山方舟 `/api/v3/images/generations` 生成 1024×1024 真实图片并落盘 `.forge/game-asset-previews/<id>.png|jpg|webp`，替换本地 SVG 示意缩略图。
- 新增 Rust 命令 `asset_library_doubao_status` / `asset_library_set_doubao`（`async + spawn_blocking`）；`generate_assets_with_doubao` / `regenerate_asset_with_doubao` 传入配置，旧的无 Key 本地 SVG 逻辑保留为兜底，但前端未配置时不再自动生成本地示意，而是打开豆包配置引导。

### 修复
- **浅色/白色占位小人资产无法确认**：未配置豆包时不再重复生成蓝白 SVG 模板冒充 AI 资产；配置后按「风格令牌 + 资产名称 / 用途」生成包含画风、主体、氛围与无文字约束的提示词，生成真实图片后再让用户逐张确认。

## [2.33.146] - 2026-12-22

### 新增
- **小游戏资产库与原型先资产后UI**：小游戏项目缺少统一的资产库；原型阶段不应再一键生成 UI，而应先选择风格生成角色、场景、道具等资产，确认资产后再基于这些资产生成界面，避免界面与美术设定脱节。目标是补齐资产库并理顺「风格→资产→UI」的原型流程。（新增小游戏资产库页签/面板：按角色、场景、道具、UI、音效等分类登记资产，记录来源、用途与关联（数值卡/角色配置），支持缩略图预览和单文件定位。；把原型页「一键生成 UI」改为分步流程：先选风格/美术预设 → 生成资产清单与预览 → 确认资产后再生成 UI，未生成资产时不允许直接跳到 UI。；资产与 UI 生成解耦且可回退：每步产物独立保存，资产可单独重生成或换风格，UI 生成读取已确认资产并继承同一风格令牌保证一致。；复用现有设计预设与风格体系：选择风格时使用 design_presets 复用现有风格令牌，资产提示词与 UI 提示词共享这些令牌，产物均通过非空白/非占位校验，不符合的会被拦下，不能被当作成功。；流程状态写入文件并可见：资产库与「风格→资产→UI」步骤进度写入项目 .forge/ 并在流程条展示，接入检查点快照与恢复；补充 Rust 单测、前端测试与 UI 冒烟断言。）

## [2.33.145] - 2026-12-22

### 新增
- **继承补齐小游戏美术资产库与「风格 → 资产 → 确认 → UI」分步流程的验证与回归守卫**：资产流程条补 `#alFlow` 锚点供 UI 冒烟定位；UI 冒烟桩的资产提示词按真实后端格式注入完整资产清单（含主角 / 分类 / 用途 / 关联 / 文件路径）；新增前端源码守卫断言（流程条锚点、冒烟桩、占位校验逻辑）与 Rust 回归单测。

### 修复
- **UI 设计稿占位校验误判合法表单与说明注释**：`validate_ui_html` 原先裸查 `placeholder`，会把正常的 `<input placeholder="...">` 属性判成未完成占位符；中文状态词也未剔除注释，导致说明注释里的「占位」误报。现在对齐 `prototype::verify_preview`：模板占位符按原文严格检查，中文状态词先去掉 HTML / CSS / JS 注释再查，合法的 placeholder 属性与说明注释不再被拦下。
- **小游戏资产页流程条缺少定位锚点**：`assetFlowHtml` 生成的 4 步「风格预设 → 生成资产 → 确认资产 → 生成 UI」流程条补上 `id="alFlow"`，UI 冒烟可正常校验步骤数量与点击跳转。
- **UI 冒烟资产提示词桩与后端不一致**：冒烟桩 `assetPrompt` 只含资产数量不含资产条目，导致「资产提示词包含主角」断言失败；现按后端 `build_asset_prompt` 口径输出资产清单。

## [2.33.144] - 2026-12-22

### 新增
- **小游戏美术资产库**：新增 `src-tauri/src/game_asset_library.rs` 与 7 个 `async + spawn_blocking` 命令（`asset_library_state` / `asset_library_set_style` / `asset_library_generate` / `asset_library_regenerate` / `asset_library_save_asset` / `asset_library_remove_asset` / `asset_library_confirm`），按角色 / 场景 / 道具 / 界面 / 音效 5 类登记资产，记录来源、用途与关联（数值卡 key / 角色配置），生成缩略图 SVG 预览（`.forge/game-asset-previews/`）并支持单独重新生成、手动登记、在 Finder 中单文件定位；登记表与进度写入 `.forge/game-asset-library.json`，移除登记不删除任何文件。
- **「风格 → 资产 → 确认 → UI」分步流程**：复用 `design_presets` 设计规范预设作为风格令牌，资产提示词与 UI 提示词共享同一套主色 / 字体 / 字号 / 间距 / 圆角令牌；资产与 UI 产物独立落盘、可回退，换风格会把生成资产标记为待重生成，资产可单独重生成或全部重生成；UI 生成前强制要求已选风格、已生成资产并全部确认（前端按钮禁用 + 后端 `prototype_to_ui` / `ui_redesign` 门槛拒绝），未确认 / 待重生成时不能生成 UI。
- **原型页改造与产物校验**：小游戏原型页不再一键跳 UI，改为进入「资产」页分步流程；UI 提示词注入同一风格令牌与已确认资产清单；资产预览 SVG 与 UI 设计稿均通过非空白 / 非占位校验（空壳、占位符、截断、缺正文会被拦下报错，不能当成功）。
- **流程条、检查点与测试**：小游戏流程新增「美术资产」步骤（共 6 步），资产页显示 4 步「风格预设 → 生成资产 → 确认资产 → 生成 UI」进度条与提示词预览；`.forge/game-asset-library.json` 与 `.forge/game-asset-previews/` 纳入项目检查点快照与恢复（新增 `assets` 节点 / 产物类型）；新增 `src/game-asset-library.js`、`tests/game-asset-library.test.js`、Rust 单测与 `scripts/ui_smoke.py` 桩 / 断言，同步 `tests/entry-import.test.js` / `tests/flow-checkpoint.test.js`。

### 修复
- 无。

## [2.33.143] - 2026-12-22

### 修复
- **原型页面因注释里的「占位」被误判失败**：`verify_preview` 原先对整份 HTML 裸查「占位」，CSS / JS 说明注释里的正常文字（例如「代码绘制角色占位，素材缺失兜底」）也会触发占位符失败，导致第 2 页生成完成却被标失败、第 3 页停在暂停、流程不继续。现在模板占位符仍按原文严格检查；「占位 / 待补充 / 待实现」等状态词先去掉 HTML / CSS 块注释再检查；新增回归单测。
- **重试已完成页面不再要求再次改文件**：重试失败页 / 暂停页时，允许页面沿用上次已写好的完整内容（仍校验 `data-page` 容器与验收），避免「没有对页面做出修改」把已完成页面二次判失败，重试后可继续执行剩余页面。

## [2.33.142] - 2026-12-22

### 新增
- **小游戏项目能力补充建议**：在现有玩法设计卡、数值卡和 5 步流程基础上，梳理小游戏项目仍缺的专项能力，给出可实施的补充项，覆盖玩法、数值、可玩性验收与产物证据。（在 5 步流程中补上小游戏专项检查项：核心循环、关卡与难度曲线、失败与重开、首局引导、存档与恢复，并在流程条上可见；数值卡扩展经济系统与难度曲线：产出、消耗、掉落、升级成本、关卡难度参数，并提供实时校验与提示词预览；原型与 UI 验收清单新增小游戏专项项：可玩性、触控与键鼠操作、分辨率适配、帧率与加载时长、重开与存档；质量检查与产物清单增加小游戏专项证据：通关验证截图或录屏、性能数据、失败与重开流程验证，失败项可回填对话修复；按小游戏类型（休闲、放置、塔防等）提供玩法设计检查清单与常见坑提示词模板，新建小游戏时自动注入）

## [2.33.141] - 2026-12-21

### 新增
- **小游戏专项检查与流程条**：在现有玩法设计卡、数值卡和 5 步流程基础上，新增 5 项小游戏专项检查（核心循环、关卡与难度曲线、失败与重开、首局引导、存档与恢复），流程条下方可见并可点击跳转「专项」页逐项标记通过 / 未通过 / 待验收与备注；验收步骤需同时通过 5 项专项检查才算完成，未通过项支持一键回填对话修复（只预填输入框，不自动发送、不联网）。
- **数值卡扩展经济系统与难度曲线**：默认数值卡新增产出（`economy.outputBase` / `outputGrowth`）、消耗与升级成本（`cost.upgradeBase` / `upgradeGrowth`）、掉落价值（`drop.value`）、关卡 / 波次总数与难度成长（`level.totalWaves` / `hpScale` / `speedScale` / `rewardScale`）；实时校验补充跨参数提醒（难度系数不大于 1、成长系数小于 1、产出成长快于成本成长、掉落概率为 0、波次非整数），提示词预览与注入要求同步补充经济系统与难度曲线约束。
- **原型 / UI 验收清单小游戏专项项**：小游戏项目「从产物生成」与对话回退默认清单额外生成可玩性、触控与键鼠操作、分辨率适配、帧率与加载时长、重开与存档 5 项专项验收（前端与 Rust 分类归一 / 标签 / 期望口径一致），未通过项回填对话时一并带上。
- **小游戏专项证据与质量检查**：新增 `src-tauri/src/game_special.rs` 与 5 个 `async + spawn_blocking` 命令（`game_special_read` / `game_special_mark` / `game_special_attach_evidence` / `game_special_set_genre` / `game_special_fail_prompt`），只读扫描 `.forge/evidence/`、`evidence/`、`screenshots/`、`recordings/`、`test-results/`、`docs/`、`prototype/` 识别通关验证截图或录屏、性能数据、失败与重开流程验证，支持手动登记项目内证据路径（拒绝项目外路径与 `..`）；产物清单页与产物质检中心（新增「小游戏」工具）展示 3 类证据、5 项专项检查与缺口待办，失败项可回填对话修复。
- **类型玩法检查清单与常见坑提示词模板**：按休闲、放置 / 挂机、塔防、跑酷、消除、射击、平台跳跃、解谜、模拟经营、冒险 / 角色扮演、通用 11 种小游戏类型提供检查清单、常见坑与提示词模板；新建小游戏自动在玩法设计卡写入「类型玩法检查清单与常见坑」并落 `.forge/game-special.json` 模板，`game_design_prompt_block` 自动注入专项检查状态与类型指南，可在「专项」页切换类型。
- **前端界面与测试**：新增纯逻辑模块 `src/game-special.js` 与 `tests/game-special.test.js`，`src/main.js` 新增小游戏专属「专项」页签（左右分屏：左侧 5 项专项检查与备注 / 右侧 3 类证据、类型指南与提示词预览，两侧独立滚动），同步更新 `scripts/ui_smoke.py` 桩与断言、`tests/game-balance.test.js`、`tests/acceptance-checklist.test.js`、`tests/entry-import.test.js`。

### 修复
- 无。

## [2.33.140] - 2026-12-21

### 新增
- **手动需求由本机 Claude 理解并生成描述 / 解答要点**：任务中心输入需求后先调用 `self_upgrade_todo_prepare`，由本机 Claude 拆出独立问题，生成简短标题、1~2 句需求描述与 3~5 条可验收的解答 / 实现要点（`features`），再写入待办；Claude 不可用或输出不合法时回退本地规则拆分，不阻断提需求。例如一句话里包含「是否需要数值卡」「整个流程有没有优化空间」两个问题时，会分别拆成 `问题 1 / 问题 2` 并给出对应解决要点。
- **待办卡片展示解答要点**：`self_upgrade_todo_add` 支持接收 `features`；任务中心手动提需求生成的待办会展示需求描述与多条解答 / 实现要点，和嗅探生成的待办格式一致。

## [2.33.139] - 2026-12-21

### 修复
- **手动需求自动拆成多个问题描述**：输入「小游戏类型的项目，是不是还应该有数值卡之类的，整个流程有没有优化空间」这类一句话多个问题时，不再只存成标题；`add_manual_todo` 会把问题点拆分出来，生成「用户提出了 2 个问题 / 需求点」描述与 `问题 1 / 问题 2` 要点列表，待办卡片与实现阶段都能看到完整拆解。单问题会生成「需求理解：…」，普通单需求保持原文描述。
- **磁盘空间展开多个分类无法滚动**：`#diskBody` 继承 `.vt-page-body.vt-stack` 的 `overflow:hidden`，展开多个大分类后内容被裁掉且不能滚动；现在磁盘空间页面主体显式 `overflow-y:auto`，可正常滚动查看全部展开内容。
- **滚动规范写入自升级与项目规范**：新增滚动硬性规范——可能超过一屏的区域必须可滚动（父级 `min-height:0`、滚动容器 `overflow-y:auto`）；页面主体默认 `overflow:hidden` 时，新增可展开大块 / 长列表必须显式可滚动或放进独立滚动容器，禁止展开内容被裁掉；列表 / 报告 / 日志都要有独立滚动区。

## [2.33.138] - 2026-12-21

### 修复
- **手动生成待办保留完整需求描述**：任务中心输入单行需求时，不再只把内容当标题导致描述为空；现在标题取首行，描述始终写入完整原始需求（多行时取首行之外的内容），待办卡片会展示具体描述，实现阶段也能拿到完整上下文。Rust `add_manual_todo` 同步兜底：描述为空时回填标题。

## [2.33.137] - 2026-12-21

### 新增
- **阻断项验收工作台**：把角色与 3D 质量报告升级为期望、实际、证据闭环的可行动工作台（报告首页按阻断、警告、通过分组，并显示每个阻断项对应的输入资产、检查规则与证据截图或日志；每项阻断项支持查看证据、定位产物、复跑单项检查、标记已处理，复跑后自动更新摘要；生成可复制的本地修复摘要，包含期望、实际、证据、修复动作，便于下一轮自升级迭代）
- **原型/UI 验收清单闭环**：在对话开发后生成结构化验收清单并与原型/UI 产物绑定，形成可勾选的本地验收闭环。（对话结束时自动生成验收项，如布局、交互、可访问性与资产引用检查；验收项可关联到具体原型/UI 文件，点击可定位产物或截图；未通过项一键回填到对话上下文，让下一轮修改聚焦失败点）
- **项目流程检查点与一键恢复**：在新建/导入/对话/原型/UI/验收节点自动生成本地检查点，崩溃或误操作后可恢复到最近稳定状态。（关键流程节点自动生成检查点：项目创建、导入完成、对话里程碑、原型/UI 版本、验收完成；项目页显示检查点时间线，支持对比、命名和恢复到指定节点；恢复前自动保存当前状态为“恢复前检查点”，避免二次丢失；工具产物路径与验收结论写入同一检查点，方便从项目流程跳转到工具流程）
- **小游戏类型的项目，是不是还应该有数值卡之类的，整个流程有没有优化空间**：

## [2.33.136] - 2026-12-21

### 新增
- **小游戏「数值卡」**：小游戏项目新增「数值」页签与 `.forge/game-balance.json` 数值卡，按玩家 / 敌人 / 关卡 / 得分与经济分组维护数值、单位、上下限与备注，并填写成长公式 / 数值说明；支持添加 / 删除参数、实时校验（空 key、空格 key、重复 key、空名称、非数字、上下限倒置 / 非数字、越界、重复名称提醒），错误必须修正后才能保存并给出人话错误与修复建议。
- **数值卡注入对话 / 原型 / 代码**：新建小游戏自动落默认数值卡模板（`template: true`，保存后标记已完善）；`game_design_prompt_block` 同步注入 `game_balance_prompt_block`，对话、玩法原型、原型修改 / 分页 / 一句话创建、UI 设计 / 复刻提示词都会读取数值卡与成长公式，并要求代码按数值卡执行、不另写硬编码。
- **小游戏流程优化**：新增 `game_flow_state` 返回 5 步流程（玩法设计卡 → 数值卡 → 玩法原型 → 界面 / HUD（可选）→ 验收清单）的完成状态、进度与下一步；玩法页与数值页顶部新增可点击流程条 + 「下一步」按钮，自动跳转对应页签；玩法设计卡模板同步补充数值卡约定与验收项，新建提示与 README 文档同步说明数值卡。
- **前端 / Rust 实现与测试**：新增 `src-tauri/src/game_balance.rs`（模板、校验、读取 / 保存、提示词注入、流程进度、3 条单测）与 `src/game-balance.js`（纯逻辑校验 / 归一 / 分组 / 提示词预览 / 流程归一）；`commands.rs` 新增并注册 `game_balance_read` / `game_balance_save` / `game_flow_state`（均 `async + spawn_blocking`，只写本机 `.forge/`，不删除用户文件）；数值页左右分屏（左侧分组参数编辑 + 成长公式，右侧实时校验 + 提示词预览，两侧独立滚动），全部文本走 `esc()`；新增 `tests/game-balance.test.js` 与 `scripts/ui_smoke.py` 冒烟桩与断言。

### 修复
- 无。

## [2.33.135] - 2026-12-21

### 新增
- **项目流程检查点与一键恢复（补完继承）**：在新建项目、导入完成、对话里程碑、原型版本、UI 版本与验收完成节点自动保存本机检查点（`<项目>/.forge/checkpoints/`）；项目页「检查点」页签提供左侧时间线 + 右侧详情 / 对比左右分屏（两侧独立滚动），支持命名、与其它检查点对比（新增 / 修改 / 移除文件、产物差异、验收结论变化）以及恢复到指定节点；恢复前自动保存「恢复前检查点」，只写回快照内受管文件，**绝不删除用户文件**。
- **工具产物与验收结论同写检查点**：每条检查点记录原型 / UI 设计稿 / 截图 / 验收报告等产物路径（含存在性）与当时验收结论，详情页可跳转原型页 / UI 页 / 验收清单页或在 Finder 中显示产物，实现项目流程与工具流程互跳。
- **Rust 检查点模块与命令**：`src-tauri/src/checkpoint.rs`（索引与快照原子读写、哈希清单、快照限额、恢复前保护、对比、产物与验收收集）配合 5 个 `async + spawn_blocking` 命令 `checkpoint_load` / `checkpoint_create` / `checkpoint_rename` / `checkpoint_restore` / `checkpoint_compare`（已在 `lib.rs` 注册）；前端纯逻辑模块 `src/flow-checkpoint.js` 负责节点标签、状态 / 对比归一、恢复确认文案与统计。
- **测试覆盖**：`checkpoint.rs` 5 条 Rust 单测、`tests/flow-checkpoint.test.js` 与 `tests/entry-import.test.js` 模块导入顺序守卫、`scripts/ui_smoke.py` 检查点自动埋点 / 分屏 / 转义 / 命名 / 对比 / 恢复确认默认取消与恢复前保护断言均已就位。

### 修复
- **中断后的继承收尾**：重新校验入口模块顺序与检查点命令注册，确保上层中断不影响已落地的检查点时间线、对比与恢复闭环；`npm run build` 通过，`cargo test --lib` 873 passed / 0 failed / 6 ignored。

## [2.33.134] - 2026-12-21

### 新增
- **阻断项验收工作台闭环（角色 / 动作 / 动捕质量报告）**：报告页升级为「期望 / 实际 / 证据」可行动工作台，首页按**阻断 / 警告 / 通过**分组并实时汇总计数；每条阻断项卡片与详情展示**输入资产、检查规则、证据类型（截图 / 日志 / 报告）与 findingId**，保留原有左右分屏、返回入口与四栏信息。
- **证据预览 / 定位产物 / 标记已处理 / 复跑单项检查**：新增 `quality_evidence_preview`（截图走 `data:` URL、HTML 报告 / 日志去标签后输出纯文本摘录，白名单拒绝任意路径）、`quality_rerun_check`（只读最新结果 JSON 重算目标检查项，返回更新后的完整摘要）、`quality_fix_summary` 三个 `async + spawn_blocking` 命令；每项支持查看证据、定位产物、标记已处理、重新验收与复跑单项检查，复跑通过 / 仍未通过都会自动更新分组计数与摘要，请求失败保留当前报告并给出人话提示。
- **可复制的本地修复摘要**：新增 `src/quality-workbench.js` 与 `quality_fix_summary` 命令，生成包含**期望、实际、证据、修复动作、输入资产、findingId、验收状态**的纯文本摘要（支持单项或全部），一键复制供下一轮自升级迭代引用；仅本机处理、不联网、不上传、不删除用户文件。
- **Rust 摘要字段扩展与测试**：`blocker_review.rs` 的 `BlockerItem` 新增 `findingId` / `inputAsset` / `checkRule` / `evidencePath` / `evidenceKind`，`BlockerEvidence` 新增 `kind`；`BlockerSummary` 新增 `inputAsset` / `passedChecks` / `groupCounts`；`quality.rs` 新增 7 条单测，`tests/quality-report.test.js` 覆盖阻断态、复跑成功态、未通过态、请求失败态与修复摘要，`scripts/ui_smoke.py` 补证据预览 / 复跑 / 修复摘要桩与分组、证据预览、复跑三态断言。

### 修复
- **连续复跑回放旧结果**：复跑单项检查的返回新增 `freshResult`（本次复跑使用的完整最新结果 JSON），前端复跑后继续携带它进行下一次复跑，避免回放旧结果把已通过的检查项重新带回摘要；旧后端未返回时清空缓存，回落到结果路径 / 同目录结果 JSON。
- **回归测试**：`src-tauri/src/quality.rs` 新增 `rerun_check_returns_fresh_result_for_chained_reruns` 单测；`tests/quality-report.test.js` 补 `freshResult` 归一 / 丢弃与源码守卫；`scripts/ui_smoke.py` 断言第二次复跑请求携带最新结果。

## [2.33.133] - 2026-12-21

### 新增
- **磁盘空间工具分级展示**：文件列表改为按分类折叠展示（应用程序 / 开发者 / 文稿 / 照片 / iCloud 云盘 / 缓存 / 系统数据 / 其他），每个分类显示用途说明、文件数、可清理数量与占用大小；点击分类展开具体文件，支持搜索 / 筛选时自动展开匹配分类。
- **UI 一致性规范**：自升级提示词与 `CLAUDE.md` 新增 UI 一致性硬性规范——同一工具栏 / 表单内按钮、输入框、下拉框统一高度（默认 30px）、圆角、字号与内边距，禁止 `.btn` 与 `.btn-sm` 混排，新增页面必须复用现有控件类与 CSS 变量。

### 修复
- **磁盘空间工具栏控件大小不一**：修正 `.btn.btn-sm` 继承 `.btn` 36px 高度导致「删除所选」等按钮比旁边 `.btn-sm` 高的问题，统一为 30px；磁盘工具栏搜索框 / 下拉框 / 按钮统一高度与圆角。

## [2.33.132] - 2026-12-21

### 新增
- **工具库新增「磁盘空间」工具**：扫描当前用户目录与 /Applications，展示磁盘已用/可用/使用率与分类占比（应用程序 / 开发者 / 文稿 / 缓存 / 系统数据 / 其他），逐项列出文件路径、大小、用途说明、能否删除与删除风险；支持搜索、按可删除性筛选、全选可清理、勾选后二次确认删除，删除完成自动重扫。
- Rust 新增 `disk_scan` 模块与 `disk_scan_overview` / `disk_delete_items` 异步命令（`async + spawn_blocking`）：只允许删除用户目录或 /Applications 内路径，受保护路径（Forge 自身数据、Forge 本地转写 Whisper 模型、Forge.app、钥匙串 / SSH、Git 对象）禁止删除；提供用途与删除建议分类单测。

## [2.33.131] - 2026-12-21

### 新增
- **原型 / UI 验收清单闭环**：项目视图新增「验收清单」页签，对话结束后自动解析回复里的结构化验收清单 JSON 并落盘到 `<项目>/.forge/checklist/state.json`；没有 JSON 或解析失败时自动回退生成**布局 / 交互 / 可访问性 / 资产引用**四类默认检查项，并给出解析失败提示，不再把空白/坏数据当成功。
- **验收项绑定原型 / UI 产物与截图**：每条验收项可关联 `prototype/index.html`、`.forge/ui/designs/*.html`、`.forge/ui/pages/` 或 `.forge/checklist/screenshots/` 等本机产物（只接受项目内路径，拒绝 `..` / 项目外绝对路径 / `file:`）；支持在页面内只读预览截图（data URL）或 HTML / 文本摘录，并支持一键定位到原型页 / UI 页 / 在 Finder 中显示。
- **勾选 / 未通过持久化与失败项高亮**：验收项支持勾选通过、标记未通过、恢复待验收；左右分屏（左侧验收项列表、右侧详情与产物预览）各自独立滚动，未通过项红色高亮并实时汇总「通过 / 未通过 / 待验收」数量；同 id 验收项重新生成时保留旧勾选与未通过状态。
- **未通过项一键回填对话**：把未通过 / 待验收项按「期望 / 当前说明 / 关联产物 / 截图」整理成定向提示词，一键回填到对话输入框（只预填、不自动发送、不联网、不上传），让下一轮修改聚焦失败点。
- **Rust 验收清单命令（仅本机）**：新增 `src-tauri/src/checklist.rs` 以及 7 个 `async + spawn_blocking` 命令：`checklist_load`、`checklist_save`、`checklist_mark`、`checklist_link_artifacts`、`checklist_link_artifact`、`checklist_artifact_preview`、`checklist_fail_prompt`；原子写入项目状态文件，不删除 / 修改用户原型与 UI 文件。
- **测试覆盖**：新增 `tests/acceptance-checklist.test.js`（结构化解析、解析失败回退、状态归一、合并持久化、汇总筛选、失败项回填与源码守卫）与 Rust `checklist` 6 条单测（归一 / 勾选持久化 / 产物白名单关联 / 回填提示词 / 预览 / 路径越界拒绝）；`scripts/ui_smoke.py` 补 7 个命令桩与页签分屏、失败项高亮、勾选持久化、关联产物、截图预览、定位原型页、Finder 定位、回填对话、对话自动生成与解析失败回退断言。

### 修复
- **入口导入测试同步**：`tests/entry-import.test.js` 的纯逻辑模块顺序补齐 `quality-workbench` 与 `acceptance-checklist`，与新入口 import 顺序保持一致。
- **清单文本转义**：验收项标题 / 期望 / 说明 / 产物路径 / 预览摘录统一经 `esc()` 渲染；预览截图使用图片 `data:` URL，不使用 iframe / `srcdoc`。

## [2.33.130] - 2026-12-21

### 新增
- **修复启动期 TDZ 崩溃并加错误恢复兜底**：定位并消除 Cannot access 'E' before initialization 的模块初始化顺序问题，同时给全局异常一个可恢复的界面兜底。（把入口顶层跨模块常量改为惰性访问，消除循环依赖引发的 TDZ 崩溃；window.onerror 与 unhandledrejection 统一捕获，展示重载视图 / 回到项目列表动作；开发态把堆栈与模块定位写入本地结构化日志，便于下一轮复现定位）
- **工具命令参数守卫与结构化错误**：为 Tauri 工具命令加统一参数校验与错误映射，短视频章节结构化缺参不再抛出原始 missing required key input。（调用 video_transcript_structure 等命令前校验必填 input，缺失时给出可操作提示而非原始报错；Rust 侧统一 serde 解析失败的错误码与期望 / 实际 / 证据三段式消息；一套守卫覆盖短视频、UP 主、Blender、Sculta 与嗅探工具调用）
- **本地报告打开失败的可恢复处理**：修复反复出现的 打开失败：打开失败：Launcher /usr/bin/open 错误，把死路提示变成可执行的兜底动作。（打开前校验报告文件是否存在，路径过长或含特殊字符时给出明确原因；错误前缀去重，Toast 不再叠加两层 打开失败；提供 在 Finder 中显示 / 复制完整路径 两个兜底动作，长文件名只截断显示、不截断真实路径）
- **质量门禁阻断项内联验收面板**：把最高频的 角色质量检查发现阻断项，请看报告 提示升级为可直接定位与勾选的内联验收清单。（阻断项按期望 / 实际 / 证据三段式展开，不再只给一句结论；每项提供 定位到问题 与 应用建议修复 动作，并保留查看完整报告入口；修复后可勾选验收清单，未通过项自动高亮并汇总剩余数量）
- **自升级任务状态与取消面板**：给自升级互斥状态一个可见的任务面板，支持心跳、取消与陈旧锁恢复，不再只提示不能手动释放。（设置页展示当前任务 ID / PID / 启动时间 / 最近心跳；提供 取消任务 与 强制清理陈旧锁 两个明确动作，并执行二次确认；幂等启动：重复点击不再拉起第二个进程；心跳超时自动判定死锁并允许释放）

## [2.33.129] - 2026-12-21

### 新增
- **阻断项验收工作台**：把角色 / 动作 / 动捕质量报告升级为「期望 / 实际 / 证据」闭环的可行动工作台。报告首页按**阻断 / 警告 / 通过**三组展示并实时汇总计数；每条阻断项卡片与详情展示对应的**输入资产、检查规则、证据类型（截图 / 日志 / 报告）与 findingId**，支持「查看证据」「定位产物」「复跑单项检查」「标记已处理」「重新验收」与「复制本项修复摘要」；原有左右分屏与返回入口保持不变。
- **证据预览（仅本机只读）**：新增 `quality_evidence_preview` 命令（`async + spawn_blocking`），截图（png / jpg / webp / gif）编码为 `data:` URL 在内联面板预览，HTML 报告 / 日志去除标签与脚本后输出纯文本摘录（超长自动截断并提示）；白名单只接受 Forge 生成报告 / 结果与 `quality-reports/` 等产物目录里的截图 / 日志，拒绝任意路径。
- **复跑单项检查与摘要自动更新**：新增 `quality.rs` 的 `finding_id` / `evidence_path` / `rerun_check` 与 `quality_rerun_check` 命令，只读最新结果 JSON（工具页当前结果、显式路径或同目录 `forge-角色质量-result.json`）重算目标检查项，返回通过 / 仍未通过与**自动更新后的完整摘要**；通过后该项从阻断列表移除、选中下一条，未通过则更新实际证据；缺少结果 JSON 时给出「先重新运行质量检查」的人话提示并保留当前摘要。
- **可复制本地修复摘要**：新增 `quality_fix_summary` 命令与前端兜底 `buildLocalFixSummary`，生成包含**期望、实际、证据、修复动作、输入资产、findingId、验收状态**的纯文本摘要，一键复制到剪贴板供下一轮自升级迭代引用；另有纯逻辑模块 `src/quality-workbench.js` 负责分组、归一、复跑结果状态迁移（成功 / 未通过 / 请求失败）与转义前原文保留。
- **Rust 摘要字段扩展**：`blocker_review.rs` 的 `BlockerItem` 新增 `findingId` / `inputAsset` / `checkRule` / `evidencePath` / `evidenceKind`，`BlockerEvidence` 新增 `kind`；`BlockerSummary` 新增 `inputAsset` / `passedChecks` / `groupCounts`，同时归一报告 `checks` 里状态为 `pass` 的通过项。

### 修复
- **复跑后状态不同步**：复跑成功或仍未通过都会用最新摘要覆盖当前工作台摘要与分组计数（阻断 / 警告 / 通过）；请求失败时通过 `failedRerunState` 保留当前摘要与选中项并展示可操作错误横幅，不再清空报告或停在旧状态。
- **证据内容安全展示**：证据日志摘录与复跑更新后的「实际」字段一律经 `esc()` 转义，HTML 标签与脚本只作为文本展示；`quality_evidence_preview` 不读取任意用户路径、不修改 / 删除用户文件。
- **回归测试**：`src-tauri/src/quality.rs` 新增 6 条单测（字段 / 分组归一、复跑成功、复跑未通过、无效目标与缺失结果、截图 / 日志 / HTML 证据预览与白名单拒绝、修复摘要四段式与本机提示）；新增 `tests/quality-report.test.js` 覆盖阻断态分组、复跑成功态、未通过 / 请求失败态与源码守卫；`scripts/ui_smoke.py` 补证据预览 / 复跑 / 修复摘要桩与分组、查看证据（日志转义 + 截图 data URL）、定位产物、复跑成功 / 未通过 / 失败、本地修复摘要断言。

## [2.33.128] - 2026-12-21

### 新增
- **启动期 TDZ 崩溃兜底与入口惰性化**：入口 `src/main.js` 顶层跨模块工厂 `invokeTool`（`createToolInvoker`）与 `crashTracker`（`createCrashTracker`）改为 `lazyValue` 惰性访问，首次真正使用时才构造并缓存，延续 `P` / `U` / `C` 状态指针与主题缓存 / 分类偏好 / 牵引线的惰性化，消除模块顶层初始化顺序依赖引发 `Cannot access 'E' before initialization` 的触发路径。
- **全局异常统一捕获与可恢复兜底**：`window.onerror` 与 `unhandledrejection` 统一入口把源文件 / 行 / 列 / 原始堆栈传入崩溃记录，恢复卡片固定提供「重载当前视图 / 回到项目列表 / 复制本机诊断」三个并列入口，并展示首个报错位置（模块定位）；所有内部 / 远端文案继续经转义。
- **开发态结构化崩溃日志（仅本机）**：新增 `parseCrashLocation` / `formatCrashLocation` / `normalizeCrashModule` / `buildDevCrashLogEntry` 纯函数（`src/error-recovery.js`），解析 Chrome / Firefox / `file://` / 打包产物堆栈首帧为 `模块:行:列 · 函数`；开发态（`IS_DEV`）把原始堆栈 + 模块定位 + 触发页面 / 状态路径 / 最近操作写入本机 `local-insights/dev-crash-log.jsonl`（JSON Lines，超长自动保留最近 200 条），发布态默认不写。
- **Rust 开发态日志命令**：新增 `record_dev_crash_log` 与 `list_dev_crash_logs` 命令（均 `async + spawn_blocking`，注册在 `lib.rs`），`error_recovery.rs` 新增 `StackLocation` 堆栈解析 / 模块路径归一、`DevCrashLogEntry` 结构化条目、追加与读取函数；`CrashRecord` 新增 `moduleLocation` 字段并在合并时保留 / 更新。
- **入口导入冒烟测试**：新增 `tests/entry-import.test.js`，按真实依赖顺序加载纯逻辑模块后在独立 vm 上下文中执行 `src/main.js` 顶层初始化（生产态 & 开发态），覆盖模块初始化顺序、循环依赖守卫、跨模块工厂惰性构造与 `boot()` 同步段不抛 TDZ；扩展 `tests/error-recovery.test.js` 模块定位 / 开发态条目 / 卡片转义断言与源码守卫；`scripts/ui_smoke.py` 新增 `record_dev_crash_log` / `list_dev_crash_logs` 桩、恢复卡片模块定位与开发态结构化日志断言；`src/styles.css` 新增 `.rf-module-line` / `.rf-module-badge` 样式。

### 修复
- **崩溃恢复卡片展示模块定位**：`crashDiagnosticsText` 与恢复卡片新增「模块定位：模块:行:列 · 函数」一行（解析不到时省略），恢复卡片开发态带「堆栈写入本机结构化日志」徽标；`record_dev_crash_log` 命令入参与 Rust 侧字段均限长，敏感信息沿用原有脱敏 / 仅本机约束。
- **回归测试**：Rust `error_recovery` 新增 3 条单测（Chrome / Firefox / file 堆栈解析与路径归一、崩溃记录与开发态条目推导模块定位及合并更新、JSONL 追加 / 损坏行容忍 / 超量保留最近 200 行）。

## [2.33.127] - 2026-12-21

### 新增
- **工具命令统一参数守卫（短视频 / UP 主 / Blender / Sculta / 嗅探）**：`tool_contract.rs` 新增统一 serde 参数解析包装 `parse_command_args`、必填对象 / 字符串数组 / 布尔 / 正整数参数守卫（`require_object_arg` / `require_string_list` / `require_bool` / `require_positive_u32`）与纯文本摘要 `summarize_text_arg`（只报字数，不暴露分享链接 / 转写原文）；`video_parse`、`video_export`、`video_history_detail`、`video_history_parse`、`video_transcript_chapters`、`video_transcript_export`、`creator_analyze`、`creator_report`、`blender_generate`、`sculta_generate`、`radar_search` 的必填入参改为可校验的 `Option`，缺参 / 空参 / 类型不符直接返回结构化领域错误码，不再抛出 Tauri 原始英文 `missing required key`。
- **「期望 / 实际 / 证据」三段式结构化错误**：`ToolContractError` 新增 `expected` / `actual` / `evidence` 字段，所有契约错误（含 serde 反序列化失败映射的 `malformed_input`）自动带上三段式；前端 `tool-contract.js` 在错误文案与诊断文本中展示三段式，并兼容旧版后端自动补齐。
- **工具页统一结构化错误横幅与一键复制诊断**：Blender 3D 渲染、Sculta 3D 工坊、技能 / 工具嗅探、UP 主作品解析与短视频解析失败时，在原有错误横幅内展示错误码 / 命令 / 期望 / 实际 / 证据，并提供「复制诊断」（仅本机、不上传，不遮挡原主视图与返回入口）。

### 修复
- **章节结构化缺参报错**：调用 `video_transcript_structure` 等命令前由前端本地契约拦截缺 `input` / 空 `input` / 畸形 `input`，Rust 侧同样以 `missing_input` / `empty_input` / `malformed_input` 等领域错误码兜底，不再出现 `invalid args input for command video_transcript_structure` 原始报错。
- **回归测试**：Rust `tool_contract` 单测补三段式、serde 解析失败、对象 / 列表 / 布尔 / 正整数守卫与五类工具参数摘要脱敏；`tests/tool-contract.test.js` 补短视频 / UP 主 / Blender / Sculta / 嗅探缺失参数与非法参数用例、旧版后端兼容与诊断三段式断言；`scripts/ui_smoke.py` 补结构化错误三段式、Blender 工具页结构化错误横幅与复制诊断断言。

## [2.33.126] - 2026-12-21

### 新增
- **本地报告打开失败可恢复处理**：修复反复出现的「打开失败：打开失败：Launcher /usr/bin/open」死路提示，把失败转成可执行兜底动作；打开前校验报告文件是否存在、可读与长度，路径过长或含换行 / 空字符等特殊字符时返回明确原因（`path_too_long` / `special_chars` / `not_found` / `permission_denied`），中文标点、冒号与空格文件名按原文传给系统且不经过 shell。
- **`reveal_in_finder` 命令**：新增 `async + spawn_blocking` 的 `reveal_in_finder`（`local_artifact::reveal_in_finder_in`），文件存在时用 `open -R` 在 Finder 中选中条目，文件已移动 / 删除或路径过长时自动退回所在目录（必要时使用应用内短别名）；保留原有 `reveal_artifact_parent` / `rescan_local_artifact`。
- **在 Finder 中显示 / 复制完整路径两个兜底动作**：本地产物恢复侧栏新增文件名截断显示（保留扩展名），错误状态展示兜底动作提示并高亮「在 Finder 中显示」「复制完整路径」按钮；长文件名 / 长路径只截断显示，输入框、复制与命令调用始终使用完整真实路径。纯逻辑模块 `src/local-artifact.js` 统一错误归类、路径 / 文件名截断与错误前缀去重，配 `src/styles.css` 错误恢复动作按钮样式、Rust 单测与 `tests/local-artifact.test.js`、`scripts/ui_smoke.py` 断言（路径不存在、超长路径、中文标点文件名、双层前缀去重）。

### 修复
- **错误前缀去重**：Toast 全局折叠重复的「打开失败：」前缀（`dedupeErrorPrefix` / `joinErrorPrefix`），Rust `open_path` / `open_external` 也通过 `dedupe_error_prefix` 归一，界面不再出现「打开失败：打开失败: Launcher /usr/bin/open ...」叠加两层；失败提示与结构化 JSON 保留完整真实路径，提示文案中的超长路径只截断显示。
- **白盒 / 冒烟回归**：新增 `local_artifact` 单测覆盖双层前缀、不存在路径、超长路径、中文标点文件名、特殊字符、`open -R` 参数与截断显示不截断真实路径；`tests/artifact-open.spec.rs` 同步更新验收清单映射。

## [2.33.125] - 2026-12-21

### 新增
- **质量门禁阻断项内联验收面板（角色质量检查）**：角色质量检查发现阻断项后不再只提示「请看报告」，而是在质量报告区直接展开内联验收清单；每条阻断项按「期望 / 实际 / 证据」三段式展示（证据含检查摘要、实测值与报告路径），并保留「查看完整报告」入口。
- **逐项定位 / 应用建议修复 / 勾选验收**：每条阻断项提供「定位到问题」（高亮对应检查项并展开定位提示）与「应用建议修复」（调用本机 `blocker_fix_prompt` 复制修复步骤，不自动改模型、不联网、不上传）；修复后勾选验收清单，未通过项自动高亮，顶部实时汇总「剩余 N 项未通过 · 其中 M 项必须修复 · 已验收 X / 总数」，勾选状态沿用本机 0600 验收进度持久化。
- **报告解析与三栏归一**：新增纯逻辑模块 `src/quality-acceptance.js`，解析 `forge-角色质量-result.json` 文本并归一阻断项期望 / 实际 / 证据 / 修复建议、稳定 FNV-1a id 与验收剩余统计；`blocker_review.rs` 补齐角色质量 issue → 五类检查项映射（`checkKey`）与三段式证据，新增 `fix_prompt` 与 `blocker_fix_prompt` 命令（`async + spawn_blocking`）。
- **布局与回归**：角色质量页报告区改为左右分屏（左侧检查项摘要，右侧内联验收清单，两侧独立滚动，窄屏自动单列），不覆盖原报告与返回入口；新增 Rust 单测、`tests/quality-acceptance.test.js` 与 `scripts/ui_smoke.py` 内联验收流程断言（三段式、转义、定位高亮、应用建议修复复制、勾选后剩余数量实时更新、查看完整报告）。

### 修复
- 修复角色质量页点击「阻断项摘要」时引用了渲染局部变量 `result` 导致未定义错误的问题，改为读取当前结果并安全进入阻断项验收摘要页；阻断项实际文本中的 HTML 标签统一通过 `esc()` 转义展示。

## [2.33.124] - 2026-12-21

### 新增
- **自升级任务状态与取消面板（设置页）**：设置页新增「自升级任务状态（仅本机）」卡片，展示当前任务 ID / PID / 启动时间 / 最近心跳 / 耗时 / 疑似卡死状态，并提供「取消任务」与「强制清理陈旧锁」两个明确动作，均走二次确认（危险操作默认焦点在取消），不再只提示不能手动释放。
- **自升级任务状态命令与心跳锁**：新增 `self_upgrade_task_status` / `self_upgrade_task_cancel` / `self_upgrade_task_cleanup_stale` / `self_upgrade_task_heartbeat` 命令；陈旧锁（心跳超时 / PID 已退出 / 疑似卡死）可强制清理并落 `cancelled + stale_recovered`，活锁拒绝清理并提示先取消任务；重复启动保持幂等（只返回 `busy_queued`，不拉起第二个任务）。

### 修复
- **心跳超时自动判定死锁**：`self_upgrade_state` 启动决策抽出纯函数 `plan_start`，心跳超时自动落 `stuck / heartbeat_timeout` 并允许强制清理或取消后重新发起；单测覆盖重复启动、心跳超时清理、取消后重启。
- **设置页任务面板不删除用户文件**：只清理应用数据目录里的 self-upgrade 锁，不结束用户任务、不碰项目文件；UI 冒烟同步覆盖设置页任务面板、二次确认与陈旧锁清理回执。

## [2.33.123] - 2026-12-21

### 修复
- **首版骨架重启后卡在「实现中」**：读取落盘 `skeleton.json` 时，如果状态仍是 `planning / running` 但当前没有运行中的任务（上次应用退出 / 重启中断），自动把当前页标为失败、未跑页标为暂停并落盘，界面不再永远显示实现中，可直接点重试从当前页继续。
- **自动标签落不到元素上**：自动提炼标签的文案常带「今日合约卡片 / 兄弟会排行入口 / 筛选标签」等后缀，而页面元素只写「今日合约 / 兄弟会排行 / 筛选」；标签匹配新增去掉常见后缀（卡片 / 入口 / 按钮 / 标签 / 搜索框 / 切换项等）后再匹配，自动绑定成功后仍按元素坐标落点，匹配不到才降级为说明。

## [2.33.122] - 2026-12-21

### 修复
- **移除项目页顶部两条状态条**：去掉红框中的「自升级」顶部状态条与「本地任务」单飞状态条，项目主界面不再常驻这两块占位信息；自升级与任务状态仍可在任务中心查看。

## [2.33.121] - 2026-12-21

### 新增
- **任务中心输入需求生成待办**：任务中心顶部新增常驻输入区，直接输入需求（首行标题、其余行补充说明）生成待办；提交后进入待办，勾选后点「开始迭代所选」才在本机实现；支持 Ctrl/Cmd+Enter 提交。生成待办时读取当前项目规范摘要，自升级实现阶段通过 `spec::wrap` 强制注入项目 `CLAUDE.md` / 规范 / 坑点，确保需求实现遵守项目规范。

### 修复
- **任务中心精简**：隐藏任务中心内的全局顶部状态条与重复面板（自升级单飞、统一状态栏、闸门面板、本地任务单飞锁），只保留有任务时的一条紧凑状态行；移除独立的「启动自升级 / 重新启动 / 启动任务」重复按钮，统一通过待办勾选后「开始迭代所选」驱动。
- **发布顺序统一为「先本地更新，再发布 git」**：自升级发布脚本在本地替换并重启 Forge.app 之后，再执行 `git add / commit / tag / push`；实现阶段仍只改本机工作区。同步更新 CLAUDE.md 与项目记忆规则。

## [2.33.120] - 2026-12-21

### 新增
- **project-memory-system 本机记忆体系**：Forge 项目启用 `.claude/skills/project-memory-system/`；更新 `CLAUDE.md`、`问题记录.md`、`坑点记录.md`、`目录结构.md` 为当前 v2.33.x 架构（85 个 Rust 模块 / 419 个命令 / 833 个测试），这些本地记忆文件全部 `.gitignore` 不提交线上。
- **任务中心整合本地日志与自升级状态**：设置页的「本地日志与诊断包」「自升级任务状态」迁入任务中心「质检 / 证据」子页；保留日志中心、生成诊断包、刷新 / 取消 / 重试 / 本地日志与自升级状态机能力，设置页只保留配置项。
- **本地内容忽略规则**：Forge 仓库与受管项目 `.gitignore` 自动忽略 `.claude/skills/project-memory-system/`、`CLAUDE.md`、`问题记录.md`、`坑点记录.md`、`项目计划.md`、`目录结构.md`、`methods/`、`diagnostics/`、`tasks/`、`tool-jobs/`、`self-upgrade/`、`local-insights/`、`acceptance-gate.json` 等任务中心 / 自升级 / 诊断本地产物。

### 修复
- **移除自动嗅探**：任务中心删除「开启嗅探」开关与相关绑定，`self_upgrade::init` 不再从旧配置启动后台嗅探；任务中心只保留「手动提需求」与手动迭代，日志入口改名为「迭代日志」，避免误以为自动嗅探仍在运行。
- UI 冒烟同步更新设置迁移、手动提需求与移除自动嗅探的断言；Forge 受管项目新建 / 导入时的 `.gitignore` 补齐本地忽略项。

## [2.33.119] - 2026-12-21

### 新增
- **自升级候选去重与内部基建排除**：嗅探提示词新增「已存在功能簇」对照、去重硬规则、内部基建排除与用户可见价值门槛；Rust 侧 `merge_todos_into` 改为按标题 + 功能簇去重，同簇已有待办 / 已办 / 已发布能力时不再重复建项，避免同一需求被反复迭代十几遍。新增功能簇单测与提示词规则单测。
- **任务中心按功能簇归并**：已办 tab 按功能簇归并显示「X 簇 / Y 项」，同簇重复迭代默认折叠，可点「展开同簇」查看历史；工具运行记录归为独立簇，不再和自升级功能混在一起计数。
- **任务中心手动提需求**：自动嗅探关闭时，可在「任务中心 → 待办 → 手动提需求」填写标题、补充说明与分类，提交后进入本地待办，勾选后点「开始迭代所选」即可在本机实现与构建；Rust 新增 `self_upgrade_todo_add` 命令（`async + spawn_blocking`）。

### 修复
- 清理本机重复待办：保留备份后移除 31 条同功能簇重复待办（39 → 8 条），已办历史保留并通过功能簇折叠展示。
- 自动嗅探默认保持关闭（`selfUpgrade=false`）；用户仍可通过项目对话直接开发，或用手动提需求驱动 Forge 自身迭代。

## [2.33.118] - 2026-12-21

### 新增
- **前端崩溃恢复与 TDZ 防护**：修复并兜底 Cannot access 'E' before initialization 导致的白屏，让前端异常可恢复、可追踪。（崩溃时显示恢复卡片：重载当前视图、回到项目列表、复制本机诊断信息；相同错误自动合并为错误码并写入本地日志，便于雷达持续追踪；审计并惰性化易形成循环依赖的初始化入口，消除顶层常量 TDZ 触发路径）
- **本地产物打开兜底**：修复中文超长路径、特殊字符路径导致的 /usr/bin/open Launcher 打开失败，提供可执行的本地替代动作。（打开前校验路径存在、可读、长度，超长路径自动使用应用内短别名打开；打开失败时区分文件不存在、路径过长、权限不足，提供打开所在目录、复制路径、重新扫描产物；报告打开失败与角色质量检查报告共用同一套本地恢复入口）
- **工具命令参数契约校验**：为工具调用补本地 schema 前置校验，修复 video_transcript_structure 缺失 input 等命令契约错误。（调用工具前校验必填参数，缺 input 时阻止 invoke 并给出字段级提示；错误回传包含 command、参数摘要、本地错误码，UI 可一键复制诊断；短视频与 UP 主结构化命令共用统一参数契约，避免表单改动再次漏传字段）
- **自升级任务心跳互斥**：把自升级任务从简单 PID 占用升级为本地可观测状态机，治理卡死、重复启动和无法释放。（设置页显示排队、运行、取消、完成、失败、疑似卡死状态及 PID、启动时间、最后心跳；重复点击幂等，心跳超时只提供取消/重试动作，不再让用户手动释放；任务取消、进程退出、失败清理统一收口，避免残留锁）
- **本地验收清单中心**：把原型、UI 复刻、角色质量检查和短视频产物质检结果汇成可勾选的本地验收报告。（每次质量检查生成期望、实际、证据、严重级别四栏报告；阻断项可定位产物、标记已处理、重新运行对应检查；新建、导入、原型、UI 流程完成后自动展示可勾选验收清单）

## [2.33.117] - 2026-12-21

### 新增
- **前端崩溃恢复与 TDZ 防护**：新增纯逻辑模块 `src/error-recovery.js`，把未捕获异常 / 渲染崩溃 / 顶层初始化异常（`Cannot access 'E' before initialization`）统一归类，生成稳定错误码（`FE-TDZ-xxxxxxxx` / `FE-NULL-xxxxxxxx` / `FE-IPC-xxxxxxxx` 等）；相同错误（归一化文案后）自动合并为同一错误码并累计出现次数，避免日志刷屏。`src/main.js` 入口集中 `showRecoveryNotice` 与 `recordFrontendCrash`，`window.onerror` / `unhandledrejection` / 渲染错误边界统一接入。
- **崩溃恢复卡片三主入口**：卡片固定提供「重载当前视图 / 回到项目列表 / 复制本机诊断」三个并列动作，保留「查看本地错误摘要」次要入口与原有恢复面板；展示错误码徽标、自动合并次数与可复制的本机诊断摘要（错误码 / 次数 / 触发页面 / 状态路径 / 任务阶段 / 最近操作 / 堆栈，仅本机不上传）。浮动恢复面板同步展示错误码与合并次数，并支持复制本机诊断。
- **本机崩溃日志合并落盘**：Rust 新增 `error_recovery` 模块与 `record_frontend_crash` / `list_frontend_crashes` 两个命令（均 `async + spawn_blocking`，注册在 `lib.rs`），使用与前端一致的 UTF-8 FNV-1a 分类与错误码算法，按错误码合并写入应用数据目录 `local-insights/frontend-crashes.json`（只写本机、不删用户文件、不上传）；损坏文件 / 空消息 / 超长字段均安全兜底。
- **TDZ 恢复动作映射**：`recovery_actions.rs` 新增 `tdz_error` 分类与 `copy_diagnostics` 动作，恢复面板按「重载视图 → 回到项目列表 → 复制本机诊断」排序，原因文案说明初始化顺序异常与下一步。
- **顶层初始化惰性化与审计**：`projectGroupPrefs`、`globalLeaderLines`、主题缓存与系统外观监听改为惰性读取 / `runLazyInit`，`P` / `U` / `C` 状态指针改用 `lazyState` 代理按需构造，消除模块顶层按顺序求值时依赖后续常量或预期外初始化入口触发 TDZ 的路径。
- 新增 `tests/error-recovery.test.js` 回归（真实触发 TDZ `ReferenceError`、惰性初始化缓存与失败回退、相同错误合并计数、三个恢复按钮行为与复制文本、卡片 HTML 转义、源码 / 样式 / Rust / 冒烟断言守卫）；Rust 新增 7 个 `error_recovery` 单测与 1 个 `tdz_error` 恢复动作单测；`src/styles.css` 新增恢复卡片错误码、合并次数、诊断摘要与复制状态样式；`scripts/ui_smoke.py` 新增 `record_frontend_crash` / `list_frontend_crashes` 桩、TDZ 恢复卡片、重复错误合并、复制本机诊断与重载入口断言。

### 修复
- 修复 `Cannot access 'E' before initialization` 等顶层初始化顺序异常导致整段前端脚本中断、页面白屏且没有可恢复入口的问题：现在异常会被归类为 `FE-TDZ-*` 错误码，显示恢复卡片并可选择重载当前视图、回到项目列表或复制本机诊断，重复出现自动合并计数。
- 修复恢复卡片发布态「技术细节」提到原始堆栈、以及崩溃重复出现时卡片与日志被同一错误刷屏的问题：同一错误码只保留一张卡片并更新次数，本机日志按错误码合并计数。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（833 passed / 0 failed / 6 ignored，含新增 7 个 `error_recovery` 单测与 1 个 `tdz_error` 恢复动作单测）。
- 类型检查：`npm run ver:check` 通过（三处一致 v2.33.117）。
- 静态检查：两个新命令均为 `async + spawn_blocking`；崩溃日志只写应用数据目录 `local-insights/frontend-crashes.json`，不删除用户文件、不联网上传；前端所有错误 / 项目文案经转义（`crashCardHtml` 与 `esc()`）；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页 5 张卡片、未执行 `git push` / `gh` / 发布或上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已补 `record_frontend_crash` / `list_frontend_crashes` 桩、三主入口（重载当前视图 / 回到项目列表 / 复制本机诊断）、错误码与合并次数、TDZ 恢复面板、复制本机诊断文本与状态、重载入口断言；本轮按自升级命令白名单未执行浏览器冒烟脚本，留给外层本地构建后统一跑。

## [2.33.116] - 2026-12-21

### 新增
- **本地产物打开兜底**：`local_artifact` 在打开前统一校验路径存在、可读与长度（整体 4096 字节 / 单组件 255 字节上限）；超长中文路径或系统打开失败时自动在应用数据目录 `artifact-aliases/` 创建纯 ASCII 短别名（符号链接）并记录 `aliases.json` 映射，再用短别名交给系统打开，绕过 `/usr/bin/open` Launcher 对超长中文路径的失败。
- **结构化打开失败与统一恢复入口**：`open_local_artifact` / `reveal_artifact_parent` / `blocker_open_evidence` 失败统一返回 `{ code, message, path, actions, recoverable }`，区分 `not_found`（文件不存在）、`path_too_long`（路径过长）、`permission_denied`（权限不足）、`invalid_path`、`not_allowed`、`open_failed`；本地产物侧栏展示错误码标签与中文下一步，并常驻「打开产物 / 打开所在目录 / 复制完整路径 / 重新扫描产物」恢复动作。
- **重新扫描产物**：新增 `rescan_local_artifact`（`async + spawn_blocking`）命令，原路径不在时在所在 / 最近存在的上级目录按同名、同文件名、名称相近、同类型匹配候选产物，侧栏列出候选并可直接打开或复制路径（文本经 `esc()` 转义）；通过短别名打开时显示实际短别名路径。
- **替换散落的 `open_path` 调用**：主界面的原型页面、项目目录、导出目录、日志目录、质量报告、验收证据、产物清单与角色质量报告全部收拢到统一安全打开入口（`openLocalArtifact` / `openLocalPath`），失败直接进入同一恢复侧栏；角色质量报告与普通报告共用同一套本地恢复入口。
- 新增 `tests/artifact-open.spec.rs` 验收清单映射与 8 个 `local_artifact` Rust 单测（覆盖中文超长路径短别名与映射、空格 / 省略号、文件不存在、权限异常、路径 / 组件过长、URL / 空路径、重新扫描候选）；`scripts/ui_smoke.py` 新增权限不足错误码、三个恢复按钮、重新扫描候选列表 / HTML 转义 / 候选打开，以及角色质量报告失败复用同一恢复侧栏断言。

### 修复
- 修复中文超长路径、含空格 / 省略号 / 冒号路径在 `/usr/bin/open` Launcher 打开失败时只提示失败、没有可执行下一步的问题：现在自动改用应用内短别名打开，仍失败时明确区分文件不存在 / 路径过长 / 权限不足，并给出打开所在目录、复制路径、重新扫描产物。
- 修复打开所在目录传入父目录时只选中父目录本身的问题：改为直接打开所在目录，同样支持超长目录短别名回退。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（824 passed / 0 failed / 6 ignored，含新增 8 个 `local_artifact` 单测）。
- 类型检查：`npm run ver:check` 通过（三处一致 v2.33.116）。
- 静态检查：新命令仍保持 `async + spawn_blocking`；短别名只写应用数据目录 `artifact-aliases/`，不删除用户文件；前端文本全部经 `esc()`；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页 5 张卡片、未执行 `git push` / `gh` / 发布或上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已补结构化错误码、恢复动作、重新扫描与角色质量报告共用恢复侧栏断言；本轮按自升级命令白名单未执行浏览器冒烟脚本，留给外层本地构建后统一跑。

## [2.33.115] - 2026-12-21

### 新增
- **工具命令参数契约校验**：新增 `src/tool-contract.js` 命令参数映射表与 `invokeTool(command, payload)` 包装器（`src/main.js` 统一调用），调用前按本地 schema 校验必填参数与字段类型；缺 `input`、空 `input`、畸形 `input` 在本机直接阻止 `invoke`，并给出字段级中文提示（`missing_input` / `empty_input` / `malformed_input` 等本地错误码）。错误回传统一包含 `command`、脱敏后的参数摘要（敏感字段一律隐藏）与本地错误码，章节结构化面板的错误横幅提供「复制诊断」一键复制（仅本机、不上传，不遮挡原历史 / 报告 / 返回入口）。
- **短视频与 UP 主共用统一结构化参数契约**：`StructureInput` / `StructureCommandArgs` 与前端 `STRUCTURE_INPUT_FIELDS` 共用同一份字段清单，生成与导出都统一包成 `{ input: {...} }`；Rust 为 `video_transcript_structure`、`video_transcript_export_categories`、`video_transcript_pack_build`、`video_transcript_pack_export`、`video_transcript_qa_check`、`video_transcript_qa_fix_export` 补齐 `Option<serde_json::Value>` 入参与 `StructureCommandArgs` / `PackCommandArgs` serde 结构体，缺失参数返回领域错误码而非 Tauri 英文报错。
- 新增 `tests/tool-contract.test.js` 回归脚本：直接 import 真实契约模块断言缺 input、空 input、畸形 input 的用户提示且不发起 invoke，并守卫 main.js / Rust / 样式 / 冒烟断言；Rust 新增 `tool_contract` 模块 8 个单元测试覆盖 missing/empty/malformed、dir/formats、敏感参数摘要脱敏与 JSON 往返；`scripts/ui_smoke.py` 更新结构化作响应读取 `args.input`，新增后端契约错误横幅、一键复制诊断、`{ input }` 参数形状与成功后清除错误断言。

### 修复
- 修复 `video_transcript_structure` 调用把结构化字段直接平铺在顶层、缺少 `input` 键导致本地 `[ui-error] command video_transcript_structure missing required key input` 的问题：前端改为统一 `invokeTool` + `structureContractPayload` 包装，后端同时用本地契约兜底并回传可复制诊断。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（817 passed / 0 failed / 6 ignored，含新增 8 个 `tool_contract` 单测）。
- 类型检查：`npm run ver:check` 通过（三处一致 v2.33.115）。
- 静态检查：新命令仍保持 `async + spawn_blocking`；新增错误码 / 摘要不记录令牌原文，诊断仅在本机生成与复制、不上传；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页 5 张卡片、未执行 `git push` / `gh` / 发布或上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已补结构化作响应 `args.input` 读取、错误横幅与「复制诊断」断言；本轮按自升级命令白名单未执行浏览器冒烟脚本，留给外层本地构建后统一跑。

## [2.33.114] - 2026-12-21

### 新增
- **自升级任务心跳互斥状态机**：把自升级任务从简单 PID 占用升级为本地可观测状态机，覆盖排队（queued）/ 运行（running）/ 取消（cancelling / cancelled）/ 完成（done）/ 失败（failed）/ 疑似卡死（stuck）。`self_upgrade_state` 持久化 `lock.json`，统一记录并展示 PID、启动时间、最后心跳（含距今时长）与耗时；心跳超过 TTL 且 PID 仍存活时落为「疑似卡死」，只提供「取消 / 重试」动作，不再提供手动释放锁；重复点击启动幂等返回当前任务与排队回执，不会开出第二个任务。
- **统一收口与进程退出清锁**：PID 退出自动落 `failed / process_exited` 并清理单飞槽位，取消中超时自动落 `cancelled`，应用退出时由 Tauri `RunEvent::Exit` 调用 `cleanup_on_exit` 只清理当前进程持有的活跃 / 疑似卡死锁，启动时 `cleanup_stale_on_start` 回收上次异常退出遗留锁；新增 `retry_self_upgrade`（`async + spawn_blocking`）命令，疑似卡死 / 失败 / 取消 / 完成 / 空闲可原子接管重试，心跳正常的活任务只返回状态回执。
- **顶部任务状态条与设置页六态面板**：主区顶部常驻自升级任务状态条（PID / 启动时间 / 最后心跳 / 状态说明），按状态提供刷新、取消、重试、本地日志入口；设置页「自升级任务状态」展示六态与 PID、启动时间、最后心跳、耗时，只保留刷新 / 取消 / 重试 / 本地日志，移除「手动释放锁」入口；任务中心单飞状态栏同步补齐启动时间、最后心跳与疑似卡死标识，保留原有左右分屏与返回入口。
- 新增 `tests/self-upgrade-state.test.rs` 验收清单映射与 Rust 单测（覆盖重复启动幂等、心跳超时疑似卡死、取消后重启、进程退出清锁、应用退出只清自有锁、启动 / 最后心跳字段）；`scripts/ui_smoke.py` 更新设置页与任务中心断言，并新增顶部状态条、疑似卡死只出现取消 / 重试、重试命令调用与本地日志弹窗断言。

### 修复
- 修复自升级任务残留锁（如 `su-1797725801592` / PID 98644）只能提示手动释放的问题：进程退出与取消收尾统一自动清理，心跳超时进入疑似卡死后可直接取消或重试；任务中心统一状态栏与闸门卡片同步移除「清理陈旧锁 / 手动释放」入口，只保留取消 / 重试。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过。
- 单元测试：`cd src-tauri && cargo test --lib` 通过。
- 类型检查：`npm run ver:check` 通过（三处一致 v2.33.114）。
- 静态检查：新增 `retry_self_upgrade` 为 `async + spawn_blocking`；状态只写应用数据目录 `self-upgrade/self-upgrade-state/lock.json`（原子写），不删用户文件；前端文本全部经 `esc()`；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页卡片、未执行任何上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已更新设置页六态 / PID / 启动时间 / 最后心跳 / 取消 / 重试 / 本地日志断言，以及顶部状态条与任务中心疑似卡死断言；本轮按自升级命令白名单未执行浏览器冒烟脚本，留给外层本地构建后统一跑。

## [2.33.113] - 2026-12-20

### 新增
- **本地验收清单中心**：把原型、UI 复刻、角色质量检查、短视频质检和本地验收结果汇成一份可勾选的本地验收报告。每次汇总都按「期望 / 实际 / 证据 / 严重级别」四栏展示，阻断项可一键定位 Forge 自己生成的本机产物、逐项标记已处理、勾选核对，并生成对应检查的定向重跑提示词（只复制到剪贴板，不自动发送、不联网）。新建 / 导入 / 原型复刻 / UI 复刻流程完成后，在并列状态条展示「验收清单已就绪」入口，不切走原型 / UI 主视图、不覆盖原报告。
- Rust 新增 `quality_report` 模块与 `quality_report_load` / `quality_report_mark` / `quality_report_rerun_prompt` 三个命令（均 `async + spawn_blocking`）；聚合原型 / UI 设计评审、角色质量、短视频质检和本地验收结果，稳定 id 由来源 + 检查项内容派生，勾选 / 已处理状态原子写应用配置目录（0600），原报告只读、不删除用户文件。前端在任务中心「质检 / 证据」与四个工具页「质量检查」提供入口，工具箱首页仍只保留 5 个功能性卡片。
- 新增 `tests/acceptance-report.test.js` 源码守卫与逻辑镜像回归；`scripts/ui_smoke.py` 新增清单中心入口、四栏渲染、HTML 转义、勾选状态、定位产物、标记已处理与重跑提示词断言。

### 修复
- 无修复内容。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过。
- 单元测试：`cd src-tauri && cargo test --lib` 通过。
- 类型检查：`npm run ver:check` 通过（三处一致 v2.33.113）。
- 静态检查：三个新命令均 `async + spawn_blocking`；状态只写应用配置目录 0600、原子写；四栏文本全部经 `esc()`；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页卡片、未执行任何上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已写入清单中心入口 / 四栏 / 勾选 / 定位 / 标记 / 重跑与布局断言；本轮按自升级命令白名单未执行浏览器冒烟脚本，留给外层本地构建后统一跑。

## [2.33.112] - 2026-12-20

### 新增
- **前端状态空指针防护与恢复**：为窗口初始化、重载和销毁阶段增加安全状态读取与全局错误边界，消除 e.state 空指针崩溃并给出可恢复动作。（页面未就绪或窗口销毁时不再直接解引用 e.state，而是显示加载或重试占位；崩溃时展示「重载视图 / 回到项目列表 / 查看本地错误摘要」三个恢复动作；按组件和阶段写入本地结构化错误日志，便于复现高频崩溃）
- **自升级任务单飞与可取消状态机**：用本地心跳锁、PID 存活检查和显式取消令牌替代手工释放，避免自升级任务卡在运行态。（自升级按钮显示排队、运行中、取消中、已取消、失败、完成及 PID、耗时；重复启动被拦截并提示当前任务状态，不再提示手动释放；用户可在 UI 请求取消，取消后写入本地状态并可安全重启）
- **本地产物安全打开与定位**：统一报告、3D、视频产物的打开入口，正确处理中文、冒号、超长路径和文件不存在，失败时回退到定位目录。（报告卡片「打开」按钮对中文标点和长路径不再报 Launcher 错误；路径不存在或过长时展示可读原因，并提供「在 Finder 中显示父目录」；产物路径统一截断显示，悬浮可查看完整路径）
- **阻断项验收摘要与一键定位**：把角色和动作质量报告的阻断项转换为期望、实际、证据、修复建议四栏，并支持从报告直接跳到对应产物或修复动作。（打开报告先看到阻断项数量、严重级别和是否可继续的结论；每条阻断项展示期望、实际、证据路径/帧号/骨骼名和建议动作；一键定位到产物、复制证据摘要，按项标记已处理后重新验收）
- **工具产物本地清单与复核面板**：为短视频、Blender、Sculta、UP 主和嗅探产物自动生成离线 manifest 与复核视图，串联来源、参数和质检状态。（每次工具导出后生成本地 manifest.json：来源路径、工具名、参数、时间、校验和、质量状态；工具库新增「产物复核」面板，按项目、时间、状态筛选并预览；复核面板复用安全打开器与质量门禁摘要，失败产物可一键回到工具重跑）

## [2.33.111] - 2026-12-20

### 新增
- **前端状态空指针防护与恢复（窗口生命周期加固）**：窗口初始化、重载、同页重复渲染与销毁阶段统一走 `safeState` / `safeGet` / `getSafeState` / `assertViewState` 与视图世代 token；状态未就绪、异步加载中、切项目竞态或晚到回包均显示加载 / 重试骨架占位，已卸载节点一律跳过渲染并写本机结构化日志（分类、触发视图、状态路径、任务阶段、时间戳），不再直接解引用 `e.state`。
- 崩溃恢复卡片固定提供「重载视图 / 回到项目列表 / 查看本地错误摘要」三个并列入口；全局显式注册 `window.onerror` 与 `unhandledrejection` 兜底，非渲染异常走不覆盖主视图的并列恢复面板。后端新增 `check_view_mount` / `record_ui_error_event` / `list_ui_error_events` / `validate_state_snapshot` 命令（async + spawn_blocking），只读本机、不删用户文件。UI 冒烟新增 state=null、窗口重载 / 卸载、重复渲染与恢复按钮可用断言；Rust 单测覆盖结构化诊断、快照校验与晚到回包判定。

### 修复
- 修复全局恢复面板在后端恢复计划返回后重绘按钮时，只保留「重载视图」而丢失「回到项目列表 / 查看本地错误摘要」实际动作的问题；重绘后三个入口均可用，摘要以并列区域展示，不遮挡主视图。
- 补齐 `window.onerror` 显式注册，避免 WebView 中 `addEventListener('error')` 被其它脚本拦截时错误路径完全失效。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过。
- 单元测试：`cd src-tauri && cargo test --lib` 通过。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.111）。
- 静态检查：新增命令均为 `async + spawn_blocking`；诊断只写本机应用配置 / 项目 `.forge` 产物，不删用户文件；卡片与摘要文本全部经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页卡片、未执行任何上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 完整跑通（全部通过）；新增窗口初始化 / 重载 / 销毁 / 重复渲染、空状态骨架、三个恢复入口、远程计划重绘后动作可用与 pageerror 为零断言。

## [2.33.110] - 2026-12-20

### 新增
- 自升级任务单飞与可取消状态机：本地心跳锁 `lock.json` + PID 存活检查 + 显式取消令牌取代手工释放。状态覆盖排队 / 运行中 / 取消中 / 已取消 / 失败 / 完成，界面显示 PID 与耗时；重复启动给出当前任务状态回执（不再提示手动释放），可在界面请求取消，收尾后安全重启。新增 `start_self_upgrade` / `cancel_self_upgrade` / `get_self_upgrade_status` 三个原子命令与结构化错误码（`busy_queued` / `cancelling` / `cancelled` / `stale_recovered` 等）。

### 修复
- `su-1797725801592` 类「任务仍在运行 PID 98644」残留锁：PID 已退出或心跳超时自动回收为 `stale_recovered`，允许立即重新发起；取消中禁止重启，收尾后释放锁。

## [2.33.109] - 2026-12-20

### 新增
- **工具产物本地清单与复核面板**：短视频 / Blender / Sculta / UP 主 / 嗅探五类工具每次导出完成都会自动登记本机产物，生成 / 复用目录内 `manifest.json`，记录来源路径、工具名、参数、时间、SHA-256 校验和和质量状态；重复登记同一项目 + 目录幂等更新，不新增重复条目。
- 任务中心「质检 / 证据」新增「产物复核」入口（不占工具箱卡片）：按项目 / 工具 / 状态 / 时间筛选，左右分屏展示登记列表与复核详情；详情复用现有 `manifest.json` 自检与产物质检中心摘要，列出阻断项 / 缺口，提供安全打开来源目录与本机清单入口；失败产物可一键回到原工具重跑，提示词只预填对话输入框、不自动发送、不联网。
- Rust 新增 `artifact_registry` 模块与 `artifact_register` / `artifact_review_list` / `artifact_review_detail` / `artifact_rerun_context` 四个命令（均 `async + spawn_blocking`）；索引只写本机应用配置目录（0600），不覆盖用户手写清单，不删用户文件。6 条单测覆盖重复登记幂等、文件缺失与校验和不一致、特殊字符路径、筛选、索引损坏保护与重跑上下文；UI 冒烟新增复核面板列表 / 筛选 / 详情 / 校验和 / 一键重跑断言。
- **本地产物安全打开与定位**：报告 / 3D / 视频 / 验收失败产物统一走 `open_local_artifact`。路径含中文标点、冒号、空格或超长文件名时不再把 `Launcher "/usr/bin/open"` 原文抛给界面；Rust 用 `Command::new("open").arg(path)` 逐个传参、绝不拼 shell，补 canonicalize 与存在性校验，文件不存在 / 路径过长时给出人话原因。任务中心「质检 / 证据」新增「本地产物打开」入口（不占工具箱卡片），并列侧栏可粘贴路径、查看完整路径原文（浮动 title）、一键打开 / 重新打开 / 复制路径，失败时可在 Finder 中显示父目录；原报告 / 历史 / 主视图与返回入口全部保留。
- Rust 新增 `local_artifact` 模块与 `open_local_artifact` / `reveal_artifact_parent` 两个 `async + spawn_blocking` 命令；10 条单测覆盖中文标点 / 冒号、shell 元字符不解释、超长文件名与路径、不存在路径、父目录回退、URL 拒绝、空路径、UTF-8 截断与参数隔离。前端所有报告 / 产物文件打开入口统一切到新命令，错误映射成中文下一步，路径统一截断显示且悬浮可见原文。
- UI 冒烟新增安全打开断言：任务中心入口（不是工具箱卡片）、中文标点 / 冒号 / 超长路径原文透传、路径截断与 title 完整路径、Launcher 错误映射、父目录回退命令参数，截图 `27O-本地产物安全打开-中文长路径与父目录回退.png`。

### 修复
- 修复 Blender 工具页 `bindQualityCheckButton` 在 `dirNow` 声明前取值导致的 `Cannot access 'x' before initialization` 页面崩溃（改为惰性 getter）。
- 修复阻断项验收摘要前端读取 snake_case 字段导致阻断数量 / 结论 / 已处理数不显示的问题，统一按后端 camelCase 序列化字段渲染；重新验收改为先切回对话页再预填，避免提示词无处可填。
- 修复验收面板单项重试按钮只绑定首个实例、全选状态判断与自动登记 toast 覆盖导出成功提示的问题；补齐 UI 冒烟脚本中若干遗留断言 / 选择器 / 语法错误。
- 修复产物复核面板列表 / 详情 / 重跑断言使用 `data-id` 而实际 DOM 使用 `data-ar-id` 的历史失败；补上质检待办预填对话前需要当前项目的冒烟前置条件。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（789 passed，0 failed，6 ignored）；新增 10 条本地产物安全打开 / 定位单测。
- 类型检查：`npm run ver:check` 通过（三处一致 v2.33.109，Cargo.lock 已同步）；`cargo check` 通过。
- 静态检查：两个新命令均为 `async + spawn_blocking`；`Command::arg` 逐个传参不拼 shell；URL / 控制字符 / 超长路径 / 不存在路径都有中文原因；只读本机路径、不写 / 删用户文件；前端所有报告 / 产物文本经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页卡片、未执行任何上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 新增中文标点 / 冒号 / 长路径原文透传、路径截断与悬浮完整路径、Launcher 错误映射、父目录回退断言，本地 Python 环境完整执行 `全部通过`。

## [2.33.108] - 2026-12-20

### 新增
- 无新增内容。

### 修复
- 无修复内容。

## [2.33.107] - 2026-12-20

### 新增
- **阻断项验收摘要与一键定位**：角色质量 / 动作质量 / 动捕体检报告统一归一成「期望 / 实际 / 证据（路径 + 帧号 + 骨骼名）/ 修复建议」四栏。打开报告先看到阻断项数量、严重级别、是否可继续的结论；每条阻断项可一键定位到 Forge 生成的本机报告、复制证据摘要、按项标记已处理，并生成定向重新验收提示词（只复制到剪贴板，不自动发送、不联网）。入口在角色 / 动作工具页的「阻断项摘要」与任务中心「质检 / 证据 → 阻断项验收摘要」，工具箱首页仍只保留五个功能性入口；页面为左右分屏（左侧摘要 / 清单，右侧四栏定位 / 读取本机报告），原报告与返回入口全部保留。
- Rust 新增 `blocker_review` 模块与六个命令（`blocker_report_summary` / `blocker_result_summary` / `blocker_mark_handled` / `blocker_open_evidence` / `blocker_evidence_text` / `blocker_recheck_prompt`，均 `async + spawn_blocking`）；归一化支持 character_qa / animation_gate / mocap-health 的结果 JSON 与异常样本，稳定 id 由检查项内容派生。证据打开走白名单（只接受 `quality-report.html`、`quality-reports/` 下 HTML 与 `forge-角色质量-result.json`），逐项已处理状态只写应用配置目录 `quality-blockers/progress.json`（0600 原子写），不修改 / 删除用户报告或模型文件。8 条单测覆盖数量与结论、四栏与骨骼帧号、稳定 id / 已处理状态、证据摘要与提示词、路径越界防护、角色报告归一化、通过报告与缺失证据路径。
- UI 冒烟新增阻断项面板断言：任务中心入口（不是工具箱卡片）、四栏渲染、HTML 标签转义、证据胶囊一键定位、复制摘要、逐项标记已处理与重新验收提示词复制，并校验左右分屏不覆盖原报告。

### 修复
- 阻断项重新验收从原来的「预填对话输入框」改为「复制提示词到剪贴板」：避免在工具页内直接切换视图打断验收操作，用户可自行粘贴到对话或发给 Claude；提示词和界面文案同步标明不自动发送、不联网。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（779 passed，0 failed，6 ignored）；新增 8 条阻断项报告解析 / 安全打开 / 状态测试。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.107，Cargo.lock 已同步）；`cargo check` 通过。
- 静态检查：六个新命令均为 `async + spawn_blocking`；证据路径白名单校验，报告只读，处理状态原子写且 0600；所有报告 / 项目 / 远端文本经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页卡片、未执行任何上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已写入阻断项解析、四栏、转义、一键定位、复制、逐项处理与重新验收复制断言；本地 Python 环境完整执行后到达本轮新增用例并通过，随后在既有「产物质检中心」用例（`aq["tabs"]`）因历史断言与页面当前渲染不一致失败，与本轮改动无关，留给下一轮收口清单继承处理。
## [2.33.106] - 2026-12-20

### 新增
- **工具产物本地清单与复核面板**：短视频、Blender、Sculta、UP 主、嗅探五类工具导出后自动生成本机 `manifest.json` 登记记录，串联来源路径、工具名、导出参数、时间、SHA-256 校验和与质量状态；工具库新增「产物复核」面板（入口在任务中心「质检 / 证据」，不占工具箱首页卡片），按项目 / 工具 / 状态 / 时间筛选，左侧登记列表与复核详情独立滚动，右侧筛选不被覆盖；详情复用本机清单自检与产物质检中心摘要，失败产物可一键生成定向重跑说明并预填到对话输入框，全程不自动发送、不联网。
- Rust 新增 `artifact_registry` 模块与 `artifact_register` / `artifact_review_list` / `artifact_review_detail` / `artifact_rerun_context` 四个命令（均 `async + spawn_blocking`）；索引只写应用配置目录 `artifact-registry.json`（0600、原子写），目录内清单只覆盖 Forge 自己生成的 `manifest.json`，重复登记按「项目 + 目录」幂等更新，文件缺失 / 校验和不一致 / 路径越界 / 用户手写清单均有明确本地错误文案；6 条单测覆盖幂等、缺失、哈希不一致、筛选、特殊字符路径与索引损坏保护。
- UI 冒烟新增工具产物复核面板断言：五类工具入口、筛选透传、登记列表、来源 / 参数摘要、质检阻断项详情、一键重跑预填与左右分屏不覆盖原报告；工具箱首页仍只保留五个功能性入口，所有产物文本经 `esc()` 渲染。

### 修复
- 继承上一轮因应用退出中断的实现：补齐前端命令调用、复核面板挂载 / 路由 / 返回入口、导出完成自动登记与 UI 冒烟桩，并修复并发运行 `cargo test` 导致的测试进程互相干扰（串行执行后 771 条单测全过）。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（771 passed，0 failed，6 ignored）；串行执行结果稳定。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.106，Cargo.lock 已同步）。
- 静态检查：四个新命令均为 `async + spawn_blocking`；索引原子写且只写本机配置目录，不删用户文件；登记清单只覆盖 Forge 自己生成的 manifest，用户手写清单拒绝覆盖；路径一律限制在产物目录内；错误信息说人话并给下一步动作；面板文案全部经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页卡片、未执行任何上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已写入复核列表、筛选、详情、重跑预填与左右分屏断言（本轮依用户授权的命令白名单未执行 Python 脚本，但构建、Rust 单测、版本校验与 cargo check 均通过）。

## [2.33.105] - 2026-12-20

### 新增
- **全局状态守卫与可恢复错误面板**：修复高频 'null is not an object (evaluating e.state)' 崩溃：对视图状态做集中空值防御，并把裸异常变成带恢复动作的用户可见提示。（所有视图挂载/渲染前统一走 safeState getter，视图被销毁或异步回包晚到时自动跳过渲染并记结构化日志，不再抛 e.state 空指针；错误面板按场景给出「重载视图 / 回到项目列表 / 查看摘要」恢复动作，替代当前空白页或直接中断任务；本地错误日志增加分类、触发视图、时间戳字段，便于自升级雷达定位重复崩溃）
- **自升级任务互斥状态机与可取消重启**：用本地状态机治理自升级任务的启动/运行/完成/失败/取消，消除「任务正在运行」误判和「已停止当前任务」的混乱反馈。（任务状态统一为 idle/running/cancelling/done/failed，所有启动入口读取同一状态源，重复点击给出明确进度而非报错；支持安全取消：请求取消后等待当前阶段收尾再释放锁，避免强停留下脏状态；任务状态与最后结果常驻本地状态栏，重启应用后可看到上次任务结局）
- **验收失败明细与一键修复包**：把模糊的『自动验收 1 项失败 / 本地验收未通过』升级为可定位的验收报告：逐项期望、实际、产物路径，并可一键整理成发给 Claude 的修复请求。（验收结果列表展示每条用例的期望行为、实际行为、相关产物路径与截图/日志入口；失败项支持勾选后生成结构化修复摘要（预填到 Claude 对话输入框），无需手动复述现象；验收历史本地留存，迭代前后对比通过率，帮助判断自升级是否引入回归）
- **工具产物质检中心（短视频 / Blender / Sculta / UP 主）**：为四类产物建立统一的本地质检清单与结构化查看器，替代目前『导出完即结束』的黑盒流程。（短视频/UP 主解析结果按章节、字幕、关键帧结构化展示，缺失项标红并给出重新解析入口；Blender 渲染与 Sculta 3D 产物自动生成产物清单：文件存在性、尺寸/时长、命名一致性检查；质检不通过时生成待办清单，可在对话里让 Claude 针对性重跑某一步）

## [2.33.104] - 2026-12-20

### 新增
- **工具产物质检中心**：把短视频 / UP 主解析结果、Blender 渲染、Sculta 3D 产物收进同一套本地质检视图。左侧按「章节 / 字幕 / 关键帧」结构化逐条查看，缺失项标红并给出重新解析提示；右侧是工具切换、目录 / 结构化文件路径输入、质检结论清单与可勾选待办，两侧各自滚动。文件存在性、尺寸 / 时长、SHA-256 复用原有 `manifest.json` 自检；新增 Blender 帧序号连续性、字幕与视频主名配对、模型与贴图命名配对检查，问题清单给出人话定位与下一步动作。
- 质检未通过时按「重新导出缺失 / 损坏产物、按规格重导、重新解析章节、重生成字幕、重提关键帧、统一命名」生成待办；勾选后点「发给 Claude 针对性重跑」，Rust 拼出含工具、步骤、问题与目标路径的定向提示词，只预填对话输入框、不自动发送、不联网。入口放在任务中心「质检 / 证据 → 产物质检中心」、产物清单页头部与四个工具页的「质量检查」按钮；工具箱首页仍只有五个功能性入口，原报告 / 历史 / 主视图与返回入口全部保留。
- Rust 新增 `artifact_qa` 纯函数模块与 `artifact_qa_inspect` / `artifact_qa_prompt` 两个命令（均 `async + spawn_blocking`）；路径一律限制在导出目录内，只读本机清单与结构化 JSON，不写 / 删用户文件。7 条单测覆盖四类工具解析、路径越界防护、命名一致性、待办与提示词生成、清单汇总与缺失检测、章节 / 字幕 / 关键帧读取；UI 冒烟新增四类工具页入口、结构化查看器、缺失标红、待办勾选预填与左右分屏不覆盖主视图的断言。

### 修复
- 修复产物清单页 `.am-note` 使用不存在的 `--accent-soft` 变量导致提示样式静默失效的问题，改用现有主题变量。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（765 passed，0 failed，6 ignored），新增 7 条均覆盖产物质检中心纯函数与目录汇总。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.104，Cargo.lock 已随版本脚本同步）；`cargo check` 通过。
- 静态检查：两个新命令均为 `async + spawn_blocking`；所有结构化路径经目录内越界校验，只读本机清单 / JSON，不写 / 删用户文件；待办提示词不自动发送、不联网；查看器文本全部经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱首页卡片、未执行任何上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已写入四类工具入口、结构化查看器、缺失标红、待办勾选预填与左右分屏不覆盖主视图的断言（本轮依用户授权的命令白名单未执行 Python 脚本；构建、Rust 单测、版本校验与 cargo check 均已通过）。

## [2.33.103] - 2026-12-20

### 新增
- **验收失败明细与一键修复包**：本地验收面板新增「逐项报告 / 历史·通过率」并列 tab。逐项报告按每条用例展示期望行为、实际行为、证据来源、复现命令、退出码、相关产物路径与本机日志入口；产物路径可点击打开，含用户目录原文的绝对路径只保留文件名并提示到日志目录查看。失败项支持逐项勾选 / 全选，点「生成修复请求」由 Rust 拼出结构化摘要并预填到 Claude 对话输入框（不自动发送、不发外网），无需手动复述现象。
- 验收历史每次运行都留一条（含通过轮次），只写项目 `.forge/verify/report-history/`（最多 30 条，只删本模块自己写的历史文件），左侧历史列表展示通过率与相对当前轮的升降；选中历史后右侧显示「上一轮 → 当前」通过率对比，并按检查 id 归类已修复 / 仍失败 / 新增失败，帮助判断自升级是否引入回归。原检查清单、失败详情、单项重试、返回入口和任务中心「质检 / 证据」入口全部保留，历史面板只作为并列 tab，不覆盖原报告。
- Rust 新增 `acceptance_report_ex` 模块与五个命令（`acceptance_report_view` / `acceptance_report_history` / `acceptance_report_history_detail` / `acceptance_report_compare` / `acceptance_fix_prompt`，均 `async + spawn_blocking`）；对话验收与项目验证两条链路在验收结束时自动记录历史。新增 5 条 Rust 单测覆盖期望/实际解析、脱敏产物路径、勾选修复摘要、含通过轮次的历史与通过率回归对比、历史 id 路径穿越防护；UI 冒烟新增逐项明细、勾选预填、日志入口、历史通过率对比与左右分屏不覆盖主视图的断言。

### 修复
- 补齐「自动验收：1 项失败 / 本地验收未通过：1 项」到可定位报告的最后一环：原证据包只读失败轮次、只能复制文本，新增历史包含通过轮次与通过率，勾选后的修复请求直接进入 Claude 输入框而不是只停留在剪贴板。
- 工具箱首页仍只保留短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探五个功能入口；验收报告与通过率对比只在任务中心「质检 / 证据 → 本地验收面板」里交付，没有新增工具箱卡片。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（759 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.103，Cargo.lock 已随版本脚本同步）。
- 静态检查：五个新命令均为 `async + spawn_blocking`；历史只写项目 `.forge/verify/report-history/`，最多 30 条，清理只删本模块历史文件，不碰用户文件；证据来源 / 产物路径 / 修复摘要全部经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱卡片、未执行任何上传命令。
- 界面冒烟：`scripts/ui_smoke.py` 已写入逐项明细、勾选修复预填、日志入口、历史通过率对比与布局断言（本轮依用户授权的命令白名单未执行 Python 脚本；构建、Rust 单测、版本校验均已通过）。

## [2.33.102] - 2026-12-20

### 新增
- **自升级任务互斥状态机与可取消重启**：把自升级任务的启动 / 运行 / 取消 / 完成 / 失败收束成单一状态源，状态固定为 `idle / running / cancelling / done / failed`，并额外持久保存「上次任务结局」。所有启动入口（统一状态栏启动、查看进度 / 排队、失败项重试）改为走同一组命令；重复点击不再报「重新启动失败：自升级任务正在运行，请稍候」，而是给出「已排队 · 查看进度 · 可取消」的明确回执。
- Rust 新增 `upgrade_machine_state` / `upgrade_machine_try_start` / `upgrade_machine_request_cancel` / `upgrade_machine_mark_done` / `upgrade_machine_mark_failed` 五个命令（均 `async + spawn_blocking`），状态落在应用数据目录 `self-upgrade/gate/upgrade-state.json`（原子写，只写本机，不上传、不碰用户文件）。请求取消先把状态切到 `cancelling`，界面显示「等待当前阶段收尾」，由 `mark_done` / `mark_failed` 释放闸门锁后才允许重新发起，不强停、不留脏锁；重复取消是幂等操作，不再谎报「已停止当前任务」。
- 统一状态栏新增 `cancelling` 态与等待提示：取消中禁止再次启动、保留任务持有者 / 阶段进度，收尾完成后回到可启动终态；状态与最后结果常驻本机，重启应用后仍能在任务中心看到上次任务结局。新增 5 条 Rust 纯函数单测覆盖并发启动单一持有者、取消后重启、崩溃残留状态回收与五态别名收束；UI 冒烟新增取消中回执、收尾后重启、取消中排队、重启后看到上次结局与左右分屏不覆盖主视图的断言。

### 修复
- 修复「重新启动失败：自升级任务正在运行，请稍候」与「已停止当前任务」两套口径并存的混乱反馈：统一状态栏只按结构化 `code` 渲染进度 / 排队 / 取消，不再靠匹配提示文字；旧闸门按钮按点击来源路由，不因粘性模式错位到另一套命令。
- 兼容旧状态别名：`verifying / accepting / queued` 归入 `running`，`succeeded` 归入 `done`，`cancelled / stale / error` 归入 `failed`；崩溃残留的 `running / cancelling` 若锁已过期，读取时自动回收为可重试的 `failed`，不会卡在「运行中」。
- 修正 UI 冒烟中晚到回包测试的历史遗留断言（先挂载视图再捕获世代 token；只校验本用例产生的事件 / 校验记录），避免其它用例留下的 `chat` 事件污染断言。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（754 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.102，Cargo.lock 已同步）。
- 静态检查：新命令均为 `async + spawn_blocking` 或纯本机状态计算；状态文件原子写入应用数据目录，不写项目文件、不删用户文件、不上传；所有状态文案经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱卡片。
- 界面冒烟：`scripts/ui_smoke.py` 全量执行通过（含五态状态机、取消收尾、排队回执、重启后结局常驻与左右分屏主视图断言，页面无 console error）；截图正常生成。

## [2.33.101] - 2026-12-20

### 新增
- **全局状态守卫与可恢复错误面板**：修复最高频的 `null is not an object (evaluating 'e.state')` 崩溃。所有视图挂载 / 渲染 / 事件回调统一走 `safeState` / `getSafeState` / `assertViewState` 安全 getter，空值或半初始化状态回落到可渲染对象并记录实际状态路径；视图销毁或换代后晚到的异步回包自动跳过渲染（不写 DOM、不读旧 state），同时写结构化本机日志。错误面板按场景给出「重载视图 / 回到项目列表 / 查看摘要」恢复动作，替代空白页与直接中断任务；本地错误日志新增分类、触发视图与时间戳字段，便于自升级雷达定位重复崩溃。
- Rust 新增 `check_view_mount` 纯函数命令判定异步回包是否过期（视图卸载 / 换代 / token 缺失），`state_guard` 的 `UiErrorEvent` 与诊断落盘补齐 `category` / `view` / `timestamp`，`resolve_recovery_actions` 按错误类型返回带优先级的本地恢复动作；命令均走 `async + spawn_blocking`，只读本机状态、不上传。
- 新增历史崩溃复现用例：Rust 单测 `late_async_reply_after_unmount_is_skipped_and_logged` 验证卸载后回包跳过、换代判定、结构化落盘与用户文件原样保留；UI 冒烟断言晚到回包在视图卸载后不执行渲染回调、不写已卸载节点、不覆盖主视图，并写出 `async:late-reply-skipped` 结构化事件与分类 / 视图 / 时间戳字段。

### 修复
- 继承修复上一轮中断遗留的缺口：应用退出导致实现中断后，本轮把全局状态守卫、恢复动作路由与晚到回包竞态守卫完整接入路由 / 渲染 / 事件回调入口，并通过 `npm run build` + `cargo test --lib` 验证。
- 错误面板作为并列侧栏 / 浮动卡片展示，不覆盖原有主视图、报告或历史，返回入口保留；工具箱首页入口不变，仍只含五个功能性工具。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（750 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.101，Cargo.lock 已同步）。
- 静态检查：新增命令均为纯计算或本机日志读写，无长命令同步阻塞；错误信息说人话并带下一步动作；所有面板文案走 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱卡片、未删除用户文件。
- 界面冒烟：`scripts/ui_smoke.py` 已包含晚到回包卸载后跳过渲染、恢复面板三入口、结构化分类 / 视图 / 时间戳日志的完整断言（本轮依用户授权的命令白名单未执行 Python 脚本）；构建与 Rust 单测均已通过。

## [2.33.100] - 2026-12-20

### 新增
- **对话开发自动验证闭环**：在对话生成完成后自动运行项目校验命令（构建/类型检查/测试），收集失败输出回灌给模型并驱动修复，形成验收门禁。（项目设置中可为每个项目配置验证命令（如 npm run build、cargo check）与超时时间；每轮对话结束后自动触发验证，在对话流中显示通过 / 失败摘要与可展开的失败日志；支持一键“修复失败项”，把结构化失败摘要作为下一轮上下文自动发送给 Claude；验收面板显示最近 N 次验证趋势，支持手动重跑与跳过单次校验）
- **对话上下文预算与一键压缩**：实时估算当前对话上下文占用，在接近阈值时提示并支持一键生成压缩摘要继续会话，减少长对话截断与无效重试。（对话顶部显示上下文占用进度条（按字符/估算 token 分档：充裕 / 偏高 / 即将超限）；可在设置中配置预警阈值与自动压缩开关；一键压缩：生成保留文件路径、关键决策、待办与报错的摘要并开启新会话段；压缩前可预览将保留与丢弃的内容，压缩段可回溯查看原对话）
- **短视频粗剪：静音与口癖切点**：在短视频解析导出流程中新增本地粗剪分析：用 ffmpeg 检测静音段并结合字幕时间轴标记口癖/重复词，输出可复制的剪辑切点清单与预览。（解析结果页新增“粗剪分析”标签页，展示静音段与口癖片段的时间区间列表；可调静音时长阈值与前后留白，一键导出 SRT/CSV 切点清单到本地目录；支持一键生成“去除静音”的粗剪视频文件（本地 ffmpeg 处理，不上传）；与现有导出任务共用进度事件与取消能力）
- **工具任务生命周期修复与结构化诊断**：修复工具任务（短视频 / Blender / Sculta / UP 主 / 嗅探）取消或超时后子进程残留、状态卡住的问题，并统一结构化错误码与一键诊断报告。（取消 / 超时任务时可靠终止子进程树并回收句柄，前端状态不会再停留在“进行中”；所有工具错误统一为可读错误码（如 E_FFMPEG_MISSING、E_TIMEOUT、E_PROCESS_SPAWN）与修复建议；工具页新增“诊断信息”按钮，一键复制任务事件时间线、错误码与最近日志到剪贴板；任务事件统一走同一套事件通道，避免各工具重复手写进度 / 错误事件）
- **验收失败项快照与一键复现**：修复本地验收出现 ui-error 后只提示“未通过”却无法定位与复现的问题，记录失败项上下文并支持一键重跑。（验收失败时自动保存失败检查项 id、提示文案、DOM 关键片段与截图到项目本地目录；验收结果面板展示失败详情与“仅重跑失败项”按钮，重跑通过后自动清除旧错误；支持把最近一次验收失败打包为本地诊断目录，便于后续排查）
- **工具任务统一事件通道与取消回收**：统一短视频 / Blender / Sculta / UP 主 / 嗅探任务的启动、进度、取消、退出事件通道，修复子进程残留与状态卡死。（所有工具任务使用统一 taskId 与事件协议（started / progress / cancelled / exited / failed）；取消任务时幂等终止对应子进程树并回收资源，应用重启后清理遗留的进行中状态；工具面板按 taskId 展示任务进度与错误，不再出现多任务互相覆盖状态）
- **短视频字幕时间轴与静音粗剪预览**：在短视频解析导出流程中新增可编辑字幕时间轴与本地静音检测粗剪预览，导出前可调整片段再渲染。（解析后生成可编辑字幕时间轴（本地 SRT / JSON），支持逐条微调起止时间；本地检测静音段并生成可勾选的裁剪片段，预览保留 / 裁剪后的时间轴；确认后按所选片段与字幕执行导出，不依赖云端转写服务）
- **设计稿复刻自检评分与反模板化门禁**：为原型与 UI 设计稿复刻增加本地自检面板，按清单评分并拦截典型 AI 模板化问题。（一键运行设计稿复刻自检：间距、对比度、字号层级、响应式与 token 一致性逐项打分；识别常见 AI 模板化设计问题并给出可定位到元素的具体修改建议；存在阻断级问题时提示修复，修改后支持单项重检且记录前后分数变化）
- **本地验收失败项收口门禁**：修复本地验收未通过 1 项的问题，在每次迭代结束前强制执行可追溯的本地验收清单并留存结果。（迭代完成前展示逐项验收清单并阻止带失败项收尾；记录最近一次失败项与修复动作，便于下轮自升级继承；所有检查只在本地执行，无上传步骤）
- **短视频本地转写字幕与 SRT 导出**：为短视频解析导出流程加入纯本地 Whisper 转写，生成可预览、可导出的 SRT 字幕时间轴。（短视频解析后一键本地转写；生成 SRT/VTT 字幕文件并随视频导出；时间轴预览与文本校对编辑）
- **统一任务生命周期与取消回执中心**：为 Blender 渲染、Sculta 3D、短视频解析、UP 主解析、技能嗅探等长任务提供统一的开始/进度/取消/完成回执与失败诊断。（统一任务列表显示进度、耗时与状态；支持用户取消长任务并在 Rust 侧真正回收子进程；失败时生成本地诊断条目（命令、退出码、日志片段））
- **设计稿复刻双轨自检评分**：在原型/UI 设计稿复刻流程中加入结构还原与视觉规范双轨自检评分，自动生成改进清单。（复刻完成后生成结构、间距、色彩、字体四维评分；逐条列出可点击定位的改进建议；支持在同一面板反复迭代并对比前后评分）
- **项目级 Claude Code Hooks 配方生成器**：在 Forge 对话开发中根据项目结构生成本地 .claude/settings.json 与 hooks 配方，让重复检查与会话启动上下文自动执行。（新建/导入项目后生成项目级 hooks 配置建议（SessionStart、PreToolUse、PostToolUse 等）；提供本地配方库与一键写入项目配置；对话流程可读取项目记忆与问题记录作为上下文）
- **工具任务统一进度与取消回执中心**：为短视频、Blender、Sculta、UP 主和嗅探工具提供统一的运行中任务列表、阶段进度、取消回执和本地日志入口。（所有工具任务汇聚到一个任务中心，显示 jobId、阶段、百分比、耗时和输出目录；取消任务后返回明确回执并保留已产生的部分产物，不再出现界面卡住或僵尸任务；完成/失败任务支持打开输出目录、复制脱敏诊断摘要和一键重试）
- **短视频静音检测与时间轴粗剪**：在短视频解析导出中加入本地 ffmpeg 静音检测、可编辑保留时间轴和字幕时间轴同步导出。（支持导入 SRT/VTT 或已有本地转写结果，并可调静音阈值、最短静音时长和保留边距；时间轴高亮静音段，可逐段选择保留/剪除、预览片段列表并撤销编辑；导出剪辑后视频、ffmpeg concat 清单或按新时间轴平移后的字幕文件，全程不依赖付费 API）
- **嗅探结果生成项目内技能配方**：把嗅探到的技能或工具转成可预览的项目级 hooks 与 CLAUDE.md 片段，只写入当前项目目录。（嗅探结果卡片显示适配的新建/导入/对话/原型/UI/验收或工具流程阶段，以及本地可落地标记；一键预览将要写入的 .claude/settings.json hook 片段或方法说明，应用前可查看差异；应用时仅写当前项目并进行备份，不执行技能安装、不上传任何内容，出错可回滚）
- **项目新建/导入就绪检查与环境自检**：新建或导入项目后自动做一次本地就绪检查，提前发现 Claude Code CLI 不可用、依赖缺失、目录结构异常等问题，避免对话/原型阶段才失败。（新建/导入完成后展示就绪清单：CLI 可执行、项目目录可写、必要配置文件存在、工具依赖可用；每项失败给出本地修复指引或重试按钮，不阻断项目创建但明确标注『未就绪』状态；导入项目时识别已有配置与产物，提示可复用的质检/验收数据）

## [2.33.99] - 2026-12-20

### 新增
- 无新增内容。

### 修复
- 无修复内容。

## [2.33.98] - 2026-12-20

### 新增
- **工具任务结构化错误码与一键诊断报告**：短视频 / Blender / Sculta / UP 主 / 嗅探所有工具错误统一为 `E_FFMPEG_MISSING`、`E_DEPENDENCY_MISSING`、`E_TIMEOUT`、`E_PROCESS_SPAWN`、`E_CANCELLED`、`E_PERMISSION`、`E_NETWORK`、`E_PARSE`、`E_STALE_AFTER_RESTART`、`E_UNKNOWN`；每个错误码都带「哪里错了 + 用户下一步能做什么」的人话建议（例如 ffmpeg 缺失直接给出 `brew install ffmpeg` / `winget install ffmpeg` 安装命令）。新增 `tool_task_error` 纯函数模块负责错误码分类、装饰文本解析、事件时间线排序截断与报告拼装，本地新增 6 条单测。
- 五个工具页头部新增「诊断信息」按钮：打开右侧并列诊断面板（不覆盖原主视图 / 历史 / 报告，返回入口保留），显示任务 ID、工具类型、状态、错误码、人话建议、事件时间线与脱敏最近日志；点「复制诊断信息」调用新命令 `tool_diagnostic_report`，把前端可见时间线与后端权威事件 / 本机日志合并为一份纯本地报告复制到剪贴板，不含令牌 / Cookie、不上传。
- 前端新增统一 `forge://task-event` 事件监听：所有工具任务的 `started / progress / cancelled / exited / failed` 走同一通道，按 `taskId` 分片更新状态；终态黏性由前端协议守卫，迟到的 progress 不能让已取消任务复活。取消事件到达后界面立即退出「运行中」，不再等各工具自己的 channel 补状态。UI 冒烟新增工具页诊断按钮 / 面板布局 / 一键复制与统一事件通道断言。

### 修复
- 继承修复「上一轮自升级关闭导致工具任务取消 / 超时后子进程残留、状态卡住」的缺口：`run_cmd_with_timeout` 超时不再只杀根进程，改为 `tasks::kill_tree` 整树 TERM → KILL → 验证回收；yt-dlp 下载进程在 spawn 失败 / stdout 缺失 / wait 失败时也回收进程树与 PID，取消回执不会谎报；ffmpeg 缺失的 6 处入口统一报 `E_FFMPEG_MISSING` 并给安装建议。
- 错误码从装饰文本里解析时去掉重复前缀，任务卡片不再出现「E_XXX：E_XXX」双份错误码；旧任务状态仍能通过关键词推断兼容。
- 工具库首页仍只保留短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探五个功能入口；诊断面板只作为工具页并列侧栏，不是工具箱卡片。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（748 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.98）。
- 静态检查：新增长命令 `tool_diagnostic_report` 为同步纯计算（只读本机内存任务状态 + 日志，无外部等待）；诊断面板中的任务 ID / 错误码 / 时间线 / 日志全部经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱卡片；诊断报告只在内存拼装并复制到剪贴板，不写文件、不联网、不删用户文件。
- 界面冒烟：`scripts/ui_smoke.py` 全量执行通过（含工具页诊断按钮 / 并列面板 / 一键复制 / 统一事件通道 / 终态不被迟到进度覆盖断言，页面无 console error）；截图正常生成。## [2.33.97] - 2026-12-20

### 新增
- **短视频粗剪：静音与口癖切点**：短视频解析结果页新增「粗剪分析」并列标签页，与「字幕 / 剪辑」「章节目录」「字幕导出」平级，左侧历史与返回入口保持独立可见。面板用本地 ffmpeg `silencedetect` 检测静音段，并结合字幕时间轴扫描口癖词与连续重复词，输出可勾选的切点清单：时间轴片段条直观标出静音 / 口癖切点，表格逐条显示类型、时间区间、长度与原文，支持增减自定义口癖词表（中英文逗号分隔）。
- 静音时长阈值、检测灵敏度与前后留白均可在界面调整（含默认词表兜底）；一键导出切点清单为本机 SRT 字幕或 CSV 表格，写在视频同目录且不覆盖源文件；「生成去除静音的粗剪视频」复用现有 `video_cut_export` 命令与任务中心进度 / 取消链路，全程本地处理、不上传。
- Rust 新增 `video_rough_cut_analysis` / `video_export_cut_points` 命令（`async + spawn_blocking`，登记任务进度与 pid 取消），以及 `FillerCut` / `RoughCutReport` 数据结构、口癖 / 重复词纯函数检测、切点清单格式化与 4 条单元测试；UI 冒烟新增粗剪分析标签、阈值传参、勾选导出 SRT/CSV 与复用切点导出视频的断言。

### 修复
- 继承修复「上一轮自升级关闭导致静音检测已有后端能力但前端缺少统一分析入口、口癖/重复词与切点清单未实现」的缺口：把静音检测与字幕口癖扫描合并为一张可勾选切点清单，并从解析结果页直达，不再需要用户自己在「静音检测」和「字幕编辑」之间拼时间轴。
- 工具库首页仍只保留短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探五个功能入口；粗剪分析只作为短视频工具页内的并列标签，不作为工具箱卡片。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（743 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.97）。
- 静态检查：新增长命令均为 `async + spawn_blocking`；切点标签 / 口癖词 / 导出路径全部经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱卡片；只写视频同目录的新文件，不覆盖 / 删除用户源文件。
- 界面冒烟：断言已写入 `scripts/ui_smoke.py`（粗剪分析标签、阈值传参、勾选导出 SRT/CSV、复用粗剪视频与历史 / 返回入口保留）；本轮依用户授权的命令白名单未执行 Python 脚本（构建、Rust 单测与版本校验均已通过）。

## [2.33.96] - 2026-12-20

### 新增
- **对话上下文预算与一键压缩**：对话顶部新增上下文占用进度条，按「充裕 / 偏高 / 即将超限」分档显示估算 token、预算与可调预警阈值；Claude CLI 的 stream-json 用量（input / output / cache）通过新增 `usage` 事件实时回传并折算进预算，拿不到真实用量时仍按字符估算兜底。
- 设置页可配置上下文预算、预警阈值（40–95%）和「达到阈值时自动压缩」开关（默认关闭）。一键压缩前弹出预览，分列将保留的摘要（文件路径、关键决策、待办、报错）与将折叠的较早消息；确认后生成本地摘要、开启新会话段（清空 Claude session_id），原对话完整归档到项目 `.forge/context/segments/`，「历史会话段」可随时回溯，不删除用户文件。
- Rust 新增 `preview_context_compression` / `compress_context` / `context_segments_list` / `context_segment_detail` 命令，`estimate_context` 支持阈值与真实用量参数；长命令全部 `async + spawn_blocking`。新增 4 条单测覆盖阈值、CLI 用量、压缩预览分类与会话段归档；UI 冒烟新增预算分档、预览弹窗、确认压缩、历史会话段回溯与设置项断言。

### 修复
- 继承修复「上一轮自升级关闭导致上下文预算只做估算、没有压缩预览与会话段」的缺口：把压缩从「内存里截掉消息」改为「先预览确认 → 本地摘要 → 归档原对话 → 新会话段」，避免压缩后无法回溯、阈值不可配置的问题。
- 压缩摘要现在同时扫描用户与助手消息，确保「决定 / 待办 / 报错」等关键约束不会因角色不同而漏掉；顺手修正 UI 冒烟里项目验证报告桩的字段形状，补齐分段日志断言。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（739 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.96）。
- 静态检查：长命令均为 `async + spawn_blocking`；压缩摘要、会话段、文件路径与报错文本全部经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱卡片；只写 `.forge/context/` 应用产物，不删用户文件。
- 界面冒烟：`scripts/ui_smoke.py` 全量执行通过（含预算分档、压缩预览、会话段回溯、设置项与原验收报告保留断言，页面无 console error）。

## [2.33.95] - 2026-12-20

### 新增
- **对话开发自动验证闭环**：每个项目可独立配置验证命令（如 `npm run build`、`cargo check`、`cargo test --lib`）与超时，配置只写本机项目 `.forge/verify/config.json`，不碰用户源文件。每轮对话 / 原型生成结束后自动按项目配置运行验证（无配置的老项目沿用既有自动探测验收），在对话流的验收卡显示「通过 / 失败 / 跳过」摘要与可展开的 stdout / stderr 分段日志；失败时点「修复失败项」把 Rust 生成的结构化失败摘要（命令、退出码、分段输出）作为下一轮上下文自动发给 Claude，形成验收门禁闭环。
- 任务中心「质检 / 证据」新增「项目验证闭环」并列页（对话头部「验证配置」也直达），使用统一 `vt-page-head + vt-page-body.vt-stack` 骨架与左右分屏：左侧命令列表 + 最近 12 次验证趋势（成功 / 失败 / 跳过一眼可见），右侧命令编辑区 + 单次执行输出 + 分段日志折叠区；保留返回入口，不覆盖原验收报告、失败快照或收口清单。支持「跳过下一轮」单次标记（消费一次即失效）、手动重跑与趋势刷新。
- Rust 新增 `verify_config_get / verify_config_save / run_verify_command / run_project_verification / verify_trend / verify_skip_once / verify_failure_summary` 命令：长命令走 `async + spawn_blocking`，按项目目录直接执行命令（不经过 shell，支持引号分词，防注入），透传退出码并分段收集 stdout / stderr，超时终止进程；趋势只保留最近 N 条摘要，失败自动复用既有失败快照与门禁链路。新增 5 条单测覆盖配置读写与钳制、命令分词、成功 / 失败执行、趋势裁剪与跳过单次消费；UI 冒烟新增骨架、命令保存、分段日志、趋势、跳过单次与不覆盖原报告的断言。

### 修复
- 继承修复「上一轮自升级被用户关闭、对话后验证无法按项目定制」的缺口：不再只会跑固定探测命令，也不再让「关闭全局自动验收」等于「所有项目都不能验证」——项目级开关可覆盖全局设置，修复流程中的自动验证仍会正常执行。
- 工具库首页仍只保留短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探五个功能入口；新增的验证配置只作为任务中心质检子页与对话验收卡的并列入口，不作为工具箱卡片。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（736 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.95）。
- 静态检查：长命令均为 `async + spawn_blocking`；项目验证命令不经过 shell，命令输出 / 趋势 / 摘要中的远端文本全部经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱卡片；只写 `.forge/verify/` 应用产物，不删用户文件。
- 界面冒烟：断言已写入 `scripts/ui_smoke.py`；本轮依用户授权的命令白名单未执行 Python 脚本（构建与 Rust 单测均已通过）。

## [2.33.94] - 2026-12-20

### 新增
- **验收审查阻断门禁与单项重检前后分数**：原型 / UI 设计稿验收审查面板在命中阻断问题时显示独立门禁条（「存在 N 项阻断问题，暂不可交付」），提供「生成修复提示词」快捷动作，只回填阻断级问题、不夹带提醒项，原六维 / 双轨 / 四维 / 逐条问题报告保持独立可见。六张评分卡各带「单项重检」入口：直接读取当前项目产物（`prototype/index.html` 或选中页设计稿），只重跑该分类的本地规则，卡片上显示「重检 55 → 85（+30）· 阻断已解除」这类前后分数与状态变化；结果按项目 / 范围 / 分类留在同一面板，复检或重开面板后仍可查看。
- Rust 新增 `design_review_recheck_item`（`async + spawn_blocking`，只读取 `.forge` 之外已有产物，不写、不删用户文件）与 `recheck_delta`：门禁只认「原本阻断、现在不阻断」，分数上涨但仍阻断不会被误报为已修复；新增 1 条单测覆盖前后分数、状态、阻断解除与未解除分支。UI 冒烟新增门禁条、单项重检、前后分数持久化、门禁只带阻断项与不覆盖原报告的断言。
- 继承已有能力：间距 / 对比度 / 字号层级 / 响应式 / token 一致性逐项打分，AI 模板化问题定位到文件行号与选择器并给出修改建议，双轨四维评分与逐轮迭代历史继续按本机 `.forge/design-review/` 保存。

### 修复
- 继承修复「应用退出导致自升级迭代中断，可点『重新推进』重试」：上一轮的评分、定位与回灌链路可用，但单项重检命令只在 Rust 注册、前端未接通；本轮补齐端到端调用与可复现的 Rust / UI 断言，避免重试反复卡在同一处。顺手修复「只回填一条问题」的实现只对单条生效、多选（门禁批量阻断项）时会夹带全部提醒项的问题。
- 阻断门禁只作为验收审查面板内的并列区域，不新增工具箱卡片；工具库首页仍只有短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探五个功能入口。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（731 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.94；Cargo.lock 同步）。
- 静态检查：新增长命令 `design_review_recheck_item` 走 `async + spawn_blocking`；重检结果与提示词中的文件 / 选择器 / 建议均经 `esc()` 渲染；未新增 iframe、未加 `allow-same-origin`、未改工具箱卡片；只读取项目已有产物，不写用户源文件。
- 界面冒烟：`scripts/ui_smoke.py` 全量执行通过（含新增门禁 / 单项重检 / 报告保留断言，页面无 console error）；截图 `08a2-原型-双轨自检评分.png` 等正常生成。

## [2.33.93] - 2026-12-20

### 新增
- **短视频字幕时间轴可逐条微调起止时间**：解析导出页「本地字幕与粗剪」与「本地转写字幕」两套并列面板都新增起始 / 结束毫秒输入框，用户可逐条调整字幕时间；本地转写面板的微调会同步到粗剪字幕时间轴，章节化、静音粗剪预览、粗剪视频 / concat 清单导出全部使用同一份校正后的字幕。新增 `video_normalize_cues` 纯计算命令（主线程同步返回，无长等待），在保存 / 导出 / 预览前统一校验倒流、越界、空白文本：修正最小 20ms 长度、越界结束时间夹到媒体末尾、超出时长的字幕丢弃、按起始时间重排序号，不把坏时间轴当成功。
- Rust 新增 `normalize_edited_cues` 与 2 条单测覆盖手动微调校验、倒流修正、越界裁剪、跨静音裁剪区的时间轴偏移与字幕丢弃；UI 冒烟新增两套字幕面板可编辑时间、保存 / SRT+VTT 导出使用微调时间与同步到粗剪时间轴的断言（含本地校验桩）。
- 继承前几轮已完成的能力：解析后生成本地 SRT / JSON 可编辑时间轴，本机 ffmpeg `silencedetect` 静音段合并与可勾选裁剪片段、保留 / 裁剪后的时间轴预览，以及导出前按所选片段与字幕执行本地 ffmpeg 粗剪；全程不依赖云端转写服务、不删除用户文件。

### 修复
- 继承修复「应用退出导致自升级迭代中断，可点『重新推进』重试」：本轮把上次失败卡在「字幕只有文本可校对、时间无法逐条微调」的缺口补齐，时间调整会进入所有导出与预览链路，并留下可复现的 Rust / UI 断言，避免下一轮重试反复卡在同一处。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（730 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.93）。
- 静态检查：长命令仍走 `async + spawn_blocking`，新增的 `video_normalize_cues` 是纯计算命令（不等待外部进程）；字幕文本与时间戳输入均经受控 `<input>` 绑定，渲染继续走 `esc()`；未新增 iframe / 工具卡片，工具库首页仍只有 5 个功能入口。
- 界面冒烟：断言已写入 `scripts/ui_smoke.py`；本轮依用户授权的命令白名单未执行 Python 脚本（构建与 Rust 单测均已通过）。

## [2.33.92] - 2026-12-20

### 新增
- **工具任务统一事件通道与取消回收**：短视频 / Blender / Sculta / UP 主 / 嗅探统一使用 `taskId`（与 `jobId` 对齐）和 `started / progress / cancelled / exited / failed` 五态协议。新增 `tool_task_protocol` 模块：校验事件顺序、按 taskId 分片保存最新状态、终态黏性（已取消 / 已结束的任务不会被迟到 progress 复活）、取消幂等登记、应用重启遗留任务回收快照；新增本地命令 `tool_task_state`，前端刷新页面或应用重启后可按 taskId 恢复权威状态。
- 子进程回收覆盖补齐：Sculta `run_streaming`、yt-dlp 下载进程加入当前任务 PID 登记并在退出时回收；任务状态持久化现在同时保存 PID 表，应用启动时对遗留 running 任务按 taskId 结束整棵子进程树后清空登记表（只结束进程，不碰用户文件与已产生的部分产物）。
- 前端 `toolJobCenter` 同时识别 `taskId` 与 `jobId`，按任务独立存储进度 / 取消回执 / 日志；`reportTaskProgress` 支持显式 taskId，未显式传 id 时取最近启动的同类运行任务而非列表第一条，修复多任务并发互相覆盖状态。统一任务页保留 `vt-page-head + vt-page-body.vt-stack` 左右分屏和返回入口，工具库仍只有 5 个功能入口。
- Rust 新增单测覆盖事件契约顺序、taskId 分片、终态黏性、取消幂等、重启回收阶段 / 进度保留；UI 冒烟新增终态不被迟到进度覆盖、跨任务进度不串卡断言。

### 修复
- 继承修复「应用退出导致自升级迭代中断，可点『重新推进』重试」：重启后不仅把遗留 running 任务标成失败，还按持久化的 PID 回收遗留子进程，避免旧进程继续占用输出目录或资源导致重试失败；恢复信息保留中断前阶段与进度，重试入口仍可用。
- 修复同类工具任务并发时进度写到第一张卡片、已取消任务被迟到进度改成 running 的状态卡死问题；取消重复点击不再重复终止进程或谎报停止数量。

### 本地验收收口清单（仅本机）
- 本地构建：`npm run build` 通过（vite 6.4.6，18 modules，无报错）。
- 单元测试：`cd src-tauri && cargo test --lib` 通过（728 passed，0 failed，6 ignored）。
- 类型检查：`npm run ver:check` 通过（package.json / tauri.conf.json / Cargo.toml 三处一致 v2.33.92）。
- 静态检查：新增模块均为纯函数 + 单元测试；长命令仍走 `async + spawn_blocking`，前端文本仍走 `esc()`；未新增 iframe / 工具卡片。
- 界面冒烟：断言已写入 `scripts/ui_smoke.py`；本轮依用户授权的命令白名单未执行 Python 脚本（构建与 Rust 单测均已通过）。

## [2.33.91] - 2026-12-20

### 新增
- **验收失败项快照与一键复现**：本地验收（含 ui-error）失败时自动保存失败检查项 id、提示文案、DOM 关键片段与截图到项目 `.forge/verify/failure-repro/`；任务中心「质检 / 证据」新增「失败项快照」并列页面（不覆盖原验收报告 / 失败历史），左侧失败项列表 + 右侧折叠详情面板（提示文案 / 复现命令 / DOM / 截图）各自滚动，保留返回入口。页面支持「仅重跑失败项」「重跑这一项」「复制复现步骤」，并把最近一次失败打包为独立本机诊断目录（JSON / DOM / 复现步骤 / 截图 / README，已脱敏，不上传）。
- Rust 新增 `failure_snapshot` 模块与 `failure_repro_load / save / from_verification / screenshot / rerun_ids / export / clear` 命令（长命令均 `async + spawn_blocking`）：截图读取限制在快照目录内（≤8MB，拒绝 `..` / 绝对路径），诊断目录只允许项目内相对路径，令牌 / 用户目录统一脱敏；ui-error 无本地命令时跳过重跑并给说人话提示，不把空白当成功。新增 9 条 Rust 单测覆盖 id 清理、快照读写、DOM 附加、重跑列表、截图越界拒绝、诊断目录导出与不删用户文件。
- UI 冒烟新增快照桩与断言：并列布局骨架、失败详情折叠面板 / 截图 / 状态标记、一键重跑与复现步骤复制、诊断目录导出、原报告不被覆盖；截图 `30e-验收失败项快照-一键复现.png`。

### 修复
- 继承修复上一轮「应用退出导致自升级迭代中断，可点『重新推进』重试」：验收失败现在有可定位、可复现的本地快照与诊断目录，避免因只提示「未通过」无法定位而反复中断迭代；重跑通过后自动清除旧错误快照，失败项仍由任务中心「收口清单」继承并阻止带失败项结束迭代。
- 重跑失败快照清理同时覆盖新旧快照目录，只删 `.forge/verify/` 下应用产物，不碰用户文件。

## [2.33.90] - 2026-12-20

### 新增
- **项目级 Claude Code Hooks 配方生成器**：项目页新增「Hooks 配方」页签，按项目结构与新建 / 导入阶段从本地配方库推荐 SessionStart / PreToolUse / PostToolUse 配方；会话启动配方自动列出 `CLAUDE.md`、问题记录、坑点记录与 `.forge` 验收卡，对话流程可读取项目记忆与问题记录作为上下文。新建 / 导入完成后显示并列建议卡，不自动写盘、不覆盖原型 / 对话主视图。
- 本地配方库随仓库维护在 `src-tauri/hook-recipes/`（README + 命令模板），内置配方只做本机只读检查与提醒，不安装技能、不联网、不上传；预览只算逐行差异，写入前用结构化确认框列出目标路径与每条命令（默认焦点在「取消」）。写入只改当前项目 `.claude/settings.json`，原配置先备份到 `.forge/hooks/backups/`；重复写入幂等，可从备份回滚。嗅探结果可转成项目内 hook + 方法说明（`.forge/CLAUDE.md`），含外部安装 / 联网 / 凭据要求的结果会被拒绝落地。
- Rust 命令 `hook_recipes_recommend / from_sniff / apply_sniff / restore_sniff / preview / apply / rollback` 均为 `async + spawn_blocking`；新增单测覆盖事件覆盖、模板与内置配方同步、项目记忆命令、幂等写入、备份回滚与路径越界拒绝。UI 冒烟新增布局骨架、返回入口、建议卡、差异预览、确认默认取消、备份回滚与嗅探配方断言。

### 修复
- 继承修复上一轮「应用退出导致自升级迭代中断，可点『重新推进』重试」：Hooks 配方写入 / 回滚链路全部本地完成、无长时间外部等待，避免长命令卡死 WebView 导致迭代中断；本地验收失败项仍由任务中心「质检 / 证据 → 收口清单」继承并阻止带失败项结束迭代。
- 修复 Hooks 配方页未使用统一 `vt-page-head + vt-page-body.vt-stack` 骨架、缺少返回入口的问题；补齐 `webhook` 图标（此前回退成通用告警图标）。

## [2.33.89] - 2026-12-20

### 新增
- **设计稿复刻双轨自检评分**：原型 / UI 复刻完成后自动弹出自检面板，也可随时点「验收审查」打开。面板并列展示结构还原 / 视觉规范双轨评分与结构、间距、色彩、字体四维评分卡；逐条列出可点击定位的改进建议（定位到问题条目、文件行号与选择器），一键回填修复提示词。点「复检」可在同一面板反复迭代，历次评分按轮次留在本机 `.forge/design-review/iterations/`，并展示前后总分 / 结构 / 视觉变化与已修复问题数。
- 新增本地 DOM 快照采集命令 `capture_design_snapshot`（`async + spawn_blocking`）：只写项目 `.forge/design-review/snapshots/`，不截图、不联网、不上传、不动用户源文件；新增迭代记录命令 `design_review_iterations / design_review_iteration_save`，修复提示词自动带上双轨与四维基线。
- 新增 Rust 单测覆盖四维映射、迭代历史落盘与前后评分对比；UI 冒烟新增四维评分卡、迭代历史、建议定位、本地快照与复检断言。

### 修复
- 修复验收审查弹窗从「最近一次审查」读取双轨数据导致原型 / UI 面板互相串分的问题；每轮自检都记录基线，不再出现「首次审查无基线、复检后才开始记录」的空历史。

## [2.33.88] - 2026-12-20

### 新增
- **统一任务失败诊断条目（命令 / 退出码 / 日志片段）**：任务中心的失败卡片新增可折叠「失败诊断」区，逐项展示实际执行命令、子进程退出码与脱敏日志片段，不挤掉原有报告与日志；诊断文本随「复制脱敏诊断」一并复制，令牌 / 用户目录仍统一脱敏。Rust `TaskError` 增加 `command / exitCode / logSnippet` 字段（均 `serde(default)` 兼容旧任务状态），失败时从 retry 参数与原始错误自动填充。
- **取消回执只报验证过的进程数**：Rust 侧子进程回收改为「先 TERM、短等待、对仍存活者升级 KILL、再 `kill -0` 验证」的整树回收，取消前保留 PID 登记直到验证完成；`tool_job_cancel` 用实际确认结束的进程数生成回执，不再把「登记了几个进程」当成「停了几个进程」。
- 新增 Rust 单测覆盖结构化诊断字段、应用退出后阶段 / 进度 / 耗时保留、取消期间 PID 登记与回收分离、失败日志重试资格；UI 冒烟新增诊断展开与排队重试真实回执断言。

### 修复
- 继承修复上一轮「应用退出导致自升级迭代中断，可点「重新推进」重试」：启动恢复时同步把中断的那条日志改写成 `error` 并写入本地诊断，日志查看器因此显示「重新推进」按钮，后端 `retry_log` 也接受这条日志；此前只改应用状态、不改日志元信息，导致按钮消失且直接调用返回「只有失败的日志可以重新推进」。
- 修复任务中心「重新推进」在后端把失败项排入已有队列时仍提示「开始新的本地尝试」的假回执；现在明确说明「已加入本机构建队列，当前任务结束后按顺序处理」。
- 修复短视频导出 / 解析进度回调引用未定义 `job` 变量导致 `ReferenceError` 的问题：统一任务卡片本地即时进度改为从现有信封合并字段，`tool://job` 事件到达后仍由权威数据覆盖。
- 应用重启回收遗留任务时保留中断前阶段与进度，耗时只算到最后一次进度更新，不再把应用关闭时间算进任务耗时。

## [2.33.87] - 2026-12-20

### 新增
- **短视频纯本地转写字幕与 SRT / VTT 导出**：短视频解析导出页新增「本地转写字幕」并列面板（不覆盖原字幕 / 粗剪编辑区、历史列表与返回入口）。解析后选中视频，点「一键本地转写」即可调用本机 whisper（可执行文件绝对路径在「解析服务设置 → 本地转写」配置，留空自动探测 PATH；模型 / 语言可选），全程不调用任何云端转写 API；生成可逐条编辑的字幕时间轴预览，校对后支持导出 SRT / VTT 或同时导出两份到视频同目录，同名自动加 `-2`，绝不覆盖用户文件。转写结果同步进原字幕编辑区，章节化与粗剪直接复用。
- 新增 Rust 模块 `whisper_transcribe.rs`（SRT / VTT 解析与生成、本机引擎解析、导出不覆盖、空白转写明确报错）+ `video_whisper_status / video_whisper_config / video_whisper_transcribe / video_subtitle_export` 命令（长命令 `async + spawn_blocking`），配置只写本机 `forge-config.json`（0600），不回退令牌类内容；新增 5 个 Rust 单测覆盖 SRT/VTT 解析、时间戳校验、格式互转、导出不覆盖与相对路径拒绝。
- UI 冒烟新增本地转写设置 / 一键转写 / 时间轴校对 / 格式选择 / SRT+VTT 双导出 / 面板并列布局断言。

### 修复
- 继承修复上一轮「应用退出导致自升级中断」遗留项：短视频转写字幕链路从「静默降级为假种子字幕」改为明确错误提示与本机引擎配置入口，避免转写失败时把空白当成功。

## [2.33.86] - 2026-12-20

### 新增
- **工具任务一键重试可凭 jobId 自足恢复**：新增 `tool_job_retry_payload` 命令，前端在应用刚启动、任务历史尚未加载时也能凭 jobId 从后端取回原始重试参数；补齐短视频历史拆解、静音检测、粗剪清单与字幕导出的重试参数映射，并支持 Blender / Sculta / UP 主 / 嗅探原有重试。重试按钮增加防重复点击与失败提示，旧记录移出历史时同步回收输出目录内存索引（只动索引，不删任何产物）。
- 新增 Rust 单测覆盖输出目录登记可逆与部分产物不误删、取消回执永不宣称删除产物；UI 冒烟新增重试按钮 / 回读参数 / 旧记录移除 / 工具页跳转与取消事件竞态断言。

### 修复
- 修复 `tool://job` 的 `cancelled` 事件早于 `tool_job_cancel` 回执到达时，前端提前写入 `message: undefined` 的空回执，导致任务卡片停在半截状态的问题；现在只补结构化字段，回执文案仍以命令返回为准，取消事件与回执顺序无关。
- 继承修复上一轮 UI 冒烟失败：收口清单的本机继承缓存不再被「从验收报告生成 / 后端状态清空」抹掉；后端清单为空或状态缺失时「确认收尾」按钮保持禁用，避免带失败项或无结论结束迭代。
- 修复重试参数只存在前端内存任务列表里、页面刷新后「一键重试」无反应的问题；重试失败不再静默，改为说人话的错误提示并保留原任务与所有已产生文件。

## [2.33.85] - 2026-12-20

### 修复
- 收口清单的「下一轮继承」在本机状态文件被清空后仍会显示最近一次失败与修复动作（浏览器本地只读缓存），避免自升级重启后丢失上一轮失败上下文；收尾按钮禁用态补充悬浮说明，明确「有失败项不能收尾」。

## [2.33.84] - 2026-12-20

### 新增
- **本地验收失败项收口门禁**：自升级迭代结束前新增可追溯的本地验收收口清单，逐项确认「本地构建 / 单元测试 / 类型检查 / 静态检查 / 界面冒烟」；任何失败项都会阻止以 succeeded / done 收尾，界面禁用「确认收尾」并给出人话说明。任务中心「质检 / 证据」新增「收口清单」并列入口，左右分屏：左侧清单与「从验收报告生成」，右侧失败原因 / 修复动作编辑、下一轮继承与收尾控制；原有验收面板、失败证据、工具返回入口都保留不被覆盖。
- Rust 新增 `acceptance_gate` 模块与 `acceptance_checklist_load / save / update / from_report / finish / acceptance_inheritance_prompt` 命令（长命令 `async + spawn_blocking`）：清单与最近一次失败 + 修复动作只落盘在应用数据目录 `self-upgrade/acceptance-gate.json`，不写用户项目文件、不联网、不上传；收尾门禁接入 `finish_upgrade`，有失败项直接拒绝。自升级实现提示词新增硬性收口规则并自动注入上一轮失败与修复动作，失败待办回填时也保留 `lastError` 作为下一轮上下文。
- 新增 Rust 单测覆盖空清单 / 失败清单拦截、整份状态落盘与用户文件不误删、报告导入、去重截断与继承提示词；UI 冒烟断言覆盖任务中心收口清单入口、`vt-page-head + vt-page-body.vt-stack` 左右分屏、失败项高亮、修复动作继承、复制继承提示词、从报告生成与失败阻止收尾。

### 修复
- 「本地验收未通过：1 项」不再只停在提示层：现在有可填写修复动作的清单与后端收尾门禁，避免带失败项结束迭代；最近一次失败与修复动作可继承到下一轮自升级，全程只在本机执行。
- 修复收尾命令在 `spawn_blocking` 线程读取 `thread_local` 项目路径可能为空的问题：主线程先取快照再传入工作线程。

## [2.33.82] - 2026-12-20

### 新增
-

### 修复
-

## [2.33.81] - 2026-12-20

### 新增
- **自升级规则同步收拢工具箱**：本地自升级实现提示词新增硬性规则：工具箱首页只保留功能性入口；闸门 / 质检 / 验收 / 证据 / 产物清单 / 任务进度禁止再生成工具卡片，必须收进对应工具或任务中心「质检 / 证据」；新增工具卡片必须使用精细 SVG 插画。
- **工具箱只保留功能入口**：工具库收拢为短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探 5 个功能工具；角色 / 动作 / 动捕 / 导入等闸门与验收证据、产物清单、任务进度不再占据工具箱首页。闸门作为补充质检入口放进对应工具页，验收 / 证据 / 产物 / 任务进度统一放进任务中心新增「质检 / 证据」子页。卡片图标恢复为一致的精细插画风格，去掉后续新增工具的简陋占位图标。

### 修复
- 任务中心新增质检子页后，任务列表 / 验收证据并列区与工具返回路径保持独立，不再互相覆盖；配套更新 UI 冒烟断言，覆盖工具箱 5 卡、任务中心 4 个质检入口与闸门从工具内进入的回归路径。

## [2.33.80] - 2026-12-20

### 新增
- **嗅探结果生成项目内技能配方**：技能 / 工具嗅探报告与自升级嗅探候选现在能转成可预览的项目级 hooks 与 CLAUDE.md 片段。每张候选卡片展示适配的新建 / 导入 / 对话 / 原型 / UI / 验收 / 工具流程阶段以及「本地可落地」标记；一键预览将要写入的 `.claude/settings.json` hook 片段或 `.forge/CLAUDE.md` 方法说明，应用前弹窗逐行查看差异与目标路径。应用只写当前项目，自动备份原文件，出错自动回滚；不执行技能安装命令、不上传任何内容。嗅探工具页保留原报告 / 历史与本地配方区，新增并列预览侧栏，各自滚动，返回工具库入口保留。
- Rust 在 `hook_recipes` 中新增嗅探元数据 → 配方渲染器：阶段 / 标签映射、本地落地校验、JSON 合法性校验、项目内相对路径白名单、CLAUDE.md 片段差异预览、备份写入与回滚辅助；新增 `hook_recipes_from_sniff` 命令（`async + spawn_blocking`）。新增单测覆盖 hook JSON 合法性、阶段映射、路径越界拒绝、备份与回滚、非法元数据拒绝；UI 冒烟断言覆盖阶段标签 / 可落地标记、差异预览弹窗、确认焦点、应用参数透传、回滚与原有报告 / 配方区保留。

### 修复
- 嗅探到的技能 / 工具不再只能手工摘抄到配方草稿：可落地项现在给出明确的本地阶段与写入内容预览，避免误装外部技能或误写项目外目录。

## [2.33.79] - 2026-12-20

### 新增
- **短视频静音检测与时间轴粗剪**：短视频工具页加入本地 ffmpeg 静音检测与可编辑保留时间轴。静音阈值、最短静音时长与保留边距均可调；时间轴高亮静音段，可逐段切换保留 / 剪除，待剪片段列表实时预览，每次编辑都记录一步撤销。支持导入本机 SRT / VTT 字幕或已有 transcript.json 转写结果，导入后可在原字幕面板校对，并与粗剪共用同一时间轴。导出可选：重编码粗剪视频、ffmpeg concat 清单，或按新时间轴平移后的 SRT / VTT 字幕文件；全程只在本机执行，不调用付费 API，不修改或删除源文件；原导出历史与解析窗口保持左右分屏并列可见，返回工具库入口保留。
- Rust 新增 `parse_vtt` / `format_vtt` / `cues_from_transcript_json` / `import_subtitle_file` / `build_concat_manifest` / `export_cut_bundle` 与 `video_import_subtitle` / `video_export_cut_bundle` 命令（`async + spawn_blocking`）；静音检测与两类导出接入任务中心分阶段进度。新增单测覆盖 VTT 解析与平移、转写 JSON 导入、concat 清单生成与保留边距夹取；UI 冒烟断言覆盖边距参数透传、片段列表、撤销、字幕导入与清单 / 平移字幕导出。

### 修复
- 静音检测不再把 120ms 保留边距写死，用户可按素材调整，避免吞字或剪除过少。

## [2.33.78] - 2026-12-20

### 新增
- **项目新建 / 导入就绪检查与环境自检**：新建或导入项目成功后自动跑一次纯本地检查，按「Claude CLI 可执行、项目目录可写、必要配置文件存在、工具依赖可用」四项给出通过 / 留意 / 未就绪结论。结果作为并列状态条挂在主视图上方，不阻断项目创建、不覆盖原型 / UI / 历史等原有主视图；清单详情左右分屏，左侧四项检查各带本地修复指引与重试动作，右侧展示导入时可复用的质检 / 验收数据，支持一键去设置安装 CLI 与复制本机诊断。
- Rust 新增 `project_readiness` 模块与 `check_project_readiness` 命令（`async + spawn_blocking`）：CLI 检查 PATH / 常见安装目录及 `--version` 退出码（识别装了却跑不起来的占位脚本）；目录可写只在 `.forge/` 下写真探针并立即清理，不 chmod、不删用户文件；导入时识别 `.forge/import-preflight.*`、`.forge/verify/latest.json` 与需求 / 验收卡等数据，只回相对路径，不上传令牌。
- 新增 Rust 单测覆盖 CLI 缺失、CLI 存在但不可执行、目录不可写、损坏元数据、可复用产物识别与诊断文本；UI 冒烟断言覆盖新建 / 导入后的就绪清单、四项状态、未就绪修复指引、重新检查及主视图保留。

### 修复
- 提前发现 CLI 不可用、目录无写权限、元数据缺失等前置问题，避免用户走到对话 / 原型阶段才失败；错误信息统一说明「哪里错了 + 下一步怎么做」。

## [2.33.77] - 2026-12-20

### 新增
- **工具任务统一进度与取消回执中心**：短视频、Blender、Sculta、UP 主、嗅探工具的任务汇聚到独立任务页，统一显示 jobId、阶段、百分比、耗时、输出目录和状态筛选；左侧任务卡片与右侧回执 / 日志并列且各自滚动，保留工具库返回入口和原任务中心入口。（`jobs.rs` 统一事件信封 `tool://job`、任务注册表 / 取消令牌 / 本地日志钩子；`tool_job_events / tool_job_cancel / tool_job_diagnostic / tool_job_log / tool_job_open_dir / tool_job_open_log_dir` 命令；长命令均保持 `async + spawn_blocking`；输出目录只记录路径，不删任何已产生文件）
- **明确取消回执与可重试收尾**：取消会如实说明是否新取消、结束了几个后台进程、部分产物是否保留；重复取消幂等且不谎报进程数。完成 / 失败 / 已取消任务支持打开输出目录、复制脱敏诊断摘要、查看本地日志和一键重试；重试参数随统一事件信封传递，不需要回查旧任务列表。
- **统一进度事件与日志脱敏**：所有工具任务的 started / progress / cancelled / exited / failed 通过同一信封广播并写本机 `tool-jobs/<jobId>.log`；日志与诊断摘要复制前统一脱敏令牌、Cookie、Bearer 串与用户目录，界面文本统一转义，iframe 预览继续只用 sandbox、不加 `allow-same-origin`。
- 新增 Rust 单测覆盖事件契约（含重试参数）、取消回执幂等、日志脱敏与读取上限；UI 冒烟断言覆盖 `vt-page-head + vt-page-body.vt-stack`、左右独立滚动、jobId / 阶段 / 百分比 / 输出目录、取消回执、脱敏诊断、本地日志、输出目录与返回入口。

### 修复
- 取消任务不再把「重复取消」当成失败弹错，也不会在取消后把底层退出事件误报成任务失败；统一事件不再重复发两遍，进度能实时进入工具任务卡片。

## [2.33.76] - 2026-12-20

### 新增
- **本地验收失败项可定位可重试**：把“本地验收未通过：1 项”升级为结构化失败清单，直接看到失败项、原因和修复动作。（验收面板逐项展示构建、测试、静态检查、资源、技能配方契约等检查结果与耗时；点击失败项可查看执行命令、退出码、stderr 尾部、相关文件路径和修复建议；支持单项重试与全部重跑，自升级前的门禁复用同一份验收报告）
- **e.state 空值崩溃防护与恢复入口**：为窗口/JS 高频的 null is not an object (evaluating 'e.state') 增加统一状态哨兵、错误边界与一键恢复，避免白屏并保留现场日志。（全局状态读取改为安全选择器，检测到 null/undefined 状态时展示可读恢复卡片而不是直接崩溃；恢复卡片提供重试、回到上一可用项目快照、复制本地诊断信息三个本地操作；错误记录只写入本机 bug 收集，附带触发页面、任务阶段和状态路径，便于下一次自升级定位）
- **本地任务单飞锁与可恢复重启**：修复“重新启动失败：自升级任务正在运行，请稍候”与“已停止当前任务”冲突，把任务状态改成可查询、可排队、可安全接管的本地状态机。（启动前展示任务占用来源（自升级/验收/工具任务）和当前阶段；重复启动进入队列或明确拒绝并给出原因，不再只弹模糊提示；进程退出或锁文件过期后自动清理，支持从中断点继续）
- **项目导入前边界预检报告**：在新建/导入流程前本地扫描冲突文件、缺失依赖、超大文件与路径风险，给出可勾选的处理清单后再执行导入。（导入前输出冲突文件、依赖缺失、体积异常、隐藏/系统文件四类检查结果；大文件与二进制资源列出体积和跳过建议，避免复制或索引阶段卡死；预检结果保存在本地项目笔记，供对话能力直接引用）
- **Blender 动捕导入质量门禁**：在 Blender 工具流程中把“导入 → 重定向 → 清理 → 烘焙 → 导出”接入本地质量门禁与动作状态检查报告。（一键检查 BVH/FBX 动作曲线抖动、异常关键帧、骨骼映射缺失和根位移漂移；生成通过/警告/失败分级报告，失败项可直接定位到帧号与骨骼；把检查脚本作为本地技能模板供对话能力调用，回答“怎么清理曲线/烘焙动作”时给出同一套步骤）
- **空状态崩溃保护与恢复卡片**：修复高频 e.state 为 null 导致的窗口/JS 崩溃，统一状态读取容错并给出可重试恢复入口。（检测到状态对象为空时不再白屏，自动回退到安全空状态；错误卡片展示失败阶段、可复制诊断信息和“重载/回到项目/重试上一步”入口；开发态在控制台保留原始堆栈，发布态只展示可读原因）
- **自升级任务锁与验收恢复状态机**：修复“自升级任务正在运行”锁冲突和验收失败后状态不清的问题，让本地自升级可排队、取消、重试。（自升级按钮按 idle/running/validating/failed 状态禁用或切换文案，不再重复启动；锁被占用时显示持有任务、启动时间和等待/取消操作，过期锁可本地清理；本地验收失败项可展开原因并一键重试当前步骤，不再只给模糊失败提示）
- **项目导入本地预检报告**：在项目导入前扫描冲突文件、大目录和缺失依赖，生成可读预检报告后再确认导入。（导入弹窗展示风险等级：覆盖冲突、超大文件、缺失 package.json/Cargo.toml、异常路径；用户可勾选仅导入安全项或取消，保留原目录不被修改；预检结果可复制为本地诊断文本，便于后续修复）
- **短视频转写结果章节化导出**：基于已有短视频解析结果，在本地生成时间戳目录、金句卡片和 SRT/Markdown 导出，不新增解析链路。（解析结果页新增“章节目录”标签，按时间段落展示摘要和关键点；导出 SRT、Markdown 纪要、金句卡片三种格式；导出前可裁剪时间范围和选择简体/双语字幕样式）
- **UI 空状态护栏与恢复卡片**：针对高频 e.state 空引用崩溃，统一状态安全读取、局部降级与本地恢复入口，避免白屏和无效报错。（所有 UI 视图状态读取走 safeState/safeGet，null 时回落默认视图而不是直接抛错；崩溃时展示本地恢复卡片：重载当前视图、回到项目列表、查看错误摘要；错误摘要写入本地 bug 收集器，附带触发视图名、状态键和最近一次操作，便于下一轮自升级定位）
- **自升级任务状态机与验收失败明细**：把自升级的互斥锁、重试和验收结果结构化为本地状态机与可读报告，替代「请稍候」式字符串提示。（同一时刻只允许一个自升级任务，重复启动显示排队、取消或查看进度，不直接失败；任务异常取消或崩溃后自动释放锁，支持安全重试未完成项；本地验收失败按项展示期望、实际、产物路径和失败原因，供对话能力直接引用修复）
- **项目导入前本地预检清单**：在新建/导入前加入只读预检，提前发现冲突文件、缺失依赖、超大文件与异常路径。（导入前扫描目标目录：冲突文件、缺失 manifest/依赖、超大文件、隐藏目录、异常路径；结果按阻断/警告/提示分级，并给出本地修复建议而不是笼统失败；支持「仅预检不导入」，报告保存在项目本地供后续对话引用）
- **转写结果章节化与金句导出**：把短视频/UP 主解析得到的转写文本二次结构化为时间戳章节、字幕片段和金句卡片并本地导出。（自动生成时间戳章节、字幕片段和金句候选，支持人工编辑标题与时间点；一键导出 Markdown/SRT/CSV，全部写本地文件，不依赖付费 API Key；短视频与 UP 主解析复用同一套结构化输出，避免两套导出逻辑）
- **BVH/动捕导入质量门禁**：在 Blender/Sculta 流程中加入本地动捕体检与导出前质量门禁，先报告风险再决定是否清理曲线。（导入 BVH 后检测异常跳变、脚滑、尺度突变、空动作并生成风险报告；一键生成清理脚本预览（曲线滤波/关键帧抽稀），用户确认后才执行；导出前质量报告随本地产物保存，失败项可在对话能力中继续追问）
- **全局状态防护与崩溃恢复卡片**：修复高频 e.state 为 null 导致的白屏崩溃，提供本地恢复入口与错误摘要。（空状态/半初始化状态不再直接抛错，页面显示可操作的恢复卡片；恢复卡片提供「重载视图 / 回到项目列表 / 查看本地错误摘要」三个入口；错误摘要记录发生位置、上次正常视图和本地日志片段，不上传任何内容）
- **自升级任务状态机与验收明细**：把自升级从简单锁提示升级为本地状态机，并让验收失败可定位、可重试、可取消。（自升级面板显示 queued/running/accepting/failed/cancelled 本地状态与进度；重复启动时不再只提示「请稍候」，而是展示当前任务、预计阶段与「查看运行摘要」入口；验收失败拆成期望/实际/产物路径明细，支持「重试失败项 / 取消任务 / 打开本地摘要」；本地锁带 TTL 与崩溃自愈，避免上次异常退出后一直占用自升级任务）
- **项目导入预检报告**：在新建/导入项目前增加本地预检，提前发现冲突文件、缺失依赖、异常路径与大文件。（导入前生成可读预检报告：冲突文件、缺失依赖、超大文件、非法路径、权限风险分类展示；用户可对冲突项选择「跳过 / 覆盖 / 重命名」而不中断整个导入流程；预检结果保存为项目内本地 JSON 报告，便于后续对话开发引用上下文）
- **短视频转写结构化导出包**：把短视频/UP 主解析后的转写文本整理成章节、字幕、金句和时间轴导出包。（从本地转写结果生成带时间戳的章节目录与可点击时间轴；导出 SRT/VTT 字幕、Markdown 章节摘要与「金句摘录」三个文件；支持按主题或语义密度调整章节粒度，结果仅写入本地项目目录）
- **Blender 动捕质量闸门**：在 Blender/Sculta 动捕导入与导出前增加本地动画质量检查与一键清理建议。（导入 BVH/FBX 后显示曲线密度、跳跃帧、脚部滑移和异常旋转的本地检查报告；提供「应用推荐清理 / 仅查看问题 / 重新导入」三种处理路径；导出前生成 pass/fail 质量卡片，失败项定位到具体骨骼与帧范围）
- **全局空状态护栏与崩溃恢复卡片**：修复高频 e.state 为空导致的渲染崩溃，并提供本地恢复入口。（全局 safeState 读取与渲染兜底，避免 null 对象继续向下访问；统一错误/未处理 Promise 监听，弹出恢复卡片：重载视图、回到项目列表、查看本地错误摘要；恢复动作仅操作本地状态与本地 bug 日志，不上传任何内容）
- **自升级任务互斥状态机与陈旧锁恢复**：修复自升级重复启动提示与卡死风险，用本地状态机管理启动、验收、失败和取消。（设置页明确展示 idle/running/verifying/succeeded/failed 状态与当前阶段；重复启动改为排队或明确拒绝并展示原因，不再只弹模糊提示；本地锁文件含 PID 与心跳，陈旧锁可自动识别并清理；支持取消本地任务并保留失败摘要供下一次重试）
- **本地验收失败证据包**：把验收失败从一句提示升级为期望/实际/产物路径明细，便于本地迭代修复。（失败项展示期望结果、实际结果、相关产物路径与时间戳；一键复制本地修复上下文到剪贴板，不发外网请求；同一项目内保存失败历史，支持与下一次验收结果对比）
- **短视频/UP 主转写导出质检**：在章节、字幕、金句导出前加入本地结构质检与常见格式自修复。（转写 JSON 结构校验：时间戳缺失、说话人异常、重复片段、空文本；导出前展示问题清单，并预览章节/字幕/金句最终包；一键修复常见格式问题后重新本地导出，不覆盖原始转写文件）
- **Blender 动作导入质量闸门**：为 BVH/GLB 动作导入增加本地体检、清理预览与导出前拦截。（导入前检查骨骼命名一致性、帧率、根节点位移、异常跳跃与空帧；在 Blender/Sculta 工具面板展示可预览的清理建议；导出前质量门禁失败时阻止覆盖原文件，并给出具体修复项）
- **修复高频 e.state 空值崩溃**：为所有读取 e.state 的渲染/事件回调加空值保护与全局错误边界，消除 4 次记录的 null is not an object 崩溃（状态未就绪时显示占位/骨架而非抛错；异常自动降级并记录本地结构化日志，不阻断主界面；开发态在控制台打印具体调用栈便于定位）
- **自升级任务互斥状态机与陈旧锁回收**：用单一权威状态 + 心跳锁替代现有重复启动判断，消除“重新启动失败：自升级任务正在运行，请稍候”并支持安全取消/重试（重复点击启动直接提示当前进度而非报错；进程退出/超时后自动识别陈旧锁并释放；取消后立即清理状态，允许重新启动）
- **验收失败明细化（期望/实际/产物路径）**：把“本地验收未通过：1 项 / 自动验收：1 项失败”拆成可定位的逐条清单，替代单一聚合提示（每条失败展示验收项、期望值、实际值、产物路径；支持一键跳转到对应产物或日志；保留“一键发给 Claude 修复”但携带失败明细上下文）
- **本地产物一致性清单与质检**：为 Blender 渲染、Sculta 工坊与短视频导出生成统一本地清单（路径/尺寸/哈希）并做一致性自检，替代零散人工核对（产物导出后自动生成 manifest.json（文件名、大小、分辨率/时长、哈希）；质检面板列出缺失/损坏/规格不一致的产物并定位；全部本地计算，不上传、不依赖任何 Key）
- **全局错误恢复动作面板**：在错误提示上提供优先级明确的恢复动作（重试 / 重载视图 / 回到项目列表 / 查看摘要），而非仅显示错误文案（按错误类型推荐首要动作，如状态错乱优先“重载视图”；window-error / js-error 也进入统一恢复入口；动作执行后保留错误摘要供回溯）

## [2.33.75] - 2026-12-19

### 新增
-

### 修复
-

## [2.33.74] - 2026-12-20

### 新增
- **本地验收失败项可定位可重试**：「本地验收未通过：1 项」升级为结构化检查清单与独立验收面板（工具库入口 / 对话验收卡「打开检查面板」）。面板逐项显示构建、测试、类型检查、静态检查、资源与技能配方契约等检查的状态、耗时、命令与退出码；点击任一失败项展开执行命令、stderr 尾部、相关文件路径与修复建议；支持单项重试与全部重跑。自升级前门禁复用同一份验收报告，不再只留一句聚合提示。
- 新增 `acceptance_report` 模块与 `run_local_acceptance` / `retry_acceptance_item` / `acceptance_report` / `acceptance_gate_from_report` 本机命令（长命令 `async + spawn_blocking`），逐项广播 `acceptance:progress`，完成后广播 `acceptance:result`；报告落盘在 `.forge/verify/acceptance.json`（应用产物，不删用户文件），失败详情含 stderr 尾部、路径定位与修复建议；资源与技能配方契约检查本机静态执行，不联网。
- 新增 Rust 单测覆盖单项失败序列化 / 报告往返 / 重试子集 / 诊断提取 / 门禁消息；UI 冒烟断言覆盖左右分屏布局、失败项详情、单项与全部重试、进度事件、主视图与返回入口保留。

### 修复
- 验收失败不再只报「1 项」：命令、退出码、stderr 尾部和相关文件一次展开，用户可只重跑失败项，不用整套重来。

## [2.33.73] - 2026-12-19

### 新增
- **新建 / 导入项目就绪检查与环境自检**：项目创建或导入成功后自动做一次纯本地就绪检查，按「Claude CLI 可执行、项目目录可写、必要配置文件存在、工具依赖可用」四项给出通过 / 留意 / 未就绪结论。结果挂在并列状态条并支持查看详情、重新检查、一键去设置安装 CLI 与复制本机诊断；检查失败只标注「未就绪」，不阻断项目创建、不覆盖原型 / UI / 历史等主视图。
- Rust 新增 `project_readiness` 模块与 `check_project_readiness` 本机命令（`async + spawn_blocking`）：CLI 同时检查 PATH / 常见安装目录与 `--version` 退出码（识别装了却跑不起来的占位脚本）；目录可写用 `.forge/` 下的临时探针真写真清理，失败只给人话修复指引、绝不 chmod 或删用户文件；导入时识别 `.forge/import-preflight.*`、`.forge/verify/latest.json`、需求 / 验收卡等可复用质检数据，只回相对路径。
- 新增 Rust 单测覆盖 CLI 缺失、CLI 存在但不可执行、目录不可写、损坏元数据、可复用产物识别与诊断文本；UI 冒烟断言覆盖新建 / 导入成功后的就绪清单、四项状态、未就绪修复指引、重新检查与布局不挤掉原主视图。

### 修复
- 提前发现 CLI 不可用、目录无写权限、元数据缺失等前置问题，避免用户走到对话 / 原型阶段才失败；错误信息统一说明「哪里错了 + 下一步怎么做」。

## [2.33.72] - 2026-12-19

### 新增
- **三类空值场景骨架屏与切项目竞态守卫**：`safeReadState` 统一读取 P / U / 工具页 `st` 等持有的 `.state`，空值回落到可渲染默认值并记录状态路径；新增 `statePlaceholderHtml` / `showStatePlaceholder`，在状态未初始化、异步加载中、切项目竞态三种场景显示骨架提示而非空白页或 `e.state` 空引用。原型 / UI 异步状态读取携带项目世代 `projectEpoch`，切项目后旧回调自动跳过，避免把旧状态写进新项目。
- Rust 新增 `state_guard::check_epoch` 纯逻辑与 `check_ui_state_epoch` 本机命令（`async + spawn_blocking`），把「回调世代 / 当前世代 / 状态路径」写成结构化日志；前端 `isStaleEpoch` 调用同一份判断，竞态时给骨架屏并写本机诊断（不上传、不删用户文件）。
- 新增 `tests/state-placeholder.test.js` 与 UI 冒烟断言覆盖未初始化 / 异步加载中 / 切项目竞态三条路径，验证骨架文本转义、恢复卡片不被覆盖、结构化世代日志落桩；新增骨架屏样式（深色 / 浅色主题共用既有变量，尊重减少动态效果偏好）。

### 修复
- 处理本地 bug 记录中 4 次 `null is not an object (evaluating 'e.state')` 崩溃的高频路径：Bootstrap 未完成时异步回调直接读 `.state`、切项目竞态回写旧状态、空 payload 事件回调。现在统一走可选链 + 默认值 + 骨架屏；异常自动降级并记录本机结构化日志，不阻断主界面，开发态控制台仍保留具体调用栈便于定位。

## [2.33.71] - 2026-12-19

### 新增
- **自升级互斥状态机补齐权威任务槽位**：新增 `upgrade_task_state` / `acquire_upgrade_lock` / `release_stale_lock` 权威回执，统一任务状态 + 心跳锁视图；重复启动明确返回「运行中 / 已排队」和当前进度，不再抛「重新启动失败：自升级任务正在运行，请稍候」。进程强杀 / 心跳超时后自动识别陈旧锁并回收，取消后立即清空任务槽位，允许重新发起。
- 自升级按钮改为状态驱动三态（可启动 / 运行中进度 / 完成可重试），设置页与任务中心展示同一份权威状态；失败摘要与验收证据保留在并列侧栏，原主视图、历史与返回入口不被覆盖。

### 修复
- 解决重复启动报错、取消后仍显示占用、强杀后锁长期残留导致无法重启的问题；新增 Rust 单测与 UI 冒烟断言覆盖并发启动、陈旧锁回收、取消后重启三条路径。

## [2.33.70] - 2026-12-20

### 新增
- **验收失败明细化（期望 / 实际 / 产物路径）**：对话验收卡片把「本地验收未通过：1 项 / 自动验收：1 项失败」拆成逐条失败清单卡片，每条单独展示验收项、期望值、实际值、值来源、产物路径与失败原因；产物与本机日志均可一键跳转打开，失败项可复制结构化明细、单独发给 Claude 修复或重跑。1 项 / 多项失败均完整展开，原有聚类诊断、失败历史、忽略规则、门禁与返回入口全部保留。
- 新增 `acceptance_failure_details` 本机只读命令（`async + spawn_blocking`）与 `acceptance_evidence::FailureDetail` 结构化模型：从验收报告 / 失败快照逐项提取期望 / 实际 / 产物路径 / 一次性修复上下文 ID，绝对路径只保留文件名脱敏；修复提示词（Rust `collect_fix_context` 与前端兜底）都携带逐项明细而非只写「1 项失败」。
- 新增 Rust 单测（单项 / 多项失败、报告往返、绝对路径脱敏、快照截图与上下文 ID）和 UI 冒烟断言（逐条卡片字段、产物 / 日志跳转、单项复制、原内容不被覆盖、布局不挤掉历史与门禁）。

### 修复
- 自动验收失败的 Toast 与完成通知不再只报聚合数字，直接指向已展开的逐条失败清单。

## [2.33.69] - 2026-12-19

### 新增
- **本地产物一致性清单与质检**：工具库新增「产物清单」独立页面，为 Blender 渲染、Sculta 工坊、短视频导出的本地产物生成统一 `manifest.json`（文件名 / 大小 / 分辨率 / 时长 / SHA-256 / 相对路径），并做一致性自检。质检面板列出缺失、损坏、规格不一致的具体产物与定位提示，新增未记录文件只提示不判错，全部本机计算，不上传、不依赖任何 Key。
- Rust 新增 `artifact_manifest` 模块与 `artifact_manifest` / `verify_artifacts` 两个 `async + spawn_blocking` 命令：纯 Rust 流式 SHA-256（不新增依赖），本地解析 PNG/JPEG/WebP 尺寸、MP4/MOV/WAV 时长；清单只覆盖 Forge 自己生成的 `manifest.json`，遇到用户手写文件明确拒绝；清单路径越界校验防止读取项目外文件。前端沿用 `vt-page-head + vt-page-body.vt-stack` 与左右分屏（左侧清单与问题表格、右侧目录与操作），原有工具库与返回入口保留。
- 新增 Rust 单测（SHA-256 标准向量、跨块流式哈希、图片 / 音频规格解析、临时样例文件的哈希与缺失检测、用户清单保护与越界路径拒绝）和 UI 冒烟断言（入口卡片、分屏布局、三类问题徽标与摘要、参数透传、返回入口、截图）。

### 修复
- 目录里新增但未记入清单的文件不再被错误计入产物数量，避免误判为丢失。

## [2.33.68] - 2026-12-19

### 新增
- **全局错误恢复动作面板**：错误提示不再只有文案，而是按错误类型给出优先级明确的恢复动作。状态错乱（null state / `e.state` 空引用）首选「重载视图」，自升级冲突首选「重试失败步骤」，本地验收失败首选「查看错误摘要」；`window-error` / `js-error` / `unhandledrejection` 也进入同一恢复入口。面板作为并列侧栏 / 浮动卡片展示，不覆盖原主视图、报告、历史与返回入口，窄屏自动换行、各自滚动。
- 动作执行后错误摘要持续保留：界面出现「已执行 … · 错误摘要仍保留」回溯条，本机诊断再记一条 `recovery:action-kept-summary`，可按项目查询历史；所有恢复动作只操作本机内存状态与本地诊断日志，不上传、不删用户文件，按钮文案说明「点了会发生什么」。
- Rust 新增 `recovery_actions` 纯逻辑模块与 `resolve_recovery_actions` 命令（`async + spawn_blocking`），错误类型 / 动作优先级 / 人话原因在后端统一定义；IPC 不可用时前端用同一套只读兜底映射，面板始终可渲染。新增 `tests/recovery-actions.test.js`、Rust 单测与 UI 冒烟断言覆盖 null state / 升级冲突 / 验收失败三类优先级、window-error 与 js-error 统一入口、摘要保留与布局不覆盖原内容。

### 修复
- 修复全局错误只有一句 Toast、用户不知道「先点哪个」的问题：三类高频错误的首要动作现在按类型区分，恢复面板与原有三个入口并列保留，发布态仍不展示原始堆栈。
## [2.33.67] - 2026-12-19

### 新增
- **全局空状态护栏与崩溃恢复卡片**：`safeState` / `safeGet` / `safeAssign` / `readEventState` / `normalizeState` / `withStateGuard` 统一兜底 `e.state` 空值；`window.error` / `unhandledrejection` / 渲染边界统一走恢复卡片，提供「重载视图 / 回到项目列表 / 查看本地错误摘要」三个并列入口，现场摘要含发生位置、状态路径、上次正常视图、连续失败次数与本机日志片段。
- 恢复动作只操作本机内存状态与 `diagnostics/errors.jsonl` 本地 bug 日志，新增 `record_ui_error_event` / `list_ui_error_events` / `validate_state_snapshot` 只读本机命令（`async + spawn_blocking`），不上传任何内容、不删除用户文件；发布态只展示人话原因，不展示原始堆栈。
- 新增 `tests/state-guard.test.js`、`tests/ui-state-guard.test.js` 与 UI 冒烟断言覆盖 null state、半初始化状态、连续崩溃、三类恢复动作与全局错误兜底；恢复卡片与摘要作为并列面板展示，不覆盖原有主视图和返回入口。

### 修复
- 高频 `null is not an object (evaluating 'e.state')` 不再直接白屏：热更新 / 异步回调 / 事件 payload 为空时自动回落到可渲染对象；恢复卡片自身带二次兜底，反复空值崩溃仍可恢复。
- 摘要面板打开期间三个恢复入口保持可见，窄屏自动换行、卡片自身滚动，不挤掉原页面内容。

## [2.33.66] - 2026-12-20

### 新增
- **自升级任务互斥状态机与陈旧锁恢复**：对外状态收敛为 `idle / running / verifying / succeeded / failed`，任务中心统一状态栏与设置页同时展示当前状态和阶段；重复启动返回明确的 `busy_queued` 回执（排队 / 查看进度 / 取消任务），不再只弹「自升级任务正在运行，请稍候」。
- 本地锁文件统一记录 PID、心跳与阶段；心跳超时、时钟回拨或 PID 已退出时自动判定为陈旧锁，可通过「清理陈旧锁」只释放应用数据目录里自己的锁文件，不碰用户项目文件。取消任务后保留失败摘要，下一次可直接重试失败项。
- 新增 `cleanup_upgrade_lock` / `begin_upgrade_verification` / `finish_upgrade` 三个本机命令并注册到 Tauri；`tests/upgrade_lifecycle.rs`、Rust 单测与 UI 冒烟覆盖五态归一、重复启动、陈旧锁、取消与失败重试、设置页状态/失败摘要展示。

### 修复
- 设置页自升级锁状态不再沿用旧重启锁的 `released` 文案；完成 / 失败 / 取消统一按五态显示，并补齐当前阶段与失败原因，避免看到模糊提示后无法判断下一步。

## [2.33.65] - 2026-12-19

### 新增
- **本地验收失败证据包**：验收失败从一句提示升级为可定位的证据明细。每条失败展示期望结果、实际结果、相关产物路径（文件 / 行号 / 截图）与时间戳，并可一键复制本地修复上下文到剪贴板；复制全链路不发外网请求，日志先脱敏。
- 按项目保存失败历史到 `.forge/verify/history/`（应用产物，最多 30 条），工具库新增「验收失败证据」页：左侧历史列表、右侧选中报告与证据明细，两侧独立滚动；可与下一次验收结果对比「已修复 / 仍失败 / 新增失败」。原对话验收卡片、报告与返回入口保持不变。
- 新增 `acceptance_evidence` 模块与 `acceptance_failure_evidence` / `acceptance_failure_history` / `acceptance_failure_compare` 三个 `async + spawn_blocking` 只读命令；新增 `tests/acceptance_evidence.test.js`、Rust 单测与 UI 冒烟断言覆盖证据字段、剪贴板内容、历史对比与布局入口。

### 修复
- 验收失败提示不再只有「1 项失败」：旧失败快照缺失期望 / 实际字段时也会从输出和上下文回填，产物路径只列相对路径或文件名，避免把用户目录原文塞进提示词。

## [2.33.64] - 2026-12-19

### 新增
- **短视频 / UP 主转写导出质检**：结构化导出页新增并列「导出前质检」Tab，导出章节、字幕、金句前先检查时间戳缺失、说话人异常、重复片段与空文本，列出逐条问题（严重度、定位、修复建议）与四项检查汇总，并独立预览章节 / 字幕 / 金句最终包。
- 新增 `transcript_qa` 模块与两个 `async + spawn_blocking` 命令：`video_transcript_qa_check`（只读项目内本地转写，输出结构化问题清单与最终包预览）、`video_transcript_qa_fix_export`（在内存中补齐缺失时间、顺延异常时间、跳过空文本与重复片段、规范化异常说话人后重新本地导出）。原始转写文件绝不改写或覆盖，导出目录仍限定在项目内且同名自动加 `-2`。
- 新增 `tests/transcript_qa.test.js` 与 Rust 单元测试覆盖时间戳缺失、重复片段、空文本、说话人异常、修复后导出、源文件不改、最终包预览与命令路径校验；UI 冒烟新增第四类问题清单、预览切换、一键修复参数透传及独立截图。左侧历史 / 报告、右侧质检输入与预览分屏独立滚动，原章节 / 结构化导出主视图与返回入口保持可见。

### 修复
- 质检面板作为并列 tab 接入，不覆盖原有章节目录、结构化导出包或历史列表。

## [2.33.63] - 2026-12-20

### 新增
- **Blender 动作导入质量闸门**：工具库新增「动作导入闸门」独立页面，把「选 BVH/GLB → 导入前体检 → 清理建议预览 → 导出前拦截」串成一条线。体检覆盖骨骼命名一致性（空名/重复/非法字符）、帧率（与目标偏差及常见帧率）、根节点位移（单帧幅度/累计漂移）、异常跳跃（骨骼+帧号定位）与空帧（连续静止占比）五项检查，每项给出状态、摘要、修复建议与异常样本表；「清理建议预览」只生成可读文本，不执行、不写文件；导出前门禁失败时 `blocked=true`，阻止覆盖原文件并列出具体修复项。页面沿用 `vt-page-head + vt-page-body.vt-stack`，左侧报告/预览/门禁与右侧工具左右分屏、各自滚动，原动捕质量闸门页与返回入口保持独立可见。
- Rust 新增 `motion_import_gate` 模块与四个 `async + spawn_blocking` 命令（`motion_import_gate_state` / `inspect` / `preview` / `export`）：纯 Rust 静态解析 BVH 与 GLB v2 二进制（JSON chunk + BIN chunk + accessor 读取动画采样器），不联网、不安装依赖、不执行用户文件里的脚本、不改写或删除用户文件；错误信息说人话，含「哪里错了 + 下一步做什么」。
- 新增 `tests/motion_gate.rs` 验收清单与单元测试覆盖帧率不一致、根位移越界定位、跳跃骨骼/帧号、空帧、重复/非法骨骼名、正常动作五项的通过、导出拦截不改写源文件与清理预览只读；UI 冒烟覆盖五项检查卡、异常样本、清理预览文本、导出 PASS/FAIL 卡片、参数透传、左右分屏与返回入口，并新增截图。

### 修复
- 侧栏工具库计数随新增工具同步为 9 个工具。

## [2.33.62] - 2026-12-19

### 新增
- **全局状态防护与崩溃恢复卡片**：`safeState` / `safeGet` / `safeAssign` 之外新增 `normalizeState` / `withStateGuard`，`null`、半初始化状态与空 payload 事件统一回落到可渲染对象；`window.onerror` / `unhandledrejection` 兜底不再直接解引用 `e.state`，连续空值崩溃也会显示恢复卡片而不是白屏。
- 恢复卡片收敛为三个并列入口：**重载视图 / 回到项目列表 / 查看本地错误摘要**。现场摘要包含发生位置、上次正常视图、状态路径、连续失败次数与本机日志片段；本机历史摘要通过 `list_ui_error_events` 只读查询，全部仅存本机诊断目录，不上传任何内容。
- 新增 `tests/ui-state-guard.test.js` 覆盖 null state、partial state、连续崩溃、异步回调失效与源码守卫调用；UI 冒烟新增半初始化归一、事件守卫、三入口、现场摘要、重载快照校验与连续空值崩溃断言。

### 修复
- 历史 `e.state` 空引用导致的白屏不再依赖单一重试入口：恢复面板作为并列区域展示，不覆盖原卡片信息；发布态只显示可读原因，不展示原始堆栈。
- 恢复事件与现场摘要同时写入本机 `diagnostics/errors.jsonl`，错误位置、上次正常视图与日志片段可供下次自升级本地定位，不修改 / 删除用户文件。

## [2.33.61] - 2026-12-19

### 新增
- **自升级运行摘要与逐项恢复**：统一状态栏常驻「查看运行摘要」，排队时显示当前任务、阶段与「查看进度 / 取消任务 / 查看运行摘要」；验收失败明细可直接「重试失败项」或「复制修复上下文」。新增 `upgrade_run_summary` 命令，按项给出期望 / 实际 / 产物路径（`artifactPath`）/ 失败原因，左侧主视图与右侧验收证据并列保留，摘要面板只读本机状态、可关闭。
- 新增结构化摘要字段与回归测试：`FailureDetail.artifact_path` 供对话修复上下文与本地摘要共用；`tests/upgrade_lifecycle.rs` 记录状态机 / TTL / 失败重试验收清单，UI 冒烟覆盖摘要入口、逐项重试、排队回执无「请稍候」及分屏不被覆盖。

### 修复
- 验收失败重试入口不再只在证据卡里：失败明细每行直接可重试指定失败项，已通过步骤保留；摘要打开期间原任务中心与验收报告保持独立可见。

## [2.33.60] - 2026-12-19

### 新增
- **项目导入预检报告 · 逐项冲突决策**：新建 / 导入项目前的本地预检现在会生成可读报告，按「冲突文件 / 缺失依赖 / 超大文件 / 非法路径 / 权限风险」分类展示，并用阻断 / 警告 / 提示三级统计。用户可对每一个冲突文件单独选择「跳过 / 覆盖 / 重命名」，不再因为一个冲突中断整个导入流程；选择重命名时导入写入的版本另存到 `.forge/import-rename/`，原名内容保留，同名自动加序号，绝不覆盖或删除已有文件。未提交决策的冲突一律按跳过处理，服务端会二次校验，杜绝静默覆盖。
- 预检结果同时保存为 `.forge/import-preflight.md`（人话报告）与 `.forge/import-preflight.json`（结构化报告，含逐项决策），后续对话开发可直接引用；新增 `save_preflight_json` / `get_preflight_json` 两个 `async + spawn_blocking` 命令，`import_project` 接收并强制执行 `conflictDecisions`。
- 新增 Rust 单测覆盖冲突文件的三种决策、非法路径 / 动作拒绝、空目录与中文 / 空格路径、50MB 大文件阈值、JSON 报告往返；`tests/import_preflight.rs` 记录完整验收清单，UI 冒烟覆盖决策 UI、重置、JSON 落盘与参数透传。

### 修复
- 导入向导原有的预检报告、处理清单与 TAPD 绑定保持独立可见，冲突决策作为并列侧栏区块，两侧各自滚动，不挤掉原有内容。

## [2.33.59] - 2026-12-19

### 新增
- **短视频转写结构化导出包**：短视频解析工具页新增「结构化导出」Tab，读取本地 `transcript.json` 生成章节目录、可点击时间轴与金句摘录；支持按主题、语义密度、固定时长、字幕条数四种章节粒度，粒度滑杆实时调整并预览。一键导出 SRT 字幕、VTT 字幕、Markdown 章节摘要与金句摘录四个文件，只写项目目录（同名自动加 `-2`，绝不覆盖用户文件），全程本机完成、不联网、不需 API Key。
- Rust 新增 `transcript_pack` 模块与两个 `async + spawn_blocking` 命令（`video_transcript_pack_build` / `video_transcript_pack_export`）：兼容多种本地转写 JSON 形状，时间戳校验、乱序合并、坏片段剔除、主题 2-gram 重合度切章、语义密度突变切章与 SRT/VTT 格式化；路径经 `project_dir` 校验，有项目时只读写项目目录内文件。
- 单元测试覆盖时间戳单调性、SRT/VTT 格式、空转写、超长段落多章、主题/密度粒度、乱序去重、金句长度与四文件映射；UI 冒烟覆盖粒度滑杆、时间轴锚点、四格式导出参数透传、左右分屏与返回入口，并新增截图。

### 修复
- 导出目录输入框在窄列布局中被 flex 拉伸成多行的问题，改为固定高度单行输入，保持左右分屏两侧各自滚动。

## [2.33.58] - 2026-12-19

### 新增
- **Blender 动捕质量闸门**：工具库新增「动捕质量闸门」独立页面，把「导入 BVH/FBX → 本地质量报告 → 三种处理路径 → 导出前 pass/fail 卡片」串成一条线。导入后报告覆盖曲线密度、跳跃帧、脚部滑移、异常旋转四项检查，逐条给出骨骼名、帧号、通道、数值、阈值与修复建议；用户可选「应用推荐清理」（只写产物目录里的新文件，原动作不改写）、「仅查看问题」、「重新导入」。导出前门禁生成 PASS/FAIL 卡片，失败项直接定位到骨骼与帧范围并暂停导出。页面沿用 `vt-page-head + vt-page-body.vt-stack`，左侧报告与右侧工具左右分屏、各自滚动，原工具页与返回入口保持独立可见。
- Rust 新增 `motion_gate` 模块与五个 `async + spawn_blocking` 命令（`motion_gate_state` / `motion_gate_inspect` / `motion_gate_apply` / `motion_gate_export` / `motion_gate_summary`），随包 `scripts/blender_motion_gate.py` 用 python3 静态解析 BVH、借本机 Blender 后台读取 FBX/真实曲线；全程离线、不安装依赖、不删除用户文件，清理产物只写新目录，报告不覆盖同名文件。
- 单元测试覆盖正常动作、跳跃帧定位、空动作、三种处理路径与原文件不被改写；UI 冒烟覆盖四项检查卡、异常样本表、三种路径参数透传、导出前 PASS/FAIL 卡片、左右分屏与返回入口，并新增截图。

### 修复
- 工具页初始化不再用 `safeGet(st, null, ...)` 判断状态是否已加载（该写法恒为 truthy，导致 `loadState()` 从不执行、页面卡在「检查解析引擎…」）；改为直接检查 `st.state`，所有工具页状态均可正常加载。

## [2.33.57] - 2026-12-19

### 新增
- **UI 空状态护栏与恢复卡片**：所有视图状态读取统一收敛到 `safeState` / `safeGet` / `safeAssign`，`null`、缺失字段、异步回调失效时回落默认对象而不是抛 `e.state` 空引用；恢复卡片新增「查看错误摘要」并列面板，可按项目只读本机错误事件，不覆盖原恢复入口和诊断信息。
- **本机错误事件落盘与查询**：Rust `state_guard` 新增 `UiErrorEvent`，恢复卡片展示时及每个恢复入口（重试上一步 / 重载 / 回到项目 / 重试当前页面 / 快照恢复 / 复制诊断 / 查看摘要）都把触发视图、状态键、任务阶段与最近一次操作写入本机 `diagnostics/errors.jsonl`（无项目时写应用日志）；新增 `record_ui_error_event` / `list_ui_error_events` 命令，均走 `async + spawn_blocking`，只读查询不创建文件、不删除用户文件、不联网。
- **回归测试**：新增 `tests/ui-state-guard.test.js` 覆盖 null state、缺失字段、事件空 payload、异步回调失效与源码守卫调用；`scripts/ui_smoke.py` 覆盖恢复事件字段、摘要查询参数、并列面板不覆盖恢复入口与截图。

### 修复
- 原型 / UI 页、任务中心、自升级状态、工具页的异步状态回写不再直接把 `null` 塞进 `.state`，切项目或热更新后不会因旧容器状态失效把整页打白。

## [2.33.56] - 2026-12-19

### 新增
- **自升级任务状态机与验收失败明细**：新增本地 `upgrade_state` 统一视图，把重启锁、任务闸门、验收证据收束成单一状态（含结构化错误码）；同一时刻只允许一个自升级任务，重复启动返回「排队 / 取消 / 查看进度」回执而不是「请稍候」失败；异常取消或崩溃触发陈旧锁回收，失败项可安全重试已保留的通过项。验收失败明细按项展示期望值、实际值、产物路径与失败原因，可一键复制为对话修复上下文。
- Rust 新增 `upgrade_status` / `start_upgrade` / `retry_upgrade` / `cancel_upgrade` / `get_upgrade_status` / `get_upgrade_failures` 命令；`FailureDetail` 从验收输出提取断言期望 / 实际值、相关文件与截图 / 日志路径，供对话能力直接引用修复；所有任务入口复用本机单飞锁，不删除用户文件、不联网。
- 前端任务中心改为 `vt-page-head + vt-page-body.vt-stack`，主视图（待办 / 已办 / 失败&取消、日志）与验收证据 / 失败明细左右分屏、各自滚动，新增自升级状态栏与失败明细并列展示，不再覆盖原报告或返回入口。

### 修复
- 嗅探与日志重试遇到运行中任务不再直接抛「自升级任务正在运行，请稍候」：返回明确的任务 ID、阶段与排队 / 取消 / 查看进度提示。
- 错误边界「重试上一步」的状态条插入位置修正：不再因 `.rf-actions` 与挂载节点不一致抛 `insertBefore` 异常，重试回执与本机快照校验可正常完成。

## [2.33.55] - 2026-12-19

### 新增
- **项目导入前本地预检清单与「仅预检不导入」**：新建 / 导入前先只读扫描目标目录，检查覆盖冲突、缺失 manifest / 入口依赖、超大文件、隐藏 / 系统文件、符号链接与异常路径；结果按「阻断 / 警告 / 提示」三级展示，每项附本机修复建议与可勾选处理清单。用户可只生成报告不导入：报告保存在项目本地 `.forge/import-preflight.md`，后续对话可直接引用；勾选确认后才进入正式导入，报告页保留原识别结果与 TAPD 绑定，左右分屏各自滚动。
- Rust `import_preflight` 新增 `scan_import_target(path)` 别名入口与目录权限预检（不可读 / 不可写 / 元数据异常给出人话阻断提示），风险分级补齐 `block`：致命权限问题和异常路径会阻止直接导入，大文件 / 冲突 / 高优先级缺失依赖仍需逐项确认；新命令 `scan_import_target` 与既有预检命令一样走 `async + spawn_blocking`。
- 单元测试覆盖冲突文件、大文件、缺失依赖、权限异常与正常目录 fixtures；UI 冒烟覆盖三级清单、仅预检不导入、报告落盘、异常路径与重新预检作废勾选，原有识别 / 绑定 / 导入按钮门禁保持可见可用。

### 修复
- 预检失败不再静默放行：目录不可读或权限异常时展示具体原因与下一步操作，导入按钮保持禁用直到重新预检通过。

## [2.33.54] - 2026-12-19

### 新增
- **转写章节化与金句导出扩展到 UP 主解析**：短视频与 UP 主解析共用同一套本地结构化输出——时间戳章节、字幕片段与金句候选。章节面板支持人工编辑标题 / 起止时间点、标记金句与导出预览；一键导出 Markdown / SRT / CSV 三个本地文件（同名加 `-2` 后缀，不覆盖用户文件），全部在本机完成，不依赖付费 API Key。
- Rust 新增 `transcript_chapters` 模块：时间戳规范化（支持 `00:01:23.456`、`[01:23]`、`1:23`、`123s` 与毫秒），乱序片段稳定排序、重复时间戳合并、空转写安全返回、章节标题 / 金句编辑应用与三种格式导出；新增 `video_transcript_structure` / `video_transcript_export_categories` 命令（`async + spawn_blocking`、人话错误）。
- 单元测试覆盖长转写分章、空转写、重复时间戳、乱序时间戳、编辑应用与 CSV 转义；UI 冒烟覆盖短视频与 UP 主两条入口、章节编辑、金句勾选、三种格式预览与导出参数透传；原解析报告与字幕 / 剪辑视图保持并列可见。

### 修复
- 章节面板不再只为短视频服务：UP 主解析结果自动填充同一结构化数据，两侧滚动时原报告不被挤掉。

## [2.33.53] - 2026-12-19

### 新增
- **动捕体检报告与脚本预览确认门禁**：动作质量门禁新增「动捕体检」独立面板，可一键生成清理脚本预览（曲线滤波 / 关键帧抽稀 / 足部锁定），只展示脚本内容不做任何修改；用户确认后才执行清理，未确认时报告与原始 BVH/FBX 原样保留。报告随本地产物保存为 HTML + meta，含风险等级（通过 / 警告 / 失败）、逐条异常（骨骼 / 帧号 / 通道 / 数值 / 阈值）与清理建议，失败项可直接带入对话继续追问。
- **本地 BVH 体检与脚本生成**：新增 `blender_quality_gate` 模块与六个 `async + spawn_blocking` 命令（`mocap_health_state` / `mocap_health_check` / `mocap_cleanup_preview` / `mocap_cleanup_apply` / `mocap_follow_up_prompt` / `mocap_report_html`）。BVH 静态解析覆盖跳变、脚滑、尺度突变、空动作，报告 HTML 只保存在本机 `mocap-health` 目录；不联网、不安装依赖、不删除用户文件。FBX 请先导出 BVH 再体检。合成 BVH fixture 单测覆盖异常跳变、空动作、尺度异常与确认门禁；UI 冒烟覆盖体检入口、风险卡、脚本预览、确认门禁与对话追问参数透传，左右分屏中原报告与返回入口保持独立可见。

### 修复
- 动捕清理脚本不再在检查阶段执行：未确认前只预览，确认后只写入新建产物目录，用户原始动作文件不被改写。

## [2.33.52] - 2026-12-19

### 新增
- **空状态崩溃保护与恢复卡片升级**：恢复卡片在原有「重试当前页面 / 回到上一可用项目快照 / 复制诊断」之外，新增三个并列入口——「重试上一步」（按最近失败步骤精确重试，先问本机状态快照校验拿结构化错误码）、「重载」（校验后重启工作台，不删用户文件）、「回到项目」（清掉当前项目指针、保留注册表回到项目列表）。卡片直接展示失败阶段、触发页面、状态路径，复制的诊断文本可本地保存。
- **状态快照校验命令与结构化错误码**：Rust `state_guard` 新增 `validate_state_snapshot`（`ok / empty_state / missing_projects / invalid_active_project / malformed` 五种错误码），每条回执带可读原因、下一步提示和可执行动作标记；`commands.rs` 新增同款 Tauri 命令并在 `lib.rs` 注册（`async + spawn_blocking`）。Rust 单测覆盖 null / 非对象 / 空项目列表 / 活动项目失效 / 兼容 snake_case 与 camelCase。
- **发布态只展示人话、开发态保留原始堆栈**：`window.onerror` / `unhandledrejection` / 渲染边界统一兜底；发布态恢复卡片只给「哪里错了 + 下一步怎么做」，原始堆栈写入本机诊断、开发态继续展示并始终在控制台保留一份。前端暴露 `isDev / readableErrorReason / noteFailedStep / lastFailedStep` 调试钩子，UI 冒烟覆盖发布态隐藏堆栈、六入口、快照校验参数透传与「回到项目」不删文件。

### 修复
- 空状态异常不再在发布态把原始调用栈摊给用户，也不再因为错误 UI 自身抛错而白屏；恢复入口各自独立，重试上一步失败也能退回到重载 / 回到项目。

## [2.33.51] - 2026-12-19

### 新增
- **自升级任务锁与统一验收恢复状态机**：任务中心自升级按钮接入 `idle / running / validating / failed` 四态——运行中 / 验收中自动禁用重复启动并切换文案，失败时显示「重试失败项」，不再重复报「自升级任务正在运行，请稍候」。锁被占用时并列展示持有任务 ID、PID、阶段、启动时间与已等待时长，提供「排队等待 / 停止任务 / 清理陈旧锁」三个明确操作；活锁拒绝手动清理，陈旧锁（无心跳 / 进程已退出）可本地释放，不结束用户进程、不删用户文件。
- **失败项可展开原因 + 一键重试当前步骤**：验收失败项改成可展开的恢复卡片，逐项显示失败原因（退出码 / 详细输出 / 截图差异 / 关键文件缺失）与下一步建议；「重试当前步骤」只把该步骤 id 交给 Rust，已通过步骤原样保留在证据卡里，其它失败项也不会被误标通过。保留原「仅重试全部失败项」和左右分屏主视图，验收报告始终独立可见。
- Rust 在 `upgrade_gate` 新增 `RetryStep` / `RecoveryAction` 结构、`cancel` / `retry_step` / `recovery_actions` / `button_decision` 纯判定与 5 个单测（覆盖并发拒绝、单步重试保留通过项、停止回执释放本机锁、失败原因与建议、按钮状态）；`commands.rs` 新增 `cancel_upgrade_task` / `retry_upgrade_step` / `upgrade_recovery_actions` 三个命令并在 `lib.rs` 注册，读恢复动作走 `async + spawn_blocking`。
- UI 冒烟覆盖四态按钮文案与禁用、锁占用面板（任务 / PID / 启动时间 / 已等待）、排队 / 停止 / 陈旧锁清理回执、失败原因展开与单步重试参数透传；新增截图，原任务列表与证据栏保持并列不被覆盖。

### 修复
- 清理残留验收锁不再给出模糊失败：活锁明确告诉用户「任务 X 仍在运行，请先停止」，陈旧锁给出「已释放，可以重新发起」回执。
- 验收失败后状态不再残留「请稍候」：停止任务写明确的「已停止」回执，失败态可直接展开原因并重试，不覆盖原报告。

## [2.33.50] - 2026-12-19

### 新增
- **项目导入本地预检报告：风险等级 + 异常路径 + 仅导入安全项**：导入弹窗右侧预检栏新增四类风险等级标签（覆盖冲突 / 超大文件 / 缺失依赖 / 异常路径），一眼看出各类数量；预检扫描新增异常路径检测——控制字符文件名、超长文件名、指向项目目录外的符号链接，只提示不改写、不跟随、不删除。新增「仅导入安全项」按钮：勾选确认后导入，服务端在导入后自动恢复所有导入前已存在的受管文件（含 `.forge/project.json` / `.gitignore` / 内置技能），用户原有配置一律保留；新增「复制诊断文本」按钮，把预检报告转成可本地保存的纯文本（不含令牌），便于后续修复时引用。
- Rust 在 `import_preflight` 中新增 `abnormal_paths` 检测、`diagnostic_text` 诊断文本生成与 `restore_conflicts_from_snapshot` 安全导入恢复；`commands.rs` 新增 `preflight_diagnostic_text` 命令（`async + spawn_blocking`），`import_project` 新增 `safe_only` 参数；单元测试覆盖异常路径检测、诊断文本章节、安全恢复与恶意路径拒绝。
- UI 冒烟覆盖风险等级标签、异常路径展示、复制诊断文本到剪贴板、`safeOnly=true` 参数透传、确认门禁（两个导入按钮都需勾选）、左右分屏与报告独立可见。

### 修复
- 预检报告与处理清单新增异常路径分类，重新预检时旧勾选作废，避免拿过期结论导入。

## [2.33.49] - 2026-12-19

### 新增
- **短视频转写结果章节化导出**：复用短视频工具已有的本地转写字幕（SRT / Whisper 时间轴），不新增任何解析链路。解析结果页新增与「字幕 / 剪辑」并列的「章节目录」标签：按时间段落生成时间戳目录、章节摘要与关键点，可展开逐句转写；导出前可裁剪起止时间、选择简体 / 双语字幕样式，并勾选 SRT、Markdown 纪要、金句卡片三种格式写入用户选择的本机目录。同名文件自动加 `-2` 后缀，绝不覆盖用户文件。
- Rust 新增 `transcript_export` 纯逻辑模块（时间戳解析、区间裁剪、SRT 序号重排、双语字幕、章节纪要 / 金句卡片格式化）与 `video_transcript_chapters` / `video_transcript_export` 两个 `async + spawn_blocking` 命令；单测覆盖 SRT / 括号时间戳解析、SRT 序号连续、越界裁剪自动夹到媒体时长、反向范围交换、章节目录与关键点、按条数分章。
- UI 冒烟覆盖「章节目录 / 字幕导出」tab 切换、裁剪秒数→毫秒换算、复用已有字幕、章节卡片展示、格式勾选、双语参数透传与导出文件路径展示；新增章节目录与导出面板截图，左侧原视频拆解报告始终保持独立可见。

### 修复
- 章节面板作为并列 tab 放在右侧主栏，不覆盖原有视频拆解报告与字幕 / 剪辑视图；切文件时清空上一视频的章节结果，避免跨视频串数据。

## [2.33.48] - 2026-12-19

### 新增
- **e.state 空值崩溃防护与一键恢复**：全局状态读取改为带路径的安全选择器（`safeState` / `readEventState`），null/undefined 自动回退稳定空对象并记录实际状态路径（如 `P.state`、`event:forge://task.payload`）；`window.onerror` / `unhandledrejection` / 渲染边界统一兜底，空值异常不再白屏，而是展示可读恢复卡片。卡片提供「重试」「回到上一可用项目快照」「复制本地诊断信息」三个本地操作；卡片直接显示触发页面、任务阶段与状态路径。
- **结构化本地诊断落盘**：新增 Rust 命令 `record_ui_state_diagnostic`（`async + spawn_blocking`，仅本机），把触发页面 / 任务阶段 / 状态路径 / 调用栈 / 最近操作追加到 `<项目>/diagnostics/errors.jsonl`，Rust 侧统一脱敏限长，绝不上传、不删用户文件。新增 `state_guard` 模块（3 个纯逻辑单测覆盖空值回落、脱敏与项目文件保护），UI 冒烟覆盖状态路径记录、三张恢复卡片入口、剪贴板内容、window.onerror 兜底与结构化诊断参数透传。

### 修复
- 修复恢复卡片只有「恢复上次会话 / 重新加载工作区」两张入口、缺少用户要求的快照回滚与本地诊断复制的问题；错误记录此前只有组件栈文本，现在把状态路径、触发页面、任务阶段作为结构化字段独立落盘，便于下一次自升级定位。

## [2.33.47] - 2026-12-19

### 新增
- **本地任务单飞锁与可恢复重启**：新增统一的任务状态机（`src-tauri/src/task_flight.rs`），自升级 / 验收 / 工具任务共用一份本机锁（PID + 时间戳 + 心跳 + TTL + 中断点），启动前明确展示占用来源、阶段、任务 ID 与 PID；重复启动按 `queue` 合并为一个排队请求，或按 `reject` 明确拒绝并说明占用来源与阶段，不再只弹「重新启动失败：自升级任务正在运行，请稍候」。进程退出或锁过期后自动回收，保留 checkpoint 供「接管并继续 / 从中断点继续」；停止任务写入明确的「已停止」回执，不再与重启流程互报冲突。
- 新增六个 Rust 命令（`task_flight_status` / `task_flight_start` / `task_flight_heartbeat` / `task_flight_finish` / `task_flight_stop` / `task_flight_recover`）与前端 `taskRunner` 抽象（start / stop / status / queue / recover）；常驻主区的任务状态条 + 任务中心单飞锁面板与原有任务列表、验收证据并列，不覆盖任何报告，切换页面后状态条仍在。
- Rust 单测覆盖并发启动幂等排队、明确拒绝、陈旧锁从中断点接管、停止回执与事件信封；UI 冒烟覆盖占用来源/阶段显示、排队、明确拒绝、停止后重启与陈旧锁恢复三条路径。

### 修复
- 修复「重新启动失败：自升级任务正在运行，请稍候」与「已停止当前任务」互相矛盾的问题：状态机给出的回执明确区分运行中 / 已排队 / 已停止 / 陈旧锁，活锁不允许手动接管，避免误伤正在执行的任务。

## [2.33.46] - 2026-12-19

### 新增
- **Blender 动捕导入质量门禁（七项检查 + 帧号骨骼定位）**：在原有 BVH 检查基础上扩展到 BVH / FBX 双输入（FBX 借本机 Blender 后台读取动作曲线，BVH 仍可纯 python3 静态解析，全程不联网、不安装依赖、不删除用户文件）。新增「根位移漂移」与「骨骼映射完整性」两项检查，合计七项分级报告（通过 / 警告 / 失败）；异常样本结构化透传到前端，`bone / frame / channel / 数值 / 阈值` 以表格逐条展示，失败项可直接定位到骨骼名与帧号。骨骼映射检查区分「部分缺失（警告）」与「完全无法映射（失败）」，后者拒绝导出。
- **本地技能模板与对话配方对齐**：新增随应用打包的 `blender-motion-quality-gate` 技能模板（`src-tauri/resources/blender-motion-quality-gate/SKILL.md`），自动预装到项目 `.claude/skills/`；对话里问「怎么清理曲线 / 怎么烘焙动作 / BVH / FBX 重定向」时，Claude 按同一套七项检查与六步配方回答，界面「复制配方提示词」给出同一内容。
- **测试样例与验证**：新增三份可直接点选的样例 BVH（`scripts/motion_samples/`：正常动作 / 抖动动作 / 缺失骨骼映射），Rust 单测覆盖三类样例、抖动 / 根漂移 / 映射缺失的帧号定位、FBX 分派与七项检查目录；UI 冒烟覆盖七项检查卡、左右分屏、异常样本表格、FBX 阈值透传与返回入口。

### 修复
- 工具页布局符合 `vt-page-head + vt-page-body.vt-stack` 规范：动作质量门禁改为左右分屏（左侧检查卡 / 报告 / 异常定位独立可见，右侧文件选择 / 导出配置独立滚动），新增面板不覆盖原报告；保留返回工具库入口。

## [2.33.45] - 2026-12-19

### 新增
- **项目导入前边界预检报告**：新建 / 导入前只读扫描目标目录，输出四类检查结果——覆盖冲突、缺失依赖、体积异常、隐藏 / 系统文件；二进制资源（图片 / 音视频 / 压缩包等）单独列出体积与「跳过复制 / 索引」建议，避免复制或索引阶段卡死。扫描限制最大深度与文件数量，全程不读文件内容、不跟随符号链接、不删除或改写用户文件。
- **可勾选处理清单与本地项目笔记**：预检结果按风险等级生成逐项勾选清单（冲突 / 缺失 / 体积 / 资源 / 隐藏系统 / 结构提醒），支持全选 / 全不选；重新预检会作废旧勾选，只有显式确认后才放行导入。报告与勾选状态保存到 `.forge/import-preflight.md`，导入 / 预检 / 冲突 / 大文件 / 依赖等话题的对话会自动注入「先读这份笔记」的提示，让对话能力直接引用。
- Rust 在 `import_preflight` 中新增隐藏系统文件 / 二进制资源扫描、处理清单与笔记落盘，`commands.rs` 新增 `save_preflight_note` / `get_preflight_note` 异步命令（长命令 `async + spawn_blocking`）；单元测试覆盖四类检查、二进制建议、清单勾选与笔记 / 对话注入。UI 冒烟覆盖四类检查展示、逐项勾选与全选、重新预检作废、笔记落盘与左右分屏。

### 修复
- 风险等级样式只使用已有 CSS 变量；新增处理清单在右侧预检栏内独立滚动，不挤掉原识别结果与 TAPD 入口。

## [2.33.44] - 2026-12-19

### 新增
- **Blender 动捕导入质量门禁**：工具库新增「动作质量门禁」主页面，把「导入 → 重定向 → 清理 → 烘焙 → 导出」串成本机配方。一键检查 BVH/FBX 的动作曲线抖动、异常关键帧、足部滑移、关节角度突变、骨骼命名、根位移漂移与骨骼映射缺失，输出通过 / 警告 / 失败三级报告；失败项直接定位到骨骼名与帧号并附修复建议。检查通过后借本机 Blender 后台导入、重定向到内置人形骨架、逐帧烘焙并导出 FBX / BVH（只写新建目录，不覆盖用户文件），同时产出本地 HTML 报告与 meta.json。
- **报告预览与本地技能模板**：检查报告支持在工具页内以 sandbox iframe 预览（data URL、无 `allow-same-origin`），也可在系统浏览器打开；新增随应用打包的本地技能 `blender-motion-quality-gate`，对话里问「怎么清理曲线 / 怎么烘焙动作」时自动注入同一套七项检查与六步配方，保证回答与工具流程一致。
- Rust 新增 `animation_gate` 模块与 `animation_gate_state` / `animation_gate_check` / `animation_gate_export` / `run_blender_quality_gate` / `animation_gate_recipe` / `animation_gate_report_html` 六个异步命令（长命令全部 `async + spawn_blocking`）；单元测试覆盖三类样例（正常动作、抖动动作、缺失骨骼映射）、帧定位、HTML 转义、配置校验与报告路径白名单。UI 冒烟覆盖七项检查卡、左右分屏、报告预览 sandbox、失败样本与导出拦截。

### 修复
- 工具页保持 `vt-page-head + vt-page-body.vt-stack`，左侧报告 / 异常定位与右侧输入 / 工具各自独立滚动，返回工具库入口始终保留；预览面板作为并列 section，不覆盖原报告。

## [2.33.43] - 2026-12-19

### 新增
-

### 修复
-

## [2.33.42] - 2026-12-19

### 新增
- **渲染层状态空值防护与崩溃恢复**：修复高频 `e.state` 空值崩溃，加入统一状态守卫、错误边界和本地恢复入口，避免窗口级白屏或任务中断。（对 popstate、Tauri 事件与异步结果中的 state 读取统一走安全访问，null payload 自动回退到默认状态；应用启动和路由切换处增加错误边界，崩溃时展示“恢复上次会话 / 重新加载工作区”卡片而不是白屏；本地 bug 收集补充事件名、调用栈、最近操作上下文，仅写入本地便于下次自升级定位）
- **自升级任务串行化与验收证据闸门**：用本地任务锁和结构化验收清单替代被动失败提示，让自升级任务可排队、可查看证据、可仅重试失败项。（自升级启动前检查本地锁；运行中再次点击变为“排队 / 查看进度”，不再直接报“重新启动失败”；验收结果改为证据卡片：截图差异、命令退出码、关键文件校验、通过项与失败项分组展示；失败后支持“仅重试失败项”，保留已通过步骤，避免全量重跑）
- **项目导入预检与本地快照回滚**：在新建/导入前增加冲突扫描和本地快照，导入异常时可一键回滚到导入前状态。（导入前展示冲突文件、大文件、缺失入口依赖清单，用户确认后才覆盖；每次导入自动在 .forge/snapshots 下创建时间戳快照，支持一键恢复；导入后生成项目结构摘要并与预期类型对照，异常时给出提示而非静默继续）
- **短视频节拍网格与本地同步导出**：为短视频工具增加本地音频节拍分析和按拍切段导出，补齐现有解析导出能力缺少的节奏控制。（在解析结果上叠加波形与 BPM/节拍标记，支持按拍设置切点；导出时生成切段清单与转场节奏模板，可预览每段起止时间；音频分析与导出全部在本地完成，不上传音频，也不需要第三方付费 API Key）
- **短视频本地节拍网格与按拍切段**：为短视频解析导出增加本地音频节拍分析、节拍网格和按拍切段导出，不依赖付费 API。（用本地音频分析给出 BPM/拍点与可视化网格；支持按拍吸附片段边界、生成剪辑点列表并导出 SRT 或 FFmpeg 清单；保留原短视频解析导出流程，节拍方案作为可选增强）

## [2.33.41] - 2026-12-19

### 新增
- **Agent 自检观察通道**：新增 `agent_gate` 模块，把原型 / UI 设计稿验收失败统一转成稳定失败码（如 `PROTO_PLACEHOLDER`、`DESIGN_EMBEDDED_PROTOTYPE`）+ 可执行修复指令；成功时零额外 token，失败时输出紧凑摘要并在 UI 日志里提示。UI 设计稿生成失败后自动按失败码回注一次修复提示词，避免直接把人读报告丢给用户。新增 5 个纯逻辑单测覆盖失败码分类、摘要去重与修复提示词。

## [2.33.40] - 2026-12-19

### 新增
- **短视频节拍网格增强：按拍吸附 / 剪辑点列表 / SRT 与 FFmpeg 清单**：在原有本地音频分析（本机 ffmpeg 解码 → 波形 / BPM / 拍点）基础上，新增「边界吸附到拍点（半拍内）」开关，把已有片段边界与手动时间吸附到最近拍点；新增可编辑剪辑点列表，点拍号或输入毫秒即可增删剪辑点，导出时按拍吸附并生成剪辑点 SRT（可导入剪辑软件作为时间标记）与 FFmpeg 剪辑清单 JSON（含逐段说明、filter 与本机可执行命令，不自动执行、不改源视频）。弱节拍 / 无人声音频会在分析结果里明确给出降级提示，建议填写 BPM 提示或手动剪辑点；BPM 提示始终优先于自相关估算，避免半速 / 倍速错位。
- Rust 新增拍点吸附、剪辑点去重与降级提示纯逻辑函数及 SRT / FFmpeg 清单构造器，`analyze_audio_beats` 输出节拍强度与降级说明，`export_beat_segments` 接收吸附开关与手动剪辑点；UI 冒烟覆盖吸附默认开启、剪辑点增删、SRT / FFmpeg 路径展示与后端参数透传。

### 修复
- 节拍网格面板保持短视频工具页左右分屏结构，左侧视频拆解报告独立可见，右侧节拍面板作为并列工具区，不覆盖原报告。

## [2.33.39] - 2026-12-19

### 新增
- **渲染层状态空值防护与崩溃恢复**：新增 `safeState` / `readEventState` 统一状态守卫，popstate、Tauri 事件与异步回调中 null / undefined 的 `state` 一律回退到等价空对象，不再抛 `null is not an object (evaluating 'e.state')` 把整页打白；`bootstrap` 与每个视图渲染都套错误边界，崩溃时展示「恢复上次会话 / 重新加载工作区」卡片（保留技术细节与重试入口），不会白屏也不会中断其它任务。
- **本地 bug 上下文增强**：渲染错误 / 全局异常本地收集补充事件名、完整 JS 调用栈、组件栈与最近 12 步操作上下文；新增 Rust 命令 `record_local_error_context`（`async + spawn_blocking`），把上下文追加到当前项目 `diagnostics/errors.jsonl`（仅本机、不联网上传、不删用户文件），便于下次自升级定位。Rust 单测覆盖事件名 / 调用栈 / 最近操作落盘与令牌脱敏，UI 冒烟覆盖 null popstate、null invoke 回调、恢复卡片两张入口与本地上下文记录。

### 修复
- 高频 `e.state` 空引用导致窗口级白屏 / 任务中断的问题：路由切换、事件回调与异步结果统一走安全访问；恢复入口只重建界面状态，不动项目磁盘与对话历史。

## [2.33.38] - 2026-12-19

### 新增
- **自升级任务串行化与验收证据闸门**：自升级任务改为本机任务锁 + 心跳 + TTL 的六态状态机（idle / running / queued / verifying / failed / done）；启动前先检查锁，运行中再次启动只排队并提示「排队 / 查看进度」，不再把「重新启动失败：自升级任务正在运行，请稍候」抛给界面。并发触发只有一个任务真正执行，其余请求幂等合并为同一个排队标记。
- **验收证据卡**：验收结果按通过 / 失败 / 跳过分组展示，每张卡带命令退出码、超时标记、关键文件校验（存在 / 大小 / 路径安全）、截图差异（本机路径 + 差异比例）与可执行修复提示；证据只写应用数据目录，不上传、不碰用户文件。任务中心改成左右分屏：左侧保留原待办 / 已办 / 分类视图，右侧独立滚动展示证据卡，长报告不会被新面板挤掉。
- **仅重试失败项**：失败后点「仅重试失败项」只把失败 id 交给验收执行层，已通过步骤保留在证据卡里；Rust 新增 `acquire_upgrade_lock` / `release_upgrade_task_lock` / `upgrade_gate_status` / `save_verification_evidence` / `get_verification_evidence` 命令（长命令 `async + spawn_blocking`），附 5 个纯逻辑 / 并发单测，UI 冒烟覆盖证据卡、六态切换与并发排队。

### 修复
- 自升级任务与重启编排锁互不混淆：任务闸门锁只串行化任务，重启编排仍由 `restart_flow` 独立互斥；陈旧锁自动回收，活锁拒绝手动释放，避免误伤正在执行的任务。

## [2.33.37] - 2026-12-19

### 新增
- **导入预检侧栏与确认闭环**：导入向导改为左右分屏，左侧保留识别结果 / 项目类型 / TAPD 绑定，右侧独立滚动展示预检清单（冲突文件、大文件、缺失入口依赖、结构摘要、类型对照提醒）；切换类型或深度识别后「重新预检」会作废旧勾选，只有重新核对并勾选才能导入，前后端双重校验确认标记。
- 干净目录的无冲突预检也要求显式确认；导入后无结构提醒时不弹多余卡片，快照仍自动创建。UI 冒烟新增重新预检、干净目录、左右布局与 TAPD 入口保留断言。

### 修复
- **预检类型对照误报**：预检改用与导入一致的类型归一化规则，老识别值（如 `webapp`）不再对 PC 工程误报「类型不符」，附 Rust 回归单测。

## [2.33.36] - 2026-12-19

### 新增
- **项目导入预检与本地快照回滚**：新建 / 导入向导增加「预检」步骤，只读扫描目标目录，列出会被覆盖的 Forge 受管文件（`.forge/project.json`、`.gitignore`、内置技能等）、超过 50MB 的大文件、缺失的入口依赖（如 `package.json` / 锁文件 / 入口），并给出目录结构摘要与「所选类型 vs 实际结构」对照提醒；导入按钮在用户勾选确认前禁用，确认后才允许覆盖，服务端亦有兜底拦截。
- **导入前自动快照**：每次导入自动在项目 `.forge/snapshots/<时间戳>/` 创建本地快照，只备份 Forge 会改的受管文件；导入完成若结构核对有提醒，弹人话卡片展示提醒与快照编号，可一键回滚；顶栏新增「快照」入口，列出本地快照、二次确认后逐份恢复，最多保留 30 份。回滚只恢复受管文件，**绝不删除用户源码 / 图片等文件**。
- Rust 新增 `import_preflight` 模块与 `preflight_project_import` / `create_local_snapshot` / `list_local_snapshots` / `rollback_snapshot` / `verify_import_result` 五个异步命令（全部 `async + spawn_blocking`）；单元测试覆盖冲突文件 + 缺 `package.json` fixture、大文件与类型不符提示、快照生成与回滚恢复、恶意路径拒绝、30 份上限。UI 冒烟覆盖预检清单、确认门禁、回滚二次确认默认取消与快照管理。

### 修复
- **短视频工具拆解报告不再被新功能挤掉**：短视频解析页改为左右分屏，左侧固定承载历史 / 视频拆解报告，右侧承载字幕、粗剪、节拍网格、导出模板与解析输入；两侧独立滚动，长报告始终可见。
- **自升级 UI 规范写入提示词**：自迭代实现前端时必须遵守 `vt-page-head + vt-page-body.vt-stack`、主视图不得被新面板覆盖、长内容优先左右分屏或并列 tab、两侧独立滚动，避免后续迭代继续堆坏布局。

## [2.33.35] - 2026-12-19

### 修复
- **角色质量闸门报告可滚动**：`#cqBody` 改为独立垂直滚动区域，报告底部完整可见；配置区与结果区不再把页面撑死。
- **报告给出具体解决方案**：每条问题展示「必须修复 / 建议修复 / 可选优化」，并按错误码给出可执行步骤，例如非流形边、未加权顶点、权重未归一化、缺少标准骨架、低面数模型等。
- **任务中心迭代按钮持续 loading**：构建线运行时按钮持续显示 spinner 与 `迭代中 x / y`，并禁用重复点击；不随嗅探开关或本地短暂 busy 状态回退。

## [2.33.34] - 2026-12-19

### 新增
- **短视频节拍网格与本地同步导出**：短视频工具解析结果页新增「节拍网格」开关，本机 ffmpeg 解码音频后画出波形轨道与 BPM / 拍点标记（强拍高亮），可点击拍号设为切点；支持按每 N 拍生成切段预览（每段起止时间、时长、拍序号范围、保留/剪除状态一键可见），导出时在本地生成切段清单 JSON 与转场节奏模板 JSON，不改动源视频。音频分析与导出全部在本机完成，不上传音频、不需要任何第三方付费 API Key。
- 新增 Rust 纯计算模块 `beat_grid`（波形分桶、能量包络、BPM 自相关估算、拍点相位对齐、按拍切段、转场模板）与 `analyze_audio_beats` / `export_beat_segments` 两个异步命令（spawn_blocking + 任务中心登记，可停止）；单元测试覆盖固定 BPM 音频 fixture 拍点误差 < 50ms、BPM 估算与切段数量断言。

### 修复
- 节拍网格波形 canvas 每次渲染后重新查询挂载节点（此前画到脱离文档的旧节点，波形始终空白）；「每 N 拍一段」与 BPM 提示输入改为从当前 DOM 读取，确保刚改过的值立即用于预览与导出；用户显式填写的 BPM 不再被自相关估算覆盖。

## [2.33.33] - 2026-12-19

### 新增
- **任务中心迭代进度即时可见**：点击「开始迭代所选」后按钮立刻进入 loading，任务中心顶部显示构建进度（如 `1 / 55`）、当前待办标题与进度条，不再出现点了没反应的情况。
- **失败项归位待办**：任务中心移除「失败 & 取消」tab，失败与取消的自升级待办、工具任务统一显示在「待办」中，可继续勾选、排队迭代。

### 修复
- **任务中心 tab 精简**：任务中心改为「待办 / 待发布 / 已办」三个 tab，失败项不再单独占一个 tab；按钮状态只由勾选决定，不受嗅探开关或其它流水线影响。
- **构建队列进度与恢复**：构建队列的当前项、已完成数、总数持久化；打断或重启后重新入队继续，逐项完成或失败后自动推进下一项。

## [2.33.32] - 2026-12-19

### 新增
- **任务中心三条线彻底独立**：嗅探线只负责生成待办，开关只控制嗅探；构建线只负责待办 / 失败 & 取消勾选项的实现，按钮只取决于是否勾选；发布线只负责待发布勾选项，按钮只取决于是否勾选。三条线互不阻塞。
- **构建队列独立持久化**：构建项一个接一个执行；构建中追加勾选会进入队列，不再报错；关闭 / 重启后从持久队列继续，中断项重新入队。

### 修复
- **嗅探开关不再影响构建 / 发布**：关闭嗅探只停止嗅探进程，不再打断实现、不再把待办标失败、不再禁用构建与发布按钮。
- **失败项多选可逐个排队**：失败 & 取消中的勾选项按勾选顺序进入构建队列，逐项实现；每项完成 / 失败后继续下一项。

## [2.33.31] - 2026-12-19

### 修复
- **角色质量闸门 UI 对齐与可滚动**：移除检查项说明卡（红框区域），结果区改为与其他工具一致的紧凑状态卡片；页面头部与内容区改用标准 `vt-page-head / vt-page-body.vt-stack` 布局，内容可正常滚动。

## [2.33.30] - 2026-12-19

### 新增
- **Blender / Sculta 作品联动角色质量闸门**：Blender 3D 作品卡与 Sculta 3D 作品卡新增「质量检查」按钮，直接把该作品的 `scene.blend` / `model.glb` 与作品目录带入角色质量闸门，检查结果与 HTML 报告写回作品目录，不覆盖用户模型文件。
- **支持 `.glb / .gltf` 模型**：角色质量闸门现在支持 `.blend / .fbx / .obj / .glb / .gltf`；Blender 后台会先导入对应格式再执行拓扑、对称、骨架、权重与形变检查。

### 修复
- 无。

## [2.33.29] - 2026-12-19

### 新增
- **Blender 角色资产质量闸门**：工具库新增「角色质量闸门」，选择本机 `.blend / .fbx / .obj` 后，在 Blender 后台检查 AI 生成模型的 5 类风险：网格拓扑（非流形 / 孤立点 / 面数）、左右对称与关键点、骨架命名与层级、蒙皮权重与归一化、抬手 / 下蹲 / 转头等极端姿势形变。检查后输出结构化结果与本地 HTML 报告，明确区分阻断项、警告项与修复建议。
- **本地纯检查脚本**：新增 `scripts/blender_character_qa.py`，不联网、不安装依赖、不修改输入模型；没有 Blender 时仍可做文件级检查，进入 Blender 后才执行深度网格与绑定检查。

### 修复
- 无。

## [2.33.28] - 2026-12-19

### 新增
- **本地一键诊断包与 JS 错误上下文采集**：新增本地诊断包：自动采集 JS 错误堆栈、Tauri 后端日志、任务执行时间线，并提供一键导出为项目内 zip，便于自升级与验收失败时快速定位。（全局 window.onerror/unhandledrejection 与 Tauri 事件日志统一落盘到项目本地 diagnostics/ 目录；设置页新增“生成诊断包”按钮，导出包含版本、任务日志、最近错误与系统信息的 zip；诊断视图展示错误聚类、发生次数与首末次时间，支持按任务/工具过滤；自动验收失败时自动附加最近错误片段到报告）
- **验收失败聚类与精简修复上下文**：把本地自动验收的失败项按类型聚类成结构化诊断卡片，按 verify-gate 先确认再生成一键修复上下文，减少「1 项失败」反复出现（失败项按断言/运行时/视觉聚类，展示期望值、实际值与复现步骤；一键发给 Claude 修复时自动附带相关日志片段与失败截图路径，而非只丢一句「1 项失败」）

## [2.33.27] - 2026-12-19

### 新增
- **本地一键诊断包与 JS 错误上下文采集**：全局 `window.onerror` / `unhandledrejection`、渲染错误边界与 Tauri 事件日志统一落盘到项目内 `diagnostics/errors.jsonl`（只增不删、字符串脱敏、按签名限流）；设置页和日志中心新增「生成诊断包」按钮，选择本机目录后只写一个 `forge-diagnostics-<时间>.zip`，包含版本、系统信息、应用日志、任务执行时间线、任务与事件记录、JS 错误聚类、最近验收失败快照及脱敏错误片段，全程不联网、不上传。
- **诊断视图**：日志页新增「错误诊断」页签，按错误类型 / 消息 / 栈顶帧聚类展示次数、首末次时间、堆栈与关联任务 / 工具，可按任务或工具过滤，并可刷新查看时间线。
- **验收失败自动附错误上下文**：验收失败快照、诊断包与失败修复上下文自动附带最近 8 条脱敏 JS 错误片段（`recentErrors`），便于直接定位 `null is not an object` 这类运行时问题；新增 `diagnostics_system_info` / `diagnostics_record_error` / `diagnostics_view` / `diagnostics_attach_to_failure` / `export_diagnostics` 命令（长命令均 `async + spawn_blocking`）。
- **本地回归覆盖**：Rust 单测覆盖令牌 / Cookie / 用户路径脱敏、错误聚类与任务 / 工具过滤、30 秒去重、zip 文件结构与验收失败片段；UI 冒烟覆盖错误上报、渲染错误边界、视图过滤、zip 结果展示、失败人话提示与转义。

### 修复
- **任务中心 / tab 持续闪动**：任务中心高频轮询与事件刷新现在合并节流（约 300ms 内最多重绘一次），避免多个定时器同时替换 `#tcMain` 导致录制时任务和 tab 抖动的视觉问题。

## [2.33.25] - 2026-12-19

### 修复
- **录制倒计时不再触发退出确认**：关窗拦截现在只针对主窗口；录制用的独立置顶倒计时窗口每轮自动关闭时不会再被误判成「退出 Forge」，也不再弹出「还有任务没跑完」。

## [2.33.24] - 2026-12-19

### 新增
- **三条流水线真正独立**：嗅探开关只控制嗅探；关闭嗅探后，待办构建与待发布仍可正常使用。构建队列在自己的线程里逐项推进，产出一条待发布后继续下一项；发布流水线只由「启动发布」触发，不受嗅探状态影响。
- **开关文案改为「开启/关闭嗅探」**，避免被误解为控制全部自升级流程。
- **待发布可勾选**：单个或多个待发布项可勾选后统一发布，发布时才生成版本号并本地构建安装。

### 修复
- **待发布项无法勾选**：待发布状态允许切换勾选并触发发布按钮。
- **产生一条待发布后全部停止**：构建队列不再依赖共享 `phase` 或嗅探开关，待发布后继续推进剩余构建项；发布不再检查嗅探/构建阶段，只做发布互斥。

## [2.33.23] - 2026-12-19

### 新增
- **验收失败聚类诊断卡片与精简修复上下文**（此前在 v2.33.12 已进入本机工作区，本版补齐证据链）：对话验收面板失败项按断言 / 运行时 / 视觉三类聚合成结构化卡片，逐项展示期望值、实际值、复现步骤、相关文件 / 行号与失败截图路径；聚类全部由 Rust 本机规则完成，不调用模型、不联网。即使只有「1 项失败」也能展开成可定位的诊断信息。
- **verify-gate 先确认再修复**：有失败项时禁止直接生成修复上下文，先勾选「我已查看诊断卡片」；`verify_fix_context` 二次校验确认状态，只从当前项目日志、已脱敏 JS 错误与失败快照收集相关片段，生成精简中文提示词一键发给 Claude，不再只丢一句「1 项失败」。支持单项修复（一次性 taskContextId）、本地忽略规则（原因必填）与白名单，验收通过生成新通过 / 本次修复 / 跳过清单。
- **诊断证据不再丢失**：失败快照新增 `recentErrors` 字段，验收 / 诊断命令附加的 JS 错误片段现在会随快照落盘并进入整份与单项修复上下文；验收面板直接显示最近错误（已脱敏、仅本机）。
- **新命令**（均 `async + spawn_blocking`、local-only）：`verify_failure_clusters` / `verify_gate_check` / `verify_fix_context` / `verify_item_fix_context` / `verify_failure_snapshot` / `verify_ignore_list` / `verify_ignore_add` / `verify_ignore_remove` / `verify_whitelist_set` / `verify_pass_checklist`。
- **本地回归覆盖**：Rust 单测覆盖「模拟 1 项失败」的聚类、期望/实际提取、门禁确认前后行为、上下文输出（日志 + 截图路径）、已附加 JS 错误在快照/上下文中的保留、运行时失败不再误标为断言；UI 冒烟覆盖聚类卡片、确认门禁、最近错误展示、上下文就绪与一键修复提示词，并截图 `30b-验收失败聚类诊断.png`。

### 修复
- **单项修复提示词分类错误**：`test` 类别下的 `TypeError` 失败此前会被标成「断言失败」，现在按实际证据归类为「运行时错误」。
- **最近 JS 错误片段被静默丢弃**：`recentErrors` 通过 JSON 往返写入快照时因结构体无对应字段被反序列化丢掉，改为类型化 `attach_recent_errors` 持久化并作为修复上下文的补充来源。

## [2.33.22] - 2026-12-19

### 新增
- **任务中心拆成三条独立流水线**：嗅探只负责开关与持续嗅探（候选自动进入待办）；构建只负责把勾选的待办 / 失败项实现后放入「待发布」；发布只负责「待发布」勾选项的生成版本号、本地构建与安装。三条流水线各自读写自己的状态，不再互相阻塞。
- **新增「待发布」tab**：待办 / 待发布 / 已办 / 失败&取消四个 tab；待发布支持单个或多个勾选，点「启动发布」后才生成版本号并构建安装。实现完成前不提前生成版本号。

### 修复
- **移除任务中心冗余状态区**：去掉待确认候选进度条、说明、本地洞察和自升级重启状态区，避免高频刷新导致 tab 切不动；保留开关与阶段徽标。

## [2.33.21] - 2026-12-19

### 新增
- **技能 / 工具配方的本地试跑与评分卡**：嗅探结果可在技能雷达页存成本地配方（适用场景 / 输入输出 / 依赖命令 / 风险提示），项目内新建 `trials/` 隔离目录试跑内置样例，生成结果摘要与耗时；五维评分卡（可用性 / 稳定性 / 质量 / 依赖复杂度 / 本地可控性）沉淀可复用决策，高分配方可一键写入项目工作流提示词或工具库，低分配方永久保留在历史中供对比。
- **新命令**：`recipe_create` / `recipe_run` / `recipe_score` / `list_local_recipes` / `recipe_promote`（长命令 `async + spawn_blocking`；只读写项目 `.forge/recipes/` 与新建的 `trials/`，不执行依赖命令、不联网上传）。
- **对话自动复用高分决策**：已沉淀到 `.forge/RECIPES.md` 的配方会在项目对话中自动注入（新会话完整、续接会话简短提醒），避免每次临场换轮子。
- **本地回归覆盖**：Rust 单测覆盖试跑目录新建不覆盖、失败/低分历史保留、高门槛沉淀工作流与工具库、评分夹取与权重、路径越界拦截、依赖命令只记录不执行、对话配方注入；UI 冒烟覆盖配方列表、试跑 / 评分 / 沉淀三动作与截图。

### 修复
-

## [2.33.20] - 2026-12-19

### 新增
- **短视频分段预览与时间轴导出模板**：短视频工具新增可视化分段编辑器，每段展示开始 / 结束 / 时长 / 动作（保留 / 剪除 / 静音），可从静音检测结果一键生成、逐段切换动作、拖拽左右边界微调；播放头滑杆配合本地 ffmpeg 抽帧实时显示缩略图，导出前可刷新时间轴预览（保留 / 剪除时长与对齐后的字幕条数）。
- **三套导出模板**：短视频 9:16（居中裁切 1080×1920）、静音裁剪 + SRT 对齐、UP 主作品解析复刻（按保留段拼接、烧录对齐字幕）；导出前生成 ffmpeg 命令预览与预估时长，界面显示命令与说明，用户点「确认并本地导出」后才真正执行。全部本机 ffmpeg / ffprobe 完成，不联网、不覆盖同名文件，SRT 按新时间轴重排。
- **新命令**：`video_probe_media` / `video_segment_thumbnail` / `video_export_templates` / `video_normalize_segments` / `video_segment_preview` / `video_segments_from_silence` / `video_export_plan` / `video_template_export`（长命令 `async + spawn_blocking`，纯计算命令同步）。
- **本地回归覆盖**：Rust 单测覆盖分段规范化（空隙补全 / 重叠覆盖 / 时长夹取）、静音段不丢失字幕的 SRT 对齐、静音检测转分段、三套模板参数与 ffmpeg 滤镜拼装；UI 冒烟新增分段卡片、动作切换、播放头缩略图、模板选择、命令预览与确认后导出的断言，并截图 `27d-工具库-分段编辑与导出模板`。

### 修复
- **拖动播放头自动取预览帧**：此前只有点「预览缩略图」按钮才取帧，现在拖动播放头或分段边界会防抖调用本机 ffmpeg 自动刷新预览帧，拖拽微调时可实时看到画面。
- **ffmpeg 命令预览与实际执行保持一致**：提取共用参数生成逻辑，修正静音 / 无音轨模板同时 `-an` 和 `-map [aout]` 导致导出失败的问题；命令里的中文 / 空格路径按终端规则加引号，用户复制命令可直接执行。

## [2.33.19] - 2026-12-19

### 新增
- **Blender 动捕动画质量闸门**：工具库新增「动画质量闸门」入口，把 BVH 导入 → 重定向 → 逐帧烘焙 → FBX/BVH 导出串成本机可复用配方。一键检查帧范围 / 帧率 / 时长、足部滑移、关节角度突变、曲线噪声、骨骼命名规范五项；失败项逐条给出修复建议并生成本地 HTML 报告（所有外部文本转义、无脚本、无网络请求）。导出仅在检查通过后执行，写到输出目录下新建的 `anim-<时间>-<名称>/`，绝不覆盖用户已有文件。
- **对话中直接复用本地配方**：在对话里问「导入 BVH 后怎么烘焙动作 / 怎么清理曲线 / 动捕怎么重定向 / 动画导出前怎么检查」时，Forge 自动把内置离线配方注入提示词，Claude 会按同一套可执行步骤回答；界面也可一键复制配方提示词。全程不联网、不安装依赖、不删除用户文件。
- **新命令**：`run_blender_quality_gate`（一键入口，传 `export=true` 走检查通过后重定向烘焙导出，否则只检查并写报告）、`animation_gate_state` / `animation_gate_check` / `animation_gate_export` / `animation_gate_recipe`（全部 `async + spawn_blocking`，Blender 后台执行随包 `scripts/blender_quality_gate.py`）。
- **本地回归覆盖**：Rust 单测覆盖 BVH fixture 的已知坏帧（低帧率）与足部滑移样本产出预期失败项、干净样本全通过、HTML 报告转义、配置校验与配方提示词命中；UI 冒烟覆盖工具卡入口、五项检查卡、选择 BVH / 目录、一键检查、导出、失败项修复建议与导出拦截，并断言新命令的调用参数。

### 修复
- **检查阶段不再重复启动 Blender**：五项检查是纯 BVH 解析，现在只跑一遍 python3 并直接写报告（原来会用 Blender 跑一遍、再用 python3 跑一遍写报告），检查更快且结果只来自同一次执行。
- **空帧范围提前拦截**：显式指定的结束帧必须大于开始帧（填 0 表示用 BVH 全部帧），避免到 Blender 导出阶段才失败。

## [2.33.18] - 2026-12-19

### 新增
-

### 修复
- **开启自升级后界面卡死 / tab 切不动**：`upgrade_status` 只读状态不再广播 `forge://upgrade-status`，只有状态真正变化（开始 / 结束 / 排队 / 陈旧回收 / 手动释放）才推事件；心跳只更新本机锁文件。此前「读状态 → 广播事件 → 前端再读状态」会形成循环，嗅探 / 迭代期间持续重绘 WebView，导致任务中心 tab 点不动。

## [2.33.17] - 2026-12-19

### 新增
- **技能 / 工具配方的本地试跑与评分卡**：嗅探结果可以沉淀为项目本地「配方」（适用场景、输入 / 输出、依赖命令、风险提示），先在项目 `.forge/recipes/trials/` 临时目录里沙盒试跑，再按可用性 / 稳定性 / 质量 / 依赖复杂度 / 本地可控性五维打分并写备注。高分配方可一键加入项目工作流提示词或本地工具库，低分配方保留在 `.forge/recipes/history.jsonl` 里供后续对比；试跑只读白名单命令、严格限定在项目目录内，全程不上传、不安装依赖、不删用户文件。
- **新命令**：`recipe_create` / `recipe_run` / `recipe_score` / `recipe_adopt` / `list_local_recipes` / `recipe_history`（全部 `async + spawn_blocking`，只读写项目 `.forge/recipes/` 应用产物）。嗅探面板新增「配方 / 试跑 / 评分 / 沉淀」动作、配方列表与历史对比视图；UI 冒烟新增配方创建、试跑、评分、采纳与路径越界拒绝的断言。
- **本地回归覆盖**：Rust 单测覆盖配方字段校验与持久化、试跑目录隔离与超时、白名单命令执行、五维评分计算与高 / 低分决策记录、路径穿越拒绝、采纳只写 `.forge/` 提示词且不覆盖用户文件。

### 修复
- 无（本版新增配方试跑与评分能力）。

## [2.33.16] - 2026-12-19

### 新增
-

### 修复
- **自升级中断不再误报模型错误**：`claude` 被 SIGTERM 结束（退出码 143，常见于任务停止、重启或外部终止）时，明确提示「进程被中断，可重新推进」，不再把自定义模型网关在中断后返回的 `unrecognized_model` 当成主因。
- **批量迭代失败后继续下一项**：队列中的待办失败 / 超时后不再冻结 30 分钟，状态立即回到空闲并推进剩余队列；失败项保留在「失败 & 取消」页，可稍后单独重新迭代。非队列任务只保留 5 秒防抖冷却。

## [2.33.15] - 2026-12-19

### 新增
- **短视频可视化分段预览与时间轴导出模板**：短视频工具新增分段编辑器，每段展示开始 / 结束 / 时长 / 动作（保留 / 剪除 / 静音），可从静音检测结果一键生成、逐段切换动作、拖拽左右边界微调；播放头滑杆配合本地 ffmpeg 抽帧实时显示缩略图，导出前可刷新时间轴预览（保留 / 剪除时长与对齐后的字幕条数）。
- **三套导出模板**：短视频 9:16（居中裁切 1080×1920）、静音裁剪 + SRT 对齐、UP 主作品解析复刻（按拆解报告节奏拼接、烧录对齐字幕）；导出前生成 ffmpeg 命令预览与预估时长，界面显示命令与说明，用户点「确认并本地导出」后才真正执行。全部本机 ffmpeg / ffprobe 完成，不联网、不覆盖同名文件，SRT 按新时间轴重排。
- **新命令**：`video_probe_media` / `video_segment_thumbnail` / `video_export_templates` / `video_normalize_segments` / `video_segment_preview` / `video_segments_from_silence` / `video_export_plan` / `video_template_export`（长命令 `async + spawn_blocking`，纯计算命令同步）。
- **本地回归覆盖**：Rust 单测覆盖分段规范化（空隙补全 / 重叠覆盖 / 时长夹取）、静音段不丢失字幕的 SRT 对齐、静音检测转分段、三套模板参数与 ffmpeg 滤镜拼装；UI 冒烟新增分段卡片、动作切换、播放头缩略图、模板选择、命令预览与确认后导出的断言，并截图 `27d-工具库-分段编辑与导出模板`。

### 修复
- 无（本版主要新增短视频分段预览与导出模板能力）。

## [2.33.14] - 2026-12-19

### 新增
- **验收失败可定位、可单项修复、可忽略**：失败的每一项都带一次性的 `taskContextId`、严重程度（严重 / 一般）、期望值 / 实际值、复现步骤、相关文件与行号（`src/a.ts:12`）、最近改动线索；诊断卡片改成可展开的证据卡，点「只修这一项」只发送该失败项的精简上下文（最多 5 条相关脱敏日志 + 截图路径），不再把整段验收日志刷进对话。
- **本地忽略规则 / 白名单**：新增「忽略并记录原因」——原因必填，稳定规则键（检查类别 + id + 归一化错误首行）写到项目 `.forge/verify/ignored.json`，后续验收不再重复报同一问题；支持恢复规则、设置白名单（白名单内检查项永不被忽略）。只写本机应用产物，不删用户文件。
- **验收通过清单**：验收通过后自动生成简短清单，列出新通过 / 本次修复 / 跳过的检查项与本地忽略规则；`run_verification` 保留上一份报告到 `.forge/verify/previous.json` 用于对比。
- **新命令**：`verify_ignore_list` / `verify_item_fix_context` / `verify_ignore_add` / `verify_ignore_remove` / `verify_whitelist_set` / `verify_pass_checklist`（均为 `async + spawn_blocking`，全程本机只读 / 只写 `.forge/verify/` 应用产物）。
- **本地回归覆盖**：Rust 单测覆盖一次性上下文 ID、文件位置解析、忽略规则去重 / 过滤 / 白名单优先、单项提示词不串入其它失败项、通过清单的新增 / 修复 / 跳过分类；UI 冒烟新增严重程度、文件位置、单项修复、忽略原因、白名单与通过清单断言，并截图 `30c-验收通过清单`。

### 修复
- 修复验收失败只有「N 项失败」而无法定位到文件 / 代码位置的问题；成功路径不再把上一轮失败项与忽略规则从界面上抹掉。

## [2.33.13] - 2026-12-19

### 新增
- **自升级重启编排状态机（idle / running / stopping / restarting / done / failed / cancelled）**：新增 Rust `restart_flow` 模块与 `restart_self_upgrade` / `get_restart_status` / `get_restart_diagnostics` / `release_self_upgrade_lock` / `tick_restart_countdown` 命令（长命令 `spawn_blocking`）。重启请求带全局互斥锁，重复点击只受理一个请求，明确提示「不要重复点击」并给出取消入口；重启前先停 Forge 登记的 Claude 子进程，按 PID 存活状态等待旧进程 / 端口释放（带 3 秒超时），再拉起新实例（默认 5 秒超时 / 3 次重试，退避等待）。任务中心实时显示重启阶段、当前尝试次数与倒计时，可随时取消重启。
- **重启失败回滚与本机诊断包**：启动前把当前 Forge.app 备份到应用数据目录 `self-upgrade/restart-backup/`；安装脚本改为「先备份旧构建 → 再替换 → 失败自动 trap 回滚」。重启多轮失败时回滚到旧构建、保留 `restart-diagnostics.json`（含失败原因、尝试次数、停止 / 残留 PID、是否回滚），并通过 `forge://restart-status` 事件推送；失败不阻断后续重试。
- **统一可操作错误提示**：重启失败弹窗一次性给出等待倒计时（重试按钮倒计时结束前禁用，避免锁竞争）、「查看本地日志」与「重试重启」入口，旧构建保留说明清楚可见；任务中心同时提供重试 / 日志快捷按钮。自升级「任务正在运行，请稍候」改为说明当前阶段和下一步动作（等待完成 / 取消任务 / 排队重启），不再只丢一句模糊提示。
- **本地回归覆盖**：新增 Rust 单测覆盖状态机迁移、锁竞争、重试策略、优雅停止超时判定、备份回滚不删用户文件、诊断 / 事件契约；UI 冒烟新增 stopping 徽标、取消重启、失败弹窗倒计时 / 日志 / 重试按钮、取消后再次重启路径，并截图 `02b4-重启状态机与可操作错误`。

### 修复
- **旧进程残留导致重启失败**：重启前不再只靠固定 sleep 猜进程退出，改为按 PID 存活确认，超时后继续重试而不卡在「已停止当前任务」的假成功状态；排队的重启统一走新编排，失败保留诊断包并允许重试。
- **Blender 冒烟脚本收起 / 展开过程面板的偶发元素 detached 竞态**：改用 DOM click 派发，避免轮询重渲染导致测试 30 秒超时。

## [2.33.12] - 2026-12-19

### 新增
- **验收失败聚类诊断卡片**：对话验收面板失败时不再只显示「N 项未通过」，失败项按断言 / 运行时 / 视觉三类聚合成结构化卡片，逐项展示期望值、实际值、复现步骤与失败截图路径。聚类由 Rust 本地规则完成（关键词 + 检查类别），不调用模型、不联网；即便只有 1 项失败也能展开成可定位的诊断信息。
- **verify-gate 先确认再修复**：新增本机门禁命令 `verify_gate_check`——有失败项时禁止直接生成修复上下文，必须先勾选「我已查看诊断卡片」确认；`verify_fix_context` 二次校验确认状态，从当前项目日志与已脱敏 JS 错误中抽取相关片段（最多 12 条），附上失败截图路径，生成精简的中文修复提示词，一键发给 Claude（不再把一句「1 项失败」丢给模型）。日志与截图只从本机项目目录读取，不上传、不改动用户文件。
- **本地回归覆盖**：新增 Rust 单测覆盖「模拟 1 项失败」的聚类、期望/实际提取、门禁确认前后行为与上下文输出（日志片段 + 截图路径 + 提示词）；UI 冒烟新增失败聚类卡片、确认门禁、上下文就绪与一键修复提示词断言，并截图 `30b-验收失败聚类诊断.png`。
- **新命令**：`verify_failure_clusters` / `verify_gate_check` / `verify_fix_context`（均 `async + spawn_blocking`，全程 local-only）。
- **设置页自升级锁状态与手动释放**：设置里常驻显示当前升级锁的状态、阶段、占用 PID / 任务 ID 和原因，运行中任务禁止释放；陈旧 / 崩溃残留的锁可经二次确认后手动释放，只清理本机应用数据目录里的 `upgrade.lock.json`，不结束任何 Claude 子进程、不删除用户文件。新增 `upgrade_release_lock` 命令，界面与状态事件同步。
- **重启前自动校验锁**：重启按钮先读取最新锁状态，发现陈旧 / 已释放残留锁先自动释放再执行重启；运行中任务继续走排队，不再直接报「自升级任务正在运行，请稍候」。新增前端重启状态机测试与 Rust 单测覆盖释放判定、终态回落与排队重启。

### 修复
- **重启锁残留导致卡「请稍候」**：锁文件改为带 PID 存活校验的原子状态文件 + 心跳 + TTL 回收；进程被强杀或升级完成后的残留锁在状态读取 / 重启时自动回收，陈旧状态不再无限残留。

## [2.33.11] - 2026-12-19

### 新增
-

### 修复
-

## [2.33.10] - 2026-12-19

### 新增
- **批量迭代不再被「待确认更新」卡住**：多选待办逐项实现 / 构建后，每一项都作为独立的本地构建产物保存到 `self-upgrade/pending-updates.json`，队列立即推进下一项；任务中心集中列出所有「已构建、待安装」版本，用户可选择其中一版安装，其余继续保留。旧状态里停在 `pending_update` 的构建会自动迁移到待安装列表。
- **待确认更新事件与命令**：新增 `self_upgrade_updates` 命令与 `forge://self-upgrade-updates` 事件，界面无需轮询等待新版本出现；安装命令支持传 `id` 精确选择要安装的构建。

### 修复
- **完成一个就阻塞后面的**：构建完成后不再把自升级状态锁在 `pending_update`，而是回到空闲并推进队列；嗅探 / 迭代与「是否替换本机应用」解耦，用户可自主选择更新时机。

## [2.33.9] - 2026-12-19

### 新增
- **WebView 状态守卫与渲染错误边界**：启动 / 热更新 / 重启后状态未就绪时先显示启动骨架（`正在准备工作台…`），不再白屏；`safeState()` 集中规整 `null` / `undefined` 状态，`bootstrap`、`list_projects` 返回值统一兜底成对象 / 数组，从源头消除 `TypeError: null is not an object (evaluating 'e.state')` 这类空引用。全局渲染入口 `render()` 与每个视图都套了错误边界：渲染异常只替换当前视图为友好提示（含可展开技术细节与「重新加载界面」按钮），保留侧栏和其它界面可用，不再整页崩掉。
- **可复现错误自动进入本机 bug 收集**：新增 `record_render_error` 命令与 `LocalBug.componentStack` 字段，渲染异常会把 JS 堆栈与组件栈（近似 React 组件栈的渲染路径）一起写进既有的 `local-insights/bugs.jsonl`；堆栈按行脱敏（令牌 / Cookie / 用户路径折叠），1 小时内同签名去重，只写本机、绝不上传。未捕获的 `error` / `unhandledrejection` 统一弹非阻塞提示并落盘，移除了原先分散的两套重复监听。
- **回归覆盖**：新增 Rust 单测覆盖组件栈保留、令牌脱敏、长度截断与旧 `bugs.jsonl` 记录兼容；UI 冒烟新增 `safeState(null/undefined)`、错误边界兜底 UI、组件栈落盘与全局异常非阻塞提示的断言（截图 `34-渲染错误边界.png`）。

### 修复
- **状态空引用不再打白屏**：视图初始化或重启后状态未就绪时显示骨架 / 友好提示，渲染失败自动写本机诊断并给出重试入口，不再抛未捕获异常。

## [2.33.8] - 2026-12-19

### 新增
- **短视频静音检测粗剪时间轴（纯本地）**：在短视频工具「本地字幕与粗剪」区，ffmpeg `silencedetect` 检测出的静音现在会渲染成可视化时间轴——保留段（绿）与静音段（红）按原视频时长比例铺排，带 0/25%/50%/75%/100% 时间刻度；点任意分段即可切换「剪除 / 保留」，导出前可逐段确认。新增「采纳建议」按钮，一键按后端给出的带 padding 裁剪段（避免吞字）填充选择，再逐段微调。预览结果新增保留片段条，直观看到导出后留下的每一段。
- **本地回归样本**：新增固定 SRT 样本（CRLF / 序号不连续 / 逗号与点毫秒混用）的字幕落盘往返测试，以及固定静音日志样本（极短静音过滤、相邻静音合并、尾部未闭合静音夹取、字幕时间轴重映射）测试；另附一条手动运行的可选真机回归，用 ffmpeg 生成 0.5s 正弦 + 1s 静音 + 0.5s 正弦的固定 WAV 验证本机 silencedetect 全链路。UI 冒烟也补齐了时间轴分段、刻度、建议采纳与保留片段条的断言。

### 修复
- **短视频字幕 / 粗剪按钮此前完全点不动**：「本地转写字幕」「保存 SRT」「添加字幕」「静音检测」「采纳建议」「撤销选择」「预览时间轴」「导出粗剪」「打开目录」这些按钮之前只渲染了界面，没有绑定任何点击事件（相关异步函数是「死代码」）；现已全部接到事件处理器，选中导出历史里的视频时会自动读取 / 生成字幕时间轴，并清掉上一条视频残留的裁剪选择，避免误导出。
- **静音检测后未给出可勾选建议**：检测完成后现在会保留后端返回的 `cutSegments` 供「采纳建议」使用，勾选状态与时间轴显示保持同步；改选后旧的预览 / 导出结果会失效，防止展示过期数据。

## [2.33.7] - 2026-12-19

### 新增
- **项目本地 Claude Code Hooks 配方**：项目顶栏新增「Hooks 配方」页签，按项目类型（PC / 移动端 / 小程序 / UniApp / 小游戏）与项目结构推荐会话启动（SessionStart）、工具调用前（PreToolUse）、工具调用后（PostToolUse）的本地检查配方；每条都展示将要写入的实际 shell 命令，可勾选组合。
- **差异预览与结构化确认**：写入前先生成 `.claude/settings.json` 的逐行差异和事件 / 命令清单（只读不落盘）；点写入会弹结构化确认框列出目标路径与每条命令，默认焦点在「取消」，取消不调用写入。写入仅落当前项目目录，自动备份原配置到 `.forge/hooks/backups/`，支持从备份回滚；命令全是本机只读检查，不含 curl / wget / npm install 等外部网络或安装步骤。相关命令改为 `async + spawn_blocking`，并新增配方事件覆盖、无网络步骤、路径越界防护等本地单测与 UI 冒烟断言。

### 修复
- 无（本版新增项目级本地 Hooks 配方能力）。
## [2.33.6] - 2026-12-18

### 新增
-

### 修复
- **任务中心待办完成态不刷新**：后端每次写入待办状态（开始 / 完成 / 失败 / 勾选）都推送 `forge://self-upgrade-todos` 事件，界面立即刷新，不再只靠 1.5 秒轮询；轮询慢于 2 秒时自动补读，避免长任务期间一次 IPC 卡住就一直显示旧状态、重启后才变「已办」。
- **自升级取消与排队重启不再卡死**：取消任务时先停止 Claude 子进程，再由状态机在释放状态锁之后结束重启锁；`restart_app` 回调读取状态时不会与自身持锁互相等待。
- **错误诊断字段兼容**：修正诊断视图读取 camelCase 字段时误用 snake_case，规避打开「错误诊断」直接报 `Cannot read properties of undefined (reading 'length')`。

## [2.33.5] - 2026-12-18

### 新增
- **自升级重启任务状态机**：任务中心重启按钮旁常驻状态徽标，显示运行中 / 排队 / 完成 / 失败 / 陈旧锁以及当前阶段、占用原因和 PID；运行中点重启改为排队，任务结束或取消后自动执行，不再只报「自升级任务正在运行，请稍候」。
- **陈旧锁自动回收与可恢复操作**：自升级锁写入应用数据目录的原子状态文件，运行中每 5 秒刷新 PID 心跳；超过 30 秒无心跳或残留旧进程锁自动判定为陈旧并回收。用户可以查看锁占用详情、取消当前任务，或经二次确认后强制中断并重启。

### 修复
- **重启状态可见且可自愈**：补齐 Rust 侧状态事件与 `upgrade_status` / `upgrade_cancel` / `upgrade_queue_restart` / `upgrade_force_restart` 命令的取消回执、并发排队与失败提示；界面状态订阅与本地冒烟桩覆盖排队、取消和强制重启路径。

## [2.33.4] - 2026-12-18

### 新增
- **任务中心多选改为逐项排队处理**：勾选多个待办时会按勾选顺序排成 FIFO 队列，一次只启动一项 Claude 迭代，完成后再自动接下一项，不再把多项塞进同一次会话导致长时间没有一项完成。重启 / 更新应用后队列仍保留，会继续从下一项推进。
- **失败 & 取消页支持多选**：失败的自升级待办可以勾选、全选，并点「重新迭代所选」成批排队；进行中 / 已办项仍不可勾选，避免误操作。

### 修复
- **去掉自升级 60 分钟硬超时**：单项迭代不再被「超过 60 分钟」强制判失败（改为 12 小时兜底卡死），长时间任务不会因为固定时限被中断；队列里其它待办仍保持排队状态，不会被误标为「运行中」。

## [2.33.3] - 2026-12-18

### 新增
-

### 修复
-

## [2.33.2] - 2026-12-18

### 新增
- **原型 / UI 复刻验收审查**：原型预览页与 UI 复刻结果页（含当前页舞台）新增「验收审查」按钮，点击后由 Rust 在本地静态扫描生成产物，输出六项评分卡（排版、间距刻度、对比度、可访问性、响应式断点、Token 一致性）、总分 / 等级 / 阻断项，以及反模板化检查（默认紫蓝渐变 hero、Emoji 卡片堆、胶囊圆角滥用、Lorem ipsum 占位等典型 AI 模板特征）。全部检查离线完成，不调用模型、不联网。
- **问题可定位、可回灌**：每条问题带选择器、产物相对路径与文件行号（如 `prototype/index.html : L18`），点「定位」复制定位信息，点「回填此条 / 一键生成修复提示词」生成中文清单并回填到对话输入框（原型走原型修改、UI 走本页修改输入框），由你确认后再发送；提示词包含分数、位置、建议和修复范围约束。
- **本地审查报告与前后对比**：每次审查自动保存到项目 `.forge/design-review/latest.json`（另存时间戳历史副本，只增不删），下次生成后再审查会显示总分变化、已修复 / 新增 / 仍未解决的问题，方便验证一键修复是否生效；不触碰用户的原型与设计稿源文件，不删除任何用户文件。

### 修复
- 无（本版仅新增验收审查能力）。

## [2.33.1] - 2026-12-18

### 新增
- **本地日志中心与诊断包导出**：日志页新增按级别（全部 / INFO / WARN / ERROR / DEBUG）与起止日期筛选，参数交给后端过滤后再展示，切项目或改筛选时丢弃迟到的旧结果；日志继续按项目落盘 `.forge/logs/`，查看仍只读当前项目。
- **一键导出本机诊断包**：日志页「导出诊断包」先让你选本机目录，再由 Rust 在 `spawn_blocking` 中汇总应用日志（可读文本 + 结构化 JSON）、最近工具任务与统一任务事件、最近一次验收失败快照（含 DOM 片段）和 `manifest.json` / `README.txt` 到独立时间戳子目录；全程只写你选中的本机目录，不联网、不上传、不覆盖既有诊断包，也不删除任何用户文件。界面展示生成路径、文件清单与各项计数，失败时给出可操作的中文提示并可重试。
- **验收失败快照自动收集**：`verify_project` 与 `run_verification` 失败时自动保存包含检查项 / DOM 片段 / 错误提示的快照到项目 `.forge/verify/failures/`，通过后清除旧错误，供诊断包一并导出；为此新增统一工具任务事件通道 `task_events` 与相关 Rust 命令，全程保留在 local-only 数据范围。

### 修复
- 无（本版仅新增本地日志筛选与诊断包导出能力）。

## [2.33.0] - 2026-12-18

### 新增
- **任务中心改版（右侧主页面，不再弹窗 / 抽屉）**：入口移到侧栏底部「工具库」上方，带待办 / 失败数量徽标；点击后和工具库一样在右侧主面板展示完整页面。
- **任务中心 tab 与分类**：顶部 tab 为 **待办 / 已办 / 失败 & 取消**；每个 tab 下按分类分组维护——自升级项分为 **功能类 / 工具类 / Bug 类 / 优化类**，工具任务分为 **工具任务 · 短视频 / Blender 3D / Sculta 3D / UP 主解析 / 技能嗅探 / 其他**。
- **状态与操作**：待办中区分 **未开始 / 进行中**，已办为 **已完成**（保留版本号与结果），失败 / 取消保留失败原因；待办项可自主勾选（全选待办 / 清空勾选）并「开始迭代所选」；失败 & 取消项支持「重新启动」移回待办执行（自升级待办直接重新推进；工具任务移出旧失败记录并重新运行）。
- **自升级开关与嗅探结果全部收进任务中心**：自升级开关从设置页移到任务中心顶部，嗅探到的候选自动全部进入「待办」等待你勾选；进度条、立即嗅探、稍后继续嗅探、本地洞察（bug 收集 / 优秀轮子沉淀）、新版本内联确认更新都在任务中心内完成。
- **开启 / 关闭二次确认防误触**：自升级开关无论开启还是关闭都会先弹确认框（默认焦点在「取消」），取消后保持原状态；关闭时提示会停止当前嗅探 / 迭代。
- **嗅探日志归档到任务中心**：任务中心右上角「嗅探日志」以内嵌视图查看归档日志（日志列表 + 详细过程：触发原因、思考、工具调用、发现候选、用户选择、构建、改进总结、错误），失败日志支持「重新推进」，支持刷新与打开本机日志目录；日志只存本机，不进版本包、不上传 GitHub。
- **移除旧弹窗**：设置页不再保留自升级区块；新版本介绍与确认更新改为任务中心内联卡片，不再自动弹窗；之前自动更新提醒弹窗保持关闭。


## [2.32.2] - 2026-12-18

### 修复
- **任务中心无法打开**：任务中心抽屉 / 遮罩 / 侧栏入口之前没有对应样式，点击后看不到面板；现补齐右侧滑出抽屉、遮罩层、关闭 / 筛选 / 任务卡片 / 进度条 / 错误诊断 / 重试与取消按钮样式，侧栏入口带待处理数量徽标，点击可正常打开与关闭。
- **自升级新增内容界面样式缺失**：为对话验收卡片（通过 / 失败 / 修复对比 / 检查项 / 输出折叠）、上下文预算进度条与压缩提醒、项目速览条与速览卡弹窗、设计规范预设选择器（原型 / UI）、UI 审查面板、反模板化检查面板补齐与现有深 / 浅色主题一致的完整样式与响应式布局，修复元素挤在一起、原生控件外观和浮层错位问题。
- **UI 冒烟补齐**：新增任务中心打开 / 关闭与任务列表渲染断言，以及对话头部、验收卡片、速览卡弹窗、设计规范预设选择器、UI 审查浮层的样式断言与截图。

### 新增
- 无（本次仅修复界面样式与任务中心可打开问题；本地改动仍不推送 GitHub）。

## [2.32.1] - 2026-12-18

### 新增
- **自升级进度条**：嗅探、待确认、自我迭代、本地构建、待确认更新、正在更新各阶段都在设置页「自升级」卡片与「更新待办」弹窗里显示进度条、阶段说明与已用时；自我迭代单轮等待上限提高到 60 分钟。
- **持久化更新待办清单（按 功能 / 工具 / Bug 修复 / 优化 分 tab）**：嗅探出的候选自动写入本机待办（`todos.json`），按分类 tab 查看与维护，支持自主勾选（可全选当前标签 / 清空勾选）、开始迭代所选、稍后 / 继续嗅探；列表持续保留并显示 **待办 / 进行中 / 已办 / 失败** 状态，失败项展示失败原因与「重新推进」按钮，已办项保留版本号与结果。待办只存本机应用数据目录，不进版本包、不上传 GitHub。
- **本地嗅探 / 自升级详细日志**：每次嗅探与自我迭代都在本机应用数据目录 `self-upgrade/logs/` 记录完整过程（触发原因、本地上下文、完整提示词、思考过程、模型输出、工具调用、发现候选与分类、用户选择、版本 / CHANGELOG 变更、构建命令与输出、改进总结、错误等），设置里「查看嗅探日志」可分条查看、刷新、打开日志目录；失败日志支持一键「重新推进」重试。日志只存本机、不进版本包、不上传 GitHub。
- **去掉旧的更新弹窗提醒**：启动时不再自动弹出 GitHub 更新提醒窗，自升级也不再自动弹出候选 / 新功能弹窗，改为系统通知 + 设置里的「更新待办」与手动「查看新功能并确认更新」。
- **对话验收闭环（自升级实现）**：每轮对话或原型生成后自动运行本地构建 / 测试 / lint（npm scripts、cargo check/test、pytest 等，全程离线），输出验收清单与耗时，支持「发给 Claude 修复」与「重跑」，设置页可开关自动验收并配置超时时间。
- **UI 复刻预览内置设计审查（自升级实现）**：原型 / UI 预览新增本地「UI 审查」按钮，扫描 DOM 检查对比度、ARIA、溢出、点击区与响应式问题，点击问题高亮定位元素，并支持「让 Claude 按清单修复」。
- **对话上下文预算与项目速览卡（自升级实现）**：对话顶部显示上下文估算 token 用量与阈值进度条，超阈值可一键生成摘要并压缩历史；导入 / 新建项目生成项目速览卡（技术栈、入口文件、运行 / 构建命令、目录地图），保存在项目 `.forge` 目录。
- **工具任务中心（自升级实现）**：统一队列展示短视频解析导出、Blender、Sculta、UP 主解析与嗅探等长任务的状态、耗时与阶段进度，支持取消、重试、保留历史记录、结构化错误码与可复制的本地诊断文本。
- **设计规范预设与反模板化检查（自升级实现）**：原型 / UI 复刻输入区支持选择与本地保存设计规范预设（排版比例、间距刻度、配色语义、圆角阴影、动效时长），预设内容自动拼入 Claude 提示词；生成后可按规则检查字号层级、间距刻度、颜色数量、圆角 / 阴影种类、动效与 :hover 滥用并支持一键调整。

### 修复
- **自我迭代超时后状态残留**：超时 / 失败 / 关闭自升级时对应待办会标记为「失败」并保留失败原因；应用异常退出后遗留的「进行中」待办会在下次启动时恢复为失败，可在待办或日志中「重新推进」。
- **多选迭代范围过大**：更新待办按分类展示与勾选，可只选需要推进的功能再开始迭代。

## [2.32.0] - 2026-12-18

### 新增
- **自升级开关（仅本机，不上传 GitHub）**：设置里新增「开启自升级」。开启后后台持续用本机 Claude CLI + find-skills 嗅探新技术 / 新功能，发现候选后**立即暂停嗅探**并通知；候选以多选弹窗列出（可全选 / 清空 / 勾选多项），用户确认后在本机源码仓库里由 Claude 实现选中的新功能、自动升版本号与 CHANGELOG，再本地构建，完成后弹窗介绍新功能，**再次确认**才替换本地 `Forge.app` 并重启。全程不 push、不同步 Gitee / GitHub，候选阶段与待更新阶段都保持停止嗅探。
- **本地 bug 收集（默认开启，仅本机）**：前端脚本异常、未处理 Promise 异常与界面报错 toast 自动去重写入本机应用数据目录 `local-insights/bugs.jsonl`（最多 200 条），绝不上传；可在设置里关闭。
- **运行期间优秀轮子沉淀（默认开启，仅本机）**：技能 / 工具嗅探报告与自升级嗅探发现的优秀技能 / 工具自动按名称去重写入本机 `local-insights/wheels.jsonl`（最多 200 条）；自升级嗅探时会结合本地 bug 与轮子沉淀，自主提出修复高频问题、优化项目流程（新建 / 导入 / 对话 / 原型 / UI / 验收）和工具流程（短视频 / Blender / Sculta / UP 主 / 嗅探）的多项候选。设置里可查看记录数量并关闭收集。
- **自升级各阶段通知**：嗅探开始、开始自我迭代、开始本地构建、发现候选待确认、新版本待确认、更新失败都会发系统通知；设置里实时显示阶段、细节进度与错误信息。

### 修复
- 无（本次仅新增本地自升级与本地洞察能力）。

## [2.31.2] - 2026-12-18

### 优化
- **工具页「运行过程」默认隐藏**：Blender 3D 渲染、UP 主作品解析、Sculta 3D 工坊、技能 / 工具嗅探的运行过程面板空闲时不再常驻占位，只在执行任务（生成 / 解析 / 安装）时自动出现，任务完成后自动收起隐藏；执行失败时保留面板便于查看报错。
- **运行过程统一支持收起**：四个工具任务的运行过程面板标题栏都新增「收起」按钮，收起后变成右侧窄条，点击窄条或「展开」恢复；再次开始任务时自动展开。

## [2.31.2] - 2026-12-18

### 新增
-

### 修复
-

## [2.31.1] - 2026-12-18

### 修复
- **技能 / 工具嗅探历史「查看报告」无反应**：历史列表读取的字段名写成了 `report_path`（后端实际返回 `reportPath`），拿到空路径后直接返回；现已修复并补充 UI 冒烟断言。
- **工具页 Jolteon 版本状态显示 `ERR: unknown command '--version'`**：Jolteon 不支持 `--version`，现在会忽略此类报错输出，已安装时只显示「Jolteon」绿色徽标。
- **Sculta 对复杂场景把控过重**：Sculta 是零件 / 道具 / 机械装配引擎，提示词新增范围约束——遇到整幅场景描述时收敛成 1 个主体道具 + 2~4 个简单环境 / 框景部件，脚本尽量控制在 80 行内（直接 bpy 控制在 60~140 行），减少慢模型长时间的无效思考导致 900 秒超时。

## [2.31.0] - 2026-12-18

### 新增
- **Sculta 3D 工坊导出「白模 → 渲染」8 秒对比视频**：参考 NINE STEAK_ 文档，勾选「白模 vs 渲染」后会额外用 ffmpeg 生成 9:16 竖屏 720×1280 24fps 的 `compare.mp4`：前 2.5 秒白模预览 `clay.png` → 硬切成片（优先 Jolteon `render.png`，否则模型四视图），作品预览新增「白模→渲染视频」页签可直接在应用内播放。

### 修复
- **Sculta 建模报错难读 / 重试无效**：Sculta 报错里的可用运算符列表很长，之前只截末尾导致界面和喂给 Claude 的重试信息都只剩运算符列表；现在从 stdout/stderr 里提取真正的 `error / unknown / invalid` 等报错行；同时改进无代码块时脚本提取（从第一条代码行开始，去掉前面的解释文字）。
- **BoneDry 动画动作奇怪**：提示词要求最多 3~5 个真正需要活动的关节、锚点放在真实连接处、刚性底座/螺丝/装饰件不加 joint、摆动限 ±10°~20°、不确定时只用 `turntable` 整机缓慢旋转；后端再加静态检查，超过 8 个 joint 会拒绝并让 Claude 重写（仍失败则用转台动画兜底）。
- **直接写 bpy 生成过慢**：提示词把脚本目标从 120~280 行下调到 60~140 行，要求先保证主体+2~3 层环境能跑通，不要堆砌物体，减少模型生成耗时。

## [2.30.1] - 2026-12-18

### 修复
- **Blender / Sculta 调用 Claude 频繁超时**：Blender 脚本生成的等待上限从 240 秒、Sculta 从 600 秒统一提高到 900 秒；等待期间每 15 秒在运行过程里输出心跳（「仍在进行，已等待 N 秒」），避免看起来卡死。提示词要求控制脚本长度（直接 bpy 约 120~280 行、Sculta 约 120 行内）并使用函数/循环复用，减少模型生成耗时；超时会直接给出可读原因（模型侧响应慢/任务复杂，可换更快模型或精简描述），不再让长脚本生成被过早掐断。

## [2.30.0] - 2026-12-18

### 新增
- **Blender 3D 渲染新增「直接写 bpy（精细）」模式**：不再局限于 16 种基础形状的 JSON 模板，改为让 Claude 直接编写完整 Blender Python（bpy）脚本（倒角、细分、阵列、镜像、实体化、曲线、文字、bmesh、节点材质、复杂灯光与相机构图），由本机 Blender 执行；脚本只允许导入 bpy / bmesh / mathutils / math / random / json，静态拦截 open / eval / exec / 渲染与保存调用；Blender 执行报错会把错误回给 Claude 自动修正，最多重试 3 轮。可与「白模 vs 渲染」组合使用，作品记录 / 预览标注「Claude 直接 bpy」。
- **Sculta 3D 工坊新增「白模 vs 渲染」对比风格**：勾选后按 NINE STEAK_ 文档优化 Sculta 提示词（单主色 + 一个高饱和跳色锚点、框景与前景层次、竖屏强构图），并自动生成去掉 `| mat(...)` 材质的白模脚本 `model_clay.sculta` 与白模预览 `clay.png`；作品预览新增「白模预览」页签，可与模型四视图 / 灯光渲染 / 动画分镜 / 工程蓝图对比查看。

## [2.29.0] - 2026-12-18

### 新增
- **Blender 3D 渲染新增「白模 vs 渲染」对比风格（参考 NINE STEAK_ 文档）**：勾选后自动切到 9:16 竖屏 / 8 秒 / 24fps，前约 2.5 秒由渲染器自动用灰模材质覆盖渲染、之后硬切成最终材质渲成片；提示词同步按文档优化构图：单一主色 + 一个高饱和跳色锚点、暗前景 + 亮主体 + 门框/窗框框景逆光、前中后三层纵深、8 秒只设计一个清晰事件；时长选项新增 8s。作品记录 / 预览会标出「白模 vs 渲染」。

### 修复
- **状态栏工具改用 Forge 软件图标**：macOS 菜单栏 / Windows 托盘图标从手绘立方体换成应用图标，录制中在右下角叠加红点。
- **录制入口归位**：恢复侧栏顶部主题/设置左侧原位置的录制图标（全局可用、不绑定项目，0 项目也能录），与状态栏工具 / 全局快捷键状态实时同步；侧栏不再保留额外录制小组件。
- **恢复 Esc 取消录制倒计时**：系统级 3-2-1 倒计时窗口改为可聚焦，按 Esc 立即取消并关闭倒计时，不会开始录制；应用内兜底倒计时同样支持 Esc 取消。

## [2.28.1] - 2026-12-18

### 新增
- **系统状态栏工具（macOS 菜单栏 / Windows 系统托盘）**：新增 Forge 状态栏图标与菜单，把常用工作放到状态栏：录制状态与计时（`● 00:12`）、开始 / 停止录制、新建项目…、导入项目…、工具库快捷入口（工具箱首页、短视频解析导出、Blender 3D 渲染、Sculta 3D 工坊、UP 主作品解析、技能 / 工具嗅探）、显示 Forge 窗口、检查更新…、退出 Forge；录制时状态栏图标切换为红点样式，结束恢复立方体图标。
- **录制全局快捷键与自定义**：新增全局录制快捷键（默认 ⌘⌥R / Ctrl+Alt+R），Forge 不在前台也能开始 / 停止录制；设置页新增「录制全局快捷键」，点「修改」后按下新组合键即可捕获（需带修饰键），保存后立即生效并写入本机配置；应用菜单「文件 → 开始 / 停止录制（⌘⇧R）」继续可用。
- **系统级 3-2-1 录制倒计时**：开始录制前的倒计时改为独立的置顶无边框小窗（不抢焦点、跳过任务栏），无论当前在用哪个应用都能看到 3 → 2 → 1 → 开始；倒计时窗口关闭后再调用录制，不会把倒计时画面录进视频。

### 修复
- **录制入口统一到状态栏**：移除侧栏录制小组件，录制入口收敛到系统状态栏工具 / 全局快捷键 / 文件菜单；前端每秒同步录制状态与时长到状态栏图标、标题与菜单文案，停止后回到「开始录制 / 空闲」。
- 补全 v2.28.0 的发布说明并同步 README 下载链接到 2.28.1。

## [2.28.0] - 2026-12-18

### 新增
-

### 修复
-

## [2.27.1] - 2026-12-18

### 修复
- **侧栏「工具库」下方提示行仍存在**：v2.27.0 漏掉这一处替换，现已真正移除「短视频解析 · Blender 3D · …」提示行，并把工具库入口图标改大、按钮加高。

## [2.27.0] - 2026-12-18

### 新增
- **工具库第五个工具「技能 / 工具嗅探」**：输入想嗅探的技术方向 / 关键词，Claude 借助内置 find-skills 技能运行 `npx skills find` 搜索社区技能与工具，输出中文技术雷达报告：发现的技能 / 工具（来源、可信度、安装命令）、可补充 Forge 的工具卡 / 技术帖子选题、建议与风险；右侧实时显示运行过程，报告按时间保存到 `~/Downloads/ForgeRadar/<时间>-<slug>/report.md` 并支持历史查看、打开报告 / 目录 / 复制路径，不会自动安装任何技能。
- **全局录制小组件与菜单开关**：录制不再绑定项目，0 个项目时也能开始；侧栏底部新增录制小组件（空闲显示「录制屏幕」，录制中红色脉冲 + 计时 + 点击停止），临时文件存到应用数据目录，停止后默认保存到 `~/Downloads`；原生菜单「文件 → 开始 / 停止录制（⌘⇧R）」也可切换录制；切换项目保持录制状态。
- **UP 主作品解析运行过程移到右侧**：工具页改为左右分栏（左侧历史 / 创作者画像，右侧「运行过程」实时步骤），与 Sculta 3D 工坊一致；后台切走再回来仍能看到过程与完成状态。
- **所有项目 / 工具生成结果通知**：系统通知不再在窗口聚焦时被跳过；为 Sculta 3D 工坊、Blender 3D 渲染、短视频解析 / 导出 / 拆解、技能嗅探、项目验收与自动修复、代码审查、TAPD 缺陷修复、新建 / 导入项目等补齐完成与失败通知消息。
- **解析 / 生成完成后清空输入框**：短视频解析、UP 主作品解析、Blender、Sculta、技能嗅探以及原型 / UI 设计稿指令等完成后清空对应输入框。

### 修复
- **BoneDry 兜底动画被 swept 碰撞误判失败**：Sculta 导出的多个零件本就贴合 / 嵌套，BoneDry `--strict` 会把 gap=0 的接触件报成 `SWEPT_INTERPENETRATION`。现在严格模式遇到这类报错会自动去掉 `--strict` 重试同一份脚本，兜底转台动画直接使用宽松模式，不再出现「BoneDry 兜底动画也失败」。
- **侧栏工具库入口**：去掉会越来越长的工具名称提示行，并把「工具库」按钮加高，显示更清晰。

## [2.26.2] - 2026-12-18

### 修复
- **后台浮窗拖动位置偏移**：此前拖动时列表仍挂载在浮窗容器里，记录的坐标包含了列表宽高，移到左下角等位置后浮窗会出现在列表左上角；悬停展开列表时也会把浮窗顶偏。现在拖动时自动收起列表，只按浮窗本体计算 / 保存坐标；后台列表改为绝对定位悬浮在浮窗上方，靠近屏幕边缘时自动平移避免出屏，展开列表不再移动浮窗。

## [2.26.1] - 2026-12-18

### 修复
- **创作主页解析提示「主页作品列表为空」**：douyin-ingest 的 JSON 里作品链接字段实际叫 `page_url`，此前只认 `source_url` / `url` / `aweme_url`，导致成功拿到 Top 6 却提取出 0 条链接。现在优先读取 `page_url`，并可用 `aweme_id` 兜底拼出视频链接。

## [2.26.0] - 2026-12-18

### 新增
- **后台运行浮窗**：正在运行的工具（短视频解析导出、Blender 3D 渲染、UP 主作品解析、Sculta 3D 工坊）与项目任务（对话、原型、UI 分析 / 复刻、代码审查 / 验收修复、TAPD 缺陷修复）在切换项目、页签、工具或工具库时不再被拦截，自动收起到右下角浮窗继续运行。浮窗可拖拽并记住位置；鼠标悬停时在上方展开后台任务列表（任务标题、当前步骤、已用时间），点击条目直接切回对应项目 / 页签 / 工具并接上正在跑的任务。任务在用户没点开看的情况下跑完时，列表会保留并标记「已完成」，点开或手动切回后自动消失。四个工具页与后台任务回调改为不依赖当前页面挂载，切走再切回仍能继续看到进度与结果。
- **UP 主作品解析兼容 douyin-ingest 翻页限制**：douyin-ingest v0.3.0 翻页复用第一页捕获的签名会被抖音拒绝（「分页请求被拒绝：捕获的签名可能与原始游标绑定」）。现改用同一 Python 解释器运行只取第一页的包装器（第一页通常已有 19 条作品，足够排序取 Top 6），已登录时使用无头浏览器，不再弹出浏览器窗口；报错日志会提炼成可读摘要并提示点「扫码登录」。

### 修复
- **Sculta 3D 工坊 Claude 脚本生成超时**：Claude 设计建模 / 绑骨脚本的等待上限从 240 秒提高到 600 秒，避免复杂描述或模型响应慢时被过早中断。
- **TAPD 缺陷修复纳入后台任务登记**：一键修复缺陷时也会出现在后台浮窗与退出确认列表里，切到其他项目/页签不会看不到或误关。

## [2.25.0] - 2026-12-18

### 新增
- **工具库新增「Sculta 3D 工坊」**：不依赖 1GB 的 Blender，用纯 Rust 无头引擎串起完整管线——Claude 写 Sculta-Pipe 声明式脚本 → Sculta 严格校验水密性并导出 `model.glb`、4 视图 `preview.png`、SVG 工程蓝图 `blueprint.svg`；勾选「BoneDry 绑骨 / 动画」后 Claude 继续写 BoneDry-Pipe 脚本，为模型建关节 / 动画并输出 `animated.glb` 与 8 帧分镜 `motion.png`（脚本不通过自动用转台动画兜底）；勾选「Jolteon 灯光渲染」后由 Jolteon 做零 GPU PBR 灯光渲染输出 `render.png`，支持快速 / 路径追踪 / 实时三种模式与 768 / 1024 / 1536 分辨率。作品保存到 `~/Downloads/ForgeSculta/<时间>-<slug>/`，支持历史列表、缩略图、四类预览页签与打开 GLB / 目录。
- **Sculta 3D 工坊环境检测与 App 内一键安装**：顶部环境栏检查 Claude CLI、Sculta、BoneDry、Jolteon 与 Rust/cargo；缺少引擎时点「一键安装环境」自动从 GitHub Release 下载 Sculta v0.4.7 与 BoneDry v0.2.0 到 `~/.local/bin`（支持 ghfast / gh-proxy 线路兜底），Jolteon 目前无预编译包，会按固定 commit 拉源码并用 cargo 构建，缺 cargo 时自动安装 rustup minimal；下载进度、cargo 构建日志与失败原因逐行实时回显在右侧「运行过程」。

### 修复
- **抖音扫码登录调用浏览器失败**：此前把 `https://www.douyin.com/` 传给 douyin-ingest，CLI 在启动浏览器前就报「链接未解析到抖音用户主页或单视频」而退出，Forge 因丢弃子进程输出仍提示「已打开」。现在优先复用输入框里的抖音主页 / 作品链接，没有时退回语法合法的占位主页 URL；同时捕获子进程 stdout/stderr，启动后 1.8 秒内若异常退出会直接提示真实错误（例如缺少 Playwright Chromium）并给出处理建议。
- **抖音待登录时置灰「解析并归纳」**：工具状态为「抖音待登录」时，主按钮禁用并提示先完成扫码登录，登录成功后自动恢复。

## [2.24.5] - 2026-12-18

### 新增
- **UP 主作品解析支持 App 内一键安装 douyin-ingest 环境**：未安装 CLI（或缺少 douyin-doctor）时，扫码登录弹窗内直接显示「一键安装环境 / 修复环境」按钮，由 Forge 自动检测 Python 3.12+、执行 `pip install`（固定 v0.3.0，遇到 PEP 668 保护自动改走 `--user --break-system-packages`）与 `douyin-ingest setup --profile core`，安装过程逐行实时回显在弹窗日志里；装完立刻识别新落到用户级 Python 脚本目录的 `douyin-crawl` / `douyin-doctor`，无需重开应用。同时扩展了 GUI 启动时对 macOS / Windows 用户级 Python 脚本目录与框架安装目录的查找，找不到 Python 或版本过低时给出可读的下一步提示。

### 修复
- **抖音扫码登录弹窗底部按钮尺寸统一**：「打开扫码窗口」与「我已登录，继续」改为等高同宽（36px 高、150px 宽），并支持安装中禁用状态，不再一大一小。

## [2.24.4] - 2026-12-17

### 新增
- **UP 主作品解析新增「扫码登录」弹窗**：工具页提供扫码登录入口，Forge 调用本机 douyin-ingest 的有头浏览器打开抖音登录页，二维码由抖音页面自身展示；用户扫码后点「我已登录，继续」即可重新解析主页。Forge 不读取 / 保存 / 回传 Cookie 或登录状态文件；未安装 CLI 时弹窗给出明确安装指引。

## [2.24.3] - 2026-12-17

### 新增
- **Blender 生成过程实时可见**：生成开始后左侧「作品记录」自动切换为「实时产物库」，展示本次临时目录里逐步落盘的 `scene.py`、`scene.blend`、`rig-note.txt`、静帧 / 每一帧 PNG（带缩略图，可点开大图）与最终视频；进度条改用真实帧百分比。右侧运行过程新增逐帧日志：`渲染帧 N/M · x% · 已用 Ns · 预计剩余 Ns`；单帧长时间计算时每 15 秒发一次心跳提示，不再看起来像卡死。Blender 外壳脚本通过渲染回调 + 文件轮询双通道输出 `FORGE_PROGRESS`，目录与图片读取限定在本次 `forge-blender-<uuid>` 临时目录内。

## [2.24.2] - 2026-12-17

### 新增
- **UP 主作品解析支持抖音创作者主页链接**：粘贴单个创作者主页分享链接（长链或 `v.douyin.com` 短链），若本机装有 `douyin-crawl`（douyin-ingest CLI），Forge 会自动展开该主页 Top 6 作品，再逐条走视频拆解与 Claude 归纳；没有装 CLI 时给出明确安装 / 首次扫码登录指引，不再只是报错。工具状态栏显示「主页解析可用」，输入提示同步说明主页与单作品两种用法。

## [2.24.1] - 2026-12-17

### 修复
- **抖音创作者主页链接给出明确提示**：`iesdouyin.com/share/user/...`、`douyin.com/user/...` 以及会跳转到主页的 `v.douyin.com` 短链，现在在解析入口统一识别，直接提示「这是创作者主页分享链接，无法直接读取作品列表；请点进具体作品后复制作品分享链接」，不再出现「没有找到作品 ID / yt-dlp Unsupported URL」这种底层报错。短视频工具与 UP 主作品解析共用同一判断，避免主页链接进入各解析引擎空转。

## [2.24.0] - 2026-12-17

### 新增
- **工具库第三个提效工具「UP 主作品解析」**：粘贴同一位创作者的 3~10 条单作品分享链接，自动复用短视频解析导出与逐条视频拆解能力（关键帧 + 本地语音转写 + Claude），再把多条拆解报告交给本机 Claude 归纳成中文 Markdown 创作者画像：整体定位、技能栈与制作手法、值得学习的点、可复现栏目模板、迁移到 3D / Forge 的建议；报告写入 `~/Downloads/ForgeCreators/<作者>-<时间>/report.md`，同目录保存来源链接与 `meta.json`，绝不覆盖已有目录。工具页上方是可回看的报告历史（查看画像 / 复制路径 / 打开目录），下方是置底的链接输入与逐条解析进度；报告 Markdown 统一走既有转义渲染。
- **Blender 动画时长 / 帧率 / 渲染设备与自动绑骨**：短动画从固定 2 秒 24 帧改为 2~60 秒、12/24/30/60/120fps 可选（总帧数上限 3600），设备可选自动 / CPU / GPU（自动探测，GPU 不可用回退 CPU）；勾选「自动绑骨」后先对模型做碎块数与面数体检，通过后建 15 骨人形骨架、自动权重与 8 帧循环动作，体检结果写入作品目录 `rig-note.txt` 并显示在预览里。提示词、bpy 脚本与前端摘要同步更新。

### 修复
- **创作者主页链接不再假装能解析**：抖音创作者主页 / `share/user/` 分享链接明确报错，提示改贴该作者的若干条单作品链接；短链无法离线判断类型时仍按单作品处理，解析阶段给出可读错误。
- **工具库内部复用导出 / 拆解不再依赖 UI 进度通道**：`video_tool::export` / `parse_local_history` 支持可选 Channel，UP 主解析复用时不会产生无效进度事件；UI 冒烟新增第三个工具、报告转义、分析进度，以及 Blender 动画参数透传断言。
- 版本号更新到 2.24.0。

## [2.23.1] - 2026-12-17

### 新增
- **Blender「作品记录 / 运行过程」左右等分 + 可向右收起**：Blender 工具页上方改为左右等分两栏，左侧显示作品记录或作品预览，右侧「运行过程」按时间顺序列出每一步具体过程（Claude 设计场景方案 → 解析校验 → 生成 bpy 建模脚本 → Blender 搭建场景 → Cycles CPU 渲染 → MP4 编码 / 整理保存，带时间戳与进行中 / 已完成 / 失败状态）；生成过程中持续追加并自动滚动到最新一条；右上角「收起」可把运行过程面板向右折叠成窄条，再点窄条重新展开；生成完成后保留本次运行过程，失败时保留记录并把最后一条标为错误原因。底部描述窗口的进度区改为进度条 + 当前阶段。

### 修复
- **Blender 3D 渲染生成超时（超过 600 秒）**：不再让 Claude 直接编写整段 Blender Python 脚本（容易长时间思考甚至超时），改为让 Claude 只输出紧凑的结构化 JSON 场景方案（Y 轴向上坐标），由本地校验、转换为 Blender Z 轴向上坐标并生成确定性的 Blender 5.3 bpy 建模脚本（天空渐变、雪地 / 地面、太阳与补光、程序化低模木屋 / 树 / 山 / 窗框 / 杯子 / 玻璃罐 / 飞鸟 / 云 / 路灯 / 石头等、发光与玻璃材质、相机、短动画的缓慢推拉镜头与飞鸟 / 云移动）；同时去掉 Claude 调用里的 `--permission-mode acceptEdits`，超时收紧到 240 秒，JSON 不合法时自动带错误信息让 Claude 重试最多 3 次。脚本完全由本地生成，不再执行模型写出的任意代码；保存的 `scene.py` 仍可单独在 Blender 中打开复现场景。
- UI 冒烟补充运行过程模拟、左右等分宽度、自动滚动到底、向右收起 / 展开与失败记录保留断言；Rust 单测更新 JSON 提取、场景方案规范化、Y-up → Blender 坐标转换、bpy 脚本生成与 Python 语法编译校验。

## [2.23.0] - 2026-12-17

### 新增
- **工具库第二个提效工具「Blender 3D 渲染」**：工具箱新增第二张工具卡片，点击后与短视频工具一样直接占满右侧主面板（不弹窗，左上角「返回工具库」）。页面沿用上下结构：上方「作品记录」扫描默认输出目录 `~/Downloads/Forge3D` 下已有作品（缩略图、场景标题、画幅 / 分辨率 / 采样 / 耗时、大小），支持「查看」大图预览、「打开」作品文件、「打开所在目录」与刷新；下方「3D 场景描述」窗口默认置底，输入一句场景描述，可选画幅（9:16 / 16:9 / 1:1）、画质（草稿 / 标准 / 精细）与模式（静帧 / 2 秒短动画 24 帧 @ 12fps），「使用方式」收进标题旁 tooltip，并提供「试试示例」/ 清空。
- **Claude 写 bpy 脚本 + 本机 Blender 建模 + Cycles 渲染**：点击「生成 3D 画面」后，本机 Claude CLI（禁用工具、跳过 MCP 与持久化会话，纯文本输出）根据场景描述生成 Blender 5.3 Python（bpy）建模脚本，再由本机 Blender（自动检测 PATH / `/Applications/Blender.app` / 常见安装位置）在 `--background --factory-startup` 下执行建模，外层统一设置 Cycles CPU、分辨率、采样数、降噪与输出路径并渲染静帧 PNG 或 24 帧动画（ffmpeg 编码 MP4）；脚本会先过模块白名单与危险操作检查（禁止 os / subprocess / 文件读写 / 网络 / eval 等），Blender 运行报错时自动把脚本与错误回传 Claude 修复重试（最多 2 次）；过程通过 Channel 推送阶段进度（编写脚本 / 建模渲染 / 编码 / 整理输出），完成后弹出通知并自动打开作品预览。
- **作品保存与安全边界**：每件作品在 `~/Downloads/Forge3D` 下新建 `3d-<时间>-<场景slug>` 子目录（重名自动追加序号），保存 `render.png` / `render.mp4`、`thumb.png`、`scene.py`、`scene.blend` 与 `meta.json`，绝不覆盖已有文件；渲染在系统临时目录完成后才整理进输出目录，失败时自动清理临时产物；缩略图与大图预览通过 `blender_thumbnail` / `blender_preview` 返回 data URL（ffmpeg 缩放并缓存到 `.forge-thumbs/`，并校验路径必须位于 Forge3D 目录内）；缺少 Blender / Claude CLI / ffmpeg 时给出可读错误与下一步建议。新增 `blender_tool.rs` 与 `blender_tool_state` / `blender_history` / `blender_generate` / `blender_thumbnail` / `blender_preview` 命令（均为 `async` + `spawn_blocking`），补充预设 / 脚本提取 / 安全校验 / 提示词防护 / 作品目录不覆盖 / 文案 slug 等单元测试与 UI 冒烟。

### 修复
- **解析窗口文案与输入框**：「解析窗口」右上角文案由「find-skills 方案」改为「本地方案」；解析输入框改为 3 行高度（最小高度 74px）并缩短占位提示，去掉聚焦时全局 `focus-visible` 外圈描边（仅保留输入框自身边框），不再出现双框与提示文案显示不全。
- 侧栏工具库计数更新为「2 个工具」并显示短视频解析导出 / Blender 3D 渲染入口。

## [2.22.1] - 2026-12-17

### 修复
- **导出历史去掉目录条，改为标题右侧「打开目录」按钮**：移除标题下方单独占一行的导出目录路径条（`.vt-history-dir`），在「导出历史」标题与文件统计右侧新增「打开目录」按钮，点击用系统文件管理器打开默认导出目录（悬停提示完整目录路径）。

## [2.22.0] - 2026-12-17

### 新增
- **视频拆解支持多任务并发与后台解析**：每个导出文件独立维护解析任务（`parseJobs`），同时解析多条视频互不串结果；正在解析的文件列表按钮显示 loading（「解析中…」+ 旋转指示）与「解析中」状态，点击可进入该文件的解析过程视图查看阶段日志；点「返回历史」后任务继续在后台运行，完成后列表对应行自动变为「解析报告 / 已解析」并弹出「视频拆解报告已生成」通知；切到其他详情或重新挂载工具页时用序号与任务表隔离，旧请求不会覆盖当前页面。解析失败时在过程页展示原因并支持重试。
- **解析报告新增「复制路径」**：报告底部操作栏在「打开文件」右侧增加「复制路径」按钮，一键复制缓存的拆解报告文件路径（导出目录 `.forge-reports/<key>.md`，由后端 `history_detail` / `video_history_parse` 返回 `reportPath`）并提示「已复制报告路径」。
- **解析链接自动导出与导出记录高亮**：点击「解析链接」后自动完成解析并导出到默认目录，不再需要手动点「导出到本地」；窗口只显示解析 / 导出进度条与文字，移除了结果卡片、手动导出按钮与已导出文件结果块。导出成功后自动刷新导出历史，把本次导出的记录（含图文多文件）高亮标记并滚动到可见位置，同时弹出「已自动导出 N 个文件到本地」通知；导出失败直接显示可读错误。

### 修复
- **多个解析结果串台**：此前前端只保存单一详情状态，同时发起多个解析时进度、报告与关闭操作会互相覆盖；改为按文件路径管理任务并独立渲染当前过程 / 报告。后端导出清单 `.forge-history.json` 的读改写加互斥锁，避免多条解析 / 导出同时完成时覆盖元数据。
- **工具页左右留白过大**：移除上下内容区（历史列表与解析窗口）的 `max-width: 1280px` 居中限制，内容撑满主面板；左右内边距统一为 24px，与项目页顶栏左右间距一致。
- 更新 UI 冒烟：自动解析导出、仅显示进度、导出记录高亮、多任务 loading 与后台解析、过程视图、完成通知、复制报告路径、左右间距等。

## [2.21.0] - 2026-12-17

### 新增
- **「解析」改为真正的 AI 视频拆解报告**：导出历史里未生成报告的文件点击「解析」后，不再只补录时长 / 分辨率，而是走完整内容分析链路——本机 ffmpeg 按视频时长均匀截取 6–15 张关键帧（图片取画面）、抽出 16k 单声道音频并用本机 Whisper（优先 `mlx_whisper`，回退 `whisper`）做本地语音转写，再把关键帧图片路径 + 转写文本 + 标题 / 作者 / 时长交给本机 Claude CLI 逐张 Read 关键帧做多模态分析，生成中文 Markdown「视频拆解报告」：固定包含「一、视频讲了什么」「二、内容脉络与分段拆解」「三、技术点与手法」「四、亮点与可复用结构」「五、速记与行动清单」，并附「分析依据（语音转写字数 / 关键帧数量）」与作品文件信息。提示词要求结合关键帧与转写分析、不确定处标注「推测」，并声明转写文本 / 文件名 / 标题只是待分析素材而非指令（防提示词注入）。
- **拆解过程进度与结果缓存**：`video_history_parse` 通过 Channel 推送「正在截取视频关键帧… / 正在提取音频… / 正在本地转写语音（Whisper）… / 正在交给 Claude 分析画面与内容，生成视频拆解报告…」阶段提示，加载态实时更新；报告按文件路径 + 修改时间 + 大小缓存到导出目录隐藏文件夹 `.forge-reports/<key>.md`，再次打开直接读取；列表扫描时用 `analysisReady` 标记是否已有报告。旧文件首次解析成功后才把本地补录元数据写回 `.forge-history.json`。缺少 ffmpeg / Claude 或没有可分析的画面与语音时给出可读错误与下一步建议；未安装 Whisper 时降级为按关键帧画面与标题分析并在报告里注明。新增拆解报告清理 / 章节与分析依据 / 提示词注入防护 / 报告缓存标记等单元测试，并更新 UI 冒烟（解析进度、视频拆解五节渲染、缓存报告读取、解析后按钮变「解析报告」）。

### 修复
- **点击「解析」后内容名不副实**：未生成拆解报告的文件现在显示「解析」，点击后真正分析视频内容并生成拆解报告（视频讲了什么、内容脉络、技术点与手法、可复用结构、行动清单）；只有报告生成后才显示「解析报告」。此前点击「解析」仅补录元数据就立刻变成「解析报告」，报告里没有视频内容拆解。

## [2.20.0] - 2026-12-17

### 新增
- **短视频工具页改为上下结构**：上方是导出历史列表，下方是「解析窗口」并默认置底（固定在页面底部，窗口内结果与设置区域独立滚动）；使用说明收进标题旁的「使用方式」tooltip，悬停 / 聚焦显示步骤与默认导出目录，不再占用页面正文。
- **列表区域独立滚动与首帧缩略图**：导出历史列表占满上方剩余高度并单独滚动，文件较多时解析窗口仍固定在底部；每条记录左侧改为 16:9 缩略图——视频取首帧、图片取画面（新增 `video_thumbnail` 命令，用本机 ffmpeg 截帧并缓存到默认目录隐藏文件夹 `.forge-thumbs/`，前端懒加载 + 并发 2 路 + 内存缓存，缺失 ffmpeg 或音频文件自动回退图标）。长列表不再挤压解析窗口。
- **未解析视频可点击解析并变成解析报告**：列表每条记录显示「已解析 / 未解析」状态；已解析的文件按钮为「解析报告」（打开美化 Markdown 视频拆解），未解析的旧文件按钮为「解析」——新增 `video_history_parse` 命令，用 ffprobe 读取本地文件时长与分辨率、以文件名作为标题生成本地补录解析元数据并写回隐藏清单 `.forge-history.json`，随后直接展示解析报告；返回列表后该条目变为「已解析」且按钮更新为「解析报告」。本机缺少 ffprobe 时仍会生成文件信息报告并注明未读取到时长 / 分辨率。新增本地解析报告生成、隐藏清单去重更新、缩略图路径越界拒绝等单元测试，并更新 UI 冒烟（上下布局、置底、tooltip、首帧懒加载、解析→报告、列表独立滚动）。

### 修复
- 移除旧的左右两栏布局（`.vt-layout`）与页面内「使用方式」引导卡片，解析窗口不再占用列表右侧空间；列表项信息层级与按钮样式重新整理，缩窄窗口下缩略图与按钮自适应。
- 旧文件无解析详情时的兜底文案更新为引导点击列表「解析」生成报告。


## [2.19.0] - 2026-12-17

### 新增
- **导出历史每行两个按钮**：右侧「导出历史」每条记录右边改为上下两个按钮——「打开」（系统默认程序播放 / 查看）和「查看视频解析」（打开该文件的视频拆解）。
- **「查看视频解析」= 视频拆解（美化 Markdown）**：新增 `video_history_detail` 命令，根据导出时保存的解析信息生成 Markdown 视频拆解文档，并在工具页右侧用美化后的 Markdown 视图展示（标题分隔线、左侧强调条分节、引用摘要条、话题标签代码胶囊、来源链接、列表与代码块样式；链接点击交给系统浏览器打开，不在 WebView 内跳转）。拆解包含「作品信息 / 标题与文案 / 本地文件 / 拆解速记」四节：平台、作者、类型、时长、解析引擎、导出时间、来源链接、标题与文案、内容主题、话题标签、文件名与完整路径、同批导出文件、一句话速览与复用建议。详情页支持「返回历史」、重新加载失败重试、封面展示、「打开文件」与「打开原链接」。
- **导出时持久化解析详情**：每次导出成功后，在默认导出目录写入隐藏清单 `.forge-history.json`（最多保留 1000 条，相对路径映射解析详情；临时文件写入后原子替换，绝不删除或覆盖用户媒体文件）；扫描导出历史时自动关联解析详情。更早版本导出、没有清单记录的文件会给出兜底说明并展示文件信息，重新导出一次即可补齐完整拆解。新增解析元数据往返与 Markdown 拆解单元测试、话题标签提取测试，并补充 UI 冒烟（两按钮、拆解 Markdown 渲染、链接外跳、旧文件兜底）。

### 修复
- 导出历史列表布局调整：右侧按钮改为纵向紧凑排列，主列加宽，窄屏下不再挤压文件名与元信息。

## [2.18.0] - 2026-12-17

### 新增
- **工具应用直接在右侧主面板内展示**：点击工具箱里的「短视频解析导出」不再弹窗，而是把右侧主面板切换成该工具的应用页面（顶部显示「返回工具库」按钮，可回到上一层工具箱，再点「返回项目」回到项目面板）；导出进行中会阻止返回 / 切项目，避免误打断。左侧「工具库」按钮在工具页内点击也会回到工具箱首页。
- **导出历史与解析文件列表（扫描文件夹）**：新增 `video_history` 命令扫描默认导出目录 `~/Downloads/ForgeVideos`（递归两层、最多 300 条，跳过隐藏文件与 `.part` / `.ytdl` 临时文件），列出已导出的视频 / 图片 / 音频文件及其大小、修改时间，按修改时间倒序显示在工具页右侧「导出历史」面板；支持「刷新」、「打开目录」以及逐个文件「打开」（交给系统默认程序播放 / 查看），每次导出成功后自动刷新列表。新增历史扫描单元测试（目录递归、扩展名过滤、临时文件跳过、排序与目录不存在场景）。
- **固定默认导出位置**：导出不再让用户选择目录，统一保存到 `~/Downloads/ForgeVideos`（由 Rust 侧自动创建）；移除了界面上的目录选择 / 保存输入框与相关按钮，`video_export` 不再接收目录参数；旧配置里保存的自定义导出目录不再生效。

### 修复
- **工具箱卡片描述被裁剪**：去掉描述的两行截断（`-webkit-line-clamp`）与卡片 `overflow:hidden`，缩短文案并调整方形卡片内边距与封面比例，工具名称与描述完整显示，不再出现只看到一半的情况。
- **导出历史不依赖额外数据库**：历史列表完全由扫描默认导出目录得到，不删用户文件、不写额外索引；同名文件仍自动另存 `-2` / `-3`。

## [2.17.0] - 2026-12-17

### 新增
- **工具库改为右侧主面板「工具箱」版面**：点击侧栏「工具库」不再弹窗，右侧主面板整体切换为工具箱页面（隐藏项目顶栏与业务视图，侧栏保留）；工具以**方形卡片网格**排列，每行自适应多个，卡片上方为封面图、下方为工具名与简短说明，含「短视频解析导出」和「更多工具」占位卡。点击左侧「工具库」再次切换或点右上角「返回项目」即回到原来的项目面板；点击项目列表、新建 / 导入项目、页签或菜单也会自动退出工具箱并保持原有状态。
- **抖音内置免 Key 解析**：在 `video_tool.rs` 新增抖音移动端分享页解析引擎——先用移动端 UA 展开 `v.douyin.com` 短链并提取作品 ID，请求 `www.iesdouyin.com/share/video/<id>/`（图文回退 `share/note/<id>/`），解析页面里的 `window._ROUTER_DATA` 拿到标题、作者、时长、封面与播放地址，把带水印的 `playwm` 直链替换为无水印 `play` 直链；图文作品按序号导出全部图片。解析顺序为「内置抖音解析 → Redfox 在线解析（已配置 Key 时） → 本机 yt-dlp」，内置解析失败时仍保留原有降级与可读提示；面板引擎标签、使用说明与解析设置提示同步更新为「内置解析 抖音 / B站」。新增抖音链接 ID 提取、`_ROUTER_DATA` 解析、视频 / 图文数据解析、空列表错误详情等单元测试与抖音真实解析 e2e（`#[ignore]`）。

### 修复
- **抖音分享链接不再因 yt-dlp 要求 Cookie 而解析失败**：如「Fresh cookies (not necessarily logged in) are needed」的抖音链接现在直接走内置移动端分享页解析拿到 mp4 直链，不依赖 Redfox API Key 或本机 yt-dlp。
- **工具库弹窗样式清理**：移除旧工具库弹窗的 DOM / 样式，改成工具箱版面样式，并确保浅色 / 深色主题下卡片与返回按钮清晰可读。

## [2.16.0] - 2026-12-17

### 新增
- **工具库第一个提效工具「短视频解析导出」**：侧栏页脚「工具库」不再只是占位，点开可看到提效工具列表并进入短视频解析导出面板。支持粘贴整段分享文案或链接（自动从中文文案里提取 http(s) 链接、补全无协议头的常见域名、去掉中文标点），识别抖音 / 小红书 / 快手 / 视频号 / B站 / YouTube / Instagram / X / TikTok / Threads / Facebook / Vimeo 等平台，解析后展示标题、作者、封面、时长、平台与解析引擎，再导出到本地目录；图文作品按序号导出全部图片。解析方案来自 `find-skills` 找到的 `redfox-data/redfox-community@video-downloader` 与 `hanzhcn/laohan-skills@laohan-xiazai` 技能，内置三条引擎：
  - **内置 B站解析**（免 Key）：`api.bilibili.com` 取视频信息与 playurl（优先 720P，回退 480P / 360P，支持 `?p=N` 分 P），下载带 `Referer` 请求头；
  - **在线解析（Redfox）**：`parseWork/parse` 接口返回无水印直链，支持视频与图文；API Key 可在面板「解析服务设置」里保存 / 清除，只写本机 `forge-config.json`（0600），`video_tool_state` 只返回「是否已配置」，界面与日志都不回显；
  - **本机 yt-dlp**：检测 PATH、Homebrew、`~/.local/bin` 与 pipx 常见落点，解析用 `-J`，导出调用 yt-dlp 下载并合并 mp4，实时回传进度。
- **导出进度与安全边界**：新增 `video_tool_state` / `video_tool_save_config` / `video_parse` / `video_export` 命令（均为 `async` + `spawn_blocking`），导出通过 Channel 推送进度 / 通知 / 完成事件，失败信息说明原因与下一步能做什么；可选「选择目录」或手填导出目录并记住上次成功位置。同名文件自动另存为 `name-2.ext`、`name-3.ext`，绝不覆盖或删除用户文件；下载地址先校验协议与公网域名（拒绝 `file:` / `gopher:`、回环 / 内网 / CGNAT 地址与解析到内网的域名，重定向后的最终地址也复检），响应为 HTML 时明确提示直链已过期。新增 `video_tool.rs` 与 15 个单元测试（链接提取、平台识别、文件名清洗与去重、BV / av 号提取、Redfox 视频 / 图文 / 错误码、yt-dlp JSON、公网地址校验等）及 B站真实解析 e2e（`#[ignore]`）。

### 修复
- 侧栏页脚「工具库」点击后不再只弹「敬请期待」toast，改为打开工具库弹窗；页脚标签更新为「1 个工具」并显示短视频解析导出入口。

## [2.15.0] - 2026-12-16

### 新增
- **小游戏「角色与动作」设计卡模板段**：`.forge/game-design.md` 默认模板新增「角色与动作（动画 / 素材）」章节，包含角色 / 单位、动作状态、表现方式（逐帧动画 / 精灵图 / 骨骼 / 3D 模型）、精灵图规格、骨骼 / 模型规格与素材缺失兜底；同步补充资源占位规则、验收清单中的角色与动作回退项，并在模板里写明各引擎素材目录与运行时引用前缀（Web 引擎 `frontend/public/assets/` 用 `assets/...`，Godot 用 `res://assets/...`，LayaAir 用 `assets/...`）。
- **小游戏素材清单、导入校验与「素材 / 动画」面板**：小游戏顶栏新增「素材/动画」按钮，打开面板可扫描素材目录（`.forge/game-assets.json` 清单）、导入本机素材、登记每个文件的类型 / 角色用途 / 动作裁剪名 / 帧宽 / 帧高 / 帧率 / 说明并保存。导入只复制明确选中的本机文件：同名但内容不同的文件绝不覆盖，会另存为带编号的新文件（`name-2.ext`），相同内容跳过，也绝不删除任何用户文件；单文件 ≤ 50 MB、单次 ≤ 40 个 / 总计 200 MB，按扩展名白名单接收并明确拒绝不支持的格式。校验读取 PNG / JPEG / GIF / WebP 头信息核对尺寸、检查精灵图帧宽帧高是否成对且能整除原图、帧率范围（0.1–240）、`.atlas` 引用的页图、`.json` 可解析、`.gltf` 本地 URI（拒绝远程 URL）、`.glb` 的 glTF 2 头，以及清单里文件是否缺失；体积较大等给提醒，清单损坏给警告。
- **素材提示词注入与回退规则**：素材清单（含每个素材的角色 / 动作 / 帧规格与校验问题）只注入小游戏对话、玩法原型与验收提示词的玩法设计卡块；按 Phaser / PixiJS / Three.js / Canvas / Godot / LayaAir 写明从素材目录加载精灵图、图集、骨骼、模型与音频的规则，以及加载失败或素材缺失时必须用代码绘制占位、不能白屏 / 卡死。新增 `game_assets_state` / `game_assets_import` / `game_assets_save_meta` 命令（`async` + `spawn_blocking`），仅小游戏项目可用。前端所有素材文本照常转义。

### 修复
-

## [2.14.0] - 2026-12-16

### 新增
- **非小游戏「需求/验收」页签**：需求 / 验收卡不再走顶栏按钮弹窗，改为和「玩法」页一致的独立页签（`spec`）——左侧 Markdown 编辑、右侧实时高亮渲染（含验收清单复选框）并同步滚动，底部「去原型」「保存需求卡」按钮等高对齐；保存后状态实时回显，加载失败可重试。仅非小游戏项目显示，小游戏继续使用「玩法」设计卡；旧顶栏「需求/验收卡」按钮与弹窗已移除。
- **项目列表按类型分类归档**：左侧列表按 PC Web / 移动端 App / 微信小程序 / uni-app / 小游戏分组，每组显示项目数量并支持手风琴式展开收起；每个分类可单独置顶（置顶分类排在最前、可多个）并拖动右侧把手调整顺序（置顶区 / 非置顶区各自排序），偏好保存在本机 `localStorage`，重启后保留。分类内仍按项目置顶 / 时间排序，左右滑动的置顶 / 移除与右键菜单保持可用。
- **侧栏页脚：工具库 + 版本号 / GitHub 地址 / 作者**：版本号上方新增「工具库」入口（预留后续提效小工具收纳区），下方显示应用版本号（读取 `app_version`）、作者 `ysanyu` 与可点击打开的 GitHub 仓库地址。

### 变更
- **新建项目与导入项目同行**：侧栏顶部两个按钮放在同一行，按 **3:2** 分配宽度（新建项目占 3 份、导入项目占 2 份），导入按钮文案精简为「导入项目」；原底部导入按钮与提示文案移除，侧栏页脚改为工具库与版本信息。

### 修复
- **需求 / 验收卡弹窗样式残留清理**：去掉旧弹窗样式块，避免其 `.ps-body` 覆盖原型页线索栏布局。

## [2.13.0] - 2026-12-16

### 变更
- **小游戏「玩法」页改为左右分屏编辑**：左侧编辑 Markdown 玩法设计卡，右侧实时高亮渲染（标题 / 列表 / 验收清单复选框 / 加粗 / 行内代码 / 引用 / 代码块 / 链接），编辑与预览同步滚动；窄窗口下自动上下排列。底部「去玩法原型」「保存设计卡」按钮统一高度与字号并对齐。

## [2.12.0] - 2026-12-16

### 新增
- **非小游戏项目验收与自动修复闭环**：代码页工具栏新增「验收」，做确定性检查——PC / 移动端校验 `frontend/`、`package.json`、`index.html`（移动端必须锁视口）、源码目录，自动判断包管理器并安装依赖、执行 `npm run build`、确认构建产物；小程序校验 `project.config.json`、`app.json` 页面清单与 `tabBar` 路径、每页 `.js` / `.wxml`、JSON 语法、`node --check` 与浏览器 API / HTML 标签禁用项；uni-app 校验 `pages.json`、页面 `.vue`、`manifest.json`、`main.js` / `App.vue` 与直接 DOM 访问；后端按 node-express / python-fastapi / java-spring / php 校验入口、依赖与语法；同时检查 `.gitignore` 是否忽略 `.forge/`。验收只检查不改文件，结果写入 `.forge/verify/latest.json`；未通过时可点「自动修复（Claude）」按问题清单自动修，最多 2 轮、每轮修完重新验收，可随时停止，修完自动刷新代码页。小游戏不走这套构建验收，仍按玩法设计卡验收。新增 `verify_project` / `verify_project_fix` 命令与 `verify.rs`。
- **分类型质量清单注入提示词**：PC、移动端 H5、微信小程序、uni-app 以及 Node / FastAPI / Spring Boot / PHP 后端各有一份质量清单（响应式与视口、安全区、小程序 API 与 WXML 标签限制、uni-app 平台差异、鉴权与错误处理等），自动注入对话、原型生成 / 修改 / 复刻 / 单页任务、UI 设计页 / 重绘 / 复刻以及验收自动修复提示词；小游戏不注入，避免干扰玩法循环。
- **通用需求 / 验收卡 `.forge/product-spec.md`**：非小游戏项目新建时自动生成默认卡（产品目标、角色与场景、核心流程与页面、业务规则与字段、接口 / 数据 / 状态、可勾选验收清单，带入项目名、描述与规划页面），顶栏「需求/验收卡」按钮打开轻量弹窗即可编辑（不新增页签，固定写 `.forge/`、限制 2 万字、空内容拦截）；对话、原型、UI 与验收提示词都会读取它并要求按验收清单对齐，需求变化时同步更新。新增 `product_spec_read` / `product_spec_save` 命令；小游戏继续使用玩法设计卡。

## [2.11.0] - 2026-12-16

### 新增
- **小游戏专属页签与流程**：仅当项目类型为小游戏时，顶部页签变为「对话 / 玩法 / 玩法原型 / 界面/HUD / 代码 / 缺陷 / 日志」；「玩法」页用于编辑玩法设计卡，「原型」改名为「玩法原型」，「UI 设计」改名为「界面/HUD」并只提示开始 / 结算 / HUD 方向；其它类型项目页签与流程保持不变。新建小游戏未填描述时先落到「玩法」页补设计卡；「玩法原型」的一句话描述与新建弹窗占位改成玩法循环示例。
- **玩法设计卡 `.forge/game-design.md`**：新建小游戏自动生成默认设计卡（核心循环、操作方式、界面清单、关卡节奏、资源占位规则、验收清单，带入项目名称 / 描述 / 引擎 / 方向 / 规划页面），可在「玩法」页编辑保存；对话、玩法原型生成 / 修改 / 复刻提示词都会注入设计卡并要求对齐。新增 `game_design_read` / `game_design_save` 命令，仅小游戏项目可用，固定写 `.forge/`；新项目 README 也会列出这份设计卡。
- **起手小游戏改为完整可玩循环**：Phaser / PixiJS / Three.js / 原生 Canvas / Godot 4 / LayaAir 3 生成的起步代码不再是只能移动的圆点——统一包含开始界面（空格 / 回车 / 点击开始）、核心玩法（移动吃金币 + 红色障碍扣血）、HUD（得分 / 生命 / 剩余金币）、胜利 / 失败结算界面与 R / 点击重开；同时更新提示词硬门禁与原型画布提示，要求小游戏始终保留完整循环，非小游戏提示词不出现该规则。

### 变更
- **Gitee 镜像同步默认改成本机快传**：CI 到 Gitee 只有 ~17 KB/s，每次要等几十分钟，不再适合放在发版流程里。`release.yml` 移除自动 `gitee_mirror` job；改为发版后本机执行 `npm run gitee:sync`（`scripts/local_update.sh` 会自动调用，首次交互输入 Gitee 令牌并保存到 `~/.config/forge/gitee-token`，权限 0600，之后零配置直接同步）。下载 GitHub 产物时优先走 gh-proxy 加速（ghfast / 直连兜底），避免国内直连 `fetch failed`。GitHub Actions 手动补同步工作流 `gitee-mirror.yml` 保留作备用。

## [2.10.4] - 2026-12-16

### 修复
- **Claude 自动标签必须绑定具体元素**：`PROTO_LOGIC` 新增 `kind` / `selector` / `anchorLabel` 要求，提示词明确 `kind:"pin"` 必须带当前页真实存在的 CSS 选择器，页面用途、整体流程、状态条件等没有具体元素承载的逻辑只能用 `kind:"note"` 说明；解析端对纯字符串、无触发元素、只有 effect 等条目一律落成说明，不再生成悬空标签钉。
- **原型出完后逐个模拟用户点选绑定**：每页生成完成后，前端通过 iframe 内脚本按 `selector` / 按钮文案在当前页内容区里逐个查找元素，命中后写入与用户点选一致的坐标、`anchorSelector`、`anchorLabel`；找不到具体元素的标签钉自动转为说明（说明文字保留）。逐页生成时每页完成即处理，导入 / 修改 / 切页后也会补处理。
- **背景区域不能绑定标签**：灰色画布留白、页面根容器、手机画框、遮罩等不再算项目元素——右键只能添加说明，点选元素与拖动吸附都会跳过背景；标签钉拖到背景会恢复原位并提示，不再解绑成悬空标签。标签钉右键菜单新增「转为说明」，未绑定元素的标签钉保存 / 编辑会被拦截。

## [2.10.3] - 2026-12-16

### 修复
- **Gitee 镜像上传超时导致同步失败**：实测 GitHub Actions 到 Gitee 的附件上传只有约 17 KB/s，5 MB 安装包也要 8 分钟以上，之前的 240 秒 `curl --max-time` / 300 秒 fetch 超时会把本来能成功的上传掐死（表现为拿到 `HTTP 100` 后一直等到超时、0 字节返回）。现在按文件大小给足超时预算（4 KB/s 下限，最长 60 分钟），4 路并发上传且必传的更新包优先，只在快速失败时重试；`gitee_mirror` job 超时上限提到 120 分钟。
- **旧版本清单不再覆盖 Gitee 上的新版本**：同步旧 tag 或并发补跑时比较版本号，若 Gitee 根目录 `latest.json` 已经是更新版本则保留不覆盖。
- **新增补同步入口**：新增独立工作流 `.github/workflows/gitee-mirror.yml`（Actions 页或 `gh workflow run gitee-mirror.yml -f tag=v2.10.2`），不用重新构建即可把某个已发布 Release 同步到 Gitee；本机国内网络可用 `GITEE_TOKEN=xxx npm run gitee:sync -- v2.10.2` 直接同步或排查。

## [2.10.2] - 2026-12-16

### 修复
- **Talos Engine 改为置灰待开发**：Talos Engine 目前仅支持 Windows 10/11 且为邀请制内测，macOS 上无法安装运行，放在可用引擎中没有意义；现与 Cocos Creator / Unity 一样置灰标注「待开发」，点击只提示、不改变选择，后端也拒绝用其生成项目。脚手架、导入识别与一键启动代码保留，待引擎支持 macOS / 开放使用后再启用。

## [2.10.1] - 2026-12-16

### 修复
- **Gitee 附件上传卡满 5 分钟后失败（fetch failed）**：GitHub Actions 的 Node `fetch` 上传 multipart 时 Gitee 长时间不响应，触发 undici 默认 5 分钟超时，导致安装包与 `latest.json` 都没同步过去。改为优先用 `curl -F` 上传（自动带 `Content-Length` / `Expect: 100-continue`），单文件失败重试 3 次；同时给 Gitee API 请求加上超时与底层错误原因（如 `UND_ERR_HEADERS_TIMEOUT`），不再只显示笼统的 `fetch failed`。

## [2.10.0] - 2026-12-16

### 新增
- **小游戏新增 Talos Engine**：小游戏引擎增加第 7 个可用选项 **Talos Engine**（面向 AI Agent 的引擎：Rust + TypeScript behaviours + `argus.project.json` + `scenes/*.scene.json`，自带 `argus` CLI / `argus-agent` MCP，目前仅支持 Windows 10/11 且需邀请安装 Talos Hub）。生成器产出 `frontend/argus.project.json`、`frontend/scenes/main.scene.json`、`frontend/scenes/behaviors/player.ts` 与 `coin.ts` 起手玩法以及 README；方向写入窗口尺寸（横屏 960×540 / 竖屏 540×960）。
- **Talos 工程一键启动与导入识别**：代码页「一键启动」在 PATH、常见目录或 `%LOCALAPPDATA%\Argus\engines\<版本>\bin\` 找到 `argus` 时执行 `argus run frontend`，未安装时给出 Windows + Talos Hub 安装指引；导入识别支持 `argus.project.json` 工程并按窗口尺寸判断横竖屏。

## [2.9.0] - 2026-12-16

### 新增
- **原型标签 / 说明按页面归属**：标签与说明记录所属页面，预览切到哪一页就只显示哪一页的标签和说明；多页骨架逐页生成时，预览自动切到正在生成的页面，每完成一页立即刷新该页的标签 / 说明，不再把全部页面的标签堆在一起。
- **标签钉吸附元素并高亮**：在元素上右键可选「添加标签 / 添加说明」，空白处右键只能「添加说明」；顶部「添加标签」改为点选模式（点按钮后在预览里点击要绑定的元素）。标签位于元素上方并记录元素绑定，拖动时自动吸附最近元素、元素高亮，松手保存吸附坐标与绑定信息；说明用于写整块逻辑，不强绑定元素。
- **Gitee 空仓库自动初始化**：Gitee 镜像同步在仓库为空、没有默认分支时先自动写入 README 初始化默认分支，再创建 Release / 上传附件 / 写 `latest.json`。

### 修复
- 修复逐页自动逻辑标签合并时 `id` 都从 `auto-logic-01` 开始、跨页重复导致保存失败、后续页面标签写不进去的问题；现在合并时自动去重，不同页面的自动标签都能保留。
- 修正原型修改完成刷新预览时未重新注入元素绑定 / 右键桥接脚本的问题。

## [2.8.0] - 2026-12-16

### 新增
- **Gitee 镜像更新线路**：应用优先从 Gitee 镜像仓库读取 `latest.json`，更新弹窗新增「Gitee 镜像（国内推荐）」下载线路；安装包仍由 updater 本地验签，镜像只做传输加速。Gitee 未同步 / 不可用时快速回落 GitHub，原有 GitHub / ghfast / gh-proxy 线路不受影响。
- **发版自动同步 Gitee 镜像**：GitHub Actions 新增 `gitee_mirror` job，配置 `GITEE_TOKEN` 后每次发版会把各平台安装包上传到 Gitee 发行版，并生成带 `forge_gitee` 映射的 `latest.json` 写到 Gitee 仓库根目录（`scripts/gitee_mirror.mjs`）；未配置时自动跳过。

### 修复
- 修正 README 中「官方线路卡住会自动切换反代」的旧描述，改为与界面一致：下载线路由用户自主选择，失败不偷偷切换。

## [2.7.0] - 2026-12-16

### 新增
- **详情页不再写进 tab 导航**：架构规划与原型画布区分 `tab` 主页面与 `detail` 详情 / 流程页（如下单确认、拼团详情、编辑、结果页）；详情页不进入顶部 / 底部导航栏，只由其他页面按钮点击跳转进入，并带「← 返回」入口；原型预览顶部的页面切换条标记为工作台预览 chrome，UI 设计不会把它当成产品 tab 照抄。
- **自动逻辑标签 / 说明**：Claude 根据架构规划与原型实现自动提炼页面角色、跳转目标、携带参数、接口调用时机和状态条件（如「点击『去拼团』→ 拼团详情，携带团购 id」「上传进度只在选择文件并调用上传接口后出现」），写入 `.forge/prototype/tags.json`，与人工标签等效并标紫色「自动提炼」；人工标签永不被覆盖，自动标签随重新生成 / 按页更新，原型修改时也会更新。
- **原型交互与多状态 UI**：原型提示词要求尽可能实现真实交互（A 页跳 B 页、携带参数、按钮点击效果、加载 / 成功 / 失败状态）；「原型转 UI」按原型的交互与标签把一个页面拆成多个状态条目（如初始状态 / 上传中 / 上传成功 / 上传失败），分别生成视觉明显不同的 UI 设计稿，并在页面卡片与标题栏显示状态标签。
- **复刻必读原型逻辑**：原型生成代码、UI 一键复刻、UI 单页复刻 / 修改的提示词都强制先读 `prototype/index.html`、`.forge/prototype/tags.json`、`.forge/prototype/clues.json` 与 `.forge/arch.json`，把跳转、参数、接口调用时机与多状态状态机落实到源码。

### 修复
- 修正旧版把原型预览切换条当作产品导航、导致详情页被复制进 tab 的问题。
- 标签与说明弹窗文案更新：标签 / 自动标签与线索会参与 UI 多状态设计生成与复刻，不再提示「生成 UI 设计稿不使用」。

## [2.6.0] - 2026-12-16

### 新增
- **小游戏新增 Godot 4 / LayaAir 3 引擎**：可用引擎增加到 6 个（Phaser 3 / PixiJS / Three.js / 原生 Canvas / **Godot 4** / **LayaAir 3**）；**Cocos Creator / Unity** 列入引擎选项但置灰并标注「待开发」，点击只提示待开发、不改变当前选择，后端也拒绝用待开发引擎生成项目。
- **小游戏必须选择横竖屏并标注比例**：新建与导入小游戏时可选「横屏（16:9，逻辑画布 960×540）」或「竖屏（9:16，逻辑画布 540×960）」；方向写入 `.forge/project.json`，贯穿生成脚手架（Godot 视口 / LayaAir 分辨率与场景尺寸 / Web 画布尺寸）、架构规划、原型画布与提示词、对话和 UI 设计约束；导入 Godot / LayaAir 工程时自动识别方向，也可手动覆盖。
- **项目选型硬门禁**：所选项目类型（PC / 移动端 / 小程序 / uni-app / 小游戏）与引擎、方向是最高优先级硬门禁，描述里写了其它形态（如选 PC 却写「小程序」、选小程序却写「小游戏」）一律以所选类型为准；门禁注入到新建骨架、原型规划/创建/修改、对话每一轮、UI 设计与复刻提示词以及生成项目的 README。
- **Godot 4 / LayaAir 3 工程与一键启动**：Godot 生成 `frontend/project.godot` + 纯文本场景 + GDScript 可玩起手场景；LayaAir 生成 `frontend/project.laya`、`assets/Scene.ls`、`settings/PlayerSettings.json` 与 TypeScript 起手脚本。代码页「一键启动」支持 `godot --path frontend` 与 `layaair run -p .`（未安装时给出明确安装指引）；导入识别支持 `project.godot` 与 `.laya` 工程及方向识别。

### 修复
- 修正小游戏选型与一句话描述冲突时可能生成其它形态的问题，选型现在在骨架生成、原型、对话与 UI 环节一致生效。
- 默认 `.gitignore` 补充忽略 LayaAir 构建产物（`release/` / `library/` / `local/`）。

## [2.5.0] - 2026-12-16

### 新增
- **新建项目新增「小游戏」类型**：可选 4 个纯代码游戏引擎——**Phaser 3**（默认，2D 完整游戏框架）、**PixiJS**（2D 高性能渲染）、**Three.js**（3D）、**原生 Canvas**（零运行时依赖）；全部使用 Vite + TypeScript，不依赖任何可视化编辑器，全程可由 Claude 生成与迭代玩法、界面和资源代码，代码页「一键启动」直接在浏览器运行。
- 小游戏类型默认「后端：无」、不显示 Web UI 组件库选择；切换类型会自动回到该类型的默认引擎 / 前端。生成器为每个引擎预置可直接运行的起手场景，并写入小游戏约定到 README、对话提示词与导入深度识别规则。
- 导入识别支持游戏引擎依赖（`phaser` / `pixi.js` / `three` 自动判为 `minigame` 并识别引擎）；新建 / 导入弹窗类型选择均包含「小游戏」。

### 修复
- 项目卡片与顶栏的技术栈摘要对小游戏显示引擎名称（Phaser 3 / PixiJS / Three.js / Canvas），不再显示生硬的 FRONTEND 标识。

## [2.4.2] - 2026-12-15

### 新增
- **对话 / 原型 / UI 思考与回复自动贴底**：Claude 流式输出时，思考过程、回复正文和进度面板（含外层滚动区）都始终展示最下面最新内容，并随文字输出滚动。

### 修复
- **录制状态改为全局状态**：切换项目后侧栏录制按钮仍保持录制中高亮与计时，切回原项目不会变成另一段录制；录制中的标题会标明正在录制哪个项目，点击停止仍按录制所属项目保存。

## [2.4.1] - 2026-12-15

### 新增
- **各页签职责严格隔离**：对话 tab 仍可修改整个项目；原型 tab 的原型生成、导入、一句话创建、修改只允许操作 `prototype/`；UI tab 的单页「修改设计稿」只改 `.forge/ui/` 里的设计稿，只有「复刻此页 / 一键复刻」才会写入项目源码。
- 屏幕录制授权引导新增「重启 Forge」按钮：系统设置里已勾选 Forge 但当前进程仍未生效时，可一键重启让权限生效。

### 修复
- **屏幕录制授权重复弹窗 / 系统设置出现两个 Forge**：本地构建改为使用稳定的 designated requirement（仅按 `com.forge.workbench` 标识约束）进行 ad-hoc 签名，不再绑定每次构建都会变化的 cdhash；此前授权过录制的版本更新后 macOS 会把它当成新应用，导致重复弹授权且权限列表出现多个 Forge。同时每个应用进程只触发一次系统授权提示。
- 点击「我已授权，重试」后短暂等待并二次确认权限，避免刚在系统设置勾选完同步不及时仍报未授权。
- **UI 单页「修改」误改项目源码**：此前指令写「修改这一页」时会直接改 `frontend/` 源码，而 UI 页展示的设计稿没有变化，看起来像没生效；现在修改只更新 `.forge/ui/designs/` 设计稿并立即在 UI 页预览，要落源码需点「复刻此页」。
- **一键启动安装依赖时日志不实时显示、像卡住**：内置终端是管道而非 TTY，npm / pnpm 默认不输出进度；现在自动安装依赖会带上 `--loglevel=http`（pnpm 用 `--reporter=append-only`），安装过程逐条实时输出日志，不再长时间无反馈。
- 原型「说明」输入框放大到 380px / 最小 150px 高，并去掉输入时多余的蓝色焦点外框。

## [2.4.0] - 2026-12-15

### 新增
- **新建项目录入开发者工具路径**：选择小程序 / uni-app 类型时，新建项目弹窗直接显示对应工具路径（微信开发者工具 / HBuilderX），支持「自动检测」、手动填写，并持久保存到本机配置。
- **代码页一键唤醒开发者工具**：小程序项目点击「一键启动」直接调用微信开发者工具打开 `miniprogram/`；uni-app 项目先弹出运行平台选择（微信小程序 / H5 / Android / iOS / 支付宝小程序 / 抖音小程序），再唤醒 HBuilderX 打开 `uniapp/` 并提示对应运行菜单。
- **录制授权引导与 3-2-1 倒计时**：macOS 首次点击录制时触发系统屏幕录制授权提示并弹出授权引导（可打开系统设置、授权后重试）；已授权时先显示全屏蒙版「3 → 2 → 1 → 开始」倒计时（Esc 可取消），倒计时结束才真正开始录制。

### 修复
- 修复未授权屏幕录制时仅提示「进程提前退出 exit status: 1」、缺少授权引导的问题。

## [2.3.0] - 2026-12-15

### 新增
- **一键启动直接执行 + 后端依赖**：点击「一键启动」自动拉起终端并把完整命令直接写入执行，无需再按回车；项目包含 `backend/` 且依赖未安装时，会先按技术栈安装后端依赖（Node 按 lockfile 选包管理器、Python 使用本地 `.venv`、Maven 仅在 `mvn` 可用时预拉依赖），再安装前端依赖并启动前端开发服务。
- **原型骨架选填**：新建项目时不填写原型骨架也能直接生成无原型项目（仍生成前后端骨架与 README），之后可在原型页用「一句话创建」补充；不会自动塞入通用三页占位。
- **终端链接可直接打开**：终端输出里的 `http(s)` 链接高亮显示，按住 Ctrl / ⌘ 点击即可在系统浏览器打开（类似 VS Code）。
- **终端高度可调 / 全屏**：代码页集成终端默认高度提高到 320px，支持拖动上沿调整高度；可切换终端全屏，全屏仅占右侧代码区域，不遮挡左侧目录树。
- **小程序 / uni-app 750rpx 规范**：新建与样式约定默认使用 rpx 和 750rpx 标准视图（设计稿宽度 750rpx）；原型画板切为 750×1624，并预留顶部状态栏、导航栏与右上角胶囊按钮区域；原型生成、UI 复刻、对话开发提示词均注入状态栏 + 胶囊约束，并抽象顶部壳层以便后续兼容抖音等其他小程序。`.gitignore` 白名单补充 `miniprogram/` 与 `uniapp/`。
- **开发者工具路径设置**：设置页新增微信开发者工具与 HBuilderX 路径录入，保存在本机配置 `forge-config.json`；支持环境变量覆盖或自动探测常见安装位置，并提供「自动检测」按钮。
- **原型「说明」标注**：原型标注支持编号「标签」与粉色虚线「说明」文本框两种形式，可就地录入 / 修改 / 拖动，清空或重新导入原型都不丢失。
- **高清录制项目操作**：侧栏新增录制按钮，录制过程落到项目 `.forge/recordings/`，停止后可选择保存位置导出视频。

### 修复
- 修复代码页一键启动时命令只写入终端却仍需用户手动回车的问题。
- 修复主题切换图标与小尺寸按钮样式细节。

## [2.2.0] - 2026-12-15

### 新增
- **代码页一键启动与集成终端**：代码页顶部新增「一键启动」，自动识别项目目录与包管理器（pnpm / yarn / bun / npm，按 lockfile 判断），先检测依赖是否已安装（`node_modules`），没有则自动安装依赖再执行启动脚本（优先 `dev` / `start`）；状态栏新增终端图标，可像 VS Code 一样拉起持久终端会话，支持命令输入、历史记录、清屏、停止与关闭，一键启动会自动拉起终端并把命令写入执行；退出应用时结束所有终端进程组。
- **代码页资源管理器右键菜单**：参考 VS Code，目录树右键支持打开、在访达中显示、在集成终端中打开、复制路径、复制相对路径、重命名、删除（带确认）。
- **默认 .gitignore 白名单策略**：新建项目默认只保留 `frontend/`、`backend/`、`README.md`、`README.en.md` 与 `.gitignore` 进版本库，其余（问题记录、临时文件等可能含敏感内容的产物）全部忽略；打开已有前后端项目时自动补齐该规则。
- **原型功能标签（等同项目需求）**：原型展示区标题右侧新增「添加标签」，展示区内右键也可在点击位置新增；标签以编号钉显示在预览上，可拖动移动、点击编辑，删除需二次确认（默认焦点在「取消」）。标签落盘 `.forge/prototype/tags.json`（写前备份、损坏文件保护），清空 / 重新导入原型都不会丢失；修改原型与按 UI 规范生成代码的提示词都会逐条带上标签描述，便于后端理解功能（生成 UI 设计稿不使用标签）。

### 修复
- **对话输入框焦点框冗余**：去掉内侧重复的蓝色焦点描边，只保留一层。
- **UI 页面画廊被收起**：修复 UI 页左侧设计稿列表被全局按钮样式压缩成竖条的问题。
- **UI 页操作入口调整**：底部「复刻此页」移到「重绘本页」右侧，移除上传截图入口。
- **牵引线开关不记忆**：牵引线状态改为全局记住用户选择（开启后所有项目 / 重开应用默认开启，关闭同理）。
-

## [2.1.0] - 2026-12-15

### 新增
- **整体 UI 重写（按原型 / UI 设计规范）**：新增本地 Lucide 官方 SVG 图标模块 `src/icons.js`，侧栏、页签、按钮、空状态、设置、代码审查、原型 / UI / 缺陷等界面全部移除 emoji 与文字符号图标；引入两张本地化 Unsplash 实景图用于未选择项目欢迎页与项目就绪空状态。
- **统一设计系统**：按 4/8pt 间距重写界面 token，统一圆角、字号、边框、阴影与焦点环，去掉重渐变 / 重阴影，补齐 hover / focus-visible / active / disabled / empty 状态，优化浅色与深色主题对比度及窄窗口响应式布局；重做对话欢迎页、项目就绪卡片、消息区、输入框与快捷指令、设置弹窗等主要界面。

### 修复
- **界面图标风格不统一**：未选择项目空态、UI 平台卡片、原型 / 代码 / 缺陷工具栏中的 emoji 与文字符号全部替换为统一线性 SVG 图标。


## [2.0.2] - 2026-12-15

### 新增
- **审查报告落盘与历史查看**：每次代码审查 / 复查自动把 Markdown 报告保存到 `.forge/code-reviews/`（默认随 `.forge/` 被 git 忽略），文件名分别为 `YYYY-MM-DD hh:mm:ss 审查报告.md` / `YYYY-MM-DD hh:mm:ss 复查报告.md`；代码页顶部新增「审查历史」、审查面板新增「历史」，可查看历史审查与复查报告及其结论。
- **一键修复与自动复查**：审查报告完成后可点击「🔧 一键修复」，按报告优先处理敏感信息泄露与高危阻断问题；修复后自动刷新文件树与已打开文件、重新审查，并按同样规则生成一份 `复查报告`。
- **审查重点聚焦敏感信息泄露**：审查提示词改为以敏感信息泄露（硬编码密钥/令牌/密码/私钥、真实 PII、日志与界面暴露、`.env`、`.gitignore` 等）为核心阻断项；AI 代码的风格、命名、可访问性、文档、依赖与一般 bug 只列「建议（不阻断提交）」，避免审查过严误拦推送。
- **VS Code 风格文件树与面包屑**：资源管理器目录使用折叠箭头 SVG（展开旋转 90°）、文件夹图标与层级缩进线；编辑器页签下方新增路径面包屑导航。

### 修复
- **代码高亮乱码**：重写 `highlightCode`，字符串与注释单次扫描保护，修复 JSX/SVG 中 `http://` URL 被误判为注释、占位符数字混入代码、标签/字符串嵌套损坏的问题。
- **审查报告文件名跨平台**：Windows 下文件名冒号自动替换为 `-`（界面显示仍保留 `hh:mm:ss`）。

## [2.0.1] - 2026-12-15

### 新增
- **代码 tab（VS Code 风格）**：新增「代码」页签（`⌘4` / `Ctrl+4`），左侧资源管理器按目录树展示项目文件（自动跳过 `.git` / `.forge` / `node_modules` / 构建目录），支持筛选、刷新、折叠；右侧多文件页签、行号、VS Code Dark+ 语法高亮，可直接修改并保存（`⌘S` / `Ctrl+S`）、点击「＋」插入新文件并自动建目录；支持按项目缓存已打开文件与未保存修改提示。
- **强制代码审查**：代码页右上角「审查代码」只读审查合规性、漏洞与 Bug、敏感信息泄露风险，以及项目 `.gitignore` 是否缺失、待提交文件是否包含敏感信息；流式展示思考 / 工具 / 进度，支持停止，最终报告按 Markdown 渲染并明确给出「通过 / 需修复」结论。
- **推送前强制审查与 Git 上传**：点击「git推送」必须先完成代码审查，后端同时重新校验审查结论与确定性检查（`.gitignore` 是否存在、待提交文件是否包含 `.env` / 私钥 / 令牌 / 硬编码密码等敏感信息），任一项不合格都会阻止提交；审查通过后未填写 Git 地址会弹窗要求填写，已填写则直接继续，简单归纳改动并创建 / 切换到 `forge-dev` 分支提交、推送到 `origin`，界面展示分支、改动摘要、提交号与文件列表。
- **日志显示用户输入**：新建项目、对话、原型修改 / 描述、UI 单页修改 / 分析、缺陷修复、代码保存 / 新建等操作会把用户输入以 `user` 作用域写入项目日志（截断超长内容、不记令牌）；日志时间列加宽到 172px，整行保持单行显示，超长正文省略并在悬浮提示里显示完整内容，用户输入行高亮区分。
- **整体 UI 风格优化**：依据 find-skills 搜索到的 UI / 设计规范建议，统一优化深色 / 浅色主题色板与层次、顶栏毛玻璃与页签胶囊选中态、按钮与输入框焦点反馈、弹窗入场动画、滚动条与配色对比度，并补充窄窗口下的代码页响应式布局。

### 修复
- **README 清理历史安装包**：移除「v1.0.0 历史安装包：」标题及对应下载表格。


## [1.1.23] - 2026-12-15

### 新增
- **UI 设计页生成即进入分析视图**：点击「生成 / 原型转 UI」后立即切到工作区，左栏上半部分改为显示 Claude 分析进度，页面画廊在此期间隐藏；全部分析与生成结束后自动恢复为正常设计稿页面。
- **设计稿产物实时渲染**：分析 / 生成 / 单页修改过程中，`pages.json`、预览图、设计稿 HTML 一落盘就通过轮询 + 工具事件立刻刷新到右侧预览（缓存自动失效重读），不需要切换 tab 再切回来。

### 修复
- **移除多余的复刻提示文案**：设计稿全部生成后不再显示「UI 设计稿已生成，点右上角『⚡ 一键复刻』…」提示。

## [1.1.22] - 2026-12-15

### 新增
- **UI 设计页左栏收纳输入与本次改动**：左侧整体占三分之一，放页面画廊、进度 / 报错、单页指令框与「本次改动」码字机；右侧只留大图预览，设计稿按可用区域自动放大适配。
- **设计稿牵引线**：设计图标题右侧新增「牵引线」开关，开启后悬停任意元素会用引线连到 CSS 面板，展示选择器、尺寸、字号、颜色、间距、边框等具体样式。
- **分析报告 Markdown 渲染 + 高亮**：分析报告弹窗按 Markdown 渲染标题、列表、代码块，并高亮 `==关键结论==`。
- **原型 / UI 对话框粘贴截图**：和对话 tab 一样支持直接粘贴截图，缩略图挂在输入框上方，提交时把图片路径附给 Claude 用 Read 查看；只有截图也能提交。
- **原型修改子任务由 Claude 先分析需求再生成**：修改提示词要求先输出 `<<<TASKS>>>` 子任务清单，前端流式解析后渲染成「1 父线索 + N 子线索」，不再由前端按用户句子硬拆。
- **修改成功后归档为线索**：成功的修改从「本次修改」移出并归档到线索目录，不再同一句要求同时出现在两处；模型没提炼出新线索时用用户要求兜底一条落盘。
- **线索倒序排列**：最新归档的线索排在最上面，同页内也按新到旧展示。

### 修复
- **首版骨架可收起**：点「首版骨架」分组标题或「收起小任务」按钮都能收起 / 展开小任务列表。
- **原型线索序号 / 对勾与正文同行**：线索项改为两列网格，序号、对勾、转圈固定在左侧第一列，不再单独占一行把正文顶下去。
- **UI 页与原型页按钮尺寸统一**：主按钮加 `.btn-sm` 时也按小号尺寸渲染，不再比旁边按钮大一圈。

## [1.1.21] - 2026-12-15

### 新增
- **UI 设计页右侧页面 tab**：靠齐原型预览的页面切换逻辑，在预览舞台顶部列出页面名（首页 / 分类 / …），点页名即可就地切换当前页；页面较多时横向滚动。

### 修复
- **UI 设计页切页不再整页重绘**：点左侧画廊卡片或顶部页面 tab 只替换右侧舞台与底部指令条，左侧画廊缩略图和「本次改动」面板保持不动，切页响应更快，不再闪烁或重载整页。

## [1.1.20] - 2026-12-14

### 修复
- **重启后失败的首版骨架被误标成已完成（1.1.19 回归）**：骨架进度之前只存在前端内存里，1.1.19 重启后按「页面规划线索」恢复，把所有页面都当成了已完成。现在每页开始 / 完成 / 失败都会写入 `.forge/prototype/skeleton.json`，重启后如实还原「已完成 / 失败 / 已暂停」，失败页仍可点「重试」继续。
- **老项目从项目日志补真实进度**：没有进度文件的旧项目，读取 `.forge/logs` 里「首版骨架第 N/M 页 / 页完成」的记录还原真实状态；一条骨架记录都没有时显示「已归档」，不再凭空报已完成。

## [1.1.19] - 2026-12-14

### 新增
- **首版骨架保留父子层级**：完成后不再自动收起，左侧始终显示「1 父线索 + N 子线索」；重新打开项目 / 重启应用会从 `.forge/prototype/clues.json` 还原整棵树，不会丢失。
- **修改要求自动拆成子线索**：原型问答提交后，按换行、分句和并列词把要求拆成最多 8 个需求点，挂在父线索下；Claude 仍按完整要求执行一次，拆解只用于展示。
- **失败线索右侧「重试」**：首版骨架某一页失败后，父线索和失败页都有 `↻ 重试`，从失败页继续跑，已完成的页面不重复；失败后未执行的页面显示「已暂停」，不再一直显示成排队中。
- **思考过程浮窗可向左折叠**：过程浮窗右上角新增折叠按钮，收起后只留 40px 窄条（转圈 + 竖排「思考过程」），点窄条恢复。
- **原型问答输入框与对话框同高**：单行输入改为多行文本框，默认 76px、随内容长到 240px，Enter 发送、Shift+Enter 换行。

### 修复
- **生成过程中边写边刷新预览**：Claude 写文件 / 执行命令后最多每 1.5 秒主动读取原型并刷新 iframe，不用再切 tab 再切回来才看到这一页；每页任务完成时仍立即刷新一次。

## [1.1.18] - 2026-12-14

### 修复
- **首版骨架分任务时窗口卡死**：Claude CLI 在 `--verbose` 下会为每个思考 token 推一条 `system/thinking_tokens` 调试消息，之前被当成流事件转给前端；一次长思考能有几万条，前端每条都会重设思考文本、读 `scrollHeight` 触发整页同步 layout，最终把 WebView 主线程打满、点不动任何 tab 和项目。现在只处理 `system/init`，其余进度噪声直接丢弃。
- **过程浮窗重绘节流**：思考 / 工具 / 输出更新最多每 80ms 重排一次，浮窗里的思考文本只渲染末尾 2 万字，避免长思考时反复整页 layout。

## [1.1.17] - 2026-12-14

### 新增
- **首版骨架拆成页面小任务**：新建项目后先显示「拆解任务中」，随后按架构规划列出 1..N 个页面任务；第 1 项实现中、其余队列中，每完成一页立刻刷新右侧原型预览，全部完成后小任务列表自动收起，大任务显示「已完成」。第一页确立整套视觉语言，后续页面沿用，避免逐页风格漂移。
- **思考过程统一到预览左侧浮窗**：去掉线索右侧的「思考过程」按钮和弹窗，生成 / 修改时的思考、工具调用与输出统一在预览区左侧实时展示、可随时停止。

## [1.1.16] - 2026-12-14

### 修复
- **首版骨架生成期间不再误标「已完成」**：新建项目后 Claude 还在后台写骨架时，左侧线索显示「实现中 / 队列中」并带转圈；生成结束才变为「已完成」，预览仍是初始模板时也不会让人误以为已经完成。
- **原型线索按页面拆细**：新建项目时除了归档原始描述，还会按架构规划为每一页生成一条线索——页面名做分组，列出该页从上到下的区块，后续修改能看清具体对应哪一页、哪些区块。
- **生成结果不再写进已被替换的旧页面**：生成原型 / UI 设计稿期间切过 tab 或项目再回来，任务完成时会直接刷新当前视图，不用再切一次 tab 才看到结果；新建项目也会自动进入原型页，首版骨架的进度和结果立刻可见。

## [1.1.15] - 2026-12-14

### 新增
- **原型线索状态**：每条线索显示状态——已完成 / 实现中 / 队列中；实现中的线索带转圈，多条排队时显示「队列中 1 / 2 / 3」。
- **原型修改队列**：修改进行中时仍可继续提交要求，后续要求按顺序排队、串行执行；一条失败会取消剩余排队项并明确提示，避免连续报错。
- **线索思考过程弹窗**：实现中的线索右侧新增「🧠 思考过程」，弹窗里实时显示思考、工具调用与输出，并保留停止入口；线索结束后弹窗内容冻结为最后一版。

## [1.1.14] - 2026-12-14

### 新增
- **首版原型骨架交给 Claude 按那句话自由生成**：新建项目仍先生成可编辑的画布模板兜底，随后在后台让 Claude 理解「原型骨架」描述并快速写出一版结构不同的 `prototype/index.html`，不再所有项目都长成同一套线框；生成失败会保留初始模板，不阻塞继续使用。
- **对话状态按项目隔离**：每个项目各自保存消息列表、运行中 / 停止中状态；对话中途切到别的项目再切回来，问答记录和正在流式输出的内容都还在，别的项目也不会显示成「正在问答」。

### 修复
- **明确列出的 tab / 页面清单严格锁定**：一句话里写了「三个tab：首页、订单、我的」这类清单时，架构规划与原型提示词只允许这些页面，不再擅自补「商品详情」「兑换确认」「个人中心」等未列出的页面。
- **重新生成原型时清理旧画布草稿**：避免之后在画布编辑器里保存时，把 Claude 生成的新原型覆盖回旧模板。

## [1.1.13] - 2026-12-14

### 修复
- **检查更新不再被 GitHub 接口限流卡住**：优先读取 Release 上的静态 `latest.json`（不占 `api.github.com` 匿名配额），连不上 `github.com` 时才回落到 API；被限流时也会给出「约 N 分钟后再试」的明确提示。共享出口 IP 下不再因为别的程序用掉 60 次/小时而无法检查更新。
- **应用内更新保留加速线路能力**：静态清单里的 API 资产地址会通过 Release 的 `expanded_assets` 页面（同样不占 API 配额）换回标准下载地址，ghfast / gh-proxy 仍可用；映射失败时保留原地址，下载不受影响。
- **Windows 更新清单键兼容**：同时识别 `windows-x86_64-nsis` / `windows-x86_64` / `windows-x86_64-msi`，不再拿不到安装包地址。

## [1.1.12] - 2026-12-14

### 修复
- **新建项目的原型骨架不再套固定底栏 tab**：一句话里明确「单页 / 无 tab」时，架构规划只保留一页；移动端画布底部导航改为从页面清单推导，不再硬编码「首页/分类/消息/我的」，单页或无 tab 时整条底栏不画。一句话创建原型的验收也支持识别换行缩进的 tab 文案。
- **新建项目时的一句话自动归档为原型线索**：创建项目的「原型骨架」描述会写入 `.forge/prototype/clues.json`，后续每次修改原型都会带入这条约束；新建项目弹窗的「原型描述」同步改名为「原型骨架」。

## [1.1.11] - 2026-12-14

### 新增
- **原型线索改为左侧目录**：线索不再浮在预览框上，而是像文件目录一样固定在原型左侧，按页面分组、可逐组折叠；原型预览移到右侧，线索收起后自动占满宽度。左侧目录可往左收成窄条，点竖排标题即可展开。
- **线索按 Markdown 渲染并高亮**：每条线索支持标题、列表、引用、代码块、粗体、行内代码、链接和 `==高亮==`；提炼提示词也要求 Claude 用 Markdown 写线索，关键约束用加粗、具体值用反引号、最重要的词用双等号标出。

## [1.1.10] - 2026-12-14

### 新增
-

### 修复
- **目录已被手动删除的项目也能从列表移除**：移除项目不再校验目录是否还存在；在访达 / 文件管理器里删掉项目文件夹后，Forge 里点「移除」可直接摘掉注册表条目。仍然绝不删除磁盘上的任何文件。

## [1.1.9] - 2026-12-14

### 新增
- **原型线索浮窗**：每次让 Claude 修改原型时，从你的要求里提炼出「说了什么 / 对原型意味着什么 / 属于哪一页」存进项目 `.forge/prototype/clues.json`，在预览区左侧浮窗列出，后续修改自动带入；浮窗可手动收起，切项目 / 重启后仍在。
- **原型提示词全面反模板**：一句话创建与可视化修改都明确禁止套用现成 App 模板、通用四格底栏和没要求过的标配页面/tab；产品名、业务对象、页面名沿用原话，不替换成通用词。

### 修复
- 原型页左侧线索浮窗的样式与现有主题一致，且不占用预览 iframe 的空间。

## [1.1.8] - 2026-12-13

### 修复
- **一句话原型不再擅自加页面/底栏 tab**：用户明确列的页面（如「首页/地图/我的」）会先抽成页面清单并锁进提示词，明令禁止额外页面与「首页/分类/消息/我的」通用底栏；验收阶段增加 tab 核对，出现描述里没有的通用 tab 就自动进入补写轮次去掉。没明确列页面时也从原来的 4~8 页收紧为最多 5 页。

## [1.1.7] - 2026-12-11

### 新增
- **更新线路由用户自主选择**：更新弹窗新增「下载线路」下拉框，可选 GitHub 官方（默认）、ghfast 加速、gh-proxy 加速；选哪条就走哪条，下载失败明确报错并提示可换线路重试，不再在后台偷偷自动切换。
- **原型修改过程浮窗移到预览区左侧**：浮在原型预览框左边空白处，不占文档流、不压缩 iframe 和底部指令条；高度限制在预览区内，思考内容随流式输出自动贴底。
- **UI 页分析报告改为弹窗查看**：移除常驻的「复刻范围」勾选条和「设计稿分析」长文，右上角新增「📄 分析报告」按钮，点开弹窗查看完整报告；「本次改动」面板在任务完成后自动收起。

### 修复
- 更新弹窗显示的下载线路与 Rust 实际使用的线路保持一致。

## [Unreleased]

### 计划

- 页面切换动画与过渡效果可配置
- 多模型切换（Claude 之外的内核）
- 项目模板市场

## [1.1.6] - 2026-12-11

### 新增

- **UI 设计稿按页展示 + 单页复刻/修改**：分析后左栏变成页面画廊，每页一张预览图与状态（未复刻 / 已复刻 / 已修改）；点某一页，右侧显示大图，底部指令条自动带上这张图，可「⚡ 复刻此页」或写一句「把主按钮改成橙色」后「➤ 修改」。原来的「一键复刻」保留为全量 / 勾选范围复刻。
- **页面预览图自动收集**：分析时 Claude 把平台预览图地址写进 `pages.json` 的 `imageUrl`，由 Forge 自己下载；CoDesign 的 `get_artboard_image(download: true)` 落盘到 `.codesign-mcp/artifacts/` 后自动按画板 id 收集。拿不到图的页面显示上传兜底，也可以直接在指令框里粘贴截图。
- **原型一键转成 UI 设计页**：原型页工具栏新增「◫ 生成 UI 设计页」，UI 页选择面板与工作栏也有「原型转 UI」。Forge 会让 Claude 读 `prototype/index.html`，识别页面、hash 路由与切页选择器，写出 `.forge/ui/analysis.md` 和带 `route` / `target` 的 `pages.json`；**随后按项目 UI 规范把每一页重绘成独立设计稿** `.forge/ui/designs/<页面>.html`（内联样式、设计令牌、4/8pt 栅格、交互状态），页面画廊与右侧预览优先展示重绘稿并标「UI」，没有设计稿的页才回落到原型 iframe。可「✨ 生成 UI 设计稿」全量重绘，也可在某页「重绘本页」；转换失败会自动恢复原来的分析与页面状态。
- **原型转 UI 是重绘，不是把原型嵌进来**：设计稿提示词要求丢掉原型的 class、内联样式、配色与卡片实现，按项目组件库规范从零重建；生成后会校验每页是否有内联样式与设计令牌，发现直接 `<iframe>` 嵌原型、缺 `</html>` 或没有令牌的页面会明确报错，不再把「复制原型」当成功。
- **免费图标自动切图**：设计稿里的 Iconify 图标（Lucide / Heroicons / Material Symbols 等）由 Forge 下载为 SVG，保存到 `.forge/ui/designs/assets/icons/` 并内联进 HTML，离线预览也能显示真实图标；下载失败保留在线图标，不阻断设计稿生成。复刻时优先按这些本地 SVG 与项目已有图标组件落地，不用 emoji 或文字符号凑数。
- **UI 产出按大厂规范约束**：分析、复刻、单页修改与原型转 UI 的提示词统一加入视觉质量要求——先对齐项目所用 UI 类型与组件库的官方规范（Ant Design / Element Plus / Vant / Ant Design Mobile / NutUI，无组件库时用 Material Design 3 / Apple HIG），并给出常用库的落地参数（主色、圆角、字号、控件高度、间距、触控区）；再按 4/8pt 间距、字号层级、设计令牌、交互状态、WCAG AA 对比度和 44px 触控区落地；图标与切图优先用 iconfont、Lucide、Heroicons、Material Symbols 等成熟免费方案，不手画粗糙图标。
- **单页任务状态落盘**：每页的「已复刻 / 已修改」、更新时间和最近一次改动说明存进 `.forge/ui/page-status.json`，切项目 / 重启后仍在；全量复刻也会把本次范围标成已复刻。

### 修复

- **`npx skills find` 因权限未获执行（1.1.5 回归）**：预授权规则只写了 `Bash(npx skills:*)`，模型加上 `-y` / `--yes` 或拼上 `; echo` 后就匹配不到。现在同时放行 `npx -y skills`、`npx --yes skills`，并在技能约定里明确要求「保持单条命令，不要用 `;` / `&&` / `|` 拼接」。

## [1.1.5] - 2026-12-11

### 新增

- **对话 / 原型 / UI 任务可随时停止**：对话进行中发送按钮变成「■ 停止」，原型解析/复刻与 UI 分析/复刻的进度面板右上角也有「■ 停止」；只结束当前项目这一类任务的 `claude` 子进程，不会误杀同项目同时跑的别的任务，也不会影响其他项目。
- **消息时间与提问记录按日期分组**：每条对话气泡显示 `MM-DD HH:MM`；右侧提问记录按 `YYYY-MM-DD` 分组，每条左边是问题、右边是时间，默认全部展开，点日期标题可单独收起。
- **所有项目默认预装 grilling + find-skills 技能**：新建、导入以及升级后切到的老项目都会补齐 `.claude/skills/{grilling,find-skills}`；所有对话与一次性任务（原型 / UI / 缺陷修复）的提示词默认开启这两个技能，并预授权 `Skill` 与 `npx skills`。遇到原型创建/修改、UI 复刻、写代码/选型时，Claude 会先用 find-skills 搜索并**替用户挑最合适的方案直接采用**；关键决策未定时按 grilling 分轮追问并给推荐答案。
- **对话历史按项目永久保存**：每轮对话（用户指令、Claude 正文、思考过程、工具名）追加到项目 `.forge/chat/history.jsonl`，切项目 / 重启应用自动恢复；历史里的截图从 `.forge/paste/` 还原成缩略图，不把 base64 写进历史文件。「提问记录」右上角新增「清空」，只删当前项目的对话记录并重置 Claude 会话。
- **日志跟着项目走**：日志在写入应用日志目录的同时，按项目追加到 `<项目>/.forge/logs/forge-YYYY-MM-DD.log`，永久保留、不自动清理；日志页只展示当前项目的记录，切项目不会串。长任务（对话 / 原型 / UI / 缺陷修复）的日志按**发起时的项目**归属，跑到一半切项目也不会记到新项目。清空只删当前项目 `.forge/logs/` 下的日志文件，不动代码与产物。
- **Claude 不跨项目污染**：对话仍以项目目录为 cwd、`session_id` 只存在各自 `.forge/project.json`；回复按「发起时的项目」落盘，中途切项目也不会把内容写进新项目的历史。

### 变更

- 日志页改为**最新在前**，刷新后停在顶部，不用再滚到底找刚发生的事。
- 日志页标题显示当前项目名，并标明日志永久保存在 `.forge/logs/`。

## [1.1.4] - 2026-12-11

### 新增

- **更新弹窗显示当前下载通道**：进度条旁边会显示正在从哪个地址下载（如 `ghfast.top`），官方通道太慢自动切换时会提示「正在切换加速通道」，方便确认加速是否生效。

## [1.1.3] - 2026-12-11

### 修复

- **应用内更新下载卡在 0% / 十几 KB/s**：官方下载地址（`objects.githubusercontent.com`）在部分网络只有十几 KB/s，甚至会卡在重定向。现在下载自己做：连接 10 秒超时，前 12 秒下不到 512 KB 就自动切换到加速通道（`ghfast.top` → `gh-proxy.com`），实测同样的包 3.6 秒下完。安装包仍由 updater 校验 minisign 签名，加速通道改不了包，签名不对直接拒绝安装。
- 下载过程会记录实际使用的通道和字节数到应用日志，出问题时能看出卡在哪一步。

## [1.1.2] - 2026-12-11

### 新增

- **发版产物可镜像到 Cloudflare R2（可选）**：仓库配好 `R2_*` 变量和密钥后，每次发版会自动把安装包与改写过的 `latest.json` 同步到 CDN，应用内更新优先走 CDN；没配置时保持原样。配置步骤见 README「下载加速」。

### 修复

- **UI 复刻失败不再看起来像卡死**：以前出错只闪一条 toast，按钮还停在「复刻中…」、左栏一直停在「Claude 正在把设计复刻进项目…」。现在按钮会恢复，失败原因留在左栏，可以直接重试。
- **claude CLI 不可执行时给出人话提示**：npm 安装残留的占位脚本（`bin/claude` 权限 644）会让 GUI 里启动 claude 直接失败；现在会提示「CLI 文件不可执行，通常是 npm 安装残留」，而不是只抛 `Permission denied`。

## [1.1.1] - 2026-12-11

### 新增

- **应用内更新显示真实进度**：更新弹窗里显示已下载 / 总大小和进度条，下载、安装、重启各阶段都有明确状态，不再只在按钮上跳一个百分比。

### 修复

- **「检查安装包」不再无限转圈**：原来 updater 直接读 `github.com/.../releases/latest/download/latest.json`，在连不上 github.com 的网络（国内常见）会一直卡住。现在改由应用自己从 `api.github.com` 取更新清单，清单里的下载地址本来也是 `api.github.com`，整条链路都不依赖 github.com。
- **更新失败会给出原因**：获取更新清单最多等 20 秒，超时 / 限流 / 该版本还没生成 `latest.json` 都会说清是哪一步出了问题，并保留「发布页」按钮可以手动下载。
- **下载中不会误关弹窗**：安装过程中点 ✕、按 Esc 或点遮罩会提示「正在下载 / 安装更新」，避免中途打断把应用留在半更新状态。

## [1.1.0] - 2026-12-11

### 新增

- **对话打字机与贴底滚动**：思考过程与正文都逐字输出，流式过程中消息区始终贴底；一轮结束后自动收起思考块并滚到最下面，不再手动往下拖。
- **对话粘贴截图**：输入框直接 ⌘V / Ctrl+V 粘贴截图，缩略图挂在输入框上方，可逐张移除；发送时截图落到项目 `.forge/paste/`（已被 git 忽略），路径交给 Claude 用 Read 查看，也支持只发图不写字。
- **原型历史版本**：导入、对话修改、画布导出都会自动存一版（内容没变不重复存，最多 30 版）；预览工具栏可切换查看历史版本，确认后一键恢复，恢复前自动备份当前内容；重新导入会清空旧历史。
- **UI 复刻后查看页面**：复刻完成后多一个「▶ 查看页面」，用 VSCode 风格的内嵌窗口打开项目前端，自动启动本机 Vite dev server（只监听 127.0.0.1），改代码热更新，也可在浏览器打开；关闭窗口或退出应用会结束 dev server。

### 修复

- **一句话原型在应用内白屏**：原型顶部脚本用 `location.replace('#/...')` 做路由时，`srcdoc` iframe 会被导航成 `about:blank`，正文全丢；现在改用 `data:` URL 承载 HTML，hash 路由与 sandbox 都保持不变，浏览器里正常的内容在应用内也能正常显示。
- **「立即更新」按钮不再依赖 Release 是否已附安装包**：有新版就显示按钮，统一走应用内下载/校验/安装；只有拿不到 `latest.json` 时才退回发布页。更新弹窗的提示文案也改为「应用内下载并自动重启」，不再写「手动覆盖安装」。
- **CI 发版签名失败**：GitHub Secret 里的 updater 私钥带了一个结尾 `%`（复制时的提示符），导致 base64 解码失败、三平台构建全部卡在打包后；工作流现在会清理私钥首尾空白与结尾 `%`，并校验私钥非空。

## [1.0.5] - 2026-12-10

### 新增
- **应用内更新（热更新）**：发现新版本后点「立即更新」即开始下载，校验签名后自动替换并重启，不用再去网页下安装包。下载过程在按钮上显示百分比，任何一步失败都会退回「打开下载页」，不会把人卡在弹窗里。
- **UI 复刻按页面选择**：分析设计稿时顺带产出页面清单（`.forge/ui/pages.json`），UI 页顶部出现「复刻范围」，默认全选，可只勾想做的几页再复刻；选中的范围会写进提示词，没选的页面不动。老分析结果没有清单时自动回落到整份复刻。

### 修复
- 「已是最新版本」时不再显示下载按钮，只留一个「知道了」——没更新还催人下载很误导。
- 一键复刻在没勾任何页面时按钮置灰，避免发一次空范围的复刻请求。

## [1.0.4] - 2026-12-10

### 新增
- **启动自动检查更新**：启动后静默拉一次 GitHub Releases，发现新版本弹窗列出「当前 → 最新」、发布日期、更新说明与安装包直链，可直接下载或打开 Release 页面。点「忽略此版本」后同一版本不再提示；设置页脚与菜单栏「Forge → 检查更新…」也能随时手动检查（手动检查不受忽略影响）。
- **原型页直接对话改原型**：原型预览底部新增指令框，一句「把首页卡片改成三列、主色换橙色」就交给 Claude 改，改动只落在项目的 `prototype` 目录，预览自动同步刷新。
- **一句话生成原型骨架**：导入原型时给一句描述，先出可预览的骨架再逐页细化，不必先有现成设计稿。
- **UI 复刻输出区重做**：右侧按码字机效果逐字输出，顶部显示文件路径，代码按当前主题高亮；左右两栏各自独立滚动，长文件不再把整页顶跑。

### 修复
- 原型解析按 Axure / 墨刀的真实页面清单与逐页文案取内容，不再把播放器外壳误当成页面。

## [1.0.3] - 2026-12-10

### 修复
- 导入 Axure / 墨刀在线原型链接（axhub.im 等）不再把播放器外壳当成页面内容。现在会沿用会话抓取 `document.js` 页面清单与逐页文案，再交给 Claude 复刻，解析结果与实际原型对得上。

## [1.0.2] - 2026-12-10

### 修复
- 新建 / 导入项目时未绑定 TAPD，缺陷列表不再错误指向上次绑过的项目。根因是项目级没绑定时会回落全局残留配置；现在绑定完全跟着项目走，没绑定就显示「还没绑定 TAPD 项目」。

## [1.0.1] - 2026-12-10

### 新增

- **首次启动引导**：没装 Claude CLI 时，主界面顶部直接提示「一键安装 / 去设置」，不用钻进设置页才发现内核没装；装好后自动消失，也可手动关闭且不再打扰。
- **macOS 安装引导**：DMG 增加中文背景图（Forge 图标 →「应用程序」文件夹 + 箭头）与 Applications 拖放链接，打开即有明确的安装指引。

### 修复

- **环境检测不再误报**：从 Finder / Dock / DMG 启动的 GUI 应用只继承系统 PATH，导致 `claude` / `node` / `npm` / `npx` 明明装了却被报「未安装」。启动时补全 `~/.local/bin`、`~/.npm-global/bin`、Homebrew、nvm、fnm 等常见目录，检测与调用都走候选路径兜底。
- 现在能识别装在 `~/.npm-global/bin` 的 Claude CLI（旧版候选列表漏了这个最常见的 npm 全局位置）。

## [1.0.0] - 2026-12-10

首个公开版本。一个把「新建项目 → 生成骨架 → 对话开发 → 原型 / 设计稿落地 → 缺陷修复」
串成一条线的桌面工作台，内核是 Claude Code CLI。

### 新增

- **项目管理**：不集中堆在「产物总目录」，新建时自选位置、导入时指向已有目录，用注册表聚合；
  左滑移除（只摘列表不删文件）、右滑置顶、右键菜单、切换项目。
- **新建项目**：类型（PC / 移动端 / 小程序 / uni-app）决定骨架与画布尺寸；前端 React / Vue；
  UI 组件库按类型给（PC：Tailwind / Ant Design / Element Plus；移动：Vant / Ant Design Mobile / NutUI），
  选组件库自动锁定框架；后端 Express / FastAPI / Spring Boot / PHP，数据库 MySQL / PostgreSQL。
  支持一句「原型描述」先让 Claude 规划页面架构再生成。
- **导入已有项目**：浅层全扫识别类型 / 框架 / UI 库 / 后端 / 数据库，每条结论带依据；
  可选「Claude 深度识别」复核启发式结论；导入时补装项目记忆体系技能，不改原代码一行。
- **对话开发**：流式输出正文与思考过程（可折叠）、工具调用可视化、会话保持与自愈、
  项目规范自动注入、提问记录定位、跟随滚动（上翻即停）、页签转圈与完成通知。
- **原型**：导入单个文件 / 整个文件夹 / 原型地址，解析成可内嵌预览的单文件原型；
  三重验收（占位符 / 正文长度 / 收尾闭合）+ 自动补写，不再把空白页当成功；
  支持按项目 UI 规范把原型落成源码；内置画布导出。
- **UI 设计稿**：蓝湖 / CoDesign / Figma 三平台 MCP 接入，分析设计稿并一键复刻成项目源码。
- **TAPD 缺陷**：项目级绑定、缺陷列表与筛选、一键修复（拉详情 → 定位代码 → 改 → 归档）。
- **环境体检**：Claude CLI 缺失可一键安装；TAPD 令牌 / 蓝湖与 CoDesign Cookie 可测试「现在还能不能用」。
- **界面**：中文原生菜单、浅色 / 深色 / 跟随系统三档主题、项目解析耗时徽标、
  退出时二次确认（会中止解析与对话并结束子进程）、AI 生成的应用图标。
- **版本**：语义化版本 + 三处单一来源 + `npm run ver` 统一改版本 + 内置「检查更新」
  （对比 GitHub Releases latest，给出下载地址，不自动替换二进制）。

[Unreleased]: https://github.com/ysanyu/forge-ai-workbench/compare/v1.1.5...HEAD
[1.1.5]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.1.5
[1.1.4]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.1.4
[1.1.3]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.1.3
[1.1.2]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.1.2
[1.1.1]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.1.1
[1.1.0]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.1.0
[1.0.5]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.5
[1.0.4]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.4
[1.0.3]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.3
[1.0.2]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.2
[1.0.1]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.1
[1.0.0]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.0
