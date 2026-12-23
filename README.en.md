# Forge · AI Project Workbench

[简体中文](README.md) · English

[![Release](https://img.shields.io/github/v/release/ysanyu/forge-ai-workbench?label=release)](https://github.com/ysanyu/forge-ai-workbench/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows-555)](https://github.com/ysanyu/forge-ai-workbench/releases/latest)

A Tauri 2 desktop app that keeps one project's whole loop in a single window:
create (or import) a project → scaffold it (prototype, UI spec, front and back end) →
keep developing it by **talking to Claude** → review everything in one log.

The Claude Code CLI is the engine. Forge is the harness around it: project addressing,
file-system access, prototypes, design hand-off, bug fixing, and the guard rails that keep
a long-running model call from wasting your tokens or leaving you a blank page.

> **Projects are not stored in one shared output folder.** You pick the folder on create,
> or point at an existing repo on import. Forge keeps a registry of absolute paths and
> works on projects wherever they already live.

## Download

Grab the installer for your platform from [Releases](https://github.com/ysanyu/forge-ai-workbench/releases/latest):

| Platform | Installer | Notes |
| --- | --- | --- |
| macOS (Apple Silicon) | `Forge_<version>_aarch64.dmg` | Open the dmg, drag Forge into Applications |
| macOS (Intel) | `Forge_<version>_x64.dmg` | Same |
| Windows | `Forge_<version>_x64-setup.exe` | Installer wizard, no admin rights needed |

Direct download for the current release **v2.33.152** ([旧版 v2.33.151](https://github.com/ysanyu/forge-ai-workbench/releases/tag/v2.33.151)):

| Platform | Direct download |
| --- | --- |
| macOS (Apple Silicon) | [Forge_2.33.152_aarch64.dmg](https://github.com/ysanyu/forge-ai-workbench/releases/download/v2.33.152/Forge_2.33.152_aarch64.dmg) |
| macOS (Intel) | [Forge_2.33.152_x64.dmg](https://github.com/ysanyu/forge-ai-workbench/releases/download/v2.33.152/Forge_2.33.152_x64.dmg) |
| Windows (installer wizard) | [Forge_2.33.152_x64-setup.exe](https://github.com/ysanyu/forge-ai-workbench/releases/download/v2.33.152/Forge_2.33.152_x64-setup.exe) |
| Windows (MSI) | [Forge_2.33.152_x64_en-US.msi](https://github.com/ysanyu/forge-ai-workbench/releases/download/v2.33.152/Forge_2.33.152_x64_en-US.msi) |

> New in v1.0.5: in-app update ("Update now" downloads, installs and restarts); UI replication
> can be limited to selected pages/artboards.
> New in v1.0.4: checks GitHub Releases on launch and offers the download (a version can be
> skipped); the prototype preview has an inline prompt to edit the prototype, with changes
> confined to the `prototype` folder; UI replication output is a typewriter view with syntax
> highlighting and two independently scrolling panes.
> Fixed in v1.0.3: Axure / Axhub prototype URLs are no longer mistaken for their player shell;
> real pages and copy are fetched and reconstructed.
> Fixed in v1.0.2: a newly created / imported project without a TAPD binding no longer shows
> bugs from the previously bound project.
> Fixed in v1.0.1: Claude CLI / Node / npm / npx were falsely reported as "not installed"
> when launched from a DMG or Finder; also adds a first-run setup banner and a Chinese
> installation guide background for the macOS DMG.

v1.0.0 installers (older):

| Platform | Download |
| --- | --- |
| macOS (Apple Silicon) | [Forge_1.0.0_aarch64.dmg](https://github.com/ysanyu/forge-ai-workbench/releases/download/v1.0.0/Forge_1.0.0_aarch64.dmg) |
| macOS (Intel) | [Forge_1.0.0_x64.dmg](https://github.com/ysanyu/forge-ai-workbench/releases/download/v1.0.0/Forge_1.0.0_x64.dmg) |
| Windows (installer wizard) | [Forge_1.0.0_x64-setup.exe](https://github.com/ysanyu/forge-ai-workbench/releases/download/v1.0.0/Forge_1.0.0_x64-setup.exe) |

All installers are built by [GitHub Actions](.github/workflows/release.yml): pushing a `v*` tag
triggers a release with the bundles uploaded automatically. You can also build from source below.

The builds are **not code-signed** (no Apple Developer certificate for a personal project),
so the first launch gets blocked once:

- macOS: right-click the app → **Open** → **Open** again; or System Settings → Privacy & Security → **Open Anyway**
- Windows: SmartScreen → **More info** → **Run anyway**

Versions follow [Semantic Versioning](https://semver.org/); every release is recorded in
[CHANGELOG.md](CHANGELOG.md).

## Requirements

- macOS (verified on Apple Silicon) or Windows
- For the installer: nothing else, **except the Claude Code CLI installed and logged in**
- For building from source: Node.js 18+, npm, and a Rust toolchain
- Claude Code CLI: `which claude` works and `claude -p "hi"` returns something. If it is
  missing, the app's settings screen has a one-click installer.

## Build from source

```bash
git clone https://github.com/ysanyu/forge-ai-workbench.git
cd forge-ai-workbench
npm install
npx tauri dev          # dev mode
# or package:
npx tauri build        # .app + .dmg on macOS, .msi + setup.exe on Windows
```

### Versioning

The version lives in three files and they **must agree** — `package.json`,
`src-tauri/tauri.conf.json`, and `src-tauri/Cargo.toml`. The "About" dialog and the update
check both read the bundle metadata, so drift shows up as "installed the new build but it
still says the old version".

```bash
npm run ver                 # show current version + check all three agree
npm run ver patch           # 1.0.0 -> 1.0.1 (also inserts a CHANGELOG section)
npm run ver minor           # 1.0.0 -> 1.1.0
npm run ver 1.2.0           # explicit version
npm run ver:check           # verify only; exits 1 on drift (for CI / pre-release)
```

The script also inserts an empty CHANGELOG section — fill in the "added / fixed" items,
the Release body is built from it. See "Updates" below for the release flow.

## Updates

Two paths, the first one preferred:

1. **In-app update**: on launch Forge checks GitHub Releases quietly. When a newer build
   exists it shows current → latest, the publish date and the release notes. "Update now"
   fetches the update manifest from `api.github.com` (not `github.com`, so it works on
   networks where github.com is unreachable), then downloads, verifies the signature,
   replaces the app and restarts — the dialog shows bytes downloaded and a progress bar.
   Timeouts and missing packages are reported with a reason, and the download page stays
   available. "Skip this version" mutes that version.
2. **Manual download**: grab the installer for your platform from
   [Releases](https://github.com/ysanyu/forge-ai-workbench/releases/latest).

All three entry points share one implementation: the launch-time check, the button in the
settings footer, and the menu item "Forge → Check for Updates…".

### Update signing key (prerequisite for releasing)

Update packages must be signed. Lose the private key and you can never publish an update
again — users would have to reinstall manually. So it lives only in GitHub Secrets, never
in the repo.

One-time setup:

```bash
npx tauri signer generate -w ~/.tauri/forge-updater.key   # generate the keypair
cat ~/.tauri/forge-updater.key.pub                        # public key → tauri.conf.json plugins.updater.pubkey
```

Then paste the **entire** private key file into `Settings → Secrets and variables → Actions`:

| Secret | Value |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | full private key, including the BEGIN / END lines |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | password chosen at generation; leave empty if none |

Local builds need the key too, otherwise `createUpdaterArtifacts` fails at the signing step:

```bash
TAURI_SIGNING_PRIVATE_KEY="$HOME/.tauri/forge-updater.key" npm run tauri build
```

Release flow: `npm run ver <target>` → fill in CHANGELOG → `node scripts/readme_release.mjs <target>`
→ commit → `git tag v<version> && git push origin v<version>`. CI builds dmg / msi / exe /
`.app.tar.gz` / `.sig` / `latest.json` and attaches them to the Release; `latest.json` is what
the in-app updater reads.

### Gitee mirror for faster downloads (optional, recommended in China)

Forge reads `latest.json` from a Gitee mirror repository first and offers a **Gitee mirror**
download channel in the update dialog. Packages are still verified by the updater signature.

One-time setup:

1. Create a public repository on Gitee (default branch `master` or `main`), named
   `ysanyu/forge-ai-workbench` by default. If you use another name, update `UPDATE_GITEE_REPO`
   in `src-tauri/src/update.rs`.
2. Create a Gitee personal access token with the `projects` scope.
3. Add to GitHub `Settings → Secrets and variables → Actions`: secret `GITEE_TOKEN`, and optionally
   variable `GITEE_REPO` (`owner/repo`, defaults to `ysanyu/forge-ai-workbench`).

On each tag, the `gitee_mirror` CI job creates/updates the Gitee release, uploads installers, and
writes a mirror `latest.json` with a `forge_gitee` URL map via `scripts/gitee_mirror.mjs`. If the
token is not configured the job is skipped and GitHub Releases keep working.

> Only builds from **1.0.5** onward ship the updater; 1.0.4 and earlier need one manual install.

## What it does

- **Create a project** — type (desktop / mobile / mini program / uni-app / minigame) decides the
  scaffold and canvas size; front end React or Vue; UI kit offered per type
  (Tailwind / Ant Design / Element Plus on desktop, Vant / Ant Design Mobile / NutUI on mobile)
  and picking a component library locks the framework; back end Express / FastAPI /
  Spring Boot / PHP with MySQL or PostgreSQL. A one-sentence "prototype description" can be
  planned into pages by the model before generating. The selected type (and for minigames the
  engine + landscape 16:9 / portrait 9:16 orientation) is a hard gate enforced in every prompt,
  so a conflicting description (e.g. desktop selected, "mini program" written) cannot change it.
- **Minigame engines** — Phaser 3, PixiJS, Three.js, native Canvas, Godot 4 and LayaAir 3 are
  code-first / CLI-first and fully AI-editable; Cocos Creator, Unity and Talos Engine (currently
  Windows 10/11 only and invite-only) are shown greyed out as "coming soon" and rejected by the
  backend. Minigames persist their chosen orientation (960×540 landscape or 540×960 portrait),
  detect it on import for Godot / LayaAir project, and have one-click run plans
  (`godot --path frontend`, `layaair run -p .`).
- **Minigame-only flow** — minigame projects get a dedicated top tab set
  (Chat / Game design / Gameplay prototype / UI & HUD / Code / Bugs / Logs). The Game design tab
  edits `.forge/game-design.md` in a split view (Markdown editor on the left, highlighted live
  preview on the right with synced scrolling; core loop, controls, win/lose, screens, **characters &
  animations** (roles, action states, sprite-sheet frame specs, skeletal / model specs, fallback),
  asset rules, acceptance checklist), which is scaffolded on creation and injected into chat,
  prototype and code prompts.
- **Minigame assets / animations** — a minigame-only **素材/动画** button in the top bar opens a
  panel backed by `.forge/game-assets.json` (inside the git-ignored `.forge/`): scans the asset
  folder, imports selected local files from an extension whitelist (images, sprite sheets, atlases,
  skeletons, GLB / GLTF, audio, fonts, JSON), and records each file's kind, role, action / clip
  name, frame width / height, fps and note. Imports never overwrite a same-name file with different
  content (saves a numbered copy instead), skip identical duplicates, and never delete user files
  (limits: 50 MB per file, 40 files / 200 MB per import). Validation reads image headers for
  dimensions, checks sprite frame pairing / divisibility and fps range, `.atlas` page images,
  `.json` parsing, `.gltf` local-only URIs, `.glb` glTF 2 headers and missing manifest files, and
  surfaces errors / warnings in the panel. The asset manifest and issues are injected into
  minigame chat / gameplay-prototype / acceptance prompts only, with engine-specific loading rules
  and a code-drawn placeholder fallback that must never leave a blank screen.
  Starters for all six engines are a complete playable loop (start → play → score/lives → win or
  lose → restart) instead of a lone movable dot. Other project types keep their tabs and prompts
  unchanged.
- **Product spec card, quality checklists and project verification (non-minigame)** — new
  non-minigame projects get `.forge/product-spec.md` (goal, roles, flows, rules, acceptance
  checklist), editable from the dedicated **需求/验收** tab (same split editor / live preview layout
  as the minigame Game design tab; non-minigame projects only) and injected
  into chat, prototype, UI and verification prompts. Type-specific quality checklists (desktop,
  mobile H5, WeChat mini program, uni-app, Node / FastAPI / Spring Boot / PHP back end) are
  injected into prompts, while minigames keep using the game design card. The **验收** button in
  the Code tab runs deterministic checks (web front end structure, viewport lock on mobile,
  dependency install + `npm run build`, mini program `app.json` / pages / `tabBar` / JSON & JS
  checks & forbidden browser APIs and HTML tags, uni-app pages / manifest / entry files, back
  end entry / dependencies / syntax, `.gitignore` covering `.forge/`) and saves the report to
  `.forge/verify/latest.json`; on failure **自动修复（Claude）** fixes the listed issues in up to
  two rounds (re-verifying each round, stoppable), then reloads the code view.
- **Import an existing project** — shallow full scan detects type, framework, UI library,
  back end and database, each conclusion with evidence; optional model-based deep scan can
  overturn the heuristics. Imports never touch your code.
- **Develop by conversation** — streamed answer and collapsible reasoning, tool calls made
  visible, session persistence with auto-recovery when a session is gone, project
  conventions injected automatically, timestamped messages, a question index grouped by
  `YYYY-MM-DD` (all dates expanded, collapse one with a click), follow-scroll that stops when
  you scroll up. **The send button turns into ■ Stop while a reply streams**, ending only that
  task's CLI process, scoped by kind and project. **Chat history is saved per project** in
  `.forge/chat/history.jsonl` and restored on switch / restart; a reply always lands in the
  project it was started from.
- **Built-in skills in every project** — `grilling`, `find-skills` and
  `project-memory-system` are installed into `.claude/skills/` for new, imported and existing
  projects (never overwriting your own). Every chat and one-shot task has them on: `find-skills`
  searches for a suitable approach and **picks the best one instead of listing options**;
  `grilling` asks round by round with recommended answers when key decisions are open.
- **Logs follow the project** — each entry is written to the app log dir *and* to the
  project's `.forge/logs/`, shown newest-first, never auto-pruned, and filtered to the active
  project so one project's logs can't leak into another.
- **Prototypes** — import a file, a folder, or a URL; it becomes a single self-contained
  `prototype/index.html` you can preview inline. Generation is **verified** (placeholder
  markers, visible text length, closing `</html>`) and repaired automatically; a blank page
  is reported as an error instead of being shown as success. Can also be turned into real
  source code following the project's UI conventions. Import / repair can be stopped at any
  time from the progress panel. One-sentence project briefs produce a page/block plan and a
  Claude-written first-pass skeleton instead of a fixed template; the skeleton is decomposed
  into **1..N page tasks** that run one by one — each finished page refreshes the preview
  immediately, and the task list collapses when all pages are done. Prototype clues show
  **Done / Running / Queued**, edits submitted during a run are queued and executed in order,
  and live thinking/tool output stays in the overlay to the left of the preview. Tags and notes
  are **page-scoped** (each page shows only its own), the preview switches to the page being
  generated, and tags snap to / stay bound to preview elements with a highlight while dragging;
  right-clicking an element offers tag or note, while blank areas only offer notes.
- **UI design hand-off** — Lanhu / CoDesign / Figma over MCP: analyze a design, then
  replicate it into project source. Analysis produces a **page gallery** with one preview image
  and a per-page status (todo / done / modified); selecting a page opens a large preview and a
  bottom composer that carries that image by default, with **Replicate this page** and
  **Modify** (the instruction is scoped to that page's files). Full / selected-scope replication
  is still there, image-less pages accept an uploaded or pasted screenshot, and every task can
  be stopped. An existing prototype can feed the same gallery: **Generate UI pages** on the
  Prototype tab (or **Prototype → UI** on the UI tab) indexes `prototype/index.html` by page,
  hash route or page-switch selector, then **redraws each page into a standalone design page**
  under `.forge/ui/designs/<page>.html` instead of embedding the prototype. The gallery and
  large preview show the redrawn page (badge "UI") and fall back to the prototype iframe only
  when a design page is missing. The prompts follow the project's UI library conventions plus
  big-company specs (Ant Design / Element Plus / Vant / NutUI / Material 3 / Apple HIG,
  concrete tokens for common libraries, 4/8pt spacing, design tokens, interaction states,
  WCAG AA, 44px targets) and use mature free icon sets such as iconfont, Lucide, Heroicons
  and Material Symbols. Iconify icons are downloaded as SVG into
  `.forge/ui/designs/assets/icons/` and inlined into the HTML, so previews keep real icons
  offline; generated pages without inline styles/tokens or pages that just iframe the
  prototype are rejected.
- **TAPD bugs** — per-project binding, bug list and filters, one-click fix
  (fetch detail → locate code → patch → archive).
- **Environment check-up** — detects a missing Claude CLI and can install it; tests whether
  a TAPD token or Lanhu / CoDesign cookie still works **without saving anything**.
- **Desktop polish** — native Chinese menu bar, light / dark / follow-system themes,
  collapsible sidebar project groups by project type (PC Web / mobile / WeChat mini program /
  uni-app / minigame) with per-category pinning and drag sorting persisted in localStorage,
  New / Import project buttons on one row at a 3:2 width ratio, and a sidebar footer with a
  Tools library above the app version, GitHub repository link and author,
  including the first productivity tool **Short-video parse & export** (opens directly in the
  right-hand panel with back navigation, built-in Douyin share-page parser and Bilibili parser,
  optional Redfox online parser with a locally stored API key, local `yt-dlp` support for
  YouTube and others, a fixed default export folder and an export-history list built by scanning
  that folder in a scrollable top list with first-frame thumbnails, with an Open folder button
  beside the section title, while the parse window is
  docked at the bottom and usage tips live in a tooltip — clicking Parse link now parses and
  exports automatically, showing only progress and highlighting the new history row when done,
  and the content area spans the full panel width with 24px side padding; each history row
  has Open and Parse / Report buttons — clicking Parse on an unparsed file
  runs the full video breakdown pipeline: ffmpeg grabs 6–15 keyframes and extracts audio,
  local Whisper (`mlx_whisper` first, `whisper` fallback) transcribes speech, then the local
  Claude CLI reads the keyframes and writes a Markdown video breakdown report (what the video
  covers, content flow, technical points and techniques, reusable structure, takeaways and
  action list, plus analysis basis and file metadata); stage progress is streamed to the UI
  and reports are cached under `.forge-reports/`; multiple analyses run concurrently per file
  without mixing results, the parsing row shows a loading button that opens its progress view,
  parsing continues in the background after going back and posts a notification on completion,
  and once a report exists the button becomes Report and opens the cached breakdown with Open
  file, Copy path (report path) and Open source link actions; downloads validate public http(s) URLs
  and never overwrite existing files),
  and a second productivity tool **Blender 3D Render**: describe a 3D scene in one sentence,
  pick aspect ratio (9:16 / 16:9 / 1:1), quality (draft / standard / high) and mode (still or a
  2 s / 24-frame animation). The upper area is split into two equal columns: works history /
  preview on the left and a live process panel on the right (timestamped steps, current step
  highlighted, auto-scrolls to the newest line, collapses rightwards to a slim rail and expands
  again). The local Claude CLI outputs only a compact structured JSON scene spec (Y-up); the app
  validates and converts it to Blender Z-up coordinates and generates a deterministic Blender 5.3
  `bpy` script (sky, ground, lights, low-poly objects, emissive / glass materials, camera and
  short-animation motion), which the local Blender app runs headlessly with Cycles CPU (PNG or
  MP4 via ffmpeg). Invalid JSON is retried with the error up to three times (240 s per call) and
  no model-written code is executed; results open in an in-app preview and every work is saved
  into a new `~/Downloads/Forge3D/3d-<time>-<slug>/` folder (`render.png` / `render.mp4`,
  `thumb.png`, `scene.py`, `scene.blend`, `meta.json`) without overwriting existing files,
  per-project parse-duration badges, a real quit confirmation (it names the running tasks and
  kills the child processes), AI-generated app icon.

The Chinese README is the detailed reference (canvas schema, prompts, design decisions,
verification notes); this page is the short version.

## Repository layout

```
forge-app/
├── src/                    # front end (vanilla JS + Vite, no framework)
│   ├── main.js             # app shell, tabs, dialogs, all interactions
│   └── styles.css          # theme tokens (light/dark) + components
├── src-tauri/              # Rust side
│   ├── src/
│   │   ├── commands.rs     # every #[tauri::command] the front end calls
│   │   ├── prototype.rs    # prototype sources, prompts, verification, repair
│   │   ├── ui_design.rs    # Lanhu / CoDesign / Figma MCP + analysis
│   │   ├── generator.rs    # project scaffolding (5 kinds x N stacks)
│   │   ├── import.rs       # existing-project detection
│   │   ├── canvas.rs       # prototype canvas schema (v4) and HTML export
│   │   ├── claude_runner.rs# streaming Claude CLI process management
│   │   ├── chat_history.rs # per-project chat history (JSONL, image preview restore)
│   │   ├── builtin_skills.rs# installs grilling / find-skills + prompt policy
│   │   ├── logger.rs       # global + per-project logs (newest first)
│   │   ├── busy.rs         # in-flight task registry + child pid tracking (kind|project)
│   │   ├── update.rs       # version comparison + GitHub Releases lookup
│   │   └── ...
│   └── resources/          # grilling / find-skills / project-memory-system skills
├── scripts/version.mjs     # single-source version bump across the three files
└── docs/                   # prototype capability benchmark
```

Generated projects look like this:

```
<location>/<name>/
├── frontend/ | miniprogram/ | uniapp/
├── backend/                # optional: Express / FastAPI / Spring Boot / PHP
├── prototype/              # index.html + canvas.json + imported sources
└── .forge/                 # metadata, session id, chat history, logs, replica notes (git-ignored)
```

## Security and privacy

- Project code never leaves your machine; there is no account and no telemetry.
- Tokens and cookies live in the app's own config directory, never inside a project.
  Temporary MCP configs go to `.forge/` and are deleted after use; new and imported
  projects always get `.forge/` added to `.gitignore`.
- The only outbound requests are to the local `claude` CLI, to the TAPD / Lanhu / CoDesign /
  Figma APIs using your own credentials, and one GitHub Releases lookup when you ask for it.
- Claude runs with `acceptEdits`: the model can modify files without per-file confirmation.
  Work inside version control so `git diff` is your undo.
- Details and the disclosure process: [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE) · <https://github.com/ysanyu/forge-ai-workbench>
