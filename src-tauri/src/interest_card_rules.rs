//! 抖音兴趣卡规范补充（v2.33.201）。
//!
//! 来源：官方 `interest-card-cli` 0.1.27 的 9 个官方技能（douyin-interest-card-cli / generate /
//! design / capability / llm / browser / optimize / game-perf / game-remix），以及社区实战 skill
//! （monster-echo/douyin-interest-card-studio、cdlufei/xqk）里反复踩过的坑。
//! 由 `interest_card::build_chat_prompt` 注入到每次兴趣卡 Claude 协作提示词，避免只靠
//! 运行时读技能时漏掉硬性约束。

/// 规范正文（提示词片段，标题固定为 `【兴趣卡硬性规范补充`）。
pub const INTEREST_CARD_RULES: &str = "\
【兴趣卡硬性规范补充（官方技能 0.1.27 + 实战，逐条遵守）】
一、作品形态与视觉
- 新建默认按「个人页作品」形态（全屏沉浸式作品）做；已有工程沿用现有形态，不擅自改。
- 每个工程只维护一份 DESIGN.md（原位更新）；先定「## 视觉方向」：主视觉是什么、占多大，构图（左右对峙 / 斜切 / 中心聚焦），9:16 背景露出多少，标题与高光字怎么处理，1~2 个高光动效（只用 transform / opacity），一句话记忆点。
- 去 AI 味：不要默认深蓝底 + 荧光青紫发光 / 廉价玻璃拟态，按主题用实体材质（实木棋盘、宣纸水墨、复古硬件…）；重要改版 / 新卡先出 3~6 套对比方案让创作者拍板；首版不交 emoji 主体占位稿，不把美化留到用户追问之后。
- 选了画风 / 资产风格时按【画风硬约束】执行：角色 / 场景 / HUD / 图标必须按画风生图并落地，禁止几何拼凑的「贴片假人」/ emoji / 默认圆角卡片，素材计划不得写「程序化绘制」整包跳过生图。
二、界面
- 二级页不自绘「返回大厅」按钮（用系统原生返回）；深色页 navigationBarTextStyle: 'white'、浅色 'black'。
- 头部防挤压：左侧标题容器 min-w-0 flex-1 + truncate，右侧胶囊按钮 shrink-0 whitespace-nowrap。
- 禁 text-[10px] / text-[11px] 等任意字号（统一 text-xs 及以上）；输入框统一封装组件（如 @/components/ui/input）。
- 兴趣卡面（OpenCard）：flex 写完整三值 `flex: 1 1 0;`（禁 `flex: 1;`）；只保留唯一一处 __lynx_timing_flag 的 FMP 标记；不嵌套 .widget-body；feed-card.json 的 Button 文案 ≤ 6 个汉字；宿主标题与底部按钮不在卡内重做。
- 禁用 web-view / iframe 打开网页组件。
三、音效
- 普通卡 BGM 只写在 feed/feed-card.json：BgMusicUrl 非空（曲库 / transfer-file 转存 / 本地合成）；新建卡显式写 BgmConfig { auto_play: true, landing_behavior: \"pause\", bgm_ducking_volume: 0.2 }（用户要求关自动播放改 auto_play:false；只动用户要求的那一项，存量卡没要求不用补）；不要在卡 / 落地页里自写 BGM 播放器，也不改 app.config.ts / 产物的 meta.bgm。
- 交互短音效：2~17KB 轻量音频 + createInnerAudioContext 预缓存（触发 stop() + seek(0) + play() 零延迟）+ 关键事件轻震 + 右上角「音效开 / 静音」开关。
- SAR 游戏卡音频按 SAR 文档走引擎播放（Feed 的 BgMusicUrl 由联合构建清空并关闭自动播放）。
四、资源与接口（平台边界）
- 素材一律 `interest-card-cli transfer-file` 转存后使用（临时文件放工程 .tmp/）；串行、相邻 ≥ 1.25 秒；429 暂停至少 retryAfterSeconds + 1 秒，降频后最多恢复一次；禁止 data: / 本地路径 / 外站或带时效参数链接 / 伪造 URL。
- 只调用本工程 server/ 接口与平台 SDK 能力；代码不写第三方接口地址、不请求外站（天气 / 地图 / 行情等先在本地查好写成静态数据或入库）。
- 不要新建 / 修改 / 删除 scripts/ 下的打包、启动、校验脚本（push 会拒绝）；不要把它们改成空壳绕过检查。
五、交付四件套与文案红线
- 标题 1–20 字（名称 + 利益点 / 悬念）；描述 1–120 字，说清「能做什么 → 怎么玩 → 得到什么」；纯前端卡不能联网就如实写成「本地模拟 / AI 裁判打分」。
- 禁感叹号、极限词（最强 / 第一 / 最绝…）、联系方式、导流、站外账号、emoji、花哨符号。
- 图标 200×200 PNG ≤ 2MB，不放小字（1~3 字 / 符号）；封面 1080×1920，所有文字与主视觉落在安全区 y=240~1680，中文字用本地字体渲染，发布后封面锁定（先定稿）。
六、实战踩坑（避免重复踩）
- Canvas 导出：用 canvas.toDataURL('image/png') + tt.getFileSystemManager().writeFile 写 USER_DATA_PATH + tt.saveImageToPhotosAlbum；不要用 canvasToTempFilePath（抖音端回调不返回）；失败回退 tt.previewImage / 复制分享文案。
- 判断抖音端用 typeof tt !== 'undefined'（不要 globalThis.tt）；优先 tt 原生接口，不依赖 Taro 包装层。
- 触摸 / 点击坐标优先读 clientX/clientY，回退 rect.left + touch.x。
- 倒计时与手动提交加 useRef 提交锁，避免同一轮重复记分；结算页进入先 Taro.pageScrollTo({ scrollTop: 0 })；提示条 fixed 定位约 2.4 秒。
- Tailwind 渐变类在预览不生效 → 在 app.css 写自定义渐变类。
七、技能路由与措辞
- 交付前按 douyin-interest-card-optimize 复核图片 / 启动 / 首屏；Canvas 2D / Three 游戏卡再按 douyin-interest-card-game-perf 自检帧耗时与内存；要复刻网页游戏读 douyin-interest-card-game-remix；接 AI 对话 / 图片 / 视频读 douyin-interest-card-llm；预览与截图用 douyin-interest-card-browser。
- 对创作者只说「兴趣卡」「兴趣卡落地页」，不暴露 opencard / Taro / NestJS / 小程序。
八、游戏感：把兴趣卡做成「像游戏」（参考《把内耗弹出地球》/《叠球弹飞》）
- 情绪钩子：一个「情绪对象」（内耗 / 加班 / 早八 / 假期 / 班味…）+ 一个夸张动作（弹出地球 / 送进黑洞 / 吹上月亮）；标题直接用「把 X 弹出地球」，全程把 X 当主角（黄色吊牌标签挂在主体上），失败写「X 又回来了」（随次数递进：又、又又、又又又），结算写「X 扔出地球了，你可别去捡」。
- 一句话规则 + 单手操作：规则压成一句副标题（「点一下，叠一颗」「叠满 12 颗，它就回不来了」）；全程只做一个动作（点击 / 按住 / 拖动），别做多按钮菜单；靠「时机判定（正中 / 早了 / 晚了）+ 连击倍率（x3 → x7 → x31 → x127 → x255 → x511 → x1023 → x2047 → x4095）」做深度；失败给精确到 0.01 秒的差一点（「第 7 颗晚了 0.14 秒」）。
- 现实刻度台阶：不只报分数，把高度 / 进度换算成真实世界参照（3 层楼高 → 最高楼 828 米 → 华山 → 客机 10 公里 → 气球 41 公里 → 太空 100 公里 → 空间站 400 公里 → 看见整个地球 → 月球 38.4 万公里 → 每秒 36 公里飞过月亮），每升一级换更大的数字（超大黄色粗体 + 描边）和参照物小字，让人想看下一层。
- 每级换背景：高度台阶对应背景切换（夜晚街道 → 城市高楼 → 云海日落 → 客机巡航 → 探空气球 → 太空 → 地球全景 → 月球 / 深空）；上升时镜头拉升 + 速度线，落地有回弹重量感。
- 三层反馈：每次命中同时给视觉（球体发光 + 环形冲击波 + 粒子 + 满屏爆闪，连击越高越强，x7 金 / x31 紫 / x127 绿 / x4095 彩虹）、音效（连击升调 / 重击重音）、震动（tt.vibrateShort 短促一下，可开关）；失误给球散落 + 幽默文案；不要只有数字变化。
- 金句文案：标题 / 副标题 / 失败 / 连击（正中 / 连中 2 / 稳住了）/ 结算都写成能复述的短句（「叠了 12 颗，不用谢」「接着叠」「再弹一个」）。
- 结算即分享图：结局画面 = 大标题 + 金句 + 叠了几颗 + 主按钮（再弹一个 / 接着叠），画面本身适合截图分享；可加彩蛋（「天上第 2 颗星」）。
- UI 极简：屏上只留 超大数字 + 参照物小字 HUD、主体堆叠 / 场景、一个吊牌标签、主按钮；进度可用左侧一列彩色圆点（与已叠球同色）；不要堆说明文字与多余按钮（配合界面信息克制铁律）。
- 视觉质感：主角用真实材质（篮球 / 网球等有纹理与高光和倒影）而非 emoji，背景用 AI 生图写实场景，主体大、留白多，简约而美。
九、卡面即玩法（全屏沉浸式，打开就玩）
- 卡面（OpenCard）就是玩法主屏幕：整屏沉浸式（9:16 铺满、无白边），一打开就已经能玩——第一屏即出现可操作的核心玩法（点按 / 长按 / 拖动）。
- 不做「海报 + CTA」结构：不要「点击打开兴趣卡」「进图捡货」「开始游戏」这类跳转按钮，不做「封面海报 → 点击 → 才进入玩法」的二次跳转；首屏不放需要点掉才开始玩的遮罩 / 片头（规则用一句话写在画面里即可）。
- 落地页（MicroApp）承接完整流程 / 结果 / 复盘（如果做），但核心玩法与即时反馈必须在卡面上就能完成；卡面与落地页同一画风、同一套色板。
- 卡面按手机竖屏打满并避开宿主遮挡：HUD 贴四角、不挡主体，重要元素避开最顶部与最底部（宿主标题栏 / 评论条区域）；卡面不是手机壳里的 375 小画框，是整屏。
- 对照参考：兴趣卡《把内耗弹出地球》——录屏里整屏都是可玩区域（球、刻度、连击、背景全在卡面里），没有「点击打开」按钮，打开就开始点。";

/// 供提示词拼接使用的规范块。
pub fn block() -> &'static str {
    INTEREST_CARD_RULES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_cover_official_and_community_points() {
        for want in [
            "【兴趣卡硬性规范补充",
            "个人页作品",
            "DESIGN.md",
            "去 AI 味",
            "返回大厅",
            "flex: 1 1 0;",
            "web-view",
            "auto_play: true",
            "bgm_ducking_volume: 0.2",
            "transfer-file",
            "1.25 秒",
            "scripts/",
            "极限词",
            "y=240~1680",
            "canvasToTempFilePath",
            "clientX/clientY",
            "douyin-interest-card-game-perf",
            "不暴露 opencard / Taro / NestJS / 小程序",
            "八、游戏感",
            "连击倍率",
            "现实刻度台阶",
            "每级换背景",
            "tt.vibrateShort",
            "结算即分享图",
            "画风硬约束",
            "九、卡面即玩法（全屏沉浸式，打开就玩）",
            "不做「海报 + CTA」结构",
            "不要「点击打开兴趣卡」",
            "整屏沉浸式",
        ] {
            assert!(block().contains(want), "兴趣卡规范补充缺少：{want}");
        }
    }

    #[test]
    fn interest_card_chat_prompt_injects_rules() {
        let p = crate::interest_card::build_chat_prompt(
            "/tmp/skill/SKILL.md",
            "把卡面的按钮改短一点",
            "修改一张兴趣卡",
            std::path::Path::new("/tmp/no-such-interest-card"),
            "",
        );
        assert!(p.contains("【兴趣卡硬性规范补充（官方技能 0.1.27 + 实战，逐条遵守）】"), "兴趣卡协作提示词应注入规范补充");
        assert!(p.contains("BgmConfig") && p.contains("transfer-file"), "{}", p);
    }
}
