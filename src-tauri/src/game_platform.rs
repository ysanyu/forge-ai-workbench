//! 小游戏发布平台（多选）与多端同时编译策略。
//!
//! 新建 / 导入小游戏项目时可多选发布平台：Web（浏览器 H5）、微信小游戏、抖音小游戏、
//! 支付宝小游戏、快手小游戏与其他平台（`other:<名称>`）。勾选多个平台时，创建项目的
//! 第一步规划就要求 Claude 先思考并确定「同一份代码同时编译多端」的方案
//! （共享核心玩法 + 平台适配层 + 每个平台独立构建目标与产物目录），并把策略落到
//! `.forge/project.json` / `.forge/arch.json` / `.forge/game-design.md` / README，
//! 后续对话、原型、UI、资产与代码提示词都按同一策略约束。

use serde::Serialize;
use std::path::Path;

pub const PLATFORM_WEB: &str = "web";
pub const PLATFORM_WECHAT: &str = "wechat";
pub const PLATFORM_DOUYIN: &str = "douyin";
pub const PLATFORM_ALIPAY: &str = "alipay";
pub const PLATFORM_KUAISHOU: &str = "kuaishou";
pub const PLATFORM_OTHER: &str = "other";
pub const OTHER_PREFIX: &str = "other:";

/// 预设发布平台（顺序即界面与文案顺序）。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlatformOption {
    pub id: &'static str,
    pub label: &'static str,
    pub short: &'static str,
}

pub const PLATFORM_OPTIONS: &[PlatformOption] = &[
    PlatformOption { id: PLATFORM_WEB, label: "Web（浏览器 H5）", short: "Web" },
    PlatformOption { id: PLATFORM_WECHAT, label: "微信小游戏", short: "微信" },
    PlatformOption { id: PLATFORM_DOUYIN, label: "抖音小游戏", short: "抖音" },
    PlatformOption { id: PLATFORM_ALIPAY, label: "支付宝小游戏", short: "支付宝" },
    PlatformOption { id: PLATFORM_KUAISHOU, label: "快手小游戏", short: "快手" },
    PlatformOption { id: PLATFORM_OTHER, label: "其他平台", short: "其他" },
];

/// 单个平台标识归一：识别别名；`other:<名称>` 保留自填名称；未知名称按自定义平台保留。
pub fn normalize_one(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(rest) = t.strip_prefix(OTHER_PREFIX).or_else(|| t.strip_prefix("other：")) {
        let name = rest.trim();
        return Some(if name.is_empty() {
            PLATFORM_OTHER.to_string()
        } else {
            format!("{}{}", OTHER_PREFIX, name)
        });
    }
    let lower = t.to_lowercase();
    match lower.as_str() {
        "web" | "h5" | "web-h5" | "browser" | "浏览器" | "网页" | "浏览器h5" | "浏览器 h5" => {
            Some(PLATFORM_WEB.to_string())
        }
        "wechat" | "weixin" | "wx" | "weapp" | "wechat-minigame" | "微信" | "微信小游戏" => {
            Some(PLATFORM_WECHAT.to_string())
        }
        "douyin" | "tt" | "toutiao" | "douyin-minigame" | "抖音" | "抖音小游戏" => {
            Some(PLATFORM_DOUYIN.to_string())
        }
        "alipay" | "my" | "支付宝" | "支付宝小游戏" => Some(PLATFORM_ALIPAY.to_string()),
        "kuaishou" | "ks" | "快手" | "快手小游戏" => Some(PLATFORM_KUAISHOU.to_string()),
        "other" | "其他" | "其他平台" | "其它" | "其它平台" => Some(PLATFORM_OTHER.to_string()),
        // 未知名称：按自定义平台保留，不丢用户输入
        _ => Some(format!("{}{}", OTHER_PREFIX, t)),
    }
}

/// 平台列表归一：去空、别名映射、去重；预设平台按固定顺序排在前面，自定义平台随后。
pub fn normalize_platforms(input: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input {
        if let Some(id) = normalize_one(raw) {
            if !out.iter().any(|x| x == &id) {
                out.push(id);
            }
        }
    }
    let rank = |id: &str| PLATFORM_OPTIONS.iter().position(|o| o.id == id);
    let mut preset: Vec<String> = out.iter().filter(|id| rank(id).is_some()).cloned().collect();
    preset.sort_by_key(|id| rank(id).unwrap_or(usize::MAX));
    let custom: Vec<String> = out.into_iter().filter(|id| rank(id).is_none()).collect();
    preset.extend(custom);
    preset
}

/// 小游戏生效平台：未填（老项目 / 老调用）默认只发布 Web（此前小游戏都在浏览器运行）。
pub fn resolve_platforms(input: &[String]) -> Vec<String> {
    let p = normalize_platforms(input);
    if p.is_empty() {
        vec![PLATFORM_WEB.to_string()]
    } else {
        p
    }
}

/// 与 [`resolve_platforms`] 同义（语义更明确：读取项目时用）。
pub fn effective_platforms(input: &[String]) -> Vec<String> {
    resolve_platforms(input)
}

fn custom_name(id: &str) -> Option<&str> {
    id.trim()
        .strip_prefix(OTHER_PREFIX)
        .or_else(|| id.trim().strip_prefix("other："))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// 平台完整中文标签（用于界面与提示词）。
pub fn platform_label(id: &str) -> String {
    let t = id.trim();
    if let Some(name) = custom_name(t) {
        return format!("其他（{}）", name);
    }
    match t {
        PLATFORM_WEB => "Web（浏览器 H5）".to_string(),
        PLATFORM_WECHAT => "微信小游戏".to_string(),
        PLATFORM_DOUYIN => "抖音小游戏".to_string(),
        PLATFORM_ALIPAY => "支付宝小游戏".to_string(),
        PLATFORM_KUAISHOU => "快手小游戏".to_string(),
        PLATFORM_OTHER => "其他平台".to_string(),
        other if other.is_empty() => "Web（浏览器 H5）".to_string(),
        other => format!("其他（{}）", other),
    }
}

/// 平台短标签（项目列表 / 顶栏摘要）。
pub fn platform_short(id: &str) -> String {
    let t = id.trim();
    if let Some(name) = custom_name(t) {
        return name.to_string();
    }
    match t {
        PLATFORM_WEB => "Web".to_string(),
        PLATFORM_WECHAT => "微信".to_string(),
        PLATFORM_DOUYIN => "抖音".to_string(),
        PLATFORM_ALIPAY => "支付宝".to_string(),
        PLATFORM_KUAISHOU => "快手".to_string(),
        PLATFORM_OTHER => "其他".to_string(),
        other if other.is_empty() => "Web".to_string(),
        other => other.to_string(),
    }
}

pub fn platform_labels(ids: &[String]) -> Vec<String> {
    resolve_platforms(ids).iter().map(|id| platform_label(id)).collect()
}

pub fn platform_line(ids: &[String]) -> String {
    platform_labels(ids).join("、")
}

pub fn platform_line_short(ids: &[String]) -> String {
    resolve_platforms(ids)
        .iter()
        .map(|id| platform_short(id))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// 是否同时发布多个平台（多选）。
pub fn is_multi(ids: &[String]) -> bool {
    resolve_platforms(ids).len() > 1
}

/// 各引擎「同一份源码同时编译多端」的落地路线。
pub fn engine_multi_note(engine: &str) -> &'static str {
    match crate::generator::normalize_game_engine(engine) {
        "laya" => "LayaAir 3 官方发布管线支持同一工程发布 Web / 微信小游戏 / 抖音小游戏 / 支付宝小游戏 / 快手小游戏：保持单一 LayaAir 工程（frontend/），用平台发布配置（layaair build <平台> -p . 或 IDE 发布）分别输出各平台包；共享全部 TypeScript 玩法代码，平台差异放适配层用条件编译 / 运行时探测隔离。",
        "godot" => "Godot 4 用同一份 GDScript 工程多端导出：export_presets.cfg 配置 Web（Web/HTML5）与各小游戏平台导出 preset；Web 直接导出，微信 / 抖音等小游戏在 Web 导出基础上套小游戏适配层（game.js + game.json + project.config.json 与 wx / tt API 适配）或官方导出模板；禁止另写一套玩法。",
        "talos" => "Talos Engine 用同一份 TypeScript behaviours + 场景 JSON 工程，按目标平台预留适配层与导出说明（Talos 目前仅支持 Windows 10/11）；在 README 写清各平台构建 / 导出方式与产物目录。",
        _ => "Phaser / PixiJS / Three.js / 原生 Canvas 走「共享核心 + 平台适配层 + Vite 多目标构建」：核心玩法放 src/core/ 不直接调用 window / document / wx / tt / my / ks；适配层 src/platform/ 封装 canvas / 输入 / 存储 / 音频 / 分享 / 生命周期；vite.config.ts 按 TARGET_PLATFORM 切换入口与 outDir（dist/<平台>/），package.json 提供 build:<平台> 脚本；小游戏目标输出 game.js、game.json、project.config.json（支付宝为 mini.project.json）并按平台接入对应 API。",
    }
}

/// 单个平台必须落地的入口文件 / API / 产物要求。
pub fn platform_requirement(id: &str) -> String {
    let t = id.trim();
    if let Some(name) = custom_name(t) {
        return format!(
            "其他平台「{}」：在平台适配层接入该平台 API（画布 / 输入 / 存储 / 音频 / 分享 / 生命周期），在 README 写清构建命令、入口文件与产物目录，不得省略。",
            name
        );
    }
    match t {
        PLATFORM_WEB => "Web（浏览器 H5）：Vite 构建静态产物（dist/web/ 或 dist/），index.html 打开即可玩；不依赖小游戏专属 API。".to_string(),
        PLATFORM_WECHAT => "微信小游戏：产物含 game.js、game.json、project.config.json（appid 用 touristappid 占位），通过 wx.* API 适配（wx.createCanvas / wx.createInnerAudioContext / wx.getStorageSync / wx.onTouchStart / wx.getSystemInfoSync 等），以微信开发者工具可打开运行为准。".to_string(),
        PLATFORM_DOUYIN => "抖音小游戏：产物含 game.js、game.json、project.config.json，通过 tt.* API 适配（tt.createCanvas / tt.createInnerAudioContext / tt.getStorageSync / tt.onTouchStart 等），与微信 API 的差异封装在适配层，以抖音开发者工具可打开运行为准。".to_string(),
        PLATFORM_ALIPAY => "支付宝小游戏：产物含 game.js、game.json、mini.project.json，通过 my.* API 适配（my.createCanvas / my.getStorageSync / my.onTouchStart 等）。".to_string(),
        PLATFORM_KUAISHOU => "快手小游戏：产物含 game.js、game.json、project.config.json，通过 ks.* API 适配（ks.createCanvas / ks.getStorageSync / ks.onTouchStart 等）。".to_string(),
        PLATFORM_OTHER => "其他平台：在平台适配层预留实现，并在 README 写清接入约束、构建命令与产物目录，不得省略。".to_string(),
        other if other.is_empty() => platform_requirement(PLATFORM_WEB),
        other => format!(
            "其他平台「{}」：在平台适配层接入该平台 API，并在 README 写清构建命令、入口文件与产物目录。",
            other
        ),
    }
}

/// 按引擎与平台给出的默认编译策略（Claude 没产出 `platformStrategy` 时兜底）。
pub fn default_strategy(engine: &str, platforms: &[String]) -> String {
    let ps = resolve_platforms(platforms);
    let engine = crate::generator::normalize_game_engine(engine);
    if ps.len() > 1 {
        let list = ps.join(" / ");
        return match engine {
            "laya" => format!(
                "LayaAir 3 同一工程多端发布：共享 TypeScript 玩法代码，按平台发布配置（layaair build <平台> -p .）分别输出 {} 平台包，平台差异用适配层 / 条件编译隔离。",
                list
            ),
            "godot" => format!(
                "Godot 4 同一工程多端导出：export_presets.cfg 配置 {} 导出 preset，共享 GDScript 玩法；Web 直接导出，小游戏平台在 Web 导出上叠小游戏适配层（game.js / game.json / project.config.json）。",
                list
            ),
            "talos" => format!(
                "Talos Engine 同一工程保留共享 behaviours 与平台适配层，按目标平台（{}）分别导出并记录构建命令与产物目录（Talos 仅支持 Windows 10/11）。",
                list
            ),
            _ => format!(
                "共享核心玩法（src/core/）+ 平台适配层（src/platform/）+ Vite 多目标构建（TARGET_PLATFORM 切换入口与 outDir）：package.json 提供各平台 build 脚本，产物输出 dist/<平台>/（{}），小游戏产物含 game.js / game.json / project.config.json（支付宝为 mini.project.json）。",
                list
            ),
        };
    }
    let single = &ps[0];
    match engine {
        "laya" => format!(
            "LayaAir 3 单平台发布：layaair build -p . 输出「{}」产物，共享同一份 TypeScript 玩法代码。",
            platform_label(single)
        ),
        "godot" => format!(
            "Godot 4 单平台导出：export_presets.cfg 配置「{}」导出 preset，godot --headless --export-release 输出产物。",
            platform_label(single)
        ),
        _ => match single.as_str() {
            PLATFORM_WEB => "Vite 单目标构建浏览器 H5：npm run build 输出 dist/，index.html 直接可玩。".to_string(),
            PLATFORM_WECHAT => "微信小游戏单目标：Vite 构建 + wx.* 适配，输出 game.js / game.json / project.config.json，微信开发者工具可打开。".to_string(),
            PLATFORM_DOUYIN => "抖音小游戏单目标：Vite 构建 + tt.* 适配，输出 game.js / game.json / project.config.json，抖音开发者工具可打开。".to_string(),
            PLATFORM_ALIPAY => "支付宝小游戏单目标：Vite 构建 + my.* 适配，输出 game.js / game.json / mini.project.json。".to_string(),
            PLATFORM_KUAISHOU => "快手小游戏单目标：Vite 构建 + ks.* 适配，输出 game.js / game.json / project.config.json。".to_string(),
            other => format!(
                "{} 单目标：在平台适配层接入对应平台 API，输出对应产物目录并在 README 写清构建命令与入口。",
                platform_label(other)
            ),
        },
    }
}

/// 创建项目前「规划架构」提示词里的平台 / 多端编译策略段。
/// 多选平台时要求模型先思考并输出 `platformStrategy`。
pub fn plan_prompt_block(engine: &str, platforms: &[String]) -> String {
    let ps = resolve_platforms(platforms);
    let labels: Vec<String> = ps.iter().map(|id| platform_label(id)).collect();
    let engine_label = crate::generator::game_engine_label(engine);
    if ps.len() > 1 {
        format!(
            "\n\n【发布平台（多选）】{}\n【多端同时编译方案｜创建项目时必须先思考并确定】\n用户要求「一次开发、同时编译到以上全部平台」，不能按平台各写一套重复玩法，也不能只做其中一个平台。你必须结合已锁定引擎 {}，先比较并选定一种能同时构建多端的方案：\n- 方案要点：共享核心层（核心循环 / 状态机 / 数值 / 关卡 / 输入与渲染抽象，不直接调用 window / document / wx / tt / my / ks）+ 平台适配层（画布 / 输入 / 存储 / 音频 / 分享 / 生命周期，一平台一实现）+ 多目标构建（同一份源码，每个平台独立构建命令与产物目录；小游戏产物含 game.js / game.json / project.config.json，支付宝为 mini.project.json）。\n- 引擎路线：{}\n- 必须覆盖全部已选平台：{}；每个平台都要能独立启动完整可玩循环。\n请在 JSON 里额外输出 \"platformStrategy\" 字段（60~200 字）：写清选定的多端编译方式、共享层 / 适配层划分、每个平台的构建命令与产物目录。\n",
            labels.join("、"),
            engine_label,
            engine_multi_note(engine),
            labels.join("、")
        )
    } else {
        format!(
            "\n\n【发布平台】{}\n请在 JSON 里额外输出 \"platformStrategy\" 字段（30~120 字）：写清该平台的构建命令、入口文件与产物目录。\n",
            labels.join("、")
        )
    }
}

/// 后续对话 / 原型 / UI / 代码提示词共用的平台硬约束块。
pub fn platform_block_for(engine: &str, platforms: &[String], strategy: &str) -> String {
    let ps = resolve_platforms(platforms);
    let labels: Vec<String> = ps.iter().map(|id| platform_label(id)).collect();
    let engine = crate::generator::normalize_game_engine(engine);
    let engine_label = crate::generator::game_engine_label(engine);
    let strategy = if strategy.trim().is_empty() {
        default_strategy(engine, &ps)
    } else {
        strategy.trim().to_string()
    };
    let mut reqs = String::new();
    for id in &ps {
        reqs.push_str(&format!("- {}\n", platform_requirement(id)));
    }
    if ps.len() > 1 {
        format!(
            "\n\n---\n【发布平台与多端同时编译（硬性要求｜仅本机项目约定）】\n发布平台（多选）：{}。\n已锁定引擎：{}。当前多端编译策略：{}\n用户明确要求：同一份源码必须能同时编译到以上全部平台，禁止按平台各写一份重复玩法，也禁止只实现其中一个平台。\n1) 先按「共享核心层 + 平台适配层 + 多目标构建」落地，不要绕开已定策略；如需调整方案，先说明理由并同步 README.md 与 .forge/game-design.md。\n2) 共享核心层：核心循环 / 状态机 / 数值 / 关卡 / 输入抽象 / 渲染调度与平台无关，不直接调用 window / document / wx / tt / my / ks。\n3) 平台适配层：统一接口（画布 / 输入 / 存储 / 音频 / 分享 / 系统信息 / 生命周期），每个目标平台各自实现，业务代码只调用适配层。\n4) 多目标构建：同一份源码为每个平台提供独立构建脚本（如 build:web / build:wechat / build:douyin）并输出到各自产物目录；小游戏产物必须包含 game.js、game.json、project.config.json（支付宝用 mini.project.json）并接入对应平台 API。\n5) 引擎路线：{}\n6) 每个已选平台都必须能独立启动完整可玩循环（开始 → 核心玩法 → 胜负结算 → 重开）；缺任一平台入口、空白页或只做静态界面都算未完成。\n7) 在 README.md 与 .forge/game-design.md「多端发布与编译策略」保持记录：共享层 / 适配层 / 各平台构建命令与产物目录。\n【各平台落地要求】\n{}",
            labels.join("、"),
            engine_label,
            strategy,
            engine_multi_note(engine),
            reqs
        )
    } else {
        let single = &ps[0];
        let platform_note = if single == PLATFORM_WEB {
            "本项目只发布 Web（浏览器 H5）：按浏览器直接可玩实现与构建，不要引入小游戏专属 API 或平台工程壳。"
        } else if single == PLATFORM_OTHER || custom_name(single).is_some() {
            "本项目按所选「其他平台」发布：在适配层接入目标平台 API，写清构建命令、入口与产物目录。"
        } else {
            "本项目只发布该小游戏平台：按该平台入口文件（game.js / game.json / project.config.json 或 mini.project.json）与对应 API 实现，平台差异统一封装在适配层。"
        };
        format!(
            "\n\n---\n【发布平台（硬性要求｜仅本机项目约定）】\n发布平台：{}。\n引擎：{}。当前编译策略：{}\n{}\n- {}\n",
            labels.join("、"),
            engine_label,
            strategy,
            platform_note,
            platform_requirement(single)
        )
    }
}

/// 从项目目录读取小游戏平台并生成提示词块（非小游戏返回空串）。
pub fn platform_prompt_block(project_dir: &Path) -> String {
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    if crate::generator::normalize_kind(&meta.kind) != crate::generator::KIND_MINIGAME {
        return String::new();
    }
    platform_block_for(&meta.frontend, &meta.platforms, &meta.platform_strategy)
}

/// 玩法设计卡与 README 使用的「多端发布与编译策略」Markdown 段落。
pub fn markdown_section(engine: &str, platforms: &[String], strategy: &str) -> String {
    let ps = resolve_platforms(platforms);
    let labels: Vec<String> = ps.iter().map(|id| platform_label(id)).collect();
    let engine = crate::generator::normalize_game_engine(engine);
    let engine_label = crate::generator::game_engine_label(engine);
    let strategy = if strategy.trim().is_empty() {
        default_strategy(engine, &ps)
    } else {
        strategy.trim().to_string()
    };
    let mut out = String::new();
    if ps.len() > 1 {
        out.push_str("\n## 多端发布与编译策略（自动注入）\n");
        out.push_str(&format!("- 发布平台（多选）：{}\n", labels.join("、")));
        out.push_str(&format!("- 引擎：{}\n", engine_label));
        out.push_str(&format!("- 编译策略：{}\n", strategy));
        out.push_str("- 硬性要求：同一份源码同时编译全部已选平台（共享核心玩法 + 平台适配层 + 多目标构建），禁止按平台复制多套玩法或只实现其中一个平台；每个平台产物都能独立启动完整可玩循环。\n");
        out.push_str(&format!("- 引擎路线：{}\n", engine_multi_note(engine)));
        for id in &ps {
            out.push_str(&format!("- {}\n", platform_requirement(id)));
        }
        out.push_str("- 验收：每个平台一条构建命令产出各自目录；小游戏产物含 game.js / game.json / project.config.json（支付宝为 mini.project.json）；README 记录各平台构建命令与产物目录。\n");
    } else {
        out.push_str("\n## 发布平台与编译方式（自动注入）\n");
        out.push_str(&format!("- 发布平台：{}\n", labels.join("、")));
        out.push_str(&format!("- 引擎：{}\n", engine_label));
        out.push_str(&format!("- 编译策略：{}\n", strategy));
        out.push_str(&format!("- {}\n", platform_requirement(&ps[0])));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(arr: &[&str]) -> Vec<String> {
        arr.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn normalizes_aliases_dedupes_and_defaults_to_web() {
        assert_eq!(resolve_platforms(&[]), s(&["web"]));
        assert_eq!(normalize_platforms(&[]), Vec::<String>::new());
        assert_eq!(
            normalize_platforms(&s(&["微信小游戏", "web", "抖音", "WEB", "wchat"])),
            s(&["web", "wechat", "douyin", "other:wchat"])
        );
        assert_eq!(
            normalize_platforms(&s(&["other:QQ 小游戏", "ks", "other：QQ 小游戏"])),
            s(&["kuaishou", "other:QQ 小游戏"])
        );
        assert_eq!(platform_label("wechat"), "微信小游戏");
        assert_eq!(platform_label("other:QQ 小游戏"), "其他（QQ 小游戏）");
        assert_eq!(platform_short("web"), "Web");
        assert_eq!(platform_line(&s(&["douyin", "web"])), "Web（浏览器 H5）、抖音小游戏");
        assert!(is_multi(&s(&["web", "wechat"])));
        assert!(!is_multi(&[]));
    }

    #[test]
    fn multi_platform_prompt_requires_simultaneous_multi_target_build() {
        let block = platform_block_for("phaser", &s(&["web", "wechat", "douyin"]), "");
        assert!(block.contains("发布平台（多选）：Web（浏览器 H5）、微信小游戏、抖音小游戏"), "{}", block);
        assert!(block.contains("共享核心层 + 平台适配层 + 多目标构建"), "{}", block);
        assert!(block.contains("禁止按平台各写一份重复玩法"), "{}", block);
        assert!(block.contains("wx.*") && block.contains("tt.*"), "{}", block);
        assert!(block.contains("game.js") && block.contains("project.config.json"), "{}", block);
        assert!(block.contains("共享核心 + 平台适配层 + Vite 多目标构建"), "{}", block);

        let laya = platform_block_for("laya", &s(&["web", "douyin"]), "自定义多端策略");
        assert!(laya.contains("LayaAir 3 官方发布"), "{}", laya);
        assert!(laya.contains("自定义多端策略"), "{}", laya);

        let plan = plan_prompt_block("godot", &s(&["web", "wechat"]));
        assert!(plan.contains("platformStrategy"), "{}", plan);
        assert!(plan.contains("Godot 4"), "{}", plan);
        assert!(plan.contains("微信小游戏") && plan.contains("Web（浏览器 H5）"), "{}", plan);
        assert!(plan.contains("先比较并选定"), "{}", plan);

        let web = platform_block_for("phaser", &s(&["web"]), "");
        assert!(web.contains("发布平台：Web（浏览器 H5）"), "{}", web);
        assert!(web.contains("只发布 Web"), "{}", web);
        assert!(!web.contains("发布平台（多选）"), "{}", web);
    }

    #[test]
    fn markdown_section_and_default_strategy_cover_selected_platforms() {
        let md = markdown_section("canvas", &s(&["web", "alipay"]), "策略X");
        assert!(md.contains("多端发布与编译策略"), "{}", md);
        assert!(md.contains("发布平台（多选）：Web（浏览器 H5）、支付宝小游戏"), "{}", md);
        assert!(md.contains("mini.project.json") && md.contains("my.*"), "{}", md);
        assert!(md.contains("策略X"), "{}", md);

        let one = markdown_section("phaser", &[], "");
        assert!(one.contains("发布平台：Web（浏览器 H5）"), "{}", one);
        assert!(!one.contains("发布平台（多选）"), "{}", one);
        assert!(default_strategy("laya", &s(&["web", "wechat"])).contains("layaair build"));
        assert!(default_strategy("godot", &s(&["web", "douyin"])).contains("export_presets.cfg"));
    }
}
