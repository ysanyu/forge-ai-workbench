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
- 对创作者只说「兴趣卡」「兴趣卡落地页」，不暴露 opencard / Taro / NestJS / 小程序。";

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
