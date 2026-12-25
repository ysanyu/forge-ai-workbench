//! 导入已有项目时自动识别架构。
//!
//! 目标是「打开就能继续干」：把一个已有仓库指给 Forge，识别出它是什么类型
//! （PC / 移动端 / 小程序 / uni-app）、前端框架、UI 库、后端语言和数据库，
//! 然后登记成 Forge 项目。识别是启发式的，所以每个结论都带上依据（evidence），
//! 前端把依据展示出来，用户能一眼看出结论可不可信、也能手动改类型。

use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

use crate::generator::{self, ProjectMeta, DB_MYSQL};

#[derive(Serialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    pub kind: String,
    pub frontend: String,
    pub ui: String,
    pub backend: String,
    pub database: String,
    /// 小游戏方向：landscape | portrait（非小游戏为空）
    #[serde(default)]
    pub orientation: String,
    /// 已有项目元数据里的小游戏发布平台（可多选）；新建 / 无元数据时为空（前端默认 Web）
    #[serde(default)]
    pub platforms: Vec<String>,
    /// 每条形如「发现 pages.json + manifest.json → uni-app 工程」
    pub evidence: Vec<String>,
    /// 发现的项目规范文件（相对路径），对话时会自动加载并强制遵守
    #[serde(default)]
    pub specs: Vec<String>,
}

/// Claude 深度识别的结果（宽松解析，字段可能缺、可能错，只做参考修正）
#[derive(serde::Serialize, serde::Deserialize, Debug, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AiAnalysis {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub frontend: String,
    #[serde(default)]
    pub ui: String,
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub database: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

fn has(dir: &Path, name: &str) -> bool {
    dir.join(name).exists()
}

fn read(dir: &Path, name: &str) -> Option<String> {
    fs::read_to_string(dir.join(name)).ok()
}

fn read_json(dir: &Path, name: &str) -> Option<Value> {
    serde_json::from_str(&read(dir, name)?).ok()
}

fn exists_dir(dir: &Path) -> bool {
    dir.is_dir()
}

/// 深扫描时跳过的目录：依赖/产物/IDE 配置/文档资料，进去只会浪费时间还容易误判
const SKIP_DIRS: [&str; 14] = [
    "node_modules",
    ".git",
    "dist",
    "build",
    "target",
    "vendor",
    ".idea",
    ".vscode",
    ".claude",
    "docs",
    "doc",
    "test",
    "tests",
    "examples",
];

/// 宽度优先收集子目录（root 本身排最前），深度 ≤ 2、跳过垃圾目录、总量封顶。
///
/// 真实仓库的代码不一定在 frontend/ backend/ 这类约定目录里——有的项目的
/// 前端工程在 `biz-demo/`，有的可能在 `admin/`、`client-web/`。只在固定几个
/// 名字里找会漏掉一整个世界，所以按「浅层全扫」来找。
fn scan_dirs(root: &Path) -> Vec<PathBuf> {
    const MAX_DIRS: usize = 300;

    fn children_of(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(dir)
            .map(|it| {
                it.flatten()
                    .filter(|e| e.path().is_dir())
                    .filter(|e| {
                        !e.path()
                            .file_name()
                            .map(|n| SKIP_DIRS.contains(&n.to_string_lossy().as_ref()))
                            .unwrap_or(false)
                    })
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    let level1 = children_of(root);
    let mut level2 = Vec::new();
    for c in &level1 {
        level2.extend(children_of(c));
    }
    let mut out = vec![root.to_path_buf()];
    out.extend(level1);
    out.extend(level2);
    out.truncate(MAX_DIRS);
    out
}

/// 待检目录：仓库根目录 + 常见子目录。生成的骨架用 frontend/ backend/，
/// 别人的仓库可能是 web/ server/ h5/ 之类，都要看一眼。
fn candidates(root: &Path, names: &[&str]) -> Vec<PathBuf> {
    let mut v = vec![root.to_path_buf()];
    for n in names {
        let p = root.join(n);
        if exists_dir(&p) {
            v.push(p);
        }
    }
    v
}

fn dep_names(pkg: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["dependencies", "devDependencies", "peerDependencies"] {
        if let Some(map) = pkg.get(key).and_then(|v| v.as_object()) {
            for k in map.keys() {
                out.push(k.to_string());
            }
        }
    }
    out
}

fn has_dep(deps: &[String], name: &str) -> bool {
    deps.iter().any(|d| d == name)
}

fn has_dep_prefix(deps: &[String], prefix: &str) -> bool {
    deps.iter().any(|d| d.starts_with(prefix))
}

/// 读源码/配置里的关键字（大小写不敏感），文件不存在就当没命中
fn contains(path: &Path, needle: &str) -> bool {
    match fs::read_to_string(path) {
        Ok(t) => t.to_lowercase().contains(&needle.to_lowercase()),
        Err(_) => false,
    }
}

/// 在浅层目录里找「主」package.json。多个包并存（monorepo / 前后端同仓）时，
/// 取依赖最多、带 build 脚本的那个——那是真正的前端工程。
fn find_pkg(root: &Path) -> Option<(PathBuf, Value)> {
    let mut best: Option<(usize, PathBuf, Value)> = None;
    for c in scan_dirs(root) {
        let Some(v) = read_json(&c, "package.json") else {
            continue;
        };
        let deps = dep_names(&v).len();
        let has_build = v
            .get("scripts")
            .and_then(|s| s.as_object())
            .map(|s| s.contains_key("build"))
            .unwrap_or(false);
        let score = deps + if has_build { 8 } else { 0 };
        if best.as_ref().map(|(s, _, _)| score > *s).unwrap_or(true) {
            best = Some((score, c, v));
        }
    }
    best.map(|(_, p, v)| (p, v))
}

fn is_uniapp(dir: &Path) -> bool {
    has(dir, "pages.json") && (has(dir, "manifest.json") || has(dir, "App.vue"))
}

fn is_wechat_native(dir: &Path) -> bool {
    if let Some(cfg) = read_json(dir, "project.config.json") {
        let t = cfg.get("compileType").and_then(|v| v.as_str()).unwrap_or("miniprogram");
        if t == "miniprogram" && (has(dir, "app.json") || has(dir, "app.js")) {
            return true;
        }
    }
    // 没有 project.config.json 但结构对得上（app.json + 任意 wxml）也算
    has(dir, "app.json") && count_wxml(dir) > 0
}

/// 数一下页面层里的 wxml 文件（只看两层目录，避免大仓库遍历）
fn count_wxml(dir: &Path) -> usize {
    fn count_in(dir: &Path) -> usize {
        let mut n = 0;
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if let Ok(inner) = fs::read_dir(&p) {
                        n += inner
                            .flatten()
                            .filter(|x| x.path().extension().map(|e| e == "wxml").unwrap_or(false))
                            .count();
                    }
                } else if p.extension().map(|e| e == "wxml").unwrap_or(false) {
                    n += 1;
                }
            }
        }
        n
    }
    let mut total = count_in(dir);
    for sub in ["pages", "src", "miniprogram"] {
        let p = dir.join(sub);
        if p.is_dir() {
            total += count_in(&p);
        }
    }
    total
}

fn find_laya_project(dir: &Path) -> bool {
    if has(dir, "project.laya") {
        return true;
    }
    fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .any(|e| e.path().extension().map(|x| x == "laya").unwrap_or(false))
        })
        .unwrap_or(false)
}

fn detect_godot_orientation(dir: &Path) -> String {
    let Some(text) = read(dir, "project.godot") else {
        return "landscape".into();
    };
    let mut width = 0.0;
    let mut height = 0.0;
    for line in text.lines() {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("window/size/viewport_width=") {
            width = v.trim().parse().unwrap_or(0.0);
        } else if let Some(v) = t.strip_prefix("window/size/viewport_height=") {
            height = v.trim().parse().unwrap_or(0.0);
        }
    }
    if height > width && height > 0.0 {
        "portrait".into()
    } else {
        "landscape".into()
    }
}

fn detect_laya_orientation(dir: &Path) -> String {
    if let Some(v) = read_json(&dir.join("settings"), "PlayerSettings.json") {
        if let Some(mode) = v
            .get("resolution")
            .and_then(|r| r.get("screenMode"))
            .and_then(|s| s.as_str())
        {
            if mode.eq_ignore_ascii_case("vertical") || mode.eq_ignore_ascii_case("portrait") {
                return "portrait".into();
            }
            if mode.eq_ignore_ascii_case("horizontal") || mode.eq_ignore_ascii_case("landscape") {
                return "landscape".into();
            }
        }
    }
    if let Some(scene) = read_json(&dir.join("assets"), "Scene.ls") {
        let w = scene.get("width").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let h = scene.get("height").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if h > w && h > 0.0 {
            return "portrait".into();
        }
    }
    "landscape".into()
}

/// Talos Engine 工程的方向：读 `argus.project.json` 的 `window.width/height`。
fn detect_talos_orientation(dir: &Path) -> String {
    if let Some(v) = read_json(dir, "argus.project.json") {
        let w = v
            .get("window")
            .and_then(|x| x.get("width"))
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0);
        let h = v
            .get("window")
            .and_then(|x| x.get("height"))
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0);
        if h > w && h > 0.0 {
            return "portrait".into();
        }
    }
    "landscape".into()
}

/// 识别一个目录。`dir` 是项目根目录（不是某个子目录）。
pub fn detect(dir: &Path) -> Result<Detection, String> {
    if !dir.is_dir() {
        return Err(format!("目录不存在: {}", dir.display()));
    }
    let mut d = Detection::default();
    let mut kind = String::new();

    // 1) uni-app / 小程序这类「一看结构就知道」的优先判定，
    //    否则会被里面的 package.json 误判成普通 Web 项目
    for c in candidates(dir, &["uniapp", "app", "src", "h5"]) {
        if is_uniapp(&c) {
            kind = "uniapp".to_string();
            d.frontend = "uni-app".to_string();
            d.evidence.push(format!(
                "{} 下有 pages.json + manifest.json → uni-app 工程",
                rel(dir, &c)
            ));
            break;
        }
    }
    if kind.is_empty() {
        for c in candidates(dir, &["miniprogram", "src", "dist", "app"]) {
            if is_wechat_native(&c) {
                kind = "miniprogram".to_string();
                d.frontend = "wechat-native".to_string();
                d.evidence.push(format!(
                    "{} 下有 app.json + project.config.json / wxml 页面 → 微信原生小程序",
                    rel(dir, &c)
                ));
                break;
            }
        }
    }

    // 1.5) Godot / LayaAir 工程：纯文本 / TS 工程，不靠 package.json 里的大依赖判断
    if kind.is_empty() {
        for c in scan_dirs(dir) {
            if has(&c, "project.godot") {
                kind = "minigame".to_string();
                d.frontend = "godot".to_string();
                d.ui = "none".to_string();
                d.orientation = detect_godot_orientation(&c);
                let (w, h) = generator::orientation_size(&d.orientation);
                d.evidence.push(format!(
                    "{} 下有 project.godot（{}×{}）→ Godot 4 小游戏（{}）",
                    rel(dir, &c),
                    w,
                    h,
                    generator::orientation_label(&d.orientation)
                ));
                break;
            }
            if find_laya_project(&c) {
                kind = "minigame".to_string();
                d.frontend = "laya".to_string();
                d.ui = "none".to_string();
                d.orientation = detect_laya_orientation(&c);
                let (w, h) = generator::orientation_size(&d.orientation);
                d.evidence.push(format!(
                    "{} 下有 .laya 工程文件（{}×{}）→ LayaAir 3 小游戏（{}）",
                    rel(dir, &c),
                    w,
                    h,
                    generator::orientation_label(&d.orientation)
                ));
                break;
            }
            if has(&c, "argus.project.json") {
                kind = "minigame".to_string();
                d.frontend = "talos".to_string();
                d.ui = "none".to_string();
                d.orientation = detect_talos_orientation(&c);
                let (w, h) = generator::orientation_size(&d.orientation);
                d.evidence.push(format!(
                    "{} 下有 argus.project.json（{}×{}）→ Talos Engine 小游戏（{}）",
                    rel(dir, &c),
                    w,
                    h,
                    generator::orientation_label(&d.orientation)
                ));
                break;
            }
        }
    }

    // 2) 前端框架与 UI
    if let Some((pkgdir, pkg)) = find_pkg(dir) {
        let deps = dep_names(&pkg);
        let game_engine = ["phaser", "pixi.js", "three"]
            .iter()
            .find(|name| has_dep(&deps, name))
            .map(|name| match *name {
                "pixi.js" => "pixi",
                "three" => "three",
                _ => "phaser",
            });
        if has_dep_prefix(&deps, "@tarojs/") {
            kind = "miniprogram".to_string();
            d.frontend = "taro".to_string();
            d.evidence.push(format!("{} 依赖 @tarojs/* → Taro 多端项目", rel(dir, &pkgdir)));
        } else if let Some(engine) = game_engine {
            kind = "minigame".to_string();
            d.frontend = engine.to_string();
            d.ui = "none".to_string();
            d.evidence.push(format!(
                "{} 依赖 {} → 纯代码小游戏（{}）",
                rel(dir, &pkgdir),
                engine,
                generator::game_engine_label(engine)
            ));
        } else if d.frontend.is_empty() {
            // 只有还没判定出前端时才按依赖推断，避免把 uni-app 工程改写成 "vue"
            if has_dep(&deps, "vue") || has_dep_prefix(&deps, "vue-router") {
                d.frontend = "vue".to_string();
                d.evidence.push(format!("{} 依赖 vue → Vue 项目", rel(dir, &pkgdir)));
            } else if has_dep(&deps, "react") || has_dep(&deps, "react-dom") {
                d.frontend = "react".to_string();
                d.evidence.push(format!("{} 依赖 react → React 项目", rel(dir, &pkgdir)));
            } else {
                d.frontend = "unknown".to_string();
                d.evidence.push(format!("{} 里没看到 vue / react 依赖", rel(dir, &pkgdir)));
            }
        }

        // UI 库：按「桌面库 / 移动库」分开记，后面判断类型时要用
        let ui_rules: [(&str, &str); 7] = [
            ("element-plus", "element-plus"),
            ("antd", "antd"),
            ("antd-mobile", "antd-mobile"),
            ("vant", "vant"),
            ("@nutui/nutui", "nutui"),
            ("varlet", "varlet"),
            ("tailwindcss", "tailwind"),
        ];
        for (dep, ui) in ui_rules {
            if has_dep(&deps, dep) {
                d.ui = ui.to_string();
                let label = if ui == "tailwind" { "Tailwind" } else { ui };
                d.evidence.push(format!("依赖 {} → UI 用 {}", dep, label));
                break;
            }
        }
        if d.ui.is_empty() && !d.frontend.is_empty() {
            d.ui = if d.frontend == "wechat-native" || d.frontend == "uni-app" {
                "native".to_string()
            } else {
                "none".to_string()
            };
        }

        // 移动端信号：移动端组件库 / 适配方案 / 视口锁死
        let mobile_deps = [
            "vant",
            "antd-mobile",
            "@nutui/nutui",
            "@nutui/nutui-react",
            "varlet",
            "amfe-flexible",
            "lib-flexible",
            "postcss-px-to-viewport",
            "postcss-pxtorem",
            "vant-weapp",
        ];
        let mut mobile_hit = mobile_deps.iter().find(|m| has_dep(&deps, m)).map(|m| m.to_string());
        if mobile_hit.is_none() {
            for c in candidates(dir, &["frontend", "web", "h5", "client"]) {
                if let Some(html) = read(&c, "index.html") {
                    if html.contains("user-scalable=no") || html.contains("maximum-scale=1") {
                        mobile_hit = Some("index.html 锁死视口".to_string());
                        break;
                    }
                }
            }
        }
        if kind.is_empty() || kind == "pc" {
            if let Some(sig) = &mobile_hit {
                kind = "mobile".to_string();
                d.evidence.push(format!("{} → 移动端 H5", sig));
            }
        }
    } else if kind.is_empty() {
        // 没有 package.json、也不是小程序/uni-app：多半不是前端工程，如实说
        d.frontend = "unknown".to_string();
        d.evidence
            .push("没找到 package.json，按目录结构判断（可能不是前端工程）".into());
    }

    // 3) 后端与数据库：浅层全扫（backend/ server/ 之外，pom.xml 藏在别的子目录里也能找到）
    for c in scan_dirs(dir) {
        if has(&c, "pom.xml") || has(&c, "build.gradle") || has(&c, "build.gradle.kts") {
            d.backend = "java-spring".to_string();
            let spring = contains(&c.join("pom.xml"), "spring-boot")
                || contains(&c.join("build.gradle"), "springframework.boot");
            d.evidence.push(format!(
                "{} 下有 Maven/Gradle 构建文件{} → Java 后端",
                rel(dir, &c),
                if spring { "（含 Spring Boot）" } else { "" }
            ));
            break;
        }
        if has(&c, "requirements.txt") || has(&c, "pyproject.toml") || has(&c, "manage.py") {
            d.backend = "python-fastapi".to_string();
            let fastapi = contains(&c.join("requirements.txt"), "fastapi")
                || contains(&c.join("pyproject.toml"), "fastapi");
            d.evidence.push(format!(
                "{} 下有 Python 依赖清单{} → Python 后端",
                rel(dir, &c),
                if fastapi { "（FastAPI）" } else { "" }
            ));
            break;
        }
        if let Some(pkg) = read_json(&c, "package.json") {
            let deps = dep_names(&pkg);
            if deps.iter().any(|x| ["express", "koa", "fastify", "@nestjs/core"].contains(&x.as_str())) {
                d.backend = "node-express".to_string();
                d.evidence.push(format!("{} 的 package.json 里有 Node 服务端框架 → Node 后端", rel(dir, &c)));
                break;
            }
        }
    }
    if d.backend.is_empty() {
        d.backend = "none".to_string();
    }

    if d.backend != "none" {
        d.database = detect_db(dir, &d.backend);
        match d.database.as_str() {
            "" => {
                d.database = DB_MYSQL.to_string();
                d.evidence
                    .push("没看到数据库依赖，按约定默认 MySQL".to_string());
            }
            db => d.evidence.push(format!("连接串/依赖里出现 {} → 数据库 {}", db, db.to_uppercase())),
        }
    }

    // 4) 项目规范：不决定类型，但决定导入后的对话方式——有规范的仓库，对话必须按规范来
    let spec = crate::spec::discover(dir);
    if !spec.files.is_empty() {
        d.specs = spec.files.iter().map(|f| f.name.clone()).collect();
        d.evidence.push(format!(
            "发现项目规范 {} → 对话时会自动加载并强制遵守",
            d.specs.join("、")
        ));
    }
    if spec.skills > 0 {
        d.evidence.push(format!(
            ".claude/skills 里有 {} 个项目技能 → 规范驱动的项目",
            spec.skills
        ));
    }

    if kind.is_empty() {
        kind = "pc".to_string();
        d.evidence.push("没有移动端/小程序特征 → 按 PC 处理".to_string());
    }
    d.kind = kind;
    if d.frontend.is_empty() {
        d.frontend = generator::default_frontend(&d.kind).to_string();
    }
    if d.ui.is_empty() {
        d.ui = generator::default_ui(&d.kind, &d.frontend).to_string();
    }
    if d.kind == "minigame" && d.orientation.is_empty() {
        d.orientation = "landscape".to_string();
    }
    // 已有 Forge 元数据时带回小游戏发布平台，导入弹窗按原值回显
    if d.kind == "minigame" {
        if let Some(meta) = generator::read_meta(dir) {
            if !meta.platforms.is_empty() {
                d.platforms = crate::game_platform::resolve_platforms(&meta.platforms);
            }
        }
    }
    Ok(d)
}

fn detect_db(dir: &Path, _backend: &str) -> String {
    let probes: [&str; 6] = [
        "pom.xml",
        "build.gradle",
        "requirements.txt",
        "pyproject.toml",
        "application.yml",
        "application.properties",
    ];
    let mut texts: Vec<String> = Vec::new();
    for c in scan_dirs(dir) {
        for p in probes {
            if let Some(t) = read(&c, p) {
                texts.push(t.to_lowercase());
            }
        }
        // Java 的 resources 目录多一层
        if let Some(t) = read(&c.join("src/main/resources"), "application.yml") {
            texts.push(t.to_lowercase());
        }
        if let Some(pkg) = read_json(&c, "package.json") {
            texts.push(dep_names(&pkg).join(" ").to_lowercase());
        }
    }
    let joined = texts.join("\n");
    if joined.is_empty() {
        return String::new();
    }
    // 先看谁先出现：同时装了 mysql 和 pg 的项目，连接串通常是其中一个
    let order = [
        ("mysql", "mysql"),
        ("postgres", "postgres"),
        ("pgsql", "postgres"),
        ("sqlite", "sqlite"),
        ("oracle", "oracle"),
        ("mongo", "mongodb"),
    ];
    for (needle, name) in order {
        if joined.contains(needle) {
            return name.to_string();
        }
    }
    String::new()
}

fn rel(root: &Path, p: &Path) -> String {
    if p == root {
        "项目根目录".to_string()
    } else {
        p.strip_prefix(root)
            .map(|s| format!("{}/", s.display()))
            .unwrap_or_else(|_| p.display().to_string())
    }
}

/// 把 Claude 深度识别的结果合并进启发式结论。
///
/// Claude 真的读过目录里的文件，所以字段冲突时**以 Claude 为准**，
/// 但每处改判都写进 evidence——用户看得见启发式原来判成了什么。
fn apply_field(
    field: &mut String,
    ai_val: &str,
    label: &str,
    valid: fn(&str) -> bool,
    evidence: &mut Vec<String>,
) {
    let v = ai_val.trim();
    if v.is_empty() || !valid(v) || *field == v {
        return;
    }
    let old = field.clone();
    *field = v.to_string();
    evidence.push(format!(
        "Claude 深度识别：{} = {}（启发式判成 {}，以 Claude 为准）",
        label,
        v,
        if old.is_empty() { "未知".to_string() } else { old }
    ));
}

fn valid_kind(v: &str) -> bool {
    matches!(v, "pc" | "mobile" | "miniprogram" | "uniapp" | "minigame")
}

fn valid_token(v: &str) -> bool {
    // 框架/组件库标识都是 ASCII 小写词（vue、element-plus、java-spring）；
    // 模型偶尔会说「看情况」「无」这类话，含中日韩字符的一律不采纳
    !v.is_empty()
        && v.len() <= 30
        && !v.contains(char::is_whitespace)
        && v != "unknown"
        && v != "n/a"
        && v.chars().any(|c| c.is_ascii_alphanumeric())
        && !v.chars().any(|c| {
            matches!(
                c as u32,
                0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x3000..=0x303F
            )
        })
}

// ---------------- Claude 深度识别 ----------------

/// 深度识别提示词。启发式结论作为「已知线索」给模型，让它核实或推翻；
/// cwd 设在项目根，模型可以用 Read/Glob 真正去翻目录，而不是凭目录名猜。
pub fn analysis_prompt(dir: &str, det: &Detection) -> String {
    let hint = serde_json::json!({
        "kind": det.kind,
        "frontend": det.frontend,
        "ui": det.ui,
        "backend": det.backend,
        "database": det.database,
    });
    format!(
        r#"你是资深架构师。请实际查看目录里的文件（package.json、pom.xml、pages.json、源码目录等），判断这个仓库的真实技术形态。

项目目录：{dir}
快速启发式识别的结果（可能不准，请核实或推翻）：{hint}

判断要求：
1. 前端代码可能藏在任意子目录（如 biz-demo/、admin/、client/），不要只看根目录。
2. 后端同理：pom.xml / requirements.txt / 服务端 package.json 藏在子目录里也要找。
3. 纯文档/资料目录（docs、部署包、SDK）不算后端，除非里面真的是可构建的工程。
4. kind 只能是 pc / mobile / miniprogram / uniapp / minigame 之一；判断依据是页面形态与 UI 库，不是框架名；依赖 phaser / pixi.js / three 等纯代码游戏引擎、或存在 argus.project.json / project.godot / project.laya 的按 minigame（frontend 分别填 phaser / pixi / three / talos / godot / laya）。
5. ui 填组件库小写标识（antd / element-plus / vant / antd-mobile / nutui / tailwind / native / none）；没把握就填 none。
6. database 只填 mysql / postgres / sqlite / oracle / mongodb，没有后端就留空。

只输出一个 JSON 对象，不要解释、不要 Markdown 代码块：
{{"kind":"...","frontend":"...","ui":"...","backend":"...","database":"...","summary":"一句话概括这个项目是做什么的、用了什么技术","evidence":["依据1","依据2"]}}"#,
        dir = dir,
        hint = hint
    )
}

/// 解析深度识别输出。解析不出就返回 None（调用方保留启发式结果）。
pub fn parse_analysis(raw: &str) -> Option<AiAnalysis> {
    let slice = crate::architect::json_slice(raw)?;
    let v: serde_json::Value = serde_json::from_str(slice).ok()?;
    let get = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let evidence: Vec<String> = v
        .get("evidence")
        .and_then(|e| e.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    // 连 kind 都没给就当无效输出
    if get("kind").is_empty() {
        return None;
    }
    Some(AiAnalysis {
        kind: get("kind"),
        frontend: get("frontend"),
        ui: get("ui"),
        backend: get("backend"),
        database: get("database"),
        summary: get("summary"),
        evidence,
    })
}

/// 合并 Claude 深度识别。kind 之外的字段只在 Claude 给了有效值时覆盖。
pub fn merge_ai(det: &mut Detection, ai: &AiAnalysis) {    let kind = generator::normalize_kind(&ai.kind);
    apply_field(&mut det.kind, kind, "类型", valid_kind, &mut det.evidence);
    apply_field(&mut det.frontend, &ai.frontend, "前端", valid_token, &mut det.evidence);
    apply_field(&mut det.ui, &ai.ui, "UI", valid_token, &mut det.evidence);
    apply_field(&mut det.backend, &ai.backend, "后端", valid_token, &mut det.evidence);
    apply_field(&mut det.database, &ai.database, "数据库", valid_token, &mut det.evidence);
    for e in &ai.evidence {
        let e = e.trim();
        if !e.is_empty() {
            det.evidence.push(format!("Claude：{}", e));
        }
    }
}

/// 导入目录为 Forge 项目：识别 + 写 `.forge/project.json` + 返回元数据。
///
/// 已有 `.forge/project.json` 时不覆盖用户已经确认过的字段，只补空值
/// （例如之前识别失败留下的空 `kind`），并保留 session_id 这类运行时状态。
/// `ai` 是导入弹窗里「深度识别」拿到的结论，有就合并进来（用户的类型选择仍然最高）。
pub fn import(
    dir: &Path,
    kind_override: Option<&str>,
    orientation_override: Option<&str>,
    ai: Option<&AiAnalysis>,
) -> Result<ProjectMeta, String> {
    let abs = fs::canonicalize(dir).map_err(|e| format!("无法访问目录 {}: {}", dir.display(), e))?;
    if !abs.is_dir() {
        return Err(format!("不是目录: {}", abs.display()));
    }
    let name = abs
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("无法从路径推断项目名")?;

    let mut det = detect(&abs)?;
    if let Some(ai) = ai {
        merge_ai(&mut det, ai);
    }
    if let Some(k) = kind_override.map(str::trim).filter(|k| !k.is_empty()) {
        let normalized = generator::normalize_kind(k);
        if normalized != det.kind {
            det.evidence.push(format!(
                "类型按你的选择记为 {}（自动识别为 {}）",
                normalized, det.kind
            ));
            det.kind = normalized.to_string();
            if normalized == "minigame" {
                det.ui = "none".to_string();
                det.orientation = "landscape".to_string();
            } else {
                det.orientation.clear();
            }
            // 改成移动端/小程序后，桌面 UI 就不适用了，换成该类型的默认 UI
            if !generator::ui_options(&det.kind, &det.frontend).contains(&det.ui.as_str()) {
                det.ui = generator::default_ui(&det.kind, &det.frontend).to_string();
            }
        }
    }
    if det.kind == "minigame" {
        let picked = orientation_override
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .unwrap_or(det.orientation.as_str());
        det.orientation = generator::normalize_orientation(picked).to_string();
        if let Some(o) = orientation_override.map(str::trim).filter(|o| !o.is_empty()) {
            let label = generator::orientation_label(o);
            let note = format!("方向按你的选择记为 {}", label);
            if !det.evidence.iter().any(|e| e.contains(&note)) {
                det.evidence.push(note);
            }
        }
    } else {
        det.orientation.clear();
    }

    let mut meta = generator::read_meta(&abs).unwrap_or_else(|| ProjectMeta {
        name: name.clone(),
        created_at: chrono::Local::now().to_rfc3339(),
        ..Default::default()
    });
    if meta.name.is_empty() {
        meta.name = name;
    }
    if meta.path.is_empty() {
        meta.path = abs.to_string_lossy().to_string();
    }
    if meta.kind.is_empty() {
        meta.kind = det.kind.clone();
    }
    if meta.frontend.is_empty() {
        meta.frontend = det.frontend.clone();
    }
    if meta.ui.is_empty() {
        meta.ui = det.ui.clone();
    }
    if meta.backend.is_empty() {
        meta.backend = det.backend.clone();
    }
    if meta.database.is_empty() {
        meta.database = det.database.clone();
    }
    if meta.kind == "minigame" {
        if meta.orientation.is_empty() || orientation_override.map(str::trim).map(|o| !o.is_empty()).unwrap_or(false) {
            meta.orientation = generator::normalize_orientation(&det.orientation).to_string();
        }
        // 发布平台：保留项目已有值；没有则按检测带回的值 / 默认 Web
        let base = if meta.platforms.is_empty() {
            det.platforms.clone()
        } else {
            meta.platforms.clone()
        };
        meta.platforms = crate::game_platform::resolve_platforms(&base);
        if meta.platform_strategy.trim().is_empty() {
            meta.platform_strategy = crate::game_platform::default_strategy(&meta.frontend, &meta.platforms);
        }
    } else {
        meta.orientation.clear();
        meta.platforms.clear();
        meta.platform_strategy.clear();
    }
    if meta.created_at.is_empty() {
        meta.created_at = chrono::Local::now().to_rfc3339();
    }
    if meta.description.is_empty() {
        if let Some(ai) = ai {
            let s = ai.summary.trim();
            if !s.is_empty() {
                meta.description = s.to_string();
            }
        }
    }

    // 项目记忆体系技能：导入的项目没有就补装（已自带技能的项目已有则跳过）
    crate::memory_skill::ensure(&abs)?;
    // grilling / find-skills：所有项目默认预装，对话里默认开启
    crate::builtin_skills::ensure(&abs)?;

    generator::write_meta(&abs, &meta)?;
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-import-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn w(dir: &Path, name: &str, content: &str) {
        let p = dir.join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }

    #[test]
    fn detects_react_desktop_project() {
        let d = tmp();
        w(&d, "frontend/package.json", r#"{"dependencies":{"react":"^18","antd":"^5"}}"#);
        w(&d, "backend/package.json", r#"{"dependencies":{"express":"^4"}}"#);
        w(&d, "backend/.env.example", "DATABASE_URL=mysql://root@127.0.0.1:3306/app\n");
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "pc");
        assert_eq!(det.frontend, "react");
        assert_eq!(det.ui, "antd");
        assert_eq!(det.backend, "node-express");
        assert_eq!(det.database, "mysql");
        assert!(det.evidence.iter().any(|e| e.contains("react")));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_mobile_vue_project_by_vant() {
        let d = tmp();
        w(&d, "frontend/package.json", r#"{"dependencies":{"vue":"^3","vant":"^4"}}"#);
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "mobile");
        assert_eq!(det.ui, "vant");
        assert_eq!(det.backend, "none");
        assert!(det.database.is_empty(), "没有后端就不该有数据库");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_mobile_by_viewport_lock() {
        let d = tmp();
        w(&d, "frontend/package.json", r#"{"dependencies":{"react":"^18"}}"#);
        w(
            &d,
            "frontend/index.html",
            r#"<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no" />"#,
        );
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "mobile");
        assert!(det.evidence.iter().any(|e| e.contains("视口")));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_wechat_miniprogram() {
        let d = tmp();
        w(&d, "project.config.json", r#"{"compileType":"miniprogram"}"#);
        w(&d, "app.json", r#"{"pages":["pages/index/index"]}"#);
        w(&d, "pages/index/index.wxml", "<view>hi</view>");
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "miniprogram");
        assert_eq!(det.frontend, "wechat-native");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_minigame_engine_dependency() {
        let d = tmp();
        w(&d, "frontend/package.json", r#"{"dependencies":{"phaser":"^3.90.0"}}"#);
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "minigame");
        assert_eq!(det.frontend, "phaser");
        assert_eq!(det.ui, "none");
        assert!(det.evidence.iter().any(|e| e.contains("小游戏")), "{:?}", det.evidence);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_godot_project_and_portrait_orientation() {
        let d = tmp();
        w(
            &d,
            "frontend/project.godot",
            "config_version=5\n\n[application]\nconfig/name=\"竖屏游戏\"\n\n[display]\nwindow/size/viewport_width=540\nwindow/size/viewport_height=960\nwindow/handheld/orientation=1\n",
        );
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "minigame");
        assert_eq!(det.frontend, "godot");
        assert_eq!(det.ui, "none");
        assert_eq!(det.orientation, "portrait");
        assert!(det.evidence.iter().any(|e| e.contains("project.godot") && e.contains("竖屏")), "{:?}", det.evidence);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_laya_project_and_orientation() {
        let d = tmp();
        w(&d, "frontend/project.laya", "{\"version\":\"3.4.0\"}");
        w(&d, "frontend/package.json", r#"{"devDependencies":{"typescript":"^5.6.0"}}"#);
        w(
            &d,
            "frontend/settings/PlayerSettings.json",
            r#"{"resolution":{"screenMode":"vertical"}}"#,
        );
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "minigame");
        assert_eq!(det.frontend, "laya");
        assert_eq!(det.ui, "none");
        assert_eq!(det.orientation, "portrait");
        assert!(det.evidence.iter().any(|e| e.contains(".laya") && e.contains("LayaAir")), "{:?}", det.evidence);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_talos_project_and_orientation() {
        let d = tmp();
        w(
            &d,
            "frontend/argus.project.json",
            r#"{"schemaVersion":1,"startupScene":"scenes/main.scene.json","window":{"width":540,"height":960}}"#,
        );
        w(&d, "frontend/scenes/main.scene.json", r#"{"version":1,"entities":[]}"#);
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "minigame");
        assert_eq!(det.frontend, "talos");
        assert_eq!(det.ui, "none");
        assert_eq!(det.orientation, "portrait");
        assert!(det.evidence.iter().any(|e| e.contains("argus.project.json") && e.contains("Talos Engine")), "{:?}", det.evidence);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn import_keeps_detected_orientation_and_allows_override() {
        let d = tmp();
        w(
            &d,
            "frontend/project.godot",
            "config_version=5\n[display]\nwindow/size/viewport_width=960\nwindow/size/viewport_height=540\n",
        );
        let meta = import(&d, None, None, None).unwrap();
        assert_eq!(meta.kind, "minigame");
        assert_eq!(meta.frontend, "godot");
        assert_eq!(meta.orientation, "landscape");

        let meta2 = import(&d, Some("minigame"), Some("portrait"), None).unwrap();
        assert_eq!(meta2.orientation, "portrait", "用户手选方向应覆盖识别结果");
        let raw = fs::read_to_string(d.join(".forge/project.json")).unwrap();
        assert!(raw.contains("\"orientation\": \"portrait\""), "{}", raw);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn non_minigame_clears_orientation() {
        let d = tmp();
        w(&d, "frontend/package.json", r#"{"dependencies":{"react":"^18"}}"#);
        let meta = import(&d, None, Some("portrait"), None).unwrap();
        assert_eq!(meta.kind, "pc");
        assert!(meta.orientation.is_empty());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_uniapp() {
        let d = tmp();
        w(&d, "pages.json", r#"{"pages":[]}"#);
        w(&d, "manifest.json", r#"{"vueVersion":"3"}"#);
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "uniapp");
        assert_eq!(det.frontend, "uni-app");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_taro_as_miniprogram() {
        let d = tmp();
        w(&d, "package.json", r#"{"dependencies":{"@tarojs/taro":"^3","@tarojs/components":"^3"}}"#);
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "miniprogram");
        assert_eq!(det.frontend, "taro");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_java_backend_and_mysql() {
        let d = tmp();
        w(
            &d,
            "backend/pom.xml",
            "<project><dependency><artifactId>spring-boot-starter-web</artifactId></dependency><dependency><artifactId>mysql-connector-j</artifactId></dependency></project>",
        );
        let det = detect(&d).unwrap();
        assert_eq!(det.backend, "java-spring");
        assert_eq!(det.database, "mysql");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn detects_python_backend_without_db_deps_defaults_mysql() {
        let d = tmp();
        w(&d, "backend/requirements.txt", "fastapi==0.115.0\nuvicorn==0.30.0\n");
        let det = detect(&d).unwrap();
        assert_eq!(det.backend, "python-fastapi");
        assert_eq!(det.database, "mysql", "后端存在但没装驱动 → 按默认 MySQL 记");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn import_writes_meta_and_keeps_existing_fields() {
        let d = tmp();
        w(&d, "frontend/package.json", r#"{"dependencies":{"vue":"^3","vant":"^4"}}"#);
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        let meta = import(&d, None, None, None).unwrap();
        assert_eq!(meta.kind, "mobile");
        assert_eq!(meta.name, name);
        assert!(d.join(".forge/project.json").exists());

        // 再导入一次：用户手改过的 name 不能被覆盖
        let mut m = generator::read_meta(&d).unwrap();
        m.name = "自定义名字".into();
        generator::write_meta(&d, &m).unwrap();
        let again = import(&d, None, None, None).unwrap();
        assert_eq!(again.name, "自定义名字");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn kind_override_wins_and_fixes_ui() {
        let d = tmp();
        w(&d, "frontend/package.json", r#"{"dependencies":{"react":"^18","antd":"^5"}}"#);
        // 识别成 PC，但用户知道它其实是移动端项目 → 以用户为准，桌面 UI 换成移动端 UI
        let meta = import(&d, Some("mobile"), None, None).unwrap();
        assert_eq!(meta.kind, "mobile");
        assert_eq!(meta.ui, "antd-mobile");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn unknown_project_falls_back_to_pc_with_evidence() {
        let d = tmp();
        w(&d, "README.md", "# 一个随便的目录");
        let det = detect(&d).unwrap();
        assert_eq!(det.kind, "pc");
        assert_eq!(det.backend, "none");
        assert!(!det.evidence.is_empty());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn import_installs_memory_skill_and_keeps_existing() {
        let d = tmp();
        w(&d, "index.html", "<html></html>");
        let meta = import(&d, None, None, None).unwrap();
        let dir = std::path::Path::new(&meta.path);
        assert!(
            crate::memory_skill::installed(dir),
            "导入后必须内置记忆体系技能"
        );
        fs::remove_dir_all(d).unwrap();

        // 已有技能的项目导入时不覆盖
        let d2 = tmp();
        let skill_dir = d2.join(".claude/skills/project-memory-system");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: project-memory-system\ndescription: 本地定制版\n---\n自定义内容",
        )
        .unwrap();
        let meta2 = import(&d2, None, None, None).unwrap();
        let content = fs::read_to_string(
            std::path::Path::new(&meta2.path)
                .join(".claude/skills/project-memory-system/SKILL.md"),
        )
        .unwrap();
        assert!(content.contains("本地定制版"), "已有技能不能被内置版覆盖");
        fs::remove_dir_all(d2).unwrap();
    }

    #[test]
    fn finds_frontend_buried_in_nested_dir() {
        // 非约定目录的仓库：代码不在 frontend/ 这类目录，而在 biz-demo/ 这样的业务命名目录
        let d = tmp();
        w(
            &d,
            "biz-demo/package.json",
            r#"{"name":"@demo/biz-demo","dependencies":{"react":"^18","@corp/ui":"^1"},"scripts":{"build":"vite build"}}"#,
        );
        w(&d, "docs/notes.md", "资料");
        let det = detect(&d).unwrap();
        assert_eq!(det.frontend, "react");
        assert!(det.evidence.iter().any(|e| e.contains("biz-demo")));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn spec_files_are_reported_by_detect() {
        let d = tmp();
        w(&d, "CLAUDE.md", "# 开发铁律");
        w(&d, "坑点记录.md", "坑1");
        fs::create_dir_all(d.join(".claude/skills/a")).unwrap();
        fs::create_dir_all(d.join(".claude/skills/b")).unwrap();
        w(&d, "frontend/package.json", r#"{"dependencies":{"react":"^18"}}"#);
        let det = detect(&d).unwrap();
        assert!(det.specs.contains(&"CLAUDE.md".to_string()));
        assert!(det.specs.contains(&"坑点记录.md".to_string()));
        assert!(
            det.evidence.iter().any(|e| e.contains("自动加载并强制遵守")),
            "{:?}",
            det.evidence
        );
        assert!(det.evidence.iter().any(|e| e.contains("2 个项目技能")));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn merge_ai_overrides_fields_and_records_evidence() {
        let mut det = Detection {
            kind: "pc".into(),
            frontend: "unknown".into(),
            ui: "none".into(),
            backend: "none".into(),
            database: String::new(),
            orientation: String::new(),
            platforms: vec![],
            evidence: vec![],
            specs: vec![],
        };
        merge_ai(
            &mut det,
            &AiAnalysis {
                kind: "mobile".into(),
                frontend: "vue".into(),
                ui: "vant".into(),
                backend: "java-spring".into(),
                database: "mysql".into(),
                summary: "一个移动端资产盘点应用".into(),
                evidence: vec!["src/mobile 下全是移动页面".into()],
            },
        );
        assert_eq!(det.kind, "mobile");
        assert_eq!(det.frontend, "vue");
        assert_eq!(det.ui, "vant");
        assert_eq!(det.backend, "java-spring");
        assert_eq!(det.database, "mysql");
        assert!(det.evidence.iter().any(|e| e.contains("以 Claude 为准")));
        assert!(det.evidence.iter().any(|e| e.starts_with("Claude：")));
        assert!(!det.evidence.iter().any(|e| e.contains("类型 = mobile") && e.contains("确认")), "改判要有记录");
    }

    #[test]
    fn merge_ai_ignores_garbage_values() {
        let mut det = Detection {
            kind: "pc".into(),
            frontend: "react".into(),
            ui: "antd".into(),
            backend: "none".into(),
            database: String::new(),
            orientation: String::new(),
            platforms: vec![],
            evidence: vec![],
            specs: vec![],
        };
        merge_ai(
            &mut det,
            &AiAnalysis {
                kind: "webapp".into(),
                frontend: "unknown".into(),
                ui: String::new(),
                backend: "看情况".into(),
                database: "n/a".into(),
                evidence: vec![],
                ..Default::default()
            },
        );
        assert_eq!(det.kind, "pc", "非法 kind 不采纳");
        assert_eq!(det.frontend, "react", "unknown 不采纳");
        assert_eq!(det.ui, "antd", "空值不采纳");
        assert_eq!(det.backend, "none", "含空格的值不采纳");
        assert_eq!(det.database, "", "n/a 不采纳");
        assert!(det.evidence.is_empty(), "没有改判就不该有记录: {:?}", det.evidence);
    }

    #[test]
    fn import_persists_ai_fields_and_summary() {
        let d = tmp();
        w(&d, "biz-demo/package.json", r#"{"dependencies":{"react":"^18"}}"#);
        let ai = AiAnalysis {
            kind: "mobile".into(),
            frontend: String::new(), // Claude 没把握的字段留空，不该覆盖启发式
            summary: "移动端资产盘点".into(),
            ..Default::default()
        };
        let meta = import(&d, None, None, Some(&ai)).unwrap();
        assert_eq!(meta.kind, "mobile", "Claude 的类型判断要写进 meta");
        assert_eq!(meta.frontend, "react", "Claude 留空的字段不覆盖启发式");
        assert_eq!(meta.description, "移动端资产盘点", "summary 落进 description");
        fs::remove_dir_all(d).unwrap();
    }
}
