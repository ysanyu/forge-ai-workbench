# 更新日志

本项目的版本号遵循[语义化版本](https://semver.org/lang/zh-CN/)（`主.次.修订`），
格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)。
版本号由 `package.json` / `src-tauri/tauri.conf.json` / `src-tauri/Cargo.toml` 三处共同持有，
统一用 `npm run ver` 修改，不要手改其中任意一处。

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

## [Unreleased]

### 计划

- 页面切换动画与过渡效果可配置
- 对话历史本地持久化与回放
- 多模型切换（Claude 之外的内核）
- 项目模板市场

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

[Unreleased]: https://github.com/ysanyu/forge-ai-workbench/compare/v1.0.3...HEAD
[1.0.3]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.3
[1.0.2]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.2
[1.0.1]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.1
[1.0.0]: https://github.com/ysanyu/forge-ai-workbench/releases/tag/v1.0.0
