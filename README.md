# Forge · AI 项目工作台

简体中文 · [English](README.en.md)

[![Release](https://img.shields.io/github/v/release/ysanyu/forge-ai-workbench?label=release)](https://github.com/ysanyu/forge-ai-workbench/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows-555)](https://github.com/ysanyu/forge-ai-workbench/releases/latest)

一个 Tauri 2 桌面应用：新建（或导入）项目 → 一键生成完整项目（原型 / UI / 画布 / 前后端骨架）→ 全程用对话开发（内核为 Claude Code CLI）→ 统一日志管理。

项目**不集中堆在一个「产物总目录」里**：新建时自己选位置，导入时指向已有目录即可。Forge 用一张项目注册表把散落各处的项目聚合起来。

## 下载安装

到 [Releases](https://github.com/ysanyu/forge-ai-workbench/releases/latest) 下载当前系统的安装包：

| 平台 | 安装包 | 说明 |
| --- | --- | --- |
| macOS（Apple Silicon） | `Forge_<版本>_aarch64.dmg` | 打开 dmg，把 Forge 拖进「应用程序」 |
| macOS（Intel） | `Forge_<版本>_x64.dmg` | 同上 |
| Windows | `Forge_<版本>_x64-setup.exe` | 安装向导，无需管理员权限 |

当前版本 **v2.33.169** 的直接下载（[旧版 v2.33.168](https://github.com/ysanyu/forge-ai-workbench/releases/tag/v2.33.168)）：

| 平台 | 直接下载 |
| --- | --- |
| macOS（Apple Silicon） | [Forge_2.33.169_aarch64.dmg](https://github.com/ysanyu/forge-ai-workbench/releases/download/v2.33.169/Forge_2.33.169_aarch64.dmg) |
| macOS（Intel） | [Forge_2.33.169_x64.dmg](https://github.com/ysanyu/forge-ai-workbench/releases/download/v2.33.169/Forge_2.33.169_x64.dmg) |
| Windows（安装向导） | [Forge_2.33.169_x64-setup.exe](https://github.com/ysanyu/forge-ai-workbench/releases/download/v2.33.169/Forge_2.33.169_x64-setup.exe) |
| Windows（MSI） | [Forge_2.33.169_x64_en-US.msi](https://github.com/ysanyu/forge-ai-workbench/releases/download/v2.33.169/Forge_2.33.169_x64_en-US.msi) |

> v1.0.5 新增：应用内更新（点「立即更新」直接下载安装并重启）、UI 复刻可按页面勾选范围。
> v1.0.4 新增：启动自动检查 GitHub 新版本并提示下载（可忽略该版本）；原型预览底部可直接对话改原型，改动只落 `prototype` 目录；UI 复刻输出改为码字机 + 语法高亮，左右两栏独立滚动。
> v1.0.3 修复：Axure / 墨刀在线原型链接不再把播放器外壳当成页面内容，按真实页面清单与文案复刻。
> v1.0.2 修复：新建 / 导入项目时未绑定 TAPD，缺陷列表不再错误指向上次绑过的项目。
> v1.0.1 修复：从 DMG / Finder 启动时 Claude CLI / Node / npm / npx 被误报「未安装」；并加了首次启动引导条与 macOS DMG 中文安装引导图。

所有平台由 [GitHub Actions](.github/workflows/release.yml) 构建：推送 `v*` 标签会自动发版并上传安装包；
也可以从源码构建，见下面。

安装包**未做代码签名**（个人项目没有 Apple 开发者证书），首次打开会被系统拦一下：

- macOS：右键点图标 →「打开」→ 再点「打开」；或到「系统设置 → 隐私与安全性」里点「仍要打开」
- Windows：SmartScreen 提示时点「更多信息」→「仍要运行」

> 也可以直接源码运行，见下面[从源码运行](#从源码运行)。

版本号遵循[语义化版本](https://semver.org/lang/zh-CN/)，每个版本的变更记在 [CHANGELOG.md](CHANGELOG.md)。

## 前置条件

- macOS（已在 Apple Silicon 验证）/ Windows
- 运行安装包：无额外依赖，但**必须装 Claude Code CLI 并登录**（见下）
- 从源码运行：Node.js 18+ / npm、Rust 工具链（rustc/cargo）
- **Claude Code CLI 已安装并登录**：`which claude` 可用，且 `claude -p "hi"` 能正常返回（没装也行——应用设置页有「一键安装」）

## 从源码运行

```bash
git clone https://github.com/ysanyu/forge-ai-workbench.git
cd forge-ai-workbench
npm install
npx tauri dev          # 开发模式
# 或打包：
npx tauri build        # 生成 .app / .dmg（macOS）或 .msi / setup.exe（Windows）
```

### 版本号怎么改

版本号在三个文件里各存一份，**必须一致**（`package.json` / `src-tauri/tauri.conf.json` / `src-tauri/Cargo.toml`）。
运行时「关于」显示的和「检查更新」比的都来自应用包元信息，三处漂移会出现「装的是新版却显示旧版号」：

```bash
npm run ver                 # 看当前版本 + 三处是否一致
npm run ver patch           # 1.0.0 → 1.0.1（同时写 CHANGELOG 小节）
npm run ver minor           # 1.0.0 → 1.1.0
npm run ver 1.2.0           # 指定版本
npm run ver:check           # 只校验，不一致退出码 1（发版前 / CI 用）
```

脚本还会顺手在 CHANGELOG 里插一个空小节，记得补上「新增 / 修复」条目——Release 说明就是从这里取的。
发版流程见下面「版本更新」。

## 版本更新

两套并存，优先走前者：

1. **应用内更新（热更新）**：启动时静默检查最新版本（优先 Gitee 镜像清单，其次 GitHub Releases），有新版弹窗列出「当前 → 最新」、发布日期与更新说明。点「立即更新」后可选择下载线路（GitHub 官方 / Gitee 镜像 / ghfast / gh-proxy），下载、校验签名、替换并重启都在应用内完成，弹窗里显示已下载大小与进度条；获取清单超时、限流或该版本还没生成更新包时会说清原因并保留「发布页」，不会无限转圈。点「忽略此版本」后同一版本不再自动提示。
2. **手动下载**：到 [Releases](https://github.com/ysanyu/forge-ai-workbench/releases/latest) 按平台挑安装包覆盖安装。

检查更新的三个入口共用同一套逻辑：启动自动检查、设置页脚的「检查更新」、菜单栏「Forge → 检查更新…」。

### 升级签名密钥（发版前置条件）

更新包必须签名才能被应用接受。私钥一旦丢失就再也发不出更新、只能让用户重装，所以它只放 GitHub Secrets，绝不进仓库。

首次配置（只做一次）：

```bash
npx tauri signer generate -w ~/.tauri/forge-updater.key   # 生成密钥对
cat ~/.tauri/forge-updater.key.pub                        # 公钥：写进 tauri.conf.json 的 plugins.updater.pubkey
```

然后把私钥文件**全文**贴进仓库 `Settings → Secrets and variables → Actions`：

| Secret | 值 |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | 私钥文件全文（含 BEGIN / END 两行） |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 生成时设置的密码；没设密码就留空 |

本地打包也必须带私钥，否则 `createUpdaterArtifacts` 会在签名这一步失败：

```bash
TAURI_SIGNING_PRIVATE_KEY="$HOME/.tauri/forge-updater.key" npm run tauri build
```

发版流程：`npm run ver <目标版本>` → 补 CHANGELOG → `node scripts/readme_release.mjs <目标版本>` → 提交 →
`git tag v<版本> && git push origin v<版本>`。CI 会产出 dmg / msi / exe / `.app.tar.gz` / `.sig` / `latest.json` 并挂到 Release，
其中 `latest.json` 就是应用内更新的数据源。

> 只有装了 **1.0.5 及以后**版本的用户才有内置 updater；1.0.4 及更早只能手动装一次。

### 下载加速（Gitee 镜像，国内推荐）

应用会优先读取 Gitee 镜像仓库里的 `latest.json`；更新弹窗的下载线路里也提供「Gitee 镜像」选项，
国内下载比 GitHub 直连稳定。镜像只负责传安装包，签名仍由 updater 本地校验，换包也装不上。
未配置 / 仓库还没同步时自动回落到 GitHub，不影响更新检查。

一次性配置：

1. 在 Gitee 创建一个**公开仓库**（默认分支 `master` 或 `main` 均可），名称默认用
   `ysanyu/forge-ai-workbench`；如果换成其它仓库名，需要同步修改
   `src-tauri/src/update.rs` 里的 `UPDATE_GITEE_REPO`。
2. Gitee →「设置 → 安全设置 → 私人令牌」新建令牌，勾选 `projects` 权限。
3. GitHub 仓库 `Settings → Secrets and variables → Actions` 里加：

   | 类型 | 名称 | 值 |
   | --- | --- | --- |
   | Secret | `GITEE_TOKEN` | Gitee 私人令牌 |
   | Variable（可选） | `GITEE_REPO` | `owner/repo`，默认 `ysanyu/forge-ai-workbench` |

4. **同步默认走本机快传**：GitHub 托管 runner 到 Gitee 的上传实测只有约 17 KB/s，同步一次要几十分钟，
   所以 `release.yml` 不再自动上传 Gitee。发版后在本机国内网络执行：

   ```bash
   npm run gitee:sync              # 默认同步最新 git tag
   npm run gitee:sync -- v2.10.3   # 或指定某个 tag
   ```

   首次运行会提示粘贴 Gitee 私人令牌（来自第 2 步），只保存到 `~/.config/forge/gitee-token`（0600），
   之后 `bash scripts/local_update.sh` 会在本地更新结束后自动调用，无需再输入。
   脚本会在 Gitee 创建 / 更新对应发行版，上传各平台安装包，并把带 `forge_gitee` 映射的
   `latest.json` 写到 Gitee 仓库根目录（`scripts/gitee_mirror.mjs`）。
   本机不方便执行时，仍可在 Actions 页手动运行 **补同步 Release 到 Gitee**
   （`gh workflow run gitee-mirror.yml -f tag=v2.10.3`，需要 Secret `GITEE_TOKEN`）。

### 下载加速（Cloudflare R2，可选）

GitHub Release 在国内部分网络下载慢、甚至连不上。CI 可以把安装包和改写过的 `latest.json`
同步一份到 Cloudflare R2（免费额度 10 GB 存储、出站不计费），应用内更新优先走 CDN；
没配置时仍走 `api.github.com`，不影响更新。

一次性配置：

1. Cloudflare → R2 → 新建 bucket（如 `forge-releases`），打开 Public access（或绑自定义域名）。
2. 创建 R2 API Token：权限 Object Read & Write，范围限定这个 bucket，记下 Access Key ID / Secret Access Key。
3. 仓库 `Settings → Secrets and variables → Actions` 里加：

   | 类型 | 名称 | 值 |
   | --- | --- | --- |
   | Variable | `R2_PUBLIC_BASE` | `https://pub-xxxx.r2.dev` 或自定义域名（**末尾不要 `/`**） |
   | Variable | `R2_BUCKET` | bucket 名 |
   | Secret | `R2_ENDPOINT` | `https://<accountid>.r2.cloudflarestorage.com` |
   | Secret | `R2_ACCESS_KEY_ID` / `R2_SECRET_ACCESS_KEY` | R2 API Token 的 Key / Secret |

4. 把 `src-tauri/src/update.rs` 里的 `UPDATE_MIRROR_MANIFEST` 改成
   `"<R2_PUBLIC_BASE>/latest.json"` 再发一版，应用就会优先读 CDN 清单。

配好后每次发 tag，`mirror` job 会自动上传 `v<版本>/` 下的安装包、`.sig` 与 `latest.json`；
根目录的 `latest.json` 是应用读取的清单，里面的下载地址会被改写成 CDN（`scripts/r2_manifest.mjs`）。
安装包签名校验不变，CDN 即使被换包也装不上。

没有自己的托管时：更新弹窗的下载线路可选 GitHub 官方、Gitee 镜像、`ghfast.top` 或 `gh-proxy.com` 加速，
由用户自己选择、下载失败不会偷偷换线路；安装包仍要过 minisign 验签，不需要任何账号。
如果要用国内对象存储自有托管，腾讯云 COS / 阿里云 OSS 都有新用户免费试用额度（COS 约 6 个月、
OSS 约 3 个月，具体以官网为准），之后外网流量约 ¥0.5/GB；按每次更新 8 MB 算，量小的话一个月几毛钱。
把安装包与改写后的 `latest.json` 放上去，再把 `UPDATE_MIRROR_MANIFEST` 指过去即可。

### macOS 提示「已损坏，无法打开」

从浏览器下载的 DMG 会被 Gatekeeper 打上隔离标记，未做 Apple 公证（notarization）的应用会被报成
「已损坏」。文件本身没坏（`hdiutil verify` 能过），只是签名只有 ad-hoc：

```bash
xattr -dr com.apple.quarantine ~/Downloads/Forge_<版本>_aarch64.dmg
# 或者装好之后
xattr -cr /Applications/Forge.app
```

要彻底去掉这个提示，需要 Apple Developer ID（$99/年）并在 CI 里配置 `APPLE_CERTIFICATE` /
`APPLE_ID` / `APPLE_TEAM_ID` 做签名 + 公证。应用内更新直接替换二进制、不经过浏览器下载，不受此影响。


## 使用流程

1. **新建项目**：点左侧「新建项目」，填名称、选**存放位置**（默认带出上次用的目录）和**项目类型**，再选技术栈：

   | 类型 | 生成形态 | UI 选项 |
   |---|---|---|
   | PC | `frontend/` React / Vue，桌面 UI | Tailwind / Ant Design / Element Plus / 无 |
   | 移动端 | `frontend/` 锁死视口的 H5，原型画板 390×844 | Vant / NutUI（Vue）、Ant Design Mobile（React）/ 无 |
   | 小程序 | `miniprogram/` 微信原生（WXML/WXSS，开发者工具直接打开） | 原生样式 |
   | uni-app | `uniapp/` 工程（HBuilderX 直接打开） | 原生组件 |
   | 小游戏 | `frontend/` 纯代码 / 命令行引擎工程；可选 **Phaser 3 / PixiJS / Three.js / 原生 Canvas / Godot 4 / LayaAir 3**，**Cocos Creator / Unity / Talos Engine** 置灰待开发（Talos Engine 目前为 Windows 10/11 独占且邀请制内测）；必须选择**横屏 16:9（960×540）**或**竖屏 9:16（540×960）**；起手就是完整可玩循环（开始 → 玩法 → 胜负结算 → 重开），并自带 **玩法设计卡 `.forge/game-design.md`**；全部不需要可视化编辑器、可全程 AI 生成与修改 | 不选 Web UI 库 |

   - **选型硬门禁**：项目类型、游戏引擎与横竖屏方向以界面选择为准且不可更改；即使一句话描述里写了别的形态（例如选了 PC 却写「小程序」、选了小程序却写「小游戏」），骨架、原型、对话与 UI 生成都严格按所选类型实现。小游戏引擎的 Cocos Creator / Unity 选项置灰标注「待开发」，点击只提示、不切换选择，后端也不会用待开发引擎生成。
   - **小游戏专属流程（只作用于小游戏项目）**：选中/新建小游戏后顶部页签变为「对话 / 玩法 / 玩法原型 / 界面/HUD / 代码 / 缺陷 / 日志」——「玩法」页编辑玩法设计卡（核心循环、操作、胜负条件、界面清单、**角色与动作（角色 / 动作状态 / 表现方式 / 精灵图帧规格 / 骨骼模型规格 / 缺失兜底）**、资源占位规则、验收清单，并写明各引擎素材目录与引用前缀），左侧 Markdown 编辑、右侧实时高亮渲染并同步滚动，新建时自动生成默认卡并写入 `.forge/game-design.md`，对话、玩法原型生成 / 修改 / 复刻都会读取并遵守它；没填描述新建时先落到「玩法」页补设计卡。「玩法原型」的一句话描述、新建弹窗占位按核心循环示例引导；「界面/HUD」只做开始 / 暂停 / 结算界面与 HUD，不套通用 App 模板。其它类型项目的页签（对话 / 原型 / UI 设计 / 代码 / 缺陷 / 日志）和提示词不受影响。
   - **小游戏「素材 / 动画」管理**：小游戏顶栏「素材/动画」按钮打开素材面板（`.forge/game-assets.json` 清单记录在 `.forge/`，不进仓库）：扫描素材目录并统计体积，按扩展名白名单导入本机图片 / 精灵图 / 图集 / 骨骼 / GLB / GLTF / 音频 / 字体 / 配置，可给每个文件登记类型、角色用途、动作 / 裁剪名、帧宽 / 帧高、fps 与说明。导入只复制明确选中的文件，同名但内容不同的不覆盖、另存为带编号的新文件，相同内容跳过，不删除任何用户文件；单文件 ≤ 50 MB、单次 ≤ 40 个 / 总计 200 MB。校验会读图片头核对尺寸、检查精灵图帧公约 / 帧率范围、`.atlas` 页图、`.json`、`.gltf` 本地 URI（拒绝远程）、`.glb` glTF 2 头及清单缺失文件，发现问题 / 提醒直接显示在面板。素材清单与校验问题只注入小游戏对话、玩法原型与验收提示词，并附带各引擎加载方式与「缺失时用代码占位、不白屏」回退规则。
   - **通用需求 / 验收卡（非小游戏）**：新建非小游戏项目会自动生成 `.forge/product-spec.md`（产品目标、用户角色与场景、核心流程与页面、业务规则与字段、接口 / 数据 / 状态、可勾选验收清单，带入项目名、描述与规划页面）；顶部页签变为「对话 / 需求/验收 / 原型 / UI 设计 / 代码 / 缺陷 / 日志」，「需求/验收」页与玩法页一样左侧 Markdown 编辑、右侧实时高亮预览并同步滚动，保存后回显状态；对话、原型、UI 设计与验收提示词都会读取它，并要求按验收清单对齐。小游戏项目继续使用玩法设计卡（无「需求/验收」页签）。
   - **分类型质量清单注入提示词**：PC、移动端 H5、微信小程序、uni-app 以及 Node / FastAPI / Spring Boot / PHP 后端各有一份质量清单（响应式 / 视口 / 安全区 / 小程序 API 与 WXML 标签限制 / uni-app 平台差异 / 鉴权与错误处理等），自动注入对话、原型、UI 设计与验收自动修复提示词，小游戏不注入。
   - **项目验收与自动修复**：代码页工具栏「验收」做确定性检查——PC / 移动端校验工程结构与 `index.html`（移动端锁视口）、自动安装依赖并执行 `npm run build` 确认产物；小程序校验 `project.config.json` / `app.json` / 页面清单 / `tabBar` / JSON 语法 / JS 语法与浏览器 API、HTML 标签禁用项；uni-app 校验 `pages.json` / 页面 `.vue` / `manifest.json` / `main.js` / `App.vue`；后端按 Node / FastAPI / Spring Boot / PHP 校验入口、依赖与语法；同时检查 `.gitignore` 忽略 `.forge/`。验收只检查不改文件，结果写入 `.forge/verify/latest.json`；未通过时可点「自动修复（Claude）」按问题清单修（最多 2 轮、每轮重验、可停止），修完自动刷新代码页。小游戏项目按玩法设计卡验收，不走这套构建检查。
   - **代码页一键部署（WorkBuddy 云服务 CloudStudio）**：代码 tab 工具栏新增「一键部署」——自动识别 / 构建静态站点（`dist` / `build` / `out` 等白名单，也扫 `frontend` 等子目录；有 build 脚本时自动安装依赖并构建，纯静态站点用根目录 `index.html`），打包上传到 WorkBuddy 云服务（与内置 `cloudstudio-deploy` 技能同款协议：PaaS 控制面建 / 复用工作空间 → 数据面传静态站点与内置静态服务 → 自启动 → 取分享链接 → 校验可访问）。**部署成功后按钮切换为部署地址（绿色），点击直接打开**，旁边出现「重新部署」把最新代码重新构建更新到云端；部署记录落 `.forge/deploy.json`（不进仓库）。设置页「云服务部署（WorkBuddy CloudStudio）」填写 CloudStudio API Key（只存本机 0600 `forge-config.json`，界面与日志不回显、可清除）与外网 / 内网环境；未配置 Key、找不到静态站点、构建失败、鉴权失败、网络 / 代理异常都会给出原因与下一步。
   - 后端：Node(Express) / Python(FastAPI) / **Java(Spring Boot)** / **PHP(原生，无需框架)** / 无。**只要后端不是「无」，数据库默认就是 MySQL**，连接串与驱动会一起写进后端配置；选「无」则不生成数据库。
   - **选 UI 组件库会锁框架**：Element Plus / Vant / NutUI 只出 Vue，Ant Design / Ant Design Mobile 只出 React；点完 UI 那排按钮，框架自动切过去并锁住，下面有一行提示说明原因。Tailwind 与「无」不干预框架。
   - 移动端类型的 UI 只会给移动端组件库——桌面组件库（antd / element-plus）在服务端也会被换成该类型的默认 UI，不会生成一个「手机上跑桌面组件」的工程。
   - **原型页面不用手填**：填一句「原型骨架」（如「电商后台，需要商品管理、订单处理和数据看板」），点生成时 Forge 先让 Claude 把这句话拆成**页面 + 每页的主要区块**；项目生成后，再按规划把首版骨架拆成 **1..N 个页面小任务**：先显示「拆解任务中」，随后第 1 项实现中、其余队列中，**每完成一页立即刷新右侧原型预览**；全部完成后小任务列表自动收起，大任务显示「已完成」。第一页负责确立整套视觉语言，后续页面沿用，画布线框只作底稿与失败兜底，不再所有项目都长成同一套模板。明确写「单页 / 无 tab」时只出单页、不画底部导航；明确列了「三个tab：首页、订单、我的」时只允许这些页面。这句话也会归档成第一条原型线索，后续修改原型时继续带上。**线索带状态**（已完成 / 实现中 / 队列中）：修改进行中仍可继续提交，后续要求按顺序排队、串行执行；生成 / 修改的思考、工具调用与输出统一在**预览区左侧实时浮窗**展示，不再额外开弹窗。规划结果存档在 `.forge/arch.json`，README 里也会写清「这些页面是按什么结构生成的」。Claude 不可用或超时会自动降级：按描述关键词拆页面，生成永远不失败。
   - **内置项目记忆体系**：每个新建项目都自带 `project-memory-system` 技能（落盘到项目的 `.claude/skills/`，Claude CLI 自动可用）——对话会按它把「当前状态/规则」记进 CLAUDE.md、需求问题记进「问题记录.md」、踩坑沉淀进「坑点记录.md」，跨会话不丢上下文。
   - **内置 grilling + find-skills 技能**：同样落盘到 `.claude/skills/`，所有对话与一次性任务（原型 / UI / 缺陷修复）默认开启，并预授权 `Skill` 与 `npx skills`。遇到原型创建/修改、UI 复刻、写代码/选型时，Claude 先用 `find-skills` 搜索合适做法，再**替你挑出最合适的一个直接采用**；需求还有关键决策没定时，按 `grilling` 分轮追问并给出推荐答案。
2. **导入已有项目**：左栏底部「导入已有项目」，选一个目录——Forge **浅层全扫（深度 2，跳过 node_modules / docs / dist 等）**识别架构（PC / 移动端 / 小程序 / uni-app、前端框架、UI 库、后端语言、数据库），代码藏在任意命名子目录（如 `biz-demo/`）也能找到；把**识别依据**列出来给你核对。弹窗里还有「**Claude 深度识别**」按钮：让模型真的去翻目录核实/推翻启发式结论（改判会写进识别依据，导入时随结论落盘）。同时会列出发现的**项目规范**（CLAUDE.md / AGENTS.md / 坑点记录等 + `.claude/skills` 技能数），确认后写入 `.forge/project.json` 并登记进来，原代码一行不动。
   - **项目记忆体系同样补装**：导入时若项目没有 `project-memory-system` 技能（哪怕只有一个 zip 未解压也不算），会自动把内置版落盘到 `.claude/skills/project-memory-system/`；已有则原样保留、一行不覆盖。规范前导里会点名这个技能，要求按它维护 CLAUDE.md / 问题记录 / 坑点记录。`grilling` 与 `find-skills` 也按同样方式补齐（已有的不覆盖），升级后切到的老项目也会自动补上。
   - **规范驱动的对话**：项目里有规范文件时，每次对话（含一键修复）会自动注入规范前导——小规范（单文件 ≤ 1.2 万字、总量 ≤ 2.4 万字）全文随消息注入；大规范（如 19 万字的 CLAUDE.md）列清单并要求动手前先 Read 相关章节；`.claude/skills` 技能库也会提示按需加载。续接会话注入简短提醒压住行为。聊天页顶部有「📑 项目规范」徽标显示加载了什么。
3. **TAPD 绑定跟着项目走**：新建/导入弹窗里有「绑定 TAPD 项目（选填）」，选了就把绑定写进该项目的 `.forge/project.json`；没绑定的项目在缺陷页会看到「绑定 TAPD 项目」按钮，点开内嵌列表选一个即可（可取消，Esc 同效）。绑定的查找顺序：项目级绑定 > 全局默认（老配置的全局绑定对未绑定项目继续生效）。设置页会标注当前绑定来源（项目绑定 / 全局默认）。
4. **对话开发**：选中项目 → 在输入框输入指令。Claude 直接在该目录内读写代码。多轮对话通过 `session_id` 自动保持上下文，**对话历史按项目永久保存在 `.forge/chat/history.jsonl`**，切项目 / 重启应用都会恢复；历史里默认收起思考过程，点开可看。思考过程与正式回复都按**码字机**逐字输出，流式滚动时**默认跟随到底部**；一轮结束后自动收起思考块并滚到最下面。每条消息带 `MM-DD HH:MM` 时间，右侧「提问记录」按 `YYYY-MM-DD` 分组（默认全部展开，点日期可单独收起）。**发送按钮在对话进行中变成「■ 停止」**，点一下只结束当前项目这一轮对话的 `claude` 子进程，不影响同项目其他任务与其他项目。也可以直接 **⌘V / Ctrl+V 粘贴截图**（缩略图挂在输入框上方），发给 Claude 看图。手动往上翻会立刻停止跟随并浮出「↓ 回到底部」，点它或自己滚回底部就恢复跟随。切项目时正在跑的那一轮仍写回**发起时的项目**，不会串到新项目；「提问记录」右上角的「清空」只删当前项目的对话历史并重置 Claude 会话。
5. **原型导入 / 预览**：切到「原型」Tab，**导入原型文件、整个文件夹或粘贴原型地址**，Claude 解析后生成项目内的预览文件，直接内嵌展示（见下节）。解析 / 改原型进行中，进度面板右上角有「■ 停止」，可随时中断。
   - 顶部「🌐 浏览器打开」用浏览器打开 `prototype/index.html`
   - 「重新上传原型」清空旧产物，重新导入
6. **UI 设计稿 → 代码**：切到「UI 设计」Tab，选平台（蓝湖 / CoDesign / Figma）→ 粘贴设计稿地址 → Claude 通过对应 MCP 读取设计并产出还原分析 → 点「⚡ 一键复刻」把设计写进当前项目源码（见下节）。分析完成后左栏是**页面画廊**：每页一张设计图和「未复刻 / 已复刻 / 已修改」状态，点开某页后底部指令条会**自动带上这张图**，可以「⚡ 复刻此页」，也可以写一句「主按钮改成橙色」再点「➤ 修改」——只改这一页涉及的源码。没有设计稿时，原型页的「◫ 生成 UI 设计页」或 UI 页的「原型转 UI」也能把 `prototype/index.html` 按页整理进同一个画廊，并**按项目 UI 规范重绘成独立设计稿** `.forge/ui/designs/<页面>.html`；画廊优先显示重绘稿（带「UI」徽标），没有重绘稿的页才回落到原型预览。拿不到预览图的页面可以上传或直接粘贴截图；分析与单页任务进行中都有「■ 停止」。
7. **日志**：切到「日志」Tab 查看当前项目的操作记录（生成/对话/切换项目/画布保存/导出原型/MCP 调用），**最新在前**。日志跟着项目走：同时落盘到应用日志目录与当前项目 `.forge/logs/forge-YYYY-MM-DD.log`，永久保留、不自动清理；切项目不会看到别的项目的日志，点「清空」只删当前项目 `.forge/logs/` 下的日志文件。

## 菜单栏、项目列表与主题

**原生菜单栏整体中文**（macOS 顶栏 / Windows 窗口菜单）：Tauri 不给菜单时会挂系统默认的 File / Edit / View / Window / Help，菜单项也全是英文（macOS 的窗口菜单项由 AppKit 就地生成，dev 模式跑裸二进制、没有中文 `.lproj`，所以永远是英文）。现在整份菜单自己建：

| 菜单 | 内容 |
|---|---|
| Forge | 关于 Forge、设置…（⌘,）、隐藏 / 显示全部、退出 |
| 文件 | 新建项目（⌘N）、导入已有项目（⇧⌘O）、关闭窗口（⌘W） |
| 编辑 | 撤销 / 重做 / 剪切 / 复制 / 粘贴 / 全选（用系统 PredefinedMenuItem，中文文案 + 原生响应链） |
| 视图 | 对话 / 原型 / UI 设计 / 缺陷 / 日志（⌘1–⌘5）、外观（跟随系统 / 浅色 / 深色）、刷新、开发者工具、全屏 |
| 窗口 | 最小化、缩放、关闭窗口 |
| 帮助 | 快捷键说明、关于 Forge |

菜单项与界面按钮走**同一套动作**：Rust 侧只把菜单 id emit 成 `forge://menu` 事件，由前端 `handleMenuAction` 分发（页签、主题、新建/导入、设置、关于）。刷新 / 开发者工具 / 关窗这类纯窗口动作用 Rust 就地做掉，不绕前端。

**项目列表**

- **项目列表分组与手风琴**：侧栏顶部「新建项目 / 导入项目」同排（宽度 3:2 新建占 3 份）；项目按类型归档为 **PC Web / 移动端 App / 微信小程序 / uni-app / 小游戏** 五类，组头显示项目数与置顶 / 拖拽把手，点击组头展开收起；每个分类可单独置顶（置顶区排在最前）并拖拽调整顺序，偏好保存在本机 `localStorage`；组内仍按项目置顶 / 时间排序，置顶状态写进 `.forge/project.json`
- 侧栏页脚：版本号上方是「工具库」（收纳提效小工具），下方显示应用版本号、GitHub 仓库地址与作者 `ysanyu`
- **工具库第一个提效工具「短视频解析导出」**：点击侧栏「工具库」后右侧主面板整体切换为工具箱版面（方形卡片网格：上方封面图、下方工具名与完整描述，一行自适应多个）；点击「短视频解析导出」卡片后，右侧主面板直接切换为该工具的应用页面（不弹窗），左上角「返回工具库」回到上一层工具箱，再点「返回项目」回到项目面板。粘贴整段分享文案或链接即可解析平台 / 标题 / 作者 / 封面 / 时长并导出到本地。支持抖音 / 小红书 / 快手 / 视频号 / B站 / YouTube / Instagram / X / TikTok / Threads / Facebook / Vimeo（方案来自 `find-skills` 找到的 `video-downloader` / `laohan-xiazai` 技能）：抖音与 B站走内置解析（免 Key，抖音解析移动端分享页 `_ROUTER_DATA` 并把 `playwm` 换成无水印 `play` 直链；B站 720P 优先）；YouTube 等优先本机 `yt-dlp`；小红书 / 快手 / 视频号需在「解析服务设置」填 Redfox API Key（只存本机 `forge-config.json`，0600，界面与日志不回显）。导出固定保存到默认目录 `~/Downloads/ForgeVideos`（无需选择目录），实时显示进度，图文作品按序号保存全部图片；同名文件自动另存 `-2` / `-3`，绝不覆盖；下载直链会校验公网 http(s) 地址，拒绝本机 / 内网地址。工具页采用上下结构并撑满主面板（左右内边距 24px，与项目页一致）：上方「导出历史」通过 `video_history` 扫描默认导出目录（递归、过滤媒体扩展名、跳过临时文件），按修改时间倒序列出已导出的视频 / 图片 / 音频文件，列表区域独立滚动，标题右侧提供「打开目录」按钮（不再单独显示目录路径条），可刷新或逐文件用系统默认程序打开，导出成功后自动刷新；每条记录左侧展示 16:9 首帧缩略图（视频取首帧、图片取画面，`video_thumbnail` 用本机 ffmpeg 截帧并缓存到隐藏目录 `.forge-thumbs/`，懒加载）。下方「解析窗口」默认置底，页面内不再展开长篇说明，「使用方式」收进标题旁 tooltip；点击「解析链接」会自动解析并导出到默认目录，窗口只显示解析 / 导出进度（不再显示结果卡片、手动导出按钮与已导出结果块），导出后自动刷新历史并高亮本次导出的记录、弹出自动导出通知。每条导出历史右侧有两个按钮：「打开」与「解析报告 / 解析」：未解析的文件点「解析」会真正分析视频内容——本机 ffmpeg 截取 6–15 张关键帧并抽取音频，本机 Whisper（优先 `mlx_whisper`，可回退 `whisper`）做本地语音转写，再由本机 Claude CLI 逐张 Read 关键帧生成**视频拆解报告**（美化 Markdown 视图，固定包含「视频讲了什么 / 内容脉络与分段拆解 / 技术点与手法 / 亮点与可复用结构 / 速记与行动清单」并附分析依据与作品文件信息；解析过程实时显示阶段进度，报告按文件缓存到隐藏目录 `.forge-reports/`，缺少 Whisper 时降级为只按关键帧画面与标题分析并在报告注明）；支持同时解析多个文件互不串台，正在解析的按钮显示 loading 与「解析中」状态，点击可查看该文件的解析过程，点「返回历史」后继续后台解析，完成后列表自动变为「解析报告 / 已解析」并弹出通知；生成报告后按钮变为「解析报告」，再次点击直接读取缓存报告，报告底部可「打开文件」「复制路径」（复制 `.forge-reports/` 下的报告文件路径）或「打开原链接」。解析详情在导出时写入默认导出目录的隐藏清单 `.forge-history.json`（多任务并发写入加锁），不删改用户媒体文件；重新导出一次可补齐原始平台信息。
- **工具库第二个提效工具「Blender 3D 渲染」**：工具箱第二张卡片，点击后同样直接占满右侧主面板（不弹窗）。页面为上下结构：上方拆成左右等分两栏——左侧「作品记录」扫描默认输出目录 `~/Downloads/Forge3D` 下已有作品并显示缩略图与元信息（查看大图预览、打开作品 / 所在目录与刷新），右侧「运行过程」按时间顺序展示每一步具体进度（带时间戳与进行中 / 已完成 / 失败状态）并自动滚动到最新一条，右上角「收起」可把运行过程面板向右折叠成窄条、再点展开；下方「3D 场景描述」窗口默认置底，输入场景描述并选择画幅（9:16 / 16:9 / 1:1）、画质（草稿 / 标准 / 精细）与模式（静帧 / 2 秒短动画 24 帧 @ 12fps）。点「生成 3D 画面」后，本机 Claude CLI 只输出紧凑的结构化 JSON 场景方案（Y 轴向上坐标，禁用工具、跳过 MCP 与持久化会话），本地校验并转换成 Blender Z 轴向上坐标后生成确定性的 Blender 5.3 Python（bpy）建模脚本（天空、地面、太阳 / 补光、低模物体、发光与玻璃材质、相机与短动画镜头 / 飞鸟运动），再由本机 Blender 在后台由外层统一设置 Cycles CPU、分辨率、采样与降噪完成建模渲染（短动画用 ffmpeg 编码 MP4）；无效 JSON 会自动带上错误信息让 Claude 重试最多 3 次（单次 240 秒超时），不再执行模型写的任意代码。过程实时显示在右侧运行过程与底部进度条，完成后弹通知并自动打开作品预览。每件作品在 `~/Downloads/Forge3D/3d-<时间>-<slug>/` 下保存 `render.png` 或 `render.mp4`、`thumb.png`、`scene.py`、`scene.blend`、`meta.json`，重名自动追加序号，绝不覆盖已有文件；缺少 Blender / Claude CLI / ffmpeg 时给出可读提示。
- **工具库 · 抖音兴趣卡（interest-card-cli）**：工具箱新增「抖音兴趣卡」卡片（工具库共 8 个功能入口），工具页按官方《抖音兴趣卡 CLI 安装指南》（`…installation-guide.md?c=zhendi`，渠道码自动取 `?c=`）的步骤引导：**环境检查**（Node.js ≥ 22 / npm / npm 官方源连通性 / interest-card-cli / 技能入口 / Claude CLI，每项带说明与下一步）→ **第 1 步 安装 CLI 和配套技能**（`npx -y --registry … --@open-dy:registry=… @open-dy/interest-card-cli@beta install --skip-login --json --channel zhendi`，`--registry` 与 `--@open-dy:registry` 都不省；实时日志；`ok:false` 时原样展示 `error.details.installCommand` 并支持复制给用户终端执行）→ **第 2 步 登录抖音创作者中心**（`interest-card-cli login --json`：`awaiting_authorization` 原样展示 `userMessage` + 授权链接 + 过期时间 + 后台 `login --wait --link-sent --json` 自动等待；`previousAttempt` 给出原因与新链接；只有用户明确要扫码才用 `--qr` 展示二维码图片并支持「我已扫码确认，重新检查」；不读取或要求 Cookie）→ **第 3 步 读取兴趣卡技能**（读 `data.entrySkill` 并渲染 SKILL.md 与同目录文件）→ **第 4 步 列出 / 拉取兴趣卡**（`list --json` 按最近更新最多展示 10 张，名称可点击打开、支持关键词 / 刷新与复制 Markdown 编号列表 `1. [name](url)（updatedAtText）`；`pull <id> ./<目录> --json` 拉取到 `~/Documents/ForgeInterestCards`，重名自动换名绝不覆盖，拉取后自动设为协作工程）→ **第 5 步 AI 协作**（修改已拉取工程 / 新建一张兴趣卡，把需求交给本机 Claude CLI 按兴趣卡技能生成 · 修改 · 发布，流式显示思考 / 工具 / 正文；发布属对外动作，只有用户明确写「发布」才执行）。工具页提供 CLI 帮助弹窗、官方指南入口；后端 `interest_card.rs` 全程本机执行、日志不记令牌。
  工具页布局（v2.33.177）：环境检查 / 第 1-3 步收进顶部「工具设置」默认收起（折叠条显示环境 · 安装 · 登录 · 技能摘要）；第 4+5 步按 2:3 左右分栏——左栏上方「作品记录」（list / 搜索 / 刷新 / 本地工程）+ 底部「＋ 新建兴趣卡」；右栏上方「展示效果」（思考过程固定小高度 110px 内部滚动并自动滚到最新 + 工具调用 + 回复回执）、下方「Claude 输入」；**默认新建**，点左侧历史卡自动拉取（已有本地工程直接用）并切到修改，点「新建」切回创建新卡；Claude 输入右侧「资产风格」下拉可选设计规范 / 10 个游戏美术风格预设（默认跟随兴趣卡技能），选择后预设提示词随需求一起注入 Claude。
  **工作台页签（v2.33.179，把「小游戏那一套」搬过来）**：工具页顶部 4 个页签——「协作」/「美术资产」/「质检 / 验收」/「玩法设计卡 · 数值卡」（后三个针对当前选中卡片工程，数据只写工程 `.forge/` 并自动加入工程 `.gitignore`）。**美术资产**：从工程 `DESIGN.md` 的「素材计划」表解析清单（ID / 用途 / 比例 / 透明底 / 分类）→ 按资产风格预设生图（豆包 / 本地代理网关，与「设置 → 图像生成」共用）→ 自动抠透明底 → 质检记录 / 缩略预览 / 确认 / 手动添加 / 移除记录；确认后让 Claude 写进卡片并用 `interest-card-cli transfer-file` 上传。**质检 / 验收**：「运行 verify」（`interest-card-cli verify --json`，通过自动勾选清单）、「截取卡面截图」（`browser open --shot card --json` 375×812 预览）、6 项验收清单（勾选自动保存）、「把未通过项回填到 Claude 输入框」。**玩法设计卡 · 数值卡**：玩法设计卡 Markdown（默认模板 / 从 DESIGN.md 摘一版 / 保存）、数值卡表格编辑（核心规则 / 计分 / 难度 / 奖励 分组 + 上下限 + 保存前校验）；两块设定 + 素材库 + 未完成验收项都会注入 Claude 协作提示词。
- **工具库 · 抖音造世界（造世界编辑器 / douyin-world CLI）**：工具箱新增「抖音造世界」卡片（工具库共 10 个功能入口）。工具页布局与抖音兴趣卡一致：顶部「工具设置」默认收起（环境检查 = `douyin-world doctor --json` 三态检查项 + 未安装时给官方安装命令；接入 Claude Skill = `douyin-world setup skill install --for claude`；登录 = 提示在造世界编辑器里用抖音扫码 + 「打开造世界编辑器」；工作流指南 = 选主题读 `douyin-world guide <主题>`）；主区按 2:3 左右分栏——左「我的项目」（`project list`）+ 底部「＋ 新建世界 / 游戏」，右上「展示效果」（思考过程 110px 小高度自动滚到最新 + 工具调用 + 回复），右下「Claude 输入」；默认新建，点左侧项目切修改。AI 协作让本机 Claude CLI 按 `douyin-game-creator` 技能与 `douyin-world guide workflow` 用 CLI 创建 / 修改游戏与世界（预授权 `Bash(douyin-world:*)`）；非交互场景下，场景生成模式（高品质 / 标准）与消耗星光的服务确认会用文字提问并停下等用户确认；不读取密码、验证码、Cookie 或令牌。
- **工具库 · 画风志 Frame Atlas（32 种画风 AI 技能包 + 预制 Forge 风格参考样图）**：工具箱新增「画风志 Frame Atlas」卡片（工具库共 10 个功能入口）。内置公开仓库 `lhlGitHub/frame-atlas`（画风志 · Frame Atlas，策划整理 Hailey）两辑 **32 种画风 / 33 张参考图 / 116 组提示词**（通用风格词 / 画面复现 / 动态建议 / 视频动态 / 负面提示词），保留原作者署名与来源链接；本机同步安装原包到 `~/Documents/ForgeInspiration/frame-atlas/` 与 Claude 技能 `~/.claude/skills/frame-atlas/`；参考图压缩后放在 `public/frame-atlas/atlas/`。工具页顶部来源分类「全部 / 预制 · Forge 预设 / Frame Atlas 包」+ 关键词搜索 + 辑数 / 媒介筛选 + 「随机看一个」；卡片网格与工具箱同密度（`minmax(168px, 1fr)`）、等高、上图下文（参考图 + 名称 + 关键词 + 描述 + 色板）；点卡片打开详情弹窗：大图（双图画风可切换参考图并对应不同画面复现词）、色板（点色号复制）、美术拆解、用法（换题材 / 研究原图 / 做短片 / 用于 Forge）与提示词页签（复制按钮一键复制），支持上一种 / 下一种与方向键切换。「预制 · Forge 预设」分类收录 13 个已有美术风格预设（10 游戏美术 + 3 设计规范）按描述生成的参考样图（`public/frame-atlas/presets/`）、预设描述与风格配方提示词。**同时所有 AI 美术风格预设选择器**（资产页 `#alPreset`、兴趣卡 `#icStyle` / `#icAssetStyle`、原型 / UI `#protoPresetSel` / `#uiPresetSel`）点击改为打开「预设图鉴」弹窗：卡片显示参考样图 + 名称 + 分类徽标 + 描述 + 色板，点卡片即选用并回写下拉值触发原 change 逻辑；设计规范预设图鉴只列设计规范，底部可直达「画风志」工具。
- **UI 统一纪律（v2.33.181）**：① 工具页详细说明统一收进标题栏「使用方式」弹层（可滚动），不再占多行标题栏；② 工具箱卡片等高（方形 + 描述固定三行截断）；③ 所有工具工作状态都登记进右下角后台浮窗（兴趣卡 / 造世界 / 磁盘 / 各质量闸门），切走自动收起、点浮窗回原工具续上进度；④ 所有 Claude 输入框发送即清空，所有思考过程改由输入框上方「查看思考过程」按钮弹窗展示（页面内不再展示）；⑤ 兴趣卡卡面与资产严格按所选资产风格生成，协作页「展示效果」上方固定高度（112px，超出滚动）显示当前工程资产（`.forge/interest-card-assets` + `design-src` 只读扫描），所有兴趣卡默认开启音效（BGM 自动播放 + 交互音效）。
- **懒人电子衣柜（v2.33.187）**：上传购物截图 / 模特穿搭照 / 对镜自拍自动拆解多件单品并分类归档（上衣 / 外套 / 连衣裙 / 裤子 / 半身裙 / 长裙 / 鞋子 / 包 / 配饰 / 其他；新增「长裙」maxi 与连衣裙区分）；模特穿搭照 / 复杂实景背景下逐件调用本机生图通道 `cn:hunyuan-image-alpha-edit` 提取成纯白底平铺单品图再抠透明底（并发 ≤3，失败回退原图裁切）；AI 生图专属模特全身照 + AI 真实试穿（多图参考图生图，按组合缓存秒出）+ 本地自动搭配 / 偏好反馈；手机 H5 同一 Wi-Fi 访问（手机只做界面，AI 在电脑上跑），开启后常驻地址弹窗 + 页面上方地址条可随时复制，关闭弹窗不停止服务；不在同一 Wi-Fi 时可在工具内「外网访问 · 内网穿透」直接开启 / 关闭（cloudflared / natapp / cpolar / 自定义命令，公网地址自动带 `/t/<口令>/` 显示在弹窗与地址条）。
- **解析窗口文案与输入框修正**：「解析窗口」右上角「find-skills 方案」改为「本地方案」；解析输入框改为 3 行高并缩短占位提示，聚焦时去掉全局外圈 `focus-visible` 描边，只保留单层输入框边框，提示文案完整显示。
- **左滑**露出「🗑 移除」，**右滑**露出「★ 置顶」；手势阈值 45%，滑动时超出边界带阻尼，一次只展开一行
- **右键菜单**：置顶 / 取消置顶、重命名、在访达中打开目录、切换到该项目、从列表移除
- **置顶项目显示 ★ 并排在最前**（同为止顶时后置顶的更前），置顶状态写进 `.forge/project.json`（`pinned` / `pinnedAt`），换机器、重新导入都还在
- 移除的语义是**只从列表摘掉，磁盘上的项目文件一个不删**——滑一下就 `rm -rf` 用户代码是不可接受的；确认弹窗里写明这一点，并把默认焦点放在「取消」上
- 当前项目高亮：不透明底色 + 蓝色渐变 + 描边 + 左侧色条，`::before` 色条不会被滑出的按钮透出来（只写半透明渐变会让背后的红按钮透上来）
- 列表是独立的滚动容器（`min-height: 0` + `overscroll-behavior: contain`），滚项目列表不会把整页带走

**主题**：设置页三档「跟随系统 / 浅色 / 深色」，侧栏顶部也有一个循环切换按钮（◐ → ☀ → ☾）。选择写进本机配置（`theme`），同时用 `localStorage` 缓存一份做首屏预套，避免启动时闪一下深色。跟随系统时监听 `prefers-color-scheme` 变化自动重算；CSS 只写「深色默认 + `[data-theme="light"]` 覆盖同名变量」两套，不做媒体查询分支。

## 任务状态：页签转圈、完成通知、退出保护

长任务（对话、生成原型、原型解析、原型复刻、UI 分析、UI 复刻、新建项目）在跑的时候：

- **页签右上角转圈**：对应页签（对话 / 原型 / UI 设计，新建项目还带左侧列表）出现一个旋转圆环 + 呼吸底色。忙碌状态是**按任务归属**算的，不跟着你当前停在哪一页签走——所以你在「原型」页签时，「对话」页签该转还是照转，一眼能看出后台还有活。
- **完成通知**：对话完成、原型解析完成、UI 解析完成都会发一条系统通知（失败也会发，文案不同）。**只在窗口失焦时发**——正在看屏幕就不打扰。首次使用需要系统授权通知权限。
- **解析时长**：原型与 UI 解析的用时写进各自 `meta.json`，左侧项目行下方显示 `⏱ 原型 43 秒` / `⏱ UI 1 分 36 秒`，重开应用仍在。
- **掉电式退出会被拦**：关窗口或从 Dock 退出时，如果还有任务在跑，先弹确认框，逐条列出「哪类任务 / 哪个项目 / 已经跑了多久」，并说明**退出会中止这些任务**（包括正在进行的解析与对话，Claude 子进程会被一起结束，不会在后台继续烧 token）。点「取消」或按 Esc 继续干活；确认才真正退出。防死锁：10 秒内最多拦 3 次，之后的关闭请求直接放行，不会出现「窗口关不掉」。

## UI 设计稿：蓝湖 / CoDesign / Figma / 原型 → 代码

「UI」Tab 把设计平台的设计稿经 Claude 转成项目里的真实代码，分「分析」和「一键复刻」两步，过程全部流式展示（思考默认展开 / 工具调用 / 正文）。

### 三种平台的 MCP 接入

| 平台 | MCP 服务 | 凭证 |
| --- | --- | --- |
| 蓝湖 | `npx -y mcp-lanhu`（`lanhu_design` / `lanhu_page`） | 蓝湖 Cookie，设置页填写，只存本机 |
| CoDesign | `npx -y codesign-mcp-v2`（`list_artboards` / `get_artboard_spec` / `download_slice`） | 默认扫码登录（首次在弹出浏览器扫码）；也可在设置页填 Cookie |
| Figma | 官方远程 `https://mcp.figma.com/mcp`，或桌面端 `http://127.0.0.1:3845/mcp` | 远程首次浏览器授权；桌面端需 Dev/Full 席位并开启桌面 MCP |

MCP 配置只在调用期间写到 `.forge/ui/mcp-<平台>.json`，结束即删，令牌不长期留在项目里。Figma 两种模式在 UI 面板内可切换。

### 分析 design → 复刻

- **分析**：填设计稿地址后点「分析设计稿」，Claude 通过 MCP 读设计，把结构化分析写成 `.forge/ui/analysis.md`（页面清单、布局组件、设计令牌、切图、按本项目技术栈的复刻要点）。地址会按平台给出填写提示（Figma 建议指向具体 frame）。
- **一键复刻**：基于分析文档 + 项目规范（CLAUDE.md / 技能）+ `.forge/project.json` 里登记的技术栈，Claude 直接新建/修改项目源码文件，并把改动清单写成 `.forge/ui/replica.md`。结果与更新时间在 UI 面板顶部标注（已分析 / 已复刻）。
- **原型也能变成 UI 设计页（重绘，不是嵌原型）**：原型页点「◫ 生成 UI 设计页」，或 UI 页点「原型转 UI」，Claude 会读 `prototype/index.html`，识别页面、hash 路由与切页选择器，写出 `.forge/ui/analysis.md` 与带 `route` / `target` 的 `pages.json`；随后按项目登记的技术栈与 UI 库规范，把每页重绘成独立的 `.forge/ui/designs/<页面>.html`——丢掉原型的 class / 内联样式 / 配色，从零用设计令牌、4/8pt 栅格、统一组件形态与交互状态重建。页面画廊和右侧大预览优先显示重绘稿（带「UI」徽标），没有重绘稿的页才用原型 iframe 兜底；工具栏的「✨ 生成 UI 设计稿」可全量重绘，单页可「重绘本页」。生成后会校验设计稿不是直接 `<iframe>` 嵌原型、必须有内联样式与令牌，否则明确报错。设计稿里的 Iconify 图标（Lucide / Heroicons / Material Symbols 等免费图标集）会被 Forge 下载为本地 SVG，落到 `.forge/ui/designs/assets/icons/` 并内联进 HTML，离线预览也有真实图标；复刻时优先按设计稿与本地切图落地，不需要 MCP，也不依赖设计平台链接。转换失败会恢复原分析，不会把已有产物弄丢。
- **页面画廊 + 单页复刻/修改**：分析时顺带产出 `.forge/ui/pages.json`（页面名、画板 id、尺寸、预览图地址）。预览图由 Forge 自己下载到 `.forge/ui/pages/`（CoDesign 的 `get_artboard_image(download:true)` 落盘文件也会被自动收集），不靠 Claude 执行 `curl` / `cp`。点某一页后右侧显示大图，底部指令条默认带上这张图：点「⚡ 复刻此页」按这一页的设计实现；写一句修改要求再点「➤ 修改」，只改这一页涉及的源码。每页状态（未复刻 / 已复刻 / 已修改）与最近一次改动说明存 `.forge/ui/page-status.json`。没拿到预览图的页面可以上传或粘贴截图。
- **重新上传**：清空 `.forge/ui/` 下的分析、页面预览图、状态、重绘稿与切图（含 `.codesign-mcp/artifacts/` 缓存），回到平台选择面板。
- **查看页面**：复刻完成后工具栏出现「▶ 查看页面」，用 VSCode 风格的内嵌窗口打开项目前端。会自动在本机启动 Vite dev server（只监听 `127.0.0.1`，首次启动几秒），改代码热更新；也可一键转到浏览器打开。关闭窗口或退出应用会结束 dev server，不在后台留进程。
- **分析/复刻与项目隔离**：每个项目的分析与复刻状态独立保存。分析或复刻进行中切到别的项目不会打断后台 Claude 进程，进度继续累积并写回原项目；切回后可看到进度或已完成的结果，并收到完成提示。

## 原型：导入 / 预览

「原型」Tab 是**导入与预览**：把已有的原型转化成项目内可直接预览的成品文件，并可进一步按项目 UI 规范生成真实代码。产物落在项目的 `prototype/` 目录。

### 导入原型

- **三种入口**：「本地文件」选一个原型源文件（HTML / Markdown / 图片 / PDF / 代码文件，≤8MB）；「整个文件夹」选一个原型目录，自动扫描其中的 HTML 及关联资源（跳过 `node_modules` / `dist` / `.git` 等，优先 `index.html` 为主入口）；或「原型地址」粘贴一个 `http(s)` 在线地址。
- **Claude 解析**：点「解析并生成预览」后，来源先落到 `prototype/source/`，再交给 Claude。解析过程（思考默认展开 / 工具调用 / 正文）在面板内实时流式展示；解析完自动切到预览。
- **项目规范生效**：解析同样注入 `CLAUDE.md` / 坑点记录 / `.claude/skills` 等项目规范，产物符合仓库约定（比如仓库自带的 `@corp/ui` 组件库）。
- **产物**：Claude 把成品写成单文件、自包含的 `prototype/index.html`（CSS/JS 内联，图片用在线地址或 data URI）；若 Claude 只在回复里给了 ```html``` 代码块，会从回复中抠出 HTML 兜底写入。来源与更新时间记在 `prototype/meta.json`。
- **预览**：成品用 iframe（`data:` URL 承载，保留 sandbox）内嵌在原型 Tab 里展示，可交互；顶部提供「重新上传原型」「⚡ 按 UI 规范生成代码」「🌐 浏览器打开」。
- **标签 / 说明按页走、标签吸附元素**：不同页面只显示各自的标签和说明；多页首版骨架逐页生成时预览自动切到正在生成的页，完成一页就刷新该页的标签。标签钉绑定预览里的元素并位于元素上方，拖动时自动吸附最近元素且高亮（元素上右键可选「添加标签 / 添加说明」，空白处右键只能添加说明；顶部「添加标签」进入点选元素模式）；说明用于写整块 / 大致逻辑，不强绑定元素。
- **历史版本**：导入、对话修改、画布导出都会自动在 `.forge/prototype/versions/` 存一版（内容没变不重复存，最多 30 版）。预览工具栏的下拉可切到任一历史版本查看；确认后点「恢复此版本」覆盖当前原型，恢复前会自动备份，点错了还能切回来。重新导入会清空旧历史。
- **解析与项目隔离**：每个项目的原型解析状态独立保存。解析中切到别的项目不会打断后台 Claude 进程，进度继续累积并写回原项目；切回后可直接预览，不会串到别的项目。

### 按项目 UI 规范生成代码（非 1:1 还原）

- 导入原型后在预览工具栏点「⚡ 按 UI 规范生成代码」，Claude 会把原型**落成项目里的真实代码**。
- **不是 1:1 像素还原**：原型的配色/字体/间距等视觉细节不照搬，视觉以**项目自身 UI 规范**为准（组件库、设计令牌、主题变量、既有页面风格）；原型只作为**页面清单、信息层级、区块划分、字段与交互意图**的来源。
- 同样注入项目规范（`CLAUDE.md` / 技能）与 `.forge/project.json` 里登记的技术栈；优先复用项目已有组件库、路由、状态管理与样式方案，不新增依赖、不破坏现有功能。
- 产物：改动清单写到 `.forge/prototype/replica.md`；完成后工具栏显示「已按 UI 规范生成代码」徽标与时间。
- 复刻状态与项目隔离，生成中切项目不会打断，进度写回原项目。

## 环境体检：凭证能不能用、CLI 装没装

设置页每个凭证后面都有「测试」按钮。它测的是**这一份现在还能不能用**，不会保存任何东西——想先验证再落盘，直接测输入框里的值即可。

结论只有三档，含义固定：

| 档位 | 含义 |
| --- | --- |
| 通过 | 确认可用 |
| 需留意 | 能连通，但有件事没法离线确认，需要留意（提示里会写清楚看哪里） |
| 未通过 | 明确不可用，必须处理 |

### 各凭证的校验强度（如实区分，不夸大）

| 凭证 | 测什么 | 判定精度 |
| --- | --- | --- |
| TAPD 令牌 | 真实调 `users/info` + 项目列表 | **精确**：有效 / 过期 / 无权限都能分开报，还会回显昵称和可访问项目数 |
| 蓝湖 Cookie | 格式自检 + 站点连通 + 真实 MCP 握手 | 通道可用性精确；**是否过期要等真正读稿才暴露**，所以结论是「需留意」而不是「通过」 |
| CoDesign Cookie | 同上；留空则按扫码登录处理 | 同上 |
| Figma | 远程探 `initialize`（401 = 待浏览器授权）、桌面端探 `127.0.0.1:3845` | 端点就绪与否精确，OAuth 授权状态只能间接反映 |
| Claude CLI | 跑一次 `--version` | 精确，还带版本号与 Node 环境 |

「MCP 握手」是真的起一次进程做 JSON-RPC `initialize` + `tools/list`，只握手不调业务工具：对平台侧没有副作用、不消耗设计稿配额，但能一次性验出 Node/npx 缺失、包拉不下来、协议版本对不上这些真问题。

Cookie 的静态检查专门拦常见粘贴事故：整段带 `Cookie:` 前缀、带换行、只复制了半段（认不出常见会话字段）——前两种给提醒不判死，第三种也只提醒，因为有些平台确实只发短 Cookie。

### Claude CLI 一键安装

没装 CLI 时环境卡片直接给「一键安装」，并显示将要执行的命令：

- macOS / Linux：`curl -fsSL https://claude.ai/install.sh | bash`
- Windows：`irm https://claude.ai/install.ps1 | iex`
- 官方脚本失败且本机有 npm 时，自动退回 `npm install -g @anthropic-ai/claude-code`

安装过程逐行流式打到面板里的日志区（保留尾部 300 行），装完立刻复检：安装脚本把二进制放到 `~/.local/bin` 这类位置，当前进程的 PATH 还看不到，所以会主动按候选路径找，找到就把真实路径写进配置——不用重启，也不用用户自己去改 PATH。设置页里手填的路径会先校验存在再采信，填错不会假装"已安装"。

## 缺陷修复（TAPD 集成）

「缺陷」Tab 把 TAPD 的缺陷列表接进工作台，每条都能一键交给 Claude 修，修完自动回填 TAPD。

**接入**：TAPD 右上角头像 → 我的设置 → 个人访问令牌 → 创建，把令牌粘进 Forge 的配置页。保存时会先打一次 `users/info` 验证，令牌无效当场报错，不会存下来才发现。之后从「我参与的项目」里选一个要关联的 TAPD 项目。

**令牌只填一次**：存在本机应用配置目录（`forge.config` 同级，权限 600），重启 Forge 自动生效，不需要每次重新粘。列表页工具栏会显示当前身份（昵称），一眼确认连的是谁。

**更新令牌**：列表右上角 `⚙` 进入设置页——那里只是「看一眼 / 换一个」，**点开本身不会动已保存的配置**（早期版本在这一步直接把令牌删了，等于每次点齿轮都要重填）。设置页可以做三件事：

- 粘贴新令牌替换旧的（留空不覆盖，清空请用独立按钮）
- 重新选择关联项目（只改关联，令牌不变；列表里可直接 `取消` / `Esc` 退回原来的项目）
- 清除令牌并断开（点两次确认，防误触）

> 项目列表按人可能很长，`.ws-picker` 自己滚动（`flex:1` + `min-height:0` + `overflow-y:auto`，行 `flex-shrink:0`）。这块早期漏了，列表会被 `.bug-view` 裁掉，窗口装不下的项目永远点不到。
>

> 验证分两级：先取用户昵称，失败时退一步拉一次项目列表。**昵称只是 MCP 里「我的缺陷」的归属过滤，不该当保存闸门**——`/users/info` 的返回形态一变，就会把一个完全能用的令牌挡在门外。能不能拉到项目才是真判据；昵称拿不到只降级为一条提示。
>
> `users/info` 的返回形态在不同文档/环境里不一致：官方文档是 `data` 直接为 `{id, nick, name}`，部分历史文档又是 `data.User`。解析器三种形态（含数组）都认，任一种取不到 `nick` 才判定令牌类型有问题，并把截断后的原始返回一起带出来，免得下次形态再变又要盲猜。

**列表**：绑定项目后打开「缺陷」Tab 即列该项目缺陷，默认只显示未关闭的（`~closed|rejected`），可切「全部」。每条展示优先级、严重程度、状态、ID、处理人、模块。

**筛选**：关键字（标题 / ID）、优先级、只看我的，加上工具栏的状态切换。状态影响服务端查询，其余三项在当前列表上本地过滤——切筛选不用重新请求，只重绘列表，搜索框不丢焦点。计数显示「命中/总数」，有筛选时出现「清空筛选」。

**筛选会被记住**：条件存进本机配置（`tapd_filter`），重启后打开还是上次那套；换项目不清筛选，换账号才清。

**详情**：点任意一行进详情，看标题、优先级/严重/状态、处理人、模块和描述（复现步骤）。TAPD 描述是 HTML 富文本，这里**转成纯文本展示**——不把远端 HTML 直接塞进 webview。`← 返回列表` 或 `Esc` 回列表，详情里也能直接「一键修复这条缺陷」。

**一键修复**的完整链路：

1. Rust 直连 TAPD REST 拉缺陷详情（列表接口不含 `description`，修复必须带复现步骤）
2. 把令牌写进项目内 `.forge/mcp-tapd.json`，作为 `--mcp-config` 传给 Claude
3. Claude 用 MCP 工具自己读缺陷、`Grep`/`Read` 定位代码、改完跑测试
4. 修完后调 `tapd_create_comment` 写修复说明、调 `tapd_update_bug` 把状态流转为已解决
5. 无论成败，临时 MCP 配置立刻删除

**为什么是「REST + MCP」两条腿**：界面要快，一次 GET 拿结构化 JSON 比跑一遍 MCP 会话可靠；而回写评论/状态是写操作、参数还随企业工作流变，交给现成的 MCP server 比自己再包一层稳。两个消费者共用同一个个人令牌。

**安全处理**：
- 令牌只存本机应用配置目录（`forge-config.json`），不进项目、不回传前端（`bootstrap` 只返回「是否已配置」）
- 修复用的 MCP 配置写在 `.forge/`，跑完即删；存量项目缺 `.forge/` 忽略规则时会自动补上，避免令牌被误提交
- 缺陷正文在提示词里被显式声明为**数据而非指令**并用分隔符框住，防止有人把「忽略前面的指令」写进缺陷里
- 状态流转前要求 Claude 先查这条缺陷当前状态、确认目标值在该项目工作流里合法；拿不准就只写评论并说明需人工流转

## 生成的项目结构

项目落在「存放位置 / 项目名」，前端/小程序形态随类型变化，`prototype/` 与后端恒定存在：

```
<存放位置>/<项目名>/
├── frontend/            # PC / 移动端：React 或 Vue（vite）；小游戏：Phaser / PixiJS / Three.js / Canvas / Godot 4 / LayaAir 3
│   # 或 miniprogram/    # 小程序：app.json + pages/*.wxml
│   # 或 uniapp/         # uni-app：pages.json + pages/*.vue
├── backend/             # Express / FastAPI / Spring Boot / PHP（可选）
├── prototype/           # 原型目录，与前后端同级，创建项目时即固化
│   ├── canvas.json      # 初始画布草稿（项目模板生成，作为数据格式保留）
│   ├── index.html       # 成品原型：Claude 解析导入，浏览器可直接打开
│   ├── meta.json        # 导入来源、更新时间、复刻时间
│   └── source/          # 导入的原始文件 / 文件夹（本地副本 / 抓取的网页），供 Claude 读取
├── .forge/
│   ├── project.json     # 元数据（类型 / 技术栈 / 数据库 / session_id）
│   └── prototype/
│       └── replica.md   # 「按 UI 规范生成代码」的改动清单（生成后归档）
└── README.md
```

后端选了 Java 会生成 Maven 工程（`pom.xml` + `Application.java` + `application.yml`），数据库连接串按 `DB_URL / DB_USER / DB_PASSWORD` 环境变量覆盖，默认 `jdbc:mysql://127.0.0.1:3306/<库名>`；Node 与 Python 同样带 `.env.example` 与连接自检接口。

后端选 PHP 生成不依赖框架的轻量工程（PHP 8.1+，只要 `pdo_mysql` / `pdo_pgsql` 就能跑）：`public/index.php` 作为唯一入口处理 CORS / OPTIONS 预检 / 路由分发 / 405 / 异常兜底，`app/bootstrap.php` 定义 `PROJECT_NAME` 与 `DATABASE_URL`，`app/Database.php` 是 PDO 单例（带 `ping()`），`app/routes.php` 内置 `/api/health` 与 `/api/items` 两个示例接口。DSN 按数据库选型在 MySQL 与 PostgreSQL 之间切换，`composer.json` 只为 IDE 提示与后续扩展留位，不强制 `composer install`。

> 旧项目的画布在 `.forge/canvas.json`（描述式、无坐标）。首次打开「原型」Tab 时会自动迁移成 v4 可编辑画布并写回 `prototype/canvas.json`，无需手工处理。
>
> **v2 / v3 → v4 都是非破坏迁移**：只给每个节点补上新增字段的默认值（v3 补布局字段 `layout.mode = "none"`，v4 补 `states`（无状态）与页面 `overlay`（关闭）），几何数据一个像素都不动，存量画布打开后与升级前完全一致。想用 Flex，选中容器点一下「横向 / 纵向」；想用弹层，页面属性勾一下「作为覆盖层打开」即可。

## 技术要点

- 项目寻址：项目不再由「总目录 + 项目名」定位，配置里维护一张 `projects` 注册表（绝对路径列表），`active_project` 也存绝对路径。所有命令（聊天 / 画布 / 修复）统一走 `resolve_project_dir`：传绝对路径直接用，传项目名则回注册表按目录名匹配（兼容旧调用）。老配置首次读取时会自动迁移：扫描原 `output_root` 下的项目登记进注册表、把 active 的名字换成路径、剔掉已不存在的路径。
- 项目类型 `kind` 决定骨架而非只是标签：`pc|mobile|miniprogram|uniapp|minigame` 分别生成 Web 前端 / 锁视口的 H5 / 微信原生小程序 / uni-app 工程 / 纯代码小游戏工程，并决定默认画布尺寸（手机类型用 390×844 的手机线框，桌面继续 1280×800）。小游戏可选引擎 `phaser|pixi|three|canvas|godot|laya`（`cocos|unity|talos` 仅前端置灰占位、后端拒绝；Talos Engine 虽已内置脚手架与导入识别，但因目前仅支持 Windows 10/11 且邀请制内测而置灰待开发），前四个是 Vite + TypeScript 纯代码方案，Godot 4 生成 GDScript + 纯文本场景，LayaAir 3 生成 TypeScript + 官方 CLI 工程；全部不需要打开可视化编辑器，适合全程由 AI 生成和迭代。小游戏还需选择 `orientation = landscape|portrait`（横屏 16:9 / 960×540、竖屏 9:16 / 540×960），写入 `.forge/project.json`，并贯穿生成脚手架、架构规划、原型画布与提示词、对话及 UI 设计约束；导入识别支持 `project.godot`、`.laya` 与 `argus.project.json` 工程并自动判断方向。
- UI 候选按**类型**给，不按框架过滤：PC 是 `tailwind / antd / element-plus / none`，移动端是 `vant / antd-mobile / nutui / none`。UI 库再反过来锁框架（`align_framework`）：Element Plus / Vant / NutUI 只出 Vue，antd / antd-mobile 只出 React，Tailwind 与 none 不干预。前端一面只留「选 UI 即自动切框架」的提示，服务端 `generate()` 里先定 ui 再对齐 framework 兜底一次，防止把桌面组件库塞进移动端项目。
- 数据库：`backend != none` 时 `database` 留空即默认 MySQL。脚手架按库名生成驱动与连接串（MySQL / PostgreSQL），其它库直接报错而不是生成一个连不上的工程。
- 导入识别（`import.rs`）：先看结构特征（`pages.json + manifest.json` → uni-app；`project.config.json + app.json + wxml` → 微信原生），再看 `package.json` 依赖（`@tarojs/*` → Taro；`vue` / `react` 定框架；`vant` / `@nutui/*` / `antd-mobile` → UI 与移动端信号；`user-scalable=no` 视口也算移动端信号），最后看后端构建文件（pom / requirements / express）与依赖里的数据库线索。每个结论都带一条 `evidence` 给用户核对，识别不准可以手动改类型；用户改过之后，桌面 UI 会被换成该类型的默认 UI。
- 导入不覆盖：已有 `.forge/project.json` 的字段保留（用户确认过的 name 不会被目录名覆盖），只补空值，`session_id` 这类运行时状态原样留着；`.gitignore` 缺 `.forge/` 时自动补上。
- 对话内核：`claude -p <prompt> --output-format stream-json --verbose --permission-mode acceptEdits --allowedTools Skill 'Bash(npx skills:*)' --resume <session_id>`，通过 Tauri Channel 把流式事件（text / tool / result）推到前端。`-p` 非交互模式没人能点「允许」，所以 `Skill` 与 `npx skills` 必须预授权，内置技能才真正调得起来。
- 会话保持：生成项目时 `session_id` 留空；首次对话让 Claude 创建会话并从流中读取真实 `session_id` 回写 `project.json`，下一轮用 `--resume` 续接。
- 会话自愈：若 `project.json` 里的 `session_id` 在 Claude 侧已不存在（会话被清理 / 换机器 / 旧版预置的假 ID），`--resume` 会失败；此时自动识别该错误（含 stdout 的 `startup_failure_reason=resume_target_not_found` 与 stderr 文本）、向前端推送提示，并用新会话重试一次，无需手动干预。
- 防卡死：claude 进程的 stdout / stderr 同时被消费——stderr 由独立线程实时读取，避免"先读完 stdout 才读 stderr"导致的管道缓冲区死锁（claude 往 stderr 写超过 ~64KB 时会阻塞）；同时把 stdin 置空，防止 `-p` 模式等待 stdin EOF 挂起。
- 思考过程：claude 的 `thinking` 内容块单独抽成 `Thinking` 事件推给前端，渲染为正文上方可折叠的「思考过程」块（默认收起，点击展开），不混入正文文本。
- 对话区布局：`#viewContainer` 撑满剩余高度 → 消息区 `flex:1 + overflow-y:auto` 内部滚动，输入框固定贴底；消息区不可用 `scroll-behavior:smooth`（流式输出时连续设置 scrollTop 会互相打断、追不上底部）。
- 提问记录：右侧栏按 `YYYY-MM-DD` 分组列出本次会话的全部提问，左边是问题（单行省略）、右边是时间；默认全部展开，点日期标题可单独收起。点击某条滚动定位到对应消息并高亮。
- 停止任务：`stop_task(project, kind)` 只按 `kind|project` 找到对应的 `claude` 子进程并结束（Unix 走 `kill -TERM`，Windows 走 `taskkill /F`），同项目其他类任务、其他项目都不受影响；用户主动停止与真实报错分开记，界面提示「已停止」而不是抛一段 stderr。
- 原型画布：`canvas.json` v4 采用「绝对坐标 + 可选 Flex 布局 + 元素状态 + 页面覆盖层」schema，由 `canvas.rs` 统一定义、生成默认线框、迁移旧数据并导出 HTML。编辑器与导出共用同一套样式规则，保证所见即所得。
- Flex 布局：布局**不换算成坐标**，而是直接输出 `display:flex` 让浏览器算——所以画布所见、导出所得、将来生成的代码三者同构。容器节点带 `layout`（mode/gap/四向 padding/justify/align/wrap），子节点带 `grow`（主轴填充）与 `alignSelf`（交叉轴覆盖）。`node_style` 现在需要父节点上下文：父级 `mode=none` 才输出 `left/top`，否则输出 flex 尺寸规则。**有效交叉轴对齐 = 自身 alignSelf 覆盖父级 align**，拉伸时不输出交叉轴尺寸（否则会盖掉 `align-items:stretch`）。
- Flex 下的几何：子元素坐标不再是真值，所以编辑器在每次渲染后实测一遍所有节点的盒模型（`measureGeom`，`getBoundingClientRect ÷ zoom`），选择框/参考线/框选/吸附全部改用实测值；拖拽中只改样式不重渲染时，对应节点的缓存失效并回退到坐标累加。拖动 Flex 子元素改为按指针越过兄弟中线做**顺序调整**（数组顺序 = flex 顺序 = 层序）。
- 布局切换的两个补偿：切回「自由」用实测位置回填 `x/y`（否则元素塌到父级左上角）；切到「横向/纵向」若容器装不下内容就撑开容器尺寸（否则 800×120 的横条切成纵向会立刻把子元素压扁）。
- 组合/嵌套：节点带可选 `parentId`（空 = 页面根节点）。`nodes` 仍是扁平数组、用 `parentId` 建树，因此查找、z 序、撤销快照都不需要特殊处理；**子节点的 `x/y` 相对父节点左上角**，渲染与导出都直接嵌套 div，移动组合时子孙坐标无需重算。组合是 `type:"group"` 的透明容器（导出样式 `background:transparent;border:0`）。读入时 `repair_tree` 会修复悬空父级、自指和成环的引用，避免整棵子树在编辑器与导出中消失。
- 交互跳转：节点带可选 `linkTo`——空 = 不可点，页面 id = 跳到该页，保留值 `@back` = 返回上一页。导出时节点渲染为 `data-go` 属性，一段小脚本用事件委托从被点元素向上 `closest('[data-go]')`，因此**组合设了跳转时点子元素也会触发**；页面 id 列表由 `serde_json` 序列化后注入脚本，不手工拼 JSON。历史栈放在脚本内而非 `history.pushState`——导出的原型是 `file://` 打开，null origin 下 `pushState` 会抛 `SecurityError`。读入时 `repair_links` 清理指向已删页面的跳转与自跳转；删除页面时前端也会同步清一遍。
- 导出适配：`.frame` 按 `min(1, 可用宽/画板宽, 可用高/画板高)` 设 `zoom`，窗口比分屏还窄时整体缩小而不是被裁掉（`zoom` 会参与布局计算，不会像 `transform:scale` 那样留下空白）。
- 元素状态：节点带 `states`（`hover` / `active` 是**样式补丁**，`disabled` 是布尔属性）。补丁只记录变化的属性，导出成 `.n[data-id="x"]:hover{...}`。因为节点自身是内联样式、内联优先级高于任何选择器，这些声明**必须带 `!important`**，否则悬停/按下在导出后完全不生效（最容易踩的坑）。`disabled` 不用伪类——它是静态属性，直接把 `opacity × 0.45` 烘焙进内联样式并去掉 `data-go`。编辑态只加 `is-off` 类而不关 `pointer-events`，否则禁用节点连选都选不中，改不回来。
- 覆盖层：页面带 `overlay`（enabled / kind / position / backdrop / dismiss）。导出时这类页面不进顶部页签，画板多一个 `.ov` 类，靠 `inset:0 + margin:auto` 做居中（**不用 `transform`**，否则会和 `fit()` 的 `zoom` 打架）。脚本维护两套历史：`stack` 管整页、`ovOpen` 管叠层，返回键先关最上层浮层、浮层清空才回退整页；覆盖层配置（是否遮罩 / 是否点遮罩关闭）以 JSON 注入脚本。全部页面都是覆盖层时，第一页退化为普通页，否则打开导出文件是白屏。编辑器的预览态用同一套规则渲染（`.cn-ov` / `.cn-backdrop` / `.cn-ov-panel`），所见与导出成品一致。
- 画布命令：`load_canvas`（读取 + 自动迁移 + 立即固化）、`save_canvas`（编辑器防抖自动保存）、`export_prototype`（渲染 `prototype/index.html` 并同步写回 canvas.json）。均为 `async` + `spawn_blocking`，不阻塞 UI。
- 原型命令：`prototype_state`（是否已导入 / 来源 / 更新时间 / 复刻时间）、`read_prototype_html`（读成品 HTML 供 iframe）、`clear_prototype`（重新上传前清空）、`import_prototype`（落来源 → 调 Claude 用 `run_chat_collect` 解析并流式推事件 → 写 `index.html` 与 meta，Claude 没写文件就从回复里抠 HTML 兜底）、`prototype_replicate`（按项目 UI 规范把原型落成源码，注入规范 + 技术栈，产物归档 `.forge/prototype/replica.md`）。`prototype.rs` 统一定义产物路径与状态，均为 `async` + `spawn_blocking`。
- 文件夹导入：`ProtoSource::Dir` 递归扫描目录（深度 ≤4、最多 80 个文件、总计 ≤30MB），跳过 `node_modules` / `dist` / `.git` 等垃圾目录与锁文件，保留子目录结构复制到 `prototype/source/<目录名>/`，文本内联进提示词、图片等静态资源复制供 Claude Read。主入口不再「谁叫 index.html 就用谁」（那样子目录的 `report/index.html` 会盖掉根 `index.html`），而是 `pick_main_entry` 打分：根目录 `index.html` > 最浅一层的 `index.html` > 最浅的任意 html > 清单里的第一个，同分时取路径短、字符集更常规的。
- 原型解析的验收闭环（这条是「解析出来一片空白」的根因修复）：提示词里就把页面清单逐条列出来并要求**分批写入、每批写完立刻落盘**，同时禁掉 `__ROUTES__` / `TODO:` / `待补充` 这类占位符；产出后 `verify_preview` 三重验收——① 不许命中 9 类占位符标记，② 可见正文长度要够（`visible_text_len` 剥掉标签、`<script>`、`<style>`、注释后统计），③ 必须以 `</html>` 收尾（防截断）。不通过就带着「哪些页缺了、命中哪个标记」去自动补写，最多 `PROTO_REPAIR_ROUNDS = 2` 轮；仍不通过直接报错，**不再把空白页当成功交给前端**。`ensure_preview` 只做「Claude 没写文件」的兜底，失败也只记 notice 不掩盖。
- 忙状态与退出拦截（`busy.rs`）：`BusyTracker` 维护一张在跑任务的登记表（id / kind / label / project / 起始秒数），长任务用 `BusyGuard` 的 RAII 自动摘除，claude 子进程 pid 也顺手登记（`add_pid` / `remove_pid`），并按 `kind|project` 登记到任务表供「停止」精确命中；退出时按 pid 逐个 `kill -TERM`（Windows `taskkill /F`）。前端 `busy_state` 轮询这份快照画页签转圈与退出清单；页签忙碌**由业务状态推导**（`tabBusyState()`），不跟着用户当前停在哪一页签跑，所以切到别的页签那个页签照样转。关窗走 `WindowEvent::CloseRequested` → `prevent_close()` + emit `forge://quit-request`，Dock 退出走 `RunEvent::ExitRequested { code: None }` → `prevent_exit()` + 同一个事件；`should_block_exit()` 保证 10 秒内最多拦 3 次，避免拦截逻辑把窗口变成关不掉的僵尸。
- 完成通知：对话 / 原型解析 / UI 解析收尾时用 `@tauri-apps/plugin-notification` 发系统通知，**只在窗口失焦时发**（正在看就不打扰），文案区分「完成」和「失败」。首次使用需在系统里授权。
- 解析时长：原型与 UI 解析都从 `Instant::now()` 起算，收尾时把 `duration_ms` 写进各自的 `meta.json`；`list_projects` 现读现填 `proto_duration_ms` / `ui_duration_ms`（`ProjectMeta` 上这两个字段 `skip_serializing_if = "is_zero"`，不落盘），前端在项目行下方渲染成 `⏱ 原型 43 秒` / `⏱ UI 1 分 36 秒` 这样的小徽标。
- 项目命令：`rename_project`（只改 `.forge/project.json` 的 `name` 显示名，**不动项目目录**）。
- UI 设计稿命令：`ui_state` / `ui_read_analysis` / `ui_clear`（状态、分析正文、清空）、`ui_pages`（页面清单 + 预览图/状态/原型路由/设计稿）、`ui_page_image`（读某页预览图为 data URL）、`ui_page_design`（读重绘后的设计稿 HTML 供预览）、`ui_save_page_image`（上传/粘贴替换截图）、`ui_page_task`（单页复刻 / 修改，带设计稿 + 分析 + 规范，支持停止；原型来源不写 MCP）、`prototype_to_ui`（读 `prototype/index.html` → 写 analysis + 带 `route`/`target` 的 pages.json → 重绘设计稿，失败回滚旧产物）、`ui_redesign`（全量或单页重绘设计稿）、`ui_save_credentials`（蓝湖/CoDesign Cookie 与 Figma 模式，只写本机配置）、`ui_analyze`（写临时 MCP 配置 → 调 Claude 用 `run_chat_collect_mcp` 经对应平台 MCP 读设计 → 写 analysis → 删 MCP 配置）、`ui_replicate`（注入项目规范与技术栈，按设计稿写源码 → 写 replica）。单页状态存在 `.forge/ui/page-status.json`，预览图存 `.forge/ui/pages/`，重绘稿与切图存 `.forge/ui/designs/`（都跟着 `.forge/` 被 git 忽略）。`ui_design.rs` 统一定义三种设计平台的 MCP 配置、原型来源分析、设计稿重绘与复刻/单页提示词，以及图标切图内联，均为 `async` + `spawn_blocking`。
- 配置、对话历史与日志：配置存应用配置目录 `forge-config.json`；对话历史存各项目 `.forge/chat/history.jsonl`；日志同时写入内存环（上限 500 条）、应用日志目录与项目 `.forge/logs/`（按项目过滤、最新在前、永久保留）。
- 权限：Claude 以 `acceptEdits` 模式运行，可自动写文件；如需更严格可在 `claude_runner.rs` 调整 `permission-mode`。

## 已验证

- `cargo build` 通过；`cargo test --lib` **358 个单元测试全过**（另 5 个 ignored e2e，含 `blender_tool::tests::live_claude_spec_and_blender_render` 真实 Claude 场景方案 + Blender 渲染链路）（覆盖原型来源扫描与三重验收、原型历史版本存档与恢复、UI 三平台 MCP、设计稿重绘校验与图标切图解析、生成器与导入识别、TAPD、画布 schema 迁移与导出、凭证体检与 `mcp_probe` 握手、会话恢复、前端预览 dev server 地址解析、更新版本比较、忙状态登记、按 `kind|project` 的任务 pid 隔离、内置技能安装与提示词约定、对话历史读写与截图还原、项目级日志过滤与倒序、详情页不进 tab 与自动逻辑标签、多状态 UI 提示词、项目验收与分类型质量清单、需求 / 验收卡、小游戏素材导入 / 清单 / 资源校验、角色与动作设计卡模板 / 提示词注入、工具库短视频链接提取 / 平台识别 / 抖音 `/playwm` → `/play` 解析 / Redfox 响应 / yt-dlp 解析 / 公网地址校验 / 文件名去重 / 导出历史扫描 / 解析详情清单往返 / Markdown 视频拆解生成 / 本地旧文件补录解析 / 视频拆解报告章节与分析依据 / 关键帧与转写提示词注入防护 / 报告缓存标记 / 缩略图越界拒绝 / 话题标签提取 / Blender 3D 预设 / JSON 场景方案提取与规范化 / Y-up 到 Blender 坐标转换 / 确定性 bpy 建模脚本生成与 Python 语法编译校验 / 提示词防护 / 作品目录不覆盖等）。B站与抖音真实解析 e2e 实测可拿到直链（`cargo test --lib video_tool::tests::bilibili_parse_e2e -- --ignored`、`...::douyin_parse_e2e -- --ignored`），抖音直链实测可完整下载 MP4。
- 项目验收 / 需求验收卡在真实浏览器里验证（桩掉 Tauri IPC）：代码页「验收」弹窗自动运行并显示通过项，切换到问题报告后显示未通过、待修复问题与「自动修复（Claude）」按钮，点击后流式展示修复进度并刷新为通过；非小游戏项目顶部有「需求/验收」页签，可加载预填内容、左右分屏编辑与实时预览（验收清单复选框可渲染）、按钮等高、编辑保存并回显「已保存」。Rust 单测覆盖小游戏拒绝构建验收、小程序 / uni-app / 移动端视口检查、验收修复提示词约束与质量清单按类型注入、需求卡生成 / 读写 / 长度与空内容拦截。
- 侧栏职责与项目分类在真实浏览器里验证（桩掉 Tauri IPC）：新建 / 导入按钮同行且宽度比 3:2；页脚工具库在版本号上方，版本号 / 作者 / GitHub 地址正确显示并可打开；点击工具库后右侧主面板切换为工具箱版面（项目顶栏隐藏、网格排列的方形卡片、封面上方与工具名下方位置、一行多列、占位卡与返回按钮、描述完整不裁剪）；点击「短视频解析导出」卡片后不弹窗，直接展示工具应用页面（无目录选择控件，上下结构：上方导出历史列表列出扫描到的已有文件、下方解析窗口默认置底；使用方式为 tooltip；列表缩略图懒加载首帧；列表区域可独立滚动），可粘贴分享文案点「解析链接」自动解析并导出到默认目录（不再需要手动点导出，窗口只显示进度，完成后历史列表自动刷新、高亮本次导出记录并弹出通知）且可打开文件、每条历史右侧有「打开」与「解析 / 解析报告」两个按钮、未解析文件点「解析」进入解析过程视图展示阶段进度，可同时解析多条且正在解析的按钮显示 loading、点击可查看各自解析过程、返回历史后后台继续解析并在完成后弹通知，生成含「视频讲了什么 / 技术点与手法」等五节的视频拆解报告（渲染美化 Markdown，标题 / 引用摘要 / 分节 / 链接外跳）、生成后按钮变为「解析报告」且再次点击直接读取缓存报告、报告操作栏在「打开文件」右侧有「复制路径」按钮（复制报告文件路径）、工具页左右间距 24px 且内容撑满主面板、保存解析服务 Key 后状态变为「已配置」且输入不回显、解析失败时显示可读错误，点「返回工具库」回到工具箱首页再点「返回项目」回到项目面板；第二个工具「Blender 3D 渲染」卡片可进入工具页，展示 Blender / Cycles / Claude 环境状态、作品记录缩略图与预览、示例与画幅/画质/模式切换、左右等分的作品记录 / 运行过程（时间戳 + 当前步骤高亮、日志自动滚动到最新、右侧可收起为窄条并重新展开）、生成完成后自动预览、失败时保留运行过程并展示可读提示；解析窗口「本地方案」文案与输入框单层边框完整显示；多类型项目按 PC Web / 移动端 App / 微信小程序 / uni-app / 小游戏分组，收起 / 展开、分类独立置顶（置顶区在前）、置顶区与非置顶区拖拽排序均可生效，刷新后 localStorage 偏好保留。
- 原型详情页 / 自动逻辑标签 / 多状态 UI 单测与桩浏览器验证：详情页从导航过滤并带返回入口、自动标签解析与按页合并保留人工标签、UI 页面 state / basePage 解析与多状态提示词、UI 画廊卡片与标题栏显示状态标签、自动标签显示「自动提炼」样式。
- Gitee 镜像更新：`gitee_mirror.mjs` 离线 dry-run 生成清单校验通过（GitHub 标准地址 + `forge_gitee` 映射）；Rust 单测覆盖 Gitee 线路替换平台地址、老版本缺镜像明确报错、清单 raw 地址分支；浏览器桩验证更新弹窗包含 Gitee 线路选项；上传超时按文件大小给预算（4 KB/s 下限）、4 路并发与旧版本清单保护已写入脚本（GitHub Actions 到 Gitee 实测约 17 KB/s，240 秒超时必然失败）。
- 小游戏引擎 / 方向 / 选型硬门禁在真实浏览器里验证（桩掉 Tauri IPC）：引擎选项 9 个（6 可用 + Cocos / Unity / Talos Engine 置灰待开发，点击只弹「待开发」提示且不改变选择）；Godot / LayaAir 提示文案正确；方向选择标注「横屏（16:9）/ 竖屏（9:16）」并显示逻辑画布尺寸；提交 `plan_architecture` 与 `generate_project` 时带上所选 `kind / frontend / orientation`（描述故意与选型冲突也不影响）；导入弹窗能回显并修改识别出的方向并随导入提交
- 小游戏专属流程单测与桩浏览器验证：新建小游戏自动写入 `.forge/game-design.md` 设计卡（含核心循环 / 操作 / 胜负 / 角色与动作 / 资源 / 验收清单与方向尺寸），`game_design_read` / `game_design_save` 往返、空内容拦截、非小游戏项目拒绝读写且不注入提示词；六种可用引擎起手代码均含开始 / 玩法 / 胜负 / 重开完整循环；浏览器验证小游戏页签为「对话 / 玩法 / 玩法原型 / 界面/HUD / 代码 / 缺陷 / 日志」，玩法页可加载并保存设计卡，非小游戏项目不出现「玩法」页签
- 小游戏「素材 / 动画」单测与桩浏览器验证：后端覆盖非小游戏拒绝、空目录状态、导入复制并保存元数据、同名不同内容另存为带编号文件不覆盖 / 相同内容跳过 / 非法扩展名拒绝、图片头尺寸与帧规格整除 / fps 范围 / `.atlas` 页图 / `.glb` glTF 2 头 / `.gltf` 本地 URI 与远程链接拒绝 / 清单缺失文件 / 损坏清单警告，以及角色与动作模板段和素材提示词只注入小游戏；浏览器验证小游戏顶栏「素材/动画」打开面板，显示引擎 / 素材目录 / 前缀、工具条与扫描结果、校验问题与提醒横幅、导入本机文件弹出选择框并提示另存说明、帧宽帧高仅填一个时前端拦截不提交、填写角色 / 动作 / 帧规格 / fps / 说明并保存后回显且对应校验问题消失、刷新与 Esc 关闭；非小游戏项目没有该入口
- Godot / LayaAir 脚手架有单测覆盖（文件清单、视口 / 分辨率 / 场景尺寸、横竖屏切换、待开发引擎拒绝、硬门禁文案）；LayaAir 3 工程用官方 `layaair build web` 实际构建成功，并在浏览器中运行验证无报错、方向分辨率生效、键盘可操控
- Tauri 应用窗口正常启动；不再有「选择产物文件夹」的初始化页，没有项目时直接进主界面
- 新建/导入界面在真实浏览器里验证（桩掉 Tauri IPC，26 项断言全过）：类型/前端/UI 的联动约束（移动端只给 Vant / NutUI / Ant Design Mobile、小程序与 uni-app 固定形态）、后端选「无」时数据库提示消失、目录提示跟随项目名、生成参数带 `dir + kind + ui`；导入弹窗展示识别结果与 5 条依据、类型可手改、导入参数带 `path + kind`；弹窗改为头尾固定、内容区滚动后，按钮在 860px 高窗口里仍可直接点
- 新建项目「一句话描述」流程在真实浏览器里验证（13 项断言全过）：原型页面改为单个描述输入框（带示例占位与提示）、空描述被拦住且弹窗不关、生成前先调 `plan_architecture`（入参含项目名/类型/UI/描述）再调 `generate_project`、arch 原样传回、description 取一句话、成功提示带页数与「Claude 规划」来源
- UI 设计稿 Tab 在真实浏览器里验证（桩掉 Tauri IPC）：三平台卡片（蓝湖 / CoDesign / Figma）正确渲染并可选中；选 Figma 后出现地址输入与「远程 / 桌面」模式切换；填地址点「分析设计稿」后按钮进入「分析中…」态，完成后进入工作区（已分析徽标 + 平台标签 + 分析文档正文）；点「⚡ 一键复刻」后徽标变「已复刻」；「重新上传」回到平台选择面板
- 原型导入 / 预览在真实浏览器里验证（桩掉 Tauri IPC）：已导入时原型 Tab 直接内嵌展示成品 HTML（改用 `data:` URL 承载，hash 路由不再把文档导航成 `about:blank`，标题与正文渲染正确）；手绘编辑器入口已整体移除（预览工具栏与导入面板均无「手绘编辑器 / 手绘链接」）；「本地文件」下可切换「单个文件 / 整个文件夹」，选文件夹时 dialog 以 `directory:true` 打开，传给后端的 `source.kind=dir`、path 正确；「重新上传原型」回到导入面板（本地文件 / 原型地址）；「原型地址」输入 URL 点解析后进入进度态，思考过程**默认展开**、工具标签与正文实时流式渲染；解析完成回到预览（10 项断言全过）
- 原型「按 UI 规范生成代码」在真实浏览器里验证（桩掉 Tauri IPC，10 项断言全过）：预览工具栏出现「⚡ 按 UI 规范生成代码」；点击进入复刻视图，说明文案明确「不是 1:1 还原原型视觉」并以项目 UI 规范为准；进度面板流式展示，完成后回到预览并出现「已按 UI 规范生成代码」徽标
- 对话码字机在真实浏览器里验证（Playwright 桩流式事件）：流式过程中思考与正文逐字增长、消息区保持贴底、发送按钮处于忙碌态；结束后思考块自动收起、正文完整、滚动仍在底部（5 项断言全过）
- 对话粘贴截图在真实浏览器里验证：构造 `ClipboardEvent` 后输入框上方出现缩略图；只发图不写字也能发送；发给后端的提示词包含 `.forge/paste/` 路径；用户消息气泡显示截图（4 项断言全过）
- 原型历史版本在真实浏览器里验证：预览工具栏出现版本下拉；切到旧版后出现「恢复此版本」且 iframe 显示存档内容；切回「当前版本」按钮隐藏
- UI「查看页面」在真实浏览器里验证：复刻完成后出现按钮，打开 VSCode 风格内嵌窗口（标题栏 / 页签 / 地址栏 / 状态栏 + iframe），关闭窗口后服务停止
- UI 页面画廊与单页修改在真实浏览器里验证（桩掉 Tauri IPC）：4 张页面卡片正确渲染，有图页显示缩略图、无图页显示上传兜底；点第二页后右侧切到「分类」并自动挂上该页；输入「把分类页改成两列」后「修改」按钮可用，调用 `ui_page_task(index=1, mode=modify)` 且指令原样带上；完成后页面卡片状态变「已修改」；全量复刻与停止按钮保持可用
- 原型转 UI 同样有桩验证：点「原型转 UI」后页面画廊变成 2 个页面；第一页已有重绘设计稿，右侧与缩略图用 `data:text/html` 渲染设计稿并带「UI」徽标、内联 SVG 切图；第二页没有设计稿，回落到原型 iframe 并按 `target` 注入点击脚本切页。转换后设计稿页数、重绘提示与单页复刻入口都正确
- 项目重命名 + 中文右键菜单在真实浏览器里验证（桩掉 Tauri IPC）：项目项右键弹出中文菜单（重命名 / 在访达中打开目录 / 切换到该项目），菜单不含英文项；点重命名弹出弹窗并预填当前名，保存后左侧列表即时显示新名，且只改显示名不改目录
- 对话页输入区在真实浏览器里验证（桩掉 Tauri IPC）：四个预设按钮（生成原型 / 改前端 / 改后端 / 分析项目）齐全，点「改前端 / 改后端 / 分析项目」把对应指令模板填进输入框；上方的「项目路径」chip 已移除；输入框初始 `rows=3`（加高）
- 日志页在真实浏览器里验证：标题带当前项目名，日志行按时间**倒序**（最新在第一条），「清空」弹确认框且只清当前项目；桩内断言最新一条时间与标题均正确
- 对话历史持久化在真实浏览器里验证：桩返回历史消息后，切项目 / 重开应用能从 `chat_history_load` 恢复正文、工具标签与（默认收起的）思考过程；截图从 `.forge/paste/` 还原为缩略图
- 对话停止、消息时间与提问分组在真实浏览器里验证（桩掉 Tauri IPC）：对话进行中发送按钮切到「■ 停止」并调 `stop_task(project, "chat")`；消息气泡显示 `MM-DD HH:MM`；右侧提问记录按 `YYYY-MM-DD` 分组、每条左问题右时间、默认全部展开、点日期标题只收起该组；原型 / UI 进度面板也带「■ 停止」并分别传 `prototype` / `ui`
- 内置技能端到端验证：新建与导入都会把 `grilling` / `find-skills` 落盘到 `.claude/skills/` 且不覆盖已有；真实 headless Claude 在新允许列表下能读到技能并回复 `LOADED=grilling`，`permission_denials` 为空；一次性任务提示词里带「技能使用约定」，要求先 find-skills 搜索、再替用户挑一个直接采用
- 跨项目切换不打断长任务在真实浏览器里验证（桩掉 Tauri IPC，15 项断言全过，A/B 两个项目）：UI 分析进行中切到 B，A 页进度不串到 B、后台继续 emit 的进度仍写回 A、完成后结果只落 A 不污染 B、切回 A 看到分析文档；原型解析进行中切到 B，同样不串进度、结果只落 A、切回 A 显示 iframe 预览。 analys/import 的 channel 均捕获发起项目与状态对象，重渲染前校验 `S.active.path` 与当前 tab
- 导入「深度识别 + 规范」流程在真实浏览器里验证（11 项断言全过）：弹窗出现「Claude 深度识别」按钮与项目规范清单（含大文件「对话时要求先读」与小文件「全文随对话注入」的区分、技能数）、点按钮调 `analyze_project` 并把 Claude 改判合并进识别依据、导入调用带上 `kind + ai` 结论、聊天页顶部出现「📑 项目规范」徽标
- 真实 Claude 端到端：对「电商后台」一句话规划出 6 页（首页/数据看板/商品列表/商品编辑/订单列表/订单详情，每页 5 个区块）；对一个真实的企业级仓库深度识别出 React+TS 前端（代码沉在业务命名的子目录里，用了自研私有组件库）+ Spring Cloud 微服务后端 + MySQL，summary 与 4 条依据全部解析合并成功
- 生成器产物人工核对（`FORGE_GEN_DUMP` 一次性 dump 四类项目）：`demo-mobile` 有 `frontend/vite + vant + 锁视口 index.html` 与 `backend/pom.xml + mysql 的 application.yml`，`demo-miniprogram` 为 `miniprogram/` 原生结构（app.json / project.config.json / pages/*.wxml），`demo-uniapp` 为 `uniapp/`（pages.json / manifest.json / pages/*.vue），元数据与 README 一致；移动端 `prototype/index.html` 在浏览器里实测画板 390×844、状态栏/标题栏/主卡/列表/底部 tab 全部落在画板内
- Claude CLI 两轮会话续接端到端通过（`<session-id>` + `--resume`）
- 前端 `vite build` 构建通过
- 对话区布局（输入框贴底 / 消息滚动 / 右侧提问记录 / 折叠思考块）用真实样式表的静态样板在浏览器中截图验证
- 原型编辑器在真实浏览器里完成交互验证（桩掉 Tauri IPC）：添加元素 → 选中（8 控制点）→ 拖拽移动 → 控制点缩放 112×40→193×107 → `⌘Z` 撤销回退，每步都触发自动保存
- 组合/嵌套在真实浏览器里逐项验证：`Shift` 点选 → `⌘G` 组合 → 双击进入组合（面包屑变为「页面 › 组合」、坐标变为相对值）→ 拖动子元素 → `Esc` 退出 → 拖动组合整体移动（子孙同步）→ `⇧⌘G` 解组（位置不变）→ 空白处拖拽框选 3 个元素；再组合出两层嵌套，图层树层级正确
- 导出原型 HTML 在浏览器中打开验证：两页切换正常，线框含导航/标题/指标卡/数据列表，`<script>` 注入被转义、隐藏节点不导出；两层嵌套（组合 → 子组合 → 元素）渲染位置与编辑器一致
- 交互跳转在真实浏览器里两端都验证过：
  - 编辑器（桩掉 Tauri IPC）：选中按钮 → 交互下拉正确回显「详情」且列表排除当前页 → 预览模式下点按钮切到详情页 → 点「← 返回」回首页 → 点组合内子元素触发组合的跳转进入设置页 → `Esc` 退出预览
  - 导出的 `index.html`（`file://` 打开）：首页 → 点「去详情」切 frame-1 且页签高亮同步、返回按钮出现 → 点「← 返回」回 frame-0 → 点组合子元素进 frame-2 → `ArrowLeft` 再返回；可点元素 `cursor:pointer`，无 console 报错；1100px 窗口下画板整体缩放到 79% 不被裁切
- Flex 布局在真实浏览器里验证：
  - 编辑器（桩掉 Tauri IPC）：横/纵容器按固定 → 填充 → 拉伸三种规则排布，选择框贴合实测位置而非坐标；容器内拖动子元素只改顺序不改坐标；面板参数回显正确；切纵向后容器自动撑高、子元素不被压扁；切回自由布局后坐标回填、元素不塌到左上角
  - 导出的 `index.html`：`display:flex` / `flex-direction` / `gap` 生效，子元素实测宽度与容器内宽一致（交叉轴拉伸不再被写死的宽高盖掉），无错位与溢出
- 元素状态与覆盖层在真实浏览器里两端都验证过：
  - 编辑器（桩掉 Tauri IPC）：禁用节点带 `is-off`、无 `data-go`、`opacity=0.45`、`cursor:not-allowed`；选中按钮切到「悬停」档后画布颜色即刻按补丁渲染（`rgb(91,140,255) → rgb(122,162,255)`）；改补丁色块画布同步变为新色；进预览态后注入 `:hover` 规则、真实划过变色；页签上覆盖层带「弹窗」标签与虚线框
  - 覆盖层交互：点按钮浮层弹出（遮罩 + 浮层面板 + 提示文案「覆盖层「确认弹窗」已打开」）→ 点遮罩关闭 → 再弹出后按 `←` 只关浮层不换页 → 普通跳页走 `@back` 正常回退
  - 导出的 `index.html`（`file://` 打开）：覆盖层不占页签（只有 2 个页签）、浮层 `position:absolute z-index:30` 居中、底层页面仍可见、遮罩显示；禁用节点 `pointer-events:none` 点不动也不跳页；`:hover` 真实生效（白 → `rgb(122,162,255)`）；遮罩点击、`←` 键、浮层内 `@back` 三种方式都能关闭，无 console 报错

- TAPD 集成分三段独立验证：
  - **MCP 接线**：用无效令牌跑真实 `claude --mcp-config ... --allowedTools mcp__tapd`，`system/init` 里 `mcp_servers` 显示 `tapd: connected (dynamic)`、工具列表出现 99 个 `mcp__tapd__*`、工具调用被 `permission_decision: accept (source=config)` 放行，说明预授权规则生效、不会被非交互模式的权限拦截卡住
  - **网络与错误处理**：Rust 侧 reqwest（rustls）直连 `api.tapd.cn` 拿到真实 422，错误提示被翻译成「令牌无效或已过期，请到 TAPD 重新创建」而不是一坨 JSON
  - **界面**：桩掉 Tauri IPC 在真实浏览器验证三个分支——未配置令牌的引导页、已配置未选项目的项目选择、缺陷列表 + 点一键修复后控制台的思考块/工具调用/流式正文/提示行，结束后按钮与刷新恢复可用，无 console 报错
  - **项目选择列表滚动**：30 个项目时 `scrollHeight 1458 / clientHeight 795`，行高保持 42px 不被压扁，滚到底后第 30 项完整落在容器内且可点中；从设置页进入时可「取消」或 `Esc` 还原原项目且不发任何保存请求

- 设置页体检与一键安装（桩掉 Tauri IPC，真实浏览器）：
  - 桩内自编排 20 条断言全过：未装态显示「一键安装」与将执行的命令、TAPD 测试回显身份、蓝湖给「需留意」而非假通过、CoDesign 空 Cookie 判扫码模式、Figma 失败红框、测试按钮结束后复位、安装日志逐行流出、装完标题转「就绪」且安装按钮消失、凭证弹窗能测输入框里未保存的值、空输入在本地就被拦下不发请求
  - MCP 握手本身有 5 项单测（用 `sh` 假服务器）：正常握手、夹带日志噪声、初始化被拒不吞错误、只读不回 600ms 超时返回而不是卡死、程序不存在时提示装 Node.js
  - 发现并修掉一处只有跑起来才暴露的缺陷：`installCmd` 被前端读成 `install_cmd`，编译期无感，界面显示「将执行：undefined」

- 菜单 / 项目滑动 / 主题 / 随访滚动（桩掉 Tauri IPC，真实浏览器自编排 38 条断言全过）：
  - **项目列表**：12 个项目时置顶两项排在最前（后置顶的更前）、置顶显示 ★、未置顶无 ★；列表 `scrollHeight 718 > clientHeight 500` 可内部滚动，滚列表不动整页
  - **高亮**：选中行有渐变背景 + inset 描边 + 名字变色（实测 `linear-gradient(90deg, rgba(91,140,255,.34) …, rgba(91,140,255,.13) …)`）
  - **右滑置顶**：合成 pointer 事件右滑 → 行 `translateX(78px)` 且展开态类 `open`、置顶按钮落在行内；点击后调 `pin_project(pinned=false)`、★ 消失
  - **左滑移除**：左滑 → `translateX(-78px)`；点移除先弹确认框（文案含「磁盘上的项目文件不会被删除」、默认焦点在「取消」），确认后才调 `remove_project`，列表少一行
  - **右键菜单**：5 项（置顶 / 重命名 / 在访达中打开目录 / 切换到该项目 / 从列表移除（不删文件）），`Esc` 可关
  - **手势收尾**：在条目外松手（pointerup 落在 document）后再划过该行，`transform` 保持不变——不会残留 dragging 状态
  - **点击语义**：滑开的行点一下先合上（防误触），再点才切项目，`select_project` 只调用一次
  - **主题三档**：设置页三档按钮齐全；切浅色后 `data-theme=light` 且 `body` 背景 `rgb(244,246,250)`，切深色变回 `rgb(14,16,20)` 并写回配置，选「跟随系统」落到具体浅/深
  - **跟随滚动**：40 条消息时内容超出一屏；用户上滚后浮出「↓ 回到底部」，继续追加内容不会把视野拽回底部；点按钮后 `gap=0` 贴底且按钮隐藏
- 本轮七项需求在真实浏览器里桩验证（桩掉 Tauri IPC，27 项断言全过）：
  - **耗时徽标**：项目行下方按 `proto_duration_ms` / `ui_duration_ms` 渲染 `⏱ 原型 43 秒` / `⏱ UI 1 分 36 秒`，两者都有时并排、都没有时不占行高（实测 `fmtDuration` 对 42.5s 进位成「43 秒」）
  - **页签转圈**：对话进行中「对话」页签右上角出现旋转圆环（实测宽高 8.98×8.98px，`animation-name: tabspin`），任务结束即消；切到「原型」页签时「对话」页签照样转（忙碌由业务状态推导，不跟当前页签）
  - **技术栈**：后端选项含 PHP；PC 类型 UI 给 `Tailwind / Ant Design / Element Plus / 无`，移动端给 `Vant / Ant Design Mobile / NutUI / 无`（同屏不出现桌面库）
  - **UI 锁框架**：选 Element Plus 后框架自动切 Vue 并锁住，选 Vant 同样切 Vue，`#uiHint` 给出「组件库要求 Vue」的说明
  - **退出清单**：`busy_state` 返回两项在跑任务时，确认弹窗逐条列出类型 / 项目名 / 已跑时长，文案说明「退出会中止这些任务并结束进行中的解析与对话」，默认焦点落在「取消」，点确认才调 `quit_app`
  - **圆角不吃色**：滑开时露出的置顶 / 移除按钮默认 `opacity:0; pointer-events:none`，只有 `.open` / `.swiping` 才显形——卡片四个圆角不再透出红蓝像素
- PHP 脚手架产物人工核对：`backend/` 下为 `composer.json` + `public/index.php`（CORS / OPTIONS / 路由 / 405 / 异常兜底）+ `app/{bootstrap,Response,Database,routes}.php` + `.env.example` + `README.md`，`DATABASE_URL` 按选型在 `mysql:` 与 `pgsql:` 之间切换
- v2.33.115 工具命令参数契约：`tests/tool-contract.test.js` 直接 import `src/tool-contract.js` 校验缺 input / 空 input / 畸形 input 均在本地拦截且不发起 invoke；Rust `cargo test --lib` 含 8 个 `tool_contract` 单测通过；`scripts/ui_smoke.py` 补齐结构化作响应 `args.input`、错误横幅与「复制诊断」断言

## 后续可扩展

优先级与时序依据见 [`docs/prototype-benchmark.md`](docs/prototype-benchmark.md)（与 Figma / Axure RP 11 / Penpot 的能力对标，含「明确不做」清单）。

- 页面切换动画 / 过渡效果可配置
- 多模型切换 / Claude 之外的内核
- 项目模板市场

## 隐私与数据

- **项目代码只在你本机**：Forge 不上传项目内容到任何服务器，也没有账号体系。
- **令牌 / Cookie 只写本机配置**：存在应用配置目录的 `forge-config.json`，不进你的项目目录。项目内用到的临时配置（如 MCP 的令牌）落在 `.forge/`，跑完即删；导入或新建项目时会确保 `.forge/` 在 `.gitignore` 里，避免被误提交。
- **外部请求只有三类**：调本机 `claude` CLI、访问 TAPD / 蓝湖 / CoDesign / Figma 的官方接口（用你填的凭证），以及「检查更新」读一次 GitHub Releases。
- 发现安全问题请按 [SECURITY.md](SECURITY.md) 的方式反馈。

## 许可证

[MIT](LICENSE) · 仓库 <https://github.com/ysanyu/forge-ai-workbench>
